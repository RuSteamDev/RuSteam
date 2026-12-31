//! HowLongToBeat times. The site has no public API, so every failure just means "no times".

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::write_atomic;
use crate::net;

const BASE: &str = "https://howlongtobeat.com";
const MAX_BYTES: u64 = 1024 * 1024;
const CACHE_SECS: u64 = 30 * 24 * 3600;

/// Hours; `None` when nobody has submitted that time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Times {
    pub main: Option<f64>,
    pub extra: Option<f64>,
    pub complete: Option<f64>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    at: u64,
    times: Option<Times>,
}

fn words(text: &str) -> Vec<String> {
    text.replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Only an exact name or alias counts: times of a different game would be worse than none.
fn pick(results: &Value, name: &str) -> Option<Times> {
    let wanted = words(name);
    let game = results.get("data")?.as_array()?.iter().find(|game| {
        let text = |key: &str| game.get(key).and_then(Value::as_str).unwrap_or("");
        words(text("game_name")) == wanted
            || text("game_alias").split(", ").any(|a| words(a) == wanted)
    })?;
    let hours = |key: &str| {
        let secs = game.get(key).and_then(Value::as_f64)?;
        (secs > 0.0).then(|| (secs / 360.0).round() / 10.0)
    };
    let times = Times {
        main: hours("comp_main"),
        extra: hours("comp_plus"),
        complete: hours("comp_100"),
    };
    [times.main, times.extra, times.complete]
        .iter()
        .any(Option::is_some)
        .then_some(times)
}

fn read_json(response: ureq::Response) -> Option<Value> {
    serde_json::from_reader(response.into_reader().take(MAX_BYTES)).ok()
}

fn search(name: &str, now: u64) -> Option<Value> {
    let agent = net::agent();
    let init = read_json(
        agent
            .get(&format!("{BASE}/api/search/site/init?t={now}"))
            .set("Referer", BASE)
            .call()
            .ok()?,
    )?;
    let mut body = json!({
        "searchType": "games", "searchTerms": words(name), "searchPage": 1, "size": 10,
        "searchOptions": {
            "games": { "userId": 0, "platform": "", "sortCategory": "popular", "rangeCategory": "main",
                "rangeTime": { "min": null, "max": null },
                "gameplay": { "perspective": "", "flow": "", "genre": "", "difficulty": "" },
                "rangeYear": { "min": "", "max": "" }, "modifier": "" },
            "users": { "sortCategory": "postcount" }, "lists": { "sortCategory": "follows" },
            "filter": "", "sort": 0, "randomizer": 0 },
        "useCache": true
    });
    let mut request = agent
        .post(&format!("{BASE}/api/search/site"))
        .set("Referer", BASE)
        .set("Origin", BASE)
        .set("Content-Type", "application/json")
        .set("x-auth-token", init.get("token")?.as_str()?);
    let text = |key: &str| init.get(key).and_then(Value::as_str);
    if let (Some(key), Some(value)) = (text("hpKey"), text("hpVal")) {
        body[key] = Value::from(value);
        request = request.set("x-hp-key", key).set("x-hp-val", value);
    }
    let response = request.send_string(&body.to_string()).ok()?;
    let results = read_json(response)?;
    results.get("data").is_some().then_some(results)
}

/// Blocking. Answers (also "not found") are cached in `cache`; failures are not.
pub fn lookup(name: &str, cache: &Path) -> Option<Times> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let key = words(name).join(" ");
    if key.is_empty() {
        return None;
    }
    let mut entries: BTreeMap<String, Entry> = std::fs::read(cache)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    if let Some(entry) = entries.get(&key) {
        if now.saturating_sub(entry.at) < CACHE_SECS {
            return entry.times.clone();
        }
    }
    let times = pick(&search(name, now)?, name);
    entries.insert(
        key,
        Entry {
            at: now,
            times: times.clone(),
        },
    );
    if let Ok(text) = serde_json::to_string(&entries) {
        if let Err(error) = write_atomic(cache, &text) {
            tracing::warn!(%error, "could not save the HowLongToBeat cache");
        }
    }
    times
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_exact_name_or_alias_matches() {
        let results = json!({ "data": [
            { "game_name": "Hollow Knight: Silksong", "game_alias": "", "comp_main": 3600 },
            { "game_name": "Hollow Knight", "game_alias": "Hollow Knight: Voidheart Edition",
              "comp_main": 97137, "comp_plus": 149950, "comp_100": 0 },
        ]});
        let times = pick(&results, "Hollow Knight™").unwrap();
        assert_eq!(times.main, Some(27.0));
        assert_eq!(times.extra, Some(41.7));
        assert_eq!(times.complete, None);
        assert!(pick(&results, "Hollow Knight - Voidheart Edition").is_some());
        assert!(pick(&results, "Hollow").is_none());
        let empty = json!({ "data": [{ "game_name": "New Game", "comp_main": 0 }] });
        assert!(pick(&empty, "New Game").is_none());
    }
}
