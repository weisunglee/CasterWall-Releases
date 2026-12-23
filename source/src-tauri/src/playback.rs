use crate::gql::{hex, remote, Endpoints, Fault, Gql};
use axum::{
    body::Body,
    http::{header, Method, Response, StatusCode},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    any::Any,
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

pub type Source = (String, String);

pub fn official() -> Source {
    ("site".into(), "web".into())
}
const PLAYLIST: &str = "application/vnd.apple.mpegurl";
const SEGMENT: &str = "application/octet-stream";
const SESSION_IDLE: Duration = Duration::from_secs(120);
const MAX_SESSIONS: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    id: String,
    attributes: String,
    url: String,
}

#[derive(Clone, PartialEq)]
pub struct Opened {
    pub source: Source,
    pub variants: Vec<Variant>,
}

#[derive(Default)]
pub struct Session {
    pub opened: Option<Opened>,
    state: Option<Box<dyn Any + Send>>,
    trace: Trace,
}

impl Session {
    pub fn state_mut<T: Default + Send + 'static>(&mut self) -> &mut T {
        if !self.state.as_ref().is_some_and(|state| state.is::<T>()) {
            self.state = Some(Box::new(T::default()));
        }
        self.state.as_mut().unwrap().downcast_mut().unwrap()
    }

    pub fn state<T: 'static>(&self) -> Option<&T> {
        self.state.as_ref()?.downcast_ref()
    }
}

#[derive(Default)]
struct Trace {
    action: &'static str,
    segments: usize,
    sequence: Option<u64>,
    status: u16,
}

pub struct Served {
    pub playlist: String,
    pub segments: usize,
    pub action: &'static str,
}

pub type Opening<'a> = Pin<Box<dyn Future<Output = Result<Opened, Fault>> + Send + 'a>>;

pub type Recovering<'a> =
    Pin<Box<dyn Future<Output = Result<(Opened, String), Fault>> + Send + 'a>>;

pub type Serving<'a> = Pin<Box<dyn Future<Output = Result<Served, StatusCode>> + Send + 'a>>;

pub trait Filter: Send + Sync {
    fn epoch(&self) -> u64;
    fn default_source(&self) -> Source;
    fn open<'a>(&'a self, access: Access<'a>) -> Opening<'a>;
    fn recover<'a>(&'a self, access: Access<'a>, failed: Option<&'a Opened>) -> Recovering<'a>;
    fn serve<'a>(
        &'a self,
        access: Access<'a>,
        session: &'a mut Session,
        current: String,
    ) -> Serving<'a>;
    fn debug(&self, session: &Session, report: &mut serde_json::Map<String, serde_json::Value>);
}

#[derive(Clone, Copy)]
pub struct Access<'a> {
    hub: &'a Hub,
    pub login: &'a str,
    pub quality: &'a str,
}

impl Access<'_> {
    pub async fn open(&self, source: Source) -> Result<Opened, Fault> {
        let variants = self.hub.open(self.login, &source).await?;
        Ok(Opened { source, variants })
    }

    pub async fn fetch(&self, variants: &[Variant]) -> Result<String, Fault> {
        self.hub.fetch(variants, self.quality).await
    }

    pub fn rewrite(&self, playlist: &str, drop: impl Fn(usize) -> bool) -> (String, usize) {
        rewrite(playlist, drop, |url| self.hub.segment_path(url))
    }
}

struct SessionEntry {
    session: Arc<tokio::sync::Mutex<Session>>,
    last_used: Instant,
}

pub struct Hub {
    secret: String,
    gql: Gql,
    filter: Option<Arc<dyn Filter>>,
    epoch: AtomicU64,
    sessions: Mutex<HashMap<String, SessionEntry>>,
}

fn attribute<'a>(attributes: &'a str, key: &str) -> Option<&'a str> {
    Regex::new(&format!(r#"(?:^|,){key}=(?:"([^"]*)"|([^,]*))"#))
        .unwrap()
        .captures(attributes)
        .and_then(|found| found.get(1).or(found.get(2)))
        .map(|value| value.as_str())
}

fn identifier(value: &str) -> bool {
    (1..=32).contains(&value.len())
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn channel(value: &str) -> bool {
    (1..=25).contains(&value.len())
        && value
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

fn variants(master: &str) -> Vec<Variant> {
    let mut found = Vec::new();
    let mut name = None;
    let mut pending = None;
    for line in master.lines().map(str::trim) {
        if let Some(attributes) = line.strip_prefix("#EXT-X-MEDIA:") {
            name = attribute(attributes, "NAME");
        } else if let Some(attributes) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            pending = attribute(attributes, "VIDEO")
                .filter(|id| identifier(id) && attribute(attributes, "RESOLUTION").is_some())
                .map(|id| {
                    let mut kept: Vec<String> = ["BANDWIDTH", "RESOLUTION", "FRAME-RATE"]
                        .into_iter()
                        .filter_map(|key| {
                            attribute(attributes, key).map(|value| format!("{key}={value}"))
                        })
                        .collect();
                    if let Some(codecs) = attribute(attributes, "CODECS") {
                        kept.push(format!("CODECS=\"{codecs}\""));
                    }
                    kept.push(format!("NAME=\"{}\"", name.unwrap_or(id)));
                    (id.to_owned(), kept.join(","))
                });
        } else if !line.is_empty() && !line.starts_with('#') {
            if let Some((id, attributes)) = pending.take().filter(|_| remote(line)) {
                found.push(Variant {
                    id,
                    attributes,
                    url: line.to_owned(),
                });
            }
        }
    }
    found
}

fn pick<'a>(variants: &'a [Variant], quality: &str) -> Option<&'a Variant> {
    variants
        .iter()
        .find(|variant| variant.id == quality)
        .or(variants.last())
}

pub fn sequence(playlist: &str) -> Option<u64> {
    playlist
        .lines()
        .find_map(|line| line.trim().strip_prefix("#EXT-X-MEDIA-SEQUENCE:"))
        .and_then(|value| value.parse().ok())
}

fn rewrite(
    playlist: &str,
    drop: impl Fn(usize) -> bool,
    segment: impl Fn(&str) -> String,
) -> (String, usize) {
    let mut out: Vec<String> = Vec::new();
    let mut held: Vec<&str> = Vec::new();
    let mut sequence = None;
    let mut discontinuity = false;
    let mut ad = false;
    let mut kept = 0;
    let mut dropped_head = 0;
    for (number, line) in playlist.lines().map(str::trim).enumerate() {
        if line.is_empty() || line.starts_with("#EXT-X-TWITCH-PREFETCH") {
            continue;
        }
        if line.starts_with("#EXT-X-MEDIA-SEQUENCE:") {
            sequence = Some(out.len());
            out.push(line.to_owned());
        } else if line.starts_with("#EXT-X-DATERANGE") {
            if !drop(number) {
                out.push(line.to_owned());
            }
        } else if line == "#EXT-X-DISCONTINUITY" {
            discontinuity = true;
        } else if line.starts_with("#EXTINF") {
            ad = drop(number);
            held.push(line);
        } else if line.starts_with("#EXT-X-PROGRAM-DATE-TIME") {
            held.push(line);
        } else if let Some(map) = line.strip_prefix("#EXT-X-MAP:") {
            if let Some(url) = attribute(map, "URI").filter(|url| remote(url)) {
                out.push(format!("#EXT-X-MAP:URI=\"{}\"", segment(url)));
            }
        } else if line.starts_with('#') {
            out.push(line.to_owned());
        } else {
            if ad {
                held.clear();
                if kept == 0 {
                    dropped_head += 1;
                }
            } else if remote(line) {
                if std::mem::take(&mut discontinuity) {
                    out.push("#EXT-X-DISCONTINUITY".into());
                }
                out.extend(held.drain(..).map(str::to_owned));
                out.push(segment(line));
                kept += 1;
            } else {
                held.clear();
            }
            ad = false;
        }
    }
    if let Some(index) = sequence.filter(|_| dropped_head > 0) {
        if let Ok(first) = out[index]["#EXT-X-MEDIA-SEQUENCE:".len()..].parse::<u64>() {
            out[index] = format!("#EXT-X-MEDIA-SEQUENCE:{}", first + dropped_head);
        }
    }
    out.push(String::new());
    (out.join("\n"), kept)
}

fn reply(status: StatusCode, mime: &'static str, body: Body) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header("Cross-Origin-Resource-Policy", "same-origin")
        .body(body)
        .unwrap()
}

fn failure(fault: Fault) -> StatusCode {
    match fault {
        Fault::Offline => StatusCode::NOT_FOUND,
        _ => StatusCode::BAD_GATEWAY,
    }
}

impl Hub {
    pub fn new() -> Arc<Self> {
        Self::with(
            Gql::new(Endpoints::default()),
            Some(crate::runtime::filter()),
        )
    }

    pub(crate) fn with(gql: Gql, filter: Option<Arc<dyn Filter>>) -> Arc<Self> {
        Arc::new(Self {
            secret: hex(16),
            gql,
            filter,
            epoch: Default::default(),
            sessions: Default::default(),
        })
    }

    pub fn base(&self) -> String {
        format!("/play/{}/", self.secret)
    }

    fn sign(&self, url: &str) -> String {
        let digest = Sha256::new()
            .chain_update(self.secret.as_bytes())
            .chain_update(b"\n")
            .chain_update(url.as_bytes())
            .finalize();
        digest[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn segment_path(&self, url: &str) -> String {
        format!(
            "{}seg/{}/{}",
            self.base(),
            self.sign(url),
            URL_SAFE_NO_PAD.encode(url)
        )
    }

    fn session(&self, key: &str, create: bool) -> Option<Arc<tokio::sync::Mutex<Session>>> {
        let mut sessions = self.sessions.lock().unwrap();
        let epoch = self.filter.as_ref().map_or(0, |filter| filter.epoch());
        if self.epoch.swap(epoch, Ordering::AcqRel) != epoch {
            sessions.clear();
        }
        let now = Instant::now();
        if let Some(entry) = sessions.get_mut(key) {
            if create {
                entry.last_used = now;
            }
            return Some(entry.session.clone());
        }
        if !create {
            return None;
        }
        sessions.retain(|_, entry| {
            now.duration_since(entry.last_used) < SESSION_IDLE
                || Arc::strong_count(&entry.session) > 1
        });
        if sessions.len() >= MAX_SESSIONS {
            return None;
        }
        let session = Arc::default();
        sessions.insert(
            key.to_owned(),
            SessionEntry {
                session: Arc::clone(&session),
                last_used: now,
            },
        );
        Some(session)
    }

    async fn open(&self, login: &str, source: &Source) -> Result<Vec<Variant>, Fault> {
        let found = variants(&self.gql.master(login, (&source.0, &source.1)).await?);
        if found.is_empty() {
            Err(Fault::Invalid)
        } else {
            Ok(found)
        }
    }

    async fn master(&self, login: &str, key: &str) -> Result<String, StatusCode> {
        let session = self
            .session(key, true)
            .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
        let mut session = session.lock().await;
        let access = Access {
            hub: self,
            login,
            quality: "",
        };
        let opened = match &self.filter {
            Some(filter) => filter.open(access).await,
            None => access.open(official()).await,
        }
        .map_err(failure)?;
        let mut master = String::from("#EXTM3U\n");
        for variant in &opened.variants {
            master.push_str(&format!(
                "#EXT-X-STREAM-INF:{}\n{}.m3u8\n",
                variant.attributes, variant.id
            ));
        }
        session.opened = Some(opened);
        Ok(master)
    }

    async fn fetch(&self, variants: &[Variant], quality: &str) -> Result<String, Fault> {
        let variant = pick(variants, quality).ok_or(Fault::Invalid)?;
        self.gql.playlist(&variant.url).await
    }

    async fn media(&self, login: &str, key: &str, quality: &str) -> Result<String, StatusCode> {
        let session = self
            .session(key, true)
            .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
        let mut session = session.lock().await;
        let result = self.serve(&mut session, login, quality).await;
        match &result {
            Ok((playlist, segments, action)) => {
                session.trace.action = action;
                session.trace.segments = *segments;
                session.trace.sequence = sequence(playlist);
                session.trace.status = StatusCode::OK.as_u16();
            }
            Err(status) => {
                session.trace.action = "failed";
                session.trace.status = status.as_u16();
            }
        }
        result.map(|(playlist, _, _)| playlist)
    }

    async fn serve(
        &self,
        session: &mut Session,
        login: &str,
        quality: &str,
    ) -> Result<(String, usize, &'static str), StatusCode> {
        let direct = |url: &str| self.segment_path(url);
        let access = Access {
            hub: self,
            login,
            quality,
        };
        let mut current = match &session.opened {
            Some(opened) => access.fetch(&opened.variants).await,
            None => Err(Fault::Network),
        };
        if current.is_err() {
            let (opened, playlist) = match &self.filter {
                Some(filter) => filter.recover(access, session.opened.as_ref()).await,
                None => {
                    let opened = access.open(official()).await.map_err(failure)?;
                    access
                        .fetch(&opened.variants)
                        .await
                        .map(|playlist| (opened, playlist))
                }
            }
            .map_err(failure)?;
            current = Ok(playlist);
            session.opened = Some(opened);
        }
        let current = current.map_err(failure)?;
        let Some(filter) = &self.filter else {
            let (raw, kept) = rewrite(&current, |_| false, direct);
            return Ok((raw, kept, "passthrough"));
        };
        let served = filter.serve(access, session, current).await?;
        Ok((served.playlist, served.segments, served.action))
    }

    async fn debug(&self, key: &str) -> String {
        let entry = self.session(key, false);
        let session = match &entry {
            Some(entry) => Some(entry.lock().await),
            None => None,
        };
        let empty = Session::default();
        let session = session.as_deref().unwrap_or(&empty);
        let (player, platform) = session.opened.as_ref().map_or_else(
            || {
                self.filter
                    .as_ref()
                    .map_or_else(official, |filter| filter.default_source())
            },
            |opened| opened.source.clone(),
        );
        let trace = &session.trace;
        let mut report = serde_json::Map::new();
        if let Some(filter) = &self.filter {
            filter.debug(session, &mut report);
        }
        for (key, value) in [
            ("player", serde_json::json!(player)),
            ("platform", serde_json::json!(platform)),
            ("action", serde_json::json!(trace.action)),
            (
                "qualities",
                serde_json::json!(session
                    .opened
                    .as_ref()
                    .map_or(0, |opened| opened.variants.len())),
            ),
            ("segments", serde_json::json!(trace.segments)),
            ("sequence", serde_json::json!(trace.sequence)),
            ("status", serde_json::json!(trace.status)),
        ] {
            report.insert(key.into(), value);
        }
        serde_json::Value::Object(report).to_string()
    }

    async fn segment(&self, signature: &str, encoded: &str) -> Result<Response<Body>, StatusCode> {
        let url = URL_SAFE_NO_PAD
            .decode(encoded)
            .ok()
            .and_then(|raw| String::from_utf8(raw).ok())
            .filter(|url| self.sign(url) == signature)
            .ok_or(StatusCode::NOT_FOUND)?;
        let upstream = self.gql.segment(&url).await.map_err(failure)?;
        let stream = futures_util::stream::unfold(Some(upstream), |upstream| async {
            let mut upstream = upstream?;
            match upstream.chunk().await {
                Ok(Some(bytes)) => Some((Ok(bytes), Some(upstream))),
                Ok(None) => None,
                Err(error) => Some((Err(error), None)),
            }
        });
        Ok(reply(StatusCode::OK, SEGMENT, Body::from_stream(stream)))
    }

    pub async fn respond(&self, method: &Method, rest: &str) -> Response<Body> {
        let mut parts = rest.split('/');
        let authorized = parts.next() == Some(&self.secret);
        let route = (parts.next(), parts.next(), parts.next(), parts.next());
        let result = match route {
            _ if !authorized || method != Method::GET => Err(StatusCode::NOT_FOUND),
            (Some("seg"), Some(signature), Some(encoded), None) => {
                return self
                    .segment(signature, encoded)
                    .await
                    .unwrap_or_else(|status| reply(status, "text/plain", Body::empty()));
            }
            (Some(login), Some(player), Some(file), None)
                if channel(login)
                    && player.len() == 32
                    && player.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
            {
                let key = format!("{login}/{player}");
                if file == "debug.json" {
                    return reply(
                        StatusCode::OK,
                        "application/json",
                        Body::from(self.debug(&key).await),
                    );
                }
                match file.strip_suffix(".m3u8") {
                    Some("master") => self.master(login, &key).await,
                    Some(quality) if identifier(quality) => self.media(login, &key, quality).await,
                    _ => Err(StatusCode::NOT_FOUND),
                }
            }
            _ => Err(StatusCode::NOT_FOUND),
        };
        match result {
            Ok(playlist) => reply(StatusCode::OK, PLAYLIST, Body::from(playlist)),
            Err(status) => reply(status, "text/plain", Body::empty()),
        }
    }
}


