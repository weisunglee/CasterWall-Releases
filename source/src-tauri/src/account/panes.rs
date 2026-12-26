use super::Bridge;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) const FILE: &str = "wall-pane-widths.json";

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Widths {
    chat: Option<u16>,
    sidebar: Option<u16>,
}

impl Widths {
    fn fit(self, wall: u8) -> Self {
        Self {
            chat: self.chat.filter(|width| (286..=640).contains(width)),
            sidebar: self
                .sidebar
                .filter(|width| wall == super::MAIN && (200..=420).contains(width)),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    key: String,
    pane_widths: Widths,
}

impl Request {
    pub(super) fn parse(key: &str, body: &str) -> Option<Widths> {
        let request: Self = serde_json::from_str(body).ok()?;
        (request.key == key).then_some(request.pane_widths)
    }
}

impl Bridge {
    pub(super) fn pane_widths(&self, wall: u8) -> Widths {
        let saved = crate::settings::read(&self.default_dir().join(FILE)).unwrap_or_default();
        read_widths(&saved, wall)
    }

    pub(super) fn save_pane_widths(&self, wall: u8, widths: Widths) {
        let _write = self.wall_writes.lock().unwrap();
        let file = self.default_dir().join(FILE);
        let mut saved: BTreeMap<String, Value> = crate::settings::read(&file).unwrap_or_default();
        saved.insert(wall.to_string(), json!(widths.fit(wall)));
        if let Err(error) = crate::settings::write(&file, &saved) {
            if let Some(log) = crate::app_log::active() {
                log.fields(
                    crate::app_log::Level::Warn,
                    "window",
                    "pane_widths_save_failed",
                    json!({"wall": wall, "error": format!("{:?}", error.kind())}),
                );
            }
        }
    }
}

fn read_widths(saved: &BTreeMap<String, Value>, wall: u8) -> Widths {
    let entry = saved.get(&wall.to_string());
    let field = |name| entry?.get(name)?.as_u64()?.try_into().ok();
    Widths {
        chat: field("chat"),
        sidebar: field("sidebar"),
    }
    .fit(wall)
}


