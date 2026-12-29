use serde::Deserialize;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Dock,
    Retire,
    Popout,
}

pub fn valid_login(login: &str) -> bool {
    (1..=25).contains(&login.len())
        && login
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        && !matches!(
            login,
            "directory"
                | "downloads"
                | "inventory"
                | "jobs"
                | "login"
                | "search"
                | "settings"
                | "signup"
                | "subscriptions"
                | "turbo"
                | "videos"
        )
}

fn embed_url(login: &str) -> String {
    format!("https://www.twitch.tv/embed/{login}/chat?parent=127.0.0.1&darkpopout")
}

pub fn is_embed(url: &str) -> bool {
    url.strip_prefix("https://www.twitch.tv/embed/")
        .and_then(|s| s.split_once('/'))
        .is_some_and(|(login, _)| valid_login(login) && embed_url(login) == url)
}

#[cfg(not(windows))]
type ChatView = wry::WebView;
#[cfg(windows)]
type ChatView = crate::chat_controller::View;
thread_local! {
    static VIEWS: std::cell::RefCell<std::collections::HashMap<String, (ChatView, crate::account::Bridge)>> = Default::default();
}

pub fn shutdown(app: &tauri::AppHandle) {
    CLOSING.with(|closing| closing.set(true));
    clear_session(app);
}

pub fn clear_session(app: &tauri::AppHandle) {
    use tauri::Manager;
    MOUNTS.with_borrow_mut(|mounts| mounts.clear());
    let views = VIEWS.with_borrow_mut(std::mem::take);
    for (_, (_, bridge)) in &views {
        bridge.diagnostic("chat_window", "main_closing");
    }
    drop(views);
    for (label, window) in app.windows() {
        if label.starts_with("chat-") {
            let _ = window.destroy();
        }
    }
}

thread_local! {
    static CLOSING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MOUNTS: std::cell::RefCell<std::collections::HashMap<String, Mount>> = Default::default();
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Pending,
    Mounted,
}

struct Mount {
    key: String,
    stage: Stage,
    opacity: crate::window_opacity::State,
    opacity_document: Option<String>,
}

pub(crate) fn script(guest: bool, source: &str, key: &str, login: &str) -> String {
    let key_json = serde_json::to_string(key).unwrap();
    let source_json = serde_json::to_string(source).unwrap();
    let pin = crate::window_pin::init(key);
    let sources = crate::twitch::search::sources::init(key);
    let visibility = crate::live_chat::viewer_pins::init(key);
    let wall = format!("Object.defineProperty(window,'casterChatWall',{{value:add=>window.ipc.postMessage(JSON.stringify({{key:{key_json},live_chat:{{action:'wallchannel',login:'{login}',add}}}}))}});");
    if guest {
        let hosts = serde_json::json!(crate::runtime::frames::link_hosts());
        let link = format!("Object.defineProperty(window,'casterGuestLink',{{value:(url,play_clip,play_frame)=>window.ipc.postMessage(JSON.stringify({{key:{key_json},live_chat:{{action:'link',login:'{login}',url,play_clip,play_frame}}}}))}}); window.casterFrameLinkHosts = {hosts}; window.dispatchEvent(new CustomEvent('cw-frame-link-hosts',{{detail:window.casterFrameLinkHosts}}));");
        format!("if (self === top && location.href === {source_json} && !window.casterGuest) {{ {pin} {sources} {visibility} {wall} {link} Object.defineProperty(window,'casterGuestChatters',{{value:nonce=>window.ipc.postMessage(JSON.stringify({{key:{key_json},live_chat:{{action:'chatters',login:'{login}',nonce}}}}))}}); Object.defineProperty(window,'casterGuest',{{value:(nonce,guest)=>window.ipc.postMessage(JSON.stringify({{key:{key_json},nonce,guest}}))}}); Object.defineProperty(window,'casterGuestMounted',{{value:()=>window.ipc.postMessage(JSON.stringify({{key:{key_json},live_chat:{{action:'mounted',login:'{login}'}}}}))}}); window.dispatchEvent(new Event('cw-ready')); }}")
    } else {
        format!("if (self === top && location.href === {source_json} && !window.casterLiveChat) {{ {pin} {sources} {visibility} {wall} Object.defineProperty(window,'casterLiveChat',{{value:request=>window.ipc.postMessage(JSON.stringify(request.action === 'preferences' ? {{key:{key_json},chat_preferences:request.value}} : request.action === 'recent' ? {{key:{key_json},recent_emotes:request.item}} : {{key:{key_json},live_chat:request}}))}}); window.dispatchEvent(new Event('cw-ready')); }}")
    }
}

pub(crate) fn stage(login: &str, key: &str) -> Option<Stage> {
    if CLOSING.with(|closing| closing.get()) {
        return None;
    }
    MOUNTS.with_borrow(|mounts| mounts.get(login).filter(|m| m.key == key).map(|m| m.stage))
}

pub(crate) fn with_mounted<T>(login: &str, key: &str, deliver: impl FnOnce() -> T) -> Option<T> {
    matches!(stage(login, key), Some(Stage::Mounted)).then(deliver)
}

pub fn change_opacity(
    app: &tauri::AppHandle,
    login: &str,
    key: &str,
    request: crate::window_opacity::Request,
) -> Option<()> {
    use tauri::Manager;
    if !detached(login) || stage(login, key).is_none() {
        return None;
    }
    let window = app.get_window(&format!("chat-{login}"))?;
    let document = request.document.clone()?;
    let mut state = MOUNTS.with_borrow(|mounts| {
        let mount = mounts.get(login)?;
        (mount.opacity_document.as_deref() == Some(&document)).then_some(mount.opacity)
    })?;
    let reply = state.update(request, |value| {
        crate::window_opacity::apply(&window, value)
    })?;
    MOUNTS.with_borrow_mut(|mounts| {
        mounts
            .get_mut(login)
            .filter(|mount| mount.key == key)?
            .opacity = state;
        Some(())
    })?;
    evaluate(login, &reply.script(&document));
    Some(())
}

pub fn invalidate_opacity(login: &str, key: &str) {
    MOUNTS.with_borrow_mut(|mounts| {
        if let Some(mount) = mounts.get_mut(login).filter(|mount| mount.key == key) {
            mount.opacity_document = None;
        }
    });
}

pub fn opacity_script(page: &str, key: &str, document: &str) -> String {
    let page = serde_json::json!(page);
    let key = serde_json::json!(key);
    let document = serde_json::json!(document);
    format!("if(self===top && location.href==={page} && !window.__cwOpacity){{const id={document};Object.defineProperty(window,'__cwOpacity',{{value:Object.assign((opacity,sequence)=>window.ipc.postMessage(JSON.stringify({{key:{key},opacity,sequence,document:id}})),{{document:id}})}});window.dispatchEvent(new Event('cw-ready'));}}")
}

pub fn bind_opacity(login: &str, key: &str, page: &str) -> Option<String> {
    let document = crate::oauth::random().ok()?;
    MOUNTS.with_borrow_mut(|mounts| {
        let mount = mounts.get_mut(login).filter(|mount| mount.key == key)?;
        if mount.opacity_document.is_some() {
            return None;
        }
        let script = opacity_script(page, key, &document);
        mount.opacity_document = Some(document);
        mount.opacity.new_document();
        Some(script)
    })
}

fn confirm_mount(login: &str, key: &str) -> Option<()> {
    MOUNTS.with_borrow_mut(|mounts| {
        let mount = mounts.get_mut(login).filter(|m| m.key == key)?;
        mount.stage = Stage::Mounted;
        Some(())
    })
}

pub fn mounted(app: &tauri::AppHandle, login: &str, key: &str) -> Option<Stage> {
    use tauri::Manager;
    let previous = stage(login, key)?;
    let label = format!("chat-{login}");
    let window = app.get_window(&label)?;
    if !detached(login) {
        return None;
    }
    if previous == Stage::Pending {
        window.show().ok()?;
        VIEWS.with_borrow(|views| views.get(&label)?.0.set_visible(true).ok())?;
        if !window.is_visible().unwrap_or(false) {
            return None;
        }
        confirm_mount(login, key)?;
        let _ = window.set_focus();
    }
    evaluate(
        login,
        "window.dispatchEvent(new Event('cw-detached-mounted'));",
    );
    Some(previous)
}

fn title(login: &str, locale: crate::locale::Locale) -> String {
    crate::locale::fmt_for(locale, crate::locale::msg("{} · Twitch chat"), &[&login])
}

pub fn update_titles(app: &tauri::AppHandle) {
    use tauri::Manager;
    for (label, window) in app.windows() {
        if let Some(login) = label.strip_prefix("chat-") {
            let _ = window.set_title(&title(login, crate::locale::current()));
        }
    }
}

pub fn destroyed(label: &str) {
    let mount = label
        .strip_prefix("chat-")
        .and_then(|login| MOUNTS.with_borrow_mut(|p| p.remove(login)));
    if let Some((_, bridge)) = VIEWS.with_borrow_mut(|views| views.remove(label)) {
        if let Some(login) = label.strip_prefix("chat-") {
            bridge.archive.wake();
            if !CLOSING.with(|closing| closing.get()) {
                bridge.save_window(login, false);
                if !mount.is_some_and(|m| m.stage == Stage::Pending) {
                    bridge.chat_result(login, None, false);
                } else {
                    bridge.chat_result(
                        login,
                        Some(crate::locale::tr(
                            "The detached chat is not ready yet. Try again.",
                        )),
                        false,
                    );
                }
            }
        }
    }
}

pub fn apply(
    app: &tauri::AppHandle,
    bridge: &crate::account::Bridge,
    page: &str,
    action: Action,
    login: &str,
) -> Result<(), &'static str> {
    use tauri::Manager;
    if CLOSING.with(|closing| closing.get()) {
        return Err(crate::locale::tr("CasterWall is closing."));
    }
    if !valid_login(login) {
        return Err(crate::locale::tr("Invalid Twitch channel."));
    }
    let label = format!("chat-{login}");
    let existing = app.get_window(&label);
    match action {
        Action::Dock | Action::Retire => {
            if let Some(window) = existing {
                let view = VIEWS.with_borrow_mut(|views| views.remove(&label));
                drop(view);
                bridge.archive.wake();
                MOUNTS.with_borrow_mut(|mounts| mounts.remove(login));
                bridge.save_window(login, false);
                window
                    .close()
                    .map_err(|_| crate::locale::tr("Could not close the detached chat."))?;
            }
            Ok(())
        }
        Action::Popout => {
            if let Some(window) = existing {
                if !detached(login)
                    || MOUNTS
                        .with_borrow(|p| p.get(login).is_some_and(|m| m.stage == Stage::Pending))
                {
                    return Ok(());
                }
                let _ = window.unminimize();
                window
                    .show()
                    .map_err(|_| crate::locale::tr("Could not show the chat."))?;
                window
                    .set_focus()
                    .map_err(|_| crate::locale::tr("Could not show the chat."))?;
                bridge.chat_result(login, None, true);
                return Ok(());
            }
            bridge.diagnostic("chat_window", "requested");
            #[cfg(not(windows))]
            let webview_builder = crate::account::chat_builder()
                .ok_or(crate::locale::tr("Could not find the viewer window."))?;
            let builder = tauri::window::WindowBuilder::new(app, &label);
            #[cfg(windows)]
            let builder = builder.window_classname(crate::window_opacity::CLASS);
            let window = builder
                .visible(false)
                .title(title(login, crate::locale::current()))
                .inner_size(380., 640.)
                .min_inner_size(300., 360.)
                .build()
                .map_err(|_| {
                    bridge.diagnostic("chat_window", "native_create_failed");
                    crate::locale::tr(
                        "Could not create the chat window. Try again or open Diagnostics.",
                    )
                })?;
            if let Some(wall) = app.get_window(&bridge.chat_home(login)) {
                if let (Ok(origin), Ok(size), Ok(chat_size), Ok(Some(monitor))) = (
                    wall.outer_position(),
                    wall.outer_size(),
                    window.outer_size(),
                    wall.current_monitor(),
                ) {
                    let area = monitor.work_area();
                    let left = area.position.x;
                    let right = left + area.size.width as i32;
                    let wall_right = origin.x + size.width as i32;
                    let width = chat_size.width as i32;
                    let x = if right - wall_right >= origin.x - left {
                        wall_right
                    } else {
                        origin.x - width
                    };
                    let bottom =
                        area.position.y + area.size.height as i32 - chat_size.height as i32;
                    let _ = window.set_position(tauri::PhysicalPosition::new(
                        x.clamp(left, (right - width).max(left)),
                        origin.y.clamp(area.position.y, bottom.max(area.position.y)),
                    ));
                }
            }
            let opacity =
                crate::window_opacity::start(&window, crate::window_opacity::main_value());
            let guest = bridge.guest_mode();
            let suffix = if guest { "&guest=1" } else { "" };
            let chat_page = format!("{page}?chat={login}{suffix}");
            let key = match crate::oauth::random() {
                Ok(key) => key,
                Err(error) => {
                    let _ = window.destroy();
                    return Err(error);
                }
            };
            let source = chat_page.clone();
            let init = script(guest, &source, &key, login);
            bridge.diagnostic("chat_window", "native_created");
            MOUNTS.with_borrow_mut(|p| {
                p.insert(
                    login.to_owned(),
                    Mount {
                        key: key.clone(),
                        stage: Stage::Pending,
                        opacity: crate::window_opacity::State::new(opacity),
                        opacity_document: None,
                    },
                )
            });
            arm_timeout(app, bridge, login, &key);
            #[cfg(windows)]
            {
                if let Err(error) = crate::chat_controller::start(
                    &window,
                    bridge,
                    Some(login),
                    &chat_page,
                    &key,
                    &init,
                ) {
                    bridge.diagnostic("chat_hresult", format!("0x{:08X}", error.code().0 as u32));
                    pending_failed(app, bridge, login, &key);
                }
                Ok(())
            }
            #[cfg(not(windows))]
            {
                let initial_bridge = init.clone();
                let target_page = chat_page.clone();
                let loaded_page = chat_page.clone();
                let app_handle = app.clone();
                let on_load = bridge.clone();
                let loaded_login = login.to_owned();
                let loaded_key = key.clone();
                let on_request = bridge.clone();
                let channel = login.to_owned();
                let result = webview_builder
                    .with_initialization_script_for_main_only(&initial_bridge, true)
                    .with_on_page_load_handler(move |event, url| {
                        if url != loaded_page {
                            if url != "about:blank" {
                                on_load.diagnostic("chat_route", "unexpected_url");
                            }
                            return;
                        }
                        if matches!(event, wry::PageLoadEvent::Started) {
                            invalidate_opacity(&loaded_login, &loaded_key);
                            on_load.diagnostic("chat_route", "started");
                        }
                        if matches!(event, wry::PageLoadEvent::Finished) {
                            on_load.diagnostic("chat_route", "finished");
                            let login = loaded_login.clone();
                            let init = init.clone();
                            let key = loaded_key.clone();
                            let opacity = bind_opacity(&login, &key, &url);
                            let on_load = on_load.clone();
                            let _ = app_handle.run_on_main_thread(move || {
                                on_load.diagnostic(
                                    "chat_bridge",
                                    if stage(&login, &key).is_some() && evaluate(&login, &init) {
                                        if let Some(script) = opacity {
                                            evaluate(&login, &script);
                                        }
                                        "evaluated"
                                    } else {
                                        "evaluation_failed"
                                    },
                                );
                            });
                        }
                    })
                    .with_visible(false)
                    .with_focused(false)
                    .with_ipc_handler(move |req| {
                        if !on_request.chat_request(
                            &req.uri().to_string(),
                            &source,
                            &key,
                            req.body(),
                            Some(&channel),
                            crate::account::MAIN,
                        ) {
                            on_request.diagnostic("chat_ipc", "rejected");
                        }
                    })
                    .with_navigation_handler(move |next| next == chat_page)
                    .with_download_started_handler(|_, _| false)
                    .with_permission_handler(|_| wry::PermissionResponse::Deny)
                    .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
                    .build(&window);
                match result {
                    Ok(view) if !CLOSING.with(|closing| closing.get()) => {
                        VIEWS.with_borrow_mut(|views| {
                            views.insert(label.clone(), (view, bridge.clone()))
                        });
                        bridge.diagnostic("chat_window", "controller_registered");
                        let navigated = VIEWS.with_borrow(|views| {
                            views
                                .get(&label)
                                .map(|(view, _)| view.load_url(&target_page))
                        });
                        if let Some(Err(error)) = navigated {
                            bridge.chat_webview_error("navigation_failed", &error);
                            MOUNTS.with_borrow_mut(|p| p.remove(login));
                            VIEWS.with_borrow_mut(|views| views.remove(&label));
                            let _ = window.destroy();
                            return Err(crate::locale::tr(
                                "Could not load the detached chat. Try again or open Diagnostics.",
                            ));
                        }
                        bridge.diagnostic("chat_window", "navigation_requested");
                        Ok(())
                    }
                    result => {
                        if let Err(error) = result {
                            bridge.chat_webview_error("webview_failed", &error);
                        }
                        MOUNTS.with_borrow_mut(|p| p.remove(login));
                        let _ = window.destroy();
                        Err(crate::locale::tr(
                            "Could not load the detached chat. Try again or open Diagnostics.",
                        ))
                    }
                }
            }
        }
    }
}

pub fn pending(login: &str, key: &str) -> bool {
    stage(login, key) == Some(Stage::Pending)
}

#[cfg(windows)]
pub fn register(login: &str, view: ChatView, bridge: crate::account::Bridge) {
    VIEWS.with_borrow_mut(|v| v.insert(format!("chat-{login}"), (view, bridge)));
}

pub fn pending_failed(
    app: &tauri::AppHandle,
    bridge: &crate::account::Bridge,
    login: &str,
    key: &str,
) {
    use tauri::Manager;
    if !pending(login, key) {
        return;
    }
    MOUNTS.with_borrow_mut(|p| p.remove(login));
    let label = format!("chat-{login}");
    VIEWS.with_borrow_mut(|v| v.remove(&label));
    bridge.forget_window(login);
    if let Some(window) = app.get_window(&label) {
        let _ = window.destroy();
    }
    bridge.chat_result(
        login,
        Some(crate::locale::tr(
            "The detached chat failed to start. Try again or open Diagnostics.",
        )),
        false,
    );
}

fn arm_timeout(app: &tauri::AppHandle, bridge: &crate::account::Bridge, login: &str, key: &str) {
    let (app, bridge, login, key) = (
        app.clone(),
        bridge.clone(),
        login.to_owned(),
        key.to_owned(),
    );
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
        let ui = app.clone();
        let _ = app.run_on_main_thread(move || {
            if pending(&login, &key) {
                bridge.diagnostic("chat_window", "startup_timeout");
                pending_failed(&ui, &bridge, &login, &key);
            }
        });
    });
}

pub fn detached_logins() -> Vec<String> {
    VIEWS.with_borrow(|views| {
        views
            .keys()
            .filter_map(|label| label.strip_prefix("chat-").map(str::to_owned))
            .collect()
    })
}

pub fn detached(login: &str) -> bool {
    VIEWS.with_borrow(|views| views.contains_key(&format!("chat-{login}")))
}

pub fn evaluate(login: &str, js: &str) -> bool {
    VIEWS.with_borrow(|views| {
        views
            .get(&format!("chat-{login}"))
            .is_some_and(|(view, _)| view.evaluate_script(js).is_ok())
    })
}

#[cfg(windows)]
pub fn resize(label: &str, size: tauri::PhysicalSize<u32>) {
    VIEWS.with_borrow(|v| {
        if let Some((view, _)) = v.get(label) {
            view.resize(size);
        }
    });
}

pub fn broadcast(js: &str) {
    VIEWS.with_borrow(|views| {
        for (view, _) in views.values() {
            let _ = view.evaluate_script(js);
        }
    });
}


