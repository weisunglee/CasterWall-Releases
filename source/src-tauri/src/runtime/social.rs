use super::{announce, surface, Bridge, RUNTIME};
use crate::twitch::{Api, Channel, ChatOutcome, HelixRequest, Session};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, LazyLock, Mutex,
    },
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct Live {
    baseline: bool,
    absent: HashSet<String>,
    seen: HashMap<String, String>,
    online: HashMap<String, Value>,
}
impl Live {
    fn changes(&mut self, rows: &[Channel]) -> Vec<Value> {
        let mut events = Vec::new();
        let mut next = HashMap::new();
        for row in rows.iter().filter(|r| !r.started_at.is_empty()) {
            let event = json!({"event":"live","login":row.login,"name":row.name,"started_at":row.started_at,"online":true,"snapshot":!self.baseline});
            self.absent.remove(&row.id);
            if self
                .seen
                .insert(row.id.clone(), row.started_at.clone())
                .as_ref()
                != Some(&row.started_at)
            {
                events.push(event.clone());
            } else if !self.online.contains_key(&row.id) {
                let mut resumed = event.clone();
                resumed["resumed"] = true.into();
                events.push(resumed);
            }
            next.insert(row.id.clone(), event);
        }
        for (id, mut event) in self.online.drain() {
            if let std::collections::hash_map::Entry::Vacant(slot) = next.entry(id) {
                if self.absent.insert(slot.key().clone()) {
                    slot.insert(event);
                    continue;
                }
                self.absent.remove(slot.key());
                event["online"] = false.into();
                event["snapshot"] = false.into();
                events.push(event);
            }
        }
        self.online = next;
        if !self.baseline {
            events.push(json!({"event":"live_ready"}));
        }
        self.baseline = true;
        events
    }
    pub fn update(&mut self, rows: &[Channel]) {
        if RUNTIME.get().is_some_and(|r| {
            r.loaded
                .iter()
                .any(|p| p.permissions.follows && p.running().is_some())
        }) {
            for event in self.changes(rows) {
                announce(|p| p.follows, &event);
            }
        }
    }
}

#[derive(Default)]
struct Limits {
    posts: VecDeque<(Instant, String)>,
    refusals: HashMap<String, (&'static str, Instant)>,
    attempts: VecDeque<(Instant, String)>,
    sent: HashMap<String, Instant>,
    blocked: HashSet<String>,
    notified: HashSet<String>,
    retry: Option<Instant>,
}
impl Limits {
    fn retry_ms(&self, channel: &str, now: Instant) -> u64 {
        let mut until = now + Duration::from_secs(1);
        if let Some(at) = self.retry {
            until = until.max(at);
        }
        for (times, seconds) in [(&self.attempts, 60), (&self.posts, 60)] {
            if let Some((at, _)) = times.iter().rev().nth(9) {
                until = until.max(*at + Duration::from_secs(seconds));
            }
            if let Some((at, _)) = times.iter().rev().find(|(_, c)| c == channel) {
                until = until.max(*at + Duration::from_secs(30));
            }
        }
        if let Some((at, _)) = self
            .posts
            .iter()
            .rev()
            .filter(|(_, c)| c == channel)
            .nth(19)
        {
            until = until.max(*at + Duration::from_secs(3600));
        }
        until.duration_since(now).as_millis() as u64 + 1
    }
    fn reserve(&mut self, channel: &str, now: Instant) -> Result<(), &'static str> {
        if self
            .posts
            .iter()
            .filter(|(at, c)| c == channel && now.duration_since(*at).as_secs() < 3600)
            .count()
            >= 20
        {
            return Err("busy");
        }
        if self.blocked.contains(channel) {
            return Err("blocked");
        }
        self.refusals.retain(|_, (_, until)| *until > now);
        if let Some(("permission", _)) = self.refusals.get(channel) {
            return Err("permission");
        }
        self.attempts
            .retain(|(at, _)| now.duration_since(*at).as_secs() < 60);
        if self.retry.is_some_and(|at| at > now)
            || self.attempts.len() >= 10
            || self
                .attempts
                .iter()
                .any(|(at, c)| c == channel && now.duration_since(*at).as_secs() < 30)
        {
            return Err("busy");
        }
        self.attempts.push_back((now, channel.into()));
        Ok(())
    }
    fn block(&mut self, channel: &str, result: &ResultCode) -> bool {
        match result {
            Err("banned" | "timeout" | "suspended") => return self.blocked.insert(channel.into()),
            Err(reason @ ("followers" | "subscribers" | "emotes" | "permission")) => {
                self.refusals
                    .entry(channel.into())
                    .or_insert_with(|| (reason, Instant::now() + Duration::from_secs(600)));
            }
            _ => {}
        }
        false
    }
    fn mode(&mut self, channel: &str, row: &Value) -> Result<(), &'static str> {
        if let Some(&(reason, until)) = self.refusals.get(channel) {
            let flag = match reason {
                "followers" => "follower_mode",
                "subscribers" => "subscriber_mode",
                "emotes" => "emote_mode",
                _ => return Ok(()),
            };
            if row[flag] == true && until > Instant::now() {
                return Err(reason);
            }
            self.refusals.remove(channel);
        }
        Ok(())
    }
    fn post(
        &mut self,
        channel: &str,
        slow: u64,
        now: Instant,
        budget: &crate::live_chat::commands::SendWindow,
    ) -> Result<bool, &'static str> {
        self.posts
            .retain(|(at, _)| now.duration_since(*at).as_secs() < 3600);
        let count = self.posts.iter().filter(|(_, c)| c == channel).count();
        if count < 10 {
            self.notified.remove(channel);
        }
        if count >= 20
            || self
                .posts
                .iter()
                .rev()
                .take_while(|(at, _)| now.duration_since(*at).as_secs() < 60)
                .count()
                >= 10
            || self.retry.is_some_and(|at| at > now)
        {
            return Err("busy");
        }
        self.sent
            .retain(|_, at| now.duration_since(*at).as_secs() < 120);
        if self
            .sent
            .get(channel)
            .is_some_and(|at| now.duration_since(*at).as_secs() < slow.max(30))
        {
            return Err("busy");
        }
        budget.reserve(channel, false).map_err(|_| "busy")?;
        self.posts.push_back((now, channel.into()));
        self.sent.insert(channel.into(), now);
        Ok(count == 19 && self.notified.insert(channel.into()))
    }
}
struct Account {
    budget: Arc<crate::live_chat::commands::SendWindow>,
    epoch: Arc<AtomicBool>,
    api: Api,
    session: Session,
    logout: Arc<AtomicBool>,
    write: bool,
}
#[derive(Default)]
struct State {
    account: Option<Arc<Account>>,
    limits: Limits,
    receipts: VecDeque<(String, String, String)>,
    sending: HashSet<String>,
    waiting: Vec<Value>,
    views: HashMap<String, Vec<std::sync::Weak<Mutex<crate::live_chat::Room>>>>,
    uncertain: HashMap<String, Instant>,
}
static GENERATION: AtomicU64 = AtomicU64::new(0);
pub(super) fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}
static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);
pub(crate) fn refresh(session: &Session) {
    let mut state = STATE.lock().unwrap();
    if let Some(active) = state
        .account
        .clone()
        .filter(|a| a.session.user_id() == session.user_id())
    {
        state.authorize(
            &active.api,
            session,
            active.logout.clone(),
            active.budget.clone(),
        );
    }
}
pub(crate) fn authorize(
    api: &Api,
    session: &Session,
    logout: Arc<AtomicBool>,
    budget: Arc<crate::live_chat::commands::SendWindow>,
) {
    STATE
        .lock()
        .unwrap()
        .authorize(api, session, logout, budget);
}
impl State {
    fn authorize(
        &mut self,
        api: &Api,
        session: &Session,
        logout: Arc<AtomicBool>,
        budget: Arc<crate::live_chat::commands::SendWindow>,
    ) {
        let epoch = self
            .account
            .as_ref()
            .map(|a| a.epoch.clone())
            .unwrap_or_default();
        self.account = Some(Arc::new(Account {
            budget,
            epoch,
            api: api.clone(),
            session: session.socket_session(),
            logout,
            write: session
                .scopes
                .as_ref()
                .is_some_and(|s| s.iter().any(|x| x == "user:write:chat")),
        }));
    }
}
pub(crate) fn reset() {
    let mut state = STATE.lock().unwrap();
    let previous = std::mem::take(&mut *state);
    GENERATION.fetch_add(1, Ordering::AcqRel);
    if let Some(a) = previous.account {
        a.epoch.store(true, Ordering::Release);
    }
    drop(state);
    announce(|p| p.chat || p.follows, &json!({"event":"session_end"}));
}
impl State {
    fn active(&self, actor: &str) -> bool {
        self.account
            .as_ref()
            .is_some_and(|a| a.session.user_id() == actor && !a.logout.load(Ordering::Acquire))
    }
    fn receipt(&self, id: &str) -> Option<(&str, &str)> {
        self.receipts
            .iter()
            .find(|(key, _, _)| key == id)
            .map(|(_, plugin, name)| (plugin.as_str(), name.as_str()))
    }
    fn incoming(&mut self, event: Value) -> Option<String> {
        self.route(event, |event, skip| {
            if let Some(runtime) = RUNTIME.get() {
                for other in runtime
                    .loaded
                    .iter()
                    .filter(|p| p.permissions.chat && skip != Some(p.id.as_str()))
                    .filter_map(super::Loaded::running)
                {
                    other.send(event.clone());
                }
            }
        })
    }
    fn route(
        &mut self,
        mut event: Value,
        deliver: impl FnOnce(Value, Option<&str>),
    ) -> Option<String> {
        if event["self"] == true {
            if let Some((sender, name)) = self.receipt(event["id"].as_str()?) {
                event["own_auto"] = true.into();
                deliver(event, Some(sender));
                return Some(name.into());
            }
            if self
                .uncertain
                .get(event["channel"].as_str()?)
                .is_some_and(|at| at.elapsed() < Duration::from_secs(120))
            {
                return None;
            }
            if !self.sending.is_empty() {
                if self.waiting.len() < 256 {
                    self.waiting.push(event);
                }
                return None;
            }
        }
        deliver(event, None);
        None
    }
}
fn message(actor: &str, payload: &Value) -> Option<Value> {
    if payload["subscription"]["type"] != "channel.chat.message" {
        return None;
    }
    let e = &payload["event"];
    let badge = |key: &str| {
        e["badges"]
            .as_array()
            .is_some_and(|a| a.iter().any(|b| b["set_id"] == key))
    };
    Some(json!({
        "event":"chat",
        "channel":e["broadcaster_user_login"].as_str()?,
        "sender":e["chatter_user_login"].as_str()?,
        "name":e["chatter_user_name"].as_str()?,
        "text":e["message"]["text"].as_str()?,
        "id":e["message_id"].as_str()?,
        "self":e["chatter_user_id"]==actor,
        "moderator":badge("moderator")||badge("lead_moderator"),
        "broadcaster":e["chatter_user_id"]==e["broadcaster_user_id"],
        "own_auto":false
    }))
}
pub(crate) fn chat(
    actor: &str,
    payload: &Value,
    rooms: &[Arc<Mutex<crate::live_chat::Room>>],
) -> Option<String> {
    if !RUNTIME
        .get()?
        .loaded
        .iter()
        .any(|p| p.permissions.chat && p.running().is_some())
    {
        return None;
    }
    receive(actor, payload, rooms)
}
fn receive(
    actor: &str,
    payload: &Value,
    rooms: &[Arc<Mutex<crate::live_chat::Room>>],
) -> Option<String> {
    let event = message(actor, payload)?;
    let mut state = STATE.lock().unwrap();
    if !state.active(actor) {
        return None;
    }
    if event["self"] == true
        && state.sending.contains(event["channel"].as_str()?)
        && state.views.len() < 256
    {
        state.views.insert(
            event["id"].as_str()?.into(),
            rooms.iter().map(Arc::downgrade).collect(),
        );
    }
    state.incoming(event)
}

type ResultCode = Result<String, &'static str>;
fn outcome(result: ChatOutcome) -> ResultCode {
    if let Some(reason) = result.drop_reason {
        return Err(match reason.code.as_str() {
            "msg_banned" | "banned" => "banned",
            "msg_channel_suspended" => "suspended",
            "msg_timedout" | "timed_out" => "timeout",
            "msg_followersonly" | "msg_followersonly_followed" | "msg_followersonly_zero" => {
                "followers"
            }
            "msg_subsonly" => "subscribers",
            "msg_emoteonly" => "emotes",
            "msg_slowmode" => "slow",
            "msg_ratelimit" | "rate" => "busy",
            "permission" => "permission",
            "automod_held" | "msg_held" | "msg_held_for_review" => "held",
            _ => "rejected",
        });
    }
    result
        .message_id
        .filter(|id| result.is_sent && !id.is_empty())
        .ok_or("unconfirmed")
}
impl Account {
    async fn get(&self, path: &str, key: &str, value: &str) -> Result<Value, &'static str> {
        self.api
            .chat_request(&self.session, reqwest::Method::GET, path)
            .query(&[(key, value)])
            .timeout(Duration::from_secs(6))
            .send_helix()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| match e.status().map(|s| s.as_u16()) {
                Some(401 | 403) => "permission",
                _ => "unavailable",
            })?
            .json::<Value>()
            .await
            .map_err(|_| "unavailable")
    }
    async fn send(
        &self,
        channel: &str,
        text: &str,
        stopped: &AtomicBool,
        bridge: Option<&Bridge>,
        notice: &impl Fn(String),
        label: &mut String,
    ) -> ResultCode {
        let users = self.get("users", "login", channel).await?;
        let user = &users["data"][0];
        if user["login"] != channel {
            return Err("unavailable");
        }
        if let Some(name) = user["display_name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            *label = if name.eq_ignore_ascii_case(channel) {
                name.into()
            } else {
                format!("{name} ({channel})")
            };
        }
        let id = user["id"].as_str().ok_or("unavailable")?;
        let settings = self.get("chat/settings", "broadcaster_id", id).await?;
        let row = &settings["data"][0];
        if row["broadcaster_id"] != id {
            return Err("unavailable");
        }
        {
            let mut state = STATE.lock().unwrap();
            if self.epoch.load(Ordering::Acquire) {
                return Err("unavailable");
            }
            state.limits.mode(channel, row)?;
        }
        let slow = if row["slow_mode"] == true {
            row["slow_mode_wait_time"].as_u64().unwrap_or(120)
        } else {
            0
        };
        if self.epoch.load(Ordering::Acquire)
            || self.logout.load(Ordering::Acquire)
            || stopped.load(Ordering::Acquire)
        {
            return Err("unavailable");
        }
        if let Some(bridge) = bridge {
            let room = bridge
                .rooms
                .lock()
                .unwrap()
                .get(channel)
                .and_then(|r| r.upgrade());
            if let Some(room) = room {
                if !room
                    .lock()
                    .unwrap()
                    .reserve_automatic(self.session.user_id(), id, slow)
                {
                    return Err("busy");
                }
            }
        }
        let capped = {
            let mut state = STATE.lock().unwrap();
            if self.epoch.load(Ordering::Acquire)
                || self.logout.load(Ordering::Acquire)
                || stopped.load(Ordering::Acquire)
            {
                return Err("unavailable");
            }
            state
                .limits
                .post(channel, slow, Instant::now(), &self.budget)?
        };
        if capped {
            notice(crate::locale::fmt(
                "Automatic chat reached the limit of 20 messages per hour in {}.",
                &[label],
            ));
        }
        let response = self
            .api
            .chat_send(&self.session, id, text, None)
            .await
            .map_err(|_| "unconfirmed")?;
        if let Some(wait) = response.retry_after.filter(|s| *s > 0) {
            let mut state = STATE.lock().unwrap();
            if !self.epoch.load(Ordering::Acquire) && !self.logout.load(Ordering::Acquire) {
                state.limits.retry = Some(Instant::now() + Duration::from_secs(wait as u64));
            }
        }
        outcome(response)
    }
}
pub(super) fn retry_ms(channel: &str) -> u64 {
    STATE
        .lock()
        .unwrap()
        .limits
        .retry_ms(channel, Instant::now())
}
pub(super) fn say(
    bridge: &Bridge,
    plugin: &str,
    channel: &str,
    text: &str,
    stopped: Arc<AtomicBool>,
    events: std::sync::mpsc::Sender<Value>,
) -> Result<(), &'static str> {
    let ui = bridge.clone();
    let id = plugin.to_owned();
    submit(
        Some(bridge.clone()),
        plugin,
        channel,
        text,
        stopped,
        events,
        move |text| {
            ui.script(surface::script(
                surface::NOTICE,
                &json!({"id":id,"text":text}),
            ));
        },
    )
}
fn submit(
    bridge: Option<Bridge>,
    plugin: &str,
    channel: &str,
    text: &str,
    stopped: Arc<AtomicBool>,
    events: std::sync::mpsc::Sender<Value>,
    notice: impl Fn(String) + Send + Sync + 'static,
) -> Result<(), &'static str> {
    let account = {
        let mut state = STATE.lock().unwrap();
        let account = state.account.clone().ok_or("unavailable")?;
        if !account.write {
            return Err("permission");
        }
        if account.logout.load(Ordering::Acquire) {
            return Err("unavailable");
        }
        if state.sending.contains(channel) {
            return Err("busy");
        }
        state.limits.reserve(channel, Instant::now())?;
        state.sending.insert(channel.into());
        account
    };

    let (plugin, channel, text) = (plugin.to_owned(), channel.to_owned(), text.to_owned());
    tauri::async_runtime::spawn(async move {
        let mut label = channel.clone();
        let result = account
            .send(
                &channel,
                &text,
                &stopped,
                bridge.as_ref(),
                &notice,
                &mut label,
            )
            .await;
        let name = RUNTIME
            .get()
            .and_then(|r| r.loaded.iter().find(|p| p.id == plugin))
            .map_or_else(|| plugin.clone(), |p| p.name.clone());
        let mut state = STATE.lock().unwrap();
        if account.epoch.load(Ordering::Acquire)
            || account.logout.load(Ordering::Acquire)
            || !state.active(account.session.user_id())
        {
            return;
        }
        state.sending.remove(&channel);
        if let Ok(id) = &result {
            state
                .receipts
                .push_back((id.clone(), plugin.clone(), name.clone()));
            if state.receipts.len() > 512 {
                state.receipts.pop_front();
            }
        }
        if matches!(result, Err("unconfirmed" | "held")) {
            state
                .uncertain
                .retain(|_, at| at.elapsed() < Duration::from_secs(120));
            state.uncertain.insert(channel.clone(), Instant::now());
        }
        let notify = state.limits.block(&channel, &result);
        for event in std::mem::take(&mut state.waiting) {
            state.incoming(event);
        }
        let rooms = result
            .as_ref()
            .ok()
            .and_then(|id| state.views.remove(id))
            .unwrap_or_default();
        if state.sending.is_empty() {
            state.views.clear();
        }
        drop(state);
        if let Ok(id) = &result {
            for room in rooms.into_iter().filter_map(|r| r.upgrade()) {
                let mut room = room.lock().unwrap();
                if let Some(line) = room.lines.iter_mut().find(|l| l.id == *id) {
                    line.automatic = Some(name.clone());
                    room.dirty = true;
                }
            }
        }
        if notify {
            notice(if result == Err("suspended") {
                crate::locale::fmt(
                    "Automatic chat stopped in {} because the channel was suspended.",
                    &[&label],
                )
            } else {
                crate::locale::fmt(
                    "Automatic chat stopped in {} after a ban or timeout.",
                    &[&label],
                )
            });
        }
        if let Some(log) = crate::app_log::active() {
            log.fields(
                crate::app_log::Level::Info,
                "chat",
                "automatic_send",
                json!({"count":1,"refusal":result.as_ref().err()}),
            );
        }
        let _ = events.send(json!({"event":"said","channel":channel,"error":result.err()}));
    });
    Ok(())
}


