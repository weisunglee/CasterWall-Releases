use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use tokio::sync::mpsc;

pub const FOLDER: &str = "whispers";
const CONVERSATIONS: usize = 50;
const MESSAGES: usize = 500;
const BUDGET: usize = 8_000_000;
const MAX_INCOMING: usize = 10_000;
const LEGACY_MAX_FILE: u64 = 152_000_000;
static STORES: Mutex<BTreeMap<PathBuf, Store>> = Mutex::new(BTreeMap::new());
static WORKERS: Mutex<Vec<mpsc::WeakUnboundedSender<(u64, Change)>>> = Mutex::new(Vec::new());
static DISK: Mutex<BTreeMap<PathBuf, Arc<AtomicU64>>> = Mutex::new(BTreeMap::new());

#[derive(Clone, Deserialize, Serialize)]
pub struct Peer {
    pub id: String,
    pub login: String,
    pub name: String,
}

#[derive(Deserialize, Serialize)]
pub struct Message {
    pub id: String,
    pub text: String,
    pub timestamp: String,
    pub own: bool,
    #[serde(default)]
    sequence: u64,
}

#[derive(Deserialize, Serialize)]
struct Conversation {
    peer: Peer,
    messages: Vec<Message>,
    unread: usize,
}

pub struct SnapshotTarget {
    pub page: String,
}

pub enum Change {
    Snapshot(Option<SnapshotTarget>),
    MissingScope,
    Pending,
    Reset,
    Flush(std::sync::mpsc::SyncSender<()>),
    Receiving(bool),
    Read(String),
    Delete(String),
    Add(Peer, Message),
}

#[derive(Clone)]
pub struct Inbox {
    sender: mpsc::UnboundedSender<(u64, Change)>,
    generation: Arc<AtomicU64>,
}

impl Inbox {
    pub fn send(&self, change: Change) -> bool {
        self.sender
            .send((self.generation.load(Ordering::Acquire), change))
            .is_ok()
    }


}

fn valid_id(id: &str) -> bool {
    (1..=24).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_digit())
}

fn account_file(base: &Path, account: &str) -> Option<PathBuf> {
    valid_id(account).then(|| base.join(FOLDER).join(format!("{account}.json")))
}

fn check_parent(file: &Path) -> io::Result<()> {
    let parent = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    match parent.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => Err(io::ErrorKind::InvalidData.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn load(file: &Path) -> io::Result<Vec<Conversation>> {
    check_parent(file)?;
    let metadata = match file.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() || metadata.len() > LEGACY_MAX_FILE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let source = File::open(file)?;
    serde_json::from_reader(source.take(LEGACY_MAX_FILE + 1)).map_err(io::Error::from)
}

fn backup_unreadable(file: &Path) -> io::Result<()> {
    check_parent(file)?;
    use std::io::Write;
    let backup = file.with_extension("unreadable");
    if backup.try_exists()? || !file.symlink_metadata()?.is_file() {
        return Ok(());
    }
    let mut source = File::open(file)?;
    let mut copy =
        tempfile::NamedTempFile::new_in(file.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    io::copy(&mut source, &mut copy)?;
    copy.flush()?;
    copy.as_file().sync_all()?;
    copy.persist_noclobber(backup)?;
    Ok(())
}

fn clean_files(folder: &Path, all: bool) -> io::Result<()> {
    match folder.symlink_metadata() {
        Ok(metadata) if !metadata.is_dir() => return Err(io::ErrorKind::InvalidData.into()),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        let account_file = path
            .file_stem()
            .and_then(|name| name.to_str())
            .is_some_and(valid_id)
            && matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("json" | "unreadable")
            );
        if entry.file_type()?.is_file()
            && (entry.file_name().to_string_lossy().starts_with(".tmp") || (all && account_file))
        {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

pub fn startup(base: &Path) {
    let folder = base.join(FOLDER);
    #[cfg(unix)]
    {
        use rustix::fs::{fchmod, open, Mode, OFlags};
        if let Ok(directory) = open(
            &folder,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            let _ = fchmod(directory, Mode::RUSR | Mode::WUSR | Mode::XUSR);
        }
    }
    let _ = clean_files(&folder, false);
}

pub fn flush_all() {
    let workers: Vec<_> = WORKERS
        .lock()
        .unwrap()
        .iter()
        .filter_map(mpsc::WeakUnboundedSender::upgrade)
        .collect();
    for worker in workers {
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        if worker.send((0, Change::Flush(send))).is_ok() {
            let _ = receive.recv_timeout(std::time::Duration::from_secs(5));
        }
    }
    let mut stores = STORES.lock().unwrap();
    for (path, store) in stores.iter_mut() {
        let _ = store.flush(path);
    }
}

pub fn clear_all(base: &Path) -> io::Result<()> {
    let mut disk = DISK.lock().unwrap();
    let generation = disk.entry(base.to_owned()).or_default();
    let folder = base.join(FOLDER);
    let mut stores = STORES.lock().unwrap();
    generation.fetch_add(1, Ordering::Release);
    stores.retain(|path, _| !path.starts_with(&folder));
    clean_files(&folder, true)
}

fn apply(conversations: &mut Vec<Conversation>, change: Change) -> (bool, Option<Value>) {
    match change {
        Change::Snapshot(_)
        | Change::Receiving(_)
        | Change::MissingScope
        | Change::Pending
        | Change::Reset
        | Change::Flush(_) => (false, None),
        Change::Read(id) => {
            let Some(conversation) = conversations
                .iter_mut()
                .find(|item| item.peer.id == id && item.unread > 0)
            else {
                return (false, None);
            };
            conversation.unread = 0;
            (true, None)
        }
        Change::Delete(id) => {
            let count = conversations.len();
            conversations.retain(|item| item.peer.id != id);
            (conversations.len() != count, None)
        }
        Change::Add(peer, mut message) => {
            message.sequence = conversations
                .iter()
                .filter_map(|thread| thread.messages.last())
                .map(|message| message.sequence)
                .max()
                .unwrap_or_default()
                .saturating_add(1);
            let mut conversation = match conversations
                .iter()
                .position(|item| item.peer.id == peer.id)
            {
                Some(index) => {
                    if !message.own
                        && conversations[index]
                            .messages
                            .iter()
                            .any(|item| item.id == message.id)
                    {
                        return (false, None);
                    }
                    conversations.remove(index)
                }
                None => Conversation {
                    peer: peer.clone(),
                    unread: 0,
                    messages: Vec::new(),
                },
            };
            let notice = (!message.own).then(|| json!({"peer":peer,"message":message}));
            if notice.is_some() {
                conversation.unread = (conversation.unread + 1).min(MESSAGES);
            }
            if !message.own || conversation.peer.login != peer.login {
                conversation.peer = peer;
            }
            conversation.messages.push(message);
            if conversation.messages.len() > MESSAGES {
                conversation.messages.remove(0);
            }
            conversations.insert(0, conversation);
            conversations.truncate(CONVERSATIONS);
            (true, notice)
        }
    }
}

struct Store {
    conversations: io::Result<Vec<Conversation>>,
    dirty: bool,
    storage_error: Option<&'static str>,
}

impl Store {
    fn open(file: &Path) -> Self {
        let mut conversations = load(file);
        let dirty = conversations
            .as_mut()
            .is_ok_and(|threads| !trim(threads).is_empty());
        if conversations.is_err() {
            let _ = backup_unreadable(file);
        }
        let storage_error = conversations.is_err().then_some("read");
        Self {
            conversations,
            dirty,
            storage_error,
        }
    }

    fn reopen(&mut self, file: &Path) {
        if self.conversations.is_err() {
            *self = Self::open(file);
        }
    }

    fn flush_status(&mut self, file: &Path) -> Option<Option<&'static str>> {
        if !self.dirty {
            return None;
        }
        let error = self.flush(file).is_err().then_some("write");
        let changed = self.storage_error != error;
        self.storage_error = error;
        changed.then_some(error)
    }

    fn flush(&mut self, file: &Path) -> io::Result<()> {
        if self.dirty {
            check_parent(file)?;
            if let Ok(conversations) = &self.conversations {
                let parent = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                builder.recursive(true).create(parent)?;
                crate::settings::write(file, conversations)?;
                remove_file(&file.with_extension("unreadable"))?;
                self.dirty = false;
            }
        }
        Ok(())
    }
}

fn trim(conversations: &mut Vec<Conversation>) -> Vec<String> {
    let size = |message: &Message| message.text.len() * 6 + message.id.len() * 6 + 256;
    let mut bytes = conversations
        .iter()
        .flat_map(|thread| &thread.messages)
        .map(size)
        .sum::<usize>()
        + conversations.len() * 2048;
    let mut updated = Vec::new();
    while bytes > BUDGET {
        let Some(thread) = conversations
            .iter_mut()
            .filter(|thread| !thread.messages.is_empty())
            .min_by(|a, b| {
                let a = &a.messages[0];
                let b = &b.messages[0];
                (a.sequence, &a.timestamp).cmp(&(b.sequence, &b.timestamp))
            })
        else {
            break;
        };
        bytes -= size(&thread.messages.remove(0));
        thread.unread = thread.unread.min(thread.messages.len());
        if !updated.contains(&thread.peer.id) {
            updated.push(thread.peer.id.clone());
        }
    }
    conversations.retain(|thread| !thread.messages.is_empty());
    updated
}

fn remove_file(file: &Path) -> io::Result<()> {
    check_parent(file)?;
    match fs::remove_file(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub fn start(
    base: &Path,
    account: &str,
    publish: impl Fn(Value, Option<SnapshotTarget>) + Send + 'static,
) -> Option<Inbox> {
    let file = account_file(base, account)?;
    let account = account.to_owned();
    let generation = DISK
        .lock()
        .unwrap()
        .entry(base.to_owned())
        .or_default()
        .clone();
    let (sender, mut receive) = mpsc::unbounded_channel();
    {
        let mut workers = WORKERS.lock().unwrap();
        workers.retain(|worker| worker.strong_count() > 0);
        workers.push(sender.downgrade());
    }
    let send = Inbox {
        sender,
        generation: generation.clone(),
    };
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let mut receiving = Value::Null;
        let mut tick =
            runtime.block_on(async { tokio::time::interval(std::time::Duration::from_secs(1)) });
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let request = runtime.block_on(async {
                tokio::select! { biased;
                    _ = tick.tick() => Err(()),
                    request = receive.recv() => Ok(request),
                }
            });
            let flush = |file: &Path| {
                let status = STORES
                    .lock()
                    .unwrap()
                    .get_mut(file)
                    .and_then(|store| store.flush_status(file));
                if let Some(error) = status {
                    publish(json!({"actor":account,"storage_error":error}), None);
                }
            };
            let (queued_generation, change) = match request {
                Ok(Some(request)) => request,
                Ok(None) => {
                    flush(&file);
                    break;
                }
                Err(_) => {
                    flush(&file);
                    continue;
                }
            };
            let status = match change {
                Change::Receiving(ready) => Some(json!(ready)),
                Change::MissingScope => Some(json!("scope")),
                Change::Pending => Some(Value::Null),
                Change::Flush(done) => {
                    flush(&file);
                    let _ = done.send(());
                    continue;
                }
                _ => None,
            };
            if let Some(status) = status {
                if receiving != status {
                    receiving = status;
                    publish(json!({"actor":account,"receiving":receiving}), None);
                }
                continue;
            }
            let mut stores = STORES.lock().unwrap();
            if generation.load(Ordering::Acquire) != queued_generation {
                continue;
            }
            let store = stores
                .entry(file.clone())
                .or_insert_with(|| Store::open(&file));
            if matches!(change, Change::Reset) {
                store.reopen(&file);
                if let Ok(conversations) = &store.conversations {
                    publish(
                        json!({"actor":account,"conversations":conversations,"storage_error":store.storage_error,"receiving":receiving}),
                        None,
                    );
                    continue;
                }
                if store
                    .flush(&file)
                    .and_then(|_| remove_file(&file.with_extension("unreadable")))
                    .and_then(|_| remove_file(&file))
                    .is_err()
                {
                    store.storage_error = Some("reset");
                    publish(json!({"actor":account,"storage_error":"reset"}), None);
                } else {
                    stores.remove(&file);
                    publish(
                        json!({"actor":account,"conversations":[],"storage_error":null,"receiving":receiving}),
                        None,
                    );
                }
                continue;
            }
            if let Change::Snapshot(target) = change {
                store.reopen(&file);
                let mut detail = json!({"actor":account,"receiving":receiving,"storage_error":store.storage_error});
                if let Ok(conversations) = &store.conversations {
                    detail["conversations"] = json!(conversations);
                }
                publish(detail, target);
                continue;
            }
            let deleting = matches!(change, Change::Delete(_));
            if deleting
                && store.conversations.is_ok()
                && store
                    .flush(&file)
                    .and_then(|_| remove_file(&file.with_extension("unreadable")))
                    .is_err()
            {
                store.storage_error = Some("write");
                publish(json!({"actor":account,"storage_error":"write"}), None);
                continue;
            }
            let Ok(conversations) = &mut store.conversations else {
                publish(
                    json!({"actor":account,"storage_error":"read","receiving":receiving}),
                    None,
                );
                continue;
            };
            let previous: Vec<_> = conversations
                .iter()
                .map(|thread| thread.peer.id.clone())
                .collect();
            let (id, promote) = match &change {
                Change::Add(peer, _) => (peer.id.clone(), true),
                Change::Read(id) | Change::Delete(id) => (id.clone(), false),
                _ => continue,
            };
            let (changed, notice) = apply(conversations, change);
            if !changed {
                continue;
            }
            let mut updated = trim(conversations);
            updated.push(id.clone());
            let removed: Vec<_> = previous
                .iter()
                .filter(|id| !conversations.iter().any(|thread| &thread.peer.id == *id))
                .collect();
            let appended = promote
                .then(|| conversations.first())
                .flatten()
                .filter(|thread| thread.peer.id == id)
                .map(|thread| {
                    json!({
                        "peer":thread.peer,"message":thread.messages.last(),
                        "length":thread.messages.len(),"unread":thread.unread
                    })
                });
            let replacement: Vec<_> = conversations
                .iter()
                .filter(|thread| {
                    updated.contains(&thread.peer.id)
                        && !(appended.is_some() && thread.peer.id == id)
                })
                .collect();
            let mut detail = json!({"actor":account,"updated":replacement,"appended":appended,"removed":removed,"promote":promote.then_some(&id),"notice":notice});
            store.dirty = true;
            if deleting && store.flush(&file).is_err() {
                *store = Store::open(&file);
                let error = store.storage_error.unwrap_or("write");
                store.storage_error = Some(error);
                publish(json!({"actor":account,"storage_error":error}), None);
                continue;
            }
            if deleting {
                store.storage_error = None;
                detail["storage_error"] = Value::Null;
            }
            publish(detail, None);
        }
    });
    Some(send)
}

pub fn event(account: &str, value: &Value) -> Option<Change> {
    let event = &value["payload"]["event"];
    if event["to_user_id"] != account || event["from_user_id"] == account {
        return None;
    }
    let id = event["from_user_id"].as_str()?;
    let login = event["from_user_login"].as_str()?;
    let name = event["from_user_name"].as_str()?;
    let key = event["whisper_id"].as_str()?;
    let text = event["whisper"]["text"].as_str()?;
    if !valid_id(id)
        || !crate::chat::valid_login(login)
        || name.len() > 128
        || key.is_empty()
        || key.len() > 128
        || text.is_empty()
        || text.chars().count() > MAX_INCOMING
    {
        return None;
    }
    let _: DateTime<Utc> = value["metadata"]["message_timestamp"]
        .as_str()?
        .parse()
        .ok()?;
    Some(Change::Add(
        Peer {
            id: id.into(),
            login: login.into(),
            name: name.into(),
        },
        Message {
            id: key.into(),
            text: text.into(),
            timestamp: Utc::now().to_rfc3339_opts(SecondsFormat::Nanos, true),
            own: false,
            sequence: 0,
        },
    ))
}

pub fn sent(inbox: &Inbox, id: &str, login: &str, text: &str, nonce: &str) {
    let _ = inbox.send(Change::Add(
        Peer {
            id: id.into(),
            login: login.into(),
            name: login.into(),
        },
        Message {
            id: nonce.into(),
            text: text.into(),
            timestamp: Utc::now().to_rfc3339_opts(SecondsFormat::Nanos, true),
            own: true,
            sequence: 0,
        },
    ));
}


