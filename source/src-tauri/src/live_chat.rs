use crate::eventsub::{Pool, ROOMS};
use crate::{
    account::Bridge,
    twitch::{Api, Error, Session},
};
use futures_util::{
    future::{BoxFuture, Shared},
    FutureExt,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::task::AbortHandle;

pub(crate) mod backfill;
pub(crate) mod commands;
pub(crate) mod delivery;
pub(crate) mod notices;
mod pins;
mod shared;
pub(crate) mod viewer_pins;

const COMMUNITY_PROFILE_LIMIT: usize = 4096;
const COMMUNITY_PROFILE_TTL: Duration = Duration::from_secs(600);
const ROOM_LINE_LIMIT: usize = 600;
const DEDUP_LIMIT: usize = 4096;
const PROFILE_LINE_LIMIT: usize = 100;
const EMOTE_REFRESH_INTERVAL: Duration = Duration::from_secs(5);
const LINE_RETENTION: Duration = Duration::from_secs(3600);

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    About {},
    OpenWhisper {
        actor: String,
        recipient: String,
        text: String,
    },
    SendWhisper {
        #[serde(skip)]
        received: Option<Instant>,
        actor: String,
        recipient: String,
        text: String,
        nonce: String,
    },
    Inbox {
        actor: String,
        #[serde(skip)]
        target: Option<crate::whispers::SnapshotTarget>,
        read: Option<String>,
        delete: Option<String>,
        #[serde(default)]
        retry: bool,
        #[serde(default)]
        reset: bool,
    },
    Chatters {
        login: String,
        nonce: String,
    },
    WhisperAvatars {
        actor: String,
        ids: Vec<String>,
    },
    Conversation {
        login: String,
        user: String,
        nonce: String,
        before: Option<(i64, i64)>,
    },
    Open {
        login: String,
    },
    RefreshEmotes {
        login: String,
    },
    RetryHandshake {
        login: String,
    },
    Clips {
        login: String,
        ids: Vec<String>,
    },
    Link {
        login: String,
        url: String,
        #[serde(default)]
        play_clip: bool,
        #[serde(default)]
        play_frame: bool,
        preview: Option<ClipPreview>,
    },
    Twitch {
        login: String,
        page: TwitchPage,
    },
    Return {
        login: String,
    },
    Close {
        login: String,
    },
    StreamRemoved {
        login: String,
        owner: String,
        id: u32,
    },
    WallChannel {
        login: String,
        add: bool,
    },
    Mounted {
        login: String,
    },
    Draft {
        actor: Option<String>,
        parent: Option<String>,
        login: String,
        value: String,
    },
    Anchor {
        login: String,
        value: Option<ScrollAnchor>,
    },
    Profile {
        nonce: String,
        login: String,
        user: String,
    },
    Send(delivery::Post),
    Reply(commands::Command),
    Slash(commands::Command),
    Discard {
        login: String,
    },
    Grant(commands::Grant),
    Upgrade {},
    Cancel,
}

#[derive(Deserialize, serde::Serialize)]
pub struct ClipPreview {
    title: String,
    channel: String,
    duration: Option<f64>,
    #[serde(rename = "channelId", skip_serializing_if = "Option::is_none")]
    pub(crate) broadcaster_id: Option<String>,
}

impl ClipPreview {
    fn valid(&self) -> bool {
        self.title.len() <= 1024
            && self.channel.len() <= 128
            && self.broadcaster_id.as_deref().is_none_or(commands::id)
            && self
                .duration
                .is_none_or(|seconds| seconds > 0.0 && seconds.is_finite())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TwitchPage {
    Channel,
    Drops,
    Chat,
    Browser,
}

impl TwitchPage {
    pub fn url(&self, login: &str) -> String {
        match self {
            Self::Chat | Self::Browser => format!("https://www.twitch.tv/popout/{login}/chat"),
            Self::Channel => format!("https://www.twitch.tv/{login}"),
            Self::Drops => "https://www.twitch.tv/drops/inventory".into(),
        }
    }
}

fn valid_web_link(value: &str) -> bool {
    value.len() <= 3072
        && url::Url::parse(value).is_ok_and(|url| {
            matches!(url.scheme(), "https" | "http")
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
                && url.as_str() == value
        })
}



impl Request {
    pub fn valid(&self) -> bool {
        match self {
            Self::Open { login }
            | Self::RefreshEmotes { login }
            | Self::RetryHandshake { login }
            | Self::Twitch { login, .. }
            | Self::Return { login }
            | Self::Close { login }
            | Self::WallChannel { login, .. }
            | Self::Mounted { login } => crate::chat::valid_login(login),
            Self::StreamRemoved { login, owner, .. } => {
                crate::chat::valid_login(login) && commands::id(owner)
            }
            Self::Clips { login, ids } => {
                crate::chat::valid_login(login)
                    && (1..=100).contains(&ids.len())
                    && ids.iter().all(|id| crate::twitch::clips::valid_slug(id))
            }
            Self::Link {
                login,
                url,
                play_clip,
                preview,
                ..
            } => {
                crate::chat::valid_login(login)
                    && valid_web_link(url)
                    && (!play_clip || crate::twitch::clips::clip_link(url))
                    && preview.as_ref().is_none_or(ClipPreview::valid)
            }
            Self::Draft {
                actor,
                login,
                value,
                parent,
            } => {
                crate::chat::valid_login(login)
                    && actor.as_deref().is_none_or(commands::id)
                    && parent.as_deref().is_none_or(commands::nonce)
                    && value.chars().count() <= 500
                    && !commands::reserved(value)
                    && !commands::controls(value)
            }
            Self::Anchor { login, value } => {
                crate::chat::valid_login(login)
                    && value.as_ref().is_none_or(|anchor| {
                        !anchor.id.is_empty()
                            && anchor.id.len() <= 128
                            && anchor.offset.abs() <= 4096.0
                    })
            }
            Self::Reply(cmd) => cmd.valid_reply(),
            Self::Slash(cmd) => cmd.valid(),
            Self::Discard { login } => crate::chat::valid_login(login),
            Self::About {} => true,
            Self::OpenWhisper {
                actor,
                recipient,
                text,
            } => {
                commands::id(actor)
                    && (recipient.is_empty()
                        || crate::chat::valid_login(
                            &recipient.trim_start_matches('@').to_ascii_lowercase(),
                        ))
                    && text.chars().count() <= 1200
                    && !commands::controls(text)
            }
            Self::SendWhisper {
                actor,
                recipient,
                text,
                nonce,
                ..
            } => {
                commands::id(actor)
                    && crate::chat::valid_login(recipient)
                    && !text.trim().is_empty()
                    && text.chars().count() <= 500
                    && !commands::controls(text)
                    && commands::nonce(nonce)
            }
            Self::Inbox {
                actor,
                read,
                delete,
                ..
            } => {
                commands::id(actor)
                    && read.as_deref().is_none_or(commands::id)
                    && delete.as_deref().is_none_or(commands::id)
            }
            Self::Chatters { login, nonce } => {
                crate::chat::valid_login(login) && commands::nonce(nonce)
            }
            Self::WhisperAvatars { actor, ids } => {
                commands::id(actor)
                    && (1..=100).contains(&ids.len())
                    && ids.iter().all(|id| commands::id(id))
            }
            Self::Conversation {
                login, user, nonce, ..
            }
            | Self::Profile { login, user, nonce } => {
                commands::nonce(nonce)
                    && crate::chat::valid_login(login)
                    && (1..=24).contains(&user.len())
                    && user.bytes().all(|byte| byte.is_ascii_digit())
            }
            Self::Send(post) => post.valid(),
            Self::Grant(grant) => {
                crate::chat::valid_login(&grant.login) && commands::id(&grant.broadcaster)
            }
            Self::Upgrade {} | Self::Cancel => true,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct Reply {
    parent_message_id: String,
    parent_user_id: String,
    parent_user_name: String,
    parent_user_login: String,
    parent_message_body: String,
    thread_message_id: String,
    thread_user_id: String,
    thread_user_name: String,
    thread_user_login: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Subscription {
    badge: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tier: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    months: Option<u32>,
}

impl Subscription {
    pub(crate) fn irc(badges: &[String], info: &str) -> Option<Self> {
        badges.iter().find_map(|badge| {
            let (set, id) = badge.split_once('/')?;
            let months = info
                .split(',')
                .filter_map(|v| v.split_once('/'))
                .find(|(name, _)| *name == set)?
                .1;
            Self::from_badge(&serde_json::json!({"set_id":set,"id":id,"info":months}))
        })
    }

    fn from_badge(badge: &Value) -> Option<Self> {
        let set = badge["set_id"].as_str()?;
        let id = badge["id"].as_str()?;
        if !matches!(set, "subscriber" | "founder") || id.trim().is_empty() {
            return None;
        }
        let tier = if set == "subscriber" && id.bytes().all(|b| b.is_ascii_digit()) {
            match id.as_bytes() {
                [_] | [b'1'..=b'9', _] | [b'1'..=b'9', _, _] => Some(1),
                [b'2', _, _, _] => Some(2),
                [b'3', _, _, _] => Some(3),
                _ => None,
            }
        } else {
            None
        };
        let months = badge["info"]
            .as_str()
            .filter(|info| info.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|info| info.parse().ok())
            .filter(|months| *months > 0);
        (tier.is_some() || months.is_some()).then(|| Self {
            badge: format!("{set}/{id}"),
            tier,
            months,
        })
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Source {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

impl Source {
    pub(crate) fn new(id: Option<&str>, name: Option<&str>) -> Option<Self> {
        let id = id.filter(|id| commands::id(id))?;
        let name = name.map(str::trim).filter(|name| {
            !name.is_empty() && name.len() <= 256 && !name.chars().any(char::is_control)
        });
        Some(Self {
            id: id.into(),
            name: name.map(String::from),
        })
    }

    fn from_event(event: &Value) -> Option<Self> {
        let (id, name, login) = match event.get("source_broadcaster_user_id")? {
            Value::String(id) => (
                Some(id.as_str()),
                &event["source_broadcaster_user_name"],
                &event["source_broadcaster_user_login"],
            ),
            Value::Null
                if event["is_source_only"].is_boolean()
                    && event["source_message_id"].is_null()
                    && event["source_broadcaster_user_name"].is_null()
                    && event["source_broadcaster_user_login"].is_null() =>
            {
                (
                    event["broadcaster_user_id"].as_str(),
                    &event["broadcaster_user_name"],
                    &event["broadcaster_user_login"],
                )
            }
            _ => return None,
        };
        Self::new(
            id,
            name.as_str()
                .filter(|name| !name.trim().is_empty())
                .or_else(|| login.as_str()),
        )
    }

    pub(crate) fn decode(raw: &str) -> Option<Self> {
        let source: Self = serde_json::from_str(raw).ok()?;
        Self::new(Some(&source.id), source.name.as_deref())
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Line {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) automatic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) reward_id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) notice: Option<notices::Notice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reply: Option<Reply>,
    pub(crate) id: String,
    #[serde(skip, default = "Instant::now")]
    received: Instant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timestamp: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    received_only: bool,
    pub(crate) author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) author_login: String,
    pub(crate) user: String,
    pub(crate) text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) bits: Option<u32>,
    #[serde(default)]
    pub(crate) fragments: Vec<crate::chat_media::Part>,
    #[serde(default)]
    highlighted: bool,
    #[serde(default)]
    action: bool,
    pub(crate) color: String,
    #[serde(default)]
    protected: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unverified_source: bool,
    pub(crate) badges: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) subscription: Option<Subscription>,
}

#[derive(Deserialize, Serialize)]
pub struct ScrollAnchor {
    id: String,
    offset: f64,
}

#[derive(Serialize)]
pub(crate) struct CommunityMembers {
    ids: HashMap<String, bool>,
    protected_logins: HashSet<String>,
    expires_at: i64,
    #[serde(skip)]
    expires: Instant,
}

#[derive(Default)]
pub(crate) struct CommunityProfiles {
    requested: u64,
    applied: u64,
    closed: bool,
    members: Option<CommunityMembers>,
}

impl CommunityProfiles {
    pub(crate) fn request(&mut self) -> u64 {
        self.requested += 1;
        self.requested
    }

    pub(crate) fn replace(
        &mut self,
        request: u64,
        ids: impl Iterator<Item = (String, bool)>,
        protected_logins: HashSet<String>,
    ) -> bool {
        if self.closed || request <= self.applied {
            return false;
        }
        self.applied = request;
        let mut members = HashMap::new();
        for (id, protected) in ids.filter(|(id, _)| commands::id(id)) {
            if let Some(existing) = members.get_mut(&id) {
                *existing |= protected;
            } else if members.len() < COMMUNITY_PROFILE_LIMIT {
                members.insert(id, protected);
            }
        }
        self.members = Some(CommunityMembers {
            ids: members,
            protected_logins,
            expires_at: (chrono::Utc::now() + COMMUNITY_PROFILE_TTL).timestamp_millis(),
            expires: Instant::now() + COMMUNITY_PROFILE_TTL,
        });
        true
    }

    pub(crate) fn active(&self) -> Option<&CommunityMembers> {
        self.members
            .as_ref()
            .filter(|members| Instant::now() < members.expires)
    }

    fn contains(&self, user: &str) -> bool {
        self.active()
            .is_some_and(|members| members.ids.contains_key(user))
    }

    fn protects(&self, user: &str, login: &str) -> bool {
        self.active().is_some_and(|members| {
            members.ids.get(user) == Some(&true) || members.protected_logins.contains(login)
        })
    }

    fn close(&mut self) {
        self.closed = true;
        self.members = None;
    }
}

#[derive(Default, Serialize)]
pub struct Room {
    #[serde(skip)]
    pub(crate) shared_state: shared::State,
    pub(crate) shared_chat: Option<shared::Roster>,
    #[serde(skip)]
    pub(crate) community_profiles: CommunityProfiles,
    #[serde(skip)]
    pub(crate) archive: Option<(crate::archive::Archive, u64, String)>,
    pub own_badges: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) own_subscription: Option<Subscription>,
    #[serde(skip)]
    pub(crate) user_clears: HashMap<String, i64>,
    #[serde(skip)]
    pub(crate) badge_requested: bool,
    #[serde(skip)]
    pub(crate) badge_confirmed: bool,
    #[serde(skip)]
    pub(crate) badge_attempts: u8,
    #[serde(skip)]
    pub(crate) badge_epoch: u64,
    #[serde(skip)]
    pub(crate) blocked: Arc<HashSet<String>>,
    #[serde(skip)]
    pub(crate) epoch: Arc<std::sync::atomic::AtomicU64>,
    #[serde(skip)]
    pub(crate) access_epoch: Arc<std::sync::atomic::AtomicU64>,
    pub actor: String,
    pub actor_name: String,
    pub draft_parent: Option<String>,
    pub draft: String,
    pub anchor: Option<ScrollAnchor>,
    pub phase: &'static str,
    pub emotes: Vec<crate::twitch::ChatEmote>,
    #[serde(skip)]
    pub(crate) emote_refresh: Option<EmoteRefresh>,
    pub error: &'static str,
    pub delivery: delivery::Delivery,
    #[serde(skip)]
    pub(crate) pins: pins::SyncState,
    pub(crate) official_pins: Option<Vec<pins::Pin>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) viewer_pins: Vec<viewer_pins::ViewerPin>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub(crate) rewards: HashMap<String, crate::raid_watch::Reward>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) points_icon: Option<String>,
    pub(crate) watched_raid: Option<crate::raid_watch::Raid>,
    pub(crate) backfill: backfill::Backfill,
    pub lines: VecDeque<Line>,
    pub badges: HashMap<String, String>,
    pub history: HashMap<String, VecDeque<Line>>,
    #[serde(skip)]
    pub(crate) dirty: bool,
    #[serde(skip)]
    pub(crate) recent_ids: HashSet<String>,
    #[serde(skip)]
    pub(crate) cleared_through: Option<i64>,
    #[serde(skip)]
    pub(crate) recent_order: VecDeque<String>,
    pub broadcaster: String,
    #[serde(skip)]
    pub(crate) cheermotes: Vec<crate::twitch::Cheermote>,
    pub catalog: HashMap<String, String>,
    pub providers: [HashMap<String, String>; 3],
}

#[derive(Default)]
pub(crate) struct EmoteRefresh {
    requested: Arc<tokio::sync::Notify>,
    ready_at: Option<Instant>,
    has_list: bool,
}

impl EmoteRefresh {
    fn request(&mut self, now: Instant) {
        if self.ready_at.is_some_and(|ready_at| now >= ready_at) {
            self.ready_at = None;
            self.requested.notify_one();
        }
    }
}

async fn update_emotes(api: &Api, channel: &str, room: &Mutex<Room>, publish: impl FnOnce(&Room)) {
    let (session, has_emotes) = {
        let state = room.lock().unwrap();
        let Some(refresh) = &state.emote_refresh else {
            return;
        };
        (state.delivery.settings_session.clone(), refresh.has_list)
    };
    let Some(session) = session else { return };
    let result = api.chat_emotes(&session, channel, has_emotes).await;
    let mut state = room.lock().unwrap();
    if state.actor != session.user_id() {
        return;
    }
    let Some(refresh) = state.emote_refresh.as_mut() else {
        return;
    };
    refresh.ready_at = Some(Instant::now() + EMOTE_REFRESH_INTERVAL);
    if let Ok(emotes) = result {
        refresh.has_list = true;
        state.emotes = emotes;
        publish(&state);
    }
}

type BadgeCache =
    Arc<tokio::sync::Mutex<HashMap<Option<String>, (std::time::Instant, HashMap<String, String>)>>>;

type ActorName = Shared<BoxFuture<'static, Option<String>>>;
type ActorNameCache = Arc<Mutex<Option<ActorName>>>;

#[derive(Default)]
pub struct Chat {
    actor_name: Option<(String, ActorNameCache)>,
    operations: commands::Operations,
    posting: tokio::task::JoinSet<()>,
    inputs: HashMap<String, VecDeque<String>>,
    paused: HashSet<String>,
    raid: Arc<Mutex<Option<commands::Raid>>>,
    badges: BadgeCache,
    shared_limit: Arc<shared::RateLimit>,
    cheermotes: crate::twitch::CheermoteCache,
    catalogs: Arc<crate::chat_media::Catalogs>,
    rooms: HashMap<String, (String, Arc<Mutex<Room>>, AbortHandle)>,
    pool: Option<Pool>,
    pub(crate) inbox: Option<crate::whispers::Inbox>,
    whisper_receiving: bool,
    chat_authorized: bool,
    denied: HashSet<String>,
}

impl Drop for Chat {
    fn drop(&mut self) {
        for (_, room, task) in self.rooms.values() {
            room.lock().unwrap().emote_refresh = None;
            task.abort();
        }
    }
}

async fn prepare_join<T>(
    log: &crate::app_log::AppLog,
    stage: &'static str,
    request: impl std::future::Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    use crate::app_log::Level;
    let started = Instant::now();
    log.event(Level::Info, "chat", stage, None);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(65);
    tokio::pin!(request);
    let result = tokio::select! {
        result = &mut request => result,
        _ = tokio::time::sleep(Duration::from_secs(12)) => {
            log.fields(Level::Warn, "chat", "join_still_waiting",
                serde_json::json!({"stage":stage,"elapsed_ms":started.elapsed().as_millis() as u64}));
            match tokio::time::timeout_at(deadline, request).await {
                Ok(result) => result,
                Err(_) => {
                    log.fields(Level::Warn, "chat", "join_timed_out",
                        serde_json::json!({"stage":stage,"elapsed_ms":started.elapsed().as_millis() as u64}));
                    Err(Error::Network)
                }
            }
        }
    };
    log.fields(
        Level::Info,
        "chat",
        "join_stage_finished",
        serde_json::json!({"stage":stage,"elapsed_ms":started.elapsed().as_millis() as u64}),
    );
    result
}

impl Chat {
    pub(crate) async fn shutdown_eventsub(&mut self) {
        if let Some(pool) = self.pool.take() {
            pool.shutdown().await;
        }
    }

    pub fn pause(&mut self, login: String, ui: &Bridge) {
        self.close(&login);
        self.paused.insert(login.clone());
        ui.chat_state(
            &login,
            &Room {
                phase: "paused",
                ..Room::default()
            },
        );
    }
    pub fn sync_permissions(&mut self, scopes: &[String], ui: &Bridge) {
        if !crate::oauth::chat_complete(scopes) && self.chat_authorized {
            ui.archive.revoke();
            self.chat_authorized = false;
            for login in self.rooms.keys().cloned().collect::<Vec<_>>() {
                self.close(&login);
                ui.chat_state(
                    &login,
                    &Room {
                        phase: "permission",
                        ..Room::default()
                    },
                );
                self.denied.insert(login);
            }
        }
    }

    pub fn retry_permissions(&mut self) -> Vec<String> {
        self.denied.drain().collect()
    }

    pub fn close(&mut self, login: &str) {
        self.denied.remove(login);
        self.paused.remove(login);
        if let Some((id, room, task)) = self.rooms.remove(login) {
            let archive = {
                let mut state = room.lock().unwrap();
                state.emote_refresh = None;
                task.abort();
                self.inputs
                    .insert(id.clone(), std::mem::take(&mut state.delivery.inputs));
                state.community_profiles.close();
                state.invalidate_connection();
                state.backfill = backfill::Backfill::default();
                state.refresh_pin();
                state.archive.take()
            };
            if let Some((cache, _, _)) = archive {
                cache.flush_on_close()
            }
            if let Some(pool) = &self.pool {
                pool.leave(login, &id);
            }
        }
    }

    pub fn retry_whispers(&self) {
        if let Some(pool) = &self.pool {
            pool.retry_whispers();
        }
    }

    pub fn receive_whispers(&mut self, api: &Api, session: &Session, ui: &Bridge) {
        if self.whisper_receiving {
            return;
        }
        if let Some(inbox) = self.inbox.as_ref().filter(|_| {
            session.scopes.as_ref().is_some_and(|scopes| {
                scopes.iter().any(|scope| {
                    matches!(
                        scope.as_str(),
                        "user:manage:whispers" | "user:read:whispers"
                    )
                })
            })
        }) {
            let _ = inbox.send(crate::whispers::Change::Pending);
            self.pool
                .get_or_insert_with(|| Pool::new(api, session, ui.chat_diagnostics.clone()))
                .whispers(inbox.clone());
            self.whisper_receiving = true;
        } else if session.scopes.is_some() {
            if let Some(inbox) = &self.inbox {
                let _ = inbox.send(crate::whispers::Change::MissingScope);
            }
        }
    }

    pub fn track_raids(
        &mut self,
        api: &Api,
        session: &Session,
        ui: &Bridge,
        mut channels: std::collections::BTreeMap<String, String>,
    ) {
        let state = self.raid.clone();
        if let Some(raid) = state.lock().unwrap().as_ref().filter(|r| r.tracking()) {
            channels.insert(session.user_id().into(), raid.login.clone());
        }
        if channels.is_empty() && self.pool.is_none() {
            return;
        }
        let ui = ui.clone();
        self.pool
            .get_or_insert_with(|| Pool::new(api, session, ui.chat_diagnostics.clone()))
            .track(
                channels,
                Arc::new(move |detail| {
                    let mut pending = state.lock().unwrap();
                    if pending.as_ref().is_some_and(|raid| raid.matches(&detail)) {
                        *pending = None;
                    }
                    drop(pending);
                    ui.raid(&detail)
                }),
            );
    }

    pub fn refresh(&self, session: &Session) {
        for (_, room, _) in self.rooms.values() {
            let mut state = room.lock().unwrap();
            state.pin_session(session);
            state.delivery.refresh(session);
        }
        if let Some(pool) = &self.pool {
            pool.refresh(session);
        }
    }

    pub fn refresh_emotes(&self, login: &str) {
        if let Some((_, room, _)) = self.rooms.get(login) {
            if let Some(refresh) = room.lock().unwrap().emote_refresh.as_mut() {
                refresh.request(Instant::now());
            }
        }
    }

    pub async fn profile(
        &self,
        api: &Api,
        session: &mut Session,
        login: &str,
        user: &str,
        publish_room: impl FnOnce(&Room),
    ) -> Option<crate::twitch::Profile> {
        let seen = self.rooms.get(login).is_some_and(|(_, room, _)| {
            let mut state = room.lock().unwrap();
            let pinned = state.pin(user);
            if pinned {
                publish_room(&state);
            }
            pinned || state.knows_profile(user)
        });
        if seen {
            api.chat_profile(session, user).await
        } else {
            None
        }
    }

    pub async fn open(
        &mut self,
        api: &Api,
        session: &mut Session,
        ui: &Bridge,
        login: String,
        known: Option<String>,
    ) {
        if self.paused.contains(&login) {
            ui.chat_state(
                &login,
                &Room {
                    phase: "paused",
                    ..Room::default()
                },
            );
            return;
        }
        if let Some((_, room, _)) = self.rooms.get(&login) {
            let state = room.lock().unwrap();
            if state.phase != "permission" {
                state.shared_state.refresh();
                ui.chat_state(&login, &state);
                return;
            }
        }
        self.close(&login);
        if self.rooms.len() >= ROOMS {
            ui.chat_state(
                &login,
                &Room {
                    phase: "limit",
                    ..Room::default()
                },
            );
            return;
        }
        let snapshot = Arc::new(Mutex::new(Room {
            blocked: self.operations.blocked.clone(),
            archive: Some((ui.archive.clone(), ui.archive.epoch(), login.clone())),
            phase: "preparing",
            ..Room::default()
        }));
        ui.chat_state(&login, &snapshot.lock().unwrap());
        if !self.chat_authorized {
            let allowed = if self.denied.is_empty() {
                prepare_join(
                    &ui.chat_diagnostics.log,
                    "checking_chat_permission",
                    api.chat_allowed(session),
                )
                .await
            } else {
                Ok(false)
            };
            match allowed {
                Ok(true) => {
                    if let Some(scopes) = session.scopes.as_deref() {
                        ui.archive.permissions(scopes);
                    }
                    self.chat_authorized = true;
                    self.pool.get_or_insert_with(|| {
                        Pool::new(api, session, ui.chat_diagnostics.clone())
                    });
                }
                result => {
                    if result.is_ok() {
                        ui.archive.revoke()
                    }
                    if result.is_ok() && self.denied.len() < ROOMS {
                        self.denied.insert(login.clone());
                    }
                    ui.chat_state(
                        &login,
                        &Room {
                            phase: match result {
                                Ok(_) => "permission",
                                Err(Error::Unauthorized) => "authorization",
                                Err(_) => "unavailable",
                            },
                            ..Room::default()
                        },
                    );
                    return;
                }
            }
        }
        self.initial_blocks(api, session).await;
        snapshot.lock().unwrap().blocked = self.operations.blocked.clone();
        let broadcaster = match known {
            Some(id) => id,
            None => match prepare_join(
                &ui.chat_diagnostics.log,
                "looking_up_broadcaster",
                api.chat_broadcaster(session, &login),
            )
            .await
            {
                Ok(id) => id,
                Err(_) => {
                    ui.chat_state(
                        &login,
                        &Room {
                            phase: "unavailable",
                            ..Room::default()
                        },
                    );
                    return;
                }
            },
        };
        {
            let mut room = snapshot.lock().unwrap();
            room.actor = session.user_id().into();
            room.delivery.refresh(session);
            room.delivery.inputs = self.inputs.remove(&broadcaster).unwrap_or_default();
            room.delivery.author = session
                .irc_auth()
                .map(|(name, _)| name.to_owned())
                .unwrap_or_default();
            room.broadcaster = broadcaster.clone();
            room.load_recent();
            room.pin_session(session);
        }
        let started = Instant::now();
        let log = &ui.chat_diagnostics.log;
        log.event(
            crate::app_log::Level::Info,
            "chat",
            "updating_eventsub_plan",
            None,
        );
        self.refresh(session);
        {
            let mut rooms = ui.rooms.lock().unwrap();
            rooms.retain(|_, room| room.strong_count() != 0);
            rooms.insert(login.clone(), Arc::downgrade(&snapshot));
        }
        self.pool
            .as_ref()
            .unwrap()
            .join(&login, &broadcaster, snapshot.clone());
        log.event(
            crate::app_log::Level::Info,
            "chat",
            "eventsub_plan_updated",
            Some(("elapsed_ms", started.elapsed().as_millis() as u64)),
        );
        if self
            .actor_name
            .as_ref()
            .is_none_or(|(account, _)| account != session.user_id())
        {
            self.actor_name = Some((session.user_id().to_owned(), ActorNameCache::default()));
        }
        let cache = &self.actor_name.as_ref().unwrap().1;
        let actor_name = cache
            .lock()
            .unwrap()
            .get_or_insert_with(|| {
                let api = api.clone();
                let ui = ui.clone();
                let identity = session.socket_session();
                let cache = Arc::downgrade(cache);
                async move {
                    if let Ok(name) = api.chat_actor_name(&identity).await {
                        return Some(name);
                    }
                    match api.chat_actor_name(&identity).await {
                        Ok(name) => Some(name),
                        Err(status) => {
                            ui.diagnostic("warn GET /helix/users", status);
                            if let Some(cache) = cache.upgrade() {
                                cache.lock().unwrap().take();
                            }
                            None
                        }
                    }
                }
                .boxed()
                .shared()
            })
            .clone();
        let api = api.clone();
        let session = session.socket_session();
        let sink = snapshot.clone();
        let label = login.clone();
        let channel = broadcaster.clone();
        let ui = ui.clone();
        let badge_cache = self.badges.clone();
        let shared_limit = self.shared_limit.clone();
        let cheer_cache = self.cheermotes.clone();

        let catalogs = self.catalogs.clone();
        let refresh = EmoteRefresh::default();
        let emotes_requested = refresh.requested.clone();
        snapshot.lock().unwrap().emote_refresh = Some(refresh);
        let task = tokio::spawn(async move {
            let update_catalog = async {
                let (catalog, providers) = catalogs.for_channel(&channel).await;
                let mut state = sink.lock().unwrap();
                state.catalog = catalog;
                state.providers = providers;
                ui.chat_state(&label, &state);
            };
            let emotes = async {
                loop {
                    update_emotes(&api, &channel, &sink, |state| ui.chat_state(&label, state))
                        .await;
                    emotes_requested.notified().await;
                }
            };
            let update_actor = async {
                if let Some(name) = actor_name.await {
                    let mut state = sink.lock().unwrap();
                    state.actor_name = name;
                    ui.chat_state(&label, &state);
                }
            };
            let update_cheermotes = async {
                loop {
                    let current = sink.lock().unwrap().delivery.settings_session.clone();
                    let Some(current) = current else { break };
                    let (cheermotes, expiry) = cheer_cache.load(&api, &current, &channel).await;
                    if let Some(cheermotes) = cheermotes {
                        let mut state = sink.lock().unwrap();
                        if state.cheermotes != cheermotes {
                            state.cheermotes = cheermotes;
                            ui.chat_state(&label, &state);
                        }
                    }
                    tokio::time::sleep_until(expiry.into()).await;
                }
            };
            let update_badges = async {
                let mut images = HashMap::new();
                for key in [None, Some(channel.clone())] {
                    let mut cache = badge_cache.lock().await;
                    if let Some((time, versions)) = cache.get(&key) {
                        if time.elapsed() < Duration::from_secs(3600) {
                            images.extend(versions.clone());
                            continue;
                        }
                    }
                    if let Ok(versions) = api.chat_badges(&session, key.as_deref()).await {
                        cache.retain(|_, (time, _)| time.elapsed() < Duration::from_secs(3600));
                        images.extend(versions.clone());
                        cache.insert(key, (std::time::Instant::now(), versions));
                    }
                }
                let mut state = sink.lock().unwrap();
                state.badges = images;
                ui.chat_state(&label, &state);
            };
            let assets = async {
                while !ui.render_chat(&label) {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                tokio::join!(
                    emotes,
                    update_actor,
                    update_badges,
                    update_catalog,
                    update_cheermotes
                );
            };
            let publish = async {
                let mut published_phase = "";
                let mut timer = tokio::time::interval(Duration::from_millis(100));
                loop {
                    timer.tick().await;
                    let mut room = sink.lock().unwrap();
                    if !room.badge_confirmed && room.phase == "ready" {
                        room.badge_requested = ui.render_chat(&label);
                    }
                    let expired = room.expire();
                    let delivery_changed = room.delivery.expire();
                    if room.poll_recent() || delivery_changed {
                        room.dirty = true;
                    }
                    if (room.dirty || expired)
                        && (expired
                            || published_phase != room.phase
                            || ui.render_chat(&label)
                            || !room.history.is_empty()
                            || room.phase == "permission")
                    {
                        published_phase = room.phase;
                        room.dirty = false;
                        ui.chat_state(&label, &room);
                    }
                }
            };
            tokio::join!(
                assets,
                publish,
                shared::monitor(&api, &ui, &label, &channel, &sink, &shared_limit),
                delivery::settings(&api, &ui, &label, &channel, &sink),
                pins::poll(&api, &ui, &label, &channel, &sink)
            );
        });
        self.rooms
            .insert(login, (broadcaster, snapshot, task.abort_handle()));
    }
}

pub(crate) enum RoomEvent {
    Clear,
    ClearUser(String),
    Delete(String),
    Message(Line),
}

fn chat_color(value: &Value) -> String {
    value
        .as_str()
        .filter(|value| {
            value.len() == 7
                && value.starts_with('#')
                && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
        })
        .unwrap_or_default()
        .into()
}

pub(crate) fn valid_badge(key: &str) -> bool {
    key.split_once('/').is_some_and(|(set, id)| {
        [set, id].iter().all(|s| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
    })
}

#[derive(Serialize, Deserialize)]
pub(crate) struct BadgeRecord {
    keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    image_ids: Vec<Option<String>>,
    subscription: Option<Subscription>,
}

fn valid_badge_image_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

impl BadgeRecord {
    pub(crate) fn decode(raw: &str) -> Option<Self> {
        if raw.len() > 4096 {
            return None;
        }
        let mut record: Self = serde_json::from_str(raw).ok()?;
        if record.keys.is_empty()
            || record.keys.len() > 16
            || !record.keys.iter().all(|k| valid_badge(k))
        {
            return None;
        }
        if record.image_ids.len() != record.keys.len() {
            record.image_ids.clear();
        }
        for id in &mut record.image_ids {
            if id.as_deref().is_some_and(|id| !valid_badge_image_id(id)) {
                *id = None;
            }
        }
        record.subscription = record
            .subscription
            .filter(|s| record.keys.contains(&s.badge) && s.months.is_some_and(|m| m > 0));
        Some(record)
    }
}

impl Line {
    pub(crate) fn badge_record(&self, images: &HashMap<String, String>) -> Option<String> {
        if self.badges.is_empty() || self.notice.is_some() {
            return None;
        }
        let mut subscription = self.subscription.clone().filter(|s| s.months.is_some());
        if let Some(data) = &mut subscription {
            data.tier = None;
        }
        let mut image_ids: Vec<_> = self
            .badges
            .iter()
            .map(|key| {
                let id = images
                    .get(key)?
                    .strip_prefix("https://static-cdn.jtvnw.net/badges/v1/")?
                    .strip_suffix("/1")?;
                valid_badge_image_id(id).then(|| id.to_owned())
            })
            .collect();
        if image_ids.iter().all(Option::is_none) {
            image_ids.clear();
        }
        serde_json::to_string(&BadgeRecord {
            image_ids,
            keys: self.badges.clone(),
            subscription,
        })
        .ok()
    }

    fn set_badges(&mut self, badges: &Value) {
        let Some(badges) = badges.as_array() else {
            return;
        };
        self.badges = badges
            .iter()
            .filter_map(|badge| {
                Some(format!(
                    "{}/{}",
                    badge["set_id"].as_str()?,
                    badge["id"].as_str()?
                ))
            })
            .filter(|key| valid_badge(key))
            .take(16)
            .collect();
        self.subscription = badges
            .iter()
            .find_map(Subscription::from_badge)
            .filter(|s| self.badges.contains(&s.badge));
    }

    pub(crate) fn guest(
        id: &str,
        user: &str,
        login: &str,
        author: &str,
        color: &str,
        text: &str,
    ) -> Self {
        Self {
            automatic: None,
            reward_id: None,
            deleted: false,
            notice: None,
            source: None,
            id: id.into(),
            user: user.into(),
            author_login: login.into(),
            author: author.into(),
            color: color.into(),
            text: text.into(),
            received: Instant::now(),
            timestamp: None,
            received_only: false,
            reply: None,
            bits: None,
            fragments: vec![],
            highlighted: false,
            action: false,
            protected: true,
            unverified_source: true,
            badges: vec![],
            subscription: None,
        }
    }
}

pub(crate) fn room_event(broadcaster: &str, payload: &Value) -> Option<RoomEvent> {
    let event = &payload["event"];
    if event["broadcaster_user_id"] != broadcaster {
        return None;
    }
    match payload["subscription"]["type"].as_str()? {
        "channel.chat.clear" => return Some(RoomEvent::Clear),
        "channel.chat.clear_user_messages" => {
            return Some(RoomEvent::ClearUser(
                event["target_user_id"].as_str()?.into(),
            ));
        }
        "channel.chat.message_delete" => {
            return Some(RoomEvent::Delete(event["message_id"].as_str()?.into()));
        }
        "channel.chat.notification" => return notices::event(event).map(RoomEvent::Message),
        "channel.chat.message" => {}
        _ => return None,
    }
    let (Some(id), Some(author), Some(text)) = (
        event["message_id"].as_str(),
        event["chatter_user_name"].as_str(),
        event["message"]["text"].as_str(),
    ) else {
        return None;
    };
    let action = text
        .strip_prefix("\u{1}ACTION ")
        .and_then(|value| value.strip_suffix('\u{1}'))
        .filter(|value| !value.contains('\u{1}'));
    let mut fragments = crate::chat_media::fragments(&event["message"]);
    if action.is_some() {
        if let Some(first) = fragments.first_mut() {
            first.text = first.text.trim_start_matches("\u{1}ACTION ").into();
        }
        if let Some(last) = fragments.last_mut() {
            last.text = last.text.trim_end_matches('\u{1}').into();
        }
        fragments.retain(|part| !part.text.is_empty());
    }
    let mut line = Line {
        automatic: None,
        reward_id: event["channel_points_custom_reward_id"]
            .as_str()
            .filter(|value| commands::nonce(value))
            .map(str::to_owned),
        deleted: false,
        notice: None,
        source: Source::from_event(event),
        reply: serde_json::from_value::<Reply>(event["reply"].clone())
            .ok()
            .filter(|r| {
                commands::nonce(&r.parent_message_id)
                    && commands::nonce(&r.thread_message_id)
                    && commands::id(&r.parent_user_id)
                    && commands::id(&r.thread_user_id)
            }),
        id: id.into(),
        received: Instant::now(),
        timestamp: None,
        received_only: false,
        author: author.into(),
        author_login: event["chatter_user_login"]
            .as_str()
            .unwrap_or_default()
            .into(),
        user: event["chatter_user_id"].as_str().unwrap_or_default().into(),
        text: action.unwrap_or(text).into(),
        action: action.is_some(),
        bits: event["cheer"]["bits"]
            .as_u64()
            .and_then(|bits| u32::try_from(bits).ok())
            .filter(|bits| *bits > 0),
        fragments,
        highlighted: event["message_type"] == "channel_points_highlighted",
        color: chat_color(&event["color"]),
        unverified_source: match &event["source_broadcaster_user_id"] {
            Value::Null => [
                "source_message_id",
                "source_broadcaster_user_name",
                "source_broadcaster_user_login",
            ]
            .iter()
            .any(|field| !event[*field].is_null()),
            Value::String(source) => !commands::id(source),
            _ => true,
        },
        protected: !event["badges"].is_array()
            || event["badges"].as_array().is_some_and(|badges| {
                badges.iter().any(|badge| {
                    badge["set_id"].as_str().is_none_or(|name| {
                        matches!(name, "" | "moderator" | "broadcaster" | "lead_moderator")
                    })
                })
            }),
        subscription: None,
        badges: vec![],
    };
    line.set_badges(&event["badges"]);
    Some(RoomEvent::Message(line))
}

impl Room {
    pub(crate) fn used_cheermotes(&self) -> Vec<&crate::twitch::Cheermote> {
        if self.cheermotes.is_empty() {
            return Vec::new();
        }
        let texts: Vec<_> = self
            .lines
            .iter()
            .chain(self.history.values().flatten())
            .filter(|line| !line.deleted && line.bits.is_some())
            .map(|line| line.text.as_str())
            .chain(self.backfill.cheer_texts())
            .map(str::to_ascii_lowercase)
            .collect();
        self.cheermotes
            .iter()
            .filter(|cheermote| cheermote.occurs_in(&texts))
            .collect()
    }

    pub(crate) fn invalidate_connection(&self) {
        use std::sync::atomic::Ordering;
        self.epoch.fetch_add(1, Ordering::AcqRel);
        self.access_epoch.fetch_add(1, Ordering::AcqRel);
    }

    fn expire(&mut self) -> bool {
        let mut expired = false;
        self.history.retain(|_, rows| {
            while rows
                .front()
                .is_some_and(|line| line.received.elapsed() >= LINE_RETENTION)
            {
                rows.pop_front();
                expired = true
            }
            !rows.is_empty()
        });
        while self
            .lines
            .front()
            .is_some_and(|line| line.received.elapsed() >= LINE_RETENTION)
        {
            self.lines.pop_front();
            expired = true;
        }
        expired
    }

    fn knows_profile(&self, user: &str) -> bool {
        self.community_profiles.contains(user)
            || self.lines.iter().any(|line| {
                line.notice.is_none()
                    && !line.deleted
                    && line.fragments.iter().any(|part| {
                        part.mention_user
                            .as_ref()
                            .is_some_and(|mention| mention.user == user)
                    })
            })
    }

    pub(crate) fn pin(&mut self, user: &str) -> bool {
        if self.history.contains_key(user) {
            return true;
        }
        let rows: VecDeque<_> = self
            .lines
            .iter()
            .rev()
            .filter(|line| line.user == user && line.notice.is_none() && !line.deleted)
            .take(PROFILE_LINE_LIMIT)
            .cloned()
            .collect();
        if rows.is_empty() {
            return false;
        }
        self.history.clear();
        self.history
            .insert(user.to_owned(), rows.into_iter().rev().collect());
        true
    }

    pub(crate) fn receive_event(
        &mut self,
        broadcaster: &str,
        user: &str,
        payload: &Value,
        timestamp: Option<&str>,
    ) -> bool {
        let event = room_event(broadcaster, payload);
        let own_badges = match &event {
            Some(RoomEvent::Message(line))
                if line.notice.is_none()
                    && line.user == user
                    && payload["event"]["source_broadcaster_user_id"].is_null()
                    && payload["event"]["badges"].is_array() =>
            {
                Some((line.badges.clone(), line.subscription.clone()))
            }
            _ => None,
        };
        if !self.receive_change(broadcaster, event, timestamp) {
            return false;
        }
        if payload["subscription"]["type"] == "channel.chat.message" {
            if let Some(source) = payload["event"]["source_broadcaster_user_id"].as_str() {
                self.shared_state
                    .observe(broadcaster, source, self.shared_chat.as_ref());
            }
        }
        if let Some((badges, subscription)) = own_badges {
            self.own_subscription = subscription;
            self.own_badges = badges;
            self.badge_confirmed = true;
        }
        true
    }

    fn receive_change(
        &mut self,
        broadcaster: &str,
        event: Option<RoomEvent>,
        timestamp: Option<&str>,
    ) -> bool {
        if self
            .archive
            .as_ref()
            .is_some_and(|(archive, session, _)| archive.epoch() != *session)
        {
            return false;
        }
        if matches!(&event, Some(RoomEvent::Message(line)) if self.pins.removed.contains(&line.id))
        {
            return false;
        }
        if let (Some((archive, session, login)), Some(change)) = (&self.archive, &event) {
            archive.receive_with_badges(
                *session,
                broadcaster,
                login,
                change,
                timestamp,
                &self.badges,
            )
        }
        if matches!(&event,Some(RoomEvent::Message(line)) if self.blocked.contains(&line.user)) {
            return false;
        }
        self.apply_event(event, timestamp)
    }



    fn redact_replies(&mut self, removed: impl Fn(&Reply) -> bool) {
        for line in self
            .lines
            .iter_mut()
            .chain(self.history.values_mut().flatten())
        {
            if line.reply.as_ref().is_some_and(&removed) {
                line.reply = None;
            }
        }
    }

    pub(crate) fn accept_live(&mut self, event: &RoomEvent, sent: Option<i64>) -> bool {
        if matches!(event, RoomEvent::Delete(id) if self.pins.removed.contains(id)) {
            return false;
        }
        self.moderate_pin(event);
        match event {
            RoomEvent::Message(line) => {
                if self.pins.removed.contains(&line.id)
                    || sent.is_some_and(|at| {
                        self.cleared_through.is_some_and(|t| at <= t)
                            || self.user_clears.get(&line.user).is_some_and(|t| at <= *t)
                    })
                {
                    return false;
                }
                if !self.recent_ids.insert(line.id.clone()) {
                    return false;
                }
                self.recent_order.push_back(line.id.clone());
                if self.recent_order.len() > DEDUP_LIMIT {
                    if let Some(oldest) = self.recent_order.pop_front() {
                        self.recent_ids.remove(&oldest);
                    }
                }
            }
            RoomEvent::ClearUser(user) => {
                if let Some(at) = sent {
                    if self.user_clears.len() >= DEDUP_LIMIT {
                        self.user_clears.clear();
                    }
                    let cutoff = self.user_clears.entry(user.clone()).or_default();
                    *cutoff = (*cutoff).max(at);
                }
            }
            RoomEvent::Clear => self.cleared_through = self.cleared_through.max(sent),
            _ => {}
        }
        true
    }

    pub(crate) fn redemption(
        &mut self,
        event: &crate::raid_watch::Redemption,
    ) -> Option<RoomEvent> {
        if self.blocked.contains(&event.user) {
            return None;
        }
        if event.input_required {
            if self.rewards.len() >= DEDUP_LIMIT && !self.rewards.contains_key(&event.reward_id) {
                return None;
            }
            if self.rewards.get(&event.reward_id) != Some(&event.reward) {
                self.rewards
                    .insert(event.reward_id.clone(), event.reward.clone());
                self.dirty = true;
            }
            return None;
        }
        let id = format!("redemption:{}", event.id);
        let mut line = Line::guest(&id, &event.user, &event.login, &event.name, "", "");
        line.notice = Some(notices::Notice::redemption(event.reward.clone()));
        Some(RoomEvent::Message(line))
    }

    pub(crate) fn receive_redemption(&mut self, event: crate::raid_watch::Redemption) {
        let change = self.redemption(&event);
        if change.is_some() && self.apply_event(change, Some(&event.time)) {
            self.dirty = true;
        }
    }

    fn apply_event(&mut self, event: Option<RoomEvent>, timestamp: Option<&str>) -> bool {
        let time = timestamp
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|t| t.to_utc());
        if let Some(change) = &event {
            if !self.accept_live(change, time.map(|t| t.timestamp_millis())) {
                return false;
            }

            self.backfill
                .moderate(change, time.map_or(i64::MAX, |t| t.timestamp_millis()));
        }
        let after = |line: &Line| {
            time.is_some_and(|cutoff| {
                line.timestamp
                    .as_deref()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .is_some_and(|sent| sent.timestamp_millis() > cutoff.timestamp_millis())
            })
        };
        if !matches!(&event,Some(RoomEvent::Message(line)) if line.notice.is_some()) {
            self.delivery.observe(event.as_ref(), &self.actor);
        }
        match event {
            Some(RoomEvent::Clear) => {
                self.anchor = None;
                self.redact_replies(|_| true);
                self.lines.retain(after);
                self.history.retain(|_, rows| {
                    rows.retain(after);
                    !rows.is_empty()
                });
            }
            Some(RoomEvent::ClearUser(user)) => {
                self.redact_replies(|r| r.parent_user_id == user || r.thread_user_id == user);
                self.history.retain(|uid, rows| {
                    if uid == &user {
                        rows.retain(after)
                    }
                    !rows.is_empty()
                });
                self.lines.retain(|line| line.user != user || after(line));
            }
            Some(RoomEvent::Delete(id)) => {
                self.redact_replies(|r| r.parent_message_id == id || r.thread_message_id == id);
                for rows in self.history.values_mut() {
                    rows.retain(|line| line.id != id);
                }
                if let Some(line) = self.lines.iter_mut().find(|line| line.id == id) {
                    line.deleted = true;
                    line.fragments.clear();
                    line.reply = None;
                }
            }
            Some(RoomEvent::Message(mut line)) => {
                if line.reply.as_ref().is_some_and(|r| {
                    self.blocked.contains(&r.parent_user_id)
                        || self.blocked.contains(&r.thread_user_id)
                        || self.pins.removed.contains(&r.parent_message_id)
                        || self.pins.removed.contains(&r.thread_message_id)
                }) {
                    line.reply = None;
                }
                line.received_only = time.is_none();
                let sent = time.unwrap_or_else(chrono::Utc::now);
                if self
                    .cleared_through
                    .is_some_and(|at| sent.timestamp_millis() <= at)
                {
                    return false;
                }
                line.timestamp = Some(sent.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
                if self.lines.len() >= ROOM_LINE_LIMIT {
                    self.lines.pop_front();
                }
                if let Some(rows) = self
                    .history
                    .get_mut(&line.user)
                    .filter(|_| line.notice.is_none())
                {
                    if rows.len() >= PROFILE_LINE_LIMIT {
                        rows.pop_front();
                    }
                    rows.push_back(line.clone());
                }
                self.lines.push_back(line);
            }
            None => return false,
        }
        true
    }
}




