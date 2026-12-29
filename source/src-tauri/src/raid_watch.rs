use crate::live_chat::commands::{id, nonce};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use tokio::sync::{broadcast, watch};
use tokio::time::{sleep, timeout, Duration};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{
        protocol::{frame::coding::CloseCode, CloseFrame, WebSocketConfig},
        Error, Message,
    },
};

const LIMIT: usize = 64;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Raid {
    pub id: String,
    pub source: String,
    pub target: String,
    login: String,
    name: String,
    avatar: String,
    pub outcome: &'static str,
    viewers: Option<u64>,
    pub ends_at: i64,
    started_at: i64,
    raid_now_at: i64,
}

impl Raid {
    pub fn matches_cancel(&self, nonce: &str, broadcaster: &str, now: i64) -> bool {
        nonce.strip_prefix("watch-") == Some(self.id.as_str())
            && self.source == broadcaster
            && self.outcome == "pending"
            && self.ends_at > now
    }
}

fn parse(text: &str) -> Option<Raid> {
    let data: Value = serde_json::from_str(text).ok()?;
    let outcome = match data["type"].as_str()? {
        "raid_update_v2" => "pending",
        "raid_go_v2" => "going",
        "raid_cancel_v2" => "canceled",
        _ => return None,
    };
    let raid = &data["raid"];
    let now = chrono::Utc::now().timestamp_millis();
    let started_at = chrono::DateTime::parse_from_rfc3339(raid["raid_created_at"].as_str()?)
        .ok()?
        .timestamp_millis();
    if !(now - 120_000..=now + 5_000).contains(&started_at) {
        return None;
    }
    let seconds = |key: &str| raid[key].as_u64().filter(|n| *n <= 120).map(|n| n as i64);
    let (viewers, ends_at, raid_now_at) = if outcome == "pending" {
        let remaining = seconds("remaining_duration_seconds")?;
        if remaining == 0 {
            return None;
        }
        (
            Some(
                raid["viewer_count"]
                    .as_u64()
                    .filter(|n| *n <= u32::MAX as u64)?,
            ),
            now + remaining * 1000,
            started_at + seconds("force_raid_now_seconds")? * 1000,
        )
    } else {
        (None, now + 3000, 0)
    };
    let login = raid["target_login"]
        .as_str()
        .filter(|s| crate::chat::valid_login(s))?;
    let avatar = raid["target_profile_image"]
        .as_str()
        .filter(|s| s.starts_with("https://static-cdn.jtvnw.net/") && s.len() < 512)
        .unwrap_or_default();
    Some(Raid {
        id: raid["id"]
            .as_str()
            .filter(|s| s.len() <= 58 && nonce(s))?
            .into(),
        source: raid["source_id"].as_str().filter(|s| id(s))?.into(),
        target: raid["target_id"].as_str().filter(|s| id(s))?.into(),
        login: login.into(),
        name: raid["target_display_name"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() < 128)
            .unwrap_or(login)
            .into(),
        avatar: avatar.into(),
        outcome,
        viewers,
        ends_at,
        started_at,
        raid_now_at,
    })
}

const RAID: &str = "raid.";
const POINTS: &str = "community-points-channel-v1.";

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Reward {
    pub title: String,
    pub cost: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct Redemption {
    pub id: String,
    pub user: String,
    pub name: String,
    pub login: String,
    pub time: String,
    pub reward_id: String,
    pub reward: Reward,
    pub input_required: bool,
}

pub(crate) fn redemption(text: &str, channel: &str) -> Option<Redemption> {
    let data: Value = serde_json::from_str(text).ok()?;
    let row = &data["data"]["redemption"];
    let reward = &row["reward"];
    let user = &row["user"];
    if data["type"] != "reward-redeemed" || row["channel_id"] != channel {
        return None;
    }
    let token = |key: &Value| key.as_str().filter(|value| nonce(value)).map(str::to_owned);
    let label = |key: &Value| {
        key.as_str()
            .filter(|value| {
                !value.trim().is_empty()
                    && value.len() <= 512
                    && !value.chars().any(char::is_control)
            })
            .map(str::to_owned)
    };
    let login = user["login"]
        .as_str()
        .filter(|value| crate::chat::valid_login(value))?;
    let time = chrono::DateTime::parse_from_rfc3339(row["redeemed_at"].as_str()?).ok()?;
    Some(Redemption {
        id: token(&row["id"])?,
        user: user["id"].as_str().filter(|value| id(value))?.into(),
        name: label(&user["display_name"]).unwrap_or_else(|| login.into()),
        login: login.into(),
        time: time.to_rfc3339(),
        reward_id: token(&reward["id"])?,
        reward: Reward {
            title: label(&reward["title"])?,
            cost: u32::try_from(reward["cost"].as_u64()?)
                .ok()
                .filter(|cost| *cost > 0)?,
        },
        input_required: reward["is_user_input_required"].as_bool()?,
    })
}

#[derive(Default)]
struct Topics {
    enabled: bool,
    rooms: BTreeMap<String, usize>,
    points: BTreeMap<String, broadcast::Sender<Redemption>>,
    icons: BTreeMap<String, std::sync::Arc<std::sync::OnceLock<Option<String>>>>,
}

impl Topics {
    fn wanted(&self) -> BTreeSet<String> {
        let raids = self.rooms.keys().take(LIMIT).filter(|_| self.enabled);
        raids
            .map(|channel| format!("{RAID}{channel}"))
            .chain(
                self.points
                    .keys()
                    .take(LIMIT)
                    .map(|channel| format!("{POINTS}{channel}")),
            )
            .collect()
    }
}

type Raids = BTreeMap<String, Raid>;

#[derive(Clone)]
pub(crate) struct Hub {
    topics: watch::Sender<Topics>,
    raids: watch::Sender<Raids>,
}

impl Hub {
    pub fn start(enabled: bool) -> Self {
        Self::start_at(
            enabled,
            format!("wss://hermes.twitch.tv/v1?clientId={}", crate::gql::CLIENT),
        )
    }

    pub(crate) fn start_at(enabled: bool, url: String) -> Self {
        let (topics, rooms) = watch::channel(Topics {
            enabled,
            ..Topics::default()
        });
        let (raids, _) = watch::channel(Raids::new());
        tauri::async_runtime::spawn(serve(url, rooms, raids.clone()));
        Self { topics, raids }
    }

    pub fn enable(&self, enabled: bool) {
        self.topics.send_if_modified(|topics| {
            if topics.enabled == enabled {
                return false;
            }
            topics.enabled = enabled;
            true
        });
    }

    pub fn points(&self, channel: &str) -> Option<PointsReader> {
        if !id(channel) {
            return None;
        }
        let channel = channel.to_owned();
        let mut events = None;
        self.topics.send_modify(|topics| {
            events = Some(
                topics
                    .points
                    .entry(channel.clone())
                    .or_insert_with(|| broadcast::channel(600).0)
                    .subscribe(),
            );
        });
        Some(PointsReader {
            hub: self.clone(),
            channel,
            events,
        })
    }

    pub fn complete(&self, event: &Value) {
        let Some(source) = event["sourceId"].as_str() else {
            return;
        };
        let Some(timestamp) = event["timestamp"]
            .as_str()
            .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok())
            .map(|time| time.timestamp_millis())
        else {
            return;
        };
        self.raids.send_if_modified(|raids| {
            let Some(raid) = raids.get_mut(source) else {
                return false;
            };
            if event["targetId"] != raid.target
                || !(0..=120_000).contains(&(timestamp - raid.started_at))
                || raid.outcome == "finished"
            {
                return false;
            }
            raid.outcome = "finished";
            true
        });
    }

    pub fn read(&self, source: &str) -> Option<Reader> {
        if !id(source) {
            return None;
        }
        self.topics
            .send_modify(|topics| *topics.rooms.entry(source.into()).or_default() += 1);
        Some(Reader {
            hub: self.clone(),
            source: source.into(),
        })
    }
}

pub(crate) struct Reader {
    hub: Hub,
    source: String,
}

impl Reader {
    pub fn current(&self) -> Option<Raid> {
        if !self.hub.topics.borrow().enabled {
            return None;
        }
        self.hub
            .raids
            .borrow()
            .get(&self.source)
            .filter(|raid| {
                raid.outcome != "finished" && raid.ends_at > chrono::Utc::now().timestamp_millis()
            })
            .cloned()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.hub.topics.send_modify(|topics| {
            if let Some(count) = topics.rooms.get_mut(&self.source) {
                *count -= 1;
                if *count == 0 {
                    topics.rooms.remove(&self.source);
                }
            }
        });
    }
}

pub(crate) struct PointsReader {
    hub: Hub,
    channel: String,
    events: Option<broadcast::Receiver<Redemption>>,
}

impl PointsReader {
    pub fn drain(&mut self) -> impl Iterator<Item = Redemption> + '_ {
        std::iter::from_fn(|| loop {
            match self.events.as_mut()?.try_recv() {
                Ok(event) => return Some(event),
                Err(broadcast::error::TryRecvError::Lagged(_)) => continue,
                Err(_) => return None,
            }
        })
    }

    pub fn fetch_icon(&self) {
        self.fetch_icon_from(crate::twitch::search::PUBLIC);
    }

    pub(crate) fn fetch_icon_from(&self, endpoint: &str) {
        let channel = self.channel.clone();
        self.hub.topics.send_if_modified(|topics| {
            topics.icons.entry(channel.clone()).or_insert_with(|| {
                let icon = std::sync::Arc::new(std::sync::OnceLock::new());
                let result = icon.clone();
                let endpoint = endpoint.to_owned();
                tokio::spawn(async move {
                    let _ =
                        result.set(crate::twitch::search::points_icon(&endpoint, &channel).await);
                });
                icon
            });
            false
        });
    }

    pub fn icon(&self) -> Option<String> {
        self.hub
            .topics
            .borrow()
            .icons
            .get(&self.channel)?
            .get()?
            .clone()
    }
}

impl Drop for PointsReader {
    fn drop(&mut self) {
        self.events.take();
        self.hub.topics.send_modify(|topics| {
            if topics
                .points
                .get(&self.channel)
                .is_some_and(|sender| sender.receiver_count() == 0)
            {
                topics.points.remove(&self.channel);
            }
        });
    }
}

fn next_delay(delay: u64) -> u64 {
    (delay * 2).min(120)
}

async fn serve(url: String, mut rooms: watch::Receiver<Topics>, publish: watch::Sender<Raids>) {
    let mut delay = 1;
    loop {
        let wanted = rooms.borrow_and_update().wanted();
        if wanted.is_empty() {
            if rooms.changed().await.is_err() {
                return;
            }
            delay = 1;
            continue;
        }
        let started = tokio::time::Instant::now();
        connection(&url, &mut rooms, &publish).await;
        if started.elapsed() >= Duration::from_secs(60) {
            delay = 1;
        }
        publish.send_replace(Raids::new());
        if rooms.borrow().wanted().is_empty() {
            continue;
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(delay);
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(deadline) => break,
                result = rooms.changed() => {
                    if result.is_err() { return; }
                    if rooms.borrow_and_update().wanted().is_empty() { break; }
                }
            }
        }
        delay = next_delay(delay);
    }
}

async fn connection(
    url: &str,
    rooms: &mut watch::Receiver<Topics>,
    publish: &watch::Sender<Raids>,
) -> Option<()> {
    let mut changes = rooms.clone();
    let config = WebSocketConfig::default()
        .max_message_size(Some(64 * 1024))
        .max_frame_size(Some(64 * 1024));
    let (socket, _) = tokio::select! {
        result = timeout(Duration::from_secs(10), connect_async_with_config(url, Some(config), false)) => result.ok()?.ok()?,
        _ = async {
            while changes.changed().await.is_ok() {
                if changes.borrow_and_update().wanted().is_empty() { break; }
            }
        } => return Some(()),
    };
    let (mut write, mut read) = socket.split();
    let text = timeout(Duration::from_secs(10), async {
        loop {
            match read.next().await?.ok()? {
                Message::Text(text) => return Some(text),
                Message::Ping(_) => write.flush().await.ok()?,
                Message::Close(_) => return None,
                _ => {}
            }
        }
    })
    .await
    .ok()??;
    let welcome: Value = serde_json::from_str(&text).ok()?;
    if welcome["type"] != "welcome" {
        return None;
    }
    let idle = Duration::from_secs(welcome["welcome"]["keepaliveSec"].as_u64()?.clamp(5, 60) + 3);
    let mut subscriptions = BTreeMap::<String, String>::new();
    let mut sequence = 0_u64;
    let mut rejected = BTreeMap::new();
    let mut accepted = BTreeMap::new();
    let mut ended = BTreeMap::<String, String>::new();
    let mut deadline = tokio::time::Instant::now() + idle;
    let mut empty_until = None;
    loop {
        let (enabled, wanted) = {
            let topics = rooms.borrow_and_update();
            (topics.enabled || !topics.points.is_empty(), topics.wanted())
        };
        if !enabled
            || empty_until
                .is_some_and(|until| wanted.is_empty() && tokio::time::Instant::now() >= until)
        {
            let _ = timeout(Duration::from_secs(1), write.close()).await;
            return Some(());
        }
        if wanted.is_empty() {
            empty_until
                .get_or_insert_with(|| tokio::time::Instant::now() + Duration::from_secs(15));
        } else {
            empty_until = None;
        }
        let removed: Vec<_> = subscriptions
            .iter()
            .filter(|(_, source)| !wanted.contains(*source))
            .map(|(sub, source)| (sub.clone(), source.clone()))
            .collect();
        if let Some(log) = crate::app_log::active() {
            if !removed.is_empty() {
                log.event(
                    crate::app_log::Level::Debug,
                    "raid_watch",
                    "unsubscribing",
                    Some(("count", removed.len() as u64)),
                );
            }
        }
        for (sub, source) in removed {
            subscriptions.remove(&sub);
            accepted.remove(&sub);
            rejected.remove(&source);
            if let Some(channel) = source.strip_prefix(RAID) {
                ended.remove(channel);
                publish.send_if_modified(|raids| raids.remove(channel).is_some());
            }
            sequence += 1;
            let frame =
                json!({"type":"unsubscribe","id":sequence.to_string(),"unsubscribe":{"id":sub}});
            timeout(idle, write.send(Message::Text(frame.to_string().into())))
                .await
                .ok()?
                .ok()?;
        }
        rejected.retain(|source, _| wanted.contains(source));
        let existing: BTreeSet<_> = subscriptions.values().cloned().collect();
        let mut pending: Vec<_> = wanted
            .difference(&existing)
            .filter(|source| {
                rejected
                    .get(*source)
                    .is_none_or(|(retry, _)| *retry <= tokio::time::Instant::now())
            })
            .collect();
        pending.sort_by_key(|topic| topic.starts_with(POINTS));
        for source in pending {
            sequence += 1;
            let sub = sequence.to_string();
            let frame = json!({"type":"subscribe","id":sub,"subscribe":{"id":sub,"type":"pubsub","pubsub":{"topic":source}},"timestamp":chrono::Utc::now().to_rfc3339()});
            subscriptions.insert(sub, source.clone());
            if let Some(log) = crate::app_log::active() {
                log.event(
                    crate::app_log::Level::Debug,
                    "raid_watch",
                    "subscribing",
                    None,
                );
            }
            timeout(idle, write.send(Message::Text(frame.to_string().into())))
                .await
                .ok()?
                .ok()?;
            sleep(Duration::from_millis(30)).await;
        }
        let retry = rejected
            .iter()
            .filter(|(source, _)| !subscriptions.values().any(|active| active == *source))
            .map(|(_, (at, _))| *at)
            .min()
            .unwrap_or(deadline);
        let message = tokio::select! {
            _ = tokio::time::sleep_until(empty_until.unwrap_or(deadline)), if empty_until.is_some() => continue,
            _ = tokio::time::sleep_until(retry), if retry < deadline => continue,
            result = rooms.changed() => {
                result.ok()?;
                continue;
            }
            message = tokio::time::timeout_at(deadline, read.next()) => message.ok()??,
        };
        deadline = tokio::time::Instant::now() + idle;
        let message = match message {
            Ok(message) => message,
            Err(Error::Capacity(_)) => {
                let close = Message::Close(Some(CloseFrame {
                    code: CloseCode::Size,
                    reason: "Hermes message too large".into(),
                }));
                let _ = timeout(Duration::from_secs(1), write.send(close)).await;
                return None;
            }
            Err(_) => return None,
        };
        let text = match message {
            Message::Text(text) => text,
            Message::Ping(_) => {
                timeout(idle, write.flush()).await.ok()?.ok()?;
                continue;
            }
            Message::Close(_) => return None,
            _ => continue,
        };
        let Ok(frame) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        match frame["type"].as_str() {
            Some("reconnect") => return None,
            Some("subscribeResponse" | "subscriptionRevocation") => {
                let response = &frame["subscribeResponse"];
                let id = if frame["type"] == "subscriptionRevocation" {
                    frame["subscriptionRevocation"]["subscription"]["id"].as_str()
                } else {
                    frame["parentId"].as_str()
                };
                let Some(id) = id else { continue };
                if response["result"] == "ok" {
                    if subscriptions.contains_key(id) {
                        accepted
                            .entry(id.to_owned())
                            .or_insert_with(tokio::time::Instant::now);
                    }
                } else if let Some(source) = subscriptions.remove(id) {
                    if let Some(channel) = source.strip_prefix(RAID) {
                        publish.send_if_modified(|raids| raids.remove(channel).is_some());
                    }
                    let healthy = accepted
                        .remove(id)
                        .is_some_and(|at| at.elapsed() >= Duration::from_secs(60));
                    let delay = if healthy {
                        1
                    } else {
                        rejected
                            .get(&source)
                            .map_or(1, |(_, delay)| next_delay(*delay))
                    };
                    rejected.insert(
                        source,
                        (
                            tokio::time::Instant::now() + Duration::from_secs(delay),
                            delay,
                        ),
                    );
                }
            }
            Some("notification") => {
                let notification = &frame["notification"];
                let Some(source) = notification["subscription"]["id"]
                    .as_str()
                    .and_then(|id| subscriptions.get(id))
                else {
                    continue;
                };
                let Some(body) = notification["pubsub"].as_str() else {
                    continue;
                };
                if let Some(channel) = source.strip_prefix(POINTS) {
                    if let Some(event) = redemption(body, channel) {
                        if let Some(sender) = rooms.borrow().points.get(channel) {
                            let _ = sender.send(event);
                        }
                    }
                    continue;
                }
                let Some(raid) = parse(body) else { continue };
                if source.strip_prefix(RAID) != Some(&raid.source)
                    || ended.get(&raid.source) == Some(&raid.id)
                {
                    continue;
                }
                publish.send_if_modified(|raids| {
                    if raid.outcome != "pending" {
                        if raids.get(&raid.source).is_none_or(|current| {
                            current.id != raid.id || current.outcome == "finished"
                        }) {
                            return false;
                        }
                        ended.insert(raid.source.clone(), raid.id.clone());
                    } else if raids.get(&raid.source).is_some_and(|current| {
                        current.started_at > raid.started_at
                            || (current.id == raid.id && current.outcome == "finished")
                    }) {
                        return false;
                    }
                    raids.insert(raid.source.clone(), raid);
                    true
                });
            }
            _ => {}
        }
    }
}


