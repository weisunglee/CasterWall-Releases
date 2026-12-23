use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicU8, Ordering},
        OnceLock,
    },
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Locale {
    ZhTw,
    En,
}

pub const FILE: &str = "locale.json";
static CURRENT: AtomicU8 = AtomicU8::new(0);

impl Locale {
    pub fn parse(tag: &str) -> Option<Self> {
        match tag {
            "zh-TW" => Some(Self::ZhTw),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::ZhTw => "zh-TW",
            Self::En => "en",
        }
    }

    pub fn html(self) -> &'static str {
        match self {
            Self::ZhTw => "zh-Hant",
            Self::En => "en",
        }
    }

    fn preferred(language: &str) -> Self {
        if language
            .split('-')
            .next()
            .is_some_and(|code| code.eq_ignore_ascii_case("zh"))
        {
            Self::ZhTw
        } else {
            Self::En
        }
    }
}

pub fn current() -> Locale {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Locale::ZhTw,
        _ => Locale::En,
    }
}

pub fn set(locale: Locale) {
    CURRENT.store((locale == Locale::ZhTw) as u8, Ordering::Relaxed);
}

fn traditional_chinese() -> &'static HashMap<String, String> {
    static CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../locales/zh-TW.json"))
            .expect("Traditional Chinese catalog")
    })
}

pub fn translate(locale: Locale, text: &str) -> &str {
    match locale {
        Locale::En => text,
        Locale::ZhTw => traditional_chinese().get(text).map_or(text, String::as_str),
    }
}

pub fn msg(text: &'static str) -> &'static str {
    text
}

pub fn tr(text: &'static str) -> &'static str {
    translate(current(), text)
}

pub fn fmt(text: &'static str, values: &[&dyn std::fmt::Display]) -> String {
    fmt_for(current(), text, values)
}

pub fn fmt_for(locale: Locale, text: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut parts = translate(locale, text).split("{}");
    let mut filled = parts.next().unwrap_or_default().to_owned();
    for (part, value) in parts.zip(values) {
        filled.push_str(&value.to_string());
        filled.push_str(part);
    }
    filled
}



pub fn themed_page(html: &[u8], theme: Option<&str>) -> Vec<u8> {
    let marker = b"<html lang=\"en\">";
    let Some(at) = html.windows(marker.len()).position(|part| part == marker) else {
        return html.to_vec();
    };
    let mut page = html[..at].to_vec();
    let appearance = theme
        .map(|value| format!(" data-theme=\"{value}\""))
        .unwrap_or_default();
    page.extend_from_slice(format!("<html lang=\"{}\"{appearance}>", current().html()).as_bytes());
    page.extend_from_slice(&html[at + marker.len()..]);
    page
}

fn choose(
    saved: Option<&str>,
    installer: Option<Locale>,
    existing: bool,
    system: impl FnOnce() -> Locale,
) -> Locale {
    saved
        .and_then(Locale::parse)
        .or(installer)
        .or(existing.then_some(Locale::ZhTw))
        .unwrap_or_else(system)
}

pub fn load(base: &Path, existing: bool) -> Locale {
    let file = base.join(FILE);
    let saved = crate::settings::read::<String>(&file);
    let hint = installer();
    let locale = choose(saved.as_deref(), hint, existing, system);
    set(locale);
    if saved.as_deref() == Some(locale.tag()) || crate::settings::write(&file, locale.tag()).is_ok()
    {
        #[cfg(windows)]
        if hint.is_some() {
            let (key, name) = installer_value();
            unsafe {
                windows_sys::Win32::System::Registry::RegDeleteKeyValueW(
                    windows_sys::Win32::System::Registry::HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                );
            }
        }
    }
    locale
}

pub fn save(base: &Path, locale: Locale) -> std::io::Result<()> {
    crate::settings::write(&base.join(FILE), locale.tag())?;
    set(locale);
    Ok(())
}

#[cfg(target_os = "macos")]
fn system() -> Locale {
    let languages = objc2_foundation::NSLocale::preferredLanguages();
    languages.firstObject().map_or(Locale::En, |language| {
        Locale::preferred(&language.to_string())
    })
}

#[cfg(windows)]
fn system() -> Locale {
    use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
    let mut name = [0u16; 85];
    let length = unsafe {
        LCIDToLocaleName(
            u32::from(GetUserDefaultUILanguage()),
            name.as_mut_ptr(),
            name.len() as i32,
            0,
        )
    };
    if length <= 1 {
        return Locale::En;
    }
    Locale::preferred(&String::from_utf16_lossy(&name[..length as usize - 1]))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn system() -> Locale {
    Locale::En
}

#[cfg(not(windows))]
fn installer() -> Option<Locale> {
    None
}

#[cfg(windows)]
fn installer_value() -> (Vec<u16>, Vec<u16>) {
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    (wide("Software\\HannyaStudio\\CasterWall"), wide("Language"))
}

#[cfg(windows)]
fn installer() -> Option<Locale> {
    use windows_sys::Win32::System::Registry::*;
    let (key, name) = installer_value();
    let mut value = [0u16; 16];
    let mut len = size_of_val(&value) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if result != 0 {
        return None;
    }
    let text = String::from_utf16_lossy(&value);
    match text.trim_end_matches('\0') {
        "1028" => Some(Locale::ZhTw),
        "1033" => Some(Locale::En),
        _ => None,
    }
}


