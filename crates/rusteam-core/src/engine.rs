//! Which engine a game folder was built with, to offer only launch options that engine understands.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Source,
    Unity,
    Unreal,
}

impl Engine {
    /// From an engine name such as PCGamingWiki's Source 2 or Unreal Engine 4.
    pub fn from_name(name: &str) -> Option<Engine> {
        [Engine::Source, Engine::Unity, Engine::Unreal]
            .into_iter()
            .find(|engine| name.starts_with(engine.name()))
    }

    pub fn name(self) -> &'static str {
        match self {
            Engine::Source => "Source",
            Engine::Unity => "Unity",
            Engine::Unreal => "Unreal",
        }
    }
}

/// Single tokens only: `steam_settings::with_flag` splits the options on spaces.
pub fn launch_flags(engine: Option<Engine>) -> &'static [&'static str] {
    match engine {
        Some(Engine::Source) => &[
            "-novid",
            "-console",
            "-windowed",
            "-noborder",
            "-fullscreen",
            "-nojoy",
        ],
        Some(Engine::Unity) => &[
            "-popupwindow",
            "-force-d3d11",
            "-force-d3d12",
            "-force-vulkan",
        ],
        Some(Engine::Unreal) => &["-windowed", "-fullscreen", "-dx11", "-dx12", "-nosplash"],
        None => &["-windowed", "-fullscreen"],
    }
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        },
    )
}

/// Looks at most two folders deep.
pub fn detect(dir: &Path) -> Option<Engine> {
    let top = subdirs(dir);
    let unity_data = |d: &PathBuf| {
        d.to_string_lossy().ends_with("_Data")
            && (d.join("Managed").is_dir() || d.join("globalgamemanagers").is_file())
    };
    if dir.join("UnityPlayer.dll").is_file() || top.iter().any(unity_data) {
        return Some(Engine::Unity);
    }
    if dir.join("Engine").join("Binaries").is_dir() {
        return Some(Engine::Unreal);
    }
    let source = top.iter().any(|d| d.join("gameinfo.txt").is_file())
        || subdirs(&dir.join("game"))
            .iter()
            .any(|d| d.join("gameinfo.gi").is_file());
    source.then_some(Engine::Source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engines_are_told_apart_by_their_files() {
        let engine = |file: &str| {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
            detect(dir.path())
        };
        assert_eq!(engine("UnityPlayer.dll"), Some(Engine::Unity));
        assert_eq!(engine("Game_Data/globalgamemanagers"), Some(Engine::Unity));
        assert_eq!(engine("Engine/Binaries/x"), Some(Engine::Unreal));
        assert_eq!(engine("csgo/gameinfo.txt"), Some(Engine::Source));
        assert_eq!(engine("game/csgo/gameinfo.gi"), Some(Engine::Source));
        assert_eq!(engine("game.exe"), None);
        assert_eq!(Engine::from_name("Source 2"), Some(Engine::Source));
        assert_eq!(Engine::from_name("Unreal Engine 3"), Some(Engine::Unreal));
        assert_eq!(Engine::from_name("RAGE"), None);
    }
}
