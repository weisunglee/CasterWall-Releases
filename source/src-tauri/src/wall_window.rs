use crate::{
    account::{Bridge, MAIN},
    wall::SECONDARY,
    wall_place::{self, Desktop, Place, Rect, Screen, Spot},
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    time::{Duration, Instant},
};
use tauri::Manager;

#[cfg(windows)]
const BROWSER_ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,AudioServiceOutOfProcess --autoplay-policy=no-user-gesture-required";

pub struct WallWebView {
    #[cfg(target_os = "macos")]
    _occlusion: Option<crate::wall_occlusion::Observation>,
    view: std::rc::Rc<wry::WebView>,
}

impl std::ops::Deref for WallWebView {
    type Target = wry::WebView;

    fn deref(&self) -> &Self::Target {
        &self.view
    }
}

struct Entry {
    view: WallWebView,
    page: String,
    key: String,
    bridge: Bridge,
    closing: bool,
}

#[derive(Default)]
struct Track {
    moved: Option<Instant>,
    away: Option<Option<Place>>,
}

const SETTLE: Duration = Duration::from_millis(500);

thread_local! {
    static VIEWS: RefCell<BTreeMap<u8, Entry>> = const { RefCell::new(BTreeMap::new()) };
    static TRACKS: RefCell<BTreeMap<u8, Track>> = const { RefCell::new(BTreeMap::new()) };
    static FOCUSED: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static CLOSING: Cell<bool> = const { Cell::new(false) };
}

pub fn label(wall: u8) -> String {
    format!("wall-{wall}")
}

pub fn number(label: &str) -> Option<u8> {
    let wall = label.strip_prefix("wall-")?.parse().ok()?;
    (SECONDARY.contains(&wall) && self::label(wall) == label).then_some(wall)
}

pub fn focused(label: &str) {
    if let Some(wall) = number(label) {
        FOCUSED.with_borrow_mut(|order| {
            order.retain(|other| *other != wall);
            order.push(wall);
        });
    }
}

fn shown(window: &tauri::Window) -> bool {
    window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true)
}

fn front_wall(walls: impl Iterator<Item = (u8, bool)>, order: &[u8]) -> Option<u8> {
    walls
        .max_by_key(|(wall, pinned)| {
            (
                *pinned,
                order.iter().position(|other| other == wall),
                std::cmp::Reverse(*wall),
            )
        })
        .map(|(wall, _)| wall)
}

pub fn raid_window(app: &tauri::AppHandle) -> Option<u8> {
    if app.get_window("main").as_ref().is_some_and(shown) {
        return Some(MAIN);
    }
    FOCUSED.with_borrow(|order| {
        front_wall(
            app.windows().into_iter().filter_map(|(label, window)| {
                let wall = number(&label)?;
                shown(&window).then(|| (wall, window.is_always_on_top().unwrap_or(false)))
            }),
            order,
        )
    })
}



fn title(wall: u8, name: Option<&String>, locale: crate::locale::Locale) -> String {
    match name {
        Some(name) => format!("CasterWall · {name}"),
        None if wall == MAIN => "CasterWall".to_owned(),
        None => {
            let name =
                crate::locale::fmt_for(locale, crate::locale::msg("Stream wall {}"), &[&wall]);
            format!("CasterWall · {name}")
        }
    }
}

fn last(monitors: usize) -> u8 {
    let most = usize::from(*SECONDARY.end() - *SECONDARY.start()) + 1;
    *SECONDARY.start() + monitors.saturating_sub(1).clamp(1, most) as u8 - 1
}

pub fn update_titles(app: &tauri::AppHandle, names: &BTreeMap<u8, String>) {
    for (label, window) in app.windows() {
        if let Some(wall) = if label == "main" {
            Some(MAIN)
        } else {
            number(&label)
        } {
            let _ = window.set_title(&title(wall, names.get(&wall), crate::locale::current()));
        }
    }
}

#[allow(unused_variables)]
pub fn attach(
    window: &tauri::Window,
    profile: &std::path::Path,
    page: &str,
    target: &str,
    shared: bool,
    request: impl Fn(&str, &str) + 'static,
    loaded: impl Fn(&str) + 'static,
) -> Result<WallWebView, &'static str> {
    #[cfg(windows)]
    let mut context = wry::WebContext::new(Some(profile.to_owned()));
    #[cfg(windows)]
    let builder = {
        use wry::WebViewBuilderExtWindows;
        wry::WebViewBuilder::new_with_web_context(&mut context)
            .with_additional_browser_args(BROWSER_ARGUMENTS)
    };
    #[cfg(not(windows))]
    let builder = if shared {
        crate::account::chat_builder().ok_or("viewer")?
    } else {
        wry::WebViewBuilder::new()
    };
    let allowed = target.to_owned();
    #[cfg(target_os = "macos")]
    let (view_slot, on_load_window) = (
        std::rc::Rc::new(RefCell::new(std::rc::Weak::new())),
        window.clone(),
    );
    #[cfg(target_os = "macos")]
    let on_load_view = view_slot.clone();
    let wall_id = number(window.label()).unwrap_or(MAIN);
    let on_load_target = target.to_owned();
    let view = builder
        .with_initialization_script_for_main_only(
            include_str!("player_context.js").replace(
                "__VIEWER_ORIGIN__",
                &serde_json::to_string(page.trim_end_matches('/')).unwrap(),
            ),
            false,
        )
        .with_url(target)
        .with_ipc_handler(move |req| request(&req.uri().to_string(), req.body()))
        .with_on_page_load_handler(move |event, url| {
            if matches!(event, wry::PageLoadEvent::Started) && url == on_load_target {
                crate::runtime::frames::close(wall_id);
            }
            if matches!(event, wry::PageLoadEvent::Finished) {
                #[cfg(target_os = "macos")]
                if url == on_load_target {
                    if let Some(view) = on_load_view.borrow().upgrade() {
                        crate::wall_occlusion::publish(&on_load_window, &view, &on_load_target);
                    }
                }
                loaded(&url);
            }
        })
        .with_incognito(true)
        .with_navigation_handler(move |url| {
            url == allowed
                || crate::chat::is_embed(&url)
                || url.starts_with("https://player.twitch.tv/?")
        })
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_permission_handler(|_| wry::PermissionResponse::Deny)
        .build(window)
        .map_err(|_| "webview")?;
    let view = std::rc::Rc::new(view);
    #[cfg(target_os = "macos")]
    view_slot.replace(std::rc::Rc::downgrade(&view));
    Ok(WallWebView {
        #[cfg(target_os = "macos")]
        _occlusion: crate::wall_occlusion::observe(window, &view, target.to_owned()),
        view,
    })
}

fn place(window: &tauri::Window, app: &tauri::AppHandle, monitors: &[tauri::Monitor]) {
    let occupied: Vec<_> = app
        .windows()
        .into_iter()
        .filter(|(name, _)| name != window.label() && (name == "main" || number(name).is_some()))
        .filter_map(|(_, other)| other.current_monitor().ok().flatten())
        .map(|monitor| *monitor.position())
        .collect();
    if let Some(monitor) = monitors
        .iter()
        .find(|monitor| !occupied.contains(monitor.position()))
    {
        let _ = window.set_position(monitor.work_area().position);
        let _ = window.maximize();
    }
}

fn screen(monitor: &tauri::Monitor) -> Screen {
    let (position, size, work) = (monitor.position(), monitor.size(), monitor.work_area());
    Screen {
        monitor: Rect {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
        },
        scale: monitor.scale_factor(),
        work: (work.position.x, work.position.y),
    }
}

fn put(window: &tauri::Window, spot: Spot, scale: f64, frame: (f64, f64)) {
    match spot {
        Spot::Points { x, y, size } => {
            let _ = window.set_position(tauri::LogicalPosition::new(x, y));
            if let Some((width, height)) = size {
                let inner = ((width - frame.0).max(1.), (height - frame.1).max(1.));
                let _ = window.set_size(tauri::LogicalSize::new(inner.0, inner.1));
            }
        }
        Spot::Pixels { x, y, size } => {
            let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
            if let Some((width, height)) = size {
                let inner = (
                    (f64::from(width) - frame.0 * scale).round().max(1.),
                    (f64::from(height) - frame.1 * scale).round().max(1.),
                );
                let _ = window.set_size(tauri::PhysicalSize::new(inner.0 as u32, inner.1 as u32));
            }
        }
    }
}

fn frame(window: &tauri::Window) -> (f64, f64) {
    let (Ok(outer), Ok(inner), Ok(scale)) = (
        window.outer_size(),
        window.inner_size(),
        window.scale_factor(),
    ) else {
        return (0., 0.);
    };
    let scale = if scale > 0. { scale } else { 1. };
    (
        f64::from(outer.width.saturating_sub(inner.width)) / scale,
        f64::from(outer.height.saturating_sub(inner.height)) / scale,
    )
}

struct Restored {
    target: wall_place::Target,
    frame: (f64, f64),
}

impl Restored {
    fn again(&self, window: &tauri::Window) {
        if !self.target.maximized && !self.target.fullscreen {
            put(window, self.target.spot, self.target.scale, self.frame);
        }
    }
}

fn restore(window: &tauri::Window, saved: Option<&Place>, screens: &[Screen]) -> Option<Restored> {
    let target = saved?.target(screens, Desktop::here())?;
    let frame = frame(window);
    put(window, target.spot, target.scale, frame);
    if target.maximized {
        let _ = window.maximize();
    }
    Some(Restored { target, frame })
}

fn lost(window: &tauri::Window, screens: &[Screen]) -> bool {
    if window.is_maximized().unwrap_or(false) {
        return false;
    }
    let (Ok(outer), Ok(size), Ok(scale)) = (
        window.outer_position(),
        window.outer_size(),
        window.scale_factor(),
    ) else {
        return false;
    };
    !wall_place::shown(
        Desktop::here(),
        screens,
        (outer.x, outer.y),
        (size.width, size.height),
        scale,
    )
}

fn rescue(window: &tauri::Window, screens: &[Screen]) {
    let _ = window.unmaximize();
    let first = window
        .primary_monitor()
        .ok()
        .flatten()
        .map(|monitor| screen(&monitor))
        .or_else(|| screens.first().copied());
    if let Some(first) = first {
        put(window, first.origin(Desktop::here()), first.scale, (0., 0.));
    }
    let _ = window.center();
}

fn seen(window: &tauri::Window) -> Option<Place> {
    if window.is_minimized().ok()? {
        return None;
    }
    let monitor = window.current_monitor().ok()??;
    let (outer, size) = (window.outer_position().ok()?, window.outer_size().ok()?);
    Some(Place::seen(
        &screen(&monitor),
        (outer.x, outer.y),
        (size.width, size.height),
        window.is_maximized().ok()?,
        window.is_fullscreen().ok()?,
    ))
}

fn record(app: &tauri::AppHandle, wall: u8) {
    let Some(window) = app.get_window(&label(wall)) else {
        return;
    };
    let bridge = VIEWS.with_borrow(|views| views.get(&wall).map(|entry| entry.bridge.clone()));
    let (Some(bridge), Some(now), Ok(monitors)) =
        (bridge, seen(&window), window.available_monitors())
    else {
        return;
    };
    let screens: Vec<_> = monitors.iter().map(screen).collect();
    let saved = bridge.wall_place(wall);
    let held = TRACKS.with_borrow_mut(|tracks| {
        let track = tracks.entry(wall).or_default();
        wall_place::hold(&mut track.away, saved.as_ref(), &now, &screens)
    });
    if !held {
        bridge.wall_placed(wall, now.settled(saved.as_ref()));
    }
}

fn wait(app: &tauri::AppHandle, wall: u8) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SETTLE).await;
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || settle(&handle, wall));
    });
}

fn settle(app: &tauri::AppHandle, wall: u8) {
    let quiet = TRACKS.with_borrow_mut(|tracks| {
        let track = tracks.get_mut(&wall)?;
        let quiet = track.moved?.elapsed() >= SETTLE;
        if quiet {
            track.moved = None;
        }
        Some(quiet)
    });
    match quiet {
        Some(true) => record(app, wall),
        Some(false) => wait(app, wall),
        None => {}
    }
}

pub fn moved(app: &tauri::AppHandle, label: &str) {
    let Some(wall) = number(label) else {
        return;
    };
    let first = TRACKS.with_borrow_mut(|tracks| {
        tracks
            .get_mut(&wall)
            .is_some_and(|track| track.moved.replace(Instant::now()).is_none())
    });
    if first {
        wait(app, wall);
    }
}

pub fn closing(app: &tauri::AppHandle, label: &str) {
    let Some(wall) = number(label) else {
        return;
    };
    let bridge = VIEWS.with_borrow_mut(|views| {
        let entry = views.get_mut(&wall)?;
        if std::mem::replace(&mut entry.closing, true) {
            return None;
        }
        Some(entry.bridge.clone())
    });
    if let Some(bridge) = bridge {
        crate::runtime::frames::close(wall);
        record(app, wall);
        bridge.wall_closed(wall);
    }
}

pub(crate) fn accepting(wall: u8) -> bool {
    !CLOSING.get()
        && VIEWS.with_borrow(|views| views.get(&wall).is_some_and(|entry| !entry.closing))
}

fn ready(wall: u8, key: &str) {
    if !accepting(wall) {
        return;
    }
    let bridge = VIEWS.with_borrow(|views| {
        views
            .get(&wall)
            .filter(|entry| entry.key == key)
            .map(|entry| entry.bridge.clone())
    });
    if let Some(bridge) = bridge {
        let script = bridge.wall_ready(wall, key);
        evaluate(wall, &script);
        bridge.publish_wall_names();
    }
}

#[cfg(target_os = "macos")]
pub(super) fn retain_main_key_window(main: &tauri::Window, target: &tauri::Window) {
    use objc2_app_kit::NSWindow;
    let (Ok(main), Ok(target)) = (main.ns_window(), target.ns_window()) else {
        return;
    };
    let (main, target) = unsafe { (&*main.cast::<NSWindow>(), &*target.cast::<NSWindow>()) };
    if target.isKeyWindow() && main.isVisible() && main.isOnActiveSpace() && !main.isMiniaturized()
    {
        main.makeKeyWindow();
    }
}

pub fn open(bridge: &Bridge) -> Result<(), &'static str> {
    if CLOSING.get() {
        return Err("closing");
    }
    let app = bridge.app();
    let main = app.get_window("main").ok_or("main_window")?;
    let monitors = main.available_monitors().map_err(|_| "monitors")?;
    let free = (*SECONDARY.start()..=last(monitors.len()))
        .find(|wall| app.get_window(&label(*wall)).is_none());
    let Some(wall) = free else {
        let window = app.get_window(&label(*SECONDARY.start())).ok_or("window")?;
        let _ = window.unminimize();
        window.show().map_err(|_| "show")?;
        window.set_focus().map_err(|_| "show")?;
        return Ok(());
    };
    create(bridge, wall, &monitors)
}

pub fn reopen(bridge: &Bridge, wall: u8) -> Result<(), &'static str> {
    if CLOSING.get() {
        return Err("closing");
    }
    let app = bridge.app();
    let main = app.get_window("main").ok_or("main_window")?;
    let monitors = main.available_monitors().map_err(|_| "monitors")?;
    if wall > last(monitors.len()) || app.get_window(&label(wall)).is_some() {
        return Ok(());
    }
    create(bridge, wall, &monitors)
}

fn create(bridge: &Bridge, wall: u8, monitors: &[tauri::Monitor]) -> Result<(), &'static str> {
    let app = bridge.app();
    let builder = tauri::window::WindowBuilder::new(app, label(wall))
        .title(title(
            wall,
            crate::wall::names(&bridge.location()).get(&wall),
            crate::locale::current(),
        ))
        .inner_size(1240., 780.)
        .min_inner_size(320., 180.)
        .visible(false);
    #[cfg(windows)]
    let builder = builder.drag_and_drop(false);
    let window = builder.build().map_err(|_| "window")?;
    let saved = bridge.wall_place(wall);
    let screens: Vec<_> = monitors.iter().map(screen).collect();
    let mut restored = restore(&window, saved.as_ref(), &screens);
    if restored.is_none() {
        place(&window, app, monitors);
    }
    if lost(&window, &screens) {
        rescue(&window, &screens);
        restored = None;
    }
    let held = saved.is_some();
    TRACKS.with_borrow_mut(|tracks| {
        tracks.insert(
            wall,
            Track {
                moved: None,
                away: held.then_some(None),
            },
        )
    });
    let page = bridge.page().to_owned();
    let target = format!("{page}?wall={wall}");
    let Ok(key) = crate::oauth::random() else {
        let _ = window.destroy();
        return Err("key");
    };
    let (on_request, source, token) = (bridge.clone(), target.clone(), key.clone());
    let (handle, loading, fresh) = (app.clone(), target.clone(), key.clone());
    let view = attach(
        &window,
        &bridge.profile(),
        &page,
        &target,
        true,
        move |uri, body| {
            if !accepting(wall) {
                return;
            }
            if !on_request.wall_request(uri, &source, wall, &token, body) {
                on_request.diagnostic("wall_ipc", "rejected");
            }
        },
        move |url| {
            if url == loading {
                let key = fresh.clone();
                let _ = handle.run_on_main_thread(move || ready(wall, &key));
            }
        },
    );
    let view = match view {
        Ok(view) => view,
        Err(stage) => {
            let _ = window.destroy();
            return Err(stage);
        }
    };
    #[cfg(windows)]
    let _ = crate::player_menu::install(&view, {
        let bridge = bridge.clone();
        move |js| bridge.wall_script(wall, js)
    });
    VIEWS.with_borrow_mut(|views| {
        views.insert(
            wall,
            Entry {
                view,
                page: target,
                key,
                bridge: bridge.clone(),
                closing: false,
            },
        )
    });
    window.show().map_err(|_| "show")?;
    bridge.chat_diagnostics.log.fields(crate::app_log::Level::Info, "window", "opened",
        serde_json::json!({"kind":"wall","wall":wall,"scale":window.scale_factor().ok(),"restored":restored.is_some()}));
    if let Some(restored) = &restored {
        restored.again(&window);
        if restored.target.fullscreen {
            let _ = window.set_fullscreen(true);
        }
    }
    let _ = window.set_focus();
    if held {
        moved(app, &label(wall));
    }
    Ok(())
}

pub fn evaluate(wall: u8, js: &str) -> bool {
    if CLOSING.get() {
        return false;
    }
    VIEWS.with_borrow(|views| {
        views
            .get(&wall)
            .filter(|entry| !entry.closing)
            .is_some_and(|entry| {
                let page = serde_json::to_string(&entry.page).unwrap();
                entry
                    .view
                    .evaluate_script(&format!(
                        "if (self === top && location.href === {page}) {{ {js} }}"
                    ))
                    .is_ok()
            })
    })
}

pub fn refresh() {
    let walls: Vec<_> = VIEWS.with_borrow(|views| {
        views
            .iter()
            .filter(|(_, entry)| !entry.closing)
            .map(|(wall, entry)| (*wall, entry.key.clone(), entry.bridge.clone()))
            .collect()
    });
    for (wall, key, bridge) in walls {
        evaluate(wall, &bridge.wall_chat(wall, &key, false));
    }
}

pub fn broadcast(js: &str) {
    let walls: Vec<u8> = VIEWS.with_borrow(|views| views.keys().copied().collect());
    for wall in walls {
        evaluate(wall, js);
    }
}

pub fn destroyed(label: &str) -> bool {
    let Some(wall) = number(label) else {
        return false;
    };
    crate::runtime::frames::close(wall);
    TRACKS.with_borrow_mut(|tracks| tracks.remove(&wall));
    FOCUSED.with_borrow_mut(|order| order.retain(|other| *other != wall));
    if let Some(entry) = VIEWS.with_borrow_mut(|views| views.remove(&wall)) {
        if !entry.closing {
            entry.bridge.wall_closed(wall);
        }
    }
    true
}

pub fn shutdown(app: &tauri::AppHandle) {
    crate::runtime::frames::close(MAIN);
    for wall in SECONDARY {
        crate::runtime::frames::close(wall);
    }
    if !CLOSING.replace(true) {
        let walls: Vec<u8> = VIEWS.with_borrow(|views| views.keys().copied().collect());
        for wall in walls {
            record(app, wall);
        }
    }
    VIEWS.with_borrow(|views| {
        for entry in views.values() {
            entry.bridge.walls_quit();
        }
    });
    drop(VIEWS.with_borrow_mut(std::mem::take));
    TRACKS.with_borrow_mut(BTreeMap::clear);
    for (label, window) in app.windows() {
        if number(&label).is_some() {
            let _ = window.destroy();
        }
    }
}


