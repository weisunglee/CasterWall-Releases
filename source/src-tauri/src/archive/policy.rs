use super::store::Result;
use crate::{cleanup, oauth, settings};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs, path::Path};

pub(crate) const FILE: &str = "casterwall-chat-policy.json";

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    salt: String,
    blocked: BTreeSet<String>,
    consent: Option<String>,
    #[serde(default)]
    pub(super) paused: bool,
}

impl Policy {
    pub fn read(base: &Path) -> Result<Self> {
        let file = base.join(FILE);
        if !file.try_exists()? && file.symlink_metadata().is_err() {
            return Ok(Self::default());
        }
        if !cleanup::plain(&file, false)? || file.metadata()?.len() > 4 << 20 {
            return Err("policy".into());
        }
        let rules: Self = serde_json::from_reader(fs::File::open(file)?)?;
        if rules.salt.len() != 43
            || rules.consent.as_ref().is_some_and(|id| id.len() != 43)
            || rules.blocked.iter().any(|id| id.len() != 43)
        {
            return Err("policy".into());
        }
        Ok(rules)
    }

    fn save(&mut self, base: &Path) -> Result<()> {
        if self.salt.is_empty() {
            self.salt = oauth::random()?
        }
        if serde_json::to_vec(self)?.len() > 4 << 20 {
            return Err("policy full".into());
        }
        settings::write(&base.join(FILE), self)?;
        Ok(())
    }

    pub fn approve(&mut self, base: &Path) -> Result<()> {
        self.consent = Some(oauth::random()?);
        self.paused = false;
        self.save(base)
    }
    pub fn set_paused(&mut self, base: &Path, paused: bool) -> Result<()> {
        let mut rules = Self::read(base)?;
        if rules.consent.is_none() || rules.consent != self.consent {
            return Err("missing consent".into());
        }
        rules.paused = paused;
        rules.save(base)?;
        *self = rules;
        Ok(())
    }
    pub fn revoke(base: &Path) -> Result<()> {
        let mut rules = Self::read(base)?;
        if rules.consent.take().is_some() {
            rules.save(base)?
        }
        Ok(())
    }
    pub fn shared_key(&self) -> Option<String> {
        self.consent
            .as_ref()
            .map(|nonce| oauth::challenge(&format!("shared-cache:{nonce}")))
    }
    fn hash(&self, id: &str) -> String {
        oauth::challenge(&format!("opt-out:{}:{id}", self.salt))
    }
    pub fn has_blocks(&self) -> bool {
        !self.blocked.is_empty()
    }
    pub fn denied(&self, id: &str) -> bool {
        !self.blocked.is_empty() && self.blocked.contains(&self.hash(id))
    }
}

pub(crate) fn remove(base: &Path) -> std::io::Result<()> {
    let file = base.join(FILE);
    if file.try_exists()? && Policy::read(base).is_ok() {
        fs::remove_file(file)?
    }
    Ok(())
}
