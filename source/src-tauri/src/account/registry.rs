use super::chats::Chats;
use super::{ChatAction, Command, Playback, Playing, Save, Tabs};
use crate::chat_history::Layout;
use crate::runtime::Scene;
use crate::wall::{Slots, Wall, SECONDARY};
use crate::wall_place::Place;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

pub(crate) const MAIN: u8 = 1;

pub(super) type Layouts = std::collections::BTreeMap<u8, Layout>;

pub(super) fn valid_open(walls: &[u8]) -> bool {
    walls.windows(2).all(|pair| pair[0] < pair[1])
        && walls.iter().all(|wall| SECONDARY.contains(wall))
}

#[derive(Clone, Copy, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct AudioSelection {
    wall: u8,
    slot: u8,
}

fn transfer_audio(
    owner: &mut Option<AudioSelection>,
    source: u8,
    from: u8,
    wall: u8,
    to: u8,
) -> bool {
    if *owner
        != Some(AudioSelection {
            wall: source,
            slot: from,
        })
    {
        return false;
    }
    *owner = (to > 0).then_some(AudioSelection { wall, slot: to });
    true
}

type Places = std::collections::BTreeMap<u8, Place>;

#[derive(Clone, Deserialize, PartialEq, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OpenPlaces {
    open: Vec<u8>,
    #[serde(default)]
    places: Places,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    audio: Option<AudioSelection>,
}

pub(super) enum OpenFile {
    List(Vec<u8>),
    Places(OpenPlaces),
}

impl<'de> Deserialize<'de> for OpenFile {
    fn deserialize<D: serde::Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(source)?;
        if value.is_array() {
            serde_json::from_value(value).map(Self::List)
        } else {
            serde_json::from_value(value).map(Self::Places)
        }
        .map_err(serde::de::Error::custom)
    }
}

impl OpenPlaces {
    pub(crate) fn valid(&self) -> bool {
        self.audio.is_none_or(|audio| {
            (audio.wall == MAIN || SECONDARY.contains(&audio.wall))
                && (1..=64).contains(&audio.slot)
        }) && valid_open(&self.open)
            && self
                .places
                .iter()
                .all(|(wall, place)| SECONDARY.contains(wall) && place.valid())
    }
}

impl OpenFile {
    fn valid(&self) -> bool {
        match self {
            Self::List(open) => valid_open(open),
            Self::Places(file) => file.valid(),
        }
    }

    pub(super) fn owned(file: &std::path::Path) -> bool {
        crate::settings::read::<Self>(file).is_some_and(|file| file.valid())
    }
}

#[derive(Default)]
pub(super) struct OpenWalls {
    open: std::collections::BTreeSet<u8>,
    places: Places,
    audio: Option<AudioSelection>,
}

impl OpenWalls {
    pub(super) fn saved(saved: Option<OpenFile>) -> Self {
        match saved.filter(OpenFile::valid) {
            Some(OpenFile::List(open)) => Self {
                open: open.into_iter().collect(),
                places: Places::new(),
                audio: None,
            },
            Some(OpenFile::Places(file)) => Self {
                open: file.open.into_iter().collect(),
                places: file.places,
                audio: file.audio,
            },
            None => Self::default(),
        }
    }

    pub(super) fn opened(&mut self, wall: u8) -> bool {
        SECONDARY.contains(&wall) && self.open.insert(wall)
    }

    pub(super) fn closed(&mut self, wall: u8) -> bool {
        self.open.remove(&wall)
    }

    pub(super) fn list(&self) -> Vec<u8> {
        self.open.iter().copied().collect()
    }

    pub(super) fn place(&self, wall: u8) -> Option<&Place> {
        self.places.get(&wall)
    }

    pub(super) fn placed(&mut self, wall: u8, place: Place) -> bool {
        let changed =
            SECONDARY.contains(&wall) && place.valid() && self.places.get(&wall) != Some(&place);
        if changed {
            self.places.insert(wall, place);
        }
        changed
    }

    pub(super) fn file(&self) -> OpenPlaces {
        OpenPlaces {
            open: self.list(),
            places: self.places.clone(),
            audio: self.audio,
        }
    }
}

pub(super) fn forget_wall(users: &mut serde_json::Value, wall: u8) -> bool {
    let Some(users) = users.as_object_mut() else {
        return false;
    };
    let number = wall.to_string();
    let mut changed = false;
    for layouts in users.values_mut() {
        if let Some(layouts) = layouts.as_object_mut() {
            changed |= layouts.remove(&number).is_some();
        }
    }
    changed
}

pub(super) fn valid_layouts(layouts: &Layouts) -> bool {
    layouts
        .iter()
        .all(|(wall, layout)| SECONDARY.contains(wall) && layout.valid())
}

pub(super) fn view(wall: u8) -> String {
    if wall == MAIN {
        String::new()
    } else {
        crate::wall_window::label(wall)
    }
}

pub(super) fn tabs_script(key: &str, revision: u64) -> String {
    format!("window.casterTabs=(tabs,selected,detached,open)=>window.ipc.postMessage(JSON.stringify({{key:{key},revision:{revision},tabs,detached,selected,open}}));")
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct Session {
    pub(crate) guest: bool,
    pub(crate) owner: Option<String>,
}

pub(super) fn settle(leaving: &std::sync::atomic::AtomicBool, user: Option<&str>) {
    if user.is_none() {
        leaving.store(false, std::sync::atomic::Ordering::Release);
    }
}

pub(super) fn session(phase: &str, user: Option<&str>, leaving: bool) -> Session {
    let settled = !leaving;
    Session {
        guest: settled
            && user.is_none()
            && matches!(phase, "out" | "locked" | "storage" | "pending"),
        owner: user
            .filter(|_| settled && matches!(phase, "in" | "error"))
            .map(str::to_owned),
    }
}

pub(super) fn bases(counts: &[(u8, usize)]) -> Vec<(u8, usize)> {
    let mut base = 0;
    counts
        .iter()
        .map(|&(wall, count)| {
            base += count;
            (wall, base - count)
        })
        .collect()
}

pub(super) fn chat_result_script(login: &str, error: Option<&str>, external: bool) -> String {
    let detail = serde_json::json!({ "login": login, "error": error, "external": external });
    format!("window.dispatchEvent(new CustomEvent('cw-chat',{{detail:{detail}}}));")
}

#[derive(Default)]
pub(super) struct SentBases {
    sent: std::collections::BTreeMap<u8, usize>,
    loading: std::collections::BTreeSet<u8>,
}

impl SentBases {
    pub(super) fn changed(&mut self, bases: &[(u8, usize)]) -> Vec<(u8, usize)> {
        let open = |wall: &u8| bases.iter().any(|(other, _)| other == wall);
        self.sent.retain(|wall, _| open(wall));
        self.loading.retain(open);
        bases
            .iter()
            .filter(|&&(wall, base)| wall != MAIN && self.sent.insert(wall, base) != Some(base))
            .copied()
            .collect()
    }

    pub(super) fn loaded(&mut self, wall: u8) {
        self.loading.insert(wall);
    }

    pub(super) fn waiting(&self, wall: u8) -> bool {
        self.loading.contains(&wall)
    }

    pub(super) fn heard(&mut self, wall: u8, base: usize) -> bool {
        let first = self.loading.remove(&wall);
        if first {
            self.sent.insert(wall, base);
        }
        first
    }
}

pub(super) fn base_script(base: usize) -> String {
    format!("window.dispatchEvent(new CustomEvent('cw-slot-base',{{detail:{base}}}));")
}

pub(super) fn arrival_script(
    base: usize,
    marks: &[String],
    grant: &str,
    player: &serde_json::Value,
) -> String {
    let mut script = base_script(base);
    for part in marks.iter().map(String::as_str).chain([grant]) {
        script += " ";
        script += part;
    }
    script += &format!(
        " window.dispatchEvent(new CustomEvent('cw-player-preferences',{{detail:{player}}}));"
    );
    script
}

fn locate_slot(counts: &[(u8, usize)], slot: &serde_json::Value) -> Option<(u8, usize)> {
    let mut slot = usize::try_from(slot.as_u64()?).ok()?.checked_sub(1)?;
    counts.iter().find_map(|&(wall, count)| {
        if slot < count {
            Some((wall, slot + 1))
        } else {
            slot -= count;
            None
        }
    })
}

pub(super) fn route(
    counts: &[(u8, usize)],
    command: &serde_json::Value,
) -> Vec<(u8, serde_json::Value)> {
    let locate = |slot: &serde_json::Value| locate_slot(counts, slot);
    let mut local = command.clone();
    match command["kind"].as_str() {
        Some("badges" | "unzoom" | "restore") => counts
            .iter()
            .map(|&(wall, _)| (wall, command.clone()))
            .collect(),
        Some("layout") => vec![(MAIN, local)],
        Some("add") if command["slot"].is_null() => vec![(MAIN, local)],
        Some("swap") => match (locate(&command["from"]), locate(&command["to"])) {
            (Some((wall, from)), Some((other, to))) if wall == other => {
                local["from"] = from.into();
                local["to"] = to.into();
                vec![(wall, local)]
            }
            _ => Vec::new(),
        },
        _ => locate(&command["slot"])
            .map(|(wall, slot)| {
                local["slot"] = slot.into();
                vec![(wall, local)]
            })
            .unwrap_or_default(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Press {
    pub(super) key: String,
    pub(super) plugin: String,
    pub(super) press: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RaidAnswer {
    pub(super) key: String,
    pub(super) raid: String,
    pub(super) answer: RaidChoice,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum RaidChoice {
    Follow,
    Skip,
}

pub(super) fn raid_script(detail: &serde_json::Value) -> String {
    format!("window.dispatchEvent(new CustomEvent('cw-raid',{{detail:{detail}}}));")
}

#[derive(Default)]
struct RaidAsks {
    wall: Option<u8>,
    prompts: std::collections::VecDeque<RaidPrompt>,
}

struct RaidPrompt {
    detail: serde_json::Value,
    offered_to: std::collections::BTreeSet<u8>,
}

#[derive(Default)]
struct ChannelLocks {
    slots: BTreeSet<u8>,
    locked: BTreeSet<String>,
    unlocked: BTreeSet<String>,
}

fn shows_raid_source<'a>(
    detail: &serde_json::Value,
    mut scenes: impl Iterator<Item = (&'a u8, &'a Scene)>,
    locks: &BTreeMap<u8, ChannelLocks>,
) -> bool {
    detail["from"].as_str().is_some_and(|login| {
        scenes.any(|(wall, scene)| {
            scene.channels().iter().any(|channel| channel == login)
                && locks.get(wall).is_none_or(|state| {
                    !state.locked.contains(login) || state.unlocked.contains(login)
                })
        })
    })
}

impl RaidAsks {
    const KEPT: usize = 16;

    fn send(wall: u8, detail: &serde_json::Value) -> Action {
        Action::Script(wall, raid_script(detail))
    }

    fn withdraw(wall: u8, detail: &serde_json::Value) -> Action {
        Self::send(wall, &serde_json::json!({"withdraw":detail["id"]}))
    }

    fn place(
        &mut self,
        wall: Option<u8>,
        now: i64,
        shows_source: impl Fn(&serde_json::Value) -> bool,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        self.prompts.retain(|prompt| {
            let detail = &prompt.detail;
            let active = detail["expires"].as_i64().unwrap_or(0) > now && shows_source(detail);
            if !active || wall != self.wall {
                if let Some(old) = self.wall {
                    actions.push(Self::withdraw(old, detail));
                }
            }
            active
        });
        if wall != self.wall {
            self.wall = wall;
            if let Some(wall) = wall {
                actions.extend(self.prompts.iter_mut().map(|prompt| {
                    prompt.offered_to.insert(wall);
                    Self::send(wall, &prompt.detail)
                }));
            }
        }
        actions
    }

    fn ask(&mut self, detail: &serde_json::Value, now: i64) -> Vec<Action> {
        let Some(timestamp) = detail["timestamp"]
            .as_str()
            .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
            .map(|value| value.timestamp_millis())
        else {
            return Vec::new();
        };
        let expires = (now + 30_000).min(timestamp + 60_000);
        if expires <= now
            || timestamp > now + 60_000
            || self.prompts.iter().any(|prompt| {
                let kept = &prompt.detail;
                kept["id"] == detail["id"]
                    || (kept["from"] == detail["from"]
                        && kept["timestamp"]
                            .as_str()
                            .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                            .is_some_and(|value| value.timestamp_millis() >= timestamp))
            })
        {
            return Vec::new();
        }

        let mut actions = Vec::new();
        self.prompts.retain(|prompt| {
            let kept = &prompt.detail;
            if kept["from"] != detail["from"] {
                return true;
            }
            if let Some(wall) = self.wall {
                actions.push(Self::withdraw(wall, kept));
            }
            false
        });
        if self.prompts.len() == Self::KEPT {
            let old = self.prompts.pop_front();
            if let (Some(wall), Some(old)) = (self.wall, old) {
                actions.push(Self::withdraw(wall, &old.detail));
            }
        }
        let mut prompt = detail.clone();
        prompt["asked"] = true.into();
        prompt["expires"] = expires.into();
        if let Some(wall) = self.wall {
            actions.push(Self::send(wall, &prompt));
        }
        self.prompts.push_back(RaidPrompt {
            detail: prompt,
            offered_to: self.wall.into_iter().collect(),
        });
        actions
    }

    fn answer(&mut self, wall: u8, id: &str, answer: RaidChoice) -> Option<serde_json::Value> {
        let index = self.prompts.iter().position(|prompt| {
            prompt.detail["id"] == id
                && (self.wall == Some(wall)
                    || (answer == RaidChoice::Follow && prompt.offered_to.contains(&wall)))
        })?;
        self.prompts.remove(index).map(|prompt| prompt.detail)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SendWall {
    pub(super) key: String,
    pub(super) send: Target,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Target {
    pub(super) wall: u8,
    pub(super) login: String,
}

#[derive(Deserialize)]
#[serde(tag = "phase", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum SlotMove {
    Start {
        token: String,
        slot: u8,
        login: String,
    },
    Drop {
        token: String,
        slot: u8,
    },
    Finish {
        token: String,
        slot: Option<u8>,
    },
    Cancel {
        token: String,
    },
    Reject {
        token: String,
    },
}

impl SlotMove {
    pub(super) fn parse(key: &str, body: &str) -> Option<Self> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Request {
            key: String,
            move_slot: SlotMove,
        }
        let request = serde_json::from_str::<Request>(body).ok()?;
        let token = match &request.move_slot {
            Self::Start { token, slot, login }
                if *slot > 0 && *slot <= 64 && crate::chat::valid_login(login) =>
            {
                token
            }
            Self::Drop { token, slot } if *slot <= 64 => token,
            Self::Cancel { token } | Self::Reject { token } => token,
            Self::Finish { token, slot } if slot.is_none_or(|slot| (1..=64).contains(&slot)) => {
                token
            }
            _ => return None,
        };
        (request.key == key
            && token.len() == 36
            && token
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b'-'))
        .then_some(request.move_slot)
    }
}

struct DraggedSlot {
    token: String,
    slot: u8,
    login: String,
    target: Option<u8>,
    started: std::time::Instant,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Notice {
    key: String,
    notice: Text,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Text {
    text: String,
    status: String,
}

pub(super) fn layout_refusal_script(login: &str, user: bool) -> String {
    crate::runtime::wall::dispatch(
        &serde_json::json!({"kind":"layoutrefused","login":login,"user":user}),
    )
}

pub(super) fn notice_script(text: &str, status: &str) -> String {
    let detail = serde_json::json!({"text": text, "status": status});
    format!("window.dispatchEvent(new CustomEvent('cw-wall-notice',{{detail:{detail}}}));")
}

pub(super) fn notice(key: &str, body: &str) -> Option<String> {
    let request: Notice = serde_json::from_str(body).ok()?;
    let Text { text, status } = request.notice;
    (request.key == key
        && text.chars().count() <= 300
        && status.len() <= 32
        && status.bytes().all(|c| c.is_ascii_alphanumeric())
        && !(text.is_empty() && status.is_empty()))
    .then(|| notice_script(&text, &status))
}

pub(super) enum Action {
    Script(u8, String),
    ClearMovedSlot(u8, u8, String),
    AudioFocus(String),
    Elsewhere(Option<u8>),
    SaveOpen(OpenPlaces),
    Open(u8),
    Note(&'static str, &'static str),
    Invalidate(String),
    ChatState(String),
    Window(crate::chat::Action, String),
    CloseChat(String),
    ForgetLayouts(u8),
    ForgetWindow(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RenameWall {
    pub(super) key: String,
    pub(super) rename_wall: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ConfirmGrow {
    key: String,
    pub(super) confirm_grow: String,
}

impl ConfirmGrow {
    pub(super) fn parse(key: &str, body: &str) -> Option<Self> {
        let request: Self = serde_json::from_str(body).ok()?;
        let ticket = Self::refusal(&request.confirm_grow)
            .map_or(request.confirm_grow.as_str(), |(ticket, _)| ticket);
        (request.key == key && ticket.parse::<u64>().is_ok()).then_some(request)
    }

    pub(super) fn refusal(reply: &str) -> Option<(&str, bool)> {
        reply
            .strip_prefix("busy:")
            .map(|ticket| (ticket, true))
            .or_else(|| reply.strip_prefix("full:").map(|ticket| (ticket, false)))
    }
}

pub(super) enum Asked {
    Refused,
    Pin(crate::window_pin::Request),
    Notice(String),
    Restore,
    FocusMain,
    PlayerDiagnostic(super::PlaybackFailure),
    PageDiagnostic(&'static str, &'static str),
    Chat(crate::chat::Action, String),
    Raid(String, RaidChoice),
    Press(String, String),
    Frame(crate::runtime::frames::Message),
    Guest(crate::guest::Request),
    Tabs { open: Layout, saved: Layout },
    AudioFocus(super::AudioFocusRequest),
    Playing(Playback),
    Save(Save),
    RejectedAudioSave(Save),
    RenameWall(String),
    PaneWidths(super::panes::Widths),
    MoveSlot(SlotMove),
    ConfirmGrow(ConfirmGrow),
    PlayerPatch(super::PlayerPatch),
    Other,
}

pub(super) fn asked(
    source: &str,
    page: &str,
    key: &str,
    body: &str,
    accepts: impl FnOnce(u64) -> bool,
) -> Asked {
    use super::messages::{classify, Name, Window};
    if source != page {
        return Asked::Refused;
    }
    let Some(name) = classify(Window::Wall, key, body) else {
        return Asked::Refused;
    };
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Restore {
        key: String,
        command: Command,
    }
    match name {
        Name::Pin => crate::window_pin::parse(key, body).map(Asked::Pin),
        Name::Notice => notice(key, body).map(Asked::Notice),
        Name::Command => serde_json::from_str::<Restore>(body)
            .ok()
            .filter(|request| request.key == key)
            .and_then(|request| match request.command {
                Command::RestoreWindows => Some(Asked::Restore),
                Command::FocusMain => Some(Asked::FocusMain),
                command => command
                    .diagnostic()
                    .map(|(target, code)| Asked::PageDiagnostic(target, code)),
            }),
        Name::Chat => serde_json::from_str::<ChatAction>(body)
            .ok()
            .filter(|chat| chat.key == key)
            .map(|chat| Asked::Chat(chat.chat, chat.login)),
        Name::Raid => serde_json::from_str::<RaidAnswer>(body)
            .ok()
            .filter(|request| request.key == key)
            .map(|request| Asked::Raid(request.raid, request.answer)),
        Name::Frame => crate::runtime::frames::parse(key, body).map(Asked::Frame),
        Name::Press => serde_json::from_str::<Press>(body)
            .ok()
            .filter(|press| press.key == key)
            .map(|press| Asked::Press(press.plugin, press.press)),
        Name::Guest => serde_json::from_str::<crate::guest::Request>(body)
            .ok()
            .map(Asked::Guest),
        Name::Tabs => serde_json::from_str::<Tabs>(body)
            .ok()
            .filter(|request| request.valid(key) && accepts(request.revision))
            .map(|mut request| {
                for login in request.detached {
                    request.tabs.transfer(&login, true);
                }
                Asked::Tabs {
                    open: request.open,
                    saved: request.tabs,
                }
            }),
        Name::AudioFocus => super::AudioFocus::parse(key, body).map(Asked::AudioFocus),
        Name::PlaybackFailure => {
            super::PlaybackFailureMessage::parse(key, body).map(Asked::PlayerDiagnostic)
        }
        Name::Playing => serde_json::from_str::<Playing>(body)
            .ok()
            .filter(|update| update.key == key && update.playback.valid())
            .map(|update| Asked::Playing(update.playback)),
        Name::PaneWidths => super::panes::Request::parse(key, body).map(Asked::PaneWidths),
        Name::RenameWall => serde_json::from_str::<RenameWall>(body)
            .ok()
            .filter(|request| request.key == key)
            .map(|request| Asked::RenameWall(request.rename_wall)),
        Name::MoveSlot => SlotMove::parse(key, body).map(Asked::MoveSlot),
        Name::ConfirmGrow => ConfirmGrow::parse(key, body).map(Asked::ConfirmGrow),
        Name::Save => serde_json::from_str::<Save>(body)
            .ok()
            .filter(|save| save.key == key)
            .and_then(|save| {
                if save.valid(key) {
                    Some(Asked::Save(save))
                } else if save.audio_revision.is_some() && !save.channel_audio.is_empty() {
                    Some(Asked::RejectedAudioSave(save))
                } else {
                    None
                }
            }),
        Name::PinView
        | Name::ChatSources
        | Name::ChatPreferences
        | Name::RecentEmotes
        | Name::LiveChat => Some(Asked::Other),
        Name::PlayerPreferences => super::PlayerPatch::parse(body, key)
            .filter(|patch| {
                !matches!(
                    patch.player_preferences,
                    super::SelectionPatch::Shortcuts(_)
                )
            })
            .map(Asked::PlayerPatch),
        Name::ChannelSearch
        | Name::ChannelGroups
        | Name::Send
        | Name::Archive
        | Name::ColorPanel
        | Name::PlayerRequest
        | Name::DismissUpdate
        | Name::Opacity
        | Name::Plugins => None,
    }
    .unwrap_or(Asked::Refused)
}

fn elsewhere_script(logins: &[String]) -> String {
    let detail = serde_json::to_string(logins).unwrap();
    format!("window.dispatchEvent(new CustomEvent('cw-chat-elsewhere',{{detail:{detail}}}));")
}

#[derive(Default)]
pub(super) struct Report {
    pub(super) playing: Vec<String>,
    pub(super) background: Vec<String>,
    pub(super) layout: Option<(Vec<String>, usize, bool)>,
}

const GROW_INTERVAL: Duration = Duration::from_millis(250);
pub(super) const GROW_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const GROW_COMMIT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(PartialEq, Eq)]
enum GrowPhase {
    Reserved,
    Prepared,
    Approved { deadline: Instant },
}

pub(super) struct Grow {
    pub(super) wall: u8,
    pub(super) login: String,
    pub(super) ticket: String,
    requested: Instant,
    phase: GrowPhase,
}

impl Grow {
    fn deadline(&self) -> Instant {
        match self.phase {
            GrowPhase::Approved { deadline, .. } => deadline,
            _ => self.requested + GROW_TIMEOUT,
        }
    }
}

struct SwapCheckpoint {
    ticket: u64,
    cycle: u64,
    pair: [u8; 2],
    waiting: BTreeSet<u8>,
    accepted: bool,
    reply: std::sync::mpsc::Sender<bool>,
}

pub(super) struct Registry {
    scenes: std::collections::BTreeMap<u8, Scene>,
    bases: SentBases,
    changed: bool,
    places: OpenWalls,
    patrol_audio: Vec<u8>,
    audio_fallback: bool,
    audio_muted: bool,
    reopened: bool,
    pending_restore: BTreeSet<u8>,
    load_cycle: u64,
    locks: BTreeMap<u8, ChannelLocks>,
    full_walls: std::collections::BTreeSet<u8>,
    grow_requests: BTreeMap<String, Grow>,
    committed_grows: BTreeMap<u8, String>,
    grow_last: BTreeMap<String, Instant>,
    grow_serial: u64,
    placement_revision: u64,
    swap_serial: u64,
    checkpoint: Option<SwapCheckpoint>,
    pending_adds: BTreeMap<u8, (Instant, String)>,
    last_swaps: BTreeMap<u8, serde_json::Value>,
    dragged_slots: std::collections::BTreeMap<u8, DraggedSlot>,
    chats: Chats,
    raids: RaidAsks,
    quitting: bool,
}

impl Registry {
    pub(super) fn new(main: Scene, saved: Option<OpenFile>) -> Self {
        let places = OpenWalls::saved(saved);
        Self {
            scenes: [(MAIN, main)].into(),
            bases: SentBases::default(),
            changed: false,
            pending_restore: places.open.clone(),
            load_cycle: 0,
            places,
            patrol_audio: Vec::new(),
            audio_fallback: false,
            audio_muted: false,
            reopened: false,
            locks: Default::default(),
            full_walls: Default::default(),
            grow_requests: Default::default(),
            committed_grows: Default::default(),
            grow_last: Default::default(),
            grow_serial: 0,
            placement_revision: 0,
            swap_serial: 0,
            checkpoint: None,
            pending_adds: BTreeMap::new(),
            last_swaps: BTreeMap::new(),
            dragged_slots: Default::default(),
            chats: Chats::default(),
            raids: RaidAsks::default(),
            quitting: false,
        }
    }

    pub(super) fn validate_audio_focus(
        &mut self,
        dir: &std::path::Path,
        main: Option<&crate::wall::Wall>,
    ) {
        let secondary = crate::wall::Walls::read(dir);
        self.places.audio = self.places.audio.filter(|audio| {
            let wall = if audio.wall == MAIN {
                main
            } else if self.places.open.contains(&audio.wall) {
                secondary.wall(audio.wall)
            } else {
                None
            };
            wall.is_some_and(|wall| wall.has_visible_slot(audio.slot))
        });
        self.audio_fallback = self.places.audio.is_none();
    }

    pub(super) fn missing_audio_wall(&mut self, wall: u8) -> Vec<Action> {
        if !self.places.audio.is_some_and(|audio| audio.wall == wall) {
            return Vec::new();
        }
        let actions = self.set_audio_focus(wall, Some(0));
        self.audio_fallback = true;
        actions
    }



    pub(super) fn fill_audio_focus(&mut self, slot: u8) -> Vec<Action> {
        if !self.audio_fallback
            || !self
                .scenes
                .get(&MAIN)
                .is_some_and(|scene| !scene.patrolling() && usize::from(slot) <= scene.slots())
        {
            return Vec::new();
        }
        self.update_audio_focus(MAIN, Some(slot))
    }

    pub(super) fn audio_focus_script(&self) -> String {
        let detail = self.places.audio.map(|audio| {
            serde_json::json!({"wall":audio.wall,"slot":audio.slot,"muted":self.audio_muted})
        }).unwrap_or(serde_json::Value::Null);
        let patrol = self
            .patrol_audio
            .last()
            .map(u8::to_string)
            .unwrap_or("undefined".into());
        format!("window.__cwPatrolAudioWall={patrol}; window.__cwAudioFocus={detail}; window.dispatchEvent(new CustomEvent('cw-audio-focus',{{detail:window.__cwAudioFocus}}));")
    }

    pub(super) fn audio_focus_request(
        &mut self,
        wall: u8,
        request: super::AudioFocusRequest,
    ) -> Vec<Action> {
        match request {
            super::AudioFocusRequest::Select(slot) => self.set_audio_focus(wall, slot),
            super::AudioFocusRequest::Command(request) => {
                self.set_audio_focus(wall, Some(request.command))
            }
            super::AudioFocusRequest::Patrol(request) => self.patrol_audio(wall, request.patrol),
            super::AudioFocusRequest::Move(movement) => {
                let actions = self.move_audio_focus(wall, movement.from, wall, movement.to);
                if actions.is_empty() {
                    vec![Action::Script(wall, self.audio_focus_script())]
                } else {
                    actions
                }
            }
        }
    }

    pub(super) fn patrol_audio(&mut self, wall: u8, active: bool) -> Vec<Action> {
        let before = self.patrol_audio.last().copied();
        self.patrol_audio.retain(|&other| other != wall);
        if active {
            self.patrol_audio.push(wall);
        }
        if before == self.patrol_audio.last().copied() {
            return Vec::new();
        }
        vec![Action::AudioFocus(self.audio_focus_script())]
    }

    pub(super) fn set_audio_focus(&mut self, wall: u8, slot: Option<u8>) -> Vec<Action> {
        if slot.is_some_and(|slot| slot > 0) {
            self.patrol_audio.clear();
        }
        self.update_audio_focus(wall, slot)
    }

    fn update_audio_focus(&mut self, wall: u8, slot: Option<u8>) -> Vec<Action> {
        let before = self.places.audio;
        if !slot.is_some_and(|slot| slot > 0) && !before.is_some_and(|audio| audio.wall == wall) {
            return Vec::new();
        }
        if let Some(slot) = slot {
            self.places.audio = (slot > 0).then_some(AudioSelection { wall, slot });
        }
        self.audio_muted = slot.is_none();
        self.audio_fallback = false;
        let mut actions = self.saved(before != self.places.audio);
        actions.push(Action::AudioFocus(self.audio_focus_script()));
        actions
    }

    pub(super) fn move_audio_focus(
        &mut self,
        source: u8,
        from: u8,
        wall: u8,
        to: u8,
    ) -> Vec<Action> {
        if !transfer_audio(&mut self.places.audio, source, from, wall, to) {
            return Vec::new();
        }
        let mut actions = self.saved(true);
        actions.push(Action::AudioFocus(self.audio_focus_script()));
        actions
    }

    pub(super) fn finish_restore(&mut self, wall: u8) {
        self.changed |= self.pending_restore.remove(&wall);
    }

    pub(super) fn restored(&mut self, wall: u8, restored: bool) {
        if restored {
            self.finish_restore(wall);
        } else {
            self.load_cycle = self.load_cycle.wrapping_add(1);
            self.reject_grows(true, |request| request.wall == wall);
        }
        let scene = self.scenes.entry(wall).or_default();
        self.changed |= scene.ready != restored;
        scene.ready = restored;
    }

    pub(super) fn ready(&mut self, wall: u8, channels: Vec<String>, slots: usize) -> Vec<Action> {
        self.restored(wall, false);
        let mut actions = self.slots(
            wall,
            Report {
                layout: Some((channels, slots, false)),
                ..Report::default()
            },
        );
        actions.extend(self.patrol_audio(wall, false));
        actions.extend(self.remember(wall, true));
        self.bases.loaded(wall);
        actions
    }

    pub(super) fn closed(&mut self, wall: u8, guest: bool) -> Vec<Action> {
        if wall == MAIN || self.quitting {
            return Vec::new();
        }
        self.renderer_save(wall);
        self.finish_restore(wall);
        let mut actions = self.patrol_audio(wall, false);
        actions.extend(self.update_audio_focus(wall, Some(0)));
        self.full_walls.remove(&wall);
        self.invalidate_grows(wall);
        self.locks.remove(&wall);
        self.dragged_slots.retain(|source, drag| {
            drag.target != Some(wall) && (*source != wall || drag.target.is_some())
        });
        if self.remove(wall) {
            actions.extend(self.number());
        }
        actions.extend(self.remember(wall, false));
        if self.raids.wall == Some(wall) {
            self.raids.wall = None;
        }
        actions.push(Action::ForgetLayouts(wall));
        actions.push(Action::ForgetWindow(view(wall)));
        actions.extend(self.chats_closed(wall, guest));
        actions.push(Action::Elsewhere(None));
        actions
    }

    pub(super) fn quit(&mut self) {
        self.quitting = true;
    }

    pub(super) fn channel_locks(
        &mut self,
        wall: u8,
        saved: Option<&Wall>,
        slots: &Slots,
        patrol: bool,
    ) {
        let state = self.locks.entry(wall).or_default();
        if let Some(saved) = saved {
            state.slots.clone_from(&saved.locks);
            let scene = self.scenes.entry(wall).or_default();
            scene.hidden = saved.hidden_channels();
            scene.layout_locked = saved.layout_locked;
        }
        self.scenes
            .entry(wall)
            .or_default()
            .places(wall, slots.sequence(), &state.slots);
        state.locked.clear();
        state.unlocked.clear();
        if patrol || state.slots.is_empty() {
            return;
        }
        for (index, login) in slots.sequence().iter().enumerate() {
            if login.is_empty() {
                continue;
            }
            if state.slots.contains(&(index as u8 + 1)) {
                state.locked.insert(login.clone());
            } else {
                state.unlocked.insert(login.clone());
            }
        }
    }

    pub(super) fn raid(
        &mut self,
        detail: &serde_json::Value,
        follows: bool,
        asks: bool,
        now: i64,
    ) -> Vec<Action> {
        if !follows {
            return Vec::new();
        }
        if detail.get("from").is_none() {
            return vec![RaidAsks::send(MAIN, detail)];
        }
        if asks {
            let mut actions = Vec::new();
            if detail["from"] == detail["to"]
                || detail["timestamp"]
                    .as_str()
                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                    .is_none_or(|timestamp| timestamp.timestamp_millis().abs_diff(now) > 60_000)
            {
                return actions;
            }
            if let Some(login) = detail["from"].as_str() {
                for (&wall, state) in &self.locks {
                    if state.locked.contains(login) {
                        let mut notice = detail.clone();
                        notice["skipped"] = true.into();
                        actions.push(RaidAsks::send(wall, &notice));
                    }
                }
            }
            if shows_raid_source(detail, self.scenes.iter(), &self.locks) {
                actions.extend(self.raids.ask(detail, now));
            }
            return actions;
        }
        self.open()
            .into_iter()
            .map(|wall| RaidAsks::send(wall, detail))
            .collect()
    }

    pub(super) fn place_raids(&mut self, wall: Option<u8>, now: i64) -> Vec<Action> {
        let wall = wall.filter(|wall| self.scenes.contains_key(wall));
        self.raids.place(wall, now, |detail| {
            shows_raid_source(detail, self.scenes.iter(), &self.locks)
        })
    }

    pub(super) fn replay_raid_prompts(&self, wall: u8) -> Vec<Action> {
        if self.raids.wall != Some(wall) {
            return Vec::new();
        }
        self.raids
            .prompts
            .iter()
            .map(|prompt| RaidAsks::send(wall, &prompt.detail))
            .collect()
    }

    pub(super) fn has_raid_prompts(&self) -> bool {
        !self.raids.prompts.is_empty()
    }

    pub(super) fn raid_answer(
        &mut self,
        wall: u8,
        id: &str,
        answer: RaidChoice,
        now: i64,
    ) -> Vec<Action> {
        let Some(mut detail) = self.raids.answer(wall, id, answer) else {
            return Vec::new();
        };
        let mut actions: Vec<_> = self
            .raids
            .wall
            .into_iter()
            .map(|target| RaidAsks::withdraw(target, &detail))
            .collect();
        if answer == RaidChoice::Follow
            && detail["expires"].as_i64().is_some_and(|end| end > now)
            && shows_raid_source(&detail, self.scenes.iter(), &self.locks)
        {
            if let Some(fields) = detail.as_object_mut() {
                fields.remove("asked");
                fields.remove("expires");
                fields.insert("answered".to_owned(), true.into());
            }
            actions.extend(
                self.open()
                    .into_iter()
                    .map(|target| RaidAsks::send(target, &detail)),
            );
        }
        actions
    }

    pub(super) fn raids_clear(&mut self) {
        self.raids.prompts.clear();
    }

    pub(super) fn chat_home(&self, login: &str, guest: bool) -> u8 {
        self.chats.home(login, guest).unwrap_or(MAIN)
    }

    pub(super) fn chat_selected(&self, wall: u8, login: &str) -> bool {
        self.chats.selected(wall) == login
    }

    pub(super) fn chat_rendered(&self, login: &str) -> bool {
        self.chats.rendered(login)
    }

    pub(super) fn chat_known(&self, wall: u8) -> bool {
        self.chats.known(wall)
    }

    pub(super) fn chat_elsewhere(&self, wall: u8, login: &str) -> bool {
        self.chats.owner(login).is_some_and(|owner| owner != wall)
    }

    pub(super) fn chats_pending(&mut self, force: Option<u8>) -> Vec<(u8, String)> {
        self.open()
            .into_iter()
            .filter_map(|wall| {
                let logins = self.chats.pending(wall, force == Some(wall))?;
                Some((wall, elsewhere_script(&logins)))
            })
            .collect()
    }

    pub(super) fn chat_rooms(&mut self, wall: u8, rooms: Layout) -> Vec<Action> {
        let selected = rooms.selected.clone();
        let (previous, refused) = self.chats.report(wall, rooms);
        let mut actions = Vec::new();
        if previous != selected {
            actions.push(Action::Invalidate(previous));
            if wall != MAIN {
                actions.push(Action::ChatState(selected));
            }
        }
        actions.push(Action::Elsewhere(refused.then_some(wall)));
        actions
    }

    pub(super) fn chat_action(
        &mut self,
        wall: u8,
        action: crate::chat::Action,
        login: String,
        guest: bool,
    ) -> Vec<Action> {
        use crate::chat::Action::{Dock, Popout, Retire};
        if !crate::chat::valid_login(&login) {
            return Vec::new();
        }
        if !matches!(action, Dock) && self.chat_elsewhere(wall, &login) {
            return Vec::new();
        }
        let mut actions = vec![Action::Note("chat_action", "queued")];
        if guest {
            if let Some(earlier) = self.chats.ask(wall, &login) {
                actions.push(Action::Script(
                    earlier,
                    chat_result_script(&login, None, false),
                ));
            }
        }
        match action {
            Retire => actions.push(Action::CloseChat(login.clone())),
            Dock if guest => {}
            Dock => {
                let moved = self.chat_elsewhere(wall, &login);
                self.chats.claim(wall, &login);
                if moved {
                    actions.push(Action::Invalidate(login.clone()));
                }
                actions.push(Action::Elsewhere(None));
            }
            Popout => {}
        }
        actions.push(Action::Window(action, login));
        actions
    }

    pub(super) fn restore(
        &mut self,
        wall: u8,
        key: &str,
        session: &Session,
        revision: Option<u64>,
        saved: Option<Layout>,
        force: bool,
    ) -> (String, Vec<Action>) {
        let mut script = format!(
            "window.casterWallSession={}; window.dispatchEvent(new Event('cw-wall-session'));",
            serde_json::to_string(session).unwrap()
        );
        let mut reopen = Vec::new();
        if let Some(revision) = revision {
            if let Some(saved) = saved.filter(|_| !self.chats.known(wall)) {
                self.chats.report(wall, saved);
                reopen = self.chats.rooms(wall).detached;
            }
            let key = serde_json::to_string(key).unwrap();
            let rooms = serde_json::to_string(&self.chats.rooms(wall)).unwrap();
            script += &tabs_script(&key, revision);
            script += &format!(
                " window.dispatchEvent(new CustomEvent('cw-restore-chat',{{detail:{rooms}}}));"
            );
        }
        if let Some(logins) = self.chats.pending(wall, force) {
            script += " ";
            script += &elsewhere_script(&logins);
        }
        let reopen = reopen
            .into_iter()
            .map(|login| Action::Window(crate::chat::Action::Popout, login))
            .collect();
        (script, reopen)
    }

    fn chats_closed(&mut self, wall: u8, guest: bool) -> Vec<Action> {
        let (rooms, asked) = self.chats.close(wall, guest);
        let retire = rooms
            .detached
            .iter()
            .chain(&asked)
            .map(|login| Action::Window(crate::chat::Action::Retire, login.clone()));
        let mut actions: Vec<Action> = retire.collect();
        actions.extend(
            rooms
                .tabs
                .into_iter()
                .chain(rooms.detached)
                .map(Action::CloseChat),
        );
        actions
    }

    pub(super) fn chats_forget_asked(&mut self) {
        self.chats.forget_asked();
    }

    pub(super) fn chats_clear(&mut self) {
        self.chats.clear();
    }

    fn remember(&mut self, wall: u8, open: bool) -> Vec<Action> {
        let changed = if open {
            self.places.opened(wall)
        } else {
            self.places.closed(wall)
        };
        self.saved(changed)
    }

    fn saved(&self, changed: bool) -> Vec<Action> {
        if changed {
            vec![Action::SaveOpen(self.places.file())]
        } else {
            Vec::new()
        }
    }

    pub(super) fn place(&self, wall: u8) -> Option<Place> {
        self.places.place(wall).cloned()
    }

    pub(super) fn placed(&mut self, wall: u8, place: Place) -> Vec<Action> {
        let changed = self.places.placed(wall, place);
        self.saved(changed)
    }

    pub(super) fn reopen(&mut self) -> Vec<Action> {
        if std::mem::replace(&mut self.reopened, true) {
            return Vec::new();
        }
        self.places.list().into_iter().map(Action::Open).collect()
    }

    pub(super) fn scene(&mut self) -> Option<Scene> {
        std::mem::take(&mut self.changed).then(|| {
            let mut scene = Scene::merged(self.scenes.values());
            scene.ready &= self.pending_restore.is_empty();
            scene.load_cycle = self.load_cycle;
            scene.placement_revision = self.placement_revision;
            scene
        })
    }

    fn counts(&self) -> Vec<(u8, usize)> {
        self.scenes
            .iter()
            .map(|(&wall, scene)| (wall, scene.slots()))
            .collect()
    }

    fn base(&self, wall: u8) -> usize {
        bases(&self.counts())
            .into_iter()
            .find_map(|(other, base)| (other == wall).then_some(base))
            .unwrap_or_default()
    }

    pub(super) fn open(&self) -> Vec<u8> {
        self.scenes.keys().copied().collect()
    }



    pub(super) fn report(&mut self, wall: u8, report: Report) {
        let scene = self.scenes.entry(wall).or_default();
        if let Some((channels, slots, patrol)) = report.layout {
            scene.layout(channels, patrol);
            scene.size(slots);
        }
        scene.playback(report.playing, report.background);
        self.changed = true;
    }

    fn remove(&mut self, wall: u8) -> bool {
        let removed = self.scenes.remove(&wall).is_some();
        self.changed |= removed;
        removed
    }

    pub(super) fn number(&mut self) -> Vec<Action> {
        self.bases
            .changed(&bases(&self.counts()))
            .into_iter()
            .map(|(wall, base)| Action::Script(wall, base_script(base)))
            .collect()
    }

    pub(super) fn slots(&mut self, wall: u8, report: Report) -> Vec<Action> {
        self.report(wall, report);
        self.number()
    }

    pub(super) fn waiting(&self, wall: u8) -> bool {
        self.bases.waiting(wall)
    }

    pub(super) fn arrived(&mut self, wall: u8) -> Option<usize> {
        let base = self.base(wall);
        self.bases.heard(wall, base).then_some(base)
    }

    pub(super) fn apply_slots(
        &mut self,
        wall: u8,
        saved: Option<&Wall>,
        slots: Slots,
        patrol: bool,
        report: Report,
        restored: bool,
        grow: Option<(&str, &str, u8)>,
        persist: impl FnOnce(&Wall) -> bool,
    ) -> Option<Vec<Action>> {
        if let Some((plugin, ticket, position)) = grow {
            let state = saved?;
            let index = usize::from(position.checked_sub(1)?);
            let proposed = state.slots();
            if patrol
                || !restored
                || proposed.len() != slots.len()
                || self
                    .scenes
                    .get(&wall)
                    .is_none_or(|scene| scene.layout_locked != state.layout_locked)
                || proposed.sequence().get(index) != slots.sequence().get(index)
                || !self.validate_grow(plugin, ticket, wall, position, &slots, Instant::now())
                || !persist(state)
            {
                return None;
            }
        } else if restored && (saved.is_some() || patrol) {
            self.invalidate_grows(wall);
        }
        self.restored(wall, restored);
        self.channel_locks(wall, saved, &slots, patrol);
        self.full(wall, slots.full());
        let actions = self.slots(wall, report);
        if let Some((plugin, ticket, position)) = grow {
            self.complete_grow(wall, ticket, plugin, position);
        }
        Some(actions)
    }

    fn grow_ready(&self) -> bool {
        !self.quitting
            && self.pending_restore.is_empty()
            && self
                .scenes
                .values()
                .all(|scene| scene.ready && !scene.patrolling())
    }

    pub(super) fn stream_removed(
        &self,
        wall: u8,
        channel: Option<&str>,
        session: &Session,
        request: &crate::live_chat::Request,
    ) -> Option<Vec<(u8, String)>> {
        let crate::live_chat::Request::StreamRemoved { login, owner, id } = request else {
            return None;
        };
        if channel.is_some() || session.owner.as_deref() != Some(owner) {
            return None;
        }
        let target = self.removed_stream_chat(wall, login);
        let script = |detail: serde_json::Value| {
            format!("window.dispatchEvent(new CustomEvent('cw-stream-chat-retired',{{detail:{detail}}}));")
        };
        let mut replies = Vec::new();
        if let Some(other) = target.filter(|target| *target != wall) {
            replies.push((
                other,
                script(serde_json::json!({"owner":owner,"login":login})),
            ));
        }
        replies.push((
            wall,
            script(serde_json::json!({
                "owner":owner,"id":id,"login":(target == Some(wall)).then_some(login)
            })),
        ));
        Some(replies)
    }

    fn removed_stream_chat(&self, wall: u8, login: &str) -> Option<u8> {
        (!self.has_channel(login)).then(|| self.chats.owner(login).unwrap_or(wall))
    }

    fn has_channel(&self, login: &str) -> bool {
        self.scenes.values().any(|scene| {
            scene
                .channels()
                .iter()
                .chain(&scene.hidden)
                .any(|channel| channel == login)
        })
    }

    pub(super) fn layout_refusal_wall(&self, all_walls: bool) -> Option<u8> {
        self.scenes
            .iter()
            .find(|(wall, scene)| {
                (all_walls || **wall == MAIN)
                    && scene.ready
                    && !scene.patrolling()
                    && scene.refuses_layout_add()
            })
            .map(|(&wall, _)| wall)
    }

    pub(super) fn reserve_grow(
        &mut self,
        plugin: &str,
        login: &str,
        now: Instant,
    ) -> Result<String, &'static str> {
        self.expire_grows(now);
        self.grow_last
            .retain(|_, last| now.duration_since(*last) < GROW_INTERVAL);
        if self.grow_last.contains_key(plugin) || self.grow_requests.contains_key(plugin) {
            return Err("busy");
        }
        self.grow_last.insert(plugin.into(), now);
        if !self.grow_ready() {
            return Err("wait");
        }
        if self.has_channel(login) {
            return Err("duplicate");
        }
        if self
            .grow_requests
            .values()
            .any(|request| request.login == login)
        {
            return Err("busy");
        }
        let wall = self
            .scenes
            .iter()
            .find(|(_, scene)| scene.can_grow())
            .map(|(&wall, _)| wall)
            .ok_or("full")?;
        if self
            .grow_requests
            .values()
            .any(|request| request.wall == wall)
        {
            return Err("busy");
        }
        self.grow_serial = self.grow_serial.wrapping_add(1);
        let ticket = self.grow_serial.to_string();
        self.grow_requests.insert(
            plugin.into(),
            Grow {
                wall,
                login: login.into(),
                ticket: ticket.clone(),
                requested: now,
                phase: GrowPhase::Reserved,
            },
        );
        Ok(ticket)
    }

    fn reject_grows(&mut self, retry: bool, reject: impl Fn(&Grow) -> bool) {
        self.grow_requests.retain(|plugin, request| {
            if !reject(request) {
                return true;
            }
            crate::runtime::grow_refused(plugin, &request.login, retry);
            false
        });
    }

    pub(super) fn expire_grows(&mut self, now: Instant) {
        self.reject_grows(false, |request| now >= request.deadline());
    }

    fn invalidate_grows(&mut self, wall: u8) {
        self.reject_grows(false, |request| request.wall == wall);
    }

    pub(super) fn refuse_prepared_grow(&mut self, wall: u8, ticket: &str, retry: bool) {
        self.reject_grows(retry, |request| {
            request.wall == wall && request.ticket == ticket && request.phase == GrowPhase::Prepared
        });
    }

    pub(super) fn grow_outcome(&mut self, wall: u8, ticket: &str) -> bool {
        self.reject_grows(!self.grow_ready(), |request| {
            request.wall == wall && request.ticket == ticket
        });
        self.committed_grows
            .get(&wall)
            .is_some_and(|last| last == ticket)
    }

    fn complete_grow(&mut self, wall: u8, ticket: &str, plugin: &str, position: u8) {
        let request = self.grow_requests.remove(plugin).unwrap();
        self.committed_grows.insert(wall, ticket.into());
        self.placement_revision += 1;
        crate::runtime::grow_placed(
            plugin,
            wall,
            position,
            &request.login,
            self.placement_revision,
        );
    }

    fn grow_valid(&self, request: &Grow, now: Instant) -> bool {
        now < request.deadline()
            && self.grow_ready()
            && !self.has_channel(&request.login)
            && self.scenes.get(&request.wall).is_some_and(Scene::can_grow)
    }

    pub(super) fn prepare_grow(
        &mut self,
        plugin: &str,
        ticket: &str,
        now: Instant,
    ) -> Option<&Grow> {
        let request = self
            .grow_requests
            .get(plugin)
            .filter(|request| request.ticket == ticket && request.phase == GrowPhase::Reserved)?;
        if !self.grow_valid(request, now) {
            self.reject_grows(!self.grow_ready(), |request| request.ticket == ticket);
            return None;
        }
        let request = self.grow_requests.get_mut(plugin)?;
        request.phase = GrowPhase::Prepared;
        Some(request)
    }

    pub(super) fn confirm_grow(&mut self, wall: u8, ticket: &str, now: Instant) -> Option<String> {
        let (plugin, request) = self.grow_requests.iter().find(|(_, request)| {
            request.ticket == ticket && request.wall == wall && request.phase == GrowPhase::Prepared
        })?;
        let plugin = plugin.clone();
        if !self.grow_valid(request, now) {
            self.reject_grows(!self.grow_ready(), |request| request.ticket == ticket);
            return None;
        }
        self.grow_requests.get_mut(&plugin)?.phase = GrowPhase::Approved {
            deadline: now + GROW_COMMIT_TIMEOUT,
        };
        Some(plugin)
    }

    fn validate_grow(
        &self,
        plugin: &str,
        ticket: &str,
        wall: u8,
        position: u8,
        visible: &Slots,
        now: Instant,
    ) -> bool {
        let Some(request) = self.grow_requests.get(plugin).filter(|request| {
            request.ticket == ticket
                && request.wall == wall
                && matches!(request.phase, GrowPhase::Approved { .. })
        }) else {
            return false;
        };
        self.grow_valid(request, now)
            && self.scenes.get(&wall).is_some_and(|scene| {
                scene.matches_grow(position, &request.login, visible.sequence())
            })
    }

    pub(super) fn command(
        &self,
        command: &serde_json::Value,
    ) -> Result<Vec<(u8, serde_json::Value)>, &'static str> {
        if self.quitting {
            return Err("unavailable");
        }
        let counts = self.counts();
        if command["kind"] == "layout"
            && self
                .scenes
                .get(&MAIN)
                .is_some_and(|scene| scene.layout_locked)
        {
            return Err("locked");
        }
        if command["kind"] == "add"
            && command["slot"].is_null()
            && self.scenes.get(&MAIN).is_some_and(|scene| {
                scene.ready && !scene.patrolling() && scene.refuses_layout_add()
            })
        {
            return Err("full");
        }
        if command["kind"] != "swap" {
            let routed = route(&counts, command);
            if self
                .checkpoint
                .as_ref()
                .is_some_and(|check| routed.iter().any(|(wall, _)| check.pair.contains(wall)))
            {
                return Err("wait");
            }
            return Ok(routed);
        }
        let (source, from) = locate_slot(&counts, &command["from"]).ok_or("unavailable")?;
        let (target, to) = locate_slot(&counts, &command["to"]).ok_or("unavailable")?;
        let login = |wall, slot: usize| {
            let scene = self.scenes.get(&wall).ok_or("unavailable")?;
            if !scene.ready || scene.patrolling() || self.pending_restore.contains(&wall) {
                return Err("wait");
            }
            scene.swap_login(slot)
        };
        let first = login(source, from)?;
        let second = login(target, to)?;
        if first == second {
            return Ok(Vec::new());
        }
        if self.checkpoint.is_some()
            || [source, target]
                .iter()
                .any(|wall| self.pending_adds.contains_key(wall))
            || self.dragged_slots.iter().any(|(wall, drag)| {
                drag.started.elapsed() < Duration::from_secs(60)
                    && ([source, target].contains(wall)
                        || drag.target.is_some_and(|to| [source, target].contains(&to)))
            })
        {
            return Err("wait");
        }
        if source == target {
            return Ok(route(&counts, command));
        }
        Ok(vec![
            (
                source,
                serde_json::json!({"kind":"replaceswap","slot":from,"expected":first,"login":second}),
            ),
            (
                target,
                serde_json::json!({"kind":"replaceswap","slot":to,"expected":second,"login":first}),
            ),
        ])
    }

    pub(super) fn checkpoint(
        &mut self,
        pair: [u8; 2],
    ) -> Result<(u64, std::sync::mpsc::Receiver<bool>), &'static str> {
        if self.checkpoint.is_some() || pair.iter().any(|wall| self.pending_adds.contains_key(wall))
        {
            return Err("wait");
        }
        self.swap_serial += 1;
        let (reply, receive) = std::sync::mpsc::channel();
        self.checkpoint = Some(SwapCheckpoint {
            ticket: self.swap_serial,
            cycle: self.load_cycle,
            pair,
            waiting: pair.into(),
            accepted: true,
            reply,
        });
        Ok((self.swap_serial, receive))
    }

    pub(super) fn checked_in(&mut self, wall: u8, ticket: u64, ready: bool) {
        if let Some(check) = &mut self.checkpoint {
            if check.ticket != ticket || !check.pair.contains(&wall) || !check.accepted {
                return;
            }
            if !ready || check.waiting.remove(&wall) {
                check.accepted = ready;
                let _ = check.reply.send(ready);
            }
        }
    }

    pub(super) fn renderer_save(&mut self, wall: u8) {
        if let Some(check) = self
            .checkpoint
            .as_mut()
            .filter(|check| check.accepted && check.pair.contains(&wall))
        {
            check.accepted = false;
            let _ = check.reply.send(false);
        }
    }

    pub(super) fn end_checkpoint(&mut self) -> bool {
        self.checkpoint.take().is_some_and(|check| {
            check.accepted && check.cycle == self.load_cycle && check.waiting.is_empty()
        })
    }

    pub(super) fn open_file(&self) -> OpenPlaces {
        self.places.file()
    }

    pub(super) fn commit_swap(
        &mut self,
        dir: &std::path::Path,
        command: &serde_json::Value,
        commands: &mut [(u8, serde_json::Value)],
        ticket: u64,
    ) -> Result<(Vec<Action>, bool), &'static str> {
        if self.command(command)? != commands {
            return Err("wait");
        }
        let [(source, first), (target, second)] = commands else {
            return Err("wait");
        };
        let from = crate::wall::SwapSlot {
            wall: *source,
            slot: first["slot"].as_u64().ok_or("wait")? as u8,
            expected: first["expected"].as_str().ok_or("wait")?,
        };
        let to = crate::wall::SwapSlot {
            wall: *target,
            slot: second["slot"].as_u64().ok_or("wait")? as u8,
            expected: second["expected"].as_str().ok_or("wait")?,
        };
        let focus_wall = if from.expected.is_empty() {
            *source
        } else {
            *target
        };
        let open = self.swap_open(&from, &to);
        let published =
            crate::wall::swap_saved_slots(dir, from, to, open.clone()).map_err(|code| {
                if code == "unavailable" {
                    "rejected"
                } else {
                    code
                }
            })?;
        let actions = self.commit_swap_audio(&open);
        let audio_follows = super::read_player(dir).audio_follows_selection;
        for ((wall, leg), saved) in commands.iter_mut().zip(published.walls) {
            leg["ticket"] = ticket.into();
            self.commit_swap_slot(*wall, &saved);
            leg["revision"] = (self.swap_revision(*wall) + 1).into();
            leg["focus"] = (audio_follows && *wall == focus_wall).into();
            self.last_swaps.insert(*wall, leg.clone());
        }
        Ok((actions, published.durable))
    }

    fn swap_open(
        &self,
        first: &crate::wall::SwapSlot,
        second: &crate::wall::SwapSlot,
    ) -> OpenPlaces {
        let mut file = self.open_file();
        for (from, to) in [(first, second), (second, first)] {
            if !from.expected.is_empty()
                && transfer_audio(&mut file.audio, from.wall, from.slot, to.wall, to.slot)
            {
                break;
            }
        }
        file
    }

    fn commit_swap_audio(&mut self, open: &OpenPlaces) -> Vec<Action> {
        if self.places.audio == open.audio {
            return Vec::new();
        }
        self.places.audio = open.audio;
        vec![Action::AudioFocus(self.audio_focus_script())]
    }

    pub(super) fn swap_revision(&self, wall: u8) -> u32 {
        self.last_swaps
            .get(&wall)
            .and_then(|leg| leg["revision"].as_u64())
            .unwrap_or_default() as u32
    }

    pub(super) fn swap_outcome(&mut self, wall: u8, ticket: u64) -> serde_json::Value {
        self.checked_in(wall, ticket, false);
        self.last_swaps
            .get(&wall)
            .filter(|leg| leg["ticket"] == ticket)
            .cloned()
            .unwrap_or_else(|| serde_json::json!({"kind":"cancelswap","ticket":ticket}))
    }

    fn commit_swap_slot(&mut self, wall: u8, state: &Wall) {
        let slots = state.slots();
        self.invalidate_grows(wall);
        self.channel_locks(wall, Some(state), &slots, false);
        self.full(wall, slots.full());
        let report = Playback::default().report(Some((slots.visible_logins(), slots.len(), false)));
        self.report(wall, report);
    }

    pub(super) fn chat_channel_state(&self, wall: u8, login: &str) -> (bool, bool) {
        self.scenes.get(&wall).map_or((false, false), |scene| {
            (
                scene.channels().iter().any(|channel| channel == login),
                scene.patrolling(),
            )
        })
    }

    pub(super) fn begin_add(
        &mut self,
        wall: u8,
        login: &str,
        started: Instant,
    ) -> Option<Vec<Action>> {
        if self.pending_adds.contains_key(&wall)
            || self
                .checkpoint
                .as_ref()
                .is_some_and(|check| check.pair.contains(&wall))
        {
            return None;
        }
        if crate::chat::valid_login(login)
            && self.chat_channel_state(wall, login) == (false, false)
            && !self.quitting
            && self
                .scenes
                .get(&wall)
                .is_some_and(Scene::refuses_layout_add)
        {
            return Some(vec![Action::Script(
                wall,
                layout_refusal_script(login, true),
            )]);
        }
        let actions = self.add_chat_channel(wall, login);
        if !actions.is_empty() {
            self.pending_adds.insert(wall, (started, login.to_owned()));
        }
        Some(actions)
    }

    pub(super) fn saving_add(&self, wall: u8, state: Option<&Wall>) -> Option<Instant> {
        let (started, login) = self.pending_adds.get(&wall)?;
        state?
            .slots()
            .sequence()
            .contains(login)
            .then_some(*started)
    }

    pub(super) fn finish_add(&mut self, wall: u8, started: Instant) -> bool {
        if !self
            .pending_adds
            .get(&wall)
            .is_some_and(|pending| pending.0 == started)
        {
            return false;
        }
        self.pending_adds.remove(&wall);
        true
    }

    fn add_chat_channel(&self, wall: u8, login: &str) -> Vec<Action> {
        if !self.quitting
            && self.scenes.contains_key(&wall)
            && !self.full_walls.contains(&wall)
            && crate::chat::valid_login(login)
            && self.chat_channel_state(wall, login) == (false, false)
        {
            let detail = serde_json::to_string(login).unwrap();
            vec![Action::Script(wall, format!("window.dispatchEvent(new CustomEvent('cw-chat-wall-add',{{detail:{detail}}}));"))]
        } else {
            Vec::new()
        }
    }

    pub(super) fn accepts_move(&self, wall: u8, token: &str, position: u8, slots: &Slots) -> bool {
        self.dragged_slots.iter().any(|(source, drag)| {
            drag.target == Some(wall)
                && drag.token == token
                && !self.quitting
                && drag.started.elapsed() < Duration::from_secs(60)
                && self.scenes.get(source).is_none_or(|scene| {
                    scene.patrolling()
                        || scene.swap_login(usize::from(drag.slot)) == Ok(drag.login.as_str())
                })
                && position > 0
                && slots.sequence().get(usize::from(position - 1)) == Some(&drag.login)
                && !self
                    .locks
                    .get(source)
                    .is_some_and(|locks| locks.slots.contains(&drag.slot))
        })
    }

    pub(super) fn move_slot(&mut self, wall: u8, request: SlotMove) -> Vec<Action> {
        if self.quitting {
            return Vec::new();
        }
        self.dragged_slots.retain(|_, drag| {
            drag.started.elapsed().as_secs() < 60
                || matches!(&request,SlotMove::Finish{token,..} if drag.token==*token)
        });
        let Some(scene) = self.scenes.get(&wall) else {
            return Vec::new();
        };
        let locked = |wall: &u8, slot| {
            self.locks
                .get(wall)
                .is_some_and(|state| state.slots.contains(&slot))
        };
        match request {
            SlotMove::Cancel { token } => {
                if self
                    .dragged_slots
                    .get(&wall)
                    .is_some_and(|drag| drag.token == token && drag.target.is_none())
                {
                    self.dragged_slots.remove(&wall);
                }
                Vec::new()
            }
            SlotMove::Reject { token } => {
                self.dragged_slots
                    .retain(|_, drag| drag.token != token || drag.target != Some(wall));
                Vec::new()
            }
            SlotMove::Start { token, slot, login } => {
                if !self
                    .dragged_slots
                    .get(&wall)
                    .is_some_and(|drag| drag.target.is_some())
                    && !scene.patrolling()
                    && slot > 0
                    && !locked(&wall, slot)
                    && usize::from(slot) <= scene.slots()
                    && scene.channels().contains(&login)
                {
                    self.dragged_slots.insert(
                        wall,
                        DraggedSlot {
                            token,
                            slot,
                            login,
                            target: None,
                            started: std::time::Instant::now(),
                        },
                    );
                }
                Vec::new()
            }
            SlotMove::Drop { token, slot } => {
                let Some((&source, drag)) = self
                    .dragged_slots
                    .iter_mut()
                    .find(|(_, drag)| drag.token == token && drag.target.is_none())
                else {
                    return Vec::new();
                };
                if source == wall
                    || scene.patrolling()
                    || locked(&wall, slot)
                    || usize::from(slot) > scene.slots()
                    || locked(&source, drag.slot)
                    || !self.scenes.get(&source).is_some_and(|scene| {
                        !scene.patrolling()
                            && usize::from(drag.slot) <= scene.slots()
                            && scene.channels().contains(&drag.login)
                    })
                {
                    self.dragged_slots.remove(&source);
                    return Vec::new();
                }
                drag.target = Some(wall);
                drag.started = Instant::now();
                let detail = serde_json::json!({"token":token,"slot":slot,"login":drag.login});
                vec![Action::Script(wall, format!("window.dispatchEvent(new CustomEvent('cw-slot-move-place',{{detail:{detail}}}));"))]
            }
            SlotMove::Finish { token, slot } => {
                let Some((&source, drag)) = self
                    .dragged_slots
                    .iter()
                    .find(|(_, drag)| drag.token == token && drag.target == Some(wall))
                else {
                    return Vec::new();
                };
                let undo = locked(&source, drag.slot);
                if !undo
                    && (!scene.channels().contains(&drag.login)
                        || slot.is_some_and(|slot| usize::from(slot) > scene.slots()))
                {
                    return Vec::new();
                }
                let drag = self.dragged_slots.remove(&source).unwrap();
                let detail = serde_json::json!({"token":token,"undo":undo});
                let mut actions = vec![Action::Script(wall, format!("window.dispatchEvent(new CustomEvent('cw-slot-move-result',{{detail:{detail}}}));"))];
                if undo {
                    return actions;
                }
                if let Some(slot) = slot {
                    actions.extend(self.move_audio_focus(source, drag.slot, wall, slot));
                }
                actions.push(Action::ClearMovedSlot(source, drag.slot, drag.login));
                actions
            }
        }
    }

    pub(super) fn full(&mut self, wall: u8, full: bool) {
        if full {
            self.full_walls.insert(wall);
        } else {
            self.full_walls.remove(&wall);
        }
    }

    pub(super) fn targets(&self) -> String {
        let targets: Vec<_> = std::iter::once(MAIN)
            .chain(SECONDARY)
            .filter_map(|number| {
                self.scenes.get(&number).map(|scene| {
                    serde_json::json!({
                        "number":number,
                        "channels":scene.channels(),
                        "patrol":scene.patrolling(),
                        "full":self.full_walls.contains(&number) && !scene.layout_locked
                    })
                })
            })
            .collect();
        let detail = serde_json::to_string(&targets).unwrap();
        format!("window.dispatchEvent(new CustomEvent('cw-wall-targets',{{detail:{detail}}}));")
    }
}


