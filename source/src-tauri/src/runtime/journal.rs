pub(crate) mod disk;

use crate::app_log::{AppLog, Level};
use serde::Serialize;
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{mpsc::SyncSender, Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::{oneshot, Semaphore};

const DIAGNOSTICS: &[(&str, Level, &str)] = &[
    (
        "INFO connection disabled",
        Level::Info,
        "guest.connection_disabled",
    ),
    (
        "INFO closing WebSocket: connection_disabled",
        Level::Info,
        "guest.socket_disabled",
    ),
    (
        "INFO closing WebSocket: connection_settings_changed",
        Level::Info,
        "guest.socket_settings_changed",
    ),
    (
        "INFO opening WebSocket",
        Level::Info,
        "guest.socket_opening",
    ),
    ("INFO WebSocket opened", Level::Info, "guest.socket_opened"),
    (
        "INFO retrying WebSocket connection",
        Level::Info,
        "guest.socket_retrying",
    ),
    (
        "WARN WebSocket open request refused by host",
        Level::Warn,
        "guest.socket_open_refused",
    ),
    (
        "WARN replaceable timer refused; using ordinary timer",
        Level::Warn,
        "guest.timer_fallback",
    ),
    (
        "ERROR unable to schedule connection timer",
        Level::Error,
        "guest.timer_schedule_failed",
    ),
    (
        "WARN WebSocket handshake timed out",
        Level::Warn,
        "guest.socket_handshake_timeout",
    ),
    (
        "WARN WebSocket request could not be sent",
        Level::Warn,
        "guest.socket_send_failed",
    ),
    (
        "INFO requesting WebSocket authentication",
        Level::Info,
        "guest.socket_authentication_requested",
    ),
    (
        "INFO WebSocket authentication accepted",
        Level::Info,
        "guest.socket_authentication_accepted",
    ),
    (
        "WARN WebSocket authentication rejected",
        Level::Warn,
        "guest.socket_authentication_rejected",
    ),
    (
        "WARN authentication challenge or password missing",
        Level::Warn,
        "guest.socket_authentication_missing",
    ),
    (
        "INFO requesting redemption subscription",
        Level::Info,
        "guest.subscription_requested",
    ),
    (
        "INFO redemption subscription confirmed",
        Level::Info,
        "guest.subscription_confirmed",
    ),
    (
        "WARN redemption subscription rejected",
        Level::Warn,
        "guest.subscription_rejected",
    ),
    (
        "INFO points sync waiting for subscription",
        Level::Info,
        "guest.points_waiting",
    ),
    (
        "INFO checking broadcaster connection",
        Level::Info,
        "guest.broadcaster_checking",
    ),
    (
        "INFO broadcaster probe reports Twitch connected",
        Level::Info,
        "guest.broadcaster_connected",
    ),
    (
        "WARN broadcaster probe reports Twitch disconnected",
        Level::Warn,
        "guest.broadcaster_disconnected",
    ),
    (
        "WARN broadcaster probe did not report Twitch connection state",
        Level::Warn,
        "guest.broadcaster_unknown",
    ),
    (
        "WARN broadcaster probe timed out",
        Level::Warn,
        "guest.broadcaster_timeout",
    ),
    (
        "WARN wall command rejected: locked slot",
        Level::Warn,
        "guest.wall_locked",
    ),
    (
        "WARN wall command rejected: unavailable",
        Level::Warn,
        "guest.wall_unavailable",
    ),
    (
        "WARN wall busy: command not applied",
        Level::Warn,
        "guest.wall_busy",
    ),
    (
        "WARN swap rejected before publication",
        Level::Warn,
        "guest.swap_rejected",
    ),
    (
        "WARN swap persistence uncertain: check the layout before retrying",
        Level::Warn,
        "guest.swap_persistence_uncertain",
    ),
    (
        "WARN wall command rejected",
        Level::Warn,
        "guest.wall_rejected",
    ),
    (
        "WARN WebSocket closed: connection_refused",
        Level::Warn,
        "guest.socket_connection_refused",
    ),
    (
        "WARN WebSocket closed: connect_timeout",
        Level::Warn,
        "guest.socket_connect_timeout",
    ),
    (
        "WARN WebSocket closed: connect_failed",
        Level::Warn,
        "guest.socket_connect_failed",
    ),
    (
        "INFO WebSocket closed: local_close",
        Level::Info,
        "guest.socket_local_close",
    ),
    (
        "WARN WebSocket closed: peer_closed",
        Level::Warn,
        "guest.socket_peer_closed",
    ),
    (
        "WARN WebSocket closed: end_of_stream",
        Level::Warn,
        "guest.socket_end_of_stream",
    ),
    (
        "WARN WebSocket closed: read_failed",
        Level::Warn,
        "guest.socket_read_failed",
    ),
    (
        "WARN WebSocket closed: write_failed",
        Level::Warn,
        "guest.socket_write_failed",
    ),
    (
        "WARN WebSocket closed: write_timeout",
        Level::Warn,
        "guest.socket_write_timeout",
    ),
    (
        "WARN WebSocket closed: unknown_transport_failure",
        Level::Warn,
        "guest.socket_unknown_transport_failure",
    ),
    (
        "WARN redemption skipped: missing_input",
        Level::Warn,
        "guest.redemption_missing_input",
    ),
    (
        "WARN redemption skipped: invalid_input",
        Level::Warn,
        "guest.redemption_invalid_input",
    ),
    (
        "WARN redemption skipped: unmatched_reward",
        Level::Warn,
        "guest.redemption_unmatched_reward",
    ),
];

const TOTAL: usize = 400;
const EACH: usize = 100;
const LENGTH: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Line {
    pub at: u64,
    pub plugin: String,
    pub text: String,
}

#[derive(Default)]
pub struct Journal {
    state: Mutex<State>,
    diagnostics: AppLog,
    writer: Option<SyncSender<disk::Task>>,
    line_slots: Option<Arc<Semaphore>>,
}

#[derive(Default)]
struct State {
    lines: VecDeque<Line>,
    versions: BTreeMap<String, String>,
}

impl Journal {
    pub fn open(root: PathBuf) -> Self {
        Self {
            diagnostics: crate::app_log::active().cloned().unwrap_or_default(),
            writer: disk::start(root),
            line_slots: Some(Arc::new(Semaphore::new(disk::QUEUE - 4))),
            ..Default::default()
        }
    }

    pub fn register(&self, id: &str, version: &str) {
        if super::package::identifier(id) && super::package::version(version) {
            self.state
                .lock()
                .unwrap()
                .versions
                .insert(id.into(), version.into());
        }
    }

    fn queue(&self, state: &State, id: &str, code: &'static str, level: Option<Level>, at: u64) {
        if let (Some(writer), Some(slots), Some(version)) =
            (&self.writer, &self.line_slots, state.versions.get(id))
        {
            if let Ok(slot) = slots.clone().try_acquire_owned() {
                let line = match level {
                    Some(level) => format!("[{id}@{version}] {} {code}", level.label()),
                    None => format!("[{id}@{version}] {code}"),
                };
                let _ = writer.try_send(disk::Task::Line(at, line, slot));
            }
        }
    }

    pub fn record(&self, id: &str, code: &'static str) {
        self.queue(&self.state.lock().unwrap(), id, code, None, now());
    }

    pub fn add(&self, plugin: &str, text: &str) {
        if let Some(&(_, level, code)) = DIAGNOSTICS.iter().find(|entry| entry.0 == text) {
            self.diagnostics.event(level, "plugin", code, None);
            self.push(plugin, code, Some(level), text);
            return;
        }
        let code = match text {
            "connected" => "guest.connected",
            "disconnected" => "guest.disconnected",
            "linked" => "guest.linked",
            "device_failed" => "guest.device_failed",
            "invalid_input" => "guest.invalid_input",
            "missing_input" => "guest.missing_input",
            "permission" => "guest.permission",
            "unavailable" => "guest.unavailable",
            "timeout" => "guest.timeout",
            "network" => "guest.network",
            "refresh_started" => "guest.refresh_started",
            "refresh_persisted" => "guest.refresh_persisted",
            "refresh_persist_failed" => "guest.refresh_persist_failed",
            "refresh_rejected_missing_token" => "guest.refresh_rejected_missing_token",
            "link_forget_failed" => "guest.link_forget_failed",
            "refresh_rejected_invalid_grant" => "guest.refresh_rejected_invalid_grant",
            "link_forgotten_account_mismatch" => "guest.link_forgotten_account_mismatch",
            "link_forgotten_malformed" => "guest.link_forgotten_malformed",
            "link_forgotten_unlinked" => "guest.link_forgotten_unlinked",
            "link_forgotten_expired" => "guest.link_forgotten_expired",
            "vault_read_ok" => "guest.vault_read_ok",
            "vault_read_absent" => "guest.vault_read_absent",
            "vault_read_unavailable" => "guest.vault_read_unavailable",
            "join_limit" => "guest.join_limit",
            "join_full" => "guest.join_full",
            "join_unconfirmed" => "guest.join_unconfirmed",
            "placement_store_failed" => "guest.placement_store_failed",
            "remove_refused" => "guest.remove_refused",
            "greeting_store_failed" => "guest.greeting_store_failed",
            "chat_busy" => "guest.chat_busy",
            "chat_followers" => "guest.chat_followers",
            "chat_subscribers" => "guest.chat_subscribers",
            "chat_emotes" => "guest.chat_emotes",
            "chat_slow" => "guest.chat_slow",
            "chat_blocked" => "guest.chat_blocked",
            "chat_permission" => "guest.chat_permission",
            "chat_unconfirmed" => "guest.chat_unconfirmed",
            "chat_refused" => "guest.chat_refused",
            _ => "guest.message_omitted",
        };
        self.event(plugin, code, text);
    }

    pub fn event(&self, plugin: &str, code: &'static str, text: &str) {
        self.push(plugin, code, None, text);
    }

    fn push(&self, plugin: &str, code: &'static str, level: Option<Level>, text: &str) {
        let mut state = self.state.lock().unwrap();
        let at = now();
        self.queue(&state, plugin, code, level, at);
        let lines = &mut state.lines;
        let own = lines.iter().filter(|line| line.plugin == plugin).count();
        let oldest = if own >= EACH {
            lines.iter().position(|line| line.plugin == plugin)
        } else {
            (lines.len() >= TOTAL).then_some(0)
        };
        if let Some(index) = oldest {
            lines.remove(index);
        }
        lines.push_back(Line {
            at,
            plugin: plugin.to_owned(),
            text: text
                .chars()
                .take(LENGTH)
                .map(|letter| if letter.is_control() { ' ' } else { letter })
                .collect(),
        });
    }

    pub fn lines(&self) -> Vec<Line> {
        self.state.lock().unwrap().lines.iter().cloned().collect()
    }

    pub fn flush(&self) -> bool {
        let (send, done) = std::sync::mpsc::channel();
        self.writer
            .as_ref()
            .is_some_and(|writer| writer.try_send(disk::Task::Flush(send)).is_ok())
            && done
                .recv_timeout(std::time::Duration::from_millis(300))
                .is_ok()
    }

    pub fn show_folder(&self) -> oneshot::Receiver<bool> {
        let (reply, result) = oneshot::channel();
        if let Some(writer) = &self.writer {
            let _ = writer.try_send(disk::Task::Open(reply));
        }
        result
    }

    pub fn clear(&self, exiting: bool) -> oneshot::Receiver<bool> {
        let (reply, result) = oneshot::channel();
        let mut state = self.state.lock().unwrap();
        state.lines.clear();
        if let Some(writer) = &self.writer {
            let _ = writer.try_send(disk::Task::Clear { exiting, reply });
        }
        result
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}


