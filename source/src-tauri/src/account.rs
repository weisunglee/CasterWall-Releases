mod appearance;
mod backup;
mod chats;
pub(crate) mod messages;
pub(crate) mod panes;
mod registry;
mod script;
mod shortcuts;
mod star_reminder;
mod walls;
use crate::app_log::Level;
use crate::{
    chat_history::{self, Layout},
    oauth,
    twitch::{Api, Channels, Discovery, Error},
    vault::{Vault, UNAVAILABLE},
    wall::{Slots, Wall},
};
use appearance::Appearance;
pub(crate) use registry::{OpenPlaces, MAIN};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::{AppHandle, Manager};
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};

thread_local! {
    static VIEW: RefCell<Option<crate::wall_window::WallWebView>> = const { RefCell::new(None) };
}
pub fn attach(view: crate::wall_window::WallWebView) {
    VIEW.with(|slot| slot.replace(Some(view)));
}
#[cfg(windows)]
pub fn chat_environment(
) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment> {
    use wry::WebViewExtWindows;
    VIEW.with_borrow(|view| view.as_ref().map(|view| view.environment()))
}
#[cfg(not(windows))]
pub fn chat_builder() -> Option<wry::WebViewBuilder<'static>> {
    VIEW.with_borrow(|slot| {
        let view = slot.as_ref()?;
        let builder = wry::WebViewBuilder::new().with_incognito(true);
        #[cfg(target_os = "macos")]
        let builder = {
            use wry::{WebViewBuilderExtMacos, WebViewExtMacOS};
            let main = objc2::MainThreadMarker::new()?;
            let config = unsafe {
                let config = objc2_web_kit::WKWebViewConfiguration::new(main);
                config.setWebsiteDataStore(&view.webview().configuration().websiteDataStore());
                config
            };
            builder.with_webview_configuration(config)
        };
        Some(builder)
    })
}
pub fn detach() {
    VIEW.with(|slot| slot.take());
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Command {
    Login,
    Cancel,
    Refresh,
    Logout,
    DataFolder,
    ChooseFolder,
    RestoreWindows,
    FocusMain,
    Settings,
    Wall,
    Sync,
    StarReminderUse,
    StarReminderClose,
    StarReminderOpen,
    StarReminderDisable,
    CheckUpdate,
    InstallUpdate,
    LiveAlertEmitted,
    LiveAlertBaseline,
    LiveAlertDisabled,
    LiveAlertNoTransition,
    LiveAlertInvalidSnapshot,
    PlayerStarted,
    PlayerStalled,
    PlayerQualityAuto,
    PlayerQualityManual,
    WallZoomIn,
    WallZoomOut,
    WallFullscreenOn,
    WallFullscreenOff,
    #[serde(skip)]
    Chat(crate::live_chat::Request),
    #[serde(skip)]
    ClipProfile {
        wall: u8,
        slug: String,
        login: Option<String>,
        broadcaster: Option<String>,
    },
}
impl Command {
    fn diagnostic(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::PlayerStarted => Some(("hls", "session_started")),
            Self::PlayerStalled => Some(("hls", "stalled")),
            Self::PlayerQualityAuto => Some(("hls", "quality_auto")),
            Self::PlayerQualityManual => Some(("hls", "quality_manual")),
            Self::WallZoomIn => Some(("wall", "zoomed_in")),
            Self::WallZoomOut => Some(("wall", "zoomed_out")),
            Self::WallFullscreenOn => Some(("wall", "fullscreen_on")),
            Self::WallFullscreenOff => Some(("wall", "fullscreen_off")),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    key: String,
    command: Command,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChatEnvelope {
    pub key: String,
    pub live_chat: crate::live_chat::Request,
}

fn chat_sender(channel: Option<&str>, page: &str, wall: u8) -> messages::Window {
    use messages::Window;
    match channel {
        Some(_) if page.ends_with("&guest=1") => Window::GuestChat,
        Some(_) => Window::Chat,
        None if wall == MAIN => Window::Main,
        None => Window::Wall,
    }
}

fn chat_may(page: &str, request: &crate::live_chat::Request) -> bool {
    !page.ends_with("&guest=1")
        || matches!(
            request,
            crate::live_chat::Request::Mounted { .. }
                | crate::live_chat::Request::Chatters { .. }
                | crate::live_chat::Request::WallChannel { .. }
        )
        || matches!(request, crate::live_chat::Request::Link { url, .. }
            if url.strip_prefix("https://www.twitch.tv/").is_some_and(crate::chat::valid_login)
                || crate::twitch::clips::clip_link(url)
                || url::Url::parse(url).is_ok_and(|url| url.scheme() == "https"
                    && url.host_str().is_some_and(|host| crate::runtime::frames::link_hosts().contains(host))))
}

fn clip_preview_allowed(guest: bool, sender: messages::Window) -> bool {
    !guest && sender != messages::Window::GuestChat
}



#[derive(Debug, PartialEq, Eq)]
enum WhisperRoute {
    Continue,
    Reject,
    OpenMain(String),
}

fn whisper_route(
    window: messages::Window,
    owner: Option<&str>,
    leaving: bool,
    request: &crate::live_chat::Request,
) -> WhisperRoute {
    use crate::live_chat::Request::*;
    match request {
        OpenWhisper {
            actor,
            recipient,
            text,
        } if !leaving && owner == Some(actor.as_str()) && window != messages::Window::GuestChat => {
            let detail = serde_json::json!({"actor": actor, "recipient": recipient, "text": text});
            WhisperRoute::OpenMain(format!(
                "window.dispatchEvent(new CustomEvent('cw-open-whisper',{{detail:{detail}}}));"
            ))
        }
        OpenWhisper { .. } => WhisperRoute::Reject,
        SendWhisper { .. } | Inbox { .. } | WhisperAvatars { .. }
            if leaving || window != messages::Window::Main =>
        {
            WhisperRoute::Reject
        }
        _ => WhisperRoute::Continue,
    }
}

pub(crate) fn command_script(
    cmd: &crate::live_chat::commands::Command,
    result: Result<crate::live_chat::commands::Access, &'static str>,
) -> String {
    let detail = serde_json::json!({"login":cmd.login,"nonce":cmd.nonce,"access":result.as_ref().ok(),"error":result.err()});
    format!("window.dispatchEvent(new CustomEvent('cw-chat-command',{{detail:{detail}}}));")
}

fn authorized(source: &str, page: &str, key: &str, body: &str) -> Option<Command> {
    use messages::{classify, Name, Window};
    if source != page || classify(Window::Main, key, body) != Some(Name::Command) {
        return None;
    }
    let message: Message = serde_json::from_str(body).ok()?;
    (message.key == key).then_some(message.command)
}

#[derive(Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum FontSize {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ChatPreferences {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    emote_position: Option<[u32; 2]>,
    #[serde(default = "enabled", skip_serializing_if = "is_enabled")]
    timestamps: bool,
    #[serde(default = "enabled", skip_serializing_if = "is_enabled")]
    auto_open_chat: bool,
    #[serde(default)]
    size: FontSize,
    twitch: bool,
    nickname: String,
    message: String,
    font: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    italic: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    favorites: Vec<String>,
}

fn is_enabled(value: &bool) -> bool {
    *value
}

impl Default for ChatPreferences {
    fn default() -> Self {
        Self {
            emote_position: None,
            timestamps: true,
            auto_open_chat: true,
            size: FontSize::Medium,
            twitch: true,
            nickname: "#e9bf65".into(),
            message: "#f5f0e7".into(),
            font: "system".into(),
            bold: false,
            italic: false,
            favorites: Vec::new(),
        }
    }
}

impl ChatPreferences {
    fn log_changes(&self, before: &Self, log: &crate::app_log::AppLog, source: &'static str) {
        let previous = before.diagnostic_settings();
        let current = self.diagnostic_settings();
        let mut keys: Vec<_> = current
            .as_object()
            .unwrap()
            .iter()
            .filter(|(key, value)| key.as_str() != "favorites" && previous[*key] != **value)
            .map(|(key, _)| key.as_str())
            .collect();
        let mut fields = json!({"source":source});
        if before.favorites != self.favorites {
            keys.push("favorites");
            fields["count"] = json!(self.favorites.len());
            if source != "import" {
                for (action, from, to) in [
                    ("added", &self.favorites, &before.favorites),
                    ("removed", &before.favorites, &self.favorites),
                ] {
                    if let Some(id) = from.iter().find(|id| !to.contains(id)) {
                        fields[action] = json!(id);
                    }
                }
            }
        }
        if !keys.is_empty() {
            fields["keys"] = json!(keys.join(","));
            log.fields(Level::Info, "chat_settings", "changed", fields);
        }
    }

    fn reconcile_fonts(mut self) -> Self {
        if crate::fonts::retired(&self.font) {
            self.font = "system".into();
        }
        self.favorites.retain(|id| !crate::fonts::retired(id));
        self
    }

    fn diagnostic_settings(&self) -> Value {
        json!({"timestamps":self.timestamps,"auto_open_chat":self.auto_open_chat,"font_size":self.size,
            "twitch_name_colors":self.twitch,"nickname_color":self.nickname,"message_color":self.message,
            "font":self.font,"bold":self.bold,"italic":self.italic,"favorites":self.favorites.len(),"emote_position":self.emote_position})
    }

    fn valid(&self) -> bool {
        [&self.nickname, &self.message].into_iter().all(|value| {
            value.len() == 7
                && value.starts_with('#')
                && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
        }) && crate::fonts::valid(&self.font)
            && self.favorites.len() <= 100
            && self.favorites.iter().all(|id| crate::fonts::valid(id))
            && self
                .favorites
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                == self.favorites.len()
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum RaidMode {
    #[default]
    Auto,
    Ask,
    Off,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum VolumeFollow {
    #[default]
    Tile,
    Channel,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Theme {
    Slate,
    Fern,
    Paper,
    Cloud,
    Mist,
    #[default]
    #[serde(other)]
    Gold,
}

pub(crate) fn initialize_player(dir: &std::path::Path, existing: bool) -> std::io::Result<()> {
    let file = dir.join(crate::settings::PLAYER);
    match file.symlink_metadata() {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let prefs = if existing {
                PlayerPreferences::legacy()
            } else {
                PlayerPreferences::default()
            };
            crate::settings::write(&file, &prefs)
        }
        Err(error) => Err(error),
    }
}

fn save_player(
    dir: &std::path::Path,
    next: &mut PlayerPreferences,
) -> (PlayerPreferences, std::io::Result<()>) {
    let before = read_player(dir);
    star_reminder::preserve(&before, next);
    next.shortcuts = before.shortcuts.clone();
    next.window_transparency = before.window_transparency;
    let result = crate::settings::write(&dir.join(crate::settings::PLAYER), next);
    (before, result)
}

fn read_player(dir: &std::path::Path) -> PlayerPreferences {
    let file = dir.join(crate::settings::PLAYER);
    let mut player = crate::settings::read::<PlayerPreferences>(&file).unwrap_or_else(|| {
        if file.exists() {
            PlayerPreferences::legacy()
        } else {
            PlayerPreferences::default()
        }
    });
    let chat = crate::settings::read::<ChatPreferences>(&dir.join(crate::settings::CHAT))
        .map(ChatPreferences::reconcile_fonts)
        .filter(ChatPreferences::valid)
        .unwrap_or_default();
    appearance::migrate(&mut player, &chat);
    player
}

pub(crate) fn initial_transparency(dir: &std::path::Path) -> crate::window_opacity::Transparency {
    read_player(dir).window_transparency
}

pub(crate) fn initial_appearance(dir: &std::path::Path) -> (&'static str, Option<String>) {
    use base64::Engine;
    let prefs = read_player(dir);
    let data = prefs
        .appearance
        .filter(|a| a.matches(prefs.theme))
        .and_then(|appearance| serde_json::to_vec(&appearance).ok())
        .map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes));
    (prefs.theme.id(), data)
}

impl Theme {
    fn id(self) -> &'static str {
        match self {
            Theme::Gold => "gold",
            Theme::Slate => "slate",
            Theme::Fern => "fern",
            Theme::Paper => "paper",
            Theme::Cloud => "cloud",
            Theme::Mist => "mist",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct PlayerPreferences {
    #[serde(default)]
    volume_follow: VolumeFollow,
    #[serde(default)]
    audio_follows_selection: bool,
    #[serde(default)]
    enlarge_selected_slot: bool,
    native: bool,
    #[serde(default)]
    debug: bool,
    #[serde(default)]
    raid: RaidMode,
    #[serde(default = "enabled")]
    live_alert: bool,
    #[serde(default = "enabled")]
    live_sound: bool,
    #[serde(default)]
    theme: Theme,
    #[serde(
        default,
        deserialize_with = "appearance::read",
        skip_serializing_if = "Option::is_none"
    )]
    appearance: Option<Appearance>,
    #[serde(
        default,
        deserialize_with = "shortcuts::read",
        skip_serializing_if = "Option::is_none"
    )]
    shortcuts: Option<shortcuts::Shortcuts>,
    #[serde(default, deserialize_with = "crate::window_opacity::read")]
    window_transparency: crate::window_opacity::Transparency,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

impl PlayerPreferences {
    fn legacy() -> Self {
        Self {
            volume_follow: VolumeFollow::default(),
            audio_follows_selection: false,
            ..Self::default()
        }
    }

    fn diagnostic_settings(&self) -> Value {
        json!({"volume_follow":self.volume_follow,"audio_follows_selection":self.audio_follows_selection,
            "enlarge_selected_slot":self.enlarge_selected_slot,
            "player_mode":if self.native {"built_in"} else {"official"},"developer_mode":self.debug,
            "raid_mode":self.raid,"live_alert":self.live_alert,"live_sound":self.live_sound})
    }
}

fn enabled() -> bool {
    true
}

impl Default for PlayerPreferences {
    fn default() -> Self {
        Self {
            native: true,
            debug: false,
            volume_follow: VolumeFollow::Channel,
            audio_follows_selection: true,
            enlarge_selected_slot: false,
            raid: RaidMode::Auto,
            live_alert: true,
            live_sound: true,
            theme: Theme::default(),
            appearance: None,
            shortcuts: None,
            window_transparency: Default::default(),
            other: Default::default(),
        }
    }
}

#[derive(Default)]
struct ChatRestore {
    page_ready: bool,
    account_ready: bool,
    revision: u64,
}

#[derive(Clone, Copy)]
enum ChatReady {
    Page,
    Account,
}

impl ChatRestore {
    fn ready(&mut self, event: ChatReady) -> Option<(u64, bool)> {
        let reopen = !self.page_ready || !self.account_ready;
        match event {
            ChatReady::Page => self.page_ready = true,
            ChatReady::Account => self.account_ready = true,
        }
        if !self.page_ready || !self.account_ready {
            return None;
        }
        self.revision += 1;
        Some((self.revision, reopen))
    }

    fn accepts(&self, revision: u64) -> bool {
        self.current() == Some(revision)
    }

    fn current(&self) -> Option<u64> {
        (self.page_ready && self.account_ready).then_some(self.revision)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum PlaybackReason {
    ManifestLoadError,
    ManifestLoadTimeOut,
    ManifestParsingError,
    ManifestIncompatibleCodecsError,
    LevelLoadError,
    LevelLoadTimeOut,
    LevelParsingError,
    LevelEmptyError,
    PlaylistUnchangedError,
    LevelSwitchError,
    FragLoadError,
    FragLoadTimeOut,
    FragParsingError,
    FragDecryptError,
    KeyLoadError,
    KeyLoadTimeOut,
    BufferAddCodecError,
    BufferIncompatibleCodecsError,
    BufferAppendError,
    BufferAppendingError,
    BufferStalledError,
    BufferNudgeOnStall,
    AttachMediaError,
    MediaSourceRequiresReset,
    InternalException,
    PlayBlocked,
    Unsupported,
    StartupTimeout,
    SubscriberOnly,
    Stalled,
    Ended,
    VideoElement,
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum PlaybackErrorType {
    Local,
    NetworkError,
    MediaError,
    KeySystemError,
    MuxError,
    OtherError,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum PlaybackQuality {
    Auto,
    Manual,
    Focused,
    Native,
    Unavailable,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PlaybackFailure {
    slot: u8,
    reason: PlaybackReason,
    error_type: PlaybackErrorType,
    fatal: bool,
    http_class: u8,
    retry: u8,
    quality: PlaybackQuality,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaybackFailureMessage {
    key: String,
    playback_failure: PlaybackFailure,
}

impl PlaybackFailureMessage {
    fn parse(key: &str, body: &str) -> Option<PlaybackFailure> {
        let message: Self = serde_json::from_str(body).ok()?;
        (message.key == key).then_some(message.playback_failure)
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Playback {
    playing: Slots,
    background_playing: Slots,
    first_playing_slot: Option<u8>,
}

impl Playback {
    fn valid(&self) -> bool {
        self.playing.valid()
            && self.background_playing.valid()
            && self
                .first_playing_slot
                .is_none_or(|slot| (1..=64).contains(&slot))
    }

    fn report(&self, layout: Option<(Vec<String>, usize, bool)>) -> registry::Report {
        registry::Report {
            playing: self.playing.visible_logins(),
            background: self.background_playing.visible_logins(),
            layout,
        }
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WallChangeSource {
    #[default]
    Wall,
    Menu,
    Shortcut,
    Plugin,
    Placement {
        plugin: String,
        position: u8,
    },
    Grow {
        plugin: String,
        position: u8,
        ticket: String,
    },
    Swap {
        ticket: u64,
        ready: Option<bool>,
    },
    Move {
        token: String,
        position: u8,
    },
    OtherWindow,
}

impl WallChangeSource {
    fn name(&self) -> &'static str {
        match self {
            Self::Wall => "wall",
            Self::Menu => "menu",
            Self::Shortcut => "shortcut",
            Self::Swap { .. } | Self::Plugin | Self::Placement { .. } | Self::Grow { .. } => {
                "plugin"
            }
            Self::Move { .. } | Self::OtherWindow => "other_window",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    key: String,
    wall: Option<Wall>,
    #[serde(default)]
    channel_audio: crate::wall::AudioUpdates,
    audio_revision: Option<u32>,
    shortcut_request: Option<u64>,
    #[serde(default)]
    wall_revision: u32,
    #[serde(default)]
    change_source: WallChangeSource,
    visible: Slots,
    patrol: bool,
    #[serde(default)]
    playback: Playback,
}

impl Save {
    fn valid(&self, key: &str) -> bool {
        self.key == key
            && self.wall.as_ref().is_none_or(Wall::valid)
            && (self.channel_audio.is_empty() || self.wall.is_some())
            && (self.channel_audio.is_empty() == self.audio_revision.is_none())
            && crate::wall::valid_audio_updates(&self.channel_audio)
            && self.visible.valid()
            && self.playback.valid()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AudioFocus {
    key: String,
    audio_focus: AudioFocusRequest,
}

#[derive(Deserialize, Debug)]
#[serde(untagged)]
enum AudioFocusRequest {
    Select(Option<u8>),
    Command(AudioFocusCommand),
    Move(AudioFocusMove),
    Patrol(AudioFocusPatrol),
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct AudioFocusCommand {
    command: u8,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct AudioFocusMove {
    from: u8,
    to: u8,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct AudioFocusPatrol {
    patrol: bool,
}

impl AudioFocus {
    fn parse(key: &str, body: &str) -> Option<AudioFocusRequest> {
        let request: Self = serde_json::from_str(body).ok()?;
        let valid = match &request.audio_focus {
            AudioFocusRequest::Select(slot) => slot.is_none_or(|slot| (1..=64).contains(&slot)),
            AudioFocusRequest::Command(request) => (1..=64).contains(&request.command),
            AudioFocusRequest::Patrol(_) => true,
            AudioFocusRequest::Move(movement) => {
                (1..=64).contains(&movement.from) && movement.to <= 64
            }
        };
        (request.key == key && valid).then_some(request.audio_focus)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Playing {
    key: String,
    playback: Playback,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tabs {
    key: String,
    revision: u64,
    tabs: Layout,
    selected: String,
    detached: Vec<String>,
    open: Layout,
}

impl Tabs {
    fn valid(&self, key: &str) -> bool {
        self.key == key
            && self.tabs.valid()
            && self.tabs.detached.is_empty()
            && self.detached.len() + self.tabs.tabs.len() <= crate::eventsub::ROOMS
            && self.open.valid()
            && self.open.selected == self.selected
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChatAction {
    key: String,
    chat: crate::chat::Action,
    login: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct View {
    key: String,
    pin_view: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreferencesEnvelope {
    key: String,
    chat_preferences: Option<ChatPreferences>,
    shortcut_request: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recent {
    key: String,
    recent_emotes: Option<chat_history::Emote>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Player {
    key: String,
    #[serde(deserialize_with = "player_change")]
    player_preferences: PlayerPreferences,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayerPatch {
    key: String,
    player_preferences: SelectionPatch,
    shortcut_request: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
enum SelectionPatch {
    #[serde(rename = "shortcuts")]
    Shortcuts(Value),
    #[serde(rename = "audio_follows_selection")]
    Solo(bool),
    #[serde(rename = "enlarge_selected_slot")]
    Enlarge(bool),
}

impl PlayerPatch {
    fn parse(body: &str, key: &str) -> Option<Self> {
        serde_json::from_str::<Self>(body)
            .ok()
            .filter(|request| request.key == key)
    }
}

fn player_change<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<PlayerPreferences, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let has_appearance = !value["appearance"].is_null();
    let prefs: PlayerPreferences =
        serde_json::from_value(value).map_err(serde::de::Error::custom)?;
    if has_appearance && prefs.appearance.is_none() {
        return Err(serde::de::Error::custom("Invalid appearance"));
    }
    Ok(prefs)
}

#[derive(Clone)]
pub struct Bridge {
    pub(crate) archive: crate::archive::Archive,
    chatters_api: crate::gql::Gql,
    community_badges: Arc<tokio::sync::OnceCell<crate::gql_chatters::RoleBadges>>,
    updates: crate::updates::Service,
    page: String,
    bootstrap: PathBuf,
    cache: PathBuf,
    base: PathBuf,
    dir: Arc<Mutex<PathBuf>>,
    backup: Arc<backup::State>,
    chat_restore: Arc<Mutex<ChatRestore>>,
    detached_chats: Arc<Mutex<std::collections::HashSet<String>>>,
    pub(crate) rooms: Arc<
        Mutex<std::collections::HashMap<String, std::sync::Weak<Mutex<crate::live_chat::Room>>>>,
    >,
    key: String,
    app: AppHandle,
    snapshot: Arc<Mutex<String>>,
    phase: Arc<Mutex<&'static str>>,
    grant_state: Arc<Mutex<String>>,
    diagnostic_wall_settings: Arc<Mutex<std::collections::BTreeMap<u8, Value>>>,
    diagnostic_slots: Arc<Mutex<std::collections::BTreeMap<u8, Vec<String>>>>,
    diagnostic_tabs: Arc<Mutex<std::collections::BTreeMap<u8, String>>>,
    last_player_diagnostic: Arc<Mutex<HashMap<(u8, u8, bool), Instant>>>,
    pub(crate) chat_diagnostics: Arc<crate::eventsub::diagnostics::ChatDiagnostics>,
    diagnostics: Arc<Mutex<std::collections::VecDeque<(&'static str, String)>>>,
    diagnostic_changed: tokio::sync::watch::Sender<()>,
    diagnostic_write_paused: Arc<Mutex<bool>>,
    window_actions: mpsc::UnboundedSender<(crate::chat::Action, String)>,
    send: mpsc::Sender<Command>,
    logout: mpsc::UnboundedSender<()>,
    logout_requested: Arc<AtomicBool>,
    vault: Arc<Mutex<Option<Arc<Vault>>>>,
    raid_mode: watch::Sender<RaidMode>,
    saved_walls: Arc<Mutex<crate::wall::SavedWalls>>,
    wall_writes: Arc<Mutex<()>>,
    visible: tokio::sync::watch::Sender<Vec<String>>,
    playing: tokio::sync::watch::Sender<Vec<String>>,
    scenes: watch::Sender<crate::runtime::Scene>,
    walls: Arc<Mutex<registry::Registry>>,
    titles: Arc<Mutex<String>>,
    user: tokio::sync::watch::Sender<Option<String>>,
    guest: Arc<Mutex<crate::guest::Guest>>,
    pub(crate) raid_watch: crate::raid_watch::Hub,
    pub(crate) pin_hub: crate::live_chat::viewer_pins::Hub,
    pin_views: Arc<Mutex<std::collections::HashMap<String, String>>>,
    search: Arc<Mutex<crate::twitch::search::Search>>,
    profiles: Arc<Mutex<std::collections::HashMap<String, crate::twitch::Profile>>>,
    hub: Arc<crate::playback::Hub>,
}

struct Commands {
    normal: mpsc::Receiver<Command>,
    logout: mpsc::UnboundedReceiver<()>,
}

enum RefreshWork<T> {
    Finished(T),
    Logout,
    Closed,
}

impl Commands {
    async fn recv(&mut self) -> Option<Command> {
        tokio::select! {
            biased;
            Some(()) = self.logout.recv() => Some(Command::Logout),
            command = self.normal.recv() => command,
        }
    }

    async fn recv_with_clip_profiles(
        &mut self,
        profiles: &mut tokio::task::JoinSet<()>,
    ) -> Option<Command> {
        loop {
            tokio::select! {
                command = self.recv() => return command,
                _ = profiles.join_next(), if !profiles.is_empty() => {}
            }
        }
    }

    async fn during_refresh<T>(
        &mut self,
        pending: &mut std::collections::VecDeque<Command>,
        work: impl std::future::Future<Output = T>,
        on_cancel: impl Fn(),
    ) -> RefreshWork<T> {
        use crate::live_chat::Request::{Cancel, Grant, Upgrade};
        tokio::pin!(work);
        loop {
            tokio::select! {
                cmd = self.recv() => match cmd {
                    Some(Command::Logout) => return RefreshWork::Logout,
                    Some(Command::Chat(Cancel)) => {
                        pending.retain(|request| !matches!(request, Command::Chat(Upgrade {} | Grant(_))));
                        on_cancel();
                    }
                    Some(command @ (Command::Chat(_) | Command::ClipProfile { .. })) => pending.push_back(command),
                    None => return RefreshWork::Closed,
                    _ => {}
                },
                result = &mut work => return RefreshWork::Finished(result),
            }
        }
    }
}

fn settings_message(source: &str, page: &str, key: &str, body: &str) -> Option<serde_json::Value> {
    use messages::{classify, message, Name, Window};
    if source != format!("{page}?settings") {
        return None;
    }
    let name = classify(Window::Settings, key, body)?;
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    if (name != Name::Opacity && value.as_object()?.len() != 2) || value["key"] != key {
        return None;
    }
    let allowed = message(Name::Command).only(Window::Settings)?;
    (name != Name::Command
        || value["command"]
            .as_str()
            .is_some_and(|command| allowed.contains(&command)))
    .then_some(value)
}

impl Bridge {
    pub fn start(
        app: &AppHandle,
        page: String,
        bootstrap: PathBuf,
        paths: &crate::storage::Paths,
        cache: PathBuf,
        hub: Arc<crate::playback::Hub>,
    ) -> Self {
        let (send, normal) = mpsc::channel(128);
        let (logout, urgent) = mpsc::unbounded_channel();
        let receive = Commands {
            normal,
            logout: urgent,
        };
        let dir = paths.shared.clone();
        let location = paths.root.clone();
        let preferences = read_player(&location);
        let _ = crate::wall::recover_swap(&location);
        let wall = Wall::read(&location);
        let current_slots = wall.as_ref().map(Wall::slots).unwrap_or_default();
        let (visible, watch_wall) = watch::channel(current_slots.visible_logins());
        let mut scene = crate::runtime::Scene::default();
        scene.layout(current_slots.visible_logins(), false);
        scene.size(current_slots.len());
        scene.places(
            MAIN,
            current_slots.sequence(),
            &wall.as_ref().map(|w| w.locks.clone()).unwrap_or_default(),
        );
        let playing = watch::Sender::new(Vec::new());
        let user = watch::Sender::new(None);
        let (diagnostic_changed, mut changes) = tokio::sync::watch::channel(());
        let (window_actions, mut actions) = mpsc::unbounded_channel();
        let bridge = Self {
            archive: crate::archive::Archive::open(paths),
            chatters_api: crate::gql::Gql::new(Default::default()),
            community_badges: Default::default(),
            updates: Default::default(),
            diagnostic_changed,
            window_actions,
            raid_mode: watch::channel(preferences.raid).0,
            saved_walls: Default::default(),
            wall_writes: Default::default(),
            visible,
            walls: Arc::new(Mutex::new({
                let mut registry = registry::Registry::new(
                    scene.clone(),
                    crate::wall::pending_open(&location)
                        .map(registry::OpenFile::Places)
                        .or_else(|| {
                            crate::settings::read(&location.join(crate::settings::OPEN_WALLS))
                        }),
                );
                registry.channel_locks(MAIN, wall.as_ref(), &current_slots, false);
                registry.validate_audio_focus(&location, wall.as_ref());
                registry
            })),
            titles: Default::default(),
            scenes: watch::Sender::new(scene),
            playing,
            user,
            guest: Default::default(),
            raid_watch: crate::raid_watch::Hub::start(preferences.native),
            pin_hub: crate::live_chat::viewer_pins::Hub::start(),
            pin_views: Default::default(),
            search: Default::default(),
            profiles: Default::default(),
            hub,
            app: app.clone(),
            page,
            bootstrap: bootstrap.clone(),
            cache,
            base: dir.clone(),
            dir: Arc::new(Mutex::new(location.clone())),
            backup: Default::default(),
            chat_restore: Default::default(),
            detached_chats: Default::default(),
            rooms: Default::default(),
            key: oauth::random().expect("account capability"),
            snapshot: Default::default(),
            phase: Default::default(),
            grant_state: Default::default(),
            diagnostic_wall_settings: Arc::new(Mutex::new(
                wall.as_ref()
                    .map(|wall| (MAIN, wall.diagnostic_settings()))
                    .into_iter()
                    .collect(),
            )),
            diagnostic_slots: Default::default(),
            diagnostic_tabs: Default::default(),
            last_player_diagnostic: Default::default(),
            chat_diagnostics: Arc::new(crate::eventsub::diagnostics::ChatDiagnostics::new(
                crate::app_log::AppLog::start(location.clone(), preferences.debug),
            )),
            diagnostics: Default::default(),
            diagnostic_write_paused: Default::default(),
            send,
            logout,
            logout_requested: Default::default(),
            vault: Default::default(),
        };
        let log = &bridge.chat_diagnostics.log;
        log.register();
        let (layout, streams, presets) = wall.as_ref().map(Wall::summary).unwrap_or((0, 0, 0));
        let chat = crate::settings::read::<ChatPreferences>(&location.join(crate::settings::CHAT))
            .map(ChatPreferences::reconcile_fonts)
            .filter(ChatPreferences::valid)
            .unwrap_or_default();
        log.fields(Level::Info, "app", "started", json!({
            "version":env!("CARGO_PKG_VERSION"),
            "build":if cfg!(debug_assertions) {"debug"} else {"release"},
            "webview_version":wry::webview_version().ok().filter(|value| !value.is_empty() && value.len() <= 32 &&
                value.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.')),
            "locale":crate::locale::current().tag(),
            "data_folder":crate::app_log::folder_label(&location, &bootstrap),
            "os":std::env::consts::OS,
            "architecture":std::env::consts::ARCH,
            "signed_in":false,"layout_slots":layout,"restored_streams":streams,"restored_presets":presets,
            "saved_wall_count":crate::wall::Walls::read(&location).len() + 1,
            "settings":{"player":preferences.diagnostic_settings(),"chat":chat.diagnostic_settings(),
                "wall":wall.as_ref().map(Wall::diagnostic_settings)},
        }));
        let windows = bridge.clone();
        tauri::async_runtime::spawn(async move {
            while let Some((action, login)) = actions.recv().await {
                let ui = windows.clone();
                let _ = windows.app.run_on_main_thread(move || {
                    if let Err(error) = crate::chat::apply(&ui.app, &ui, &ui.page, action, &login) {
                        ui.chat_result(&login, Some(error), false);
                    }
                });
            }
        });
        let raids = bridge.clone();
        tauri::async_runtime::spawn(async move {
            let mut ticks = tokio::time::interval(std::time::Duration::from_millis(250));
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticks.tick().await;
                if raids.registry(|walls| walls.has_raid_prompts()) {
                    let ui = raids.clone();
                    let _ = raids
                        .app
                        .run_on_main_thread(move || ui.place_raid_prompts());
                }
            }
        });
        crate::runtime::start(&bridge);
        let journal = bridge.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let data = journal.diagnostic_data();
                let path = journal.base.join("window-diagnostics.json");
                let paused = journal.diagnostic_write_paused.clone();
                let _ = tauri::async_runtime::spawn_blocking(move || -> std::io::Result<()> {
                    let paused = paused.lock().unwrap();
                    if *paused {
                        return Ok(());
                    }
                    use std::io::Write;
                    let dir = path.parent().unwrap();
                    std::fs::create_dir_all(dir)?;
                    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
                    tmp.write_all(data.as_bytes())?;
                    tmp.persist(path)?;
                    Ok(())
                })
                .await;
                if changes.changed().await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        });
        tauri::async_runtime::spawn(run(bridge.clone(), bootstrap, receive, watch_wall));
        bridge
    }
    pub(crate) fn vault(&self) -> Option<Arc<Vault>> {
        self.vault.lock().unwrap().clone()
    }
    pub(crate) fn app(&self) -> &AppHandle {
        &self.app
    }
    pub(crate) fn base(&self) -> &std::path::Path {
        &self.base
    }
    pub(crate) fn default_dir(&self) -> &std::path::Path {
        &self.bootstrap
    }
    pub(crate) fn location(&self) -> PathBuf {
        self.dir.lock().unwrap().clone()
    }
    pub(crate) fn user(&self) -> watch::Receiver<Option<String>> {
        self.user.subscribe()
    }
    pub(crate) fn scenes(&self) -> watch::Receiver<crate::runtime::Scene> {
        self.scenes.subscribe()
    }
    pub(crate) fn diagnostic(&self, phase: &'static str, code: impl Into<String>) {
        let mut entries = self.diagnostics.lock().unwrap();
        let code = code.into();
        if matches!(phase, "subscription" | "chat_snapshot" | "chat_ipc")
            && entries
                .iter()
                .rev()
                .find(|(p, _)| *p == phase)
                .is_some_and(|(_, previous)| *previous == code)
        {
            return;
        }
        if entries.len() == 128 {
            entries.pop_front();
        }
        use crate::app_log::Level;
        let safe = match code.as_str() {
            "requested" => "requested",
            "native_created" => "native_created",
            "navigation_requested" => "navigation_requested",
            "controller_registered" => "controller_registered",
            "main_closing" => "main_closing",
            "finished" => "finished",
            "started" => "started",
            "queue_full" => "queue_full",
            "rejected" => "rejected",
            "startup_timeout" => "startup_timeout",
            "native_create_failed" => "native_create_failed",
            _ => "state_changed",
        };
        if matches!(
            phase,
            "chat_window" | "wall_window" | "chat_route" | "wall_ipc"
        ) || safe == "queue_full"
        {
            self.chat_diagnostics.log.event(
                if matches!(
                    safe,
                    "startup_timeout" | "native_create_failed" | "rejected" | "queue_full"
                ) {
                    Level::Warn
                } else {
                    Level::Info
                },
                phase,
                safe,
                None,
            );
        }
        entries.push_back((phase, code));
        self.diagnostic_changed.send_replace(());
    }

    #[cfg(not(windows))]
    pub(crate) fn chat_webview_error(&self, stage: &'static str, error: &wry::Error) {
        self.diagnostic("chat_window", stage);
        let code = match error {
            wry::Error::InitScriptError => "initialization_script",
            wry::Error::NotMainThread => "wrong_thread",
            wry::Error::WindowHandleError(_) | wry::Error::UnsupportedWindowHandle => {
                "window_handle"
            }
            wry::Error::Io(error) => {
                if let Some(code) = error.raw_os_error() {
                    self.diagnostic("chat_os_error", code.to_string());
                }
                "io"
            }
            _ => "other",
        };
        self.diagnostic("chat_webview_error", code);
    }

    fn grant_state(&self, scopes: Option<&[String]>, pending: bool) {
        let detail = serde_json::json!({"missing": scopes.is_some_and(|s| !oauth::grant_complete(s)), "pending":pending});
        let script =
            format!("window.dispatchEvent(new CustomEvent('cw-oauth',{{detail:{detail}}}));");
        *self.grant_state.lock().unwrap() = script.clone();
        self.broadcast_chat(script);
    }

    fn replay_grant(&self) {
        let script = self.grant_state.lock().unwrap().clone();
        if !script.is_empty() {
            self.broadcast_chat(script);
        }
    }

    fn patch_player(&self, patch: PlayerPatch, wall: u8, origin: &'static str) {
        let Some(dir) = self.writable_dir() else {
            return;
        };
        let mut next = read_player(&dir);
        let before = next.diagnostic_settings();
        match patch.player_preferences {
            SelectionPatch::Shortcuts(value) => {
                let Some(shortcuts) = shortcuts::Shortcuts::parse(value) else {
                    return;
                };
                next.shortcuts = Some(shortcuts);
            }
            SelectionPatch::Solo(enabled) => next.audio_follows_selection = enabled,
            SelectionPatch::Enlarge(enabled) => next.enlarge_selected_slot = enabled,
        }
        let written = crate::settings::write(&dir.join(crate::settings::PLAYER), &next);
        if written.is_err() {
            next = read_player(&dir);
        }
        drop(dir);
        if written.is_err() {
            self.diagnostic("settings", "player_write_failed");
            self.preferences_script("window.dispatchEvent(new Event('cw-settings-error'))".into());
        }
        if written.is_ok() {
            self.chat_diagnostics.log.changes(
                "player_settings",
                origin,
                before,
                next.diagnostic_settings(),
            );
        }
        self.publish_player(&next);
        if written.is_ok() {
            self.shortcut_saved(wall, patch.shortcut_request);
        }
    }

    fn publish_player(&self, next: &PlayerPreferences) {
        let prefs = serde_json::to_string(next).unwrap();
        let script = format!(
            "window.dispatchEvent(new CustomEvent('cw-player-preferences',{{detail:{prefs}}}))"
        );
        self.broadcast_chat(script.clone());
        self.preferences_script(script);
    }

    pub(crate) fn broadcast_chat(&self, js: String) {
        self.script(js.clone());
        let _ = self.app.run_on_main_thread(move || {
            crate::chat::broadcast(&js);
            crate::wall_window::broadcast(&js);
        });
    }

    pub(crate) fn session(&self) -> registry::Session {
        registry::session(
            *self.phase.lock().unwrap(),
            self.user.borrow().as_deref(),
            self.logout_requested.load(Ordering::Acquire),
        )
    }

    pub(crate) fn guest_mode(&self) -> bool {
        self.session().guest
    }

    pub(crate) fn pin_visible(&self, login: &str) -> bool {
        self.pin_views
            .lock()
            .unwrap()
            .values()
            .any(|name| name == login)
    }

    fn guest_request(&self, key: &str, request: crate::guest::Request, window: &str) {
        if self.backup.writes_blocked() {
            return;
        }
        let mut guest = self.guest.lock().unwrap();
        if request.key != key || !self.guest_mode() {
            return;
        }
        let ui = self.clone();
        let dir = self.dir.lock().unwrap().clone();
        let target = window.to_owned();
        let views = self.pin_views.clone();
        let label = target.clone();
        let login = request.login().to_owned();
        let key = key.to_owned();
        guest.start(
            request,
            &dir,
            self.archive.clone(),
            window,
            crate::guest::PublicChatFeeds {
                pins: self.pin_hub.clone(),
                raids: self.raid_watch.clone(),
                visible: Box::new(move || views.lock().unwrap().get(&label) == Some(&login)),
            },
            move |detail| {
                if !ui.guest_mode() {
                    return;
                }
                let js = format!(
                    "window.dispatchEvent(new CustomEvent('cw-guest',{{detail:{detail}}}))"
                );
                if target.is_empty() {
                    ui.script(js);
                } else if let Some(wall) = crate::wall_window::number(&target) {
                    ui.wall_script(wall, js);
                } else {
                    let login = target.clone();
                    let key = key.clone();
                    let _ = ui.app.run_on_main_thread(move || {
                        if crate::chat::stage(&login, &key).is_some() {
                            crate::chat::evaluate(&login, &js);
                        }
                    });
                }
            },
        );
    }

    pub(crate) fn forget_window(&self, login: &str) {
        self.pin_views.lock().unwrap().remove(login);
        self.guest.lock().unwrap().close_window(login);
    }

    pub(crate) fn render_chat(&self, login: &str) -> bool {
        self.registry(|walls| walls.chat_rendered(login))
            || self.detached_chats.lock().unwrap().contains(login)
    }

    pub(crate) fn chat_state(&self, login: &str, room: &crate::live_chat::Room) {
        if self.logout_requested.load(Ordering::Acquire) {
            return;
        }
        self.chat_diagnostics.room(login, room.phase);
        self.diagnostic("subscription", room.phase);
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let login_json = serde_json::to_string(login).unwrap();
        #[derive(serde::Serialize)]
        struct Snapshot<'a> {
            #[serde(flatten)]
            room: &'a crate::live_chat::Room,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            cheermotes: Vec<&'a crate::twitch::Cheermote>,
            #[serde(skip_serializing_if = "Option::is_none")]
            community: Option<&'a crate::live_chat::CommunityMembers>,
        }
        let room = serde_json::to_string(&Snapshot {
            room,
            cheermotes: room.used_cheermotes(),
            community: room.community_profiles.active(),
        })
        .unwrap();
        let js = format!("window.dispatchEvent(new CustomEvent('cw-live-chat',{{detail:{{sequence:{sequence}, login:{login_json}, room:{room}}}}}));");
        self.chat_script(login, js.clone());
        let login = login.to_owned();
        let ui = self.clone();
        let _ = self.app.run_on_main_thread(move || {
            if crate::chat::detached(&login) {
                let result = crate::chat::evaluate(&login, &js);
                ui.diagnostic(
                    "chat_snapshot",
                    if result {
                        "submitted"
                    } else {
                        "evaluation_failed"
                    },
                );
            }
        });
    }

    fn whisper_result(&self, nonce: &str, result: Result<(), &'static str>) {
        if !self.logout_requested.load(Ordering::Acquire) {
            let detail =
                serde_json::json!({"nonce": nonce, "error": result.err().map(crate::locale::tr)});
            self.script(format!(
                "window.dispatchEvent(new CustomEvent('cw-whisper-result',{{detail:{detail}}}));"
            ));
        }
    }

    fn command_result(
        &self,
        cmd: &crate::live_chat::commands::Command,
        result: Result<crate::live_chat::commands::Access, &'static str>,
    ) {
        if self.logout_requested.load(Ordering::Acquire)
            || cmd.epoch.load(Ordering::Acquire) != cmd.generation
        {
            return;
        }
        let js = command_script(cmd, result.map_err(crate::locale::tr));
        if cmd.detached {
            let login = cmd.login.clone();
            let epoch = cmd.epoch.clone();
            let generation = cmd.generation;
            let _ = self.app.run_on_main_thread(move || {
                if epoch.load(Ordering::Acquire) == generation {
                    crate::chat::evaluate(&login, &js);
                }
            });
        } else {
            self.chat_script(&cmd.login, js)
        }
    }

    pub(crate) fn chat_request(
        &self,
        source: &str,
        page: &str,
        key: &str,
        body: &str,
        channel: Option<&str>,
        wall: u8,
    ) -> bool {
        let origin = if channel.is_some() {
            "detached_chat"
        } else if wall == MAIN {
            "main_window"
        } else {
            "secondary_wall"
        };
        self.chat_request_from((source, page, key), body, channel, wall, origin)
    }

    fn chat_request_from(
        &self,
        (source, page, key): (&str, &str, &str),
        body: &str,
        channel: Option<&str>,
        wall: u8,
        origin: &'static str,
    ) -> bool {
        if self.backup.writes_blocked()
            || source != page
            || channel.is_some_and(|login| crate::chat::stage(login, key).is_none())
        {
            return false;
        }
        use messages::Name;
        let Some(name) = messages::classify(chat_sender(channel, page, wall), key, body) else {
            return false;
        };
        let parsed = |wanted: Name| (name == wanted).then_some(body);
        if name == Name::Opacity {
            return channel
                .zip(crate::window_opacity::Request::parse(key, body))
                .and_then(|(login, request)| {
                    crate::chat::change_opacity(&self.app, login, key, request)
                })
                .is_some();
        }
        if let Some(Ok(view)) = parsed(Name::PinView).map(serde_json::from_str::<View>) {
            let login = view.pin_view;
            if view.key == key
                && (login.is_empty()
                    || crate::chat::valid_login(&login)
                        && channel.is_none_or(|target| target == login))
            {
                let previous = self.pin_views.lock().unwrap().insert(
                    channel.map_or_else(|| walls::view(wall), str::to_owned),
                    login.clone(),
                );
                if let Some(previous) =
                    previous.filter(|s| !s.is_empty() && *s != login && !self.pin_visible(s))
                {
                    if let Some(room) = self
                        .rooms
                        .lock()
                        .unwrap()
                        .get(&previous)
                        .and_then(std::sync::Weak::upgrade)
                    {
                        room.lock().unwrap().refresh_pin();
                    }
                }
            }
            return true;
        }
        if let Some(login) = channel.filter(|_| page.ends_with("&guest=1")) {
            if !self.guest_mode() {
                return false;
            }
            if let Some(Ok(request)) =
                parsed(Name::Guest).map(serde_json::from_str::<crate::guest::Request>)
            {
                self.guest_request(key, request, login);
                return true;
            }
        }
        if let Some(ids) = parsed(Name::ChatSources)
            .and_then(|body| crate::twitch::search::sources::Request::parse(key, body))
        {
            let ui = self.clone();
            self.search.lock().unwrap().sources(ids, move |rows| {
                ui.broadcast_chat(format!(
                    "window.dispatchEvent(new CustomEvent('cw-chat-sources',{{detail:{rows}}}));"
                ));
            });
            return true;
        }
        if let Some(request) =
            parsed(Name::Pin).and_then(|body| crate::window_pin::parse(key, body))
        {
            let label = channel.map_or_else(|| "main".to_owned(), |login| format!("chat-{login}"));
            let reply = request.apply(self.app.get_window(&label));
            if let Some(login) = channel {
                crate::chat::evaluate(login, &reply);
            } else {
                self.script(reply);
            }
            return true;
        }
        if let Some(Ok(request)) =
            parsed(Name::ChatPreferences).map(serde_json::from_str::<PreferencesEnvelope>)
        {
            if request.key == key
                && serde_json::from_str::<serde_json::Value>(body)
                    .is_ok_and(|value| value.get("chat_preferences").is_some())
            {
                let Some(dir) = self.writable_dir() else {
                    return true;
                };
                let file = dir.join(crate::settings::CHAT);
                let mut saved = false;
                if let Some(prefs) = request.chat_preferences.filter(ChatPreferences::valid) {
                    let before = crate::settings::read::<ChatPreferences>(&file)
                        .map(ChatPreferences::reconcile_fonts)
                        .filter(ChatPreferences::valid)
                        .unwrap_or_default();
                    if crate::settings::write(&file, &prefs).is_err() {
                        self.preferences_script(
                            "window.dispatchEvent(new Event('cw-settings-error'))".into(),
                        );
                    } else {
                        prefs.log_changes(&before, &self.chat_diagnostics.log, origin);
                        saved = true;
                    }
                }
                let prefs = crate::settings::read::<ChatPreferences>(&file)
                    .map(ChatPreferences::reconcile_fonts)
                    .filter(ChatPreferences::valid)
                    .unwrap_or_default();
                let prefs = serde_json::to_string(&prefs).unwrap();
                self.preferences_script(format!("window.dispatchEvent(new CustomEvent('cw-chat-preferences',{{detail:{prefs}}}));"));
                self.broadcast_chat(format!("window.dispatchEvent(new CustomEvent('cw-chat-preferences',{{detail:{prefs}}}));"));
                if saved
                    && matches!(
                        chat_sender(channel, page, wall),
                        messages::Window::Main | messages::Window::Wall
                    )
                {
                    self.shortcut_saved(wall, request.shortcut_request);
                }
                return true;
            }
        }
        if let Some(Ok(recent)) = parsed(Name::RecentEmotes).map(serde_json::from_str::<Recent>) {
            if recent.key == key
                && serde_json::from_str::<serde_json::Value>(body)
                    .is_ok_and(|v| v.get("recent_emotes").is_some())
            {
                let Some(user) = self.user.borrow().clone() else {
                    return true;
                };
                if self.logout_requested.load(Ordering::Acquire) {
                    return true;
                }
                let list = {
                    let dir = self.dir.lock().unwrap();
                    chat_history::recent(
                        &dir.join(crate::settings::RECENT),
                        &user,
                        recent.recent_emotes,
                    )
                };
                if let Ok(list) = list {
                    let list = serde_json::to_string(&list).unwrap();
                    self.broadcast_chat(format!("window.dispatchEvent(new CustomEvent('cw-recent-emotes',{{detail:{list}}}));"));
                } else {
                    self.diagnostic("settings", "recent_write_failed");
                }
                return true;
            }
        }
        if name != Name::LiveChat {
            return false;
        }
        let Ok(mut request) = serde_json::from_str::<ChatEnvelope>(body) else {
            return false;
        };
        use crate::live_chat::Request::*;
        let target = match &request.live_chat {
            Open { login }
            | RefreshEmotes { login }
            | Chatters { login, .. }
            | RetryHandshake { login }
            | Close { login }
            | Twitch { login, .. }
            | Link { login, .. }
            | Clips { login, .. }
            | Return { login }
            | StreamRemoved { login, .. }
            | WallChannel { login, .. }
            | Mounted { login }
            | Draft { login, .. }
            | Anchor { login, .. }
            | Conversation { login, .. }
            | Profile { login, .. }
            | Discard { login } => Some(login.as_str()),
            Send(post) => Some(post.login.as_str()),
            Slash(cmd) | Reply(cmd) => Some(cmd.login.as_str()),
            Grant(grant) => Some(grant.login.as_str()),
            About {}
            | Inbox { .. }
            | WhisperAvatars { .. }
            | OpenWhisper { .. }
            | SendWhisper { .. }
            | Upgrade {}
            | Cancel => None,
        };
        if request.key == key
            && request.live_chat.valid()
            && !matches!(&request.live_chat, Close { login } if channel.is_none() && crate::chat::detached(login))
            && channel.is_none_or(|channel| target.is_none_or(|target| target == channel))
        {
            if channel.is_none()
                && matches!(
                    &request.live_chat,
                    Open { .. } | Close { .. } | Discard { .. } | Draft { .. } | Anchor { .. }
                )
                && target.is_some_and(|login| self.chat_elsewhere(wall, login))
            {
                return true;
            }
            if !chat_may(page, &request.live_chat) {
                return false;
            }
            let owner = if matches!(&request.live_chat, OpenWhisper { .. }) {
                self.session().owner
            } else {
                None
            };
            match whisper_route(
                chat_sender(channel, page, wall),
                owner.as_deref(),
                self.logout_requested.load(Ordering::Acquire),
                &request.live_chat,
            ) {
                WhisperRoute::Reject => return false,
                WhisperRoute::OpenMain(script) => {
                    let app = self.app.clone();
                    let _ = self.app.run_on_main_thread(move || {
                        if let Some(window) = app.get_window("main") {
                            let _ = window.show();
                            let _ = window.unminimize();
                            let _ = window.set_focus();
                        }
                    });
                    self.script(script);
                    return true;
                }
                WhisperRoute::Continue => {}
            }
            if let Chatters { login, nonce } = request.live_chat {
                let ui = self.clone();
                let detached = channel.is_some();
                let guest = page.ends_with("&guest=1") || self.session().owner.is_none();
                let room_lookup = if guest {
                    None
                } else {
                    self.rooms
                        .lock()
                        .unwrap()
                        .get(&login)
                        .cloned()
                        .and_then(|room| {
                            let request =
                                room.upgrade()?.lock().unwrap().community_profiles.request();
                            Some((room, request))
                        })
                };
                tauri::async_runtime::spawn(async move {
                    let (list, badges) = tokio::join!(ui.chatters_api.chatters(&login), async {
                        if !guest {
                            return None;
                        }
                        ui.community_badges
                            .get_or_try_init(|| ui.chatters_api.community_badges())
                            .await
                            .ok()
                    });
                    if let Some(log) = crate::app_log::active() {
                        crate::gql_chatters::log_outcome(log, &list);
                    }
                    let dispatch = |detail: serde_json::Value| {
                        let js = format!(
                            "window.dispatchEvent(new CustomEvent('cw-chatters',{{detail:{detail}}}))"
                        );
                        if detached {
                            let login = login.clone();
                            let _ = ui.app.run_on_main_thread(move || {
                                crate::chat::evaluate(&login, &js);
                            });
                        } else {
                            ui.wall_script(wall, js);
                        }
                    };
                    dispatch(
                        serde_json::json!({"nonce":nonce,"list":list.as_ref().ok(),"badges":badges}),
                    );
                    if let Ok(list) = list {
                        let profiles = ui.chatters_api.chatter_profiles(&list).await;
                        if let Some((room, request)) = room_lookup {
                            if let Some(room) = room.upgrade() {
                                let mut state = room.lock().unwrap();
                                let (ids, protected) = list.profile_members(&profiles);
                                if state.community_profiles.replace(
                                    request,
                                    ids.into_iter(),
                                    protected,
                                ) {
                                    ui.chat_state(&login, &state);
                                }
                            }
                        }
                        dispatch(serde_json::json!({"nonce":nonce,"profiles":profiles}));
                    }
                });
                return true;
            }
            if let RetryHandshake { login } = &request.live_chat {
                if self.render_chat(login) {
                    self.chat_diagnostics.retry_connection();
                }
                return true;
            }

            if let About {} = request.live_chat {
                self.open_settings(true);
                return true;
            }
            if let Twitch {
                login,
                page: crate::live_chat::TwitchPage::Chat,
            } = &request.live_chat
            {
                if self.logout_requested.load(Ordering::Acquire)
                    || channel.is_none() && self.chat_hidden(wall, login)
                {
                    return true;
                }
                let ui = self.clone();
                let login = login.clone();
                tauri::async_runtime::spawn(async move {
                    let app = ui.app.clone();
                    let _ = app.run_on_main_thread(move || {
                        if !ui.logout_requested.load(Ordering::Acquire)
                            && crate::twitch_window::open(&ui.app, &login).is_err()
                        {
                            let detail = serde_json::json!({"login":login,"error":crate::locale::tr("Could not open Twitch. Use the system browser instead.")});
                            ui.broadcast_chat(format!("window.dispatchEvent(new CustomEvent('cw-chat-link-error',{{detail:{detail}}}));"));
                        }
                    });
                });
                return true;
            }
            if let Link {
                login,
                url,
                play_clip: true,
                preview,
                ..
            } = &request.live_chat
            {
                if let Some(slug) = crate::twitch::clips::clip_slug(url) {
                    let wall = if channel.is_some() {
                        self.chat_wall(login)
                    } else {
                        wall
                    };
                    let preview = preview.as_ref().filter(|_| {
                        clip_preview_allowed(self.guest_mode(), chat_sender(channel, page, wall))
                    });
                    let detail = json!({"slug":slug,"login":login,"url":url,"preview":preview});
                    self.wall_script(wall, format!("window.dispatchEvent(new CustomEvent('cw-wall-clip',{{detail:{detail}}}));"));
                    if !self.guest_mode() {
                        let login = crate::twitch::clips::clip_channel(url);
                        let broadcaster =
                            preview.and_then(|preview| preview.broadcaster_id.clone());
                        let _ = self.send.try_send(Command::ClipProfile {
                            wall,
                            slug,
                            login,
                            broadcaster,
                        });
                    }
                    return true;
                }
            }
            if let Link {
                login,
                url,
                play_frame: true,
                ..
            } = &request.live_chat
            {
                if crate::runtime::frames::accepts_link(url) {
                    let wall = if channel.is_some() {
                        self.chat_wall(login)
                    } else {
                        wall
                    };
                    let detail = json!({"login":login,"url":url});
                    self.wall_script(wall, format!("window.dispatchEvent(new CustomEvent('cw-wall-frame-link',{{detail:{detail}}}));"));
                    return true;
                }
            }
            let external = match &request.live_chat {
                Twitch { login, page } => Some((login, page.url(login))),
                Link { login, url, .. } => Some((login, url.clone())),
                _ => None,
            };
            if let Some((login, url)) = external {
                if let Err(error) = oauth::open_browser(&url) {
                    let detail = serde_json::json!({"login":login,"error":error});
                    self.broadcast_chat(format!("window.dispatchEvent(new CustomEvent('cw-chat-link-error',{{detail:{detail}}}));"));
                }
                return true;
            }
            if let Return { login } = request.live_chat {
                if channel.is_some() {
                    let app = self.app.clone();
                    let key = key.to_owned();
                    let _ = self.app.run_on_main_thread(move || {
                        if crate::chat::stage(&login, &key).is_none() {
                            return;
                        }
                        if let Some(window) = app.get_window(&format!("chat-{login}")) {
                            let _ = window.close();
                        }
                    });
                }
                return true;
            }
            if matches!(request.live_chat, StreamRemoved { .. }) {
                return self.stream_removed(wall, channel, &request.live_chat);
            }
            if let WallChannel { login, add } = request.live_chat {
                if channel.is_none() {
                    return false;
                }
                let ui = self.clone();
                let _ = self.app.run_on_main_thread(move || {
                    if add {
                        let wall = ui.chat_wall(&login);
                        ui.send_to_wall(wall, &login, true);
                    }
                    ui.chat_wall_state(&login);
                });
                return true;
            }
            if let Mounted { login } = request.live_chat {
                if channel.is_some() {
                    let ui = self.clone();
                    let key = key.to_owned();
                    let _ = self.app.run_on_main_thread(move || {
                        let previous = crate::chat::mounted(&ui.app, &login, &key);
                        match previous {
                            Some(crate::chat::Stage::Pending) => {
                                ui.replay_grant();
                                ui.save_window(&login, true);
                                ui.diagnostic("chat_window", "mounted_snapshot");
                                ui.chat_result(&login, None, true);
                            }
                            Some(crate::chat::Stage::Mounted) => {
                                ui.diagnostic("chat_window", "remounted_snapshot");
                            }
                            None => ui.diagnostic("chat_window", "mount_not_visible_or_stale"),
                        }
                        if previous.is_some() {
                            ui.detached_chat_profile(&login, &key);
                        }
                    });
                }
                return true;
            }
            if self.logout_requested.load(Ordering::Acquire) {
                return true;
            }
            match &mut request.live_chat {
                SendWhisper { received, .. } => *received = Some(std::time::Instant::now()),
                Inbox { target, .. } => {
                    *target = Some(crate::whispers::SnapshotTarget {
                        page: page.to_owned(),
                    });
                }
                Send(post) => {
                    if self.logout_requested.load(Ordering::Acquire)
                        || channel.is_none() && self.chat_hidden(wall, &post.login)
                    {
                        return true;
                    }
                    let room = self
                        .rooms
                        .lock()
                        .unwrap()
                        .get(&post.login)
                        .and_then(std::sync::Weak::upgrade);
                    let Some(room) = room else { return true };
                    let mut state = room.lock().unwrap();
                    if !post.queue(&room, &mut state) {
                        return true;
                    }
                }
                Slash(cmd) | Reply(cmd) => {
                    cmd.detached = channel.is_some();
                    let Some(room) = self
                        .rooms
                        .lock()
                        .unwrap()
                        .get(&cmd.login)
                        .and_then(std::sync::Weak::upgrade)
                    else {
                        self.command_result(
                            cmd,
                            Err(crate::locale::tr("Chat is not ready yet. Try again later.")),
                        );
                        return true;
                    };
                    if cmd.text != "/access"
                        && channel.is_none()
                        && self.chat_hidden(wall, &cmd.login)
                    {
                        return true;
                    }
                    cmd.bind(&room.lock().unwrap());
                }
                Grant(grant) => {
                    let Some(room) = self
                        .rooms
                        .lock()
                        .unwrap()
                        .get(&grant.login)
                        .and_then(std::sync::Weak::upgrade)
                    else {
                        self.replay_grant();
                        return true;
                    };
                    if channel.is_none() && self.chat_hidden(wall, &grant.login) {
                        self.replay_grant();
                        return true;
                    }
                    grant.epoch = room.lock().unwrap().epoch.clone();
                    grant.generation = grant.epoch.load(Ordering::Acquire);
                }
                Discard { login } => {
                    self.invalidate(login);
                    return true;
                }
                Close { login } => self.invalidate(login),
                _ => {}
            }
            if let Conversation {
                login,
                user,
                nonce,
                before,
            } = request.live_chat
            {
                let detached = channel.is_some();
                if !detached && self.chat_hidden(wall, &login) {
                    return true;
                }
                let room = self
                    .rooms
                    .lock()
                    .unwrap()
                    .get(&login)
                    .and_then(std::sync::Weak::upgrade);
                let Some(room) = room else { return true };
                let state = room.lock().unwrap();
                let Some((_, session, _)) = &state.archive else {
                    return true;
                };
                if *session != self.archive.epoch()
                    || state.broadcaster.is_empty()
                    || !state.lines.iter().any(|line| line.user == user)
                {
                    return true;
                }
                let broadcaster = state.broadcaster.clone();
                let session = *session;
                drop(state);
                let room = Arc::downgrade(&room);
                let ui = self.clone();
                let query =
                    crate::archive::Query::conversation(broadcaster.clone(), user.clone(), before);
                return self.archive.request(query, move |answer| {
                    if ui.archive.epoch() != session || ui.logout_requested.load(Ordering::Acquire) {
                        return;
                    }
                    let Some(room) = room.upgrade() else {return};
                    if room.lock().unwrap().archive.is_none() {return}
                    let detail = serde_json::json!({
                        "login": login, "user": user, "nonce": nonce,
                        "broadcaster": broadcaster, "page": answer["page"]
                    });
                    let js = format!("window.dispatchEvent(new CustomEvent('cw-conversation',{{detail:{detail}}}))");
                    if detached {
                        let login = login.clone();
                        let _ = ui.app.run_on_main_thread(move || {
                            crate::chat::evaluate(&login, &js);
                        });
                    } else {
                        ui.chat_script(&login, js)
                    }
                });
            }
            if let Draft {
                actor,
                login,
                value,
                parent,
            } = request.live_chat
            {
                if let Some(room) = self
                    .rooms
                    .lock()
                    .unwrap()
                    .get(&login)
                    .and_then(std::sync::Weak::upgrade)
                {
                    let mut state = room.lock().unwrap();
                    if actor.is_some_and(|id| id != state.actor) {
                        return true;
                    }
                    state.draft = value;
                    state.draft_parent = parent;
                }
                return true;
            }
            if let Anchor { login, value } = request.live_chat {
                let room = self
                    .rooms
                    .lock()
                    .unwrap()
                    .get(&login)
                    .and_then(std::sync::Weak::upgrade);
                if let Some(room) = room {
                    room.lock().unwrap().anchor = value;
                }
                return true;
            }
            if let Profile { login, user, .. } = &request.live_chat {
                let room = self
                    .rooms
                    .lock()
                    .unwrap()
                    .get(login)
                    .and_then(std::sync::Weak::upgrade);
                if let Some(room) = room {
                    let mut state = room.lock().unwrap();
                    state.pin(user);
                }
            }
            if let Open { login } = &request.live_chat {
                self.chat_diagnostics.enqueue(login);
            }
            if let Err(error) = self.send.try_send(Command::Chat(request.live_chat)) {
                match error.into_inner() {
                    Command::Chat(Send(post)) => post.fail("busy"),
                    Command::Chat(Upgrade {} | Grant(_) | Cancel) => self.replay_grant(),
                    Command::Chat(Slash(cmd) | Reply(cmd)) => self.command_result(
                        &cmd,
                        Err(crate::locale::tr("Chat is busy. Try again later.")),
                    ),
                    Command::Chat(SendWhisper { nonce, .. }) => self.whisper_result(
                        &nonce,
                        Err(crate::locale::tr("Chat is busy. Try again later.")),
                    ),
                    Command::Chat(Open { login }) => self.chat_state(
                        &login,
                        &crate::live_chat::Room {
                            phase: "busy",
                            ..Default::default()
                        },
                    ),
                    _ => {}
                }
                self.diagnostic("chat_ipc", "queue_full");
                return false;
            }
            self.diagnostic("chat_ipc", "accepted");
        }
        true
    }

    fn diagnostic_data(&self) -> String {
        let entries = self.diagnostics.lock().unwrap();
        serde_json::to_string_pretty(&serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "events": entries.iter().map(|(phase, code)| serde_json::json!({"phase":phase,"code":code})).collect::<Vec<_>>()
        })).unwrap()
    }

    fn save_layout(&self, layout: Layout) {
        let Some(user) = self.user.borrow().clone() else {
            return;
        };
        if self.logout_requested.load(Ordering::Acquire) {
            return;
        }
        let Some(dir) = self.writable_dir() else {
            return;
        };
        let file = dir.join(crate::settings::WINDOWS);
        if !layout.valid() || chat_history::save(&file, &user, &layout).is_err() {
            self.diagnostic("settings", "window_write_failed");
        }
    }

    fn invalidate(&self, login: &str) {
        if let Some(room) = self
            .rooms
            .lock()
            .unwrap()
            .get(login)
            .and_then(std::sync::Weak::upgrade)
        {
            room.lock().unwrap().epoch.fetch_add(1, Ordering::AcqRel);
        }
    }
    pub(crate) fn save_window(&self, login: &str, detached: bool) {
        self.invalidate(login);
        if !detached {
            self.forget_window(login);
        }
        if self.guest_mode() {
            return;
        }
        if detached {
            self.detached_chats.lock().unwrap().insert(login.into());
        } else {
            self.detached_chats.lock().unwrap().remove(login);
        }
    }

    fn restore_chat(&self, event: ChatReady) {
        let mut restore = self.chat_restore.lock().unwrap();
        #[cfg(windows)]
        if !restore.page_ready && matches!(event, ChatReady::Page) {
            crate::update_cleanup::after_launch(self.app.clone());
        }
        let Some((revision, reopen)) = restore.ready(event) else {
            return;
        };
        drop(restore);
        if self.logout_requested.load(Ordering::Acquire) {
            return;
        }
        let Some(user) = self.user.borrow().clone() else {
            return;
        };
        let state: Layout = chat_history::load(
            &self.dir.lock().unwrap().join(crate::settings::WINDOWS),
            &user,
        );
        if !state.valid() {
            return;
        }
        let detail = serde_json::to_string(&state).unwrap();
        let key = serde_json::to_string(&self.key).unwrap();
        self.script(format!(
            "{} window.dispatchEvent(new CustomEvent('cw-restore-chat',{{detail:{detail}}}));",
            walls::tabs_script(&key, revision)
        ));
        self.refresh_walls();
        if !reopen {
            return;
        }
        for login in state.detached {
            let _ = self
                .window_actions
                .send((crate::chat::Action::Popout, login));
        }
    }

    fn folder_result(&self, status: Option<&str>) {
        let detail = serde_json::json!({"path": *self.dir.lock().unwrap(), "status": status });
        self.preferences_script(format!(
            "window.dispatchEvent(new CustomEvent('cw-data-folder',{{detail:{detail}}}));"
        ));
    }

    pub(crate) fn profile_result(
        &self,
        login: &str,
        user: &str,
        nonce: &str,
        profile: Option<crate::twitch::Profile>,
    ) {
        if self.logout_requested.load(Ordering::Acquire) {
            return;
        }
        let detail =
            serde_json::json!({"login": login, "user": user, "nonce": nonce, "profile": profile});
        self.broadcast_chat(format!(
            "window.dispatchEvent(new CustomEvent('cw-chat-profile',{{detail:{detail}}}));"
        ));
    }

    pub(crate) fn chat_result(&self, login: &str, error: Option<&str>, external: bool) {
        self.chat_script(login, walls::chat_result_script(login, error, external));
    }

    fn open_settings(&self, about: bool) {
        self.chat_diagnostics.log.fields(
            Level::Info,
            "window",
            "settings_open_requested",
            json!({"about":about}),
        );
        let ui = self.clone();
        tauri::async_runtime::spawn(async move {
            let app = ui.app.clone();
            let _ = app.run_on_main_thread(move || {
                if crate::preferences_window::open(&ui.app, &ui, &ui.page, about).is_err() {
                    crate::preferences_window::failed(&ui.app, &ui);
                }
            });
        });
    }

    fn change_main_opacity(&self, key: &str, body: &str) {
        let Some(request) = crate::window_opacity::Request::parse(key, body) else {
            return;
        };
        let Some(document) = request
            .document
            .clone()
            .filter(|id| crate::preferences_window::current_document(id))
        else {
            return;
        };
        let Some(window) = self.app.get_window("main") else {
            return;
        };
        let changed = request.value.is_some();
        let Some(reply) = crate::window_opacity::update_main(&window, request) else {
            return;
        };
        if changed && !reply.error {
            let ui = self.clone();
            let value = reply.value;
            crate::preferences_window::stage_opacity(&self.app, move || {
                let Some(dir) = ui.writable_dir() else { return };
                let mut prefs = read_player(&dir);
                if prefs.window_transparency == value {
                    return;
                }
                prefs.window_transparency = value;
                let result = crate::settings::write(&dir.join(crate::settings::PLAYER), &prefs);
                drop(dir);
                if result.is_err() {
                    ui.diagnostic("settings", "opacity_write_failed");
                    ui.preferences_script(
                        "window.dispatchEvent(new Event('cw-settings-error'));".into(),
                    );
                }
            });
        }
        self.preferences_script(reply.script(&document));
    }

    pub(crate) fn settings_request(&self, source: &str, key: &str, body: &str) {
        if self.backup.writes_blocked() {
            return;
        }
        if !crate::preferences_window::active(key) {
            return;
        }
        let Some(mut value) = settings_message(source, &self.page, key, body) else {
            return;
        };
        if value.get("opacity").is_some() {
            self.change_main_opacity(key, body);
            return;
        }
        if let Some(id) = value["player_request"].as_str().filter(|id| id.len() == 36) {
            crate::preferences_window::set_document(id);
            let prefs = read_player(&self.dir.lock().unwrap());
            self.preferences_script(format!(
                "window.casterLoadPlayer?.({},{});",
                serde_json::json!(id),
                serde_json::json!(prefs)
            ));
            return;
        }
        value["key"] = Value::String(self.key.clone());
        for name in ["player_preferences", "chat_preferences"] {
            let Some(prefs) = value.get_mut(name).filter(|prefs| !prefs.is_null()) else {
                continue;
            };
            let pending = prefs["pending"] == true;
            if pending || name == "player_preferences" {
                if !prefs["id"]
                    .as_str()
                    .is_some_and(crate::preferences_window::current_document)
                {
                    return;
                }
                *prefs = prefs["value"].take();
            }
            if pending {
                let ui = self.clone();
                crate::preferences_window::stage_color(name, move || {
                    ui.request_from(&ui.page, &value.to_string(), "settings_page");
                });
                return;
            }
            crate::preferences_window::clear_color(name);
        }
        if let Some(request) = value.get_mut("archive") {
            let id = request["request"].clone();
            let failed = || {
                self.preferences_script(format!(
                    "window.dispatchEvent(new CustomEvent('cw-archive-error',{{detail:{id}}}))"
                ));
            };
            if self.vault().is_none() || self.logout_requested.load(Ordering::Acquire) {
                failed();
                return;
            }
            let clearing = matches!(request["action"].as_str(), Some("disable" | "clear"));
            let Ok(query) = serde_json::from_value::<crate::archive::Query>(request.take()) else {
                failed();
                return;
            };
            let ui = self.clone();
            if !self.archive.request(query, move |answer| {
                if let Some(channels) = answer.get("deleted") {
                    ui.broadcast_chat(format!(
                        "window.dispatchEvent(new CustomEvent('cw-archive-cleared',{{detail:{channels}}}))"
                    ));
                }
                if clearing {
                    ui.broadcast_chat(
                        "window.dispatchEvent(new Event('cw-archive-cleared'))".into(),
                    );
                }
                ui.preferences_script(format!(
                    "window.dispatchEvent(new CustomEvent('cw-archive',{{detail:{answer}}}))"
                ));
            }) {
                failed();
            }
            return;
        }
        if let Some(request) = value.get_mut("plugins") {
            if request["id"]
                .as_str()
                .is_some_and(crate::preferences_window::current_document)
            {
                crate::runtime::handle(self, request["value"].take());
            }
            return;
        }
        if let Some(action @ ("exportsettings" | "importsettings")) = value["command"].as_str() {
            crate::preferences_window::flush_opacity();
            self.start_backup(action == "importsettings");
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(request) = value.get("color_panel") {
            if request["id"]
                .as_str()
                .is_some_and(crate::preferences_window::current_document)
            {
                use crate::preferences_window::color_panel;
                if request["color"].is_null() {
                    color_panel::close();
                } else if let (Some(session), Some(rgb)) = (
                    request["session"].as_u64(),
                    request["color"].as_u64().filter(|c| *c <= 0xffffff),
                ) {
                    let ui = self.clone();
                    color_panel::open(rgb as u32, move |color| {
                        let detail = json!({"session":session,"color":color});
                        ui.preferences_script(format!("window.dispatchEvent(new CustomEvent('cw-color-panel',{{detail:{detail}}}))"));
                    });
                }
            }
            return;
        }
        use star_reminder::Action;
        match value["command"].as_str() {
            Some("starreminderread") => return self.star_reminder(Action::Read),
            Some("starreminderenable") => return self.star_reminder(Action::Enable(true)),
            Some("starreminderdisable") => return self.star_reminder(Action::Enable(false)),
            _ => {}
        }
        if value["command"] == "deletewhispers" {
            let ui = self.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let result = if crate::whispers::clear_all(&ui.base).is_ok() {
                    crate::locale::tr("All local whispers were deleted.")
                } else {
                    crate::locale::tr("Could not delete all local whispers.")
                };
                ui.script("window.dispatchEvent(new Event('cw-whispers-cleared'));".into());
                let detail = serde_json::json!(result);
                ui.preferences_script(format!(
                    "window.dispatchEvent(new CustomEvent('cw-whisper-clear',{{detail:{detail}}}));"
                ));
            });
            return;
        }
        if value["command"] == "clearlocal" {
            let signed_out =
                serde_json::from_str::<serde_json::Value>(&self.snapshot.lock().unwrap())
                    .is_ok_and(|state| state["phase"] == "out");
            if !signed_out || self.user.borrow().is_some() {
                self.folder_result(Some(crate::locale::tr(
                    "Sign out of Twitch before clearing local data.",
                )));
                return;
            }
            let Some(dir) = self.writable_dir() else {
                return;
            };
            {
                let mut paused = self.diagnostic_write_paused.lock().unwrap();
                if *paused {
                    return;
                }
                *paused = true;
                self.backup.set_writes_blocked(true);
                crate::viewer::block_cache_writes(true);
            }
            let result = self
                .archive
                .clear_local()
                .and_then(|_| crate::cleanup::clear(&self.base, &dir, &self.cache));
            drop(dir);
            let ui = self.clone();
            tauri::async_runtime::spawn(async move {
                let logs = &ui.chat_diagnostics.log;
                if result.is_ok() && logs.clear_for_exit().await {
                    if crate::runtime::clear_logs_for_exit().await {
                        ui.app.exit(0);
                        return;
                    }
                    logs.resume_after_failed_clear().await;
                }
                ui.backup.set_writes_blocked(false);
                crate::viewer::block_cache_writes(false);
                *ui.diagnostic_write_paused.lock().unwrap() = false;
                ui.folder_result(Some(crate::locale::tr(
                    "Could not clear everything. Check the folder and write permissions.",
                )));
            });
            return;
        }
        if matches!(
            value["command"].as_str(),
            Some("openapplogs" | "exportapplogs")
        ) {
            let ui = self.clone();
            let export = value["command"] == "exportapplogs";
            tauri::async_runtime::spawn(async move {
                let result = ui.app_log_action(export).await;
                let detail = serde_json::json!(result);
                ui.preferences_script(format!(
                    "window.dispatchEvent(new CustomEvent('cw-app-log-result',{{detail:{detail}}}))"
                ));
            });
            return;
        }
        if value["command"] == "openplugincatalog" {
            let lang = crate::locale::current().tag();
            self.chat_diagnostics.log.fields(
                Level::Info,
                "plugins",
                "catalog_opened",
                json!({ "lang": lang }),
            );
            let _ = oauth::open_browser(plugin_catalog_url(lang));
            return;
        }
        let lang = crate::locale::current().tag();
        let command = value["command"].as_str().unwrap_or_default();
        if let Some(url) = about_project_url(command, lang) {
            self.chat_diagnostics.log.fields(
                Level::Info,
                "about",
                "opened",
                json!({ "link": command, "lang": lang }),
            );
            let _ = oauth::open_browser(url);
            return;
        }
        if value["command"] == "opensponsor" {
            self.chat_diagnostics.log.fields(
                Level::Info,
                "sponsor",
                "opened",
                json!({ "lang": lang }),
            );
            let _ = oauth::open_browser(sponsor_url(lang));
            return;
        }
        if value["command"] == "reviewupdate" {
            if let Some(window) = self.app.get_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
            self.script("window.dispatchEvent(new Event('cw-review-update'))".into());
            return;
        }
        if let Some(locale) = value["command"]
            .as_str()
            .and_then(|command| command.strip_prefix("locale-"))
            .and_then(crate::locale::Locale::parse)
        {
            self.set_locale(locale);
            return;
        }
        self.request_from(&self.page, &value.to_string(), "settings_page");
    }

    fn set_locale(&self, locale: crate::locale::Locale) {
        let before = crate::locale::current();
        if crate::locale::save(&self.base, locale).is_err() {
            self.diagnostic("settings", "locale_write_failed");
            self.preferences_script("window.dispatchEvent(new Event('cw-settings-error'))".into());
            return;
        }
        self.chat_diagnostics.log.changes(
            "settings",
            "settings_page",
            json!({"locale":before.tag()}),
            json!({"locale":locale.tag()}),
        );
        let js = format!(
            "window.dispatchEvent(new CustomEvent('cw-locale',{{detail:{}}}));",
            serde_json::json!(locale.tag())
        );
        self.preferences_script(js.clone());
        self.broadcast_chat(js);
        let _ = self.app.run_on_main_thread({
            let app = self.app.clone();
            let names = crate::wall::names(&self.location());
            move || {
                use tauri::Manager;
                crate::wall_window::update_titles(&app, &names);
                crate::chat::update_titles(&app);
                if let Some(window) = app.get_window("settings") {
                    let _ = window.set_title(crate::locale::tr("CasterWall · Settings"));
                }
            }
        });
    }

    async fn app_log_action(&self, export: bool) -> &'static str {
        use crate::locale::tr;
        let destination = if export {
            let Some(window) = self.app.get_window("settings") else {
                return tr("Canceled.");
            };
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_parent(&window)
                .add_filter("CasterWall ZIP", &["zip"])
                .set_file_name("CasterWall-Diagnostics.zip")
                .save_file()
                .await
            else {
                return tr("Export canceled.");
            };
            if file
                .path()
                .extension()
                .and_then(|value| value.to_str())
                .is_none_or(|extension| !extension.eq_ignore_ascii_case("zip"))
            {
                return tr("Use the .zip extension.");
            }
            let snapshot = serde_json::to_string_pretty(&self.chat_diagnostics.snapshot()).unwrap();
            Some((file.path().to_owned(), snapshot))
        } else {
            None
        };
        if self.chat_diagnostics.log.action(destination).await.is_err() {
            tr("Could not open or export diagnostic logs.")
        } else if export {
            tr("Exported diagnostic logs.")
        } else {
            ""
        }
    }

    pub(crate) fn preferences_script(&self, js: String) {
        crate::preferences_window::send(&self.app, &self.page, js);
    }

    pub fn request(&self, source: &str, body: &str) {
        self.request_from(source, body, "main_window");
    }

    fn request_from(&self, source: &str, body: &str, origin: &'static str) {
        if self.backup.writes_blocked() {
            return;
        }
        use messages::Name;
        if source != self.page {
            return;
        }
        let Some(name) = messages::classify(messages::Window::Main, &self.key, body) else {
            return;
        };
        if name == Name::Guest {
            if let Ok(request) = serde_json::from_str::<crate::guest::Request>(body) {
                self.guest_request(&self.key, request, "");
                return;
            }
        }
        if name == Name::ChannelSearch {
            if let Ok(request) = serde_json::from_str::<crate::twitch::search::Request>(body) {
                if request.key == self.key
                    && *self.user.borrow() == request.owner
                    && !self.logout_requested.load(Ordering::Acquire)
                {
                    let ui = self.clone();
                    self.search.lock().unwrap().start(request, move |detail| {
                        if !ui.logout_requested.load(Ordering::Acquire)
                            && detail["owner"] == serde_json::json!(*ui.user.borrow())
                        {
                            ui.script(format!("window.dispatchEvent(new CustomEvent('cw-channel-search',{{detail:{detail}}}))"));
                        }
                    });
                }
                return;
            }
        }
        if name == Name::ChannelGroups {
            if let Ok(request) = serde_json::from_str::<crate::channel_groups::Request>(body) {
                let user = self.user.borrow().clone();
                if request.key == self.key
                    && user.as_deref().unwrap_or(crate::channel_groups::GUEST) == request.owner
                    && !self.logout_requested.load(Ordering::Acquire)
                {
                    let Some(file) = self.writable_dir() else {
                        return;
                    };
                    let response = request.apply(&file.join(crate::settings::CHANNEL_GROUPS));
                    drop(file);
                    if let Some(detail) = response {
                        self.script(format!("window.dispatchEvent(new CustomEvent('cw-channel-groups',{{detail:{detail}}}))"));
                    }
                }
                return;
            }
        }
        if matches!(
            name,
            Name::PinView
                | Name::ChatSources
                | Name::Pin
                | Name::ChatPreferences
                | Name::RecentEmotes
                | Name::LiveChat
        ) {
            self.chat_request_from((source, &self.page, &self.key), body, None, MAIN, origin);
            return;
        }

        if name == Name::PlayerPreferences {
            if let Some(patch) = PlayerPatch::parse(body, &self.key) {
                self.patch_player(patch, MAIN, origin);
                return;
            }
            if let Ok(mut player) = serde_json::from_str::<Player>(body) {
                if player.key == self.key
                    && player
                        .player_preferences
                        .appearance
                        .as_ref()
                        .is_none_or(|a| a.matches(player.player_preferences.theme))
                {
                    let Some(dir) = self.writable_dir() else {
                        return;
                    };
                    let (before, written) = save_player(&dir, &mut player.player_preferences);
                    drop(dir);
                    if written.is_err() {
                        self.diagnostic("settings", "player_write_failed");
                        self.preferences_script(
                            "window.dispatchEvent(new Event('cw-settings-error'))".into(),
                        );
                    } else {
                        self.raid_watch.enable(player.player_preferences.native);
                        self.chat_diagnostics
                            .log
                            .debug(player.player_preferences.debug);
                        self.chat_diagnostics.log.changes(
                            "player_settings",
                            origin,
                            before.diagnostic_settings(),
                            player.player_preferences.diagnostic_settings(),
                        );
                        if self.raid_mode.send_replace(player.player_preferences.raid)
                            != player.player_preferences.raid
                        {
                            self.registry(|walls| walls.raids_clear());
                        }
                        player.player_preferences.log_appearance(
                            &before,
                            &self.chat_diagnostics.log,
                            origin,
                        );
                        self.publish_player(&player.player_preferences);
                    }
                }
                return;
            }
        }

        if name == Name::Tabs {
            if let Ok(mut request) = serde_json::from_str::<Tabs>(body) {
                if request.valid(&self.key)
                    && self.chat_restore.lock().unwrap().accepts(request.revision)
                {
                    for login in request.detached {
                        request.tabs.transfer(&login, true);
                    }
                    self.chat_rooms(MAIN, request.open);
                    self.save_layout(request.tabs);
                }
                return;
            }
        }
        if name == Name::Chat {
            if let Ok(chat) = serde_json::from_str::<ChatAction>(body) {
                if chat.key == self.key {
                    self.chat_action(MAIN, chat.chat, chat.login);
                }
                return;
            }
        }
        if name == Name::Frame {
            if let Some(msg) = crate::runtime::frames::parse(&self.key, body) {
                crate::runtime::frames::request(self, MAIN, msg);
            }
            return;
        }
        if name == Name::Press {
            if let Ok(press) = serde_json::from_str::<walls::Press>(body) {
                if press.key == self.key {
                    crate::runtime::press(&press.plugin, &press.press);
                }
                return;
            }
        }
        if name == Name::Raid {
            if let Ok(request) = serde_json::from_str::<walls::RaidAnswer>(body) {
                if request.key == self.key {
                    self.raid_answer(walls::MAIN, &request.raid, request.answer);
                }
                return;
            }
        }
        if name == Name::PaneWidths {
            if let Some(widths) = panes::Request::parse(&self.key, body) {
                self.save_pane_widths(MAIN, widths);
            }
            return;
        }
        if name == Name::RenameWall {
            if let Ok(request) = serde_json::from_str::<walls::RenameWall>(body) {
                if request.key == self.key {
                    self.rename_wall(walls::MAIN, &request.rename_wall);
                }
            }
            return;
        }
        if name == Name::ConfirmGrow {
            if let Some(request) = walls::ConfirmGrow::parse(&self.key, body) {
                self.confirm_wall_growth(walls::MAIN, &request.confirm_grow);
            }
            return;
        }
        if name == Name::MoveSlot {
            if let Some(request) = walls::SlotMove::parse(&self.key, body) {
                self.apply_slot_move(walls::MAIN, request);
            }
            return;
        }
        if name == Name::Send {
            if let Ok(request) = serde_json::from_str::<walls::SendWall>(body) {
                if request.key == self.key {
                    self.send_to_wall(request.send.wall, &request.send.login, false);
                }
                return;
            }
        }
        if name == Name::AudioFocus {
            if let Some(active) = AudioFocus::parse(&self.key, body) {
                self.set_audio_focus(walls::MAIN, active);
            }
            return;
        }
        if name == Name::PlaybackFailure {
            if let Some(failure) = PlaybackFailureMessage::parse(&self.key, body) {
                self.player_diagnostic(MAIN, failure);
            }
            return;
        }
        if name == Name::Playing {
            if let Ok(update) = serde_json::from_str::<Playing>(body) {
                if update.key == self.key && update.playback.valid() {
                    self.report_playback(walls::MAIN, update.playback);
                }
                return;
            }
        }
        if name == Name::Save {
            if let Ok(save) = serde_json::from_str::<Save>(body) {
                if save.valid(&self.key) {
                    self.save_wall(walls::MAIN, save);
                } else if save.key == self.key {
                    self.reject_wall_audio(walls::MAIN, save.audio_revision, &save.channel_audio);
                }
                return;
            }
        }
        if name == Name::DismissUpdate {
            if let Ok(request) = serde_json::from_str::<crate::updates::Dismiss>(body) {
                request.save(self);
            }
            return;
        }
        let command = authorized(source, &self.page, &self.key, body);
        if let Some(cmd) = command {
            if let Some((target, code)) = cmd.diagnostic() {
                self.page_diagnostic(MAIN, target, code);
                return;
            }
            match cmd {
                Command::Settings => self.open_settings(false),
                Command::Wall => self.open_wall(),
                Command::StarReminderUse => self.star_reminder(star_reminder::Action::Use),
                Command::StarReminderClose => self.star_reminder(star_reminder::Action::Close),
                Command::StarReminderOpen => self.star_reminder(star_reminder::Action::Open),
                Command::StarReminderDisable => {
                    self.star_reminder(star_reminder::Action::Enable(false))
                }
                Command::CheckUpdate => self.updates.check(self.clone(), self.app.clone()),
                Command::InstallUpdate => self.updates.install(self.clone(), self.app.clone()),
                Command::LiveAlertEmitted => self.live_alert_diagnostic(Level::Info, "emitted"),
                Command::LiveAlertBaseline => {
                    self.live_alert_diagnostic(Level::Info, "suppressed_baseline")
                }
                Command::LiveAlertDisabled => {
                    self.live_alert_diagnostic(Level::Info, "suppressed_disabled")
                }
                Command::LiveAlertNoTransition => {
                    self.live_alert_diagnostic(Level::Info, "suppressed_no_transition")
                }
                Command::LiveAlertInvalidSnapshot => {
                    self.live_alert_diagnostic(Level::Debug, "suppressed_invalid_snapshot")
                }
                Command::Sync => {
                    self.replay();
                    crate::runtime::sync(self);
                    self.publish_wall_targets();
                    self.reopen_walls();
                    self.replay_grant();
                }
                Command::RestoreWindows => {
                    self.restore_chat(ChatReady::Page);
                    self.publish_chats(Some(MAIN));
                    self.replay_raid_prompts(MAIN);
                }
                Command::DataFolder => self.folder_result(None),
                Command::ChooseFolder if self.vault().is_none() => self.folder_result(Some(
                    crate::locale::tr("Get access to manage the local account first."),
                )),
                Command::ChooseFolder => {
                    crate::preferences_window::flush_opacity();
                    self.choose_folder();
                }
                Command::Logout => {
                    if self.logout_requested.swap(true, Ordering::AcqRel) {
                        return;
                    }
                    if self.vault().is_some() {
                        self.archive.revoke();
                    }
                    self.diagnostic("logout", "requested");
                    self.show(
                        "removing",
                        crate::locale::tr("Signing out of Twitch…"),
                        None,
                    );
                    self.broadcast_chat(
                        "window.dispatchEvent(new Event('cw-chat-logout'));".into(),
                    );
                    if let Some(vault) = self.vault.lock().unwrap().as_ref() {
                        self.diagnostic(
                            "logout",
                            if vault.mark_logout().is_ok() {
                                "marked"
                            } else {
                                "mark_failed"
                            },
                        );
                    }
                    let _ = self.logout.send(());
                }
                _ => {
                    let _ = self.send.try_send(cmd);
                }
            }
        }
    }
    pub(crate) fn script(&self, js: String) {
        let ui = self.clone();
        let _ = self.app.run_on_main_thread(move || ui.evaluate_main(&js));
    }

    fn evaluate_main(&self, js: &str) {
        let page = serde_json::to_string(&self.page).unwrap();
        let code = format!("if (self === top && location.href === {page}) {{ {js} }}");
        VIEW.with_borrow(|slot| {
            if let Some(view) = slot {
                let _ = view.evaluate_script(&code);
            }
        });
    }
    pub fn loaded(&self, url: &str) {
        if url != self.page {
            return;
        }
        *self.guest.lock().unwrap() = Default::default();
        let _write = self.wall_writes.lock().unwrap();
        let dir = self.location();
        let main = Wall::read(&dir);
        let wall = crate::wall::Walls::read(&dir).with_shared_audio(main.as_ref(), main.as_ref());
        self.update_slots(
            walls::MAIN,
            wall.as_ref(),
            wall.as_ref().map(Wall::slots).unwrap_or_default(),
            false,
            Playback::default(),
            false,
            None,
        );
        let player = serde_json::json!({
            "base": self.hub.base(),
            "preferences": read_player(&self.dir.lock().unwrap()),
        });
        let script = script::load(
            script::Kind::Main,
            &script::Load {
                key: &self.key,
                wall: &serde_json::to_string(&wall).unwrap(),
                player: &player,
                panes: self.pane_widths(MAIN),
            },
        );
        let revision = self.registry(|walls| walls.swap_revision(walls::MAIN));
        self.script(format!(
            "window.__cwWallRevision={revision}; {script} {}",
            self.audio_focus_script()
        ));
        self.publish_wall_names();
    }

    fn page_diagnostic(&self, wall: u8, target: &'static str, code: &'static str) {
        let level = if matches!(code, "quality_auto" | "session_started") {
            Level::Debug
        } else if code == "stalled" {
            Level::Warn
        } else {
            Level::Info
        };
        self.chat_diagnostics
            .log
            .event(level, target, code, Some(("wall", u64::from(wall))));
    }

    fn live_alert_diagnostic(&self, level: Level, reason: &'static str) {
        self.chat_diagnostics
            .log
            .event(level, "live_alert", reason, None);
    }

    fn player_diagnostic(&self, wall: u8, failure: PlaybackFailure) {
        if failure.slot > 64 || failure.http_class > 5 || failure.retry > 5 {
            return;
        }
        let now = Instant::now();
        {
            let mut last = self.last_player_diagnostic.lock().unwrap();
            let slot = (
                wall,
                failure.slot,
                matches!(failure.reason, PlaybackReason::SubscriberOnly),
            );
            if last
                .get(&slot)
                .is_some_and(|previous| now.duration_since(*previous).as_secs() < 10)
            {
                return;
            }
            last.insert(slot, now);
        }
        self.chat_diagnostics.log.fields(
            Level::Error,
            "hls",
            "playback_failed",
            json!({
                "wall": wall,
                "slot": failure.slot,
                "reason": failure.reason,
                "error_type": failure.error_type,
                "fatal": failure.fatal,
                "http_class": failure.http_class,
                "retry": failure.retry,
                "quality": failure.quality,
            }),
        );
    }

    fn report_playback(&self, wall: u8, report: Playback) {
        if wall == walls::MAIN {
            if let Some(slot) = report.first_playing_slot {
                let actions = self.registry(|walls| walls.fill_audio_focus(slot));
                if !actions.is_empty() {
                    self.chat_diagnostics.log.fields(
                        Level::Info,
                        "wall",
                        "audio_focus",
                        json!({"wall":wall,"slot":slot,"source":"programmatic"}),
                    );
                }
                self.carry(actions);
            }
        }
        self.registry(|walls| walls.report(wall, report.report(None)));
    }

    fn publish(&self, all: crate::runtime::Scene) {
        self.visible.send_if_modified(|current| {
            if *current == all.channels() {
                return false;
            }
            *current = all.channels().to_vec();
            self.chat_diagnostics.log.event(
                crate::app_log::Level::Debug,
                "wall",
                "visible_channels_changed",
                Some(("channel_count", current.len() as u64)),
            );
            true
        });
        let playing = all.playing().to_vec();
        self.scenes.send_replace(all);
        self.playing.send_replace(playing);
    }

    fn record_slots(&self, wall: u8, slots: &Slots, source: &'static str) {
        let mut known = self.diagnostic_slots.lock().unwrap();
        let previous = known.entry(wall).or_default();
        let next = slots.sequence();
        if previous.as_slice() == next {
            return;
        }
        let log = &self.chat_diagnostics.log;
        let level = if source == "patrol" {
            log.event(
                Level::Info,
                "wall",
                "patrol_rotated",
                Some(("wall", u64::from(wall))),
            );
            Level::Debug
        } else {
            Level::Info
        };
        if matches!(level, Level::Debug) && !log.debug_enabled() {
            previous.clear();
            previous.extend_from_slice(next);
            return;
        }
        if previous.len() != next.len() {
            log.fields(
                level,
                "wall",
                "layout_changed",
                json!({"wall":wall,"old":previous.len(),"new":next.len(),"source":source}),
            );
        }
        for (index, name) in next.iter().enumerate() {
            let old = previous.get(index).map_or("", String::as_str);
            if name == old {
                continue;
            }
            let (code, from_slot) = if name.is_empty() {
                ("slot_removed", None)
            } else if let Some(from) = previous.iter().enumerate().find_map(|(from, old)| {
                (old == name && next.get(from) != Some(old)).then_some(from + 1)
            }) {
                ("slot_moved", Some(from))
            } else if old.is_empty() {
                ("slot_added", None)
            } else {
                ("slot_replaced", None)
            };
            log.fields(
                level,
                "wall",
                code,
                json!({"wall":wall,"slot":index+1,"from_slot":from_slot,"source":source}),
            );
        }
        previous.clear();
        previous.extend_from_slice(next);
    }

    fn update_slots(
        &self,
        wall: u8,
        saved: Option<&Wall>,
        slots: Slots,
        patrol: bool,
        playback: Playback,
        restored: bool,
        grow: Option<(&str, &str, u8)>,
    ) -> bool {
        let report = playback.report(Some((slots.visible_logins(), slots.len(), patrol)));
        let grow_dir = grow.and_then(|_| self.writable_dir());
        let actions = self.registry(|walls| {
            walls.apply_slots(
                wall,
                saved,
                slots,
                patrol,
                report,
                restored,
                grow,
                |state| {
                    grow_dir.as_ref().is_some_and(|dir| {
                        self.saved_walls
                            .lock()
                            .unwrap()
                            .save_shared(dir, wall, state.clone(), false, &Default::default())
                            .is_ok()
                    })
                },
            )
        });
        drop(grow_dir);
        let Some(actions) = actions else {
            return false;
        };
        self.carry(actions);
        self.publish_wall_targets();
        let ui = self.clone();
        let _ = self.app.run_on_main_thread(move || {
            for login in crate::chat::detached_logins() {
                if ui.chat_wall(&login) == wall {
                    ui.chat_wall_state(&login);
                }
            }
        });
        true
    }
    pub(crate) fn raid(&self, detail: &serde_json::Value) {
        if self.logout_requested.load(Ordering::Acquire) {
            return;
        }
        if detail.get("from").is_some() {
            self.raid_watch.complete(detail);
            self.broadcast_chat(format!(
                "window.dispatchEvent(new CustomEvent('cw-command-raid',{{detail:{detail}}}));"
            ));
        }
        let ui = self.clone();
        let detail = detail.clone();
        let _ = self.app.run_on_main_thread(move || {
            if ui.logout_requested.load(Ordering::Acquire) {
                return;
            }
            let asks = *ui.raid_mode.borrow() == RaidMode::Ask;
            if asks && detail.get("from").is_some() {
                ui.place_raid_prompts();
            }
            let actions = ui.registry(|walls| {
                walls.raid(
                    &detail,
                    ui.follows_raids(),
                    asks,
                    chrono::Utc::now().timestamp_millis(),
                )
            });
            ui.carry(actions);
        });
    }

    fn replay_raid_prompts(&self, wall: u8) {
        self.carry(self.registry(|walls| walls.replay_raid_prompts(wall)));
    }

    fn place_raid_prompts(&self) {
        let wall = crate::wall_window::raid_window(&self.app);
        let actions =
            self.registry(|walls| walls.place_raids(wall, chrono::Utc::now().timestamp_millis()));
        self.carry(actions);
    }

    fn follows_raids(&self) -> bool {
        self.user.borrow().is_some() && *self.raid_mode.borrow() != RaidMode::Off
    }

    fn raid_answer(&self, wall: u8, id: &str, answer: walls::RaidChoice) {
        if self.logout_requested.load(Ordering::Acquire) || !self.follows_raids() {
            return;
        }
        let actions = self.registry(|walls| {
            walls.raid_answer(wall, id, answer, chrono::Utc::now().timestamp_millis())
        });
        self.carry(actions);
    }

    fn show_titles(&self, titles: &std::collections::HashMap<String, crate::twitch::WallStream>) {
        let payload = serde_json::to_string(titles).unwrap();
        self.titles.lock().unwrap().clone_from(&payload);
        self.broadcast_walls(format!(
            "window.casterWallTitles={payload}; window.dispatchEvent(new Event('cw-wall-titles'));"
        ));
    }
    fn detached_chat_profile(&self, login: &str, key: &str) {
        let profile = self.profiles.lock().unwrap().get(login).cloned();
        let login = login.to_owned();
        let key = key.to_owned();
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            let script = detached_profile(&login, profile.as_ref(), |login| async move {
                crate::twitch::search::profiles(vec![login]).await.ok()
            })
            .await;
            let _ = app.run_on_main_thread(move || {
                crate::chat::with_mounted(&login, &key, || crate::chat::evaluate(&login, &script));
            });
        });
    }

    fn show_names(&self, names: &std::collections::HashMap<String, crate::twitch::Profile>) {
        self.profiles.lock().unwrap().clone_from(names);
        let payload = serde_json::to_string(names).unwrap();
        self.broadcast_walls(format!(
            "window.casterWallNames={payload}; window.dispatchEvent(new Event('cw-wall-names'));"
        ));
    }
    fn replay(&self) {
        let bridge = self.clone();
        let _ = self.app.run_on_main_thread(move || bridge.deliver());
    }
    fn deliver(&self) {
        let payload = self.snapshot.lock().unwrap().clone();
        if !payload.is_empty() {
            if let Ok(state) = serde_json::from_str::<serde_json::Value>(&payload) {
                let detail = settings_state(&state, self.archive.epoch());
                self.preferences_script(format!(
                    "window.dispatchEvent(new CustomEvent('cw-account',{{detail:{detail}}}));"
                ));
            }
            self.script(format!(
                "window.dispatchEvent(new CustomEvent('cw-account',{{detail:{payload}}}));"
            ));
            crate::wall_window::refresh();
        }
    }
    fn show(&self, phase: &'static str, message: &str, data: Option<&Channels>) {
        if self.logout_requested.load(Ordering::Acquire)
            && matches!(phase, "loading" | "in" | "error")
        {
            return;
        }
        {
            let mut snapshot = self.snapshot.lock().unwrap();
            {
                let mut previous = self.phase.lock().unwrap();
                if *previous != phase {
                    self.chat_diagnostics.log.fields(
                        Level::Info,
                        "account",
                        "state_changed",
                        json!({"phase":phase,"signed_in":self.user.borrow().is_some()}),
                    );
                    *previous = phase;
                }
            }
            let session = registry::session(
                phase,
                self.user.borrow().as_deref(),
                self.logout_requested.load(Ordering::Acquire),
            );
            *snapshot = account_state(phase, message, data, session);
        }
        self.replay();
    }
}

fn stale_discovery(previous: Option<&Channels>, loaded: &mut Channels) -> Discovery {
    loaded.discovery_stale = true;
    previous
        .map(|old| old.discovery.clone())
        .unwrap_or(Discovery::Error)
}

async fn finish_follow_refresh(
    deadline: Instant,
    previous: Option<&Channels>,
    mut loaded: Channels,
    enrich: impl AsyncFnOnce(&mut Channels) -> Result<(), Error>,
) -> Result<(Channels, bool), Error> {
    let timed_out = match tokio::time::timeout_at(deadline, enrich(&mut loaded)).await {
        Ok(result) => {
            result?;
            false
        }
        Err(_) => {
            loaded.discovery = stale_discovery(previous, &mut loaded);
            loaded.group_live.clear();
            true
        }
    };
    Ok((loaded, timed_out))
}

async fn detached_profile<F: std::future::Future<Output = Option<serde_json::Value>>>(
    login: &str,
    profile: Option<&crate::twitch::Profile>,
    lookup: impl FnOnce(String) -> F,
) -> String {
    if let Some(profile) = profile.filter(|profile| !profile.profile_image_url.is_empty()) {
        return detached_profile_script(login, &profile.display_name, &profile.profile_image_url);
    }
    let rows = lookup(login.to_owned()).await;
    let row = rows
        .as_ref()
        .and_then(|rows| rows.as_array())
        .and_then(|rows| rows.iter().find(|row| row["login"] == login));
    let (name, avatar) = row
        .and_then(|row| row["name"].as_str().zip(row["avatar"].as_str()))
        .unwrap_or((login, ""));
    detached_profile_script(login, name, avatar)
}



fn detached_profile_script(login: &str, name: &str, avatar: &str) -> String {
    let profile = serde_json::json!({login: {"display_name": name, "profile_image_url": avatar}});
    format!("window.casterWallNames={profile}; window.dispatchEvent(new Event('cw-wall-names'));")
}



fn settings_state(state: &serde_json::Value, session: u64) -> serde_json::Value {
    let followed: Vec<_> = ["live", "offline"]
        .into_iter()
        .filter_map(|key| state["data"][key].as_array())
        .flatten()
        .map(|channel| {
            serde_json::json!({
                "broadcaster_id":channel["broadcaster_id"], "name":channel["name"],
                "login":channel["login"], "avatar":channel["avatar"]
            })
        })
        .collect();
    serde_json::json!({"phase":state["phase"], "guest":state["guest"], "session": session, "followed":followed, "discovering":state["data"]["discovery"]["state"]=="loading"})
}

fn account_state(
    phase: &str,
    message: &str,
    data: Option<&Channels>,
    session: registry::Session,
) -> String {
    #[derive(Serialize)]
    struct State<'a> {
        phase: &'a str,
        message: &'a str,
        data: Option<&'a Channels>,
        #[serde(flatten)]
        session: registry::Session,
    }
    serde_json::to_string(&State {
        phase,
        message,
        data,
        session,
    })
    .unwrap()
}

async fn wait_retry(ui: &Bridge, commands: &mut Commands) -> Option<Command> {
    loop {
        let cmd = commands.recv().await?;
        match cmd {
            Command::Refresh | Command::Logout => return Some(cmd),
            Command::Chat(crate::live_chat::Request::Open { login }) => {
                ui.chat_state(
                    &login,
                    &crate::live_chat::Room {
                        phase: "unavailable",
                        ..Default::default()
                    },
                );
            }
            _ => {}
        }
    }
}

async fn run(
    ui: Bridge,
    dir: PathBuf,
    mut commands: Commands,
    mut visible: tokio::sync::watch::Receiver<Vec<String>>,
) {
    ui.show(
        "starting",
        crate::locale::tr("Reading system credentials…"),
        None,
    );
    let vault = loop {
        match Vault::open(&dir, "dev.casterwall.prototype.twitch") {
            Ok(vault) => break Arc::new(vault),
            Err(msg) => {
                ui.show("locked", msg, None);
                match wait_retry(&ui, &mut commands).await {
                    None => return,
                    Some(Command::Logout) => {
                        registry::settle(&ui.logout_requested, ui.user.borrow().as_deref());
                    }
                    _ => {}
                }
            }
        }
    };
    ui.archive.guest();
    *ui.vault.lock().unwrap() = Some(vault.clone());
    let api = Api::new(vault.clone());
    let mut session = loop {
        match vault.load() {
            Ok(session) => break session,
            Err(msg) => {
                ui.show("storage", msg, None);
                match wait_retry(&ui, &mut commands).await {
                    None => return,
                    Some(Command::Logout) => {
                        let _ = vault.clear();
                        registry::settle(&ui.logout_requested, ui.user.borrow().as_deref());
                        ui.archive.guest();
                    }
                    _ => {}
                }
            }
        }
    };
    let mut notice = "";
    loop {
        let from_guest = session.is_none();
        if session.is_none() {
            ui.logout_requested.store(false, Ordering::Release);
            ui.show("out", notice, None);
            loop {
                match commands.recv().await {
                    Some(Command::Login) => break,
                    Some(Command::Chat(crate::live_chat::Request::Open { login })) => {
                        ui.chat_state(
                            &login,
                            &crate::live_chat::Room {
                                phase: "signedout",
                                ..Default::default()
                            },
                        );
                    }
                    None => return,
                    _ => {}
                }
            }
            ui.show(
                "pending",
                crate::locale::tr("Complete Twitch authorization in the system browser."),
                None,
            );
            let login = api.authorize(None);
            let result = {
                tokio::pin!(login);
                loop {
                    tokio::select! {
                        biased;
                        cmd=commands.recv()=>match cmd {Some(Command::Cancel)=>break Err(crate::locale::tr("Sign-in canceled.")),None=>return,_=>{}},
                        res=&mut login=>break res,
                    }
                }
            };
            match result {
                Ok(new) => {
                    session = Some(new);
                }
                Err(msg) => {
                    notice = msg;
                    continue;
                }
            }
        }
        let mut current = session.take().unwrap();
        let mut chat = crate::live_chat::Chat::default();
        {
            let mut guest = ui.guest.lock().unwrap();
            *guest = Default::default();
            ui.registry(|walls| walls.chats_forget_asked());
            ui.user.send_replace(Some(current.user_id().to_owned()));
            crate::runtime::social::authorize(
                &api,
                &current,
                ui.logout_requested.clone(),
                chat.send_window(),
            );
        }
        if from_guest {
            ui.pin_views.lock().unwrap().clear();
            let app = ui.app.clone();
            let _ = ui
                .app
                .run_on_main_thread(move || crate::chat::clear_session(&app));
        }
        ui.archive.signed_in();
        ui.search.lock().unwrap().update(Some(&current));
        let mut observed = None;
        let publish_clips = {
            let actor = current.user_id().to_owned();
            let ui = ui.clone();
            move |results: crate::twitch::clips::Results| {
                if !results.is_empty() && !ui.logout_requested.load(Ordering::Acquire) {
                    let detail = serde_json::json!({"actor":actor,"results":results});
                    ui.broadcast_chat(format!("window.dispatchEvent(new CustomEvent('cw-chat-clips',{{detail:{detail}}}));"));
                }
            }
        };
        let clip_lookup = Arc::new(crate::twitch::clips::Lookup::new(
            api.clone(),
            &current,
            ui.logout_requested.clone(),
            publish_clips.clone(),
        ));
        let mut clip_profiles = tokio::task::JoinSet::new();
        let mut first_refresh = true;
        let mut roster = crate::twitch::Roster::default();
        let mut live = crate::runtime::social::Live::default();
        let mut data = None;
        let mut whisper_avatars = HashMap::<String, (Instant, Option<String>)>::new();
        let whisper_ui = ui.clone();
        let whisper_actor = current.user_id().to_owned();
        chat.inbox = crate::whispers::start(&ui.base, current.user_id(), move |detail, target| {
            if whisper_ui.user.borrow().as_deref() == Some(whisper_actor.as_str())
                && !whisper_ui.logout_requested.load(Ordering::Acquire)
            {
                if detail["receiving"] == false
                    && detail.get("conversations").is_none()
                    && detail.get("storage_error").is_none()
                {
                    whisper_ui.diagnostic("whisper_receive", "unavailable");
                }
                let script = format!(
                    "window.dispatchEvent(new CustomEvent('cw-whispers',{{detail:{detail}}}));"
                );
                if target.is_none_or(|target| target.page == whisper_ui.page) {
                    whisper_ui.script(script);
                }
            }
        });
        let mut raid_mode = ui.raid_mode.subscribe();
        let mut playing = ui.playing.subscribe();
        let mut last_playing = Vec::new();
        let mut pending = std::collections::VecDeque::new();
        let mut names = std::collections::HashMap::new();
        let mut restored_names = std::collections::HashMap::new();

        let mut expired = false;
        let mut logout = false;
        ui.show(
            "loading",
            crate::locale::tr("Updating followed channels…"),
            None,
        );
        ui.chat_diagnostics.log.fields(
            Level::Info,
            "live_alert",
            "source_configured",
            json!({"source":"helix_polling","eventsub_subscriptions":0,"new_follower_supported":false}),
        );
        while !logout {
            let started = Instant::now();
            let deadline = started + Duration::from_secs(90);
            let next_refresh = started + Duration::from_secs(60);
            let log = &ui.chat_diagnostics.log;
            log.event(Level::Info, "follow_refresh", "started", None);
            let mut timed_out = false;
            let result = {
                let stop = AtomicBool::new(false);
                let work = async {
                    let followed = async {
                        let logins = visible.borrow_and_update().clone();
                        if api.wall_names(&mut current, &mut names, &logins).await {
                            ui.show_names(&names);
                        }
                        api.follows(&mut current, &stop, &mut roster, |scopes| {
                            chat.sync_permissions(scopes, &ui);
                        })
                        .await
                    };
                    let loaded = match tokio::time::timeout_at(deadline, followed).await {
                        Ok(result) => result?,
                        Err(_) => {
                            timed_out = true;
                            return Err(Error::Network);
                        }
                    };
                    clip_lookup.update_session(&current);
                    crate::runtime::social::authorize(
                        &api,
                        &current,
                        ui.logout_requested.clone(),
                        chat.send_window(),
                    );
                    let enrichment = async |loaded: &mut Channels| {
                        let discovery = api.discover(&mut current, &stop, loaded).await;
                        loaded.discovery = match discovery {
                            Ok(rows) => Discovery::Ready(rows),
                            Err(Error::Storage) => return Err(Error::Storage),
                            Err(error) => {
                                if matches!(error, Error::Unauthorized) {
                                    api.validate(&mut current).await?;
                                }
                                stale_discovery(data.as_ref(), loaded)
                            }
                        };
                        clip_lookup.update_session(&current);
                        let ids = crate::channel_groups::member_ids(
                            &ui.dir.lock().unwrap(),
                            current.user_id(),
                        );
                        api.group_streams(&current, &stop, loaded, ids).await;
                        Ok(())
                    };
                    let (snapshot, expired) =
                        finish_follow_refresh(deadline, data.as_ref(), loaded, enrichment).await?;
                    timed_out = expired;
                    data = Some(snapshot);
                    Ok(())
                };
                commands
                    .during_refresh(&mut pending, work, || ui.replay_grant())
                    .await
            };
            let result = match result {
                RefreshWork::Finished(result) => result,
                RefreshWork::Logout => {
                    log.fields(Level::Info, "follow_refresh", "finished",
                        json!({"outcome":"signed_out","duration_ms":started.elapsed().as_millis() as u64}));
                    break;
                }
                RefreshWork::Closed => return,
            };
            let outcome = if timed_out {
                "watchdog_timeout"
            } else {
                match result {
                    Ok(()) => "success",
                    Err(Error::Unauthorized) => "unauthorized",
                    Err(Error::Storage) => "storage_error",
                    Err(_) => "request_error",
                }
            };
            let mut fields =
                json!({"outcome":outcome,"duration_ms":started.elapsed().as_millis() as u64});
            if result.is_ok() {
                if let Some(loaded) = &data {
                    fields["live"] = json!(loaded.live.len());
                    fields["offline"] = json!(loaded.offline.len());
                    fields["group_live"] = json!(loaded.group_live.len());
                    fields["discovery_stale"] = json!(loaded.discovery_stale);
                    if let Discovery::Ready(rows) = &loaded.discovery {
                        fields["discovery"] = json!(rows.len());
                    }
                }
            }
            log.fields(
                if timed_out || result.is_err() {
                    Level::Warn
                } else {
                    Level::Info
                },
                "follow_refresh",
                "finished",
                fields,
            );
            if matches!(result, Err(Error::Unauthorized)) {
                ui.archive.revoke();
                expired = true;
                break;
            }
            if let Some(scopes) = current.scopes.as_ref() {
                if observed.is_none() {
                    ui.archive.permissions(scopes);
                }
                chat.sync_permissions(scopes, &ui);
            }
            ui.search.lock().unwrap().update(Some(&current));
            match result {
                Ok(()) => {
                    if let Some(loaded) = &data {
                        live.update(&loaded.live);
                    }
                    ui.show("in", "", data.as_ref());
                }
                Err(e) => {
                    ui.show("error", e.message(), data.as_ref());
                }
            };
            if first_refresh {
                first_refresh = false;
                ui.broadcast_chat("window.dispatchEvent(new Event('cw-chat-login'));".into());
                let saved: Layout = chat_history::load(
                    &ui.dir.lock().unwrap().join(crate::settings::WINDOWS),
                    current.user_id(),
                );
                if saved.valid() {
                    let missing: Vec<_> = saved
                        .tabs
                        .into_iter()
                        .chain(saved.detached)
                        .filter(|login| !names.contains_key(login))
                        .collect();
                    if !missing.is_empty() {
                        tokio::select! {
                            biased;
                            Some(()) = commands.logout.recv() => break,
                            _ = api.wall_names(&mut current, &mut restored_names, &missing) => {}
                        }
                        clip_lookup.update_session(&current);
                    }
                }
                ui.restore_chat(ChatReady::Account);
            }
            let mut titled_logins = None;
            let mut title_request = None;
            loop {
                let logins = visible.borrow_and_update().clone();
                if titled_logins.as_ref() != Some(&logins) {
                    title_request =
                        Some(Box::pin(api.wall_titles(&current, &logins, data.as_ref())));
                    titled_logins = Some(logins.clone());
                }
                let names_changed = tokio::select! {
                    biased;
                    Some(()) = commands.logout.recv() => {
                        logout = true;
                        break;
                    }
                    changed = api.wall_names(&mut current, &mut names, &logins) => changed,
                };
                if names_changed {
                    ui.show_names(&names);
                }
                clip_lookup.update_session(&current);
                if observed != current.scopes {
                    chat.reset_checks();
                    if let Some(scopes) = current.scopes.as_deref() {
                        chat.sync_permissions(scopes, &ui);
                        if observed.is_some() {
                            ui.archive.permissions(scopes);
                        }
                        if oauth::chat_complete(scopes) {
                            for login in chat.retry_permissions() {
                                pending.push_front(Command::Chat(
                                    crate::live_chat::Request::Open { login },
                                ));
                            }
                        }
                    }
                    ui.grant_state(current.scopes.as_deref(), false);
                    if observed.is_some() {
                        ui.broadcast_chat(
                            "window.dispatchEvent(new Event('cw-scopes-changed'));".into(),
                        );
                    }
                    observed.clone_from(&current.scopes);
                }
                chat.retry_blocks(&api, &current);
                chat.refresh(&current);
                let enabled = *raid_mode.borrow_and_update() != RaidMode::Off;
                last_playing.clone_from(&playing.borrow_and_update());
                let channels = last_playing
                    .iter()
                    .filter(|_| enabled)
                    .filter_map(|login| {
                        names
                            .get(login)
                            .map(|profile| (profile.id.clone(), login.clone()))
                    })
                    .collect();
                ui.search.lock().unwrap().update(Some(&current));
                chat.receive_whispers(&api, &current, &ui);
                chat.track_raids(&api, &current, &ui, channels);
                let cmd = match commands.logout.try_recv() {
                    Ok(()) => Command::Logout,
                    Err(_) => match pending.pop_front() {
                        Some(command) => command,
                        None => tokio::select! {
                            _ = chat.finish_blocks() => continue,
                            _ = visible.changed() => continue,
                            _ = playing.wait_for(|now|now!=&last_playing) => continue,
                            _ = raid_mode.changed() => continue,
                            titles = async { title_request.as_mut().unwrap().await }, if title_request.is_some() => {
                                ui.show_titles(&titles);
                                title_request = None;
                                continue;
                            }
                            _ = tokio::time::sleep_until(next_refresh) => break,
                            cmd = commands.recv_with_clip_profiles(&mut clip_profiles) => match cmd { Some(cmd) => cmd, None => return },
                        },
                    },
                };
                use crate::live_chat::Request::*;
                match cmd {
                    Command::Logout => {
                        logout = true;
                        break;
                    }
                    Command::Refresh => {
                        roster.expire();
                        break;
                    }
                    Command::Chat(Open { login }) => {
                        let id = names
                            .get(&login)
                            .map(|p| p.id.clone())
                            .or_else(|| restored_names.remove(&login).map(|p| p.id));
                        chat.open(&api, &mut current, &ui, login, id).await
                    }
                    Command::Chat(RefreshEmotes { login }) => chat.refresh_emotes(&login),
                    Command::Chat(Close { login }) => {
                        chat.close(&login);
                        ui.chat_diagnostics.remove(&login);
                    }
                    Command::Chat(Inbox {
                        actor,
                        target,
                        read,
                        delete,
                        retry,
                        reset,
                    }) if actor == current.user_id() => {
                        if retry {
                            chat.retry_whispers();
                        }
                        if let Some(inbox) = &chat.inbox {
                            use crate::whispers::Change;
                            let change = match (read, delete) {
                                _ if reset => Change::Reset,
                                (_, Some(id)) => Change::Delete(id),
                                (Some(id), None) => Change::Read(id),
                                _ => Change::Snapshot(target),
                            };
                            let _ = inbox.send(change);
                        }
                    }
                    Command::Chat(SendWhisper {
                        actor,
                        recipient,
                        text,
                        nonce,
                        received,
                    }) if actor == current.user_id() => {
                        let result = if !received
                            .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(8))
                        {
                            Err(crate::locale::tr(
                                "The command waited too long and was canceled. Try again.",
                            ))
                        } else {
                            tokio::time::timeout(std::time::Duration::from_secs(15), async {
                                if ui.logout_requested.load(Ordering::Acquire) {
                                    return Err(crate::locale::tr(
                                        "Chat is not ready yet. Try again later.",
                                    ));
                                }
                                chat.reserve_whisper_command(&nonce)?;
                                api.check_user(&mut current)
                                    .await
                                    .map_err(|error| error.message())?;
                                chat.send_whisper(&api, &current, &recipient, &text, &nonce, || {
                                    !ui.logout_requested.load(Ordering::Acquire)
                                        && actor == current.user_id()
                                })
                                .await
                            })
                            .await
                            .unwrap_or(Err(crate::locale::tr(
                                "No response from Twitch. Try again later.",
                            )))
                        };
                        ui.whisper_result(&nonce, result);
                    }
                    Command::Chat(WhisperAvatars { actor, mut ids })
                        if actor == current.user_id()
                            && !ui.logout_requested.load(Ordering::Acquire) =>
                    {
                        whisper_avatars.retain(|_, (expires, _)| *expires > Instant::now());
                        ids.sort_unstable();
                        ids.dedup();
                        let missing: Vec<_> = ids
                            .iter()
                            .filter(|id| !whisper_avatars.contains_key(*id))
                            .cloned()
                            .collect();
                        if !missing.is_empty() {
                            let profiles = api
                                .profiles(&mut current, &ui.logout_requested, "id", &missing)
                                .await;
                            let expires = Instant::now()
                                + Duration::from_secs(if profiles.is_ok() { 3600 } else { 30 });
                            let mut profiles = profiles.ok();
                            for id in missing {
                                let avatar = profiles.as_mut().map(|profiles| {
                                    profiles
                                        .remove(&id)
                                        .map(|profile| profile.profile_image_url)
                                        .unwrap_or_default()
                                });
                                whisper_avatars.insert(id, (expires, avatar));
                            }
                        }
                        if !ui.logout_requested.load(Ordering::Acquire) {
                            let mut avatars = HashMap::new();
                            let mut failed = Vec::new();
                            for id in &ids {
                                match &whisper_avatars[id].1 {
                                    Some(url) => {
                                        avatars.insert(id, url);
                                    }
                                    None => failed.push(id),
                                }
                            }
                            let detail =
                                json!({ "actor": actor, "avatars": avatars, "failed": failed });
                            ui.script(format!("window.dispatchEvent(new CustomEvent('cw-whisper-avatars',{{detail:{detail}}}));"));
                        }
                    }
                    Command::ClipProfile {
                        wall,
                        slug,
                        login,
                        broadcaster,
                    } => {
                        let ui = ui.clone();
                        let api = api.clone();
                        let lookup = clip_lookup.clone();
                        let mut current = current.socket_session();
                        clip_profiles.spawn(async move {
                            let details = if broadcaster.is_none() {
                                tokio::time::timeout(
                                    Duration::from_secs(3),
                                    lookup.broadcaster(&slug),
                                )
                                .await
                                .ok()
                                .flatten()
                            } else {
                                None
                            };
                            let broadcaster =
                                broadcaster.or_else(|| details.as_ref().map(|(id, _, _)| id.clone()));
                            if let Some((id, title, name)) = &details {
                                if ui.user.borrow().as_deref() == Some(current.user_id())
                                    && !ui.logout_requested.load(Ordering::Acquire)
                                {
                                    let detail = json!({"slug":slug,"channelId":id,"login":"",
                                        "name":name,"avatar":"","title":title});
                                    ui.wall_script(wall, format!("window.dispatchEvent(new CustomEvent('cw-clip-profile',{{detail:{detail}}}));"));
                                }
                            }
                            let cached = {
                                let names = ui.profiles.lock().unwrap();
                                (if let Some(id) = &broadcaster {
                                    names.values().find(|profile| &profile.id == id)
                                } else {
                                    login.as_ref().and_then(|login| names.get(login))
                                })
                                .cloned()
                            };
                            let profile = if let Some(profile) = cached {
                                Some(profile)
                            } else if let Some(id) = &broadcaster {
                                tokio::time::timeout(
                                    Duration::from_secs(10),
                                    api.chat_profile(&mut current, id),
                                )
                                .await
                                .ok()
                                .flatten()
                            } else if let Some(login) = &login {
                                let stop = AtomicBool::new(false);
                                let logins = [login.clone()];
                                tokio::time::timeout(
                                    Duration::from_secs(10),
                                    api.profiles(&mut current, &stop, "login", &logins),
                                )
                                .await
                                .ok()
                                .and_then(Result::ok)
                                .and_then(|profiles| {
                                    profiles
                                        .into_values()
                                        .find(|profile| &profile.login == login)
                                })
                            } else {
                                None
                            };
                            if let Some(profile) =
                                profile.filter(|profile| crate::chat::valid_login(&profile.login))
                            {
                                if ui.user.borrow().as_deref() == Some(current.user_id())
                                    && !ui.logout_requested.load(Ordering::Acquire)
                                {
                                    let mut detail = json!({"slug":slug,"login":profile.login,
                                    "name":profile.display_name,"avatar":profile.profile_image_url,"title":details.map(|(_, title, _)| title)});
                                    if let Some(id) = broadcaster {
                                        detail["channelId"] = json!(id);
                                    }
                                    ui.wall_script(wall, format!("window.dispatchEvent(new CustomEvent('cw-clip-profile',{{detail:{detail}}}));"));
                                }
                            }
                        });
                    }
                    Command::Chat(Clips { ids, .. }) => publish_clips(clip_lookup.submit(ids)),
                    Command::Chat(Profile { login, user, nonce }) => {
                        let profile = chat
                            .profile(&api, &mut current, &login, &user, |room| {
                                ui.chat_state(&login, room);
                            })
                            .await;
                        ui.profile_result(&login, &user, &nonce, profile);
                    }
                    Command::Chat(Send(post)) => {
                        chat.send(&api, &current, post, ui.logout_requested.clone())
                    }
                    Command::Chat(Slash(cmd)) if cmd.text == "/access" => {
                        let ui = ui.clone();
                        chat.query_access(&api, &current, cmd, move |cmd, result| {
                            ui.command_result(cmd, result)
                        });
                    }
                    Command::Chat(Slash(cmd) | Reply(cmd)) => {
                        let result = if !cmd
                            .received
                            .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(8))
                        {
                            Err(crate::locale::tr(
                                "The command waited too long and was canceled. Try again.",
                            ))
                        } else {
                            chat.slash(&api, &mut current, &cmd, &ui.logout_requested)
                                .await
                        };
                        if !ui.logout_requested.load(Ordering::Acquire)
                            && cmd.epoch.load(Ordering::Acquire) == cmd.generation
                        {
                            if result.is_ok() && cmd.text.trim().eq_ignore_ascii_case("/disconnect")
                            {
                                chat.pause(cmd.login.clone(), &ui);
                            }
                            ui.command_result(&cmd, result);
                        }
                    }
                    Command::Chat(kind @ (Upgrade {} | Grant(_))) => {
                        chat.reset_checks();
                        pending.retain(|request| {
                            matches!(
                                request,
                                Command::Chat(Open { .. } | Close { .. })
                                    | Command::ClipProfile { .. }
                            )
                        });
                        ui.grant_state(current.scopes.as_deref(), true);
                        ui.broadcast_chat(
                            "window.dispatchEvent(new Event('cw-grant-start'));".into(),
                        );
                        let grant = async {
                            api.check_user(&mut current)
                                .await
                                .map_err(|e| e.message())?;
                            clip_lookup.update_session(&current);
                            if oauth::grant_complete(current.scopes.as_deref().unwrap_or_default())
                            {
                                return Ok(None);
                            }
                            if let Grant(request) = &kind {
                                chat.verify_grant(&api, &current, request).await?;
                            }
                            let mut next = api.authorize(Some(current.user_id())).await?;
                            if ui.logout_requested.load(Ordering::Acquire) {
                                return Err(crate::locale::tr("Twitch authorization canceled."));
                            }
                            api.persist(&mut next).map_err(|error| error.message())?;
                            Ok(Some(next))
                        };
                        let result = {
                            tokio::pin!(grant);
                            loop {
                                tokio::select! {
                                    biased;
                                    cmd = commands.recv() => match cmd {
                                        Some(Command::Cancel | Command::Chat(Cancel)) => break Err(crate::locale::tr("Twitch authorization canceled.")),
                                        Some(Command::Logout) => { logout = true; break Err(""); },
                                        Some(command @ (Command::Chat(Open{..}|Close{..}) | Command::ClipProfile { .. })) => pending.push_back(command),
                                        None => return,
                                        _ => {}
                                    },
                                    result = &mut grant => break result,
                                }
                            }
                        };
                        if logout {
                            break;
                        }
                        let (success, message) = match result {
                            Ok(Some(next)) => {
                                current = next;
                                crate::runtime::social::authorize(
                                    &api,
                                    &current,
                                    ui.logout_requested.clone(),
                                    chat.send_window(),
                                );
                                clip_lookup.update_session(&current);
                                chat.refresh(&current);
                                (
                                    true,
                                    crate::locale::tr(
                                        "Missing Twitch permissions granted. Repeat the action.",
                                    ),
                                )
                            }
                            Ok(None) => (
                                true,
                                crate::locale::tr("All Twitch permissions are already granted."),
                            ),
                            Err(message) => (false, message),
                        };
                        ui.grant_state(current.scopes.as_deref(), false);
                        let detail = serde_json::json!({"success": success, "message": message});
                        ui.broadcast_chat(format!("window.dispatchEvent(new CustomEvent('cw-chat-permissions', {{detail:{detail}}}));"));
                    }
                    _ => {}
                }
            }
        }
        ui.logout_requested.store(true, Ordering::Release);
        api.forget_rotation();
        crate::runtime::social::reset();
        clip_profiles.shutdown().await;
        drop(clip_lookup);
        ui.archive.revoke();
        chat.shutdown_eventsub().await;
        drop(chat);
        ui.rooms.lock().unwrap().clear();
        ui.registry(|walls| walls.chats_clear());
        ui.publish_chats(None);
        ui.detached_chats.lock().unwrap().clear();
        ui.pin_views.lock().unwrap().clear();
        ui.chat_restore.lock().unwrap().account_ready = false;
        ui.search.lock().unwrap().update(None);
        ui.user.send_replace(None);
        ui.registry(|walls| walls.raids_clear());
        let app = ui.app.clone();
        let _ = ui.app.run_on_main_thread(move || {
            crate::twitch_window::close(&app);
            crate::chat::clear_session(&app);
        });
        ui.grant_state(None, false);
        ui.chat_diagnostics.clear_rooms();
        ui.diagnostic("logout", "chat_stopped");
        ui.broadcast_chat("window.dispatchEvent(new Event('cw-chat-logout'));".into());
        ui.show_titles(&Default::default());
        ui.show_names(&Default::default());
        ui.show(
            "removing",
            crate::locale::tr("Clearing the saved sign-in…"),
            None,
        );
        while commands.normal.try_recv().is_ok() {}
        while vault.clear().is_err() {
            ui.diagnostic("logout", "credential_clear_failed");
            ui.show("locked", crate::locale::tr(UNAVAILABLE), None);
            if wait_retry(&ui, &mut commands).await.is_none() {
                return;
            }
        }
        ui.diagnostic("logout", "credential_cleared");
        ui.archive.guest();
        if expired {
            notice = crate::locale::tr("Twitch authorization has expired. Sign in again.");
        } else {
            notice = if api.revoke(current).await {
                crate::locale::tr("Signed out of Twitch.")
            } else {
                crate::locale::tr("The local sign-in was cleared. Twitch has not confirmed the revocation. You can disconnect the app in your Twitch connection settings.")
            };
        }
    }
}





pub fn owned_setting(file: &std::path::Path, item: &str) -> bool {
    crate::saved::find(item)
        .and_then(|entry| entry.valid)
        .is_some_and(|valid| valid(file))
}

pub(crate) mod owned {
    use super::{chat_history, walls, ChatPreferences, Layout, PlayerPreferences, Wall};
    use crate::settings::read;
    use serde_json::Value;
    use std::{collections::HashMap, path::Path};

    fn accounts(file: &Path, unassigned: bool, valid: impl Fn(&str, Value) -> bool) -> bool {
        read::<HashMap<String, Value>>(file).is_some_and(|users| {
            users.into_iter().all(|(key, value)| {
                (chat_history::hashed(&key) || (unassigned && key == "unassigned"))
                    && valid(&key, value)
            })
        })
    }

    pub fn wall(file: &Path) -> bool {
        read::<Wall>(file).is_some_and(|wall| wall.valid())
    }

    pub fn walls(file: &Path) -> bool {
        crate::wall::Walls::owned(file)
    }

    pub fn open_walls(file: &Path) -> bool {
        walls::OpenFile::owned(file)
    }

    pub fn player(file: &Path) -> bool {
        read::<PlayerPreferences>(file).is_some()
    }

    pub fn plugins(file: &Path) -> bool {
        crate::runtime::owned(file)
    }

    pub fn chat(file: &Path) -> bool {
        read::<ChatPreferences>(file)
            .map(ChatPreferences::reconcile_fonts)
            .is_some_and(|preferences| preferences.valid())
    }

    pub fn guest_recent(file: &Path) -> bool {
        read::<Vec<String>>(file).is_some_and(|logins| crate::guest::valid_recent(&logins))
    }

    pub fn groups(file: &Path) -> bool {
        accounts(file, false, |key, value| {
            serde_json::from_value::<Vec<crate::channel_groups::Group>>(value).is_ok_and(|groups| {
                crate::channel_groups::valid(
                    &groups,
                    key == chat_history::key(crate::channel_groups::GUEST),
                )
            })
        })
    }

    pub fn windows(file: &Path) -> bool {
        accounts(file, false, |_, value| {
            serde_json::from_value::<Layout>(value).is_ok_and(|layout| layout.valid())
        })
    }

    pub fn wall_windows(file: &Path) -> bool {
        accounts(file, false, |_, value| {
            serde_json::from_value::<walls::Layouts>(value)
                .is_ok_and(|layouts| walls::valid_layouts(&layouts))
        })
    }

    pub fn recent(file: &Path) -> bool {
        accounts(file, true, |_, value| {
            value.as_array().is_some_and(|items| {
                items.iter().all(|entry| {
                    entry.is_string()
                        || serde_json::from_value::<chat_history::Emote>(entry.clone()).is_ok()
                })
            })
        })
    }
}



















const SPONSOR_URL_ZH: &str = "https://casterwall.hannya.studio/sponsor";
const SPONSOR_URL_EN: &str = "https://casterwall.hannya.studio/sponsor/en";

const PLUGIN_CATALOG_URL_ZH: &str = "https://casterwall.hannya.studio/plugins";
const PLUGIN_CATALOG_URL_EN: &str = "https://casterwall.hannya.studio/en/plugins";

fn plugin_catalog_url(lang: &str) -> &'static str {
    match lang {
        "zh-TW" => PLUGIN_CATALOG_URL_ZH,
        _ => PLUGIN_CATALOG_URL_EN,
    }
}

fn about_project_url(command: &str, lang: &str) -> Option<&'static str> {
    match (command, lang) {
        ("opengithubsource", _) => Some("https://github.com/weisunglee/CasterWall-Releases"),
        ("openofficialwebsite", "zh-TW") => Some("https://casterwall.hannya.studio"),
        ("openofficialwebsite", _) => Some("https://casterwall.hannya.studio/en"),
        _ => None,
    }
}

fn sponsor_url(lang: &str) -> &'static str {
    match lang {
        "zh-TW" => SPONSOR_URL_ZH,
        _ => SPONSOR_URL_EN,
    }
}


