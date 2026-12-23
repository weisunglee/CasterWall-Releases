use chrono::{DateTime, Days, Local, Utc};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{self},
        Arc, OnceLock,
    },
};
use tokio::sync::oneshot;
use zip::{write::SimpleFileOptions, ZipWriter};

pub(crate) const FOLDER: &str = "logs/app";
const FILE_LIMIT: u64 = 2_000_000;
const TOTAL_LIMIT: u64 = 20_000_000;
const HEADER: &[u8] = b"# CasterWall application diagnostics v1\n";

#[derive(Clone, Copy, Debug)]
pub(crate) enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

impl Level {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Debug => "debug",
        }
    }
}

struct Entry {
    at: DateTime<Utc>,
    level: Level,
    target: &'static str,
    code: &'static str,
    number: Option<(&'static str, u64)>,
    fields: Value,
}

impl Entry {
    fn line(&self) -> String {
        let level = self.level.label();
        let mut line = format!(
            "{} {} {} {}",
            self.at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            level,
            self.target,
            self.code
        );
        if let Some((key, value)) = self.number {
            line.push_str(&format!(" {key}={value}"));
        }
        if let Some(fields) = self.fields.as_object() {
            for (key, value) in fields {
                line.push_str(&format!(" {key}={value}"));
            }
        }
        line.push('\n');
        line
    }
}

enum Task {
    Entry(Entry),
    Flush(mpsc::Sender<()>),
    Clear(oneshot::Sender<io::Result<()>>),
    Resume,
    Open(oneshot::Sender<io::Result<()>>),
    Export(PathBuf, String, oneshot::Sender<io::Result<()>>),
}

#[derive(Clone, Default)]
pub(crate) struct AppLog {
    send: Option<tokio::sync::mpsc::Sender<Task>>,
    debug: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
    system: Arc<OnceLock<String>>,
    wall_changes: Arc<std::sync::Mutex<std::collections::BTreeMap<String, (&'static str, Value)>>>,
    samples: Arc<std::sync::Mutex<std::collections::BTreeMap<&'static str, std::time::Instant>>>,
}

static ACTIVE: OnceLock<AppLog> = OnceLock::new();

pub(crate) fn active() -> Option<&'static AppLog> {
    ACTIVE.get()
}

impl AppLog {
    pub(crate) fn register(&self) {
        let _ = ACTIVE.set(self.clone());
    }

    pub(crate) fn fields(
        &self,
        level: Level,
        target: &'static str,
        code: &'static str,
        fields: Value,
    ) {
        self.send(level, target, code, None, fields);
    }

    pub(crate) fn changes(
        &self,
        target: &'static str,
        source: &'static str,
        previous: Value,
        current: Value,
    ) {
        if let Some(settings) = current.as_object() {
            for (key, new) in settings {
                let old = &previous[key];
                if old != new {
                    self.fields(
                        Level::Info,
                        target,
                        "changed",
                        json!({"key":key,"old":old,"new":new,"source":source}),
                    );
                }
            }
        }
    }

    pub(crate) fn wall_settings(
        &self,
        wall: u8,
        source: &'static str,
        previous: &Value,
        current: &Value,
    ) {
        if let Some(settings) = current.as_object() {
            for (key, new) in settings {
                if key != "slot_audio" && previous[key] != *new {
                    self.wall_setting(format!("setting/{wall}/{key}"), "changed",
                        json!({"wall":wall,"key":key,"old":previous[key],"new":new,"source":source}));
                }
            }
        }
    }

    pub(crate) fn wall_setting(&self, key: String, code: &'static str, mut fields: Value) {
        let mut changes = self.wall_changes.lock().unwrap();
        if let Some(pending) = changes.get_mut(&key) {
            if let Some(old) = pending.1.get("old") {
                fields["old"] = old.clone();
            }
            *pending = (code, fields);
            return;
        }
        changes.insert(key.clone(), (code, fields));
        drop(changes);
        let log = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if let Some((code, value)) = log.wall_changes.lock().unwrap().remove(&key) {
                log.fields(Level::Info, "wall_settings", code, value);
            }
        });
    }

    pub(crate) fn sample(&self, key: &'static str) -> bool {
        let now = std::time::Instant::now();
        let mut samples = self.samples.lock().unwrap();
        if samples
            .get(key)
            .is_some_and(|last| now.duration_since(*last).as_secs() < 60)
        {
            return false;
        }
        samples.insert(key, now);
        true
    }

    pub(crate) fn start(root: PathBuf, debug: bool) -> Self {
        let (send, mut inbox) = tokio::sync::mpsc::channel(256);
        let dropped = Arc::new(AtomicU64::new(0));
        let lost = dropped.clone();
        let system = Arc::new(OnceLock::new());
        let version = system.clone();
        let worker = std::thread::Builder::new()
            .name("application-log".into())
            .spawn(move || {
                if let Some(value) = os_version() {
                    let _ = version.set(value);
                }
                let mut journal = Journal { root, active: None };
                let _ = journal.cleanup(0);
                let mut reported = 0;
                let mut cleared = false;
                while let Some(task) = inbox.blocking_recv() {
                    match task {
                        Task::Entry(_) if cleared => {}
                        Task::Entry(mut entry) => {
                            if entry.target == "app" && entry.code == "started" {
                                entry.fields["os_version_or_build"] = json!(version.get());
                            }
                            if journal.append(&entry).is_err() {
                                lost.fetch_add(1, Relaxed);
                            }
                            let current = lost.load(Relaxed);
                            if current != reported
                                && journal
                                    .append(&Entry {
                                        at: Utc::now(),
                                        level: Level::Warn,
                                        target: "diagnostics",
                                        code: "entries_dropped",
                                        number: Some(("total", current)),
                                        fields: Value::Null,
                                    })
                                    .is_ok()
                            {
                                reported = current;
                            }
                        }
                        Task::Flush(reply) => {
                            let _ = reply.send(());
                        }
                        Task::Clear(reply) => {
                            let result = journal.clear();
                            cleared |= result.is_ok();
                            let _ = reply.send(result);
                        }
                        Task::Resume => cleared = false,
                        Task::Open(reply) => {
                            let _ = reply.send(journal.open());
                        }
                        Task::Export(path, snapshot, reply) => {
                            let _ = reply.send(journal.export(&path, &snapshot));
                        }
                    }
                }
            });
        Self {
            send: worker.ok().map(|_| send),
            debug: Arc::new(AtomicBool::new(debug)),
            dropped,
            system,
            wall_changes: Default::default(),
            samples: Default::default(),
        }
    }

    pub(crate) fn debug_enabled(&self) -> bool {
        self.debug.load(Relaxed)
    }

    pub(crate) fn debug(&self, enabled: bool) {
        self.debug.store(enabled, Relaxed);
    }

    pub(crate) fn system_version(&self) -> Option<&str> {
        self.system.get().map(String::as_str)
    }

    pub(crate) fn dropped(&self) -> u64 {
        self.dropped.load(Relaxed)
    }

    pub(crate) fn event(
        &self,
        level: Level,
        target: &'static str,
        code: &'static str,
        number: Option<(&'static str, u64)>,
    ) {
        self.send(level, target, code, number, Value::Null);
    }

    fn send(
        &self,
        level: Level,
        target: &'static str,
        code: &'static str,
        number: Option<(&'static str, u64)>,
        fields: Value,
    ) {
        if matches!(level, Level::Debug) && !self.debug.load(Relaxed) {
            return;
        }
        if let Some(send) = &self.send {
            if send
                .try_send(Task::Entry(Entry {
                    at: Utc::now(),
                    level,
                    target,
                    code,
                    number,
                    fields,
                }))
                .is_err()
            {
                self.dropped.fetch_add(1, Relaxed);
            }
        }
    }

    fn flush_wall_settings(&self) {
        let pending = {
            let Ok(mut changes) = self.wall_changes.try_lock() else {
                return;
            };
            std::mem::take(&mut *changes)
        };
        for (_, (code, fields)) in pending {
            self.fields(Level::Info, "wall_settings", code, fields);
        }
    }

    pub(crate) fn flush_on_exit(&self) {
        self.flush_wall_settings();
        if let Some(send) = &self.send {
            let (reply, done) = mpsc::channel();
            if send.try_send(Task::Flush(reply)).is_ok() {
                let _ = done.recv_timeout(std::time::Duration::from_millis(350));
            }
        }
    }

    pub(crate) async fn clear_for_exit(&self) -> bool {
        let Some(send) = &self.send else {
            return true;
        };
        let (reply, result) = oneshot::channel();
        send.send(Task::Clear(reply)).await.is_ok()
            && result.await.is_ok_and(|result| result.is_ok())
    }

    pub(crate) async fn resume_after_failed_clear(&self) {
        if let Some(send) = &self.send {
            let _ = send.send(Task::Resume).await;
        }
    }

    pub(crate) async fn action(&self, export: Option<(PathBuf, String)>) -> io::Result<()> {
        if export.is_some() {
            self.flush_wall_settings();
        }
        let (reply, result) = oneshot::channel();
        let task = match export {
            Some((path, snapshot)) => Task::Export(path, snapshot, reply),
            None => Task::Open(reply),
        };
        self.send
            .as_ref()
            .ok_or(io::ErrorKind::NotConnected)?
            .send(task)
            .await
            .map_err(|_| io::ErrorKind::WouldBlock)?;
        result.await.map_err(|_| io::ErrorKind::NotConnected)?
    }
}

fn log_name(name: &str) -> bool {
    name.strip_prefix("app-")
        .and_then(|name| name.strip_suffix(".log"))
        .is_some_and(|stamp| stamp.len() == 20 && stamp.bytes().all(|byte| byte.is_ascii_digit()))
}

pub(crate) fn owns(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if !log_name(name) {
        return false;
    }
    let Ok(mut file) = crate::storage::regular(path) else {
        return false;
    };
    let mut header = [0; HEADER.len()];
    std::io::Read::read_exact(&mut file, &mut header).is_ok() && header == HEADER
}

pub(crate) fn outcome(
    target: &'static str,
    endpoint: &'static str,
    result: &reqwest::Result<reqwest::Response>,
) {
    if let Some(log) = active() {
        let status = result
            .as_ref()
            .ok()
            .map(|response| response.status().as_u16());
        if target == "playback"
            && status.is_some_and(|code| code < 400)
            && (!log.debug_enabled() || !log.sample("playlist_success"))
        {
            return;
        }
        log.fields(
            if status.is_none_or(|code| code >= 400) {
                Level::Warn
            } else {
                Level::Debug
            },
            target,
            "request_finished",
            json!({"endpoint":endpoint,"status":status}),
        );
    }
}

struct Journal {
    root: PathBuf,
    active: Option<(String, File, u64)>,
}

impl Journal {
    fn folder(&self) -> io::Result<PathBuf> {
        let path = self.root.join(FOLDER);
        for folder in [self.root.clone(), self.root.join("logs"), path.clone()] {
            if !folder.exists() {
                fs::create_dir(&folder)?;
            }
            if !crate::cleanup::plain(&folder, true)? {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Ok(path)
    }

    fn clear(&mut self) -> io::Result<()> {
        self.active = None;
        let mut failure = None;
        for item in fs::read_dir(self.folder()?)? {
            let item = item?;
            if item.file_name().to_str().is_some_and(log_name) {
                if let Err(error) = fs::remove_file(item.path()) {
                    if error.kind() != io::ErrorKind::NotFound {
                        failure = Some(error);
                    }
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }

    fn files(&self) -> io::Result<Vec<(String, PathBuf, u64)>> {
        let mut files = Vec::new();
        for item in fs::read_dir(self.folder()?)? {
            let item = item?;
            let Some(name) = item.file_name().into_string().ok() else {
                continue;
            };
            let Some(timestamp) = name
                .strip_prefix("app-")
                .and_then(|name| name.strip_suffix(".log"))
            else {
                continue;
            };
            if timestamp.len() != 20
                || !timestamp.bytes().all(|byte| byte.is_ascii_digit())
                || !crate::cleanup::plain(&item.path(), false).unwrap_or(false)
            {
                continue;
            }
            let mut header = [0; HEADER.len()];
            let Ok(mut file) = crate::storage::regular(&item.path()) else {
                continue;
            };
            if std::io::Read::read_exact(&mut file, &mut header).is_ok() && header == HEADER {
                if let Ok(metadata) = file.metadata() {
                    files.push((name, item.path(), metadata.len()));
                }
            }
        }
        files.sort_unstable_by(|left, right| left.0.cmp(&right.0));
        Ok(files)
    }

    fn cleanup(&self, reserve: u64) -> io::Result<()> {
        let cutoff = Local::now()
            .date_naive()
            .checked_sub_days(Days::new(6))
            .ok_or(io::ErrorKind::InvalidData)?
            .format("%Y%m%d")
            .to_string();
        let files = self.files()?;
        let mut total = files.iter().map(|entry| entry.2).sum::<u64>();
        for (name, path, size) in files {
            if (&name[4..12] < cutoff.as_str() || total.saturating_add(reserve) > TOTAL_LIMIT)
                && fs::remove_file(path).is_ok()
            {
                total -= size;
            }
        }
        Ok(())
    }

    fn append(&mut self, entry: &Entry) -> io::Result<()> {
        let line = entry.line();
        let size = line.len() as u64;
        let day = entry.at.with_timezone(&Local).format("%Y%m%d").to_string();
        if self
            .active
            .as_ref()
            .is_none_or(|(active_day, _, used)| *active_day != day || used + size > FILE_LIMIT)
        {
            self.active = None;
            let folder = self.folder()?;
            self.cleanup(FILE_LIMIT)?;
            let timestamp = entry.at.with_timezone(&Local).format("%Y%m%d%H%M%S%6f");
            let path = folder.join(format!("app-{timestamp}.log"));
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            if let Err(error) = file.write_all(HEADER) {
                drop(file);
                let _ = fs::remove_file(path);
                return Err(error);
            }
            self.active = Some((day, file, HEADER.len() as u64));
        }
        let (_, file, used) = self.active.as_mut().unwrap();
        file.write_all(line.as_bytes())?;
        *used += size;
        Ok(())
    }

    fn open(&self) -> io::Result<()> {
        #[cfg(windows)]
        let mut command = std::process::Command::new(
            PathBuf::from(std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?)
                .join("explorer.exe"),
        );
        #[cfg(not(windows))]
        let mut command = std::process::Command::new("/usr/bin/open");
        command.arg(self.folder()?).spawn().map(drop)
    }

    fn export(&self, destination: &Path, snapshot: &str) -> io::Result<()> {
        let mut staged = tempfile::NamedTempFile::new_in(
            destination.parent().ok_or(io::ErrorKind::InvalidInput)?,
        )?;
        let mut zip = ZipWriter::new(staged.as_file_mut());
        zip.start_file("chat-diagnostics.json", SimpleFileOptions::default())?;
        zip.write_all(snapshot.as_bytes())?;
        for (name, path, _) in self.files()? {
            let Ok(mut file) = crate::storage::regular(&path) else {
                continue;
            };
            zip.start_file(format!("logs/{name}"), SimpleFileOptions::default())?;
            io::copy(&mut file, &mut zip)?;
        }
        zip.finish()?;
        staged.persist(destination)?;
        Ok(())
    }
}

pub(crate) fn folder_label(root: &Path, default: &Path) -> &'static str {
    if root != default {
        return "[custom data folder]";
    }
    if cfg!(target_os = "macos") {
        "~/Library/Application Support/Casterwall"
    } else if cfg!(windows) {
        "%LOCALAPPDATA%\\HannyaStudio\\Casterwall"
    } else {
        "[default data folder]"
    }
}

fn os_version() -> Option<String> {
    #[cfg(target_os = "macos")]
    let version = {
        let output = std::process::Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout).ok()?.trim().to_owned()
    };
    #[cfg(windows)]
    let version = {
        use windows_sys::Win32::System::Registry::{
            RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
        };
        let key: Vec<_> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"
            .encode_utf16()
            .chain([0])
            .collect();
        let name: Vec<_> = "CurrentBuildNumber".encode_utf16().chain([0]).collect();
        let mut value = [0u16; 32];
        let mut bytes = std::mem::size_of_val(&value) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                value.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status != 0 {
            return None;
        }
        let length = value.iter().position(|&part| part == 0)?;
        String::from_utf16(&value[..length]).ok()?
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let version = String::new();
    (!version.is_empty()
        && version.len() <= 32
        && version
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.'))
    .then_some(version)
}


