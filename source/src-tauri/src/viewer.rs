use axum::{
    body::Body,
    extract::{Request, State},
    http::{header, Method, Response, StatusCode},
    Router,
};
use sha2::{Digest, Sha256};
use std::{io, net::Ipv4Addr, path::PathBuf};
use tokio::net::TcpListener;


use crate::fonts;
use crate::{emfont, font_cache::Cache};
pub(crate) const FONT_HASH: [u8; 32] = [
    0x9d, 0x5b, 0xf4, 0x93, 0x2d, 0x31, 0xfe, 0x94, 0xc1, 0x8c, 0xd8, 0xcf, 0xdd, 0xc9, 0x8b, 0xc1,
    0xb1, 0x4c, 0xe1, 0x0f, 0x4e, 0x35, 0x4c, 0x68, 0x21, 0x79, 0xdb, 0x29, 0x0a, 0x99, 0xc8, 0x25,
];

#[derive(Clone)]
struct Assets {
    host: String,
    settings: PathBuf,
    cache: Cache,
    hub: std::sync::Arc<crate::playback::Hub>,
}

static FONT_DOWNLOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);
static GOOGLE_FILES: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, Vec<String>>>,
> = std::sync::LazyLock::new(Default::default);



async fn download(url: &str, limit: usize) -> Option<Vec<u8>> {
    let _permit = FONT_DOWNLOADS.acquire().await.ok()?;
    static CLIENT: std::sync::LazyLock<Option<reqwest::Client>> = std::sync::LazyLock::new(|| {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .ok()
    });
    let mut request = CLIENT.as_ref()?.get(url);
    if url.starts_with("https://fonts.googleapis.com/") {
        request=request.header(header::USER_AGENT,"Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36");
    }
    let mut response = request.send().await.ok()?.error_for_status().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > limit {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

pub(crate) static CACHE_WRITES_BLOCKED: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

pub(crate) fn block_cache_writes(blocked: bool) {
    *CACHE_WRITES_BLOCKED.lock().unwrap() = blocked;
}

fn should_refresh(id: &str) -> bool {
    use std::{
        collections::HashMap,
        sync::{LazyLock, Mutex},
        time::Instant,
    };
    static ATTEMPTS: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Default::default);
    let mut attempts = ATTEMPTS.lock().unwrap();
    if attempts
        .get(id)
        .is_some_and(|last| last.elapsed().as_secs() < 60)
    {
        return false;
    }
    attempts.insert(id.to_owned(), Instant::now());
    true
}

async fn cached_asset(
    store: &Cache,
    cache: PathBuf,
    url: &str,
    limit: usize,
    valid: impl Fn(&[u8]) -> bool,
    refresh: bool,
) -> Option<Vec<u8>> {
    let old = store
        .read(cache.clone(), limit as u64)
        .await
        .filter(|bytes| bytes.len() <= limit && valid(bytes));
    if !refresh && old.is_some() {
        store.touch(cache);
        return old;
    }
    let Some(bytes) = download(url, limit).await.filter(|bytes| valid(bytes)) else {
        return old;
    };
    store.update(Some(cache), Some(bytes)).await
}



const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; media-src 'self' blob:; worker-src blob:; font-src 'self'; img-src 'self' https://clips-media-assets.twitch.tv https://clips-media-assets2.twitch.tv https://d3aqoihi2n8ty8.cloudfront.net https://static-cdn.jtvnw.net https://cdn.betterttv.net https://cdn.7tv.app https://7tv.app/favicon.svg https://cdn.frankerfacez.com https://www.frankerfacez.com/static/images/favicon-32.png https://*.giphy.com; frame-src https://player.twitch.tv https://www.twitch.tv/embed/; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

#[cfg(all(dev, not(test)))]
const VITE: &str = "localhost:1420";

#[cfg(any(dev, test))]
fn forwards_to_vite(request: &Request) -> bool {
    let path = request.uri().path();
    request.method() == Method::GET
        && !path.starts_with("/fonts/")
        && (path != "/app-icon.png"
            || request
                .uri()
                .query()
                .is_some_and(|query| query.split('&').any(|part| part == "import")))
}

#[cfg(all(dev, not(test)))]
fn vite(request: &Request) -> Option<reqwest::RequestBuilder> {
    if !forwards_to_vite(request) {
        return None;
    }
    let target = request.uri().path_and_query()?.as_str();
    let mut upstream = reqwest::Client::new().get(format!("http://{VITE}{target}"));
    for name in [
        header::ACCEPT,
        header::HeaderName::from_static("sec-fetch-dest"),
    ] {
        if let Some(value) = request.headers().get(&name) {
            upstream = upstream.header(name, value);
        }
    }
    Some(upstream)
}

#[cfg(all(dev, not(test)))]
async fn develop(
    upstream: reqwest::RequestBuilder,
    settings: &std::path::Path,
) -> Option<Response<Body>> {
    let response = match upstream.send().await {
        Ok(found) => {
            let status = found.status();
            let mime = found.headers().get(header::CONTENT_TYPE).cloned();
            let mut response = Response::builder().status(status);
            if let Some(mime) = mime.clone() {
                response = response.header(header::CONTENT_TYPE, mime);
            }
            let html = mime
                .as_ref()
                .is_some_and(|mime| mime.as_bytes().starts_with(b"text/html"));
            let bytes = found.bytes().await.ok()?;
            response.body(if html {
                Body::from(app_page(&bytes, settings))
            } else {
                Body::from(bytes)
            })
        }
        Err(_) => Response::builder()
            .status(StatusCode::BAD_GATEWAY)
            .body(Body::empty()),
    };
    let mut response = response.ok()?;
    let policy = CSP
        .replace("style-src 'self'", "style-src 'self' 'unsafe-inline'")
        .replace(
            "connect-src 'self'",
            &format!("connect-src 'self' ws://{VITE}"),
        );
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, policy.parse().ok()?);
    headers.insert(header::CACHE_CONTROL, "no-store".parse().ok()?);
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().ok()?);
    Some(response)
}

pub struct Server {
    host: String,
    task: tauri::async_runtime::JoinHandle<io::Result<()>>,
}

impl Server {
    pub async fn start(
        cache: PathBuf,
        settings: PathBuf,
        hub: std::sync::Arc<crate::playback::Hub>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let host = listener.local_addr()?.to_string();
        let cache = Cache::new(cache);
        let startup = cache.clone();
        tokio::spawn(async move {
            startup.update(None, None).await;
        });
        let app = Router::new().fallback(serve_asset).with_state(Assets {
            host: host.clone(),
            settings,
            cache,
            hub,
        });
        let task = tauri::async_runtime::spawn(async move { axum::serve(listener, app).await });
        Ok(Self { host, task })
    }

    pub fn url(&self) -> String {
        format!("http://{}/", self.host)
    }

    pub fn stop(&self) {
        self.task.abort();
    }
}

fn app_page(html: &[u8], settings: &std::path::Path) -> Vec<u8> {
    let (theme, data) = crate::account::initial_appearance(settings);
    let page = crate::locale::themed_page(html, Some(theme));
    let Some(data) = data else {
        return page;
    };
    String::from_utf8_lossy(&page)
        .replacen(
            " data-theme=",
            &format!(" data-appearance=\"{data}\" data-theme="),
            1,
        )
        .into_bytes()
}

async fn serve_asset(
    State(Assets {
        host,
        settings,
        cache: store,
        hub,
    }): State<Assets>,
    request: Request,
) -> Result<Response<Body>, StatusCode> {
    if !request
        .headers()
        .get_all(header::HOST)
        .iter()
        .map(|h| h.as_bytes())
        .eq([host.as_bytes()])
        || request.uri().authority().is_some()
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    if request.uri().path().starts_with("/play/") {
        let target = request
            .uri()
            .path_and_query()
            .map_or(request.uri().path(), |target| target.as_str());
        let rest = target.strip_prefix("/play/").unwrap_or_default();
        return Ok(hub.respond(request.method(), rest, request.headers()).await);
    }
    #[cfg(all(dev, not(test)))]
    if let Some(upstream) = vite(&request) {
        return develop(upstream, &settings)
            .await
            .ok_or(StatusCode::BAD_GATEWAY);
    }
    if request.method() != Method::GET && request.method() != Method::HEAD {
        return Err(StatusCode::METHOD_NOT_ALLOWED);
    }
    use std::borrow::Cow;
    let (mime, bytes): (_, Cow<'static, [u8]>) = match request.uri().path() {
        #[cfg(any(not(dev), test))]
        "/" => (
            "text/html; charset=utf-8",
            Cow::Owned(app_page(include_bytes!("../../dist/index.html"), &settings)),
        ),
        #[cfg(any(not(dev), test))]
        "/wall.js" => (
            "text/javascript",
            Cow::Borrowed(include_bytes!("../../dist/wall.js")),
        ),
        "/appearance.js" => (
            "text/javascript",
            Cow::Borrowed(include_bytes!("../../public/appearance.js")),
        ),
        "/app-icon.png" => (
            "image/png",
            Cow::Borrowed(include_bytes!("../icons/icon.png")),
        ),
        "/fonts/NotoSerifTC.ttf" => (
            "font/ttf",
            Cow::Borrowed(include_bytes!("../../public/fonts/NotoSerifTC.ttf")),
        ),
        "/fonts/catalog.json" => ("application/json", Cow::Borrowed(fonts::CATALOG)),
        "/fonts/installed"
            if request.uri().query().is_none()
                && request
                    .headers()
                    .get("x-casterwall")
                    .is_some_and(|v| v == "fonts") =>
        {
            (
                "application/json",
                Cow::Owned(
                    fonts::installed()
                        .await
                        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?,
                ),
            )
        }
        path if path.starts_with("/fonts/google/") && request.uri().query().is_none() => {
            let (id, suffix) = path["/fonts/google/".len()..]
                .split_once('/')
                .ok_or(StatusCode::NOT_FOUND)?;
            let url = fonts::google_url(id).ok_or(StatusCode::NOT_FOUND)?;
            let cache = store.join("google").join(id);
            if suffix == "style.css" {
                let raw = cached_asset(
                    &store,
                    cache.join("style.css"),
                    url,
                    2 << 20,
                    |bytes| fonts::google_faces(bytes, id).is_some(),
                    false,
                )
                .await
                .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
                let (css, files) =
                    fonts::google_faces(&raw, id).ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
                GOOGLE_FILES.lock().unwrap().insert(id.to_string(), files);
                ("text/css", Cow::Owned(css))
            } else {
                let index = suffix
                    .strip_suffix(".woff2")
                    .and_then(|s| s.parse::<usize>().ok())
                    .ok_or(StatusCode::NOT_FOUND)?;
                let file = GOOGLE_FILES
                    .lock()
                    .unwrap()
                    .get(id)
                    .and_then(|files| files.get(index))
                    .cloned()
                    .ok_or(StatusCode::NOT_FOUND)?;
                use std::fmt::Write;
                let mut name = String::new();
                for byte in Sha256::digest(file.as_bytes()) {
                    write!(name, "{byte:02x}").unwrap();
                }
                name.push_str(".woff2");
                let Some(bytes) = cached_asset(
                    &store,
                    cache.join(name),
                    &format!("https://fonts.gstatic.com/s/{file}"),
                    8 << 20,
                    emfont::valid_woff2,
                    false,
                )
                .await
                else {
                    if should_refresh(id) {
                        let _ = cached_asset(
                            &store,
                            cache.join("style.css"),
                            url,
                            2 << 20,
                            |data| fonts::google_faces(data, id).is_some(),
                            true,
                        )
                        .await;
                    }
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                };
                ("font/woff2", Cow::Owned(bytes))
            }
        }
        path if path.starts_with(emfont::ROUTE) && request.uri().query().is_none() => {
            let (id, suffix) = path[emfont::ROUTE.len()..]
                .split_once('/')
                .ok_or(StatusCode::NOT_FOUND)?;
            let weight = emfont::weight(id).ok_or(StatusCode::NOT_FOUND)?;
            let cache = store.join("emfont").join(id).join(weight.to_string());
            if suffix == "style.css" {
                let url = format!("{}/css/{id}/{weight}", emfont::ORIGIN);
                let raw = cached_asset(
                    &store,
                    cache.join("style.css"),
                    &url,
                    2 * 1024 * 1024,
                    |bytes| emfont::stylesheet(bytes, id, weight).is_some(),
                    false,
                )
                .await
                .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
                let css =
                    emfont::stylesheet(&raw, id, weight).ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
                ("text/css", Cow::Owned(css))
            } else {
                let (generation, file) =
                    emfont::shard(suffix, weight).ok_or(StatusCode::NOT_FOUND)?;
                let url = format!(
                    "{}/file/_generated/{generation}-{id}-{weight}/{file}",
                    emfont::ORIGIN
                );
                let Some(bytes) = cached_asset(
                    &store,
                    cache.join(generation).join(file),
                    &url,
                    8 * 1024 * 1024,
                    emfont::valid_woff2,
                    false,
                )
                .await
                else {
                    if should_refresh(id) {
                        let css_url = format!("{}/css/{id}/{weight}", emfont::ORIGIN);
                        let _ = cached_asset(
                            &store,
                            cache.join("style.css"),
                            &css_url,
                            2 << 20,
                            |data| emfont::stylesheet(data, id, weight).is_some(),
                            true,
                        )
                        .await;
                    }
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                };
                ("font/woff2", Cow::Owned(bytes))
            }
        }
        "/fonts/jf-openhuninn.ttf" => {
            let font = store
                .read(store.join("jf-openhuninn-2.1.ttf"), 24 << 20)
                .await
                .filter(|bytes| Sha256::digest(bytes)[..] == FONT_HASH)
                .ok_or(StatusCode::NOT_FOUND)?;
            store.touch(store.join("jf-openhuninn-2.1.ttf"));
            ("font/ttf", Cow::Owned(font))
        }
        #[cfg(any(not(dev), test))]
        "/index.css" => (
            "text/css",
            Cow::Borrowed(include_bytes!("../../dist/index.css")),
        ),
        _ => return Err(StatusCode::NOT_FOUND),
    };
    let length = bytes.len();
    let body = if request.method() == Method::HEAD {
        Body::empty()
    } else {
        match bytes {
            Cow::Owned(bytes) => Body::from(bytes),
            Cow::Borrowed(bytes) => Body::from(bytes),
        }
    };
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, length)
        .header(header::CONTENT_SECURITY_POLICY, CSP)
        .header(header::REFERRER_POLICY, "strict-origin-when-cross-origin")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "no-store")
        .header("Cross-Origin-Resource-Policy", "same-origin")
        .body(body)
        .unwrap())
}


