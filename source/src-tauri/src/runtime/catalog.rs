use super::{
    package::{self, Package},
    store, tr, Bridge, Permissions, Runtime,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, Instant},
};

const INDEX: &str =
    "https://raw.githubusercontent.com/weisunglee/CasterWall-Plugins/main/plugins-v2.json";
const LIMIT: u64 = 256 << 10;

pub(crate) const SEQUENCE_FILE: &str = "plugin-catalog-v2-sequence.json";
const MAX_AGE: i64 = 90 * 24 * 60 * 60;

fn fresh(issued: i64, now: i64) -> bool {
    (now - MAX_AGE..=now + 300).contains(&issued)
}

#[derive(Deserialize)]
struct Index {
    sequence: u64,
    issued: i64,
    schema: u32,
    plugins: Vec<Offer>,
}

#[derive(Clone, Deserialize)]
struct Text {
    en: String,
    #[serde(rename = "zh-TW")]
    zh: String,
}

impl Text {
    fn local(&self) -> &str {
        if crate::locale::current().tag() == "zh-TW" {
            &self.zh
        } else {
            &self.en
        }
    }

    fn valid(&self, limit: usize) -> bool {
        [&self.en, &self.zh]
            .iter()
            .all(|s| !s.trim().is_empty() && package::plain(s, limit, false))
    }
}

#[derive(Clone, Deserialize)]
pub(super) struct Offer {
    id: String,
    version: String,
    requires: String,
    url: String,
    size: u64,
    sha256: String,
    name: Text,
    summary: Text,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Failure {
    Network,
    Signature,
    Index,
    Replayed,
    Stale,
    Storage,
    Integrity,
    Invalid,
    Changed,
    Write,
}

impl Failure {
    fn code(self) -> &'static str {
        match self {
            Self::Replayed => "catalog_replayed",
            Self::Stale => "catalog_stale",
            Self::Storage => "catalog_sequence_unavailable",
            Self::Network => "catalog_request_failed",
            Self::Signature => "catalog_signature_invalid",
            Self::Index => "catalog_index_invalid",
            Self::Integrity => "catalog_checksum_failed",
            Self::Invalid => "catalog_package_invalid",
            Self::Changed => "catalog_version_changed",
            Self::Write => "catalog_install_failed",
        }
    }

    fn log(self) {
        if let Some(log) = crate::app_log::active() {
            log.event(crate::app_log::Level::Warn, "plugin", self.code(), None);
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::Network => tr("Plugin download failed. Check your connection and try again."),
            Self::Integrity => tr("The plugin size or SHA-256 does not match."),
            Self::Changed => tr("The installed plugin changed. Try again."),
            Self::Write => tr("Could not add the plugin. Check the folder and write permissions."),
            _ => tr("The plugin package is invalid or does not match the catalog."),
        }
    }
}

type Result<T> = std::result::Result<T, Failure>;

impl Offer {
    fn valid(&self, base: &str) -> bool {
        let name = format!("{}-{}", self.id, self.version);
        package::identifier(&self.id)
            && package::version(&self.version)
            && package::version(&self.requires)
            && self.url == format!("{base}/download/plugin-{name}/{name}.cwplugin")
            && (1..=package::PACKAGE_LIMIT).contains(&self.size)
            && self.sha256.len() == 64
            && self
                .sha256
                .bytes()
                .all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
            && self.name.valid(48)
            && self.summary.valid(280)
    }

    fn eligible(&self, installed: Option<&str>, app: &str) -> bool {
        !package::outdated(&self.requires, app)
            && installed.is_none_or(|old| package::outdated(&self.version, old))
    }

    fn verify(&self, bytes: &[u8]) -> Result<Package> {
        if bytes.len() as u64 != self.size || package::checksum(bytes) != self.sha256 {
            return Err(Failure::Integrity);
        }
        let package = Package::read(bytes).map_err(|_| Failure::Invalid)?;
        let manifest = &package.manifest;
        if manifest.id != self.id
            || manifest.version != self.version
            || manifest.requires.as_ref() != Some(&self.requires)
        {
            return Err(Failure::Invalid);
        }
        Ok(package)
    }

    pub(super) async fn download(self) -> Result<Package> {
        let client = crate::updates::download_client(true).map_err(|_| Failure::Network)?;
        let bytes = fetch(&client, &self.url, self.size, 120).await?;
        tokio::task::spawn_blocking(move || self.verify(&bytes))
            .await
            .map_err(|_| Failure::Invalid)?
    }
}

fn parse(bytes: &[u8]) -> Result<Index> {
    parse_for(bytes, crate::updates::PLUGIN_RELEASES)
}

fn parse_for(bytes: &[u8], base: &str) -> Result<Index> {
    let index: Index = serde_json::from_slice(bytes).map_err(|_| Failure::Index)?;
    let mut ids = BTreeSet::new();
    if index.schema != 1
        || index.sequence == 0
        || !index
            .plugins
            .iter()
            .all(|p| p.valid(base) && ids.insert(&p.id))
    {
        return Err(Failure::Index);
    }
    Ok(index)
}

fn decode(input: &[u8]) -> Result<String> {
    String::from_utf8(STANDARD.decode(input).map_err(|_| Failure::Signature)?)
        .map_err(|_| Failure::Signature)
}

fn embedded_key() -> Result<PublicKey> {
    let config: Value = serde_json::from_str(include_str!("../../tauri.conf.json"))
        .map_err(|_| Failure::Signature)?;
    let key = config["plugins"]["updater"]["pubkey"]
        .as_str()
        .ok_or(Failure::Signature)?;
    PublicKey::decode(&decode(key.as_bytes())?).map_err(|_| Failure::Signature)
}

const CATALOG: &str = "plugins-v2.json";

fn context(comment: &str, file: &str) -> bool {
    comment
        .split('\t')
        .filter_map(|part| part.strip_prefix("file:"))
        .eq([file])
}

fn authenticate(bytes: &[u8], signature: &[u8], public: &PublicKey, file: &str) -> Result<()> {
    let signed =
        Signature::decode(&decode(signature.trim_ascii())?).map_err(|_| Failure::Signature)?;
    public
        .verify(bytes, &signed, false)
        .map_err(|_| Failure::Signature)?;
    if !context(signed.trusted_comment(), file) {
        return Err(Failure::Signature);
    }
    Ok(())
}

fn verified(bytes: &[u8], signature: &[u8]) -> Result<Index> {
    if bytes.len() as u64 > LIMIT || signature.len() > 4096 {
        return Err(Failure::Index);
    }
    authenticate(bytes, signature, &embedded_key()?, CATALOG)?;
    parse(bytes)
}

fn remember(base: &Path, index: &Index, floor: u64, now: i64) -> Result<()> {
    if !fresh(index.issued, now) {
        return Err(Failure::Stale);
    }
    let file = base.join(SEQUENCE_FILE);
    let saved = match file.symlink_metadata() {
        Ok(_) => crate::settings::read::<u64>(&file).ok_or(Failure::Storage)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(_) => return Err(Failure::Storage),
    };
    if index.sequence < floor.max(saved) {
        return Err(Failure::Replayed);
    }
    if index.sequence > saved {
        crate::settings::write(&file, &index.sequence).map_err(|_| Failure::Storage)?;
    }
    Ok(())
}

async fn fetch(client: &reqwest::Client, url: &str, limit: u64, seconds: u64) -> Result<Vec<u8>> {
    let mut response = client
        .get(url)
        .timeout(Duration::from_secs(seconds))
        .send()
        .await
        .map_err(|_| Failure::Network)?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(Failure::Network);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Network)? {
        if bytes.len() as u64 + chunk.len() as u64 > limit {
            return Err(Failure::Integrity);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn read(client: &reqwest::Client, url: &str) -> Result<Index> {
    let index_error = |error| {
        if error == Failure::Integrity {
            Failure::Index
        } else {
            error
        }
    };
    let bytes = fetch(client, url, LIMIT, 15).await.map_err(index_error)?;
    let signature = fetch(client, &format!("{url}.sig"), 4096, 15)
        .await
        .map_err(index_error)?;
    verified(&bytes, &signature)
}

#[derive(Default)]
pub(super) struct Catalog {
    sequence: u64,
    issued: i64,
    offers: Vec<Offer>,
    checking: bool,
    next: Option<Instant>,
    failures: u32,
    active: Option<String>,
    results: std::collections::BTreeMap<String, Result<()>>,
}

impl Catalog {
    fn checked(&mut self, result: Result<Index>) {
        self.checking = false;
        let delay = match result {
            Ok(index) => {
                self.sequence = index.sequence;
                self.issued = index.issued;
                self.offers = index.plugins;
                if let Some(log) = crate::app_log::active() {
                    log.event(
                        crate::app_log::Level::Info,
                        "plugin",
                        "catalog_checked",
                        Some(("sequence", index.sequence)),
                    );
                }
                self.failures = 0;
                300
            }
            Err(error) => {
                error.log();
                self.failures = (self.failures + 1).min(6);
                30 << (self.failures - 1)
            }
        };
        self.next = Some(Instant::now() + Duration::from_secs(delay));
    }

    fn current(&self) -> &[Offer] {
        if fresh(self.issued, chrono::Utc::now().timestamp()) {
            &self.offers
        } else {
            &[]
        }
    }

    pub(super) fn permits(&self, package: &Package) -> bool {
        self.current().iter().any(|offer| {
            offer.id == package.manifest.id
                && offer.version == package.manifest.version
                && offer.sha256 == package.sha256
        })
    }

    pub(super) fn downloading(&self) -> bool {
        self.active.is_some()
    }

    pub(super) fn clear_result(&mut self, id: &str) {
        self.results.remove(id);
    }

    pub(super) fn begin(&mut self, id: &str, version: &str, old: Option<&str>) -> Option<Offer> {
        if self.active.is_some() {
            return None;
        }
        let offer = self
            .current()
            .iter()
            .find(|p| p.id == id && p.version == version && p.eligible(old, package::APP))?
            .clone();
        if let Some(log) = crate::app_log::active() {
            log.fields(
                crate::app_log::Level::Info,
                "plugin",
                "plugin_download_started",
                json!({"plugin":id,"from":old,"to":version}),
            );
        }
        self.active = Some(id.to_owned());
        self.results.remove(id);
        Some(offer)
    }

    pub(super) fn finish(&mut self, runtime: &Runtime, id: String, result: Option<Result<()>>) {
        self.active = None;
        if let Some(result) = result {
            if let Err(error) = result {
                if let Some(log) = crate::app_log::active() {
                    log.fields(
                        crate::app_log::Level::Warn,
                        "plugin",
                        error.code(),
                        json!({"plugin":id}),
                    );
                }
                runtime.journal.event(&id, error.code(), error.message());
            }
            self.results.insert(id, result);
        }
    }

    pub(super) fn describe(&self, detail: &mut Value) {
        let mut available = Vec::new();
        let items = detail["items"].as_array_mut().unwrap();
        for offer in self.current() {
            let item = items.iter_mut().find(|i| i["id"] == offer.id);
            if !offer.eligible(
                item.as_deref().and_then(|i| i["version"].as_str()),
                package::APP,
            ) {
                continue;
            }
            let entry = match item {
                Some(i) => i,
                None => {
                    available.push(json!({"id":offer.id,"name":offer.name.local(),"summary":offer.summary.local()}));
                    available.last_mut().unwrap()
                }
            };
            entry["offer"] = json!(offer.version);
        }
        for entry in items.iter_mut().chain(&mut available) {
            let Some(id) = entry["id"].as_str() else {
                continue;
            };
            if self.active.as_deref() == Some(id) {
                entry["progress"] = json!(tr("Downloading and verifying…"));
            } else if let Some(result) = self.results.get(id) {
                match result {
                    Ok(()) if entry.get("version").is_some() => {
                        entry["progress"] = json!(tr("Updated."))
                    }
                    Err(error) => entry["downloadError"] = json!(error.message()),
                    _ => {}
                }
            }
        }
        detail["available"] = json!(available);
        detail["downloading"] = json!(self.active.is_some());
    }
}

pub(super) fn check(bridge: &Bridge, runtime: &'static Runtime) {
    let mut state = runtime.catalog.lock().unwrap();
    if state.checking || state.next.is_some_and(|next| Instant::now() < next) {
        return;
    }
    state.checking = true;
    let floor = state.sequence;
    let ui = bridge.clone();
    tauri::async_runtime::spawn(async move {
        let result = match reqwest::Client::builder()
            .https_only(true)
            .user_agent("CasterWall")
            .redirect(reqwest::redirect::Policy::none())
            .build()
        {
            Ok(client) => read(&client, INDEX).await,
            Err(_) => Err(Failure::Network),
        };
        let result = result.and_then(|index| {
            remember(&runtime.base, &index, floor, chrono::Utc::now().timestamp())?;
            Ok(index)
        });
        let success = result.is_ok();
        runtime.catalog.lock().unwrap().checked(result);
        if success {
            let mut detail = super::detail(&ui, runtime, None);
            detail["refresh"] = true.into();
            super::show(&ui, &detail);
        }
    });
}

pub(super) fn replace(
    base: &std::path::Path,
    loaded: &[super::Loaded],
    package: &Package,
    expected: &str,
    approved: Option<&Permissions>,
) -> Result<Option<Permissions>> {
    let installed = store::list(base)
        .into_iter()
        .find(|i| i.manifest.id == package.manifest.id && i.manifest.version == expected)
        .ok_or(Failure::Changed)?;
    if !super::age(package, expected).is_gt() {
        return Err(Failure::Changed);
    }
    let additions = package
        .manifest
        .permissions
        .additions(&installed.manifest.permissions);
    if let Some(approved) = approved {
        if approved != &additions {
            return Err(Failure::Changed);
        }
    } else if additions != Permissions::default() {
        return Ok(Some(additions));
    }
    store::install_enabled(base, package, installed.enabled).map_err(|_| Failure::Write)?;
    super::mark_replaced(loaded, package);
    if let Some(log) = crate::app_log::active() {
        log.fields(
            crate::app_log::Level::Info,
            "plugin",
            "plugin_updated",
            json!({"plugin":package.manifest.id,"from":expected,"to":package.manifest.version}),
        );
    }
    Ok(None)
}


