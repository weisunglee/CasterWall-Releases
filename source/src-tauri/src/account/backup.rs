use super::{
    shortcuts::Shortcuts,
    walls::{valid_layouts, Layouts},
    Appearance, Bridge, ChatPreferences, Layout, PlayerPreferences, RaidMode, Theme, VolumeFollow,
    Wall,
};
use crate::{
    channel_groups::{self, Group},
    chat_history, cleanup,
    settings::{self, CHANNEL_GROUPS, CHAT, PLAYER, PLUGINS, WALL, WALLS, WALL_WINDOWS, WINDOWS},
    wall::Walls,
};
use serde::{
    de::{DeserializeOwned, Error as _},
    ser::SerializeMap,
    Deserialize, Serialize,
};
use serde_json::value::{to_raw_value, RawValue};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, MutexGuard,
    },
};
use tauri::Manager;
use tempfile::NamedTempFile;
use zip::{write::SimpleFileOptions, CompressionMethod, DateTime, System, ZipWriter};

const PATROL_AUDIO: &str = "patrol_audio";
const WINDOW_TRANSPARENCY: &str = "window_transparency";
const ENTRY: &str = "settings.json";
const VERSION: u32 = 3;
const PLUGIN_VALUES: u32 = 3;
const FOREIGN: usize = 8;
const MAX_ZIP: u64 = 9 << 20;

#[derive(Default)]
pub(super) struct State {
    busy: AtomicBool,
    restarting: AtomicBool,
}

struct Foreign {
    index: usize,
    key: String,
    json: Box<RawValue>,
}

struct Entries(Vec<Foreign>);

impl<'de> Deserialize<'de> for Entries {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Entries;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Entries, A::Error> {
                let mut entries: Vec<Foreign> = Vec::new();
                while let Some((key, json)) = map.next_entry::<String, Box<RawValue>>()? {
                    if entries.iter().any(|known| known.key == key) {
                        return Err(A::Error::custom("duplicate field"));
                    }
                    entries.push(Foreign {
                        index: entries.len(),
                        key,
                        json,
                    });
                }
                Ok(Entries(entries))
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

impl Entries {
    fn optional<T: DeserializeOwned, E: serde::de::Error>(
        &mut self,
        key: &str,
    ) -> Result<Option<T>, E> {
        if self.0.iter().any(|item| item.key == key) {
            self.take(key).map(Some)
        } else {
            Ok(None)
        }
    }

    fn take<T: DeserializeOwned, E: serde::de::Error>(&mut self, key: &str) -> Result<T, E> {
        let index = self
            .0
            .iter()
            .position(|known| known.key == key)
            .ok_or_else(|| E::custom("missing field"))?;
        serde_json::from_str(self.0.remove(index).json.get()).map_err(E::custom)
    }

    fn foreign<E: serde::de::Error>(self) -> Result<Vec<Foreign>, E> {
        let named = |key: &str| {
            key != "plugins"
                && (1..=32).contains(&key.len())
                && key.starts_with(|c: char| c.is_ascii_lowercase())
                && key
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        };
        if self.0.len() > FOREIGN || !self.0.iter().all(|foreign| named(&foreign.key)) {
            return Err(E::custom("unknown field"));
        }
        Ok(self.0)
    }
}

fn ordered<'a, S: serde::Serializer>(
    serializer: S,
    core: Vec<(&'a str, Box<RawValue>)>,
    foreign: &'a [Foreign],
    tail: Option<(&'a str, Box<RawValue>)>,
) -> Result<S::Ok, S::Error> {
    let mut entries = core;
    entries.extend(tail);
    for item in foreign {
        entries.insert(
            item.index.min(entries.len()),
            (&item.key, item.json.clone()),
        );
    }
    let mut map = serializer.serialize_map(Some(entries.len()))?;
    for (key, raw) in &entries {
        map.serialize_entry(key, raw)?;
    }
    map.end()
}

fn raw<E: serde::ser::Error>(value: &impl Serialize) -> Result<Box<RawValue>, E> {
    to_raw_value(value).map_err(E::custom)
}

struct Playback {
    appearance: Option<Appearance>,
    theme: Theme,
    volume_follow: Option<VolumeFollow>,
    audio_follows_selection: Option<bool>,
    enlarge_selected_slot: Option<bool>,
    native: bool,
    raid: RaidMode,
    live_alert: bool,
    live_sound: bool,
    foreign: Vec<Foreign>,
}

impl Serialize for Playback {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut core = vec![
            ("native", raw(&self.native)?),
            ("raid", raw(&self.raid)?),
            ("live_alert", raw(&self.live_alert)?),
            ("live_sound", raw(&self.live_sound)?),
        ];
        if let Some(enabled) = self.audio_follows_selection {
            core.push(("audio_follows_selection", raw(&enabled)?));
        }
        if let Some(enabled) = self.enlarge_selected_slot {
            core.push(("enlarge_selected_slot", raw(&enabled)?));
        }
        if self.theme != Theme::Gold {
            core.push(("theme", raw(&self.theme)?));
        }
        if let Some(appearance) = &self.appearance {
            core.push(("appearance", raw(appearance)?));
        }
        ordered(
            serializer,
            core,
            &self.foreign,
            self.volume_follow
                .map(|mode| raw(&mode).map(|value| ("volume_follow", value)))
                .transpose()?,
        )
    }
}

impl Playback {
    fn parse<E: serde::de::Error>(mut entries: Entries) -> Result<Self, E> {
        let volume_follow = if entries.0.iter().any(|item| item.key == "volume_follow") {
            Some(entries.take("volume_follow")?)
        } else {
            None
        };
        let audio_follows_selection = if entries
            .0
            .iter()
            .any(|item| item.key == "audio_follows_selection")
        {
            Some(entries.take("audio_follows_selection")?)
        } else {
            None
        };
        let (native, raid, live_alert, live_sound) = (
            entries.take("native")?,
            entries.take("raid")?,
            entries.take("live_alert")?,
            entries.take("live_sound")?,
        );
        let theme = if entries.0.iter().any(|item| item.key == "theme") {
            entries.take("theme")?
        } else {
            Theme::default()
        };
        Ok(Self {
            appearance: entries.optional("appearance")?,
            theme,
            volume_follow,
            audio_follows_selection,
            enlarge_selected_slot: entries.optional("enlarge_selected_slot")?,
            native,
            raid,
            live_alert,
            live_sound,
            foreign: entries.foreign()?,
        })
    }

    fn capture(p: &PlayerPreferences) -> Self {
        let mut fields = vec![Foreign {
            index: usize::MAX,
            key: "shortcuts".into(),
            json: to_raw_value(&p.shortcuts.clone().unwrap_or_else(Shortcuts::defaults)).unwrap(),
        }];
        if p.window_transparency != Default::default() {
            fields.push(Foreign {
                index: usize::MAX,
                key: WINDOW_TRANSPARENCY.into(),
                json: to_raw_value(&p.window_transparency).unwrap(),
            });
        }
        Self {
            theme: p.theme,
            appearance: p.appearance.clone(),
            volume_follow: (p.volume_follow == VolumeFollow::Channel).then_some(p.volume_follow),
            audio_follows_selection: p.audio_follows_selection.then_some(true),
            enlarge_selected_slot: p.enlarge_selected_slot.then_some(true),
            native: p.native,
            raid: p.raid,
            live_alert: p.live_alert,
            live_sound: p.live_sound,
            foreign: fields,
        }
    }

    fn merge(&self, local: PlayerPreferences) -> PlayerPreferences {
        PlayerPreferences {
            theme: self.theme,
            appearance: self.appearance.clone(),
            volume_follow: self.volume_follow.unwrap_or_default(),
            audio_follows_selection: self.audio_follows_selection.unwrap_or_default(),
            enlarge_selected_slot: self.enlarge_selected_slot.unwrap_or_default(),
            native: self.native,
            raid: self.raid,
            live_alert: self.live_alert,
            live_sound: self.live_sound,
            window_transparency: self
                .foreign
                .iter()
                .find(|field| field.key == WINDOW_TRANSPARENCY)
                .and_then(|field| serde_json::from_str(field.json.get()).ok())
                .as_ref()
                .and_then(crate::window_opacity::Transparency::from_value)
                .unwrap_or_default(),
            shortcuts: self
                .foreign
                .iter()
                .find(|field| field.key == "shortcuts")
                .and_then(|field| serde_json::from_str(field.json.get()).ok())
                .and_then(Shortcuts::parse)
                .or(local.shortcuts.clone()),
            ..local
        }
    }
}

struct Backup {
    version: u32,
    wall: Wall,
    playback: Playback,
    chat: ChatPreferences,
    groups: BTreeMap<String, Vec<Group>>,
    windows: BTreeMap<String, Layout>,
    walls: Option<Walls>,
    wall_windows: Option<BTreeMap<String, Layouts>>,
    foreign: Vec<Foreign>,
    plugins: crate::runtime::Values,
}

impl Serialize for Backup {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut core = vec![
            ("version", raw(&self.version)?),
            ("wall", raw(&self.wall)?),
            ("playback", raw(&self.playback)?),
            ("chat", raw(&self.chat)?),
            ("groups", raw(&self.groups)?),
            ("windows", raw(&self.windows)?),
        ];
        if let Some(walls) = &self.walls {
            core.push(("walls", raw(walls)?));
        }
        if let Some(layouts) = &self.wall_windows {
            core.push(("wall_windows", raw(layouts)?));
        }
        ordered(
            serializer,
            core,
            &self.foreign,
            if self.version >= PLUGIN_VALUES {
                Some(("plugins", raw(&self.plugins)?))
            } else {
                None
            },
        )
    }
}

impl<'de> Deserialize<'de> for Backup {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut entries = Entries::deserialize(deserializer)?;
        let version = entries.take("version")?;
        let wall = entries.take("wall")?;
        let playback = Playback::parse(entries.take("playback")?)?;
        let (chat, groups, windows) = (
            entries.take("chat")?,
            entries.take("groups")?,
            entries.take("windows")?,
        );
        let walls = entries.optional("walls")?;
        let wall_windows = entries.optional("wall_windows")?;
        let plugins = if version >= PLUGIN_VALUES {
            entries.take("plugins")?
        } else {
            Default::default()
        };
        let foreign = entries.foreign()?;
        Ok(Self {
            version,
            wall,
            playback,
            chat,
            groups,
            windows,
            walls,
            wall_windows,
            foreign,
            plugins,
        })
    }
}

fn require(valid: bool) -> io::Result<()> {
    valid
        .then_some(())
        .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn limit(path: &Path) -> u64 {
    crate::saved::of(path)
        .and_then(|entry| entry.backup)
        .unwrap_or_else(|| settings::size_limit(path))
}

fn read_bytes(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    require(cleanup::plain(path, false)? && path.metadata()?.len() <= max)?;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    require(bytes.len() as u64 <= max)?;
    Ok(bytes)
}

pub(super) fn local<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    if let Err(e) = path.symlink_metadata() {
        if e.kind() == io::ErrorKind::NotFound {
            return Ok(None);
        }
        return Err(e);
    }
    Ok(Some(serde_json::from_slice(&read_bytes(
        path,
        limit(path),
    )?)?))
}

fn checked_json(path: &Path, value: &impl Serialize) -> io::Result<Vec<u8>> {
    let bytes = serde_json::to_vec(value)?;
    require(bytes.len() as u64 <= limit(path))?;
    Ok(bytes)
}

impl Backup {
    fn capture(base: &Path, dir: &Path) -> io::Result<(Self, PlayerPreferences)> {
        let mut player: PlayerPreferences = local(&dir.join(PLAYER))?.unwrap_or_default();
        let chat = local(&dir.join(CHAT))?
            .map(ChatPreferences::reconcile_fonts)
            .unwrap_or_default();
        super::appearance::migrate(&mut player, &chat);
        crate::wall::recover_swap(dir)?;
        let wall: Wall = local(&dir.join(WALL))?.unwrap_or_default();
        let mut data = Self {
            version: VERSION,
            wall,
            playback: Playback::capture(&player),
            foreign: Vec::new(),
            chat,
            groups: local(&dir.join(CHANNEL_GROUPS))?.unwrap_or_default(),
            windows: local(&dir.join(WINDOWS))?.unwrap_or_default(),
            walls: Some(local(&dir.join(WALLS))?.unwrap_or_default()),
            wall_windows: Some(local(&dir.join(WALL_WINDOWS))?.unwrap_or_default()),
            plugins: crate::runtime::portable(base, dir),
        };
        if let Some(audio) =
            crate::wall::read_patrol_audio(&dir.join(crate::wall::PATROL_AUDIO_FILE))
                .filter(|audio| !audio.is_empty())
        {
            data.foreign.push(Foreign {
                index: 8,
                key: PATROL_AUDIO.into(),
                json: to_raw_value(&audio)?,
            });
        }
        data.validate()?;
        Ok((data, player))
    }

    fn patrol_audio(&self) -> io::Result<crate::wall::PatrolAudio> {
        let Some(item) = self.foreign.iter().find(|item| item.key == PATROL_AUDIO) else {
            return Ok(Default::default());
        };
        let audio = serde_json::from_str(item.json.get())?;
        require(crate::wall::valid_patrol_audio(&audio))?;
        Ok(audio)
    }

    fn validate(&self) -> io::Result<()> {
        self.patrol_audio()?;
        let guest = chat_history::key(channel_groups::GUEST);
        let hashed = |key: &String| {
            chat_history::hashed(key) && !key.bytes().any(|c| c.is_ascii_uppercase())
        };
        let wall_windows = self.wall_windows.as_ref();
        require(
            self.walls.as_ref().is_none_or(Walls::valid)
                && wall_windows.is_none_or(|users| {
                    users.iter().all(|(key, layouts)| {
                        hashed(key) && key != &guest && valid_layouts(layouts)
                    })
                }),
        )?;
        require(
            (1..=VERSION).contains(&self.version)
                && self.wall.valid()
                && self.chat.valid()
                && self
                    .playback
                    .appearance
                    .as_ref()
                    .is_none_or(|a| a.matches(self.playback.theme))
                && (self.version >= PLUGIN_VALUES || self.plugins.is_empty())
                && crate::runtime::portable_values(&self.plugins)
                && self.groups.keys().chain(self.windows.keys()).all(hashed)
                && self
                    .groups
                    .iter()
                    .all(|(key, groups)| channel_groups::valid(groups, key == &guest))
                && self
                    .windows
                    .iter()
                    .all(|(key, layout)| key != &guest && layout.valid()),
        )?;
        checked_json(Path::new(WALL), &self.wall)?;
        checked_json(Path::new(CHAT), &self.chat)?;
        checked_json(Path::new(CHANNEL_GROUPS), &self.groups)?;
        checked_json(Path::new(WINDOWS), &self.windows)?;
        checked_json(Path::new(WALLS), &self.walls)?;
        checked_json(Path::new(WALL_WINDOWS), &self.wall_windows)?;
        Ok(())
    }

    fn encode(&self) -> io::Result<Vec<u8>> {
        let bytes = zip_json(&serde_json::to_vec(self)?)?;
        require(bytes.len() as u64 <= MAX_ZIP)?;
        Ok(bytes)
    }

    fn decode(bytes: &[u8]) -> io::Result<Self> {
        const HEADER: usize = 30 + ENTRY.len();
        const TRAILER: usize = 46 + ENTRY.len() + 22;
        require((HEADER + TRAILER..=MAX_ZIP as usize).contains(&bytes.len()))?;
        let payload = &bytes[HEADER..bytes.len() - TRAILER];
        require(zip_json(payload)? == bytes)?;
        let mut data: Self = serde_json::from_slice(payload)?;
        require(serde_json::to_vec(&data)? == payload)?;
        data.chat = data.chat.reconcile_fonts();
        data.playback.appearance = data.playback.appearance.map(Appearance::reconcile);
        data.validate()?;
        Ok(data)
    }

    fn preview(&self, dir: &Path, locale: crate::locale::Locale) -> String {
        let (layout, channels, patrol) = self.wall.summary();
        let groups: usize = self.groups.values().map(Vec::len).sum();
        let tabs: usize = self
            .windows
            .values()
            .chain(
                self.wall_windows
                    .iter()
                    .flatten()
                    .flat_map(|(_, layouts)| layouts.values()),
            )
            .map(|w| w.tabs.len() + w.detached.len())
            .sum();
        let template = crate::locale::msg("Wall slots ({}), saved channel slots ({}), presets ({})\nChannel groups including order ({}), chat tabs and detached windows combined ({})\nVolume, playback, notifications and chat appearance{}\n\nThis overwrites the shared settings and the items for the matching identities in the backup. Other accounts, sign-ins, connections and chat history are kept.\nThe current settings are backed up to {} first, then the backup is applied and the app restarts. Streams and chat will be interrupted.");
        let notes: String = [
            (
                crate::locale::msg("Secondary stream walls ({})"),
                self.walls.as_ref().map_or(0, Walls::len),
            ),
            (
                crate::locale::msg("Settings of installed plugins ({})"),
                self.plugins.len(),
            ),
            (
                crate::locale::msg("Skipped: settings of features this version does not have ({})"),
                self.foreign
                    .iter()
                    .filter(|item| item.key != PATROL_AUDIO)
                    .count()
                    + self
                        .playback
                        .foreign
                        .iter()
                        .filter(|item| {
                            !matches!(item.key.as_str(), "shortcuts" | WINDOW_TRANSPARENCY)
                        })
                        .count(),
            ),
        ]
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(line, count)| format!("\n{}", crate::locale::fmt_for(locale, line, &[&count])))
        .collect();
        crate::locale::fmt_for(
            locale,
            template,
            &[
                &layout,
                &channels,
                &patrol,
                &groups,
                &tabs,
                &notes,
                &dir.display(),
            ],
        )
    }
}

fn zip_json(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .system(System::Unix)
        .unix_permissions(0o600)
        .last_modified_time(DateTime::default());
    zip.start_file(ENTRY, options)?;
    zip.write_all(bytes)?;
    Ok(zip.finish()?.into_inner())
}

fn stage(path: &Path, bytes: &[u8]) -> io::Result<NamedTempFile> {
    let mut file = NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    Ok(file)
}

struct Change {
    path: PathBuf,
    original: Option<NamedTempFile>,
    replacement: NamedTempFile,
}

impl Change {
    fn prepare(path: PathBuf, value: &impl Serialize) -> io::Result<Self> {
        let replacement = stage(&path, &checked_json(&path, value)?)?;
        let original = if path.try_exists()? {
            Some(stage(&path, &read_bytes(&path, limit(&path))?)?)
        } else {
            None
        };
        Ok(Self {
            path,
            original,
            replacement,
        })
    }
}

#[derive(Debug)]
enum RestoreError {
    Unchanged,
    Rollback,
}

impl From<io::Error> for RestoreError {
    fn from(_: io::Error) -> Self {
        Self::Unchanged
    }
}

fn commit(changes: Vec<Change>) -> Result<(), RestoreError> {
    let mut applied: Vec<(PathBuf, Option<NamedTempFile>)> = Vec::new();
    for Change {
        path,
        original,
        replacement,
    } in changes
    {
        if replacement.persist(&path).is_err() {
            let mut failed = false;
            for (path, original) in applied.into_iter().rev() {
                failed |= match original {
                    Some(file) => file.persist(path).is_err(),
                    None => fs::remove_file(path).is_err(),
                };
            }
            if failed {
                return Err(RestoreError::Rollback);
            }
            return Err(RestoreError::Unchanged);
        }
        applied.push((path, original));
    }
    Ok(())
}

fn restore(
    base: &Path,
    dir: &Path,
    mut incoming: Backup,
    backup_path: &Path,
) -> Result<(), RestoreError> {
    let mut patrol_audio = incoming.patrol_audio()?;
    let (mut current, player) = Backup::capture(base, dir)?;
    for key in incoming.groups.keys() {
        current.groups.entry(key.clone()).or_default();
    }
    for key in incoming.windows.keys() {
        current.windows.entry(key.clone()).or_default();
    }
    let layouts = current.wall_windows.get_or_insert_default();
    for key in incoming.wall_windows.iter().flat_map(BTreeMap::keys) {
        layouts.entry(key.clone()).or_default();
    }
    current.validate()?;
    let backup = current.encode()?;
    current.groups.append(&mut incoming.groups);
    current.windows.append(&mut incoming.windows);
    if let Some(mut layouts) = incoming.wall_windows {
        current
            .wall_windows
            .get_or_insert_default()
            .append(&mut layouts);
    }
    let mut player = incoming.playback.merge(player);
    super::appearance::migrate(&mut player, &incoming.chat);
    if incoming.walls.is_none() {
        patrol_audio.retain(|&wall, _| wall == 1);
        let file = dir.join(crate::wall::PATROL_AUDIO_FILE);
        if let Some(secondary) = crate::wall::read_patrol_audio(&file) {
            patrol_audio.extend(secondary.into_iter().filter(|(wall, _)| *wall != 1));
        }
    }
    let mut changes = vec![
        Change::prepare(dir.join(WALL), &incoming.wall.compatible())?,
        Change::prepare(dir.join(CHAT), &incoming.chat)?,
        Change::prepare(dir.join(CHANNEL_GROUPS), &current.groups)?,
        Change::prepare(dir.join(WINDOWS), &current.windows)?,
        Change::prepare(dir.join(WALL_WINDOWS), &current.wall_windows)?,
    ];
    if let Some(walls) = &incoming.walls {
        changes.push(Change::prepare(dir.join(WALLS), &walls.compatible())?);
    }
    let patrol_audio_path = dir.join(crate::wall::PATROL_AUDIO_FILE);
    if !patrol_audio.is_empty() || patrol_audio_path.try_exists()? {
        changes.push(Change::prepare(patrol_audio_path, &patrol_audio)?);
    }
    changes.push(Change::prepare(dir.join(PLAYER), &player)?);
    if !incoming.plugins.is_empty() {
        let values = crate::runtime::restored(base, dir, &incoming.plugins);
        changes.push(Change::prepare(dir.join(PLUGINS), &values)?);
    }
    stage(backup_path, &backup)?
        .persist_noclobber(backup_path)
        .map_err(|_| RestoreError::Unchanged)?;
    commit(changes)
}

fn is_zip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

const CONFIRM: &str = "Restore and restart";

impl State {
    pub(super) fn writes_blocked(&self) -> bool {
        self.restarting.load(Ordering::Acquire)
    }

    pub(super) fn set_writes_blocked(&self, blocked: bool) {
        self.restarting.store(blocked, Ordering::Release);
    }

    fn writable<'a>(&self, directory: &'a Mutex<PathBuf>) -> Option<MutexGuard<'a, PathBuf>> {
        let dir = directory.lock().unwrap();
        (!self.restarting.load(Ordering::Acquire)).then_some(dir)
    }

    fn plugin_restart(
        &self,
        directory: &Mutex<PathBuf>,
        updates: &crate::updates::Service,
        spawn: impl FnOnce() -> io::Result<()>,
    ) -> Result<(), &'static str> {
        use crate::locale::tr;
        let _dir = self.writable(directory).ok_or(tr("Restarting shortly."))?;
        if updates.installing() || self.busy.swap(true, Ordering::AcqRel) {
            return Err(tr("Another file operation is in progress."));
        }
        if spawn().is_err() {
            self.busy.store(false, Ordering::Release);
            return Err(tr(
                "Could not restart CasterWall. Quit and reopen it manually.",
            ));
        }
        self.restarting.store(true, Ordering::Release);
        Ok(())
    }

    fn apply(
        &self,
        base: &Path,
        directory: &Mutex<PathBuf>,
        target: &Path,
        incoming: Backup,
        response: rfd::MessageDialogResult,
        confirm_label: &str,
    ) -> Result<(), &'static str> {
        if !(response == rfd::MessageDialogResult::Ok
            || response == rfd::MessageDialogResult::Custom(confirm_label.into()))
        {
            return Err(crate::locale::tr(
                "Restore canceled. Settings were not changed.",
            ));
        }
        let dir = self
            .writable(directory)
            .ok_or(crate::locale::tr("Restarting shortly."))?;
        if *dir != target || settings::location(base) != target {
            return Err(crate::locale::tr(
                "The data folder changed. Restart before importing.",
            ));
        }
        let backup_path = dir.join(format!(
            "CasterWall-BeforeRestore-{}.zip",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%f")
        ));
        restore(base, &dir, incoming, &backup_path).map_err(|e| match e {
            RestoreError::Rollback => crate::locale::tr(
                "Could not fully roll back. Keep the CasterWall-BeforeRestore backup in the data folder.",
            ),
            RestoreError::Unchanged => {
                crate::locale::tr("Could not back up or restore. The original settings were kept. Check the settings files, permissions and free space.")
            }
        })?;
        self.restarting.store(true, Ordering::Release);
        Ok(())
    }
}

impl Bridge {
    pub(crate) fn writable_dir(&self) -> Option<MutexGuard<'_, PathBuf>> {
        self.backup.writable(&self.dir)
    }

    pub(crate) fn restart_for_plugins(&self) -> Result<(), &'static str> {
        crate::runtime::restart_with_plugin_drain(|| {
            self.backup.plugin_restart(&self.dir, &self.updates, || {
                let path = std::env::current_exe()?;
                crate::storage::plugin_restart(&path).spawn().map(|_| ())
            })
        })?;
        self.app.exit(0);
        Ok(())
    }

    pub(super) fn choose_folder(&self) {
        if self.backup.busy.swap(true, Ordering::AcqRel) {
            self.folder_result(Some(crate::locale::tr(
                "Another file operation is in progress.",
            )));
            return;
        }
        let ui = self.clone();
        tauri::async_runtime::spawn(async move {
            let status = ui.folder_dialog().await;
            ui.backup.busy.store(false, Ordering::Release);
            ui.folder_result(Some(status));
        });
    }

    async fn folder_dialog(&self) -> &'static str {
        use crate::locale::tr;
        let canceled = tr("Canceled.");
        let Some(window) = self.app.get_window("settings") else {
            return canceled;
        };
        let Some(folder) = rfd::AsyncFileDialog::new()
            .set_parent(&window)
            .pick_folder()
            .await
        else {
            return canceled;
        };
        let Ok(mut plan) = crate::storage::Plan::prepare(&self.bootstrap, folder.path()) else {
            return tr("Choose a separate writable folder without a CasterWall subfolder. Switching requires a valid existing CasterWall folder and no current chat database.");
        };
        if let Some(prompt) = plan.extra_prompt() {
            match rfd::AsyncMessageDialog::new()
                .set_parent(&window)
                .set_title(tr("Data folder"))
                .set_description(prompt)
                .set_buttons(rfd::MessageButtons::YesNoCancel)
                .show()
                .await
            {
                rfd::MessageDialogResult::Yes => {}
                rfd::MessageDialogResult::No => plan.leave_extras(),
                _ => return canceled,
            }
        }
        let (label, prompt) = plan.confirmation();
        let response = rfd::AsyncMessageDialog::new()
            .set_parent(&window)
            .set_title(tr("Data folder"))
            .set_description(prompt)
            .set_buttons(rfd::MessageButtons::OkCancelCustom(
                label.into(),
                tr("Cancel").into(),
            ))
            .show()
            .await;
        let Some(_dir) = self.writable_dir() else {
            return tr("Restarting shortly.");
        };
        match std::env::current_exe().and_then(|path| plan.restart(response, &path)) {
            Ok(true) => {
                self.backup.restarting.store(true, Ordering::Release);
                self.app.exit(0);
                tr("Restarting shortly.")
            }
            Ok(false) => canceled,
            Err(_) => tr("Could not restart. The current folder was not changed."),
        }
    }

    pub(super) fn start_backup(&self, import: bool) {
        if self.backup.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let ui = self.clone();
        tauri::async_runtime::spawn(async move {
            let result = ui.backup_dialog(import).await;
            ui.backup.busy.store(false, Ordering::Release);
            let status = result.unwrap_or_else(|message| message.to_owned());
            let detail = serde_json::to_string(&status).unwrap();
            ui.preferences_script(format!(
                "window.dispatchEvent(new CustomEvent('cw-backup',{{detail:{detail}}}))"
            ));
        });
    }

    async fn backup_dialog(&self, import: bool) -> Result<String, &'static str> {
        let _vault = self.vault().ok_or(crate::locale::tr(
            "Could not get access to local data. Close other CasterWall windows and try again.",
        ))?;
        let window = self
            .app
            .get_window("settings")
            .ok_or(crate::locale::tr("Canceled."))?;
        let dialog = rfd::AsyncFileDialog::new()
            .set_parent(&window)
            .add_filter("CasterWall ZIP", &["zip"]);
        if !import {
            let name = format!(
                "CasterWall-Settings-{}.zip",
                chrono::Local::now().format("%Y%m%d")
            );
            let file = dialog
                .set_file_name(name)
                .save_file()
                .await
                .ok_or(crate::locale::tr("Export canceled."))?;
            let path = file.path();
            if !is_zip(path) {
                return Err(crate::locale::tr("Use the .zip extension."));
            }
            let bytes = {
                let dir = self
                    .writable_dir()
                    .ok_or(crate::locale::tr("Restarting shortly."))?;
                Backup::capture(&self.bootstrap, &dir)
                    .and_then(|(data, _)| data.encode())
                    .map_err(|_| crate::locale::tr("The current settings have an unexpected format or size and cannot be exported."))?
            };
            stage(path, &bytes)
                .and_then(|file| Ok(file.persist(path)?))
                .map_err(|_| {
                    crate::locale::tr(
                        "Could not save the ZIP. Check the location, permissions and free space.",
                    )
                })?;
            return Ok(crate::locale::fmt("Exported to {}", &[&path.display()]));
        }
        let file = dialog
            .pick_file()
            .await
            .ok_or(crate::locale::tr("Import canceled."))?;
        let path = file.path();
        if !is_zip(path) {
            return Err(crate::locale::tr("Choose a CasterWall settings ZIP."));
        }
        let incoming = read_bytes(path, MAX_ZIP)
            .and_then(|bytes| Backup::decode(&bytes))
            .map_err(|_| {
                crate::locale::tr(
                    "Could not read the settings ZIP. Make sure it is an unmodified CasterWall backup from a compatible version and no larger than 9 MB.",
                )
            })?;
        let target = self.dir.lock().unwrap().clone();
        let confirm_label = crate::locale::tr(CONFIRM);
        let response = rfd::AsyncMessageDialog::new()
            .set_parent(&window)
            .set_title(crate::locale::tr("Preview settings backup"))
            .set_description(incoming.preview(&target, crate::locale::current()))
            .set_buttons(rfd::MessageButtons::OkCancelCustom(
                confirm_label.into(),
                crate::locale::tr("Cancel").into(),
            ))
            .show()
            .await;
        let player =
            || settings::read::<PlayerPreferences>(&target.join(PLAYER)).unwrap_or_default();
        let chat = || {
            settings::read::<ChatPreferences>(&target.join(CHAT))
                .map(ChatPreferences::reconcile_fonts)
                .filter(ChatPreferences::valid)
                .unwrap_or_default()
        };
        let before = player();
        let before_chat = chat();
        self.backup.apply(
            &self.bootstrap,
            &self.dir,
            &target,
            incoming,
            response,
            confirm_label,
        )?;
        let log = &self.chat_diagnostics.log;
        let restored = player();
        restored.log_appearance(&before, log, "import");
        chat().log_changes(&before_chat, log, "import");
        log.debug(restored.debug);
        log.event(
            crate::app_log::Level::Info,
            "settings",
            "import_applied",
            None,
        );
        log.flush_on_exit();
        self.app.restart()
    }
}


