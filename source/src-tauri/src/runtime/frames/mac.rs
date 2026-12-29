use super::{view::Navigation, Permission};
use objc2::{
    define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, ProtocolObject},
    AnyThread, DefinedClass, MainThreadOnly,
};
use objc2_foundation::{MainThreadMarker, NSObjectProtocol, NSString};
use objc2_web_kit::*;
use std::{cell::Cell, rc::Rc};
use wry::WebViewExtMacOS;

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

static PROMPT: Mutex<(bool, Option<Instant>)> = Mutex::new((false, None));

fn confirmed(result: rfd::MessageDialogResult) -> bool {
    result == rfd::MessageDialogResult::Ok
}

struct Prompt;

impl Prompt {
    fn begin() -> Option<Self> {
        let mut state = PROMPT.lock().ok()?;
        if state.0
            || state
                .1
                .is_some_and(|last| last.elapsed() < Duration::from_secs(5))
        {
            return None;
        }
        state.0 = true;
        Some(Self)
    }
}

impl Drop for Prompt {
    fn drop(&mut self) {
        if let Ok(mut state) = PROMPT.lock() {
            *state = (false, Some(Instant::now()));
        }
    }
}

fn prompt(rules: &Rules, url: String) {
    if rules.retired.load(Ordering::Acquire) {
        return;
    }
    let parent = rules.window.clone();
    let retired = rules.retired.clone();
    if let Some(prompt) = Prompt::begin() {
        tauri::async_runtime::spawn_blocking(move || {
            let _prompt = prompt;
            if !retired.load(Ordering::Acquire)
                && confirmed(
                    rfd::MessageDialog::new()
                        .set_parent(&parent)
                        .set_title("CasterWall")
                        .set_description(format!(
                            "{}\n{}",
                            crate::locale::tr("Open this video link in your browser?"),
                            url
                        ))
                        .set_buttons(rfd::MessageButtons::OkCancel)
                        .show(),
                )
                && !retired.load(Ordering::Acquire)
            {
                let _ = crate::oauth::open_browser(&url);
            }
        });
    }
}

pub(super) fn browse(delegate: &FrameNavigation, url: String) {
    prompt(delegate.ivars(), url);
}

pub(super) fn revoke(delegate: &FrameNavigation) {
    delegate.ivars().retired.store(true, Ordering::Release);
}

pub(super) struct Rules {
    slot: Retained<objc2_app_kit::NSView>,
    retired: Arc<AtomicBool>,
    window: tauri::Window,
    navigation: Navigation,
    rights: Permission,
    muted: Rc<Cell<bool>>,
    document: (String, String),
    recovered: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Rules]
    pub(super) struct FrameNavigation;

    unsafe impl NSObjectProtocol for FrameNavigation {}
    unsafe impl WKNavigationDelegate for FrameNavigation {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            _view: &WKWebView,
            action: &WKNavigationAction,
            handler: &block2::Block<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let rules = self.ivars();
            let allowed = !rules.retired.load(Ordering::Acquire)
                && unsafe {
                    let url = action
                        .request()
                        .URL()
                        .and_then(|u| u.absoluteString())
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    if action.respondsToSelector(objc2::sel!(shouldPerformDownload))
                        && action.shouldPerformDownload()
                    {
                        false
                    } else if let Some(frame) = action.targetFrame() {
                        rules.navigation.allows(frame.isMainFrame(), &url)
                    } else {
                        let source = action
                            .sourceFrame()
                            .and_then(|frame| frame.request().URL())
                            .and_then(|u| u.absoluteString())
                            .map(|s| s.to_string());
                        if let Some(url) = rules.navigation.external(
                            &rules.rights,
                            source.as_deref(),
                            &url,
                            action.navigationType() == WKNavigationType::LinkActivated,
                        ) {
                            prompt(rules, url);
                        }
                        false
                    }
                };
            handler.call((if allowed {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },))
        }
        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn response(
            &self,
            _view: &WKWebView,
            response: &WKNavigationResponse,
            handler: &block2::Block<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            unsafe {
                let allowed = response.canShowMIMEType()
                    && response
                        .response()
                        .URL()
                        .and_then(|url| url.absoluteString())
                        .is_some_and(|url| {
                            self.ivars()
                                .navigation
                                .allows(response.isForMainFrame(), &url.to_string())
                        });
                handler.call((if allowed {
                    WKNavigationResponsePolicy::Allow
                } else {
                    WKNavigationResponsePolicy::Cancel
                },))
            }
        }
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn terminated(&self, view: &WKWebView) {
            let rules = self.ivars();
            if !rules.retired.load(Ordering::Acquire)
                && !view.isHidden()
                && !rules.recovered.replace(true)
            {
                let _ = load(self, view);
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn finish(&self, view: &WKWebView, _navigation: &WKNavigation) {
            let rules = self.ivars();
            if !rules.retired.load(Ordering::Acquire) && !view.isHidden() {
                control(view, &rules.navigation.page, rules.muted.get());
            }
        }
    }
);

pub(super) fn load(delegate: &FrameNavigation, view: &WKWebView) -> Option<()> {
    let rules = delegate.ivars();
    let page = &rules.navigation.page;
    let (policy, body) = &rules.document;
    use objc2_foundation::{NSData, NSDictionary, NSHTTPURLResponse, NSURLRequest, NSURL};

    let url = NSURL::URLWithString(&NSString::from_str(page))?;
    let request = NSURLRequest::requestWithURL(&url);
    let (keys, values): (Vec<_>, Vec<_>) = super::view::headers(policy)
        .into_iter()
        .map(|(name, value)| (NSString::from_str(name), NSString::from_str(value)))
        .unzip();
    let keys: Vec<_> = keys.iter().map(|key| &**key).collect();
    let values: Vec<_> = values.iter().map(|value| &**value).collect();
    let fields = NSDictionary::from_slices(&keys, &values);
    let response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
        NSHTTPURLResponse::alloc(),
        &url,
        200,
        None,
        Some(&fields),
    )?;
    unsafe {
        view.loadSimulatedRequest_response_responseData(
            &request,
            &response,
            &NSData::with_bytes(body.as_bytes()),
        );
    }
    Some(())
}

pub(super) fn install(
    window: tauri::Window,
    view: &wry::WebView,
    navigation: Navigation,
    rights: Permission,
    muted: Rc<Cell<bool>>,
    document: (String, String),
) -> Option<Retained<FrameNavigation>> {
    if !view
        .webview()
        .respondsToSelector(objc2::sel!(fullscreenState))
    {
        return None;
    }
    use objc2_app_kit::{NSAutoresizingMaskOptions, NSView};
    let mtm = MainThreadMarker::new()?;
    let native = view.webview();
    let parent = unsafe { native.superview() }?;
    let slot = NSView::initWithFrame(NSView::alloc(mtm), native.frame());
    slot.setWantsLayer(true);
    parent.addSubview(&slot);
    slot.addSubview(&native);
    native.setFrame(slot.bounds());
    native.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    let delegate = FrameNavigation::alloc(mtm).set_ivars(Rules {
        slot,
        retired: Arc::new(AtomicBool::new(false)),
        window,
        navigation,
        rights,
        muted,
        document,
        recovered: Cell::new(false),
    });
    unsafe {
        let delegate: Retained<FrameNavigation> = msg_send![super(delegate), init];
        view.webview()
            .configuration()
            .preferences()
            .setJavaScriptCanOpenWindowsAutomatically(false);
        view.webview()
            .setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        Some(delegate)
    }
}

pub(super) fn position(delegate: &FrameNavigation, bounds: wry::Rect) -> bool {
    let slot = &delegate.ivars().slot;
    let Some(parent) = (unsafe { slot.superview() }) else {
        return false;
    };
    let Some(window) = parent.window() else {
        return false;
    };
    let scale = window.backingScaleFactor();
    let pos = bounds.position.to_logical::<f64>(scale);
    let size = bounds.size.to_logical::<f64>(scale);
    let y = if parent.isFlipped() {
        pos.y
    } else {
        parent.bounds().size.height - pos.y - size.height
    };
    slot.setFrame(objc2_foundation::NSRect::new(
        objc2_foundation::NSPoint::new(pos.x, y),
        objc2_foundation::NSSize::new(size.width, size.height),
    ));
    true
}

pub(super) fn control(view: &WKWebView, page: &str, muted: bool) -> bool {
    let expected = serde_json::to_string(page).unwrap();
    evaluate(
        view,
        &format!("if (location.href === {expected}) window.wallMute?.({muted})"),
    );
    true
}

pub(super) fn evaluate(view: &WKWebView, script: &str) {
    unsafe {
        view.evaluateJavaScript_completionHandler(&NSString::from_str(script), None);
    }
}

fn offset(
    layout: objc2_foundation::NSRect,
    bounds: objc2_foundation::NSRect,
    flipped: bool,
) -> (f64, f64) {
    let left = layout.origin.x - bounds.origin.x;
    let top = if flipped {
        layout.origin.y - bounds.origin.y
    } else {
        bounds.origin.y + bounds.size.height - layout.origin.y - layout.size.height
    };
    (left, top)
}

pub(super) fn viewport(window: &tauri::Window) -> Option<(f64, f64, f64, f64, f64)> {
    use objc2_app_kit::NSWindow;
    MainThreadMarker::new()?;
    let window = unsafe { window.ns_window().ok()?.cast::<NSWindow>().as_ref()? };
    let parent = window.contentView()?;
    let layout = parent.convertRect_fromView(window.contentLayoutRect(), None);
    let bounds = parent.bounds();
    let (left, top) = offset(layout, bounds, parent.isFlipped());
    let wall = parent
        .subviews()
        .firstObject()?
        .downcast::<WKWebView>()
        .ok()?;
    let zoom = unsafe {
        if wall.respondsToSelector(objc2::sel!(pageZoom)) {
            wall.pageZoom()
        } else {
            1.
        }
    };
    (zoom.is_finite() && zoom > 0. && left >= 0. && top >= 0.).then_some((
        left,
        top,
        layout.size.width,
        layout.size.height,
        zoom,
    ))
}

fn presented(state: WKFullscreenState) -> bool {
    state != WKFullscreenState::NotInFullscreen
}

fn request_exit(state: WKFullscreenState, retiring: bool, closing: &Cell<bool>) -> bool {
    retiring && state == WKFullscreenState::InFullscreen && !closing.replace(true)
}

pub(super) fn fullscreen(view: &wry::WebView) -> bool {
    let native = view.webview();
    unsafe {
        native.respondsToSelector(objc2::sel!(fullscreenState))
            && presented(native.fullscreenState())
    }
}

use objc2_app_kit::{NSStatusBar, NSStatusItem, NSVariableStatusItemLength, NSWindow};

fn presentation_script(view: &WKWebView, page: &str, owner: u64, arm: bool) {
    let expected = serde_json::to_string(page).unwrap();
    let script = NSString::from_str(&format!(
        "if (location.href === {expected} && document.fullscreenElement) {{ if ({arm}) {{ const entry = window.cwPresentation = {{ owner: '{owner}', pending: false }}; document.addEventListener('fullscreenchange', () => {{ if (window.cwPresentation === entry) delete window.cwPresentation }}, {{once:true}}) }} else {{ const entry = window.cwPresentation; if (entry?.owner === '{owner}' && !entry.pending) {{ entry.pending = true; const retry = () => {{ entry.pending = false }}; try {{ Promise.resolve(document.exitFullscreen()).then(retry, retry) }} catch {{ retry() }} }} }} }}"
    ));
    unsafe {
        view.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
            &script,
            None,
            &WKContentWorld::defaultClientWorld(view.mtm()),
            None,
        );
    }
}

struct ExitTarget {
    page: String,
    owner: u64,
    retired: Arc<AtomicBool>,
    view: objc2::rc::Weak<WKWebView>,
    window: objc2::rc::Weak<NSWindow>,
    active: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ExitTarget]
    struct FrameExit;

    impl FrameExit {
        #[unsafe(method(exitPlayer:))]
        fn exit_player(&self, _sender: &objc2::runtime::AnyObject) {
            let target = self.ivars();
            let (Some(view), Some(window)) = (target.view.load(), target.window.load()) else {return};
            unsafe {
                if target.active.get()
                    && !target.retired.load(Ordering::Acquire)
                    && window.isKeyWindow()
                    && view.window().is_some_and(|current| std::ptr::eq(&*window, &*current))
                    && view.fullscreenState() == WKFullscreenState::InFullscreen
                {
                    presentation_script(&view, &target.page, target.owner, false);
                }
            }
        }
    }
);

struct ExitButton {
    item: Retained<NSStatusItem>,
    target: Retained<FrameExit>,
}

impl ExitButton {
    fn show(view: &WKWebView, page: &str, retired: &Arc<AtomicBool>) -> Option<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let owner = NEXT.fetch_add(1, Ordering::Relaxed);
        let mtm = view.mtm();
        let window = view.window()?;
        presentation_script(view, page, owner, true);
        let target = FrameExit::alloc(mtm).set_ivars(ExitTarget {
            owner,
            page: page.into(),
            retired: retired.clone(),
            view: objc2::rc::Weak::new(view),
            window: objc2::rc::Weak::new(&window),
            active: Cell::new(true),
        });
        unsafe {
            let target: Retained<FrameExit> = msg_send![super(target), init];
            let item =
                NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
            let result = Self { item, target };
            let button = result.item.button(mtm)?;
            button.setTitle(&NSString::from_str(&crate::locale::tr(
                "Exit Player Full Screen",
            )));
            button.setTarget(Some(&result.target));
            button.setAction(Some(objc2::sel!(exitPlayer:)));
            Some(result)
        }
    }
}

impl Drop for ExitButton {
    fn drop(&mut self) {
        self.target.ivars().active.set(false);
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

pub(super) fn until_restored(
    view: Rc<wry::WebView>,
    delegate: &FrameNavigation,
    retiring: bool,
    autoplay: bool,
    finished: impl Fn(bool) + 'static,
) {
    let page = delegate.ivars().navigation.page.clone();
    let retired = delegate.ivars().retired.clone();
    let exit = std::cell::RefCell::new(None);
    let attempted = Cell::new(false);
    let started = Instant::now();
    let closing = Cell::new(false);
    let check = block2::RcBlock::new(
        move |timer: std::ptr::NonNull<objc2_foundation::NSTimer>| unsafe {
            let native = view.webview();
            if retiring && started.elapsed() > Duration::from_secs(5) {
                timer
                    .as_ref()
                    .setFireDate(&objc2_foundation::NSDate::dateWithTimeIntervalSinceNow(1.0));
            }
            let state = native.fullscreenState();
            if !retiring
                && !retired.load(Ordering::Acquire)
                && state == WKFullscreenState::InFullscreen
            {
                if !attempted.replace(true) {
                    exit.replace(ExitButton::show(&native, &page, &retired));
                }
            } else {
                exit.take();
            }
            match state {
                state if !presented(state) => {
                    timer.as_ref().invalidate();
                    finished(true);
                }
                WKFullscreenState::InFullscreen
                    if !retiring
                        && native.window().is_none_or(|window| {
                            if autoplay {
                                crate::wall_occlusion::hidden(&window)
                            } else {
                                !window
                                    .occlusionState()
                                    .contains(objc2_app_kit::NSWindowOcclusionState::Visible)
                            }
                        }) =>
                {
                    timer.as_ref().invalidate();
                    finished(false);
                }
                state if request_exit(state, retiring, &closing) => {
                    native.closeAllMediaPresentationsWithCompletionHandler(None);
                }
                _ => {}
            }
        },
    );
    unsafe {
        objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.05, true, &check);
    }
}

#[cfg(debug_assertions)]
fn observe_retirement(native: &WKWebView, cleaned: Rc<Cell<bool>>) {
    let weak = objc2::rc::Weak::new(native);
    let check = block2::RcBlock::new(move |_: std::ptr::NonNull<objc2_foundation::NSTimer>| {
        if weak.load().is_some() {
            eprintln!(
                "Retired player still alive after five seconds, document cleared={}",
                cleaned.get()
            );
        }
    });
    unsafe {
        objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(5., false, &check);
    }
}

fn detach(slot: &objc2_app_kit::NSView, view: &wry::WebView, page: &str, cleaned: Rc<Cell<bool>>) {
    let native = view.webview();
    unsafe {
        if let Some(window) = native.window() {
            if window.firstResponder().is_some_and(|responder| {
                responder
                    .downcast_ref::<objc2_app_kit::NSView>()
                    .is_some_and(|view| view.isDescendantOf(&native))
            }) {
                window.makeFirstResponder(None);
            }
        }
        native.stopLoading();
        let expected = serde_json::to_string(page).unwrap();
        let script = NSString::from_str(&format!(
            "if (location.href === {expected}) {{ try {{ const policy = document.createElement('meta'); policy.httpEquiv = 'Content-Security-Policy'; policy.content = `default-src 'none'; base-uri 'none'; form-action 'none'`; const head = document.head || document.createElement('head'); if (!document.head) document.documentElement.prepend(head); head.append(policy); window.dispatchEvent(new Event('pagehide')) }} finally {{ document.documentElement.replaceChildren() }}; document.documentElement.childElementCount === 0 }}"
        ));
        let done = block2::RcBlock::new(
            move |value: *mut objc2::runtime::AnyObject, error: *mut objc2_foundation::NSError| {
                cleaned.set(
                    error.is_null()
                        && value
                            .as_ref()
                            .and_then(|v| v.downcast_ref::<objc2_foundation::NSNumber>())
                            .is_some_and(|n| n.boolValue()),
                );
            },
        );
        native.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
            &script,
            None,
            &WKContentWorld::defaultClientWorld(native.mtm()),
            Some(&done),
        );
        native.setHidden(true);
        let parent = slot.superview();
        let exposed = slot.frame();
        native.removeFromSuperview();
        slot.removeFromSuperview();
        if let Some(parent) = parent {
            parent.setNeedsDisplayInRect(exposed);
        }
    }
}

pub(super) fn retire(
    view: &Rc<wry::WebView>,
    delegate: &FrameNavigation,
    finished: impl Fn() + 'static,
) {
    let native = view.webview();
    unsafe {
        if native.respondsToSelector(objc2::sel!(setAllMediaPlaybackSuspended:completionHandler:)) {
            native.setAllMediaPlaybackSuspended_completionHandler(true, None);
            native.pauseAllMediaPlaybackWithCompletionHandler(None);
        }
    }
    let cleaned = Rc::new(Cell::new(false));
    #[cfg(debug_assertions)]
    observe_retirement(&native, cleaned.clone());
    let slot = delegate.ivars().slot.clone();
    let page = delegate.ivars().navigation.page.clone();
    if fullscreen(view) {
        let old = view.clone();
        until_restored(view.clone(), delegate, true, false, move |_| {
            detach(&slot, &old, &page, cleaned.clone());
            finished();
        });
    } else {
        detach(&slot, view, &page, cleaned);
        finished();
    }
}






