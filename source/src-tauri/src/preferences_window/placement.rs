use tauri::{Manager, Window};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Frame {
    fn overlaps(self, area: Self) -> bool {
        self.x < area.x + area.width
            && self.x + self.width > area.x
            && self.y < area.y + area.height
            && self.y + self.height > area.y
    }

    fn keep_position(self, area: Self, first: bool, same_screen: bool) -> bool {
        !first && same_screen && self.overlaps(area)
    }

    fn centered(self, main: Self, area: Self, ratio: f64) -> Self {
        let width = (self.width * ratio).round().min(area.width);
        let height = (self.height * ratio).round().min(area.height);
        let anchor = if main.overlaps(area) { main } else { area };
        let x = anchor.x + (anchor.width - width) / 2.;
        let y = anchor.y + (anchor.height - height) / 2.;
        Self {
            x: x.round().clamp(area.x, area.x + (area.width - width)),
            y: y.round().clamp(area.y, area.y + (area.height - height)),
            width,
            height,
        }
    }
}

pub(super) fn place(settings: &Window, first: bool) -> tauri::Result<()> {
    if let Some(main) = settings.app_handle().get_window("main") {
        position(settings, &main, first)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn position(settings: &Window, main: &Window, first: bool) -> tauri::Result<()> {
    use objc2_app_kit::{NSScreen, NSWindow};
    use objc2_foundation::{MainThreadMarker, NSRect};

    let Some(mtm) = MainThreadMarker::new() else {
        return Ok(());
    };
    let main = unsafe { &*main.ns_window()?.cast::<NSWindow>() };
    let settings = unsafe { &*settings.ns_window()?.cast::<NSWindow>() };
    let Some(screen) = main.screen().or_else(|| NSScreen::mainScreen(mtm)) else {
        return Ok(());
    };
    let points = |r: NSRect| Frame {
        x: r.origin.x,
        y: r.origin.y,
        width: r.size.width,
        height: r.size.height,
    };
    let area = points(screen.visibleFrame());
    let mut frame = settings.frame();
    let current = points(frame);
    let same = settings
        .screen()
        .is_some_and(|s| s.frame() == screen.frame());
    if current.keep_position(area, first, same) {
        return Ok(());
    }
    let mut minimum = settings
        .frameRectForContentRect(NSRect::new(
            Default::default(),
            objc2_foundation::NSSize::new(560., 380.),
        ))
        .size;
    minimum.width = minimum.width.min(area.width);
    minimum.height = minimum.height.min(area.height);
    settings.setMinSize(minimum);
    let target = Frame {
        width: current.width.max(minimum.width),
        height: current.height.max(minimum.height),
        ..current
    }
    .centered(points(main.frame()), area, 1.);
    frame.origin.x = target.x;
    frame.origin.y = target.y;
    frame.size.width = target.width;
    frame.size.height = target.height;
    settings.setFrame_display(frame, true);
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn physical(window: &Window) -> tauri::Result<Frame> {
    let origin = window.outer_position()?;
    let size = window.outer_size()?;
    Ok(Frame {
        x: origin.x.into(),
        y: origin.y.into(),
        width: size.width.into(),
        height: size.height.into(),
    })
}

#[cfg(not(target_os = "macos"))]
fn position(settings: &Window, main: &Window, first: bool) -> tauri::Result<()> {
    use tauri::{PhysicalPosition, PhysicalSize};

    let Some(screen) = main.current_monitor()?.or(main.primary_monitor()?) else {
        return Ok(());
    };
    let work = screen.work_area();
    let area = Frame {
        x: work.position.x.into(),
        y: work.position.y.into(),
        width: work.size.width.into(),
        height: work.size.height.into(),
    };
    let same = settings
        .current_monitor()?
        .is_some_and(|s| s.position() == screen.position());
    let main = physical(main)?;
    let scale = screen.scale_factor();

    #[cfg(windows)]
    if settings.is_minimized()? {
        if !first && same {
            return Ok(());
        }
        move_restore_frame(
            settings,
            main,
            area,
            scale / settings.scale_factor()?,
            screen.position(),
        )?;
        settings.unminimize()?;
    }
    let current = physical(settings)?;
    if current.keep_position(area, first, same) {
        return Ok(());
    }
    if settings.is_maximized()? {
        settings.unmaximize()?;
    }
    let move_to = |target: Frame| {
        settings.set_position(PhysicalPosition::new(target.x as i32, target.y as i32))
    };
    let current = physical(settings)?;
    move_to(current.centered(main, area, scale / settings.scale_factor()?))?;
    let outer = physical(settings)?;
    let inner = settings.inner_size()?;
    let max_width = (area.width - outer.width + f64::from(inner.width)).max(1.) as u32;
    let max_height = (area.height - outer.height + f64::from(inner.height)).max(1.) as u32;
    settings.set_min_size(Some(tauri::LogicalSize::new(
        560_f64.min(max_width as f64 / scale),
        380_f64.min(max_height as f64 / scale),
    )))?;
    if inner.width > max_width || inner.height > max_height {
        settings.set_size(PhysicalSize::new(
            inner.width.min(max_width),
            inner.height.min(max_height),
        ))?;
    }
    move_to(physical(settings)?.centered(main, area, 1.))
}

#[cfg(windows)]
fn move_restore_frame(
    settings: &Window,
    main: Frame,
    area: Frame,
    ratio: f64,
    origin: &tauri::PhysicalPosition<i32>,
) -> tauri::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, SetWindowPlacement, WINDOWPLACEMENT,
    };
    let hwnd = settings.hwnd()?.0;
    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    if unsafe { GetWindowPlacement(hwnd, &mut placement) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let rect = &mut placement.rcNormalPosition;
    let restore = Frame {
        x: 0.,
        y: 0.,
        width: f64::from(rect.right - rect.left),
        height: f64::from(rect.bottom - rect.top),
    };
    let target = restore.centered(main, area, ratio);
    rect.left = origin.x + (target.x - area.x) as i32;
    rect.top = origin.y + (target.y - area.y) as i32;
    rect.right = rect.left + target.width as i32;
    rect.bottom = rect.top + target.height as i32;
    if unsafe { SetWindowPlacement(hwnd, &placement) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}


