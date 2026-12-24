use crate::twitch::Session;
use keyring::{Entry, Error};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub const UNAVAILABLE: &str = "Could not access system credentials. Unlock the keychain or close other CasterWall windows and try again.";

fn failed() -> &'static str {
    crate::locale::tr(UNAVAILABLE)
}

type Maker = Box<dyn Fn(&str) -> Option<Entry> + Send + Sync>;

pub struct Vault {
    account: Mutex<()>,
    entry: Entry,
    pending: PathBuf,
    maker: Maker,
    extensions: Mutex<HashMap<String, Entry>>,
}

impl Vault {

    pub fn open(dir: &Path, service: &str) -> Result<Self, &'static str> {
        let entry = Entry::new(service, "twitch-account").map_err(|_| failed())?;
        let service = service.to_owned();
        Ok(Self {
            account: Default::default(),
            entry,
            pending: dir.join("logout-pending"),
            maker: Box::new(move |name| Entry::new(&service, name).ok()),
            extensions: Default::default(),
        })
    }

    pub fn load(&self) -> Result<Option<Session>, &'static str> {
        if self.pending.try_exists().map_err(|_| failed())? {
            self.clear()?;
            return Ok(None);
        }
        match self.entry.get_secret() {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| crate::locale::tr("The sign-in data in system credentials cannot be read. Clear it and sign in again.")),
            Err(Error::NoEntry) => Ok(None),
            Err(_) => Err(failed()),
        }
    }

    pub fn save(&self, session: &Session) -> Result<(), &'static str> {
        let _account = self.account.lock().unwrap();
        if self.pending.try_exists().map_err(|_| failed())? {
            return Err(failed());
        }
        self.write_session(session)
    }

    pub(crate) fn rotate(
        &self,
        previous: &Session,
        replacement: &Session,
    ) -> Result<bool, &'static str> {
        let _account = self.account.lock().unwrap();
        if self.pending.try_exists().map_err(|_| failed())? {
            return Ok(false);
        }
        let bytes = match self.entry.get_secret() {
            Ok(bytes) => bytes,
            Err(Error::NoEntry) => return Ok(false),
            Err(_) => return Err(failed()),
        };
        let current: Session = serde_json::from_slice(&bytes).map_err(|_| failed())?;
        if current.same_grant(replacement) {
            return Ok(true);
        }
        if !current.same_grant(previous) {
            return Ok(false);
        }
        self.write_session(replacement)?;
        Ok(true)
    }

    fn write_session(&self, session: &Session) -> Result<(), &'static str> {
        self.entry
            .set_secret(&serde_json::to_vec(session).map_err(|_| failed())?)
            .map_err(|_| failed())
    }

    fn extension<T>(
        &self,
        id: &str,
        action: impl FnOnce(&Entry) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut extensions = self.extensions.lock().unwrap();
        if !extensions.contains_key(id) {
            let entry = (self.maker)(&format!("plugin-{id}")).ok_or(Error::NoEntry)?;
            extensions.insert(id.to_owned(), entry);
        }
        action(&extensions[id])
    }

    pub fn read_extension(&self, id: &str) -> Result<Option<String>, &'static str> {
        if self.pending.try_exists().map_err(|_| failed())? {
            return Ok(None);
        }
        match self.extension(id, Entry::get_secret) {
            Ok(bytes) => Ok(String::from_utf8(bytes).ok()),
            Err(Error::NoEntry) => Ok(None),
            Err(_) => Err(failed()),
        }
    }

    pub fn write_extension(
        &self,
        id: &str,
        value: &str,
        allowed: impl FnOnce() -> bool,
    ) -> Result<(), &'static str> {
        let pending = &self.pending;
        self.extension(id, |entry| {
            if pending.try_exists().unwrap_or(true) || !allowed() {
                return Err(Error::NoEntry);
            }
            entry.set_secret(value.as_bytes())
        })
        .map_err(|_| failed())
    }

    pub fn clear_extension(&self, id: &str) -> Result<(), &'static str> {
        match self.extension(id, Entry::delete_credential) {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(_) => Err(failed()),
        }
    }

    pub fn mark_logout(&self) -> Result<(), &'static str> {
        File::create(&self.pending)
            .and_then(|f| f.sync_all())
            .map_err(|_| failed())?;
        Ok(())
    }

    pub fn clear(&self) -> Result<(), &'static str> {
        self.mark_logout()?;
        for id in crate::runtime::credentialed() {
            self.clear_extension(&id)?;
        }
        let _account = self.account.lock().unwrap();
        match self.entry.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => {}
            Err(_) => return Err(failed()),
        }
        match fs::remove_file(&self.pending) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(_) => Err(failed()),
        }
    }
}


