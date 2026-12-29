mod catalog;
mod data;
pub(crate) mod frames;
mod instance;
mod journal;
pub mod package;
mod playlist;
pub(crate) mod social;
mod store;
mod surface;
pub(crate) mod wall;

use crate::{
    account::Bridge,
    locale::{fmt, tr},
};
use package::{Manifest, Package, Permissions};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, LazyLock, OnceLock,
    },
    time::Duration,
};

pub(crate) use catalog::SEQUENCE_FILE;
use instance::{Secret, Services, Shell};
pub(crate) use journal::disk::owned as owns_log;
pub use store::{ADOPTED, FOLDER, STATE};
use tokio::sync::watch;

const STALE: Duration = Duration::from_secs(6);

struct Loaded {
    original_name: String,
    name: String,
    id: String,
    version: String,
    replaced: AtomicBool,
    permissions: Permissions,
    plugin: Result<instance::Handle, String>,
}

impl Loaded {
    fn current(&self, manifest: &Manifest) -> bool {
        self.id == manifest.id
            && self.version == manifest.version
            && !self.replaced.load(Ordering::Acquire)
    }

    fn running(&self) -> Option<&instance::Handle> {
        self.plugin.as_ref().ok().filter(|plugin| !plugin.stopped())
    }
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Scene {
    pub(crate) layout_locked: bool,
    pub(crate) ready: bool,
    pub(crate) load_cycle: u64,
    pub(crate) placement_revision: u64,
    pub(crate) hidden: Vec<String>,
    channels: Vec<String>,
    manual: Vec<String>,
    playing: Vec<String>,
    background: Vec<String>,
    patrol: bool,
    slots: usize,
    places: Vec<Value>,
}

impl Scene {
    fn event(&self) -> Value {
        let mut event = json!({"event":"wall","ready":self.ready,"channels":self.channels,"playing":self.playing,"patrol":self.patrol,
            "manualChannels":self.manual,"backgroundPlaying":self.background});
        if self.placement_revision > 0 {
            event["placementRevision"] = json!(self.placement_revision);
        }
        if !self.places.is_empty() {
            event["slots"] = json!(self.places);
        }
        event
    }
    pub(crate) fn places(
        &mut self,
        wall: u8,
        slots: &[String],
        locks: &std::collections::BTreeSet<u8>,
    ) {
        self.places = slots
            .iter()
            .enumerate()
            .map(|(index, login)| {
                let position = index as u8 + 1;
                let locked = locks.contains(&position);
                json!({"wall":wall,"position":position,"login":login,"locked":locked})
            })
            .collect();
    }
    pub(crate) fn swap_login(&self, slot: usize) -> Result<&str, &'static str> {
        let place = self.places.get(slot - 1).ok_or("unavailable")?;
        if place["locked"] == true {
            return Err("locked");
        }
        place["login"].as_str().ok_or("unavailable")
    }

    pub(crate) fn vacancy(&self, login: &str) -> Result<usize, &'static str> {
        if !self.ready {
            return Err("wait");
        }
        if self.patrol || self.channels.iter().any(|c| c == login) {
            return Err("full");
        }
        self.vacant_position().ok_or("full")
    }

    fn vacant_position(&self) -> Option<usize> {
        self.places
            .iter()
            .position(|slot| slot["login"] == "" && slot["locked"] == false)
            .map(|i| i + 1)
    }

    pub(crate) fn refuses_layout_add(&self) -> bool {
        self.layout_locked && self.vacant_position().is_none()
    }

    pub(crate) fn can_grow(&self) -> bool {
        self.vacant_position().is_some()
            || (!self.layout_locked
                && self.places.len() + self.hidden.len() < crate::wall::SLOTS as usize
                && self.places.iter().any(|slot| slot["locked"] == false))
    }

    pub(crate) fn matches_grow(&self, position: u8, login: &str, visible: &[String]) -> bool {
        let Some(index) = position.checked_sub(1).map(usize::from) else {
            return false;
        };
        if !visible
            .get(index)
            .is_some_and(|candidate| candidate == login)
            || visible.len() < self.places.len()
            || (self.layout_locked && visible.len() != self.places.len())
            || visible
                .iter()
                .filter(|candidate| candidate.as_str() == login)
                .count()
                != 1
        {
            return false;
        }
        self.places.iter().enumerate().all(|(slot, previous)| {
            if slot == index {
                previous["login"] == "" && previous["locked"] == false
            } else {
                previous["login"] == visible[slot]
            }
        })
    }

    pub(crate) fn layout(&mut self, channels: Vec<String>, patrol: bool) {
        if patrol && !self.patrol {
            self.manual.clone_from(&self.channels);
        } else if !patrol {
            self.manual.clear();
        }
        self.channels = channels;
        self.patrol = patrol;
    }

    pub(crate) fn playback(&mut self, playing: Vec<String>, background: Vec<String>) {
        self.playing = playing
            .into_iter()
            .filter(|login| self.channels.contains(login))
            .collect();
        self.background = background
            .into_iter()
            .filter(|login| self.manual.contains(login) && !self.playing.contains(login))
            .collect();
    }

    pub(crate) fn merged<'a>(walls: impl Iterator<Item = &'a Scene>) -> Self {
        fn unique(mut logins: Vec<String>) -> Vec<String> {
            logins.sort_unstable();
            logins.dedup();
            logins
        }
        let mut all = Self::default();
        let mut walls = walls.peekable();
        all.ready = walls.peek().is_some();
        for wall in walls {
            all.ready &= wall.ready;
            all.places.extend_from_slice(&wall.places);
            all.channels.extend_from_slice(&wall.channels);
            all.manual.extend_from_slice(&wall.manual);
            all.playing.extend_from_slice(&wall.playing);
            all.background.extend_from_slice(&wall.background);
            all.patrol |= wall.patrol;
        }
        all.channels = unique(all.channels);
        all.manual = unique(all.manual);
        all.playing = unique(all.playing);
        all.background = unique(all.background);
        all.background.retain(|login| !all.playing.contains(login));
        all
    }

    pub(crate) fn size(&mut self, slots: usize) {
        self.slots = slots;
    }

    pub(crate) fn slots(&self) -> usize {
        self.slots
    }

    pub(crate) fn patrolling(&self) -> bool {
        self.patrol
    }

    pub(crate) fn channels(&self) -> &[String] {
        &self.channels
    }

    pub(crate) fn playing(&self) -> &[String] {
        &self.playing
    }
}

fn account_event(id: &Option<String>) -> Value {
    json!({"event":"account","id":id})
}

struct Runtime {
    catalog: std::sync::Mutex<catalog::Catalog>,
    base: PathBuf,
    loaded: Vec<Loaded>,
    busy: AtomicBool,
    journal: Arc<journal::Journal>,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static PLAYLISTS: LazyLock<Arc<playlist::Switch>> = LazyLock::new(Default::default);

pub async fn clear_logs_for_exit() -> bool {
    match RUNTIME.get() {
        Some(runtime) => runtime.journal.clear(true).await.unwrap_or(false),
        None => true,
    }
}

pub(super) fn plugin_diagnostic(level: crate::app_log::Level, code: &'static str, id: &str) {
    if let Some(log) = crate::app_log::active().filter(|_| package::identifier(id)) {
        log.fields(level, "plugin", code, json!({"plugin":id}));
    }
}

static DRAINED_FOR_EXIT: AtomicBool = AtomicBool::new(false);

struct RestartDrain<'a> {
    plugins: Vec<(&'a str, &'a instance::Handle)>,
}

impl<'a> RestartDrain<'a> {
    fn new(plugins: Vec<(&'a str, &'a instance::Handle)>) -> Self {
        for (_, handle) in &plugins {
            handle.quiesce();
        }
        Self { plugins }
    }

    fn wait(&self, timeout: Duration) -> Vec<&'a str> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let held: Vec<_> = self
                .plugins
                .iter()
                .filter_map(|(id, handle)| handle.restart_held().then_some(*id))
                .collect();
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if held.is_empty() || remaining.is_zero() {
                return held;
            }
            std::thread::sleep(remaining.min(Duration::from_millis(20)));
        }
    }

    fn commit(mut self) {
        DRAINED_FOR_EXIT.store(true, Ordering::Release);
        self.plugins.clear();
    }
}

impl Drop for RestartDrain<'_> {
    fn drop(&mut self) {
        for (_, handle) in &self.plugins {
            handle.resume();
        }
    }
}

fn drain_for_exit(target: &'static str) -> Option<RestartDrain<'static>> {
    let runtime = RUNTIME.get()?;
    if DRAINED_FOR_EXIT.load(Ordering::Acquire) {
        return None;
    }
    let drain = RestartDrain::new(
        runtime
            .loaded
            .iter()
            .filter_map(|item| item.running().map(|handle| (item.id.as_str(), handle)))
            .collect(),
    );
    let held = drain.wait(Duration::from_secs(5));
    if let Some(log) = crate::app_log::active() {
        use crate::app_log::Level;
        let (level, code) = if held.is_empty() {
            (Level::Info, "plugin_quiesce_finished")
        } else {
            (Level::Warn, "plugin_quiesce_timed_out")
        };
        log.event(level, target, code, None);
        for id in held {
            plugin_diagnostic(Level::Warn, "quiesce_held_at_deadline", id);
        }
        log.flush_on_exit();
    }
    runtime.journal.flush();
    Some(drain)
}

pub fn install_with_plugin_drain<T, E>(install: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    #[cfg(windows)]
    let eventsub = tauri::async_runtime::spawn(crate::eventsub::pause_for_update());
    let drain = drain_for_exit("updates");
    #[cfg(windows)]
    let _ = tauri::async_runtime::block_on(eventsub);
    let result = install();
    if cfg!(target_os = "macos") && result.is_ok() {
        if let Some(drain) = drain {
            drain.commit();
        }
    }
    result
}

pub fn restart_with_plugin_drain<T, E>(restart: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    let drain = drain_for_exit("application");
    let result = restart()?;
    if let Some(drain) = drain {
        drain.commit();
    }
    Ok(result)
}

pub fn quiesce_for_exit() {
    if let Some(drain) = drain_for_exit("application") {
        drain.commit();
    }
}

pub fn flush_logs() {
    if let Some(runtime) = RUNTIME.get() {
        for item in &runtime.loaded {
            if item
                .running()
                .is_some_and(|plugin| plugin.report().fault.is_none())
            {
                runtime.journal.record(&item.id, "stopped_on_exit");
                plugin_diagnostic(crate::app_log::Level::Info, "stopped_on_exit", &item.id);
            }
        }
        runtime.journal.flush();
    }
}

pub fn filter() -> Arc<dyn crate::playback::Filter> {
    PLAYLISTS.clone()
}

pub type Values = BTreeMap<String, Map<String, Value>>;
type Stored = Values;

fn portable_entry(id: &str, entries: &Map<String, Value>) -> bool {
    package::identifier(id)
        && entries.len() <= 32
        && entries.iter().all(|(key, value)| {
            package::key(key)
                && match value {
                    Value::Bool(_) => true,
                    Value::Number(number) => number.is_i64(),
                    Value::String(text) => package::plain(text, 2000, false),
                    Value::Array(a) => {
                        a.len() <= 100
                            && a.iter().all(|v| {
                                v.as_str().is_some_and(crate::chat::valid_login)
                                    || v.as_object().is_some_and(|o| {
                                        o.len() <= 6
                                            && o.iter().all(|(k, x)| {
                                                package::key(k)
                                                    && (x.is_i64()
                                                        || x.as_str().is_some_and(|s| {
                                                            package::plain(s, 500, false)
                                                        }))
                                            })
                                    })
                            })
                    }
                    _ => false,
                }
        })
}

pub fn portable_values(values: &Values) -> bool {
    values.len() <= 64
        && values
            .iter()
            .all(|(id, entries)| portable_entry(id, entries))
}

fn travels(manifest: &Manifest, key: &str, value: &Value) -> bool {
    manifest
        .settings
        .iter()
        .any(|setting| setting.key == key && !setting.local() && setting.accepts(value))
}

pub fn portable(base: &Path, dir: &Path) -> Values {
    let stored = stored(dir);
    store::list(base)
        .into_iter()
        .filter_map(|item| {
            let entries: Map<String, Value> = stored
                .get(&item.manifest.id)?
                .iter()
                .filter(|(key, value)| travels(&item.manifest, key, value))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            (!entries.is_empty() && portable_entry(&item.manifest.id, &entries))
                .then_some((item.manifest.id, entries))
        })
        .take(64)
        .collect()
}

pub fn restored(base: &Path, dir: &Path, incoming: &Values) -> Values {
    let installed = store::list(base);
    let mut merged = stored(dir);
    for (id, entries) in incoming {
        let manifest = installed
            .iter()
            .find(|item| item.manifest.id == *id)
            .map(|item| &item.manifest);
        let target = merged.entry(id.clone()).or_default();
        for (key, value) in entries {
            if manifest.is_none_or(|manifest| travels(manifest, key, value)) {
                target.insert(key.clone(), value.clone());
            }
        }
    }
    merged
}

pub fn owned(file: &Path) -> bool {
    crate::settings::read::<Stored>(file)
        .is_some_and(|stored| stored.keys().all(|id| package::identifier(id)))
}

fn stored(dir: &Path) -> Stored {
    crate::settings::read(&dir.join(crate::settings::PLUGINS)).unwrap_or_default()
}

fn selected(setting: &package::Setting, row: &Value, values: &Map<String, Value>) -> bool {
    setting.columns.iter().all(|c| match &c.field {
        package::Field::Channel { source, all, .. } => {
            (*all && row[&c.key] == "*")
                || values
                    .get(source)
                    .and_then(Value::as_array)
                    .is_some_and(|a| a.contains(&row[&c.key]))
        }
        _ => true,
    })
}
fn values(
    stored: &Stored,
    manifest: &Manifest,
    catalog: &BTreeMap<String, String>,
) -> Map<String, Value> {
    let saved = stored.get(&manifest.id);
    let mut result: Map<String, Value> = manifest
        .settings
        .iter()
        .map(|setting| {
            let translated = (setting.kind == package::Kind::Text)
                .then(|| setting.default.as_str().and_then(|text| catalog.get(text)))
                .flatten()
                .map(|text| Value::from(text.as_str()))
                .filter(|value| setting.accepts(value));
            let value = saved
                .and_then(|saved| saved.get(&setting.key))
                .filter(|value| setting.accepts(value))
                .cloned()
                .or(translated)
                .unwrap_or_else(|| setting.default.clone());
            (setting.key.clone(), value)
        })
        .collect();
    for setting in manifest
        .settings
        .iter()
        .filter(|s| s.kind == package::Kind::Rules)
    {
        if let Some(mut rows) = result.remove(&setting.key) {
            if let Some(items) = rows.as_array_mut() {
                items.retain(|row| selected(setting, row, &result));
            }
            result.insert(setting.key.clone(), rows);
        }
    }
    result
}

fn waits(manifest: &Manifest) -> Option<String> {
    manifest.unmet(package::APP).map(|needed| {
        fmt(
            "This plugin needs CasterWall {} or later, and this is CasterWall {}. Update CasterWall under Settings → About to start it.",
            &[&needed, &package::APP],
        )
    })
}

fn settings_event(values: Map<String, Value>) -> Value {
    json!({"event":"settings","values":values})
}

fn load(
    base: &Path,
    dir: &Path,
    services: &Services,
    account: &Option<String>,
    scene: &Scene,
) -> Vec<Loaded> {
    let locale = crate::locale::current().tag();
    let stored = stored(dir);
    store::list(base)
        .into_iter()
        .filter(|item| item.enabled)
        .inspect(|item| {
            services
                .journal
                .register(&item.manifest.id, &item.manifest.version);
        })
        .map(|item| Loaded {
            original_name: item.manifest.name.clone(),
            name: localized(
                &store::catalog(base, &item.manifest.id, locale),
                &item.manifest.name,
            ),
            plugin: waits(&item.manifest)
                .map_or(Ok(()), |reason| {
                    services
                        .journal
                        .event(&item.manifest.id, "app_outdated", &reason);
                    Err(reason)
                })
                .and_then(|()| {
                    store::module(base, &item.manifest.id).map_err(|_| {
                        let reason = tr("The plugin program could not be read.");
                        services
                            .journal
                            .event(&item.manifest.id, "module_unreadable", reason);
                        reason.to_owned()
                    })
                })
                .map(|module| {
                    services.journal.event(
                        &item.manifest.id,
                        "started",
                        &fmt("Started version {}.", &[&item.manifest.version]),
                    );
                    let permissions = &item.manifest.permissions;
                    let plugin = instance::start(
                        &item.manifest.id,
                        module,
                        permissions.clone(),
                        locale,
                        services.clone(),
                    );
                    let catalog = store::catalog(base, &item.manifest.id, locale);
                    plugin.send(settings_event(values(&stored, &item.manifest, &catalog)));
                    if permissions.account {
                        plugin.send(account_event(account));
                    }
                    if permissions.wall {
                        plugin.send(scene.event());
                    }
                    plugin
                }),
            permissions: item.manifest.permissions,
            id: item.manifest.id,
            version: item.manifest.version,
            replaced: AtomicBool::new(false),
        })
        .collect()
}

fn own(base: &Path, dir: &Path, id: &str, key: &str, value: Value) -> Result<(), &'static str> {
    use std::io::ErrorKind::{FileTooLarge, InvalidInput};
    change(base, dir, &[], id, key, value, true).map_err(|error| match error.kind() {
        InvalidInput => "request",
        FileTooLarge => "size",
        _ => "unavailable",
    })
}

struct Desk {
    bridge: Bridge,
    refresh: Arc<AtomicBool>,
}

impl Shell for Desk {
    fn page(&self, script: String) {
        self.bridge.script(script);
    }

    fn walls(&self, script: String) {
        self.bridge.broadcast_walls(script);
    }

    fn bridge(&self) -> Option<&Bridge> {
        Some(&self.bridge)
    }
    fn command(&self, command: Value) -> Result<(), &'static str> {
        self.bridge.wall_command(command)
    }

    fn changed(&self) {
        if self.refresh.swap(true, Ordering::AcqRel) {
            return;
        }
        let (bridge, refresh) = (self.bridge.clone(), self.refresh.clone());
        tauri::async_runtime::spawn(async move {
            use tauri::Manager;
            tokio::time::sleep(Duration::from_millis(250)).await;
            refresh.store(false, Ordering::Release);
            if let (Some(runtime), Some(_)) = (RUNTIME.get(), bridge.app().get_window("settings")) {
                let mut detail = detail(&bridge, runtime, None);
                detail["refresh"] = true.into();
                show(&bridge, &detail);
            }
        });
    }

    fn secret(&self, id: &str, action: Secret) -> Result<Option<String>, &'static str> {
        let vault = self.bridge.vault().ok_or("unavailable")?;
        let outcome = match action {
            Secret::Read => vault.read_extension(id),
            Secret::Write(value) => vault
                .write_extension(id, value, || self.bridge.user().borrow().is_some())
                .map(|()| None),
            Secret::Clear => vault.clear_extension(id).map(|()| None),
        };
        outcome.map_err(|_| "unavailable")
    }

    fn set(&self, id: &str, key: &str, value: Value) -> Result<(), &'static str> {
        let dir = self.bridge.writable_dir().ok_or("unavailable")?;
        own(self.bridge.default_dir(), &dir, id, key, value)
    }

    fn store(&self, id: &str, key: &str, value: &Value) -> Result<(), &'static str> {
        let dir = self.bridge.writable_dir().ok_or("unavailable")?;
        data::store(&dir, id, key, value)
    }

    fn load(&self, id: &str, key: &str) -> Value {
        data::load(&self.bridge.location(), id, key)
    }

    fn open(&self, url: &str) -> bool {
        crate::oauth::open_browser(url).is_ok()
    }
}

pub fn start(bridge: &Bridge) {
    let services = Services {
        playlists: Some(PLAYLISTS.clone()),
        shell: Some(Arc::new(Desk {
            bridge: bridge.clone(),
            refresh: Default::default(),
        })),
        journal: Arc::new(journal::Journal::open(bridge.location())),
    };
    let (mut user, mut scenes) = (bridge.user(), bridge.scenes());
    let account = user.borrow_and_update().clone();
    let scene = scenes.borrow_and_update().clone();
    let (base, dir) = (bridge.default_dir(), bridge.location());
    let _ = store::adopt(base, bridge.base());
    let runtime = RUNTIME.get_or_init(|| Runtime {
        catalog: Default::default(),
        base: base.to_owned(),
        loaded: load(base, &dir, &services, &account, &scene),
        busy: AtomicBool::new(false),
        journal: services.journal.clone(),
    });
    catalog::check(bridge, runtime);
    if let (Some(log), Some(runtime)) = (crate::app_log::active(), RUNTIME.get()) {
        for item in store::list(base) {
            let manifest = item.manifest;
            let running = runtime
                .loaded
                .iter()
                .find(|plugin| plugin.current(&manifest));
            let state = match (item.enabled, running.and_then(Loaded::running)) {
                (false, _) => "disabled",
                (true, Some(handle)) if handle.report().fault.is_none() => "running",
                (true, _) => "unavailable",
            };
            log.fields(
                crate::app_log::Level::Info,
                "plugin",
                "startup_inventory",
                json!({"plugin":manifest.id,"version":manifest.version,"state":state}),
            );
        }
    }
    tauri::async_runtime::spawn(async move {
        while user.changed().await.is_ok() {
            let id = user.borrow_and_update().clone();
            announce(|permissions| permissions.account, &account_event(&id));
        }
    });
    tauri::async_runtime::spawn(follow(scenes, scene, STALE, |scene| {
        announce(|permissions| permissions.wall, &scene.event())
    }));
}

async fn follow(
    mut samples: watch::Receiver<Scene>,
    mut current: Scene,
    expiry: Duration,
    mut report: impl FnMut(&Scene),
) {
    loop {
        let next = tokio::select! {
            biased;
            changed = samples.changed() => {
                if changed.is_err() {
                    return;
                }
                samples.borrow_and_update().clone()
            }
            _ = tokio::time::sleep(expiry), if !current.playing.is_empty() || !current.background.is_empty() => {
                let mut expired = current.clone();
                expired.playback(Vec::new(), Vec::new());
                expired
            },
        };
        if current != next {
            report(&next);
            current = next;
        }
    }
}

fn announce(wanted: impl Fn(&Permissions) -> bool, event: &Value) {
    let loaded = RUNTIME.get().map_or(&[][..], |runtime| &runtime.loaded);
    for running in loaded.iter().filter(|running| wanted(&running.permissions)) {
        if let Some(plugin) = running.running() {
            plugin.send(event.clone());
        }
    }
}

pub fn marks() -> Vec<String> {
    let loaded = RUNTIME.get().map_or(&[][..], |runtime| &runtime.loaded);
    loaded
        .iter()
        .filter_map(|running| running.running()?.tiles())
        .map(|tiles| surface::script(surface::TILES, &tiles))
        .collect()
}

pub fn sync(bridge: &Bridge) {
    for script in marks() {
        bridge.script(script);
    }
}

pub(crate) fn placed(id: &str, wall: u8, position: u8, login: &str) {
    placement_event(
        id,
        json!({"event":"placed","wall":wall,"position":position,"login":login}),
    );
}

pub(crate) fn grow_placed(id: &str, wall: u8, position: u8, login: &str, revision: u64) {
    placement_event(
        id,
        json!({"event":"placed","wall":wall,"position":position,"login":login,"placementRevision":revision}),
    );
}

pub(crate) fn grow_refused(id: &str, login: &str, retry: bool) {
    placement_event(
        id,
        json!({"event":"grow_refused","login":login,"retry":retry}),
    );
}

fn placement_event(id: &str, event: Value) {
    if let Some(plugin) = RUNTIME
        .get()
        .and_then(|rt| rt.loaded.iter().find(|p| p.id == id && p.permissions.wall))
        .and_then(Loaded::running)
    {
        plugin.send(event);
    }
}
pub fn press(id: &str, login: &str) {
    let loaded = RUNTIME.get().map_or(&[][..], |runtime| &runtime.loaded);
    if let Some(plugin) = loaded
        .iter()
        .find(|running| running.id == id)
        .and_then(Loaded::running)
    {
        plugin.press(login);
    }
}

pub fn credentialed() -> Vec<String> {
    let Some(runtime) = RUNTIME.get() else {
        return Vec::new();
    };
    let mut known: Vec<String> = store::list(&runtime.base)
        .into_iter()
        .map(|item| item.manifest.id)
        .chain(runtime.loaded.iter().map(|running| running.id.clone()))
        .collect();
    known.sort_unstable();
    known.dedup();
    known
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    List,
    Add {},
    Download {
        id: String,
        version: String,
        installed: Option<String>,
    },
    Confirm {
        token: String,
    },
    Cancel {
        token: String,
    },
    Enable {
        id: String,
        on: bool,
    },
    Remove {
        id: String,
    },
    Set {
        id: String,
        key: String,
        value: Value,
    },
    Press {
        id: String,
        button: String,
    },
    Clear,
    OpenLogs,
    OpenHelp {
        id: String,
        index: usize,
    },
    Restart,
}

fn localized(catalog: &BTreeMap<String, String>, text: &str) -> String {
    catalog.get(text).map_or(text, String::as_str).to_owned()
}

fn describe(manifest: &Manifest, catalog: &BTreeMap<String, String>) -> Value {
    json!({
        "id": manifest.id,
        "name": localized(catalog, &manifest.name),
        "version": manifest.version,
        "author": manifest.author,
        "requires": manifest.requires,
        "description": localized(catalog, &manifest.description),
        "notice": localized(catalog, &manifest.notice),
        "privacy": localized(catalog, &manifest.privacy),
        "permissions": manifest.permissions.summary(),
    })
}

fn settings_help(manifest: &Manifest, catalog: &BTreeMap<String, String>) -> Value {
    let text = |source: &str, limit| {
        catalog
            .get(source)
            .filter(|value| !value.trim().is_empty() && package::plain(value, limit, false))
            .map_or(source.to_owned(), |value| value.to_owned())
    };
    manifest.help.as_ref().map_or(Value::Null, |help| {
        json!({
            "steps": help.steps.iter().map(|step| text(step, 200)).collect::<Vec<_>>(),
            "links": help.links.iter().enumerate().filter_map(|(index, link)| {
                let destination = link.destination()?;
                Some(json!({
                    "index": index,
                    "label": text(&link.label, 64),
                    "domain": destination.host_str()?,
                }))
            }).collect::<Vec<_>>(),
        })
    })
}

fn open_help(base: &Path, id: &str, index: usize, open: impl FnOnce(&str) -> bool) -> bool {
    store::list(base)
        .into_iter()
        .find(|item| item.manifest.id == id && waits(&item.manifest).is_none())
        .and_then(|item| item.manifest.help)
        .and_then(|help| help.links.get(index)?.destination())
        .is_some_and(|url| open(url.as_str()))
}

fn controls(manifest: &Manifest, catalog: &BTreeMap<String, String>, stored: &Stored) -> Value {
    let values = values(stored, manifest, catalog);
    manifest
        .settings
        .iter()
        .filter(|setting| !setting.hidden)
        .map(|setting| {
            let hidden = stored
                .get(&manifest.id)
                .and_then(|v| v.get(&setting.key))
                .filter(|v| setting.kind == package::Kind::Rules && setting.accepts(v))
                .and_then(Value::as_array)
                .map_or(0, |a| {
                    a.len()
                        .saturating_sub(values[&setting.key].as_array().map_or(0, Vec::len))
                });
            json!({
                "key": setting.key,
                "label": localized(catalog, &setting.label),
                "type": setting.kind,
                "value": values[&setting.key],
                "hint": localized(catalog, &setting.hint),
                "unit": localized(catalog, &setting.unit),
                "hiddenRows": hidden,
                "min": setting.min,
                "max": setting.max,
                "presentation": setting.presentation,
                "columns": setting.columns.iter().map(|column| {
                    let mut field = json!(column);
                    field["label"] = localized(catalog, &column.label).into();
                    if let Some(unit) = field["unit"].as_str() {
                        field["unit"] = localized(catalog, unit).into();
                    }
                    field
                }).collect::<Vec<_>>(),
                "options": setting.options.iter().map(|option| json!({
                    "value": option.value,
                    "label": localized(catalog, &option.label),
                })).collect::<Vec<_>>(),
            })
        })
        .collect()
}

fn snapshot(base: &Path, dir: &Path, loaded: &[Loaded], message: Option<String>) -> Value {
    let tag = crate::locale::current().tag();
    let installed = store::list(base);
    let stored = stored(dir);
    let live = |running: &&Loaded| {
        running
            .plugin
            .as_ref()
            .map_or(true, |plugin| !plugin.stopped())
    };
    let mut restart = loaded
        .iter()
        .filter(live)
        .any(|running| !installed.iter().any(|item| item.manifest.id == running.id));
    let items: Vec<Value> = installed
        .iter()
        .map(|item| {
            let manifest = &item.manifest;
            let running = loaded
                .iter()
                .filter(live)
                .find(|running| running.id == manifest.id);
            let current = running.is_some_and(|running| running.current(manifest));
            let catalog = store::catalog(base, &manifest.id, tag);
            let mut entry = describe(manifest, &catalog);
            entry["packageSha256"] = json!(store::package_sha256(base, &manifest.id));
            let mut panel = json!([]);
            let (state, status, error) = match (running, waits(manifest)) {
                (_, Some(reason)) if item.enabled => ("outdated", String::new(), reason),
                (Some(running), _) if current && item.enabled => match &running.plugin {
                    Ok(plugin) => {
                        let report = plugin.report();
                        match report.fault {
                            Some(error) => ("failed", String::new(), error),
                            None => {
                                if report.panel.is_array() {
                                    panel = report.panel;
                                }
                                ("running", report.status, String::new())
                            }
                        }
                    }
                    Err(error) => ("failed", String::new(), error.clone()),
                },
                (None, _) | (_, Some(_)) if !item.enabled => ("off", String::new(), String::new()),
                _ => ("restart", String::new(), String::new()),
            };
            restart |= state == "restart";
            entry["enabled"] = item.enabled.into();
            entry["state"] = state.into();
            entry["status"] = if manifest.permissions.frame.is_some() {
                localized(&catalog, &status).into()
            } else {
                status.into()
            };
            entry["error"] = error.into();
            entry["panel"] = panel;
            entry["help"] = settings_help(manifest, &catalog);
            entry["settings"] = controls(manifest, &catalog, &stored);
            entry
        })
        .collect();
    json!({"items": items, "restart": restart, "message": message})
}

fn show(bridge: &Bridge, detail: &Value) {
    bridge.preferences_script(format!(
        "window.dispatchEvent(new CustomEvent('cw-plugins',{{detail:{detail}}}))"
    ));
}

fn detail(bridge: &Bridge, runtime: &Runtime, message: Option<String>) -> Value {
    let mut detail = snapshot(&runtime.base, &bridge.location(), &runtime.loaded, message);
    runtime.catalog.lock().unwrap().describe(&mut detail);
    detail["log"] = json!(runtime.journal.lines());
    detail
}

fn publish(bridge: &Bridge, runtime: &Runtime, message: Option<String>) {
    show(bridge, &detail(bridge, runtime, message));
}

fn age(package: &Package, installed: &str) -> std::cmp::Ordering {
    package::release(&package.manifest.version).cmp(&package::release(installed))
}

fn prompt(package: &Package, replaces: Option<&str>) -> Value {
    let manifest = &package.manifest;
    let catalog = package
        .catalogs
        .get(crate::locale::current().tag())
        .and_then(|data| package::dictionary(data))
        .unwrap_or_default();
    let mut preview = describe(manifest, &catalog);
    preview["packageSha256"] = json!(package.sha256);
    if let Some(installed) = replaces {
        preview["replacement"] = match age(package, installed) {
            std::cmp::Ordering::Greater => fmt("Updates the installed version {}.", &[&installed]),
            std::cmp::Ordering::Equal => fmt("Replaces the installed version {}.", &[&installed]),
            std::cmp::Ordering::Less => fmt("This file is older than the installed version {}. Settings and data saved by the newer version are kept and may not suit the older one.", &[&installed]),
        }.into();
    }
    preview
}

enum ReviewKind {
    File,
    Install,
    Update {
        installed: String,
        additions: Permissions,
    },
}

struct Review {
    kind: ReviewKind,
    token: String,
    package: Option<Package>,
    expires: std::time::Instant,
}

thread_local! {
    static REVIEW: std::cell::RefCell<Option<Review>> = const { std::cell::RefCell::new(None) };
}

pub fn discard_review() {
    REVIEW.with_borrow_mut(Option::take);
}

fn reviewing() -> bool {
    REVIEW.with_borrow_mut(|slot| {
        if slot.as_ref().is_some_and(|review| {
            review.package.is_some() && std::time::Instant::now() >= review.expires
        }) {
            slot.take();
        }
        slot.is_some()
    })
}

fn decide(token: &str, confirm: bool) -> Option<(Package, ReviewKind)> {
    REVIEW.with_borrow_mut(|slot| {
        let review = slot.as_ref()?;
        if review.token != token || review.package.is_none() {
            return None;
        }
        let review = slot.take()?;
        if confirm && std::time::Instant::now() < review.expires {
            Some((review.package?, review.kind))
        } else {
            None
        }
    })
}

async fn pick(bridge: &Bridge) -> Option<Result<Package, package::Fault>> {
    use tauri::Manager;
    let window = bridge.app().get_window("settings")?;
    let file = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .add_filter(tr("CasterWall plugin"), &["cwplugin"])
        .pick_file()
        .await?;
    let path = file.path().to_owned();
    tokio::task::spawn_blocking(move || {
        let size = std::fs::metadata(&path)
            .map_err(|_| package::Fault::Archive)?
            .len();
        if size > package::PACKAGE_LIMIT {
            return Err(package::Fault::Size);
        }
        Package::read(&std::fs::read(&path).map_err(|_| package::Fault::Archive)?)
    })
    .await
    .ok()
}

fn review_token(bridge: &Bridge, runtime: &Runtime) -> Option<String> {
    if runtime.busy.load(Ordering::Acquire)
        || reviewing()
        || runtime.catalog.lock().unwrap().downloading()
    {
        return None;
    }
    let Ok(token) = crate::oauth::random() else {
        publish(
            bridge,
            runtime,
            Some(tr("Could not start plugin review.").into()),
        );
        return None;
    };
    REVIEW.set(Some(Review {
        token: token.clone(),
        package: None,
        kind: ReviewKind::File,
        expires: std::time::Instant::now(),
    }));
    Some(token)
}

fn download(
    bridge: &Bridge,
    runtime: &'static Runtime,
    id: String,
    version: String,
    installed: Option<String>,
) {
    let Some(token) = review_token(bridge, runtime) else {
        return;
    };
    let current = store::list(&runtime.base)
        .into_iter()
        .find(|item| item.manifest.id == id)
        .map(|item| item.manifest.version);
    let offer = if current == installed {
        runtime
            .catalog
            .lock()
            .unwrap()
            .begin(&id, &version, current.as_deref())
    } else {
        None
    };
    let Some(offer) = offer else {
        discard_review();
        publish(
            bridge,
            runtime,
            Some(tr("The installed plugin changed. Try again.").into()),
        );
        return;
    };
    publish(bridge, runtime, None);
    let ui = bridge.clone();
    tauri::async_runtime::spawn(async move {
        let result = offer.download().await;
        let app = ui.app().clone();
        let _ = app.run_on_main_thread(move || {
            let current =
                REVIEW.with_borrow(|slot| slot.as_ref().is_some_and(|r| r.token == token));
            if current {
                discard_review();
            }
            let result = match (result, installed) {
                (Err(error), _) => Some(Err(error)),
                (Ok(package), _) if !runtime.catalog.lock().unwrap().permits(&package) => {
                    Some(Err(catalog::Failure::Changed))
                }
                (Ok(package), Some(installed)) => match catalog::replace(
                    &runtime.base,
                    &runtime.loaded,
                    &package,
                    &installed,
                    None,
                ) {
                    Ok(Some(additions)) => {
                        if current {
                            review_package(
                                &ui,
                                runtime,
                                token,
                                package,
                                ReviewKind::Update {
                                    installed,
                                    additions,
                                },
                            );
                        }
                        None
                    }
                    Ok(None) => Some(Ok(())),
                    Err(error) => Some(Err(error)),
                },
                (Ok(package), None) => {
                    if current {
                        review_package(&ui, runtime, token, package, ReviewKind::Install);
                    }
                    None
                }
            };
            runtime.catalog.lock().unwrap().finish(runtime, id, result);
            publish(&ui, runtime, None);
        });
    });
}

fn add(bridge: &Bridge, runtime: &'static Runtime) {
    let Some(token) = review_token(bridge, runtime) else {
        return;
    };
    let ui = bridge.clone();
    tauri::async_runtime::spawn(async move {
        let result = pick(&ui).await;
        let app = ui.app().clone();
        let _ = app.run_on_main_thread(move || {
            if !REVIEW.with_borrow(|slot| slot.as_ref().is_some_and(|review| review.token == token))
            {
                return;
            }
            let package = match result {
                Some(Ok(package)) => package,
                other => {
                    discard_review();
                    publish(
                        &ui,
                        runtime,
                        other.and_then(Result::err).map(|fault| fault.message()),
                    );
                    return;
                }
            };
            review_package(&ui, runtime, token, package, ReviewKind::File);
        });
    });
}

fn review_package(
    ui: &Bridge,
    runtime: &Runtime,
    token: String,
    package: Package,
    kind: ReviewKind,
) {
    let previous = store::list(&runtime.base)
        .into_iter()
        .find(|item| item.manifest.id == package.manifest.id);
    let mut preview = prompt(
        &package,
        previous.as_ref().map(|item| item.manifest.version.as_str()),
    );
    if let ReviewKind::Update { additions, .. } = &kind {
        preview["permissions"] = json!(additions.summary());
        preview["additionalPermissions"] = true.into();
    }
    preview["token"] = json!(token);
    REVIEW.set(Some(Review {
        token,
        package: Some(package),
        kind,
        expires: std::time::Instant::now() + Duration::from_secs(600),
    }));
    ui.preferences_script(format!(
        "window.dispatchEvent(new CustomEvent('cw-plugin-review',{{detail:{preview}}}))"
    ));
}

fn mark_replaced(loaded: &[Loaded], package: &Package) {
    if let Some(previous) = loaded.iter().find(|item| item.id == package.manifest.id) {
        previous.replaced.store(true, Ordering::Release);
    }
}

fn finish_add(base: &Path, loaded: &[Loaded], package: &Package) -> String {
    match store::install(base, package) {
        Ok(()) => {
            mark_replaced(loaded, package);
            tr("Plugin added.").into()
        }
        Err(_) => tr("Could not add the plugin. Check the folder and write permissions.").into(),
    }
}

fn merge_rules(
    setting: &package::Setting,
    changed: &Map<String, Value>,
    value: Value,
) -> Option<Value> {
    let mut visible = value.as_array()?.iter();
    if visible.clone().any(|row| !selected(setting, row, changed)) {
        return None;
    }
    let mut rows = Vec::new();
    if let Some(saved) = changed
        .get(&setting.key)
        .filter(|v| setting.accepts(v))
        .and_then(Value::as_array)
    {
        for row in saved {
            if !selected(setting, row, changed) {
                rows.push(row.clone());
            } else if let Some(next) = visible.next() {
                rows.push(next.clone());
            }
        }
    }
    rows.extend(visible.cloned());
    let merged = Value::Array(rows);
    setting.accepts(&merged).then_some(merged)
}

fn change(
    base: &Path,
    dir: &Path,
    loaded: &[Loaded],
    id: &str,
    key: &str,
    value: Value,
    hidden: bool,
) -> std::io::Result<()> {
    let invalid = || std::io::Error::from(std::io::ErrorKind::InvalidInput);
    let item = store::list(base)
        .into_iter()
        .find(|item| item.manifest.id == id)
        .ok_or_else(invalid)?;
    let setting = item
        .manifest
        .settings
        .iter()
        .find(|setting| setting.key == key && setting.hidden == hidden)
        .filter(|setting| setting.accepts(&value))
        .ok_or_else(invalid)?;
    let mut stored = stored(dir);
    let changed = stored.entry(id.to_owned()).or_default();
    let value = if setting.kind == package::Kind::Rules {
        merge_rules(setting, changed, value).ok_or_else(invalid)?
    } else {
        value
    };
    let different = changed.get(&setting.key) != Some(&value);
    changed.insert(setting.key.clone(), value);
    let file = dir.join(crate::settings::PLUGINS);
    if !crate::settings::fits(&file, &stored) {
        return Err(std::io::ErrorKind::FileTooLarge.into());
    }
    crate::settings::write(&file, &stored)?;
    if different {
        if let Some(log) = crate::app_log::active() {
            log.fields(
                crate::app_log::Level::Info,
                "plugin_settings",
                "changed",
                json!({"plugin":id,"key":setting.key,"old":"[redacted]","new":"[redacted]",
                    "source":if hidden {"plugin"} else {"settings_page"}}),
            );
        }
    }
    if let Some(plugin) = loaded
        .iter()
        .find(|running| running.current(&item.manifest))
        .and_then(Loaded::running)
    {
        let catalog = store::catalog(base, id, crate::locale::current().tag());
        plugin.send(settings_event(values(&stored, &item.manifest, &catalog)));
    }
    Ok(())
}

fn remove(bridge: &Bridge, runtime: &Runtime, id: &str) -> Result<(), String> {
    let failed = || tr("Could not save the plugin list.").to_owned();
    let installed = store::list(&runtime.base)
        .into_iter()
        .find(|item| item.manifest.id == id)
        .ok_or_else(failed)?;
    let loaded = runtime.loaded.iter().find(|running| running.id == id);
    let vault = bridge.vault();
    let keeps = installed.manifest.permissions.secrets
        || loaded.is_some_and(|running| running.permissions.secrets);
    if keeps && vault.is_none() {
        return Err(tr(crate::vault::UNAVAILABLE).to_owned());
    }
    if let Some(plugin) = loaded.and_then(Loaded::running) {
        plugin.stop();
        if loaded.is_some_and(|p| p.permissions.frame.is_some()) {
            frames::clear(bridge, id);
        }
        plugin_diagnostic(crate::app_log::Level::Info, "stopped_for_removal", id);
        bridge.broadcast_walls(surface::cleared(id));
        runtime.journal.event(
            id,
            "stopped_for_removal",
            tr("Stopped because the plugin is being removed."),
        );
    }
    if let Some(vault) = vault {
        vault.clear_extension(id).map_err(str::to_owned)?;
        if keeps {
            runtime
                .journal
                .record(id, "credentials_cleared_for_removal");
        }
    }
    let dir = bridge.writable_dir().ok_or_else(failed)?;
    data::forget(&dir, id).map_err(|_| failed())?;
    store::remove(&runtime.base, id).map_err(|_| failed())
}

pub fn handle(bridge: &Bridge, request: Value) {
    let (Some(runtime), Ok(request)) = (RUNTIME.get(), serde_json::from_value::<Request>(request))
    else {
        return;
    };
    let failed = || Some(tr("Could not save the plugin list.").to_owned());
    match request {
        Request::List => {
            publish(bridge, runtime, None);
            catalog::check(bridge, runtime);
        }
        Request::Enable { id, on } => {
            let before = store::list(&runtime.base)
                .into_iter()
                .find(|item| item.manifest.id == id)
                .map(|item| item.enabled);
            let message = match store::enable(&runtime.base, &id, on) {
                Ok(()) => {
                    if !on {
                        if let Some(handle) = runtime
                            .loaded
                            .iter()
                            .find(|p| p.id == id && p.permissions.frame.is_some())
                            .and_then(Loaded::running)
                        {
                            handle.stop();
                            frames::clear(bridge, &id);
                            bridge.broadcast_walls(surface::cleared(&id));
                        }
                    }
                    if let Some((log, old)) = crate::app_log::active()
                        .zip(before)
                        .filter(|(_, old)| *old != on)
                    {
                        log.fields(crate::app_log::Level::Info, "plugin_settings", "changed",
                            json!({"plugin":id,"key":"enabled","old":old,"new":on,"source":"settings_page"}));
                    }
                    None
                }
                Err(_) => failed(),
            };
            publish(bridge, runtime, message);
        }
        Request::Remove { id } => {
            let message = remove(bridge, runtime, &id).err();
            if message.is_none() {
                runtime.catalog.lock().unwrap().clear_result(&id);
            }
            publish(bridge, runtime, message);
        }
        Request::Set { id, key, value } => {
            let message = match bridge.writable_dir() {
                Some(dir) => change(
                    &runtime.base,
                    &dir,
                    &runtime.loaded,
                    &id,
                    &key,
                    value,
                    false,
                )
                .err()
                .map(|_| tr("Could not save the plugin setting.").to_owned()),
                None => Some(tr("Could not save the plugin setting.").to_owned()),
            };
            publish(bridge, runtime, message);
        }
        Request::Press { id, button } => {
            if let Some(plugin) = runtime
                .loaded
                .iter()
                .find(|running| running.id == id)
                .and_then(Loaded::running)
            {
                plugin.action(&button);
            }
        }
        Request::OpenHelp { id, index } => {
            let opened = open_help(&runtime.base, &id, index, |url| {
                crate::oauth::open_browser(url).is_ok()
            });
            if let Some(log) = crate::app_log::active() {
                use crate::app_log::Level;
                let (level, code) = if opened {
                    (Level::Info, "help_opened")
                } else {
                    (Level::Warn, "help_open_failed")
                };
                log.fields(level, "plugin", code, json!({}));
            }
            if !opened {
                publish(
                    bridge,
                    runtime,
                    Some(tr("Could not open the plugin help link.").into()),
                );
            }
        }
        Request::Clear | Request::OpenLogs => {
            let clear = matches!(request, Request::Clear);
            let result = if clear {
                runtime.journal.clear(false)
            } else {
                runtime.journal.show_folder()
            };
            let ui = bridge.clone();
            tauri::async_runtime::spawn(async move {
                let message = match (clear, result.await) {
                    (true, Ok(true)) => Some(tr("Cleared plugin logs.")),
                    (true, _) => Some(tr("Could not clear all saved plugin logs.")),
                    (false, Ok(true)) => None,
                    (false, _) => Some(tr("Could not open the log folder.")),
                };
                publish(&ui, runtime, message.map(str::to_owned));
            });
        }
        Request::Restart => {
            if reviewing() || runtime.catalog.lock().unwrap().downloading() {
                return;
            }
            if runtime.busy.swap(true, Ordering::AcqRel) {
                return;
            }
            if let Err(message) = bridge.restart_for_plugins() {
                runtime.busy.store(false, Ordering::Release);
                publish(bridge, runtime, Some(message.to_owned()));
            }
        }
        Request::Add {} => add(bridge, runtime),
        Request::Download {
            id,
            version,
            installed,
        } => download(bridge, runtime, id, version, installed),
        Request::Cancel { token } => {
            decide(&token, false);
        }
        Request::Confirm { token } => {
            let message = match decide(&token, true) {
                Some((
                    package,
                    ReviewKind::Update {
                        installed,
                        additions,
                    },
                )) => {
                    let mut catalog = runtime.catalog.lock().unwrap();
                    let result = if catalog.permits(&package) {
                        catalog::replace(
                            &runtime.base,
                            &runtime.loaded,
                            &package,
                            &installed,
                            Some(&additions),
                        )
                        .map(|_| ())
                    } else {
                        Err(catalog::Failure::Changed)
                    };
                    catalog.finish(runtime, package.manifest.id, Some(result));
                    None
                }
                Some((package, ReviewKind::Install))
                    if !runtime.catalog.lock().unwrap().permits(&package)
                        || store::list(&runtime.base)
                            .iter()
                            .any(|item| item.manifest.id == package.manifest.id) =>
                {
                    Some(tr("The installed plugin changed. Try again.").into())
                }
                Some((package, ReviewKind::File | ReviewKind::Install)) => {
                    runtime
                        .catalog
                        .lock()
                        .unwrap()
                        .clear_result(&package.manifest.id);
                    Some(finish_add(&runtime.base, &runtime.loaded, &package))
                }
                None => Some(tr("This review has expired. Choose the plugin file again.").into()),
            };
            publish(bridge, runtime, message);
        }
    }
}




