use crate::gql::{decode, Fault, Gql, Result};
use futures_util::{stream, StreamExt};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    time::Duration,
};

pub(crate) type RoleBadges = BTreeMap<String, String>;

#[derive(Deserialize, Serialize)]
struct Chatter {
    login: String,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Chatters {
    count: u64,
    #[serde(default, deserialize_with = "chatters_group")]
    broadcasters: Vec<Chatter>,
    #[serde(default, deserialize_with = "chatters_group")]
    moderators: Vec<Chatter>,
    #[serde(default, deserialize_with = "chatters_group")]
    vips: Vec<Chatter>,
    #[serde(default, deserialize_with = "chatters_group")]
    staff: Vec<Chatter>,
    #[serde(default, deserialize_with = "chatters_group")]
    chatbots: Vec<Chatter>,
    #[serde(default, deserialize_with = "chatters_group")]
    viewers: Vec<Chatter>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Identity {
    pub(crate) id: String,
    #[serde(rename = "displayName")]
    name: String,
}

#[derive(Deserialize)]
struct User {
    login: String,
    #[serde(flatten)]
    identity: Identity,
}

impl Chatters {
    pub(crate) fn profile_members(
        &self,
        profiles: &BTreeMap<String, Identity>,
    ) -> (Vec<(String, bool)>, HashSet<String>) {
        let protected: HashSet<_> = self
            .broadcasters
            .iter()
            .chain(&self.moderators)
            .map(|chatter| chatter.login.to_ascii_lowercase())
            .filter(|login| crate::chat::valid_login(login))
            .collect();
        let ids = profiles
            .iter()
            .map(|(login, identity)| (identity.id.clone(), protected.contains(login)))
            .collect();
        (ids, protected)
    }

    fn logins(&self) -> BTreeSet<String> {
        [
            &self.broadcasters,
            &self.moderators,
            &self.vips,
            &self.staff,
            &self.chatbots,
            &self.viewers,
        ]
        .into_iter()
        .flatten()
        .map(|user| user.login.to_ascii_lowercase())
        .collect()
    }
}

fn chatters_group<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<Chatter>, D::Error> {
    Ok(Option::<Vec<Chatter>>::deserialize(deserializer)?
        .unwrap_or_default()
        .into_iter()
        .filter(|user| crate::chat::valid_login(&user.login))
        .take(1000)
        .collect())
}

pub(crate) fn log_outcome(log: &crate::app_log::AppLog, list: &Result<Chatters>) {
    use crate::app_log::Level;
    match list {
        Ok(users) => log.event(
            Level::Info,
            "chat",
            "chatters_loaded",
            Some(("count", users.count)),
        ),
        Err(fault) => {
            let kind = match fault {
                Fault::Network | Fault::Offline | Fault::SubscriberOnly => "network",
                Fault::Limited => "limited",
                Fault::Invalid | Fault::Outdated => "invalid",
                Fault::Denied | Fault::Unauthorized => "denied",
            };
            log.fields(Level::Warn, "chat", "chatters_failed", json!({"kind":kind}));
        }
    }
}

const QUERY: &str = "query UsersInChat($login:String!) {
    channel(name:$login) {
        chatters {
            count broadcasters { login } moderators { login } vips { login }
            staff { login } chatbots { login } viewers { login }
        }
    }
}";

impl Gql {
    pub(crate) async fn chatter_profiles(&self, chatters: &Chatters) -> BTreeMap<String, Identity> {
        let logins: Vec<_> = chatters.logins().into_iter().collect();
        let batches: Vec<_> = logins.chunks(100).map(<[String]>::to_vec).collect();
        let batches = stream::iter(batches)
            .map(|batch| async move {
                let response = self.request(None)
                    .json(&json!({
                        "query": "query ChatterProfiles($logins:[String!]!) { users(logins:$logins) { id login displayName } }",
                        "variables": {"logins": batch}
                    }))
                    .send().await;
                let Ok(mut body) = decode::<Value>(response).await else {
                    return Vec::new();
                };
                if !body["errors"].is_null() {
                    return Vec::new();
                }
                let users: Vec<Option<User>> = serde_json::from_value(body["data"]["users"].take()).unwrap_or_default();
                users.into_iter().flatten().filter_map(|user| {
                    let login = user.login.to_ascii_lowercase();
                    (batch.binary_search(&login).is_ok() && !user.identity.id.is_empty())
                        .then_some((login, user.identity))
                }).collect()
            })
            .buffer_unordered(4);
        futures_util::pin_mut!(batches);
        let mut profiles = BTreeMap::new();
        let _ = tokio::time::timeout(Duration::from_millis(2500), async {
            while let Some(batch) = batches.next().await {
                profiles.extend(batch);
            }
        })
        .await;
        profiles
    }

    pub(crate) async fn community_badges(&self) -> Result<RoleBadges> {
        let response = self.request(None)
            .timeout(Duration::from_secs(3))
            .json(&json!({"query":"query CommunityBadges { badges { setID version imageURL(size:NORMAL) } }"}))
            .send().await;
        let body: Value = decode(response).await?;
        if !body["errors"].is_null() {
            return Err(Fault::Invalid);
        }
        let badges = body["data"]["badges"].as_array().ok_or(Fault::Invalid)?;
        let mut images = RoleBadges::new();
        for badge in badges {
            let Some(role @ ("broadcaster" | "moderator" | "vip" | "staff" | "bot-badge")) =
                badge["setID"].as_str()
            else {
                continue;
            };
            let Some(image) = badge["imageURL"].as_str() else {
                continue;
            };
            if reqwest::Url::parse(image).is_ok_and(|url| {
                url.scheme() == "https"
                    && url.host_str() == Some("static-cdn.jtvnw.net")
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.port().is_none()
            }) {
                images.entry(role.into()).or_insert_with(|| image.into());
            }
        }
        if images.is_empty() {
            return Err(Fault::Invalid);
        }
        Ok(images)
    }

    pub(crate) async fn chatters(&self, login: &str) -> Result<Chatters> {
        if !crate::chat::valid_login(login) {
            return Err(Fault::Invalid);
        }
        let response = self
            .request(None)
            .timeout(Duration::from_secs(8))
            .json(&json!({"query": QUERY, "variables": {"login": login}}))
            .send()
            .await;
        let mut body: Value = decode(response).await?;
        if !body["errors"].is_null() {
            return Err(Fault::Invalid);
        }
        serde_json::from_value(body["data"]["channel"]["chatters"].take())
            .map_err(|_| Fault::Invalid)
    }
}


