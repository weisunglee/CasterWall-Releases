use reqwest::{header, Client, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::time::Duration;

pub const CLIENT: &str = "ue6666qo983tsx6so1t0vnawi233wa";
pub(crate) const TV_AGENT: &str = "Mozilla/5.0 (Linux; Android 7.1; Smart Box C1) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/108.0.0.0 Safari/537.36";
pub(crate) const FALLBACK_VERSION: &str = "ef928475-9403-42f2-8a34-55784bd08e16";

pub(crate) type Operation = (&'static str, &'static str);
const PLAYBACK_TOKEN: Operation = (
    "PlaybackAccessToken",
    "ed230aa1e33e07eebb8928504583da78a5173989fadfb1ac94be06a04f3cdbe9",
);

#[derive(Debug, PartialEq)]
pub enum Fault {
    Unauthorized,
    Network,
    Invalid,
    Outdated,
    Offline,
    SubscriberOnly,
    Limited,
    Denied,
}

pub type Result<T> = std::result::Result<T, Fault>;

pub struct Master {
    pub playlist: String,
    pub clock: Option<i64>,
}

fn unix_millis() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

fn server_millis(master: &str) -> Option<f64> {
    let info = master
        .lines()
        .find_map(|line| line.trim().strip_prefix("#EXT-X-TWITCH-INFO:"))?;
    let (_, rest) = info.split_once("SERVER-TIME=\"")?;
    let seconds: f64 = rest.split_once('"')?.0.parse().ok()?;
    (seconds.is_finite() && seconds > 0.0).then_some(seconds * 1000.0)
}

#[derive(Clone)]
pub struct Endpoints {
    pub gql: String,
    pub usher: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            gql: "https://gql.twitch.tv/gql".into(),
            usher: "https://usher.ttvnw.net/api/channel/hls".into(),
        }
    }
}

#[derive(Clone)]
pub struct Gql {
    pub(crate) http: Client,
    ends: Endpoints,
    session: String,
    pub(crate) version: String,
    device: String,
}

pub fn hex(bytes: usize) -> String {
    let mut raw = vec![0; bytes];
    getrandom::fill(&mut raw).expect("system randomness");
    raw.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn remote(url: &str) -> bool {
    url.starts_with("https://") || (cfg!(test) && url.starts_with("http://127.0.0.1:"))
}

pub(crate) async fn decode<T: DeserializeOwned>(response: reqwest::Result<Response>) -> Result<T> {
    let response = response.map_err(|_| Fault::Network)?;
    match response.status() {
        StatusCode::TOO_MANY_REQUESTS => Err(Fault::Limited),
        StatusCode::FORBIDDEN => Err(Fault::Denied),
        StatusCode::UNAUTHORIZED => Err(Fault::Unauthorized),
        status if status.is_success() => response.json().await.map_err(|_| Fault::Invalid),
        _ => Err(Fault::Network),
    }
}

impl Gql {
    pub fn new(ends: Endpoints) -> Self {
        let builder = Client::builder().timeout(Duration::from_secs(20));

        Self {
            http: builder.build().expect("HTTP client"),
            ends,
            session: hex(16),
            version: FALLBACK_VERSION.into(),
            device: hex(16),
        }
    }

    pub(crate) fn request(&self, device: Option<&str>) -> RequestBuilder {
        self.http
            .post(&self.ends.gql)
            .header(header::USER_AGENT, TV_AGENT)
            .header("Client-Id", CLIENT)
            .header("Client-Session-Id", &self.session)
            .header("Client-Version", &self.version)
            .header("X-Device-Id", device.unwrap_or(&self.device))
    }

    pub(crate) async fn query(
        &self,
        request: RequestBuilder,
        (name, hash): Operation,
        variables: Value,
    ) -> Result<Value> {
        let response = request
            .json(&json!({
                "operationName": name,
                "variables": variables,
                "extensions": {"persistedQuery": {"version": 1, "sha256Hash": hash}},
            }))
            .send()
            .await;
        crate::app_log::outcome("gql", name, &response);
        let mut body: Value = decode(response).await?;
        if let Some(errors) = body.get("errors").filter(|v| !v.is_null()) {
            if let Some(log) = crate::app_log::active() {
                log.event(
                    crate::app_log::Level::Warn,
                    "gql",
                    name,
                    Some(("status", 200)),
                );
            }
            let errors = errors.as_array().ok_or(Fault::Invalid)?;
            let code = |value: &str| {
                errors
                    .iter()
                    .any(|error| error["extensions"]["code"] == value)
            };
            if code("PERSISTED_QUERY_NOT_FOUND") {
                return Err(Fault::Outdated);
            }
            if code("RATE_LIMITED") {
                return Err(Fault::Limited);
            }
            if code("FORBIDDEN") {
                return Err(Fault::Denied);
            }
            let has = |needle: &str| {
                errors.iter().any(|error| {
                    error["message"].as_str().is_some_and(|message| {
                        message
                            .to_ascii_lowercase()
                            .contains(&needle.to_ascii_lowercase())
                    })
                })
            };
            if has("PersistedQueryNotFound") {
                return Err(Fault::Outdated);
            }
            if has("failed integrity check") {
                return Err(Fault::Denied);
            }
            if has("unauthorized")
                || errors.iter().any(|e| {
                    matches!(
                        e["extensions"]["code"].as_str(),
                        Some("UNAUTHENTICATED" | "UNAUTHORIZED")
                    )
                })
            {
                return Err(Fault::Unauthorized);
            }
            if body["data"].is_null() || (!errors.is_empty() && name != PLAYBACK_TOKEN.0) {
                return Err(Fault::Invalid);
            }
        }
        Ok(body["data"].take())
    }

    pub(crate) async fn text(&self, url: &str, agent: &str) -> Result<String> {
        let response = self
            .http
            .get(url)
            .header(header::USER_AGENT, agent)
            .send()
            .await;
        crate::app_log::outcome("playback", "playlist", &response);
        let response = response.map_err(|_| Fault::Network)?;
        if !response.status().is_success() {
            return Err(Fault::Network);
        }
        response.text().await.map_err(|_| Fault::Network)
    }

    pub async fn master(&self, login: &str, source: (&str, &str)) -> Result<Master> {
        self.master_with(self.request(None), login, source).await
    }

    pub(crate) async fn master_with(
        &self,
        request: RequestBuilder,
        login: &str,
        (player, platform): (&str, &str),
    ) -> Result<Master> {
        let data = self
            .query(
                request,
                PLAYBACK_TOKEN,
                json!({
                    "login": login,
                    "isLive": true,
                    "isVod": false,
                    "vodID": "",
                    "playerType": player,
                    "platform": platform,
                }),
            )
            .await?;
        let token = &data["streamPlaybackAccessToken"];
        let signature = token["signature"].as_str().ok_or(Fault::Invalid)?;
        let value = token["value"].as_str().ok_or(Fault::Invalid)?;
        if let Ok(value) = serde_json::from_str::<Value>(value) {
            let authorization = &value["authorization"];
            if authorization["forbidden"] == true
                && authorization["reason"] == "UNAUTHORIZED_ENTITLEMENTS"
            {
                return Err(Fault::SubscriberOnly);
            }
        }
        let sent = unix_millis();
        let master = self
            .http
            .get(format!("{}/{login}.m3u8", self.ends.usher))
            .query(&[
                ("sig", signature),
                ("token", value),
                ("allow_source", "true"),
                ("fast_bread", "true"),
            ])
            .header(header::USER_AGENT, TV_AGENT)
            .send()
            .await
            .map_err(|_| Fault::Network)?;
        let received = unix_millis();
        match master.status() {
            status if status.is_success() => {
                let playlist = master.text().await.map_err(|_| Fault::Network)?;
                let clock = server_millis(&playlist)
                    .map(|server| (server - (sent + received) / 2.0).round() as i64);
                Ok(Master { playlist, clock })
            }
            StatusCode::NOT_FOUND => Err(Fault::Offline),
            StatusCode::FORBIDDEN => {
                let errors = master.json::<Vec<Value>>().await.unwrap_or_default();
                if errors
                    .iter()
                    .any(|error| error["error_code"] == "unauthorized_entitlements")
                {
                    Err(Fault::SubscriberOnly)
                } else {
                    Err(Fault::Network)
                }
            }
            _ => Err(Fault::Network),
        }
    }

    pub async fn playlist(&self, url: &str) -> Result<String> {
        if !remote(url) {
            return Err(Fault::Invalid);
        }
        self.text(url, TV_AGENT).await
    }

    pub async fn segment(&self, url: &str) -> Result<Response> {
        if !remote(url) {
            return Err(Fault::Invalid);
        }
        let response = self
            .http
            .get(url)
            .header(header::USER_AGENT, TV_AGENT)
            .send()
            .await
            .map_err(|_| Fault::Network)?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(Fault::Network)
        }
    }
}
