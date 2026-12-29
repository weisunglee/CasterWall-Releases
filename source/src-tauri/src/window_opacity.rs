use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::cell::Cell;

#[cfg(windows)]
mod windows;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Transparency(u8);

impl Transparency {
    pub(crate) fn from_value(value: &Value) -> Option<Self> {
        let percent = value.as_u64()?;
        (percent <= 80).then_some(Self(percent as u8))
    }
}

pub fn read<'de, D: Deserializer<'de>>(input: D) -> Result<Transparency, D::Error> {
    Ok(Transparency::from_value(&Value::deserialize(input)?).unwrap_or_default())
}

pub struct Request {
    pub sequence: u64,
    pub value: Option<Transparency>,
    pub document: Option<String>,
}

impl Request {
    pub fn parse(key: &str, body: &str) -> Option<Self> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Envelope {
            key: String,
            opacity: Value,
            sequence: u64,
            document: Option<String>,
        }
        let request: Envelope = serde_json::from_str(body).ok()?;
        if request.key != key || !(1..=9_007_199_254_740_991).contains(&request.sequence) {
            return None;
        }
        Some(Self {
            sequence: request.sequence,
            document: request.document,
            value: if request.opacity.is_null() {
                None
            } else {
                Some(Transparency::from_value(&request.opacity)?)
            },
        })
    }
}

#[derive(Clone, Copy, Default)]
pub struct State {
    value: Transparency,
    sequence: u64,
}

impl State {
    pub const fn new(value: Transparency) -> Self {
        Self { value, sequence: 0 }
    }

    pub fn new_document(&mut self) {
        self.sequence = 0;
    }

    pub fn update(
        &mut self,
        request: Request,
        apply: impl FnOnce(Transparency) -> bool,
    ) -> Option<Reply> {
        if request.sequence <= self.sequence {
            return None;
        }
        self.sequence = request.sequence;
        let mut error = false;
        if let Some(next) = request.value.filter(|next| *next != self.value) {
            if apply(next) {
                self.value = next;
            } else {
                error = true;
            }
        }
        Some(Reply {
            sequence: self.sequence,
            value: self.value,
            error,
        })
    }
}

pub struct Reply {
    pub sequence: u64,
    pub value: Transparency,
    pub error: bool,
}

impl Reply {
    pub fn script(self, document: &str) -> String {
        let Self {
            sequence,
            value: Transparency(percent),
            error,
        } = self;
        let detail = serde_json::json!({"sequence":sequence,"percent":percent,"error":error});
        let document = serde_json::json!(document);
        format!("if(window.__cwOpacity?.document==={document}) window.dispatchEvent(new CustomEvent('cw-opacity',{{detail:{detail}}}));")
    }
}

thread_local! {
    static MAIN: Cell<State> = const { Cell::new(State::new(Transparency(0))) };
}

pub fn start_main(window: &tauri::Window, value: Transparency) {
    MAIN.set(State::new(start(window, value)));
}

pub fn main_value() -> Transparency {
    MAIN.get().value
}

pub fn new_settings_document() {
    MAIN.set(State::new(main_value()));
}

pub fn update_main(window: &tauri::Window, request: Request) -> Option<Reply> {
    let mut state = MAIN.get();
    let reply = state.update(request, |value| apply(window, value));
    MAIN.set(state);
    reply
}

pub fn start(window: &tauri::Window, value: Transparency) -> Transparency {
    if value == Transparency::default() || apply(window, value) {
        value
    } else {
        Transparency::default()
    }
}

#[cfg(target_os = "macos")]
pub fn apply(window: &tauri::Window, Transparency(percent): Transparency) -> bool {
    use objc2_app_kit::NSWindow;
    let Ok(native) = window.ns_window() else {
        return false;
    };
    let native = unsafe { &*native.cast::<NSWindow>() };
    native.setAlphaValue(f64::from(100 - percent) / 100.0);
    true
}

#[cfg(windows)]
pub use windows::{apply, prepare_class, CLASS};

#[cfg(not(any(target_os = "macos", windows)))]
pub fn apply(_: &tauri::Window, _: Transparency) -> bool {
    false
}


