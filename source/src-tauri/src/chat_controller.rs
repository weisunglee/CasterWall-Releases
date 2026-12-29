use crate::{account, chat, preferences_window};
use tauri::Manager;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{Interface, Result, HSTRING},
    Win32::Foundation::{E_FAIL, RECT},
};

pub struct View(ICoreWebView2Controller);

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Close();
        }
    }
}

impl View {
    pub fn set_visible(&self, visible: bool) -> Result<()> {
        unsafe { self.0.SetIsVisible(visible) }
    }
    pub fn evaluate_script(&self, script: &str) -> Result<()> {
        unsafe {
            self.0
                .CoreWebView2()?
                .ExecuteScript(&HSTRING::from(script), None)
        }
    }
    pub fn resize(&self, size: tauri::PhysicalSize<u32>) {
        unsafe {
            let _ = self.0.SetBounds(RECT {
                left: 0,
                top: 0,
                right: size.width as i32,
                bottom: size.height as i32,
            });
        }
    }
}

pub fn start(
    window: &tauri::Window,
    bridge: &account::Bridge,
    login: Option<&str>,
    page: &str,
    key: &str,
    init: &str,
) -> Result<()> {
    let env: ICoreWebView2Environment10 = account::chat_environment().ok_or(E_FAIL)?.cast()?;
    let hwnd = window.hwnd().map_err(|_| E_FAIL)?;
    let (window, bridge, login, page, key, init) = (
        window.clone(),
        bridge.clone(),
        login.map(str::to_owned),
        page.to_owned(),
        key.to_owned(),
        init.replace(
            "window.ipc.postMessage",
            "window.chrome.webview.postMessage",
        ),
    );
    unsafe {
        let opts = env.CreateCoreWebView2ControllerOptions()?;
        opts.SetIsInPrivateModeEnabled(true)?;
        bridge.diagnostic("chat_window", "controller_requested");
        env.CreateCoreWebView2ControllerWithOptions(
            hwnd,
            &opts,
            &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |status, controller| {
                    let view = controller.map(View);
                    if !login.as_ref().map_or_else(
                        || preferences_window::active(&key),
                        |name| chat::pending(name, &key),
                    ) {
                        return Ok(());
                    }
                    let result = (|| {
                        status?;
                        let view = view.ok_or(E_FAIL)?;
                        configure(&view, &bridge, login.as_deref(), &page, &key, &init)?;
                        view.resize(window.inner_size().map_err(|_| E_FAIL)?);
                        view.set_visible(false)?;
                        let core = view.0.CoreWebView2()?;
                        if let Some(name) = &login {
                            chat::register(name, view, bridge.clone());
                        } else {
                            view.set_visible(true)?;
                            preferences_window::register(view);
                            preferences_window::present(&window, true).map_err(|_| E_FAIL)?;
                        }
                        bridge.diagnostic("chat_window", "controller_registered");
                        core.Navigate(&HSTRING::from(&page))
                    })();
                    if let Err(error) = result {
                        bridge
                            .diagnostic("chat_hresult", format!("0x{:08X}", error.code().0 as u32));
                        if let Some(name) = &login {
                            chat::pending_failed(window.app_handle(), &bridge, name, &key);
                        } else {
                            preferences_window::failed(window.app_handle(), &bridge);
                        }
                    }
                    Ok(())
                },
            )),
        )
    }
}

unsafe fn configure(
    view: &View,
    bridge: &account::Bridge,
    login: Option<&str>,
    page: &str,
    key: &str,
    init: &str,
) -> Result<()> {
    let core = view.0.CoreWebView2()?;
    let target = page.to_owned();
    let started = login
        .zip(Some(key))
        .map(|(login, key)| (login.to_owned(), key.to_owned()));
    core.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut uri = Default::default();
                args.Uri(&mut uri)?;
                let allowed = take_pwstr(uri) == target;
                args.SetCancel(!allowed)?;
                if allowed {
                    if let Some((login, key)) = &started {
                        crate::chat::invalidate_opacity(login, key);
                    }
                }
            }
            Ok(())
        })),
        &mut 0,
    )?;
    core.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
            if let Some(args) = args {
                args.SetHandled(true)?;
            }
            Ok(())
        })),
        &mut 0,
    )?;
    core.add_PermissionRequested(
        &PermissionRequestedEventHandler::create(Box::new(|_, args| {
            if let Some(args) = args {
                args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
            }
            Ok(())
        })),
        &mut 0,
    )?;
    core.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
        &DownloadStartingEventHandler::create(Box::new(|_, args| {
            if let Some(args) = args {
                args.SetCancel(true)?;
            }
            Ok(())
        })),
        &mut 0,
    )?;
    let (page, key, login, ui) = (
        page.to_owned(),
        key.to_owned(),
        login.map(str::to_owned),
        bridge.clone(),
    );
    let opacity_target = (login.clone(), key.clone(), page.clone());
    core.add_WebMessageReceived(
        &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut uri = Default::default();
                args.Source(&mut uri)?;
                let source = take_pwstr(uri);
                if source == page {
                    let mut msg = Default::default();
                    args.TryGetWebMessageAsString(&mut msg)?;
                    if login.is_none() {
                        ui.settings_request(&source, &key, &take_pwstr(msg));
                    } else if !ui.chat_request(
                        &source,
                        &page,
                        &key,
                        &take_pwstr(msg),
                        login.as_deref(),
                        crate::account::MAIN,
                    ) {
                        ui.diagnostic("chat_ipc", "rejected");
                    }
                }
            }
            Ok(())
        })),
        &mut 0,
    )?;

    let script = HSTRING::from(init);
    let ui = bridge.clone();
    core.add_NavigationCompleted(
        &NavigationCompletedEventHandler::create(Box::new(move |core, args| {
            if let Some(args) = args {
                let mut success = Default::default();
                args.IsSuccess(&mut success)?;
                if !success.as_bool() {
                    let mut status = Default::default();
                    args.WebErrorStatus(&mut status)?;
                    ui.diagnostic("chat_navigation_error", status.0.to_string());
                    return Ok(());
                }
            }
            ui.diagnostic("chat_route", "finished");
            if let Some(core) = core {
                core.ExecuteScript(&script, None)?;
                if let (Some(login), key, page) = &opacity_target {
                    if let Some(opacity) = crate::chat::bind_opacity(login, key, page) {
                        core.ExecuteScript(
                            &HSTRING::from(opacity.replace(
                                "window.ipc.postMessage",
                                "window.chrome.webview.postMessage",
                            )),
                            None,
                        )?;
                    }
                }
            }
            Ok(())
        })),
        &mut 0,
    )
}
