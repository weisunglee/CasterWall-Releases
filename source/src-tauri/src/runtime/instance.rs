use super::{journal::Journal, package::Permissions, playlist::Switch, surface};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Map, Value};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, PoisonError,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use wasmi::{
    Caller, Config, Engine, Extern, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder,
    TypedFunc,
};

pub const API: u32 = 1;
const FUEL: u64 = 400_000_000;
const READING: u64 = 200;
const MEMORY: usize = 64 << 20;
const MESSAGE: usize = 8 << 20;
const BODY: usize = 4 << 20;
const PENDING: usize = 64;
const SOCKETS: usize = 4;
const FRAME: usize = 1 << 20;
const SECRET: usize = 2048;
const NOTICES: usize = 10;
const GESTURE: Duration = Duration::from_secs(120);

pub enum Secret<'a> {
    Read,
    Write(&'a str),
    Clear,
}

pub trait Shell: Send + Sync {
    fn page(&self, script: String);
    fn bridge(&self) -> Option<&super::Bridge> {
        None
    }
    fn walls(&self, script: String) {
        self.page(script);
    }
    fn command(&self, command: Value) -> Result<(), &'static str> {
        self.page(super::wall::dispatch(&command));
        Ok(())
    }
    fn frame(&self, id: &str, request: &Value) -> Result<Value, &'static str> {
        super::frames::reply(self.bridge(), id, request)
    }
    fn changed(&self);
    fn secret(&self, id: &str, action: Secret) -> Result<Option<String>, &'static str>;
    fn set(&self, id: &str, key: &str, value: Value) -> Result<(), &'static str>;
    fn store(&self, id: &str, key: &str, value: &Value) -> Result<(), &'static str>;
    fn load(&self, id: &str, key: &str) -> Value;
    fn open(&self, url: &str) -> bool;
}

#[derive(Clone, Default)]
pub struct Services {
    pub playlists: Option<Arc<Switch>>,
    pub shell: Option<Arc<dyn Shell>>,
    pub journal: Arc<Journal>,
}

struct Socket {
    outgoing: tokio::sync::mpsc::UnboundedSender<String>,
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
}

type Sockets = Arc<Mutex<HashMap<u64, Socket>>>;

#[derive(Clone, Default)]
pub struct Report {
    pub status: String,
    pub fault: Option<String>,
    pub panel: Value,
    pub buttons: Vec<String>,
    pub tiles: Option<Value>,
    pub pressable: Vec<String>,
}

type Gesture = Arc<Mutex<Option<Instant>>>;

#[derive(Clone, Default)]
struct Gate {
    restart: Arc<AtomicUsize>,
    stopped: Arc<AtomicBool>,
    busy: Arc<Mutex<()>>,
}

const RESTART_HELD: usize = 1;
const RESTART_QUIESCING: usize = 2;

impl Gate {
    fn hold_restart(&self) -> bool {
        self.restart
            .compare_exchange(0, RESTART_HELD, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    fn release_restart(&self) {
        self.restart.fetch_and(!RESTART_HELD, Ordering::AcqRel);
    }
}

pub struct Handle {
    events: mpsc::Sender<Value>,
    report: Arc<Mutex<Report>>,
    gate: Gate,
    gesture: Gesture,
}

impl Handle {
    pub fn send(&self, event: Value) {
        let _ = self.events.send(event);
    }

    pub fn report(&self) -> Report {
        self.report.lock().unwrap().clone()
    }

    pub fn tiles(&self) -> Option<Value> {
        self.report.lock().unwrap().tiles.clone()
    }

    fn gesture(&self, event: Value) {
        *self.gesture.lock().unwrap() = Some(Instant::now());
        self.send(event);
    }

    pub fn press(&self, login: &str) {
        let known = self
            .report
            .lock()
            .unwrap()
            .pressable
            .iter()
            .any(|known| known == login);
        if known {
            self.gesture(json!({"event":"tile","login":login}));
        }
    }

    pub fn action(&self, button: &str) {
        let known = self
            .report
            .lock()
            .unwrap()
            .buttons
            .iter()
            .any(|known| known == button);
        if known {
            self.gesture(json!({"event":"action","id":button}));
        }
    }

    pub fn stop(&self) {
        self.gate.stopped.store(true, Ordering::Release);
        drop(self.gate.busy.lock());
        self.send(Value::Null);
    }

    pub fn quiesce(&self) {
        self.gate
            .restart
            .fetch_add(RESTART_QUIESCING, Ordering::AcqRel);
    }

    pub fn restart_held(&self) -> bool {
        !self.stopped() && self.gate.restart.load(Ordering::Acquire) & RESTART_HELD != 0
    }

    pub fn resume(&self) {
        self.gate
            .restart
            .fetch_sub(RESTART_QUIESCING, Ordering::AcqRel);
    }

    pub fn stopped(&self) -> bool {
        self.gate.stopped.load(Ordering::Acquire)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.events.send(Value::Null);
    }
}

struct Host {
    generation: u64,
    id: String,
    limits: StoreLimits,
    permissions: Permissions,
    report: Arc<Mutex<Report>>,
    events: mpsc::Sender<Value>,
    pending: Arc<AtomicUsize>,
    wake: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    client: reqwest::Client,
    playlists: Option<Arc<Switch>>,
    shell: Option<Arc<dyn Shell>>,
    journal: Arc<Journal>,
    gate: Gate,
    gesture: Gesture,
    notices: Mutex<VecDeque<Instant>>,
    sockets: Sockets,
    started: Instant,
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some(playlists) = &self.playlists {
            playlists.detach();
        }
        self.sockets.lock().unwrap().clear();
        if let Some(wake) = self.wake.get_mut().unwrap().take() {
            wake.abort();
        }
    }
}

struct Guest {
    memory: Memory,
    alloc: TypedFunc<i32, i32>,
    free: TypedFunc<(i32, i32), ()>,
    event: TypedFunc<(i32, i32), i64>,
}

fn clipped(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn refused(code: &str) -> Value {
    json!({"error": code})
}

fn fault(text: &'static str) -> wasmi::Error {
    wasmi::Error::new(text)
}

fn span(packed: i64) -> (usize, usize) {
    (
        (packed as u64 >> 32) as usize,
        (packed as u64 & 0xffff_ffff) as usize,
    )
}

impl Host {
    fn new(
        id: &str,
        permissions: Permissions,
        report: Arc<Mutex<Report>>,
        events: mpsc::Sender<Value>,
        services: Services,
    ) -> Self {
        let playlists = services
            .playlists
            .filter(|_| permissions.playlists)
            .filter(|playlists| playlists.attach(events.clone()));
        Self {
            generation: super::social::generation(),
            id: id.to_owned(),
            playlists,
            shell: services.shell,
            journal: services.journal,
            gate: Default::default(),
            gesture: Default::default(),
            notices: Default::default(),
            sockets: Default::default(),
            started: Instant::now(),
            limits: StoreLimitsBuilder::new()
                .memory_size(MEMORY)
                .instances(1)
                .memories(1)
                .tables(4)
                .build(),
            permissions,
            report,
            events,
            pending: Default::default(),
            wake: Default::default(),
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
        }
    }

    fn reserve(&self) -> bool {
        self.pending
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < PENDING).then_some(count + 1)
            })
            .is_ok()
    }

    fn handle(&self, request: &Value) -> Value {
        let _busy = self
            .gate
            .busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.gate.stopped.load(Ordering::Acquire) {
            return refused("unavailable");
        }
        let text = || request["text"].as_str().unwrap_or_default();
        let reply = match request["op"].as_str() {
            Some("restart_hold") if self.permissions.secrets => match request["active"].as_bool() {
                Some(true) if self.gate.hold_restart() => json!({}),
                Some(true) => refused("busy"),
                Some(false) => {
                    self.gate.release_restart();
                    json!({})
                }
                None => refused("request"),
            },
            Some("log") => {
                self.journal.add(&self.id, text());
                if let Some(shell) = &self.shell {
                    shell.changed();
                }
                json!({})
            }
            Some("status") => {
                let line = clipped(text(), 200);
                let changed = {
                    let mut report = self.report.lock().unwrap();
                    let changed = report.status != line;
                    report.status = line;
                    changed
                };
                if changed {
                    self.changed();
                }
                json!({})
            }
            Some("clock") => json!({
                "elapsed": self.started.elapsed().as_millis() as u64,
                "unix": SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |since| since.as_millis() as u64),
                "offset": chrono::Local::now().offset().local_minus_utc() / 60,
            }),
            Some("random") => self.random(request),
            Some("timer") => self.timer(request),
            Some("http") => self.http(request),
            Some("socket") => self.socket(request),
            Some("send") => self.send(request),
            Some("close") => self.close(request),
            Some("say") => self.desk(self.permissions.chat, |shell| {
                let channel = request["channel"]
                    .as_str()
                    .filter(|c| crate::chat::valid_login(c))
                    .ok_or("request")?;
                let text = request["text"]
                    .as_str()
                    .filter(|s| {
                        !s.trim().is_empty()
                            && s.chars().count() <= 500
                            && !crate::live_chat::commands::controls(s)
                            && !crate::live_chat::commands::reserved(s)
                    })
                    .ok_or("request")?;
                if self.generation != super::social::generation() {
                    return Err("unavailable");
                }
                match super::social::say(
                    shell.bridge().ok_or("unsupported")?,
                    &self.id,
                    channel,
                    text,
                    self.gate.stopped.clone(),
                    self.events.clone(),
                ) {
                    Err("busy") => {
                        Ok(json!({"error":"busy","retry_ms":super::social::retry_ms(channel)}))
                    }
                    other => other.map(|_| json!({})),
                }
            }),
            Some("wall") => self.desk(self.permissions.wall, |shell| {
                let mut command = super::wall::check(&request["command"]).ok_or("request")?;
                if command["grow"] == true {
                    let login = command["login"].as_str().ok_or("request")?;
                    shell
                        .bridge()
                        .ok_or("unsupported")?
                        .grow_wall(&self.id, login)?;
                    return Ok(json!({}));
                }
                if command["vacant"] == true {
                    let bridge = shell.bridge().ok_or("unsupported")?;
                    let scenes = bridge.scenes();
                    let scene = scenes.borrow();
                    let login = command["login"].as_str().ok_or("request")?;
                    let vacancy = scene.vacancy(login);
                    let notify = vacancy == Err("full")
                        && !scene.patrolling()
                        && !scene.channels().iter().any(|channel| channel == login);
                    drop(scene);
                    if notify {
                        bridge.notify_layout_refusal(login, true);
                    }
                    let slot = vacancy?;
                    command["slot"] = slot.into();
                    command["plugin"] = self.id.clone().into();
                }
                shell.command(command)?;
                Ok(json!({}))
            }),
            Some("frame") => self.desk(self.permissions.frame.is_some(), |shell| {
                shell.frame(&self.id, request)
            }),
            Some("tiles") => self.desk(self.permissions.wall, |shell| {
                let tiles = surface::tiles(&self.id, request).ok_or("request")?;
                let script = surface::script(surface::TILES, &tiles.detail);
                {
                    let mut report = self.report.lock().unwrap();
                    report.tiles = Some(tiles.detail);
                    report.pressable = tiles.pressable;
                }
                shell.walls(script);
                Ok(json!({}))
            }),
            Some("notify") => self.desk(self.permissions.wall, |shell| {
                let notice = surface::notice(&self.id, request).ok_or("request")?;
                let mut notices = self.notices.lock().unwrap();
                let now = Instant::now();
                while notices
                    .front()
                    .is_some_and(|sent| now.duration_since(*sent) >= Duration::from_secs(60))
                {
                    notices.pop_front();
                }
                if notices.len() == NOTICES {
                    return Err("busy");
                }
                notices.push_back(now);
                shell.page(surface::script(surface::NOTICE, &notice));
                Ok(json!({}))
            }),
            Some("panel") => self.desk(true, |shell| {
                let panel = surface::panel(request).ok_or("request")?;
                let mut report = self.report.lock().unwrap();
                report.panel = panel.rows;
                report.buttons = panel.buttons;
                drop(report);
                shell.changed();
                Ok(json!({}))
            }),
            Some("open") => self.desk(true, |shell| {
                let target = request["url"]
                    .as_str()
                    .and_then(|target| url::Url::parse(target).ok())
                    .ok_or("request")?;
                if target.scheme() != "https" || !self.permissions.allows(&target) {
                    return Err("permission");
                }
                let pressed = self
                    .gesture
                    .lock()
                    .unwrap()
                    .take()
                    .is_some_and(|pressed| pressed.elapsed() < GESTURE);
                if !pressed {
                    return Err("busy");
                }
                if shell.open(target.as_str()) {
                    Ok(json!({}))
                } else {
                    Err("unavailable")
                }
            }),
            Some("secret") => self.desk(self.permissions.secrets, |shell| {
                let action = match (request["action"].as_str(), request["value"].as_str()) {
                    (Some("read"), None) => Secret::Read,
                    (Some("clear"), None) => Secret::Clear,
                    (Some("write"), Some(value)) if value.len() <= SECRET => Secret::Write(value),
                    _ => return Err("request"),
                };
                shell
                    .secret(&self.id, action)
                    .map(|value| json!({"value": value}))
            }),
            Some("set") => self.desk(true, |shell| {
                let key = request["key"].as_str().ok_or("request")?;
                shell
                    .set(&self.id, key, request["value"].clone())
                    .map(|()| json!({}))
            }),
            Some("store") => self.desk(true, |shell| {
                let key = request["key"].as_str().ok_or("request")?;
                shell
                    .store(&self.id, key, &request["value"])
                    .map(|()| json!({}))
            }),
            Some("load") => self.desk(true, |shell| {
                let key = request["key"].as_str().ok_or("request")?;
                Ok(json!({"value": shell.load(&self.id, key)}))
            }),
            Some("playlists" | "alternate" | "serve") => match &self.playlists {
                Some(playlists) => playlists.handle(request),
                None if self.permissions.playlists => refused("busy"),
                None => refused("permission"),
            },
            _ => refused("unsupported"),
        };
        if reply["error"] == "permission" {
            self.journal.record(&self.id, "permission_denied");
        }
        reply
    }

    fn changed(&self) {
        if let Some(shell) = &self.shell {
            shell.changed();
        }
    }

    fn desk(
        &self,
        allowed: bool,
        action: impl FnOnce(&dyn Shell) -> Result<Value, &'static str>,
    ) -> Value {
        let outcome = match &self.shell {
            _ if !allowed => Err("permission"),
            Some(shell) => action(shell.as_ref()),
            None => Err("unsupported"),
        };
        outcome.unwrap_or_else(refused)
    }

    fn random(&self, request: &Value) -> Value {
        let mut bytes = [0u8; 64];
        let wanted = request["bytes"]
            .as_u64()
            .filter(|count| (1..=64).contains(count));
        let Some(bytes) = wanted.map(|count| &mut bytes[..count as usize]) else {
            return refused("request");
        };
        if getrandom::fill(bytes).is_err() {
            return refused("unavailable");
        }
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        json!({"hex": hex})
    }

    fn timer(&self, request: &Value) -> Value {
        let (Some(id), Some(delay)) = (request["id"].as_u64(), request["ms"].as_u64()) else {
            return json!({"error":"request"});
        };
        if request["replace"] == true {
            let mut wake = self.wake.lock().unwrap();
            if let Some(previous) = wake.take() {
                previous.abort();
            }
            let events = self.events.clone();
            *wake = Some(tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(delay.min(86_400_000))).await;
                let _ = events.send(json!({"event":"timer","id":id}));
            }));
            return json!({});
        }
        if !self.reserve() {
            return json!({"error":"busy"});
        }
        let (events, pending) = (self.events.clone(), self.pending.clone());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay.min(86_400_000))).await;
            pending.fetch_sub(1, Ordering::AcqRel);
            let _ = events.send(json!({"event":"timer","id":id}));
        });
        json!({})
    }

    fn socket(&self, request: &Value) -> Value {
        let (Some(id), Some(target)) = (request["id"].as_u64(), request["url"].as_str()) else {
            return json!({"error":"request"});
        };
        let Ok(target) = url::Url::parse(target) else {
            return json!({"error":"request"});
        };
        if !matches!(target.scheme(), "ws" | "wss") || !self.permissions.allows(&target) {
            return json!({"error":"permission"});
        }
        let (outgoing, mut queue) = tokio::sync::mpsc::unbounded_channel::<String>();
        let (cancel, mut cancelled) = tokio::sync::oneshot::channel();
        {
            let mut sockets = self.sockets.lock().unwrap();
            if sockets.contains_key(&id) {
                return json!({"error":"request"});
            }
            if sockets.len() == SOCKETS {
                return json!({"error":"busy"});
            }
            sockets.insert(
                id,
                Socket {
                    outgoing,
                    cancel: Some(cancel),
                },
            );
        }
        let (events, sockets) = (self.events.clone(), self.sockets.clone());
        let (journal, plugin) = (self.journal.clone(), self.id.clone());
        tauri::async_runtime::spawn(async move {
            let connected = tokio::select! {
                result = tokio::time::timeout(
                    Duration::from_secs(10),
                    tokio_tungstenite::connect_async(target.as_str()),
                ) => match result {
                    Ok(Ok((socket, _))) => Ok(socket),
                    Ok(Err(tokio_tungstenite::tungstenite::Error::Io(error)))
                        if error.kind() == std::io::ErrorKind::ConnectionRefused => Err("connection_refused"),
                    Ok(Err(_)) => Err("connect_failed"),
                    Err(_) => Err("connect_timeout"),
                },
                _ = &mut cancelled => Err("local_close"),
            };
            let reason = match connected {
                Ok(mut socket) => {
                    use tokio_tungstenite::tungstenite::Message;
                    let _ = events.send(json!({"event":"socket","id":id,"state":"open"}));
                    loop {
                        tokio::select! {
                            incoming = socket.next() => match incoming {
                                Some(Ok(Message::Text(text))) if text.len() <= FRAME => {
                                    let _ = events.send(json!({"event":"socket","id":id,"text":text.as_str()}));
                                }
                                Some(Ok(Message::Close(_))) => break "peer_closed",
                                Some(Err(_)) => break "read_failed",
                                None => break "end_of_stream",
                                Some(Ok(_)) => {}
                            },
                            _ = &mut cancelled => break "local_close",
                            text = queue.recv() => match text {
                                Some(text) => match tokio::time::timeout(
                                    Duration::from_secs(5), socket.send(Message::text(text))
                                ).await {
                                    Ok(Ok(())) => {}
                                    Ok(Err(_)) => break "write_failed",
                                    Err(_) => break "write_timeout",
                                },
                                _ => break "local_close",
                            },
                        }
                    }
                }
                Err(reason) => reason,
            };
            sockets.lock().unwrap().remove(&id);
            journal.record(&plugin, reason);
            let _ = events.send(json!({"event":"socket","id":id,"state":"closed","reason":reason}));
        });
        json!({})
    }

    fn send(&self, request: &Value) -> Value {
        let (Some(id), Some(text)) = (request["id"].as_u64(), request["text"].as_str()) else {
            return json!({"error":"request"});
        };
        let sent = text.len() <= FRAME
            && self.sockets.lock().unwrap().get(&id).is_some_and(|socket| {
                socket.cancel.is_some() && socket.outgoing.send(text.to_owned()).is_ok()
            });
        if sent {
            json!({})
        } else {
            json!({"error":"request"})
        }
    }

    fn close(&self, request: &Value) -> Value {
        let closed = request["id"].as_u64().is_some_and(|id| {
            self.sockets
                .lock()
                .unwrap()
                .get_mut(&id)
                .and_then(|socket| socket.cancel.take())
                .is_some_and(|cancel| cancel.send(()).is_ok())
        });
        if closed {
            json!({})
        } else {
            json!({"error":"request"})
        }
    }

    fn http(&self, request: &Value) -> Value {
        let (Some(id), Some(target)) = (request["id"].as_u64(), request["url"].as_str()) else {
            return json!({"error":"request"});
        };
        let Ok(target) = url::Url::parse(target) else {
            return json!({"error":"request"});
        };
        let method = match request["method"].as_str().unwrap_or("GET") {
            "GET" => reqwest::Method::GET,
            "POST" => reqwest::Method::POST,
            "PUT" => reqwest::Method::PUT,
            "PATCH" => reqwest::Method::PATCH,
            "DELETE" => reqwest::Method::DELETE,
            "HEAD" => reqwest::Method::HEAD,
            _ => return json!({"error":"request"}),
        };
        if !matches!(target.scheme(), "http" | "https") || !self.permissions.allows(&target) {
            return json!({"error":"permission"});
        }
        let mut call = self.client.request(method, target);
        if let Some(headers) = request["headers"].as_object() {
            if headers.len() > 32 {
                return json!({"error":"request"});
            }
            for (name, value) in headers {
                let Some(value) = value.as_str() else {
                    return json!({"error":"request"});
                };
                call = call.header(name, value);
            }
        }
        if let Some(body) = request["body"].as_str() {
            call = call.body(body.to_owned());
        }
        if !self.reserve() {
            return json!({"error":"busy"});
        }
        let (events, pending) = (self.events.clone(), self.pending.clone());
        tauri::async_runtime::spawn(async move {
            let outcome = fetch(call).await;
            pending.fetch_sub(1, Ordering::AcqRel);
            let mut event = match outcome {
                Ok(event) => event,
                Err(error) => Map::from_iter([("error".to_owned(), Value::from(error))]),
            };
            event.insert("event".into(), "http".into());
            event.insert("id".into(), id.into());
            let _ = events.send(Value::Object(event));
        });
        json!({})
    }
}

async fn fetch(call: reqwest::RequestBuilder) -> Result<Map<String, Value>, &'static str> {
    let mut response = call.send().await.map_err(|error| {
        if error.is_timeout() {
            "timeout"
        } else {
            "network"
        }
    })?;
    let headers: Map<String, Value> = response
        .headers()
        .iter()
        .filter_map(|(name, value)| Some((name.as_str().to_owned(), value.to_str().ok()?.into())))
        .collect();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "network")? {
        if body.len() + chunk.len() > BODY {
            return Err("size");
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Map::from_iter([
        ("status".to_owned(), response.status().as_u16().into()),
        ("headers".to_owned(), headers.into()),
        (
            "body".to_owned(),
            String::from_utf8_lossy(&body).into_owned().into(),
        ),
    ]))
}

fn call(mut caller: Caller<'_, Host>, at: i32, length: i32) -> Result<i64, wasmi::Error> {
    let export = |caller: &Caller<'_, Host>, name: &str| caller.get_export(name);
    let memory = export(&caller, "memory")
        .and_then(Extern::into_memory)
        .ok_or_else(|| fault("memory"))?;
    let length = length as u32 as usize;
    if length > MESSAGE {
        return Err(fault("request size"));
    }
    let mut buffer = vec![0; length];
    memory
        .read(&caller, at as u32 as usize, &mut buffer)
        .map_err(|_| fault("request address"))?;
    let reply = match serde_json::from_slice::<Value>(&buffer) {
        Ok(request) => caller.data().handle(&request),
        Err(_) => json!({"error":"request"}),
    }
    .to_string();
    let alloc = export(&caller, "cw_alloc")
        .and_then(Extern::into_func)
        .ok_or_else(|| fault("cw_alloc"))?
        .typed::<i32, i32>(&caller)?;
    let target = alloc.call(&mut caller, reply.len() as i32)?;
    memory
        .write(&mut caller, target as u32 as usize, reply.as_bytes())
        .map_err(|_| fault("reply address"))?;
    Ok(((target as u32 as i64) << 32) | reply.len() as i64)
}

fn allowance(length: usize) -> u64 {
    FUEL + length as u64 * READING
}

fn deliver(store: &mut Store<Host>, guest: &Guest, event: &Value) -> Result<(), wasmi::Error> {
    let text = event.to_string();
    if text.len() > MESSAGE {
        return Ok(());
    }
    store.set_fuel(allowance(text.len()))?;
    let length = text.len() as i32;
    let at = guest.alloc.call(&mut *store, length)?;
    guest
        .memory
        .write(&mut *store, at as u32 as usize, text.as_bytes())
        .map_err(|_| fault("event address"))?;
    let reply = guest.event.call(&mut *store, (at, length))?;
    guest.free.call(&mut *store, (at, length))?;
    if reply != 0 {
        let (at, length) = span(reply);
        guest.free.call(&mut *store, (at as i32, length as i32))?;
    }
    Ok(())
}

fn current_event(event: &Value, generation: &mut u64, current: u64) -> bool {
    match event["event"].as_str() {
        Some("session_end") => {
            *generation = generation.wrapping_add(1);
            true
        }
        Some("live" | "live_ready" | "chat" | "said") => *generation == current,
        _ => true,
    }
}

fn run(module: &[u8], host: Host, events: mpsc::Receiver<Value>) -> Result<(), wasmi::Error> {
    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);
    let module = Module::new(&engine, module)?;
    let mut store = Store::new(&engine, host);
    store.limiter(|host| &mut host.limits);
    store.set_fuel(FUEL)?;
    let mut linker = <Linker<Host>>::new(&engine);
    linker.func_wrap("cw", "host", call)?;
    let instance = linker.instantiate_and_start(&mut store, &module)?;
    let guest = Guest {
        memory: instance
            .get_memory(&store, "memory")
            .ok_or_else(|| fault("memory"))?,
        alloc: instance.get_typed_func(&store, "cw_alloc")?,
        free: instance.get_typed_func(&store, "cw_free")?,
        event: instance.get_typed_func(&store, "cw_event")?,
    };
    while let Ok(event) = events.recv() {
        if event.is_null() {
            break;
        }
        if !current_event(
            &event,
            &mut store.data_mut().generation,
            super::social::generation(),
        ) {
            continue;
        }
        deliver(&mut store, &guest, &event)?;
    }
    Ok(())
}

pub fn start(
    id: &str,
    module: Vec<u8>,
    permissions: Permissions,
    locale: &str,
    services: Services,
) -> Handle {
    let (events, inbox) = mpsc::channel();
    let report = Arc::new(Mutex::new(Report::default()));
    let (shell, journal) = (services.shell.clone(), services.journal.clone());
    let fallback = journal.clone();
    let frames = permissions.frame.is_some();
    let host = Host::new(id, permissions, report.clone(), events.clone(), services);
    let (gate, gesture) = (host.gate.clone(), host.gesture.clone());
    let _ = events.send(json!({"event":"start","api":API,"locale":locale,"features":["chat","follows","channels","rules","vacant","wall_ready","grow"]}));
    let (outcome, name) = (report.clone(), id.to_owned());
    let thread_gate = gate.clone();
    let spawned = thread::Builder::new()
        .name(format!("plugin-{id}"))
        .spawn(move || {
            use crate::app_log::Level;
            super::plugin_diagnostic(Level::Info, "started", &name);
            let result = run(&module, host, inbox);
            thread_gate.release_restart();
            if let Err(error) = result {
                super::plugin_diagnostic(Level::Error, "runtime_error", &name);
                let reason = clipped(&error.to_string(), 300);
                journal.event(
                    &name,
                    "runtime_error",
                    &crate::locale::fmt("Stopped after an error: {}", &[&reason]),
                );
                let marked = {
                    let mut report = outcome.lock().unwrap();
                    report.fault = Some(reason);
                    report.pressable.clear();
                    report.tiles.take().is_some()
                };
                if let Some(shell) = shell {
                    if frames {
                        if let Some(bridge) = shell.bridge() {
                            super::frames::clear(bridge, &name);
                        }
                    }
                    if marked {
                        shell.walls(surface::cleared(&name));
                    }
                    shell.changed();
                }
            }
        });
    if spawned.is_err() {
        fallback.record(id, "thread_error");
        super::plugin_diagnostic(crate::app_log::Level::Error, "thread_error", id);
        report.lock().unwrap().fault = Some("thread".into());
    }
    Handle {
        events,
        report,
        gate,
        gesture,
    }
}


