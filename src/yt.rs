//! Talks to YouTube: the official Data API, the public channel feeds and search suggestions.

use crate::store::{Seen, Store};
use crate::util::*;
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::Duration;

pub type Res<T> = Result<T, String>;

pub const NO_KEY: &str = "This needs a free YouTube API key (about 2 minutes, no card). Get one at \
https://console.cloud.google.com/apis/library/youtube.googleapis.com then run `tubesonar setup` in a \
terminal, or paste it in the extension settings in Claude Desktop. Do not paste it in chat.";

pub const DAILY_SEARCHES: i64 = 100;
pub const DAILY_UNITS: i64 = 10_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Long,
    Short,
    Live,
    All,
}

impl Kind {
    pub fn parse(s: &str) -> Res<Self> {
        Ok(match s {
            "long" => Self::Long,
            "short" => Self::Short,
            "live" => Self::Live,
            "all" => Self::All,
            _ => return Err("format must be long, short, live or all".into()),
        })
    }

    /// YouTube keeps one uploads playlist per format next to the main one.
    fn playlist(self, channel: &str, popular: bool) -> String {
        let prefix = match (self, popular) {
            (Self::Long, false) => "UULF",
            (Self::Long, true) => "UULP",
            (Self::Short, false) => "UUSH",
            (Self::Short, true) => "UUPS",
            (Self::Live, false) => "UULV",
            (Self::Live, true) => "UUPV",
            (Self::All, false) => "UU",
            (Self::All, true) => "PU",
        };
        format!("{prefix}{}", &channel[2..])
    }
}

#[derive(Clone, Debug, Default)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub channel_id: String,
    pub channel: String,
    pub published: i64,
    pub views: f64,
    pub likes: Option<f64>,
    pub comments: Option<f64>,
    /// 0 when unknown, which is the case for videos that only came from a feed.
    pub duration: i64,
    pub short: bool,
    pub upcoming: bool,
    pub category: String,
    pub tags: Vec<String>,
    pub description: String,
    pub paid: bool,
}

impl Video {
    pub fn age(&self) -> i64 {
        (now() - self.published).max(HOUR)
    }

    /// Views per hour since it was published.
    pub fn vph(&self) -> f64 {
        self.views / (self.age() as f64 / HOUR as f64)
    }

    fn seen(&self) -> Seen {
        Seen {
            id: self.id.clone(),
            seen: now(),
            published: self.published,
            views: self.views,
            duration: self.duration,
            short: self.short,
            channel_id: self.channel_id.clone(),
            channel: self.channel.clone(),
            title: self.title.clone(),
        }
    }
}

impl From<Seen> for Video {
    fn from(s: Seen) -> Self {
        Self {
            id: s.id,
            title: s.title,
            channel_id: s.channel_id,
            channel: s.channel,
            published: s.published,
            views: s.views,
            duration: s.duration,
            short: s.short,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Channel {
    pub id: String,
    pub title: String,
    pub handle: String,
    pub created: i64,
    pub country: String,
    pub description: String,
    pub topics: Vec<String>,
    /// None when the channel hides it.
    pub subs: Option<f64>,
    pub views: f64,
    pub videos: f64,
}

#[derive(Default, Clone)]
pub struct Search {
    pub q: String,
    pub days: Option<i64>,
    pub order: &'static str,
    pub kind: Option<Kind>,
    pub region: Option<String>,
    pub language: Option<String>,
    pub channel: Option<String>,
}

pub struct Found {
    pub videos: Vec<Video>,
    /// Set when the answer came from the local library instead of YouTube search.
    pub note: Option<String>,
}

/// Set for ten minutes after YouTube refuses a feed. Shared by every running copy through the cache folder.
const FEED_REST: &str = "feeds-resting";

pub struct Yt {
    agent: ureq::Agent,
    any_ip: ureq::Agent,
    pub store: Store,
    pub key: Option<String>,
    api: String,
    web: String,
    suggest: String,
    images: String,
    pub analytics: String,
    pub reporting: String,
    pub oauth: String,
    pub token: Mutex<Option<(String, i64)>>,
}

fn agent(ip: ureq::config::IpFamily) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    #[cfg(any(windows, target_os = "macos"))]
    let tls = TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    #[cfg(not(any(windows, target_os = "macos")))]
    let tls = {
        use ureq::tls::{parse_pem, PemItem};
        // Prefer the system's certificates, so company proxies work. Fall back to the built in ones.
        let file =
            std::env::var("SSL_CERT_FILE").unwrap_or_else(|_| "/etc/ssl/certs/ca-certificates.crt".into());
        let system: Vec<_> = std::fs::read(file)
            .map(|pem| {
                parse_pem(&pem)
                    .filter_map(|i| match i {
                        Ok(PemItem::Certificate(c)) => Some(c),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let roots = if system.is_empty() { RootCerts::WebPki } else { system.into() };
        // ring builds without extra tools on every Linux target, which matters more here than
        // the post-quantum support it lacks.
        #[allow(deprecated)]
        let crypto = rustls::crypto::ring::default_provider();
        TlsConfig::builder()
            .root_certs(roots)
            .unversioned_rustls_crypto_provider(std::sync::Arc::new(crypto))
            .build()
    };
    ureq::Agent::config_builder()
        .ip_family(ip)
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(concat!("tubesonar/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

/// YouTube sends counts as strings.
fn number(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.parse().ok())
}

fn time(v: &Value) -> i64 {
    v.as_str().and_then(parse_time).unwrap_or(0)
}

fn parse_video(v: &Value) -> Video {
    let (s, st) = (&v["snippet"], &v["statistics"]);
    let duration = parse_duration(v["contentDetails"]["duration"].as_str().unwrap_or(""));
    let live = v["liveStreamingDetails"].is_object();
    Video {
        id: text(&v["id"]),
        title: text(&s["title"]),
        channel_id: text(&s["channelId"]),
        channel: text(&s["channelTitle"]),
        published: time(&s["publishedAt"]),
        views: number(&st["viewCount"]).unwrap_or(0.0),
        likes: number(&st["likeCount"]),
        comments: number(&st["commentCount"]),
        duration,
        // The API has no Shorts flag. Three minutes is the longest a Short can be.
        short: duration > 0 && duration <= 180 && !live,
        upcoming: s["liveBroadcastContent"] == "upcoming",
        category: text(&s["categoryId"]),
        tags: s["tags"].as_array().map(|t| t.iter().map(text).collect()).unwrap_or_default(),
        description: text(&s["description"]),
        paid: v["paidProductPlacementDetails"]["hasPaidProductPlacement"] == true,
    }
}

fn parse_channel(v: &Value) -> Channel {
    let (s, st) = (&v["snippet"], &v["statistics"]);
    let hidden = st["hiddenSubscriberCount"] == true;
    Channel {
        id: text(&v["id"]),
        title: text(&s["title"]),
        handle: text(&s["customUrl"]),
        created: time(&s["publishedAt"]),
        country: text(&s["country"]),
        description: text(&s["description"]),
        topics: v["topicDetails"]["topicCategories"]
            .as_array()
            .map(|t| {
                t.iter().filter_map(|u| u.as_str()?.rsplit('/').next()).map(|t| t.replace('_', " ")).collect()
            })
            .unwrap_or_default(),
        subs: number(&st["subscriberCount"]).filter(|_| !hidden),
        views: number(&st["viewCount"]).unwrap_or(0.0),
        videos: number(&st["videoCount"]).unwrap_or(0.0),
    }
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = s.find(start)? + start.len();
    let to = s[from..].find(end)? + from;
    Some(&s[from..to])
}

/// Reads a channel feed into small rows: id, title, published, views, likes, is a Short, channel name.
pub fn parse_feed(xml: &str) -> Value {
    let rows = xml.split("<entry>").skip(1).filter_map(|e| {
        let views =
            between(e, "<media:statistics views=\"", "\"").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        let likes = between(e, "<media:starRating count=\"", "\"").and_then(|v| v.parse::<f64>().ok());
        Some(json!([
            between(e, "<yt:videoId>", "</yt:videoId>")?,
            unescape_xml(between(e, "<title>", "</title>")?),
            parse_time(between(e, "<published>", "</published>")?)?,
            views,
            likes,
            e.contains("youtube.com/shorts/"),
            unescape_xml(between(e, "<name>", "</name>").unwrap_or("")),
        ]))
    });
    Value::Array(rows.collect())
}

fn feed_videos(channel: &str, rows: &Value) -> Vec<Video> {
    rows.as_array().map(|a| a.iter().map(|r| feed_video(channel, r)).collect()).unwrap_or_default()
}

fn feed_video(channel: &str, r: &Value) -> Video {
    Video {
        id: text(&r[0]),
        title: text(&r[1]),
        channel_id: channel.to_string(),
        channel: text(&r[6]),
        published: r[2].as_i64().unwrap_or(0),
        views: r[3].as_f64().unwrap_or(0.0),
        likes: r[4].as_f64(),
        short: r[5] == true,
        ..Default::default()
    }
}

fn is_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

pub fn channel_id(s: &str) -> Option<String> {
    s.match_indices("UC").find_map(|(i, _)| {
        let id: String = s[i..].chars().take_while(|c| is_id_char(*c)).collect();
        let starts_clean = s[..i].chars().next_back().is_none_or(|c| !is_id_char(c));
        (id.len() == 24 && starts_clean).then_some(id)
    })
}

pub fn video_id(s: &str) -> Res<String> {
    let s = s.trim();
    let tail = ["v=", "youtu.be/", "/shorts/", "/embed/", "/live/", "/v/"]
        .iter()
        .find_map(|m| s.find(m).map(|i| &s[i + m.len()..]))
        .unwrap_or(s);
    let id: String = tail.chars().take_while(|c| is_id_char(*c)).collect();
    let rest_ok = tail[id.len()..].is_empty() || tail[id.len()..].starts_with(['?', '&', '/', '#']);
    if id.len() == 11 && rest_ok {
        Ok(id)
    } else {
        Err(format!("'{}' is not a YouTube video link or ID", clip(s, 60)))
    }
}

impl Yt {
    pub fn new(store: Store) -> Self {
        let base = std::env::var("TUBESONAR_TEST_URL").ok();
        let at =
            |real: &str, path: &str| base.as_ref().map_or_else(|| real.to_string(), |b| format!("{b}{path}"));
        Self {
            // IPv4 first. Many computers have an IPv6 address that leads nowhere, and waiting for it to
            // fail costs seconds on every new connection.
            agent: agent(ureq::config::IpFamily::Ipv4Only),
            any_ip: agent(ureq::config::IpFamily::Any),
            key: store.key(),
            store,
            api: at("https://www.googleapis.com/youtube/v3", "/api"),
            web: at("https://www.youtube.com", ""),
            suggest: at("https://suggestqueries.google.com", ""),
            images: at("https://i.ytimg.com", ""),
            analytics: at("https://youtubeanalytics.googleapis.com/v2", "/analytics"),
            reporting: at("https://youtubereporting.googleapis.com/v1", "/reporting"),
            oauth: at("https://oauth2.googleapis.com", "/oauth"),
            token: Mutex::new(None),
        }
    }

    /// Sends a form or JSON body. Not retried, because a second try could do the thing twice.
    pub fn post(&self, url: &str, body: &str, kind: &str, bearer: Option<&str>) -> Res<(u16, Value)> {
        let mut req = self.agent.post(url).header("Content-Type", kind);
        if let Some(t) = bearer {
            req = req.header("Authorization", format!("Bearer {t}"));
        }
        let mut r = req.send(body).map_err(|e| format!("Could not reach Google: {e}"))?;
        let v = r.body_mut().read_to_vec().map_err(|e| e.to_string())?;
        Ok((r.status().as_u16(), serde_json::from_slice(&v).unwrap_or_default()))
    }

    /// Downloads something as the signed in channel owner.
    pub fn get_as_owner(&self, url: &str, bearer: &str) -> Res<(u16, Vec<u8>)> {
        self.request(url, Some(("Authorization", &format!("Bearer {bearer}"))), 3)
    }

    pub fn download(&self, url: &str) -> Res<(u16, Vec<u8>)> {
        self.request(url, None, 3)
    }

    fn get(&self, url: &str, key: Option<&str>) -> Res<(u16, Vec<u8>)> {
        // In a header, so the key never ends up in a URL, a log or an error message.
        self.request(url, key.map(|k| ("X-Goog-Api-Key", k)), 3)
    }

    fn request(&self, url: &str, header: Option<(&str, &str)>, tries: u64) -> Res<(u16, Vec<u8>)> {
        let mut last = String::new();
        for attempt in 0..tries {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(300 * attempt));
            }
            let mut req = if attempt == 1 { &self.any_ip } else { &self.agent }.get(url);
            if let Some((k, v)) = header {
                req = req.header(k, v);
            }
            match req.call() {
                Ok(mut r) => {
                    let status = r.status().as_u16();
                    if status >= 500 && attempt + 1 < tries {
                        last = format!("YouTube answered with error {status}");
                        continue;
                    }
                    return match r.body_mut().with_config().limit(64 * 1024 * 1024).read_to_vec() {
                        Ok(b) => Ok((status, b)),
                        Err(e) => Err(format!("Could not read YouTube's answer: {e}")),
                    };
                }
                Err(e) => last = format!("Could not reach YouTube: {e}"),
            }
        }
        Err(last)
    }

    fn api(&self, method: &str, params: &[(&str, &str)], ttl: i64) -> Res<Value> {
        let query = params
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={}", encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        let id = format!("{method}?{query}");
        if let Some(v) = self.store.cached(&id, ttl) {
            return Ok(v);
        }
        let key = self.key.as_deref().ok_or(NO_KEY)?;
        let search = method == "search";
        if search && self.store.quota().1 >= DAILY_SEARCHES {
            return Err("quota: today's 100 YouTube searches are used up".into());
        }
        let (status, body) = self.get(&format!("{}/{id}", self.api), Some(key))?;
        self.store.spend(i64::from(!search), i64::from(search));
        let v: Value = serde_json::from_slice(&body)
            .map_err(|_| format!("YouTube sent an unreadable answer (HTTP {status})"))?;
        if status == 200 {
            self.store.put(&id, &v);
            return Ok(v);
        }
        let err = &v["error"];
        let reason = text(&err["errors"][0]["reason"]);
        let details = err["details"].to_string();
        Err(match reason.as_str() {
            "quotaExceeded" | "dailyLimitExceeded" | "rateLimitExceeded" => {
                format!("quota: YouTube says the daily limit for {method} is used up. It resets at midnight Pacific time.")
            }
            "commentsDisabled" => "Comments are turned off for this video.".into(),
            "accessNotConfigured" => "The YouTube Data API is not turned on for this key's project. Enable it at https://console.cloud.google.com/apis/library/youtube.googleapis.com and try again in a minute.".into(),
            _ if details.contains("API_KEY_INVALID") => {
                "YouTube rejected the API key. Run `tubesonar setup` to enter it again.".into()
            }
            _ if status == 404 => "not found".into(),
            _ => format!("YouTube error {status}: {}", clip(err["message"].as_str().unwrap_or(&reason), 200)),
        })
    }

    /// Search suggestions, as shown under the YouTube search box.
    pub fn suggest(&self, q: &str, language: &str, country: &str) -> Res<Vec<String>> {
        let id = format!("suggest:{language}:{country}:{q}");
        let v = match self.store.cached(&id, DAY) {
            Some(v) => v,
            None => {
                let url = format!(
                    "{}/complete/search?client=firefox&ds=yt&oe=utf-8&hl={}&gl={}&q={}",
                    self.suggest,
                    encode(language),
                    encode(country),
                    encode(q)
                );
                let (status, body) = self.get(&url, None)?;
                if status != 200 {
                    return Err(format!("Suggestions are not available right now (HTTP {status})"));
                }
                let v: Value = serde_json::from_str(&String::from_utf8_lossy(&body))
                    .map_err(|_| "Suggestions came back unreadable")?;
                self.store.put(&id, &v[1]);
                v[1].clone()
            }
        };
        Ok(v.as_array().map(|a| a.iter().map(text).collect()).unwrap_or_default())
    }

    /// The newest or most popular 15 videos of one format. The feed is free, with no key and no quota.
    /// When YouTube says it is asked too often, it gets a break and the API answers instead (2 lookups).
    pub fn feed(&self, channel: &str, kind: Kind, popular: bool, ttl: i64) -> Res<Vec<Video>> {
        let list = kind.playlist(channel, popular);
        let id = format!("feed:{list}");
        if let Some(rows) = self.store.cached(&id, ttl) {
            return Ok(feed_videos(channel, &rows));
        }
        let rows = match self.read_feed(&list)? {
            Some(rows) => rows,
            None => self.playlist(&list, kind)?,
        };
        self.store.put(&id, &rows);
        Ok(feed_videos(channel, &rows))
    }

    /// None when the feeds are resting and there is a key to use instead.
    fn read_feed(&self, list: &str) -> Res<Option<Value>> {
        if self.store.cached(FEED_REST, 10 * 60).is_none() {
            let url = format!("{}/feeds/videos.xml?playlist_id={list}", self.web);
            match self.request(&url, None, 1) {
                Ok((200, body)) => return Ok(Some(parse_feed(&String::from_utf8_lossy(&body)))),
                Ok((404, _)) => return Ok(Some(json!([]))),
                // A single failed connection says nothing about the next one.
                Err(_) if self.key.is_some() => return Ok(None),
                Err(e) => return Err(e),
                Ok(_) => self.store.put(FEED_REST, &json!(1)),
            }
        }
        if self.key.is_some() {
            return Ok(None);
        }
        Err("YouTube is limiting its free channel feeds on this connection right now. Try again in 10 minutes, or add a free API key with `tubesonar setup` to keep going.".into())
    }

    fn playlist(&self, list: &str, kind: Kind) -> Res<Value> {
        let params = [("part", "contentDetails"), ("playlistId", list), ("maxResults", "15")];
        let v = match self.api("playlistItems", &params, HOUR) {
            Err(e) if e == "not found" => return Ok(json!([])),
            r => r?,
        };
        let ids: Vec<String> = v["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|i| text(&i["contentDetails"]["videoId"]))
            .collect();
        let short = |v: &Video| match kind {
            Kind::Short => true,
            Kind::All => v.short,
            _ => false,
        };
        Ok(self
            .videos(&ids)?
            .iter()
            .map(|v| json!([v.id, v.title, v.published, v.views, v.likes, short(v), v.channel]))
            .collect())
    }

    pub fn remember(&self, videos: &[Video]) {
        self.store.remember(videos.iter().map(Video::seen).collect());
    }

    pub fn videos(&self, ids: &[String]) -> Res<Vec<Video>> {
        let mut out = Vec::new();
        for chunk in ids.chunks(50) {
            let v = self.api(
                "videos",
                &[
                    (
                        "part",
                        "snippet,statistics,contentDetails,liveStreamingDetails,paidProductPlacementDetails",
                    ),
                    ("id", &chunk.join(",")),
                    ("maxResults", "50"),
                ],
                HOUR,
            )?;
            out.extend(v["items"].as_array().into_iter().flatten().map(parse_video));
        }
        self.remember(&out);
        Ok(out)
    }

    pub fn popular(&self, region: &str, category: &str) -> Res<Vec<Video>> {
        let v = self.api(
            "videos",
            &[
                ("part", "snippet,statistics,contentDetails,liveStreamingDetails"),
                ("chart", "mostPopular"),
                ("regionCode", region),
                ("videoCategoryId", category),
                ("maxResults", "50"),
            ],
            HOUR,
        )?;
        let out: Vec<Video> = v["items"].as_array().into_iter().flatten().map(parse_video).collect();
        self.remember(&out);
        Ok(out)
    }

    pub fn channels(&self, ids: &[String]) -> Res<Vec<Channel>> {
        let mut unique = ids.to_vec();
        unique.sort();
        unique.dedup();
        let mut out = Vec::new();
        for chunk in unique.chunks(50) {
            let v = self.api(
                "channels",
                &[
                    ("part", "snippet,statistics,topicDetails"),
                    ("id", &chunk.join(",")),
                    ("maxResults", "50"),
                ],
                6 * HOUR,
            )?;
            out.extend(v["items"].as_array().into_iter().flatten().map(parse_channel));
        }
        Ok(out)
    }

    /// Accepts a channel ID, @handle, channel link or a link to one of its videos.
    pub fn resolve(&self, input: &str) -> Res<String> {
        let s = input.trim();
        if let Some(id) = channel_id(s) {
            return Ok(id);
        }
        if s.contains("watch?v=") || s.contains("youtu.be/") || s.contains("/shorts/") {
            let v = self.videos(&[video_id(s)?])?;
            return v.first().map(|v| v.channel_id.clone()).ok_or_else(|| "That video was not found".into());
        }
        let name = s
            .rsplit_once("youtube.com/")
            .map_or(s, |(_, t)| t)
            .trim_start_matches("c/")
            .trim_start_matches("user/")
            .trim_start_matches('@');
        let name = name.split(['/', '?']).next().unwrap_or(name);
        if name.is_empty() {
            return Err("Give a channel ID, @handle or channel link".into());
        }
        let known = |spaces: bool| {
            let norm = |t: &str| {
                let t = t.to_lowercase();
                if spaces {
                    t
                } else {
                    t.replace(' ', "")
                }
            };
            let want = norm(name);
            self.store.library().into_iter().rev().find(|v| norm(&v.channel) == want).map(|v| v.channel_id)
        };
        if self.key.is_none() {
            return known(false).ok_or_else(|| {
                format!("Without an API key a channel has to be given by its ID (starts with UC, on the channel's About page under Share). {NO_KEY}")
            });
        }
        let handle = name.replace(' ', "");
        let v = self.api("channels", &[("part", "id"), ("forHandle", &handle)], 7 * DAY)?;
        v["items"][0]["id"]
            .as_str()
            .map(str::to_string)
            .or_else(|| known(true))
            .ok_or_else(|| format!("No channel found for '{}'. Try its exact @handle.", clip(name, 40)))
    }

    /// Recent uploads. Uses the API for up to `n` videos, or the free feed (15) without a key.
    pub fn uploads(&self, channel: &str, kind: Kind, popular: bool, n: usize) -> Res<Vec<Video>> {
        if self.key.is_none() || popular {
            let mut v = self.feed(channel, kind, popular, HOUR)?;
            if self.key.is_some() && !v.is_empty() {
                let ids: Vec<String> = v.iter().map(|v| v.id.clone()).collect();
                if let Ok(full) = self.videos(&ids) {
                    v = merge_format(full, &v);
                }
            } else {
                self.remember(&v);
            }
            v.truncate(n);
            return Ok(v);
        }
        let list = kind.playlist(channel, false);
        let (mut ids, mut page) = (Vec::new(), String::new());
        while ids.len() < n {
            let r = self.api(
                "playlistItems",
                &[
                    ("part", "contentDetails"),
                    ("playlistId", &list),
                    ("maxResults", "50"),
                    ("pageToken", &page),
                ],
                HOUR,
            );
            let v = match r {
                Err(e) if e == "not found" => break,
                r => r?,
            };
            ids.extend(
                v["items"].as_array().into_iter().flatten().map(|i| text(&i["contentDetails"]["videoId"])),
            );
            page = text(&v["nextPageToken"]);
            if page.is_empty() {
                break;
            }
        }
        ids.truncate(n);
        let mut v = self.videos(&ids)?;
        match kind {
            Kind::Short => v.iter_mut().for_each(|v| v.short = true),
            Kind::Long | Kind::Live => v.iter_mut().for_each(|v| v.short = false),
            Kind::All => {}
        }
        v.retain(|v| !v.upcoming);
        v.sort_by_key(|v| -v.published);
        Ok(v)
    }

    pub fn search(&self, s: &Search) -> Res<Found> {
        let after = s.days.map(|d| {
            // Rounded to the day, so the same question hits the cache.
            format_time((now() - d * DAY).div_euclid(DAY) * DAY)
        });
        let ask = |duration: &str| {
            self.api(
                "search",
                &[
                    ("part", "id"),
                    ("type", "video"),
                    ("maxResults", "50"),
                    ("q", &s.q),
                    ("order", s.order),
                    ("publishedAfter", after.as_deref().unwrap_or("")),
                    ("videoDuration", duration),
                    ("eventType", if s.kind == Some(Kind::Live) { "live" } else { "" }),
                    ("regionCode", s.region.as_deref().unwrap_or("")),
                    ("relevanceLanguage", s.language.as_deref().unwrap_or("")),
                    ("channelId", s.channel.as_deref().unwrap_or("")),
                ],
                DAY,
            )
        };
        let v = match ask(if s.kind == Some(Kind::Short) { "short" } else { "" }) {
            Ok(v) => v,
            Err(e) if e == NO_KEY || e.starts_with("quota") => return self.search_library(s, &e),
            Err(e) => return Err(e),
        };
        let mut videos = self.found(&v, s.kind)?;
        // Some topics are nearly all Shorts, which leaves little when long videos were asked for.
        if s.kind == Some(Kind::Long)
            && videos.len() < 15
            && v["items"].as_array().is_some_and(|i| i.len() > 40)
        {
            if let Ok(more) = ask("medium").and_then(|v| self.found(&v, s.kind)) {
                videos.extend(more);
                let mut seen = std::collections::HashSet::new();
                videos.retain(|v| seen.insert(v.id.clone()));
            }
        }
        Ok(Found { videos, note: None })
    }

    fn found(&self, v: &Value, kind: Option<Kind>) -> Res<Vec<Video>> {
        let ids: Vec<String> = v["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| Some(i["id"]["videoId"].as_str()?.to_string()))
            .collect();
        let found = self.videos(&ids)?;
        // videos.list does not promise the order of the search.
        let mut videos: Vec<Video> =
            ids.iter().filter_map(|id| found.iter().find(|v| v.id == *id).cloned()).collect();
        videos.retain(|v| !v.upcoming && fits(v, kind));
        Ok(videos)
    }

    fn search_library(&self, s: &Search, why: &str) -> Res<Found> {
        let want: Vec<String> = words(&s.q).into_iter().map(|w| stem(&w)).collect();
        let oldest = s.days.map_or(0, |d| now() - d * DAY);
        let mut hits: Vec<(usize, Video)> = self
            .store
            .library()
            .into_iter()
            .filter(|v| v.published >= oldest)
            .filter(|v| s.channel.as_ref().is_none_or(|c| *c == v.channel_id))
            .filter_map(|v| {
                let have: Vec<String> =
                    words(&format!("{} {}", v.title, v.channel)).iter().map(|w| stem(w)).collect();
                let n = want.iter().filter(|w| have.contains(w)).count();
                (n * 2 > want.len() || want.is_empty()).then(|| (n, v.into()))
            })
            .filter(|(_, v)| fits(v, s.kind))
            .collect();
        if hits.is_empty() {
            return Err(if why == NO_KEY {
                format!("Nothing about this in the local library yet, and searching all of YouTube needs a key. {NO_KEY}")
            } else {
                format!("{why}, and the local library has nothing on this. Searches reset at midnight Pacific time. Channel tools and keyword suggestions still work.")
            });
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.views.total_cmp(&a.1.views)));
        hits.truncate(50);
        let reason = if why == NO_KEY { "no API key set" } else { "today's searches are used up" };
        Ok(Found {
            videos: hits.into_iter().map(|h| h.1).collect(),
            note: Some(format!("Searched the local library only ({reason}), so this is not all of YouTube.")),
        })
    }

    /// Finds channels for a topic through YouTube's channel search.
    pub fn search_channels(&self, q: &str, region: &str) -> Res<Vec<String>> {
        let v = self.api(
            "search",
            &[("part", "id"), ("type", "channel"), ("maxResults", "50"), ("q", q), ("regionCode", region)],
            DAY,
        )?;
        Ok(v["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| Some(i["id"]["channelId"].as_str()?.to_string()))
            .collect())
    }

    /// Top level comments as (text, likes, replies, published).
    pub fn comments(
        &self,
        video: Option<&str>,
        channel: Option<&str>,
        newest: bool,
        pages: usize,
    ) -> Res<Vec<(String, f64, f64, i64)>> {
        let (mut out, mut page) = (Vec::new(), String::new());
        for _ in 0..pages {
            let v = self.api(
                "commentThreads",
                &[
                    ("part", "snippet"),
                    ("videoId", video.unwrap_or("")),
                    ("allThreadsRelatedToChannelId", channel.unwrap_or("")),
                    ("order", if newest { "time" } else { "relevance" }),
                    ("textFormat", "plainText"),
                    ("maxResults", "100"),
                    ("pageToken", &page),
                ],
                6 * HOUR,
            )?;
            for i in v["items"].as_array().into_iter().flatten() {
                let c = &i["snippet"]["topLevelComment"]["snippet"];
                out.push((
                    text(&c["textDisplay"]),
                    number(&c["likeCount"]).unwrap_or(0.0),
                    number(&i["snippet"]["totalReplyCount"]).unwrap_or(0.0),
                    time(&c["publishedAt"]),
                ));
            }
            page = text(&v["nextPageToken"]);
            if page.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    pub fn thumbnail(&self, id: &str, name: &str) -> Res<Vec<u8>> {
        let (status, body) = self.get(&format!("{}/vi/{id}/{name}.jpg", self.images), None)?;
        if status == 200 {
            Ok(body)
        } else {
            Err(format!("No thumbnail for {id}"))
        }
    }

    /// Checks a key with the cheapest call there is.
    pub fn check_key(&self) -> Res<()> {
        let key = self.key.as_deref().ok_or(NO_KEY)?;
        let url = format!("{}/i18nRegions?part=id", self.api);
        let (status, body) = self.get(&url, Some(key))?;
        self.store.spend(1, 0);
        if status == 200 {
            return Ok(());
        }
        let v: Value = serde_json::from_slice(&body).unwrap_or_default();
        Err(clip(v["error"]["message"].as_str().unwrap_or("YouTube rejected the key"), 300))
    }
}

/// Feeds know for certain what is a Short. The API knows everything else.
pub fn merge_format(full: Vec<Video>, feed: &[Video]) -> Vec<Video> {
    feed.iter()
        .filter_map(|f| {
            let mut v = full.iter().find(|v| v.id == f.id)?.clone();
            v.short = f.short;
            Some(v)
        })
        .collect()
}

pub fn fits(v: &Video, kind: Option<Kind>) -> bool {
    match kind {
        Some(Kind::Short) => v.short,
        Some(Kind::Long) => !v.short,
        _ => true,
    }
}

/// Just enough stemming to match singular and plural.
pub fn stem(w: &str) -> String {
    if w.chars().count() > 3 && w.ends_with('s') && !w.ends_with("ss") {
        w[..w.len() - 1].to_string()
    } else {
        w.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        for s in [
            "dQw4w9WgXcQ",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=3",
            "https://youtu.be/dQw4w9WgXcQ?si=x",
            "https://youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube.com/live/dQw4w9WgXcQ/",
        ] {
            assert_eq!(video_id(s).as_deref(), Ok("dQw4w9WgXcQ"), "{s}");
        }
        assert!(video_id("not a video").is_err());
        assert!(video_id("dQw4w9WgXcQextra").is_err());
        let id = "UCX6OQ3DkcsbYNE6H8uQQuVA";
        assert_eq!(channel_id(id).as_deref(), Some(id));
        assert_eq!(channel_id(&format!("https://youtube.com/channel/{id}/videos")).as_deref(), Some(id));
        assert_eq!(channel_id("@UConn"), None);
        assert_eq!(Kind::Short.playlist(id, false), "UUSHX6OQ3DkcsbYNE6H8uQQuVA");
    }

    #[test]
    fn feed() {
        let rows = parse_feed(include_str!("../tests/fixtures/feed.xml"));
        let v = feed_video("UC1", &rows[0]);
        assert_eq!(rows.as_array().unwrap().len(), 2);
        assert_eq!(v.title, "Cops & Robbers");
        assert_eq!(v.views, 1000.0);
        assert_eq!(v.likes, Some(50.0));
        assert!(v.short);
        assert!(!feed_video("UC1", &rows[1]).short);
    }
}
