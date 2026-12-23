use block2::RcBlock;
use objc2::{
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    MainThreadMarker,
};
use objc2_app_kit::{
    NSColor, NSColorPanel, NSColorPanelColorDidChangeNotification, NSColorSpace, NSEvent,
    NSEventMask, NSWindowWillCloseNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};
use std::{cell::RefCell, ptr::NonNull, rc::Rc};

type Token = Retained<ProtocolObject<dyn NSObjectProtocol>>;
struct Binding {
    changed: Token,
    closed: Token,
    escape: Option<Retained<AnyObject>>,
}

thread_local! {
    static BINDING: RefCell<Option<Binding>> = const { RefCell::new(None) };
}

impl Drop for Binding {
    fn drop(&mut self) {
        unsafe {
            let center = NSNotificationCenter::defaultCenter();
            for token in [&self.changed, &self.closed] {
                center.removeObserver(AsRef::<AnyObject>::as_ref(&**token));
            }
            if let Some(monitor) = &self.escape {
                NSEvent::removeMonitor(monitor);
            }
        }
    }
}

pub fn close() {
    if let Some(main) = MainThreadMarker::new() {
        if BINDING.with_borrow(Option::is_some) {
            NSColorPanel::sharedColorPanel(main).close();
        }
    }
}

pub fn open(rgb: u32, send: impl Fn(Option<u32>) + 'static) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    BINDING.with_borrow_mut(Option::take);
    let panel = NSColorPanel::sharedColorPanel(main);
    let channel = |shift: u32| f64::from((rgb >> shift) & 255) / 255.;
    panel.setShowsAlpha(false);
    panel.setContinuous(true);
    panel.setColor(&NSColor::colorWithSRGBRed_green_blue_alpha(
        channel(16),
        channel(8),
        channel(0),
        1.,
    ));
    let send = Rc::new(send);
    let changed = RcBlock::new({
        let send = send.clone();
        move |_: NonNull<NSNotification>| {
            let color = NSColorPanel::sharedColorPanel(main).color();
            if let Some(rgb) = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace()) {
                let byte = |c: f64| (c.clamp(0., 1.) * 255.).round() as u32;
                send(Some(
                    byte(rgb.redComponent()) << 16
                        | byte(rgb.greenComponent()) << 8
                        | byte(rgb.blueComponent()),
                ));
            }
        }
    });
    let closed = RcBlock::new(move |_: NonNull<NSNotification>| {
        send(None);
        BINDING.with_borrow_mut(Option::take);
    });
    let number = panel.windowNumber();
    let escape = RcBlock::new(move |event: NonNull<NSEvent>| {
        let key = unsafe { event.as_ref() };
        if key.windowNumber() == number && key.keyCode() == 53 {
            close();
            return std::ptr::null_mut();
        }
        event.as_ptr()
    });
    let center = NSNotificationCenter::defaultCenter();
    let binding = unsafe {
        Binding {
            changed: center.addObserverForName_object_queue_usingBlock(
                Some(NSColorPanelColorDidChangeNotification),
                Some(&panel),
                None,
                &changed,
            ),
            closed: center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowWillCloseNotification),
                Some(&panel),
                None,
                &closed,
            ),
            escape: NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::KeyDown,
                &escape,
            ),
        }
    };
    BINDING.set(Some(binding));
    panel.makeKeyAndOrderFront(None);
}
