use super::{Plan, Registry, CADENCE};
use crate::app_log::{AppLog, Level};
use chrono::Utc;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Mutex,
    time::Duration,
};

#[derive(Default)]
pub(crate) struct ChatDiagnostics {
    data: Mutex<State>,
    pub(crate) log: AppLog,
    pub(super) retry: tokio::sync::Notify,
}

#[derive(Default)]
struct State {
    rooms: BTreeMap<String, RoomState>,
    session: &'static str,
    session_at_ms: i64,
    reconnects: u64,
    subscriptions: usize,
    queue: usize,
    pacing_until_ms: i64,
    cost: Option<(u64, u64)>,
    last_http_status: Option<u16>,
    rate_limits: VecDeque<Value>,
}

#[derive(Serialize)]
struct RoomState {
    phase: &'static str,
    changed_at_ms: i64,
    last_error_code: Option<&'static str>,
}

impl ChatDiagnostics {
    pub(crate) fn new(log: AppLog) -> Self {
        Self {
            log,
            ..Self::default()
        }
    }

    pub(super) fn event(
        &self,
        level: Level,
        code: &'static str,
        number: Option<(&'static str, u64)>,
    ) {
        self.log.event(level, "eventsub", code, number);
    }

    pub(super) fn refused(&self, topic: &'static str, status: u16, reason: &'static str) {
        self.log.fields(
            Level::Warn,
            "eventsub",
            "create_refused",
            json!({
                "topic": topic, "http_status": status, "reason": reason
            }),
        );
    }

    pub(crate) fn retry_connection(&self) {
        self.retry.notify_one();
    }

    pub(crate) fn room(&self, key: &str, phase: &'static str) {
        let (phase, error) = match phase {
            "connecting" => ("queued", false),
            "preparing" | "subscribing" | "ready" => (phase, false),
            "handshake" | "retrying" | "limited" | "permission" | "subscriptionlimit" | "busy"
            | "authorization" | "failed" | "disconnected" | "limit" | "paused" | "unavailable" => {
                (phase, true)
            }
            _ => return,
        };
        let mut data = self.data.lock().unwrap();
        if data.rooms.get(key).is_some_and(|room| room.phase == phase) {
            return;
        }
        let last_error_code = if error {
            Some(phase)
        } else {
            data.rooms.get(key).and_then(|room| room.last_error_code)
        };
        if data.rooms.len() >= super::ROOMS && !data.rooms.contains_key(key) {
            return;
        }
        {
            data.rooms.insert(
                key.to_owned(),
                RoomState {
                    phase,
                    changed_at_ms: Utc::now().timestamp_millis(),
                    last_error_code,
                },
            );
        }
        drop(data);
        self.log.event(
            if error { Level::Warn } else { Level::Info },
            "chat",
            phase,
            None,
        );
    }

    pub(crate) fn enqueue(&self, key: &str) {
        if !self.data.lock().unwrap().rooms.contains_key(key) {
            self.room(key, "connecting");
        }
    }

    pub(crate) fn remove(&self, key: &str) {
        self.data.lock().unwrap().rooms.remove(key);
    }

    pub(crate) fn clear_rooms(&self) {
        self.data.lock().unwrap().rooms.clear();
    }

    pub(super) fn reset_session(&self) {
        let mut data = self.data.lock().unwrap();
        data.session = "idle";
        data.session_at_ms = Utc::now().timestamp_millis();
        data.subscriptions = 0;
        data.cost = None;
    }

    pub(super) fn session(&self, status: &'static str) {
        let mut data = self.data.lock().unwrap();
        if matches!(status, "transferred" | "disconnected") {
            data.reconnects += 1;
        }
        data.session = status;
        data.session_at_ms = Utc::now().timestamp_millis();
        drop(data);
        self.event(
            if matches!(status, "keepalive_timeout" | "handshake_failed") {
                Level::Warn
            } else {
                Level::Info
            },
            status,
            None,
        );
    }

    pub(super) fn queue(&self, plan: &Plan, registry: &Registry, pacing: Duration) {
        let mut data = self.data.lock().unwrap();
        data.subscriptions = registry.active.len();
        let now = tokio::time::Instant::now();
        let mut earliest = None;
        data.queue = plan
            .rooms
            .keys()
            .filter(|id| {
                let key = (0, (*id).clone());
                if registry.revoked
                    || registry.active.contains_key(&key)
                    || registry.blocked.contains_key(*id)
                    || registry.exhausted(&key)
                {
                    return false;
                }
                let retry = registry.retries.get(&key).copied().unwrap_or(now);
                earliest = Some(
                    earliest.map_or(retry, |previous: tokio::time::Instant| previous.min(retry)),
                );
                true
            })
            .count();
        let pacing = pacing.max(earliest.unwrap_or(now).saturating_duration_since(now));
        data.pacing_until_ms = Utc::now().timestamp_millis() + pacing.as_millis() as i64;
    }

    pub(super) fn operation(&self, code: &'static str, status: Option<u16>) {
        if status.is_some() {
            self.data.lock().unwrap().last_http_status = status;
        }
        let level = match code {
            "request_failed"
            | "chat_control_denied"
            | "chat_control_revoked"
            | "denied"
            | "capacity"
            | "conflict_reconnecting"
            | "stale_subscriptions_reconnecting" => Level::Warn,
            "added" | "deleted" => Level::Info,
            _ => Level::Debug,
        };
        self.event(
            level,
            code,
            status.map(|status| ("http_status", u64::from(status))),
        );
    }

    pub(super) fn cost(&self, value: Option<(u64, u64)>) {
        if value.is_some() {
            self.data.lock().unwrap().cost = value;
        }
    }

    pub(super) fn throttled(&self, duration: Duration) {
        self.record_rate("create_throttled", None, Some(duration), None);
    }

    pub(super) fn rate(&self, duration: Duration, backoff: Option<Duration>, shared: bool) {
        self.record_rate(
            if shared {
                "rate_limited"
            } else {
                "topic_rate_limited"
            },
            Some(duration),
            backoff,
            Some(shared),
        );
    }

    fn record_rate(
        &self,
        code: &'static str,
        server: Option<Duration>,
        backoff: Option<Duration>,
        shared: Option<bool>,
    ) {
        let mut data = self.data.lock().unwrap();
        if data.rate_limits.len() == 16 {
            data.rate_limits.pop_front();
        }
        data.rate_limits.push_back(json!({
            "at_ms": Utc::now().timestamp_millis(),
            "http_status": 429,
            "retry_after_seconds": server.map(|duration| duration.as_secs()),
            "backoff_seconds": backoff.map(|duration| duration.as_secs()),
            "shared": shared,
        }));
        data.last_http_status = Some(429);
        drop(data);
        self.event(
            Level::Warn,
            code,
            server
                .map(|value| ("retry_after_seconds", value.as_secs()))
                .or_else(|| backoff.map(|value| ("backoff_seconds", value.as_secs()))),
        );
    }

    pub(crate) fn snapshot(&self) -> Value {
        let data = self.data.lock().unwrap();
        let now = Utc::now().timestamp_millis();
        let mut counts =
            BTreeMap::from([("queued", 0), ("connecting", 0), ("ready", 0), ("error", 0)]);
        for room in data.rooms.values() {
            counts
                .entry(match room.phase {
                    "queued" | "ready" => room.phase,
                    "preparing" | "subscribing" => "connecting",
                    _ => "error",
                })
                .and_modify(|count| *count += 1);
        }
        json!({
            "app_version": env!("CARGO_PKG_VERSION"), "os": std::env::consts::OS,
            "os_version_or_build":self.log.system_version(),
            "architecture": std::env::consts::ARCH, "captured_at_ms": now,
            "room_counts": counts, "rooms": data.rooms.values().collect::<Vec<_>>(),
            "join_queue_length": data.queue, "account_queue_rooms":counts["queued"], "join_interval_ms": CADENCE.as_millis() as u64,
            "pacing_remaining_ms": data.pacing_until_ms.saturating_sub(now).max(0),
            "eventsub": {"status":if data.session.is_empty() {"idle"} else {data.session},
                "changed_at_ms": data.session_at_ms, "reconnect_count":data.reconnects,
                "subscriptions": data.subscriptions, "subscription_limit":super::LIMIT,
                "last_reported_cost":data.cost.map(|cost|cost.0),
                "max_cost":data.cost.map(|cost|cost.1),"last_http_status":data.last_http_status},
            "rate_limits":data.rate_limits, "dropped_log_entries":self.log.dropped(),
        })
    }
}


