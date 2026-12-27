use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Command {
    Badges,
    Add {
        login: String,
        #[serde(default)]
        slot: Option<u16>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        vacant: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        grow: bool,
    },
    Remove {
        slot: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<String>,
    },
    Layout {
        number: u8,
    },
    Volume {
        slot: u16,
        percent: u8,
    },
    Zoom {
        slot: u16,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fill: bool,
    },
    Larger {
        slot: u16,
    },
    Unzoom,
    Restore {},
    Focus {
        slot: u16,
    },
    Swap {
        from: u16,
        to: u16,
    },
}

pub const SLOTS: u16 = crate::wall::SLOTS as u16 * *crate::wall::SECONDARY.end() as u16;

fn slot(number: u16) -> bool {
    (1..=SLOTS).contains(&number)
}

fn layout(number: u8) -> bool {
    (1..=crate::wall::SLOTS).contains(&number)
}

impl Command {
    fn valid(&self) -> bool {
        match self {
            Self::Badges | Self::Unzoom | Self::Restore {} => true,
            Self::Add {
                login,
                slot: place,
                vacant,
                grow,
            } => {
                (!vacant || !grow)
                    && (!(*vacant || *grow) || place.is_none())
                    && (1..=25).contains(&login.len())
                    && login
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                    && place.is_none_or(slot)
            }
            Self::Remove {
                slot: place,
                expected,
            } => slot(*place) && expected.as_deref().is_none_or(crate::chat::valid_login),
            Self::Zoom { slot: place, .. }
            | Self::Larger { slot: place }
            | Self::Focus { slot: place } => slot(*place),
            Self::Layout { number } => layout(*number),
            Self::Volume {
                slot: place,
                percent,
            } => slot(*place) && *percent <= 100,
            Self::Swap { from, to } => slot(*from) && slot(*to) && from != to,
        }
    }
}

pub fn check(command: &Value) -> Option<Value> {
    let command: Command = serde_json::from_value(command.clone()).ok()?;
    command
        .valid()
        .then(|| serde_json::to_value(&command).unwrap())
}

pub fn dispatch(command: &Value) -> String {
    format!("window.dispatchEvent(new CustomEvent('cw-wall-command',{{detail:{command}}}));")
}




