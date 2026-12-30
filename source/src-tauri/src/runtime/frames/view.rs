use super::{Bridge, Permission, Slot};
use serde::Deserialize;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};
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
    muted: Rc<Cell<bool>>,
    page: String,
    playback: Option<Rc<Cell<bool>>>,
    start: Option<Rc<dyn Fn(bool)>>,
    #[cfg(target_os = "macos")]
    navigation: objc2::rc::Retained<super::mac::FrameNavigation>,
    #[cfg(target_os = "macos")]
    presentation: Rc<Presentation>,
}

thread_local! {
    static PLAYBACK: RefCell<Vec<Weak<Cell<bool>>>> = const { RefCell::new(Vec::new()) };
}

fn reserve_playback(state: &Cell<bool>, stopped: &Cell<bool>) -> bool {
    if stopped.get() {
        return false;
    }
    PLAYBACK.with_borrow_mut(|players| {
        players.retain(|player| player.strong_count() > 0);
        if players
            .iter()
            .filter_map(Weak::upgrade)
            .any(|player| player.get())
        {
            stopped.set(true);
            return false;
        }
        state.set(true);
        true
    })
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

pub(in crate::runtime) fn origin(config: &tauri::Config) -> String {
    format!("https://{}", config.identifier)
}

pub(super) fn headers(policy: &str) -> [(&str, &str); 4] {
    [
        ("Content-Type", "text/html; charset=utf-8"),
        ("Content-Security-Policy", policy),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
    ]
}

impl Player {
    pub fn autoplay(&self) -> bool {
        self.start.is_some()
    }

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
        self.start = None;
        #[cfg(target_os = "macos")]
        {
            let presentation = self.presentation.clone();
            let navigation = self.navigation.clone();
            let playback = self.playback.clone();
            super::mac::revoke(&navigation);
            presentation.retired.set(true);
            if self.fullscreen() {
                presentation.begin();
            }
            super::mac::retire(&self.view, &self.navigation, move || {
                let _keep_policy = &navigation;
                if let Some(state) = &playback {
                    state.set(false);
                }
                if presentation.watching.get() {
                    presentation.finish();
                }
            });
        }
    }
}

#[cfg(target_os = "macos")]
fn play(view: &wry::WebView, script: &str) -> bool {
    use wry::WebViewExtMacOS;
    super::mac::evaluate(&view.webview(), script);
    true
}

#[cfg(not(target_os = "macos"))]
fn play(view: &wry::WebView, script: &str) -> bool {
    view.evaluate_script(script).is_ok()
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
fn restrict(
    view: &wry::WebView,
    navigation: Navigation,
    autoplay: bool,
) -> windows::core::Result<()> {
    use webview2_com::{take_pwstr, NavigationStartingEventHandler};
    use wry::WebViewExtWindows;
    unsafe {
        let core = view.controller().CoreWebView2()?;
        core.Settings()?.SetIsWebMessageEnabled(autoplay)?;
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
    let (autoplay, report) = if rights.adapter.autoplay.is_some() {
        (
            "'src'",
            "const reportPlayback = state => window.ipc?.postMessage(state);",
        )
    } else {
        ("'none'", "")
    };
    let body = format!(
        r#"<!doctype html><meta charset="utf-8"><meta name="referrer" content="strict-origin-when-cross-origin"><style nonce="{nonce}">html,body,main,iframe{{border:0;margin:0;display:block;width:100%;height:100%;color-scheme:dark;font:menu}}</style><main data-player='{config}'><iframe id="player" inert title="Player" sandbox="allow-scripts allow-same-origin{popups}" allow="autoplay {autoplay}; fullscreen" allowfullscreen></iframe></main><script nonce="{nonce}">{report}{}</script>"#,
        include_str!("player.js")
    );
    (policy, body)
}

#[cfg(windows)]
thread_local! {
    static AUTOPLAY_ENVIRONMENT:std::cell::OnceCell<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment>=const{std::cell::OnceCell::new()};
    static ENVIRONMENT:std::cell::OnceCell<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment>=const{std::cell::OnceCell::new()};
}

fn playback_position(message: &str) -> Option<u32> {
    let seconds = message.strip_prefix("at:")?;
    if !seconds.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    seconds.parse::<i32>().ok().map(|seconds| seconds as u32)
}

fn hidden(window: &tauri::Window) -> bool {
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
        return true;
    }
    #[cfg(target_os = "macos")]
    return window.ns_window().is_ok_and(|window| unsafe {
        crate::wall_occlusion::hidden(&*window.cast::<objc2_app_kit::NSWindow>())
    });
    #[cfg(windows)]
    return window
        .hwnd()
        .is_ok_and(|window| super::windows::hidden(window.0 as _));
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}

fn covered(window: &tauri::Window) -> bool {
    #[cfg(target_os = "macos")]
    return window.ns_window().is_ok_and(|window| unsafe {
        !(&*window.cast::<objc2_app_kit::NSWindow>())
            .occlusionState()
            .contains(objc2_app_kit::NSWindowOcclusionState::Visible)
    });
    #[cfg(windows)]
    return window
        .hwnd()
        .is_ok_and(|window| super::windows::covered(window.0 as _));
    #[cfg(not(any(windows, target_os = "macos")))]
    false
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
    let origin = origin(window.config());
    let page = format!("{origin}/{}", crate::oauth::random().ok()?);
    let source = rights.embed(&entry.source.id, entry.start(), &origin);
    let (policy, body) = document(rights, &source, &crate::oauth::random().ok()?);
    let allowed = page.clone();
    let navigation = Navigation {
        page: page.clone(),
        host: rights.host.clone(),
        source,
    };
    let autoplay = rights.adapter.autoplay.is_some();
    let playback = autoplay.then(|| Rc::new(Cell::new(false)));
    let muted = Rc::new(Cell::new(muted));
    let latest = muted.clone();
    let target = page.clone();
    let handle = Rc::new(std::cell::OnceCell::<std::rc::Weak<wry::WebView>>::new());
    let loaded = handle.clone();
    #[cfg(windows)]
    let environment = if autoplay {
        &AUTOPLAY_ENVIRONMENT
    } else {
        &ENVIRONMENT
    };
    #[cfg(windows)]
    let mut context = {
        let directory = if autoplay {
            "isolated-autoplay-players"
        } else {
            "isolated-players"
        };
        let folder = _bridge.default_dir().join("WebView2").join(directory);
        let path = if environment.with(|cell| cell.get().is_none()) {
            if ENVIRONMENT.with(|cell| cell.get().is_none())
                && AUTOPLAY_ENVIRONMENT.with(|cell| cell.get().is_none())
            {
                for directory in ["isolated-players", "isolated-autoplay-players"] {
                    let _ = std::fs::remove_dir_all(
                        _bridge.default_dir().join("WebView2").join(directory),
                    );
                }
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
            .with_additional_browser_args(if autoplay {
                "--autoplay-policy=no-user-gesture-required --disable-features=CalculateNativeWinOcclusion,AudioServiceOutOfProcess"
            } else {
                "--disable-features=AudioServiceOutOfProcess"
            });
        match environment.with(|cell| cell.get().cloned()) {
            Some(env) => builder.with_environment(env),
            None => builder,
        }
    };
    #[cfg(not(windows))]
    let builder = wry::WebViewBuilder::new();
    let start: Option<Rc<dyn Fn(bool)>> = playback.as_ref().map(|state| {
        let state = state.clone();
        let stopped = entry.autoplay_stopped.clone();
        let handle = handle.clone();
        let window = window.clone();
        let expected = serde_json::to_string(&page).unwrap();
        let play_script = format!("if (location.href === {expected}) window.wallPlay?.()");
        let ready = Cell::new(false);
        Rc::new(move |offered| {
            if offered {
                state.set(false);
                ready.set(true);
            }
            if !ready.get() || state.get() || stopped.get() {
                return;
            }
            if hidden(&window) || covered(&window) {
                #[cfg(windows)]
                super::windows::retry_when_visible(_wall);
                return;
            }
            ready.set(false);
            if let Some(view) = handle.get().and_then(Weak::upgrade) {
                if reserve_playback(&state, &stopped) && !play(&view, &play_script) {
                    state.set(false);
                }
            }
        }) as Rc<dyn Fn(bool)>
    });
    let builder = if let (Some(playback), Some(start)) = (&playback, &start) {
        let state = Rc::downgrade(playback);
        let start = Rc::downgrade(start);
        let stopped = entry.autoplay_stopped.clone();
        let position = entry.position.clone();
        let live = entry.live.clone();
        let page = page.clone();
        builder.with_ipc_handler(move |request| {
            if request.uri().to_string() != page {
                return;
            }
            let (Some(state), Some(start)) = (state.upgrade(), start.upgrade()) else {
                return;
            };
            match request.body().as_str() {
                "ready" => start(true),
                "playing" => {
                    stopped.set(false);
                    state.set(true);
                }
                "hidden" => state.set(false),
                "stopped" | "blocked" | "ended" => {
                    stopped.set(true);
                    state.set(false);
                    if request.body() == "ended" {
                        position.set(None);
                    }
                }
                "live" => {
                    live.set(true);
                    position.set(None);
                }
                message => {
                    if state.get() && !live.get() {
                        if let Some(seconds) = playback_position(message) {
                            position.set(Some(seconds));
                        }
                    }
                }
            }
        })
    } else {
        builder
    };
    let view = builder
        .with_incognito(true)
        .with_focused(false)
        .with_autoplay(autoplay)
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
        environment.with(|cell| {
            cell.get_or_init(|| view.environment());
        });
        super::windows::serve(&view, &page, &policy, &body).ok()?;
        restrict(&view, navigation, autoplay).ok()?;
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
        (policy, body),
    )?;
    let view = Rc::new(view);
    handle.set(Rc::downgrade(&view)).ok()?;
    if let Some(state) = &playback {
        PLAYBACK.with_borrow_mut(|players| players.push(Rc::downgrade(state)));
    }
    let player = Player {
        view,
        playback,
        start,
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
    #[cfg(target_os = "macos")]
    {
        use wry::WebViewExtMacOS;
        super::mac::load(&player.navigation, &player.view.webview())?;
    }
    #[cfg(windows)]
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
    let autoplay = rights.adapter.autoplay.is_some();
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
                autoplay,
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
    if autoplay && hidden(&window) {
        entry.view = None;
        #[cfg(windows)]
        super::windows::retry_when_visible(wall);
        return true;
    }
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
        if let Some(start) = &player.start {
            start(false);
        }
    } else {
        if autoplay && covered(&window) {
            #[cfg(windows)]
            super::windows::retry_when_visible(wall);
            return true;
        }
        #[cfg(target_os = "macos")]
        if PRESENTATIONS.with_borrow(|all| all.iter().any(|p| p.wall == wall)) {
            return true;
        }
        entry.view = create(bridge, wall, &window, bounds, rights, entry, muted);
    }
    entry.view.is_some()
}


