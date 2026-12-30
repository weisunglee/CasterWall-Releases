use crate::twitch::HelixRequest;
use crate::{
    live_chat::Room,
    twitch::{Api, Session},
};
use futures_util::{stream::FuturesUnordered, StreamExt};
use reqwest::{header::HeaderMap, Method, StatusCode};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::watch,
    task::AbortHandle,
    time::{sleep_until, timeout, timeout_at, Instant},
};
use tokio_tungstenite::{connect_async, tungstenite::Message, MaybeTlsStream, WebSocketStream};

#[path = "composer_badges.rs"]
mod composer_badges;

const RECONNECT_STABLE: Duration = Duration::from_secs(10);
const ENDPOINT: &str = "wss://eventsub.wss.twitch.tv/ws";
const NOTICE_TOPIC: &str = "channel.chat.notification";
const TOPICS: [&str; 4] = [
    "channel.chat.message",
    "channel.chat.clear",
    "channel.chat.clear_user_messages",
    "channel.chat.message_delete",
];
pub const ROOMS: usize = 64;
const RAID: usize = TOPICS.len();
const WHISPER: usize = RAID + 1;
const NOTICE: usize = WHISPER + 1;
const WHISPER_TOPIC: &str = "user.whisper.message";
const RAID_TOPIC: &str = "channel.raid";
const LIMIT: usize = 300;
const COST_LIMIT: usize = 10;
const NOTICE_LIMIT: usize = LIMIT - ROOMS * TOPICS.len() - 1 - COST_LIMIT;
type RaidSink = Arc<dyn Fn(Value) + Send + Sync>;

#[derive(Default)]
struct Raids {
    channels: BTreeMap<String, String>,
    emit: Option<RaidSink>,
}

fn condition(key: &Key, user: &str) -> Value {
    if key.0 == WHISPER {
        json!({"user_id":user})
    } else if key.0 == RAID {
        json!({"from_broadcaster_user_id":key.1})
    } else {
        json!({"broadcaster_user_id":key.1,"user_id":user})
    }
}
fn whisper_receiving(plan: &Plan, ready: bool) {
    if let Some(inbox) = &plan.whispers {
        let _ = inbox.send(crate::whispers::Change::Receiving(ready));
    }
}
const CADENCE: Duration = Duration::from_millis(510);
type Sink = Arc<Mutex<Room>>;
type Key = (usize, String);
type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Plan {
    notice_order: Vec<String>,
    whispers: Option<crate::whispers::Inbox>,
    whisper_retry: u64,
    raids: Raids,
    auth: Arc<Session>,
    rooms: BTreeMap<String, BTreeMap<String, Sink>>,
}

impl Plan {
    fn topic(&self, index: usize) -> &'static str {
        if index == WHISPER {
            WHISPER_TOPIC
        } else if index == RAID {
            RAID_TOPIC
        } else if index == NOTICE {
            NOTICE_TOPIC
        } else {
            TOPICS[index]
        }
    }
    fn raid_limit(&self) -> usize {
        LIMIT.saturating_sub(self.rooms.len() * TOPICS.len() + usize::from(self.whispers.is_some()))
    }
    fn notice_rooms(&self) -> impl Iterator<Item = &String> {
        let raids = self.raids.channels.len().min(self.raid_limit());
        let slots = self.raid_limit().saturating_sub(raids);
        self.notice_order.iter().take(NOTICE_LIMIT.min(slots))
    }
    fn contains(&self, key: &Key) -> bool {
        if key.0 == WHISPER {
            self.whispers.is_some() && key.1 == self.auth.user_id()
        } else if key.0 == RAID {
            self.raids.channels.contains_key(&key.1)
        } else if key.0 == NOTICE {
            self.notice_rooms().any(|id| id == &key.1)
        } else {
            self.rooms.contains_key(&key.1)
        }
    }
    fn wants_create(&self, key: &Key, owner: Option<&Weak<Mutex<Room>>>) -> bool {
        self.contains(key)
            && owner.is_none_or(|owner| {
                self.rooms.get(&key.1).is_some_and(|rooms| {
                    rooms
                        .values()
                        .any(|room| owner.as_ptr() == Arc::as_ptr(room))
                })
            })
    }
    fn empty(&self) -> bool {
        self.rooms.is_empty() && self.raids.channels.is_empty() && self.whispers.is_none()
    }
    fn phase(&self, id: &str, phase: &'static str) {
        if let Some(rooms) = self.rooms.get(id) {
            for sink in rooms.values() {
                let mut room = sink.lock().unwrap();
                if phase != "ready" && room.phase == "ready" {
                    room.invalidate_connection();
                    room.refresh_pin();
                }
                if phase == "permission" && room.phase != "permission" {
                    *room = Room {
                        broadcaster: id.to_owned(),
                        phase,
                        dirty: true,
                        ..Room::default()
                    };
                } else if room.phase != phase && (room.phase != "permission" || phase == "ready") {
                    if phase != "ready" {
                        room.own_badges.clear();
                        room.own_subscription = None;
                        room.badge_confirmed = false;
                        room.badge_attempts = 0;
                        room.badge_epoch += 1;
                    }
                    room.phase = phase;
                    room.dirty = true;
                }
            }
        }
    }
}

const CLEANUP_WINDOW: Duration = Duration::from_millis(900);
static WORKERS: Mutex<Vec<Weak<WorkerControl>>> = Mutex::new(Vec::new());
static CONNECTIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkerState {
    Running,
    #[cfg(any(windows, test))]
    Updating(Instant),
    #[cfg(any(windows, test))]
    UpdateCancelled,
    Stopping(Instant),
    StopCancelled,
}

impl WorkerState {
    fn deadline(self) -> Option<Instant> {
        match self {
            Self::Running | Self::StopCancelled => None,
            #[cfg(any(windows, test))]
            Self::UpdateCancelled => None,
            #[cfg(any(windows, test))]
            Self::Updating(deadline) => Some(deadline),
            Self::Stopping(deadline) => Some(deadline),
        }
    }
    fn cancelled(self) -> bool {
        match self {
            Self::StopCancelled => true,
            #[cfg(any(windows, test))]
            Self::UpdateCancelled => true,
            _ => false,
        }
    }

    fn stopping(self) -> bool {
        matches!(self, Self::Stopping(_) | Self::StopCancelled)
    }

    #[cfg(any(windows, test))]
    fn updating(self) -> bool {
        matches!(self, Self::Updating(_) | Self::UpdateCancelled)
    }
}

struct WorkerControl {
    state: watch::Sender<WorkerState>,
    drained: watch::Receiver<bool>,
    abort: AbortHandle,
    diagnostics: Arc<ChatDiagnostics>,
}

impl WorkerControl {
    async fn wait_drained(&self) {
        let _ = self.drained.clone().wait_for(|drained| *drained).await;
    }
}

async fn drain_workers(workers: &[Arc<WorkerControl>], state: WorkerState) {
    for worker in workers {
        worker.state.send_if_modified(|current| {
            if current.stopping() {
                return false;
            }
            *current = if current.cancelled() && state.stopping() {
                WorkerState::StopCancelled
            } else {
                state
            };
            true
        });
    }
    let deadline = state.deadline().unwrap();
    let completed = timeout_at(
        deadline,
        futures_util::future::join_all(workers.iter().map(|worker| worker.wait_drained())),
    )
    .await;
    if completed.is_err() {
        for worker in workers.iter().filter(|worker| !*worker.drained.borrow()) {
            worker.state.send_if_modified(|state| {
                *state = match *state {
                    WorkerState::Stopping(_) => WorkerState::StopCancelled,
                    #[cfg(any(windows, test))]
                    WorkerState::Updating(_) => WorkerState::UpdateCancelled,
                    _ => return false,
                };
                true
            });
            cleanup_log(&worker.diagnostics, "exit_cleanup_timed_out", None);
        }
        if state.stopping() {
            for worker in workers.iter().filter(|worker| !*worker.drained.borrow()) {
                worker.abort.abort();
            }
        } else {
            futures_util::future::join_all(workers.iter().map(|worker| worker.wait_drained()))
                .await;
        }
    }
}

async fn drain_live_workers(state: WorkerState) {
    let workers: Vec<_> = WORKERS
        .lock()
        .unwrap()
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    drain_workers(&workers, state).await;
}

pub(crate) async fn shutdown_for_exit() {
    drain_live_workers(WorkerState::Stopping(Instant::now() + CLEANUP_WINDOW)).await;
}

#[cfg(windows)]
pub(crate) async fn pause_for_update() {
    drain_live_workers(WorkerState::Updating(Instant::now() + CLEANUP_WINDOW)).await;
}

#[cfg(windows)]
pub(crate) fn resume_after_failed_update() {
    for worker in WORKERS.lock().unwrap().iter().filter_map(Weak::upgrade) {
        worker.resume_after_update();
    }
}

#[cfg(any(windows, test))]
impl WorkerControl {
    fn resume_after_update(&self) {
        self.state.send_if_modified(|state| {
            if !state.updating() {
                return false;
            }
            *state = WorkerState::Running;
            true
        });
    }
}

pub struct Pool {
    joins: Arc<Mutex<Instant>>,
    desired: watch::Sender<Plan>,
    workers: Vec<Arc<WorkerControl>>,

    badges: AbortHandle,
}
impl Drop for Pool {
    fn drop(&mut self) {
        for worker in &self.workers {
            worker.state.send_replace(WorkerState::StopCancelled);
            worker.abort.abort();
        }
        self.badges.abort();
    }
}
impl Pool {
    pub(crate) async fn shutdown(&self) {
        self.badges.abort();
        drain_workers(
            &self.workers,
            WorkerState::Stopping(Instant::now() + CLEANUP_WINDOW),
        )
        .await;
    }

    pub fn new(api: &Api, session: &Session, diagnostics: Arc<ChatDiagnostics>) -> Self {
        Self::with_diagnostics(
            api.clone(),
            session,
            ENDPOINT.into(),
            CADENCE,
            Duration::from_secs(2),
            diagnostics,
        )
    }

    fn with_diagnostics(
        api: Api,
        session: &Session,
        url: String,
        cadence: Duration,
        initial_backoff: Duration,
        diagnostics: Arc<ChatDiagnostics>,
    ) -> Self {
        let pool = Self::start_recording(api, session, url, cadence, initial_backoff, diagnostics);

        pool
    }

    fn start_recording(
        api: Api,
        session: &Session,
        url: String,
        cadence: Duration,
        initial_backoff: Duration,
        diagnostics: Arc<ChatDiagnostics>,
    ) -> Self {
        let (desired, rx) = watch::channel(Plan {
            notice_order: Vec::new(),
            whispers: None,
            whisper_retry: 0,
            raids: Default::default(),
            auth: Arc::new(session.socket_session()),
            rooms: Default::default(),
        });
        let joins = Arc::new(Mutex::new(Instant::now()));
        let badges = tokio::spawn(composer_badges::run(
            rx.clone(),
            joins.clone(),
            diagnostics.log.clone(),
        ))
        .abort_handle();
        let sweep = Arc::new(Sweep {
            previous: previous_sessions(),
            ..Sweep::default()
        });
        let worker = start_worker(
            api,
            rx,
            url,
            cadence,
            initial_backoff,
            joins.clone(),
            sweep.clone(),
            diagnostics,
        );
        Self {
            desired,
            joins,
            workers: vec![worker],

            badges,
        }
    }
    pub async fn action(
        &self,
        session: &Session,
        login: &str,
        broadcaster: &str,
        text: &str,
        current: impl FnOnce() -> bool,
    ) -> Result<(), &'static str> {
        let sink = self
            .desired
            .borrow()
            .rooms
            .get(broadcaster)
            .and_then(|rooms| rooms.get(login))
            .cloned()
            .ok_or(crate::locale::tr("Chat not found."))?;
        composer_badges::action(
            composer_badges::ENDPOINT,
            &self.joins,
            session,
            login,
            broadcaster,
            sink,
            text,
            current,
        )
        .await
    }
    pub fn whispers(&self, inbox: crate::whispers::Inbox) {
        self.desired.send_modify(|plan| plan.whispers = Some(inbox));
    }
    pub fn retry_whispers(&self) {
        self.desired.send_modify(|plan| plan.whisper_retry += 1);
    }
    pub fn track(&self, channels: BTreeMap<String, String>, emit: RaidSink) {
        self.desired.send_if_modified(|plan| {
            if plan.raids.channels == channels {
                return false;
            }
            if let Some(log) = crate::app_log::active() {
                log.event(
                    crate::app_log::Level::Info,
                    "raid_watch",
                    "targets_changed",
                    Some(("room_count", channels.len() as u64)),
                );
            }
            plan.raids = Raids {
                channels,
                emit: Some(emit),
            };
            true
        });
    }
    pub fn refresh(&self, session: &Session) {
        self.desired.send_if_modified(|plan| {
            if plan.auth.user_id() != session.user_id() || plan.auth.same_token(session) {
                return false;
            }
            plan.auth = Arc::new(session.socket_session());
            true
        });
    }
    pub fn join(&self, login: &str, id: &str, sink: Sink) {
        self.desired.send_modify(|plan| {

            #[cfg(not(test))]
            let notices_enabled = true;
            if notices_enabled && !plan.rooms.contains_key(id) {
                plan.notice_order.push(id.into());
            }
            plan.rooms
                .entry(id.into())
                .or_default()
                .insert(login.into(), sink);
        });
    }
    pub fn leave(&self, login: &str, id: &str) {
        self.desired.send_modify(|plan| {
            if let Some(rooms) = plan.rooms.get_mut(id) {
                rooms.remove(login);
                if rooms.is_empty() {
                    plan.rooms.remove(id);
                    plan.notice_order.retain(|room| room != id);
                }
            }
        });
    }
}

struct Connection {
    socket: Socket,
    session: String,
    previous_sessions: Vec<String>,
    keepalive: Duration,
}

impl Drop for Connection {
    fn drop(&mut self) {
        CONNECTIONS
            .lock()
            .unwrap()
            .retain(|id| id != &self.session && !self.previous_sessions.contains(id));
    }
}

async fn connect(url: String) -> Result<Connection, ()> {
    timeout(Duration::from_secs(10), async {
        let (mut socket, _) = connect_async(url).await.map_err(|_| ())?;
        let text = loop {
            match socket.next().await.ok_or(())?.map_err(|_| ())? {
                Message::Ping(_) | Message::Pong(_) => continue,
                Message::Text(text) => break text,
                _ => return Err(()),
            }
        };
        let welcome: Value = serde_json::from_str(&text).map_err(|_| ())?;
        if welcome["metadata"]["message_type"] != "session_welcome" {
            return Err(());
        }
        let data = &welcome["payload"]["session"];
        let session = data["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or(())?
            .to_owned();
        let keepalive = Duration::from_secs(
            data["keepalive_timeout_seconds"]
                .as_u64()
                .unwrap_or(30)
                .clamp(1, 120)
                + 3,
        );
        CONNECTIONS.lock().unwrap().push(session.clone());
        Ok(Connection {
            socket,
            session,
            previous_sessions: Vec::new(),
            keepalive,
        })
    })
    .await
    .map_err(|_| ())?
}

const HISTORY_LIMIT: usize = 128;
pub(crate) const SESSION_FILE: &str = "eventsub-sessions.json";
static SESSION_HISTORY: OnceLock<Mutex<SessionHistory>> = OnceLock::new();

struct SessionHistory {
    file: PathBuf,
    previous: HashSet<String>,
    recent: VecDeque<String>,
}

impl SessionHistory {
    fn load(base: &Path) -> Self {
        let file = base.join(SESSION_FILE);
        let mut recent: VecDeque<String> = crate::settings::read(&file).unwrap_or_default();
        while recent.len() > HISTORY_LIMIT {
            recent.pop_front();
        }
        let previous = recent.iter().cloned().collect();
        Self {
            file,
            previous,
            recent,
        }
    }

    fn record(&mut self, session: &str) {
        if session.len() > 256 || self.recent.contains(&session.to_owned()) {
            return;
        }
        self.recent.push_back(session.to_owned());
        if self.recent.len() > HISTORY_LIMIT {
            self.recent.pop_front();
        }
        let _ = crate::settings::write(&self.file, &self.recent);
    }
}

pub(crate) fn startup(base: &Path) {
    let _ = SESSION_HISTORY.set(Mutex::new(SessionHistory::load(base)));
}

async fn remember_session(session: &str) {
    if let Some(history) = SESSION_HISTORY.get() {
        let session = session.to_owned();
        let _ = tokio::task::spawn_blocking(move || history.lock().unwrap().record(&session)).await;
    }
}

fn previous_sessions() -> HashSet<String> {
    SESSION_HISTORY
        .get()
        .map(|history| history.lock().unwrap().previous.clone())
        .unwrap_or_default()
}

const TERMINAL_SOCKET_STATES: &[&str] = &[
    "websocket_disconnected",
    "websocket_failed_ping_pong",
    "websocket_received_inbound_traffic",
    "websocket_connection_unused",
    "websocket_internal_error",
    "websocket_network_timeout",
    "websocket_network_error",
    "websocket_failed_to_reconnect",
];

const SUBSCRIPTIONS: &str = "eventsub/subscriptions";

async fn delete_subscriptions(
    api: &Api,
    auth: &Session,
    ids: HashSet<String>,
    sweep: &Sweep,
) -> usize {
    let mut requests = futures_util::stream::iter(ids)
        .map(|id| async move {
            if sweep
                .limited_until()
                .is_some_and(|until| until > Instant::now())
            {
                return None;
            }
            api.chat_request(auth, Method::DELETE, SUBSCRIPTIONS)
                .query(&[("id", id)])
                .send_helix()
                .await
                .ok()
        })
        .buffer_unordered(32);
    let mut deleted = 0;
    while let Some(response) = requests.next().await {
        let Some(response) = response else { continue };
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            let duration = retry_delay(&response).unwrap_or(Duration::from_secs(10));
            sweep.limit(Instant::now() + duration);
            break;
        }
        if response.status().is_success() || response.status() == StatusCode::NOT_FOUND {
            deleted += 1;
        }
    }
    deleted
}

async fn stale_subscriptions(
    api: &Api,
    auth: &Session,
    previous: &HashSet<String>,
    limited_until: &mut Option<Instant>,
) -> Option<HashSet<String>> {
    let protected = CONNECTIONS.lock().unwrap().clone();
    let mut cursor = String::new();
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    loop {
        let mut call = api.chat_request(auth, Method::GET, SUBSCRIPTIONS);
        if !cursor.is_empty() {
            call = call.query(&[("after", &cursor)]);
        }
        let response = call.send_helix().await.ok()?;
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            *limited_until =
                Some(Instant::now() + retry_delay(&response).unwrap_or(Duration::from_secs(10)));
            return None;
        }
        let page: Value = response.error_for_status().ok()?.json().await.ok()?;
        for entry in page["data"].as_array()? {
            let transport = &entry["transport"];
            if transport["method"] == "websocket" {
                if let (Some(session), Some(id)) =
                    (transport["session_id"].as_str(), entry["id"].as_str())
                {
                    let status = entry["status"].as_str().unwrap_or_default();
                    if !session.is_empty()
                        && !id.is_empty()
                        && (TERMINAL_SOCKET_STATES.contains(&status)
                            || (status == "enabled" && previous.contains(session)))
                        && !protected.iter().any(|value| value == session)
                    {
                        candidates.push((session.to_owned(), id.to_owned()));
                    }
                }
            }
        }
        let Some(next) = page["pagination"]["cursor"]
            .as_str()
            .filter(|value| !value.is_empty())
        else {
            break;
        };
        if !seen.insert(next.to_owned()) {
            return None;
        }
        cursor = next.to_owned();
    }
    let active = CONNECTIONS.lock().unwrap();
    Some(
        candidates
            .into_iter()
            .filter_map(|(session, id)| (!active.contains(&session)).then_some(id))
            .collect(),
    )
}

#[derive(Default)]
struct Sweep {
    state: Mutex<SweepState>,
    previous: HashSet<String>,
}

#[derive(Default)]
struct SweepState {
    running: Option<watch::Receiver<()>>,
    last: Option<Instant>,
    limited_until: Option<Instant>,
}

impl Sweep {
    fn limited_until(&self) -> Option<Instant> {
        self.state.lock().unwrap().limited_until
    }

    fn limit(&self, until: Instant) {
        let mut state = self.state.lock().unwrap();
        state.limited_until = Some(
            state
                .limited_until
                .map_or(until, |current| current.max(until)),
        );
    }

    async fn clean(&self, api: &Api, auth: &Session, diagnostics: &ChatDiagnostics) {
        let requested = Instant::now();
        let _completion = loop {
            let mut running = {
                let mut state = self.state.lock().unwrap();
                match &state.running {
                    Some(active) if active.has_changed().is_ok() => active.clone(),
                    _ => {
                        if state.last.is_some_and(|last| {
                            last >= requested || last.elapsed() < Duration::from_secs(60)
                        }) {
                            return;
                        }
                        if state
                            .limited_until
                            .is_some_and(|until| until > Instant::now())
                        {
                            drop(state);
                            cleanup_log(diagnostics, "stale_cleanup_rate_limited", None);
                            return;
                        }
                        let (done, active) = watch::channel(());
                        state.running = Some(active);
                        break done;
                    }
                }
            };
            let _ = running.changed().await;
        };
        let mut limited_until = None;
        let result = timeout(Duration::from_secs(3), async {
            let Some(ids) =
                stale_subscriptions(api, auth, &self.previous, &mut limited_until).await
            else {
                return false;
            };
            let found = ids.len();
            cleanup_log(diagnostics, "stale_found", Some(found));
            let mut deleted = 0;
            for id in ids.into_iter().take(24) {
                if deleted > 0 {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                let response = api
                    .chat_request(auth, Method::DELETE, SUBSCRIPTIONS)
                    .query(&[("id", id)])
                    .send_helix()
                    .await;
                let Ok(response) = response else {
                    break;
                };
                if response.status() == StatusCode::TOO_MANY_REQUESTS {
                    limited_until = Some(
                        Instant::now() + retry_delay(&response).unwrap_or(Duration::from_secs(10)),
                    );
                    break;
                }
                if !response.status().is_success() && response.status() != StatusCode::NOT_FOUND {
                    break;
                }
                deleted += 1;
            }
            cleanup_log(diagnostics, "stale_deleted", Some(deleted));
            deleted == found
        })
        .await;
        self.state.lock().unwrap().last = Some(Instant::now());
        if let Some(until) = limited_until {
            self.limit(until);
        }
        if !matches!(result, Ok(true)) {
            cleanup_log(diagnostics, "stale_cleanup_incomplete", None);
        }
    }
}

fn cleanup_log(diagnostics: &ChatDiagnostics, code: &'static str, count: Option<usize>) {
    diagnostics.event(
        crate::app_log::Level::Info,
        code,
        count.map(|count| ("count", count as u64)),
    );
}

enum Outcome {
    Added(String, Option<(u64, u64)>),
    Deleted,
    Wait(Duration, WaitScope),
    Throttled,
    Superseded,
    Conflict,
    Denied(u16),
    Retry(u16),
}

enum WaitScope {
    Shared,
    Topic,
    Fallback,
}

fn retry_delay(response: &reqwest::Response) -> Option<Duration> {
    retry_headers(response.headers(), chrono::Utc::now().timestamp())
}

fn retry_headers(headers: &HeaderMap, now: i64) -> Option<Duration> {
    let value = |name: &str| headers.get(name)?.to_str().ok();
    let seconds = |name: &str| value(name)?.parse::<i64>().ok().filter(|value| *value >= 0);
    let date = |name: &str| {
        chrono::DateTime::parse_from_rfc2822(value(name)?)
            .ok()
            .map(|value| value.timestamp())
    };
    let now = date("date").unwrap_or(now);
    let retry_after = seconds("retry-after")
        .or_else(|| date("retry-after").map(|when| when.saturating_sub(now)))
        .filter(|delay| (0..=900).contains(delay));
    let reset = (seconds("ratelimit-remaining") == Some(0))
        .then(|| seconds("ratelimit-reset"))
        .flatten()
        .map(|when| when.saturating_sub(now))
        .filter(|delay| (0..=120).contains(delay))
        .map(|delay| delay + 1);
    retry_after
        .into_iter()
        .chain(reset)
        .max()
        .map(|delay| Duration::from_secs(delay.max(1) as u64))
}

fn record_change(diagnostics: &ChatDiagnostics, topic: usize, deleting: bool) {
    let operation = match (deleting, topic) {
        (true, _) => "delete",
        (false, RAID) => "raid_subscribe",
        _ => "subscribe",
    };
    diagnostics.operation(operation, None);

}

async fn refusal_reason(response: &mut reqwest::Response) -> &'static str {
    let mut body = Vec::new();
    while let Some(chunk) = match response.chunk().await {
        Ok(chunk) => chunk,
        Err(_) => return "unknown",
    } {
        if body.len() + chunk.len() > 4096 {
            return "unknown";
        }
        body.extend_from_slice(&chunk);
    }
    let Ok(data) = serde_json::from_slice::<Value>(&body) else {
        return "unknown";
    };
    let message = data["message"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().all(|word| message.contains(word));
    let limited = ["limit", "maximum", "exceed"]
        .iter()
        .any(|word| message.contains(word));
    if limited && has(&["type", "condition"]) {
        "type_condition_limit"
    } else if limited && has(&["cost"]) {
        "cost_limit"
    } else if limited
        && has(&["websocket", "subscription"])
        && (has(&["per websocket"]) || has(&["300"]))
    {
        "socket_subscription_limit"
    } else if limited && has(&["websocket"]) && (has(&["transport"]) || has(&["connection"])) {
        "websocket_limit"
    } else if has(&["rate limit"]) {
        "rate_limit"
    } else if has(&["oauth token"]) && (has(&["invalid"]) || has(&["missing"])) {
        "invalid_token"
    } else if has(&["missing", "authorization"]) || has(&["missing scope"]) {
        "missing_authorization"
    } else {
        "unknown"
    }
}

async fn change(
    api: Api,
    auth: Arc<Session>,
    session: String,
    topic: &'static str,
    key: Key,
    remove: Option<String>,
    diagnostics: Arc<ChatDiagnostics>,
) -> (Key, Outcome) {
    let call = if let Some(id) = &remove {
        api.chat_request(&auth, Method::DELETE, "eventsub/subscriptions")
            .query(&[("id", id)])
    } else {
        api.chat_request(&auth, Method::POST, "eventsub/subscriptions")
            .json(&json!({
                "type":topic,"version":"1","condition":condition(&key,auth.user_id()),
                "transport":{"method":"websocket","session_id":session}
            }))
    };
    let call = call.timeout(Duration::from_secs(8));
    let mut response = if key.0 == WHISPER {
        let response = call.send().await;
        crate::app_log::outcome("whisper", "subscription", &response);
        response
    } else {
        call.send_helix().await
    };
    if let Ok(response) = &mut response {
        if remove.is_none() && !response.status().is_success() {
            let status = response.status().as_u16();
            let reason = timeout(Duration::from_millis(250), refusal_reason(response))
                .await
                .unwrap_or("unknown");
            diagnostics.refused(topic, status, reason);
        }
    }
    let result = match response {
        Ok(response) if response.status() == StatusCode::TOO_MANY_REQUESTS => {
            match retry_delay(&response) {
                Some(delay) => {
                    let has_points = response
                        .headers()
                        .get("ratelimit-remaining")
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| value.parse::<u64>().ok())
                        .is_some_and(|remaining| remaining > 0);
                    let scope = if has_points {
                        WaitScope::Topic
                    } else {
                        WaitScope::Shared
                    };
                    Outcome::Wait(delay, scope)
                }
                None if response
                    .headers()
                    .get("ratelimit-remaining")
                    .is_some_and(|value| value == "0") =>
                {
                    Outcome::Wait(Duration::from_secs(10), WaitScope::Fallback)
                }
                None => Outcome::Throttled,
            }
        }
        Ok(response)
            if remove.is_some()
                && (response.status().is_success()
                    || response.status() == StatusCode::NOT_FOUND) =>
        {
            Outcome::Deleted
        }
        Ok(response) if response.status() == StatusCode::ACCEPTED && remove.is_none() => {
            match response.json::<Value>().await.ok().and_then(|data| {
                let sub = &data["data"][0];
                if sub["status"] != "enabled"
                    || sub["type"] != topic
                    || !condition(&key, auth.user_id())
                        .as_object()?
                        .iter()
                        .all(|(name, value)| sub["condition"][name] == *value)
                    || sub["transport"]["method"] != "websocket"
                    || sub["transport"]["session_id"] != session
                {
                    return None;
                }
                sub["id"].as_str().filter(|id| !id.is_empty()).map(|id| {
                    (
                        id.to_owned(),
                        data["total_cost"]
                            .as_u64()
                            .zip(data["max_total_cost"].as_u64()),
                    )
                })
            }) {
                Some((id, cost)) => Outcome::Added(id, cost),
                None => Outcome::Retry(202),
            }
        }
        Ok(response)
            if matches!(
                response.status(),
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
            ) =>
        {
            Outcome::Denied(response.status().as_u16())
        }
        Ok(response) if response.status() == StatusCode::CONFLICT && remove.is_none() => {
            Outcome::Conflict
        }
        Ok(response) => Outcome::Retry(response.status().as_u16()),
        Err(_) => Outcome::Retry(0),
    };
    (key, result)
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum RaidLimit {
    Capacity,
    Retry,
}

#[derive(Default)]
struct Registry {
    cost_full: bool,
    throttles: BTreeMap<Key, u32>,
    delete_throttles: BTreeMap<Key, u32>,
    delete_probe: Option<Instant>,
    delete_streak: u32,
    message_throttled: bool,
    last_broad_rejection: Option<usize>,
    raid_limit: Option<RaidLimit>,
    active: BTreeMap<Key, String>,
    blocked: BTreeMap<String, &'static str>,
    revoked: bool,
    retries: BTreeMap<Key, Instant>,
    failures: BTreeMap<Key, u8>,
    whisper_retry: u64,
    owners: BTreeMap<String, std::sync::Weak<Mutex<Room>>>,
    creating: Option<Key>,
    early: Vec<Value>,
    seen: HashSet<String>,
    order: VecDeque<String>,
}

impl Registry {
    fn reconcile(&mut self, plan: &Plan, auth: &mut Arc<Session>) {
        if !plan.auth.same_token(auth) {
            *auth = plan.auth.clone();
            self.blocked.clear();
            self.revoked = false;
            self.failures.clear();
            self.retries.retain(|key, _| {
                self.throttles.contains_key(key) || self.delete_throttles.contains_key(key)
            });
        }
        if self.whisper_retry != plan.whisper_retry {
            self.whisper_retry = plan.whisper_retry;
            let key = (WHISPER, plan.auth.user_id().to_owned());
            self.failures.remove(&key);
            self.clear_whisper_retry(&key);
        }
        self.sync(plan);
        if plan.rooms.is_empty() {
            self.message_throttled = false;
        }
        self.throttles.retain(|key, _| plan.contains(key));
        if plan.raids.channels.is_empty() {
            self.report_raid_limit(plan, None);
        }
    }
    fn clear_whisper_retry(&mut self, key: &Key) {
        if !self.throttles.contains_key(key) {
            self.retries.remove(key);
        }
    }

    fn abandon_create(&mut self, plan: &Plan) {
        let Some((0, id)) = self.creating.take() else {
            return;
        };
        if let Some(rooms) = plan.rooms.get(&id) {
            for sink in rooms.values() {
                let mut room = sink.lock().unwrap();
                if room.phase == "subscribing" {
                    room.phase = if self.message_throttled {
                        "limited"
                    } else {
                        "preparing"
                    };
                    room.dirty = true;
                }
            }
        }
    }

    fn lost(&mut self, plan: &Plan, phase: &'static str) {
        if plan.whispers.is_some() {
            let key = (WHISPER, plan.auth.user_id().to_owned());
            if self
                .retries
                .get(&key)
                .is_none_or(|at| *at <= Instant::now())
            {
                self.fail(plan, key, phase);
            }
        }
        for id in plan.rooms.keys() {
            let key = (0, id.clone());
            if self.exhausted(&key) || self.blocked.contains_key(id) {
                continue;
            }
            if self.active.contains_key(&key) {
                plan.phase(id, "disconnected");
            }
        }
    }
    fn exhausted(&self, key: &Key) -> bool {
        self.failures.get(key).copied().unwrap_or_default() >= 3
    }
    fn wanted(&self, plan: &Plan) -> bool {
        if self.revoked {
            return false;
        }
        plan.whispers.is_some()
            || plan
                .raids
                .channels
                .keys()
                .any(|id| !self.exhausted(&(RAID, id.clone())))
            || plan
                .rooms
                .keys()
                .any(|id| !self.blocked.contains_key(id) && !self.exhausted(&(0, id.clone())))
    }
    fn fail(&mut self, plan: &Plan, key: Key, phase: &'static str) {
        let count = self.failures.entry(key.clone()).or_default();
        *count = count.saturating_add(1);
        let delay = if key.0 == WHISPER {
            whisper_receiving(plan, false);
            Duration::from_secs((1 << (*count).min(6)).min(60))
        } else {
            Duration::from_secs(u64::from(*count) * 2)
        };
        if key.0 == 0 && !self.active.contains_key(&key) {
            plan.phase(&key.1, if *count >= 3 { "failed" } else { phase });
        }
        let raid = key.0 == RAID;
        self.retries.insert(key, Instant::now() + delay);
        if raid {
            self.capacity(plan);
        }
    }
    fn throttle_delay(count: &mut u32) -> Duration {
        *count = (*count + 1).min(4);
        Duration::from_secs((10 << (*count - 1)).min(60))
    }

    fn throttle_delete(&mut self, key: Key, minimum: Instant) -> Duration {
        let delay = Self::throttle_delay(self.delete_throttles.entry(key.clone()).or_default());
        self.retries
            .insert(key, minimum.max(Instant::now() + delay));
        self.delete_probe = Some(Instant::now() + probe_delay(&mut self.delete_streak));
        delay
    }

    fn throttle(&mut self, plan: &Plan, key: Key, minimum: Instant) -> Duration {
        let delay = Self::throttle_delay(self.throttles.entry(key.clone()).or_default());
        self.defer(plan, key, minimum.max(Instant::now() + delay));
        delay
    }

    fn defer(&mut self, plan: &Plan, key: Key, until: Instant) {
        if key.0 == 0 && !self.active.contains_key(&key) {
            plan.phase(&key.1, "limited");
        }
        if key.0 == WHISPER && !self.active.contains_key(&key) {
            whisper_receiving(plan, false);
        }
        self.retries.insert(key, until);
    }

    fn next(&self, plan: &Plan, allow_create: bool) -> Option<(Key, Option<String>)> {
        let eligible = |key: &Key| {
            (key.0 == WHISPER || !self.exhausted(key))
                && self
                    .retries
                    .get(key)
                    .is_none_or(|time| *time <= Instant::now())
        };
        let mut tracked = 0;
        let mut removal = None;
        for (key, id) in &self.active {
            let remove = if key.0 == RAID {
                if !plan.contains(key) {
                    true
                } else {
                    tracked += 1;
                    tracked > plan.raid_limit()
                }
            } else {
                !plan.contains(key) || (key.0 != WHISPER && self.blocked.contains_key(&key.1))
            };
            if remove
                && (key.0 != NOTICE
                    || self.blocked.contains_key(&key.1)
                    || self.active.len() >= LIMIT
                    || !plan.rooms.contains_key(&key.1))
                && eligible(key)
                && self.delete_probe.is_none_or(|at| at <= Instant::now())
                && removal
                    .as_ref()
                    .is_none_or(|(previous, _)| self.retries.get(key) < self.retries.get(previous))
            {
                removal = Some((key.clone(), Some(id.clone())));
            }
        }
        if removal.is_some() {
            return removal;
        }
        if !allow_create || self.active.len() >= LIMIT {
            return None;
        }
        if self.retries.is_empty()
            && self.active.len()
                == plan.rooms.len() * TOPICS.len()
                    + plan.notice_rooms().count()
                    + plan.raids.channels.len()
                    + usize::from(plan.whispers.is_some())
        {
            return None;
        }
        if plan.whispers.is_some() {
            let key = (WHISPER, plan.auth.user_id().to_owned());
            if !self.active.contains_key(&key) && eligible(&key) {
                return Some((key, None));
            }
        }
        let notice = || {
            plan.notice_rooms()
                .filter(|id| {
                    !self.blocked.contains_key(*id) && self.active.contains_key(&(0, (*id).clone()))
                })
                .map(|id| (NOTICE, id.clone()))
                .find(|key| !self.active.contains_key(key) && eligible(key))
                .map(|key| (key, None))
        };
        let topics = &[0, RAID, 1, 2, 3];
        let start = self
            .last_broad_rejection
            .and_then(|last| topics.iter().position(|&topic| topic == last))
            .map_or(0, |last| last + 1);
        for &topic in topics[start..].iter().chain(&topics[..start]) {
            if topic == RAID {
                if self.last_broad_rejection == Some(RAID) {
                    if let Some(notice) = notice() {
                        return Some(notice);
                    }
                }
                if !self.cost_full && tracked < plan.raid_limit() {
                    let key = plan
                        .raids
                        .channels
                        .keys()
                        .map(|id| (RAID, id.clone()))
                        .filter(|key| !self.active.contains_key(key) && eligible(key))
                        .min_by_key(|key| self.retries.get(key));
                    if let Some(key) = key {
                        return Some((key, None));
                    }
                }
                continue;
            }
            let key = plan
                .rooms
                .keys()
                .filter(|id| {
                    !self.blocked.contains_key(*id)
                        && (topic == 0 || self.active.contains_key(&(0, (*id).clone())))
                })
                .map(|id| (topic, id.clone()))
                .filter(|key| !self.active.contains_key(key) && eligible(key))
                .min_by_key(|key| self.retries.get(key));
            if let Some(key) = key {
                return Some((key, None));
            }
        }
        notice()
    }
    fn sync(&mut self, plan: &Plan) {
        if self.revoked {
            for id in plan.rooms.keys() {
                plan.phase(id, "permission");
            }
            return;
        }
        self.owners.retain(|id, _| plan.rooms.contains_key(id));
        self.failures
            .retain(|key, _| plan.contains(key) || self.active.contains_key(key));
        for (id, rooms) in &plan.rooms {
            if !self.owners.get(id).is_some_and(|owner| {
                rooms
                    .values()
                    .any(|sink| owner.as_ptr() == Arc::as_ptr(sink))
            }) {
                self.owners
                    .insert(id.clone(), Arc::downgrade(rooms.values().next().unwrap()));
                self.failures
                    .retain(|key, _| matches!(key.0, RAID | WHISPER) || key.1 != *id);
                self.retries
                    .retain(|key, _| matches!(key.0, RAID | WHISPER) || key.1 != *id);
                self.blocked.remove(id);
            }
        }
        self.blocked.retain(|id, _| plan.rooms.contains_key(id));
        self.retries
            .retain(|key, _| plan.contains(key) || self.active.contains_key(key));
        for id in plan.rooms.keys() {
            if let Some(phase) = self.blocked.get(id) {
                plan.phase(id, phase);
            } else if self.active.contains_key(&(0, id.clone())) {
                plan.phase(id, "ready");
            }
        }
    }
    fn acknowledge(&mut self, plan: &Plan, key: Key, id: String) {
        self.creating = None;
        self.failures.remove(&key);
        self.retries.remove(&key);
        self.throttles.remove(&key);
        if key.0 == 0 && plan.contains(&key) && !self.blocked.contains_key(&key.1) {
            plan.phase(&key.1, "ready");
        }
        if key.0 == WHISPER {
            whisper_receiving(plan, true);
        }
        self.active.insert(key, id);
        for event in std::mem::take(&mut self.early) {
            self.route(plan, &event);
        }
    }
    fn update_waiting(&self, plan: &Plan, limited: bool) {
        if self.revoked {
            return;
        }
        for (id, rooms) in &plan.rooms {
            let key = (0, id.clone());
            if self.active.contains_key(&key)
                || self.retries.contains_key(&key)
                || self.exhausted(&key)
                || self.blocked.contains_key(id)
            {
                continue;
            }
            for sink in rooms.values() {
                let mut room = sink.lock().unwrap();
                let phase = match (limited || self.message_throttled, room.phase) {
                    (true, "" | "preparing") => "limited",
                    (false, "limited") => "preparing",
                    _ => continue,
                };
                room.phase = phase;
                room.dirty = true;
            }
        }
    }
    fn stale_subscription(&self, plan: &Plan) -> bool {
        self.active.keys().any(|key| {
            key.0 != NOTICE
                && self.exhausted(key)
                && (!plan.contains(key)
                    || (key.0 != RAID && key.0 != WHISPER && self.blocked.contains_key(&key.1)))
        })
    }
    fn capacity(&mut self, plan: &Plan) {
        if self.active.len() >= LIMIT
            && !self
                .active
                .keys()
                .any(|key| key.0 == NOTICE && !plan.contains(key))
        {
            for id in plan.rooms.keys() {
                let key = (0, id.clone());
                if !self.active.contains_key(&key) && !self.exhausted(&key) {
                    plan.phase(id, "subscriptionlimit");
                }
            }
        }
        let count = self
            .active
            .keys()
            .filter(|key| key.0 == RAID && plan.contains(key))
            .count();
        let requested = plan.raids.channels.len();
        let reason = if count == requested {
            None
        } else if requested > plan.raid_limit() || self.cost_full {
            Some(RaidLimit::Capacity)
        } else if self.throttles.keys().any(|key| {
            key.0 == RAID
                && plan.contains(key)
                && !self.active.contains_key(key)
                && !self.exhausted(key)
        }) {
            Some(RaidLimit::Retry)
        } else {
            None
        };
        self.report_raid_limit(plan, reason);
    }
    fn report_raid_limit(&mut self, plan: &Plan, reason: Option<RaidLimit>) {
        if self.raid_limit == reason {
            return;
        }
        self.raid_limit = reason;
        if let Some(emit) = &plan.raids.emit {
            emit(json!({"limit":reason}));
        }
    }
    fn route(&mut self, plan: &Plan, value: &Value) {
        if self.revoked {
            return;
        }
        let payload = &value["payload"];
        let sub = &payload["subscription"];
        let (topic, id) = if sub["type"] == WHISPER_TOPIC {
            (WHISPER, sub["condition"]["user_id"].as_str())
        } else if sub["type"] == RAID_TOPIC {
            (RAID, sub["condition"]["from_broadcaster_user_id"].as_str())
        } else {
            let topic = if sub["type"] == NOTICE_TOPIC {
                NOTICE
            } else if let Some(topic) = TOPICS.iter().position(|name| sub["type"] == *name) {
                topic
            } else {
                return;
            };
            if sub["condition"]["user_id"] != plan.auth.user_id() {
                return;
            }
            (topic, sub["condition"]["broadcaster_user_id"].as_str())
        };
        let Some(id) = id else { return };
        let key = (topic, id.to_owned());
        if topic == WHISPER && !plan.contains(&key) {
            return;
        }
        if self.creating.as_ref() == Some(&key) {
            if self.early.len() < 64 {
                self.early.push(value.clone());
            }
            return;
        }
        if self
            .active
            .get(&key)
            .is_none_or(|expected| sub["id"] != *expected)
        {
            return;
        }
        if value["metadata"]["message_type"] == "revocation" {
            self.active.remove(&key);
            if topic == NOTICE {
                self.failures.insert(key, 3);
                return;
            }
            if sub["status"] == "authorization_revoked" {
                whisper_receiving(plan, false);
                self.revoked = true;
                self.active.clear();
                self.sync(plan);
                return;
            }
            if topic == WHISPER {
                self.fail(plan, key, "disconnected");
                return;
            }
            if topic != 0 {
                if topic == RAID {
                    self.cost_full = false;
                }
                self.failures.insert(key, 3);
                return;
            }
            self.blocked.insert(id.into(), "permission");
            plan.phase(id, "permission");
            return;
        }
        if let Some(mid) = value["metadata"]["message_id"].as_str() {
            if !self.seen.insert(mid.to_owned()) {
                return;
            }
            self.order.push_back(mid.to_owned());
            if self.order.len() > 8192 {
                self.seen.remove(&self.order.pop_front().unwrap());
            }
        }
        if topic == WHISPER {
            if let (Some(inbox), Some(change)) = (&plan.whispers, crate::whispers::event(id, value))
            {
                let _ = inbox.send(change);
            }
            return;
        }
        if topic == RAID {
            let event = &payload["event"];
            let meta = &value["metadata"];
            let Some(from) = plan.raids.channels.get(id) else {
                return;
            };
            let Some(to) = event["to_broadcaster_user_login"].as_str() else {
                return;
            };
            if event["from_broadcaster_user_id"] != id
                || event["from_broadcaster_user_login"] != *from
                || !crate::chat::valid_login(to)
                || from == to
            {
                return;
            }
            if let Some(emit) = &plan.raids.emit {
                emit(
                    json!({"id":meta["message_id"],"timestamp":meta["message_timestamp"],"from":from,"to":to,"sourceId":id,"targetId":event["to_broadcaster_user_id"],"name":event["to_broadcaster_user_name"]}),
                );
            }
            return;
        }
        if self.blocked.contains_key(id) || payload["event"]["broadcaster_user_id"] != id {
            return;
        }
        let Some(rooms) = plan.rooms.get(id) else {
            return;
        };
        let mut delivered = Vec::new();
        for sink in rooms.values() {
            let mut room = sink.lock().unwrap();
            if room.receive_event(
                id,
                plan.auth.user_id(),
                payload,
                value["metadata"]["message_timestamp"].as_str(),
            ) {
                if topic == 0 {
                    delivered.push(sink.clone());
                }
                room.dirty = true;
            }
        }
        if !delivered.is_empty() {
            if let Some(name) =
                crate::runtime::social::chat(plan.auth.user_id(), payload, &delivered)
            {
                for sink in delivered {
                    let mut room = sink.lock().unwrap();
                    if let Some(line) = room
                        .lines
                        .iter_mut()
                        .find(|l| payload["event"]["message_id"] == l.id)
                    {
                        line.automatic = Some(name.clone());
                        room.dirty = true;
                    }
                }
            }
        }
    }
}

fn handover(value: &str, endpoint: &str) -> Option<String> {

    let _ = endpoint;
    let url = url::Url::parse(value).ok()?;
    (url.origin().ascii_serialization() == "wss://eventsub.wss.twitch.tv"
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| value.into())
}

fn start_worker(
    api: Api,
    desired: watch::Receiver<Plan>,
    endpoint: String,
    cadence: Duration,
    initial_backoff: Duration,
    joins: Arc<Mutex<Instant>>,
    sweep: Arc<Sweep>,
    diagnostics: Arc<ChatDiagnostics>,
) -> Arc<WorkerControl> {
    let control = supervise_worker(diagnostics.clone(), move |stopping| {
        run(
            api.clone(),
            desired.clone(),
            endpoint.clone(),
            cadence,
            initial_backoff,
            joins.clone(),
            sweep.clone(),
            diagnostics.clone(),
            stopping,
        )
    });
    let mut workers = WORKERS.lock().unwrap();
    workers.retain(|worker| worker.strong_count() > 0);
    workers.push(Arc::downgrade(&control));
    control
}

fn supervise_worker<F>(
    diagnostics: Arc<ChatDiagnostics>,
    mut run_worker: impl FnMut(watch::Receiver<WorkerState>) -> F + Send + 'static,
) -> Arc<WorkerControl>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let (state, mut stopping) = watch::channel(WorkerState::Running);
    let (drained, completion) = watch::channel(true);
    let task = tokio::spawn(async move {
        loop {
            drained.send_replace(false);
            let running = *stopping.borrow() == WorkerState::Running;
            if running {
                let run = run_worker(stopping.clone());
                tokio::select! {
                    biased;
                    _ = stopping.wait_for(|state| state.cancelled()) => {}
                    _ = run => {}
                }
            }
            #[cfg(any(windows, test))]
            let paused = !running || stopping.borrow().updating();
            drained.send_replace(true);
            #[cfg(any(windows, test))]
            if paused
                && stopping
                    .wait_for(|state| !state.updating())
                    .await
                    .is_ok_and(|state| *state == WorkerState::Running)
            {
                continue;
            }
            break;
        }
    });
    Arc::new(WorkerControl {
        state,
        drained: completion,
        abort: task.abort_handle(),
        diagnostics,
    })
}

async fn wait_to_stop(stop: &mut watch::Receiver<WorkerState>) {
    let _ = stop.wait_for(|state| *state != WorkerState::Running).await;
}

fn probe_delay(streak: &mut u32) -> Duration {
    *streak = (*streak + 1).min(6);
    Duration::from_secs((1 << *streak).min(60))
}

async fn run(
    api: Api,
    mut desired: watch::Receiver<Plan>,
    endpoint: String,
    cadence: Duration,
    initial_backoff: Duration,
    joins: Arc<Mutex<Instant>>,
    sweep: Arc<Sweep>,
    diagnostics: Arc<ChatDiagnostics>,
    mut stop: watch::Receiver<WorkerState>,
) {
    let mut next = Instant::now();
    let mut probe_at = Instant::now();
    let mut reconnect_delay = initial_backoff;
    let mut subscribed_reconnect_delay = initial_backoff;
    let mut throttle_streak = 0u32;
    let mut registry = Registry::default();
    let mut auth = desired.borrow().auth.clone();
    loop {
        registry.active.clear();
        registry.delete_throttles.clear();
        registry.delete_probe = None;
        registry.delete_streak = 0;
        diagnostics.reset_session();
        diagnostics.queue(
            &desired.borrow(),
            &registry,
            probe_at
                .max(sweep.limited_until().unwrap_or(probe_at))
                .saturating_duration_since(Instant::now()),
        );
        registry.cost_full = false;
        registry.reconcile(&desired.borrow_and_update(), &mut auth);
        while !registry.wanted(&desired.borrow()) {
            registry.message_throttled = false;
            reconnect_delay = initial_backoff;
            subscribed_reconnect_delay = initial_backoff;
            next = Instant::now();
            tokio::select! {
                _ = wait_to_stop(&mut stop) => return,
                changed = desired.changed() => if changed.is_err() { return; },
            }
            registry.reconcile(&desired.borrow_and_update(), &mut auth);
        }
        let mut wall_start = std::time::SystemTime::now();
        loop {
            let now = Instant::now();
            let whisper_retry = {
                let plan = desired.borrow();
                (plan.rooms.is_empty() && plan.raids.channels.is_empty())
                    .then(|| {
                        registry
                            .retries
                            .get(&(WHISPER, plan.auth.user_id().to_owned()))
                            .copied()
                    })
                    .flatten()
            };
            let cooldown = sweep.limited_until().unwrap_or(now);
            let retry_at = whisper_retry
                .map_or(next, |retry| retry.max(next))
                .max(cooldown)
                .max(probe_at);
            registry.update_waiting(&desired.borrow(), now < cooldown.max(probe_at));
            if now >= retry_at {
                break;
            }
            tokio::select! {
                _ = wait_to_stop(&mut stop) => return,
                _ = sleep_until(retry_at.min(now + Duration::from_secs(1))) => {}
                changed = desired.changed() => {
                    if changed.is_err() { return; }
                    let plan = desired.borrow_and_update();
                    let manual = registry.whisper_retry != plan.whisper_retry;
                    registry.reconcile(&plan, &mut auth);
                    if manual { next = Instant::now(); }
                }
                _ = diagnostics.retry.notified() => {
                    next = Instant::now();
                    registry.clear_whisper_retry(&(WHISPER, auth.user_id().to_owned()));
                }
            }
            if wall_start.elapsed().unwrap_or_default() > Duration::from_secs(3) {
                next = Instant::now();
                registry.clear_whisper_retry(&(WHISPER, auth.user_id().to_owned()));
            }
            wall_start = std::time::SystemTime::now();
        }
        registry.reconcile(&desired.borrow_and_update(), &mut auth);
        if !registry.wanted(&desired.borrow()) {
            continue;
        }
        diagnostics.session("connecting");
        tokio::select! {
            biased;
            _ = wait_to_stop(&mut stop) => return,
            _ = sweep.clean(&api, &auth, &diagnostics) => {}
        }
        registry.reconcile(&desired.borrow_and_update(), &mut auth);
        if !registry.wanted(&desired.borrow())
            || sweep
                .limited_until()
                .is_some_and(|until| until > Instant::now())
        {
            continue;
        }
        let connection = tokio::select! {
            biased;
            _ = wait_to_stop(&mut stop) => return,
            connection = connect(endpoint.clone()) => connection,
        };
        let Ok(mut conn) = connection else {
            diagnostics.session("handshake_failed");
            let plan = desired.borrow();
            for id in plan.rooms.keys() {
                if !registry.exhausted(&(0, id.clone())) && !registry.blocked.contains_key(id) {
                    plan.phase(id, "handshake");
                }
            }
            registry.lost(&plan, "handshake");
            next = Instant::now() + reconnect_delay;
            reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(60));
            continue;
        };
        remember_session(&conn.session).await;
        next = Instant::now();
        let mut subscribed_since = None;
        let mut ordinary_disconnect = false;
        diagnostics.session("connected");
        let mut deadline = Instant::now() + conn.keepalive;
        let mut pending = FuturesUnordered::new();
        let mut old_closed = false;
        let mut transfer = FuturesUnordered::new();
        let mut events = tokio::time::interval(cadence.min(Duration::from_millis(50)));
        events.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        registry.creating = None;
        registry.early.clear();
        let mut request_auth = auth.clone();
        let mut request_owner: Option<Weak<Mutex<Room>>> = None;

        loop {
            if registry.stale_subscription(&desired.borrow()) {
                diagnostics.operation("stale_subscriptions_reconnecting", None);
                break;
            }
            let idle = {
                let plan = desired.borrow();
                plan.empty() || (registry.active.is_empty() && !registry.wanted(&plan))
            };
            if idle {
                break;
            }
            tokio::select! {
                biased;
                _=wait_to_stop(&mut stop)=>break,
                _=diagnostics.retry.notified()=>{},
                result=desired.changed()=>{
                    if result.is_err(){break;}
                    let plan = desired.borrow_and_update();
                    registry.reconcile(&plan,&mut auth);
                    if !registry.active.keys().any(|key| plan.contains(key)) {
                        subscribed_since = None;
                    }
                }
                _=sleep_until(deadline), if !old_closed=>{
                    diagnostics.session("keepalive_timeout");
                    registry.message_throttled = false;
                    if transfer.is_empty(){
                        ordinary_disconnect = true;
                        break;
                    }
                    old_closed=true;
                }
                _=events.tick(), if pending.is_empty() && transfer.is_empty()=>{
                    let now = Instant::now();
                    let plan = desired.borrow();
                    let cooldown = sweep.limited_until().unwrap_or(now);
                    let paced_until = next.max(cooldown).max(probe_at).max(*joins.lock().unwrap());
                    diagnostics.queue(&plan, &registry, paced_until.saturating_duration_since(now));
                    registry.update_waiting(&plan, now < cooldown.max(probe_at));
                    if now < next.max(cooldown) || !plan.auth.same_token(&auth) {continue;}
                    registry.capacity(&plan);
                    let selected = registry.next(&plan, now >= probe_at);
                    drop(plan);
                    if let Some((key,remove))=selected {
                        if remove.is_none() {
                            let mut allowed = joins.lock().unwrap();
                            if Instant::now() < *allowed {continue;}
                            *allowed = Instant::now() + cadence;
                        }
                        let spacing=if remove.is_some(){
                            Duration::from_millis(100).min(cadence)
                        }else{
                            cadence + cadence.min(Duration::from_millis(50))
                        };
                        registry.early.clear();
                        registry.creating=remove.is_none().then(||key.clone());
                        record_change(&diagnostics, key.0, remove.is_some());
                        request_auth = auth.clone();
                        request_owner = registry.owners.get(&key.1).filter(|_| key.0 < RAID || key.0 == NOTICE).cloned();
                        let (api, auth, session, desired) = (api.clone(), auth.clone(), conn.session.clone(), desired.clone());
                        let owner = request_owner.clone();
                        let request_diagnostics = diagnostics.clone();
                        pending.push(async move {
                            let topic = {
                                let plan = desired.borrow();
                                if remove.is_none() {
                                    if !plan.wants_create(&key, owner.as_ref()) || !auth.same_token(&plan.auth) {
                                        return (key, Outcome::Superseded);
                                    }
                                    if key.0 == 0 {
                                        plan.phase(&key.1, "subscribing");
                                    }
                                }
                                plan.topic(key.0)
                            };
                            change(api, auth, session, topic, key, remove, request_diagnostics).await
                        });
                        next=Instant::now()+spacing;
                    }
                }
                Some((key,outcome))=pending.next(), if !pending.is_empty()=>{
                    let plan=desired.borrow();
                    let creating = registry.creating.take().is_some();
                    if !matches!(outcome,Outcome::Added(..)){registry.early.clear();}
                    let wanted = plan.wants_create(&key, request_owner.as_ref());
                    if creating && (!wanted || !request_auth.same_token(&plan.auth))
                        && !matches!(outcome, Outcome::Added(..) | Outcome::Wait(..) | Outcome::Throttled)
                    {
                        continue;
                    }
                    if creating && wanted && key.0 == 0
                        && matches!(outcome, Outcome::Added(..) | Outcome::Denied(_) | Outcome::Conflict)
                    {
                        registry.message_throttled = false;
                    }
                    if key.0 == NOTICE && !matches!(outcome, Outcome::Added(..) | Outcome::Deleted | Outcome::Superseded) {
                        match outcome {
                            Outcome::Denied(_) if creating => { registry.failures.insert(key, 3); }
                            Outcome::Wait(delay, _) if !creating => { registry.throttle_delete(key, Instant::now() + delay); }
                            Outcome::Throttled if !creating => { registry.throttle_delete(key, Instant::now()); }
                            Outcome::Wait(delay, _) => { registry.throttle(&plan, key, Instant::now() + delay); }
                            Outcome::Throttled => { registry.throttle(&plan, key, Instant::now()); }
                            _ if creating => registry.fail(&plan, key, "retrying"),
                            _ => { registry.throttle(&plan, key, Instant::now()); }
                        }
                        continue;
                    }
                    match outcome {
                        Outcome::Superseded=>{}
                        Outcome::Added(id,cost)=>{
                            diagnostics.cost(cost);
                            diagnostics.operation("added", Some(202));
                            if let Some((total,max)) = cost.filter(|_| key.0 != NOTICE) {
                                registry.cost_full = total >= max.min(COST_LIMIT as u64);
                            }
                            if registry.revoked {
                                registry.active.insert(key, id);
                                break;
                            }
                            let message_accepted = key.0 == 0;
                            registry.acknowledge(&plan,key.clone(),id);
                            let core_throttled = registry.throttles.keys().any(|key| key.0 != NOTICE);
                            if message_accepted || (key.0 != NOTICE && !core_throttled) {
                                registry.last_broad_rejection = None;
                            }
                            if key.0 != NOTICE && !core_throttled {
                                throttle_streak = 0;
                            }
                            if registry.active.keys().any(|key| plan.contains(key)) {
                                if wanted {
                                    subscribed_since.get_or_insert_with(Instant::now);
                                }
                            } else {
                                subscribed_since = None;
                            }
                        }
                        Outcome::Deleted=>{
                            diagnostics.operation("deleted", None);
                            if key.0 == RAID {registry.cost_full=false;}
                            registry.failures.remove(&key);
                            registry.active.remove(&key);
                            registry.delete_throttles.remove(&key);
                            registry.throttles.remove(&key);
                            if registry.delete_throttles.is_empty() {
                                registry.delete_streak = 0;
                            }
                            if !registry.active.keys().any(|key| plan.contains(key)) {
                                subscribed_since = None;
                            }
                            registry.retries.remove(&key);
                        }
                        Outcome::Denied(code)=>{
                            diagnostics.operation(
                                if (1..TOPICS.len()).contains(&key.0) { "chat_control_denied" } else { "denied" },
                                Some(code),
                            );
                            if registry.active.contains_key(&key){break;}
                            if key.0 == WHISPER {registry.fail(&plan,key,"permission");continue;}
                            if key.0 != 0 {
                                let raid = key.0 == RAID;
                                registry.failures.insert(key,3);
                                if raid { registry.capacity(&plan); }
                                continue;
                            }
                            let phase = if code == 401 { "retrying" } else { "permission" };
                            if code == 401 {
                                registry.fail(&plan, key, phase);
                            } else {
                                plan.phase(&key.1, phase);
                                registry.blocked.insert(key.1, phase);
                            }
                        }
                        Outcome::Retry(code)=>{
                            if creating && wanted && key.0 == 0 {
                                registry.message_throttled = false;
                            }
                            diagnostics.operation("request_failed", Some(code));
                            registry.fail(&plan,key,"retrying");
                        },
                        Outcome::Conflict=>{
                            diagnostics.operation("conflict_reconnecting", Some(409));
                            registry.fail(&plan,key,"retrying");
                            break;
                        },
                        Outcome::Throttled | Outcome::Wait(..)=>{
                            let now = Instant::now();
                            let (duration, scope) = match outcome {
                                Outcome::Wait(duration, scope) => (duration, Some(scope)),
                                _ => (Duration::ZERO, None),
                            };
                            let until = now + duration;
                            let broad = registry.active.is_empty()
                                || registry.throttles.keys().any(|other| other.0 != NOTICE && *other != key);
                            let shared = match scope {
                                Some(WaitScope::Shared | WaitScope::Fallback) => true,
                                Some(WaitScope::Topic) => creating && broad,
                                None => false,
                            };
                            if shared {
                                sweep.limit(until);
                            }
                            if creating && broad {
                                registry.last_broad_rejection = Some(key.0);
                                probe_at = (now + probe_delay(&mut throttle_streak)).max(until);
                            }
                            registry.message_throttled |= creating && wanted && key.0 == 0
                                && (shared || now < probe_at);
                            let backoff = if !creating {
                                Some(registry.throttle_delete(key, until))
                            } else if wanted {
                                Some(registry.throttle(&plan, key, until.max(probe_at)))
                            } else {
                                None
                            };
                            match scope {
                                Some(WaitScope::Shared | WaitScope::Topic) => diagnostics.rate(duration, backoff, shared),
                                _ => diagnostics.throttled(backoff.unwrap_or(duration).max(duration)),
                            }
                            registry.update_waiting(&plan, shared || now < probe_at);
                            registry.capacity(&plan);
                        }
                    }
                }
                Some(result)=transfer.next(), if !transfer.is_empty() && pending.is_empty()=>{
                    let Ok(mut new): Result<Connection, ()> = result else {break};
                    old_closed=false;
                    diagnostics.session("transferred");
                    let _ = timeout(Duration::from_millis(100), conn.socket.close(None)).await;
                    std::mem::swap(&mut new.previous_sessions, &mut conn.previous_sessions);
                    new.previous_sessions.push(std::mem::take(&mut conn.session));
                    remember_session(&new.session).await;
                    conn=new;
                    deadline=Instant::now()+conn.keepalive;
                }
                message=conn.socket.next(), if !old_closed=>{
                    let text=match message {
                        Some(Ok(Message::Text(text)))=>text,
                        Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == 4003 && transfer.is_empty()=>break,
                        Some(Ok(Message::Close(_)))|None|Some(Err(_))=>{
                            registry.message_throttled = false;
                            if transfer.is_empty(){
                                ordinary_disconnect = true;
                                break;
                            }
                            old_closed=true;
                            continue;
                        }
                        _=>continue,
                    };
                    let Ok(value)=serde_json::from_str::<Value>(&text) else {continue};
                    let kind = value["metadata"]["message_type"].as_str();
                    if matches!(kind, Some("session_keepalive" | "session_reconnect" | "notification" | "revocation")) {
                        deadline=Instant::now()+conn.keepalive;
                    }
                    match kind {
                        Some("session_reconnect") if transfer.is_empty()=>{
                            let Some(next_url)=value["payload"]["session"]["reconnect_url"].as_str().and_then(|s|handover(s,&endpoint)) else {break};
                            transfer.push(connect(next_url));
                        }
                        Some("notification"|"revocation")=>{
                            let before = registry.active.len();
                            let plan = desired.borrow();
                            registry.route(&plan,&value);
                            if kind == Some("revocation") && !registry.active.keys().any(|key| plan.contains(key)) {
                                subscribed_since = None;
                            }
                            let sub = &value["payload"]["subscription"];
                            if kind == Some("revocation") && !registry.revoked && registry.active.len() < before
                                && TOPICS[1..].iter().any(|topic| sub["type"] == *topic)
                            {
                                diagnostics.operation("chat_control_revoked", None);
                            }
                        },
                        _=>{}
                    }
                }
            }
        }
        registry.abandon_create(&desired.borrow());
        let held_subscription = subscribed_since.is_some()
            && registry
                .active
                .keys()
                .any(|key| desired.borrow().contains(key));
        let stable_subscription = held_subscription
            && subscribed_since.is_some_and(|at| at.elapsed() >= RECONNECT_STABLE);
        let ids: HashSet<_> = registry.active.values().cloned().collect();
        let incomplete_request = !pending.is_empty() || !transfer.is_empty();
        drop(pending);
        drop(transfer);
        let found = ids.len();
        let state = *stop.borrow();
        if state.cancelled() {
            return;
        }
        let deadline = state
            .deadline()
            .unwrap_or_else(|| Instant::now() + CLEANUP_WINDOW);
        let delete_deadline = deadline - Duration::from_millis(100);
        let cleanup_limited = sweep
            .limited_until()
            .is_some_and(|until| Instant::now() < until);
        let cleanup = if Instant::now() < delete_deadline && !cleanup_limited {
            timeout_at(
                delete_deadline,
                delete_subscriptions(&api, &auth, ids, &sweep),
            )
            .await
            .ok()
        } else {
            None
        };
        let closed = Instant::now() < deadline
            && timeout_at(deadline, conn.socket.close(None))
                .await
                .is_ok_and(|result| result.is_ok());
        if stop.borrow().deadline().is_some() || desired.has_changed().is_err() {
            match cleanup {
                Some(deleted) if deleted == found && closed && !incomplete_request => {
                    cleanup_log(&diagnostics, "exit_cleanup_finished", Some(deleted));
                }
                Some(deleted) => {
                    cleanup_log(&diagnostics, "exit_cleanup_incomplete", Some(deleted))
                }
                None if cleanup_limited => {
                    cleanup_log(&diagnostics, "exit_cleanup_rate_limited", None)
                }
                None => cleanup_log(&diagnostics, "exit_cleanup_timed_out", None),
            }
            return;
        }
        let plan = desired.borrow();
        if !plan.empty() {
            diagnostics.session("disconnected");
            registry.lost(&plan, "disconnected");
            if stable_subscription {
                reconnect_delay = initial_backoff;
                subscribed_reconnect_delay = initial_backoff;
            }
            if ordinary_disconnect && held_subscription {
                reconnect_delay = subscribed_reconnect_delay;
                subscribed_reconnect_delay =
                    (subscribed_reconnect_delay * 2).min(Duration::from_secs(60));
            }
            next = next.max(Instant::now() + reconnect_delay);
            reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(60));
        }
    }
}



#[path = "eventsub/diagnostics.rs"]
pub(crate) mod diagnostics;
use diagnostics::ChatDiagnostics;
