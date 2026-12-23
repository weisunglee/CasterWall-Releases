use axum::{
    extract::{Request, State},
    http::{header, Method, StatusCode},
    response::{IntoResponse, Response},
    Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use std::{
    net::{Ipv4Addr, Ipv6Addr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{net::TcpListener, sync::oneshot};
use url::Url;

pub const CLIENT: &str = "foy6kmclrw3yy3g75ae5mbwpa8kl4o";
pub const CHAT_SCOPES: &str = "user:read:follows user:read:chat user:write:chat user:read:emotes";
pub const SCOPE: &str = "user:read:follows";
const PATH: &str = "/oauth/twitch/callback";
const PORTS: [u16; 2] = [53682, 43682];
pub type Result<T> = std::result::Result<T, &'static str>;
type Reply = oneshot::Sender<Result<String>>;

struct Callback {
    host: String,
    state: String,
    reply: Mutex<Option<Reply>>,
}

pub fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| crate::locale::tr("Could not start sign-in securely."))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

async fn bind(ports: &[u16]) -> Result<(TcpListener, TcpListener)> {
    for port in ports {
        if let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).await {
            let bound = listener
                .local_addr()
                .map_err(|_| crate::locale::tr("Could not create the sign-in callback."))?
                .port();
            if let Ok(v6) = TcpListener::bind((Ipv6Addr::LOCALHOST, bound)).await {
                return Ok((listener, v6));
            }
        }
    }
    Err(crate::locale::tr(
        "Both local ports used for sign-in are unavailable. Try again later.",
    ))
}

async fn callback(State(flow): State<Arc<Callback>>, req: Request) -> Response {
    let reject = || {
        (
            StatusCode::BAD_REQUEST,
            crate::locale::tr("Invalid sign-in response. Return to CasterWall."),
        )
            .into_response()
    };
    if req.method() != Method::GET
        || req.uri().authority().is_some()
        || req.uri().path() != PATH
        || !req
            .headers()
            .get_all(header::HOST)
            .iter()
            .map(|h| h.as_bytes())
            .eq([flow.host.as_bytes()])
    {
        return reject();
    }
    let mut state = None;
    let mut code = None;
    let mut error = None;
    for (key, value) in url::form_urlencoded::parse(req.uri().query().unwrap_or("").as_bytes()) {
        let field = match key.as_ref() {
            "state" => &mut state,
            "code" => &mut code,
            "error" => &mut error,
            _ => continue,
        };
        if field.replace(value).is_some() {
            return reject();
        }
    }
    if state.as_deref() != Some(&flow.state) {
        return reject();
    }
    let result = match (code, error) {
        (Some(value), None) if !value.is_empty() => Ok(value.into_owned()),
        (None, Some(_)) => Err(crate::locale::tr(
            "Twitch authorization was canceled or denied.",
        )),
        _ => return reject(),
    };
    let Some(sender) = flow.reply.lock().unwrap().take() else {
        return reject();
    };
    let _ = sender.send(result);
    (
        [
            (header::CONNECTION, "close"),
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; frame-ancestors 'none'",
            ),
        ],
        crate::locale::tr(
            "Twitch's response was received. Close this page and return to CasterWall.",
        ),
    )
        .into_response()
}

pub struct Grant {
    pub code: String,
    pub verifier: String,
    pub redirect: String,
}

async fn authorize_with(
    ports: &[u16],
    timeout: Duration,
    open: impl FnOnce(&str) -> Result<()>,
) -> Result<Grant> {
    let (listener, v6) = bind(ports).await?;
    let port = listener
        .local_addr()
        .map_err(|_| crate::locale::tr("Could not create the sign-in callback."))?
        .port();
    let host = format!("localhost:{port}");
    let redirect = format!("http://{host}{PATH}");
    let verifier = random()?;
    let state = random()?;
    let mut url = Url::parse("https://id.twitch.tv/oauth2/authorize").unwrap();
    url.query_pairs_mut().extend_pairs([
        ("client_id", CLIENT),
        ("response_type", "code"),
        ("force_verify", "true"),
        ("scope", &requested_scopes().join(" ")),
        ("redirect_uri", &redirect),
        ("state", &state),
        ("code_challenge_method", "S256"),
        ("code_challenge", &challenge(&verifier)),
    ]);
    let (reply, receive) = oneshot::channel();
    let router = Router::new()
        .fallback(callback)
        .with_state(Arc::new(Callback {
            host,
            state,
            reply: Mutex::new(Some(reply)),
        }));
    open(url.as_str())?;
    let ipv4 = axum::serve(listener, router.clone());
    let ipv6 = axum::serve(v6, router);
    tokio::select! {
        _ = async { ipv6.await } => Err(crate::locale::tr("The sign-in callback service stopped.")),
        _ = async { ipv4.await } => Err(crate::locale::tr("The sign-in callback service stopped.")),
        result = receive => Ok(Grant {code: result.map_err(|_| crate::locale::tr("Sign-in was canceled."))??, verifier, redirect}),
        _ = tokio::time::sleep(timeout) => Err(crate::locale::tr("Sign-in timed out. Sign in again.")),
    }
}

pub async fn authorize() -> Result<Grant> {
    authorize_with(&PORTS, Duration::from_secs(180), open_browser).await
}

pub const BAN: &str = "moderator:manage:banned_users";
pub const DELETE: &str = "moderator:manage:chat_messages";
pub const MODERATED: &str = "user:read:moderated_channels";
pub const SETTINGS: &str = "moderator:manage:chat_settings";
pub const COLOR: &str = "user:manage:chat_color";

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Feature {
    Check,
    Ban,
    Delete,
    Settings,
    Color,
    Whisper,
    Action,
    Block,
    Mods,
    Vips,
    Mod,
    Vip,
    Announce,
    Shoutout,
    Suspect,
    Warn,
    Shield,
    Poll,
    Prediction,
    Commercial,
    Raid,
    Marker,
}

impl Feature {
    pub const ALL: [Self; 22] = [
        Self::Check,
        Self::Ban,
        Self::Delete,
        Self::Settings,
        Self::Color,
        Self::Whisper,
        Self::Action,
        Self::Block,
        Self::Mods,
        Self::Vips,
        Self::Mod,
        Self::Vip,
        Self::Announce,
        Self::Shoutout,
        Self::Suspect,
        Self::Warn,
        Self::Shield,
        Self::Poll,
        Self::Prediction,
        Self::Commercial,
        Self::Raid,
        Self::Marker,
    ];
    pub fn scope(self) -> &'static str {
        match self {
            Self::Check => MODERATED,
            Self::Ban => BAN,
            Self::Delete => DELETE,
            Self::Settings => SETTINGS,
            Self::Color => COLOR,
            Self::Whisper => "user:manage:whispers",
            Self::Action => "chat:edit",
            Self::Block => "user:manage:blocked_users",
            Self::Mods => "moderation:read",
            Self::Vips => "channel:read:vips",
            Self::Mod => "channel:manage:moderators",
            Self::Vip => "channel:manage:vips",
            Self::Announce => "moderator:manage:announcements",
            Self::Shoutout => "moderator:manage:shoutouts",
            Self::Suspect => "moderator:manage:suspicious_users",
            Self::Warn => "moderator:manage:warnings",
            Self::Shield => "moderator:manage:shield_mode",
            Self::Poll => "channel:manage:polls",
            Self::Prediction => "channel:manage:predictions",
            Self::Commercial => "channel:edit:commercial",
            Self::Raid => "channel:manage:raids",
            Self::Marker => "channel:manage:broadcast",
        }
    }
    pub fn available(self, scopes: &[String]) -> bool {
        let has = |scope: &str| scopes.iter().any(|s| s == scope);
        has(self.scope())
            || match self {
                Self::Mods => has(Self::Mod.scope()),
                Self::Vips => has(Self::Vip.scope()),
                Self::Marker => has("user:edit:broadcast"),
                _ => false,
            }
    }
}
pub fn requested_scopes() -> Vec<&'static str> {
    CHAT_SCOPES
        .split_whitespace()
        .chain(["chat:read"])
        .chain(
            Feature::ALL
                .into_iter()
                .filter(|feature| !matches!(feature, Feature::Mods | Feature::Vips))
                .map(Feature::scope),
        )
        .collect()
}

pub fn chat_complete(scopes: &[String]) -> bool {
    CHAT_SCOPES
        .split_whitespace()
        .all(|required| scopes.iter().any(|scope| scope == required))
}

pub fn grant_complete(scopes: &[String]) -> bool {
    chat_complete(scopes)
        && scopes.iter().any(|s| s == "chat:read")
        && Feature::ALL
            .into_iter()
            .all(|feature| feature.available(scopes))
}

pub fn verify_grant(scopes: &[String], account: &str, expected: Option<&str>) -> Result<()> {
    if expected.is_some_and(|user| user != account) {
        return Err(crate::locale::tr(
            "Authorize with the Twitch account that is currently signed in.",
        ));
    }
    if !requested_scopes()
        .iter()
        .all(|required| scopes.iter().any(|scope| scope == required))
    {
        return Err(crate::locale::tr(
            "Twitch did not grant every permission. This authorization was not saved.",
        ));
    }
    Ok(())
}

pub fn open_browser(url: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::process::{Command, Stdio};
        let success = Command::new("/usr/bin/open")
            .arg(url)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if success {
            Ok(())
        } else {
            Err(crate::locale::tr(
                "Could not open the default system browser.",
            ))
        }
    }
    #[cfg(not(target_os = "macos"))]
    webbrowser::open(url)
        .map_err(|_| crate::locale::tr("Could not open the default system browser."))
}


