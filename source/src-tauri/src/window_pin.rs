use serde::Deserialize;

pub fn init(key: &str) -> String {
    let key = serde_json::to_string(key).unwrap();
    format!("if (!window.__cwPin) Object.defineProperty(window,'__cwPin',{{value:pin=>{{if (pin === null || typeof pin === 'boolean') window.ipc.postMessage(JSON.stringify({{key:{key},pin}}));}}}});")
}

#[derive(Debug, PartialEq)]
pub enum Request {
    Query,
    Set(bool),
}

pub fn parse(key: &str, body: &str) -> Option<Request> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Envelope {
        key: String,
        pin: serde_json::Value,
    }
    let request = serde_json::from_str::<Envelope>(body).ok()?;
    if request.key != key {
        return None;
    }
    match request.pin {
        serde_json::Value::Null => Some(Request::Query),
        serde_json::Value::Bool(value) => Some(Request::Set(value)),
        _ => None,
    }
}

impl Request {
    pub fn apply(self, window: Option<tauri::Window>) -> String {
        let mut error = false;
        let state = window.and_then(|window| {
            if let Self::Set(value) = self {
                error = window.set_always_on_top(value).is_err();
            }
            window.is_always_on_top().ok()
        });
        error |= state.is_none() || matches!(self, Self::Set(value) if state != Some(value));
        let pinned = state.unwrap_or(false);
        format!("window.dispatchEvent(new CustomEvent('cw-pin',{{detail:{{pinned:{pinned},error:{error}}}}}));")
    }
}


