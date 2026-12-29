use super::Transparency;
use windows_sys::Win32::{
    Foundation::{GetLastError, SetLastError, HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE},
    UI::{
        Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetClassInfoExW, GetClassLongPtrW, GetWindowLongW, RegisterClassExW,
            SetLayeredWindowAttributes, SetWindowLongW, CS_CLASSDC, CS_OWNDC, GCLP_HMODULE,
            GCL_STYLE, GWL_EXSTYLE, LWA_ALPHA, STYLESTRUCT, WM_NCDESTROY, WM_STYLECHANGING,
            WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOREDIRECTIONBITMAP,
        },
    },
};

const SUBCLASS: usize = 1;

pub const CLASS: &str = "CasterWallOpacityWindow";
const TEMPLATE: &str = "CasterWallOpacityTemplate";

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

pub fn prepare_class(app: &tauri::AppHandle) -> Option<(tauri::Window, bool)> {
    let template = tauri::window::WindowBuilder::new(app, "opacity-class-template")
        .window_classname(TEMPLATE)
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .build()
        .ok()?;
    let registered = template.hwnd().is_ok_and(|handle| {
        let native = handle.0 as HWND;
        let mut class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            ..Default::default()
        };
        let name = wide(CLASS);
        unsafe {
            let instance = GetClassLongPtrW(native, GCLP_HMODULE) as _;
            if GetClassInfoExW(instance, wide(TEMPLATE).as_ptr(), &mut class) == 0 {
                return false;
            }
            class.style &= !(CS_OWNDC | CS_CLASSDC);
            class.lpszClassName = name.as_ptr();
            RegisterClassExW(&class) != 0
        }
    });
    Some((template, registered))
}

unsafe extern "system" fn keep_layered(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if message == WM_STYLECHANGING && wparam as i32 == GWL_EXSTYLE {
            (*(lparam as *mut STYLESTRUCT)).styleNew |= WS_EX_LAYERED;
        }
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(window, Some(keep_layered), id);
        }
        DefSubclassProc(window, message, wparam, lparam)
    }
}

unsafe fn set_style(window: HWND, style: u32) -> bool {
    unsafe {
        SetLastError(0);
        SetWindowLongW(window, GWL_EXSTYLE, style as i32) != 0 || GetLastError() == 0
    }
}

pub fn apply(window: &tauri::Window, Transparency(percent): Transparency) -> bool {
    let Ok(handle) = window.hwnd() else {
        return false;
    };
    let window = handle.0 as HWND;
    unsafe {
        let style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
        let owns_layer = GetWindowSubclass(window, Some(keep_layered), SUBCLASS, &mut 0) != 0;
        if percent == 0 {
            if style & WS_EX_LAYERED == 0 {
                return true;
            }
            if !owns_layer || RemoveWindowSubclass(window, Some(keep_layered), SUBCLASS) == 0 {
                return false;
            }
            if !set_style(window, style & !WS_EX_LAYERED) {
                SetWindowSubclass(window, Some(keep_layered), SUBCLASS, 0);
                return false;
            }
            RedrawWindow(
                window,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_ERASE | RDW_FRAME | RDW_INVALIDATE | RDW_ALLCHILDREN,
            );
            return true;
        }
        if GetClassLongPtrW(window, GCL_STYLE) as u32 & (CS_OWNDC | CS_CLASSDC) != 0 {
            return false;
        }
        if style & WS_EX_NOREDIRECTIONBITMAP != 0 || (style & WS_EX_LAYERED != 0 && !owns_layer) {
            return false;
        }
        let adding = style & WS_EX_LAYERED == 0;
        if adding
            && (SetWindowSubclass(window, Some(keep_layered), SUBCLASS, 0) == 0
                || !set_style(window, style | WS_EX_LAYERED))
        {
            RemoveWindowSubclass(window, Some(keep_layered), SUBCLASS);
            return false;
        }
        let alpha = ((u16::from(100 - percent) * 255 + 50) / 100) as u8;
        if SetLayeredWindowAttributes(window, 0, alpha, LWA_ALPHA) != 0 {
            return true;
        }
        if adding {
            RemoveWindowSubclass(window, Some(keep_layered), SUBCLASS);
            set_style(window, style);
        }
        false
    }
}
