//! Signing in as a channel owner, and the private numbers only the owner can see. Read only.

use crate::secret;
use crate::store::home;
use crate::util::*;
use crate::yt::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SCOPES: &str =
    "https://www.googleapis.com/auth/yt-analytics.readonly https://www.googleapis.com/auth/youtube.readonly";
const FORM: &str = "application/x-www-form-urlencoded";
const REACH: &str = "channel_reach_basic_a1";

pub const NOT_SIGNED_IN: &str =
    "Not signed in to a channel. Run `tubesonar login` in a terminal on this computer first.";

fn form(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect::<Vec<_>>().join("&")
}

pub fn open_browser(url: &str) -> bool {
    let mut c = if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else {
        let mut c = Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
        c.arg(url);
        c
    };
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

/// The newest client file that Google's console saved to the Downloads folder.
fn find_client_file() -> Option<PathBuf> {
    std::fs::read_dir(home()?.join("Downloads"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            n.starts_with("client_secret") && n.ends_with(".json")
        })
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
}

fn read_client(path: &Path) -> Res<(String, String)> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let v: Value =
        serde_json::from_str(&text).map_err(|_| "That is not a client file from Google".to_string())?;
    let c = &v["installed"];
    match (c["client_id"].as_str(), c["client_secret"].as_str()) {
        (Some(id), secret) => Ok((id.into(), secret.unwrap_or_default().into())),
        _ => Err("This client is not a Desktop app. Create one with application type Desktop app and download it again.".into()),
    }
}

/// Waits for Google to send the browser back, and returns the code from the address.
fn wait_for_code(l: &TcpListener, state: &str) -> Res<String> {
    for s in l.incoming() {
        let Ok(mut s) = s else { continue };
        let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
        let mut line = String::new();
        if BufReader::new(&s).read_line(&mut line).is_err() {
            continue;
        }
        let path = line.split(' ').nth(1).unwrap_or_default();
        let get = |name: &str| {
            path.split(['?', '&']).find_map(|p| p.strip_prefix(name)?.strip_prefix('=')).map(decode)
        };
        let result = match (get("code"), get("error"), get("state")) {
            (_, _, Some(st)) if st != state => None,
            (Some(code), _, Some(_)) => Some(Ok(code)),
            (_, Some(e), Some(_)) => Some(Err(format!("Google said no: {e}"))),
            _ => None,
        };
        let text = match &result {
            Some(Ok(_)) => "Signed in. You can close this tab and go back to TubeSonar.",
            Some(Err(_)) => "Sign in was not finished. Go back to the terminal to try again.",
            None => "Nothing here.",
        };
        let page = format!("<!doctype html><meta charset=utf-8><title>TubeSonar</title><body style=\"font:18px system-ui;padding:48px\">{text}");
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
        if let Some(r) = result {
            return r;
        }
    }
    Err("The sign in window closed".into())
}

pub fn login(file: Option<&String>) -> Res<()> {
    let yt = Yt::new(crate::store::Store::open());
    let path = file.map(PathBuf::from).or_else(find_client_file).ok_or(
        "No client file found in your Downloads folder.\n\n\
         1. Turn on both: https://console.cloud.google.com/apis/library/youtubeanalytics.googleapis.com\n\
         \x20  and https://console.cloud.google.com/apis/library/youtubereporting.googleapis.com\n\
         2. Create a client, application type Desktop app: https://console.cloud.google.com/auth/clients\n\
         3. Download its JSON file and run `tubesonar login` again.\n\
         4. Press Publish app at https://console.cloud.google.com/auth/audience, or Google signs you out every 7 days.",
    )?;
    let (id, client_secret) = read_client(&path)?;
    println!("Using {}", path.display());
    let l = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let back = format!("http://127.0.0.1:{}", l.local_addr().map_err(|e| e.to_string())?.port());
    let (state, verifier) = (secret::random(24), secret::random(48));
    let challenge = secret::base64url(&Sha256::digest(verifier.as_bytes()));
    let url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?{}",
        form(&[
            ("client_id", &id),
            ("redirect_uri", &back),
            ("response_type", "code"),
            ("scope", SCOPES),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &state),
            ("access_type", "offline"),
            ("prompt", "consent select_account"),
        ])
    );
    println!("\nOpening your browser. Pick the account, then the channel. TubeSonar only asks to read.");
    println!("Google may warn that the app is not verified. It is your own app: Advanced, then continue.\n");
    if !open_browser(&url) {
        println!("Open this yourself:\n{url}\n");
    }
    let code = wait_for_code(&l, &state)?;
    let body = form(&[
        ("client_id", &id),
        ("client_secret", &client_secret),
        ("code", &code),
        ("code_verifier", &verifier),
        ("grant_type", "authorization_code"),
        ("redirect_uri", &back),
    ]);
    let (status, v) = yt.post(&format!("{}/token", yt.oauth), &body, FORM, None)?;
    let refresh = v["refresh_token"].as_str().ok_or_else(|| {
        format!(
            "Google did not finish the sign in ({status}): {}",
            clip(v["error_description"].as_str().unwrap_or(""), 200)
        )
    })?;
    let save = json!({"id": id, "secret": client_secret, "refresh": refresh}).to_string();
    yt.store.save_secret("login", &save).map_err(|e| format!("Could not save the login: {e}"))?;
    println!("Signed in. The login is saved on this computer only.");
    match reach_job(&yt) {
        Ok(_) => {
            println!("Google is now collecting thumbnail click rates. The first ones take up to 48 hours.")
        }
        Err(e) => println!("Click rates are not available yet: {e}"),
    }
    println!("You can delete {} now.\nTry: tubesonar call my_channel", path.display());
    Ok(())
}

pub fn logout() -> Res<()> {
    let yt = Yt::new(crate::store::Store::open());
    let saved =
        yt.store.secret("login").and_then(|t| serde_json::from_str::<Value>(&t).ok()).ok_or(NOT_SIGNED_IN)?;
    let token = saved["refresh"].as_str().unwrap_or_default();
    let revoked = yt.post(&format!("{}/revoke", yt.oauth), &form(&[("token", token)]), FORM, None);
    yt.store.forget_secret("login");
    println!("Signed out and the login is deleted.");
    if !revoked.is_ok_and(|r| r.0 == 200) {
        println!(
            "Google could not be told. Remove access yourself at https://myaccount.google.com/connections"
        );
    }
    Ok(())
}

pub fn signed_in(yt: &Yt) -> bool {
    yt.store.dir.join("login").is_file()
}

fn token(yt: &Yt) -> Res<String> {
    let mut slot = yt.token.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, until)) = slot.as_ref().filter(|t| t.1 > now()) {
        let _ = until;
        return Ok(t.clone());
    }
    let saved = yt.store.secret("login").ok_or(NOT_SIGNED_IN)?;
    let s: Value = serde_json::from_str(&saved).map_err(|_| NOT_SIGNED_IN)?;
    let get = |k: &str| s[k].as_str().unwrap_or_default().to_string();
    let body = form(&[
        ("client_id", &get("id")),
        ("client_secret", &get("secret")),
        ("refresh_token", &get("refresh")),
        ("grant_type", "refresh_token"),
    ]);
    let (_, v) = yt.post(&format!("{}/token", yt.oauth), &body, FORM, None)?;
    let Some(t) = v["access_token"].as_str() else {
        return Err(if v["error"] == "invalid_grant" {
            "Google ended the sign in. Run `tubesonar login` again. If this happens every week, press Publish app at https://console.cloud.google.com/auth/audience".into()
        } else {
            format!("Google did not renew the sign in: {}", clip(&v["error"].to_string(), 100))
        });
    };
    *slot = Some((t.to_string(), now() + v["expires_in"].as_i64().unwrap_or(3600) - 60));
    Ok(t.to_string())
}

fn owner_get(yt: &Yt, url: &str, ttl: i64) -> Res<Value> {
    let id = format!("owner:{url}");
    if let Some(v) = yt.store.cached(&id, ttl) {
        return Ok(v);
    }
    let (status, body) = yt.get_as_owner(url, &token(yt)?)?;
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    if status != 200 {
        return Err(format!(
            "YouTube error {status}: {}",
            clip(v["error"]["message"].as_str().unwrap_or("no reason given"), 250)
        ));
    }
    yt.store.put(&id, &v);
    Ok(v)
}

pub struct Query<'a> {
    pub days: (i64, i64),
    pub metrics: &'a str,
    pub dimensions: &'a str,
    pub filters: &'a str,
    pub sort: &'a str,
    pub max: usize,
}

/// Runs one analytics report. `days` is how many days ago it starts and ends.
pub fn report(yt: &Yt, q: &Query) -> Res<Vec<Vec<Value>>> {
    let day = |n: i64| date(now() - n * DAY);
    let max = if q.max > 0 { q.max.to_string() } else { String::new() };
    let (start, end) = (day(q.days.0), day(q.days.1));
    let pairs: Vec<(&str, &str)> = [
        ("ids", "channel==MINE"),
        ("startDate", &start),
        ("endDate", &end),
        ("metrics", q.metrics),
        ("dimensions", q.dimensions),
        ("filters", q.filters),
        ("sort", q.sort),
        ("maxResults", &max),
    ]
    .into_iter()
    .filter(|(_, v)| !v.is_empty())
    .collect();
    let v = owner_get(yt, &format!("{}/reports?{}", yt.analytics, form(&pairs)), 3 * HOUR)?;
    Ok(v["rows"].as_array().into_iter().flatten().filter_map(|r| r.as_array().cloned()).collect())
}

/// Finds the job that makes Google collect thumbnail numbers, or creates it.
fn reach_job(yt: &Yt) -> Res<String> {
    let find = |v: &Value| -> Option<String> {
        let job = v["jobs"].as_array()?.iter().find(|j| j["reportTypeId"] == REACH)?;
        job["id"].as_str().map(str::to_string)
    };
    let jobs = format!("{}/jobs", yt.reporting);
    let (status, body) = yt.get_as_owner(&jobs, &token(yt)?)?;
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    if status != 200 {
        return Err(clip(
            v["error"]["message"].as_str().unwrap_or("the YouTube Reporting API is not turned on"),
            250,
        ));
    }
    if let Some(id) = find(&v) {
        return Ok(id);
    }
    let body = json!({"reportTypeId": REACH, "name": "TubeSonar thumbnail clicks"}).to_string();
    let (status, v) = yt.post(&jobs, &body, "application/json", Some(&token(yt)?))?;
    v["id"].as_str().map(str::to_string).ok_or_else(|| {
        format!(
            "could not start collecting ({status}): {}",
            clip(v["error"]["message"].as_str().unwrap_or(""), 200)
        )
    })
}

/// Reads one daily file into rows of video, impressions and clicks.
pub fn parse_reach(csv: &str) -> Vec<(String, f64, f64)> {
    let mut lines = csv.lines();
    let head: Vec<&str> = lines.next().unwrap_or("").split(',').map(str::trim).collect();
    let at = |n: &str| head.iter().position(|h| *h == n);
    let (Some(id), Some(shown), Some(ctr)) =
        (at("video_id"), at("video_thumbnail_impressions"), at("video_thumbnail_impressions_ctr"))
    else {
        return Vec::new();
    };
    lines
        .filter_map(|l| {
            let f: Vec<&str> = l.split(',').collect();
            let (n, rate): (f64, f64) =
                (f.get(shown)?.trim().parse().ok()?, f.get(ctr)?.trim().parse().ok()?);
            Some((f.get(id)?.trim().to_string(), n, n * rate))
        })
        .collect()
}

/// Impressions and click rate per video, from the daily files of the last `days`.
pub fn reach(yt: &Yt, days: i64) -> Res<HashMap<String, (f64, f64)>> {
    let job = reach_job(yt)?;
    let after = format_time((now() - days * DAY).div_euclid(DAY) * DAY);
    let (mut files, mut page) = (HashMap::new(), String::new());
    loop {
        let url = format!(
            "{}/jobs/{job}/reports?startTimeAtOrAfter={}&pageToken={page}",
            yt.reporting,
            encode(&after)
        );
        let v = owner_get(yt, &url, 3 * HOUR)?;
        for r in v["reports"].as_array().into_iter().flatten() {
            let (Some(day), Some(link)) = (r["startTime"].as_str(), r["downloadUrl"].as_str()) else {
                continue;
            };
            let made = r["createTime"].as_str().unwrap_or("").to_string();
            // Google sometimes makes a corrected file for the same day. The newest one counts.
            let e = files.entry(day.to_string()).or_insert_with(|| (made.clone(), link.to_string()));
            if made > e.0 {
                *e = (made, link.to_string());
            }
        }
        page = v["nextPageToken"].as_str().unwrap_or("").to_string();
        if page.is_empty() {
            break;
        }
    }
    let links: Vec<String> = files.into_values().map(|f| f.1).collect();
    let bearer = token(yt)?;
    let mut sums: HashMap<String, (f64, f64)> = HashMap::new();
    for rows in parallel(&links, |link| -> Vec<(String, f64, f64)> {
        let id = format!("reach:{link}");
        if let Some(v) = yt.store.cached(&id, 7 * DAY) {
            return serde_json::from_value::<Vec<Value>>(v)
                .unwrap_or_default()
                .iter()
                .filter_map(|r| Some((r[0].as_str()?.to_string(), r[1].as_f64()?, r[2].as_f64()?)))
                .collect();
        }
        match yt.get_as_owner(link, &bearer) {
            Ok((200, b)) => {
                let rows = parse_reach(&String::from_utf8_lossy(&b));
                yt.store.put(&id, &json!(rows));
                rows
            }
            _ => Vec::new(),
        }
    }) {
        for (id, shown, clicks) in rows {
            let e = sums.entry(id).or_default();
            e.0 += shown;
            e.1 += clicks;
        }
    }
    Ok(sums.into_iter().filter(|(_, s)| s.0 > 0.0).map(|(id, s)| (id, (s.0, s.1 / s.0))).collect())
}

/// The moments where the most viewers leave: (share of the video, share of viewers lost).
pub fn drops(watch: &[(f64, f64)], count: usize) -> Vec<(f64, f64)> {
    let mut found: Vec<(f64, f64)> = watch
        .windows(3)
        .filter(|w| w[0].0 > 0.02)
        .map(|w| (w[1].0, w[0].1 - w[2].1))
        .filter(|d| d.1 > 0.01)
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for d in found {
        // Neighbouring points describe the same moment.
        if out.len() < count && out.iter().all(|o| (o.0 - d.0).abs() > 0.035) {
            out.push(d);
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_drop() {
        let watch: Vec<(f64, f64)> = (1..=100)
            .map(|i| {
                (
                    f64::from(i) / 100.0,
                    if i < 40 {
                        0.8
                    } else if i < 70 {
                        0.5
                    } else {
                        0.45
                    },
                )
            })
            .collect();
        let d = drops(&watch, 3);
        assert_eq!(d.len(), 2);
        assert!((d[0].0 - 0.4).abs() < 0.02 && d[0].1 > 0.29, "{d:?}");
    }

    #[test]
    fn reach_file() {
        let csv = "date,channel_id,video_id,video_thumbnail_impressions,video_thumbnail_impressions_ctr\n20261201,UC1,abc,1000,0.05\n20261201,UC1,def,10,0\nbad\n";
        assert_eq!(parse_reach(csv), vec![("abc".into(), 1000.0, 50.0), ("def".into(), 10.0, 0.0)]);
        assert!(parse_reach("a,b\n1,2").is_empty());
    }

    #[test]
    fn client_files() {
        let dir = crate::store::temp_store("client").dir;
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("c.json");
        std::fs::write(&p, r#"{"installed":{"client_id":"a","client_secret":"b"}}"#).unwrap();
        assert_eq!(read_client(&p), Ok(("a".into(), "b".into())));
        std::fs::write(&p, r#"{"web":{"client_id":"a"}}"#).unwrap();
        assert!(read_client(&p).unwrap_err().contains("Desktop app"));
    }
}
