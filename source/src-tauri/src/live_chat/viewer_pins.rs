use super::{commands, pins, Room};
use crate::twitch::search;
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use tokio::sync::watch;
use tokio::time::{sleep, timeout, Duration, Instant};
use tokio_tungstenite::{connect_async, tungstenite::Message};

pub fn init(key: &str) -> String {
    let key = json!(key);
    format!("if (!window.casterPinView) Object.defineProperty(window,'casterPinView',{{value:pin_view=>window.ipc.postMessage(JSON.stringify({{key:{key},pin_view}}))}});")
}

const SOCKET: &str = "wss://pubsub-edge.twitch.tv";
const PREFIX: &str = "pinned-chat-updates-v1.";
const QUERY: &str = r#"query ViewerPin($room: ID!) {
    channel(id: $room) {
        pinnedChatMessages { edges { node {
            startsAt updatedAt endsAt
            pinnedMessage { id sentAt sender { id displayName } content { text } }
        } } }
    }
}"#;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ViewerPin {
    pub id: String,
    pub user: String,
    author: String,
    text: Option<String>,
    updated: String,
    ends: Option<i64>,
    #[serde(skip)]
    sent: i64,
    #[serde(skip)]
    started: chrono::DateTime<chrono::FixedOffset>,
}

fn timestamp(value: &Value) -> Option<i64> {
    Some(
        chrono::DateTime::parse_from_rfc3339(value.as_str()?)
            .ok()?
            .timestamp_millis(),
    )
}

impl ViewerPin {
    fn parse(node: &Value) -> Option<Self> {
        let message = &node["pinnedMessage"];
        let sender = &message["sender"];
        let version = if node["updatedAt"].is_null() {
            &node["startsAt"]
        } else {
            &node["updatedAt"]
        };
        let updated = version.as_str()?;
        let version = pins::time(updated)?;
        let started = match node.get("startsAt") {
            Some(value) => pins::time(value.as_str()?)?,
            None => version,
        };
        Some(Self {
            id: message["id"]
                .as_str()
                .filter(|id| commands::nonce(id))?
                .into(),
            user: sender["id"].as_str().filter(|id| commands::id(id))?.into(),
            author: sender["displayName"]
                .as_str()
                .filter(|s| !s.trim().is_empty())?
                .into(),
            text: message["content"]["text"].as_str().map(String::from),
            sent: timestamp(&message["sentAt"])?,
            updated: updated.into(),
            started,
            ends: match node.get("endsAt")? {
                Value::Null => None,
                value => Some(timestamp(value)?),
            },
        })
    }

    fn allowed(&self, room: &Room) -> bool {
        !room.blocked.contains(&self.user)
            && !room.pins.removed.contains(&self.id)
            && !room.cleared_through.is_some_and(|at| self.sent <= at)
            && !room
                .user_clears
                .get(&self.user)
                .is_some_and(|at| self.sent <= *at)
            && !self
                .ends
                .is_some_and(|at| at <= chrono::Utc::now().timestamp_millis())
    }
}

async fn fetch(http: &reqwest::Client, url: &str, channel: &str) -> Result<Vec<ViewerPin>, ()> {
    let body = search::public(http, url, QUERY, json!({"room":channel}))
        .await
        .map_err(|_| ())?;
    let room = &body["data"]["channel"];
    if room.get("id").is_some_and(|id| id != channel) {
        return Err(());
    }
    let rows = room["pinnedChatMessages"]["edges"].as_array().ok_or(())?;
    Ok(pins::ordered(
        rows.iter()
            .filter_map(|row| ViewerPin::parse(&row["node"]))
            .collect(),
        |pin| (&pin.id, &pin.updated, pin.started),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Signal {
    Offline,
    Ready,
    Changed,
    Removed,
}

#[derive(Clone)]
struct Topic {
    events: watch::Sender<Signal>,
    readers: usize,
}

type Topics = HashMap<String, Topic>;

#[derive(Clone)]
pub(crate) struct Hub {
    topics: watch::Sender<Topics>,
    http: Option<reqwest::Client>,
}

impl Hub {
    pub fn start() -> Self {
        let (topics, rooms) = watch::channel(Topics::new());
        tauri::async_runtime::spawn(serve(rooms, SOCKET));
        Self {
            topics,
            http: search::client().ok(),
        }
    }

    pub fn read(&self, channel: &str) -> Option<Reader> {
        let http = self.http.clone()?;
        if !commands::id(channel) {
            return None;
        }
        let topic = format!("{PREFIX}{channel}");
        let mut subscription = None;
        self.topics.send_modify(|topics| {
            let sender = topics.entry(topic.clone()).or_insert_with(|| Topic {
                events: watch::Sender::new(Signal::Offline),
                readers: 0,
            });
            sender.readers += 1;
            subscription = Some(sender.events.subscribe());
        });
        let (send, pin) = watch::channel(Vec::new());
        let room = channel.to_owned();
        let signals = subscription?;
        let task = tokio::spawn(async move {
            follow(http, search::PUBLIC, &room, signals, send).await;
        });
        Some(Reader {
            topic,
            topics: self.topics.clone(),
            pin,
            task,
        })
    }
}

pub(crate) struct Reader {
    topic: String,
    topics: watch::Sender<Topics>,
    pin: watch::Receiver<Vec<ViewerPin>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.task.abort();
        self.topics.send_modify(|topics| {
            if let Some(topic) = topics.get_mut(&self.topic) {
                topic.readers -= 1;
                if topic.readers == 0 {
                    topics.remove(&self.topic);
                }
            }
        });
    }
}

impl Reader {
    pub fn update(&mut self, room: &mut Room) -> bool {
        if !self.pin.has_changed().unwrap_or(false)
            && room.viewer_pins.iter().all(|pin| pin.allowed(room))
        {
            return false;
        }
        let next: Vec<_> = self
            .pin
            .borrow_and_update()
            .iter()
            .filter(|pin| pin.allowed(room))
            .cloned()
            .collect();
        if next == room.viewer_pins {
            return false;
        }
        room.viewer_pins = next;
        room.dirty = true;
        true
    }
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_secs((30 << attempt.min(4)).min(300))
}

async fn follow(
    http: reqwest::Client,
    url: &str,
    channel: &str,
    mut signals: watch::Receiver<Signal>,
    send: watch::Sender<Vec<ViewerPin>>,
) {
    let mut attempt = 0;
    let mut delay = Duration::from_millis(250);
    let mut online = *signals.borrow_and_update() != Signal::Offline;
    loop {
        let read = async {
            sleep(delay).await;
            fetch(&http, url, channel).await
        };
        tokio::select! {
            biased;
            changed = signals.changed() => {
                if changed.is_err() { return; }
                let event = *signals.borrow_and_update();
                online = event != Signal::Offline;
                attempt = 0;
                delay = match event {
                    Signal::Removed | Signal::Changed => Duration::from_millis(350),
                    Signal::Offline | Signal::Ready => Duration::ZERO,
                };
            }
            result = read => {
                if signals.has_changed().unwrap_or(true) { continue; }
                let retry = result.is_err() || !online;
                send.send_replace(result.unwrap_or_default());
                delay = if retry { backoff(attempt) } else { Duration::from_secs(600) };
                attempt = if retry { attempt.saturating_add(1) } else { 0 };
            }
        }
    }
}

async fn serve(mut rooms: watch::Receiver<Topics>, endpoint: &str) {
    let mut attempt = 0;
    loop {
        while rooms.borrow_and_update().is_empty() {
            if rooms.changed().await.is_err() {
                return;
            }
            attempt = 0;
        }
        let start = Instant::now();
        let _ = session(&mut rooms, endpoint).await;
        if rooms.has_changed().is_err() {
            return;
        }
        if rooms.borrow().is_empty() {
            continue;
        }
        for tx in rooms.borrow().values() {
            tx.events.send_if_modified(|signal| {
                let changed = *signal != Signal::Offline;
                *signal = Signal::Offline;
                changed
            });
        }
        if start.elapsed() > Duration::from_secs(300) {
            attempt = 0;
        }
        let wait = sleep(backoff(attempt));
        tokio::pin!(wait);
        loop {
            tokio::select! {
                _ = &mut wait => break,
                change = rooms.changed() => {
                    if change.is_err() { return; }
                    if rooms.borrow().is_empty() { break; }
                }
            }
        }
        attempt = attempt.saturating_add(1);
    }
}

async fn session(rooms: &mut watch::Receiver<Topics>, endpoint: &str) -> Option<()> {
    let limit = Duration::from_secs(10);
    let (mut socket, _) = timeout(limit, connect_async(endpoint)).await.ok()?.ok()?;
    let mut active = HashSet::<String>::new();
    let mut pending = None;
    let mut deadline = Instant::now() + Duration::from_secs(240);
    let mut ping = false;
    loop {
        let wanted = rooms.borrow_and_update().clone();
        if wanted.is_empty() {
            return Some(());
        }
        for topic in &active {
            if let Some(tx) = wanted.get(topic) {
                tx.events.send_if_modified(|state| {
                    if *state != Signal::Offline {
                        return false;
                    }
                    *state = Signal::Ready;
                    true
                });
            }
        }
        if pending.is_none() {
            let mut batch: Vec<_> = active
                .iter()
                .filter(|s| !wanted.contains_key(*s))
                .take(50)
                .cloned()
                .collect();
            let listen = batch.is_empty();
            if listen {
                batch.extend(
                    wanted
                        .keys()
                        .filter(|s| !active.contains(*s))
                        .take(50)
                        .cloned(),
                );
            }
            if !batch.is_empty() {
                let nonce = crate::gql::hex(12);
                let request = json!({"type":if listen {"LISTEN"} else {"UNLISTEN"},"nonce":nonce,"data":{"topics":batch}});
                timeout(limit, socket.send(Message::text(request.to_string())))
                    .await
                    .ok()?
                    .ok()?;
                pending = Some((nonce, listen, batch, Instant::now() + limit));
            }
        }
        let due = pending.as_ref().map_or(deadline, |p| deadline.min(p.3));
        let frame = tokio::select! {
            changed = rooms.changed() => { changed.ok()?; continue; }
            _ = tokio::time::sleep_until(due) => {
                if ping || due < deadline { return None; }
                timeout(limit, socket.send(Message::text(r#"{"type":"PING"}"#))).await.ok()?.ok()?;
                ping = true;
                deadline = Instant::now() + limit;
                continue;
            }
            frame = socket.next() => frame?.ok()?,
        };
        if frame.is_close() {
            return None;
        }
        let Message::Text(text) = frame else { continue };
        let event: Value = serde_json::from_str(&text).ok()?;
        match event["type"].as_str()? {
            "PONG" => {
                ping = false;
                deadline = Instant::now() + Duration::from_secs(240);
            }
            "RECONNECT" | "AUTH_REVOKED" => return None,
            "RESPONSE" => {
                let (nonce, listen, batch, _) = pending.take()?;
                if event["nonce"] != nonce || event.get("error").is_some_and(|error| error != "") {
                    return None;
                }
                for topic in batch {
                    if listen {
                        if let Some(tx) = wanted.get(&topic) {
                            tx.events.send_replace(Signal::Ready);
                        }
                        active.insert(topic);
                    } else {
                        active.remove(&topic);
                    }
                }
            }
            "MESSAGE" => {
                let data = &event["data"];
                let topic = data["topic"].as_str()?;
                let Some(tx) = wanted.get(topic).filter(|_| active.contains(topic)) else {
                    continue;
                };
                let body: Value = serde_json::from_str(data["message"].as_str()?).ok()?;
                match body["type"].as_str() {
                    Some("pin-message" | "update-message") => {
                        tx.events.send_replace(Signal::Changed)
                    }
                    Some("unpin-message") => tx.events.send_replace(Signal::Removed),
                    _ => continue,
                };
            }
            _ => {}
        }
    }
}






