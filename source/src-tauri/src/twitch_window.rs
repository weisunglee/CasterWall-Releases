use std::cell::RefCell;
use tauri::{AppHandle, Manager};

pub const LABEL: &str = "twitch-action";
thread_local! {
    static VIEW: RefCell<Option<(String,wry::WebView)>> = const { RefCell::new(None) };
}

pub fn destroyed() {
    VIEW.with_borrow_mut(Option::take);
}

pub fn close(app: &AppHandle) {
    destroyed();
    if let Some(window) = app.get_window(LABEL) {
        let _ = window.destroy();
    }
}

fn allowed(url: &str, target: &str) -> bool {
    url == target || url == format!("{target}/")
}

pub fn open(app: &AppHandle, login: &str) -> Result<(), ()> {
    if !crate::chat::valid_login(login) {
        return Err(());
    }
    let url = crate::live_chat::TwitchPage::Chat.url(login);
    let window = match app.get_window(LABEL) {
        Some(window) => window,
        None => tauri::window::WindowBuilder::new(app, LABEL)
            .title("Twitch")
            .inner_size(500., 720.)
            .min_inner_size(320., 400.)
            .visible(false)
            .build()
            .map_err(|_| ())?,
    };
    if !VIEW.with_borrow(|view| view.as_ref().is_some_and(|(current, _)| current == &url)) {
        let _ = window.hide();
        destroyed();
        let target = url.clone();
        let builder = wry::WebViewBuilder::new();
        #[cfg(windows)]
        let builder = {
            use wry::WebViewBuilderExtWindows;
            builder.with_profile_name("CasterWall-Twitch")
        };
        let view = builder
            .with_incognito(true)
            .with_devtools(false)
            .with_url(&url)
            .with_navigation_handler(move |next| allowed(&next, &target))
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_permission_handler(|_| wry::PermissionResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .build(&window)
            .map_err(|_| {
                let _ = window.destroy();
            })?;
        VIEW.with_borrow_mut(|slot| *slot = Some((url, view)));
    }
    window
        .set_title(&crate::locale::fmt(
            "Twitch · #{} · Check the signed-in account and act manually",
            &[&login],
        ))
        .map_err(|_| ())?;
    let _ = window.unminimize();
    window
        .show()
        .and_then(|_| window.set_focus())
        .map_err(|_| ())
}


