#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod emfont;
mod font_cache;
mod fonts;
mod vault;
mod viewer;
mod wall;
#[cfg(target_os = "macos")]
mod wall_occlusion;
mod wall_place;
mod wall_window;
mod whispers;

mod account;
mod app_log;
mod archive;
mod channel_groups;
mod chat;
mod chat_history;
mod chat_media;
mod cleanup;
mod clip_playback;
mod eventsub;
mod gql;
mod gql_chatters;
mod guest;
mod live_chat;
mod locale;
mod oauth;
mod playback;
mod preferences_window;
mod raid_watch;
mod runtime;
mod saved;
mod settings;
mod storage;

mod twitch;
mod twitch_window;
#[cfg(any(windows, test))]
mod update_cleanup;
mod updates;
mod window_opacity;
mod window_pin;

#[cfg(windows)]
mod chat_controller;
#[cfg(windows)]
mod player_menu;

fn diagnostic_size(window: &tauri::Window) -> Option<tauri::PhysicalSize<u32>> {
    #[cfg(target_os = "macos")]
    if let Ok(native) = window.ns_window() {
        if !native.is_null() {
            let native = unsafe { &*native.cast::<objc2_app_kit::NSWindow>() };
            let size = native.frame().size;
            let scale = native.backingScaleFactor();
            return Some(tauri::PhysicalSize::new(
                (size.width * scale).round() as u32,
                (size.height * scale).round() as u32,
            ));
        }
    }
    window.inner_size().ok()
}

fn record_window(
    app: &tauri::AppHandle,
    label: &str,
    event: &tauri::WindowEvent,
    last: &mut std::collections::HashMap<(String, &'static str), std::time::Instant>,
) {
    use tauri::Manager;
    let Some(log) = app_log::active() else {
        return;
    };
    let kind = match label {
        "main" => "main",
        "settings" => "settings",
        _ if wall_window::number(label).is_some() => "wall",
        _ if label.starts_with("chat-") => "chat",
        _ => return,
    };
    let code = match event {
        tauri::WindowEvent::Moved(_) => "moved",
        tauri::WindowEvent::Resized(_) => "resized",
        tauri::WindowEvent::ScaleFactorChanged { .. } => "scale_changed",
        tauri::WindowEvent::Focused(true) => "focused",
        tauri::WindowEvent::Destroyed => "closed",
        _ => return,
    };
    let now = std::time::Instant::now();
    if code == "closed" {
        last.retain(|(known, _), _| known != label);
    } else {
        if last
            .get(&(label.to_owned(), code))
            .is_some_and(|previous| now.duration_since(*previous).as_millis() < 750)
        {
            return;
        }
        last.insert((label.to_owned(), code), now);
    }
    let window = app.get_window(label);
    let scale = window.as_ref().and_then(|view| view.scale_factor().ok());
    let size = window.as_ref().and_then(diagnostic_size);
    let fullscreen = window.as_ref().and_then(|view| view.is_fullscreen().ok());
    let monitor = window
        .as_ref()
        .and_then(|view| view.current_monitor().ok().flatten());
    log.fields(app_log::Level::Info, "window", code, serde_json::json!({
        "kind":kind,"wall":wall_window::number(label),"scale":scale,"width":size.map(|size|size.width),
        "height":size.map(|size|size.height),"fullscreen":fullscreen,
        "monitor_x":monitor.as_ref().map(|monitor|monitor.position().x),
        "monitor_y":monitor.as_ref().map(|monitor|monitor.position().y),
    }));
}

fn startup_message(error: storage::StartupError) -> String {
    let english = match error {
        storage::StartupError::InUse => locale::msg("CasterWall is still running. Close it before reopening."),
        storage::StartupError::DataFolder => locale::msg("Cannot access the CasterWall data folder. Check the drive, folder and permissions before reopening."),
    };
    let translated = locale::translate(locale::Locale::ZhTw, english);
    if translated == english {
        english.to_owned()
    } else {
        format!("{english}\n{translated}")
    }
}





async fn finish_account_requests() {
    tokio::join!(eventsub::shutdown_for_exit(), twitch::wait_for_refreshes());
}

fn wait_for_account_cleanup(cleanup: std::sync::mpsc::Receiver<()>) -> bool {
    cleanup
        .recv_timeout(std::time::Duration::from_millis(1200))
        .is_ok()
}



fn main() {
    let startup = std::time::Instant::now();
    let previous_panic = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(log) = app_log::active() {
            log.event(app_log::Level::Error, "app", "panic", None);
            log.flush_on_exit();
        }
        previous_panic(info);
    }));
    let request = storage::request();
    let window_diagnostics = std::sync::Mutex::new(std::collections::HashMap::new());
    let trailing_sizes =
        std::sync::Mutex::new(std::collections::HashMap::<String, tokio::task::AbortHandle>::new());
    let app = tauri::Builder::default()
        .on_window_event(move |window, event| {
            use tauri::Manager;
            if let tauri::WindowEvent::Resized(size) = event {
                #[cfg(windows)]
                if window.is_minimized().unwrap_or(false) {
                    let wall=if window.label()=="main"{Some(account::MAIN)}else{wall_window::number(window.label())};
                    if let Some(wall)=wall{runtime::frames::suspend(wall, true, true);}
                }
                let mut pending = trailing_sizes.lock().unwrap();
                if let Some(task) = pending.remove(window.label()) { task.abort(); }
                let window = window.clone();
                let size = *size;
                let label = window.label().to_owned();
                let task = tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(750)).await;
                    let view = window.clone();
                    let _ = window.run_on_main_thread(move || {
                        if let Some(log) = app_log::active() {
                            let kind = match view.label() {
                                "main" => "main", "settings" => "settings",
                                label if wall_window::number(label).is_some() => "wall",
                                label if label.starts_with("chat-") => "chat",
                                _ => return,
                            };
                            let size = diagnostic_size(&view).unwrap_or(size);
                            log.fields(app_log::Level::Info, "window", "resize_settled", serde_json::json!({
                                "kind":kind,"wall":wall_window::number(view.label()),"width":size.width,
                                "height":size.height,"scale":view.scale_factor().ok(),
                            }));
                        }
                    });
                });
                pending.insert(label, task.inner().abort_handle());
            } else if matches!(event, tauri::WindowEvent::Destroyed) {
                if let Some(task) = trailing_sizes.lock().unwrap().remove(window.label()) { task.abort(); }
            }
            record_window(
                window.app_handle(),
                window.label(),
                event,
                &mut window_diagnostics.lock().unwrap(),
            );
        })
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(tauri::generate_context!())
        .expect("failed to initialize CasterWall");

    use tauri::Manager;
    let base = settings::app_directory(app.path().local_data_dir().expect("local data directory"));
    let system = settings::app_directory(app.path().cache_dir().expect("cache directory"));
    let paths = match storage::startup(&base, &system, request) {
        Ok(paths) => paths,
        Err(error) => {
            rfd::MessageDialog::new()
                .set_title("CasterWall")
                .set_description(startup_message(error))
                .show();
            return;
        }
    };
    let existing = [&base, &paths.root, &paths.shared]
        .into_iter()
        .any(|dir| settings::has_existing_data(dir));
    let has_language = settings::read::<String>(&paths.shared.join(locale::FILE))
        .and_then(|tag| locale::Locale::parse(&tag))
        .is_some();
    eventsub::startup(&base);
    whispers::startup(&base);
    let cache = storage::cache(&base, &system, &paths);
    let hub = playback::Hub::new();
    let server = tauri::async_runtime::block_on(viewer::Server::start(
        cache.join("fonts"),
        paths.shared.clone(),
        hub.clone(),
    ))
    .expect("failed to start local viewing page");
    let mut archive = None;
    app.run(move |app, event| match event {
        tauri::RunEvent::Ready => {
            if account::initialize_player(&paths.root, existing || has_language).is_err() {
                rfd::MessageDialog::new()
                    .set_title("CasterWall")
                    .set_description(startup_message(storage::StartupError::DataFolder))
                    .show();
                app.exit(1);
                return;
            }
            locale::load(&paths.shared, existing);
            #[cfg(all(target_os = "macos", not(dev)))]
            if !confirm_privacy(&paths.shared) {
                app.exit(0);
                return;
            }
            let config = &app.config().app.windows[0];
            {
                #[cfg(windows)]
                let opacity_class = window_opacity::prepare_class(app);
                let window = tauri::window::WindowBuilder::from_config(app, config)
                    .and_then(|builder| {
                        #[cfg(windows)]
                        let builder = {
                            let builder = builder.drag_and_drop(false);
                            if opacity_class.as_ref().is_some_and(|(_, registered)| *registered) {
                                builder.window_classname(window_opacity::CLASS)
                            } else {
                                builder
                            }
                        };
                        builder
                            .visible(false)
                            .title(format!("CasterWall {}", app.package_info().version))
                            .build()
                    })
                    .expect("failed to open viewer window");
                #[cfg(windows)]
                if let Some((template, _)) = opacity_class {
                    let _ = template.destroy();
                }
                window_opacity::start_main(&window, account::initial_transparency(&paths.root));
                let page = server.url();
                let bridge = account::Bridge::start(
                    app,
                    page.clone(),
                    base.clone(),
                    &paths,
                    cache.clone(),
                    hub.clone(),
                );
                archive = Some(bridge.archive.clone());
                let on_request = bridge.clone();
                let on_load = bridge.clone();
                let view = wall_window::attach(
                    &window,
                    &bridge.profile(),
                    &page,
                    &page,
                    false,
                    move |source, body| on_request.request(source, body),
                    move |url| on_load.loaded(url),
                )
                .expect("failed to open viewing page");
                #[cfg(windows)]
                let _ = player_menu::install(&view, {
                    let bridge = bridge.clone();
                    move |js| bridge.script(js)
                });
                account::attach(view);
                window.show().expect("failed to show viewer window");
                let _ = window.set_focus();
                bridge.loaded(&page);
                bridge.chat_diagnostics.log.fields(
                    app_log::Level::Info,
                    "app",
                    "main_view_ready",
                    serde_json::json!({"startup_ms":startup.elapsed().as_millis() as u64}),
                );
            }
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Focused(true),
            ..
        } => wall_window::focused(&label),
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_),
            ..
        } if wall_window::number(&label).is_some() => wall_window::moved(app, &label),
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Resized(size),
            ..
        } if label == "settings" => {
            #[cfg(windows)]
            preferences_window::resize(size);
            #[cfg(not(windows))]
            let _ = size;
            preferences_window::geometry_changed(app, true, false);
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: event @ (tauri::WindowEvent::Moved(_) | tauri::WindowEvent::ScaleFactorChanged { .. }),
            ..
        } if label == "settings" => preferences_window::geometry_changed(
            app, false, matches!(event, tauri::WindowEvent::ScaleFactorChanged { .. }),
        ),
        #[cfg(windows)]
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Resized(size),
            ..
        } => {
            if label.starts_with("chat-") {
                chat::resize(&label, size)
            }
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { .. },
            ..
        } if wall_window::number(&label).is_some() => wall_window::closing(app, &label),
        #[cfg(target_os = "macos")]
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { api, .. },
            ..
        } if matches!(label.as_str(), "settings" | "main")
            && preferences_window::flush_before_close(app, label == "main") =>
        {
            api.prevent_close();
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { .. },
            ..
        } if label == "main" => {
            use tauri::Manager;
            preferences_window::destroyed();
            if let Some(window) = app.get_window("settings") {
                let _ = window.destroy();
            }
            twitch_window::close(app);
            wall_window::shutdown(app);
            chat::shutdown(app);
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Destroyed,
            ..
        } => {
            if label == "main" {
                wall_window::shutdown(app);
                chat::shutdown(app);
                app.exit(0);
            } else if label == twitch_window::LABEL {
                twitch_window::destroyed();
            } else if label == "settings" {
                preferences_window::destroyed();
            } else if !wall_window::destroyed(&label) {
                chat::destroyed(&label);
            }
        }
        tauri::RunEvent::ExitRequested { .. } => {
            preferences_window::flush_opacity();
            preferences_window::flush_size();
            wall_window::shutdown(app);
        }
        tauri::RunEvent::Exit => {
            let (finished, cleanup) = std::sync::mpsc::channel();
            let account_cleanup = tauri::async_runtime::spawn(async move {
                finish_account_requests().await;
                let _ = finished.send(());
            });
            runtime::quiesce_for_exit();
            if !wait_for_account_cleanup(cleanup) {
                account_cleanup.abort();
                if let Some(log) = app_log::active() {
                    log.event(
                        app_log::Level::Warn,
                        "account",
                        "exit_wait_abandoned",
                        Some(("timeout_ms", 1200)),
                    );
                }
            }
            preferences_window::flush_color();
            preferences_window::flush_size();
            wall_window::shutdown(app);
            whispers::flush_all();
            runtime::flush_logs();
            if let Some(log) = app_log::active() {
                log.flush_on_exit();
            }
            if let Some(cache) = archive.take() {
                cache.shutdown()
            }
            account::detach();
            server.stop();
        }
        _ => {}
    });
}

#[cfg(all(target_os = "macos", not(dev)))]
fn confirm_privacy(dir: &std::path::Path) -> bool {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSAlert;
    use objc2_foundation::NSString;
    const NOTICE_VERSION: u32 = 12;
    let path = dir.join("privacy-notice.json");
    if crate::settings::read::<u32>(&path) == Some(NOTICE_VERSION) {
        return true;
    }
    let Some(main) = MainThreadMarker::new() else {
        return false;
    };
    if !show_privacy_notice(main) {
        return false;
    }
    if crate::settings::write(&path, &NOTICE_VERSION).is_ok() {
        return true;
    }
    let error = NSAlert::new(main);
    error.setMessageText(&NSString::from_str(locale::tr(
        "Could not save the privacy notice confirmation.",
    )));
    error.runModal();
    false
}

#[cfg(all(target_os = "macos", not(dev)))]
fn show_privacy_notice(main: objc2::MainThreadMarker) -> bool {
    use objc2_app_kit::{
        NSAlert, NSAlertFirstButtonReturn, NSEventModifierFlags, NSFont, NSScreen, NSTextView,
    };
    use objc2_foundation::{NSSize, NSString};

    let alert = NSAlert::new(main);
    alert.setMessageText(&NSString::from_str(locale::tr("CasterWall Privacy Notice")));
    let notice = match locale::current() {
        locale::Locale::ZhTw => include_str!("../gen/installer/Privacy-zh-TW.txt"),
        locale::Locale::En => include_str!("../gen/installer/Privacy-en.txt"),
    }
    .trim_start_matches('\u{feff}');
    let body = notice.split_once("\n\n").map_or(notice, |(_, body)| body);
    let agree = alert.addButtonWithTitle(&NSString::from_str(locale::tr("Agree and continue")));
    agree.setKeyEquivalent(&NSString::from_str("\r"));
    agree.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
    let quit = alert.addButtonWithTitle(&NSString::from_str(locale::tr("Quit")));
    quit.setKeyEquivalent(&NSString::from_str("\u{1b}"));
    alert.setInformativeText(&NSString::from_str(locale::tr(
        "⌘ Return to agree and continue, Esc to quit",
    )));

    let window = alert.window();
    let Some(screen) = window.screen().or_else(|| NSScreen::mainScreen(main)) else {
        return false;
    };
    let available = screen.visibleFrame().size;
    let scroll = NSTextView::scrollableTextView(main);
    let Some(text) = scroll
        .documentView()
        .and_then(|view| view.downcast::<NSTextView>().ok())
    else {
        return false;
    };
    text.setEditable(false);
    text.setSelectable(true);
    text.setFont(Some(&NSFont::systemFontOfSize(14.0)));
    text.setTextContainerInset(NSSize::new(8.0, 10.0));
    scroll.setHasHorizontalScroller(false);
    scroll.setHasVerticalScroller(true);
    let width = (available.width - 80.0).clamp(240.0, 580.0);
    scroll.setFrameSize(NSSize::new(width, 80.0));
    alert.setAccessoryView(Some(&scroll));
    alert.layout();
    let fixed_height = window.frame().size.height - scroll.frame().size.height;
    let height = (available.height - fixed_height - 32.0).min(440.0);
    if height <= 0.0 || window.frame().size.width > available.width {
        return false;
    }
    scroll.setFrameSize(NSSize::new(width, height));
    alert.layout();
    text.setString(&NSString::from_str(body));
    window.setInitialFirstResponder(Some(&text));
    alert.runModal() == NSAlertFirstButtonReturn
}
