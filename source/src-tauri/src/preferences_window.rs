#[cfg(target_os = "macos")]
pub mod color_panel;
mod placement;
pub(crate) mod size;

use crate::account::Bridge;
use std::{cell::RefCell, sync::Mutex};
use tauri::{AppHandle, Manager};

#[cfg(windows)]
type View = crate::chat_controller::View;
#[cfg(not(windows))]
type View = wry::WebView;

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    static DOCUMENT: RefCell<String> = const { RefCell::new(String::new()) };
    static OPACITY_SAVE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    static OPACITY_TIMER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static KEY: RefCell<String> = const { RefCell::new(String::new()) };
}

type PendingColor = (&'static str, Box<dyn FnOnce() + Send>);
static PENDING_COLOR: Mutex<Option<PendingColor>> = Mutex::new(None);

pub fn stage_color(kind: &'static str, save: impl FnOnce() + Send + 'static) {
    *PENDING_COLOR.lock().unwrap() = Some((kind, Box::new(save)));
}

pub fn clear_color(kind: &str) {
    let mut pending = PENDING_COLOR.lock().unwrap();
    if pending.as_ref().is_some_and(|(name, _)| *name == kind) {
        *pending = None;
    }
}

pub fn flush_color() {
    let pending = PENDING_COLOR.lock().unwrap().take();
    if let Some((_, save)) = pending {
        save();
    }
}

pub fn stage_opacity(app: &AppHandle, save: impl FnOnce() + 'static) {
    OPACITY_SAVE.with_borrow_mut(|pending| *pending = Some(Box::new(save)));
    if OPACITY_TIMER.replace(true) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
        let _ = app.run_on_main_thread(|| {
            OPACITY_TIMER.set(false);
            flush_opacity();
        });
    });
}

pub fn flush_opacity() {
    if let Some(save) = OPACITY_SAVE.with_borrow_mut(Option::take) {
        save();
    }
}

pub fn active(key: &str) -> bool {
    !key.is_empty() && KEY.with_borrow(|current| current == key)
}

pub fn set_document(id: &str) {
    if !current_document(id) {
        flush_color();
        flush_opacity();
        crate::window_opacity::new_settings_document();
        #[cfg(target_os = "macos")]
        color_panel::close();
        crate::runtime::discard_review();
        DOCUMENT.with_borrow_mut(|current| id.clone_into(current));
    }
}

pub fn current_document(id: &str) -> bool {
    !id.is_empty() && DOCUMENT.with_borrow(|current| current == id)
}

#[cfg(target_os = "macos")]
pub fn flush_before_close(app: &AppHandle, closing_main: bool) -> bool {
    let key = KEY.with_borrow(Clone::clone);
    if key.is_empty() || DOCUMENT.with_borrow(String::is_empty) {
        return false;
    }
    let (sent, mut received) = tokio::sync::mpsc::channel(1);
    let queued = VIEW.with_borrow(|slot| {
        slot.as_ref().is_some_and(|view| {
            view.evaluate_script_with_callback(
                "window.dispatchEvent(new Event('cw-flush-colors'))",
                move |_| {
                    let _ = sent.try_send(());
                },
            )
            .is_ok()
        })
    });
    if !queued {
        return false;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = tokio::time::timeout(std::time::Duration::from_secs(1), received.recv()).await;
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if active(&key) {
                destroyed();
                if let Some(window) = handle.get_window("settings") {
                    let _ = window.destroy();
                }
            }
            if closing_main {
                if let Some(window) = handle.get_window("main") {
                    let _ = window.close();
                }
            }
        });
    });
    true
}

pub fn destroyed() {
    size::close();
    flush_opacity();
    flush_color();
    #[cfg(target_os = "macos")]
    color_panel::close();
    crate::runtime::discard_review();
    DOCUMENT.with_borrow_mut(String::clear);
    KEY.with_borrow_mut(String::clear);
    VIEW.with_borrow_mut(Option::take);
}

pub fn register(view: View) {
    VIEW.with_borrow_mut(|slot| *slot = Some(view));
}

#[cfg(windows)]
pub fn resize(size: tauri::PhysicalSize<u32>) {
    VIEW.with_borrow(|slot| {
        if let Some(view) = slot {
            view.resize(size)
        }
    });
}

pub fn geometry_changed(app: &AppHandle, resized: bool, scale_changed: bool) {
    if let Some(window) = app.get_window("settings") {
        size::changed(
            window,
            resized,
            scale_changed,
            KEY.with_borrow(Clone::clone),
        );
    }
}

pub fn flush_size() {
    size::flush();
}

pub fn send(app: &AppHandle, page: &str, script: String) {
    let page = serde_json::to_string(&format!("{page}?settings")).unwrap();
    let _ = app.run_on_main_thread(move || {
        VIEW.with_borrow(|slot| {
            if let Some(view) = slot {
                let _ = view.evaluate_script(&format!(
                    "if(self===top && location.href==={page}){{{script}}}"
                ));
            }
        })
    });
}

pub fn failed(app: &AppHandle, bridge: &Bridge) {
    destroyed();
    if let Some(window) = app.get_window("settings") {
        let _ = window.destroy();
    }
    bridge.script("window.dispatchEvent(new Event('cw-settings-error'))".into());
}

pub fn present(window: &tauri::Window, first: bool) -> tauri::Result<()> {
    placement::place(window, first, first.then(size::saved).flatten())?;
    if window.is_minimized()? {
        window.unminimize()?;
    }
    window.show()?;
    size::presented(window);
    let _ = window.set_focus();
    Ok(())
}

pub fn open(app: &AppHandle, bridge: &Bridge, page: &str, about: bool) -> Result<(), &'static str> {
    if let Some(window) = app.get_window("settings") {
        if about {
            send(
                app,
                page,
                "window.casterAbout=true;window.dispatchEvent(new Event('cw-about'));".into(),
            );
        }
        if VIEW.with_borrow(Option::is_some) {
            present(&window, false).map_err(|_| "show")?;
        }
        return Ok(());
    }
    let key = crate::oauth::random()?;
    let page = format!("{page}?settings");
    let init = script(&page, &key, about);
    let window = tauri::window::WindowBuilder::new(app, "settings")
        .title(crate::locale::tr("CasterWall · Settings"))
        .inner_size(size::DEFAULT_SIZE.0, size::DEFAULT_SIZE.1)
        .min_inner_size(size::MINIMUM.0, size::MINIMUM.1)
        .visible(false)
        .build()
        .map_err(|_| "window")?;
    bridge.chat_diagnostics.log.fields(
        crate::app_log::Level::Info,
        "window",
        "opened",
        serde_json::json!({"kind":"settings","scale":window.scale_factor().ok()}),
    );
    KEY.with_borrow_mut(|current| *current = key.clone());
    size::open(bridge.default_dir());
    #[cfg(windows)]
    crate::chat_controller::start(&window, bridge, None, &page, &key, &init)
        .map_err(|_| "controller")?;
    #[cfg(not(windows))]
    {
        let ui = bridge.clone();
        let target = page.clone();
        let view = wry::WebViewBuilder::new()
            .with_incognito(true)
            .with_initialization_script_for_main_only(&init, true)
            .with_url(&page)
            .with_navigation_handler(move |url| url == target)
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_permission_handler(|_| wry::PermissionResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_ipc_handler(move |req| {
                ui.settings_request(&req.uri().to_string(), &key, req.body())
            })
            .build(&window)
            .map_err(|_| "webview")?;
        register(view);
        present(&window, true).map_err(|_| "show")?;
    }
    Ok(())
}

pub(crate) fn script(page: &str, key: &str, about: bool) -> String {
    let source = serde_json::to_string(page).unwrap();
    let token = serde_json::to_string(key).unwrap();
    format!(
        r#"if(self===top && location.href==={source} && !window.casterAccount){{
        const send = data => window.ipc.postMessage(JSON.stringify({{key:{token},...data}}));
        window.casterAbout = {about};
        window.casterArchive = archive => send({{archive}});
        window.casterAccount = command => send({{command}});
        const id = crypto.randomUUID();
        window.casterColorPanel = (session,color) => send({{color_panel:{{id,session,color}}}});
        window.casterPendingColor = (kind,value) => {{
            if (kind === 'player_preferences') send({{player_preferences:{{id,value,pending:true}}}});
            if (kind === 'chat_preferences') send({{chat_preferences:{{id,value,pending:true}}}});
        }};
        window.casterPlugins = value => send({{plugins:{{id,value}}}});
        window.casterLoadPlayer = (request, preferences) => {{
            if(request !== id || window.casterPlayer) return;
            Object.defineProperty(window,'__cwOpacity',{{value:Object.assign((opacity,sequence)=>send({{opacity,sequence,document:id}}),{{document:id}})}});
            window.casterPlayer = {{preferences,save:value=>send({{player_preferences:{{id,value}}}})}};
            window.dispatchEvent(new Event('cw-ready'));
        }};
        const requestPlayer = () => send({{player_request:id}});
        if(document.readyState === 'loading') window.addEventListener('DOMContentLoaded', requestPlayer, {{once:true}});
        else requestPlayer();
        window.casterLiveChat = request => {{if(request.action==='preferences') send({{chat_preferences:request.value}})}};
        window.dispatchEvent(new Event('cw-ready'));
    }}"#
    )
}


