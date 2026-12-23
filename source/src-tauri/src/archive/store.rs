use super::{Change, Query};
use chrono::{Local, TimeZone};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const FILE: &str = "casterwall-chat.sqlite3";
pub(super) const RECENT: &str =
    "SELECT mid,uid,author,login,color,body,sent,emotes,source,badges,bits FROM messages
    WHERE channel=? ORDER BY sent DESC,seq DESC LIMIT 100";
const MAGIC: i32 = 0x43574348;
pub const MB: u64 = 1_000_000;
pub const DEFAULT_BYTES: u64 = 512 * MB;
const REPLAY: i64 = 86_340_000;

pub fn directory(root: &Path) -> PathBuf {
    root.join("chat-history")
}

fn check(root: &Path) -> Result<bool> {
    let dir = directory(root);
    if !root.try_exists()? {
        return Ok(false);
    }
    if !crate::cleanup::plain(root, true)? {
        return Err("root".into());
    }
    if !crate::cleanup::plain(&dir, true)? {
        if dir.symlink_metadata().is_ok() {
            return Err("directory".into());
        }
        return Ok(false);
    }
    let db = dir.join(FILE);
    let exists = crate::cleanup::plain(&db, false)?;
    if exists {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if db.metadata()?.nlink() != 1 {
                return Err("hardlink".into());
            }
        }
        let bytes = db.metadata()?.len();
        if bytes < 4096 || bytes % 4096 != 0 {
            return Err("invalid file length".into());
        }
        let mut header = [0; 72];
        fs::File::open(&db)?.read_exact(&mut header)?;
        if &header[..16] != b"SQLite format 3\0"
            || header[16..18] != 4096u16.to_be_bytes()
            || header[68..] != MAGIC.to_be_bytes()
        {
            return Err("foreign file".into());
        }
    } else if db.symlink_metadata().is_ok() {
        return Err("file".into());
    }
    for suffix in ["-journal", "-wal", "-shm"] {
        let path = dir.join(format!("{FILE}{suffix}"));
        if path.symlink_metadata().is_ok()
            && (!exists || suffix != "-journal" || !crate::cleanup::plain(&path, false)?)
        {
            return Err("sidecar".into());
        }
        if suffix == "-journal" && path.try_exists()? {
            if path.metadata()?.len() < 512 {
                return Err("journal length".into());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if path.metadata()?.nlink() != 1 {
                    return Err("journal link".into());
                }
            }
            let mut magic = [0; 28];
            fs::File::open(path)?.read_exact(&mut magic)?;
            if magic[24..] != 4096u32.to_be_bytes()
                || (magic[..8] != [0; 8]
                    && magic[..8] != [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7])
            {
                return Err("journal".into());
            }
        }
    }
    Ok(exists)
}

pub(super) fn identity(root: &Path) -> Result<Option<String>> {
    if !check(root)? {
        return Ok(None);
    }
    let path = directory(root).join(FILE);
    let mut uri = url::Url::from_file_path(&path).map_err(|_| "path")?;
    uri.set_query(Some("immutable=1"));
    let db = Connection::open_with_flags(
        uri.as_str(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )?;
    let count:i64=db.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN ('config','messages','words','removed','words_data')",[],|row|row.get(0))?;
    if count != 5 {
        return Err("foreign schema".into());
    }
    let shared_key = db.query_row(
        "SELECT shared_key FROM config WHERE (SELECT count(*) FROM config)=1",
        [],
        |r| r.get::<_, String>(0),
    )?;
    Ok(Some(shared_key))
}

pub fn usage(root: &Path) -> Result<u64> {
    if !check(root)? {
        return Ok(0);
    }
    let dir = directory(root);
    let mut bytes = dir.join(FILE).metadata()?.len();
    if let Ok(journal) = dir.join(format!("{FILE}-journal")).metadata() {
        bytes += journal.len()
    }
    Ok(bytes)
}

pub fn purge(root: &Path) -> Result<()> {
    if identity(root)?.is_some() {
        let dir = directory(root);
        let journal = dir.join(format!("{FILE}-journal"));
        if journal.try_exists()? {
            fs::remove_file(journal)?
        }
        fs::remove_file(dir.join(FILE))?;
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

pub(super) struct Store {
    pub db: Connection,
    root: PathBuf,
    pub limit_bytes: u64,
}

impl Store {
    pub fn open(root: &Path, shared_key: &str, create: bool) -> Result<Option<Self>> {
        let saved = identity(root)?;
        let exists = saved.is_some();
        if saved
            .as_deref()
            .is_some_and(|value| create || value != shared_key)
        {
            return Err("unrecognized consent".into());
        }
        if !exists && !create {
            return Ok(None);
        }
        let dir = directory(root);
        if !dir.exists() {
            fs::create_dir(&dir)?
        }
        let path = dir.join(FILE);
        let mut temp = if exists {
            None
        } else {
            Some(tempfile::NamedTempFile::new_in(&dir)?)
        };
        let mut db = Connection::open(temp.as_ref().map_or(path.as_path(), |v| v.path()))?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA secure_delete=ON; PRAGMA journal_mode=DELETE;")?;
        if let Some(file) = temp.take() {
            db.execute_batch("PRAGMA page_size=4096; PRAGMA auto_vacuum=FULL;")?;
            db.pragma_update(None, "application_id", MAGIC)?;
            db.execute_batch("CREATE TABLE config(shared_key TEXT NOT NULL, limit_bytes INTEGER NOT NULL);
                CREATE TABLE messages(seq INTEGER PRIMARY KEY AUTOINCREMENT, channel TEXT, room TEXT, day TEXT, sent INTEGER, mid TEXT, uid TEXT, login TEXT, author TEXT, body TEXT, color TEXT, UNIQUE(channel,mid));
                CREATE INDEX channel_time ON messages(channel,sent DESC,seq DESC);
                CREATE INDEX timeline ON messages(channel,day,sent DESC,seq DESC);
                CREATE INDEX oldest ON messages(sent);
                CREATE INDEX speaker ON messages(channel,uid,sent);
                CREATE INDEX by_user ON messages(uid);
                CREATE TABLE removed(channel TEXT,kind TEXT,id TEXT,until_ms INTEGER, PRIMARY KEY(channel,kind,id));
                CREATE INDEX expiry ON removed(until_ms);
                CREATE VIRTUAL TABLE words USING fts5(body,content='messages',content_rowid='seq',tokenize='trigram');
                INSERT INTO words(words,rank) VALUES('secure-delete',1);")?;
            db.execute(
                "INSERT INTO config VALUES(?,?)",
                params![shared_key, DEFAULT_BYTES],
            )?;
            drop(db);
            file.persist_noclobber(&path)?;
            db = Connection::open(path)?;
            db.execute_batch(
                "PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA secure_delete=ON;",
            )?;
        }
        let (saved, limit_bytes): (String, u64) =
            db.query_row("SELECT shared_key,limit_bytes FROM config", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        if saved != shared_key || !(4 * MB..=4096 * MB).contains(&limit_bytes) {
            return Err("invalid config".into());
        }
        if !db.column_exists(None, "messages", "bits")? {
            db.execute("ALTER TABLE messages ADD COLUMN bits INTEGER", [])?;
        }
        if !db.column_exists(None, "messages", "emotes")? {
            db.execute("ALTER TABLE messages ADD COLUMN emotes TEXT", [])?;
        }
        if !db.column_exists(None, "messages", "source")? {
            db.execute("ALTER TABLE messages ADD COLUMN source TEXT", [])?;
        }
        if !db.column_exists(None, "messages", "badges")? {
            db.execute("ALTER TABLE messages ADD COLUMN badges TEXT", [])?;
        }
        Ok(Some(Self {
            db,
            root: root.into(),
            limit_bytes,
        }))
    }

    fn delete(
        db: &Connection,
        condition: &str,
        args: impl rusqlite::Params + Clone,
    ) -> Result<usize> {
        db.execute(&format!("INSERT INTO words(words,rowid,body) SELECT 'delete',seq,body FROM messages WHERE {condition}"),args.clone())?;
        Ok(db.execute(&format!("DELETE FROM messages WHERE {condition}"), args)?)
    }

    pub fn write<'a>(
        &mut self,
        batch: impl IntoIterator<Item = &'a Change>,
        now: i64,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM removed WHERE until_ms<=?", [now - REPLAY])?;
        let last: Option<i64> = tx.query_row("SELECT max(sent) FROM messages", [], |r| r.get(0))?;
        if last.is_some_and(|last| last > now) {
            Self::delete(&tx, "sent>?", [now])?;
            Self::reset_empty_index(&tx)?
        }
        for change in batch {
            let channel = &change.channel;
            let sent = change.sent.min(now);
            match &change.event {
                super::Event::Message {
                    mid,
                    uid,
                    login,
                    author,
                    color,
                    body,
                    emotes,
                    bits,
                    source,
                    badges,
                } => {
                    let day = Local
                        .timestamp_millis_opt(sent)
                        .single()
                        .ok_or("date")?
                        .format("%F")
                        .to_string();
                    let inserted=tx.prepare_cached("INSERT INTO messages(channel,room,day,sent,mid,uid,login,author,body,color,emotes,source,badges,bits)
                        SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14 WHERE NOT EXISTS
                        (SELECT 1 FROM removed WHERE channel=?1 AND (kind,id) IN (('all',''),('user',?6),('message',?5)) AND until_ms>=?4)
                        ON CONFLICT(channel,mid) DO NOTHING")?.execute(params![channel,change.room,day,sent,mid,uid,login,author,body,color,emotes,source,badges,bits])?;
                    if inserted > 0 {
                        tx.prepare_cached("INSERT INTO words(rowid,body) VALUES(?,?)")?
                            .execute(params![tx.last_insert_rowid(), body])?;
                    }
                }
                super::Event::Remove { kind, id } => {
                    match *kind {
                        "message" => Self::delete(&tx, "channel=? AND mid=?", [channel, id])?,
                        "user" => Self::delete(
                            &tx,
                            "channel=? AND uid=? AND sent<=?",
                            params![channel, id, sent],
                        )?,
                        _ => Self::delete(&tx, "channel=? AND sent<=?", params![channel, sent])?,
                    };
                    Self::reset_empty_index(&tx)?;
                    tx.execute("INSERT INTO removed VALUES(?,?,?,?) ON CONFLICT DO UPDATE SET until_ms=max(until_ms,excluded.until_ms)",params![channel,kind,id,if *kind=="message"{now}else{sent}])?;
                }
            }
        }
        tx.commit()?;
        self.trim()
    }

    fn clear_all(db: &Connection) -> Result<()> {
        db.execute("INSERT INTO words(words) VALUES('delete-all')", [])?;
        db.execute("DELETE FROM messages", [])?;
        Ok(())
    }
    fn reset_empty_index(db: &Connection) -> Result<()> {
        if !db.query_row("SELECT EXISTS(SELECT 1 FROM messages)", [], |r| {
            r.get::<_, bool>(0)
        })? {
            db.execute("INSERT INTO words(words) VALUES('delete-all')", [])?;
        }
        Ok(())
    }
    pub fn enforce(&mut self, policy: &super::Policy) -> Result<()> {
        if !policy.has_blocks() {
            return Ok(());
        }
        let users = self
            .db
            .prepare("SELECT DISTINCT uid FROM messages")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for uid in users.into_iter().filter(|id| policy.denied(id)) {
            let tx = self.db.transaction()?;
            Self::delete(&tx, "uid=?", [&uid])?;
            tx.execute("DELETE FROM removed WHERE kind='user' AND id=?", [&uid])?;
            Self::reset_empty_index(&tx)?;
            tx.commit()?;
        }
        Ok(())
    }
    pub fn clear_messages(&mut self) -> Result<()> {
        let tx = self.db.transaction()?;
        Self::clear_all(&tx)?;
        tx.execute("DELETE FROM removed", [])?;
        Self::reset_empty_index(&tx)?;
        tx.commit()?;
        Ok(())
    }
    pub fn trim(&mut self) -> Result<()> {
        let budget = self.limit_bytes;
        if usage(&self.root)? <= budget {
            return Ok(());
        }
        let initial = usage(&self.root)?;
        let count = self
            .db
            .query_row("SELECT count(*) FROM messages", [], |r| r.get::<_, u64>(0))?;
        let target = budget * 9 / 10;
        let mut remaining = count;
        let mut rebuild_at = count * target / initial;
        let mut bytes = initial;
        if initial > budget * 2 && count > 512 {
            let tx = self.db.transaction()?;
            tx.execute("INSERT INTO words(words) VALUES('delete-all')", [])?;
            let keep = rebuild_at.max(1);
            while remaining > keep {
                let removed=tx.execute("DELETE FROM messages WHERE seq IN (SELECT seq FROM messages ORDER BY sent,seq LIMIT ?)",[(remaining-keep).min(512)])?;
                if removed == 0 {
                    return Err("trim".into());
                }
                remaining -= removed as u64;
            }
            tx.execute("INSERT INTO words(words) VALUES('rebuild')", [])?;
            tx.commit()?;
            bytes = usage(&self.root)?;
            rebuild_at = remaining / 2;
        }
        while bytes > target {
            let tx = self.db.transaction()?;
            let amount = (remaining * (bytes - target) / bytes)
                .clamp(1, 512)
                .min(remaining.saturating_sub(1));
            if amount == 0 {
                return Err("full".into());
            }
            let deleted = Self::delete(
                &tx,
                "seq IN (SELECT seq FROM messages ORDER BY sent,seq LIMIT ?)",
                [amount],
            )? as u64;
            if deleted == 0 {
                return Err("full".into());
            }
            remaining -= deleted;
            tx.commit()?;
            bytes = usage(&self.root)?;
            if bytes > target
                && remaining <= rebuild_at
                && (initial - bytes.min(initial)) < (initial - target) * 3 / 4
            {
                self.db
                    .execute("INSERT INTO words(words) VALUES('rebuild')", [])?;
                rebuild_at = remaining / 2;
                bytes = usage(&self.root)?;
            }
        }
        Ok(())
    }

    pub fn recent(&self, channel: &str) -> Result<Vec<crate::live_chat::backfill::SavedLine>> {
        let mut query = self.db.prepare_cached(RECENT)?;
        let mut rows = query
            .query_map([channel], |row| {
                let text: String = row.get(5)?;
                let fragments = row
                    .get_ref(7)?
                    .as_str()
                    .ok()
                    .map(|data| crate::chat_media::decode_emotes(&text, data))
                    .unwrap_or_default();
                Ok(crate::live_chat::backfill::SavedLine {
                    badge_record: badge_record(row, 9),
                    source: row
                        .get_ref(8)?
                        .as_str()
                        .ok()
                        .and_then(crate::live_chat::Source::decode),
                    id: row.get(0)?,
                    user: row.get(1)?,
                    author: row.get(2)?,
                    author_login: row.get(3)?,
                    color: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    text,
                    fragments,
                    bits: row.get(10)?,
                    timestamp: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.reverse();
        Ok(rows)
    }

    pub fn query(&self, q: &Query) -> Result<Value> {
        if let Some(user) = &q.speaker {
            let (sent, seq) = q.before.unwrap_or((i64::MAX, i64::MAX));
            let mut statement = self.db.prepare(
                "SELECT mid,sent,seq,body,badges FROM messages WHERE channel=? AND uid=?
                 AND (sent,seq)<(?,?) ORDER BY sent DESC,seq DESC LIMIT 51",
            )?;
            let mut rows = statement
                .query_map(params![q.channel, user, sent, seq], |row| {
                    Ok(json!({
                        "badge_record":badge_record(row,4),"id":row.get::<_,String>(0)?, "sent":row.get::<_,i64>(1)?,
                        "seq":row.get::<_,i64>(2)?, "text":row.get::<_,String>(3)?
                    }))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let more = rows.len() > 50;
            rows.truncate(50);
            return Ok(json!({"rows":rows,"more":more}));
        }
        let mut channels = self.db.prepare(
            "WITH RECURSIVE channels(id) AS (
                SELECT min(channel) FROM messages
                UNION ALL SELECT (SELECT min(channel) FROM messages WHERE channel>id)
                FROM channels WHERE id IS NOT NULL
            ) SELECT id,(SELECT room FROM messages WHERE channel=id AND day=(SELECT max(day) FROM messages WHERE channel=id) ORDER BY sent DESC LIMIT 1)
            FROM channels WHERE id IS NOT NULL ORDER BY 2",
        )?;
        let rooms = channels
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let channel = rooms
            .iter()
            .find(|(id, _)| *id == q.channel)
            .map(|v| v.0.as_str())
            .unwrap_or("");
        let mut dates = self
            .db
            .prepare("SELECT DISTINCT day FROM messages WHERE channel=? ORDER BY day DESC")?;
        let days = dates
            .query_map([channel], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let day = days
            .iter()
            .find(|d| **d == q.day)
            .map(String::as_str)
            .unwrap_or("");
        let keyword = q.keyword.trim();
        let user = q.user.trim();
        let mut page =
            json!({"rooms":rooms,"channel":channel,"days":days,"day":day,"rows":[],"more":false});
        if channel.is_empty()
            || day != q.day
            || (day.is_empty() && keyword.is_empty() && user.is_empty())
        {
            return Ok(page);
        }
        let mut sql = String::from("SELECT sent,seq,login,author,body,day,color,badges FROM messages WHERE channel=?1
            AND (sent,seq)<(?2,?3) AND (instr(lower(login),lower(?4)) OR instr(lower(author),lower(?4)))");
        if !day.is_empty() {
            sql.push_str(" AND day=?6");
        }
        let search = if keyword.chars().count() >= 3 {
            sql.push_str(" AND seq IN (SELECT rowid FROM words WHERE words MATCH ?5)");
            format!("\"{}\"", keyword.replace('"', "\"\""))
        } else {
            sql.push_str(" AND instr(lower(body),lower(?5))");
            keyword.into()
        };
        sql.push_str(" ORDER BY sent DESC,seq DESC LIMIT 51");
        let mut stmt = self.db.prepare(&sql)?;
        let (time, seq) = q.before.unwrap_or((i64::MAX, i64::MAX));
        let mut args: Vec<&dyn rusqlite::ToSql> = vec![&channel, &time, &seq, &user, &search];
        if !day.is_empty() {
            args.push(&day);
        }
        let mut rows = stmt
            .query_map(args.as_slice(), |r| {
                Ok(json!({
                    "sent":r.get::<_,i64>(0)?, "seq":r.get::<_,i64>(1)?,
                    "login":r.get::<_,String>(2)?, "author":r.get::<_,String>(3)?,
                    "text":r.get::<_,String>(4)?, "day":r.get::<_,String>(5)?,
                    "badge_record":badge_record(r,7),"color":r.get::<_,Option<String>>(6)?
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        page["more"] = json!(rows.len() > 50);
        rows.truncate(50);
        page["rows"] = Value::Array(rows);
        Ok(page)
    }
}

fn badge_record(row: &rusqlite::Row<'_>, index: usize) -> Option<crate::live_chat::BadgeRecord> {
    crate::live_chat::BadgeRecord::decode(row.get_ref(index).ok()?.as_str().ok()?)
}
