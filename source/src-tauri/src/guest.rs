use crate::{
    archive::Archive,
    chat::valid_login,
    live_chat::{viewer_pins::Hub, Line, Room, RoomEvent},
    settings,
    twitch::search,
};
mod irc;

use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::{path::Path, time::Duration};

use tokio::time::{sleep, Instant};


const IRC: &str = "wss://irc-ws.chat.twitch.tv:443";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub key: String,
    nonce: String,
    guest: Action,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Action {
    Popular,
    Profiles { logins: Vec<String> },
    Recent,
    Save { logins: Vec<String> },
    Chat { login: String },
    Close,
}

impl Request {
    pub fn login(&self) -> &str {
        match &self.guest {
            Action::Chat { login } => login,
            _ => "",
        }
    }
}

pub fn valid_recent(logins: &[String]) -> bool {
    logins.len() <= 20 && logins.iter().all(|login| valid_login(login))
}

#[derive(Default)]
struct Task(Option<tauri::async_runtime::JoinHandle<()>>);
impl Drop for Task {
    fn drop(&mut self) {
        if let Some(task) = self.0.take() {
            task.abort()
        }
    }
}

#[derive(Default)]
pub struct Guest {
    irc: Option<irc::Pool>,
    chats: std::collections::HashMap<String, ChatTask>,
    popular: Task,
    profiles: std::collections::HashMap<String, Task>,
}

struct ChatTask {
    nonce: String,
    active: Arc<Mutex<bool>>,
    _task: Task,
}
impl Drop for ChatTask {
    fn drop(&mut self) {
        *self.active.lock().unwrap() = false;
    }
}

impl Guest {
    pub fn close_window(&mut self, login: &str) {
        self.chats.remove(login);
        self.profiles.remove(login);
    }

    pub fn start(
        &mut self,
        request: Request,
        dir: &Path,
        archive: Archive,
        window: &str,
        feeds: PublicChatFeeds,
        respond: impl Fn(Value) + Sync + Send + 'static,
    ) {
        let nonce = request.nonce;
        let wall = crate::wall_window::number(window).is_some();
        if nonce.len() > 64
            || !window.is_empty()
                && !match &request.guest {
                    Action::Close => true,
                    Action::Chat { login } => login == window || wall,
                    Action::Profiles { .. } => wall,
                    _ => false,
                }
        {
            return;
        }
        let chat_nonce = nonce.clone();
        let send = move |data: Value| respond(json!({"nonce":nonce,"data":data}));
        let file = dir.join(settings::GUEST_RECENT);
        match request.guest {
            Action::Recent => send(json!(settings::read::<Vec<String>>(&file)
                .filter(|v| valid_recent(v))
                .unwrap_or_default())),
            Action::Save { logins } => send(json!(
                valid_recent(&logins) && settings::write(&file, &logins).is_ok()
            )),
            Action::Close => {
                if self
                    .chats
                    .get(window)
                    .is_some_and(|chat| chat.nonce == chat_nonce)
                {
                    self.chats.remove(window);
                }
            }
            Action::Chat { login } if valid_login(&login) => {
                self.chats.remove(window);
                let active = Arc::new(Mutex::new(true));
                let mut stream = Stream::new(archive, &login, active.clone());
                let pool = self
                    .irc
                    .get_or_insert_with(|| irc::Pool::start(IRC))
                    .clone();
                stream.feeds = Some(feeds);
                self.chats.insert(
                    window.into(),
                    ChatTask {
                        nonce: chat_nonce,
                        active,
                        _task: Task(Some(tauri::async_runtime::spawn(async move {
                            run(&pool, &login, &send, &mut stream).await;
                        }))),
                    },
                );
            }
            Action::Popular => {
                self.popular = Task(Some(tauri::async_runtime::spawn(async move {
                    send(search::popular().await.unwrap_or_default());
                })))
            }
            Action::Profiles { logins }
                if logins.len() <= 500 && logins.iter().all(|s| valid_login(s)) =>
            {
                self.profiles.insert(
                    window.into(),
                    Task(Some(tauri::async_runtime::spawn(async move {
                        send(search::profiles(logins).await.unwrap_or_default());
                    }))),
                );
            }
            _ => send(Value::Null),
        }
    }
}

struct IrcEvent<'a> {
    channel: Option<&'a str>,
    sent: Option<chrono::DateTime<chrono::Utc>>,
    change: Option<RoomEvent>,
}

pub(crate) struct PublicChatFeeds {
    pub pins: Hub,
    pub raids: crate::raid_watch::Hub,
    pub visible: Box<dyn Fn() -> bool + Sync + Send>,
}

struct Stream {
    feeds: Option<PublicChatFeeds>,
    room: Room,
    active: Arc<Mutex<bool>>,
}

impl Stream {
    fn new(archive: Archive, login: &str, active: Arc<Mutex<bool>>) -> Self {
        Self {
            active,
            feeds: None,
            room: Room {
                archive: Some((archive.clone(), archive.epoch(), login.into())),
                ..Default::default()
            },
        }
    }

    fn accept(&mut self, event: IrcEvent) -> Option<Value> {
        let active = self.active.lock().unwrap();
        let (archive, session, _) = self.room.archive.as_ref()?;
        if !*active || archive.epoch() != *session {
            return None;
        }
        if let Some(id) = event.channel {
            if self.room.broadcaster.is_empty() {
                self.room.broadcaster = id.into();
                self.room.load_recent();
            } else if self.room.broadcaster != id {
                return None;
            }
        }
        let Some(change) = event.change else {
            return Some(json!("ready"));
        };
        let sent = event.sent.map(|v| v.timestamp_millis()).or_else(|| {
            matches!(change, RoomEvent::Clear | RoomEvent::ClearUser(_))
                .then(|| chrono::Utc::now().timestamp_millis())
        });
        if !self.room.accept_live(&change, sent) {
            return None;
        }
        self.room
            .backfill
            .moderate(&change, sent.unwrap_or(i64::MAX));
        if !self.room.broadcaster.is_empty() {
            let (archive, session, login) = self.room.archive.as_ref()?;
            archive.receive(
                *session,
                &self.room.broadcaster,
                login,
                &change,
                event.sent.map(|v| v.to_rfc3339()).as_deref(),
            );
        }
        Some(match change {
            RoomEvent::Message(line) => {
                let mut data = json!({"id":line.id,"user":line.user,"name":line.author,"author_login":line.author_login,"text":line.text,"sent":sent,"fragments":line.fragments});
                if let Some(reward_id) = line.reward_id {
                    data["reward_id"] = json!(reward_id);
                }
                if let Some(bits) = line.bits {
                    data["bits"] = json!(bits);
                }
                if let Some(notice) = line.notice {
                    data["notice"] = json!(notice);
                }
                if !line.color.is_empty() {
                    data["color"] = json!(line.color);
                }
                if !line.badges.is_empty() {
                    data["badges"] = json!(line.badges);
                    data["subscription"] = json!(line.subscription);
                }
                if let Some(source) = line.source {
                    data["source"] = json!(source);
                }
                data
            }
            RoomEvent::Delete(id) => json!({"remove":id}),
            RoomEvent::ClearUser(user) => json!({"clear":user,"sent":sent}),
            RoomEvent::Clear => json!({"clear":"","sent":sent}),
        })
    }
}

async fn run(pool: &irc::Pool, login: &str, send: &impl Fn(Value), stream: &mut Stream) {
    for attempt in 0..3 {
        if attempt > 0 {
            irc::record("retrying");
            send(json!("retry"));
            sleep(Duration::from_secs(2 * attempt)).await;
        }
        let _ = listen(pool, login, send, stream).await;
    }
    send(json!("failed"));
}

async fn listen(
    pool: &irc::Pool,
    login: &str,
    send: &impl Fn(Value),
    stream: &mut Stream,
) -> Option<()> {
    let mut lines = pool.join(login);
    let mut joined = false;
    let mut reader = None;
    let mut raids = None;
    let mut points: Option<crate::raid_watch::PointsReader> = None;
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    stream.room.viewer_pins.clear();
    stream.room.watched_raid = None;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if stream.room.poll_recent() {
            send(json!({"history":stream.room.backfill,"channel_id":stream.room.broadcaster}));
        }
        let line = tokio::select! {
            _ = tick.tick(), if joined && stream.feeds.is_some() => {
                if points.is_none() {
                    points = stream.feeds.as_ref()?.raids.points(&stream.room.broadcaster);
                }
                if let Some(feed) = &mut points {
                    let mut received = false;
                    for event in feed.drain() {
                        received = true;
                        if let Some(change) = stream.room.redemption(&event) {
                            let sent = chrono::DateTime::parse_from_rfc3339(&event.time).ok().map(|time| time.to_utc());
                            if let Some(data) = stream.accept(IrcEvent { channel: None, change: Some(change), sent }) {
                                send(data);
                            }
                        }
                    }
                    if received {
                        feed.fetch_icon();
                    }
                    let icon = feed.icon();
                    if stream.room.dirty || stream.room.points_icon != icon {
                        stream.room.dirty = false;
                        stream.room.points_icon = icon;
                        send(json!({"rewards":stream.room.rewards,"points_icon":stream.room.points_icon}));
                    }
                }
                let PublicChatFeeds { pins: hub, raids: raid_watch, visible } = stream.feeds.as_ref()?;
                if visible() {
                    if raids.is_none() { raids = raid_watch.read(&stream.room.broadcaster); }
                } else {
                    raids = None;
                }
                let raid = raids.as_ref().and_then(crate::raid_watch::Reader::current);
                if stream.room.watched_raid != raid {
                    stream.room.watched_raid = raid;
                    send(json!({"watched_raid":stream.room.watched_raid}));
                }
                if visible() {
                    if reader.is_none() { reader = hub.read(&stream.room.broadcaster); }
                    if reader.as_mut().is_some_and(|view| view.update(&mut stream.room)) {
                        send(json!({"viewer_pins":stream.room.viewer_pins}));
                    }
                } else {
                    reader = None;
                    if !stream.room.viewer_pins.is_empty() {
                        stream.room.viewer_pins.clear();
                        send(json!({"viewer_pins":[]}));
                    }
                }
                continue;
            }
            line = lines.messages.recv() => line?,
            _ = tokio::time::sleep_until(deadline), if !joined => return None,
            _ = sleep(Duration::from_millis(25)), if stream.room.backfill.pending() => {
                continue;
            }
        };
        if let Some(event) = parse(&line, login).and_then(|change| stream.accept(change)) {
            if !joined && (event == "ready" || event.get("text").is_some()) {
                joined = true;
                send(json!("ready"));
            }
            if joined && event != "ready" {
                send(event)
            }
        }
    }
}

fn parse<'a>(line: &'a str, login: &str) -> Option<IrcEvent<'a>> {
    let (tags, rest) = line.strip_prefix('@')?.split_once(' ')?;
    let tag = |name: &str| {
        tags.split(';')
            .filter_map(|s| s.split_once('='))
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v)
    };
    let mut fields = rest.strip_prefix(':')?.splitn(4, ' ');
    let prefix = fields.next()?;
    let command = fields.next()?;
    if fields.next()?.strip_prefix('#')? != login {
        return None;
    }
    let text = fields.next().and_then(|s| s.strip_prefix(':'));
    let numeric = |value: &str| !value.is_empty() && value.bytes().all(|c| c.is_ascii_digit());
    let channel = tag("room-id").filter(|id| !id.is_empty());
    if channel.is_some_and(|id| !numeric(id)) {
        return None;
    }
    let change = match command {
        "ROOMSTATE" => None,
        "PRIVMSG" | "USERNOTICE" => {
            let mut message = if command == "USERNOTICE" {
                crate::live_chat::notices::irc(tag, text)?
            } else {
                let author = prefix.split_once('!')?.0;
                let color = tag("color")
                    .filter(|v| {
                        v.len() == 7
                            && v.starts_with('#')
                            && v.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
                    })
                    .unwrap_or_default();
                Line::guest(
                    tag("id").filter(|id| !id.is_empty())?,
                    tag("user-id").filter(|id| numeric(id))?,
                    author,
                    tag("display-name")
                        .filter(|n| !n.is_empty())
                        .unwrap_or(author),
                    color,
                    text?,
                )
            };
            if message.notice.as_ref().is_none_or(|n| !n.anonymous) {
                message.badges = tag("badges")
                    .unwrap_or_default()
                    .split(',')
                    .filter(|key| crate::live_chat::valid_badge(key))
                    .take(16)
                    .map(String::from)
                    .collect();
                message.subscription = crate::live_chat::Subscription::irc(
                    &message.badges,
                    tag("badge-info").unwrap_or_default(),
                );
            }
            let source = tag("source-room-id");
            message.source =
                crate::live_chat::Source::new(source, (source == channel).then_some(login));
            if command == "PRIVMSG" {
                message.reward_id = tag("custom-reward-id")
                    .filter(|value| crate::live_chat::commands::nonce(value))
                    .map(str::to_owned);
                message.bits = tag("bits")
                    .and_then(|value| value.parse().ok())
                    .filter(|bits| *bits > 0);
            }
            message.fragments = tag("emotes")
                .and_then(|tag| crate::chat_media::irc_fragments(&message.text, tag))
                .unwrap_or_default();
            Some(RoomEvent::Message(message))
        }
        "CLEARMSG" => Some(RoomEvent::Delete(
            tag("target-msg-id").filter(|id| !id.is_empty())?.into(),
        )),
        "CLEARCHAT" => Some(match tag("target-user-id") {
            Some(uid) if numeric(uid) => RoomEvent::ClearUser(uid.into()),
            None if text.is_none() => RoomEvent::Clear,
            _ => return None,
        }),
        _ => return None,
    };
    let sent = tag("tmi-sent-ts")
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|t| *t > 0)
        .and_then(chrono::DateTime::from_timestamp_millis);
    Some(IrcEvent {
        channel,
        sent,
        change,
    })
}


