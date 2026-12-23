use crate::{chat, settings};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io, path::Path};

pub(crate) fn key(user: &str) -> String {
    Sha256::digest(format!("casterwall-chat:{user}"))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn hashed(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn load<T: DeserializeOwned + Default>(file: &Path, user: &str) -> T {
    settings::read::<BTreeMap<String, serde_json::Value>>(file)
        .and_then(|mut users| users.remove(&key(user)))
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

pub fn save<T: Serialize>(file: &Path, user: &str, state: &T) -> io::Result<()> {
    let mut users = match settings::read::<serde_json::Value>(file) {
        Some(serde_json::Value::Object(users)) => users,
        Some(legacy @ serde_json::Value::Array(_)) => {
            let mut users = serde_json::Map::new();
            users.insert("unassigned".to_owned(), legacy);
            users
        }
        None if !file.exists() => serde_json::Map::new(),
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    users.insert(key(user), serde_json::to_value(state)?);
    if serde_json::to_vec(&users)?.len() as u64 > settings::size_limit(file) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    settings::write(file, &users)
}

#[derive(Clone, Default, Deserialize, Serialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub tabs: Vec<String>,
    pub selected: String,
    #[serde(default)]
    pub detached: Vec<String>,
}

impl Layout {
    pub fn valid(&self) -> bool {
        let mut seen = std::collections::HashSet::new();
        (if self.tabs.is_empty() {
            self.selected.is_empty()
        } else {
            self.tabs.contains(&self.selected)
        }) && self.tabs.len() + self.detached.len() <= 64
            && self
                .tabs
                .iter()
                .chain(&self.detached)
                .all(|name| chat::valid_login(name) && seen.insert(name))
    }

    pub fn transfer(&mut self, login: &str, detached: bool) {
        self.detached.retain(|name| name != login);
        if detached {
            self.detached.push(login.to_owned());
            if let Some(index) = self.tabs.iter().position(|name| name == login) {
                self.tabs.remove(index);
                if self.selected == login {
                    self.selected = self
                        .tabs
                        .get(index)
                        .or(self.tabs.last())
                        .cloned()
                        .unwrap_or_default();
                }
            }
        } else if !self.tabs.iter().any(|name| name == login) {
            self.tabs.push(login.to_owned());
            if self.selected.is_empty() {
                self.selected = login.to_owned();
            }
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Emote {
    name: String,
    image: Option<String>,
}

impl Emote {
    fn valid(&self) -> bool {
        static IMAGE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(
            r"^https://(static-cdn\.jtvnw\.net/emoticons/v2/[a-zA-Z0-9_-]+/default/dark/3\.0|cdn\.betterttv\.net/emote/[a-zA-Z0-9_-]+/3x|cdn\.7tv\.app/emote/[a-zA-Z0-9_-]+/3x\.webp|cdn\.frankerfacez\.com/emote/[0-9]+/(animated/)?[124])$"
        ).unwrap()
        });
        !self.name.is_empty()
            && self.name.len() <= 100
            && !self
                .name
                .contains(|c: char| c.is_control() || c.is_whitespace())
            && self
                .image
                .as_ref()
                .is_none_or(|url| url.len() <= 256 && IMAGE.is_match(url))
    }
}

pub fn recent(file: &Path, user: &str, item: Option<Emote>) -> io::Result<Vec<Emote>> {
    let mut list: Vec<Emote> = load(file, user);
    list.retain(Emote::valid);
    if let Some(item) = item.filter(Emote::valid) {
        list.retain(|old| old.name != item.name);
        list.insert(0, item);
        list.truncate(30);
        save(file, user, &list)?;
    }
    Ok(list)
}


