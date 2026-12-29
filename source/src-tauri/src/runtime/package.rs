use crate::locale::{fmt, tr};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
};

pub const FORMAT: u32 = 3;
pub const APP: &str = env!("CARGO_PKG_VERSION");
pub const MANIFEST: &str = "plugin.json";
pub const MODULE: &str = "plugin.wasm";
pub const CATALOGS: &str = "locales";
pub const PACKAGE_LIMIT: u64 = 24 << 20;
const MANIFEST_LIMIT: u64 = 64 << 10;
const MODULE_LIMIT: u64 = 16 << 20;
const CATALOG_LIMIT: u64 = 256 << 10;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Permissions {
    pub hosts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<super::frames::Permission>,
    pub loopback: bool,
    pub secrets: bool,
    pub playlists: bool,
    pub wall: bool,
    pub account: bool,
    pub follows: bool,
    pub chat: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Toggle,
    Number,
    Text,
    Password,
    Choice,
    Channels,
    Rules,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Column {
    pub key: String,
    pub label: String,
    #[serde(flatten)]
    pub field: Field,
}
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Field {
    Channel {
        source: String,
        #[serde(default)]
        all: bool,
        #[serde(default)]
        unique: bool,
    },
    Text {
        max: usize,
    },
    Number {
        min: i64,
        max: i64,
        default: i64,
        unit: String,
    },
}
impl Column {
    fn valid(&self, settings: &[Setting]) -> bool {
        key(&self.key)
            && !self.label.is_empty()
            && plain(&self.label, 80, false)
            && match &self.field {
                Field::Channel { source, .. } => settings
                    .iter()
                    .any(|s| s.kind == Kind::Channels && s.key == *source && !s.hidden),
                Field::Text { max } => (1..=500).contains(max),
                Field::Number {
                    min,
                    max,
                    default,
                    unit,
                } => (*min..=*max).contains(default) && plain(unit, 16, false),
            }
    }
    fn accepts(&self, v: &serde_json::Value) -> bool {
        match &self.field {
            Field::Channel { all, .. } => v
                .as_str()
                .is_some_and(|s| (*all && s == "*") || crate::chat::valid_login(s)),
            Field::Text { max } => v.as_str().is_some_and(|s| plain(s, *max, false)),
            Field::Number { min, max, .. } => {
                v.as_i64().is_some_and(|n| (*min..=*max).contains(&n))
            }
        }
    }
}
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<Column>,
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub default: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Choice>,
    #[serde(
        default,
        deserialize_with = "optional_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub presentation: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

impl Setting {
    pub fn local(&self) -> bool {
        self.local || self.kind == Kind::Password
    }

    fn limit(&self) -> usize {
        self.max.map_or(200, |max| max.clamp(0, 2000) as usize)
    }

    fn check(&self) -> bool {
        let named = key(&self.key)
            && !self.label.is_empty()
            && plain(&self.label, 80, false)
            && plain(&self.hint, 160, false)
            && (self.unit.is_empty() || self.kind == Kind::Number && plain(&self.unit, 16, false));
        let shaped = match self.kind {
            Kind::Channels | Kind::Rules => {
                self.options.is_empty()
                    && self.min.is_none()
                    && self.default == serde_json::json!([])
                    && if self.kind == Kind::Channels {
                        matches!(self.max, Some(1..=64))
                    } else {
                        matches!(self.max, Some(1..=100))
                            && (1..=6).contains(&self.columns.len())
                            && self
                                .columns
                                .iter()
                                .enumerate()
                                .all(|(i, c)| !self.columns[..i].iter().any(|o| o.key == c.key))
                    }
            }
            Kind::Toggle => self.min.is_none() && self.max.is_none() && self.options.is_empty(),
            Kind::Number => {
                self.options.is_empty()
                    && matches!((self.min, self.max), (Some(min), Some(max)) if min <= max)
            }
            Kind::Text | Kind::Password => {
                self.options.is_empty()
                    && self.min.is_none()
                    && self.max.is_none_or(|max| (1..=2000).contains(&max))
            }
            Kind::Choice => {
                self.min.is_none()
                    && self.max.is_none()
                    && (1..=32).contains(&self.options.len())
                    && self.options.iter().enumerate().all(|(index, option)| {
                        plain(&option.value, 64, false)
                            && !option.label.is_empty()
                            && plain(&option.label, 80, false)
                            && !self.options[..index]
                                .iter()
                                .any(|other| other.value == option.value)
                    })
            }
        };
        let presentation = self
            .presentation
            .as_deref()
            .is_none_or(|style| self.kind == Kind::Choice && style == "segmented");
        (self.kind == Kind::Rules || self.columns.is_empty())
            && named
            && shaped
            && presentation
            && self.accepts(&self.default)
    }

    pub fn accepts(&self, value: &serde_json::Value) -> bool {
        match self.kind {
            Kind::Channels => value.as_array().is_some_and(|a| {
                a.len() <= self.limit()
                    && a.iter().enumerate().all(|(i, v)| {
                        v.as_str().is_some_and(crate::chat::valid_login) && !a[..i].contains(v)
                    })
            }),
            Kind::Rules => value.as_array().is_some_and(|a| {
                a.len() <= self.limit()
                    && a.iter().all(|v| {
                        v.as_object().is_some_and(|o| {
                            o.len() == self.columns.len()
                                && self.columns.iter().all(|c| c.accepts(&v[&c.key]))
                        })
                    })
            }),
            Kind::Toggle => value.is_boolean(),
            Kind::Number => value.as_i64().is_some_and(|number| {
                self.min.is_some_and(|min| number >= min)
                    && self.max.is_some_and(|max| number <= max)
            }),
            Kind::Text | Kind::Password => value
                .as_str()
                .is_some_and(|text| plain(text, self.limit(), false)),
            Kind::Choice => value
                .as_str()
                .is_some_and(|text| self.options.iter().any(|option| option.value == text)),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HelpLink {
    pub label: String,
    pub url: String,
}

impl HelpLink {
    pub fn destination(&self) -> Option<url::Url> {
        let url = url::Url::parse(&self.url).ok()?;
        (self.url.starts_with("https://")
            && self.url.len() <= 1024
            && plain(&self.url, 1024, false)
            && !self
                .url
                .contains(|letter: char| letter.is_whitespace() || letter == '\\')
            && url.scheme() == "https"
            && matches!(url.host(), Some(url::Host::Domain(domain)) if pattern(domain) && !domain.ends_with(".localhost"))
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none())
        .then_some(url)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Help {
    pub steps: Vec<String>,
    #[serde(default)]
    pub links: Vec<HelpLink>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub id: String,
    pub name: String,
    #[serde(
        default,
        deserialize_with = "optional_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub author: Option<String>,
    pub version: String,
    #[serde(
        default,
        deserialize_with = "optional_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub requires: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub notice: String,
    #[serde(default)]
    pub privacy: String,
    #[serde(default)]
    pub permissions: Permissions,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<Setting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<Help>,
}

#[derive(Debug, PartialEq)]
pub enum Fault {
    Size,
    Archive,
    Entry(String),
    Missing(&'static str),
    Manifest,
    Format,
    Requires(String),
    Id,
    Text,
    Version,
    Hosts,
    Settings,
    Module,
}

impl Fault {
    pub fn message(&self) -> String {
        match self {
            Self::Size => tr("The plugin file is too large.").into(),
            Self::Archive => tr("The file is not a CasterWall plugin.").into(),
            Self::Entry(name) => fmt(
                "The plugin file has an entry that is not allowed: {}",
                &[name],
            ),
            Self::Missing(name) => fmt("The plugin file has no {}.", &[name]),
            Self::Manifest => tr("The plugin description cannot be read.").into(),
            Self::Format => tr("This plugin needs a newer version of CasterWall. Update CasterWall under Settings → About, then add the plugin again.").into(),
            Self::Requires(needed) => fmt(
                "This plugin needs CasterWall {} or later, and this is CasterWall {}. Update CasterWall under Settings → About, then add the plugin again.",
                &[needed, &APP],
            ),
            Self::Id => tr("The plugin identifier is not valid.").into(),
            Self::Text => tr("The plugin name, author, description or notice is not valid.").into(),
            Self::Version => tr("The plugin version is not valid.").into(),
            Self::Hosts => tr("The plugin lists a host that is not valid.").into(),
            Self::Settings => tr("The plugin describes a setting that is not valid.").into(),
            Self::Module => tr("The plugin program is not a WebAssembly module.").into(),
        }
    }
}

pub fn identifier(id: &str) -> bool {
    let mut bytes = id.bytes();
    (2..=32).contains(&id.len())
        && bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !id.ends_with('-')
}

fn label(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && label
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !label.starts_with('-')
        && !label.ends_with('-')
}

pub(super) fn pattern(host: &str) -> bool {
    let name = host.strip_prefix("*.").unwrap_or(host);
    let labels: Vec<&str> = name.split('.').collect();
    host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|part| label(part))
        && labels
            .last()
            .is_some_and(|last| last.bytes().any(|byte| byte.is_ascii_lowercase()))
}

pub fn key(text: &str) -> bool {
    let mut bytes = text.bytes();
    (1..=32).contains(&text.len())
        && bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

pub fn plain(text: &str, limit: usize, lines: bool) -> bool {
    text.chars().count() <= limit
        && text.chars().all(|letter| {
            !matches!(letter, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
                && (!letter.is_control() || (lines && letter == '\n'))
        })
}

pub fn release(text: &str) -> Vec<u32> {
    text.split('.')
        .filter_map(|part| part.parse().ok())
        .collect()
}

pub(super) fn version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            (1..=6).contains(&part.len())
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'))
        })
}

fn optional_string<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    String::deserialize(input).map(Some)
}

pub fn outdated(needed: &str, app: &str) -> bool {
    release(needed) > release(app)
}

#[derive(Deserialize)]
struct Header {
    format: u32,
    #[serde(default)]
    requires: Option<String>,
}

impl Manifest {
    pub fn parse(json: &[u8]) -> Result<Self, Fault> {
        let header: Header = serde_json::from_slice(json).map_err(|_| Fault::Manifest)?;
        if !(1..=FORMAT).contains(&header.format) {
            return Err(Fault::Format);
        }
        let manifest: Self = serde_json::from_slice(json).map_err(|_| Fault::Manifest)?;
        manifest.check()?;
        Ok(manifest)
    }

    pub fn admit(json: &[u8], app: &str) -> Result<Self, Fault> {
        let header: Header = serde_json::from_slice(json).map_err(|_| Fault::Manifest)?;
        match header.requires {
            Some(needed) if version(&needed) && outdated(&needed, app) => {
                Err(Fault::Requires(needed))
            }
            _ => Self::parse(json),
        }
    }

    pub fn unmet(&self, app: &str) -> Option<&str> {
        self.requires
            .as_deref()
            .filter(|needed| outdated(needed, app))
    }

    fn check(&self) -> Result<(), Fault> {
        if !identifier(&self.id) {
            return Err(Fault::Id);
        }
        if self.name.trim().is_empty()
            || self.name != self.name.trim()
            || !plain(&self.name, 48, false)
            || self.author.as_ref().is_some_and(|name| {
                name.is_empty()
                    || name.trim() != name
                    || !plain(name, 64, false)
                    || name.contains(['\u{061c}', '\u{2028}', '\u{2029}', '\u{2060}'])
            })
            || !plain(&self.description, 280, false)
            || !plain(&self.notice, 2000, true)
            || !plain(&self.privacy, 2000, true)
        {
            return Err(Fault::Text);
        }
        if !version(&self.version)
            || self
                .requires
                .as_deref()
                .is_some_and(|needed| !version(needed))
        {
            return Err(Fault::Version);
        }
        if (self.format == 1) != self.requires.is_none() {
            return Err(Fault::Manifest);
        }
        if self.help.as_ref().is_some_and(|help| {
            self.format < 3
                || help.steps.is_empty()
                || help.steps.len() > 6
                || help
                    .steps
                    .iter()
                    .any(|step| step.trim().is_empty() || !plain(step, 200, false))
                || help.links.len() > 3
                || help.links.iter().any(|link| {
                    link.label.trim().is_empty()
                        || !plain(&link.label, 64, false)
                        || link.destination().is_none()
                })
        }) {
            return Err(Fault::Settings);
        }
        if self
            .permissions
            .frame
            .as_ref()
            .is_some_and(|f| self.format < 2 || self.privacy.trim().is_empty() || !f.valid())
        {
            return Err(Fault::Hosts);
        }
        let hosts = &self.permissions.hosts;
        if hosts.len() > 16
            || !hosts.iter().all(|host| pattern(host))
            || hosts
                .iter()
                .enumerate()
                .any(|(index, host)| hosts[..index].contains(host))
        {
            return Err(Fault::Hosts);
        }
        let settings = &self.settings;
        if settings.len() > 32
            || !settings
                .iter()
                .all(|s| s.check() && s.columns.iter().all(|c| c.valid(settings)))
            || settings.iter().enumerate().any(|(index, setting)| {
                settings[..index]
                    .iter()
                    .any(|other| other.key == setting.key)
            })
        {
            return Err(Fault::Settings);
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct PermissionLine {
    pub id: &'static str,
    pub text: String,
}
impl Permissions {
    fn covers(&self, host: &str) -> bool {
        self.hosts
            .iter()
            .any(|known| match known.strip_prefix("*.") {
                Some(parent) => host
                    .strip_suffix(parent)
                    .is_some_and(|rest| rest.ends_with('.') && rest.len() > 1),
                None => host == known,
            })
    }

    pub(super) fn additions(&self, old: &Self) -> Self {
        Self {
            frame: self.frame.clone().filter(|_| self.frame != old.frame),
            hosts: self
                .hosts
                .iter()
                .filter(|host| !old.covers(host))
                .cloned()
                .collect(),
            loopback: self.loopback && !old.loopback,
            secrets: self.secrets && !old.secrets,
            playlists: self.playlists && !old.playlists,
            wall: self.wall && !old.wall,
            account: self.account && !old.account,
            follows: self.follows && !old.follows,
            chat: self.chat && !old.chat,
        }
    }

    pub fn allows(&self, url: &url::Url) -> bool {
        if !url.username().is_empty() || url.password().is_some() {
            return false;
        }
        let local = matches!(
            url.host(),
            Some(url::Host::Ipv4(address)) if address.is_loopback()
        ) || matches!(
            url.host(),
            Some(url::Host::Ipv6(address)) if address.is_loopback()
        ) || url.host_str() == Some("localhost");
        match url.scheme() {
            "http" | "ws" => local && self.loopback,
            "https" | "wss" if local => self.loopback,
            "https" | "wss" => {
                url.port().is_none() && url.host_str().is_some_and(|host| self.covers(host))
            }
            _ => false,
        }
    }

    pub fn summary(&self) -> Vec<PermissionLine> {
        let mut lines = Vec::new();
        if let Some(f) = &self.frame {
            let links = f
                .links
                .iter()
                .map(|r| r.host.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
                .join(", ");
            let mut text = fmt("Receives video IDs and times when you paste, drop or click supported links from {}. Shows https://{}{} in slots and runs its player scripts at {} and {} in an isolated view. Nested frames can use the player host. Mac can ask to open a declared video link in your browser. Windows uses private profiles and may check addresses with SmartScreen.", &[&links,&f.host,&f.path,&f.sdk,&f.loader]);
            if f.controls_volume() {
                text.push(' ');
                text.push_str(tr("Mute all can change the player’s volume."));
            }
            if f.adapter.autoplay.is_some() {
                text.push(' ');
                text.push_str(tr("Visible players can start playback automatically."));
            }
            lines.push(PermissionLine { id: "frame", text });
        }
        if !self.hosts.is_empty() {
            lines.push(PermissionLine {
                id: "hosts",
                text: fmt("Connects to {}", &[&self.hosts.join(", ")]),
            });
        }
        if self.loopback {
            lines.push(PermissionLine {
                id: "loopback",
                text: tr("Connects to programs on this computer").into(),
            });
        }
        if self.secrets {
            lines.push(PermissionLine {
                id: "secrets",
                text: tr("Stores credentials in the system credential store").into(),
            });
        }
        if self.playlists {
            lines.push(PermissionLine {
                id: "playlists",
                text: tr("Changes the playlists of the built-in player").into(),
            });
        }
        if self.wall {
            lines.push(PermissionLine{id:"wall",text:tr("Reads and controls the stream wall, including playback of manual channels in the background during patrol").into()});
        }
        if self.follows {
            lines.push(PermissionLine {
                id: "follows",
                text: tr("Receives updates when followed channels go live or offline.").into(),
            });
        }
        if self.chat {
            lines.push(PermissionLine {
                id: "chat",
                text: tr(
                    "Reads open chat rooms and sends messages from your account to any channel.",
                )
                .into(),
            });
        }
        if self.account {
            lines.push(PermissionLine {
                id: "account",
                text: tr("Sees which Twitch account is signed in").into(),
            });
        }
        if lines.is_empty() {
            lines.push(PermissionLine {
                id: "none",
                text: tr("Asks for no permissions").into(),
            });
        }
        lines
    }
}

#[derive(Debug)]
pub struct Package {
    pub sha256: String,
    pub manifest: Manifest,
    pub module: Vec<u8>,
    pub catalogs: BTreeMap<String, Vec<u8>>,
}

fn catalog(name: &str) -> Option<&str> {
    let tag = name
        .strip_prefix(CATALOGS)?
        .strip_prefix('/')?
        .strip_suffix(".json")?;
    crate::locale::Locale::parse(tag).map(|_| tag)
}

pub fn dictionary(json: &[u8]) -> Option<BTreeMap<String, String>> {
    serde_json::from_slice(json).ok()
}

pub(super) fn checksum(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl Package {
    pub fn read(bytes: &[u8]) -> Result<Self, Fault> {
        Self::open(bytes, APP)
    }

    pub fn open(bytes: &[u8], app: &str) -> Result<Self, Fault> {
        if bytes.len() as u64 > PACKAGE_LIMIT {
            return Err(Fault::Size);
        }
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| Fault::Archive)?;
        let mut manifest = None;
        let mut module = None;
        let mut catalogs = BTreeMap::new();
        if archive.len() > 2 + 8 {
            return Err(Fault::Archive);
        }
        for index in 0..archive.len() {
            let mut file = archive.by_index(index).map_err(|_| Fault::Archive)?;
            let name = file.name().map_err(|_| Fault::Archive)?.into_owned();
            let limit = match name.as_str() {
                MANIFEST => MANIFEST_LIMIT,
                MODULE => MODULE_LIMIT,
                other if catalog(other).is_some() => CATALOG_LIMIT,
                _ => return Err(Fault::Entry(name.chars().take(80).collect())),
            };
            if !file.is_file() || file.size() > limit {
                return Err(Fault::Entry(name));
            }
            let mut data = Vec::new();
            (&mut file)
                .take(limit + 1)
                .read_to_end(&mut data)
                .map_err(|_| Fault::Archive)?;
            if data.len() as u64 > limit {
                return Err(Fault::Entry(name));
            }
            let repeated = match name.as_str() {
                MANIFEST => manifest.replace(data).is_some(),
                MODULE => module.replace(data).is_some(),
                other => {
                    if dictionary(&data).is_none() {
                        return Err(Fault::Entry(name));
                    }
                    let tag = catalog(other).unwrap_or_default().to_owned();
                    catalogs.insert(tag, data).is_some()
                }
            };
            if repeated {
                return Err(Fault::Entry(name));
            }
        }
        let manifest = Manifest::admit(&manifest.ok_or(Fault::Missing(MANIFEST))?, app)?;
        let module = module.ok_or(Fault::Missing(MODULE))?;
        if !module.starts_with(b"\0asm") {
            return Err(Fault::Module);
        }
        Ok(Self {
            sha256: checksum(bytes),
            manifest,
            module,
            catalogs,
        })
    }
}


