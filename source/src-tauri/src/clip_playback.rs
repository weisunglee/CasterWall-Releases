use crate::{gql::Gql, twitch::clips::valid_slug};
use axum::{
    body::Body,
    http::{header, HeaderMap, Response, StatusCode},
};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};
use url::Url;

type Result<T> = std::result::Result<T, StatusCode>;
const FAILED: StatusCode = StatusCode::BAD_GATEWAY;
const MISSING: StatusCode = StatusCode::NOT_FOUND;
const STREAM_LIMIT: usize = 2 * *crate::wall::SECONDARY.end() as usize;
const OPERATION: crate::gql::Operation = (
    "VideoAccessToken_Clip",
    "4f35f1ac933d76b1da008c806cd5546a7534dfaff83e033a422a81f24e5991b3",
);

struct Clip {
    h264: Vec<(u32, Url)>,
    hevc: Vec<(u32, Url)>,
    portrait: bool,
    expires: u64,
}

enum CachedClip {
    Missing(tokio::time::Instant),
    Ready(Arc<Clip>),
}

type Session = Arc<tokio::sync::Mutex<Option<CachedClip>>>;

pub(crate) struct Clips {
    gql: Gql,
    files: reqwest::Client,
    cache: Mutex<VecDeque<(String, Session)>>,
    streams: Arc<tokio::sync::Semaphore>,
}

fn media_url(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    let host = url.host_str()?;
    let allowed = ["twitch.tv", "twitchcdn.net"].iter().any(|domain| {
        host == *domain
            || host
                .strip_suffix(domain)
                .is_some_and(|prefix| prefix.ends_with('.'))
    }) || host.strip_suffix(".cloudfront.net").is_some_and(|label| {
        !label.is_empty()
            && label
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    });
    (url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && url.path().ends_with(".mp4")
        && allowed)
        .then_some(url)
}

fn decimal(value: &str) -> Option<u64> {
    if !value.bytes().all(|byte| byte.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return None;
    }
    value.parse().ok()
}

fn range(headers: &HeaderMap) -> Result<Option<&header::HeaderValue>> {
    let mut values = headers.get_all(header::RANGE).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    let invalid = StatusCode::RANGE_NOT_SATISFIABLE;
    if values.next().is_some() {
        return Err(invalid);
    }
    let (start, end) = value
        .to_str()
        .ok()
        .and_then(|value| value.strip_prefix("bytes="))
        .and_then(|value| value.split_once('-'))
        .ok_or(invalid)?;
    let number = |value: &str| {
        if value.is_empty() {
            return Ok(None);
        }
        decimal(value).map(Some).ok_or(invalid)
    };
    match (number(start)?, number(end)?) {
        (None, None | Some(0)) => Err(invalid),
        (Some(start), Some(end)) if end < start => Err(invalid),
        _ => Ok(Some(value)),
    }
}

fn now() -> u64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs()
}

fn clip_client(idle_limit: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .read_timeout(idle_limit)
        .connect_timeout(idle_limit)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("clip HTTP client")
}

impl Clips {
    pub(crate) fn new(mut gql: Gql) -> Self {
        let limit = Duration::from_secs(20);
        gql.http = reqwest::Client::builder()
            .timeout(limit)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("clip lookup HTTP client");
        Self {
            gql,
            files: clip_client(limit),
            cache: Default::default(),
            streams: Arc::new(tokio::sync::Semaphore::new(STREAM_LIMIT)),
        }
    }

    fn session(&self, slug: &str) -> Session {
        let mut cache = self.cache.lock().unwrap();
        if let Some(index) = cache.iter().position(|(key, _)| key == slug) {
            let (key, session) = cache.remove(index).unwrap();
            cache.push_back((key, session.clone()));
            return session;
        }
        let session = Session::default();
        if cache.len() == 64 {
            cache.pop_front();
        }
        cache.push_back((slug.to_owned(), session.clone()));
        session
    }

    async fn open(&self, slug: &str, stale: Option<&Arc<Clip>>) -> Result<Arc<Clip>> {
        let session = self.session(slug);
        let mut cached = session.lock().await;
        match cached.as_ref() {
            Some(CachedClip::Missing(until)) if *until > tokio::time::Instant::now() => {
                return Err(MISSING)
            }
            Some(CachedClip::Ready(clip))
                if clip.expires > now() && stale.is_none_or(|stale| !Arc::ptr_eq(stale, clip)) =>
            {
                return Ok(clip.clone());
            }
            _ => (),
        }
        *cached = None;
        let data = self
            .gql
            .query(
                self.gql.request(None),
                OPERATION,
                json!({"slug":slug,"platform":"web"}),
            )
            .await
            .map_err(|_| FAILED)?;
        let clip = data.get("clip").ok_or(FAILED)?;
        if clip.is_null() {
            *cached = Some(CachedClip::Missing(
                tokio::time::Instant::now() + Duration::from_secs(30),
            ));
            return Err(MISSING);
        }
        let access = &clip["playbackAccessToken"];
        let signature = access["signature"].as_str().ok_or(FAILED)?;
        let token = access["value"].as_str().ok_or(FAILED)?;
        let expires = serde_json::from_str::<Value>(token).map_err(|_| FAILED)?["expires"]
            .as_u64()
            .ok_or(FAILED)?;
        let asset_files = |portrait: bool| {
            clip["assets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|asset| {
                    asset["aspectRatio"].as_f64().is_some_and(|ratio| {
                        if portrait {
                            ratio > 0.0 && ratio < 1.0
                        } else {
                            ratio >= 1.0
                        }
                    })
                })
                .flat_map(|asset| self.files(&asset["videoQualities"], signature, token, portrait))
                .collect::<Vec<_>>()
        };
        let mut h264 = self.files(&clip["videoQualities"], signature, token, false);
        let mut hevc = asset_files(false);
        let portrait = h264.is_empty() && hevc.is_empty();
        if portrait {
            h264 = self.files(&clip["videoQualities"], signature, token, true);
            hevc = asset_files(true);
        }
        for files in [&mut h264, &mut hevc] {
            files.sort_by_key(|(height, _)| *height);
            files.dedup_by_key(|(height, _)| *height);
        }
        if h264.is_empty() && hevc.is_empty() {
            return Err(FAILED);
        }
        let clip = Arc::new(Clip {
            h264,
            hevc,
            portrait,
            expires: expires.max(now() + 5),
        });
        *cached = Some(CachedClip::Ready(clip.clone()));
        Ok(clip)
    }

    fn files(
        &self,
        qualities: &Value,
        signature: &str,
        token: &str,
        portrait: bool,
    ) -> Vec<(u32, Url)> {
        let mut files = Vec::new();
        for entry in qualities.as_array().into_iter().flatten() {
            let Some(height) = entry["quality"]
                .as_str()
                .and_then(decimal)
                .and_then(|height| u32::try_from(height).ok())
                .filter(|height| (1..=4320).contains(height))
            else {
                continue;
            };
            let Some(source) = entry["sourceURL"].as_str() else {
                continue;
            };
            let url = media_url(source);

            let Some(mut url) = url else { continue };
            if url.path_segments().is_some_and(|mut segments| {
                segments.any(|segment| segment.eq_ignore_ascii_case("portrait"))
            }) != portrait
            {
                continue;
            }
            let pairs: Vec<_> = url
                .query_pairs()
                .filter(|(key, _)| !matches!(key.as_ref(), "sig" | "token"))
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect();
            url.query_pairs_mut()
                .clear()
                .extend_pairs(pairs)
                .append_pair("sig", signature)
                .append_pair("token", token);
            files.push((height, url));
        }
        files
    }



    async fn get(
        &self,
        files: &[(u32, Url)],
        height: u32,
        range: Option<&header::HeaderValue>,
    ) -> Result<reqwest::Response> {
        let (_, url) = files
            .iter()
            .find(|(candidate, _)| *candidate == height)
            .ok_or(MISSING)?;
        let mut request = self.files.get(url.clone());
        if let Some(range) = range {
            request = request.header(header::RANGE, range.clone())
        }
        request.send().await.map_err(|_| FAILED)
    }

    pub(crate) async fn respond(
        &self,
        slug: &str,
        file: &str,
        headers: &HeaderMap,
    ) -> Result<Response<Body>> {
        if !headers
            .get_all("sec-fetch-site")
            .iter()
            .all(|site| site == "same-origin")
        {
            return Err(StatusCode::FORBIDDEN);
        }
        if !valid_slug(slug) {
            return Err(MISSING);
        }
        if matches!(file, "qualities" | "qualities-hevc" | "qualities-h264") {
            let clip = self.open(slug, None).await?;
            let (source, files) =
                if file == "qualities-hevc" || (file == "qualities" && clip.h264.is_empty()) {
                    ("hevc", &clip.hevc)
                } else {
                    ("h264", &clip.h264)
                };
            if files.is_empty() {
                return Err(MISSING);
            }
            let other = if source == "h264" {
                &clip.hevc
            } else {
                &clip.h264
            };
            let alternate = other
                .iter()
                .any(|(_, url)| !files.iter().any(|(_, current)| current == url));
            let heights: Vec<_> = files.iter().map(|(height, _)| *height).collect();
            return Ok(crate::playback::reply(
                StatusCode::OK,
                "application/json",
                Body::from(json!({"source":source,"heights":heights,"portrait":clip.portrait,"alternate":alternate}).to_string()),
            ));
        }
        let (source, height) = file
            .strip_suffix(".mp4")
            .and_then(|part| part.split_once('-'))
            .ok_or(MISSING)?;
        let files: fn(&Clip) -> &[(u32, Url)] = match source {
            "h264" => |clip| &clip.h264,
            "hevc" => |clip| &clip.hevc,
            _ => return Err(MISSING),
        };
        let height = decimal(height)
            .and_then(|height| u32::try_from(height).ok())
            .filter(|height| (1..=4320).contains(height))
            .ok_or(MISSING)?;
        let range = range(headers)?;
        let permit = self
            .streams
            .clone()
            .try_acquire_owned()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let clip = self.open(slug, None).await?;
        let mut upstream = self.get(files(&clip), height, range).await?;
        if matches!(
            upstream.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            let refreshed = self.open(slug, Some(&clip)).await?;
            upstream = self.get(files(&refreshed), height, range).await?;
        }
        let status = upstream.status();
        if status == StatusCode::RANGE_NOT_SATISFIABLE {
            return Err(status);
        }
        if !matches!(status, StatusCode::OK | StatusCode::PARTIAL_CONTENT)
            || !upstream
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(';').next())
                .is_some_and(|mime| {
                    [
                        "video/mp4",
                        "application/octet-stream",
                        "binary/octet-stream",
                    ]
                    .iter()
                    .any(|allowed| mime.trim().eq_ignore_ascii_case(allowed))
                })
        {
            return Err(FAILED);
        }
        let approved: Vec<_> = [
            header::CONTENT_LENGTH,
            header::CONTENT_RANGE,
            header::ACCEPT_RANGES,
        ]
        .into_iter()
        .filter_map(|name| {
            let value = upstream.headers().get(&name)?;
            let text = value.to_str().ok()?;
            let valid = match name {
                header::CONTENT_LENGTH => decimal(text).is_some(),
                header::ACCEPT_RANGES => text == "bytes",
                _ => text
                    .strip_prefix("bytes ")
                    .and_then(|value| value.split_once('/'))
                    .and_then(|(range, total)| range.split_once('-').map(|(a, b)| (a, b, total)))
                    .is_some_and(
                        |(a, b, total)| match (decimal(a), decimal(b), decimal(total)) {
                            (Some(a), Some(b), Some(total)) => a <= b && b < total,
                            _ => false,
                        },
                    ),
            };
            valid.then(|| (name, value.clone()))
        })
        .collect();
        if status == StatusCode::PARTIAL_CONTENT
            && !approved
                .iter()
                .any(|(name, _)| name == header::CONTENT_RANGE)
        {
            return Err(FAILED);
        }
        let stream = futures_util::stream::unfold(Some((upstream, permit)), |stream| async {
            let (mut upstream, permit) = stream?;
            match upstream.chunk().await {
                Ok(Some(bytes)) => Some((Ok(bytes), Some((upstream, permit)))),
                Ok(None) => None,
                Err(_) => Some((Err(std::io::Error::other("clip stream interrupted")), None)),
            }
        });
        let mut response = crate::playback::reply(status, "video/mp4", Body::from_stream(stream));
        response.headers_mut().extend(approved);
        Ok(response)
    }
}




