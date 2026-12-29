use super::{Bridge, Permission, Slot};
use axum::{
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
    Router,
};
use serde::Deserialize;
use std::{cell::Cell, rc::Rc};
use tauri::Manager;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Area {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

pub(super) struct Player {
    view: Rc<wry::WebView>,
    server: tauri::async_runtime::JoinHandle<()>,
    muted: Rc<Cell<bool>>,
    page: String,
    #[cfg(target_os = "macos")]
    navigation: objc2::rc::Retained<super::mac::FrameNavigation>,
    #[cfg(target_os = "macos")]
    presentation: Rc<Presentation>,
}

pub(super) struct Navigation {
    pub page: String,
    host: String,
    source: String,
}

impl Navigation {
    pub fn allows(&self, main: bool, url: &str) -> bool {
        if main {
            return url == self.page;
        }
        url == "about:blank"
            || url == self.source
            || (url.starts_with(&format!("https://{}/", self.host))
                && !url.contains(['\\', '\n', '\r', '\t'])
                && url::Url::parse(url).is_ok_and(|u| u.domain() == Some(&self.host)))
    }

    #[cfg(any(target_os = "macos", test))]
    pub fn external(
        &self,
        rights: &Permission,
        source: Option<&str>,
        url: &str,
        activated: bool,
    ) -> Option<String> {
        if !activated || source != Some(self.source.as_str()) || url.contains('#') {
            return None;
        }
        let (id, _) = rights.parse(url)?;
        let current = self
            .source
            .split('?')
            .next()?
            .strip_prefix(&format!("https://{}{}", rights.host, rights.path))?;
        rights.links.iter().find_map(|route| {
            let base = format!("https://{}{}", route.host, route.path);
            let target = match &route.query {
                Some(name) => format!("{base}?{name}={id}"),
                None => format!("{base}{id}"),
            };
            let same_video = id == current
                && route.query.is_some()
                && url::Url::parse(url).ok()?.path() == route.path
                && url.starts_with(&format!("{base}?"));
            (id == current && (target == url || same_video)).then_some(target)
        })
    }
}

fn new_window() -> wry::NewWindowResponse {
    wry::NewWindowResponse::Deny
}

fn trusted(headers: &HeaderMap, address: &str) -> bool {
    headers.get(header::HOST).and_then(|v| v.to_str().ok()) == Some(address)
        && !headers.contains_key(header::ORIGIN)
}

impl Player {
    #[cfg(target_os = "macos")]
    pub fn browse(&self, rights: &Permission, id: &str) {
        if let Some(url) = rights.canonical(id) {
            super::mac::browse(&self.navigation, url)
        }
    }

    pub fn fullscreen(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            super::mac::fullscreen(&self.view)
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
}

#[cfg(target_os = "macos")]
struct Presentation {
    bridge: Bridge,
    wall: u8,
    watching: Cell<bool>,
    retired: Cell<bool>,
}

#[cfg(target_os = "macos")]
thread_local! {
    static PRESENTATIONS:std::cell::RefCell<Vec<Rc<Presentation>>>=const {std::cell::RefCell::new(Vec::new())};
}

#[cfg(target_os = "macos")]
impl Presentation {
    fn begin(self: &Rc<Self>) -> bool {
        if self.watching.replace(true) {
            return false;
        }
        PRESENTATIONS.with_borrow_mut(|all| all.push(self.clone()));
        true
    }

    fn finish(self: &Rc<Self>) {
        self.watching.set(false);
        PRESENTATIONS.with_borrow_mut(|all| all.retain(|other| !Rc::ptr_eq(other, self)));
        self.bridge.wall_script(
            self.wall,
            "window.dispatchEvent(new Event('cw-frame-visible'))".into(),
        );
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.server.abort();
        #[cfg(target_os = "macos")]
        {
            let presentation = self.presentation.clone();
            let navigation = self.navigation.clone();
            super::mac::revoke(&navigation);
            presentation.retired.set(true);
            if self.fullscreen() {
                presentation.begin();
            }
            super::mac::retire(&self.view, &self.navigation, move || {
                let _keep_policy = &navigation;
                if presentation.watching.get() {
                    presentation.finish();
                }
            });
        }
    }
}

#[cfg(target_os = "macos")]
fn control(view: &wry::WebView, page: &str, muted: bool) -> bool {
    use wry::WebViewExtMacOS;
    super::mac::control(&view.webview(), page, muted)
}

#[cfg(not(target_os = "macos"))]
fn control(view: &wry::WebView, page: &str, muted: bool) -> bool {
    #[cfg(windows)]
    if !native_mute(view, muted) {
        return false;
    }
    let expected = serde_json::to_string(page).unwrap();
    view.evaluate_script(&format!(
        "if (location.href === {expected}) window.wallMute?.({muted})"
    ))
    .is_ok()
}

#[cfg(windows)]
fn native_mute(view: &wry::WebView, muted: bool) -> bool {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
    use windows::core::Interface;
    use wry::WebViewExtWindows;
    unsafe {
        view.controller()
            .CoreWebView2()
            .and_then(|c| c.cast::<ICoreWebView2_8>())
            .and_then(|core| core.SetIsMuted(muted))
            .is_ok()
    }
}

#[cfg(windows)]
fn restrict(view: &wry::WebView, navigation: Navigation) -> windows::core::Result<()> {
    use webview2_com::{take_pwstr, NavigationStartingEventHandler};
    use wry::WebViewExtWindows;
    unsafe {
        let core = view.controller().CoreWebView2()?;
        core.Settings()?.SetIsWebMessageEnabled(false)?;
        core.add_FrameNavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut uri = Default::default();
                    args.Uri(&mut uri)?;
                    args.SetCancel(!navigation.allows(false, &take_pwstr(uri)))?;
                }
                Ok(())
            })),
            &mut 0,
        )
    }
}

pub(in crate::runtime) fn document(
    rights: &Permission,
    source: &str,
    nonce: &str,
) -> (String, String) {
    let config=serde_json::json!({
        "adapter":rights.adapter,
        "source":source,
        "script":format!("https://{}{}",rights.host,rights.sdk),
        "failure":crate::locale::tr("The player could not load. Check the link or try another video.")
    }).to_string().replace('&',"&amp;").replace('\'',"&#39;").replace('<',"&lt;");
    let path = source.split('?').next().unwrap();
    let popups = if cfg!(target_os = "macos") {
        " allow-popups"
    } else {
        ""
    };
    let policy=format!("default-src 'none'; sandbox allow-scripts allow-same-origin{popups}; script-src 'nonce-{nonce}' https://{}{} https://{}{}; style-src 'nonce-{nonce}'; frame-src {path}; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",rights.host,rights.sdk,rights.host,rights.loader);
    let body = format!(
        r#"<!doctype html><meta charset="utf-8"><meta name="referrer" content="strict-origin-when-cross-origin"><style nonce="{nonce}">html,body,main,iframe{{border:0;margin:0;display:block;width:100%;height:100%;color-scheme:dark;font:menu}}</style><main data-player='{config}'><iframe id="player" inert title="Player" sandbox="allow-scripts allow-same-origin{popups}" allow="autoplay 'none'; fullscreen" allowfullscreen></iframe></main><script nonce="{nonce}">{}</script>"#,
        include_str!("player.js")
    );
    (policy, body)
}

#[cfg(windows)]
thread_local! {
    static ENVIRONMENT:std::cell::OnceCell<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment>=const{std::cell::OnceCell::new()};
}

fn create(
    _bridge: &Bridge,
    _wall: u8,
    window: &tauri::Window,
    bounds: wry::Rect,
    rights: &Permission,
    entry: &Slot,
    muted: bool,
) -> Option<Player> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    listener.set_nonblocking(true).ok()?;
    let address = listener.local_addr().ok()?.to_string();
    let origin = format!("http://{address}");
    let path = format!("/{}", crate::oauth::random().ok()?);
    let page = format!("{origin}{path}");
    let source = rights.embed(&entry.source.id, entry.source.start, &origin);
    let (policy, body) = document(rights, &source, &crate::oauth::random().ok()?);
    let router = Router::new().route(
        &path,
        get(move |headers: HeaderMap| async move {
            if !trusted(&headers, &address) {
                return StatusCode::FORBIDDEN.into_response();
            }
            (
                [
                    (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                    (header::CONTENT_SECURITY_POLICY, policy.as_str()),
                    (header::CACHE_CONTROL, "no-store"),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                ],
                body,
            )
                .into_response()
        }),
    );
    let allowed = page.clone();
    let navigation = Navigation {
        page: page.clone(),
        host: rights.host.clone(),
        source,
    };
    let muted = Rc::new(Cell::new(muted));
    let latest = muted.clone();
    let target = page.clone();
    let handle = Rc::new(std::cell::OnceCell::<std::rc::Weak<wry::WebView>>::new());
    let loaded = handle.clone();
    #[cfg(windows)]
    let mut context = {
        let folder = _bridge.default_dir().join("WebView2/isolated-players");
        let path = if ENVIRONMENT.with(|cell| cell.get().is_none()) {
            if folder.exists() {
                let _ = std::fs::remove_dir_all(&folder);
            }
            std::fs::create_dir_all(&folder).ok()?;
            tempfile::Builder::new()
                .prefix("session-")
                .tempdir_in(&folder)
                .ok()?
                .keep()
        } else {
            folder
        };
        wry::WebContext::new(Some(path))
    };
    #[cfg(windows)]
    let builder = {
        use wry::WebViewBuilderExtWindows;
        let builder = wry::WebViewBuilder::new_with_web_context(&mut context)
            .with_profile_name(format!("player-{}", entry.owner))
            .with_additional_browser_args("");
        match ENVIRONMENT.with(|cell| cell.get().cloned()) {
            Some(env) => builder.with_environment(env),
            None => builder,
        }
    };
    #[cfg(not(windows))]
    let builder = wry::WebViewBuilder::new();
    let view = builder
        .with_incognito(true)
        .with_focused(false)
        .with_autoplay(false)
        .with_bounds(bounds)
        .with_navigation_handler(move |url| url == allowed)
        .with_new_window_req_handler(|_, _| new_window())
        .with_permission_handler(|_| wry::PermissionResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_on_page_load_handler(move |event, url| {
            if matches!(event, wry::PageLoadEvent::Finished) && url == target {
                if let Some(view) = loaded.get().and_then(|weak| weak.upgrade()) {
                    control(&view, &target, latest.get());
                }
            }
        })
        .build_as_child(window)
        .ok()?;
    #[cfg(windows)]
    {
        use wry::WebViewExtWindows;
        ENVIRONMENT.with(|cell| {
            cell.get_or_init(|| view.environment());
        });
        restrict(&view, navigation).ok()?;
        if !native_mute(&view, muted.get()) {
            return None;
        }
    }
    #[cfg(target_os = "macos")]
    let delegate = super::mac::install(
        window.clone(),
        &view,
        navigation,
        rights.clone(),
        muted.clone(),
    )?;
    let view = Rc::new(view);
    handle.set(Rc::downgrade(&view)).ok()?;
    let server = tauri::async_runtime::spawn(async move {
        if let Ok(listener) = tokio::net::TcpListener::from_std(listener) {
            let _ = axum::serve(listener, router).await;
        }
    });
    let player = Player {
        view,
        server,
        #[cfg(target_os = "macos")]
        navigation: delegate,
        #[cfg(target_os = "macos")]
        presentation: Rc::new(Presentation {
            bridge: _bridge.clone(),
            wall: _wall,
            watching: Cell::new(false),
            retired: Cell::new(false),
        }),
        muted,
        page,
    };
    player.view.load_url(&player.page).ok()?;
    Some(player)
}

pub(super) fn update(
    bridge: &Bridge,
    wall: u8,
    entry: &mut Slot,
    rights: &Permission,
    area: Option<Area>,
    muted: bool,
) -> bool {
    let label = if wall == crate::account::MAIN {
        "main".to_owned()
    } else {
        crate::wall_window::label(wall)
    };
    let Some(window) = bridge.app().get_window(&label) else {
        entry.view = None;
        return false;
    };
    if entry.view.as_ref().is_some_and(Player::fullscreen)
        && window.is_visible().unwrap_or(false)
        && !window.is_minimized().unwrap_or(true)
    {
        let player = entry.view.as_ref().unwrap();
        #[cfg(target_os = "macos")]
        if player.presentation.begin() {
            let presentation = player.presentation.clone();
            super::mac::until_restored(
                player.view.clone(),
                &player.navigation,
                false,
                move |restored| {
                    if presentation.retired.get() {
                        return;
                    }
                    if restored {
                        presentation.finish();
                    } else {
                        let old = super::WALLS.with_borrow_mut(|walls| {
                            let wall = walls.get_mut(&presentation.wall)?;
                            wall.slots
                                .values_mut()
                                .find(|slot| {
                                    slot.view
                                        .as_ref()
                                        .is_some_and(|v| Rc::ptr_eq(&presentation, &v.presentation))
                                })?
                                .view
                                .take()
                        });
                        drop(old);
                    }
                },
            );
        }
        if player.muted.replace(muted) != muted && !control(&player.view, &player.page, muted) {
            entry.view = None;
            return false;
        }
        return true;
    }
    #[cfg(target_os = "macos")]
    let (left, top, width, height, zoom) = super::mac::viewport(&window).unwrap_or_default();
    #[cfg(not(target_os = "macos"))]
    let (left, top, width, height, zoom) = {
        let size = window
            .inner_size()
            .unwrap_or_default()
            .to_logical::<u32>(window.scale_factor().unwrap_or(1.));
        (0., 0., size.width as f64, size.height as f64, 1.)
    };
    let Some(a) = area.filter(|a| {
        a.width as f64 * zoom >= rights.width as f64
            && a.height as f64 * zoom >= rights.height as f64
            && a.width >= rights.width.into()
            && a.height >= rights.height.into()
            && (a.x as f64 + a.width as f64) * zoom <= width
            && (a.y as f64 + a.height as f64) * zoom <= height
            && window.is_visible().unwrap_or(false)
            && !window.is_minimized().unwrap_or(true)
    }) else {
        entry.view = None;
        return true;
    };
    let bounds = wry::Rect {
        position: wry::dpi::LogicalPosition::new(left + a.x as f64 * zoom, top + a.y as f64 * zoom)
            .into(),
        size: wry::dpi::LogicalSize::new(
            (a.width as f64 * zoom).floor(),
            (a.height as f64 * zoom).floor(),
        )
        .into(),
    };
    if let Some(player) = &entry.view {
        #[cfg(target_os = "macos")]
        let positioned = super::mac::position(&player.navigation, bounds);
        #[cfg(not(target_os = "macos"))]
        let positioned = player.view.set_bounds(bounds).is_ok();
        if !positioned
            || (player.muted.replace(muted) != muted && !control(&player.view, &player.page, muted))
        {
            entry.view = None;
            return false;
        }
    } else {
        #[cfg(target_os = "macos")]
        if PRESENTATIONS.with_borrow(|all| all.iter().any(|p| p.wall == wall)) {
            return true;
        }
        entry.view = create(bridge, wall, &window, bounds, rights, entry, muted);
    }
    entry.view.is_some()
}


