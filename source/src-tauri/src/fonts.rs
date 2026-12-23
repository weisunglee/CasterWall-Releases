use regex::Regex;
use serde::Deserialize;
use std::{
    collections::{BTreeSet, HashMap},
    sync::LazyLock,
};

pub const CATALOG: &[u8] = include_bytes!("../../public/fonts/catalog.json");

#[derive(Deserialize)]
struct Entry {
    id: String,
    name: String,
    weight: Option<String>,
}

static GOOGLE: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_slice::<Vec<Entry>>(CATALOG)
        .unwrap()
        .into_iter()
        .filter_map(|entry| {
            let id = entry.id.strip_prefix("google:")?;
            let weight = entry.weight?;
            let axis = match weight.strip_suffix('i') {
                Some(number) => format!("ital,wght@1,{number}"),
                None => format!("wght@{weight}"),
            };
            Some((
                id.to_owned(),
                format!(
                    "https://fonts.googleapis.com/css2?family={}:{axis}&display=swap",
                    entry.name.replace(' ', "+")
                ),
            ))
        })
        .collect()
});

pub fn google_url(id: &str) -> Option<&'static str> {
    GOOGLE.get(id).map(String::as_str)
}

static FAMILY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[\p{L}\p{M}\p{N} ._()&+\-]+\z").unwrap());

fn valid_family(name: &str) -> bool {
    name.len() <= 160 && name.trim() == name && FAMILY.is_match(name)
}

pub fn retired(id: &str) -> bool {
    id.strip_prefix("google:")
        .or_else(|| id.strip_prefix("emfont:"))
        .is_some_and(|key| {
            (1..=160).contains(&key.len())
                && key
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        })
        && !valid(id)
}

pub fn valid(id: &str) -> bool {
    matches!(id, "system" | "sans" | "serif" | "huninn")
        || crate::emfont::valid_preference(id)
        || id.strip_prefix("google:").and_then(google_url).is_some()
        || id.strip_prefix("local:").is_some_and(valid_family)
}

fn family_names(names: Vec<String>) -> BTreeSet<String> {
    names
        .into_iter()
        .filter(|name| valid_family(name))
        .collect()
}

pub async fn installed() -> Option<Vec<u8>> {
    tokio::task::spawn_blocking(|| {
        let names = font_kit::source::SystemSource::new().all_families().ok()?;
        serde_json::to_vec(&family_names(names)).ok()
    })
    .await
    .ok()?
}

static FACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"@font-face\s*\{([^{}]*)\}").unwrap());
static SOURCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\Aurl\(https://fonts\.gstatic\.com/s/([a-zA-Z0-9_-]+/v[0-9]+/[a-zA-Z0-9_.-]+\.woff2)\) format\('woff2'\)\z").unwrap()
});
static RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\AU\+[0-9A-Fa-f?-]{1,13}(?:,\s*U\+[0-9A-Fa-f?-]{1,13})*\z").unwrap()
});

pub fn google_faces(bytes: &[u8], id: &str) -> Option<(Vec<u8>, Vec<String>)> {
    use std::fmt::Write;
    google_url(id)?;
    let mut css = String::new();
    let mut files = Vec::new();
    for face in FACE.captures_iter(std::str::from_utf8(bytes).ok()?) {
        let mut source = None;
        let mut ranges = "";
        for field in face[1].split(';').map(str::trim).filter(|v| !v.is_empty()) {
            let (key, value) = field.split_once(':')?;
            match key.trim() {
                "src" => source = Some(SOURCE.captures(value.trim())?[1].to_owned()),
                "unicode-range" => {
                    ranges = value.trim();
                    if !RANGE.is_match(ranges) {
                        return None;
                    }
                }
                _ => (),
            }
        }
        let index = files.len();
        files.push(source?);
        write!(css,"@font-face{{font-family:'cw-google-{id}';font-style:normal;font-weight:400;font-display:swap;src:url('/fonts/google/{id}/{index}.woff2') format('woff2');").ok()?;
        if !ranges.is_empty() {
            write!(css, "unicode-range:{ranges};").ok()?;
        }
        css.push('}');
    }
    (!files.is_empty()).then(|| (css.into_bytes(), files))
}


