use super::{client, decode, public, row, sanitize, Result, Row, Search, User, CLIENT, PUBLIC};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const USERS: &str = "https://api.twitch.tv/helix/users";
const QUERY: &str = r#"query Sources($ids:[ID!]!) {
    users(ids:$ids) { id login displayName profileImageURL(width:70) }
}"#;

pub fn init(key: &str) -> String {
    let key = json!(key);
    format!("if (!window.casterChatSources) Object.defineProperty(window,'casterChatSources',{{value:chat_sources=>window.ipc.postMessage(JSON.stringify({{key:{key},chat_sources}}))}});")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    key: String,
    chat_sources: Vec<String>,
}

impl Request {
    pub fn parse(key: &str, body: &str) -> Option<Vec<String>> {
        let request = serde_json::from_str::<Self>(body).ok()?;
        let mut ids = request.chat_sources;
        if request.key != key
            || !(1..=100).contains(&ids.len())
            || ids
                .iter()
                .any(|id| !(1..=24).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        ids.sort_unstable();
        ids.dedup();
        Some(ids)
    }
}

async fn fetch(url: &str, token: Option<&str>, ids: &[String]) -> Result<Vec<Row>> {
    let http = client()?;
    let mut rows = if let Some(token) = token {
        #[derive(Deserialize)]
        struct Users {
            data: Vec<crate::twitch::Profile>,
        }
        let users: Users = decode(
            http.get(url)
                .header("Client-Id", CLIENT)
                .bearer_auth(token)
                .query(&ids.iter().map(|id| ("id", id)).collect::<Vec<_>>())
                .send()
                .await,
        )
        .await?;
        users
            .data
            .into_iter()
            .map(|profile| {
                row(User {
                    id: profile.id,
                    login: profile.login,
                    name: profile.display_name,
                    avatar: Some(profile.profile_image_url),
                    stream: None,
                })
            })
            .collect()
    } else {
        let body = public(&http, url, QUERY, json!({"ids":ids})).await?;
        let users: Vec<Option<User>> = serde_json::from_value(body["data"]["users"].clone())
            .map_err(|_| super::Error::Invalid)?;
        users.into_iter().flatten().map(row).collect()
    };
    sanitize(&mut rows);
    rows.retain(|row| ids.contains(&row.id));
    Ok(rows)
}

#[derive(Default)]
pub(super) struct Cache(HashMap<String, (Instant, Option<Value>)>);

impl Cache {
    async fn lookup(&mut self, url: &str, token: Option<&str>, ids: &[String]) -> Vec<Value> {
        self.0.retain(|_, (expires, _)| *expires > Instant::now());
        let missing: Vec<_> = ids
            .iter()
            .filter(|id| !self.0.contains_key(*id))
            .cloned()
            .collect();
        if !missing.is_empty() {
            let rows = fetch(url, token, &missing).await.unwrap_or_default();
            let now = Instant::now();
            for id in missing {
                self.0.insert(id, (now + Duration::from_secs(60), None));
            }
            for row in rows {
                self.0.insert(
                    row.id.clone(),
                    (now + Duration::from_secs(900), Some(json!(row))),
                );
            }
        }
        let result = ids
            .iter()
            .filter_map(|id| self.0.get(id)?.1.clone())
            .collect();
        if self.0.len() > 2048 {
            self.0.retain(|id, _| ids.contains(id));
        }
        result
    }
}

impl Search {
    pub fn sources(&self, ids: Vec<String>, respond: impl FnOnce(Value) + Send + 'static) {
        let token = self
            .session
            .as_ref()
            .map(|session| session.tokens.access_token.clone());
        let cache = self.sources.clone();
        tauri::async_runtime::spawn(async move {
            let url = if token.is_some() { USERS } else { PUBLIC };
            let rows = cache.lock().await.lookup(url, token.as_deref(), &ids).await;
            respond(json!(rows));
        });
    }
}


