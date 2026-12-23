use super::*;
use crate::twitch::HelixRequest;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Weak,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Post {
    pub login: String,
    actor: String,
    broadcaster: String,
    nonce: String,
    message: String,
    reply_parent_message_id: Option<String>,
    user: Option<String>,
    retry: Option<String>,
    #[serde(skip)]
    room: Weak<Mutex<Room>>,
}

#[derive(Serialize)]
struct Entry {
    nonce: String,
    message: String,
    parent: Option<String>,
    user: Option<String>,
    timestamp: i64,
    status: &'static str,
    id: Option<String>,
    reason: Option<String>,
    #[serde(skip)]
    created: Instant,
}

#[derive(Default, Serialize)]
pub struct Delivery {
    pub inputs: VecDeque<String>,
    pub author: String,
    pub manager: bool,
    slow: i64,
    slow_until: i64,
    limited_until: i64,
    entries: VecDeque<Entry>,
    receipts: VecDeque<String>,
    candidates: VecDeque<String>,
    #[serde(skip)]
    pub(super) settings_session: Option<Arc<Session>>,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl Post {

    pub(super) fn valid(&self) -> bool {
        crate::chat::valid_login(&self.login)
            && commands::id(&self.actor)
            && commands::id(&self.broadcaster)
            && commands::nonce(&self.nonce)
            && self.retry.as_deref().is_none_or(commands::nonce)
            && match (&self.reply_parent_message_id, &self.user) {
                (None, None) => true,
                (Some(id), Some(user)) => commands::nonce(id) && commands::id(user),
                _ => false,
            }
            && !self.message.trim().is_empty()
            && !commands::reserved(&self.message)
            && self.message.chars().count() <= 500
            && !commands::controls(&self.message)
    }

    pub(crate) fn queue(&mut self, room: &Arc<Mutex<Room>>, state: &mut Room) -> bool {
        if self.actor != state.actor || self.broadcaster != state.broadcaster {
            return false;
        }
        let d = &mut state.delivery;
        if d.receipts.contains(&self.nonce) || d.entries.iter().any(|e| e.nonce == self.nonce) {
            return false;
        }
        if let Some(previous) = &self.retry {
            let Some(index) = d.entries.iter().position(|e| {
                &e.nonce == previous
                    && e.retryable()
                    && e.message == self.message
                    && e.parent == self.reply_parent_message_id
                    && e.user == self.user
            }) else {
                return false;
            };
            d.entries.remove(index);
        }
        d.receipts.push_back(self.nonce.clone());
        if d.receipts.len() > 128 {
            d.receipts.pop_front();
        }
        if d.inputs.back() != Some(&self.message) {
            d.inputs.push_back(self.message.clone());
            if d.inputs.len() > 50 {
                d.inputs.pop_front();
            }
        }
        if !d
            .entries
            .iter()
            .any(|e| matches!(e.status, "sending" | "unknown"))
        {
            d.candidates.clear();
        }
        self.room = Arc::downgrade(room);
        d.entries.push_back(Entry {
            nonce: self.nonce.clone(),
            message: self.message.clone(),
            user: self.user.clone(),
            parent: self.reply_parent_message_id.clone(),
            timestamp: now(),
            created: Instant::now(),
            status: "queued",
            id: None,
            reason: None,
        });
        state.dirty = true;
        true
    }
    pub(crate) fn fail(&self, status: &'static str) {
        if let Some(room) = self.room.upgrade() {
            let mut state = room.lock().unwrap();
            if let Some(entry) = state
                .delivery
                .entries
                .iter_mut()
                .find(|e| e.nonce == self.nonce)
            {
                entry.status = status;
                state.dirty = true;
            }
        }
    }
}

impl Entry {
    fn retryable(&self) -> bool {
        !matches!(
            self.status,
            "queued" | "sending" | "accepted" | "review" | "unknown"
        )
    }
}
impl Delivery {
    pub(super) fn refresh(&mut self, session: &Session) {
        if !self
            .settings_session
            .as_ref()
            .is_some_and(|old| old.same_token(session))
        {
            self.settings_session = Some(Arc::new(session.socket_session()));
        }
    }
    pub(super) fn expire(&mut self) -> bool {
        let mut changed = false;
        for entry in &mut self.entries {
            if entry.status == "queued" && entry.created.elapsed() >= Duration::from_secs(8) {
                entry.status = "busy";
                changed = true;
            }
        }
        if !self
            .entries
            .iter()
            .any(|e| matches!(e.status, "sending" | "unknown"))
        {
            self.candidates.clear();
        }
        let count = self.entries.len();
        self.entries
            .retain(|e| e.created.elapsed() < LINE_RETENTION);
        while self.entries.len() > ROOM_LINE_LIMIT {
            self.entries.pop_front();
        }
        changed || count != self.entries.len()
    }
    pub(super) fn observe(&mut self, event: Option<&RoomEvent>, actor: &str) {
        match event {
            Some(RoomEvent::Message(line)) => {
                if self.entries.iter().any(|e| e.id.as_ref() == Some(&line.id)) {
                    self.entries.retain(|e| e.id.as_ref() != Some(&line.id));
                } else if line.user == actor
                    && self.entries.iter().any(|e| {
                        matches!(e.status, "sending" | "unknown")
                            && e.created <= line.received
                            && e.created.elapsed() < Duration::from_secs(60)
                    })
                {
                    self.candidates.push_back(line.id.clone());
                    if self.candidates.len() > ROOM_LINE_LIMIT {
                        self.candidates.pop_front();
                    }
                }
            }
            Some(RoomEvent::Delete(id)) => self.entries.retain(|e| e.id.as_ref() != Some(id)),
            Some(RoomEvent::Clear) => self.entries.retain(|e| e.status != "accepted"),
            Some(RoomEvent::ClearUser(user)) if user == actor => {
                self.entries.retain(|e| e.status != "accepted")
            }
            _ => (),
        }
    }
}

impl Room {
    pub(crate) fn reserve_automatic(
        &mut self,
        actor: &str,
        broadcaster: &str,
        seconds: u64,
    ) -> bool {
        if self.actor != actor || self.broadcaster != broadcaster {
            return false;
        }
        let at = now();
        if at < self.delivery.limited_until {
            return false;
        }
        if !self.privileged() {
            if at < self.delivery.slow_until {
                return false;
            }
            self.delivery.slow = seconds.min(120) as i64;
            self.delivery.slow_until = at + 1000 * self.delivery.slow.max(1);
            self.dirty = true;
        }
        true
    }
    fn privileged(&self) -> bool {
        self.actor == self.broadcaster
            || self.delivery.manager
            || self.own_badges.iter().any(|badge| {
                matches!(
                    badge.split('/').next(),
                    Some("moderator" | "lead_moderator" | "vip" | "broadcaster")
                )
            })
    }
    fn finish_post(
        &mut self,
        nonce: &str,
        result: Result<crate::twitch::ChatOutcome, crate::twitch::Error>,
    ) {
        let d = &mut self.delivery;
        let Some(i) = d.entries.iter().position(|e| e.nonce == nonce) else {
            return;
        };
        self.dirty = true;
        let e = &mut d.entries[i];
        let Ok(outcome) = result else {
            e.status = "unknown";
            return;
        };
        e.id = outcome.message_id.filter(|s| commands::nonce(s));
        d.candidates.retain(|id| Some(id) != e.id.as_ref());
        if e.id
            .as_ref()
            .is_some_and(|id| self.recent_ids.contains(id) || self.pins.removed.contains(id))
        {
            d.entries.remove(i);
            return;
        }
        if let Some(seconds) = outcome.retry_after {
            d.limited_until = d.limited_until.max(now() + seconds * 1000);
        }
        e.status = if outcome.is_sent && outcome.drop_reason.is_none() {
            if e.id.is_some() {
                "accepted"
            } else {
                "unknown"
            }
        } else if let Some(drop) = outcome.drop_reason {
            e.reason = drop.message;
            match drop.code.as_str() {
                "msg_duplicate" => "duplicate",
                "automod_held" | "msg_held" | "msg_held_for_review" => "review",
                "msg_slowmode" | "msg_ratelimit" | "rate" => "rate",
                "permission" => "permission",
                _ => "rejected",
            }
        } else {
            "rejected"
        };
    }
}

impl Chat {
    pub(crate) fn send(
        &mut self,
        api: &Api,
        session: &Session,
        post: Post,
        logout: Arc<AtomicBool>,
    ) {
        let Some(room) = post.room.upgrade() else {
            return;
        };
        if !self
            .rooms
            .get(&post.login)
            .is_some_and(|(_, r, _)| Arc::ptr_eq(r, &room))
            || logout.load(Ordering::Acquire)
        {
            return;
        }
        {
            let mut state = room.lock().unwrap();
            let Some(index) = state
                .delivery
                .entries
                .iter()
                .position(|e| e.nonce == post.nonce && e.status == "queued")
            else {
                return;
            };
            let privileged = state.privileged();
            let ready = state.phase == "ready"
                && state.actor == session.user_id()
                && session
                    .scopes
                    .as_ref()
                    .is_some_and(|scopes| scopes.iter().any(|s| s == "user:write:chat"));
            let target = post.reply_parent_message_id.as_ref().is_none_or(|id| {
                state.lines.iter().any(|l| {
                    !l.deleted
                        && l.notice.is_none()
                        && &l.id == id
                        && Some(&l.user) == post.user.as_ref()
                })
            });
            let d = &mut state.delivery;
            let at = now();
            d.entries[index].status = if !ready {
                "permission"
            } else if !target {
                "target"
            } else if d.entries[index].created.elapsed() >= Duration::from_secs(8) {
                "busy"
            } else if at < d.limited_until || !privileged && at < d.slow_until {
                "rate"
            } else if let Err(wait) = self.operations.reserve_post(&post.login, privileged) {
                d.limited_until = at + wait.as_millis() as i64;
                "rate"
            } else {
                if !privileged {
                    d.slow_until = at + 1000 * d.slow.max(1);
                }
                "sending"
            };
            state.dirty = true;
            if state.delivery.entries[index].status != "sending" {
                return;
            }
        }
        while self.posting.try_join_next().is_some() {}
        let api = api.clone();
        let session = session.socket_session();
        self.posting.spawn(async move {
            if logout.load(Ordering::Acquire) {
                return;
            }
            let result = api
                .chat_send(
                    &session,
                    &post.broadcaster,
                    &post.message,
                    post.reply_parent_message_id.as_deref(),
                )
                .await;
            if !logout.load(Ordering::Acquire) {
                room.lock().unwrap().finish_post(&post.nonce, result);
            }
        });
    }
}

async fn slow_mode(api: &Api, session: &Session, channel: &str) -> Option<i64> {
    let body = api
        .chat_request(session, reqwest::Method::GET, "chat/settings")
        .query(&[("broadcaster_id", channel)])
        .send_helix()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json::<Value>()
        .await
        .ok()?;
    let row = &body["data"][0];
    if row["broadcaster_id"] != channel {
        return None;
    }
    if !row["slow_mode"].as_bool()? {
        return Some(0);
    }
    row["slow_mode_wait_time"]
        .as_i64()
        .filter(|seconds| (1..=120).contains(seconds))
}

pub(super) async fn settings(
    api: &Api,
    ui: &Bridge,
    login: &str,
    channel: &str,
    sink: &Mutex<Room>,
) {
    loop {
        while !ui.render_chat(login) {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let Some(session) = sink.lock().unwrap().delivery.settings_session.clone() else {
            return;
        };
        if let Some(wait) = slow_mode(api, &session, channel).await {
            let mut room = sink.lock().unwrap();
            if wait != room.delivery.slow {
                let previous = room.delivery.slow.max(1);
                room.delivery.slow = wait;
                if room.delivery.slow_until > 0 {
                    room.delivery.slow_until += (wait.max(1) - previous) * 1000;
                }
                room.dirty = true;
            }
        }
        tokio::time::sleep(Duration::from_secs(60)).await
    }
}


