use futures_util::{SinkExt, StreamExt};
use std::collections::HashMap;
use tokio::sync::mpsc;
use tokio::time::{timeout, Duration};
use tokio_tungstenite::{connect_async, tungstenite::Message};

#[derive(Clone)]
pub(super) struct Pool(mpsc::UnboundedSender<Change>);

enum Change {
    Join(String, mpsc::Sender<String>),
    Leave(String),
}

pub(super) struct Lines {
    pool: Pool,
    login: String,
    pub messages: mpsc::Receiver<String>,
}

impl Drop for Lines {
    fn drop(&mut self) {
        self.messages.close();
        let _ = self.pool.0.send(Change::Leave(self.login.clone()));
    }
}

impl Pool {
    pub fn start(endpoint: &str) -> Self {
        let (send, mut changes) = mpsc::unbounded_channel();
        let url = endpoint.to_owned();
        tauri::async_runtime::spawn(async move {
            while let Some(change) = changes.recv().await {
                if let Change::Join(login, sink) = change {
                    if !sink.is_closed() {
                        record("connecting");
                        connect(&url, login, sink, &mut changes).await;
                        record("disconnected");
                    }
                }
            }
        });
        Self(send)
    }

    pub fn join(&self, login: &str) -> Lines {
        let (send, messages) = mpsc::channel(256);
        let _ = self.0.send(Change::Join(login.into(), send));
        Lines {
            pool: self.clone(),
            login: login.into(),
            messages,
        }
    }
}

#[derive(Default)]
struct Room {
    state: Option<String>,
    readers: Vec<mpsc::Sender<String>>,
}

pub(super) fn record(code: &'static str) {
    if let Some(log) = crate::app_log::active() {
        log.event(crate::app_log::Level::Info, "guest_irc", code, None);
    }
}

async fn connect(
    url: &str,
    login: String,
    sink: mpsc::Sender<String>,
    changes: &mut mpsc::UnboundedReceiver<Change>,
) -> Option<()> {
    let mut random = [0; 4];
    getrandom::fill(&mut random).ok()?;
    let nick = 10000 + u32::from_ne_bytes(random) % 90000;
    let (mut socket, _) = timeout(Duration::from_secs(8), connect_async(url))
        .await
        .ok()?
        .ok()?;
    record("connected");
    let limit = Duration::from_secs(3);
    for command in [
        "CAP REQ :twitch.tv/tags twitch.tv/commands".to_owned(),
        format!("NICK justinfan{nick}"),
    ] {
        timeout(limit, socket.send(Message::text(command)))
            .await
            .ok()?
            .ok()?;
    }
    let mut rooms = HashMap::<String, Room>::new();
    let mut pending = Some(Change::Join(login, sink));
    loop {
        if let Some(change) = pending.take() {
            let command = match change {
                Change::Join(login, reader) => {
                    if reader.is_closed() {
                        if rooms.is_empty() {
                            return Some(());
                        }
                        continue;
                    }
                    let room = rooms.entry(login.clone()).or_default();
                    if let Some(state) = &room.state {
                        let _ = reader.try_send(state.clone());
                    }
                    room.readers.push(reader);
                    if room.readers.len() > 1 {
                        continue;
                    }
                    format!("JOIN #{login}")
                }
                Change::Leave(login) => {
                    let Some(room) = rooms.get_mut(&login) else {
                        continue;
                    };
                    room.readers.retain(|r| !r.is_closed());
                    if !room.readers.is_empty() {
                        continue;
                    }
                    rooms.remove(&login);
                    if rooms.is_empty() {
                        return Some(());
                    }
                    format!("PART #{login}")
                }
            };
            timeout(limit, socket.send(Message::text(command)))
                .await
                .ok()?
                .ok()?;
        }
        let frame = tokio::select! {
            change = changes.recv() => { pending = Some(change?); continue; }
            frame = timeout(Duration::from_secs(390),socket.next()) => frame.ok()??.ok()?,
        };
        if frame.is_close() {
            return None;
        }
        let Message::Text(text) = frame else { continue };
        for line in text.lines() {
            if line.starts_with("PING ") {
                timeout(limit, socket.send(Message::text("PONG :tmi.twitch.tv")))
                    .await
                    .ok()?
                    .ok()?;
            } else if line == ":tmi.twitch.tv RECONNECT" {
                return None;
            } else if let Some((_, rest)) = line.strip_prefix('@').and_then(|s| s.split_once(' ')) {
                let mut fields = rest.split_whitespace();
                let command = fields.nth(1);
                let Some(login) = fields.next().and_then(|s| s.strip_prefix('#')) else {
                    continue;
                };
                let Some(room) = rooms.get_mut(login) else {
                    continue;
                };
                if command == Some("ROOMSTATE")
                    && super::parse(line, login).is_some_and(|e| e.channel.is_some())
                {
                    room.state = Some(line.into());
                }
                room.readers
                    .retain(|reader| reader.try_send(line.into()).is_ok());
            }
        }
    }
}


