use super::{decode, Api, Session};
use crate::twitch::HelixRequest;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
    time::Duration,
};
use tokio::time::Instant;
use url::Url;

const HOSTS: &[&str] = &[
    "clips-media-assets.twitch.tv",
    "clips-media-assets2.twitch.tv",
    "static-cdn.jtvnw.net",
];

pub(crate) fn valid_slug(slug: &str) -> bool {
    !["embed", "create"]
        .iter()
        .any(|path| slug.eq_ignore_ascii_case(path))
        && !slug.is_empty()
        && slug.len() <= 128
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(crate) fn clip_link(value: &str) -> bool {
    clip_slug(value).is_some()
}

pub(crate) fn clip_channel(value: &str) -> Option<String> {
    clip_slug(value)?;
    let url = Url::parse(value).ok()?;
    (url.host_str()? != "clips.twitch.tv").then(|| {
        url.path()
            .split('/')
            .nth(1)
            .unwrap_or_default()
            .to_ascii_lowercase()
    })
}

pub(crate) fn clip_slug(value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let parts: Vec<_> = url
        .path()
        .strip_suffix('/')
        .unwrap_or(url.path())
        .split('/')
        .collect();
    let slug = match (url.host_str(), parts.as_slice()) {
        (Some("clips.twitch.tv"), ["", "embed"]) => {
            let mut clips = url.query_pairs().filter(|(key, _)| key == "clip");
            let (_, slug) = clips.next()?;
            if clips.next().is_some() {
                return None;
            }
            slug.into_owned()
        }
        (Some("clips.twitch.tv"), ["", slug]) => (*slug).to_owned(),
        (Some("www.twitch.tv" | "m.twitch.tv" | "twitch.tv"), ["", channel, "clip", slug])
            if (1..=25).contains(&channel.len())
                && channel
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
        {
            (*slug).to_owned()
        }
        _ => return None,
    };
    valid_slug(&slug).then_some(slug)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Clip {
    id: String,
    title: String,
    broadcaster_name: String,
    broadcaster_id: Option<String>,
    thumbnail_url: String,
    duration: Option<f64>,
    view_count: Option<u64>,
}

impl Clip {
    fn valid(&self) -> bool {
        !self.title.trim().is_empty()
            && !self.broadcaster_name.trim().is_empty()
            && Url::parse(&self.thumbnail_url).is_ok_and(|url| {
                url.scheme() == "https"
                    && url.port().is_none()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.host_str().is_some_and(|host| HOSTS.contains(&host))
            })
    }
}

#[derive(Deserialize)]
struct Clips {
    data: Vec<Clip>,
}

struct Cache {
    entries: VecDeque<(String, Option<Clip>, Instant)>,
    capacity: usize,
}

impl Cache {
    fn get(&mut self, id: &str, now: Instant) -> Option<Option<Clip>> {
        let index = self.entries.iter().position(|entry| entry.0 == id)?;
        let entry = self.entries.remove(index)?;
        if now >= entry.2 {
            return None;
        }
        let clip = entry.1.clone();
        self.entries.push_back(entry);
        Some(clip)
    }

    fn insert(&mut self, id: String, clip: Option<Clip>, expires: Instant) {
        self.entries.push_back((id, clip, expires));
        if self.entries.len() > self.capacity {
            self.entries.pop_front();
        }
    }
}

#[derive(Default, Serialize)]
pub(crate) struct Results {
    queued: Vec<String>,
    clips: Vec<Clip>,
    missing: Vec<String>,
    retry: Vec<String>,
}

impl Results {
    pub(crate) fn is_empty(&self) -> bool {
        self.queued.is_empty()
            && self.clips.is_empty()
            && self.missing.is_empty()
            && self.retry.is_empty()
    }

    fn record(&mut self, key: String, clip: Option<Clip>) {
        if let Some(clip) = clip {
            self.clips.push(clip);
        } else {
            self.missing.push(key);
        }
    }
}

pub(crate) struct Lookup {
    state: Mutex<State>,
    logout: Arc<AtomicBool>,
    publish: Box<dyn Fn(Results) + Send + Sync>,
    changed: tokio::sync::Notify,
}

struct State {
    api: Api,
    session: Session,
    cache: Cache,
    pending: HashSet<String>,
    queue: VecDeque<(String, bool)>,
    next_request: Instant,
    running: bool,
}

impl Lookup {
    pub(crate) fn new(
        api: Api,
        session: &Session,
        logout: Arc<AtomicBool>,
        publish: impl Fn(Results) + Send + Sync + 'static,
    ) -> Self {
        Self {
            state: Mutex::new(State {
                api,
                session: session.socket_session(),
                cache: Cache {
                    entries: VecDeque::new(),
                    capacity: 1024,
                },
                pending: HashSet::new(),
                queue: VecDeque::new(),
                next_request: Instant::now(),
                running: false,
            }),
            logout,
            publish: Box::new(publish),
            changed: tokio::sync::Notify::new(),
        }
    }

    pub(crate) fn update_session(&self, session: &Session) {
        let mut state = self.state.lock().unwrap();
        if !state.session.same_token(session) {
            state.session = session.socket_session();
        }
    }

    pub(crate) fn submit(self: &Arc<Self>, ids: Vec<String>) -> Results {
        let mut state = self.state.lock().unwrap();
        let mut results = Results::default();
        let mut seen = HashSet::with_capacity(ids.len());
        for id in ids {
            let key = id.to_ascii_lowercase();
            if !seen.insert(key.clone()) {
                continue;
            }
            if let Some(clip) = state.cache.get(&key, Instant::now()) {
                results.record(key, clip);
            } else if state.pending.contains(&key) {
                results.queued.push(key);
            } else if state.pending.len() < 4096 {
                results.queued.push(key.clone());
                state.pending.insert(key);
                state.queue.push_back((id, false));
            } else {
                results.retry.push(key);
            }
        }
        if !state.running && !state.queue.is_empty() {
            state.running = true;
            tokio::spawn(Self::drain(Arc::downgrade(self)));
        }
        results
    }

    pub(crate) async fn broadcaster(
        self: &Arc<Self>,
        slug: &str,
    ) -> Option<(String, String, String)> {
        let results = self.submit(vec![slug.to_owned()]);
        if let Some(clip) = results.clips.into_iter().next() {
            return Some((clip.broadcaster_id?, clip.title, clip.broadcaster_name));
        }
        let key = slug.to_ascii_lowercase();
        while !self.logout.load(Ordering::Acquire) {
            let changed = self.changed.notified();
            {
                let mut state = self.state.lock().unwrap();
                if let Some(clip) = state.cache.get(&key, Instant::now()) {
                    let clip = clip?;
                    return Some((clip.broadcaster_id?, clip.title, clip.broadcaster_name));
                }
                if !state.pending.contains(&key) {
                    return None;
                }
            }
            changed.await;
        }
        None
    }

    async fn drain(lookup: Weak<Self>) {
        loop {
            let Some(next_request) = lookup.upgrade().and_then(|lookup| {
                let mut state = lookup.state.lock().unwrap();
                if state.queue.is_empty() {
                    state.running = false;
                    return None;
                }
                Some(state.next_request)
            }) else {
                return;
            };
            tokio::time::sleep_until(next_request).await;
            let Some((batch, api, session)) = lookup.upgrade().and_then(|lookup| {
                if lookup.logout.load(Ordering::Acquire) {
                    return None;
                }
                let mut state = lookup.state.lock().unwrap();
                state.next_request = Instant::now() + Duration::from_secs(1);
                let mut bytes = 0;
                let end = state
                    .queue
                    .iter()
                    .take(100)
                    .take_while(|(id, _)| {
                        bytes += id.len() + 4;
                        bytes <= 7400
                    })
                    .count();
                let batch = state.queue.drain(..end).collect::<Vec<_>>();
                Some((batch, state.api.clone(), state.session.socket_session()))
            }) else {
                return;
            };
            let query: Vec<_> = batch.iter().map(|(id, _)| ("id", id)).collect();
            let response = api
                .chat_request(&session, reqwest::Method::GET, "clips")
                .query(&query)
                .send_helix()
                .await;
            let backoff = response.as_ref().ok().and_then(rate_limit_wait);
            let response: super::Result<Clips> = decode(response).await;
            let Some(lookup) = lookup.upgrade() else {
                return;
            };
            if lookup.logout.load(Ordering::Acquire) {
                return;
            }
            let results = lookup.complete(batch, response, backoff);
            lookup.changed.notify_waiters();
            if !results.is_empty() {
                (lookup.publish)(results);
            }
        }
    }

    fn complete(
        &self,
        batch: Vec<(String, bool)>,
        response: super::Result<Clips>,
        backoff: Option<Duration>,
    ) -> Results {
        let mut state = self.state.lock().unwrap();
        let now = Instant::now();
        if let Some(wait) = backoff {
            state.next_request = now + wait;
        }
        let mut results = Results::default();
        for (id, retried) in batch {
            if backoff.is_some() && !retried {
                state.queue.push_back((id, true));
                continue;
            }
            let key = id.to_ascii_lowercase();
            state.pending.remove(&key);
            match &response {
                Ok(rows) => {
                    let clip = rows
                        .data
                        .iter()
                        .find(|clip| clip.id.eq_ignore_ascii_case(&id) && clip.valid())
                        .cloned();
                    let ttl = if clip.is_some() { 900 } else { 60 };
                    state
                        .cache
                        .insert(key.clone(), clip.clone(), now + Duration::from_secs(ttl));
                    results.record(key, clip);
                }
                Err(_) => results.retry.push(key),
            }
        }
        results
    }
}

fn rate_limit_wait(response: &reqwest::Response) -> Option<Duration> {
    if response.status() != reqwest::StatusCode::TOO_MANY_REQUESTS {
        return None;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let wait = response
        .headers()
        .get("ratelimit-reset")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .map_or(60, |reset| reset.saturating_sub(now).clamp(1, 300));
    Some(Duration::from_secs(wait))
}


