use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const ACTIONS: [(&str, &str); 11] = [
    ("mute", "KeyM"),
    ("zoom", "KeyZ"),
    ("chat", "KeyC"),
    ("toolbar", ""),
    ("solo", ""),
    ("enlarge", ""),
    ("follow", ""),
    ("left", "ArrowLeft"),
    ("right", "ArrowRight"),
    ("up", "ArrowUp"),
    ("down", "ArrowDown"),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Shortcuts {
    version: u8,
    bindings: BTreeMap<String, Option<Chord>>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct Chord {
    code: String,
    shift: bool,
}

impl Shortcuts {
    pub(super) fn defaults() -> Self {
        Self {
            version: 1,
            bindings: BTreeMap::new(),
        }
    }

    pub(super) fn parse(value: Value) -> Option<Self> {
        let object = value.as_object()?;
        let bindings = object.get("bindings")?.as_object()?;
        if object.len() != 2 || object.get("version")?.as_u64()? != 1 || bindings.len() > 32 {
            return None;
        }
        let mut result = Self::defaults();
        for (action, default) in ACTIONS {
            let Some(value) = bindings.get(action) else {
                continue;
            };
            if value.is_null() {
                result.bindings.insert(action.into(), None);
            } else if let Ok(chord) = serde_json::from_value::<Chord>(value.clone()) {
                let letter = matches!(chord.code.as_bytes(), [b'K', b'e', b'y', b'A'..=b'Z']);
                let arrow = matches!(
                    chord.code.as_str(),
                    "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown"
                );
                if letter || (arrow && !chord.shift && default.starts_with("Arrow")) {
                    result.bindings.insert(action.into(), Some(chord));
                }
            }
        }
        loop {
            let effective = ACTIONS.map(|(action, default)| {
                result.bindings.get(action).cloned().unwrap_or_else(|| {
                    (!default.is_empty()).then(|| Chord {
                        code: default.into(),
                        shift: false,
                    })
                })
            });
            let mut changed = false;
            for (index, chord) in effective.iter().enumerate() {
                if chord.is_some()
                    && effective
                        .iter()
                        .enumerate()
                        .any(|(other, bound)| index != other && bound == chord)
                {
                    changed |= result.bindings.remove(ACTIONS[index].0).is_some();
                }
            }
            if !changed {
                return Some(result);
            }
        }
    }
}

pub(super) fn read<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Shortcuts>, D::Error> {
    Value::deserialize(deserializer).map(Shortcuts::parse)
}


