pub(crate) mod clips;
pub mod search;
use crate::oauth::{Grant, CLIENT, SCOPE};
use crate::vault::Vault;
use reqwest::{Client, Response, StatusCode};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Deserialize, Serialize)]
pub struct Tokens {
    access_token: String,
    refresh_token: String,
}

#[derive(Deserialize)]
struct Identity {
    #[serde(default)]
    login: String,
    client_id: String,
    user_id: String,
    scopes: Vec<String>,
}

impl Identity {
    fn irc_login(&self) -> Option<String> {
        (self.scopes.iter().any(|scope| scope == "chat:read")
            && crate::chat::valid_login(&self.login))
        .then(|| self.login.clone())
    }
}

#[derive(Deserialize, Serialize)]
pub struct Session {
    #[serde(skip)]
    pub(crate) scopes: Option<Vec<String>>,
    #[serde(skip)]
    irc_login: Option<String>,
    #[serde(skip)]
    dirty: bool,
    tokens: Tokens,
    user: String,
}

impl Session {


    pub(crate) fn irc_auth(&self) -> Option<(&str, &str)> {
        Some((self.irc_login.as_deref()?, &self.tokens.access_token))
    }

    pub fn user_id(&self) -> &str {
        &self.user
    }

    pub(crate) fn same_grant(&self, other: &Session) -> bool {
        self.user == other.user
            && self.tokens.refresh_token == other.tokens.refresh_token
            && self.tokens.access_token == other.tokens.access_token
    }

    pub fn same_token(&self, other: &Session) -> bool {
        self.user == other.user
            && self.irc_login == other.irc_login
            && self.tokens.access_token == other.tokens.access_token
    }

    pub fn socket_session(&self) -> Self {
        Self {
            dirty: false,
            scopes: None,
            irc_login: self.irc_login.clone(),
            tokens: Tokens {
                access_token: self.tokens.access_token.clone(),
                refresh_token: String::new(),
            },
            user: self.user.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    Unauthorized,
    Storage,
    Network,
    Invalid,
}
impl Error {
    pub fn message(&self) -> &'static str {
        match self {
            Self::Storage => {
                crate::locale::tr("System credentials are not saved yet. Unlock and try again.")
            }
            Self::Network => crate::locale::tr("No response from Twitch. Try again later."),
            Self::Invalid => {
                crate::locale::tr("Twitch returned an unexpected response. Try again later.")
            }
            Self::Unauthorized => {
                crate::locale::tr("Twitch authorization has expired. Sign in again.")
            }
        }
    }
}
type Result<T> = std::result::Result<T, Error>;

async fn decode<T: DeserializeOwned>(response: reqwest::Result<Response>) -> Result<T> {
    let response = response.map_err(|_| Error::Network)?;
    match response.status() {
        StatusCode::UNAUTHORIZED => Err(Error::Unauthorized),
        status if status.is_success() => response.json().await.map_err(|_| Error::Invalid),
        _ => Err(Error::Network),
    }
}

#[derive(Deserialize)]
pub struct ChatOutcome {
    pub is_sent: bool,
    #[serde(default)]
    pub message_id: Option<String>,
    pub drop_reason: Option<DropReason>,
    #[serde(skip)]
    pub retry_after: Option<i64>,
}
#[derive(Deserialize)]
pub struct DropReason {
    pub code: String,
    pub message: Option<String>,
}

pub(crate) trait HelixRequest {
    async fn send_helix(self) -> reqwest::Result<Response>;
}

impl HelixRequest for reqwest::RequestBuilder {
    async fn send_helix(self) -> reqwest::Result<Response> {
        let Some(log) = crate::app_log::active() else {
            return self.send().await;
        };
        let (client, request) = self.build_split();
        let request = request?;
        let endpoint = helix_endpoint(request.url().path());
        let started = std::time::Instant::now();
        let response = client.execute(request).await;
        let status = response.as_ref().ok().map(|reply| reply.status().as_u16());
        if endpoint == "whispers" {
            crate::app_log::outcome("whisper", "send", &response);
            return response;
        }
        let retry_after = response.as_ref().ok().and_then(retry_after_seconds);
        let outcome = match &response {
            Ok(_) => "response",
            Err(error) if error.is_timeout() => "timeout",
            Err(_) => "transport_error",
        };
        use crate::app_log::Level;
        let level = if status.is_none_or(|status| status >= 400) {
            Level::Warn
        } else {
            Level::Debug
        };
        if !matches!(level, Level::Debug) || log.debug_enabled() {
            log.fields(level, "helix", "request_finished", serde_json::json!({
                "endpoint":endpoint,"status":status,"outcome":outcome,"latency_ms":started.elapsed().as_millis() as u64,
                "retry_after_seconds":retry_after,
            }));
        }
        response
    }
}

pub(crate) fn retry_after_seconds(reply: &Response) -> Option<u64> {
    let header = |name: &str| {
        reply
            .headers()
            .get(name)?
            .to_str()
            .ok()?
            .parse::<u64>()
            .ok()
    };
    header("retry-after").or_else(|| {
        if reply.status() != StatusCode::TOO_MANY_REQUESTS {
            return None;
        }
        header("ratelimit-reset")
            .map(|reset| reset.saturating_sub(chrono::Utc::now().timestamp().max(0) as u64))
    })
}

fn helix_endpoint(path: &str) -> &'static str {
    const ROUTES: &[&str] = &[
        "bits/cheermotes",
        "channels",
        "channels/followed",
        "channels/vips",
        "chat/announcements",
        "chat/badges",
        "chat/badges/global",
        "chat/color",
        "chat/emotes/user",
        "chat/messages",
        "chat/pins",
        "chat/settings",
        "chat/shoutouts",
        "clips",
        "eventsub/subscriptions",
        "moderation/bans",
        "moderation/channels",
        "moderation/chat",
        "moderation/moderators",
        "moderation/unban_requests",
        "moderation/shield_mode",
        "moderation/suspicious_users",
        "moderation/warnings",
        "raids",
        "search/channels",
        "shared_chat/session",
        "streams",
        "streams/followed",
        "streams/markers",
        "users",
        "users/blocks",
        "whispers",
        "channels/commercial",
        "channels/editors",
        "polls",
        "predictions",
        "channel_points/custom_rewards",
    ];
    let path = path
        .strip_prefix("/helix/")
        .unwrap_or(path.trim_start_matches('/'));
    ROUTES
        .iter()
        .copied()
        .find(|route| *route == path)
        .unwrap_or("other")
}



type RotationResult = Result<(Tokens, bool)>;
struct Rotation {
    previous: Arc<Session>,
    result: tokio::sync::watch::Receiver<Option<RotationResult>>,
}

static REFRESHES: std::sync::LazyLock<tokio::sync::watch::Sender<(usize, bool)>> =
    std::sync::LazyLock::new(|| tokio::sync::watch::channel((0, false)).0);

struct RefreshGuard;
impl Drop for RefreshGuard {
    fn drop(&mut self) {
        REFRESHES.send_modify(|(count, _)| *count -= 1);
    }
}

pub(crate) async fn wait_for_refreshes() {
    REFRESHES.send_modify(|(_, closing)| *closing = true);
    let mut active = REFRESHES.subscribe();
    let _ = active.wait_for(|(count, _)| *count == 0).await;
}

#[derive(Clone)]
pub struct Api {
    rotation: Arc<std::sync::Mutex<Option<Rotation>>>,
    vault: Option<Arc<Vault>>,
    http: Client,
    oauth: String,
    helix: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Channel {
    #[serde(rename = "broadcaster_id", alias = "user_id")]
    pub(crate) id: String,
    #[serde(alias = "broadcaster_login", alias = "user_login")]
    pub login: String,
    #[serde(alias = "broadcaster_name", alias = "user_name")]
    pub name: String,
    #[serde(default)]
    pub game_name: String,
    #[serde(default, skip_serializing)]
    pub title: String,
    #[serde(default)]
    pub viewer_count: Option<u64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub started_at: String,
    #[serde(skip_deserializing)]
    pub avatar: String,
}

#[derive(Serialize)]
pub struct WallStream {
    title: String,
    viewer_count: Option<u64>,
}

impl From<&Channel> for WallStream {
    fn from(row: &Channel) -> Self {
        Self {
            title: row.title.trim().to_owned(),
            viewer_count: row.viewer_count,
        }
    }
}

fn hype_alias(label: &str) -> bool {
    matches!(
        label
            .split_whitespace()
            .collect::<String>()
            .to_ascii_lowercase()
            .as_str(),
        "hypetrain" | "twitchhypetrain"
    )
}

#[derive(Deserialize, Serialize)]
pub struct ChatEmote {
    #[serde(default)]
    pub owner_id: String,
    #[serde(default)]
    pub owner_name: String,
    #[serde(skip_deserializing)]
    pub owner_avatar: String,
    #[serde(skip_deserializing)]
    pub hype_series: bool,
    #[serde(default)]
    pub emote_type: String,
    #[serde(default)]
    pub emote_set_id: String,
    #[serde(default, skip_serializing)]
    emote_set: serde_json::Value,
    pub id: String,
    pub name: String,
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct Profile {
    pub id: String,
    pub login: String,
    pub display_name: String,
    #[serde(default)]
    pub profile_image_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub created_at: String,
}

const ROSTER_AGE: Duration = Duration::from_secs(900);

#[derive(Default)]
pub struct Roster {
    followed: Vec<Channel>,
    profiles: HashMap<String, Profile>,
    asked: HashSet<String>,
    fetched: Option<Instant>,
}

impl Roster {
    pub fn expire(&mut self) {
        self.fetched = None;
    }
}

#[derive(Serialize)]
pub struct Channels {
    pub group_live: Vec<Channel>,
    pub discovery_stale: bool,
    pub discovery: Discovery,
    pub complete: bool,
    pub profile: Profile,
    pub live: Vec<Channel>,
    pub offline: Vec<Channel>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "state", content = "rows", rename_all = "lowercase")]
pub enum Discovery {
    Loading,
    Ready(Vec<Channel>),
    Error,
}

#[derive(Deserialize)]
struct Page {
    data: Vec<Channel>,
    pagination: Pagination,
}
#[derive(Deserialize)]
struct Pagination {
    cursor: Option<String>,
}

fn trusted_avatar(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|url| {
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
            && matches!(url.host_str(), Some("static-cdn.jtvnw.net"))
    })
}

impl Api {
    pub fn new(vault: Arc<Vault>) -> Self {
        Self {
            rotation: Default::default(),
            vault: Some(vault),
            http: Client::builder()
                .timeout(Duration::from_secs(15))
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .build()
                .expect("Twitch HTTP client"),
            oauth: "https://id.twitch.tv/oauth2".into(),
            helix: "https://api.twitch.tv/helix".into(),
        }
    }

    async fn exchange(&self, grant: Grant) -> Result<Session> {
        let tokens: Tokens = decode(
            self.http
                .post(format!("{}/token", self.oauth))
                .form(&[
                    ("client_id", CLIENT),
                    ("grant_type", "authorization_code"),
                    ("code", &grant.code),
                    ("code_verifier", &grant.verifier),
                    ("redirect_uri", &grant.redirect),
                ])
                .send()
                .await,
        )
        .await?;
        let identity = self.identity(&tokens).await?;
        Ok(Session {
            dirty: true,
            scopes: Some(identity.scopes.clone()),
            irc_login: identity.irc_login(),
            tokens,
            user: identity.user_id,
        })
    }

    async fn identity(&self, tokens: &Tokens) -> Result<Identity> {
        let response = self
            .http
            .get(format!("{}/validate", self.oauth))
            .bearer_auth(&tokens.access_token)
            .send()
            .await;
        crate::app_log::outcome("oauth", "validate", &response);
        let mut data: Identity = decode(response).await?;
        if data.client_id != CLIENT
            || data.user_id.is_empty()
            || !data.scopes.iter().any(|s| s == SCOPE)
        {
            return Err(Error::Unauthorized);
        }
        data.scopes.sort_unstable();
        data.scopes.dedup();
        Ok(data)
    }

    async fn exchange_refresh(&self, session: &Session) -> RotationResult {
        let response = self
            .http
            .post(format!("{}/token", self.oauth))
            .timeout(Duration::from_secs(120))
            .form(&[
                ("grant_type", "refresh_token"),
                ("client_id", CLIENT),
                ("refresh_token", &session.tokens.refresh_token),
            ])
            .send()
            .await;
        crate::app_log::outcome("oauth", "refresh", &response);
        let response = response.map_err(|_| Error::Network)?;
        if response.status() == StatusCode::BAD_REQUEST {
            return Err(Error::Unauthorized);
        }
        let tokens = decode(Ok(response)).await?;
        let saved = self.store_rotation(session, &tokens)?;
        Ok((tokens, saved))
    }

    fn store_rotation(&self, previous: &Session, tokens: &Tokens) -> Result<bool> {
        let Some(vault) = &self.vault else {
            return Ok(true);
        };
        let mut next = previous.socket_session();
        next.tokens = tokens.clone();
        match vault.rotate(previous, &next) {
            Ok(true) => Ok(true),
            Ok(false) => Err(Error::Unauthorized),
            Err(_) => Ok(false),
        }
    }

    pub(crate) fn forget_rotation(&self) {
        self.rotation.lock().unwrap().take();
    }

    fn rotation(&self, session: &Session) -> tokio::sync::watch::Receiver<Option<RotationResult>> {
        let mut slot = self.rotation.lock().unwrap();
        if let Some(active) = slot
            .as_ref()
            .filter(|active| active.previous.same_grant(session))
        {
            return active.result.clone();
        }
        let mut previous = session.socket_session();
        previous.tokens = session.tokens.clone();
        let previous = Arc::new(previous);
        let (done, result) = tokio::sync::watch::channel(None);
        *slot = Some(Rotation {
            previous: previous.clone(),
            result: result.clone(),
        });
        let api = self.clone();
        if !REFRESHES.send_if_modified(|(count, closing)| {
            if *closing {
                return false;
            }
            *count += 1;
            true
        }) {
            done.send_replace(Some(Err(Error::Network)));
            return result;
        }
        let guard = RefreshGuard;
        tokio::spawn(async move {
            let _guard = guard;
            let outcome = api.exchange_refresh(&previous).await;
            if outcome.is_err() {
                let mut slot = api.rotation.lock().unwrap();
                if slot
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(&active.previous, &previous))
                {
                    slot.take();
                }
            }
            done.send_replace(Some(outcome));
        });
        result
    }

    async fn refresh(&self, session: &mut Session) -> Result<()> {
        self.persist(session)?;
        let mut result = self.rotation(session);
        let (tokens, saved) =
            tokio::time::timeout(Duration::from_secs(15), result.wait_for(Option::is_some))
                .await
                .map_err(|_| Error::Network)?
                .map_err(|_| Error::Network)?
                .clone()
                .unwrap()?;
        if !saved && !self.store_rotation(session, &tokens)? {
            return Err(Error::Storage);
        }
        session.tokens = tokens;
        session.dirty = false;
        self.check_user(session).await
    }

    pub(crate) async fn check_user(&self, session: &mut Session) -> Result<()> {
        let identity = self.identity(&session.tokens).await?;
        if session.user != identity.user_id {
            return Err(Error::Unauthorized);
        }
        session.irc_login = identity.irc_login();
        session.scopes = Some(identity.scopes);
        crate::runtime::social::refresh(session);
        Ok(())
    }

    pub fn persist(&self, session: &mut Session) -> Result<()> {
        if session.dirty {
            if let Some(vault) = &self.vault {
                vault.save(session).map_err(|_| Error::Storage)?;
            }
            self.forget_rotation();
            session.dirty = false;
        }
        Ok(())
    }

    pub async fn validate(&self, session: &mut Session) -> Result<()> {
        self.persist(session)?;
        match self.check_user(session).await {
            Err(Error::Unauthorized) => self.refresh(session).await,
            result => result,
        }
    }

    async fn page(&self, session: &Session, path: &str, cursor: &str) -> Result<Page> {
        let mut req = self
            .http
            .get(format!("{}/{path}", self.helix))
            .header("Client-Id", CLIENT)
            .bearer_auth(&session.tokens.access_token);
        if path == "streams" {
            req = req.query(&[("language", "zh"), ("first", "50")]);
        } else {
            req = req.query(&[("user_id", session.user.as_str()), ("first", "100")]);
        }
        if !cursor.is_empty() {
            req = req.query(&[("after", cursor)]);
        }
        decode(req.send_helix().await).await
    }

    async fn pages(
        &self,
        session: &mut Session,
        path: &str,
        ids: &mut HashSet<String>,
        stop: &AtomicBool,
    ) -> Result<Vec<Channel>> {
        let mut channels = Vec::new();
        let mut cursor = String::new();
        let mut cursors = HashSet::new();
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(Error::Network);
            }
            let page = match self.page(session, path, &cursor).await {
                Err(Error::Unauthorized) => {
                    self.refresh(session).await?;
                    self.page(session, path, &cursor).await?
                }
                result => result?,
            };
            for item in page.data {
                if !item.login.is_empty()
                    && item.login.len() <= 25
                    && item
                        .login
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    && ids.insert(item.id.clone())
                {
                    channels.push(item);
                }
            }
            cursor = page.pagination.cursor.unwrap_or_default();
            if cursor.is_empty() {
                return Ok(channels);
            }
            if !cursors.insert(cursor.clone()) {
                return Err(Error::Invalid);
            }
        }
    }

    pub async fn follows(
        &self,
        session: &mut Session,
        stop: &AtomicBool,
        roster: &mut Roster,
        validated: impl FnOnce(&[String]),
    ) -> Result<Channels> {
        self.validate(session).await?;
        validated(session.scopes.as_deref().unwrap_or_default());
        let mut ids = HashSet::new();
        let mut live = self
            .pages(session, "streams/followed", &mut ids, stop)
            .await?;
        if roster.fetched.is_none_or(|at| at.elapsed() >= ROSTER_AGE) {
            roster.followed = self
                .pages(session, "channels/followed", &mut HashSet::new(), stop)
                .await?;
            roster.profiles.clear();
            roster.asked.clear();
            roster.fetched = Some(Instant::now());
        }
        let mut offline: Vec<_> = roster
            .followed
            .iter()
            .filter(|channel| !ids.contains(&channel.id))
            .cloned()
            .collect();
        ids.extend(offline.iter().map(|channel| channel.id.clone()));
        ids.insert(session.user.clone());
        let missing: Vec<_> = ids
            .into_iter()
            .filter(|id| !roster.asked.contains(id))
            .collect();
        if !missing.is_empty() {
            let found = self.profiles(session, stop, "id", &missing).await?;
            roster.profiles.extend(found);
            let own = roster.profiles.contains_key(&session.user);
            roster
                .asked
                .extend(missing.into_iter().filter(|id| own || *id != session.user));
        }
        for channel in live.iter_mut().chain(&mut offline) {
            if let Some(profile) = roster.profiles.get(&channel.id) {
                channel.avatar = profile.profile_image_url.clone();
                channel.name = profile.display_name.clone();
                channel.login = profile.login.clone();
            }
        }
        let profile = roster
            .profiles
            .get(&session.user)
            .cloned()
            .ok_or(Error::Network)?;
        Ok(Channels {
            group_live: Vec::new(),
            discovery_stale: false,
            discovery: Discovery::Loading,
            complete: live.len() + offline.len() <= 2000,
            profile,
            live,
            offline,
        })
    }

    pub(crate) async fn profiles(
        &self,
        session: &mut Session,
        stop: &AtomicBool,
        field: &str,
        ids: &[String],
    ) -> Result<HashMap<String, Profile>> {
        let mut profiles = HashMap::new();
        for batch in ids.chunks(100) {
            if stop.load(Ordering::Relaxed) {
                return Err(Error::Network);
            }
            let fetch = |session: &Session| {
                self.http
                    .get(format!("{}/users", self.helix))
                    .bearer_auth(&session.tokens.access_token)
                    .header("Client-Id", CLIENT)
                    .query(&batch.iter().map(|id| (field, id)).collect::<Vec<_>>())
                    .send_helix()
            };
            #[derive(Deserialize)]
            struct Users {
                data: Vec<Profile>,
            }
            let users: Users = match decode(fetch(session).await).await {
                Err(Error::Unauthorized) if !session.tokens.refresh_token.is_empty() => {
                    self.refresh(session).await?;
                    decode(fetch(session).await).await?
                }
                result => result?,
            };
            for mut profile in users.data {
                if !trusted_avatar(&profile.profile_image_url) {
                    profile.profile_image_url.clear();
                }
                profiles.insert(profile.id.clone(), profile);
            }
        }
        Ok(profiles)
    }

    pub async fn wall_names(
        &self,
        session: &mut Session,
        names: &mut HashMap<String, Profile>,
        visible: &[String],
    ) -> bool {
        let previous = names.clone();
        let missing: Vec<_> = visible
            .iter()
            .filter(|login| !names.contains_key(*login))
            .cloned()
            .collect();
        let stop = AtomicBool::new(false);
        let lookup = self.profiles(session, &stop, "login", &missing);
        let users = tokio::time::timeout(Duration::from_secs(20), lookup).await;
        if users.is_err() {
            if let Some(log) = crate::app_log::active() {
                log.event(crate::app_log::Level::Warn, "wall_names", "timeout", None);
            }
        }
        names.retain(|login, _| visible.contains(login));
        if let Ok(Ok(users)) = users {
            for profile in users.into_values().filter(|p| missing.contains(&p.login)) {
                if !profile.display_name.trim().is_empty() {
                    names.insert(profile.login.clone(), profile);
                }
            }
        }
        *names != previous
    }

    pub fn wall_titles(
        &self,
        session: &Session,
        visible: &[String],
        channels: Option<&Channels>,
    ) -> impl std::future::Future<Output = HashMap<String, WallStream>> + Send + 'static {
        let mut titles = HashMap::new();
        let mut missing: HashSet<_> = visible.iter().cloned().collect();
        if let Some(channels) = channels {
            let others = match &channels.discovery {
                Discovery::Ready(rows) if !channels.discovery_stale => rows.as_slice(),
                _ => &[],
            };
            for row in channels
                .live
                .iter()
                .chain(others)
                .chain(&channels.group_live)
            {
                if missing.remove(row.login.as_str()) {
                    titles.insert(row.login.clone(), WallStream::from(row));
                }
            }
            for row in &channels.offline {
                missing.remove(row.login.as_str());
            }
        }
        let request = (!missing.is_empty()).then(|| {
            self.http
                .get(format!("{}/streams", self.helix))
                .header("Client-Id", CLIENT)
                .bearer_auth(&session.tokens.access_token)
                .query(&[("first", "100")])
                .query(
                    &missing
                        .iter()
                        .map(|login| ("user_login", login))
                        .collect::<Vec<_>>(),
                )
        });
        async move {
            if let Some(request) = request {
                if let Ok(page) = decode::<Page>(request.send_helix().await).await {
                    for row in page.data {
                        if missing.contains(&row.login) {
                            titles.insert(row.login.clone(), WallStream::from(&row));
                        }
                    }
                }
            }
            titles
        }
    }

    pub async fn group_streams(
        &self,
        session: &Session,
        stop: &AtomicBool,
        channels: &mut Channels,
        mut ids: HashSet<String>,
    ) {
        for row in channels.live.iter().chain(&channels.offline) {
            ids.remove(&row.id);
        }
        if !channels.discovery_stale {
            if let Discovery::Ready(rows) = &channels.discovery {
                for row in rows {
                    ids.remove(&row.id);
                }
            }
        }
        for batch in ids.into_iter().collect::<Vec<_>>().chunks(100) {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let request = self
                .http
                .get(format!("{}/streams", self.helix))
                .header("Client-Id", CLIENT)
                .bearer_auth(&session.tokens.access_token)
                .query(&[("first", "100")])
                .query(&batch.iter().map(|id| ("user_id", id)).collect::<Vec<_>>());
            let Ok(page) = decode::<Page>(request.send_helix().await).await else {
                break;
            };
            channels
                .group_live
                .extend(page.data.into_iter().filter(|row| batch.contains(&row.id)));
        }
    }

    pub async fn discover(
        &self,
        session: &mut Session,
        stop: &AtomicBool,
        following: &Channels,
    ) -> Result<Vec<Channel>> {
        let mut seen: HashSet<String> = following
            .live
            .iter()
            .chain(&following.offline)
            .map(|c| c.id.clone())
            .collect();
        let mut rows = Vec::new();
        let mut cursor = String::new();
        for _ in 0..3 {
            if stop.load(Ordering::Relaxed) {
                return Err(Error::Network);
            }
            let page = match self.page(session, "streams", &cursor).await {
                Err(Error::Unauthorized) => {
                    self.refresh(session).await?;
                    self.page(session, "streams", &cursor).await?
                }
                other => other?,
            };
            rows.extend(
                page.data
                    .into_iter()
                    .filter(|c| !c.id.is_empty() && seen.insert(c.id.clone())),
            );
            let next = page.pagination.cursor.unwrap_or_default();
            if rows.len() >= 20 || next.is_empty() || next == cursor {
                break;
            }
            cursor = next;
        }
        rows.sort_by_key(|c| std::cmp::Reverse(c.viewer_count.unwrap_or(0)));
        rows.truncate(20);
        let ids: Vec<_> = rows.iter().map(|c| c.id.clone()).collect();
        let profiles = self.profiles(session, stop, "id", &ids).await?;
        for channel in &mut rows {
            if let Some(profile) = profiles.get(&channel.id) {
                channel.avatar = profile.profile_image_url.clone();
                channel.name = profile.display_name.clone();
            }
        }
        Ok(rows)
    }

    pub async fn chat_allowed(&self, session: &mut Session) -> Result<bool> {
        self.validate(session).await?;
        self.chat_grant_allowed(session).await
    }

    pub async fn chat_grant_allowed(&self, session: &Session) -> Result<bool> {
        let identity = self.identity(&session.tokens).await?;
        Ok(identity.user_id == session.user
            && crate::oauth::CHAT_SCOPES
                .split_whitespace()
                .all(|scope| identity.scopes.iter().any(|granted| granted == scope)))
    }

    pub async fn authorize(&self, expected: Option<&str>) -> crate::oauth::Result<Session> {
        let grant = crate::oauth::authorize().await?;
        self.accept_grant(grant, expected).await
    }

    async fn accept_grant(
        &self,
        grant: Grant,
        expected: Option<&str>,
    ) -> crate::oauth::Result<Session> {
        let next = self.exchange(grant).await.map_err(|e| e.message())?;
        crate::oauth::verify_grant(
            next.scopes.as_deref().unwrap_or_default(),
            next.user_id(),
            expected,
        )?;
        Ok(next)
    }

    pub async fn chat_broadcaster(&self, session: &mut Session, login: &str) -> Result<String> {
        let users = self
            .profiles(
                session,
                &AtomicBool::new(false),
                "login",
                &[login.to_owned()],
            )
            .await?;
        users
            .into_values()
            .find(|profile| profile.login == login)
            .map(|profile| profile.id)
            .ok_or(Error::Invalid)
    }

    pub async fn chat_profile(&self, session: &mut Session, user: &str) -> Option<Profile> {
        let mut profiles = self
            .profiles(session, &AtomicBool::new(false), "id", &[user.to_owned()])
            .await
            .ok()?;
        profiles.remove(user)
    }

    pub(crate) async fn chat_actor_name(
        &self,
        session: &Session,
    ) -> std::result::Result<String, String> {
        #[derive(Deserialize)]
        struct Users {
            data: Vec<Profile>,
        }

        let response = self
            .chat_request(session, reqwest::Method::GET, "users")
            .query(&[("id", session.user_id())])
            .timeout(Duration::from_secs(6))
            .send_helix()
            .await
            .map_err(|_| "network_error".to_owned())?;
        let status = response.status();
        if !status.is_success() {
            return Err(status.as_u16().to_string());
        }
        let users: Users = response
            .json()
            .await
            .map_err(|_| "invalid_response".to_owned())?;
        users
            .data
            .into_iter()
            .find(|profile| profile.id == session.user_id() && !profile.display_name.is_empty())
            .map(|profile| profile.display_name)
            .ok_or_else(|| "missing_profile".to_owned())
    }

    pub async fn chat_send(
        &self,
        session: &Session,
        broadcaster: &str,
        message: &str,
        parent: Option<&str>,
    ) -> Result<ChatOutcome> {
        #[derive(Deserialize)]
        struct Response {
            data: Vec<ChatOutcome>,
        }
        let mut payload = serde_json::json!({"broadcaster_id": broadcaster, "sender_id": session.user, "message": message});
        if let Some(id) = parent {
            payload["reply_parent_message_id"] = serde_json::json!(id);
        }
        let response = self
            .chat_request(session, reqwest::Method::POST, "chat/messages")
            .json(&payload)
            .timeout(std::time::Duration::from_secs(15))
            .send_helix()
            .await
            .map_err(|_| Error::Network)?;
        if response.status() == StatusCode::REQUEST_TIMEOUT {
            return Err(Error::Network);
        }
        if response.status().is_client_error() {
            let code = match response.status().as_u16() {
                401 | 403 => "permission",
                429 => "rate",
                _ => "rejected",
            };
            let header = |key: &str| {
                response
                    .headers()
                    .get(key)?
                    .to_str()
                    .ok()?
                    .parse::<i64>()
                    .ok()
            };
            let retry_after = if code == "rate" {
                header("retry-after")
                    .or_else(|| {
                        header("ratelimit-reset")?.checked_sub(chrono::Utc::now().timestamp())
                    })
                    .filter(|n| (1..=86400).contains(n))
            } else {
                None
            };
            return Ok(ChatOutcome {
                is_sent: false,
                message_id: None,
                drop_reason: Some(DropReason {
                    code: code.into(),
                    message: None,
                }),
                retry_after,
            });
        }
        let body: Response = decode(Ok(response)).await?;
        body.data.into_iter().next().ok_or(Error::Invalid)
    }

    async fn cheermotes(&self, session: &Session, broadcaster: &str) -> Result<Vec<Cheermote>> {
        #[derive(Deserialize)]
        struct Response {
            data: Vec<Cheermote>,
        }
        let response = self
            .chat_request(session, reqwest::Method::GET, "bits/cheermotes")
            .query(&[("broadcaster_id", broadcaster)])
            .send_helix()
            .await;
        Ok(decode::<Response>(response).await?.data)
    }

    pub async fn chat_emotes(
        &self,
        session: &Session,
        broadcaster: &str,
        require_owner_profiles: bool,
    ) -> Result<Vec<ChatEmote>> {
        #[derive(Deserialize)]
        struct Response {
            data: Vec<ChatEmote>,
            pagination: Pagination,
        }
        let mut names = Vec::new();
        let mut seen = HashSet::new();
        let mut cursor = String::new();
        loop {
            let mut request = self
                .chat_request(session, reqwest::Method::GET, "chat/emotes/user")
                .query(&[
                    ("user_id", session.user.as_str()),
                    ("broadcaster_id", broadcaster),
                ]);
            if !cursor.is_empty() {
                request = request.query(&[("after", cursor.as_str())]);
            }
            let page: Response = decode(request.send_helix().await).await?;
            names.extend(page.data.into_iter().filter(|row| {
                row.id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            }));
            match page.pagination.cursor {
                Some(next) if !next.is_empty() => {
                    if !seen.insert(next.clone()) {
                        return Err(Error::Invalid);
                    }
                    cursor = next;
                }
                _ => break,
            }
        }
        names.sort_unstable_by(|a, b| a.name.cmp(&b.name));

        let mut owners: Vec<_> = names
            .iter()
            .map(|emote| emote.owner_id.as_str())
            .filter(|id| *id != "0" && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            .collect();
        owners.sort_unstable();
        owners.dedup();
        #[derive(Deserialize)]
        struct Users {
            data: Vec<Profile>,
        }
        let mut profiles = HashMap::new();
        for batch in owners.chunks(100) {
            let query: Vec<_> = batch.iter().map(|id| ("id", *id)).collect();
            let response = self
                .chat_request(session, reqwest::Method::GET, "users")
                .query(&query)
                .send_helix()
                .await;
            match decode::<Users>(response).await {
                Ok(users) => profiles.extend(
                    users
                        .data
                        .into_iter()
                        .map(|profile| (profile.id.clone(), profile)),
                ),
                Err(error) if require_owner_profiles => return Err(error),
                Err(_) => {}
            }
        }
        for emote in &mut names {
            emote.hype_series = [
                &emote.owner_id,
                &emote.owner_name,
                &emote.emote_type,
                &emote.emote_set_id,
            ]
            .into_iter()
            .any(|v| hype_alias(v))
                || emote
                    .emote_set
                    .as_str()
                    .or_else(|| emote.emote_set.get("name")?.as_str())
                    .is_some_and(hype_alias)
                || (matches!(emote.owner_id.as_str(), "" | "0")
                    && emote.emote_type == "globals"
                    && emote.name == "TwitchHypeTrain");
            if let Some(profile) = profiles.get(&emote.owner_id) {
                emote.hype_series |=
                    hype_alias(&profile.login) || hype_alias(&profile.display_name);
                emote.owner_name.clone_from(&profile.display_name);
                if trusted_avatar(&profile.profile_image_url) {
                    emote.owner_avatar.clone_from(&profile.profile_image_url);
                }
            }
        }
        names.sort_by_key(|e| !e.hype_series);
        let mut ids = HashSet::new();
        names.retain(|e| ids.insert(e.id.clone()));
        Ok(names)
    }

    pub async fn chat_badges(
        &self,
        session: &Session,
        broadcaster: Option<&str>,
    ) -> Result<std::collections::HashMap<String, String>> {
        #[derive(Deserialize)]
        struct Set {
            set_id: String,
            versions: Vec<Version>,
        }
        #[derive(Deserialize)]
        struct Version {
            id: String,
            image_url_1x: String,
        }
        #[derive(Deserialize)]
        struct Response {
            data: Vec<Set>,
        }
        let method = reqwest::Method::GET;
        let request = match broadcaster {
            Some(id) => self
                .chat_request(session, method, "chat/badges")
                .query(&[("broadcaster_id", id)]),
            None => self.chat_request(session, method, "chat/badges/global"),
        };
        let response: Response = decode(request.send_helix().await).await?;
        Ok(response
            .data
            .into_iter()
            .flat_map(|set| {
                set.versions.into_iter().filter_map(move |version| {
                    let url = url::Url::parse(&version.image_url_1x).ok()?;
                    (url.origin().ascii_serialization() == "https://static-cdn.jtvnw.net")
                        .then(|| (format!("{}/{}", set.set_id, version.id), url.into()))
                })
            })
            .collect())
    }



    pub(crate) fn chat_request(
        &self,
        session: &Session,
        method: reqwest::Method,
        route: &str,
    ) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}/{route}", self.helix))
            .header("Client-Id", CLIENT)
            .bearer_auth(&session.tokens.access_token)
    }

    pub async fn revoke(&self, session: Session) -> bool {
        self.http
            .post(format!("{}/revoke", self.oauth))
            .form(&[
                ("client_id", CLIENT),
                ("token", &session.tokens.access_token),
            ])
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
    }
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
pub struct Cheermote {
    prefix: String,
    tiers: Vec<CheermoteTier>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
struct CheermoteTier {
    min_bits: u32,
    color: String,
    images: HashMap<String, HashMap<String, HashMap<String, String>>>,
}

impl Cheermote {
    pub(crate) fn occurs_in(&self, texts: &[String]) -> bool {
        let prefix = self.prefix.to_ascii_lowercase();
        texts.iter().any(|text| {
            text.match_indices(&prefix).any(|(index, _)| {
                text.as_bytes()
                    .get(index + prefix.len())
                    .is_some_and(u8::is_ascii_digit)
            })
        })
    }
}

type CachedCheermotes = Option<(Instant, Option<Vec<Cheermote>>)>;
type CheermoteEntry = Arc<tokio::sync::Mutex<CachedCheermotes>>;

#[derive(Clone, Default)]
pub struct CheermoteCache(Arc<std::sync::Mutex<HashMap<String, CheermoteEntry>>>);

impl CheermoteCache {
    pub async fn load(
        &self,
        api: &Api,
        session: &Session,
        broadcaster: &str,
    ) -> (Option<Vec<Cheermote>>, Instant) {
        let entry = {
            let mut channels = self.0.lock().unwrap();
            channels.retain(|key, entry| {
                key == broadcaster
                    || Arc::strong_count(entry) > 1
                    || entry.try_lock().is_ok_and(|cached| {
                        cached
                            .as_ref()
                            .is_some_and(|(expiry, _)| *expiry > Instant::now())
                    })
            });
            channels.entry(broadcaster.into()).or_default().clone()
        };
        let mut cached = entry.lock().await;
        if let Some((expiry, data)) = cached
            .as_ref()
            .filter(|(expiry, _)| *expiry > Instant::now())
        {
            return (data.clone(), *expiry);
        }
        let (ttl, data) = match api.cheermotes(session, broadcaster).await {
            Ok(data) => (Duration::from_secs(3600), Some(data)),
            Err(_) => (
                Duration::from_secs(60),
                cached.take().and_then(|(_, data)| data),
            ),
        };
        let expiry = Instant::now() + ttl;
        *cached = Some((expiry, data.clone()));
        (data, expiry)
    }
}




