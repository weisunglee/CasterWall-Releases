use super::{emit, Bridge, WALLS};
use serde_json::json;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tauri::Manager;
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS},
    UI::WindowsAndMessaging::{
        GetWindow, GetWindowLongW, IsIconic, IsWindowVisible, GWL_EXSTYLE, GW_HWNDPREV,
        WS_EX_LAYERED, WS_EX_TRANSPARENT,
    },
};

fn attribute<T: Default>(window: HWND, key: i32) -> Option<T> {
    let mut value = T::default();
    let result = unsafe {
        DwmGetWindowAttribute(
            window,
            key as u32,
            (&mut value as *mut T).cast(),
            std::mem::size_of::<T>() as u32,
        )
    };
    (result >= 0).then_some(value)
}

pub(super) fn hidden(window: HWND) -> bool {
    unsafe {
        IsIconic(window) != 0
            || IsWindowVisible(window) == 0
            || attribute::<u32>(window, DWMWA_CLOAKED).unwrap_or(0) != 0
    }
}

pub(super) fn covered(window: HWND) -> bool {
    unsafe {
        let Some(bounds) = attribute::<RECT>(window, DWMWA_EXTENDED_FRAME_BOUNDS) else {
            return false;
        };
        let mut next = window;
        for _ in 0..256 {
            next = GetWindow(next, GW_HWNDPREV);
            if next.is_null() {
                break;
            }
            if IsWindowVisible(next) == 0
                || IsIconic(next) != 0
                || GetWindowLongW(next, GWL_EXSTYLE) as u32 & (WS_EX_LAYERED | WS_EX_TRANSPARENT)
                    != 0
                || attribute::<u32>(next, DWMWA_CLOAKED).unwrap_or(0) != 0
            {
                continue;
            }
            if let Some(rect) = attribute::<RECT>(next, DWMWA_EXTENDED_FRAME_BOUNDS) {
                if rect.left <= bounds.left
                    && rect.top <= bounds.top
                    && rect.right >= bounds.right
                    && rect.bottom >= bounds.bottom
                {
                    return true;
                }
            }
        }
    }
    false
}

pub(super) struct Observation(tauri::async_runtime::JoinHandle<()>, Arc<AtomicBool>);
impl Drop for Observation {
    fn drop(&mut self) {
        self.0.abort()
    }
}

pub(super) fn retry_when_visible(wall: u8) {
    WALLS.with(|walls| {
        if let Ok(walls) = walls.try_borrow() {
            if let Some(observer) = walls.get(&wall).and_then(|state| state.observer.as_ref()) {
                observer.1.store(true, Ordering::Relaxed);
            }
        }
    });
}

pub(super) fn observe(bridge: Bridge, wall: u8, session: String) -> Option<Observation> {
    let label = if wall == crate::account::MAIN {
        "main".to_owned()
    } else {
        crate::wall_window::label(wall)
    };
    let hwnd = bridge.app().get_window(&label)?.hwnd().ok()?.0 as usize;
    let generation = Arc::new(AtomicBool::new(false));
    let current = generation.clone();
    Some(Observation(
        tauri::async_runtime::spawn(async move {
            let mut last = None;
            loop {
                let hidden = hidden(hwnd as HWND);
                let covered = hidden || covered(hwnd as HWND);
                let retry = !covered && current.swap(false, Ordering::Relaxed);
                if last != Some((hidden, covered)) || retry {
                    last = Some((hidden, covered));
                    let handle = bridge.clone();
                    let key = session.clone();
                    let event = current.clone();
                    if bridge
                    .app()
                    .run_on_main_thread(move || {
                        WALLS.with_borrow_mut(|walls| {
                            if let Some(state) = walls
                                .get_mut(&wall)
                                .filter(|s| s.session == key && s.observer.as_ref().is_some_and(|o|Arc::ptr_eq(&o.1,&event)))
                            {
                                state.covered = covered;
                                for slot in state.slots.values_mut() {
                                    if hidden || (covered && slot.view.as_ref().is_some_and(|player| !player.autoplay())) {
                                        slot.view = None;
                                    }
                                }
                                emit(&handle, wall, json!({"session":key,"covered":covered,"tokens":state.slots.keys().collect::<Vec<_>>()}));
                            }
                        });
                    })
                    .is_err()
                {
                    break;
                }
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }),
        generation,
    ))
}

pub(super) fn serve(
    view: &wry::WebView,
    page: &str,
    policy: &str,
    body: &str,
) -> windows::core::Result<()> {
    use webview2_com::{
        take_pwstr, Microsoft::Web::WebView2::Win32::COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
        WebResourceRequestedEventHandler,
    };
    use windows::{core::HSTRING, Win32::UI::Shell::SHCreateMemStream};
    use wry::WebViewExtWindows;

    let headers = super::view::headers(policy)
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .concat();
    let body = body.as_bytes().to_vec();
    let page = HSTRING::from(page);
    unsafe {
        let environment = view.environment();
        let core = view.controller().CoreWebView2()?;
        core.AddWebResourceRequestedFilter(&page, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT)?;
        core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut uri = Default::default();
                    args.Request()?.Uri(&mut uri)?;
                    if page == take_pwstr(uri).as_str() {
                        let stream = SHCreateMemStream(Some(&body));
                        let response = environment.CreateWebResourceResponse(
                            stream.as_ref(),
                            200,
                            &HSTRING::from("OK"),
                            &HSTRING::from(&headers),
                        )?;
                        args.SetResponse(&response)?;
                    }
                }
                Ok(())
            })),
            &mut 0,
        )
    }
}
