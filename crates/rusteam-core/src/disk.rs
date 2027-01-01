//! Installed games and their size on disk, read from Steam's app manifests. Read-only.

use serde::Serialize;

use crate::anticheat::{library_roots, vdf_values};
use crate::steam::SteamInstall;

/// Steamworks Common Redistributables: a manifest of its own, but not a game.
const NOT_GAMES: [u32; 1] = [228_980];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstalledGame {
    pub app_id: u32,
    pub name: String,
    /// Bytes, as recorded by Steam.
    pub size: u64,
    /// Unix seconds; 0 means never.
    pub last_played: u64,
}

/// Every installed game in all library folders, largest first.
pub fn installed_games(steam: &SteamInstall) -> Vec<InstalledGame> {
    let mut games: Vec<InstalledGame> = library_roots(steam)
        .iter()
        .filter_map(|root| std::fs::read_dir(root.join("steamapps")).ok())
        .flat_map(|read| read.flatten())
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.starts_with("appmanifest_") && name.ends_with(".acf")
        })
        .filter_map(|entry| parse(&std::fs::read_to_string(entry.path()).ok()?))
        .filter(|game| !NOT_GAMES.contains(&game.app_id))
        .collect();
    // A stale manifest can be left in a second library: keep one entry per game.
    games.sort_by_key(|game| (game.app_id, std::cmp::Reverse(game.size)));
    games.dedup_by_key(|game| game.app_id);
    games.sort_by_key(|game| std::cmp::Reverse(game.size));
    games
}

fn parse(manifest: &str) -> Option<InstalledGame> {
    let first = |key| vdf_values(manifest, key).into_iter().next();
    let number = |key| first(key).and_then(|v| v.parse().ok()).unwrap_or(0);
    Some(InstalledGame {
        app_id: first("appid")?.parse().ok()?,
        name: first("name")?,
        size: number("SizeOnDisk"),
        last_played: number("LastPlayed"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::testing::fake_steam;

    fn manifest(app_id: u32, name: &str, size: u64) -> String {
        format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"SizeOnDisk\"\t\t\"{size}\"\n}}\n"
        )
    }

    #[test]
    fn lists_manifests_and_skips_broken_ones() {
        let (_tmp, steam, _) = fake_steam();
        let apps = steam.root().join("steamapps");
        std::fs::create_dir_all(&apps).unwrap();
        for (file, text) in [
            ("appmanifest_10.acf", manifest(10, "Small", 5)),
            ("appmanifest_20.acf", manifest(20, r#"The \"Big\""#, 500)),
            (
                "appmanifest_228980.acf",
                manifest(228_980, "Redistributables", 9),
            ),
            ("appmanifest_30.acf", "not a manifest".to_string()),
        ] {
            std::fs::write(apps.join(file), text).unwrap();
        }
        let games = installed_games(&steam);
        let ids: Vec<u32> = games.iter().map(|g| g.app_id).collect();
        assert_eq!(ids, [20, 10]);
        assert_eq!(games[0].name, "The \"Big\"");
        assert_eq!(games[0].last_played, 0);
    }
}
