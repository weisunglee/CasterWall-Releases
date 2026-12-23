use crate::twitch::HelixRequest;
#[path = "access.rs"]
mod access;

use super::{Api, Chat, Room, RoomEvent, Session};
use super::{Arc, Duration, HashMap, HashSet, Instant, Mutex, VecDeque};
use crate::oauth::{self, Feature, MODERATED};
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::Deserialize;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Result<T> = std::result::Result<T, &'static str>;
const DENIED: &str = "You do not have permission";
const INVALID: &str = "Invalid command or arguments";
const TARGET: &str = "Invalid channel or target";
const PROTECTED: &str = "This account is protected or cannot be verified in this channel.";
const UNAVAILABLE_MESSAGE: &str = "Cannot verify this message in the current channel. Check that it is still available and under six hours old.";
pub(super) const LOOKUP: &str = "Lookup failed";
const NETWORK: &str = "Result unknown. Verify before retrying";

pub(super) struct Raid {
    pub login: String,
    source: String,
    id: String,
    to: String,
    start: i64,
    nonce: String,
}

fn timestamp(value: &Value) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(value.as_str()?)
        .ok()
        .map(|date| date.timestamp_millis())
}

impl Raid {
    pub fn active(&self) -> bool {
        (-5000..90000).contains(&(chrono::Utc::now().timestamp_millis() - self.start))
    }
    pub fn tracking(&self) -> bool {
        (-5000..120000).contains(&(chrono::Utc::now().timestamp_millis() - self.start))
    }
    pub fn matches(&self, event: &Value) -> bool {
        event["from"] == self.login
            && event["sourceId"] == self.source
            && event["to"] == self.to
            && event["targetId"] == self.id
            && timestamp(&event["timestamp"])
                .is_some_and(|at| (0..=120000).contains(&(at - self.start)))
    }
    fn options(&self) -> Value {
        json!({"kind":"raid","to":self.to,"id":self.id,"start":self.start,"nonce":self.nonce})
    }
}

pub(crate) fn id(value: &str) -> bool {
    (1..=24).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn nonce(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub(crate) fn reserved(text: &str) -> bool {
    static PREFIX: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^[\s\p{Cf}\p{Default_Ignorable_Code_Point}]*/").expect("slash prefix")
    });
    PREFIX.is_match(text)
}

async fn response(request: RequestBuilder) -> Result<reqwest::Response> {
    let reply = request.send_helix().await.map_err(|_| NETWORK)?;
    checked(reply)
}

fn check_moderation_status(status: StatusCode, name: &str) -> Result<()> {
    let reason = match status {
        StatusCode::UNAUTHORIZED => {
            crate::locale::msg("Twitch authorization failed. Sign in again.")
        }
        StatusCode::FORBIDDEN => crate::locale::msg(
            "Twitch denied moderation in this channel. Check your role and the target.",
        ),
        StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND if name == "delete" => crate::locale::msg(
            "Twitch could not delete this message. Check its age, availability and author role.",
        ),
        StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND => crate::locale::msg(
            "Twitch rejected the change. Check the user's role and current ban or timeout.",
        ),
        StatusCode::CONFLICT => crate::locale::msg(
            "Another moderation action is in progress. Check Twitch before retrying.",
        ),
        _ => return Ok(()),
    };
    Err(reason)
}

fn checked(reply: reqwest::Response) -> Result<reqwest::Response> {
    match reply.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(DENIED),
        StatusCode::TOO_MANY_REQUESTS => {
            let seconds = reply
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok()?.parse::<i64>().ok())
                .or_else(|| {
                    Some(
                        reply
                            .headers()
                            .get("ratelimit-reset")?
                            .to_str()
                            .ok()?
                            .parse::<i64>()
                            .ok()?
                            .saturating_sub(chrono::Utc::now().timestamp()),
                    )
                });
            Err(match seconds {
                Some(0..=10) => {
                    crate::locale::tr("Twitch is rate limiting. Wait 10 seconds and try again.")
                }
                Some(11..=60) => {
                    crate::locale::tr("Twitch is rate limiting. Wait 1 minute and try again.")
                }
                Some(61..=120) => {
                    crate::locale::tr("Twitch is rate limiting. Wait 2 minutes and try again.")
                }
                _ => crate::locale::tr("Twitch requests are cooling down. Try again later."),
            })
        }
        status if status.is_success() => Ok(reply),
        status if status.is_server_error() => Err(NETWORK),
        _ => Err(crate::locale::tr("Twitch rejected this action")),
    }
}

async fn moderator(api: &Api, session: &Session, broadcaster: &str) -> Result<bool> {
    Ok(access::moderated(api, session, Some(broadcaster))
        .await?
        .contains(broadcaster))
}

fn settings(name: &str, args: &[&str]) -> Result<Value> {
    let number = |default: u32, min, max| {
        let n = match args {
            [] => default,
            [value] => value.parse::<u32>().map_err(|_| INVALID)?,
            _ => return Err(INVALID),
        };
        (min..=max).contains(&n).then_some(n).ok_or(INVALID)
    };
    match name {
        "/slow" => Ok(json!({"slow_mode":true,"slow_mode_wait_time":number(30,3,120)?})),
        "/followers" => Ok(json!({"follower_mode":true,"follower_mode_duration":followers(args)?})),
        _ if !args.is_empty() => Err(INVALID),
        "/slowoff" => Ok(json!({"slow_mode":false})),
        "/followersoff" => Ok(json!({"follower_mode":false})),
        "/subscribers" | "/subscribersoff" => Ok(json!({"subscriber_mode":name=="/subscribers"})),
        "/emoteonly" | "/emoteonlyoff" => Ok(json!({"emote_mode":name=="/emoteonly"})),
        "/uniquechat" | "/uniquechatoff" | "/r9kbeta" | "/r9kbetaoff" => {
            Ok(json!({"unique_chat_mode":!name.ends_with("off")}))
        }
        _ => Err(INVALID),
    }
}

fn duration(value: &str) -> Result<u32> {
    let (n, scale) = match value.as_bytes().last() {
        Some(b's') => (&value[..value.len() - 1], 1),
        Some(b'm') => (&value[..value.len() - 1], 60),
        Some(b'h') => (&value[..value.len() - 1], 3600),
        Some(b'd') => (&value[..value.len() - 1], 86400),
        Some(b'w') => (&value[..value.len() - 1], 604800),
        _ => (value, 1),
    };
    n.parse::<u32>()
        .ok()
        .and_then(|n| n.checked_mul(scale))
        .filter(|n| (1..=1209600).contains(n))
        .ok_or(INVALID)
}

fn target(
    room: &Room,
    user: &str,
    actor: &str,
    broadcaster: &str,
    message: Option<&str>,
    require_message: bool,
    community_login: Option<&str>,
) -> Result<()> {
    if !id(user) || user == actor || user == broadcaster {
        return Err(PROTECTED);
    }
    if community_login.is_some_and(|login| room.community_profiles.protects(user, login)) {
        return Err(PROTECTED);
    }
    let rows = room
        .lines
        .iter()
        .chain(room.history.get(user).into_iter().flatten())
        .filter(|line| !line.deleted && line.notice.is_none() && line.user == user);
    if rows.clone().any(|line| line.protected) {
        return Err(PROTECTED);
    }
    let known = rows.clone().next().is_some();
    let mut verified = rows.filter(|line| !line.unverified_source);
    let listed = community_login.is_some() && room.community_profiles.contains(user);
    if let Some(mid) = message {
        if !nonce(mid)
            || !verified.any(|line| {
                line.id == mid
                    && line
                        .timestamp
                        .as_deref()
                        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                        .is_some_and(|t| {
                            (chrono::Duration::seconds(-5)..chrono::Duration::hours(6))
                                .contains(&(chrono::Utc::now() - t.to_utc()))
                        })
            })
        {
            return Err(UNAVAILABLE_MESSAGE);
        }
    } else if (known || (require_message && !listed)) && verified.next().is_none() {
        return Err(PROTECTED);
    }
    Ok(())
}

pub(crate) fn controls(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

fn followers(args: &[&str]) -> Result<u32> {
    if args.is_empty() {
        return Ok(0);
    }
    if args.len() > 2
        || args.len() == 2
            && (!args[0].bytes().all(|b| b.is_ascii_digit())
                || !args[1].bytes().all(|b| b.is_ascii_alphabetic()))
    {
        return Err(INVALID);
    }
    let value = args.concat().to_ascii_lowercase();
    let (num, unit) = value.split_at(value.bytes().take_while(u8::is_ascii_digit).count());
    let scale = match unit {
        "" | "m" | "min" | "mins" | "minute" | "minutes" => 1,
        "h" | "hr" | "hrs" | "hour" | "hours" => 60,
        "d" | "day" | "days" => 1440,
        "w" | "week" | "weeks" => 10080,
        "mo" | "month" | "months" => 43200,
        _ => return Err(INVALID),
    };
    num.parse::<u32>()
        .ok()
        .and_then(|n| n.checked_mul(scale))
        .filter(|n| *n <= 129600)
        .ok_or(INVALID)
}

#[derive(Deserialize)]
struct Spec {
    names: Vec<String>,
    role: String,
    feature: String,
}
fn catalog() -> &'static [Spec] {
    static DATA: std::sync::OnceLock<Vec<Spec>> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../../../src/commands.json")).expect("command catalog")
    })
}

#[derive(Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Form {
    title: String,
    choices: Vec<String>,
    seconds: u32,
    status: String,
    id: String,
    winner: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grant {
    pub feature: Feature,
    pub login: String,
    pub broadcaster: String,
    #[serde(skip)]
    pub epoch: Arc<AtomicU64>,
    #[serde(skip)]
    pub generation: u64,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct Command {
    #[serde(skip)]
    pub detached: bool,
    #[serde(skip)]
    pub epoch: Arc<AtomicU64>,
    #[serde(skip)]
    pub generation: u64,
    #[serde(skip)]
    pub received: Option<Instant>,
    pub login: String,
    pub broadcaster: String,
    pub nonce: String,
    pub text: String,
    actor: Option<String>,
    reply_parent_message_id: Option<String>,
    user: Option<String>,
    pin_version: Option<String>,
    raid_nonce: Option<String>,
    #[serde(default)]
    editor: bool,
    form: Option<Form>,
}
impl Command {
    pub(crate) fn bind(&mut self, room: &Room) {
        self.epoch = if self.text == "/access" {
            room.access_epoch.clone()
        } else {
            room.epoch.clone()
        };
        self.generation = self.epoch.load(Ordering::Acquire);
        self.received = Some(Instant::now());
    }

    pub(super) fn valid_reply(&self) -> bool {
        crate::chat::valid_login(&self.login)
            && id(&self.broadcaster)
            && nonce(&self.nonce)
            && self.actor.as_deref().is_some_and(id)
            && self.user.as_deref().is_some_and(id)
            && self.reply_parent_message_id.as_deref().is_some_and(nonce)
            && self.pin_version.is_none()
            && self.raid_nonce.is_none()
            && !self.editor
            && self.form.is_none()
            && !self.text.trim().is_empty()
            && !reserved(&self.text)
            && !controls(&self.text)
            && self.text.chars().count() <= 500
    }

    pub(super) fn valid(&self) -> bool {
        let name = self
            .text
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        crate::chat::valid_login(&self.login)
            && id(&self.broadcaster)
            && nonce(&self.nonce)
            && self.reply_parent_message_id.is_none()
            && match name.as_str() {
                "/ban" | "/timeout" | "/unban" | "/untimeout" | "/delete"
                    if self.user.is_some() =>
                {
                    self.actor.as_deref().is_some_and(id)
                }
                "/pinmessage" => self.actor.as_deref().is_none_or(id),
                _ => self.actor.is_none(),
            }
            && (!self.editor || name == "/marker")
            && self
                .raid_nonce
                .as_deref()
                .is_none_or(|n| name == "/unraid" && nonce(n))
            && self.user.as_deref().is_none_or(id)
            && self.pin_version.as_deref().is_none_or(|version| {
                matches!(name.as_str(), "/editpin" | "/unpin")
                    && chrono::DateTime::parse_from_rfc3339(version).is_ok()
            })
            && self.text.starts_with('/')
            && !controls(&self.text)
            && self.text.chars().count() <= 1200
            && !matches!(name.as_str(), "/w" | "/whisper")
    }
    fn current(&self, logout: &AtomicBool) -> bool {
        !logout.load(Ordering::Acquire) && self.generation == self.epoch.load(Ordering::Acquire)
    }
}
#[derive(Clone, Default, Serialize)]
pub(crate) struct Access {
    role_pending: bool,
    role_error: Option<&'static str>,
    actor: String,
    manager: bool,
    owner: bool,
    features: Vec<Feature>,
    ban: bool,
    delete: bool,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
    options: Value,
}
#[derive(Default)]
pub(crate) struct SendWindow(Mutex<VecDeque<(Instant, String)>>);
impl SendWindow {
    pub(crate) fn reserve(
        &self,
        login: &str,
        privileged: bool,
    ) -> std::result::Result<(), Duration> {
        let mut sends = self.0.lock().unwrap();
        sends.retain(|(at, _)| at.elapsed() < Duration::from_secs(30));
        let limit = if privileged { 100 } else { 20 };
        if sends.len() >= limit {
            return Err(
                Duration::from_secs(30).saturating_sub(sends[sends.len() - limit].0.elapsed())
            );
        }
        if !privileged {
            if let Some((at, _)) = sends.iter().rev().find(|(_, room)| room == login) {
                let wait = Duration::from_secs(1).saturating_sub(at.elapsed());
                if !wait.is_zero() {
                    return Err(wait);
                }
            }
        }
        sends.push_back((Instant::now(), login.into()));
        Ok(())
    }

}
impl Chat {
    pub(crate) fn send_window(&self) -> Arc<SendWindow> {
        self.operations.sends.clone()
    }
}

#[derive(Default)]
pub(super) struct Operations {
    checks: access::Checks,
    blocks: tokio::task::JoinSet<Result<Vec<String>>>,
    requests: HashMap<String, Instant>,
    pub(super) blocked: Arc<HashSet<String>>,
    loaded: bool,
    block_attempt: Option<Instant>,
    pub(super) sends: Arc<SendWindow>,
    whispers: VecDeque<(Instant, String)>,
    shoutouts: HashMap<(String, String), Instant>,
}
impl Operations {
    pub(super) fn reserve_chat(&self, login: &str) -> bool {
        self.reserve_post(login, false).is_ok()
    }
    pub(super) fn reserve_post(
        &self,
        login: &str,
        privileged: bool,
    ) -> std::result::Result<(), Duration> {
        self.sends.reserve(login, privileged)
    }
    fn reserve_command(&mut self, nonce: &str) -> Result<()> {
        self.requests
            .retain(|_, at| at.elapsed() < Duration::from_secs(60));
        if self.requests.contains_key(nonce) {
            return Err(crate::locale::tr("Duplicate command"));
        }
        self.requests.insert(nonce.into(), Instant::now());
        Ok(())
    }
    fn reserve_whisper(&mut self, user: &str) -> Result<()> {
        self.whispers
            .retain(|(at, _)| at.elapsed() < Duration::from_secs(86400));
        let count = |secs| {
            self.whispers
                .iter()
                .rev()
                .take_while(|(at, _)| at.elapsed() < Duration::from_secs(secs))
                .count()
        };
        let recipients: HashSet<_> = self.whispers.iter().map(|(_, uid)| uid.as_str()).collect();
        if count(1) >= 3 || count(60) >= 100 || recipients.len() >= 40 && !recipients.contains(user)
        {
            return Err(crate::locale::tr(
                "The whisper rate or daily recipient limit was reached. Try again later.",
            ));
        }
        self.whispers.push_back((Instant::now(), user.into()));
        Ok(())
    }
}
fn split(text: &str) -> (&str, &str) {
    text.split_once(char::is_whitespace)
        .map(|(a, b)| (a, b.trim_start()))
        .unwrap_or((text, ""))
}
fn bounded(value: &str, max: usize) -> Result<&str> {
    if value.trim().is_empty() || value.chars().count() > max || controls(value) {
        Err(INVALID)
    } else {
        Ok(value)
    }
}
fn color(value: &str) -> Result<String> {
    let value = value.to_ascii_lowercase();
    if value.len() == 7
        && value.starts_with('#')
        && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Ok(value);
    }
    "blue blue_violet cadet_blue chocolate coral dodger_blue firebrick golden_rod green hot_pink orange_red red sea_green spring_green yellow_green"
        .split_whitespace()
        .find(|s| *s == value || s.replace('_', "") == value)
        .map(String::from)
        .ok_or(INVALID)
}
pub(super) async fn read(job: RequestBuilder) -> Result<Value> {
    response(job)
        .await
        .map_err(|error| if error == NETWORK { LOOKUP } else { error })?
        .json()
        .await
        .map_err(|_| LOOKUP)
}
async fn list(api: &Api, session: &Session, path: &str, key: &str) -> Result<Vec<String>> {
    let mut after = String::new();
    let mut values = vec![];
    loop {
        let mut job = api
            .chat_request(session, Method::GET, path)
            .query(&[("broadcaster_id", session.user_id()), ("first", "100")]);
        if !after.is_empty() {
            job = job.query(&[("after", &after)])
        }
        let page = read(job).await?;
        for row in page["data"].as_array().ok_or(LOOKUP)? {
            values.push(row[key].as_str().ok_or(LOOKUP)?.to_owned());
        }
        let next = page["pagination"]["cursor"].as_str().unwrap_or_default();
        if next.is_empty() {
            return Ok(values);
        }
        if next == after {
            return Err(LOOKUP);
        }
        after = next.to_owned();
    }
}
async fn resolve(api: &Api, session: &Session, name: &str) -> Result<String> {
    if !crate::chat::valid_login(name) {
        return Err(INVALID);
    }
    let page = read(
        api.chat_request(session, Method::GET, "users")
            .query(&[("login", name)]),
    )
    .await?;
    let row = &page["data"][0];
    if row["login"] != name {
        return Err(TARGET);
    }
    row["id"]
        .as_str()
        .filter(|uid| id(uid))
        .map(String::from)
        .ok_or(TARGET)
}
fn creation(form: &Form, poll: bool, actor: &str) -> Result<Value> {
    let title = bounded(form.title.trim(), if poll { 60 } else { 45 })?;
    if !(2..=if poll { 5 } else { 10 }).contains(&form.choices.len())
        || !(if poll { 15 } else { 1 }..=1800).contains(&form.seconds)
    {
        return Err(INVALID);
    }
    let choices = form
        .choices
        .iter()
        .map(|s| Ok(json!({"title":bounded(s.trim(),25)?})))
        .collect::<Result<Vec<_>>>()?;
    Ok(if poll {
        json!({"broadcaster_id":actor,"title":title,"choices":choices,"duration":form.seconds})
    } else {
        json!({"broadcaster_id":actor,"title":title,"outcomes":choices,"prediction_window":form.seconds})
    })
}

impl Chat {
    pub(crate) async fn verify_grant(
        &self,
        api: &Api,
        session: &Session,
        grant: &Grant,
    ) -> Result<()> {
        let (channel, snapshot, _) = self.rooms.get(&grant.login).ok_or(TARGET)?;
        let scopes = session.scopes.as_deref().unwrap_or_default();
        let owner = channel == session.user_id();
        if channel != &grant.broadcaster
            || grant.feature.available(scopes)
                && !(grant.feature == Feature::Action && !scopes.iter().any(|s| s == "chat:read"))
        {
            return Err(crate::locale::tr(
                "Check the channel and the authorized features again.",
            ));
        }
        if grant.feature == Feature::Check {
            if owner {
                return Err(DENIED);
            }
        } else {
            let feature = json!(grant.feature);
            let spec = catalog()
                .iter()
                .find(|spec| feature == spec.feature)
                .ok_or(INVALID)?;
            match spec.role.as_str() {
                "all" | "editor" => {}
                "owner" | "manager" if owner => {}
                "manager"
                    if Feature::Check.available(scopes)
                        && moderator(api, session, channel).await? => {}
                _ => return Err(DENIED),
            }
        }
        let room = snapshot.lock().unwrap();
        if room.phase != "ready"
            || !Arc::ptr_eq(&room.epoch, &grant.epoch)
            || grant.generation != grant.epoch.load(Ordering::Acquire)
        {
            return Err(TARGET);
        }
        Ok(())
    }
    pub(crate) fn retry_blocks(&mut self, api: &Api, session: &Session) {
        if !self.rooms.is_empty() {
            self.load_blocks(api, session);
        }
    }

    pub(crate) fn load_blocks(&mut self, api: &Api, session: &Session) {
        if self.operations.loaded
            || !self.operations.blocks.is_empty()
            || self
                .operations
                .block_attempt
                .is_some_and(|at| at.elapsed() < Duration::from_secs(60))
            || !access::can_read_blocks(session)
        {
            return;
        }
        self.operations.block_attempt = Some(Instant::now());
        let api = api.clone();
        let session = session.socket_session();
        self.operations.blocks.spawn(async move {
            tokio::time::timeout(
                Duration::from_secs(4),
                list(&api, &session, "users/blocks", "user_id"),
            )
            .await
            .unwrap_or(Err(LOOKUP))
        });
    }

    pub(super) async fn initial_blocks(&mut self, api: &Api, session: &Session) {
        if self.rooms.is_empty() {
            self.load_blocks(api, session);
            if !self.operations.blocks.is_empty() {
                self.finish_blocks().await;
            }
        }
    }

    pub(crate) async fn finish_blocks(&mut self) {
        let Some(result) = self.operations.blocks.join_next().await else {
            return std::future::pending().await;
        };
        if let Ok(Ok(ids)) = result {
            self.operations.blocked = Arc::new(ids.into_iter().collect());
            self.operations.loaded = true;
            self.sync_blocks();
        }
    }

    fn sync_blocks(&self) {
        let blocked = &self.operations.blocked;
        for (_, room, _) in self.rooms.values() {
            let mut state = room.lock().unwrap();
            state.blocked = blocked.clone();
            state.backfill.filter_blocked(blocked);
            state.viewer_pins.retain(|pin| !blocked.contains(&pin.user));
            state.redact_replies(|r| {
                blocked.contains(&r.parent_user_id) || blocked.contains(&r.thread_user_id)
            });
            if let Some(rows) = &mut state.official_pins {
                rows.retain(|pin| !blocked.contains(&pin.user));
            }
            state.lines.retain(|line| !blocked.contains(&line.user));
            state.history.retain(|uid, _| !blocked.contains(uid));
            state.dirty = true;
        }
    }
    pub(crate) fn reserve_whisper_command(&mut self, nonce: &str) -> Result<()> {
        self.operations.reserve_command(nonce)
    }

    pub(crate) async fn send_whisper(
        &mut self,
        api: &Api,
        session: &Session,
        recipient: &str,
        text: &str,
        nonce: &str,
        current: impl Fn() -> bool,
    ) -> Result<()> {
        let message = bounded(text.trim(), 500)?;
        if !session
            .scopes
            .as_deref()
            .unwrap_or_default()
            .iter()
            .any(|scope| scope == Feature::Whisper.scope())
        {
            return Err(DENIED);
        }
        let actor = session.user_id();
        let uid = resolve(api, session, recipient).await?;
        if uid == actor || !current() {
            return Err(TARGET);
        }
        self.operations.reserve_whisper(&uid)?;
        if !current() {
            return Err(TARGET);
        }
        let reply = api
            .chat_request(session, Method::POST, "whispers")
            .query(&[("from_user_id", actor), ("to_user_id", &uid)])
            .json(&json!({"message": message}))
            .send_helix()
            .await
            .map_err(|_| NETWORK)?;
        if checked(reply)?.status() != StatusCode::NO_CONTENT {
            return Err(NETWORK);
        }
        if let Some(inbox) = &self.inbox {
            crate::whispers::sent(inbox, &uid, recipient, message, nonce);
        }
        Ok(())
    }
    pub(crate) async fn slash(
        &mut self,
        api: &Api,
        session: &mut Session,
        cmd: &Command,
        logout: &AtomicBool,
    ) -> Result<Access> {
        let result = tokio::time::timeout(
            Duration::from_secs(15),
            self.perform(api, session, cmd, logout),
        )
        .await
        .unwrap_or(Err(NETWORK));
        if cmd.pin_version.is_some() && result.is_err() {
            if let Some((channel, room, _)) = self.rooms.get(&cmd.login) {
                let mut room = room.lock().unwrap();
                if channel == &cmd.broadcaster
                    && Arc::ptr_eq(&room.epoch, &cmd.epoch)
                    && cmd.current(logout)
                {
                    if let Some(target) = cmd.text.split_whitespace().nth(1) {
                        room.recheck_pins(target, false);
                    }
                }
            }
        }
        result
    }
    async fn perform(
        &mut self,
        api: &Api,
        session: &mut Session,
        cmd: &Command,
        logout: &AtomicBool,
    ) -> Result<Access> {
        let login = cmd.login.as_str();
        let broadcaster = cmd.broadcaster.as_str();
        let (channel, snapshot, _) = self.rooms.get(login).ok_or(TARGET)?;
        let current = || cmd.current(logout) && snapshot.lock().unwrap().phase == "ready";
        if channel != broadcaster
            || !current()
            || (cmd.received.is_some() && !Arc::ptr_eq(&cmd.epoch, &snapshot.lock().unwrap().epoch))
        {
            return Err(TARGET);
        }
        let (raw, body) = split(cmd.text.trim_end());
        let key = raw.to_ascii_lowercase();
        if cmd.reply_parent_message_id.is_some() {
            if !cmd.valid_reply() {
                return Err(INVALID);
            }
        } else if controls(&cmd.text)
            || !cmd.text.starts_with('/')
            || cmd.text.chars().count() > 1200
        {
            return Err(INVALID);
        }
        if cmd.received.is_some() {
            self.operations.reserve_command(&cmd.nonce)?;
        }
        if matches!(key.as_str(), "/w" | "/whisper") {
            return Err(INVALID);
        }
        if key == "/disconnect" && body.is_empty() {
            return Ok(Access::default());
        }
        api.check_user(session).await.map_err(|e| e.message())?;
        let scopes = session.scopes.as_deref().unwrap_or_default();
        let has = |scope: &str| scopes.iter().any(|s| s == scope);
        let actor = session.user_id();
        if cmd
            .actor
            .as_deref()
            .is_some_and(|expected| expected != actor)
        {
            return Err(TARGET);
        }
        if let Some(parent) = &cmd.reply_parent_message_id {
            if !has("user:write:chat") {
                return Err(DENIED);
            }
            if !current()
                || !snapshot.lock().unwrap().lines.iter().any(|line| {
                    !line.deleted
                        && line.notice.is_none()
                        && line.id == *parent
                        && Some(&line.user) == cmd.user.as_ref()
                })
            {
                return Err(TARGET);
            }
            if !self.operations.reserve_chat(login) {
                return Err(crate::locale::tr(
                    "You are sending messages too quickly. Try again later.",
                ));
            }
            let sent = api
                .chat_send(session, broadcaster, &cmd.text, Some(parent))
                .await
                .map_err(|_| NETWORK)?;
            if !sent.is_sent {
                return Err(crate::locale::tr("Twitch did not accept this reply."));
            }
            return Ok(Access {
                actor: actor.into(),
                ..Default::default()
            });
        }
        let owner = actor == broadcaster;
        let spec = catalog().iter().find(|s| {
            s.names
                .iter()
                .any(|n| Some(n.as_str()) == key.strip_prefix('/'))
        });
        let manager = owner
            || (spec.is_some_and(|s| matches!(s.role.as_str(), "manager" | "card"))
                && has(MODERATED)
                && moderator(api, session, broadcaster).await?);
        let mut access = Access::new(session, owner, manager);
        let spec = spec.ok_or(INVALID)?;
        let name = spec.names[0].as_str();
        let card = cmd.user.is_some();
        if (card
            && !matches!(
                name,
                "ban" | "unban" | "timeout" | "delete" | "pinmessage" | "editpin" | "unpin"
            ))
            || (!card && spec.role == "card")
        {
            return Err(INVALID);
        }
        let feature: Feature = serde_json::from_value(json!(spec.feature)).map_err(|_| INVALID)?;
        if card && !manager {
            return Err(crate::locale::tr("Could not verify moderator access in this channel. Check your role and authorization."));
        }
        if card && !access.features.contains(&feature) {
            return Err(if feature == Feature::Ban {
                crate::locale::tr("Authorize timeouts and bans in Twitch.")
            } else {
                crate::locale::tr("Authorize message deletion and pinning in Twitch.")
            });
        }
        if !access.features.contains(&feature)
            || !match spec.role.as_str() {
                "all" => true,
                "manager" => manager,
                "card" => manager && cmd.user.is_some(),
                "owner" => owner,
                "editor" => owner || cmd.editor,
                _ => false,
            }
        {
            return Err(DENIED);
        }
        if cmd.form.is_some() && !matches!(name, "poll" | "prediction") {
            return Err(INVALID);
        }
        let args: Vec<_> = body.split_whitespace().collect();
        let (first, tail) = split(body);
        let handle = first
            .strip_prefix('@')
            .unwrap_or(first)
            .to_ascii_lowercase();
        let mut uid = String::new();
        if matches!(
            feature,
            Feature::Ban
                | Feature::Block
                | Feature::Mod
                | Feature::Vip
                | Feature::Shoutout
                | Feature::Suspect
                | Feature::Warn
        ) || name == "raid"
        {
            if !matches!(name, "ban" | "timeout" | "warn") && !tail.is_empty() {
                return Err(INVALID);
            }
            uid = resolve(api, session, &handle).await?;
            if actor == uid || cmd.user.as_ref().is_some_and(|id| *id != uid) {
                return Err(TARGET);
            }
            if matches!(feature, Feature::Ban | Feature::Suspect | Feature::Warn) {
                let room = snapshot.lock().unwrap();
                target(
                    &room,
                    &uid,
                    actor,
                    broadcaster,
                    None,
                    cmd.user.is_some(),
                    (cmd.user.is_some() && matches!(feature, Feature::Ban))
                        .then_some(handle.as_str()),
                )?;
            }
            if matches!(feature, Feature::Shoutout | Feature::Raid) && uid == broadcaster {
                return Err(TARGET);
            }
        }
        let request = |method, path| api.chat_request(session, method, path);
        let managed = |method, path| {
            request(method, path).query(&[("broadcaster_id", broadcaster), ("moderator_id", actor)])
        };
        let owned = |method, path| request(method, path).query(&[("broadcaster_id", broadcaster)]);
        if matches!(name, "raid" | "marker" | "commercial") {
            let stream = if name == "raid" {
                uid.as_str()
            } else {
                broadcaster
            };
            let live = read(request(Method::GET, "streams").query(&[("user_id", stream)])).await?;
            if live["data"][0]["user_id"] != stream || live["data"][0]["type"] != "live" {
                return Err(crate::locale::tr("Could not confirm the channel is live"));
            }
        }
        if name == "me" {
            let text = bounded(body, 500)?;
            if !has("chat:read") || !current() {
                return Err(DENIED);
            }
            let pool = self.pool.as_ref().ok_or(NETWORK)?;
            pool.action(session, login, broadcaster, text, || {
                current() && self.operations.reserve_chat(login)
            })
            .await?;
            access.message = crate::locale::tr("Action submitted").into();
            return Ok(access);
        }
        let mut expected_record = None;
        let mut timeout_seconds = None;
        let job = match name {
            "mods" | "vips" if body.is_empty() => {
                let path = if name == "mods" {
                    "moderation/moderators"
                } else {
                    "channels/vips"
                };
                let names = list(api, session, path, "user_login").await?;
                let role = if name == "mods" {
                    crate::locale::tr("Moderator")
                } else {
                    "VIP"
                };
                access.message = crate::locale::fmt(
                    "{} ({}) {}",
                    &[&role, &names.len(), &names.join(crate::locale::tr(", "))],
                );
                return Ok(access);
            }
            "block" | "unblock" => request(
                if name == "block" {
                    Method::PUT
                } else {
                    Method::DELETE
                },
                "users/blocks",
            )
            .query(&[("target_user_id", &uid)]),
            "color" => request(Method::PUT, "chat/color")
                .query(&[("user_id", actor), ("color", &color(body)?)]),
            "clear" if body.is_empty() && cmd.user.is_none() => {
                managed(Method::DELETE, "moderation/chat")
            }
            "delete" if nonce(body) => {
                let room = snapshot.lock().unwrap();
                let author = &room
                    .lines
                    .iter()
                    .chain(room.history.values().flatten())
                    .find(|line| !line.deleted && line.notice.is_none() && line.id == body)
                    .ok_or(UNAVAILABLE_MESSAGE)?
                    .user;
                if cmd.user.as_ref().is_some_and(|u| u != author) {
                    return Err(TARGET);
                }
                target(&room, author, actor, broadcaster, Some(body), true, None)?;
                managed(Method::DELETE, "moderation/chat").query(&[("message_id", body)])
            }
            "ban" | "timeout" => {
                let mut data = json!({"user_id":uid});
                let mut reason = tail;
                if name == "timeout" {
                    let (time, rest) = split(tail);
                    let seconds =
                        if time.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+') {
                            reason = rest;
                            duration(time)?
                        } else {
                            600
                        };
                    data["duration"] = json!(seconds);
                    timeout_seconds = Some(seconds);
                }
                if !reason.is_empty() {
                    data["reason"] = json!(bounded(reason, 500)?)
                }
                managed(Method::POST, "moderation/bans").json(&json!({"data":data}))
            }
            "unban" => managed(Method::DELETE, "moderation/bans").query(&[("user_id", &uid)]),
            "warn" => managed(Method::POST, "moderation/warnings")
                .json(&json!({"data":{"user_id":uid,"reason":bounded(tail,500)?}})),
            "monitor" | "restrict" => {
                let status = if name == "monitor" {
                    "ACTIVE_MONITORING"
                } else {
                    "RESTRICTED"
                };
                managed(Method::POST, "moderation/suspicious_users")
                    .json(&json!({"user_id":uid,"status":status}))
            }
            "unmonitor" => {
                managed(Method::DELETE, "moderation/suspicious_users").query(&[("user_id", &uid)])
            }
            "shield" | "shieldoff" if body.is_empty() => {
                managed(Method::PUT, "moderation/shield_mode")
                    .json(&json!({"is_active":name=="shield"}))
            }
            "shoutout" => {
                if self.operations.shoutouts.iter().any(|((room, to), at)| {
                    room == broadcaster
                        && at.elapsed() < Duration::from_secs(if *to == uid { 3600 } else { 120 })
                }) {
                    return Err(crate::locale::tr("Shoutouts are cooling down. Wait 2 minutes between shoutouts and 60 minutes for the same target"));
                }
                request(Method::POST, "chat/shoutouts").query(&[
                    ("from_broadcaster_id", broadcaster),
                    ("to_broadcaster_id", &uid),
                    ("moderator_id", actor),
                ])
            }
            "pin" if has("user:write:chat") => {
                let message = bounded(body, 500)?;
                request(Method::POST, "chat/messages").json(&json!({
                    "broadcaster_id":broadcaster,"sender_id":actor,"message":message,"pin":true
                }))
            }
            "pinmessage" | "editpin" | "unpin" => {
                if (name != "pinmessage") != cmd.pin_version.is_some() {
                    return Err(TARGET);
                }
                let known = || {
                    let room = snapshot.lock().unwrap();
                    if let Some(version) = &cmd.pin_version {
                        return room.official_pins.iter().flatten().any(|pin| {
                            pin.id == first
                                && pin.updated == *version
                                && pin.editable
                                && !pin.expired()
                                && cmd.user.as_ref() == Some(&pin.user)
                        });
                    }
                    room.lines
                        .iter()
                        .chain(
                            room.history
                                .values()
                                .flatten()
                                .filter(|_| cmd.actor.is_none()),
                        )
                        .any(|line| {
                            !line.deleted
                                && line.notice.is_none()
                                && line.id == first
                                && cmd.user.as_ref().is_none_or(|u| *u == line.user)
                        })
                };
                if !nonce(first) || !known() {
                    return Err(TARGET);
                }
                let pins = read(managed(Method::GET, "chat/pins")).await?;
                let rows = pins["data"].as_array().ok_or(LOOKUP)?;
                if let Some(version) = &cmd.pin_version {
                    let current = super::pins::Pin::list(rows, broadcaster, true)
                        .into_iter()
                        .find(|pin| pin.id == first);
                    if current.as_ref().is_none_or(|pin| {
                        pin.updated != *version
                            || pin.expired()
                            || cmd.user.as_ref() != Some(&pin.user)
                    }) {
                        return Err(TARGET);
                    }
                } else if rows
                    .iter()
                    .any(|p| p["message_id"] == first && p["broadcaster_id"] == broadcaster)
                {
                    return Err(crate::locale::tr(
                        "Check the current pin status of this message.",
                    ));
                }
                if !known() {
                    return Err(TARGET);
                }
                let method = match name {
                    "pinmessage" => Method::PUT,
                    "editpin" => Method::PATCH,
                    _ => Method::DELETE,
                };
                let mut job = managed(method, "chat/pins").query(&[("message_id", first)]);
                if !tail.is_empty() {
                    if name == "unpin"
                        || !(30..=1800).contains(&tail.parse::<u32>().map_err(|_| INVALID)?)
                    {
                        return Err(INVALID);
                    }
                    job = job.query(&[("duration_seconds", tail)]);
                }
                job
            }
            _ if feature == Feature::Settings => {
                managed(Method::PATCH, "chat/settings").json(&settings(&format!("/{name}"), &args)?)
            }
            _ if feature == Feature::Announce => {
                let hue = match name.trim_start_matches("announce") {
                    "" => "primary",
                    c => c,
                };
                managed(Method::POST, "chat/announcements")
                    .json(&json!({"message":bounded(body,500)?,"color":hue}))
            }
            "mod" | "unmod" | "vip" | "unvip" => {
                let method = if name.starts_with("un") {
                    Method::DELETE
                } else {
                    Method::POST
                };
                let path = if feature == Feature::Mod {
                    "moderation/moderators"
                } else {
                    "channels/vips"
                };
                owned(method, path).query(&[("user_id", &uid)])
            }
            "commercial" => {
                let length = if body.is_empty() {
                    30
                } else {
                    body.parse::<u32>().map_err(|_| INVALID)?
                };
                if !matches!(length, 30 | 60 | 90 | 120 | 150 | 180) {
                    return Err(INVALID);
                }
                request(Method::POST, "channels/commercial")
                    .json(&json!({"broadcaster_id":actor,"length":length}))
            }
            "marker" if body.chars().count() <= 140 => {
                let mut data = json!({"user_id":broadcaster});
                if !body.is_empty() {
                    data["description"] = json!(body)
                }
                request(Method::POST, "streams/markers").json(&data)
            }
            "raid" => request(Method::POST, "raids")
                .query(&[("from_broadcaster_id", actor), ("to_broadcaster_id", &uid)]),
            "unraid" if body.is_empty() => owned(Method::DELETE, "raids"),

            "poll" | "endpoll" | "deletepoll" | "prediction" if body.is_empty() => {
                let poll = name != "prediction";
                let path = if poll { "polls" } else { "predictions" };
                let page = read(owned(Method::GET, path).query(&[("first", "1")])).await?;
                let row = page["data"]
                    .as_array()
                    .ok_or(LOOKUP)?
                    .first()
                    .unwrap_or(&Value::Null);
                if !row.is_null() && row["broadcaster_id"] != actor {
                    return Err(TARGET);
                }
                let state = row["status"].as_str().unwrap_or_default();
                let active = matches!(state, "ACTIVE" | "LOCKED");
                if matches!(name, "poll" | "prediction") && !active {
                    let Some(form) = &cmd.form else {
                        access.options = json!({"kind":name});
                        return Ok(access);
                    };
                    if !form.id.is_empty() || !form.status.is_empty() {
                        return Err(TARGET);
                    }
                    let data = creation(form, poll, actor)?;
                    request(Method::POST, path).json(&data)
                } else {
                    let record = row["id"]
                        .as_str()
                        .filter(|s| nonce(s))
                        .ok_or(crate::locale::tr("No poll or prediction to act on."))?;
                    expected_record = Some(record.to_owned());
                    let title = row["title"].as_str().ok_or(LOOKUP)?;
                    let mut data = json!({"id":record,"broadcaster_id":actor});
                    if poll {
                        data["status"] = json!(match name {
                            "endpoll" if state == "ACTIVE" => "TERMINATED",
                            "deletepoll"
                                if matches!(state, "ACTIVE" | "COMPLETED" | "TERMINATED") =>
                                "ARCHIVED",
                            _ =>
                                return Err(crate::locale::tr(
                                    "Check the current poll status first."
                                )),
                        });
                    } else {
                        let outcomes = row["outcomes"].as_array().ok_or(LOOKUP)?;
                        let Some(form) = &cmd.form else {
                            let choices: Vec<_> = outcomes
                                .iter()
                                .map(|o| json!({"id":o["id"],"title":o["title"]}))
                                .collect();
                            access.options = json!({"kind":"manage","id":record,"title":title,"status":state,"choices":choices});
                            return Ok(access);
                        };
                        if form.id != record {
                            return Err(TARGET);
                        }
                        match form.status.as_str() {
                            "CANCELED" => {}
                            "LOCKED" if state == "ACTIVE" => {}
                            "RESOLVED" if state == "LOCKED" => {
                                let winner = outcomes
                                    .iter()
                                    .find(|o| o["id"] == form.winner && nonce(&form.winner))
                                    .ok_or(TARGET)?;
                                winner["title"].as_str().ok_or(TARGET)?;
                                data["winning_outcome_id"] = json!(form.winner);
                            }
                            _ => return Err(TARGET),
                        }
                        data["status"] = json!(form.status);
                    }
                    request(Method::PATCH, path).json(&data)
                }
            }
            _ => return Err(INVALID),
        };
        if !current() {
            return Err(TARGET);
        }
        if name == "pin" && !self.operations.reserve_chat(login) {
            return Err(crate::locale::tr(
                "You are sending messages too quickly. Try again later.",
            ));
        }
        if !current() {
            return Err(TARGET);
        }
        if let Some(expected) = &cmd.raid_nonce {
            let watched = snapshot
                .lock()
                .unwrap()
                .watched_raid
                .as_ref()
                .is_some_and(|raid| {
                    raid.matches_cancel(
                        expected,
                        broadcaster,
                        chrono::Utc::now().timestamp_millis(),
                    )
                });
            if name != "unraid"
                || !(watched
                    || self
                        .raid
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|r| r.active() && r.login == login && r.nonce == *expected))
            {
                return Err(crate::locale::tr(
                    "The raid status changed. Check on Twitch",
                ));
            }
        }
        let reply = job.send_helix().await.map_err(|_| NETWORK)?;
        if name == "unraid" && reply.status() == StatusCode::NOT_FOUND {
            *self.raid.lock().unwrap() = None;
            access.message =
                crate::locale::tr("There is no pending raid to cancel. Check the result on Twitch")
                    .into();
            return Ok(access);
        }
        if matches!(name, "delete" | "ban" | "timeout" | "unban") {
            check_moderation_status(reply.status(), name)?;
        }
        let reply = checked(reply)?;
        if matches!(name, "pin" | "pinmessage" | "editpin" | "unpin") {
            snapshot
                .lock()
                .unwrap()
                .recheck_pins(if name == "pin" { "" } else { first }, name == "unpin");
        }
        match name {
            "delete" if reply.status() == StatusCode::NO_CONTENT => {
                let mut room = snapshot.lock().unwrap();
                let change = RoomEvent::Delete(body.into());
                if room.receive_change(broadcaster, Some(change), None) {
                    room.dirty = true;
                }
            }
            "delete" => return Err(NETWORK),
            "block" | "unblock" => {
                if !self.operations.blocks.is_empty() {
                    self.operations.blocks = Default::default();
                    self.operations.block_attempt = None;
                }
                let ids = Arc::make_mut(&mut self.operations.blocked);
                if name == "block" {
                    ids.insert(uid);
                } else {
                    ids.remove(&uid);
                }
                self.sync_blocks();
            }
            "shoutout" => {
                self.operations
                    .shoutouts
                    .retain(|_, at| at.elapsed() < Duration::from_secs(3600));
                self.operations
                    .shoutouts
                    .insert((broadcaster.into(), uid), Instant::now());
            }
            "pin" => {
                let data: Value = reply.json().await.map_err(|_| NETWORK)?;
                if data["data"][0]["is_sent"] != true || !data["data"][0]["drop_reason"].is_null() {
                    return Err(crate::locale::tr(
                        "Twitch did not accept the pin. No extra message was sent.",
                    ));
                }
            }
            "commercial" => {
                let data: Value = reply.json().await.map_err(|_| NETWORK)?;
                access.message = crate::locale::fmt(
                    "Ad for {} seconds. You can run another in {} seconds.",
                    &[
                        &data["data"][0]["length"].as_u64().ok_or(NETWORK)?,
                        &data["data"][0]["retry_after"].as_u64().ok_or(NETWORK)?,
                    ],
                );
            }
            "unraid" => {
                if reply.status() != StatusCode::NO_CONTENT {
                    return Err(NETWORK);
                }
                *self.raid.lock().unwrap() = None;
                access.code = Some("raid_canceled");
                access.message = crate::locale::tr("Raid canceled").into();
            }
            "raid" => {
                if reply.status() != StatusCode::OK {
                    return Err(NETWORK);
                }
                let data: Value = reply.json().await.map_err(|_| NETWORK)?;
                let start = timestamp(&data["data"][0]["created_at"]).ok_or(NETWORK)?;
                let raid = Raid {
                    login: login.into(),
                    source: broadcaster.into(),
                    id: uid.clone(),
                    to: handle.to_owned(),
                    start,
                    nonce: cmd.nonce.clone(),
                };
                if !raid.active() {
                    return Err(NETWORK);
                }
                access.options = raid.options();
                *self.raid.lock().unwrap() = Some(raid);
            }
            "poll" | "prediction" | "endpoll" | "deletepoll" => {
                let data: Value = reply.json().await.map_err(|_| NETWORK)?;
                let row = &data["data"][0];
                if row["broadcaster_id"] != actor
                    || !row["id"].as_str().is_some_and(nonce)
                    || expected_record.is_some_and(|id| row["id"] != id)
                {
                    return Err(NETWORK);
                }
                let status = match row["status"].as_str().ok_or(NETWORK)? {
                    "ACTIVE" => crate::locale::tr("Active"),
                    "LOCKED" => crate::locale::tr("Locked"),
                    "RESOLVED" => crate::locale::tr("Resolved"),
                    "CANCELED" => crate::locale::tr("Canceled"),
                    "ARCHIVED" => crate::locale::tr("Archived"),
                    "TERMINATED" | "COMPLETED" => crate::locale::tr("Ended"),
                    other => other,
                };
                access.message = format!("{} · {status}", row["title"].as_str().ok_or(NETWORK)?);
            }
            _ => {}
        }
        if let Some(seconds) = timeout_seconds {
            access.message =
                crate::locale::fmt("Timed out {} for {} seconds", &[&handle, &seconds]);
        } else if access.message.is_empty() && !matches!(name, "delete" | "raid") {
            access.message = crate::locale::tr("Done").into();
        }
        Ok(access)
    }
}



