use super::{commands, Api, Bridge, Room, Session};
use crate::twitch::{HelixRequest, Profile};
use serde::Serialize;
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::Notify,
    time::{sleep_until, Instant},
};

#[derive(Clone, Debug, PartialEq)]
struct Membership {
    session: String,
    ids: Vec<String>,
}

#[derive(Serialize, PartialEq)]
pub(crate) struct Roster {
    session: String,
    partners: Vec<Partner>,
}

impl Roster {
    fn includes(&self, id: &str) -> bool {
        self.partners.iter().any(|partner| partner.id == id)
    }
}

#[derive(Serialize, PartialEq)]
struct Partner {
    #[serde(skip)]
    id: String,
    login: String,
    name: String,
    avatar: String,
    live: Option<bool>,
}

#[derive(Default)]
pub(crate) struct State {
    wake: Arc<Notify>,
    last_hint: Option<(String, Instant)>,
}

impl State {
    pub(super) fn refresh(&self) {
        self.wake.notify_one();
    }

    fn resolved(&mut self, roster: &Roster) {
        if self
            .last_hint
            .as_ref()
            .is_some_and(|(id, _)| roster.includes(id))
        {
            self.last_hint = None;
        }
    }

    pub(super) fn observe(&mut self, room: &str, source: &str, roster: Option<&Roster>) {
        if source == room
            || !commands::id(source)
            || roster.is_some_and(|r| r.includes(source))
            || self
                .last_hint
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() < Duration::from_secs(15))
        {
            return;
        }
        self.last_hint = Some((source.to_owned(), Instant::now()));
        self.refresh();
    }
}

#[derive(Default)]
pub(super) struct RateLimit(Mutex<Option<Instant>>);

impl RateLimit {
    fn remaining(&self) -> Option<Instant> {
        self.0
            .lock()
            .unwrap()
            .filter(|until| *until > Instant::now())
    }

    fn defer(&self, response: &reqwest::Response) {
        let seconds = crate::twitch::retry_after_seconds(response)
            .unwrap_or(120)
            .max(1);
        let now = Instant::now();
        let until = now
            .checked_add(Duration::from_secs(seconds))
            .unwrap_or(now + Duration::from_secs(120));
        let mut current = self.0.lock().unwrap();
        *current = Some(current.map_or(until, |old| old.max(until)));
    }
}

fn jitter() -> Duration {
    let mut bytes = [0; 4];
    let _ = getrandom::fill(&mut bytes);
    Duration::from_millis(u64::from(u32::from_ne_bytes(bytes)) % 10000)
}

fn interval(rendered: bool, sharing: bool) -> Duration {
    Duration::from_secs(if rendered || sharing { 60 } else { 300 }) + jitter()
}

fn membership(value: &Value, room: &str) -> Option<Membership> {
    let session = value["session_id"].as_str().filter(|s| !s.is_empty())?;
    let mut ids = Vec::new();
    let mut present = false;
    for participant in value["participants"].as_array()? {
        let id = participant["broadcaster_id"]
            .as_str()
            .filter(|id| commands::id(id))?;
        if id == room {
            present = true;
        } else if !ids.iter().any(|other| other == id) {
            if ids.len() >= 100 {
                return None;
            }
            ids.push(id.to_owned());
        }
    }
    present.then(|| Membership {
        session: session.into(),
        ids,
    })
}

fn snapshot(body: &Value, room: &str) -> Option<Option<Membership>> {
    match body["data"].as_array()?.as_slice() {
        [] => Some(None),
        [row] => membership(row, room).map(Some),
        _ => None,
    }
}

async fn get(
    api: &Api,
    auth: &Session,
    limit: &RateLimit,
    route: &str,
    query: &[(&str, &str)],
) -> Result<Value, u16> {
    if limit.remaining().is_some() {
        return Err(429);
    }
    let response = api
        .chat_request(auth, reqwest::Method::GET, route)
        .query(query)
        .timeout(Duration::from_secs(8))
        .send_helix()
        .await
        .map_err(|_| 0u16)?;
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        limit.defer(&response);
    }
    let status = response.status();
    if !status.is_success() {
        return Err(status.as_u16());
    }
    response.json().await.map_err(|_| status.as_u16())
}

async fn resolve(
    api: &Api,
    auth: &Session,
    room: &str,
    limit: &RateLimit,
) -> Result<Option<Roster>, u16> {
    let body = get(
        api,
        auth,
        limit,
        "shared_chat/session",
        &[("broadcaster_id", room)],
    )
    .await?;
    let Some(members) = snapshot(&body, room).ok_or(200u16)? else {
        return Ok(None);
    };
    if members.ids.is_empty() {
        return Ok(None);
    }
    let query = |field| {
        members
            .ids
            .iter()
            .map(|id| (field, id.as_str()))
            .collect::<Vec<_>>()
    };
    let users = query("id");
    let mut streams = query("user_id");
    streams.push(("first", "100"));
    let (profiles, live) = tokio::join!(
        get(api, auth, limit, "users", &users),
        get(api, auth, limit, "streams", &streams)
    );
    let profiles: Vec<Profile> =
        serde_json::from_value(profiles?["data"].take()).map_err(|_| 200u16)?;
    let live = live.as_ref().ok().and_then(|body| body["data"].as_array());
    let partners = members
        .ids
        .iter()
        .filter_map(|id| {
            let user = profiles
                .iter()
                .find(|user| user.id == *id && crate::chat::valid_login(&user.login))?;
            Some(Partner {
                id: id.clone(),
                login: user.login.clone(),
                name: user.display_name.clone(),
                avatar: user.profile_image_url.clone(),
                live: live.map(|rows| rows.iter().any(|row| row["user_id"] == *id)),
            })
        })
        .collect::<Vec<_>>();
    Ok((!partners.is_empty()).then_some(Roster {
        session: members.session,
        partners,
    }))
}

pub(super) async fn monitor(
    api: &Api,
    ui: &Bridge,
    login: &str,
    id: &str,
    sink: &Mutex<Room>,
    limit: &RateLimit,
) {
    let wake = sink.lock().unwrap().shared_state.wake.clone();
    let mut unavailable = false;
    let mut delay = if ui.render_chat(login) {
        Duration::ZERO
    } else {
        jitter()
    };
    loop {
        tokio::select! {
            _ = wake.notified() => (),
            _ = tokio::time::sleep(delay) => (),
        }
        while let Some(until) = limit.remaining() {
            sleep_until(until + jitter()).await;
        }
        let Some(auth) = sink.lock().unwrap().delivery.settings_session.clone() else {
            return;
        };
        let result = resolve(api, &auth, id, limit).await;
        if let Err(status) = &result {
            if let Some(log) = crate::app_log::active().filter(|_| !unavailable) {
                log.event(
                    crate::app_log::Level::Info,
                    "chat",
                    "shared_roster_unavailable",
                    Some(("http_status", u64::from(*status))),
                );
            }
        }
        unavailable = result.is_err();
        let sharing = {
            let mut room = sink.lock().unwrap();
            if let Ok(roster) = result {
                if let Some(current) = &roster {
                    room.shared_state.resolved(current);
                }
                if room.shared_chat != roster {
                    room.shared_chat = roster;
                    ui.chat_state(login, &room);
                }
            }
            room.shared_chat.is_some()
        };
        delay = if limit.remaining().is_some() {
            Duration::ZERO
        } else {
            interval(ui.render_chat(login), sharing)
        };
    }
}


