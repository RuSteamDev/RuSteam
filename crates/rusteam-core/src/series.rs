//! Grouping the library by series/franchise.
//!
//! Groups are derived first from Steam's own "franchise" information (the `appDetailsStore` association
//! data), and otherwise from the game title (e.g. "Grand Theft Auto V" + "Grand Theft Auto IV",
//! "Subnautica" + "Subnautica: Below Zero"). Collections are created in the user's Steam account (using
//! Steam's own collection mechanism); all of them start with `PREFIX`, so they can be removed in one go.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const PREFIX: &str = "Series: ";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Game {
    pub id: u32,
    /// Steam may report no display name; such a game is only matched by franchise.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub franchises: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Franchise,
    Title,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Group {
    pub name: String,
    pub source: Source,
    pub apps: Vec<u32>,
    pub titles: Vec<String>,
}

fn clean(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, '™' | '®' | '©'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_roman(word: &str) -> bool {
    !word.is_empty() && word.len() <= 5 && word.chars().all(|c| "IVXLC".contains(c))
}

fn is_number_like(word: &str) -> bool {
    word.chars().all(|c| c.is_ascii_digit()) || is_roman(word)
}

/// "Subnautica: Below Zero" → "Subnautica"; "Grand Theft Auto V" → "Grand Theft Auto";
/// "Borderlands 3 - Gold" → "Borderlands".
fn base_title(name: &str) -> String {
    let name = clean(name);
    let first = name
        .split([':', '–', '—'])
        .next()
        .unwrap_or("")
        .split(" - ")
        .next()
        .unwrap_or("");
    let mut words: Vec<&str> = first.split_whitespace().collect();
    while words.len() > 1 && words.last().is_some_and(|w| is_number_like(w)) {
        words.pop();
    }
    words.join(" ")
}

fn key_of(text: &str) -> String {
    text.to_lowercase()
}

/// Overly generic single-word titles (e.g. "The") cannot be a group key.
fn weak_key(base: &str) -> bool {
    let words = base.split_whitespace().count();
    words == 1 && base.chars().count() < 5
}

/// Finds groups with at least `min_apps` games. A game joins at most one group.
pub fn group(games: &[Game], min_apps: usize) -> Vec<Group> {
    let mut taken = vec![false; games.len()];
    let mut groups: Vec<Group> = Vec::new();

    // 1) Steam's franchise information.
    let mut by_franchise: BTreeMap<String, (String, Vec<usize>)> = BTreeMap::new();
    for (i, game) in games.iter().enumerate() {
        for franchise in &game.franchises {
            let franchise = clean(franchise);
            if franchise.is_empty() {
                continue;
            }
            let members = &mut by_franchise
                .entry(key_of(&franchise))
                .or_insert_with(|| (franchise.clone(), Vec::new()))
                .1;
            // A franchise listed twice for one game ("Portal" and "portal") counts once.
            if members.last() != Some(&i) {
                members.push(i);
            }
        }
    }
    let mut candidates: Vec<(String, Vec<usize>)> = by_franchise.into_values().collect();
    candidates.sort_by_key(|(_, members)| std::cmp::Reverse(members.len()));
    for (name, members) in candidates {
        let free: Vec<usize> = members.into_iter().filter(|i| !taken[*i]).collect();
        if free.len() >= min_apps {
            for i in &free {
                taken[*i] = true;
            }
            groups.push(make_group(games, &name, Source::Franchise, &free));
        }
    }

    // 2) From the title: same base name.
    let mut by_base: BTreeMap<String, (String, Vec<usize>)> = BTreeMap::new();
    for (i, game) in games.iter().enumerate().filter(|(i, _)| !taken[*i]) {
        let base = base_title(&game.name);
        if base.is_empty() || weak_key(&base) {
            continue;
        }
        by_base
            .entry(key_of(&base))
            .or_insert_with(|| (base.clone(), Vec::new()))
            .1
            .push(i);
    }
    for (_, (name, members)) in by_base {
        if members.len() >= min_apps {
            for i in &members {
                taken[*i] = true;
            }
            groups.push(make_group(games, &name, Source::Title, &members));
        }
    }

    // 3) The rest: shared first two+ words ("Age of History II" + "Age of Empires").
    let mut by_prefix: BTreeMap<String, (String, Vec<usize>)> = BTreeMap::new();
    for (i, game) in games.iter().enumerate().filter(|(i, _)| !taken[*i]) {
        let base = base_title(&game.name);
        let words: Vec<&str> = base.split_whitespace().collect();
        if words.len() >= 3 {
            let prefix = words[..2].join(" ");
            by_prefix
                .entry(key_of(&prefix))
                .or_insert_with(|| (prefix, Vec::new()))
                .1
                .push(i);
        }
    }
    for (_, (name, members)) in by_prefix {
        if members.len() >= min_apps.max(2) && !weak_prefix(&name) {
            for i in &members {
                taken[*i] = true;
            }
            groups.push(make_group(games, &name, Source::Title, &members));
        }
    }

    groups.sort_by_key(|g| key_of(&g.name));
    groups
}

/// Filters out meaningless prefixes such as "The Elder" or "Age of".
fn weak_prefix(prefix: &str) -> bool {
    const FILLER: &[&str] = &[
        "the", "a", "an", "of", "in", "on", "to", "and", "for", "with",
    ];
    let words: Vec<String> = prefix.split_whitespace().map(str::to_lowercase).collect();
    words.iter().any(|w| FILLER.contains(&w.as_str()))
}

fn make_group(games: &[Game], name: &str, source: Source, members: &[usize]) -> Group {
    let mut members = members.to_vec();
    members.sort_by_key(|i| key_of(&games[*i].name));
    Group {
        name: name.to_string(),
        source,
        apps: members.iter().map(|i| games[*i].id).collect(),
        titles: members.iter().map(|i| clean(&games[*i].name)).collect(),
    }
}

/// Collection name: fixed prefix + name (shortened to stay within Steam's limit).
pub fn collection_name(group_name: &str) -> String {
    let name: String = group_name.chars().take(60).collect();
    format!("{PREFIX}{name}")
}

/// Starts the scan in Steam's JS context and returns at once: Steam is asked about every game, which
/// takes minutes on a large library. A new scan gets its own state object, so an older one cannot
/// write into it.
const SCAN_START_JS: &str = "(() => { \
  const games = appStore.allApps.filter((a) => a.app_type === 1 && a.visible_in_game_list !== false); \
  const state = { done: 0, total: games.length }; \
  window.__rusteamSeries = state; \
  (async () => { \
    const out = []; \
    const batch = 8; \
    for (let i = 0; i < games.length; i += batch) { \
      if (window.__rusteamSeries !== state) return; \
      await Promise.all(games.slice(i, i + batch).map(async (a) => { \
        let franchises = []; \
        try { \
          await Promise.race([appDetailsStore.RequestAssociationData(a.appid), new Promise((r) => setTimeout(r, 4000))]); \
          const d = appDetailsStore.GetAppData(a.appid); \
          const f = d && d.associationData && d.associationData.rgFranchises; \
          if (Array.isArray(f)) franchises = f.map((x) => x.strName).filter(Boolean); \
        } catch (e) { franchises = []; } \
        out.push({ id: a.appid, name: a.display_name || '', franchises }); \
        state.done++; \
      })); \
    } \
    state.games = out; \
  })().catch((e) => { state.error = String(e); }); \
  return true; \
})()";

const SCAN_POLL_JS: &str = "window.__rusteamSeries ? JSON.stringify(window.__rusteamSeries) : null";

pub fn scan_start_script() -> &'static str {
    SCAN_START_JS
}

pub fn scan_poll_script() -> &'static str {
    SCAN_POLL_JS
}

#[derive(Debug, PartialEq, Eq)]
pub enum Scan {
    Running { done: usize, total: usize },
    Done(Vec<Game>),
}

/// Reads the poll result. No state means Steam reloaded its UI and the scan is gone.
pub fn parse_scan(raw: &serde_json::Value) -> Result<Scan, String> {
    #[derive(Deserialize)]
    struct State {
        done: usize,
        total: usize,
        games: Option<Vec<Game>>,
        error: Option<String>,
    }
    let text = raw.as_str().ok_or("series_lost")?;
    let state: State = serde_json::from_str(text).map_err(|error| {
        tracing::warn!(%error, "series scan returned unexpected data");
        "series_failed"
    })?;
    if let Some(error) = state.error {
        tracing::warn!(%error, "series scan failed");
        return Err("series_failed".to_string());
    }
    Ok(match state.games {
        Some(games) => Scan::Done(games),
        None => Scan::Running {
            done: state.done,
            total: state.total,
        },
    })
}

/// Saves the selected groups as Steam collections. Only collections in `owned` (made by RuSteam
/// earlier) are reused; a group whose name the user already uses is skipped. Returns the IDs.
pub fn apply_script(groups: &[(String, Vec<u32>)], owned: &[String]) -> String {
    let data: Vec<serde_json::Value> = groups
        .iter()
        .map(|(name, apps)| serde_json::json!({ "name": collection_name(name), "apps": apps }))
        .collect();
    format!(
        "(async () => {{ \
           const groups = {data}; \
           const owned = {owned}; \
           const made = []; \
           for (const g of groups) {{ \
             let c = collectionStore.userCollections.find((x) => x.displayName === g.name); \
             if (c && !owned.includes(c.id)) continue; \
             const ov = g.apps.map((id) => appStore.GetAppOverviewByAppID(id)).filter(Boolean); \
             if (!c) {{ c = collectionStore.NewUnsavedCollection(g.name, undefined, []); }} \
             c.AddApps(ov); \
             await c.Save(); \
             made.push(c.id); \
           }} \
           return made; \
         }})()",
        data = serde_json::Value::Array(data),
        owned = serde_json::json!(owned)
    )
}

/// Deletes the collections in `owned` and returns how many there were.
pub fn remove_script(owned: &[String]) -> String {
    format!(
        "(async () => {{ \
           const owned = {owned}; \
           const mine = collectionStore.userCollections.filter((c) => owned.includes(c.id)); \
           for (const c of mine) {{ await c.Delete(); }} \
           return mine.length; \
         }})()",
        owned = serde_json::json!(owned)
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: u32, name: &str, franchises: &[&str]) -> Game {
        Game {
            id,
            name: name.into(),
            franchises: franchises.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn base_titles_drop_subtitles_and_numbering() {
        assert_eq!(base_title("Subnautica: Below Zero"), "Subnautica");
        assert_eq!(
            base_title("Grand Theft Auto V Enhanced"),
            "Grand Theft Auto V Enhanced"
        );
        assert_eq!(base_title("Grand Theft Auto V"), "Grand Theft Auto");
        assert_eq!(base_title("Borderlands 3 - Gold Edition"), "Borderlands");
        assert_eq!(base_title("Age of History II"), "Age of History");
        assert_eq!(base_title("Portal™ 2"), "Portal");
        assert_eq!(base_title("2"), "2");
    }

    #[test]
    fn groups_by_franchise_first() {
        let games = vec![
            game(1, "Half-Life 2", &["Half-Life"]),
            game(2, "Black Mesa", &["Half-Life"]),
            game(3, "Portal", &["Portal"]),
        ];
        let groups = group(&games, 2);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].name, "Half-Life");
        assert_eq!(groups[0].source, Source::Franchise);
        assert_eq!(groups[0].apps, vec![2, 1]);
    }

    #[test]
    fn falls_back_to_title_matching() {
        let games = vec![
            game(1, "Subnautica", &[]),
            game(2, "Subnautica: Below Zero", &[]),
            game(3, "Stardew Valley", &[]),
            game(4, "Grand Theft Auto V", &[]),
            game(5, "Grand Theft Auto IV", &[]),
        ];
        let groups = group(&games, 2);
        let names: Vec<&str> = groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, vec!["Grand Theft Auto", "Subnautica"]);
        assert!(groups.iter().all(|g| g.source == Source::Title));
    }

    #[test]
    fn games_join_only_one_group_and_singletons_are_left_out() {
        let games = vec![
            game(1, "Alpha One", &["Alpha"]),
            game(2, "Alpha Two", &["Alpha", "Beta"]),
            game(3, "Beta Solo", &["Beta"]),
        ];
        let groups = group(&games, 2);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].apps.len(), 2);
        let total: usize = groups.iter().map(|g| g.apps.len()).sum();
        assert_eq!(total, 2);
    }

    #[test]
    fn short_or_generic_titles_do_not_form_groups() {
        let games = vec![
            game(1, "The Witness", &[]),
            game(2, "The Room", &[]),
            game(3, "Age of Empires", &[]),
            game(4, "Age of Wonders", &[]),
            game(5, "Go", &[]),
            game(6, "Go 2", &[]),
        ];
        assert!(group(&games, 2).is_empty());
    }

    #[test]
    fn shared_two_word_prefix_groups_remaining_games() {
        let games = vec![
            game(1, "Total War Rome II", &[]),
            game(2, "Total War Shogun 2", &[]),
            game(3, "Unrelated Game Name", &[]),
        ];
        let groups = group(&games, 2);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].name, "Total War");
    }

    #[test]
    fn a_franchise_repeated_for_one_game_does_not_make_a_group() {
        let games = vec![
            game(1, "Solo", &["Portal", "portal", " Portal "]),
            game(2, "Other", &[]),
        ];
        assert!(group(&games, 2).is_empty());
        let games = vec![
            game(1, "A", &["Portal", "PORTAL"]),
            game(2, "B", &["Portal"]),
        ];
        let groups = group(&games, 2);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].apps, vec![1, 2]);
    }

    #[test]
    fn games_without_a_name_are_tolerated() {
        let games: Vec<Game> = serde_json::from_str(
            r#"[{"id":1,"franchises":["X"]},{"id":2,"name":"B","franchises":["X"]}]"#,
        )
        .unwrap();
        let groups = group(&games, 2);
        assert_eq!(groups[0].apps.len(), 2);
    }

    #[test]
    fn scan_state_is_parsed() {
        let running = serde_json::json!(r#"{"done":8,"total":20}"#);
        assert_eq!(
            parse_scan(&running),
            Ok(Scan::Running { done: 8, total: 20 })
        );
        let done = serde_json::json!(r#"{"done":1,"total":1,"games":[{"id":1,"name":"A"}]}"#);
        assert!(matches!(parse_scan(&done), Ok(Scan::Done(g)) if g.len() == 1));
        let failed = serde_json::json!(r#"{"done":0,"total":1,"error":"boom"}"#);
        assert_eq!(parse_scan(&failed), Err("series_failed".to_string()));
        assert_eq!(
            parse_scan(&serde_json::Value::Null),
            Err("series_lost".to_string())
        );
    }

    #[test]
    fn a_replaced_scan_stops_and_unnamed_games_do_not_break_it() {
        let script = scan_start_script();
        assert!(script.contains("if (window.__rusteamSeries !== state) return;"));
        assert!(script.contains("name: a.display_name || ''"));
    }

    #[test]
    fn scripts_embed_names_safely() {
        let script = apply_script(&[("Ev\"il'; alert(1);//".to_string(), vec![1, 2])], &[]);
        assert!(script.contains(r#""Series: Ev\"il'; alert(1);//""#));
        assert!(script.contains("!owned.includes(c.id)) continue"));
        // Removal goes by the recorded IDs, never by the name prefix.
        let remove = remove_script(&["uc-1".to_string()]);
        assert!(remove.contains(r#"["uc-1"]"#) && !remove.contains(PREFIX));
        assert_eq!(
            collection_name(&"x".repeat(100)).chars().count(),
            PREFIX.len() + 60
        );
    }
}
