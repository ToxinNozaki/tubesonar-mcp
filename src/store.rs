//! Everything TubeSonar keeps on disk: a cache, today's quota, the video library and the watchlist.
//! Nothing taken from YouTube is kept longer than 30 days.

use crate::secret;
use crate::util::{now, quota_day, DAY};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::{env, fs, io};

pub const KEEP: i64 = 30 * DAY;
const LIBRARY_MAX: usize = 20_000;
const CACHE_MAX_BYTES: u64 = 20 * 1024 * 1024;

pub struct Store {
    pub dir: PathBuf,
    lock: Mutex<()>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub id: String,
    pub seen: i64,
    pub published: i64,
    pub views: f64,
    pub duration: i64,
    pub short: bool,
    pub channel_id: String,
    pub channel: String,
    pub title: String,
}

pub fn home() -> Option<PathBuf> {
    env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// Writes next to the target and renames, so a crash or a second client never leaves half a file.
pub fn write_atomic(path: &Path, data: &str) -> io::Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Like `write_atomic`, but nobody else on the computer can read the file, not even for a moment.
fn write_private(path: &Path, data: &str) -> io::Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    io::Write::write_all(&mut o.open(&tmp)?, data.as_bytes())?;
    fs::rename(&tmp, path)
}

impl Store {
    pub fn open() -> Self {
        let dir = env::var_os("TUBESONAR_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".tubesonar")))
            .unwrap_or_else(|| env::temp_dir().join("tubesonar"));
        Self::at(dir)
    }

    pub fn at(dir: PathBuf) -> Self {
        Self { dir, lock: Mutex::new(()) }
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read_json(&self, name: &str) -> Option<Value> {
        serde_json::from_str(&fs::read_to_string(self.dir.join(name)).ok()?).ok()
    }

    fn write_json(&self, name: &str, v: &Value) {
        let _ = write_atomic(&self.dir.join(name), &v.to_string());
    }

    pub fn key(&self) -> Option<String> {
        let clean = |s: String| {
            let s = s.trim().to_string();
            // Clients may pass an unfilled placeholder through as is.
            (!s.is_empty() && !s.starts_with("${")).then_some(s)
        };
        env::var("YOUTUBE_API_KEY").ok().and_then(clean).or_else(|| self.secret("key").and_then(clean))
    }

    pub fn secret(&self, name: &str) -> Option<String> {
        let text = fs::read_to_string(self.dir.join(name)).ok()?;
        let value = secret::open(&text)?;
        // Versions before 0.2 kept the key as plain text.
        if cfg!(windows) && !secret::is_sealed(&text) {
            let _ = self.save_secret(name, &value);
        }
        Some(value)
    }

    pub fn save_secret(&self, name: &str, value: &str) -> io::Result<()> {
        let path = self.dir.join(name);
        write_private(&path, &secret::seal(value.trim()))
    }

    pub fn forget_secret(&self, name: &str) {
        let _ = fs::remove_file(self.dir.join(name));
    }

    pub fn predictions(&self) -> Value {
        self.read_json("predictions.json").filter(Value::is_array).unwrap_or_else(|| json!([]))
    }

    pub fn save_predictions(&self, v: &Value) {
        self.write_json("predictions.json", v);
    }

    fn cache_path(&self, key: &str) -> PathBuf {
        self.dir.join("cache").join(format!("{:016x}.json", hash(key)))
    }

    pub fn cached(&self, key: &str, ttl: i64) -> Option<Value> {
        let mut v: Value = serde_json::from_str(&fs::read_to_string(self.cache_path(key)).ok()?).ok()?;
        let fresh = now() - v["t"].as_i64()? < ttl;
        (fresh && v["k"].as_str() == Some(key)).then(|| v["v"].take())
    }

    pub fn put(&self, key: &str, v: &Value) {
        let line = json!({"t": now(), "k": key, "v": v}).to_string();
        let _ = write_atomic(&self.cache_path(key), &line);
    }

    /// Drops everything past its keep date and keeps the cache folder small.
    pub fn prune(&self) {
        self.expire();
        let Ok(entries) = fs::read_dir(self.dir.join("cache")) else { return };
        let mut files: Vec<_> = entries
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                let age = m.modified().ok()?.elapsed().map_or(0, |d| d.as_secs());
                Some((age, m.len(), e.path()))
            })
            .collect();
        files.sort_by_key(|f| f.0);
        let mut total = 0;
        for (age, len, path) in files {
            total += len;
            if age > 7 * DAY as u64 || total > CACHE_MAX_BYTES {
                let _ = fs::remove_file(path);
            }
        }
    }

    fn expire(&self) {
        let _g = self.guard();
        let oldest = now() - KEEP;
        let path = self.dir.join("library.tsv");
        if let Ok(text) = fs::read_to_string(&path) {
            let old =
                |l: &str| l.split('\t').nth(1).and_then(|t| t.parse().ok()).is_none_or(|t: i64| t <= oldest);
            if text.lines().any(old) {
                let kept: String = text.lines().filter(|l| !old(l)).map(|l| format!("{l}\n")).collect();
                let _ = write_atomic(&path, &kept);
            }
        }
        let before = self.watchlist();
        let mut after = before.clone();
        for (_, e) in after.as_object_mut().into_iter().flatten() {
            if let Some(log) = e["log"].as_array_mut() {
                log.retain(|p| p["t"].as_i64().is_some_and(|t| t > oldest));
            }
            if let Some(v) = e["videos"].as_object_mut() {
                v.retain(|_, v| v["t"].as_i64().is_some_and(|t| t > oldest));
            }
        }
        if after != before {
            self.save_watchlist(&after);
        }
    }

    /// Units and searches used since the last reset.
    pub fn quota(&self) -> (i64, i64) {
        match self.read_json("quota.json") {
            Some(q) if q["day"] == quota_day(now()).as_str() => {
                (q["units"].as_i64().unwrap_or(0), q["searches"].as_i64().unwrap_or(0))
            }
            _ => (0, 0),
        }
    }

    pub fn spend(&self, units: i64, searches: i64) {
        let _g = self.guard();
        let (u, s) = self.quota();
        self.write_json(
            "quota.json",
            &json!({"day": quota_day(now()), "units": u + units, "searches": s + searches}),
        );
    }

    pub fn library(&self) -> Vec<Seen> {
        let text = fs::read_to_string(self.dir.join("library.tsv")).unwrap_or_default();
        let oldest = now() - KEEP;
        text.lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.splitn(9, '\t').collect();
                let [id, seen, published, views, duration, short, channel_id, channel, title] = f[..] else {
                    return None;
                };
                Some(Seen {
                    id: id.into(),
                    seen: seen.parse().ok()?,
                    published: published.parse().ok()?,
                    views: views.parse().ok()?,
                    duration: duration.parse().ok()?,
                    short: short == "1",
                    channel_id: channel_id.into(),
                    channel: channel.into(),
                    title: title.into(),
                })
            })
            .filter(|s| s.seen > oldest)
            .collect()
    }

    pub fn remember(&self, new: Vec<Seen>) {
        if new.is_empty() {
            return;
        }
        let _g = self.guard();
        let ids: std::collections::HashSet<String> = new.iter().map(|s| s.id.clone()).collect();
        let mut all = self.library();
        all.retain(|s| !ids.contains(&s.id));
        all.extend(new);
        all.sort_by_key(|s| s.seen);
        let skip = all.len().saturating_sub(LIBRARY_MAX);
        let flat = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let text: String = all[skip..]
            .iter()
            .map(|s| {
                format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    s.id,
                    s.seen,
                    s.published,
                    s.views,
                    s.duration,
                    i32::from(s.short),
                    s.channel_id,
                    flat(&s.channel),
                    flat(&s.title)
                )
            })
            .collect();
        let _ = write_atomic(&self.dir.join("library.tsv"), &text);
    }

    pub fn watchlist(&self) -> Value {
        self.read_json("watch.json").filter(Value::is_object).unwrap_or_else(|| json!({}))
    }

    pub fn save_watchlist(&self, v: &Value) {
        self.write_json("watch.json", v);
    }
}

#[cfg(test)]
pub fn temp_store(name: &str) -> Store {
    let dir = env::temp_dir().join(format!("tubesonar-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    Store::at(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(id: &str, t: i64) -> Seen {
        Seen {
            id: id.into(),
            seen: t,
            published: t - DAY,
            views: 1500.0,
            duration: 60,
            short: true,
            channel_id: "UC1".into(),
            channel: "Chan".into(),
            title: "A\ttitle".into(),
        }
    }

    #[test]
    fn library_round_trip_and_expiry() {
        let s = temp_store("library");
        let t = now();
        s.remember(vec![seen("a", t), seen("old", t - KEEP - 1)]);
        s.remember(vec![seen("a", t + 1), seen("b", t)]);
        let all = s.library();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].seen, t + 1);
        assert_eq!(all[0].title, "A title");
        let path = s.dir.join("library.tsv");
        let expired = format!("zzz\t{}\t0\t1\t1\t0\tUC\tc\tt\n", t - KEEP - 1);
        fs::write(&path, fs::read_to_string(&path).unwrap() + &expired).unwrap();
        s.save_watchlist(
            &json!({"UC1": {"log": [{"t": 5}, {"t": t}], "videos": {"a": {"t": 5}, "b": {"t": t}}}}),
        );
        s.prune();
        assert!(!fs::read_to_string(&path).unwrap().contains("zzz"));
        assert_eq!(s.library().len(), 2);
        assert_eq!(s.watchlist(), json!({"UC1": {"log": [{"t": t}], "videos": {"b": {"t": t}}}}));
    }

    #[test]
    fn cache_and_quota() {
        let s = temp_store("cache");
        s.put("k", &json!([1]));
        assert_eq!(s.cached("k", 60), Some(json!([1])));
        assert_eq!(s.cached("k", 0), None);
        assert_eq!(s.cached("other", 60), None);
        s.spend(3, 1);
        s.spend(2, 0);
        assert_eq!(s.quota(), (5, 1));
    }
}
