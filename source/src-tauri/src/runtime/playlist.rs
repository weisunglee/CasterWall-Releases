use crate::{
    gql::Fault,
    playback::{
        official, Access, Filter, Opened, Opening, Recovering, Served, Serving, Session, Source,
    },
};
use axum::http::StatusCode;
use serde_json::{json, Map, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{
    mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender},
    watch,
};

const CHANNEL_IDLE: Duration = Duration::from_secs(120);
const MAX_CHANNELS: usize = 4096;
const WAIT: Duration = Duration::from_secs(8);
const ALTERNATES: u8 = 8;
const DROPPED: usize = 4096;
const LINES: usize = 6;
const WIDTH: usize = 160;

enum Command {
    Alternate(Source),
    Serve(Answer),
}

#[derive(Clone)]
struct Answer {
    alternate: bool,
    drop: HashSet<usize>,
    report: Vec<String>,
}

struct Waiting {
    commands: UnboundedSender<Command>,
    opened: u8,
}

#[derive(Default)]
struct Inner {
    plugin: Option<mpsc::Sender<Value>>,
    on: bool,
    source: Option<Source>,
    epoch: u64,
    next: u64,
    waiting: HashMap<u64, Waiting>,
    channels: HashMap<String, Entry>,
}

type Outcome = (Answer, Option<(Opened, String)>);

struct Flight {
    source: Source,
    quality: String,
    playlist: String,
    outcome: watch::Receiver<Option<Arc<Outcome>>>,
}

#[derive(Default)]
struct Channel {
    alternate: Mutex<Option<Opened>>,
    recovering: tokio::sync::Mutex<()>,
    flight: Mutex<Option<Flight>>,
}

struct Entry {
    channel: Arc<Channel>,
    last_used: Instant,
}

pub struct Switch {
    inner: Arc<Mutex<Inner>>,
    wait: Duration,
    idle: Duration,
}

#[derive(Default)]
struct Kept {
    full: HashMap<(String, bool), String>,
    report: Vec<String>,
}

struct Pending<'a>(&'a Switch, u64);

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.0.inner.lock().unwrap().waiting.remove(&self.1);
    }
}

fn name(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| {
            (1..=32).contains(&text.len())
                && text
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-')
        })
        .map(str::to_owned)
}

fn source(request: &Value) -> Option<Source> {
    Some((name(&request["player"])?, name(&request["platform"])?))
}

fn answer(request: &Value) -> Option<Answer> {
    let alternate = match &request["from"] {
        Value::Null => false,
        Value::String(from) if from == "current" => false,
        Value::String(from) if from == "alternate" => true,
        _ => return None,
    };
    let drop = match &request["drop"] {
        Value::Null => HashSet::new(),
        Value::Array(lines) if lines.len() <= DROPPED => lines
            .iter()
            .map(|line| line.as_u64().map(|line| line as usize))
            .collect::<Option<_>>()?,
        _ => return None,
    };
    let report = match &request["report"] {
        Value::Null => Vec::new(),
        Value::Array(lines) if lines.len() <= LINES => lines
            .iter()
            .map(|line| {
                line.as_str().map(|line| {
                    line.chars()
                        .filter(|c| !c.is_control())
                        .take(WIDTH)
                        .collect()
                })
            })
            .collect::<Option<_>>()?,
        _ => return None,
    };
    Some(Answer {
        alternate,
        drop,
        report,
    })
}

impl Default for Switch {
    fn default() -> Self {
        Self::new(WAIT)
    }
}

impl Switch {
    pub fn new(wait: Duration) -> Self {
        Self {
            inner: Default::default(),
            wait,
            idle: CHANNEL_IDLE,
        }
    }

    pub fn attach(&self, plugin: mpsc::Sender<Value>) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.plugin.is_some() {
            return false;
        }
        inner.plugin = Some(plugin);
        true
    }

    pub fn detach(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.plugin = None;
        inner.waiting.clear();
        inner.channels.clear();
        if std::mem::take(&mut inner.on) || inner.source.take().is_some() {
            inner.epoch += 1;
        }
    }

    pub fn handle(&self, request: &Value) -> Value {
        let outcome = match request["op"].as_str() {
            Some("playlists") => self.configure(request),
            Some("alternate") => request["id"]
                .as_u64()
                .zip(source(request))
                .ok_or("request")
                .and_then(|(id, source)| self.command(id, Command::Alternate(source))),
            Some("serve") => request["id"]
                .as_u64()
                .zip(answer(request))
                .ok_or("request")
                .and_then(|(id, answer)| self.command(id, Command::Serve(answer))),
            _ => Err("unsupported"),
        };
        match outcome {
            Ok(()) => json!({}),
            Err(error) => json!({"error": error}),
        }
    }

    fn configure(&self, request: &Value) -> Result<(), &'static str> {
        let on = request["on"].as_bool().ok_or("request")?;
        let chosen = match (&request["player"], &request["platform"]) {
            (Value::Null, Value::Null) => None,
            _ => Some(source(request).ok_or("request")?),
        }
        .filter(|_| on);
        let mut inner = self.inner.lock().unwrap();
        if inner.on != on || inner.source != chosen {
            inner.on = on;
            inner.source = chosen;
            inner.channels.clear();
            inner.epoch += 1;
        }
        Ok(())
    }

    fn channel(&self, login: &str) -> Option<Arc<Channel>> {
        let mut inner = self.inner.lock().unwrap();
        if !inner.on {
            return None;
        }
        let now = Instant::now();
        if let Some(entry) = inner.channels.get_mut(login) {
            if now.duration_since(entry.last_used) < self.idle
                || Arc::strong_count(&entry.channel) > 1
            {
                entry.last_used = now;
                return Some(entry.channel.clone());
            }
            inner.channels.remove(login);
        }
        if inner.channels.len() >= MAX_CHANNELS {
            return None;
        }
        let channel = Arc::default();
        inner.channels.insert(
            login.to_owned(),
            Entry {
                channel: Arc::clone(&channel),
                last_used: now,
            },
        );
        let owner = Arc::downgrade(&self.inner);
        let watched = Arc::downgrade(&channel);
        let login = login.to_owned();
        let idle = self.idle;
        tokio::spawn(async move {
            let mut delay = idle;
            loop {
                tokio::time::sleep(delay).await;
                let Some(owner) = owner.upgrade() else { break };
                let mut inner = owner.lock().unwrap();
                let Some(entry) = inner.channels.get(&login) else {
                    break;
                };
                if !watched.ptr_eq(&Arc::downgrade(&entry.channel)) {
                    break;
                }
                delay = idle.saturating_sub(entry.last_used.elapsed());
                if delay.is_zero() {
                    if Arc::strong_count(&entry.channel) == 1 {
                        inner.channels.remove(&login);
                        break;
                    }
                    delay = idle;
                }
            }
        });
        Some(channel)
    }

    async fn open_player(&self, access: Access<'_>) -> Result<Opened, Fault> {
        if let Some(channel) = self.channel(access.login) {
            if let Some(chosen) = channel.alternate.lock().unwrap().as_ref() {
                return Ok(chosen.clone());
            }
        }
        access.open(self.default_source()).await
    }

    async fn recover_player(
        &self,
        access: Access<'_>,
        failed: Option<&Opened>,
    ) -> Result<(Opened, String), Fault> {
        if let Some(channel) = self.channel(access.login) {
            let _recovering = channel.recovering.lock().await;
            let chosen = channel.alternate.lock().unwrap().clone();
            if let Some(chosen) = chosen {
                if Some(&chosen) != failed {
                    if let Ok(playlist) = access.fetch(&chosen.variants).await {
                        return Ok((chosen, playlist));
                    }
                }
                let refreshed = async {
                    let opened = access.open(chosen.source.clone()).await?;
                    let playlist = access.fetch(&opened.variants).await?;
                    Ok::<_, Fault>((opened, playlist))
                }
                .await
                .ok();
                let mut alternate = channel.alternate.lock().unwrap();
                if alternate.as_ref() == Some(&chosen) {
                    *alternate = refreshed.as_ref().map(|(opened, _)| opened.clone());
                }
                if let Some(result) = refreshed {
                    return Ok(result);
                }
            }
        }
        let opened = access.open(self.default_source()).await?;
        let playlist = access.fetch(&opened.variants).await?;
        Ok((opened, playlist))
    }

    fn command(&self, id: u64, command: Command) -> Result<(), &'static str> {
        let mut inner = self.inner.lock().unwrap();
        let waiting = inner.waiting.get_mut(&id).ok_or("request")?;
        if matches!(command, Command::Alternate(_)) {
            if waiting.opened == ALTERNATES {
                return Err("busy");
            }
            waiting.opened += 1;
        }
        waiting.commands.send(command).map_err(|_| "request")
    }

    fn begin(
        &self,
        login: &str,
        quality: &str,
        (player, platform): Source,
        playlist: &str,
    ) -> Option<(u64, UnboundedReceiver<Command>)> {
        let mut inner = self.inner.lock().unwrap();
        if !inner.on {
            return None;
        }
        inner.next += 1;
        let id = inner.next;
        let event = json!({
            "event": "playlist",
            "id": id,
            "channel": login,
            "quality": quality,
            "player": player,
            "platform": platform,
            "playlist": playlist,
        });
        inner.plugin.as_ref()?.send(event).ok()?;
        let (commands, inbox) = unbounded_channel();
        inner.waiting.insert(
            id,
            Waiting {
                commands,
                opened: 0,
            },
        );
        Some((id, inbox))
    }

    fn send(&self, event: Value) {
        if let Some(plugin) = &self.inner.lock().unwrap().plugin {
            let _ = plugin.send(event);
        }
    }

    async fn decide(
        &self,
        access: Access<'_>,
        id: u64,
        mut commands: UnboundedReceiver<Command>,
        channel: &Channel,
        deadline: tokio::time::Instant,
    ) -> Option<Outcome> {
        let _pending = Pending(self, id);
        let mut candidate = None;
        loop {
            match tokio::time::timeout_at(deadline, commands.recv()).await {
                Ok(Some(Command::Alternate(source))) => {
                    let found = tokio::time::timeout_at(deadline, async {
                        let shared = channel.alternate.lock().unwrap().clone();
                        if let Some(opened) = shared.filter(|opened| opened.source == source) {
                            if let Ok(playlist) = access.fetch(&opened.variants).await {
                                return Ok((opened, playlist));
                            }
                        }
                        let opened = access.open(source).await?;
                        let playlist = access.fetch(&opened.variants).await?;
                        Ok::<_, Fault>((opened, playlist))
                    })
                    .await
                    .ok()?;
                    candidate = match found {
                        Ok((opened, playlist)) => {
                            self.send(json!({"event":"alternate","id":id,"playlist":playlist}));
                            Some((opened, playlist))
                        }
                        Err(_) => {
                            self.send(json!({"event":"alternate","id":id,"error":"unavailable"}));
                            None
                        }
                    };
                }
                Ok(Some(Command::Serve(answer))) => return Some((answer, candidate)),
                _ => return None,
            }
        }
    }

    async fn decision(
        &self,
        channel: &Channel,
        access: Access<'_>,
        source: Source,
        current: &str,
    ) -> Option<Arc<Outcome>> {
        let deadline = tokio::time::Instant::now() + self.wait;
        loop {
            if tokio::time::Instant::now() >= deadline {
                return None;
            }
            let waiting = {
                let mut flight = channel.flight.lock().unwrap();
                match flight
                    .as_ref()
                    .filter(|flight| flight.outcome.has_changed().is_ok())
                {
                    Some(active) => Err((
                        active.source == source
                            && active.quality == access.quality
                            && active.playlist == current,
                        active.outcome.clone(),
                    )),
                    None => {
                        let (send, outcome) = watch::channel(None);
                        *flight = Some(Flight {
                            source: source.clone(),
                            quality: access.quality.to_owned(),
                            playlist: current.to_owned(),
                            outcome,
                        });
                        Ok(send)
                    }
                }
            };
            match waiting {
                Ok(send) => {
                    let before = channel.alternate.lock().unwrap().clone();
                    let (id, commands) =
                        self.begin(access.login, access.quality, source, current)?;
                    let result = self
                        .decide(access, id, commands, channel, deadline)
                        .await
                        .map(Arc::new);
                    if let Some((
                        Answer {
                            alternate: true, ..
                        },
                        Some((opened, _)),
                    )) = result.as_deref()
                    {
                        let mut alternate = channel.alternate.lock().unwrap();
                        if *alternate == before {
                            *alternate = Some(opened.clone());
                        }
                    }
                    send.send_replace(result.clone());
                    return result;
                }
                Err((matches, mut outcome)) => {
                    let result = tokio::time::timeout_at(deadline, outcome.changed())
                        .await
                        .ok()?;
                    if matches {
                        return result.ok().and_then(|_| outcome.borrow().clone());
                    }
                }
            }
        }
    }

    async fn filter(
        &self,
        access: Access<'_>,
        session: &mut Session,
        current: String,
    ) -> Result<Served, StatusCode> {
        let plain = |text: &str| {
            let (playlist, segments) = access.rewrite(text, |_| false);
            Ok(Served {
                playlist,
                segments,
                action: "passthrough",
            })
        };
        let Some(channel) = self.channel(access.login) else {
            return plain(&current);
        };
        let source = session
            .opened
            .as_ref()
            .map_or_else(|| self.default_source(), |opened| opened.source.clone());
        let Some(result) = self.decision(&channel, access, source, &current).await else {
            return plain(&current);
        };
        let (answer, candidate) = result.as_ref();
        let text = match (answer.alternate, candidate) {
            (true, Some((opened, playlist))) => {
                session.opened = Some(opened.clone());
                playlist
            }
            (true, None) => return plain(&current),
            (false, _) => &current,
        };
        let drop = &answer.drop;
        let kept = session.state_mut::<Kept>();
        kept.report.clone_from(&answer.report);
        let (playlist, segments) = access.rewrite(text, |line| drop.contains(&line));
        let flavor = (access.quality.to_owned(), access.low);
        if drop.is_empty() {
            kept.full.insert(flavor.clone(), playlist.clone());
        }
        if drop.is_empty() || segments > 0 {
            return Ok(Served {
                playlist,
                segments,
                action: "filtered",
            });
        }
        kept.full
            .get(&flavor)
            .cloned()
            .map(|playlist| Served {
                playlist,
                segments: 0,
                action: "held",
            })
            .ok_or(StatusCode::SERVICE_UNAVAILABLE)
    }
}

impl Filter for Switch {
    fn epoch(&self) -> u64 {
        self.inner.lock().unwrap().epoch
    }

    fn default_source(&self) -> Source {
        let inner = self.inner.lock().unwrap();
        inner
            .source
            .clone()
            .filter(|_| inner.on)
            .unwrap_or_else(official)
    }

    fn open<'a>(&'a self, access: Access<'a>) -> Opening<'a> {
        Box::pin(self.open_player(access))
    }

    fn recover<'a>(&'a self, access: Access<'a>, failed: Option<&'a Opened>) -> Recovering<'a> {
        Box::pin(self.recover_player(access, failed))
    }

    fn serve<'a>(
        &'a self,
        access: Access<'a>,
        session: &'a mut Session,
        current: String,
    ) -> Serving<'a> {
        Box::pin(self.filter(access, session, current))
    }

    fn debug(&self, session: &Session, report: &mut Map<String, Value>) {
        if let Some(kept) = session
            .state::<Kept>()
            .filter(|kept| !kept.report.is_empty())
        {
            report.insert("filter".into(), json!(kept.report));
        }
    }
}


