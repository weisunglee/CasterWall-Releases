use block2::RcBlock;
use objc2::{
    rc::{Retained, Weak},
    runtime::ProtocolObject,
    MainThreadMarker,
};
use objc2_app_kit::{
    NSApplication, NSApplicationDidHideNotification, NSApplicationDidUnhideNotification, NSWindow,
    NSWindowDidChangeOcclusionStateNotification, NSWindowDidDeminiaturizeNotification,
    NSWindowDidMiniaturizeNotification, NSWindowOcclusionState, NSWorkspace,
    NSWorkspaceActiveSpaceDidChangeNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};
use std::{ptr::NonNull, rc::Rc};

pub struct Observation {
    tokens: Vec<(
        Retained<NSNotificationCenter>,
        Retained<ProtocolObject<dyn NSObjectProtocol>>,
    )>,
}

impl Drop for Observation {
    fn drop(&mut self) {
        for (center, token) in &self.tokens {
            unsafe { center.removeObserver(AsRef::<objc2::runtime::AnyObject>::as_ref(&**token)) };
        }
    }
}

pub fn publish(window: &tauri::Window, view: &wry::WebView, target: &str) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let Ok(window) = window.ns_window() else {
        return;
    };
    let window = unsafe { &*window.cast::<NSWindow>() };
    update(window, view, target, main);
}

pub fn hidden(window: &NSWindow) -> bool {
    !window.isVisible() || window.isMiniaturized() || !window.isOnActiveSpace()
}

fn update(window: &NSWindow, view: &wry::WebView, target: &str, main: MainThreadMarker) {
    let covered = !window
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible);
    let hidden = hidden(window) || NSApplication::sharedApplication(main).isHidden();
    if covered || hidden {
        let wall = target
            .split_once("?wall=")
            .and_then(|(_, id)| id.parse().ok())
            .unwrap_or(crate::account::MAIN);
        crate::runtime::frames::suspend(wall, covered, hidden);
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
    let main = MainThreadMarker::new()?;
    let window = unsafe { &*window.ns_window().ok()?.cast::<NSWindow>() };
    let native = Weak::new(window);
    let view = Rc::downgrade(view);
    let callback = RcBlock::new(move |_: NonNull<NSNotification>| {
        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        if let (Some(window), Some(view)) = (native.load(), view.upgrade()) {
            update(&window, &view, &target, main);
        }
    });
    let center = NSNotificationCenter::defaultCenter();
    let application = NSApplication::sharedApplication(main);
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    let notifications = unsafe {
        [
            (
                &center,
                NSWindowDidChangeOcclusionStateNotification,
                Some(window.as_ref()),
            ),
            (
                &center,
                NSWindowDidMiniaturizeNotification,
                Some(window.as_ref()),
            ),
            (
                &center,
                NSWindowDidDeminiaturizeNotification,
                Some(window.as_ref()),
            ),
            (
                &center,
                NSApplicationDidHideNotification,
                Some(application.as_ref()),
            ),
            (
                &center,
                NSApplicationDidUnhideNotification,
                Some(application.as_ref()),
            ),
            (
                &workspace,
                NSWorkspaceActiveSpaceDidChangeNotification,
                None,
            ),
        ]
    };
    let tokens = notifications
        .into_iter()
        .map(|(center, name, object)| {
            let token = unsafe {
                center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    object,
                    None,
                    &callback,
                )
            };
            (center.clone(), token)
        })
        .collect();
    Some(Observation { tokens })
}
