use super::{ChatPreferences, FontSize, PlayerPreferences, Theme};
use crate::app_log::{AppLog, Level};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Typography {
    font: String,
    size: FontSize,
    bold: bool,
    italic: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Slot {
    name: String,
    base: String,
    colors: BTreeMap<String, String>,
}

pub(super) const COLORS: [&str; 8] = [
    "background",
    "surface",
    "sidebar",
    "border",
    "text",
    "muted",
    "accent",
    "tile-focus",
];

const CHAT_ACCENTS: [&str; 2] = ["highlight-border", "mention-accent"];
const CHAT_COLORS: [&str; 4] = ["message", "nickname", "highlight-border", "mention-accent"];

fn valid_name(name: &str) -> bool {
    name.chars().count() <= 32 && !name.chars().any(char::is_control)
}

fn valid_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
}

fn valid_colors(colors: &BTreeMap<String, String>, keys: &[&str]) -> bool {
    keys.iter()
        .all(|key| colors.get(*key).is_some_and(|value| valid_color(value)))
}

impl Slot {
    fn valid(&self, legacy: bool) -> bool {
        matches!(
            self.base.as_str(),
            "gold" | "slate" | "fern" | "paper" | "cloud" | "mist"
        ) && valid_name(&self.name)
            && valid_colors(&self.colors, &COLORS)
            && (self.colors.len() == COLORS.len()
                || legacy
                    && self.colors.len() == COLORS.len() + CHAT_ACCENTS.len()
                    && valid_colors(&self.colors, &CHAT_ACCENTS))
    }
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct ChatSlot {
    name: String,
    colors: BTreeMap<String, String>,
}

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Chat {
    slots: [Option<ChatSlot>; 3],
    selected: Option<usize>,
}

impl Chat {
    fn valid(&self) -> bool {
        self.selected
            .is_none_or(|index| matches!(self.slots.get(index), Some(Some(_))))
            && self.slots.iter().flatten().all(|slot| {
                valid_name(&slot.name)
                    && slot.colors.len() == CHAT_COLORS.len()
                    && valid_colors(&slot.colors, &CHAT_COLORS)
            })
    }
}

impl Default for Typography {
    fn default() -> Self {
        Self {
            font: "system".into(),
            size: FontSize::Medium,
            bold: false,
            italic: false,
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Data {
    slots: [Option<Slot>; 3],
    selected: Option<usize>,
    system: Typography,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chat: Option<Chat>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(try_from = "Data")]
pub(super) struct Appearance(Data);

impl TryFrom<Data> for Appearance {
    type Error = &'static str;
    fn try_from(data: Data) -> Result<Self, Self::Error> {
        if (!crate::fonts::valid(&data.system.font) && !crate::fonts::retired(&data.system.font))
            || data.system.font == "huninn"
            || data
                .selected
                .is_some_and(|index| !matches!(data.slots.get(index), Some(Some(_))))
            || !data
                .slots
                .iter()
                .flatten()
                .all(|slot| slot.valid(data.chat.is_none()))
            || data.chat.as_ref().is_some_and(|chat| !chat.valid())
        {
            return Err("Invalid appearance");
        }
        Ok(Self(data))
    }
}

pub(super) fn read<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Appearance>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value::<Appearance>(value)
        .ok()
        .map(Appearance::reconcile))
}

impl Appearance {
    pub(super) fn reconcile(mut self) -> Self {
        if crate::fonts::retired(&self.0.system.font) {
            self.0.system.font = "system".into();
        }
        self
    }

    pub(super) fn matches(&self, theme: Theme) -> bool {
        self.0.selected.is_none_or(|i| {
            self.0.slots[i]
                .as_ref()
                .is_some_and(|s| s.base == theme.id())
        })
    }
}

fn theme_chat(theme: &str) -> [&'static str; 4] {
    match theme {
        "slate" => ["#f2f6ff", "#afc2d8", "#c7b8ff", "#a2becf"],
        "fern" => ["#effaf1", "#afcbb3", "#d3c3ff", "#a9c9bf"],
        "paper" => ["#30271c", "#70522f", "#765396", "#415969"],
        "cloud" => ["#232c38", "#354f80", "#69488e", "#405a68"],
        "mist" => ["#1c3348", "#3b586c", "#64468e", "#385769"],
        _ => ["#f5f0e7", "#e9bf65", "#bf8cff", "#a5bec7"],
    }
}

type Rgb = [u8; 3];

fn rgb(value: &str) -> Rgb {
    [1, 3, 5].map(|i| u8::from_str_radix(&value[i..i + 2], 16).unwrap())
}

fn luminance(color: Rgb) -> f64 {
    color
        .into_iter()
        .zip([0.2126, 0.7152, 0.0722])
        .map(|(byte, weight)| {
            let value = f64::from(byte) / 255.0;
            weight
                * if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
        })
        .sum()
}

fn mix(left: Rgb, right: Rgb, weight: f64) -> Rgb {
    std::array::from_fn(|i| {
        (f64::from(left[i]) * (1.0 - weight) + f64::from(right[i]) * weight).round() as u8
    })
}

fn legacy_foreground(slot: &Slot, accents: &[String; 4]) -> [String; 2] {
    let background = rgb(&slot.colors["background"]);
    let light = |color| luminance(color) > 0.179;
    let is_light = light(background);
    let surface = |key: &str| {
        let color = rgb(&slot.colors[key]);
        (0..=20)
            .map(|step| mix(color, background, f64::from(step) / 20.0))
            .find(|color| light(*color) == is_light)
            .unwrap_or(background)
    };
    let tint = |color: &str, mut weight: f64| {
        let color = rgb(color);
        while weight > 0.0 {
            let result = mix(background, color, weight);
            if light(result) == is_light {
                return result;
            }
            weight -= 0.01;
        }
        background
    };
    let levels = [
        background,
        surface("surface"),
        surface("sidebar"),
        tint(&accents[2], 0.15),
        tint(&accents[3], 0.12),
    ]
    .map(luminance);
    let target = [if is_light { 0 } else { 255 }; 3];
    ["text", "accent"].map(|key| {
        let color = rgb(&slot.colors[key]);
        let [r, g, b] = (0..=40)
            .map(|step| mix(color, target, f64::from(step) / 40.0))
            .find(|color| {
                let level = luminance(*color);
                levels
                    .iter()
                    .all(|other| (level.max(*other) + 0.05) / (level.min(*other) + 0.05) >= 4.5)
            })
            .unwrap_or(target);
        format!("#{r:02x}{g:02x}{b:02x}")
    })
}

fn migrated_colors(
    base: &str,
    slot: Option<&Slot>,
    preferences: &ChatPreferences,
) -> (bool, BTreeMap<String, String>) {
    let defaults = ChatPreferences::default();
    let mut colors = theme_chat(base).map(str::to_owned);
    let mut changed = false;
    if let Some(slot) = slot {
        for (index, key) in CHAT_ACCENTS.into_iter().enumerate() {
            if let Some(value) = slot.colors.get(key) {
                changed |= !value.eq_ignore_ascii_case(&colors[index + 2]);
                colors[index + 2] = value.clone();
            }
        }
        [colors[0], colors[1]] = legacy_foreground(slot, &colors);
    }
    for (index, (value, default)) in [
        (&preferences.message, &defaults.message),
        (&preferences.nickname, &defaults.nickname),
    ]
    .into_iter()
    .enumerate()
    {
        if !value.eq_ignore_ascii_case(default) {
            changed = true;
            colors[index] = value.clone();
        }
    }
    (
        changed,
        CHAT_COLORS
            .into_iter()
            .map(str::to_owned)
            .zip(colors)
            .collect(),
    )
}

pub(super) fn migrate(player: &mut PlayerPreferences, preferences: &ChatPreferences) {
    let defaults = ChatPreferences::default();
    let message_changed = !preferences.message.eq_ignore_ascii_case(&defaults.message);
    let nickname_changed = !preferences
        .nickname
        .eq_ignore_ascii_case(&defaults.nickname);
    if player.appearance.is_none() && !message_changed && !nickname_changed {
        return;
    }
    let appearance = &mut player
        .appearance
        .get_or_insert_with(|| Appearance(Data::default()))
        .0;
    let legacy = appearance
        .slots
        .iter()
        .flatten()
        .any(|slot| slot.colors.len() > COLORS.len());
    if appearance.chat.is_some() || (!legacy && !message_changed && !nickname_changed) {
        return;
    }
    let mut chat = Chat::default();
    let active = appearance
        .selected
        .and_then(|index| appearance.slots[index].as_ref());
    let (changed, colors) = migrated_colors(player.theme.id(), active, preferences);
    if changed {
        chat.selected = Some(0);
        chat.slots[0] = Some(ChatSlot {
            name: String::new(),
            colors,
        });
    }
    let mut vacant = chat.slots.iter_mut().filter(|slot| slot.is_none());
    for (index, slot) in appearance.slots.iter().enumerate() {
        if let Some(slot) = slot.as_ref().filter(|_| appearance.selected != Some(index)) {
            let (changed, colors) = migrated_colors(&slot.base, Some(slot), &defaults);
            if !changed {
                continue;
            }
            if let Some(target) = vacant.next() {
                *target = Some(ChatSlot {
                    name: slot.name.clone(),
                    colors,
                });
            }
        }
    }
    for slot in appearance.slots.iter_mut().flatten() {
        for key in CHAT_ACCENTS {
            slot.colors.remove(key);
        }
    }
    appearance.chat = Some(chat);
}

impl PlayerPreferences {
    pub(super) fn log_appearance(&self, before: &Self, log: &AppLog, source: &'static str) {
        let defaults = Data::default();
        let old = before.appearance.as_ref().map_or(&defaults, |a| &a.0);
        let new = self.appearance.as_ref().map_or(&defaults, |a| &a.0);
        let empty_chat = Chat::default();
        let old_chat = old.chat.as_ref().unwrap_or(&empty_chat);
        let new_chat = new.chat.as_ref().unwrap_or(&empty_chat);
        let keys = [
            ("theme", before.theme != self.theme),
            ("selected", old.selected != new.selected),
            ("chat.selected", old_chat.selected != new_chat.selected),
            ("system.font", old.system.font != new.system.font),
            ("system.size", old.system.size != new.system.size),
            ("system.bold", old.system.bold != new.system.bold),
            ("system.italic", old.system.italic != new.system.italic),
        ]
        .into_iter()
        .filter_map(|(key, changed)| changed.then_some(key))
        .collect::<Vec<_>>();
        if !keys.is_empty() {
            log.fields(
                Level::Info,
                "appearance_settings",
                "changed",
                json!({
                    "source":source,"keys":keys.join(","),"theme":self.theme,"slot":new.selected.map(|i|i+1)
                }),
            );
        }
        for (index, (prev, next)) in old.slots.iter().zip(&new.slots).enumerate() {
            let (base, keys) = match (prev, next) {
                (None, None) => continue,
                (None, Some(slot)) => (&slot.base, vec!["created"]),
                (Some(slot), None) => (&slot.base, vec!["deleted"]),
                (Some(a), Some(b)) => {
                    let mut keys = Vec::new();
                    if a.name != b.name {
                        keys.push("name");
                    }
                    if a.base != b.base {
                        keys.push("base");
                    }
                    keys.extend(
                        COLORS
                            .into_iter()
                            .filter(|key| a.colors[*key] != b.colors[*key]),
                    );
                    (&b.base, keys)
                }
            };
            if !keys.is_empty() {
                log.fields(
                    Level::Info,
                    "appearance_settings",
                    "slot_changed",
                    json!({
                        "source":source,"slot":index+1,"theme":base,"keys":keys.join(",")
                    }),
                );
            }
        }
        for (index, (prev, next)) in old_chat.slots.iter().zip(&new_chat.slots).enumerate() {
            let keys = match (prev, next) {
                (None, None) => continue,
                (None, Some(_)) => vec!["created"],
                (Some(_), None) => vec!["deleted"],
                (Some(a), Some(b)) => (a.name != b.name)
                    .then_some("name")
                    .into_iter()
                    .chain(
                        CHAT_COLORS
                            .into_iter()
                            .filter(|key| a.colors[*key] != b.colors[*key]),
                    )
                    .collect(),
            };
            if !keys.is_empty() {
                log.fields(
                    Level::Info,
                    "appearance_settings",
                    "slot_changed",
                    json!({"source":source,"target":"chat","slot":index+1,"keys":keys.join(",")}),
                );
            }
        }
    }
}
