use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const ACTIONS: [(&str, &str); 13] = [
    ("mute", "KeyM"),
    ("zoom", "KeyZ"),
    ("chat", "KeyC"),
    ("toolbar", ""),
    ("volumeUp", "Equal"),
    ("volumeDown", "Minus"),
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
    #[serde(serialize_with = "serialize_bindings")]
    bindings: BTreeMap<String, Option<Chord>>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct Chord {
    code: String,
    shift: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    ctrl: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    alt: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    meta: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

impl Chord {
    fn volume_key(&self) -> bool {
        matches!(self.code.as_str(), "Minus" | "Equal")
    }

    fn extended(&self) -> bool {
        self.ctrl || self.alt || self.meta || self.volume_key() || self.code.starts_with(['D', 'F'])
    }

    fn allowed(&self, direction: bool) -> bool {
        if [self.shift, self.ctrl, self.alt, self.meta]
            .into_iter()
            .filter(|held| *held)
            .count()
            > 2
        {
            return false;
        }
        if self.volume_key() {
            return (self.code != "Equal" || !self.shift) && (self.alt || self.ctrl == self.meta);
        }
        match self.code.as_bytes() {
            [b'K', b'e', b'y', b'A'..=b'Z']
            | [b'D', b'i', b'g', b'i', b't', b'0'..=b'9']
            | [b'F', b'1'..=b'9']
            | [b'F', b'1', b'0'..=b'9']
            | [b'F', b'2', b'0'..=b'4'] => true,
            _ => {
                direction
                    && !self.shift
                    && !self.extended()
                    && matches!(
                        self.code.as_str(),
                        "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown"
                    )
            }
        }
    }
}

fn serialize_bindings<S: serde::Serializer>(
    bindings: &BTreeMap<String, Option<Chord>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeMap;
    let mut map = serializer.serialize_map(None)?;
    let mut extended = BTreeMap::new();
    for (action, chord) in bindings {
        if let Some(chord) = chord.as_ref().filter(|chord| chord.extended()) {
            map.serialize_entry(action, &Option::<Chord>::None)?;
            extended.insert(action, chord);
        } else {
            map.serialize_entry(action, chord)?;
        }
    }
    if !extended.is_empty() {
        map.serialize_entry("extended", &extended)?;
    }
    map.end()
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
        let extended = bindings.get("extended").and_then(Value::as_object);
        for (action, default) in ACTIONS {
            let Some(value) = bindings.get(action) else {
                continue;
            };
            let cleared = value.is_null();
            let entry = if cleared {
                extended
                    .and_then(|entries| entries.get(action))
                    .unwrap_or(value)
            } else {
                value
            };
            let chord = serde_json::from_value::<Chord>(entry.clone())
                .ok()
                .filter(|chord| {
                    chord.allowed(default.starts_with("Arrow")) && cleared == chord.extended()
                });
            if cleared || chord.is_some() {
                result.bindings.insert(action.into(), chord);
            }
        }
        loop {
            let effective = ACTIONS.map(|(action, default)| {
                result.bindings.get(action).cloned().unwrap_or_else(|| {
                    (!default.is_empty()).then(|| Chord {
                        code: default.into(),
                        shift: false,
                        ctrl: false,
                        alt: false,
                        meta: false,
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


