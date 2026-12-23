use super::package::{key, plain};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const CHANNELS: usize = 64;
const LINES: usize = 4;
const ROWS: usize = 24;
const ITEMS: usize = 200;
const PANEL: usize = 256 << 10;

pub const TILES: &str = "cw-plugin-tiles";
pub const NOTICE: &str = "cw-plugin-notice";

pub fn script(name: &str, detail: &Value) -> String {
    format!("window.dispatchEvent(new CustomEvent('{name}',{{detail:{detail}}}));")
}

pub fn cleared(id: &str) -> String {
    script(
        TILES,
        &json!({"id": id, "icon": Icon::default(), "items": {}}),
    )
}

fn text(value: &str, limit: usize) -> bool {
    plain(value, limit, false)
}

fn label(value: &str) -> bool {
    !value.trim().is_empty() && text(value, 80)
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Icon {
    #[default]
    Star,
    Coins,
    Bell,
    Eye,
    Bookmark,
    Flag,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Count {
    text: String,
    #[serde(default)]
    strong: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Press {
    label: String,
    #[serde(default)]
    pressed: bool,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Tile {
    mark: bool,
    count: Option<Count>,
    details: Vec<String>,
    debug: Vec<String>,
    action: Option<Press>,
}

impl Tile {
    fn valid(&self) -> bool {
        let lines =
            |lines: &[String]| lines.len() <= LINES && lines.iter().all(|line| text(line, 200));
        lines(&self.details)
            && lines(&self.debug)
            && self
                .count
                .as_ref()
                .is_none_or(|count| !count.text.is_empty() && text(&count.text, 24))
            && self.action.as_ref().is_none_or(|press| label(&press.label))
    }
}

pub struct Tiles {
    pub detail: Value,
    pub pressable: Vec<String>,
}

pub fn tiles(id: &str, request: &Value) -> Option<Tiles> {
    let icon: Icon = match &request["icon"] {
        Value::Null => Icon::default(),
        icon => serde_json::from_value(icon.clone()).ok()?,
    };
    let items: BTreeMap<String, Tile> = match &request["items"] {
        Value::Null => BTreeMap::new(),
        items => serde_json::from_value(items.clone()).ok()?,
    };
    let valid = items.len() <= CHANNELS
        && items
            .iter()
            .all(|(login, tile)| crate::chat::valid_login(login) && tile.valid());
    valid.then(|| Tiles {
        pressable: items
            .iter()
            .filter(|(_, tile)| tile.action.is_some())
            .map(|(login, _)| login.clone())
            .collect(),
        detail: json!({"id": id, "icon": icon, "items": items}),
    })
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Tone {
    #[default]
    Plain,
    Muted,
    Alert,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Presentation {
    #[default]
    Plain,
    Summary,
    Record,
}

impl Presentation {
    fn plain(&self) -> bool {
        matches!(self, Self::Plain)
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum ValueTone {
    #[default]
    Plain,
    Positive,
    Negative,
    Alert,
}

impl ValueTone {
    fn plain(&self) -> bool {
        matches!(self, Self::Plain)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Metric {
    label: String,
    value: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Item {
    title: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    detail: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    time: String,
    #[serde(default, skip_serializing_if = "ValueTone::plain")]
    tone: ValueTone,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    metrics: Vec<Metric>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Row {
    Text {
        text: String,
        #[serde(default)]
        tone: Tone,
    },
    Code {
        text: String,
    },
    Button {
        id: String,
        label: String,
        #[serde(default)]
        confirm: String,
    },
    List {
        title: String,
        #[serde(default)]
        empty: String,
        #[serde(default)]
        search: bool,
        #[serde(default = "collapsible", skip_serializing_if = "is_true")]
        collapsible: bool,
        #[serde(default, skip_serializing_if = "Presentation::plain")]
        presentation: Presentation,
        items: Vec<Item>,
    },
}

fn is_true(value: &bool) -> bool {
    *value
}

fn collapsible() -> bool {
    true
}

impl Row {
    fn valid(&self) -> bool {
        match self {
            Self::Text { text: line, .. } => !line.is_empty() && text(line, 300),
            Self::Code { text: line } => !line.is_empty() && text(line, 64),
            Self::Button {
                id,
                label: name,
                confirm,
            } => key(id) && label(name) && text(confirm, 200),
            Self::List {
                title,
                empty,
                presentation,
                items,
                ..
            } => {
                label(title)
                    && text(empty, 200)
                    && items.len() <= ITEMS
                    && items.iter().all(|item| {
                        label(&item.title)
                            && [&item.note, &item.value, &item.detail]
                                .iter()
                                .all(|field| text(field, 200))
                            && (item.time.is_empty()
                                || (matches!(presentation, Presentation::Record)
                                    && text(&item.time, 32)))
                            && (item.metrics.is_empty()
                                || (matches!(presentation, Presentation::Summary)
                                    && item.metrics.len() <= 3
                                    && item.metrics.iter().all(|metric| {
                                        label(&metric.label) && label(&metric.value)
                                    })))
                    })
            }
        }
    }
}

pub struct Panel {
    pub rows: Value,
    pub buttons: Vec<String>,
}

pub fn panel(request: &Value) -> Option<Panel> {
    let rows: Vec<Row> = match &request["rows"] {
        Value::Null => Vec::new(),
        rows => serde_json::from_value(rows.clone()).ok()?,
    };
    let buttons: Vec<String> = rows
        .iter()
        .filter_map(|row| match row {
            Row::Button { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect();
    let distinct = buttons
        .iter()
        .enumerate()
        .all(|(index, id)| !buttons[..index].contains(id));
    let rows = (rows.len() <= ROWS && distinct && rows.iter().all(Row::valid))
        .then(|| json!(rows))
        .filter(|rows| rows.to_string().len() <= PANEL)?;
    Some(Panel { rows, buttons })
}

pub fn notice(id: &str, request: &Value) -> Option<Value> {
    let line = request["text"].as_str().unwrap_or_default();
    let tag = match &request["tag"] {
        Value::Null => None,
        Value::String(tag) if key(tag) => Some(tag.as_str()),
        _ => return None,
    };
    (text(line, 200) && (!line.is_empty() || tag.is_some()))
        .then(|| json!({"id": id, "text": line, "tag": tag}))
}


