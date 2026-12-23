use crate::{account::Bridge, app_log::Level, settings};
use reqwest::{redirect::Policy, Client, StatusCode, Url};
use serde_json::json;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};

pub(crate) const RELEASES: &str = "https://github.com/weisunglee/CasterWall-Releases/releases";
const NETWORK: &str = "Could not reach the update service. Check your network and try again.";
const INVALID: &str =
    "The update information is incomplete or from an unexpected source. Try again later.";
const MISSING: &str = "No release has been published yet, or this release is missing latest.json.";
const INSTALL: &str =
    "Could not install the update. Make sure the install location is writable and try again.";

pub(crate) const DISMISSED_FILE: &str = "dismissed-update.json";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dismiss {
    #[serde(rename = "key")]
    _key: String,
    dismiss_update: String,
}

impl Dismiss {
    pub(crate) fn save(self, ui: &Bridge) {
        if self.dismiss_update.is_empty() || self.dismiss_update.len() > 128 {
            return;
        }
        let file = ui.default_dir().join(DISMISSED_FILE);
        let (level, reason) = if settings::write(&file, &self.dismiss_update).is_ok() {
            (Level::Info, "notice_dismissed")
        } else {
            (Level::Warn, "notice_dismiss_failed")
        };
        ui.chat_diagnostics
            .log
            .event(level, "updates", reason, None);
    }
}

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Default)]
pub struct Service(Arc<Mutex<State>>);

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Checking,
    Available(Box<Update>),
    Installing,
}

impl Service {
    pub fn check(&self, ui: Bridge, app: AppHandle) {
        let mut state = self.0.lock().unwrap();
        if matches!(*state, State::Checking | State::Installing) {
            return;
        }
        let previous = std::mem::replace(&mut *state, State::Checking);
        let service = self.clone();
        tauri::async_runtime::spawn(async move {
            ui.chat_diagnostics
                .log
                .event(Level::Info, "updates", "check_started", None);
            let result = check(&app).await;
            let (level, code) = match &result {
                Ok(Some(_)) => (Level::Info, "update_available"),
                Ok(None) => (Level::Info, "up_to_date"),
                Err(_) => (Level::Warn, "check_failed"),
            };
            ui.chat_diagnostics.log.event(level, "updates", code, None);
            let (state, detail) = match result {
                Ok(Some(update)) => {
                    let dismissed =
                        settings::read::<String>(&ui.default_dir().join(DISMISSED_FILE))
                            .is_some_and(|version| version == update.version);
                    let info = json!({
                        "phase":"available", "version":update.version, "notes":update.body,
                        "dismissed":dismissed
                    });
                    (State::Available(Box::new(update)), info)
                }
                Ok(None) => (State::Idle, json!({"phase":"current"})),
                Err(message) => (
                    previous,
                    json!({"phase":"error","message":crate::locale::tr(message)}),
                ),
            };
            *service.0.lock().unwrap() = state;
            send(&ui, detail);
        });
    }

    pub(crate) fn installing(&self) -> bool {
        matches!(*self.0.lock().unwrap(), State::Installing)
    }

    pub fn install(&self, ui: Bridge, app: AppHandle) {
        let Some(dir) = ui.writable_dir() else {
            return;
        };
        let mut state = self.0.lock().unwrap();
        if !matches!(*state, State::Available(_)) {
            return;
        }
        let State::Available(update) = std::mem::replace(&mut *state, State::Installing) else {
            return;
        };
        drop(state);
        drop(dir);
        let service = self.clone();
        ui.chat_diagnostics
            .log
            .event(Level::Info, "updates", "confirmation_requested", None);
        let confirmation = confirm(&app, &update);
        tauri::async_runtime::spawn(async move {
            if !confirmation.await {
                *service.0.lock().unwrap() = State::Available(update);
                ui.chat_diagnostics
                    .log
                    .event(Level::Info, "updates", "install_cancelled", None);
                send(&ui, json!({"phase":"cancelled"}));
                return;
            }
            ui.chat_diagnostics.log.event(
                crate::app_log::Level::Info,
                "updates",
                "install_started",
                None,
            );
            if let Err(message) = download_and_install(&ui, *update).await {
                #[cfg(windows)]
                crate::eventsub::resume_after_failed_update();
                ui.chat_diagnostics.log.event(
                    crate::app_log::Level::Warn,
                    "updates",
                    "install_failed",
                    None,
                );
                *service.0.lock().unwrap() = State::Idle;
                send(
                    &ui,
                    json!({"phase":"error","message":crate::locale::tr(message)}),
                );
                return;
            }
            #[cfg(target_os = "macos")]
            app.restart();
        });
    }
}

fn send(ui: &Bridge, detail: serde_json::Value) {
    ui.script(format!(
        "window.dispatchEvent(new CustomEvent('cw-update',{{detail:{detail}}}));"
    ));
}

fn confirm(
    app: &AppHandle,
    update: &Update,
) -> impl std::future::Future<Output = bool> + Send + 'static {
    let confirm_label = crate::locale::tr("Download and install");
    let dialog = app.get_window("main").map(|window| {
        rfd::AsyncMessageDialog::new()
            .set_parent(&window)
            .set_title(crate::locale::tr("Confirm CasterWall update"))
            .set_description(crate::locale::fmt(
                "Update from {} to {}?\nAfter the download is verified, the update installs and the app restarts. Streams and chat will be interrupted.",
                &[&update.current_version, &update.version],
            ))
            .set_buttons(rfd::MessageButtons::OkCancelCustom(
                confirm_label.into(),
                crate::locale::tr("Later").into(),
            ))
            .show()
    });
    async move {
        let Some(dialog) = dialog else { return false };
        match dialog.await {
            rfd::MessageDialogResult::Ok => true,
            rfd::MessageDialogResult::Custom(label) => label == confirm_label,
            _ => false,
        }
    }
}

pub(crate) const PLUGIN_RELEASES: &str =
    "https://github.com/weisunglee/CasterWall-Plugins/releases";

fn allowed_redirect(url: &Url, plugins: bool) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && if plugins {
            url.host_str() == Some("release-assets.githubusercontent.com")
                && url.fragment().is_none()
                && url
                    .path()
                    .strip_prefix("/github-production-release-asset/1507969698/")
                    .is_some_and(|asset| {
                        !asset.is_empty()
                            && asset.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-')
                    })
        } else {
            url.host_str() == Some("release-assets.githubusercontent.com")
                || url.as_str().starts_with(&format!("{RELEASES}/download/"))
        }
}

pub(crate) fn client() -> Result<Client> {
    download_client(false)
}

pub(crate) fn download_client(plugins: bool) -> Result<Client> {
    Client::builder()
        .https_only(true)
        .user_agent("CasterWall")
        .redirect(Policy::custom(move |attempt| {
            if attempt.previous().len() < 5 && allowed_redirect(attempt.url(), plugins) {
                attempt.follow()
            } else {
                attempt.error("invalid update redirect")
            }
        }))
        .build()
        .map_err(|_| NETWORK)
}

async fn check(app: &AppHandle) -> Result<Option<Update>> {
    let response = client()?
        .get(format!("{RELEASES}/latest/download/latest.json"))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| NETWORK)?;
    let updater = app.updater_builder();
    #[cfg(windows)]
    let updater = {
        let app = app.clone();
        updater.on_before_exit(move || {
            if let Some(log) = crate::app_log::active() {
                log.flush_on_exit();
            }
            app.cleanup_before_exit();
        })
    };
    let updater = updater.build().map_err(|_| INVALID)?;
    read_manifest(&updater, response).await
}

#[cfg(windows)]
pub async fn installed_release(updater: &Updater, version: &str) -> Result<Option<Update>> {
    let response = client()?
        .get(format!("{RELEASES}/download/v{version}/latest.json"))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| NETWORK)?;
    read_manifest(updater, response).await
}

async fn read_manifest(
    updater: &Updater,
    mut response: reqwest::Response,
) -> Result<Option<Update>> {
    match response.status() {
        StatusCode::NOT_FOUND => return Err(MISSING),
        StatusCode::NO_CONTENT => return Ok(None),
        StatusCode::OK => (),
        _ => return Err(NETWORK),
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        if bytes.len() + chunk.len() > 256 * 1024 {
            return Err(INVALID);
        }
        bytes.extend_from_slice(&chunk);
    }
    let manifest = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    let Some(update) = updater.restore_update(manifest).map_err(|_| INVALID)? else {
        return Ok(None);
    };
    let artifact = match update.target.as_str() {
        "windows" if cfg!(target_arch = "x86_64") => {
            format!("CasterWall_{}_x64-setup.exe", update.version)
        }
        "darwin" if cfg!(target_arch = "aarch64") => "CasterWall.app.tar.gz".to_owned(),
        _ => return Err(INVALID),
    };
    if update.download_url.as_str() != format!("{RELEASES}/download/v{}/{artifact}", update.version)
        || update.signature.trim().is_empty()
    {
        return Err(INVALID);
    }
    Ok(Some(update))
}

async fn download_and_install(ui: &Bridge, update: Update) -> Result<()> {
    if cfg!(dev) {
        return Err(crate::locale::tr(
            "Run the update from an installed copy of CasterWall.",
        ));
    }
    #[cfg(target_os = "macos")]
    if !tauri::utils::platform::current_exe()
        .is_ok_and(|path| path.ends_with("CasterWall.app/Contents/MacOS/casterwall"))
    {
        return Err(crate::locale::tr(
            "Move CasterWall.app to Applications and try again.",
        ));
    }
    ui.chat_diagnostics
        .log
        .event(Level::Info, "updates", "download_started", None);
    send(ui, json!({"phase":"downloading","received":0}));
    let mut response = client()?
        .get(update.download_url.clone())
        .timeout(Duration::from_secs(300))
        .send()
        .await
        .map_err(|_| NETWORK)?;
    match response.status() {
        StatusCode::NOT_FOUND => {
            return Err(crate::locale::tr(
                "The installer for this version was not found. Try again later.",
            ))
        }
        StatusCode::OK => (),
        _ => return Err(NETWORK),
    }
    let total = response.content_length();
    let mut bytes = Vec::new();
    let mut last = Instant::now();
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        if bytes.len() + chunk.len() > 256 * 1024 * 1024 {
            return Err(INVALID);
        }
        bytes.extend_from_slice(&chunk);
        if last.elapsed() >= Duration::from_millis(150) {
            send(
                ui,
                json!({"phase":"downloading","received":bytes.len(),"total":total}),
            );
            last = Instant::now();
        }
    }
    ui.chat_diagnostics
        .log
        .event(Level::Info, "updates", "verification_started", None);
    send(ui, json!({"phase":"verifying"}));
    let ui = ui.clone();
    tauri::async_runtime::spawn_blocking(move || {
        update.verify(&bytes).map_err(|_| {
            crate::locale::tr(
                "The update's signature or version could not be verified. Installation stopped.",
            )
        })?;
        ui.chat_diagnostics
            .log
            .event(Level::Info, "updates", "installer_started", None);
        send(&ui, json!({"phase":"installing"}));
        crate::runtime::install_with_plugin_drain(|| {
            install_after_flush(|| update.install(bytes)).map_err(|_| INSTALL)
        })
    })
    .await
    .map_err(|_| INSTALL)?
}

fn install_after_flush<T>(install: impl FnOnce() -> T) -> T {
    crate::preferences_window::flush_color();
    crate::whispers::flush_all();
    install()
}


