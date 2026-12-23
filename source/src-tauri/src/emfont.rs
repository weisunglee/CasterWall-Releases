use regex::Regex;
use serde::Deserialize;
use std::sync::LazyLock;

pub const CATALOG: &[u8] = include_bytes!("../../public/fonts/emfont-list.json");
pub const ORIGIN: &str = "https://font.emtech.cc";
pub const ROUTE: &str = "/fonts/emfont/";

#[derive(Deserialize)]
struct Entry {
    id: String,
    weight: Vec<u16>,
}

static ENTRIES: LazyLock<Vec<Entry>> =
    LazyLock::new(|| serde_json::from_slice(CATALOG).expect("bundled font catalog"));
static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_-]+\z").unwrap());
static FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[0-9]{3,5}\.woff2\z").unwrap());
static GENERATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[0-9]{1,6}\z").unwrap());
static FACE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\A@font-face\s*\{\s*font-family: '([A-Za-z0-9_-]+)';\s*",
        r"font-style: normal;\s*font-weight: ([0-9]+);\s*font-display: swap;\s*",
        r"src: url\('https://font\.emtech\.cc/file/_generated/([0-9]{1,6})-([A-Za-z0-9_-]+)-([0-9]+)/([0-9]{3,5}\.woff2)'\) format\('woff2'\);\s*",
        r"unicode-range: (U\+[0-9a-fA-F]{1,6}(?:-[0-9a-fA-F]{1,6})?(?:, U\+[0-9a-fA-F]{1,6}(?:-[0-9a-fA-F]{1,6})?)*);\s*\}"
    )).unwrap()
});

pub fn weight(id: &str) -> Option<u16> {
    if !ID.is_match(id) {
        return None;
    }
    ENTRIES
        .iter()
        .find(|entry| entry.id == id)?
        .weight
        .iter()
        .copied()
        .min_by_key(|weight| weight.abs_diff(400))
}

pub fn valid_preference(value: &str) -> bool {
    value.strip_prefix("emfont:").and_then(weight).is_some()
}

pub fn stylesheet(bytes: &[u8], id: &str, weight: u16) -> Option<Vec<u8>> {
    use std::fmt::Write;
    let expected = weight.to_string();
    let mut rest = std::str::from_utf8(bytes).ok()?.trim();
    let mut css = String::new();
    while !rest.is_empty() {
        let face = FACE.captures(rest)?;
        if face[1] != *id || face[4] != *id || face[2] != expected || face[5] != expected {
            return None;
        }
        writeln!(css, "@font-face{{font-family:'cw-emfont-{id}';font-style:normal;font-weight:400;font-display:swap;src:url('{ROUTE}{id}/{}/{}/{}') format('woff2');unicode-range:{}}}", expected, &face[3], &face[6], &face[7]).ok()?;
        rest = rest[face.get(0)?.end()..].trim_start();
    }
    (!css.is_empty()).then(|| css.into_bytes())
}

pub fn shard<'a>(path: &'a str, weight: u16) -> Option<(&'a str, &'a str)> {
    let (requested_weight, suffix) = path.split_once('/')?;
    let (generation, file) = suffix.split_once('/')?;
    (requested_weight == weight.to_string()
        && GENERATION.is_match(generation)
        && FILE.is_match(file))
    .then_some((generation, file))
}

pub fn valid_woff2(bytes: &[u8]) -> bool {
    bytes.len() >= 48
        && bytes.starts_with(b"wOF2")
        && u32::from_be_bytes(bytes[8..12].try_into().unwrap()) as usize == bytes.len()
}


