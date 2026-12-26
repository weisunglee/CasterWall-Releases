use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::async_runtime::JoinHandle;
use tauri::{LogicalSize, PhysicalPosition, PhysicalSize, Window};

pub(crate) const FILE: &str = "settings-window.json";
pub(super) const DEFAULT_SIZE: (f64, f64) = (1080., 560.);
pub(super) const MINIMUM: (f64, f64) = (560., 380.);

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(super) struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    fn valid(self) -> Option<Self> {
        (self.width.is_finite() && self.height.is_finite() && self.width > 0. && self.height > 0.)
            .then_some(self)
    }

    pub(super) fn fit(self, maximum: Self) -> Self {
        Self {
            width: self.width.max(MINIMUM.0).min(maximum.width),
            height: self.height.max(MINIMUM.1).min(maximum.height),
        }
    }

    fn logical(self) -> LogicalSize<f64> {
        LogicalSize::new(self.width, self.height)
    }
}

#[derive(Clone, Copy)]
struct Display {
    origin: PhysicalPosition<i32>,
    resolution: PhysicalSize<u32>,
    work: PhysicalSize<u32>,
    scale: f64,
}

#[derive(Clone, Copy)]
struct Sample {
    display: Display,
    inner: PhysicalSize<u32>,
    outer: PhysicalSize<u32>,
}

impl Sample {
    fn read(window: &Window) -> Option<Self> {
        if !window.is_visible().ok()?
            || window.is_minimized().ok()?
            || window.is_maximized().ok()?
            || window.is_fullscreen().ok()?
        {
            return None;
        }
        let monitor = window.current_monitor().ok()??;
        let scale = window.scale_factor().ok()?;
        Some(Self {
            display: Display {
                origin: *monitor.position(),
                resolution: *monitor.size(),
                work: super::placement::work_size(window, &monitor)?,
                scale,
            },
            inner: inner_size(window, scale)?,
            outer: visible_outer_size(window)?,
        })
    }

    fn size(self) -> Option<Size> {
        let logical = self.inner.to_logical(self.display.scale);
        Size {
            width: logical.width,
            height: logical.height,
        }
        .valid()
    }

    fn maximum(self) -> Size {
        let margin_width = self.outer.width.saturating_sub(self.inner.width);
        let margin_height = self.outer.height.saturating_sub(self.inner.height);
        Size {
            width: f64::from(self.display.work.width.saturating_sub(margin_width).max(1))
                / self.display.scale,
            height: f64::from(
                self.display
                    .work
                    .height
                    .saturating_sub(margin_height)
                    .max(1),
            ) / self.display.scale,
        }
    }
}

#[cfg(target_os = "macos")]
fn inner_size(window: &Window, scale: f64) -> Option<PhysicalSize<u32>> {
    let native = unsafe { &*window.ns_window().ok()?.cast::<objc2_app_kit::NSWindow>() };
    let size = native.contentView()?.frame().size;
    Some(LogicalSize::new(size.width, size.height).to_physical(scale))
}

#[cfg(not(target_os = "macos"))]
fn inner_size(window: &Window, _: f64) -> Option<PhysicalSize<u32>> {
    window.inner_size().ok()
}

#[cfg(not(windows))]
fn visible_outer_size(window: &Window) -> Option<PhysicalSize<u32>> {
    window.outer_size().ok()
}

#[cfg(windows)]
fn visible_outer_size(window: &Window) -> Option<PhysicalSize<u32>> {
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
    };

    let hwnd = window.hwnd().ok()?.0;
    let mut bounds = RECT::default();
    let result = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut bounds as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
    };
    if result >= 0 && bounds.right > bounds.left && bounds.bottom > bounds.top {
        Some(PhysicalSize::new(
            (bounds.right - bounds.left) as u32,
            (bounds.bottom - bounds.top) as u32,
        ))
    } else {
        window.outer_size().ok()
    }
}

struct State {
    file: PathBuf,
    observed: Option<Sample>,
    pending: Option<Size>,
    display_changed: bool,
    saved: Option<Size>,
    timer: Option<JoinHandle<()>>,
    revision: u64,
}

impl State {
    fn observe(&mut self, sample: Sample, resized: bool) {
        let changed = self.observed.is_some_and(|old| {
            old.display.origin != sample.display.origin
                || old.display.resolution != sample.display.resolution
                || old.display.scale != sample.display.scale
        });
        self.display_changed |= changed;
        if resized
            && !self.display_changed
            && self.observed.is_some_and(|old| old.inner != sample.inner)
        {
            self.pending = sample.size().filter(|size| Some(*size) != self.saved);
        }
        if resized || changed || self.observed.is_none() {
            self.observed = Some(sample);
        }
    }

    fn refit_needed(&self) -> bool {
        self.display_changed
    }

    fn fit(&mut self, window: &Window, sample: Sample) {
        let maximum = sample.maximum();
        let minimum = Size {
            width: MINIMUM.0,
            height: MINIMUM.1,
        }
        .fit(maximum);
        let _ = window.set_min_size(Some(minimum.logical()));
        if let Some(current) = sample.size() {
            let fitted = current
                .fit(maximum)
                .logical()
                .to_physical(sample.display.scale);
            if fitted != sample.inner && window.set_size(fitted).is_ok() {
                self.observed = Some(Sample {
                    inner: fitted,
                    ..sample
                });
            }
        }
    }

    fn flush(&mut self) {
        if let Some(size) = self.pending {
            match crate::settings::write(&self.file, &size) {
                Ok(()) => self.saved = self.pending.take(),
                Err(error) => {
                    if let Some(log) = crate::app_log::active() {
                        log.fields(
                            crate::app_log::Level::Warn,
                            "window",
                            "settings_size_save_failed",
                            serde_json::json!({
                                "error": format!("{:?}", error.kind()),
                                "os_error": error.raw_os_error(),
                            }),
                        );
                    }
                }
            }
        }
    }
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub(super) fn open(default_dir: &Path) {
    let file = default_dir.join(FILE);
    let saved = crate::settings::read::<Size>(&file).and_then(Size::valid);
    STATE.with_borrow_mut(|state| {
        *state = Some(State {
            file,
            observed: None,
            pending: None,
            display_changed: false,
            saved,
            timer: None,
            revision: 0,
        });
    });
}

pub(super) fn saved() -> Option<Size> {
    STATE.with_borrow(|state| state.as_ref()?.saved)
}

pub(super) fn presented(window: &Window) {
    STATE.with_borrow_mut(|state| {
        if let (Some(state), Some(sample)) = (state.as_mut(), Sample::read(window)) {
            state.observed = Some(sample);
        }
    });
}

pub(super) fn changed(window: Window, resized: bool, scale_changed: bool, key: String) {
    STATE.with_borrow_mut(|state| {
        let Some(state) = state.as_mut() else { return };
        state.display_changed |= scale_changed;
        if let Some(sample) = Sample::read(&window) {
            state.observe(sample, resized);
        }
        if let Some(timer) = state.timer.take() {
            timer.abort();
        }
        state.revision += 1;
        let revision = state.revision;
        state.timer = Some(tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let target = window.clone();
            let _ = window.run_on_main_thread(move || {
                if super::active(&key) {
                    settle(&target, revision);
                }
            });
        }));
    });
}

fn settle(window: &Window, revision: u64) {
    STATE.with_borrow_mut(|state| {
        let Some(state) = state.as_mut().filter(|state| state.revision == revision) else {
            return;
        };
        if let Some(sample) = Sample::read(window) {
            state.observe(sample, false);
            state.observed = Some(sample);
            if state.refit_needed() {
                state.fit(window, sample);
            }
            state.display_changed = false;
        }
        state.flush();
    });
}

pub(super) fn flush() {
    STATE.with_borrow_mut(|state| {
        if let Some(state) = state {
            state.flush();
        }
    });
}

pub(super) fn close() {
    flush();
    STATE.with_borrow_mut(|state| {
        if let Some(timer) = state.take().and_then(|state| state.timer) {
            timer.abort();
        }
    });
}


