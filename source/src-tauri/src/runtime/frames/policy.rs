use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub host: String,
    pub(super) path: String,
    pub(super) query: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Permission {
    pub links: Vec<Route>,
    pub host: String,
    pub path: String,
    pub sdk: String,
    pub loader: String,
    length: usize,
    times: Vec<String>,
    pub width: u16,
    pub height: u16,
    pub adapter: Adapter,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Adapter {
    pub api: String,
    pub origin: String,
    pub start: String,
    callback: String,
    namespace: String,
    player: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state: Option<String>,
    ready: String,
    error: String,
    mute: String,
    muted: String,
    volume: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gain: Option<String>,
    unmute: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autoplay: Option<Autoplay>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Autoplay {
    blocked: String,
}

fn domain(host: &str) -> bool {
    super::super::package::pattern(host)
        && !host.contains('*')
        && !["localhost", "local", "internal", "home", "lan", "twitch.tv"]
            .iter()
            .any(|name| host == *name || host.ends_with(&format!(".{name}")))
        && Url::parse(&format!("https://{host}/")).is_ok_and(|url| url.domain() == Some(host))
}

fn path(value: &str) -> bool {
    value.starts_with('/')
        && value.len() <= 128
        && !value.contains("//")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/_-".contains(&b))
}

fn key(name: &str) -> bool {
    (1..=48).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !matches!(
            name,
            "constructor"
                | "prototype"
                | "Function"
                | "Object"
                | "eval"
                | "window"
                | "self"
                | "parent"
                | "top"
                | "location"
                | "document"
        )
}

impl Permission {
    pub fn controls_volume(&self) -> bool {
        self.adapter.gain.is_some()
    }

    pub fn valid(&self) -> bool {
        let a = &self.adapter;
        domain(&self.host)
            && self.path != "/"
            && path(&self.path)
            && self.path.ends_with('/')
            && path(&self.sdk)
            && !self.sdk.ends_with('/')
            && self.loader != "/"
            && path(&self.loader)
            && self.loader.ends_with('/')
            && (1..=12).contains(&self.links.len())
            && self.links.iter().all(|r| {
                domain(&r.host)
                    && path(&r.path)
                    && r.query.as_deref().is_none_or(key)
                    && r.query.is_some() != r.path.ends_with('/')
            })
            && [&a.api, &a.origin, &a.start]
                .iter()
                .all(|name| !name.eq_ignore_ascii_case("autoplay"))
            && matches!(a.mute.as_str(), "mute" | "silence")
            && matches!(a.unmute.as_str(), "unMute" | "unmute" | "restore")
            && matches!(a.muted.as_str(), "isMuted" | "silent")
            && matches!(a.gain.as_deref(), None | Some("setVolume"))
            && matches!(a.volume.as_str(), "getVolume" | "level")
            && (6..=64).contains(&self.length)
            && self.times.len() <= 3
            && self.times.iter().all(|t| key(t))
            && (200..=1920).contains(&self.width)
            && (200..=1080).contains(&self.height)
            && a.autoplay.as_ref().is_none_or(|autoplay| {
                key(&autoplay.blocked)
                    && autoplay.blocked != a.ready
                    && autoplay.blocked != a.error
                    && a.state
                        .as_ref()
                        .is_some_and(|state| state != &autoplay.blocked)
            })
            && a.state
                .as_ref()
                .is_none_or(|s| key(s) && s != &a.ready && s != &a.error)
            && [
                &a.api,
                &a.origin,
                &a.start,
                &a.callback,
                &a.namespace,
                &a.player,
                &a.ready,
                &a.error,
                &a.mute,
                &a.muted,
                &a.volume,
                &a.unmute,
            ]
            .into_iter()
            .all(|s| key(s))
    }

    pub fn accepts(&self, id: &str) -> bool {
        id.len() == self.length
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    }

    pub fn parse(&self, raw: &str) -> Option<(String, String)> {
        if raw.len() > 2048 || raw.contains(['\\', '\n', '\r', '\t', ' ']) {
            return None;
        }
        let url = Url::parse(raw).ok()?;
        let host = url.domain()?;
        let rest = raw.strip_prefix("https://")?.strip_prefix(host)?;
        if !rest.starts_with('/') || rest.split(['?', '#']).next() != Some(url.path()) {
            return None;
        }
        for route in &self.links {
            if route.host != host {
                continue;
            }
            let id = match &route.query {
                Some(name) if url.path() == route.path => {
                    let mut ids = url.query_pairs().filter(|(k, _)| k == name.as_str());
                    let id = ids.next()?.1.into_owned();
                    if ids.next().is_some() {
                        return None;
                    }
                    id
                }
                None => {
                    let Some(value) = url.path().strip_prefix(&route.path) else {
                        continue;
                    };
                    value.strip_suffix('/').unwrap_or(value).to_owned()
                }
                _ => continue,
            };
            if !self.accepts(&id) {
                continue;
            }
            let time = url
                .query_pairs()
                .chain(url::form_urlencoded::parse(
                    url.fragment().unwrap_or_default().as_bytes(),
                ))
                .find(|(name, _)| self.times.iter().any(|t| t == name))
                .map(|(_, s)| s.into_owned())
                .unwrap_or_default();
            if time.len() > 20
                || !time
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b"hms".contains(&b))
            {
                return None;
            }
            return Some((id, time));
        }
        None
    }

    #[cfg(any(target_os = "macos", test))]
    pub fn canonical(&self, id: &str) -> Option<String> {
        if !self.accepts(id) {
            return None;
        }
        let route = self.links.first()?;
        let prefix = format!("https://{}{}", route.host, route.path);
        let target = match &route.query {
            Some(name) => format!("{prefix}?{name}={id}"),
            None => format!("{prefix}{id}"),
        };
        (self.parse(&target)?.0 == id).then_some(target)
    }

    pub fn embed(&self, id: &str, start: u32, origin: &str) -> String {
        let mut url = Url::parse(&format!("https://{}{}{}", self.host, self.path, id)).unwrap();
        url.query_pairs_mut()
            .append_pair(&self.adapter.api, "1")
            .append_pair(&self.adapter.origin, origin);
        if start > 0 {
            url.query_pairs_mut()
                .append_pair(&self.adapter.start, &start.to_string());
        }
        url.into()
    }
}
