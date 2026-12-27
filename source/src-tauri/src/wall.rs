use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    io::Write,
    path::Path,
};

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Audio {
    volume: f64,
    muted: bool,
    previous: f64,
}

pub(crate) type ChannelAudio = BTreeMap<String, Audio>;
pub(crate) type AudioUpdates = BTreeMap<String, AudioUpdate>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AudioUpdate {
    audio: Audio,
    replace: bool,
}

const CHANNEL_LIMIT: usize = 8192;

pub(crate) fn valid_audio_updates(updates: &AudioUpdates) -> bool {
    updates.len() <= CHANNEL_LIMIT
        && updates
            .iter()
            .all(|(login, update)| crate::chat::valid_login(login) && valid_audio(&update.audio))
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Group {
    #[serde(default, rename = "audioSlot", skip_serializing_if = "Option::is_none")]
    audio_slot: Option<u8>,
    #[serde(
        default,
        rename = "largerSlot",
        deserialize_with = "read_larger_slot",
        skip_serializing_if = "Option::is_none"
    )]
    larger_slot: Option<u8>,
    name: String,
    layout: u8,
    urls: Vec<String>,
    audio: Vec<Audio>,
    manual: Vec<String>,
    #[serde(rename = "masterMuted")]
    master_muted: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Wall {
    #[serde(
        default,
        rename = "layoutLocked",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub(crate) layout_locked: bool,
    #[serde(
        default,
        rename = "largerSlot",
        deserialize_with = "read_larger_slot",
        skip_serializing_if = "Option::is_none"
    )]
    larger_slot: Option<u8>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    layout: u8,
    urls: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) locks: BTreeSet<u8>,
    #[serde(default)]
    audio: Vec<Audio>,
    #[serde(
        default,
        rename = "channelAudio",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub(crate) channel_audio: ChannelAudio,
    #[serde(default)]
    manual: Vec<String>,
    #[serde(default)]
    groups: Vec<Group>,
    #[serde(default = "default_seconds")]
    seconds: u16,
    #[serde(default, rename = "toolbarCollapsed")]
    toolbar_collapsed: bool,
    #[serde(default, rename = "sidebarCollapsed")]
    sidebar_collapsed: bool,
    #[serde(default, rename = "chatHidden")]
    chat_hidden: bool,
    #[serde(default, rename = "masterMuted")]
    master_muted: bool,
    #[serde(
        default = "full_volume",
        rename = "masterVolume",
        skip_serializing_if = "is_full_volume"
    )]
    master_volume: u8,
}

fn read_larger_slot<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u8>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_u64()
        .and_then(|slot| u8::try_from(slot).ok())
        .filter(|slot| (1..=36).contains(slot)))
}

#[derive(Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct LargerSlotState {
    layout: u8,
    channels: [u8; 32],
    slot: Option<u8>,
    presets: BTreeMap<usize, PresetLargerSlot>,
}

#[derive(Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct PresetLargerSlot {
    name: String,
    layout: u8,
    channels: [u8; 32],
    slot: u8,
}

fn channel_signature(urls: &[String]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for url in urls {
        digest.update(url.as_bytes());
        digest.update([0]);
    }
    digest.finalize().into()
}

fn valid_larger_slot(layout: u8, slot: u8) -> bool {
    (2..=36).contains(&layout) && LAYOUTS.contains(&layout) && (1..=layout).contains(&slot)
}

pub(crate) const PATROL_AUDIO_FILE: &str = "patrol-audio.json";
pub(crate) type PatrolAudio = BTreeMap<u8, BTreeMap<usize, PresetAudioSlot>>;

#[derive(Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PresetAudioSlot {
    name: String,
    layout: u8,
    channels: [u8; 32],
    slot: u8,
}

pub(crate) fn valid_patrol_audio(state: &PatrolAudio) -> bool {
    state.iter().all(|(&wall, presets)| {
        (1..=8).contains(&wall)
            && presets.iter().all(|(&index, preset)| {
                index < 64
                    && preset.name.chars().count() <= 60
                    && LAYOUTS.contains(&preset.layout)
                    && (1..=preset.layout).contains(&preset.slot)
            })
    })
}

pub(crate) fn read_patrol_audio(file: &Path) -> Option<PatrolAudio> {
    crate::settings::read(file).filter(valid_patrol_audio)
}

pub(crate) fn owns_patrol_audio(file: &Path) -> bool {
    read_patrol_audio(file).is_some()
}

pub(crate) const LARGER_SLOTS_FOLDER: &str = "larger-slots";

fn larger_slot_file(dir: &Path, number: u8) -> std::path::PathBuf {
    dir.join(LARGER_SLOTS_FOLDER).join(number.to_string())
}

pub(crate) fn clear_larger_slots(dir: &Path) -> io::Result<()> {
    let folder = dir.join(LARGER_SLOTS_FOLDER);
    match fs::symlink_metadata(&folder) {
        Ok(info) if info.file_type().is_dir() => {}
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    for number in 1..=8 {
        let path = larger_slot_file(dir, number);
        match fs::symlink_metadata(&path) {
            Ok(info) if info.file_type().is_file() => fs::remove_file(path)?,
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    crate::storage::sweep(&folder);
    if fs::read_dir(&folder)?.next().is_none() {
        fs::remove_dir(folder)?;
    }
    Ok(())
}

pub(crate) const LAYOUT_LOCKS_FILE: &str = "layout-locks.json";

fn read_layout_locks(dir: &Path) -> BTreeSet<u8> {
    crate::settings::read(&dir.join(LAYOUT_LOCKS_FILE)).unwrap_or_default()
}

pub(crate) fn owns_layout_locks(file: &Path) -> bool {
    crate::settings::read::<BTreeSet<u8>>(file)
        .is_some_and(|numbers| numbers.iter().all(|number| (1..=8).contains(number)))
}

impl Wall {
    pub(crate) fn compatible(&self) -> Self {
        let mut wall = self.clone();
        wall.larger_slot = None;
        wall.layout_locked = false;
        for preset in &mut wall.groups {
            preset.larger_slot = None;
            preset.audio_slot = None;
        }
        wall
    }

    fn restore_patrol_audio(&mut self, dir: &Path, number: u8) {
        let mut state = read_patrol_audio(&dir.join(PATROL_AUDIO_FILE)).unwrap_or_default();
        let mut slots = state.remove(&number).unwrap_or_default();
        for (index, preset) in self.groups.iter_mut().enumerate() {
            preset.audio_slot = slots
                .remove(&index)
                .filter(|saved| {
                    saved.name == preset.name
                        && saved.layout == preset.layout
                        && saved.channels == channel_signature(&preset.urls)
                })
                .map(|saved| saved.slot);
        }
    }

    fn store_patrol_audio(&self, dir: &Path, number: u8) {
        let file = dir.join(PATROL_AUDIO_FILE);
        let mut state = read_patrol_audio(&file).unwrap_or_default();
        let slots = self
            .groups
            .iter()
            .enumerate()
            .filter_map(|(index, preset)| {
                let slot = preset
                    .audio_slot
                    .filter(|slot| (1..=preset.layout).contains(slot))?;
                Some((
                    index,
                    PresetAudioSlot {
                        name: preset.name.clone(),
                        layout: preset.layout,
                        channels: channel_signature(&preset.urls),
                        slot,
                    },
                ))
            })
            .collect::<BTreeMap<_, _>>();
        let changed = if slots.is_empty() {
            state.remove(&number).is_some()
        } else if state.get(&number) == Some(&slots) {
            false
        } else {
            state.insert(number, slots);
            true
        };
        if changed {
            if let Err(error) = crate::settings::write(&file, &state) {
                eprintln!("Could not save preset audio for wall {number}: {error}");
            }
        }
    }

    fn restore_sidecars(&mut self, dir: &Path, number: u8) {
        self.layout_locked = read_layout_locks(dir).contains(&number);
        self.restore_patrol_audio(dir, number);
        self.larger_slot = None;
        for preset in &mut self.groups {
            preset.larger_slot = None;
        }
        let Some(state) = crate::settings::read::<LargerSlotState>(&larger_slot_file(dir, number))
        else {
            return;
        };
        if state.layout == self.layout && state.channels == channel_signature(&self.urls) {
            self.larger_slot = state
                .slot
                .filter(|&slot| valid_larger_slot(self.layout, slot));
        }
        for (index, saved) in state.presets {
            if let Some(preset) = self.groups.get_mut(index) {
                if saved.name == preset.name
                    && saved.layout == preset.layout
                    && saved.channels == channel_signature(&preset.urls)
                    && valid_larger_slot(preset.layout, saved.slot)
                {
                    preset.larger_slot = Some(saved.slot);
                }
            }
        }
    }

    fn store_sidecars(&self, dir: &Path, number: u8) {
        let mut locked = read_layout_locks(dir);
        let changed = if self.layout_locked {
            locked.insert(number)
        } else {
            locked.remove(&number)
        };
        if changed {
            if let Err(error) = crate::settings::write(&dir.join(LAYOUT_LOCKS_FILE), &locked) {
                eprintln!("Could not save layout lock for wall {number}: {error}");
            }
        }
        self.store_patrol_audio(dir, number);
        let file = larger_slot_file(dir, number);
        let slot = self
            .larger_slot
            .filter(|&slot| valid_larger_slot(self.layout, slot));
        let presets: BTreeMap<_, _> = self
            .groups
            .iter()
            .enumerate()
            .filter_map(|(index, preset)| {
                let slot = preset
                    .larger_slot
                    .filter(|&slot| valid_larger_slot(preset.layout, slot))?;
                Some((
                    index,
                    PresetLargerSlot {
                        name: preset.name.clone(),
                        layout: preset.layout,
                        channels: channel_signature(&preset.urls),
                        slot,
                    },
                ))
            })
            .collect();
        if slot.is_none() && presets.is_empty() {
            let _ = fs::remove_file(file);
            return;
        }
        let state = LargerSlotState {
            layout: self.layout,
            channels: channel_signature(&self.urls),
            slot,
            presets,
        };
        if crate::settings::read::<LargerSlotState>(&file).as_ref() != Some(&state) {
            if let Err(error) = crate::settings::write(&file, &state) {
                eprintln!("Could not save larger slot for wall {number}: {error}");
            }
        }
    }
}

const WALL_NAME_LIMIT: usize = 48;

static WALL_NAME_PART: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    let pictograph = r"\p{Extended_Pictographic}[\x{FE0E}\x{FE0F}]?\p{Emoji_Modifier}?";
    regex::Regex::new(&format!(
        r"{pictograph}(?:\x{{200D}}{pictograph})*|[0-9#*]\x{{FE0F}}?\x{{20E3}}|[^\p{{Cc}}\p{{Cf}}\p{{Default_Ignorable_Code_Point}}]"
    ))
    .unwrap()
});

fn sanitize_name(name: &str) -> String {
    let mut remaining = WALL_NAME_LIMIT;
    WALL_NAME_PART
        .find_iter(name)
        .map(|part| part.as_str())
        .skip_while(|part| part.trim().is_empty())
        .take_while(|part| {
            let Some(left) = remaining.checked_sub(part.chars().count()) else {
                return false;
            };
            remaining = left;
            true
        })
        .collect::<String>()
        .trim_end()
        .to_owned()
}

fn valid_name(name: &str) -> bool {
    name.chars().take(WALL_NAME_LIMIT + 1).count() <= WALL_NAME_LIMIT && name == sanitize_name(name)
}

fn full_volume() -> u8 {
    100
}

fn is_full_volume(value: &u8) -> bool {
    *value == full_volume()
}

fn default_seconds() -> u16 {
    30
}

fn valid_audio(slot: &Audio) -> bool {
    (0.0..=1.0).contains(&slot.volume) && slot.previous > 0.0 && slot.previous <= 1.0
}

const LAYOUTS: [u8; 13] = [1, 2, 3, 4, 6, 8, 9, 12, 16, 25, 36, 49, 64];

fn valid_slots(
    layout: u8,
    urls: &[String],
    audio: &[Audio],
    manual: &[String],
    size: usize,
) -> bool {
    (manual.is_empty() || manual.len() == size)
        && manual.iter().all(|name| name.len() <= 128)
        && LAYOUTS.contains(&layout)
        && urls.len() == size
        && (audio.is_empty() || audio.len() == size)
        && audio.iter().all(valid_audio)
        && urls.iter().all(|url| {
            url.is_empty()
                || url
                    .strip_prefix("https://www.twitch.tv/")
                    .is_some_and(|name| {
                        (1..=25).contains(&name.len())
                            && name
                                .bytes()
                                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                    })
        })
}

#[derive(Clone, Default, Deserialize)]
pub struct Slots(Vec<String>);

impl Slots {
    pub(crate) fn sequence(&self) -> &[String] {
        &self.0
    }

    pub fn valid(&self) -> bool {
        self.0.len() <= 64
            && self
                .0
                .iter()
                .all(|name| name.is_empty() || crate::chat::valid_login(name))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn full(&self) -> bool {
        self.0.len() == SLOTS as usize && self.0.iter().all(|login| !login.is_empty())
    }

    pub fn visible_logins(&self) -> Vec<String> {
        self.logins(0..self.0.len())
    }

    fn logins(&self, indices: impl Iterator<Item = usize>) -> Vec<String> {
        let mut logins: Vec<_> = indices
            .filter_map(|index| self.0.get(index))
            .filter(|name| !name.is_empty())
            .cloned()
            .collect();
        logins.sort_unstable();
        logins.dedup();
        logins
    }
}

impl Default for Wall {
    fn default() -> Self {
        Self {
            larger_slot: None,
            layout_locked: false,
            name: String::new(),
            layout: 4,
            urls: vec![String::new(); 64],
            locks: BTreeSet::new(),
            audio: Vec::new(),
            channel_audio: BTreeMap::new(),
            manual: Vec::new(),
            groups: Vec::new(),
            seconds: default_seconds(),
            toolbar_collapsed: false,
            sidebar_collapsed: false,
            chat_hidden: false,
            master_muted: false,
            master_volume: full_volume(),
        }
    }
}

impl Wall {
    pub(crate) fn diagnostic_settings(&self) -> serde_json::Value {
        serde_json::json!({"layout":self.layout,"layout_locked":self.layout_locked,"chat_hidden":self.chat_hidden,
            "toolbar_collapsed":self.toolbar_collapsed,"sidebar_collapsed":self.sidebar_collapsed,
            "master_muted":self.master_muted,"master_volume":self.master_volume,"patrol_seconds":self.seconds,
            "channel_locks":self.locks,"slot_audio":self.audio,"preset_count":self.groups.len(),
            "manual_quality_slots":self.manual.iter().filter(|quality| !quality.is_empty()).count()})
    }

    pub fn summary(&self) -> (u8, usize, usize) {
        (
            self.layout,
            self.urls.iter().filter(|url| !url.is_empty()).count(),
            self.groups.len(),
        )
    }

    pub fn valid(&self) -> bool {
        valid_slots(
            self.layout,
            &self.urls,
            &self.audio,
            &self.manual,
            SLOTS as usize,
        ) && valid_name(&self.name)
            && self.locks.iter().all(|&slot| {
                (1..=SLOTS).contains(&slot) && !self.urls[usize::from(slot - 1)].is_empty()
            })
            && self.channel_audio.len() <= CHANNEL_LIMIT
            && self
                .channel_audio
                .iter()
                .all(|(login, audio)| crate::chat::valid_login(login) && valid_audio(audio))
            && (1..=100).contains(&self.master_volume)
            && (5..=3600).contains(&self.seconds)
            && self.groups.len() <= 64
            && self.groups.iter().all(|group| {
                !group.name.trim().is_empty()
                    && group.name.chars().count() <= 60
                    && valid_slots(
                        group.layout,
                        &group.urls,
                        &group.audio,
                        &group.manual,
                        group.layout as usize,
                    )
            })
    }

    pub fn clear_channel(&mut self, slot: u8, login: &str) -> bool {
        if self.locks.contains(&slot) {
            return false;
        }
        let Some(index) = slot.checked_sub(1).map(usize::from) else {
            return false;
        };
        if self
            .urls
            .get(index)
            .and_then(|url| url.strip_prefix("https://www.twitch.tv/"))
            != Some(login)
        {
            return false;
        }
        self.urls[index].clear();
        if let Some(manual) = self.manual.get_mut(index) {
            manual.clear();
        }
        true
    }

    pub(crate) fn has_visible_slot(&self, slot: u8) -> bool {
        slot.checked_sub(1)
            .filter(|_| slot <= self.layout)
            .and_then(|index| {
                self.slots()
                    .0
                    .get(usize::from(index))
                    .map(|login| !login.is_empty())
            })
            .unwrap_or(false)
    }

    pub(crate) fn hidden_channels(&self) -> Vec<String> {
        self.urls
            .iter()
            .skip(self.layout as usize)
            .filter_map(|url| {
                url.strip_prefix("https://www.twitch.tv/")
                    .map(str::to_owned)
            })
            .collect()
    }

    pub fn slots(&self) -> Slots {
        Slots(
            (0..self.layout as usize)
                .map(|index| {
                    self.urls
                        .get(index)
                        .and_then(|url| url.strip_prefix("https://www.twitch.tv/"))
                        .filter(|login| crate::chat::valid_login(login))
                        .unwrap_or_default()
                        .to_owned()
                })
                .collect(),
        )
    }
    pub fn read(dir: &Path) -> Option<Self> {
        if let Ok(Some(commit)) = SwapCommit::read(dir) {
            if let Some(main) = commit.main {
                return Some(main);
            }
        }
        Self::read_file(dir)
    }

    fn read_file(dir: &Path) -> Option<Self> {
        let file = fs::File::open(dir.join(crate::settings::WALL)).ok()?;
        if file.metadata().ok()?.len() > 4 * 1024 * 1024 {
            return None;
        }
        let mut wall = serde_json::from_reader::<_, Self>(file)
            .ok()
            .filter(Self::valid)?;
        wall.restore_sidecars(dir, 1);
        Some(wall)
    }
    fn panels(&mut self, from: &Self) {
        self.larger_slot = from
            .larger_slot
            .filter(|slot| *slot <= self.layout && (2..=36).contains(&self.layout));
        for (kept, preset) in self.groups.iter_mut().zip(&from.groups) {
            if kept.name == preset.name && kept.layout == preset.layout && kept.urls == preset.urls
            {
                kept.audio_slot = preset.audio_slot;
                kept.audio.clone_from(&preset.audio);
            }
        }
        self.toolbar_collapsed = from.toolbar_collapsed;
        self.sidebar_collapsed = from.sidebar_collapsed;
        self.chat_hidden = from.chat_hidden;
        self.master_volume = from.master_volume;
        self.master_muted = from.master_muted;
    }
    pub fn save_panels(&self, dir: &Path) -> io::Result<()> {
        let mut manual = Self::read(dir).ok_or(io::ErrorKind::InvalidData)?;
        manual.panels(self);
        manual.save(dir)
    }
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        SwapCommit::recover(dir)?;
        self.save_file(dir, WriteMode::Ordinary)
    }

    fn save_file(&self, dir: &Path, mode: WriteMode) -> io::Result<()> {
        if !self.valid() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        crate::settings::put(&mut file, &self.compatible())?;
        match mode {
            WriteMode::Ordinary => file.flush()?,
            WriteMode::Recovery => sync_wall_file(file.as_file())?,
        }
        file.persist(dir.join(crate::settings::WALL))?;
        self.store_sidecars(dir, 1);
        Ok(())
    }
}

enum WriteMode {
    Ordinary,
    Recovery,
}

pub const SECONDARY: std::ops::RangeInclusive<u8> = 2..=8;

pub const SLOTS: u8 = 64;

#[derive(Default, Deserialize, Serialize)]
pub struct Walls(BTreeMap<u8, Wall>);

impl Walls {
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn valid(&self) -> bool {
        self.0
            .iter()
            .all(|(number, wall)| SECONDARY.contains(number) && wall.valid())
    }
    pub fn read(dir: &Path) -> Self {
        if let Ok(Some(commit)) = SwapCommit::read(dir) {
            return commit.secondary;
        }
        Self::read_file(dir)
    }

    fn read_file(dir: &Path) -> Self {
        let mut walls = crate::settings::read::<Self>(&dir.join(crate::settings::WALLS))
            .filter(Self::valid)
            .unwrap_or_default();
        walls.restore_sidecars(dir);
        walls
    }
    pub(crate) fn compatible(&self) -> Self {
        Self(
            self.0
                .iter()
                .map(|(&number, wall)| (number, wall.compatible()))
                .collect(),
        )
    }

    fn restore_sidecars(&mut self, dir: &Path) {
        for (&number, wall) in &mut self.0 {
            wall.restore_sidecars(dir, number);
        }
    }

    pub fn owned(file: &Path) -> bool {
        crate::settings::read::<Self>(file).is_some_and(|walls| walls.valid())
    }
    pub fn wall(&self, number: u8) -> Option<&Wall> {
        self.0.get(&number)
    }
    fn shared_audio(&self, main: Option<&Wall>) -> ChannelAudio {
        let mut audio = main
            .map(|wall| wall.channel_audio.clone())
            .unwrap_or_default();
        for wall in self.0.values() {
            for (login, state) in &wall.channel_audio {
                if audio.len() == CHANNEL_LIMIT {
                    return audio;
                }
                audio.entry(login.clone()).or_insert_with(|| state.clone());
            }
        }
        audio
    }

    pub(crate) fn with_shared_audio(
        &self,
        main: Option<&Wall>,
        wall: Option<&Wall>,
    ) -> Option<Wall> {
        let audio = self.shared_audio(main);
        if audio.is_empty() {
            return wall.cloned();
        }
        let mut wall = wall.cloned().unwrap_or_default();
        wall.channel_audio = audio;
        Some(wall)
    }


}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SwapCommit {
    #[serde(default)]
    open: Option<crate::account::OpenPlaces>,
    main: Option<Wall>,
    secondary: Walls,
}

impl SwapCommit {
    fn read(dir: &Path) -> io::Result<Option<Self>> {
        let path = dir.join(crate::settings::WALL_SWAP);
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if file.metadata()?.len() > crate::saved::LARGE * 2 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut commit: Self = serde_json::from_reader(file)?;
        if commit.open.as_ref().is_some_and(|open| !open.valid())
            || !commit.secondary.valid()
            || commit.main.as_ref().is_some_and(|wall| !wall.valid())
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if let Some(main) = &mut commit.main {
            main.restore_sidecars(dir, 1);
        }
        commit.secondary.restore_sidecars(dir);
        Ok(Some(commit))
    }

    fn publish(&self, dir: &Path) -> io::Result<()> {
        let path = dir.join(crate::settings::WALL_SWAP);
        let bytes = serde_json::to_vec(&Self {
            open: self.open.clone(),
            main: self.main.as_ref().map(Wall::compatible),
            secondary: self.secondary.compatible(),
        })?;
        if bytes.len() as u64 > crate::settings::size_limit(&path) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        crate::settings::write_bytes(&path, &bytes)
    }

    fn publish_and_finish(
        &self,
        dir: &Path,
        sync: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<bool> {
        self.publish(dir)?;
        Ok(sync(dir).and_then(|_| self.finish(dir)).is_ok())
    }

    fn finish(&self, dir: &Path) -> io::Result<()> {
        if let Some(main) = &self.main {
            main.save_file(dir, WriteMode::Recovery)?;
        }
        crate::settings::write(
            &dir.join(crate::settings::WALLS),
            &self.secondary.compatible(),
        )?;
        for (&number, wall) in &self.secondary.0 {
            wall.store_sidecars(dir, number);
        }
        if let Some(open) = &self.open {
            crate::settings::write(&dir.join(crate::settings::OPEN_WALLS), open)?;
        }
        sync_wall_directory(dir)?;
        fs::remove_file(dir.join(crate::settings::WALL_SWAP))?;
        sync_wall_directory(dir)
    }

    fn recover(dir: &Path) -> io::Result<()> {
        if let Some(commit) = Self::read(dir)? {
            sync_wall_directory(dir)?;
            commit.finish(dir)?;
        }
        Ok(())
    }
}



fn sync_wall_file(file: &fs::File) -> io::Result<()> {

    file.sync_all()
}

#[cfg(unix)]
fn sync_wall_directory(dir: &Path) -> io::Result<()> {
    sync_wall_file(&fs::File::open(dir)?)
}

#[cfg(not(unix))]
fn sync_wall_directory(_: &Path) -> io::Result<()> {
    Ok(())
}

pub(crate) struct SwapSlot<'a> {
    pub wall: u8,
    pub slot: u8,
    pub expected: &'a str,
}

pub(crate) fn pending_open(dir: &Path) -> Option<crate::account::OpenPlaces> {
    SwapCommit::read(dir).ok().flatten()?.open
}

pub(crate) struct PublishedSwap {
    pub walls: [Wall; 2],
    pub durable: bool,
}

pub(crate) fn swap_saved_slots(
    dir: &Path,
    first: SwapSlot<'_>,
    second: SwapSlot<'_>,
    open: crate::account::OpenPlaces,
) -> Result<PublishedSwap, &'static str> {
    SwapCommit::recover(dir).map_err(|_| "unavailable")?;
    let present = |name| match fs::symlink_metadata(dir.join(name)) {
        Ok(info) if info.file_type().is_file() => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        _ => Err("unavailable"),
    };
    let main = if first.wall == 1 || second.wall == 1 {
        Some(if present(crate::settings::WALL)? {
            Wall::read_file(dir).ok_or("unavailable")?
        } else {
            Wall::default()
        })
    } else {
        None
    };
    let mut secondary = if present(crate::settings::WALLS)? {
        crate::settings::read::<Walls>(&dir.join(crate::settings::WALLS))
            .filter(Walls::valid)
            .ok_or("unavailable")?
    } else {
        Walls::default()
    };
    secondary.restore_sidecars(dir);
    if !open.valid() || !crate::settings::fits(&dir.join(crate::settings::OPEN_WALLS), &open) {
        return Err("unavailable");
    }
    let mut commit = SwapCommit {
        main,
        secondary,
        open: Some(open),
    };
    let changes = [(&first, second.expected), (&second, first.expected)];
    for (endpoint, replacement) in changes {
        let wall = if endpoint.wall == 1 {
            commit.main.as_mut().ok_or("unavailable")?
        } else if SECONDARY.contains(&endpoint.wall) {
            commit.secondary.0.entry(endpoint.wall).or_default()
        } else {
            return Err("unavailable");
        };
        let index = usize::from(endpoint.slot.checked_sub(1).ok_or("unavailable")?);
        if wall.locks.contains(&endpoint.slot) {
            return Err("locked");
        }
        let slots = wall.slots();
        if slots.sequence().get(index).map(String::as_str) != Some(endpoint.expected) {
            return Err("wait");
        }
        wall.urls[index] = if replacement.is_empty() {
            String::new()
        } else {
            format!("https://www.twitch.tv/{replacement}")
        };
        if let Some(manual) = wall.manual.get_mut(index) {
            manual.clear();
        }
    }
    if !crate::settings::fits(
        &dir.join(crate::settings::WALLS),
        &commit.secondary.compatible(),
    ) || commit.main.as_ref().is_some_and(|main| {
        !crate::settings::fits(&dir.join(crate::settings::WALL), &main.compatible())
    }) {
        return Err("unavailable");
    }
    let state = |number| {
        if number == 1 {
            commit.main.as_ref()
        } else {
            commit.secondary.wall(number)
        }
        .cloned()
        .ok_or("unavailable")
    };
    let updated = [state(first.wall)?, state(second.wall)?];
    let durable = commit
        .publish_and_finish(dir, sync_wall_directory)
        .map_err(|_| "unavailable")?;
    Ok(PublishedSwap {
        walls: updated,
        durable,
    })
}

pub(crate) fn recover_swap(dir: &Path) -> io::Result<()> {
    SwapCommit::recover(dir)
}

pub(crate) fn owns_swap(path: &Path) -> bool {
    path.parent()
        .is_some_and(|dir| matches!(SwapCommit::read(dir), Ok(Some(_))))
}

type Stamp = (std::time::SystemTime, u64);

fn stamp(file: &Path) -> Option<Stamp> {
    let data = file.symlink_metadata().ok()?;
    Some((data.modified().ok()?, data.len()))
}

#[derive(Default)]
pub struct SavedWalls {
    dir: std::path::PathBuf,
    stamp: Option<Stamp>,
    walls: Walls,

}

pub(crate) fn names(dir: &Path) -> BTreeMap<u8, String> {
    let main = Wall::read(dir);
    let walls = Walls::read(dir);
    main.iter()
        .map(|wall| (1, wall))
        .chain(walls.0.iter().map(|(&number, wall)| (number, wall)))
        .filter(|(_, wall)| !wall.name.is_empty())
        .map(|(number, wall)| (number, wall.name.clone()))
        .collect()
}

impl SavedWalls {
    pub(crate) fn rename(&mut self, dir: &Path, number: u8, name: &str) -> io::Result<()> {
        SwapCommit::recover(dir)?;
        self.sync(dir);
        let mut wall = if number == 1 {
            Wall::read(dir)
        } else {
            self.walls.wall(number).cloned()
        }
        .unwrap_or_default();
        wall.name = sanitize_name(name);
        if number == 1 {
            wall.save(dir)
        } else {
            self.save(dir, number, wall, false)
        }
    }

    fn sync(&mut self, dir: &Path) {
        let now = stamp(&dir.join(crate::settings::WALLS));
        if now == self.stamp && dir == self.dir {
            return;
        }
        self.walls = Walls::read(dir);
        self.dir = dir.to_owned();
        self.stamp = now;

    }

    pub(crate) fn save_shared(
        &mut self,
        dir: &Path,
        number: u8,
        mut wall: Wall,
        panels: bool,
        updates: &AudioUpdates,
    ) -> io::Result<Option<ChannelAudio>> {
        SwapCommit::recover(dir)?;
        if panels && updates.is_empty() {
            if number == 1 {
                wall.save_panels(dir)?;
            } else {
                self.save(dir, number, wall, true)?;
            }
            return Ok(None);
        }
        self.sync(dir);
        let mut main = Wall::read(dir);
        let mut audio = self.walls.shared_audio(main.as_ref());
        for (login, update) in updates {
            if let Some(current) = audio.get_mut(login) {
                if update.replace || panels {
                    let muted = current.muted;
                    *current = update.audio.clone();
                    if panels {
                        current.muted = muted;
                    }
                }
            } else {
                if audio.len() == CHANNEL_LIMIT {
                    let unused = audio
                        .keys()
                        .find(|channel| {
                            let url = format!("https://www.twitch.tv/{channel}");
                            !updates.contains_key(*channel)
                                && !std::iter::once(&wall)
                                    .chain(main.iter())
                                    .chain(self.walls.0.values())
                                    .any(|wall| wall.urls.contains(&url))
                        })
                        .cloned();
                    let Some(unused) = unused else { continue };
                    audio.remove(&unused);
                }
                audio.insert(login.clone(), update.audio.clone());
            }
        }

        if number == 1 {
            if panels {
                let mut kept = main.ok_or(io::ErrorKind::InvalidData)?;
                kept.panels(&wall);
                wall = kept;
            } else {
                wall.name = main.map(|saved| saved.name).unwrap_or_default();
            }
            wall.channel_audio = audio.clone();
            wall.save_file(dir, WriteMode::Ordinary)?;
        } else {
            if !audio.is_empty() && main.as_ref().is_none_or(|wall| wall.channel_audio != audio) {
                let main = main.get_or_insert_with(Wall::default);
                main.channel_audio = audio.clone();
                main.save(dir)?;
            }
            wall.name = self
                .walls
                .wall(number)
                .map(|saved| saved.name.clone())
                .unwrap_or_default();
            wall.channel_audio.clear();
            self.save(dir, number, wall, panels)?;
        }
        Ok(updates
            .keys()
            .any(|login| audio.contains_key(login))
            .then_some(audio))
    }

    pub fn save(&mut self, dir: &Path, number: u8, wall: Wall, panels: bool) -> io::Result<()> {
        if !SECONDARY.contains(&number) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        SwapCommit::recover(dir)?;
        self.sync(dir);
        let previous = self.walls.0.get(&number).cloned();
        let next = if panels {
            let mut kept = previous.clone().ok_or(io::ErrorKind::InvalidData)?;
            kept.panels(&wall);
            kept
        } else {
            wall
        };
        if !next.valid() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.walls.0.insert(number, next);
        let stored = self.store(&dir.join(crate::settings::WALLS));
        if stored.is_ok() {
            self.walls.0[&number].store_sidecars(dir, number);
        } else {
            match previous {
                Some(wall) => self.walls.0.insert(number, wall),
                None => self.walls.0.remove(&number),
            };
        }
        stored
    }

    pub fn clear_channel(&mut self, dir: &Path, wall: u8, slot: u8, login: &str) -> io::Result<()> {
        SwapCommit::recover(dir)?;
        self.sync(dir);
        if let Some(mut saved) = self.walls.wall(wall).cloned() {
            if saved.clear_channel(slot, login) {
                self.save(dir, wall, saved, false)?;
            }
        }
        Ok(())
    }

    fn store(&mut self, file: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec(&self.walls.compatible())?;
        if bytes.len() as u64 > crate::settings::size_limit(file) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        crate::settings::write_bytes(file, &bytes)?;
        self.stamp = stamp(file);
        Ok(())
    }
}


