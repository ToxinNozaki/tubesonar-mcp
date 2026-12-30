//! The math behind the estimates. Pure functions, no network.

use crate::util::{count, quantile, words, DAY};
use crate::yt::{stem, Video};

/// A channel that usually gets fewer views than this counts as getting this many. Without it, one
/// lucky video on a nearly unseen channel scores in the tens of thousands.
pub const FLOOR: f64 = 500.0;

/// Median views of a channel's other recent videos in the same format.
/// Videos younger than two days are left out while there are enough older ones.
pub fn baseline(videos: &[Video], skip: &str) -> Option<f64> {
    let others: Vec<&Video> = videos.iter().filter(|v| v.id != skip && v.views > 0.0).collect();
    let settled: Vec<f64> = others.iter().filter(|v| v.age() > 2 * DAY).map(|v| v.views).collect();
    let views = if settled.len() >= 3 { settled } else { others.iter().map(|v| v.views).collect() };
    (views.len() >= 3).then(|| quantile(&views, 0.5).max(FLOOR))
}

pub fn log_score(v: f64, per_decade: f64, offset: f64) -> f64 {
    (per_decade * v.max(1.0).log10() + offset).clamp(0.0, 100.0)
}

pub struct KeywordScore {
    pub demand: f64,
    pub competition: f64,
    pub overall: f64,
    pub views_per_day: f64,
    pub median_subs: f64,
    /// Ranking channels under 10K subscribers whose video beat their subscriber count.
    pub small_wins: usize,
}

/// Judges a keyword by the videos that rank for it: what they earn in views and who made them.
pub fn keyword(q: &str, results: &[(Video, Option<f64>)]) -> Option<KeywordScore> {
    let top = &results[..results.len().min(20)];
    if top.len() < 3 {
        return None;
    }
    let per_day: Vec<f64> = top.iter().map(|(v, _)| v.vph() * 24.0).collect();
    let subs: Vec<f64> = top.iter().filter_map(|(_, s)| *s).collect();
    let want: Vec<String> = words(q).iter().map(|w| stem(w)).collect();
    let share = |n: usize| n as f64 / top.len() as f64;
    let exact = share(
        top.iter()
            .filter(|(v, _)| {
                let have: Vec<String> = words(&v.title).iter().map(|w| stem(w)).collect();
                want.iter().all(|w| have.contains(w))
            })
            .count(),
    );
    let fresh = share(top.iter().filter(|(v, _)| v.age() < 90 * DAY).count());
    let views_per_day = quantile(&per_day, 0.5);
    let median_subs = quantile(&subs, 0.5);
    let demand = log_score(views_per_day, 20.0, 0.0);
    let competition = 0.45 * log_score(median_subs, 25.0, -62.5) + 35.0 * exact + 20.0 * fresh;
    Some(KeywordScore {
        demand,
        competition,
        overall: 0.55 * demand + 0.45 * (100.0 - competition),
        views_per_day,
        median_subs,
        small_wins: top
            .iter()
            .filter(|(v, s)| s.is_some_and(|s| s < 10_000.0 && v.views > s.max(500.0)))
            .count(),
    })
}

/// Rough creator earnings per 1,000 long-form views in the US, in dollars: low, middle, high.
const RPM: &[(&str, [f64; 3])] = &[
    ("finance", [6.0, 12.0, 22.0]),
    ("business", [5.0, 10.0, 18.0]),
    ("technology", [3.0, 6.0, 11.0]),
    ("education", [3.0, 6.0, 11.0]),
    ("howto", [2.5, 5.0, 9.0]),
    ("health", [2.5, 5.0, 9.0]),
    ("autos", [2.5, 5.0, 9.0]),
    ("travel", [2.0, 4.0, 8.0]),
    ("news", [2.0, 4.0, 8.0]),
    ("food", [2.0, 4.0, 7.5]),
    ("pets", [1.5, 3.0, 6.0]),
    ("sports", [1.5, 3.0, 6.0]),
    ("people", [1.5, 3.0, 6.0]),
    ("entertainment", [1.5, 3.0, 6.0]),
    ("comedy", [1.2, 2.5, 5.0]),
    ("film", [1.2, 2.5, 5.0]),
    ("gaming", [1.0, 2.5, 5.0]),
    ("music", [0.6, 1.5, 3.0]),
];

pub fn categories() -> Vec<&'static str> {
    RPM.iter().map(|(n, _)| *n).collect()
}

/// YouTube's numeric category to one of ours.
pub fn category_name(id: &str) -> &'static str {
    match id {
        "1" => "film",
        "2" => "autos",
        "10" => "music",
        "15" => "pets",
        "17" => "sports",
        "19" => "travel",
        "20" => "gaming",
        "22" => "people",
        "23" => "comedy",
        "25" => "news",
        "26" => "howto",
        "27" => "education",
        "28" => "technology",
        _ => "entertainment",
    }
}

pub fn category_id(name: &str) -> Option<&'static str> {
    ["1", "2", "10", "15", "17", "19", "20", "22", "23", "24", "25", "26", "27", "28"]
        .into_iter()
        .find(|id| category_name(id) == name)
}

fn country_factor(c: &str) -> f64 {
    match c.to_ascii_uppercase().as_str() {
        "" | "US" | "AU" | "CH" | "NO" => 1.0,
        "GB" | "CA" | "NZ" | "DE" | "DK" | "SE" | "NL" | "AT" | "IE" | "FI" | "BE" | "LU" => 0.8,
        "FR" | "JP" | "KR" | "SG" | "IL" | "AE" | "ES" | "IT" | "HK" => 0.55,
        "PL" | "CZ" | "PT" | "GR" | "SA" | "ZA" | "MX" | "BR" | "TW" | "RO" | "HU" => 0.3,
        _ => 0.2,
    }
}

pub fn earnings(views: f64, shorts_share: f64, category: &str, country: &str) -> [f64; 3] {
    let rpm = RPM.iter().find(|(n, _)| *n == category).map_or([1.5, 3.0, 6.0], |r| r.1);
    let short = [0.01, 0.04, 0.08];
    let f = country_factor(country);
    std::array::from_fn(|i| views / 1000.0 * f * ((1.0 - shorts_share) * rpm[i] + shorts_share * short[i]))
}

pub fn dollars(e: [f64; 3]) -> String {
    format!("${} to ${} (middle ${})", count(e[0]), count(e[2]), count(e[1]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::now;

    fn video(id: &str, views: f64, days: i64) -> Video {
        Video { id: id.into(), views, published: now() - days * DAY, ..Default::default() }
    }

    #[test]
    fn baseline_skips_itself_and_new_uploads() {
        let v = [
            video("hit", 9000.0, 5),
            video("a", 1000.0, 5),
            video("b", 2000.0, 9),
            video("c", 3000.0, 20),
            video("new", 1.0, 0),
        ];
        assert_eq!(baseline(&v, "hit"), Some(2000.0));
        assert_eq!(baseline(&v[..2], "hit"), None);
        let quiet: Vec<Video> = (0..4).map(|i| video(&i.to_string(), 60.0, 9)).collect();
        assert_eq!(baseline(&quiet, "hit"), Some(FLOOR));
    }

    #[test]
    fn small_channels_and_low_competition_score_better() {
        let set = |subs: f64| -> Vec<(Video, Option<f64>)> {
            (0..10).map(|i| (video(&i.to_string(), 50_000.0, 100), Some(subs))).collect()
        };
        let easy = keyword("x", &set(2_000.0)).unwrap();
        let hard = keyword("x", &set(5_000_000.0)).unwrap();
        assert!(easy.overall > hard.overall);
        assert_eq!(easy.small_wins, 10);
        assert!(keyword("x", &set(1.0)[..2]).is_none());
    }

    #[test]
    fn money() {
        let long = earnings(100_000.0, 0.0, "gaming", "US");
        assert_eq!(long[1], 250.0);
        assert!(earnings(100_000.0, 1.0, "gaming", "US")[1] < 5.0);
        assert_eq!(category_id("gaming"), Some("20"));
    }
}
