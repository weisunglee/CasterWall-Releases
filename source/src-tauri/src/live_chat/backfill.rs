use super::{HashMap, HashSet, Room, RoomEvent};
use serde::{Serialize, Serializer};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc,
};

#[derive(Serialize)]
pub(crate) struct SavedLine {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge_record: Option<super::BadgeRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<super::Source>,
    pub id: String,
    pub user: String,
    pub author: String,
    pub author_login: String,
    pub color: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bits: Option<u32>,
    pub timestamp: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fragments: Vec<crate::chat_media::Part>,
}

#[derive(Default)]
pub(crate) struct Backfill {
    generation: Arc<AtomicU64>,
    expected: u64,
    channel: Option<(Arc<AtomicU64>, u64)>,
    pending: Option<mpsc::Receiver<Vec<SavedLine>>>,
    removed: HashSet<String>,
    cleared: HashMap<String, i64>,
    opened: Option<super::Instant>,
    rows: Vec<SavedLine>,
}

impl Serialize for Backfill {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.current() {
            self.rows.serialize(serializer)
        } else {
            serializer.serialize_none()
        }
    }
}

impl Backfill {
    pub fn new(
        generation: Arc<AtomicU64>,
        expected: u64,
        pending: mpsc::Receiver<Vec<SavedLine>>,
    ) -> Self {
        Self {
            generation,
            expected,
            opened: Some(super::Instant::now()),
            pending: Some(pending),
            ..Default::default()
        }
    }

    pub fn for_channel(mut self, generation: Arc<AtomicU64>, expected: u64) -> Self {
        self.channel = Some((generation, expected));
        self
    }

    pub(super) fn cheer_texts(&self) -> impl Iterator<Item = &str> {
        self.rows
            .iter()
            .filter(|row| self.current() && row.bits.is_some())
            .map(|row| row.text.as_str())
    }

    pub(crate) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    fn current(&self) -> bool {
        self.expected == self.generation.load(Ordering::Acquire)
            && self.channel.as_ref().is_none_or(|(generation, expected)| {
                *expected == generation.load(Ordering::Acquire)
            })
    }

    pub fn moderate(&mut self, event: &RoomEvent, cutoff: i64) {
        if self.pending.is_some() && self.removed.len() + self.cleared.len() >= super::DEDUP_LIMIT {
            *self = Self::default();
            return;
        }
        match event {
            RoomEvent::Message(line) => {
                if self.pending.is_some() {
                    self.removed.insert(line.id.clone());
                }
                self.rows.retain(|row| row.id != line.id)
            }
            RoomEvent::Delete(id) => {
                if self.pending.is_some() {
                    self.removed.insert(id.clone());
                }
                self.rows.retain(|row| row.id != *id);
            }
            RoomEvent::Clear | RoomEvent::ClearUser(_) => {
                let user = match event {
                    RoomEvent::ClearUser(user) => user.as_str(),
                    _ => "",
                };
                if self.pending.is_some() {
                    let value = self.cleared.entry(user.into()).or_insert(cutoff);
                    *value = (*value).max(cutoff);
                }
                self.rows.retain(|line| {
                    (!user.is_empty() && line.user != user) || line.timestamp > cutoff
                });
            }
        }
    }

    pub fn filter_blocked(&mut self, blocked: &HashSet<String>) {
        self.rows.retain(|row| !blocked.contains(&row.user));
    }
}

impl Room {
    pub(crate) fn load_recent(&mut self) {
        if let Some((archive, epoch, _)) = &self.archive {
            self.backfill = archive.recent(*epoch, self.broadcaster.clone());
        }
    }

    pub(crate) fn poll_recent(&mut self) -> bool {
        let history = &mut self.backfill;
        if !history.current()
            || history
                .opened
                .is_some_and(|t| t.elapsed() >= super::LINE_RETENTION)
        {
            let changed = !history.rows.is_empty();
            *history = Backfill::default();
            return changed;
        }
        let capacity = super::ROOM_LINE_LIMIT.saturating_sub(self.lines.len());
        let Some(pending) = &history.pending else {
            let excess = history.rows.len().saturating_sub(capacity);
            if excess == 0 {
                return false;
            }
            history.rows.drain(..excess);
            return true;
        };
        let mut rows = match pending.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => vec![],
            Ok(rows) => rows,
        };
        rows.retain(|row| {
            !self.blocked.contains(&row.user)
                && !self.recent_ids.contains(&row.id)
                && !history.removed.contains(&row.id)
                && ["", row.user.as_str()].iter().all(|key| {
                    history
                        .cleared
                        .get(*key)
                        .is_none_or(|at| row.timestamp > *at)
                })
        });
        history.pending = None;
        history.removed.clear();
        history.cleared.clear();
        rows.drain(..rows.len().saturating_sub(capacity));
        history.rows = rows;
        !history.rows.is_empty()
    }
}
