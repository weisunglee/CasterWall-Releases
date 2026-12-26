pub(crate) mod policy;
pub(crate) mod store;
use crate::live_chat::{backfill::Backfill, RoomEvent};
use chrono::Utc;
use policy::Policy;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};
use store::{DeletePlan, Result, Store};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Query {
    request: String,
    action: String,
    limit: Value,
    channel: String,
    channels: Vec<String>,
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
    twitch_sent: Option<i64>,
    event: Event,
}

type ChannelGenerations = Arc<Mutex<HashMap<String, Arc<AtomicU64>>>>;
type Reply = Box<dyn Fn(Value) + Send>;
type Deletion = (Query, Reply, Vec<(String, String)>);

const DELETE_STALLED: &str = "Chat history deletion is paused. Free disk space to continue.";
const DELETE_ERROR: &str =
    "Could not delete the selected chat history. Check available disk space and try again.";

struct State {
    channels: ChannelGenerations,
    deletion: Option<Deletion>,
    pending_delete: bool,
    delete_plan: Option<DeletePlan>,
    delete_stalled: Arc<AtomicBool>,
    deleting: Arc<AtomicBool>,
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
                self.pending_delete = db.pending_delete()?;
                self.deleting.store(self.pending_delete, Ordering::Release);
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
        if self.pending_delete
            && q.speaker.is_none()
            && !matches!(q.action.as_str(), "clear" | "delete")
        {
            return json!({
                "request":q.request, "deleting":true,
                "warning":if self.delete_stalled.load(Ordering::Acquire) { crate::locale::tr(DELETE_STALLED) } else { "" }
            });
        }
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

impl State {
    fn delete(&mut self, q: Query, reply: Reply) {
        if self.deletion.is_none() {
            if let Some(db) = &mut self.store {
                if matches!(db.pending_delete(), Ok(false)) {
                    if let Ok(selected) = db.begin_delete(&q.channels) {
                        self.pending_delete = true;
                        self.deletion = Some((q, reply, selected));
                        return;
                    }
                }
            }
        }
        self.reject_delete(q, reply);
    }

    fn reject_delete(&self, q: Query, reply: Reply) {
        self.deleting.store(self.pending_delete, Ordering::Release);
        reply(
            json!({"request":q.request,"deleteFailed":true,"warning":crate::locale::tr(DELETE_ERROR)}),
        );
    }

    fn advance_delete(&mut self, urgent: &Arc<AtomicU64>, rebuilding: &AtomicBool) -> bool {
        if let Some(db) = &mut self.store {
            let step = (|| {
                let plan = match self.delete_plan {
                    Some(plan) => plan,
                    None => {
                        rebuilding.store(true, Ordering::Release);
                        let requested = urgent.clone();
                        let prepared = db.prepare_delete_interruptibly(move || {
                            requested.load(Ordering::Acquire) != 0
                        });
                        rebuilding.store(false, Ordering::Release);
                        prepared?;
                        let plan = db.delete_plan()?;
                        self.delete_plan = Some(plan);
                        plan
                    }
                };
                if plan == DeletePlan::Steps {
                    return db.delete_step();
                }
                let urgent = urgent.clone();
                rebuilding.store(true, Ordering::Release);
                let result = if urgent.load(Ordering::Acquire) == 0 {
                    db.delete_rebuild(plan, move || urgent.load(Ordering::Acquire) != 0)
                        .map(|_| true)
                } else {
                    Ok(false)
                };
                rebuilding.store(false, Ordering::Release);
                result
            })();
            match step {
                Ok(false) => {
                    self.delete_stalled.store(false, Ordering::Release);
                    return true;
                }
                Err(error) => {
                    if error.downcast_ref::<rusqlite::Error>().is_some_and(|err| {
                        err.sqlite_error_code() == Some(rusqlite::ErrorCode::OperationInterrupted)
                    }) {
                        return false;
                    }
                    if !self.delete_stalled.swap(true, Ordering::AcqRel) {
                        if let Some((q, reply, _)) = &self.deletion {
                            reply(
                                json!({"request":q.request,"deleting":true,"warning":crate::locale::tr(DELETE_STALLED)}),
                            );
                        }
                    }
                    return false;
                }
                Ok(true) => {}
            }
        }
        self.pending_delete = false;
        self.delete_plan = None;
        self.delete_stalled.store(false, Ordering::Release);
        self.deleting.store(false, Ordering::Release);
        if let Some((q, reply, selected)) = self.deletion.take() {
            let channels = self.channels.lock().unwrap();
            for (id, _) in &selected {
                if let Some(generation) = channels.get(id) {
                    generation.fetch_add(1, Ordering::AcqRel);
                }
            }
            drop(channels);
            let mut answer = self.answer(q);
            answer["deleted"] = json!(selected);
            reply(answer);
        }
        false
    }
}

enum Work {
    Delete(Query, Reply),
    Event(u64, u64, Change),
    Recent(Box<dyn FnOnce(&mut State) + Send>),
    Control(Box<dyn FnOnce(&mut State) + Send>),
    Stop(mpsc::Sender<()>),
}

#[derive(Clone)]
pub struct Archive {
    generation: Arc<AtomicU64>,
    revision: Arc<AtomicU64>,
    queue: mpsc::Sender<Work>,
    channels: ChannelGenerations,
    deleting: Arc<AtomicBool>,
    queued: Arc<AtomicU64>,
    preserve_queue: Arc<AtomicBool>,
    urgent: Arc<AtomicU64>,
    rebuilding: Arc<AtomicBool>,
    delete_stalled: Arc<AtomicBool>,
    epoch: Arc<AtomicU64>,
    recording: Arc<AtomicU64>,
    overflow: Arc<AtomicU64>,
    missed: Arc<AtomicBool>,
}

impl Archive {


    pub fn open(paths: &crate::storage::Paths) -> Self {
        let base = paths.shared.clone();
        let root = paths.root.clone();
        let (queue, inbox) = mpsc::channel();
        let archive = Self {
            queue,
            channels: Default::default(),
            deleting: Default::default(),
            queued: Default::default(),
            preserve_queue: Default::default(),
            urgent: Default::default(),
            rebuilding: Default::default(),
            delete_stalled: Default::default(),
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
        let channels = archive.channels.clone();
        let deleting = archive.deleting.clone();
        let queued = archive.queued.clone();
        let preserve_queue = archive.preserve_queue.clone();
        let urgent = archive.urgent.clone();
        let rebuilding = archive.rebuilding.clone();
        let delete_stalled = archive.delete_stalled.clone();
        std::thread::spawn(move || {
            let mut state = State {
                generation,
                channels,
                deleting,
                deletion: None,
                pending_delete: false,
                delete_plan: None,
                delete_stalled,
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
            let mut next_step = Instant::now();
            let mut retry_writes = false;
            loop {
                let now = Instant::now();
                let wake = if state.pending_delete {
                    deadline.min(next_step)
                } else {
                    deadline
                };
                let work = inbox.recv_timeout(wake.saturating_duration_since(now));
                let control = match work {
                    Ok(Work::Event(session, revision, event)) => {
                        let _ = queued.try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                            count.checked_sub(1)
                        });
                        if state.session != session
                            || !state.active()
                            || revision != state.revision.load(Ordering::Acquire)
                        {
                            continue;
                        }
                        batch.push(event);
                        if batch.len() < 256 && Instant::now() < wake {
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
                let flush = (!retry_writes && batch.len() >= 256)
                    || (!batch.is_empty()
                        && (Instant::now() >= deadline
                            || matches!(control, Some(Work::Recent(_)))))
                    || matches!(
                        control,
                        Some(Work::Control(_) | Work::Delete(..) | Work::Stop(_))
                    )
                    || maintenance.elapsed() >= Duration::from_secs(15);
                if state.session != epoch.load(Ordering::Acquire) {
                    state.authorized = false;
                }
                if overflow.swap(0, Ordering::AcqRel) == state.revision.load(Ordering::Acquire)
                    && state.active()
                    && !state.deleting.load(Ordering::Acquire)
                    && !preserve_queue.load(Ordering::Acquire)
                {
                    let _ = state.clear();
                    state.failed();
                    batch.clear();
                } else if flush {
                    let count = batch.len().min(256);
                    if state.flush(&batch[..count]).is_ok() {
                        batch.drain(..count);
                        retry_writes &= !batch.is_empty();
                    } else if state.deleting.load(Ordering::Acquire) || retry_writes {
                        retry_writes = true;
                    } else {
                        batch.clear();
                        state.failed();
                    }
                }
                if flush {
                    let now = Instant::now();
                    maintenance = now;
                    deadline = now + Duration::from_millis(250);
                } else if Instant::now() >= deadline {
                    deadline = Instant::now() + Duration::from_millis(250);
                }
                match control {
                    Some(Work::Stop(done)) => {
                        drop(state);
                        let _ = done.send(());
                        return;
                    }
                    Some(Work::Delete(q, reply)) if retry_writes => state.reject_delete(q, reply),
                    Some(Work::Delete(q, reply)) => state.delete(q, reply),
                    Some(Work::Control(run) | Work::Recent(run)) => run(&mut state),
                    _ => {}
                }
                if state.pending_delete || retry_writes {
                    preserve_queue.store(true, Ordering::Release);
                } else if queued.load(Ordering::Acquire) < 4096 {
                    preserve_queue.store(false, Ordering::Release);
                }
                if state.pending_delete && Instant::now() >= next_step {
                    next_step = Instant::now()
                        + if urgent.load(Ordering::Acquire) == 0
                            && state.advance_delete(&urgent, &rebuilding)
                        {
                            Duration::from_millis(1)
                        } else {
                            Duration::from_millis(250)
                        };
                }
                recording.store(state.recording_session(), Ordering::Release);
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
        self.urgent.fetch_add(1, Ordering::AcqRel);
        let sent = self.queue.send(Work::Control(Box::new(move |state| {
            let result = f(state);
            recording.store(state.recording_session(), Ordering::Release);
            let _ = send.send(result);
        })));
        let result = sent
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
            .and_then(|_| recv.recv().map_err(|_| io::ErrorKind::BrokenPipe.into()));
        self.urgent.fetch_sub(1, Ordering::AcqRel);
        result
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
        self.urgent.fetch_add(1, Ordering::AcqRel);
        if self.queue.send(Work::Stop(send)).is_ok() {
            if self.rebuilding.load(Ordering::Acquire) {
                let _ = recv.recv_timeout(Duration::from_secs(1));
            } else {
                let _ = recv.recv();
            }
        }
    }
    pub fn flush_on_close(&self) {
        if self.deleting.load(Ordering::Acquire) {
            let _ = self.queue.send(Work::Control(Box::new(|_| {})));
        } else {
            let _ = self.run(|_| ());
        }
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
        let _ = self.queue.send(Work::Control(Box::new(|_| {})));
    }

    pub fn request(&self, q: Query, reply: impl Fn(Value) + Send + 'static) -> bool {
        if !matches!(
            q.action.as_str(),
            "" | "query" | "refresh" | "enable" | "disable" | "clear" | "limit" | "delete"
        ) || q.keyword.contains('\0')
            || q.user.contains('\0')
            || q.keyword.len() > 800
            || q.user.len() > 320
        {
            return false;
        }
        if q.action == "delete" {
            let mut q = q;
            if q.channels.is_empty()
                || q.channels.len() > 128
                || q.channels.iter().any(|id| {
                    id.is_empty() || id.len() > 20 || !id.bytes().all(|byte| byte.is_ascii_digit())
                })
            {
                return false;
            }
            q.channels.sort_unstable();
            q.channels.dedup();
            if self.deleting.swap(true, Ordering::AcqRel) {
                return false;
            }
            return self.queue.send(Work::Delete(q, Box::new(reply))).is_ok();
        }
        if self.deleting.load(Ordering::Acquire)
            && q.speaker.is_none()
            && matches!(q.action.as_str(), "" | "query" | "refresh")
        {
            let warning = if self.delete_stalled.load(Ordering::Acquire) {
                crate::locale::tr(DELETE_STALLED)
            } else {
                ""
            };
            reply(json!({"request":q.request,"deleting":true,"warning":warning}));
            return true;
        }
        let epoch = self.epoch.clone();
        let session = self.epoch();
        if matches!(q.action.as_str(), "clear" | "disable") {
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
        let recording = self.recording.clone();
        self.queue
            .send(Work::Control(Box::new(move |s| {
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
        let channel_generation = self
            .channels
            .lock()
            .unwrap()
            .entry(channel.clone())
            .or_default()
            .clone();
        let channel_expected = channel_generation.load(Ordering::Acquire);
        let (send, recv) = mpsc::channel();
        let read = Work::Recent(Box::new(move |state| {
            if state.authorized && state.generation.load(Ordering::Acquire) == expected {
                if let Some(rows) = state.store.as_ref().and_then(|db| db.recent(&channel).ok()) {
                    let _ = send.send(rows);
                }
            }
        }));
        if self.queue.send(read).is_err() {
            return Backfill::default();
        }
        Backfill::new(generation, expected, recv).for_channel(channel_generation, channel_expected)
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
        let twitch_sent = time
            .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
            .map(|v| v.timestamp_millis());
        let sent = twitch_sent.unwrap_or_else(|| Utc::now().timestamp_millis());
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
        if self.queued.fetch_add(1, Ordering::AcqRel) >= 8192
            && !self.deleting.load(Ordering::Acquire)
            && !self.preserve_queue.load(Ordering::Acquire)
        {
            self.queued.fetch_sub(1, Ordering::AcqRel);
            if moderation {
                self.overflow.fetch_max(revision, Ordering::Release);
            } else {
                self.missed.store(true, Ordering::Release);
            }
            return;
        }
        let _ = self.queue.send(Work::Event(
            session,
            revision,
            Change {
                channel: channel.into(),
                room: room.into(),
                sent,
                twitch_sent: Some(twitch_sent.unwrap_or(0)),
                event,
            },
        ));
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


