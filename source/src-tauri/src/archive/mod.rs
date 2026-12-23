pub(crate) mod policy;
pub(crate) mod store;
use crate::live_chat::{backfill::Backfill, RoomEvent};
use chrono::Utc;
use policy::Policy;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use store::{Result, Store};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Query {
    request: String,
    action: String,
    limit: Value,
    channel: String,
    day: String,
    before: Option<(i64, i64)>,
    user: String,
    keyword: String,
    #[serde(skip)]
    speaker: Option<String>,
}

impl Query {
    pub fn conversation(channel: String, user: String, before: Option<(i64, i64)>) -> Self {
        Self {
            channel,
            speaker: Some(user),
            before,
            ..Default::default()
        }
    }
}

enum Event {
    Message {
        mid: String,
        uid: String,
        login: String,
        author: String,
        color: String,
        body: String,
        emotes: Option<String>,
        bits: Option<u32>,
        source: Option<String>,
        badges: Option<String>,
    },
    Remove {
        kind: &'static str,
        id: String,
    },
}

struct Change {
    channel: String,
    room: String,
    sent: i64,
    event: Event,
}

struct State {
    generation: Arc<AtomicU64>,
    revision: Arc<AtomicU64>,
    root: PathBuf,
    base: PathBuf,
    policy: Policy,
    session: u64,
    guest: bool,
    authorized: bool,
    store: Option<Store>,
    warning: &'static str,
}

const ERROR: &str = "Chat history has stopped. Check disk space and write permissions.";
const UNVERIFIED: &str = "The existing file cannot be used. Close the app, check and manually move or clean up the old casterwall-chat.sqlite3, then reopen the app.";

impl State {
    fn active(&self) -> bool {
        self.store.is_some() && !self.policy.paused
    }
    fn invalidate(&self) {
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
    fn recording_session(&self) -> u64 {
        if self.authorized && self.active() {
            self.session
        } else {
            0
        }
    }
    fn clear(&mut self) -> Result<()> {
        self.invalidate();
        let key = Policy::read(&self.base)?.shared_key();
        if let Some(saved) = store::identity(&self.root)? {
            if Some(saved) != key {
                return Err("foreign".into());
            }
        }
        self.store = None;
        store::purge(&self.root)?;
        Policy::revoke(&self.base)?;
        self.policy = Policy::read(&self.base)?;
        self.warning = "";
        Ok(())
    }
    fn failed(&mut self) {
        self.invalidate();
        self.store = None;
        self.warning = ERROR;
    }
    fn restore(&mut self) -> Result<()> {
        self.policy = Policy::read(&self.base)?;
        if let Some(key) = self.policy.shared_key() {
            self.store = Store::open(&self.root, &key, false)?;
            if let Some(db) = &mut self.store {
                db.enforce(&self.policy)?;
            }
        } else if store::identity(&self.root)?.is_some() {
            return Err("missing consent".into());
        }
        self.warning = "";
        Ok(())
    }
    fn flush(&mut self, batch: &[Change]) -> Result<()> {
        if self.policy.paused {
            return Ok(());
        }
        if let Some(db) = &mut self.store {
            let accepted = batch.iter().filter(|change| match &change.event {
                Event::Message { uid, .. } => !self.policy.denied(uid),
                Event::Remove { kind: "user", id } => !self.policy.denied(id),
                Event::Remove { .. } => true,
            });
            db.write(accepted, Utc::now().timestamp_millis())?
        }
        Ok(())
    }
    fn apply(&mut self, q: &Query) -> Result<Value> {
        match q.action.as_str() {
            "disable" if self.active() => {
                self.policy.set_paused(&self.base, true)?;
                self.invalidate();
            }
            "enable" if self.store.is_some() && self.policy.paused => {
                if crate::settings::location(&self.base) == self.root {
                    self.policy.set_paused(&self.base, false)?;
                    self.invalidate();
                }
            }
            "enable" if self.store.is_none() => {
                if crate::settings::location(&self.base) != self.root || self.warning == UNVERIFIED
                {
                    return Ok(Value::Null);
                }
                let mut policy = Policy::read(&self.base)?;
                if store::identity(&self.root)?.is_some() {
                    return Err("existing archive".into());
                }
                policy.approve(&self.base)?;
                let key = policy.shared_key().ok_or("consent")?;
                self.policy = policy;
                self.store = Store::open(&self.root, &key, true)?;
                self.warning = "";
            }
            _ => {}
        }
        if let Some(db) = &mut self.store {
            match q.action.as_str() {
                "limit" => {
                    if let Some(limit) = q.limit.as_u64().filter(|v| (4..=4096).contains(v)) {
                        db.limit_bytes = limit * store::MB;
                        db.db
                            .execute("UPDATE config SET limit_bytes=?", [db.limit_bytes])?;
                        db.trim()?;
                    }
                }
                "clear" => {
                    db.clear_messages()?;
                    self.revision.fetch_add(1, Ordering::AcqRel);
                    self.generation.fetch_add(1, Ordering::AcqRel);
                }
                _ => {}
            }
            return db.query(q);
        }
        Ok(Value::Null)
    }
    fn answer(&mut self, q: Query) -> Value {
        if q.speaker.is_some() {
            let page = self.store.as_ref().and_then(|store| store.query(&q).ok());
            return json!({"page":page});
        }
        let settings = || matches!(q.action.as_str(), "enable" | "disable" | "limit");
        let snapshot = |state: &Self| {
            json!({
                "history_enabled":state.active(),
                "history_limit_mb":state.store.as_ref().map_or(store::DEFAULT_BYTES, |db| db.limit_bytes) / store::MB,
            })
        };
        let before = settings().then(|| snapshot(self));
        let page = match self.apply(&q) {
            Ok(page) => {
                if let Some((log, before)) = crate::app_log::active().zip(before) {
                    log.changes("archive_settings", "settings_page", before, snapshot(self));
                }
                page
            }
            Err(_) => {
                if self.warning != UNVERIFIED {
                    self.failed();
                }
                Value::Null
            }
        };
        json!({
            "request":q.request, "page":page,
            "path":store::directory(&self.root), "bytes":store::usage(&self.root).ok(),
            "pendingFolder":crate::settings::location(&self.base)!=self.root,
            "authorized":self.authorized, "unverified":self.warning == UNVERIFIED, "active":self.active(),
            "warning":crate::locale::tr(self.warning), "limitBytes":self.store.as_ref().map_or(store::DEFAULT_BYTES,|db|db.limit_bytes)
        })
    }
}

enum Work {
    Event(u64, u64, Change),
    Recent(Box<dyn FnOnce(&mut State) + Send>),
    Control(Box<dyn FnOnce(&mut State) + Send>),
    Stop(mpsc::Sender<()>),
}

#[derive(Clone)]
pub struct Archive {
    generation: Arc<AtomicU64>,
    revision: Arc<AtomicU64>,
    queue: mpsc::SyncSender<Work>,
    epoch: Arc<AtomicU64>,
    recording: Arc<AtomicU64>,
    overflow: Arc<AtomicU64>,
    missed: Arc<AtomicBool>,
}

impl Archive {


    pub fn open(paths: &crate::storage::Paths) -> Self {
        let base = paths.shared.clone();
        let root = paths.root.clone();
        let (queue, inbox) = mpsc::sync_channel(8192);
        let archive = Self {
            queue,
            generation: Default::default(),
            revision: Arc::new(AtomicU64::new(1)),
            epoch: Default::default(),
            recording: Default::default(),
            overflow: Default::default(),
            missed: Default::default(),
        };
        let generation = archive.generation.clone();
        let revision = archive.revision.clone();
        let epoch = archive.epoch.clone();
        let recording = archive.recording.clone();
        let overflow = archive.overflow.clone();
        let missed = archive.missed.clone();
        std::thread::spawn(move || {
            let mut state = State {
                generation,
                revision,
                root,
                base,
                policy: Policy::default(),
                session: 0,
                guest: false,
                authorized: false,
                store: None,
                warning: "",
            };
            let mut batch = Vec::with_capacity(256);
            let mut deadline = Instant::now() + Duration::from_millis(250);
            let mut maintenance = Instant::now();
            loop {
                let work = inbox.recv_timeout(deadline.saturating_duration_since(Instant::now()));
                let control = match work {
                    Ok(Work::Event(session, revision, event)) => {
                        if state.session != session
                            || !state.active()
                            || revision != state.revision.load(Ordering::Acquire)
                        {
                            continue;
                        }
                        batch.push(event);
                        if batch.len() < 256 && Instant::now() < deadline {
                            continue;
                        }
                        None
                    }
                    Ok(item) => Some(item),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(_) => return,
                };
                if missed.swap(false, Ordering::AcqRel) {
                    state.warning =
                        crate::locale::tr("The write queue is full. Some messages were not stored.")
                }
                let flush = !batch.is_empty()
                    || matches!(control, Some(Work::Control(_) | Work::Stop(_)))
                    || maintenance.elapsed() >= Duration::from_secs(15);
                if state.session != epoch.load(Ordering::Acquire) {
                    state.authorized = false;
                }
                if overflow.swap(0, Ordering::AcqRel) == state.revision.load(Ordering::Acquire)
                    && state.active()
                {
                    let _ = state.clear();
                    state.failed()
                } else if flush && state.flush(&batch).is_err() {
                    state.failed()
                }
                if flush {
                    maintenance = Instant::now()
                }
                batch.clear();
                match control {
                    Some(Work::Stop(done)) => {
                        drop(state);
                        let _ = done.send(());
                        return;
                    }
                    Some(Work::Control(run) | Work::Recent(run)) => run(&mut state),
                    _ => {}
                }
                recording.store(state.recording_session(), Ordering::Release);
                deadline = Instant::now() + Duration::from_millis(250);
            }
        });
        archive
    }
    fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut State) -> T + Send + 'static,
    ) -> io::Result<T> {
        let (send, recv) = mpsc::channel();
        let recording = self.recording.clone();
        self.queue
            .send(Work::Control(Box::new(move |state| {
                let result = f(state);
                recording.store(state.recording_session(), Ordering::Release);
                let _ = send.send(result);
            })))
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        recv.recv().map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
    pub fn clear_local(&self) -> io::Result<()> {
        self.run(|state| {
            state
                .clear()
                .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))
        })?
    }
    pub fn shutdown(&self) {
        let (send, recv) = mpsc::channel();
        if self.queue.send(Work::Stop(send)).is_ok() {
            let _ = recv.recv();
        }
    }
    pub fn flush(&self) {
        let _ = self.run(|_| ());
    }
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }
    pub fn guest(&self) {
        self.begin_session(true);
    }
    pub fn signed_in(&self) {
        self.begin_session(false);
    }
    fn begin_session(&self, guest: bool) {
        let session = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.generation.fetch_add(1, Ordering::AcqRel);
        let _ = self.run(move |state| {
            state.session = session;
            state.guest = guest;
            state.authorized = guest;
            if state.store.is_none() && state.restore().is_err() {
                state.store = None;
                state.warning = UNVERIFIED;
            }
        });
    }
    pub fn permissions(&self, scopes: &[String]) {
        if !crate::oauth::chat_complete(scopes) {
            self.revoke();
            return;
        }
        let epoch = self.epoch.clone();
        let session = self.epoch();
        let _ = self.run(move |state| {
            if !state.guest && epoch.load(Ordering::Acquire) == session {
                state.session = session;
                state.authorized = true;
            }
        });
    }
    pub fn revoke(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.wake();
    }
    pub fn wake(&self) {
        let _ = self.queue.try_send(Work::Control(Box::new(|_| {})));
    }

    pub fn request(&self, q: Query, reply: impl FnOnce(Value) + Send + 'static) -> bool {
        if !matches!(
            q.action.as_str(),
            "" | "query" | "refresh" | "enable" | "disable" | "clear" | "limit"
        ) || q.keyword.contains('\0')
            || q.user.contains('\0')
            || q.keyword.len() > 800
            || q.user.len() > 320
        {
            return false;
        }
        let epoch = self.epoch.clone();
        let session = self.epoch();
        if matches!(q.action.as_str(), "clear" | "disable") {
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
        let recording = self.recording.clone();
        self.queue
            .try_send(Work::Control(Box::new(move |s| {
                if epoch.load(Ordering::Acquire) == session {
                    let result = s.answer(q);
                    recording.store(s.recording_session(), Ordering::Release);
                    if epoch.load(Ordering::Acquire) == session {
                        reply(result)
                    }
                }
            })))
            .is_ok()
    }
    pub fn recent(&self, session: u64, channel: String) -> Backfill {
        let generation = self.generation.clone();
        let expected = generation.load(Ordering::Acquire);
        if session == 0
            || session != self.epoch()
            || self.recording.load(Ordering::Acquire) != session
        {
            return Backfill::default();
        }
        let (send, recv) = mpsc::channel();
        let read = Work::Recent(Box::new(move |state| {
            if state.authorized && state.generation.load(Ordering::Acquire) == expected {
                if let Some(rows) = state.store.as_ref().and_then(|db| db.recent(&channel).ok()) {
                    let _ = send.send(rows);
                }
            }
        }));
        if self.queue.try_send(read).is_err() {
            return Backfill::default();
        }
        Backfill::new(generation, expected, recv)
    }
    pub fn receive(
        &self,
        session: u64,
        channel: &str,
        room: &str,
        event: &RoomEvent,
        time: Option<&str>,
    ) {
        self.receive_with_badges(session, channel, room, event, time, &Default::default())
    }

    pub(crate) fn receive_with_badges(
        &self,
        session: u64,
        channel: &str,
        room: &str,
        event: &RoomEvent,
        time: Option<&str>,
        images: &std::collections::HashMap<String, String>,
    ) {
        let revision = self.revision.load(Ordering::Acquire);
        if session == 0
            || session != self.epoch()
            || self.recording.load(Ordering::Acquire) != session
        {
            return;
        }
        let sent = time
            .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
            .map_or_else(|| Utc::now().timestamp_millis(), |v| v.timestamp_millis());
        let event = match event {
            RoomEvent::Message(line)
                if line.notice.is_none()
                    && !line.id.is_empty()
                    && !line.user.is_empty()
                    && line.text.len() <= 8192 =>
            {
                Event::Message {
                    mid: line.id.clone(),
                    uid: line.user.clone(),
                    login: line.author_login.clone(),
                    author: line.author.clone(),
                    color: line.color.clone(),
                    body: line.text.clone(),
                    badges: line.badge_record(images),
                    source: line
                        .source
                        .as_ref()
                        .and_then(|s| serde_json::to_string(s).ok()),
                    bits: line.bits,
                    emotes: crate::chat_media::encode_emotes(&line.text, &line.fragments),
                }
            }
            RoomEvent::Message(_) => return,
            RoomEvent::Clear => Event::Remove {
                kind: "all",
                id: String::new(),
            },
            RoomEvent::ClearUser(id) => Event::Remove {
                kind: "user",
                id: id.clone(),
            },
            RoomEvent::Delete(id) => Event::Remove {
                kind: "message",
                id: id.clone(),
            },
        };
        let moderation = matches!(event, Event::Remove { .. });
        if self
            .queue
            .try_send(Work::Event(
                session,
                revision,
                Change {
                    channel: channel.into(),
                    room: room.into(),
                    sent,
                    event,
                },
            ))
            .is_err()
        {
            if moderation {
                self.overflow.fetch_max(revision, Ordering::Release);
            } else {
                self.missed.store(true, Ordering::Release)
            }
        }
    }
}

pub(crate) fn verify_folder(root: &std::path::Path) -> io::Result<()> {
    let key = Policy::read(root)
        .map_err(|_| io::ErrorKind::InvalidData)?
        .shared_key();
    match store::identity(root).map_err(|_| io::ErrorKind::InvalidData)? {
        Some(saved) if Some(saved.as_str()) != key.as_deref() => {
            Err(io::ErrorKind::InvalidData.into())
        }
        _ => Ok(()),
    }
}

pub(crate) fn prepare_copy(root: &std::path::Path) -> io::Result<()> {
    let path = store::directory(root).join(store::FILE);
    if path.try_exists()? {
        let recover = || -> Result<()> {
            let db = rusqlite::Connection::open_with_flags(
                &path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
            )?;
            db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA wal_checkpoint(TRUNCATE);")?;
            let mode: String = db.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?;
            let status: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            if mode != "delete" || status != "ok" {
                return Err("invalid database".into());
            }
            drop(db);
            std::fs::File::options()
                .write(true)
                .open(&path)?
                .sync_all()?;
            Ok(())
        };
        recover().map_err(|_| io::ErrorKind::InvalidData)?;
    }
    verify_folder(root)
}


