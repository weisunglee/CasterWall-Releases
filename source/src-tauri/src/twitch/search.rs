use crate::twitch::HelixRequest;
pub mod sources;
use super::{decode, trusted_avatar, Client, Duration, Error, Result, Session, CLIENT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;

pub(crate) const PUBLIC: &str = "https://gql.twitch.tv/gql";
const HELIX: &str = "https://api.twitch.tv/helix/search/channels";
const QUERY: &str = r#"query Search($term:String!) {
    searchFor(platform:"web",userQuery:$term) {
        channels { edges { item { ... on User {
            id login displayName profileImageURL(width:70) stream { viewersCount game { name } }
        } } } }
    }
}"#;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub key: String,
    pub owner: Option<String>,
    pub nonce: String,
    pub channel_search: String,
}

#[derive(Deserialize, Serialize)]
struct Row {
    #[serde(rename(serialize = "broadcaster_id"))]
    id: String,
    #[serde(alias = "broadcaster_login")]
    login: String,
    #[serde(alias = "display_name")]
    name: String,
    #[serde(default, alias = "thumbnail_url")]
    avatar: String,
    is_live: bool,
    #[serde(default)]
    game_name: String,
    #[serde(default)]
    viewer_count: Option<u64>,
}

#[derive(Deserialize)]
struct Page {
    data: Vec<Row>,
}

#[derive(Deserialize)]
struct Edge {
    item: User,
}

#[derive(Deserialize)]
struct User {
    id: String,
    login: String,
    #[serde(rename = "displayName")]
    name: String,
    #[serde(default, rename = "profileImageURL")]
    avatar: Option<String>,
    stream: Option<Value>,
}

const POPULAR: &str = r#"query {
    streams(first:20,options:{languages:[ZH],sort:VIEWER_COUNT}) {
        edges { node { broadcaster {
            id login displayName profileImageURL(width:70) stream { viewersCount game { name } }
        } } }
    }
}"#;
const PROFILES: &str = r#"query Profiles($logins:[String!]!) {
    users(logins:$logins) {
        id login displayName profileImageURL(width:70) stream { viewersCount game { name } }
    }
}"#;

fn public_rows(body: Value) -> Result<Vec<Row>> {
    if !body["errors"].is_null() {
        return Err(Error::Invalid);
    }
    let edges: Vec<Edge> =
        serde_json::from_value(body["data"]["searchFor"]["channels"]["edges"].clone())
            .map_err(|_| Error::Invalid)?;
    Ok(edges.into_iter().map(|edge| row(edge.item)).collect())
}

fn row(user: User) -> Row {
    let live = user.stream.is_some();
    let stream = user.stream.unwrap_or_default();
    Row {
        id: user.id,
        login: user.login,
        name: user.name,
        avatar: user.avatar.unwrap_or_default(),
        is_live: live,
        game_name: stream["game"]["name"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        viewer_count: stream["viewersCount"].as_u64(),
    }
}

pub(crate) fn client() -> Result<Client> {
    Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| Error::Network)
}

pub(crate) async fn public(
    http: &Client,
    url: &str,
    query: &str,
    variables: Value,
) -> Result<Value> {
    let body: Value = decode(
        http.post(url)
            .header("Client-Id", crate::gql::CLIENT)
            .json(&json!({"query":query,"variables":variables}))
            .send()
            .await,
    )
    .await?;
    if !body["errors"].is_null() {
        return Err(Error::Invalid);
    }
    Ok(body)
}

pub(crate) async fn points_icon(endpoint: &str, channel: &str) -> Option<String> {
    let body = public(
        &client().ok()?,
        endpoint,
        "query($ids:[ID!]){users(ids:$ids){channel{communityPointsSettings{image{url2x}}}}}",
        json!({"ids":[channel]}),
    )
    .await
    .ok()?;
    body["data"]["users"][0]["channel"]["communityPointsSettings"]["image"]["url2x"]
        .as_str()
        .filter(|url| {
            url.strip_prefix("https://static-cdn.jtvnw.net/channel-points-icons/")
                .is_some_and(|path| {
                    !path.is_empty()
                        && path.len() < 512
                        && path.split('/').all(|part| !matches!(part, "." | ".."))
                        && path
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"/-._".contains(&c))
                })
        })
        .map(str::to_owned)
}

pub async fn popular() -> Result<Value> {
    let body = public(&client()?, PUBLIC, POPULAR, json!({})).await?;
    let edges = body["data"]["streams"]["edges"]
        .as_array()
        .ok_or(Error::Invalid)?;
    let mut rows: Vec<_> = edges
        .iter()
        .filter_map(|edge| serde_json::from_value::<User>(edge["node"]["broadcaster"].clone()).ok())
        .map(row)
        .filter(|r| r.is_live)
        .collect();
    sanitize(&mut rows);
    rows.truncate(20);
    Ok(json!(rows))
}

pub async fn profiles(logins: Vec<String>) -> Result<Value> {
    let http = client()?;
    let mut rows = Vec::new();
    for chunk in logins.chunks(100) {
        let body = public(&http, PUBLIC, PROFILES, json!({"logins":chunk})).await?;
        let users: Vec<Option<User>> =
            serde_json::from_value(body["data"]["users"].clone()).map_err(|_| Error::Invalid)?;
        rows.extend(users.into_iter().flatten().map(row));
    }
    sanitize(&mut rows);
    Ok(json!(rows))
}

async fn fetch(url: &str, token: Option<String>, term: &str) -> Result<Vec<Row>> {
    let http = client()?;
    let mut rows = if let Some(token) = token {
        let page: Page = decode(
            http.get(url)
                .header("Client-Id", CLIENT)
                .bearer_auth(token)
                .query(&[("query", term), ("first", "20"), ("live_only", "false")])
                .send_helix()
                .await,
        )
        .await?;
        page.data
    } else {
        public_rows(public(&http, url, QUERY, json!({"term":term})).await?)?
    };
    sanitize(&mut rows);
    rows.truncate(20);
    Ok(rows)
}

fn sanitize(rows: &mut Vec<Row>) {
    let mut seen = HashSet::new();
    rows.retain_mut(|row| {
        if !trusted_avatar(&row.avatar) {
            row.avatar.clear();
        }
        crate::chat::valid_login(&row.login)
            && (1..=32).contains(&row.id.len())
            && row.id.bytes().all(|c| c.is_ascii_digit())
            && !row.name.trim().is_empty()
            && row.name.len() <= 256
            && seen.insert(row.id.clone())
    });
}

#[derive(Default)]
pub struct Search {
    sources: std::sync::Arc<tokio::sync::Mutex<sources::Cache>>,
    session: Option<Session>,
    task: Option<tauri::async_runtime::JoinHandle<()>>,
}

impl Search {
    pub fn update(&mut self, current: Option<&Session>) {
        if let (Some(previous), Some(now)) = (&self.session, current) {
            if previous.same_token(now) {
                return;
            }
        }
        if self.session.as_ref().map(Session::user_id) != current.map(Session::user_id) {
            self.cancel();
        }
        self.session = current.map(Session::socket_session);
    }

    fn cancel(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }

    pub fn start(&mut self, request: Request, respond: impl FnOnce(Value) + Send + 'static) {
        let term = request.channel_search.trim();
        if request.owner.as_deref() != self.session.as_ref().map(Session::user_id)
            || request.nonce.len() > 64
            || term.chars().count() > 100
        {
            return;
        }
        self.cancel();
        if term.is_empty() {
            return;
        }
        let token = self
            .session
            .as_ref()
            .map(|session| session.tokens.access_token.clone());
        let endpoint = if token.is_some() { HELIX } else { PUBLIC };
        self.task = Some(tauri::async_runtime::spawn(async move {
            let rows = fetch(endpoint, token, request.channel_search.trim())
                .await
                .ok();
            respond(json!({"owner":request.owner,"nonce":request.nonce,"rows":rows}));
        }));
    }
}


