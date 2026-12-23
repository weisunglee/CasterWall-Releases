use crate::{chat, chat_history, settings};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Member {
    broadcaster_id: String,
    login: String,
    name: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    id: String,
    name: String,
    #[serde(default)]
    collapsed: bool,
    members: Vec<Member>,
}

pub const GUEST: &str = "guest";

pub fn valid(groups: &[Group], guest: bool) -> bool {
    let mut seen = HashSet::new();
    groups.iter().all(|group| {
        let mut members = HashSet::new();
        (1..=64).contains(&group.id.len())
            && group
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && seen.insert(&group.id)
            && !group.name.trim().is_empty()
            && group.name.chars().count() <= 60
            && group.members.iter().all(|m| {
                (1..=32).contains(&m.broadcaster_id.len())
                    && (if guest {
                        m.broadcaster_id == m.login
                    } else {
                        m.broadcaster_id.bytes().all(|b| b.is_ascii_digit())
                    })
                    && members.insert(&m.broadcaster_id)
                    && chat::valid_login(&m.login)
                    && m.name.len() <= 256
            })
    })
}

fn load(file: &Path, user: &str) -> Vec<Group> {
    let groups: Vec<Group> = chat_history::load(file, user);
    if valid(&groups, user == GUEST) {
        groups
    } else {
        Vec::new()
    }
}

pub fn member_ids(dir: &Path, user: &str) -> HashSet<String> {
    load(&dir.join(settings::CHANNEL_GROUPS), user)
        .into_iter()
        .flat_map(|group| group.members.into_iter().map(|m| m.broadcaster_id))
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub key: String,
    pub owner: String,
    channel_groups: Option<Vec<Group>>,
}

impl Request {
    pub fn apply(self, file: &Path) -> Option<serde_json::Value> {
        if let Some(groups) = self.channel_groups {
            if valid(&groups, self.owner == GUEST)
                && chat_history::save(file, &self.owner, &groups).is_ok()
            {
                if let Some(log) = crate::app_log::active() {
                    log.event(
                        crate::app_log::Level::Info,
                        "channel_groups",
                        "saved",
                        Some(("group_count", groups.len() as u64)),
                    );
                }
                return None;
            }
            return Some(serde_json::json!({"owner":self.owner,"error":true}));
        }
        Some(serde_json::json!({"owner":self.owner,"groups":load(file, &self.owner)}))
    }
}


