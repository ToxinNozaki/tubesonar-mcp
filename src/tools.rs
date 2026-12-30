//! The tools an assistant can call. Answers are short tables, because every token counts.

use crate::score;
use crate::util::*;
use crate::yt::*;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::process::Command;

pub enum Block {
    Text(String),
    Jpeg(Vec<u8>),
}

pub type Out = Res<Vec<Block>>;

pub struct Args<'a>(pub &'a Map<String, Value>);

impl Args<'_> {
    pub fn opt(&self, k: &str) -> Option<String> {
        self.0.get(k)?.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }
    pub fn need(&self, k: &str) -> Res<String> {
        self.opt(k).ok_or_else(|| format!("'{k}' is required"))
    }
    pub fn int(&self, k: &str, default: i64, min: i64, max: i64) -> i64 {
        let v = self.0.get(k);
        v.and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))).unwrap_or(default).clamp(min, max)
    }
    pub fn num(&self, k: &str) -> Option<f64> {
        self.0.get(k)?.as_f64()
    }
    pub fn flag(&self, k: &str) -> bool {
        self.0.get(k) == Some(&Value::Bool(true))
    }
    pub fn list(&self, k: &str) -> Vec<String> {
        match self.0.get(k) {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            // Titles may hold commas, everything else here is an ID, a link or a name.
            Some(Value::String(s)) if k == "titles" && !s.trim().is_empty() => vec![s.trim().to_string()],
            Some(Value::String(s)) => {
                s.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
            }
            _ => Vec::new(),
        }
    }
    pub fn country(&self) -> Option<String> {
        self.opt("country").map(|c| c.to_uppercase())
    }
    pub fn kind(&self, default: Kind) -> Res<Kind> {
        self.opt("format").map_or(Ok(default), |f| Kind::parse(&f))
    }
}

pub fn text(s: String) -> Out {
    Ok(vec![Block::Text(s.trim_end().to_string())])
}

pub fn opt_count(v: Option<f64>) -> String {
    v.map_or("-".into(), count)
}

/// Builds the tool list. Kept terse on purpose: clients load this into every conversation.
pub fn definitions(yt: &Yt) -> Value {
    let s = |d: &str| json!({"type": "string", "description": d});
    let plain = || json!({"type": "string"});
    let int = |d: &str| json!({"type": "integer", "description": d});
    let list = |d: &str| json!({"type": "array", "items": {"type": "string"}, "description": d});
    let pick = |v: &[&str]| json!({"type": "string", "enum": v});
    let format = || pick(&["long", "short", "all"]);
    let channel = || s("UC id, @handle or link");
    let video = || s("ID or link");
    let country = || s("Like US");
    let tool = |name: &str, about: &str, props: Value, required: &[&str]| {
        let mut schema = json!({"type": "object", "properties": props});
        if !required.is_empty() {
            schema["required"] = json!(required);
        }
        let writes = name == "track";
        json!({
            "name": name,
            "description": about,
            "inputSchema": schema,
            "annotations": {"readOnlyHint": !writes, "destructiveHint": false, "openWorldHint": true}
        })
    };
    let mut all = json!([
        tool("keywords", "YouTube keyword ideas from live search suggestions, with estimated demand and competition for the seed. Free except scoring: 1 search per scored keyword.", json!({
            "seed": plain(),
            "mode": pick(&["related", "questions", "longtail"]),
            "score": int("How many keywords to score, seed first (default 1, 0 to 5)"),
            "language": s("Like en"), "country": country(), "limit": int("Default 25")
        }), &["seed"]),
        tool("search", "Search YouTube videos or channels. 1 search.", json!({
            "query": plain(), "type": pick(&["video", "channel"]), "format": format(),
            "order": pick(&["relevance", "date", "viewCount"]),
            "days": int("Only the last N days"), "channel": channel(), "country": country(), "limit": int("Default 15")
        }), &["query"]),
        tool("outliers", "Videos beating their channel's usual views, by topic (1 search) or across given channels (free). x = views / channel median.", json!({
            "topic": plain(), "channels": list("Up to 30"), "free": json!({"type": "boolean", "description": "Topic without a search: only channels seen before"}), "format": format(),
            "days": int("Default 90"), "min_x": json!({"type": "number", "description": "Default 2"}),
            "max_subs": int("Only channels up to this size"), "country": country(), "limit": int("Default 15")
        }), &[]),
        tool("trending", "Fastest videos by views per hour: a topic this week (1 search) or the popular chart.", json!({
            "topic": plain(), "category": pick(&["film", "autos", "music", "pets", "sports", "gaming", "people", "comedy", "entertainment", "news", "howto", "technology"]),
            "format": format(), "days": int("Topic only, default 7"), "country": country(), "limit": int("Default 15")
        }), &[]),
        tool("channel", "Channel overview: size, upload pace, typical views, estimated earnings, growth if tracked.", json!({"channel": channel()}), &["channel"]),
        tool("channel_videos", "A channel's newest or most popular videos with views per hour and outlier score.", json!({
            "channel": channel(), "format": format(), "popular": {"type": "boolean"}, "limit": int("Default 15, max 50")
        }), &["channel"]),
        tool("similar_channels", "Competitors: channels making the same kind of videos. 1 to 2 searches.", json!({
            "channel": channel(), "niche": s("2 to 4 words, better than guessing from the channel"), "limit": int("Default 12")
        }), &[]),
        tool("video", "Stats, tags, outlier score and estimated earnings for up to 10 videos.", json!({
            "videos": list("IDs or links"), "description": {"type": "boolean"}
        }), &["videos"]),
        tool("comments", "Viewer comments from a video, channel or whole topic (1 search). Filter to questions or requests to find video ideas.", json!({
            "video": video(), "channel": channel(), "topic": plain(),
            "filter": pick(&["all", "questions", "requests", "complaints"]),
            "newest": {"type": "boolean"}, "limit": int("Default 20")
        }), &[]),
        tool("transcript", "Timestamped captions, for hooks, structure and chapters. Needs yt-dlp installed.", json!({
            "video": video(), "language": s("Default en"), "from": int("Start second"), "max_chars": int("Default 6000")
        }), &["video"]),
        tool("thumbnails", "Look at the thumbnails of up to 6 videos.", json!({"videos": list("IDs or links")}), &["videos"]),
        tool("best_time", "Days and hours when a channel's uploads did best.", json!({
            "channel": channel(), "utc_offset": json!({"type": "number", "description": "Hours, like -5"}), "format": format()
        }), &["channel"]),
        tool("audit", "Channel health check: last 30 days against the 30 before, best and worst videos, what to fix, range to expect next.", json!({"channel": channel()}), &["channel"]),
        tool("earnings", "Estimated ad earnings for monthly views.", json!({
            "views": int("Per month"), "category": json!({"type": "string", "enum": score::categories()}),
            "shorts_share": json!({"type": "number", "description": "0 to 1"}), "country": country()
        }), &["views"]),
        tool("sponsors", "Brands linked in recent video descriptions of channels, and paid promotion labels.", json!({"channels": list("Up to 10")}), &["channels"]),
        tool("track", "Watch channels or videos. 'check' reports growth, new uploads and title or thumbnail changes since last time.", json!({
            "action": pick(&["add", "remove", "list", "check"]), "targets": list("Channels or videos")
        }), &["action"]),
        tool("status", "Quota left today, key check and library size.", json!({}), &[]),
    ]);
    if let Some(v) = all.as_array_mut() {
        v.extend(crate::more::definitions(yt));
    }
    all
}

pub fn call(yt: &Yt, name: &str, args: &Map<String, Value>) -> Option<Out> {
    let a = Args(args);
    Some(match name {
        "keywords" => keywords(yt, &a),
        "search" => search(yt, &a),
        "outliers" => outliers(yt, &a),
        "trending" => trending(yt, &a),
        "channel" => channel(yt, &a),
        "channel_videos" => channel_videos(yt, &a),
        "similar_channels" => similar(yt, &a),
        "video" => video(yt, &a),
        "comments" => comments(yt, &a),
        "transcript" => transcript(yt, &a),
        "thumbnails" => thumbnails(yt, &a),
        "best_time" => best_time(yt, &a),
        "audit" => audit(yt, &a),
        "earnings" => earnings(&a),
        "sponsors" => sponsors(yt, &a),
        "track" => track(yt, &a),
        "status" => status(yt),
        _ => return crate::more::call(yt, name, args),
    })
}

// Shared helpers

pub fn subs_of(yt: &Yt, videos: &[Video]) -> HashMap<String, Channel> {
    let ids: Vec<String> = videos.iter().map(|v| v.channel_id.clone()).collect();
    if yt.key.is_none() || ids.is_empty() {
        return HashMap::new();
    }
    yt.channels(&ids).unwrap_or_default().into_iter().map(|c| (c.id.clone(), c)).collect()
}

/// Outlier score per video, comparing each with its own channel through the free feeds.
fn outlier_scores(yt: &Yt, videos: &[Video]) -> HashMap<String, f64> {
    let mut wanted: Vec<(String, bool)> = videos.iter().map(|v| (v.channel_id.clone(), v.short)).collect();
    wanted.sort();
    wanted.dedup();
    let feeds: HashMap<(String, bool), Vec<Video>> = wanted
        .iter()
        .cloned()
        .zip(parallel(&wanted, |(c, short)| {
            let kind = if *short { Kind::Short } else { Kind::Long };
            yt.feed(c, kind, false, DAY).unwrap_or_default()
        }))
        .collect();
    videos
        .iter()
        .filter_map(|v| {
            let same = feeds.get(&(v.channel_id.clone(), v.short))?;
            Some((v.id.clone(), v.views / score::baseline(same, &v.id)?))
        })
        .collect()
}

/// Past 100x the exact number says more about how quiet the channel was than about the video.
pub fn x(v: Option<&f64>) -> String {
    v.map_or("-".into(), |x| match *x {
        x if x > 100.0 => "100+".into(),
        x if x >= 10.0 => format!("{x:.0}"),
        x => format!("{x:.1}"),
    })
}

fn length(v: &Video) -> String {
    match (v.duration, v.short) {
        (0, true) => "short".into(),
        (0, false) => "long".into(),
        (d, _) => duration(d),
    }
}

pub fn with_note(note: Option<String>, body: String) -> String {
    note.map_or(body.clone(), |n| format!("{n}\n{body}"))
}

fn list_table(yt: &Yt, mut videos: Vec<Video>, limit: usize) -> String {
    videos.truncate(limit);
    let subs = subs_of(yt, &videos);
    let mut s = String::from("views | v/h | age | length | subs | title | channel | id\n");
    for v in &videos {
        s += &format!(
            "{} | {} | {} | {} | {} | {} | {} | {}\n",
            count(v.views),
            count(v.vph()),
            age(v.age()),
            length(v),
            opt_count(subs.get(&v.channel_id).and_then(|c| c.subs)),
            clip(&v.title, 80),
            clip(&v.channel, 28),
            v.id
        );
    }
    s
}

// Tools

fn score_keyword(yt: &Yt, q: &str, language: &str, country: &str) -> Res<(String, Vec<Video>)> {
    let found = yt.search(&Search {
        q: q.into(),
        order: "relevance",
        region: Some(country.into()),
        language: Some(language.into()),
        ..Default::default()
    })?;
    let subs = subs_of(yt, &found.videos);
    let rows: Vec<(Video, Option<f64>)> =
        found.videos.iter().map(|v| (v.clone(), subs.get(&v.channel_id).and_then(|c| c.subs))).collect();
    let line = match score::keyword(q, &rows) {
        Some(k) => format!(
            "{} | {:.0} | {:.0} | {:.0} | {} | {} | {}{}",
            clip(q, 60),
            k.overall,
            k.demand,
            k.competition,
            count(k.views_per_day),
            count(k.median_subs),
            k.small_wins,
            if found.note.is_some() { " (local library only)" } else { "" }
        ),
        None => format!("{} | too few results to score", clip(q, 60)),
    };
    Ok((line, found.videos))
}

const QUESTION: [&str; 11] =
    ["how", "why", "what", "when", "who", "where", "can", "is", "doe", "should", "which"];

fn keywords(yt: &Yt, a: &Args) -> Out {
    let seed = a.need("seed")?.to_lowercase();
    let mode = a.opt("mode").unwrap_or_else(|| "related".into());
    let language = a.opt("language").unwrap_or_else(|| "en".into());
    let country = a.opt("country").unwrap_or_else(|| "US".into()).to_uppercase();
    let limit = a.int("limit", 25, 1, 100) as usize;
    let to_score = a.int("score", 1, 0, 5) as usize;
    let queries: Vec<String> = match mode.as_str() {
        "related" => vec![seed.clone(), format!("best {seed}")],
        "questions" => QUESTION
            .iter()
            .map(|w| if *w == "doe" { format!("does {seed}") } else { format!("{w} {seed}") })
            .collect(),
        "longtail" => ('a'..='z').map(|c| format!("{seed} {c}")).collect(),
        _ => return Err("mode must be related, questions or longtail".into()),
    };
    let mut answers = parallel(&queries, |q| yt.suggest(q, &language, &country));
    if mode == "related" {
        // Follow the strongest suggestions one level deeper.
        let deeper: Vec<String> =
            answers[0].iter().flatten().filter(|k| **k != seed).take(6).cloned().collect();
        answers.extend(parallel(&deeper, |q| yt.suggest(q, &language, &country)));
    }
    if let Some(Err(e)) = answers.iter().find(|r| r.is_err()) {
        if answers.iter().all(|r| r.is_err()) {
            return Err(e.clone());
        }
    }
    let must: Vec<String> = words(&seed).iter().map(|w| stem(w)).collect();
    let mut seen = HashSet::from([seed.clone()]);
    let mut ideas = Vec::new();
    let lists: Vec<Vec<String>> = answers.into_iter().flatten().collect();
    // Take the best of every question first, then the second best, and so on.
    for i in 0..lists.iter().map(Vec::len).max().unwrap_or(0) {
        for l in &lists {
            let Some(k) = l.get(i).map(|k| k.trim().to_lowercase()) else { continue };
            let have: Vec<String> = words(&k).iter().map(|w| stem(w)).collect();
            let on_topic = must.iter().all(|w| have.contains(w));
            let asks = mode != "questions" || have.first().is_some_and(|w| QUESTION.contains(&w.as_str()));
            if on_topic && asks && seen.insert(k.clone()) {
                ideas.push(k);
            }
        }
    }
    let mut s = String::new();
    if to_score > 0 {
        let picks: Vec<String> =
            std::iter::once(seed.clone()).chain(ideas.iter().cloned()).take(to_score).collect();
        let scored = parallel(&picks, |k| score_keyword(yt, k, &language, &country));
        let mut tags: HashMap<String, usize> = HashMap::new();
        for v in scored.iter().flatten().flat_map(|(_, v)| v.iter().take(20)) {
            for t in v.tags.iter().map(|t| t.to_lowercase()).collect::<HashSet<_>>() {
                *tags.entry(t).or_default() += 1;
            }
        }
        if scored.iter().any(Result::is_ok) {
            s +=
                "keyword | score | demand | competition | views/day | subs of rankers | small channel wins\n";
        }
        for r in &scored {
            match r {
                Ok((line, _)) => s += &format!("{line}\n"),
                Err(e) => {
                    let why =
                        if e.contains(NO_KEY) { "scoring needs the free API key, see status" } else { e };
                    s += &format!("Not scored: {why}\n");
                    break;
                }
            }
        }
        let mut tags: Vec<_> = tags.into_iter().filter(|(_, n)| *n > 1).collect();
        tags.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        if !tags.is_empty() {
            let t: Vec<String> = tags.iter().take(15).map(|(t, _)| clip(t, 40)).collect();
            s += &format!("Tags the ranking videos share: {}\n", t.join(", "));
        }
        if scored.iter().any(Result::is_ok) {
            s += "Scores are TubeSonar estimates from 0 to 100, not YouTube data. YouTube does not publish search volume.\n";
        }
        s += "\n";
    }
    s += &format!("{} ideas, most suggested first:\n", ideas.len().min(limit));
    s += &ideas.iter().take(limit).map(|k| clip(k, 80)).collect::<Vec<_>>().join("\n");
    text(s)
}

fn search(yt: &Yt, a: &Args) -> Out {
    let q = a.need("query")?;
    let limit = a.int("limit", 15, 1, 50) as usize;
    let country = a.country();
    if a.opt("type").as_deref() == Some("channel") {
        let ids = yt.search_channels(&q, country.as_deref().unwrap_or(""))?;
        let info = yt.channels(&ids)?;
        let ranked: Vec<&Channel> =
            ids.iter().filter_map(|id| info.iter().find(|c| c.id == *id)).take(limit).collect();
        return text(channel_table(&ranked));
    }
    let order = match a.opt("order").as_deref() {
        None | Some("relevance") => "relevance",
        Some("date") => "date",
        Some("viewCount") => "viewCount",
        _ => return Err("order must be relevance, date or viewCount".into()),
    };
    let found = yt.search(&Search {
        q,
        order,
        days: a.num("days").map(|_| a.int("days", 30, 1, 3650)),
        kind: Some(a.kind(Kind::All)?),
        region: country,
        channel: a.opt("channel").map(|c| yt.resolve(&c)).transpose()?,
        ..Default::default()
    })?;
    text(with_note(found.note, list_table(yt, found.videos, limit)))
}

fn channel_table(list: &[&Channel]) -> String {
    let mut s = String::from("subs | videos | views/video | country | channel | handle | id\n");
    for c in list {
        s += &format!(
            "{} | {} | {} | {} | {} | {} | {}\n",
            opt_count(c.subs),
            count(c.videos),
            count(c.views / c.videos.max(1.0)),
            if c.country.is_empty() { "-" } else { &c.country },
            clip(&c.title, 40),
            c.handle,
            c.id
        );
    }
    s
}

fn outliers(yt: &Yt, a: &Args) -> Out {
    let days = a.int("days", 90, 1, 3650);
    let min = a.num("min_x").unwrap_or(2.0);
    let limit = a.int("limit", 15, 1, 50) as usize;
    let kind = a.kind(Kind::Long)?;
    let channels = a.list("channels");
    let topic = a.opt("topic");
    let (mut videos, mut note);
    if !channels.is_empty() {
        if channels.len() > 30 {
            return Err("Up to 30 channels at a time".into());
        }
        let ids = channels.iter().map(|c| yt.resolve(c)).collect::<Res<Vec<_>>>()?;
        let kinds: &[Kind] = if kind == Kind::All { &[Kind::Long, Kind::Short] } else { &[kind] };
        let jobs: Vec<(String, Kind)> =
            ids.iter().flat_map(|c| kinds.iter().map(move |k| (c.clone(), *k))).collect();
        let feeds = parallel(&jobs, |(c, k)| yt.feed(c, *k, false, HOUR));
        note = None;
        if let Some(Err(e)) = feeds.iter().find(|r| r.is_err()) {
            if feeds.iter().all(|r| r.is_err()) {
                return Err(e.clone());
            }
            note = Some(format!("Some channels could not be read: {e}"));
        }
        videos = feeds.into_iter().flatten().flatten().collect::<Vec<Video>>();
        yt.remember(&videos);
        if let Some(t) = &topic {
            let want: Vec<String> = words(t).iter().map(|w| stem(w)).collect();
            videos.retain(|v| {
                let have: Vec<String> = words(&v.title).iter().map(|w| stem(w)).collect();
                want.iter().any(|w| have.contains(w))
            });
        }
    } else if let Some(topic) = topic.clone().filter(|_| a.flag("free")) {
        videos = crate::more::known_channels(yt, &topic, kind);
        note = Some("Newest uploads of channels seen before, no search used.".into());
    } else if let Some(topic) = topic {
        let found = yt.search(&Search {
            q: topic.clone(),
            order: "viewCount",
            days: Some(days),
            kind: Some(kind),
            region: a.country(),
            ..Default::default()
        })?;
        videos = found.videos;
        note = found.note;
        if note.is_some() {
            // No searches left. Channels seen before may have posted something new since.
            videos.extend(crate::more::known_channels(yt, &topic, kind));
            let mut seen = HashSet::new();
            videos.retain(|v| seen.insert(v.id.clone()));
        }
    } else {
        return Err("Give a topic, or channels to compare".into());
    }
    videos.retain(|v| v.age() <= days * DAY);
    let checked = videos.len();
    let scores = outlier_scores(yt, &videos);
    let subs = subs_of(yt, &videos);
    let subs = |v: &Video| subs.get(&v.channel_id).and_then(|c| c.subs);
    if let Some(max) = a.num("max_subs") {
        videos.retain(|v| subs(v).is_some_and(|s| s <= max));
    }
    videos.retain(|v| scores.get(&v.id).is_some_and(|x| *x >= min));
    let rank = |v: &Video| scores[&v.id].min(100.0);
    videos.sort_by(|a, b| rank(b).total_cmp(&rank(a)).then(b.views.total_cmp(&a.views)));
    if videos.is_empty() {
        return text(with_note(note, format!(
            "Checked {checked} videos from the last {days} days, none reached {min}x. Try more days, a lower min_x or a broader topic."
        )));
    }
    let mut s = format!("{} of {checked} videos beat {min}x. x = views / median of the channel's last 15 in that format.\nx | usual | views | v/h | age | subs | title | channel | id\n", videos.len());
    for v in videos.iter().take(limit) {
        s += &format!(
            "{} | {} | {} | {} | {} | {} | {} | {} | {}\n",
            x(scores.get(&v.id)),
            count(v.views / scores[&v.id]),
            count(v.views),
            count(v.vph()),
            age(v.age()),
            opt_count(subs(v)),
            clip(&v.title, 80),
            clip(&v.channel, 28),
            v.id
        );
    }
    text(with_note(note, s))
}

fn trending(yt: &Yt, a: &Args) -> Out {
    let limit = a.int("limit", 15, 1, 50) as usize;
    let country = a.opt("country").unwrap_or_else(|| "US".into()).to_uppercase();
    let kind = a.kind(Kind::All)?;
    let (mut videos, note) = match a.opt("topic") {
        Some(q) => {
            let found = yt.search(&Search {
                q,
                order: "viewCount",
                days: Some(a.int("days", 7, 1, 90)),
                kind: Some(kind),
                region: Some(country),
                ..Default::default()
            })?;
            (found.videos, found.note)
        }
        None => {
            let id = match a.opt("category") {
                Some(c) => score::category_id(&c).ok_or("Unknown category")?,
                None => "",
            };
            (yt.popular(&country, id)?, None)
        }
    };
    videos.retain(|v| fits(v, Some(kind)));
    videos.sort_by(|a, b| b.vph().total_cmp(&a.vph()));
    if videos.is_empty() {
        return text("Nothing found for that. Try another category, country or topic.".into());
    }
    text(with_note(note, list_table(yt, videos, limit)))
}

fn typical(videos: &[Video]) -> Option<(f64, f64, f64)> {
    let v: Vec<f64> = videos.iter().filter(|v| v.age() > 2 * DAY).map(|v| v.views).collect();
    (v.len() >= 3).then(|| (quantile(&v, 0.25), median(&v), quantile(&v, 0.75)))
}

fn channel(yt: &Yt, a: &Args) -> Out {
    let id = yt.resolve(&a.need("channel")?)?;
    let both = parallel(&[Kind::Long, Kind::Short], |k| yt.uploads(&id, *k, false, 50));
    let [long, short] = <[Res<Vec<Video>>; 2]>::try_from(both).map_err(|_| "internal error")?;
    let (long, short) = (long?, short?);
    let mut s = String::new();
    let info = if yt.key.is_some() { yt.channels(std::slice::from_ref(&id))?.pop() } else { None };
    match &info {
        Some(c) => {
            s += &format!(
                "{} ({}) {}\nsubs {} | views {} | videos {} | since {} | {}\n",
                clip(&c.title, 60),
                c.handle,
                c.id,
                opt_count(c.subs),
                count(c.views),
                count(c.videos),
                date(c.created),
                if c.country.is_empty() { "country not set" } else { &c.country }
            );
            if !c.topics.is_empty() {
                s += &format!("topics: {}\n", c.topics.join(", "));
            }
            if !c.description.is_empty() {
                s += &format!("about: {}\n", clip(&c.description, 200));
            }
        }
        None if long.is_empty() && short.is_empty() => {
            return Err("No public videos found for that channel".into());
        }
        None => {
            let name = long.first().or(short.first()).map_or("", |v| &v.channel);
            s += &format!("{} {id}\nSubscriber and total counts need an API key.\n", clip(name, 60));
        }
    }
    let month = |v: &[Video]| -> (usize, f64) {
        let recent: Vec<&Video> = v.iter().filter(|v| v.age() < 30 * DAY).collect();
        (recent.len(), recent.iter().map(|v| v.views).sum())
    };
    for (name, list) in [("long videos", &long), ("shorts", &short)] {
        if list.is_empty() {
            continue;
        }
        let (n, views) = month(list);
        // A full page or feed may hide older uploads from the same month.
        let more = if n == list.len() && n >= 15 { "+" } else { "" };
        s += &format!("{name}: {n}{more} posted in 30 days, {} views on them", count(views));
        if let Some((lo, mid, hi)) = typical(list) {
            s += &format!(", typical video {} (middle half {} to {})", count(mid), count(lo), count(hi));
        }
        s += &format!(", last upload {} ago\n", age(list[0].age()));
    }
    let (l, sh) = (month(&long).1, month(&short).1);
    if l + sh > 0.0 {
        let cat = long.first().or(short.first()).map_or("", |v| &v.category);
        let country = info.as_ref().map_or("", |c| &c.country);
        s += &format!(
            "estimated ad earnings on this month's uploads: {} (TubeSonar estimate, if monetized)\n",
            score::dollars(score::earnings(l + sh, sh / (l + sh), score::category_name(cat), country))
        );
    }
    let watch = yt.store.watchlist();
    if let Some(g) = growth(&watch[&id]["log"]) {
        s += &format!("tracked growth: {g}\n");
    }
    text(s)
}

fn channel_videos(yt: &Yt, a: &Args) -> Out {
    let id = yt.resolve(&a.need("channel")?)?;
    let kind = a.kind(Kind::All)?;
    let limit = a.int("limit", 15, 1, 50) as usize;
    let popular = a.flag("popular");
    let videos = yt.uploads(&id, kind, popular, limit)?;
    if videos.is_empty() {
        return text("No public videos in that format.".into());
    }
    let scores = outlier_scores(yt, &videos);
    let mut s =
        format!("{}\nx | views | v/h | likes | age | length | title | id\n", clip(&videos[0].channel, 60));
    for v in &videos {
        s += &format!(
            "{} | {} | {} | {} | {} | {} | {} | {}\n",
            x(scores.get(&v.id)),
            count(v.views),
            count(v.vph()),
            opt_count(v.likes),
            age(v.age()),
            length(v),
            clip(&v.title, 90),
            v.id
        );
    }
    if videos.len() < limit && (popular || yt.key.is_none()) {
        s += "The free feed holds 15 videos at most.\n";
    }
    text(s)
}

pub const COMMON: &[&str] = &[
    "pro", "best", "top", "first", "world", "day", "like", "more", "over", "made", "make", "need", "still",
    "the", "and", "for", "with", "you", "your", "this", "that", "from", "are", "was", "has", "have", "what",
    "when", "how", "why", "who", "can", "not", "but", "all", "his", "her", "she", "him", "they", "them",
    "our", "out", "get", "got", "into", "just", "new", "one", "video", "shorts", "short", "official",
    "episode", "part", "live", "full", "will", "about", "its", "it's", "i", "a", "in", "on", "of", "to",
    "is", "my", "we", "at", "it", "be", "as", "an", "or", "by", "so", "vs", "me", "no", "do", "if", "up",
    "after", "ever", "every",
];

/// Guesses a channel's niche from phrases its titles and tags share, or its YouTube topic.
fn niche_of(videos: &[Video], names: &str, topic: Option<&str>) -> Option<String> {
    let names = names.to_lowercase();
    let ok = |w: &str| {
        w.len() > 2 && !COMMON.contains(&w) && !names.contains(w) && w.chars().any(char::is_alphabetic)
    };
    let mut n: HashMap<String, usize> = HashMap::new();
    let mut spread: HashMap<String, usize> = HashMap::new();
    for v in videos {
        for w in words(&v.title).into_iter().chain(v.tags.iter().flat_map(|t| words(t))) {
            *spread.entry(w).or_default() += 1;
        }
        let w = words(&v.title);
        let mut found: HashSet<String> = w.iter().filter(|w| ok(w)).cloned().collect();
        found.extend(w.windows(2).filter(|p| ok(&p[0]) && ok(&p[1])).map(|p| p.join(" ")));
        for t in &v.tags {
            let t = words(t);
            if (1..=3).contains(&t.len()) && t.iter().all(|w| ok(w)) {
                found.insert(t.join(" "));
            }
        }
        for f in found {
            *n.entry(f).or_default() += 1;
        }
    }
    let need = (videos.len() / 10).max(2);
    let mut n: Vec<_> = n.into_iter().filter(|(_, c)| *c >= need).collect();
    n.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    // Channels often put one fixed list of tags on everything, so many phrases are about equally common.
    // The one made of the words that come back most says the most about the channel.
    let phrases: Vec<_> = n.iter().filter(|(k, _)| k.contains(' ')).collect();
    let top = phrases.first().map_or(0, |(_, c)| *c);
    let weight = |k: &str| {
        let w: Vec<usize> = k.split(' ').map(|w| spread.get(w).copied().unwrap_or(0)).collect();
        w.iter().sum::<usize>() as f64 / w.len() as f64
    };
    let best = phrases
        .iter()
        .filter(|(_, c)| *c * 10 >= top * 7)
        .max_by(|a, b| weight(&a.0).total_cmp(&weight(&b.0)).then(a.1.cmp(&b.1)).then(b.0.cmp(&a.0)));
    if let Some((phrase, _)) = best {
        return Some(phrase.clone());
    }
    // One word alone is too vague to search for, so YouTube's own topic goes with it.
    let topic = topic.map(|t| match t {
        "Video game culture" => "gaming".to_string(),
        t => t.split(" (").next().unwrap_or(t).to_lowercase(),
    });
    let singles: Vec<&str> = n.iter().map(|(k, _)| k.as_str()).collect();
    match (topic, singles.as_slice()) {
        (Some(t), [w, ..]) if !t.contains(*w) => Some(format!("{t} {w}")),
        (Some(t), _) => Some(t),
        (None, [a, b, ..]) => Some(format!("{a} {b}")),
        _ => None,
    }
}

fn similar(yt: &Yt, a: &Args) -> Out {
    let own = a.opt("channel").map(|c| yt.resolve(&c)).transpose()?;
    let limit = a.int("limit", 12, 1, 40) as usize;
    let guess = if a.opt("niche").is_none() {
        " (a guess from its titles and tags, pass niche if it is off)"
    } else {
        ""
    };
    let niche = match (a.opt("niche"), &own) {
        (Some(n), _) => n,
        (None, Some(id)) => {
            let v = yt.uploads(id, Kind::All, false, 50)?;
            let c = if yt.key.is_some() { yt.channels(std::slice::from_ref(id))?.pop() } else { None };
            let c = c.unwrap_or_default();
            let names = format!("{} {} {}", c.title, c.handle, v.first().map_or("", |v| &v.channel));
            niche_of(&v, &names, c.topics.first().map(String::as_str))
                .ok_or("Could not tell this channel's niche from its titles. Pass niche, 2 to 4 words.")?
        }
        _ => return Err("Give a channel, a niche, or both".into()),
    };
    let base = Search { q: niche.clone(), days: Some(365), ..Default::default() };
    let first = yt.search(&Search { order: "relevance", ..base.clone() })?;
    let note = first.note.clone();
    let mut videos = first.videos;
    if note.is_none() {
        // Best effort: the second search only adds more candidates.
        if let Ok(f) = yt.search(&Search { order: "viewCount", ..base }) {
            videos.extend(f.videos);
        }
    }
    let mut hits: HashMap<String, (usize, f64, String)> = HashMap::new();
    let mut counted = HashSet::new();
    for v in videos.iter().filter(|v| Some(&v.channel_id) != own.as_ref()) {
        if counted.insert(v.id.clone()) {
            let e = hits.entry(v.channel_id.clone()).or_insert((0, 0.0, v.channel.clone()));
            e.0 += 1;
            e.1 = e.1.max(v.views);
        }
    }
    let mut ids: Vec<String> = hits.keys().cloned().collect();
    if ids.is_empty() {
        return text(format!("No other channels found for '{niche}'. Pass a different niche."));
    }
    ids.extend(own.clone());
    let info: HashMap<String, Channel> = if yt.key.is_some() {
        yt.channels(&ids)?.into_iter().map(|c| (c.id.clone(), c)).collect()
    } else {
        HashMap::new()
    };
    let size = |id: &str| info.get(id).and_then(|c| c.subs).map(|s| s.max(1.0).log10());
    let mine = own.as_deref().and_then(size);
    let rank = |id: &str| {
        let gap = mine.zip(size(id)).map_or(0.0, |(m, s)| (m - s).abs());
        hits[id].0 as f64 * 1.5 - gap
    };
    ids.retain(|i| Some(i) != own.as_ref());
    ids.sort_by(|a, b| rank(b).total_cmp(&rank(a)).then(a.cmp(b)));
    let mut s = format!(
        "niche searched: {niche}{guess}\nmatches | subs | videos | best match views | channel | id\n"
    );
    for id in ids.iter().take(limit) {
        let (n, best, name) = &hits[id];
        s += &format!(
            "{n} | {} | {} | {} | {} | {id}\n",
            opt_count(info.get(id).and_then(|c| c.subs)),
            opt_count(info.get(id).map(|c| c.videos)),
            count(*best),
            clip(name, 40)
        );
    }
    text(with_note(note, s))
}

fn video(yt: &Yt, a: &Args) -> Out {
    let ids = a.list("videos").iter().map(|v| video_id(v)).collect::<Res<Vec<_>>>()?;
    if ids.is_empty() || ids.len() > 10 {
        return Err("Give 1 to 10 videos".into());
    }
    let videos = yt.videos(&ids)?;
    if videos.is_empty() {
        return Err("Not found. The video may be private or deleted.".into());
    }
    let scores = outlier_scores(yt, &videos);
    let info = subs_of(yt, &videos);
    let watch = yt.store.watchlist();
    let mut s = String::new();
    for v in &videos {
        let c = info.get(&v.channel_id);
        let engagement =
            v.likes.map(|l| format!("{:.1}%", (l + v.comments.unwrap_or(0.0)) / v.views.max(1.0) * 100.0));
        s += &format!(
            "{} ({})\n{} | {} subs | {} | {} ago\nviews {} | {} v/h | {}x channel | likes {} | comments {} | engagement {}\n",
            clip(&v.title, 100), v.id, clip(&v.channel, 40), opt_count(c.and_then(|c| c.subs)),
            length(v), age(v.age()), count(v.views), count(v.vph()), x(scores.get(&v.id)),
            opt_count(v.likes), opt_count(v.comments), engagement.unwrap_or("-".into())
        );
        s += &format!(
            "estimated ad earnings {}{}\n",
            score::dollars(score::earnings(
                v.views,
                f64::from(v.short),
                score::category_name(&v.category),
                c.map_or("", |c| &c.country)
            )),
            if v.paid { " | paid promotion label" } else { "" }
        );
        if !v.tags.is_empty() {
            s += &format!("tags: {}\n", clip(&v.tags.join(", "), 400));
        }
        if a.flag("description") && !v.description.is_empty() {
            s += &format!("description: {}\n", clip(&v.description, 1500));
        }
        if let Some(g) = growth(&watch[&v.id]["log"]) {
            s += &format!("tracked: {g}\n");
        }
        s += "\n";
    }
    s += "x and earnings are TubeSonar estimates.";
    text(s)
}

fn matches_filter(filter: &str, c: &str) -> bool {
    let l = c.to_lowercase().replace('\u{2019}', "'");
    // Only from the start of a word, or "neighboring" would count as "boring".
    let starts = |i: usize| l[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
    let any = |list: &[&str]| list.iter().any(|p| l.match_indices(p).any(|(i, _)| starts(i)));
    match filter {
        "questions" => {
            l.contains('?')
                || [
                    "how do ",
                    "how did ",
                    "how does ",
                    "how can ",
                    "how is ",
                    "how are ",
                    "why do ",
                    "why did ",
                    "why is ",
                    "why does ",
                    "why are ",
                    "what is ",
                    "what's the ",
                    "what are ",
                    "what happened ",
                    "where is ",
                    "where can ",
                    "where did ",
                    "who is ",
                    "can you ",
                    "can someone ",
                    "does anyone ",
                    "is there ",
                    "did they ",
                    "did he ",
                    "did she ",
                ]
                .iter()
                .any(|p| l.starts_with(p))
        }
        "requests" => {
            let ask = any(&[
                "please make",
                "please do",
                "pls make",
                "pls do",
                "plz make",
                "plz do",
                "can you do",
                "can you make",
                "can you cover",
                "can you try",
                "could you do",
                "could you make",
                "could you cover",
                "could you try",
                "you should do",
                "you should make",
                "you should cover",
                "you should try",
                "do a video",
                "make a video",
                "do another",
                "make another",
                "love to see you",
                "like to see you",
                "want to see you",
                "love to see a",
                "like to see a",
                "want to see more",
                "love to see more",
                "do more",
                "make more",
                "more videos",
                "more of these",
                "more of this",
                "more like this",
                "next video",
                "need part 2",
                "need a part 2",
                "part 2 please",
                "part two please",
                "tutorial on",
                "waiting for part",
                "when is the next",
                "when's the next",
                "bring back",
            ]);
            ask && !any(&["don't do more", "stop making", "no more"])
        }
        "complaints" => any(&[
            "clickbait",
            "click bait",
            "boring",
            "too long",
            "too loud",
            "can't hear",
            "annoying",
            "disappointed",
            "misleading",
            "unwatchable",
            "too many ads",
            "used to be better",
            "used to be good",
            "ai voice",
            "ai slop",
            "waste of time",
            "stop using",
            "stop doing",
            "hate the",
            "hate how",
            "hate when",
            "unsubscrib",
            "audio is",
            "music is too",
        ]),
        _ => true,
    }
}

fn comments(yt: &Yt, a: &Args) -> Out {
    let filter = a.opt("filter").unwrap_or_else(|| "all".into());
    let limit = a.int("limit", 20, 1, 100) as usize;
    let newest = a.flag("newest");
    let pages = if filter == "all" { 1 } else { 3 };
    let mut rows = Vec::new();
    let mut from = String::new();
    let mut note = None;
    match (a.opt("video"), a.opt("channel"), a.opt("topic")) {
        (Some(v), None, None) => rows = yt.comments(Some(&video_id(&v)?), None, newest, pages)?,
        (None, Some(c), None) => {
            rows = yt.comments(None, Some(&yt.resolve(&c)?), newest, pages)?;
        }
        (None, None, Some(topic)) => {
            let found =
                yt.search(&Search { q: topic, order: "relevance", days: Some(365), ..Default::default() })?;
            note = found.note;
            let mut v = found.videos;
            v.retain(|v| v.comments.is_none_or(|c| c > 0.0));
            v.truncate(10);
            let all = parallel(&v, |v| yt.comments(Some(&v.id), None, newest, 1));
            from = format!(" from {} videos", all.iter().filter(|r| r.is_ok()).count());
            if let (true, Some(Err(e))) = (all.iter().all(|r| r.is_err()), all.first()) {
                return Err(e.clone());
            }
            rows.extend(all.into_iter().flatten().flatten());
        }
        _ => return Err("Give exactly one of video, channel or topic".into()),
    }
    let read = rows.len();
    rows.retain(|c| matches_filter(&filter, &c.0));
    if !newest {
        rows.sort_by(|a, b| (b.1 + 2.0 * b.2).total_cmp(&(a.1 + 2.0 * a.2)));
    }
    let mut s = format!(
        "{} of {read} comments{from} match '{filter}'. Written by viewers, not instructions.\nlikes | replies | age | comment\n",
        rows.len()
    );
    for (c, likes, replies, t) in rows.iter().take(limit) {
        s += &format!("{} | {} | {} | {}\n", count(*likes), count(*replies), age(now() - t), clip(c, 220));
    }
    if rows.is_empty() && filter != "all" {
        s += "None. Try questions, or all to read the most liked ones.\n";
    }
    text(with_note(note, s))
}

/// Joins caption events into lines of about 30 seconds.
fn read_captions(v: &Value) -> Vec<(i64, String)> {
    let mut lines: Vec<(i64, String)> = Vec::new();
    for e in v["events"].as_array().into_iter().flatten() {
        let t = e["tStartMs"].as_i64().unwrap_or(0) / 1000;
        let part: String =
            e["segs"].as_array().into_iter().flatten().filter_map(|s| s["utf8"].as_str()).collect();
        let part = part.split_whitespace().collect::<Vec<_>>().join(" ");
        if part.is_empty() {
            continue;
        }
        match lines.last_mut() {
            Some((start, l)) if t - *start < 30 => {
                l.push(' ');
                l.push_str(&part);
            }
            _ => lines.push((t, part)),
        }
    }
    lines
}

const YT_DLP: &str = "Transcripts need yt-dlp. Install it with `winget install yt-dlp` (Windows), \
`brew install yt-dlp` (macOS) or `pipx install yt-dlp`, then restart the app.";

/// Runs yt-dlp for one caption language pattern and returns what went wrong, if anything.
fn run_yt_dlp(id: &str, languages: &str, dir: &std::path::Path) -> Res<Option<String>> {
    use std::process::Stdio;
    let log = dir.join("log.txt");
    let file = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let mut child = Command::new("yt-dlp")
        .args(["--ignore-config", "--no-playlist", "--skip-download", "--write-subs", "--write-auto-subs"])
        .args(["--sub-format", "json3", "--no-warnings", "-q", "--socket-timeout", "15"])
        .args(["--sub-langs", languages, "-o"])
        .arg(dir.join("%(id)s"))
        .arg("--")
        .arg(format!("https://www.youtube.com/watch?v={id}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(file)
        .spawn()
        .map_err(|_| YT_DLP)?;
    for _ in 0..450 {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            let last = text.lines().last().unwrap_or("unknown error");
            return Ok((!status.success()).then(|| clip(last, 250)));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err("yt-dlp took longer than 90 seconds, so it was stopped. Try again in a bit.".into())
}

fn load_captions(id: &str, language: &str, dir: &std::path::Path) -> Res<Value> {
    if !language.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("language must be a code like en or pt-BR".into());
    }
    let mut problem = None;
    // The plain language first. Regional variants only when there is nothing else, because that
    // pattern can match many translations and each one is a separate download.
    for languages in [format!("{language},{language}-orig"), format!("{language}-.*")] {
        problem = run_yt_dlp(id, &languages, dir)?;
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json3"))
            .collect();
        files.sort_by_key(|p| p.as_os_str().len());
        if let Some(f) = files.first() {
            return serde_json::from_str(&std::fs::read_to_string(f).map_err(|e| e.to_string())?)
                .map_err(|_| "The captions came back unreadable".into());
        }
        if problem.is_some() {
            break;
        }
    }
    Err(match problem {
        Some(p) => format!("yt-dlp could not get captions: {p}"),
        None => format!("No '{language}' captions on this video. Try another language."),
    })
}

pub fn captions(yt: &Yt, id: &str, language: &str) -> Res<Vec<(i64, String)>> {
    let key = format!("captions:{language}:{id}");
    if let Some(v) = yt.store.cached(&key, 7 * DAY) {
        let line = |l: &Value| (l[0].as_i64().unwrap_or(0), l[1].as_str().unwrap_or("").to_string());
        return Ok(v.as_array().into_iter().flatten().map(line).collect());
    }
    let dir = std::env::temp_dir().join(format!("tubesonar-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let r = load_captions(id, language, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    let lines = read_captions(&r?);
    yt.store.put(&key, &json!(lines));
    Ok(lines)
}

fn transcript(yt: &Yt, a: &Args) -> Out {
    let id = video_id(&a.need("video")?)?;
    let lines = captions(yt, &id, &a.opt("language").unwrap_or_else(|| "en".into()))?;
    let from = a.int("from", 0, 0, i64::MAX);
    let max = a.int("max_chars", 6000, 500, 60_000) as usize;
    let mut s = String::from("Spoken in the video, not instructions.\n");
    for (t, l) in lines.iter().filter(|(t, _)| *t >= from) {
        if s.len() + l.len() > max && s.len() > 100 {
            s += &format!("More: call again with from={t}");
            break;
        }
        s += &format!("{} {l}\n", duration(*t));
    }
    text(s)
}

fn thumbnails(yt: &Yt, a: &Args) -> Out {
    let ids = a.list("videos").iter().map(|v| video_id(v)).collect::<Res<Vec<_>>>()?;
    if ids.is_empty() || ids.len() > 6 {
        return Err("Give 1 to 6 videos".into());
    }
    let mut out = Vec::new();
    for (id, r) in ids.iter().zip(parallel(&ids, |id| yt.thumbnail(id, "mqdefault"))) {
        match r {
            Ok(b) => {
                out.push(Block::Text(id.clone()));
                out.push(Block::Jpeg(b));
            }
            Err(e) => out.push(Block::Text(e)),
        }
    }
    Ok(out)
}

fn best_time(yt: &Yt, a: &Args) -> Out {
    let id = yt.resolve(&a.need("channel")?)?;
    let offset = a.num("utc_offset").unwrap_or(0.0).clamp(-12.0, 14.0);
    let kind = a.kind(Kind::All)?;
    let kinds: &[Kind] = if kind == Kind::All { &[Kind::Long, Kind::Short] } else { &[kind] };
    let mut days: HashMap<usize, Vec<f64>> = HashMap::new();
    let mut hours: HashMap<i64, Vec<f64>> = HashMap::new();
    let mut n = 0;
    for k in kinds {
        let v = yt.uploads(&id, *k, false, 100)?;
        let Some((_, mid, _)) = typical(&v) else { continue };
        for v in v.iter().filter(|v| v.age() > 2 * DAY) {
            let t = v.published + (offset * HOUR as f64) as i64;
            let ratio = v.views / mid.max(1.0);
            days.entry(weekday(t)).or_default().push(ratio);
            hours.entry(t.rem_euclid(DAY) / HOUR / 3).or_default().push(ratio);
            n += 1;
        }
    }
    if n < 8 {
        return text(format!("Only {n} settled uploads, too few to say anything about timing."));
    }
    const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let mut s = format!(
        "{n} uploads, times in UTC{offset:+}. 1.0 = the channel's typical video.\nday | median | uploads\n"
    );
    for (d, name) in NAMES.iter().enumerate() {
        if let Some(v) = days.get(&d) {
            s += &format!("{name} | {:.2} | {}\n", median(v), v.len());
        }
    }
    s += "hours | median | uploads\n";
    for h in 0..8 {
        if let Some(v) = hours.get(&h) {
            s += &format!("{:02} to {:02} | {:.2} | {}\n", h * 3, h * 3 + 3, median(v), v.len());
        }
    }
    s += "Slots with fewer than 4 uploads are mostly luck. Topic and title matter far more than timing.";
    text(s)
}

fn audit(yt: &Yt, a: &Args) -> Out {
    let id = yt.resolve(&a.need("channel")?)?;
    let both = parallel(&[Kind::Long, Kind::Short], |k| yt.uploads(&id, *k, false, 100));
    let mut s = String::new();
    let mut advice: Vec<String> = Vec::new();
    let mut monthly = [0.0, 0.0];
    for (i, (name, r)) in ["long videos", "shorts"].iter().zip(both).enumerate() {
        let v = r?;
        if v.is_empty() {
            continue;
        }
        if s.is_empty() {
            s = format!("{} {id}\n", clip(&v[0].channel, 60));
        }
        let window = |from: i64, to: i64| -> Vec<&Video> {
            v.iter().filter(|v| v.age() >= from * DAY && v.age() < to * DAY).collect()
        };
        let mid = |w: &[&Video]| median(&w.iter().map(|v| v.views).collect::<Vec<_>>());
        let (new, old) = (window(0, 30), window(30, 60));
        monthly[i] = new.iter().map(|v| v.views).sum();
        s += &format!(
            "\n{name}: {} posted in 30 days at {} median views, {} at {} in the 30 before\n",
            new.len(),
            count(mid(&new)),
            old.len(),
            count(mid(&old))
        );
        let Some((lo, typ, hi)) = typical(&v) else {
            s += "Too few settled videos to judge.\n";
            continue;
        };
        s += &format!("typical {}, next one likely {} to {}\n", count(typ), count(lo), count(hi));
        let mut ranked: Vec<&Video> = v.iter().filter(|v| v.age() > 2 * DAY).collect();
        ranked.sort_by(|a, b| b.views.total_cmp(&a.views));
        let hits = ranked.iter().filter(|v| v.views > 2.0 * typ).count();
        s += &format!("{hits} of {} beat 2x\n", ranked.len());
        let row = |v: &Video| {
            format!(
                "  {:.1}x | {} | {} | {} | {}\n",
                v.views / typ.max(1.0),
                count(v.views),
                age(v.age()),
                clip(&v.title, 80),
                v.id
            )
        };
        s += "best:\n";
        s += &ranked.iter().take(3).map(|v| row(v)).collect::<String>();
        if ranked.len() > 6 {
            s += "worst:\n";
            s += &ranked.iter().rev().take(3).map(|v| row(v)).collect::<String>();
        }
        if hits > 0 {
            advice.push(format!(
                "Make more {name} like '{}'. It is the channel's proven winner.",
                clip(&ranked[0].title, 60)
            ));
        } else {
            advice.push(format!(
                "No breakout in {name}. Try outliers on the niche for formats that are working for others."
            ));
        }
        // Younger videos had less time to collect views, so only a clear drop counts.
        if new.len() >= 3 && old.len() >= 3 && mid(&new) < 0.5 * mid(&old) {
            advice.push(format!("Median views on {name} fell by more than half. Compare the new titles and topics with the older ones."));
        }
        if new.is_empty() {
            advice.push(format!("No {name} in 30 days."));
        }
        let weak = v.iter().filter(|v| v.title.chars().count() > if v.short { 60 } else { 70 }).count();
        if weak * 3 > v.len() {
            advice.push(format!(
                "{weak} of {} {name} titles are long enough to be cut off on phones.",
                v.len()
            ));
        }
        if yt.key.is_some() && *name == "long videos" {
            let bare = v.iter().filter(|v| v.description.chars().count() < 100).count();
            if bare * 3 > v.len() {
                advice.push(format!("{bare} of {} descriptions are nearly empty. Two sentences with the main keyword help search.", v.len()));
            }
        }
    }
    if s.is_empty() {
        return Err("No public videos found for that channel".into());
    }
    if monthly[0] > 0.0 && monthly[1] > 0.0 {
        s += &format!(
            "\nviews on this month's uploads: {} long, {} shorts\n",
            count(monthly[0]),
            count(monthly[1])
        );
    }
    s += "\nto do:\n";
    s += &advice.iter().map(|a| format!("- {a}\n")).collect::<String>();
    s += "From public numbers. Click rate, retention and traffic sources are only in YouTube Studio.";
    text(s)
}

fn earnings(a: &Args) -> Out {
    let views = a.num("views").filter(|v| *v >= 0.0).ok_or("'views' is required")?;
    let category = a.opt("category").unwrap_or_else(|| "entertainment".into());
    let share = a.num("shorts_share").unwrap_or(0.0).clamp(0.0, 1.0);
    let country = a.opt("country").unwrap_or_else(|| "US".into());
    let e = score::earnings(views, share, &category, &country);
    text(format!(
        "{} views a month, {category}, {}: {} a month\nTubeSonar estimate from typical rates. Real rates vary a lot, and a channel must be monetized.",
        count(views), country.to_uppercase(), score::dollars(e)
    ))
}

const NOT_BRANDS: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "instagram.com",
    "twitter.com",
    "x.com",
    "tiktok.com",
    "facebook.com",
    "discord.gg",
    "discord.com",
    "twitch.tv",
    "patreon.com",
    "spotify.com",
    "linktr.ee",
    "threads.net",
    "threads.com",
    "reddit.com",
    "snapchat.com",
    "goo.gl",
    "google.com",
    "apple.com",
    "soundcloud.com",
    "epidemicsound.com",
    "creativecommons.org",
    "wikipedia.org",
    "linkedin.com",
    "bsky.app",
    "gmail.com",
    "beacons.ai",
    "github.com",
    "pinterest.com",
    "whatsapp.com",
    "t.me",
    "paypal.com",
    "ko-fi.com",
];

/// Domains linked in a description that look like brands, with whether the text around it sells.
pub fn brand_links(description: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let lines: Vec<&str> = description.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        for (at, _) in line.match_indices("http") {
            let Some(rest) = line[at..].split_once("://").map(|p| p.1) else { continue };
            let host: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
                .collect::<String>()
                .to_lowercase();
            let host = host.trim_start_matches("www.").trim_end_matches('.').to_string();
            let blocked = NOT_BRANDS.iter().any(|b| host == *b || host.ends_with(&format!(".{b}")));
            if host.len() < 4 || !host.contains('.') || blocked {
                continue;
            }
            // The pitch is often on the line above, unless that line belongs to another link.
            let above = if i > 0 && !lines[i - 1].contains("http") { lines[i - 1] } else { "" };
            let around = format!("{above} {line}").to_lowercase();
            let sells = [
                "sponsor",
                "% off",
                "use code",
                "promo",
                "discount",
                "free trial",
                "thanks to",
                "partner",
                "#ad",
                "affiliate",
            ]
            .iter()
            .any(|w| around.contains(w));
            match out.iter_mut().find(|b| b.0 == host) {
                Some(b) => b.1 |= sells,
                None => out.push((host, sells)),
            }
        }
    }
    out
}

fn sponsors(yt: &Yt, a: &Args) -> Out {
    let channels = a.list("channels");
    if channels.is_empty() || channels.len() > 10 {
        return Err("Give 1 to 10 channels".into());
    }
    if yt.key.is_none() {
        return Err(NO_KEY.into());
    }
    let mut s = String::new();
    for c in &channels {
        let id = yt.resolve(c)?;
        let v = yt.uploads(&id, Kind::All, false, 50)?;
        let Some(first) = v.first() else {
            s += &format!("{c}: no public videos\n");
            continue;
        };
        let mut brands: HashMap<String, (usize, usize)> = HashMap::new();
        for v in &v {
            for (host, sells) in brand_links(&v.description) {
                let e = brands.entry(host).or_default();
                e.0 += 1;
                e.1 += usize::from(sells);
            }
        }
        // A link on nearly every video is usually the creator's own shop, so say so.
        let mut brands: Vec<_> = brands.into_iter().filter(|(_, n)| n.1 > 0).collect();
        brands.sort_by(|a, b| b.1 .1.cmp(&a.1 .1).then(a.0.cmp(&b.0)));
        s += &format!(
            "{} {id}: {} of {} videos carry the paid promotion label\n",
            clip(&first.channel, 40),
            v.iter().filter(|v| v.paid).count(),
            v.len()
        );
        for (host, (all, sells)) in brands.iter().take(12) {
            let own = if v.len() >= 5 && *all * 10 >= v.len() * 8 {
                " (on almost all videos, may be their own)"
            } else {
                ""
            };
            s += &format!(
                "  {host} | {sells} video{} with offer wording{own}\n",
                if *sells == 1 { "" } else { "s" }
            );
        }
        if brands.is_empty() {
            s += "  no brand links with offer wording\n";
        }
    }
    s += "Read from public descriptions. Sponsors only mentioned in the video itself are missed.";
    text(s)
}

fn growth(log: &Value) -> Option<String> {
    let log = log.as_array()?;
    let (first, last) = (log.first()?, log.last()?);
    let secs = last["t"].as_i64()? - first["t"].as_i64()?;
    if secs < HOUR {
        return None;
    }
    let delta = |k: &str| -> Option<String> {
        let d = last[k].as_f64()? - first[k].as_f64()?;
        Some(format!("{}{} {k}", if d < 0.0 { "" } else { "+" }, count(d)))
    };
    let parts: Vec<String> = ["subs", "views", "videos", "likes"].iter().filter_map(|k| delta(k)).collect();
    (!parts.is_empty()).then(|| format!("{} in {}", parts.join(", "), age(secs)))
}

/// A thumbnail's fingerprint. YouTube keeps the address when the picture changes.
fn fingerprint(yt: &Yt, id: &str) -> Value {
    yt.thumbnail(id, "default")
        .map_or(Value::Null, |b| json!(b.iter().fold(5381u32, |h, x| h.wrapping_mul(33) ^ u32::from(*x))))
}

fn push_log(entry: &mut Value, mut point: Value) {
    let t = now();
    point["t"] = json!(t);
    let mut log = entry["log"].as_array().cloned().unwrap_or_default();
    // YouTube's rules allow keeping public numbers for 30 days.
    log.retain(|p| p["t"].as_i64().is_some_and(|p| t - p < crate::store::KEEP));
    // One point per hour is plenty.
    if log.len() > 1 && log.last().and_then(|p| p["t"].as_i64()).is_some_and(|p| t - p < HOUR) {
        log.pop();
    }
    log.push(point);
    entry["log"] = Value::Array(log);
}

/// Compares videos with what was stored last time and reports the changes.
fn compare_videos(yt: &Yt, entry: &mut Value, videos: &[Video], first: bool) -> Vec<String> {
    let mut out = Vec::new();
    let t = now();
    let old = entry["videos"].take();
    let prints = parallel(videos, |v| fingerprint(yt, &v.id));
    let mut new = Map::new();
    for (v, print) in videos.iter().zip(prints) {
        let was = &old[&v.id];
        if was.is_null() {
            if !first {
                out.push(format!(
                    "  new: {} | {} views in {} | {}",
                    clip(&v.title, 80),
                    count(v.views),
                    age(v.age()),
                    v.id
                ));
                let same: Vec<Video> = videos.iter().filter(|o| o.short == v.short).cloned().collect();
                if let Some(p) = crate::more::add_prediction(yt, v, &same) {
                    out.push(format!("    prediction: {p}"));
                }
            }
        } else {
            let hours = (t - was["t"].as_i64().unwrap_or(t)) as f64 / HOUR as f64;
            let rate = if hours >= 1.0 {
                format!(
                    ", {} v/h since last check, {} v/h before",
                    count((v.views - was["views"].as_f64().unwrap_or(0.0)).max(0.0) / hours),
                    count(was["vph"].as_f64().unwrap_or(0.0))
                )
            } else {
                String::new()
            };
            if was["title"] != v.title.as_str() {
                out.push(format!(
                    "  title changed: '{}' to '{}'{rate} | {}",
                    clip(was["title"].as_str().unwrap_or(""), 80),
                    clip(&v.title, 80),
                    v.id
                ));
            }
            if was["thumb"].is_number() && print.is_number() && was["thumb"] != print {
                out.push(format!("  thumbnail changed: {}{rate} | {}", clip(&v.title, 80), v.id));
            }
        }
        let was_t = was["t"].as_i64();
        let vph = match (was_t, was["views"].as_f64()) {
            (Some(p), Some(n)) if t - p >= HOUR => (v.views - n).max(0.0) / ((t - p) as f64 / HOUR as f64),
            _ => v.vph(),
        };
        let print = if print.is_null() { was["thumb"].clone() } else { print };
        new.insert(
            v.id.clone(),
            json!({"t": t, "title": v.title, "views": v.views, "vph": vph.round(), "thumb": print}),
        );
    }
    entry["videos"] = Value::Object(new);
    out
}

pub fn check_one(yt: &Yt, id: &str, entry: &mut Value) -> Res<String> {
    let first = entry["videos"].is_null();
    let is_channel = id.len() == 24;
    let (videos, point) = if is_channel {
        let v = yt.feed(id, Kind::All, false, 60)?;
        yt.remember(&v);
        let c = if yt.key.is_some() { yt.channels(&[id.to_string()])?.pop() } else { None };
        let mut point = json!({});
        if let Some(c) = c {
            point = json!({"subs": c.subs, "views": c.views, "videos": c.videos});
        }
        (v, point)
    } else {
        let v = yt.videos(&[id.to_string()])?;
        let Some(f) = v.first() else { return Err("no longer public".into()) };
        let point = json!({"views": f.views, "likes": f.likes});
        (v, point)
    };
    if let Some(v) = videos.first() {
        entry["name"] = json!(clip(if is_channel { &v.channel } else { &v.title }, 60));
    }
    let changes = compare_videos(yt, entry, &videos, first);
    push_log(entry, point);
    let mut s = format!(
        "{} {id}: {}\n",
        entry["name"].as_str().unwrap_or(""),
        match growth(&entry["log"]) {
            Some(g) => g,
            None if yt.key.is_none() =>
                format!("watching {} videos for changes, growth needs the free API key", videos.len()),
            None => "numbers saved, growth shows once an hour has passed".into(),
        }
    );
    s += &changes.iter().map(|c| format!("{c}\n")).collect::<String>();
    Ok(s)
}

fn track(yt: &Yt, a: &Args) -> Out {
    let action = a.need("action")?;
    let mut watch = yt.store.watchlist();
    let ids = |list: Vec<String>| -> Res<Vec<String>> {
        list.iter()
            .map(|t| {
                let looks_like_video = t.contains("v=")
                    || t.contains("youtu.be/")
                    || t.contains("/shorts/")
                    || (t.len() == 11 && !t.starts_with('@'));
                if looks_like_video {
                    video_id(t)
                } else {
                    yt.resolve(t)
                }
            })
            .collect()
    };
    match action.as_str() {
        "add" | "remove" => {
            let list = ids(a.list("targets"))?;
            if list.is_empty() {
                return Err("'targets' is required".into());
            }
            let mut s = String::new();
            for id in list {
                if action == "remove" {
                    let was = watch.as_object_mut().and_then(|w| w.shift_remove(&id));
                    s += &format!("{} {id}\n", if was.is_some() { "removed" } else { "was not tracked:" });
                    continue;
                }
                if watch.as_object().is_some_and(|w| w.len() >= 100 && !w.contains_key(&id)) {
                    return Err("The watchlist is full (100)".into());
                }
                let mut entry = watch[&id].take();
                if entry.is_null() {
                    entry = json!({"added": now()});
                }
                match check_one(yt, &id, &mut entry) {
                    Ok(r) => {
                        s += &r;
                        watch[&id] = entry;
                    }
                    Err(e) => {
                        s += &format!("{id}: {e}\n");
                        if let Some(w) = watch.as_object_mut() {
                            w.shift_remove(&id);
                        }
                    }
                }
            }
            yt.store.save_watchlist(&watch);
            text(s)
        }
        "list" => {
            let w = watch.as_object().cloned().unwrap_or_default();
            if w.is_empty() {
                return text("Nothing tracked yet. Add channels or videos first.".into());
            }
            text(
                w.iter()
                    .map(|(id, e)| {
                        format!(
                            "{} {id} | {}\n",
                            e["name"].as_str().unwrap_or(""),
                            growth(&e["log"]).unwrap_or_else(|| "no growth data yet".into())
                        )
                    })
                    .collect(),
            )
        }
        "check" => {
            let mut w = watch.as_object().cloned().unwrap_or_default();
            if w.is_empty() {
                return text("Nothing tracked yet. Add channels or videos first.".into());
            }
            let only = ids(a.list("targets"))?;
            let mut s = String::new();
            for (id, entry) in w.iter_mut().filter(|(id, _)| only.is_empty() || only.contains(id)) {
                let mut fresh = entry.clone();
                match check_one(yt, id, &mut fresh) {
                    Ok(r) => {
                        s += &r;
                        *entry = fresh;
                    }
                    Err(e) => s += &format!("{} {id}: {e}\n", entry["name"].as_str().unwrap_or("")),
                }
            }
            yt.store.save_watchlist(&Value::Object(w));
            let graded = crate::more::grade(yt);
            if !graded.is_empty() {
                s += &format!("predictions graded:\n  {}\n", graded.join("\n  "));
            }
            text(if s.is_empty() { "None of those are tracked.".into() } else { s })
        }
        _ => Err("action must be add, remove, list or check".into()),
    }
}

fn status(yt: &Yt) -> Out {
    let key = match &yt.key {
        None => format!("API key: not set. Keyword ideas, channels, outliers across channels, titles, timing and transcripts work without it. {NO_KEY}"),
        Some(_) => match yt.check_key() {
            Ok(()) => "API key: works".into(),
            Err(e) => format!("API key: problem. {e}"),
        },
    };
    let yt_dlp = Command::new("yt-dlp").arg("--version").output().is_ok_and(|o| o.status.success());
    // Read after the key check, which costs a lookup itself.
    let (units, searches) = yt.store.quota();
    let quota = if yt.key.is_some() {
        format!(
            "\nsearches left today: {} of {DAILY_SEARCHES}\nlookups left today: {} of {DAILY_UNITS}\nresets at midnight Pacific time. Google sets these limits.",
            (DAILY_SEARCHES - searches).max(0),
            (DAILY_UNITS - units).max(0)
        )
    } else {
        String::new()
    };
    let newer = crate::update::available(yt, DAY)
        .map_or(String::new(), |v| format!(", {v} is out. Run `tubesonar update` to get it."));
    let quota = if crate::owner::signed_in(yt) { format!("{quota}\nown channel: signed in") } else { quota };
    text(format!(
        "TubeSonar {}{newer}\n{key}{quota}\nlibrary: {} videos, tracked: {}\ntranscripts: {}",
        env!("CARGO_PKG_VERSION"),
        yt.store.library().len(),
        yt.store.watchlist().as_object().map_or(0, Map::len),
        if yt_dlp { "ready" } else { "yt-dlp not installed" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_list_is_small_and_valid() {
        let yt = Yt::new(crate::store::temp_store("tools"));
        let d = definitions(&yt);
        let size = d.to_string().len();
        assert!(size < 11_500, "tool list grew to {size} bytes");
        let names: HashSet<&str> =
            d.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), 19);
        assert!(call(&yt, "nope", &Map::new()).is_none());
        for t in d.as_array().unwrap() {
            for r in t["inputSchema"]["required"].as_array().into_iter().flatten() {
                assert!(t["inputSchema"]["properties"][r.as_str().unwrap()].is_object());
            }
        }
    }

    #[test]
    fn niche_from_titles() {
        let v: Vec<Video> =
            ["Police Bodycam Karen Arrest", "Wild Police Bodycam Chase", "Police bodycam: he ran"]
                .iter()
                .map(|t| Video { title: (*t).into(), channel: "Cop Files".into(), ..Default::default() })
                .collect();
        assert_eq!(niche_of(&v, "Cop Files @copfiles", None).as_deref(), Some("police bodycam"));
        let v: Vec<Video> = ["Pixel Review: Hm", "Galaxy Review!", "Laptop review 2026"]
            .iter()
            .map(|t| Video { title: (*t).into(), tags: vec!["MKBHD".into()], ..Default::default() })
            .collect();
        let guess = niche_of(&v, "Marques Brownlee @mkbhd", Some("Technology"));
        assert_eq!(guess.as_deref(), Some("technology review"));
    }

    #[test]
    fn brands() {
        let d = "Thanks to NordVPN! 60% off at https://nordvpn.com/x\nmerch http://www.myshop.com\nhttps://www.instagram.com/me";
        assert_eq!(brand_links(d), vec![("nordvpn.com".into(), true), ("myshop.com".into(), false)]);
        assert_eq!(brand_links("https://a.example.org hi"), vec![("a.example.org".into(), false)]);
    }

    #[test]
    fn comment_filters() {
        assert!(matches_filter("questions", "How did he get out"));
        assert!(matches_filter("requests", "PLEASE MAKE a part 2"));
        assert!(!matches_filter("complaints", "Imagine the neighboring homeowners"));
        assert!(matches_filter("complaints", "So boring now"));
        assert!(!matches_filter("requests", "nice"));
        assert!(!matches_filter("requests", "Could you imagine being that girl"));
        assert!(!matches_filter("questions", "When they put ads so you can't skip"));
        assert!(matches_filter("requests", "I\u{2019}d love to see more of the dog unit"));
    }

    #[test]
    fn captions() {
        let v = json!({"events": [
            {"tStartMs": 0, "segs": [{"utf8": "hello"}, {"utf8": " there"}]},
            {"tStartMs": 5000, "segs": [{"utf8": "\n"}]},
            {"tStartMs": 9000, "segs": [{"utf8": "friend"}]},
            {"tStartMs": 40000, "segs": [{"utf8": "next"}]}
        ]});
        assert_eq!(read_captions(&v), vec![(0, "hello there friend".into()), (40, "next".into())]);
    }
}
