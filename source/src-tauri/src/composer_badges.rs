use super::{Plan, Sink, Socket, CADENCE};
use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex};
use tokio::{
    sync::watch,
    time::{sleep, sleep_until, timeout, Duration, Instant},
};
use tokio_tungstenite::{connect_async, tungstenite::Message};

pub(super) const ENDPOINT: &str = "wss://irc-ws.chat.twitch.tv:443";

type ConfirmedBadges = (Vec<String>, Option<crate::live_chat::Subscription>);

struct Request {
    login: String,
    broadcaster: String,
    sink: Sink,
    epoch: u64,
}

impl Request {
    fn next(plan: &Plan) -> Option<Self> {
        for (id, rooms) in &plan.rooms {
            for (login, sink) in rooms {
                let room = sink.lock().unwrap();
                if room.phase == "ready"
                    && room.badge_requested
                    && !room.badge_confirmed
                    && room.badge_attempts < 3
                    && crate::chat::valid_login(login)
                {
                    return Some(Self {
                        login: login.clone(),
                        broadcaster: id.clone(),
                        sink: sink.clone(),
                        epoch: room.badge_epoch,
                    });
                }
            }
        }
        None
    }

    fn current(&self, plan: &Plan) -> bool {
        plan.rooms
            .get(&self.broadcaster)
            .and_then(|rooms| rooms.get(&self.login))
            .is_some_and(|sink| Arc::ptr_eq(sink, &self.sink))
    }

    fn pending(&self, plan: &Plan) -> bool {
        if !self.current(plan) {
            return false;
        }
        let room = self.sink.lock().unwrap();
        room.badge_epoch == self.epoch
            && room.phase == "ready"
            && room.badge_requested
            && !room.badge_confirmed
    }

    fn finish(&self, plan: &Plan, badges: Option<ConfirmedBadges>) {
        if !self.current(plan) {
            return;
        }
        let mut room = self.sink.lock().unwrap();
        if room.phase != "ready" || room.badge_epoch != self.epoch || room.badge_confirmed {
            return;
        }
        room.badge_attempts += 1;
        if let Some((badges, subscription)) = badges {
            room.own_subscription = subscription;
            room.own_badges = badges;
            room.badge_confirmed = true;
            room.dirty = true;
        }
    }
}

fn tag<'a>(tags: &'a str, name: &str) -> Option<&'a str> {
    tags.strip_prefix('@')?.split(';').find_map(|field| {
        let (key, value) = field.split_once('=')?;
        (key == name).then_some(value)
    })
}

fn parse_badges(tags: &str) -> Option<Vec<String>> {
    let value = tag(tags, "badges")?;
    if value.is_empty() {
        return Some(Vec::new());
    }
    value
        .split(',')
        .take(16)
        .map(|badge| crate::live_chat::valid_badge(badge).then(|| badge.to_owned()))
        .collect()
}

async fn response(
    socket: &mut Socket,
    user: &str,
    request: Option<&Request>,
) -> Option<ConfirmedBadges> {
    let mut badges = None;
    let mut verified = false;
    loop {
        let text = match socket.next().await?.ok()? {
            Message::Text(text) => text,
            Message::Close(_) => return None,
            _ => continue,
        };
        for line in text.lines() {
            if let Some(server) = line.strip_prefix("PING ") {
                socket
                    .send(Message::text(format!("PONG {server}\r\n")))
                    .await
                    .ok()?;
                continue;
            }
            let Some((tags, command)) = line.split_once(" :tmi.twitch.tv ") else {
                continue;
            };
            let mut fields = command.split_whitespace();
            let kind = fields.next()?;
            let Some(request) = request else {
                if kind == "GLOBALUSERSTATE" && tag(tags, "user-id") == Some(user) {
                    return Some((Vec::new(), None));
                }
                continue;
            };
            if fields.next().and_then(|s| s.strip_prefix('#')) != Some(request.login.as_str()) {
                continue;
            }
            match kind {
                "USERSTATE" => {
                    let keys = parse_badges(tags)?;
                    let subscription = crate::live_chat::Subscription::irc(
                        &keys,
                        tag(tags, "badge-info").unwrap_or_default(),
                    );
                    badges = Some((keys, subscription));
                }
                "ROOMSTATE" => verified = tag(tags, "room-id")? == request.broadcaster,
                _ => continue,
            }
            if verified && badges.is_some() {
                return badges;
            }
        }
    }
}

async fn connect(endpoint: &str, user: &str, login: &str, token: &str) -> Option<Socket> {
    let (mut socket, _) = connect_async(endpoint).await.ok()?;
    for command in [
        "CAP REQ :twitch.tv/tags twitch.tv/commands".to_owned(),
        format!("PASS oauth:{token}"),
        format!("NICK {login}"),
    ] {
        socket
            .send(Message::text(format!("{command}\r\n")))
            .await
            .ok()?;
    }
    response(&mut socket, user, None).await?;
    Some(socket)
}

fn log_irc(code: &'static str) {
    if let Some(log) = crate::app_log::active() {
        log.event(crate::app_log::Level::Debug, "irc", code, None);
    }
}

async fn lookup(socket: &mut Socket, request: &Request) -> Option<ConfirmedBadges> {
    socket
        .send(Message::text(format!("JOIN #{}\r\n", request.login)))
        .await
        .ok()?;
    log_irc("join_sent");
    let result = response(socket, "", Some(request)).await?;
    log_irc("join_confirmed");
    socket
        .send(Message::text(format!("PART #{}\r\n", request.login)))
        .await
        .ok()?;
    log_irc("part_sent");
    Some(result)
}

pub(super) async fn action(
    endpoint: &str,
    joins: &Mutex<Instant>,
    session: &crate::twitch::Session,
    login: &str,
    broadcaster: &str,
    sink: Sink,
    text: &str,
    current: impl FnOnce() -> bool,
) -> Result<(), &'static str> {
    let frame = format!("PRIVMSG #{login} :/me {text}\r\n");
    if frame.len() > 512
        || text.trim().is_empty()
        || text.chars().any(char::is_control)
        || !crate::chat::valid_login(login)
    {
        return Err(crate::locale::tr(
            "The action contains control characters or exceeds the IRC length limit.",
        ));
    }
    let failed = crate::locale::tr(
        "Could not confirm the IRC connection or the result of the action. Check chat first.",
    );
    let (nick, token) = session.irc_auth().ok_or(failed)?;
    reserve(joins).await;
    log_irc("action_connecting");
    let mut socket = connect(endpoint, session.user_id(), nick, token)
        .await
        .ok_or(failed)?;
    log_irc("action_connected");
    let request = Request {
        login: login.into(),
        broadcaster: broadcaster.into(),
        sink,
        epoch: 0,
    };
    socket
        .send(Message::text(format!("JOIN #{login}\r\n")))
        .await
        .map_err(|_| failed)?;
    response(&mut socket, "", Some(&request))
        .await
        .ok_or(failed)?;
    log_irc("action_join_confirmed");
    if !current() {
        return Err(crate::locale::tr(
            "The action was canceled or sent too often.",
        ));
    }
    socket
        .send(Message::text(frame))
        .await
        .map_err(|_| failed)?;
    let notice = async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Text(value))) => {
                    for line in value.lines() {
                        if line.contains(" NOTICE ") {
                            return Err(crate::locale::tr(
                                "Twitch rejected the action or is limiting how often you can send.",
                            ));
                        }
                        if line.contains(&format!(" USERSTATE #{login}")) {
                            return Ok(());
                        }
                    }
                }
                None | Some(Err(_) | Ok(Message::Close(_))) => return Err(failed),
                _ => {}
            }
        }
    };
    timeout(Duration::from_secs(2), notice)
        .await
        .unwrap_or(Ok(()))
}

async fn reserve(joins: &Mutex<Instant>) {
    loop {
        let next = {
            let mut next = joins.lock().unwrap();
            if *next <= Instant::now() {
                *next = Instant::now() + CADENCE;
                return;
            }
            *next
        };
        sleep_until(next).await;
    }
}

pub(super) async fn run(
    desired: watch::Receiver<Plan>,
    joins: Arc<Mutex<Instant>>,
    log: crate::app_log::AppLog,
) {
    serve(desired, joins, ENDPOINT, log).await
}

async fn serve(
    mut desired: watch::Receiver<Plan>,
    joins: Arc<Mutex<Instant>>,
    endpoint: &str,
    log: crate::app_log::AppLog,
) {
    use crate::app_log::Level;
    let mut socket = None;
    let mut auth = desired.borrow().auth.clone();
    let mut last = Instant::now();
    loop {
        let request = {
            let plan = desired.borrow_and_update();
            if !auth.same_token(&plan.auth)
                || plan.rooms.is_empty()
                || last.elapsed() > Duration::from_secs(15)
            {
                auth = plan.auth.clone();
                socket = None;
            }
            auth.irc_auth().and_then(|_| Request::next(&plan))
        };
        let Some(request) = request else {
            if desired.borrow().rooms.is_empty() || auth.irc_auth().is_none() {
                if desired.changed().await.is_err() {
                    return;
                }
            } else {
                sleep(Duration::from_millis(300)).await;
            }
            continue;
        };
        if socket.is_none() {
            let Some((login, token)) = auth.irc_auth() else {
                continue;
            };
            log.event(Level::Info, "irc", "connecting", None);
            socket = timeout(
                Duration::from_secs(8),
                connect(endpoint, auth.user_id(), login, token),
            )
            .await
            .ok()
            .flatten();
            if socket.is_some() {
                log.event(Level::Info, "irc", "connected", None);
            }
        }
        let result = if let Some(connection) = &mut socket {
            reserve(&joins).await;
            if !auth.same_token(&desired.borrow().auth) || !request.pending(&desired.borrow()) {
                continue;
            }
            log.event(Level::Debug, "irc", "badge_join_started", None);
            timeout(Duration::from_secs(5), lookup(connection, &request))
                .await
                .ok()
                .flatten()
        } else {
            None
        };
        last = Instant::now();
        let failed = result.is_none();
        if auth.same_token(&desired.borrow().auth) {
            request.finish(&desired.borrow(), result);
        }
        if failed {
            log.event(Level::Warn, "irc", "badge_lookup_failed", None);
            socket = None;
            sleep(Duration::from_secs(3)).await;
        }
    }
}


