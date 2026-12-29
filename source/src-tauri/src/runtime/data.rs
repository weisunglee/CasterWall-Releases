use super::package::key;
use serde_json::{Map, Value};
use std::{collections::BTreeMap, path::Path, sync::Mutex};

const KEYS: usize = 8;
const QUOTA: usize = 256 << 10;
static WRITING: Mutex<()> = Mutex::new(());

type Stored = BTreeMap<String, Map<String, Value>>;

fn stored(dir: &Path) -> Stored {
    crate::settings::read(&dir.join(crate::settings::PLUGIN_DATA)).unwrap_or_default()
}

pub fn load(dir: &Path, id: &str, name: &str) -> Value {
    if !key(name) {
        return Value::Null;
    }
    read(dir, id, name)
}

pub fn frames(dir: &Path, id: &str, wall: u8) -> Value {
    read(dir, id, &format!("@frames_{wall}"))
}

pub fn save_frames(dir: &Path, id: &str, wall: u8, value: &Value) -> Result<(), &'static str> {
    write(dir, id, &format!("@frames_{wall}"), value)
}

fn read(dir: &Path, id: &str, name: &str) -> Value {
    let _writing = WRITING.lock().unwrap();
    stored(dir)
        .get(id)
        .and_then(|entries| entries.get(name))
        .cloned()
        .unwrap_or(Value::Null)
}

pub fn store(dir: &Path, id: &str, name: &str, value: &Value) -> Result<(), &'static str> {
    if !key(name) {
        return Err("request");
    }
    write(dir, id, name, value)
}

fn write(dir: &Path, id: &str, name: &str, value: &Value) -> Result<(), &'static str> {
    let _writing = WRITING.lock().unwrap();
    let mut stored = stored(dir);
    let entries = stored.entry(id.to_owned()).or_default();
    if value.is_null() {
        entries.remove(name);
    } else {
        entries.insert(name.to_owned(), value.clone());
    }
    let size: usize = entries
        .iter()
        .map(|(name, value)| name.len() + value.to_string().len())
        .sum();
    if entries.keys().filter(|k| key(k)).count() > KEYS || size > QUOTA {
        return Err("size");
    }
    if entries.is_empty() {
        stored.remove(id);
    }
    let file = dir.join(crate::settings::PLUGIN_DATA);
    if !crate::settings::fits(&file, &stored) {
        return Err("size");
    }
    crate::settings::write(&file, &stored).map_err(|_| "unavailable")
}

pub fn forget(dir: &Path, id: &str) -> std::io::Result<()> {
    let _writing = WRITING.lock().unwrap();
    let mut stored = stored(dir);
    if stored.remove(id).is_none() {
        return Ok(());
    }
    crate::settings::write(&dir.join(crate::settings::PLUGIN_DATA), &stored)
}


