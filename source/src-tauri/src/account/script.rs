use serde_json::Value;

#[derive(Clone, Copy)]
pub(super) enum Kind<'a> {
    Main,
    Wall { titles: &'a str, names: &'a str },
}

pub(super) struct Load<'a> {
    pub(super) key: &'a str,
    pub(super) wall: &'a str,
    pub(super) panes: super::panes::Widths,
    pub(super) player: &'a Value,
}

#[derive(Clone, Copy, PartialEq)]
enum From {
    Both,
    Main,
    Wall,
}

enum Part {
    Pin,
    Sources,
    Pins,
    Post(&'static str, &'static str, &'static str, From),
    Player,
    Saved,
    LiveChat,
    Account,
}

const PARTS: [Part; 24] = [
    Part::Pin,
    Part::Sources,
    Part::Post(
        "casterPluginPress",
        "(plugin,press)",
        "plugin,press",
        From::Both,
    ),
    Part::Pins,
    Part::Post("casterGuest", "(nonce,guest)", "nonce,guest", From::Both),
    Part::Post(
        "casterChannelSearch",
        "(owner,nonce,channel_search)",
        "owner,nonce,channel_search",
        From::Main,
    ),
    Part::Post(
        "casterChannelGroups",
        "(owner,channel_groups)",
        "owner,channel_groups",
        From::Main,
    ),
    Part::Post(
        "casterPlaying",
        "(playing,backgroundPlaying=[],firstPlayingSlot)",
        "playback:{playing,backgroundPlaying,firstPlayingSlot}",
        From::Both,
    ),
    Part::Post(
        "casterPlaybackFailure",
        "playback_failure",
        "playback_failure",
        From::Both,
    ),
    Part::Player,
    Part::Saved,
    Part::Post(
        "casterWallNotice",
        "(text,status)",
        "notice:{text,status}",
        From::Wall,
    ),
    Part::Post("casterChat", "(chat,login)", "chat,login", From::Both),
    Part::Account,
    Part::Post(
        "casterDismissUpdate",
        "dismiss_update",
        "dismiss_update",
        From::Main,
    ),
    Part::Post("casterRaid", "(raid,answer)", "raid,answer", From::Both),
    Part::Post(
        "casterSendWall",
        "(wall,login)",
        "send:{wall,login}",
        From::Main,
    ),
    Part::Post(
        "casterRenameWall",
        "(rename_wall)",
        "rename_wall",
        From::Both,
    ),
    Part::Post(
        "casterSavePaneWidths",
        "(pane_widths)",
        "pane_widths",
        From::Both,
    ),
    Part::Post("casterMoveSlot", "(move_slot)", "move_slot", From::Both),
    Part::Post(
        "casterConfirmGrow",
        "(confirm_grow)",
        "confirm_grow",
        From::Both,
    ),
    Part::Post(
        "casterAudioFocus",
        "(audio_focus)",
        "audio_focus",
        From::Both,
    ),
    Part::Post(
        "casterStreamRemoved",
        "(login,owner,id)",
        "live_chat:{action:'streamremoved',login,owner,id}",
        From::Both,
    ),
    Part::LiveChat,
];

const READY: &str = "window.dispatchEvent(new Event('cw-ready'));";

fn post(key: &str, message: &str) -> String {
    format!("window.ipc.postMessage(JSON.stringify({{key:{key},{message}}}))")
}

fn define(name: &str, value: &str) -> String {
    format!("if (!window.{name}) Object.defineProperty(window,'{name}',{{value:{value}}});")
}

fn part(part: &Part, kind: Kind, load: &Load, key: &str) -> Option<String> {
    let main = matches!(kind, Kind::Main);
    Some(match part {
        Part::Pin => crate::window_pin::init(load.key),
        Part::Sources => crate::twitch::search::sources::init(load.key),
        Part::Pins => crate::live_chat::viewer_pins::init(load.key),
        Part::Post(_, _, _, from) if *from == if main { From::Wall } else { From::Main } => {
            return None;
        }
        Part::Post(name, arguments, message, _) => {
            define(name, &format!("{arguments}=>{}", post(key, message)))
        }
        Part::Account => {
            let send = post(key, "command");
            let value = if main {
                format!("command=>{send}")
            } else {
                let allowed = super::messages::message(super::messages::Name::Command)
                    .only(super::messages::Window::Wall)
                    .unwrap_or_default();
                let allowed = serde_json::to_string(allowed).unwrap();
                format!("command=>{{if ({allowed}.includes(command)) {send}}}")
            };
            define("casterAccount", &value)
        }
        Part::Player => {
            let save = if main {
                format!(
                    "(preferences,shortcut_request)=>{}",
                    post(key, "player_preferences:preferences,shortcut_request")
                )
            } else {
                format!(
                    "(preferences,shortcut_request)=>{{if (Object.keys(preferences).length === 1 && ['audio_follows_selection','enlarge_selected_slot'].some(field=>typeof preferences[field] === 'boolean')) {}}}",
                    post(key, "player_preferences:preferences,shortcut_request")
                )
            };
            define(
                "casterPlayer",
                &format!("{{...{},save:{save}}}", load.player),
            )
        }
        Part::Saved => {
            let panes = serde_json::to_string(&load.panes).unwrap();
            let initial = serde_json::to_string(load.wall).unwrap();
            let lists = match kind {
                Kind::Main => String::new(),
                Kind::Wall { titles, names } => {
                    format!(" window.casterWallTitles={titles}; window.casterWallNames={names};")
                }
            };
            let save = post(
                key,
                "wall,visible,patrol,playback,channel_audio,audio_revision,change_source,wall_revision:window.__cwWallRevision,shortcut_request",
            );
            format!("if (!window.casterSaveWall) {{ window.casterPaneWidths={panes}; window.casterInitialWall=JSON.parse({initial});{lists} Object.defineProperty(window,'casterSaveWall',{{value:(wall,visible,patrol,playback,channel_audio,audio_revision,change_source,shortcut_request)=>{save}}}); }}")
        }
        Part::LiveChat => {
            let (preferences, recent, chat) = (
                format!("{{key:{key},chat_preferences:request.value,shortcut_request:request.shortcutRequest}}"),
                format!("{{key:{key},recent_emotes:request.item}}"),
                format!("{{key:{key},live_chat:request}}"),
            );
            define("casterLiveChat", &format!("request=>window.ipc.postMessage(JSON.stringify(request.action === 'preferences' ? {preferences} : request.action === 'recent' ? {recent} : {chat}))"))
        }
    })
}

pub(super) fn load(kind: Kind, load: &Load) -> String {
    with_frames(kind, load, crate::runtime::frames::enabled())
}

pub(super) fn with_frames(kind: Kind, load: &Load, enabled: bool) -> String {
    let key = serde_json::to_string(load.key).unwrap();
    let mut functions = PARTS
        .iter()
        .filter_map(|each| part(each, kind, load, &key))
        .collect::<Vec<_>>()
        .join(" ");
    if enabled {
        functions.push_str(&define(
            "casterFrame",
            &format!("frame=>{}", post(&key, "frame")),
        ));
    }
    match kind {
        Kind::Main => format!("{functions} {READY}"),
        Kind::Wall { .. } => format!("if (!window.casterSaveWall) {{ {functions} }} {READY}"),
    }
}


