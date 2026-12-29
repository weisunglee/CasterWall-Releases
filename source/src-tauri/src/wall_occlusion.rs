use block2::RcBlock;
use objc2::{
    rc::{Retained, Weak},
    runtime::ProtocolObject,
    MainThreadMarker,
};
use objc2_app_kit::{
    NSWindow, NSWindowDidChangeOcclusionStateNotification, NSWindowOcclusionState,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};
use std::{ptr::NonNull, rc::Rc};

pub struct Observation {
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

impl Drop for Observation {
    fn drop(&mut self) {
        unsafe {
            NSNotificationCenter::defaultCenter()
                .removeObserver(AsRef::<objc2::runtime::AnyObject>::as_ref(&*self.token))
        };
    }
}

pub fn publish(window: &tauri::Window, view: &wry::WebView, target: &str) {
    let Some(_main) = MainThreadMarker::new() else {
        return;
    };
    let Ok(window) = window.ns_window() else {
        return;
    };
    let window = unsafe { &*window.cast::<NSWindow>() };
    update(window, view, target);
}

fn update(window: &NSWindow, view: &wry::WebView, target: &str) {
    let covered = !window
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible);
    if covered {
        let wall = target
            .split_once("?wall=")
            .and_then(|(_, id)| id.parse().ok())
            .unwrap_or(crate::account::MAIN);
        crate::runtime::frames::suspend(wall);
    }
    let target = serde_json::to_string(target).expect("serialize wall URL");
    let _ = view.evaluate_script(&format!(
        "if (location.href === {target}) {{ window.cwWallOccluded = {covered}; window.dispatchEvent(new Event('cw-wall-occlusion')); }}"
    ));
}

pub fn observe(
    window: &tauri::Window,
    view: &Rc<wry::WebView>,
    target: String,
) -> Option<Observation> {
    let _main = MainThreadMarker::new()?;
    let window = unsafe { &*window.ns_window().ok()?.cast::<NSWindow>() };
    let native = Weak::new(window);
    let view = Rc::downgrade(view);
    let callback = RcBlock::new(move |_: NonNull<NSNotification>| {
        let Some(_main) = MainThreadMarker::new() else {
            return;
        };
        if let (Some(window), Some(view)) = (native.load(), view.upgrade()) {
            update(&window, &view, &target);
        }
    });
    let token = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSWindowDidChangeOcclusionStateNotification),
            Some(window),
            None,
            &callback,
        )
    };
    Some(Observation { token })
}
