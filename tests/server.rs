//! Runs the real program against a stand-in for YouTube that answers in the documented formats.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

const KEY: &str = "test-key-123";

struct Fake {
    url: String,
    home: PathBuf,
    hits: Arc<Mutex<Vec<String>>>,
}

fn chan(n: usize) -> String {
    format!("UC{n:022}")
}

fn days_ago(d: i64) -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
        / 86_400
        - d;
    // Civil date from a day number.
    let z = t + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{:02}T12:00:00Z", doy - (153 * mp + 2) / 5 + 1)
}

fn video(id: &str) -> Value {
    let n: usize = id[3..].parse().unwrap();
    let hit = n == 1;
    json!({
        "id": id,
        "snippet": {
            "publishedAt": days_ago(10), "channelId": chan(n % 5), "channelTitle": format!("Channel {}", n % 5),
            "title": if hit { "Police Bodycam: | He Never Saw It Coming".into() } else { format!("Police bodycam arrest {n}") },
            "description": "Thanks to our sponsor!\nGet 20% off https://brandco.com/me\nhttps://instagram.com/me",
            "tags": ["police", "bodycam", format!("t{n}")], "categoryId": "24", "liveBroadcastContent": "none"
        },
        "statistics": {"viewCount": if hit { "900000" } else { "10000" }, "likeCount": "500", "commentCount": "20"},
        "contentDetails": {"duration": if n >= 40 { "PT45S" } else { "PT12M3S" }},
        "paidProductPlacementDetails": {"hasPaidProductPlacement": n % 2 == 0}
    })
}

fn param(url: &str, name: &str) -> String {
    url.split(['?', '&']).find_map(|p| p.strip_prefix(&format!("{name}="))).unwrap_or("").replace("%2C", ",")
}

/// The owner side: tokens, analytics reports and the daily thumbnail files.
fn owner_answer(url: &str, method: &str, body: &str, bearer: Option<&str>) -> (u16, String) {
    let ok = |v: Value| (200, v.to_string());
    if url == "/oauth/token" {
        return if body.contains("refresh_token=good") {
            ok(json!({"access_token": "tok", "expires_in": 3600}))
        } else {
            (400, json!({"error": "invalid_grant"}).to_string())
        };
    }
    if bearer != Some("Bearer tok") {
        return (401, json!({"error": {"message": "no login"}}).to_string());
    }
    if url.starts_with("/reporting/file") {
        return (200, "date,channel_id,video_id,video_thumbnail_impressions,video_thumbnail_impressions_ctr\n20261220,UC1,vid00000001,1000,0.10\n20261220,UC1,vid00000002,1000,0.02\n20261220,UC1,vid00000003,1000,0.05\n".into());
    }
    if url.starts_with("/reporting/jobs/job1/reports") {
        return ok(
            json!({"reports": [{"id": "1", "startTime": "2026-12-20T08:00:00Z", "createTime": "2026-12-21T08:00:00Z", "downloadUrl": "BASE/reporting/file1"}]}),
        );
    }
    if url.starts_with("/reporting/jobs") {
        return if method == "POST" {
            assert!(body.contains("channel_reach_basic_a1"));
            ok(json!({"id": "job1", "reportTypeId": "channel_reach_basic_a1"}))
        } else {
            ok(json!({}))
        };
    }
    assert!(url.contains("ids=channel%3D%3DMINE"));
    ok(match param(url, "dimensions").as_str() {
        "" => json!({"rows": [[5000, 9000, 108, 41.5, 60, 4]]}),
        "creatorContentType" => {
            json!({"rows": [["VIDEO_ON_DEMAND", 4000, 8500, 40.0], ["SHORTS", 1000, 500, 75.0]]})
        }
        "subscribedStatus" => json!({"rows": [["UNSUBSCRIBED", 4500, 8000, 39.0]]}),
        "video" => json!({"rows": [
            ["vid00000001", 3000, 5000, 300, 60.0, 30, 1], ["vid00000002", 1500, 3000, 200, 50.0, 3, 1], ["vid00000003", 500, 1000, 100, 20.0, 1, 0]
        ]}),
        "elapsedVideoTimeRatio" => {
            json!({"rows": (1..=100).map(|i| json!([f64::from(i) / 100.0, if i < 50 { 0.8 } else { 0.4 }, 0.7])).collect::<Vec<_>>()})
        }
        "insightTrafficSourceType" => {
            json!({"rows": [["YT_SEARCH", 3000, 100, 95], ["RELATED_VIDEO", 1000, 100, 120]]})
        }
        "insightTrafficSourceDetail" if url.contains("YT_SEARCH") => {
            json!({"rows": [["cop chase 2026", 800]]})
        }
        "insightTrafficSourceDetail" => json!({"rows": [["vid00000007", 300]]}),
        d => panic!("unexpected report {d}"),
    })
}

fn answer(url: &str, key: Option<&str>) -> (u16, String) {
    let ids = || param(url, "id").split(',').map(str::to_string).collect::<Vec<_>>();
    if url.starts_with("/api/") && key != Some(KEY) {
        return (400, json!({"error": {"code": 400, "message": "API key not valid.", "errors": [{"reason": "badRequest"}], "details": [{"reason": "API_KEY_INVALID"}]}}).to_string());
    }
    if url.starts_with("/api/search") {
        if param(url, "q") == "empty" {
            return (
                403,
                json!({"error": {"code": 403, "message": "quota", "errors": [{"reason": "quotaExceeded"}]}})
                    .to_string(),
            );
        }
        if param(url, "type") == "channel" {
            return (
                200,
                json!({"items": [{"id": {"channelId": chan(1)}}, {"id": {"channelId": chan(2)}}]})
                    .to_string(),
            );
        }
        let items: Vec<Value> = (1..=45).map(|n| json!({"id": {"videoId": format!("vid{n:08}")}})).collect();
        return (200, json!({ "items": items }).to_string());
    }
    if url.starts_with("/api/videos") {
        let list = if param(url, "chart").is_empty() {
            ids()
        } else {
            vec!["vid00000003".into(), "vid00000001".into()]
        };
        return (200, json!({"items": list.iter().filter(|i| i.starts_with("vid")).map(|i| video(i)).collect::<Vec<_>>()}).to_string());
    }
    if url.starts_with("/api/channels") {
        if !param(url, "forHandle").is_empty() {
            let known = param(url, "forHandle") == "known";
            return (200, if known { json!({"items": [{"id": chan(1)}]}) } else { json!({}) }.to_string());
        }
        let items: Vec<Value> = ids().iter().map(|i| {
            let n: u64 = i[2..].parse().unwrap();
            json!({"id": i, "snippet": {"title": format!("Channel {n}"), "customUrl": format!("@c{n}"), "publishedAt": days_ago(900), "country": "US"},
                "statistics": {"subscriberCount": (1000 * 10u64.pow(n as u32)).to_string(), "viewCount": "5000000", "videoCount": "100", "hiddenSubscriberCount": false},
                "topicDetails": {"topicCategories": ["https://en.wikipedia.org/wiki/Video_game_culture"]}})
        }).collect();
        return (200, json!({ "items": items }).to_string());
    }
    if url.starts_with("/api/playlistItems") {
        if param(url, "playlistId").starts_with("UUSH") {
            return (404, json!({"error": {"code": 404, "message": "gone", "errors": [{"reason": "playlistNotFound"}]}}).to_string());
        }
        let items: Vec<Value> =
            (1..=20).map(|n| json!({"contentDetails": {"videoId": format!("vid{n:08}")}})).collect();
        return (200, json!({ "items": items }).to_string());
    }
    if url.starts_with("/api/commentThreads") {
        if param(url, "videoId") == "vid00000002" {
            return (
                403,
                json!({"error": {"code": 403, "message": "off", "errors": [{"reason": "commentsDisabled"}]}})
                    .to_string(),
            );
        }
        let c = |t: &str, l: u32| json!({"snippet": {"totalReplyCount": 1, "topLevelComment": {"snippet": {"textDisplay": t, "likeCount": l, "publishedAt": days_ago(1)}}}});
        return (
            200,
            json!({"items": [c("nice", 3), c("how did he do that?", 9), c("please make a part 2", 5)]})
                .to_string(),
        );
    }
    if url.starts_with("/api/i18nRegions") {
        return (200, "{}".into());
    }
    if url.starts_with("/feeds/") {
        let list = param(url, "playlist_id");
        let c = &list[4..];
        let rows: String = (0..6).map(|i| format!(
            "<entry><yt:videoId>fee{c:.0}{i:08}</yt:videoId><title>Feed {i}</title><link href=\"https://www.youtube.com/watch?v=x\"/><name>Channel</name><published>{}</published><media:statistics views=\"10000\"/></entry>",
            days_ago(20 + i)
        )).collect();
        return (200, format!("<feed>{rows}</feed>"));
    }
    if url.starts_with("/complete/") {
        let q = param(url, "q").replace("%20", " ");
        return (200, json!([q, [q, format!("{q} arrests"), format!("{q} karen")]]).to_string());
    }
    if url.starts_with("/vi/") {
        return (200, "jpegbytes".into());
    }
    (404, "{}".into())
}

fn fake(name: &str) -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let hits = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&hits);
    let base = url.clone();
    let refuse = name == "resting";
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let log = Arc::clone(&log);
            let base = base.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let (mut first, mut key, mut bearer, mut length) = (String::new(), None, None, 0);
                r.read_line(&mut first).unwrap();
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap() < 3 {
                        break;
                    }
                    if let Some(v) = h.to_lowercase().strip_prefix("x-goog-api-key:") {
                        key = Some(v.trim().to_string());
                    }
                    if let Some(v) = h.strip_prefix("authorization:").or(h.strip_prefix("Authorization:")) {
                        bearer = Some(v.trim().to_string());
                    }
                    if let Some(v) = h.to_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let Some(path) = first.split(' ').nth(1) else { return };
                assert!(!path.contains(KEY), "the key must never be in a URL");
                log.lock().unwrap().push(path.to_string());
                let mut sent = vec![0; length];
                r.read_exact(&mut sent).unwrap();
                let owner = ["/oauth", "/analytics", "/reporting"].iter().any(|p| path.starts_with(p));
                let (code, body) = if refuse && path.starts_with("/feeds/") {
                    (503, String::new())
                } else if owner {
                    let method = first.split(' ').next().unwrap();
                    owner_answer(path, method, &String::from_utf8_lossy(&sent), bearer.as_deref())
                } else {
                    answer(path, key.as_deref())
                };
                let body = body.replace("BASE", &base);
                let _ = write!(
                    s,
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    let home = std::env::temp_dir().join(format!("tubesonar-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    Fake { url, home, hits }
}

impl Fake {
    fn command(&self, key: Option<&str>, what: &str) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_tubesonar"));
        c.arg(what).env("TUBESONAR_TEST_URL", &self.url).env("TUBESONAR_HOME", &self.home);
        c.env_remove("YOUTUBE_API_KEY").env("NO_PROXY", "127.0.0.1").env("no_proxy", "127.0.0.1");
        if let Some(k) = key {
            c.env("YOUTUBE_API_KEY", k);
        }
        c
    }
    fn ask(&self, key: Option<&str>, calls: &[(&str, Value)]) -> Vec<(bool, String)> {
        let mut p = self.command(key, "serve").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut stdin = p.stdin.take().unwrap();
        let mut out = BufReader::new(p.stdout.take().unwrap());
        let answers = calls.iter().map(|(name, args)| {
            let m = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": name, "arguments": args}});
            writeln!(stdin, "{m}").unwrap();
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(v["id"], 7);
            let text: Vec<&str> = v["result"]["content"].as_array().unwrap().iter().filter_map(|c| c["text"].as_str()).collect();
            println!("--- {name}\n{}\n", text.join("\n"));
            (v["result"]["isError"] == false, text.join("\n"))
        }).collect();
        drop(stdin);
        let mut rest = String::new();
        out.read_to_string(&mut rest).unwrap();
        assert!(rest.is_empty() && p.wait().unwrap().success());
        answers
    }
    fn count(&self, part: &str) -> usize {
        self.hits.lock().unwrap().iter().filter(|h| h.contains(part)).count()
    }
}

#[test]
fn every_tool_works_with_a_key() {
    let f = fake("key");
    let c = chan(1);
    let r = f.ask(
        Some(KEY),
        &[
            ("outliers", json!({"topic": "police bodycam"})),
            ("outliers", json!({"topic": "police bodycam", "max_subs": 500})),
            ("search", json!({"query": "police bodycam", "format": "short"})),
            ("search", json!({"query": "police", "type": "channel"})),
            ("keywords", json!({"seed": "police bodycam", "score": 2})),
            ("trending", json!({"category": "gaming"})),
            ("channel", json!({"channel": "@known"})),
            ("channel_videos", json!({"channel": c, "format": "long"})),
            ("similar_channels", json!({"channel": c})),
            ("video", json!({"videos": ["https://youtu.be/vid00000001"], "description": true})),
            ("comments", json!({"video": "vid00000001", "filter": "questions"})),
            ("comments", json!({"topic": "police bodycam", "filter": "requests"})),
            ("comments", json!({"video": "vid00000002"})),
            ("best_time", json!({"channel": c})),
            ("audit", json!({"channel": c})),
            ("sponsors", json!({"channels": [c]})),
            ("track", json!({"action": "add", "targets": [c, "vid00000001"]})),
            ("track", json!({"action": "list"})),
            ("thumbnails", json!({"videos": ["vid00000001"]})),
            ("channel", json!({"channel": "@nobody"})),
            ("status", json!({})),
        ],
    );
    let has = |i: usize, part: &str| assert!(r[i].1.contains(part), "answer {i} lacks '{part}':\n{}", r[i].1);
    has(0, "90 | 10K | 900K");
    has(0, "Police Bodycam: / He Never Saw It Coming | Channel 1 | vid00000001");
    assert!(!r[1].1.contains("vid00000001"));
    has(2, "0:45");
    assert!(!r[2].1.contains("12:03"));
    has(3, "@c1");
    has(4, "keyword | score");
    has(4, "Tags the ranking videos share: bodycam, police");
    assert!(r[5].1.find("vid00000001") < r[5].1.find("vid00000003"));
    has(6, "subs 10K");
    has(6, "Video game culture");
    has(7, "vid00000001");
    has(8, "niche searched: police bodycam");
    assert!(!r[8].1.contains(&c));
    has(9, "90x channel");
    has(9, "description:");
    has(10, "how did he do that?");
    assert!(!r[10].1.contains("nice"));
    has(11, "please make a part 2");
    assert!(!r[12].0);
    has(12, "turned off");
    has(13, "20 uploads");
    has(14, "to do:");
    has(15, "brandco.com");
    assert!(!r[15].1.contains("instagram"));
    has(17, "vid00000001");
    assert!(!r[19].0);
    has(20, "API key: works");
    assert!(r.iter().enumerate().all(|(i, a)| a.0 || i == 12 || i == 19));
    // The second outliers call asked the same question, so it came from the cache.
    assert_eq!(
        f.hits
            .lock()
            .unwrap()
            .iter()
            .filter(|h| h.contains("/api/search") && h.contains("viewCount") && h.contains("bodycam"))
            .count(),
        2
    );
}

#[test]
fn keeps_working_when_searches_run_out() {
    let f = fake("quota");
    let r = f.ask(
        Some(KEY),
        &[("search", json!({"query": "empty"})), ("search", json!({"query": "police bodycam"}))],
    );
    assert!(!r[0].0 && r[0].1.contains("midnight Pacific"));
    let day_file = f.home.join("quota.json");
    let q = std::fs::read_to_string(&day_file).unwrap();
    let mut v: Value = serde_json::from_str(&q).unwrap();
    v["searches"] = json!(100);
    std::fs::write(&day_file, v.to_string()).unwrap();
    let before = f.count("/api/search");
    let r = f.ask(
        Some(KEY),
        &[("search", json!({"query": "bodycam arrests"})), ("search", json!({"query": "police bodycam"}))],
    );
    assert!(r[0].0 && r[0].1.contains("local library only") && r[0].1.contains("vid000000"));
    assert!(!r[1].1.contains("local library"), "a cached search costs nothing");
    assert_eq!(f.count("/api/search"), before);
}

#[test]
fn without_a_key_and_with_a_bad_one() {
    let f = fake("nokey");
    let r = f.ask(
        None,
        &[
            ("outliers", json!({"channels": [chan(1)], "min_x": 0.5})),
            ("keywords", json!({"seed": "police bodycam"})),
            ("video", json!({"videos": ["vid00000001"]})),
            ("track", json!({"action": "add", "targets": [chan(1)]})),
        ],
    );
    assert!(r[0].0 && r[0].1.contains("1.0 | 10K | 10K"));
    assert!(r[1].0 && r[1].1.contains("police bodycam arrests"));
    assert!(!r[2].0 && r[2].1.contains("free YouTube API key"));
    assert!(r[3].0);
    assert_eq!(f.count("/api/"), 0);
    let r = f.ask(Some("wrong"), &[("video", json!({"videos": ["vid00000001"]}))]);
    assert!(!r[0].0 && r[0].1.contains("rejected the API key"));
    assert!(!r[0].1.contains("wrong"));
}

#[test]
fn notices_changes_between_checks() {
    let f = fake("track");
    let c = chan(1);
    f.ask(Some(KEY), &[("track", json!({"action": "add", "targets": ["vid00000001", c]}))]);
    // Pretend the last check was a day ago and things looked different.
    let path = f.home.join("watch.json");
    let mut w: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let old = w["vid00000001"]["log"][0]["t"].as_i64().unwrap() - 86_400;
    let e = &mut w["vid00000001"];
    e["log"][0] = json!({"t": old, "views": 800_000, "likes": 400});
    e["videos"]["vid00000001"] =
        json!({"t": old, "title": "Old title", "views": 800_000, "vph": 1000, "thumb": 1});
    w[&c]["log"][0] = json!({"t": old, "subs": 9000, "views": 4_000_000, "videos": 99});
    let first = w[&c]["videos"].as_object().unwrap().keys().next().unwrap().clone();
    w[&c]["videos"].as_object_mut().unwrap().remove(&first);
    std::fs::write(&path, w.to_string()).unwrap();
    std::fs::remove_dir_all(f.home.join("cache")).unwrap();
    let r = f.ask(Some(KEY), &[("track", json!({"action": "check"}))]);
    let s = &r[0].1;
    assert!(
        s.contains("+100K views")
            && s.contains("title changed: 'Old title'")
            && s.contains("thumbnail changed"),
        "{s}"
    );
    assert!(s.contains("4.2K v/h since last check, 1K v/h before"), "{s}");
    assert!(s.contains("+1K subs") && s.contains("new: Feed"), "{s}");
}

#[test]
fn niche_and_predictions() {
    let f = fake("niche");
    let r = f.ask(
        Some(KEY),
        &[
            ("niche", json!({"topic": "police bodycam"})),
            ("predict", json!({"channel": chan(1), "videos": ["vid00000001"]})),
            ("outliers", json!({"topic": "police bodycam", "free": true})),
        ],
    );
    assert!(r[0].0 && r[0].1.contains("biggest hits") && r[0].1.contains("title style:"), "{}", r[0].1);
    assert!(
        r[1].0
            && r[1].1.contains("next long video")
            && r[1].1.contains("too old")
            && r[1].1.contains("nothing graded yet")
    );
    assert!(r[2].0 && r[2].1.contains("no search used"));
}

#[test]
fn grades_its_own_predictions() {
    let f = fake("grade");
    std::fs::create_dir_all(&f.home).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let p = |id: &str, due: i64, low: i64, high: i64| json!({"id": id, "title": id, "made": 1, "due": due, "low": low, "mid": low, "high": high});
    let list = json!([
        p("vid00000002", now - 60, 9000, 12000),
        p("vid00000003", now - 60, 50, 60),
        p("vid00000004", now + 9999, 1, 2),
        p("vid00000005", now - 900_000, 1, 2)
    ]);
    std::fs::write(f.home.join("predictions.json"), list.to_string()).unwrap();
    let r = f.ask(Some(KEY), &[("predict", json!({})), ("predict", json!({}))]);
    assert!(r[0].1.contains("got 10K. Right") && r[0].1.contains("got 10K. Wrong"), "{}", r[0].1);
    assert!(r[1].1.contains("1 of 2 inside the range, 1 waiting") && !r[1].1.contains("got"), "{}", r[1].1);
}

#[test]
fn own_channel() {
    let f = fake("owner");
    let list = |f: &Fake| {
        let mut p =
            f.command(Some(KEY), "serve").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        writeln!(p.stdin.take().unwrap(), r#"{{"jsonrpc":"2.0","id":1,"method":"tools/list"}}"#).unwrap();
        String::from_utf8(p.wait_with_output().unwrap().stdout).unwrap()
    };
    assert!(!list(&f).contains("my_channel"), "private tools stay hidden until sign in");
    std::fs::create_dir_all(&f.home).unwrap();
    let login = |t: &str| {
        std::fs::write(f.home.join("login"), json!({"id": "i", "secret": "s", "refresh": t}).to_string())
            .unwrap()
    };
    login("good");
    assert!(list(&f).contains("my_channel"));
    let r = f.ask(
        Some(KEY),
        &[
            ("my_channel", json!({})),
            ("my_retention", json!({"video": "vid00000001"})),
            ("my_traffic", json!({})),
        ],
    );
    let has = |i: usize, part: &str| assert!(r[i].1.contains(part), "answer {i} lacks '{part}':\n{}", r[i].1);
    has(0, "views | 5K | 5K | +0%");
    has(0, "watch hours | 150");
    has(0, "3K | 60% | 10.0% | 10.0 | winner, make more like it");
    has(0, "1.5K | 50% | 2.0% | 2.0 | good video, weak title or thumbnail");
    has(0, "people click but leave, fix the opening");
    has(1, "better than most");
    has(1, "5:54 | -40 points");
    has(2, "YouTube search | 75%");
    has(2, "cop chase 2026 | 800");
    has(2, "Police bodycam arrest 7 | 300");
    login("expired");
    std::fs::remove_dir_all(f.home.join("cache")).unwrap();
    let r = f.ask(Some(KEY), &[("my_channel", json!({}))]);
    assert!(!r[0].0 && r[0].1.contains("tubesonar login"));
}

#[test]
fn app_only_answers_its_own_page() {
    let f = fake("app");
    let mut c = f.command(Some(KEY), "app");
    let mut p = c.arg("--no-open").stdout(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(p.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let addr = line.split("http://").nth(1).unwrap().trim().trim_end_matches('/').to_string();
    let send = |request: String| {
        let mut s = std::net::TcpStream::connect(&addr).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    };
    let page = send(format!("GET / HTTP/1.1\r\nHost: {addr}\r\n\r\n"));
    assert!(page.contains("<title>TubeSonar") && !page.contains("{{token}}") && !page.contains(KEY));
    let token = page.split("'X-Tubesonar':'").nth(1).unwrap().split('\'').next().unwrap().to_string();
    let body = r#"{"tool":"video","args":{"videos":["vid00000001"]}}"#;
    let post = |host: &str, token: &str| {
        send(format!(
            "POST /call HTTP/1.1\r\nHost: {host}\r\nX-Tubesonar: {token}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ))
    };
    assert!(post(&addr, &token).contains("90x channel"));
    assert!(post(&addr, "guess").starts_with("HTTP/1.1 403"));
    assert!(post("evil.example", &token).starts_with("HTTP/1.1 403"));
    p.kill().unwrap();
    p.wait().unwrap();
}

#[test]
fn backs_off_when_feeds_are_refused() {
    let f = fake("resting");
    let many: Vec<String> = (2..5).map(chan).collect();
    let r = f.ask(Some(KEY), &[("outliers", json!({"channels": [chan(1)], "min_x": 0.5}))]);
    assert!(r[0].0 && r[0].1.contains("vid000000"), "the API answers instead: {}", r[0].1);
    assert_eq!(f.count("/feeds/"), 1, "one refusal is enough");
    let r = f.ask(None, &[("outliers", json!({"channels": many}))]);
    assert!(!r[0].0 && r[0].1.contains("10 minutes"));
    assert_eq!(f.count("/feeds/"), 1, "still resting");
}
