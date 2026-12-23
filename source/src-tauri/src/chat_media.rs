use serde::Serialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Clone, Serialize, serde::Deserialize)]
pub struct Part {
    #[serde(skip)]
    emote_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cheermote: Option<CheerToken>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mention_user: Option<MentionUser>,
    pub text: String,
    pub image: Option<String>,
    pub fallback: Option<String>,
    pub parse_codes: bool,
}

#[derive(Clone, Serialize, serde::Deserialize)]
pub struct MentionUser {
    pub user: String,
    author: String,
    author_login: String,
}

impl MentionUser {
    fn from_fragment(fragment: &Value) -> Option<Self> {
        let mention = &fragment["mention"];
        let user = mention["user_id"].as_str()?;
        if user.is_empty() || user.len() > 24 || !user.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        Some(Self {
            user: user.into(),
            author: mention["user_name"].as_str().unwrap_or_default().into(),
            author_login: mention["user_login"].as_str().unwrap_or_default().into(),
        })
    }
}

#[derive(Clone, Serialize, serde::Deserialize)]
pub struct CheerToken {
    prefix: String,
    bits: u32,
    tier: u32,
}

impl CheerToken {
    fn valid(&self) -> bool {
        !self.prefix.is_empty()
            && self.prefix.len() <= 100
            && self.prefix.bytes().all(|byte| byte.is_ascii_alphanumeric())
            && self.tier > 0
            && self.tier <= self.bits
    }
}

pub fn twitch_image(id: &str, format: &str) -> Option<String> {
    safe_id(id).then(|| format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/{format}/dark/3.0"))
}

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

pub fn fragments(message: &Value) -> Vec<Part> {
    message["fragments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|fragment| {
            let kind = fragment["type"].as_str()?;
            let text = fragment["text"].as_str()?;
            let id = fragment["emote"]["id"].as_str().unwrap_or_default();
            let animated = fragment["emote"]["format"]
                .as_array()
                .is_some_and(|formats| formats.iter().any(|format| format == "animated"));
            let image = match kind {
                "emote" => twitch_image(id, if animated { "animated" } else { "static" }),
                "gif" => fragment["gif"]["url"]
                    .as_str()
                    .filter(|raw| {
                        raw.len() <= 2048
                            && !raw.contains(|c: char| {
                                c.is_whitespace() || c.is_control() || c == '\\'
                            })
                            && raw.parse::<reqwest::Url>().is_ok_and(|url| {
                                url.scheme() == "https"
                                    && url.username().is_empty()
                                    && url.password().is_none()
                                    && url.port().is_none()
                                    && url.host_str().is_some_and(|host| {
                                        host.strip_prefix("media")
                                            .and_then(|host| host.strip_suffix(".giphy.com"))
                                            .is_some_and(|suffix| {
                                                suffix.bytes().all(|c| c.is_ascii_digit())
                                            })
                                    })
                            })
                    })
                    .map(str::to_owned),
                _ => None,
            };
            Some(Part {
                mention_user: (kind == "mention")
                    .then(|| MentionUser::from_fragment(fragment))
                    .flatten(),
                cheermote: (kind == "cheermote")
                    .then(|| {
                        serde_json::from_value::<CheerToken>(fragment["cheermote"].clone()).ok()
                    })
                    .flatten()
                    .filter(CheerToken::valid),
                emote_id: (kind == "emote" && image.is_some()).then(|| id.into()),
                text: if kind == "gif" && text.is_empty() {
                    "GIF".into()
                } else {
                    text.into()
                },
                image,
                fallback: if kind == "emote" && animated {
                    twitch_image(id, "static")
                } else {
                    None
                },
                parse_codes: kind == "text",
            })
        })
        .collect()
}

#[derive(Serialize, serde::Deserialize)]
struct EmoteSpan(usize, usize, SpanMedia);

#[derive(Serialize, serde::Deserialize)]
#[serde(untagged)]
enum SpanMedia {
    Emote(String),
    Cheer(CheerToken),
}

pub fn encode_emotes(text: &str, parts: &[Part]) -> Option<String> {
    let mut spans = Vec::new();
    let mut start = 0;
    for part in parts {
        let end = start + part.text.len();
        if text.get(start..end)? != part.text {
            return None;
        }
        if let Some(id) = &part.emote_id {
            spans.push(EmoteSpan(start, end, SpanMedia::Emote(id.clone())));
        } else if let Some(cheer) = &part.cheermote {
            spans.push(EmoteSpan(start, end, SpanMedia::Cheer(cheer.clone())));
        }
        start = end;
    }
    if spans.is_empty() || start != text.len() {
        return None;
    }
    serde_json::to_string(&spans).ok()
}

pub fn decode_emotes(text: &str, data: &str) -> Vec<Part> {
    serde_json::from_str(data)
        .ok()
        .and_then(|spans| span_parts(text, spans))
        .unwrap_or_default()
}

fn span_parts(text: &str, spans: Vec<EmoteSpan>) -> Option<Vec<Part>> {
    if spans.is_empty() {
        return None;
    }
    let plain = |value: &str| Part {
        text: value.into(),
        emote_id: None,
        cheermote: None,
        mention_user: None,
        image: None,
        fallback: None,
        parse_codes: true,
    };
    let mut parts = Vec::new();
    let mut cursor = 0;
    for EmoteSpan(start, end, media) in spans {
        let gap = text.get(cursor..start)?;
        let code = text.get(start..end)?;
        if code.is_empty() || code.contains(char::is_whitespace) {
            return None;
        }
        if !gap.is_empty() {
            parts.push(plain(gap));
        }
        let mut part = plain(code);
        part.parse_codes = false;
        match media {
            SpanMedia::Emote(id) => {
                part.image = Some(twitch_image(&id, "default")?);
                part.fallback = twitch_image(&id, "static");
                part.emote_id = Some(id);
            }
            SpanMedia::Cheer(cheer) if cheer.valid() => part.cheermote = Some(cheer),
            SpanMedia::Cheer(_) => return None,
        }
        parts.push(part);
        cursor = end;
    }
    if cursor < text.len() {
        parts.push(plain(&text[cursor..]));
    }
    Some(parts)
}

pub fn irc_fragments(text: &str, tag: &str) -> Option<Vec<Part>> {
    if tag.is_empty() {
        return None;
    }
    let offsets: Vec<_> = text
        .char_indices()
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .collect();
    let mut spans = Vec::new();
    for group in tag.split('/') {
        let (id, ranges) = group.split_once(':')?;
        if !safe_id(id) {
            return None;
        }
        for range in ranges.split(',') {
            let (start, end) = range.split_once('-')?;
            let start = *offsets.get(start.parse::<usize>().ok()?)?;
            let end = *offsets.get(end.parse::<usize>().ok()?.checked_add(1)?)?;
            spans.push(EmoteSpan(start, end, SpanMedia::Emote(id.into())));
        }
    }
    spans.sort_unstable_by_key(|span| span.0);
    span_parts(text, spans)
}

type Images = HashMap<String, String>;
#[derive(Default)]
pub struct Catalogs(Mutex<HashMap<String, (Instant, Images)>>);

impl Catalogs {
    pub async fn for_channel(&self, channel: &str) -> (Images, [Images; 3]) {
        if channel.is_empty() || !channel.bytes().all(|byte| byte.is_ascii_digit()) {
            return (Images::new(), Default::default());
        }
        let (bg, sg, fg, bc, sc, fc) = tokio::join!(
            self.load(0, None),
            self.load(1, None),
            self.load(2, None),
            self.load(0, Some(channel)),
            self.load(1, Some(channel)),
            self.load(2, Some(channel)),
        );
        let mut images = Images::new();
        let mut providers: [Images; 3] = Default::default();
        for (provider, set) in [(0, bc), (1, sc), (2, fc), (0, bg), (1, sg), (2, fg)] {
            for (name, url) in set {
                providers[provider]
                    .entry(name.clone())
                    .or_insert_with(|| url.clone());
                images.entry(name).or_insert(url);
            }
        }
        (images, providers)
    }

    async fn load(&self, provider: usize, channel: Option<&str>) -> Images {
        let endpoint = match (provider, channel) {
            (0, None) => "https://api.betterttv.net/3/cached/emotes/global".into(),
            (0, Some(id)) => format!("https://api.betterttv.net/3/cached/users/twitch/{id}"),
            (1, None) => "https://api.7tv.app/v3/emote-sets/global".into(),
            (1, Some(id)) => format!("https://api.7tv.app/v3/users/twitch/{id}"),
            (_, None) => "https://api.frankerfacez.com/v1/set/global".into(),
            (_, Some(id)) => format!("https://api.frankerfacez.com/v1/room/id/{id}"),
        };
        if let Some((_, images)) = self
            .0
            .lock()
            .await
            .get(&endpoint)
            .filter(|(time, _)| time.elapsed() < Duration::from_secs(1800))
        {
            return images.clone();
        }
        let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_secs(6))
            .redirect(reqwest::redirect::Policy::none())
            .build()
        else {
            return Images::new();
        };
        let Ok(response) = client.get(&endpoint).send().await else {
            return Images::new();
        };
        let body: Value = if response.status() == reqwest::StatusCode::NOT_FOUND {
            Value::Null
        } else {
            let Ok(response) = response.error_for_status() else {
                return Images::new();
            };
            let Ok(body) = response.json().await else {
                return Images::new();
            };
            body
        };
        let mut images = Images::new();
        let mut insert = |name: Option<&str>, id: &str, url: String| {
            if let Some(name) = name.filter(|name| {
                !name.is_empty() && name.len() <= 100 && !name.contains(char::is_whitespace)
            }) {
                if safe_id(id) {
                    images.entry(name.into()).or_insert(url);
                }
            }
        };
        match provider {
            0 => {
                for emote in [
                    body.as_array(),
                    body["channelEmotes"].as_array(),
                    body["sharedEmotes"].as_array(),
                ]
                .into_iter()
                .flatten()
                .flatten()
                {
                    let id = emote["id"].as_str().unwrap_or_default();
                    insert(
                        emote["code"].as_str(),
                        id,
                        format!("https://cdn.betterttv.net/emote/{id}/3x"),
                    );
                }
            }
            1 => {
                for emote in body["emotes"]
                    .as_array()
                    .or_else(|| body["emote_set"]["emotes"].as_array())
                    .into_iter()
                    .flatten()
                {
                    let id = emote["id"].as_str().unwrap_or_default();
                    insert(
                        emote["name"].as_str(),
                        id,
                        format!("https://cdn.7tv.app/emote/{id}/3x.webp"),
                    );
                }
            }
            _ => {
                for set in body["sets"]
                    .as_object()
                    .into_iter()
                    .flat_map(|sets| sets.values())
                {
                    for emote in set["emoticons"].as_array().into_iter().flatten() {
                        if let Some(id) = emote["id"].as_u64() {
                            let id = id.to_string();
                            let animated = ["4", "2", "1"]
                                .into_iter()
                                .find_map(|size| emote["animated"][size].as_str())
                                .filter(|url| {
                                    url.starts_with(&format!(
                                        "https://cdn.frankerfacez.com/emote/{id}/animated/"
                                    ))
                                })
                                .map(str::to_owned);
                            insert(
                                emote["name"].as_str(),
                                &id,
                                animated.unwrap_or_else(|| {
                                    format!("https://cdn.frankerfacez.com/emote/{id}/1")
                                }),
                            );
                        }
                    }
                }
            }
        }
        let mut cache = self.0.lock().await;
        cache.retain(|_, (time, _)| time.elapsed() < Duration::from_secs(1800));
        cache.insert(endpoint, (Instant::now(), images.clone()));
        images
    }
}






