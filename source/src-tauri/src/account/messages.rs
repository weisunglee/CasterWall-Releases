use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Window {
    Main,
    Wall,
    Chat,
    GuestChat,
    Settings,
}



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Name {
    Guest,
    ChannelSearch,
    ChannelGroups,
    PinView,
    ChatSources,
    Pin,
    Opacity,
    ChatPreferences,
    RecentEmotes,
    LiveChat,
    PlayerPreferences,
    Tabs,
    Chat,
    Press,
    Frame,
    Raid,
    Send,
    RenameWall,
    PaneWidths,
    MoveSlot,
    ConfirmGrow,
    AudioFocus,
    Playing,
    PlaybackFailure,
    Save,
    DismissUpdate,
    Command,
    Notice,
    Archive,
    PlayerRequest,
    ColorPanel,
    Plugins,
}

pub(crate) struct Message {
    pub(crate) name: Name,
    pub(crate) required: &'static [&'static str],
    pub(crate) optional: &'static [&'static str],
    pub(crate) from: &'static [(Window, usize)],
    pub(crate) only: &'static [(Window, &'static [&'static str])],
}

const KB: usize = 1024;
const CHAT: usize = 8 * KB;
const SETTINGS: usize = 4 * KB;
const LARGE: usize = 4 * KB * KB;

const SIGNED_CHAT: &[(Window, usize)] = &[
    (Window::Main, CHAT),
    (Window::Wall, CHAT),
    (Window::Chat, CHAT),
];

const EVERY_CHAT: &[(Window, usize)] = &[
    (Window::Main, CHAT),
    (Window::Wall, CHAT),
    (Window::Chat, CHAT),
    (Window::GuestChat, CHAT),
];

pub(crate) const MESSAGES: [Message; 32] = [
    Message {
        name: Name::Guest,
        required: &["nonce", "guest"],
        optional: &[],
        from: &[
            (Window::Main, 16 * KB),
            (Window::Wall, 16 * KB),
            (Window::GuestChat, CHAT),
        ],
        only: &[],
    },
    Message {
        name: Name::ChannelSearch,
        required: &["nonce", "channel_search"],
        optional: &["owner"],
        from: &[(Window::Main, 2 * KB)],
        only: &[],
    },
    Message {
        name: Name::ChannelGroups,
        required: &["owner", "channel_groups"],
        optional: &[],
        from: &[(Window::Main, LARGE)],
        only: &[],
    },
    Message {
        name: Name::PinView,
        required: &["pin_view"],
        optional: &[],
        from: EVERY_CHAT,
        only: &[],
    },
    Message {
        name: Name::ChatSources,
        required: &["chat_sources"],
        optional: &[],
        from: EVERY_CHAT,
        only: &[],
    },
    Message {
        name: Name::Pin,
        required: &["pin"],
        optional: &[],
        from: EVERY_CHAT,
        only: &[],
    },
    Message {
        name: Name::Opacity,
        required: &["opacity", "sequence"],
        optional: &["document"],
        from: &[
            (Window::Chat, 160),
            (Window::GuestChat, 160),
            (Window::Settings, 224),
        ],
        only: &[],
    },
    Message {
        name: Name::ChatPreferences,
        required: &["chat_preferences"],
        optional: &["shortcut_request"],
        from: &[
            (Window::Main, 24 * KB),
            (Window::Wall, 24 * KB),
            (Window::Chat, 24 * KB),
            (Window::Settings, 24 * KB),
        ],
        only: &[],
    },
    Message {
        name: Name::RecentEmotes,
        required: &["recent_emotes"],
        optional: &[],
        from: SIGNED_CHAT,
        only: &[],
    },
    Message {
        name: Name::LiveChat,
        required: &["live_chat"],
        optional: &[],
        from: EVERY_CHAT,
        only: &[(
            Window::GuestChat,
            &["mounted", "wallchannel", "link", "chatters"],
        )],
    },
    Message {
        name: Name::PlayerPreferences,
        required: &["player_preferences"],
        optional: &["shortcut_request"],
        from: &[
            (Window::Main, 4 * KB),
            (Window::Wall, 256),
            (Window::Settings, SETTINGS),
        ],
        only: &[],
    },
    Message {
        name: Name::Tabs,
        required: &["revision", "tabs", "selected", "detached", "open"],
        optional: &[],
        from: &[(Window::Main, CHAT), (Window::Wall, CHAT)],
        only: &[],
    },
    Message {
        name: Name::Chat,
        required: &["chat", "login"],
        optional: &[],
        from: &[(Window::Main, 192), (Window::Wall, 192)],
        only: &[],
    },
    Message {
        name: Name::Press,
        required: &["plugin", "press"],
        optional: &[],
        from: &[(Window::Main, 512), (Window::Wall, 512)],
        only: &[],
    },
    Message {
        name: Name::Frame,
        required: &["frame"],
        optional: &[],
        from: &[(Window::Main, 8 * KB), (Window::Wall, 8 * KB)],
        only: &[],
    },
    Message {
        name: Name::Raid,
        required: &["raid", "answer"],
        optional: &[],
        from: &[(Window::Main, 192), (Window::Wall, 192)],
        only: &[],
    },
    Message {
        name: Name::Send,
        required: &["send"],
        optional: &[],
        from: &[(Window::Main, 12 * KB)],
        only: &[],
    },
    Message {
        name: Name::RenameWall,
        required: &["rename_wall"],
        optional: &[],
        from: &[(Window::Main, KB), (Window::Wall, KB)],
        only: &[],
    },
    Message {
        name: Name::PaneWidths,
        required: &["pane_widths"],
        optional: &[],
        from: &[(Window::Main, 256), (Window::Wall, 256)],
        only: &[],
    },
    Message {
        name: Name::MoveSlot,
        required: &["move_slot"],
        optional: &[],
        from: &[(Window::Main, 256), (Window::Wall, 256)],
        only: &[],
    },
    Message {
        name: Name::ConfirmGrow,
        required: &["confirm_grow"],
        optional: &[],
        from: &[(Window::Main, 128), (Window::Wall, 128)],
        only: &[],
    },
    Message {
        name: Name::AudioFocus,
        required: &["audio_focus"],
        optional: &[],
        from: &[(Window::Main, 256), (Window::Wall, 256)],
        only: &[],
    },
    Message {
        name: Name::PlaybackFailure,
        required: &["playback_failure"],
        optional: &[],
        from: &[(Window::Main, 512), (Window::Wall, 512)],
        only: &[],
    },
    Message {
        name: Name::Playing,
        required: &["playback"],
        optional: &[],
        from: &[(Window::Main, 12 * KB), (Window::Wall, 12 * KB)],
        only: &[],
    },
    Message {
        name: Name::Save,
        required: &["visible", "patrol"],
        optional: &[
            "wall",
            "playback",
            "channel_audio",
            "audio_revision",
            "change_source",
            "wall_revision",
            "shortcut_request",
        ],
        from: &[(Window::Main, LARGE), (Window::Wall, LARGE)],
        only: &[],
    },
    Message {
        name: Name::DismissUpdate,
        required: &["dismiss_update"],
        optional: &[],
        from: &[(Window::Main, 256)],
        only: &[],
    },
    Message {
        name: Name::Command,
        required: &["command"],
        optional: &[],
        from: &[
            (Window::Main, 160),
            (Window::Wall, 160),
            (Window::Settings, SETTINGS),
        ],
        only: &[
            (
                Window::Main,
                &[
                    "login",
                    "cancel",
                    "refresh",
                    "logout",
                    "datafolder",
                    "choosefolder",
                    "restorewindows",
                    "settings",
                    "wall",
                    "sync",
                    "starreminderuse",
                    "starreminderclose",
                    "starreminderopen",
                    "starreminderdisable",
                    "checkupdate",
                    "installupdate",
                    "playerstarted",
                    "playerstalled",
                    "playerqualityauto",
                    "playerqualitymanual",
                    "wallzoomin",
                    "wallzoomout",
                    "wallfullscreenon",
                    "wallfullscreenoff",
                ],
            ),
            (
                Window::Wall,
                &[
                    "restorewindows",
                    "focusmain",
                    "playerstarted",
                    "playerstalled",
                    "playerqualityauto",
                    "playerqualitymanual",
                    "wallzoomin",
                    "wallzoomout",
                    "wallfullscreenon",
                    "wallfullscreenoff",
                ],
            ),
            (
                Window::Settings,
                &[
                    "refresh",
                    "sync",
                    "datafolder",
                    "choosefolder",
                    "exportsettings",
                    "importsettings",
                    "clearlocal",
                    "deletewhispers",
                    "reviewupdate",
                    "opensponsor",
                    "opengithubsource",
                    "starreminderread",
                    "starreminderenable",
                    "starreminderdisable",
                    "openofficialwebsite",
                    "openplugincatalog",
                    "openapplogs",
                    "exportapplogs",
                    "locale-zh-TW",
                    "locale-en",
                ],
            ),
        ],
    },
    Message {
        name: Name::Notice,
        required: &["notice"],
        optional: &[],
        from: &[(Window::Wall, 2 * KB)],
        only: &[],
    },
    Message {
        name: Name::Archive,
        required: &["archive"],
        optional: &[],
        from: &[(Window::Settings, SETTINGS)],
        only: &[],
    },
    Message {
        name: Name::PlayerRequest,
        required: &["player_request"],
        optional: &[],
        from: &[(Window::Settings, SETTINGS)],
        only: &[],
    },
    Message {
        name: Name::ColorPanel,
        required: &["color_panel"],
        optional: &[],
        from: &[(Window::Settings, SETTINGS)],
        only: &[],
    },
    Message {
        name: Name::Plugins,
        required: &["plugins"],
        optional: &[],
        from: &[(Window::Settings, 2 * KB * KB)],
        only: &[],
    },
];

impl Message {
    pub(crate) fn limit(&self, window: Window) -> Option<usize> {
        self.from
            .iter()
            .find(|(from, _)| *from == window)
            .map(|(_, limit)| *limit)
    }

    pub(crate) fn only(&self, window: Window) -> Option<&'static [&'static str]> {
        self.only
            .iter()
            .find(|(from, _)| *from == window)
            .map(|(_, values)| *values)
    }

    fn fits(&self, fields: &[String]) -> bool {
        let has = |list: &[&str], field: &str| list.contains(&field);
        self.required
            .iter()
            .all(|field| fields.iter().any(|other| other == field))
            && fields
                .iter()
                .all(|field| has(self.required, field) || has(self.optional, field))
    }
}

pub(crate) fn message(name: Name) -> &'static Message {
    MESSAGES
        .iter()
        .find(|message| message.name == name)
        .unwrap()
}

pub(crate) fn largest(window: Window) -> usize {
    MESSAGES
        .iter()
        .filter_map(|message| message.limit(window))
        .max()
        .unwrap_or(0)
}

#[derive(Default)]
struct Top {
    key: Option<String>,
    fields: Vec<String>,
}

impl<'de> serde::Deserialize<'de> for Top {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = Top;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Top, A::Error> {
                let mut top = Top::default();
                while let Some(field) = map.next_key::<String>()? {
                    if field == "key" {
                        top.key = match map.next_value::<serde_json::Value>()? {
                            serde_json::Value::String(key) => Some(key),
                            _ => None,
                        };
                    } else {
                        map.next_value::<IgnoredAny>()?;
                        if !top.fields.contains(&field) {
                            top.fields.push(field);
                        }
                    }
                }
                Ok(top)
            }
        }
        deserializer.deserialize_map(Fields)
    }
}

pub(crate) fn classify(window: Window, key: &str, body: &str) -> Option<Name> {
    if body.len() > largest(window) {
        return None;
    }
    let top: Top = serde_json::from_str(body).ok()?;
    if top.key.as_deref() != Some(key) {
        return None;
    }
    let message = MESSAGES.iter().find(|message| message.fits(&top.fields))?;
    (body.len() <= message.limit(window)?).then_some(message.name)
}


