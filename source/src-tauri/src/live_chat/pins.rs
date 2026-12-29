use super::{commands, Api, Arc, Bridge, Duration, Instant, Mutex, Room, RoomEvent, Session};
use crate::oauth;
use crate::twitch::HelixRequest;
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize, PartialEq, Eq, Debug)]
pub(crate) struct Pin {
    pub id: String,
    pub user: String,
    pub author: String,
    pub text: Option<String>,
    pub ends: Option<i64>,
    pub updated: String,
    pub editable: bool,
    #[serde(skip)]
    started: chrono::DateTime<chrono::FixedOffset>,
}

pub(super) fn time(value: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    chrono::DateTime::parse_from_rfc3339(value).ok()
}

pub(super) fn ordered<T>(
    mut rows: Vec<T>,
    fields: impl Fn(&T) -> (&str, &str, chrono::DateTime<chrono::FixedOffset>),
) -> Vec<T> {
    use std::cmp::Reverse;
    rows.sort_by_cached_key(|row| {
        let (_, updated, started) = fields(row);
        Reverse((time(updated), started))
    });
    let mut seen = std::collections::HashSet::new();
    rows.retain(|row| seen.insert(fields(row).0.to_owned()));
    rows.sort_by(|a, b| {
        let (id, _, start) = fields(a);
        let (other, _, next) = fields(b);
        next.cmp(&start).then_with(|| id.cmp(other))
    });
    rows
}

impl Pin {
    pub(super) fn list(rows: &[Value], channel: &str, editable: bool) -> Vec<Self> {
        ordered(
            rows.iter()
                .filter_map(|row| Self::parse(row, channel, editable))
                .collect(),
            |pin| (&pin.id, &pin.updated, pin.started),
        )
    }

    pub fn parse(row: &Value, channel: &str, editable: bool) -> Option<Self> {
        if row["broadcaster_id"] != channel {
            return None;
        }
        let ends = match row.get("ends_at")? {
            Value::Null => None,
            value => Some(
                chrono::DateTime::parse_from_rfc3339(value.as_str()?)
                    .ok()?
                    .timestamp_millis(),
            ),
        };
        let updated = row["updated_at"].as_str()?;
        let version = time(updated)?;
        let started = match row.get("starts_at") {
            Some(value) => time(value.as_str()?)?,
            None => version,
        };
        Some(Self {
            id: row["message_id"]
                .as_str()
                .filter(|s| commands::nonce(s))?
                .into(),
            user: row["sender_user_id"]
                .as_str()
                .filter(|s| commands::id(s))?
                .into(),
            author: row["sender_user_name"]
                .as_str()
                .filter(|s| !s.trim().is_empty())?
                .into(),
            started,
            text: row["message"]["text"].as_str().map(String::from),
            updated: updated.into(),
            ends,
            editable,
        })
    }

    pub(super) fn expired(&self) -> bool {
        self.ends
            .is_some_and(|at| at <= chrono::Utc::now().timestamp_millis())
    }
}

#[derive(Default)]
pub(crate) struct SyncState {
    session: Option<Arc<Session>>,
    viewer_epoch: u64,
    revision: u64,
    due: Option<Instant>,
    forbidden_until: Option<Instant>,
    pub(super) removed: std::collections::VecDeque<String>,
}

impl Room {
    pub(super) fn pin_session(&mut self, session: &Session) {
        let scopes = session.scopes.as_deref().unwrap_or_default();
        let allowed = scopes
            .iter()
            .any(|s| s == oauth::DELETE || s == "moderator:read:chat_messages");
        if self.pins.session.as_ref().map_or(!allowed, |s| {
            allowed && s.same_token(session) && s.scopes == session.scopes
        }) {
            return;
        }
        self.pins.forbidden_until = None;
        self.pins.session = allowed.then(|| {
            let mut current = session.socket_session();
            current.scopes.clone_from(&session.scopes);
            Arc::new(current)
        });
        self.refresh_pin();
    }

    pub(crate) fn refresh_pin(&mut self) {
        self.pins.revision += 1;
        self.pins.viewer_epoch += 1;
        self.pins.due = None;
        self.dirty |= self.official_pins.take().is_some();
        self.clear_viewer_pins();
    }

    fn clear_viewer_pins(&mut self) {
        self.dirty |= !self.viewer_pins.is_empty();
        self.viewer_pins.clear();
    }

    pub(super) fn recheck_pins(&mut self, target: &str, removed: bool) {
        self.pins.revision += 1;
        self.pins.due = None;
        if let Some(rows) = &mut self.official_pins {
            if removed {
                rows.retain(|pin| pin.id != target);
            } else if let Some(pin) = rows.iter_mut().find(|pin| pin.id == target) {
                pin.editable = false;
            }
            self.dirty = true;
        }
    }

    pub(super) fn moderate_pin(&mut self, event: &RoomEvent) {
        if matches!(event, RoomEvent::Message(_)) {
            return;
        }
        if let RoomEvent::Delete(id) = event {
            self.pins.removed.push_back(id.clone());
            if self.pins.removed.len() > super::DEDUP_LIMIT {
                self.pins.removed.pop_front();
            }
        } else {
            self.pins.revision += 1;
        }
        let keep = |id: &str, user: &str| match event {
            RoomEvent::Delete(target) => id != target,
            RoomEvent::ClearUser(target) => user != target,
            _ => false,
        };
        let count = self.viewer_pins.len();
        self.viewer_pins.retain(|pin| keep(&pin.id, &pin.user));
        self.dirty |= count != self.viewer_pins.len();
        if let Some(rows) = &mut self.official_pins {
            let count = rows.len();
            rows.retain(|pin| keep(&pin.id, &pin.user));
            self.dirty |= count != rows.len();
        }
    }

    fn pin_result(&mut self, revision: u64, result: Result<Vec<Pin>, Option<StatusCode>>) {
        if revision != self.pins.revision || self.phase != "ready" {
            return;
        }
        if matches!(result, Err(Some(StatusCode::FORBIDDEN))) {
            self.pins.forbidden_until = Some(Instant::now() + Duration::from_secs(15 * 60));
        }
        self.update_pin(revision, result.ok());
    }

    fn update_pin(&mut self, revision: u64, mut pins: Option<Vec<Pin>>) {
        if revision != self.pins.revision || self.phase != "ready" {
            return;
        }
        if let Some(rows) = &mut pins {
            rows.retain(|pin| {
                let at = pin.started.timestamp_millis();
                !pin.expired()
                    && !self.blocked.contains(&pin.user)
                    && !self.pins.removed.contains(&pin.id)
                    && !self.cleared_through.is_some_and(|cutoff| at <= cutoff)
                    && !self
                        .user_clears
                        .get(&pin.user)
                        .is_some_and(|cutoff| at <= *cutoff)
            });
            self.clear_viewer_pins();
        }
        self.pins.due =
            Some(Instant::now() + Duration::from_secs(if pins.is_none() { 60 } else { 15 }));
        self.dirty |= self.official_pins != pins;
        self.official_pins = pins;
    }
}

pub(super) async fn fetch(
    api: &Api,
    session: &Session,
    channel: &str,
) -> Result<Vec<Pin>, Option<StatusCode>> {
    let scopes = session.scopes.as_deref().unwrap_or_default();
    let editable = scopes.iter().any(|s| s == oauth::DELETE)
        && (session.user_id() == channel || scopes.iter().any(|s| s == oauth::MODERATED));
    let request = api
        .chat_request(session, Method::GET, "chat/pins")
        .query(&[
            ("broadcaster_id", channel),
            ("moderator_id", session.user_id()),
        ])
        .timeout(Duration::from_secs(8));
    let response = request
        .send_helix()
        .await
        .map_err(|_| None)?
        .error_for_status()
        .map_err(|error| error.status())?
        .json::<Value>()
        .await
        .map_err(|_| None)?;
    Ok(Pin::list(
        response["data"].as_array().ok_or(None)?,
        channel,
        editable,
    ))
}

pub(super) async fn poll(api: &Api, ui: &Bridge, login: &str, channel: &str, sink: &Mutex<Room>) {
    tokio::join!(
        official(api, ui, login, channel, sink),
        public(ui, login, channel, sink)
    );
}

async fn public(ui: &Bridge, login: &str, channel: &str, sink: &Mutex<Room>) {
    let mut reader = None;
    let mut raids = None;
    let mut points = None;
    let mut generation = (0, 0);
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let visible = ui.render_chat(login) && ui.pin_visible(login);
        let mut room = sink.lock().unwrap();
        if visible && room.phase == "ready" {
            if raids.is_none() {
                raids = ui.raid_watch.read(channel);
            }
        } else {
            raids = None;
        }
        let raid = raids.as_ref().and_then(crate::raid_watch::Reader::current);
        if room.watched_raid != raid {
            room.watched_raid = raid;
            room.dirty = true;
        }
        if room.phase == "ready" {
            if points.is_none() {
                points = ui.raid_watch.points(channel);
            }
            if let Some(feed) = &mut points {
                let mut received = false;
                for event in feed.drain() {
                    received = true;
                    room.receive_redemption(event);
                }
                if received {
                    feed.fetch_icon();
                }
                let icon = feed.icon();
                if room.points_icon != icon {
                    room.points_icon = icon;
                    room.dirty = true;
                }
            }
        } else {
            points = None;
        }
        let epoch = (
            room.epoch.load(std::sync::atomic::Ordering::Acquire),
            room.pins.viewer_epoch,
        );
        if generation != epoch || !visible || room.phase != "ready" || room.official_pins.is_some()
        {
            generation = epoch;
            reader = None;
            room.clear_viewer_pins();
        }
        if visible && room.phase == "ready" && room.official_pins.is_none() {
            if reader.is_none() {
                reader = ui.pin_hub.read(channel);
            }
            if let Some(view) = &mut reader {
                view.update(&mut room);
            }
        }
    }
}

async fn official(api: &Api, ui: &Bridge, login: &str, channel: &str, sink: &Mutex<Room>) {
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let visible = ui.render_chat(login) && ui.pin_visible(login);
        let (session, revision, generation) = {
            let mut room = sink.lock().unwrap();
            if !visible || room.phase != "ready" {
                if room.official_pins.is_some() || room.pins.due.is_some() {
                    room.refresh_pin()
                }
                continue;
            }
            if let Some(rows) = &mut room.official_pins {
                let count = rows.len();
                rows.retain(|pin| !pin.expired());
                room.dirty |= count != rows.len();
            }
            let now = Instant::now();
            if [room.pins.due, room.pins.forbidden_until]
                .into_iter()
                .flatten()
                .any(|due| due > now)
            {
                continue;
            }
            let Some(session) = room.pins.session.clone() else {
                continue;
            };
            (
                session,
                room.pins.revision,
                room.epoch.load(std::sync::atomic::Ordering::Acquire),
            )
        };
        let response = fetch(api, &session, channel).await;
        let mut room = sink.lock().unwrap();
        if generation == room.epoch.load(std::sync::atomic::Ordering::Acquire)
            && ui.pin_visible(login)
        {
            room.pin_result(revision, response);
        }
    }
}






