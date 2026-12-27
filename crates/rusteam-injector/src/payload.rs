//! Everything that gets applied to Steam pages, and the scripts generated for it.
//!
//! Only the fixed behaviors defined here exist; free-form JS from the config is
//! never executed. CSS content is embedded as a JSON string.

use serde::{Deserialize, Serialize};

use crate::error::CdpError;
use crate::style::{apply_function, remove_function};

/// Transform for one color role (surface or accent). Values are in HSL space; fields left unset stay unchanged.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PaletteRole {
    /// New hue, 0–360.
    pub hue: Option<f64>,
    /// New saturation, 0–1 (0 = neutral gray).
    pub sat: Option<f64>,
    /// Lightness multiplier (0–3).
    pub light_scale: Option<f64>,
    /// Constant added to lightness (−0.5 to 0.5).
    pub light_offset: Option<f64>,
    /// For the surface role: colors lighter than this don't count as "surface" (0–1, default 0.42).
    pub max_light: Option<f64>,
}

/// Color palette theme: colors in Steam's stylesheets are transformed at runtime according to these roles.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Palette {
    /// Dark, unsaturated surfaces (backgrounds, panels).
    pub surface: Option<PaletteRole>,
    /// Steam-blue accent (buttons, selected items).
    pub accent: Option<PaletteRole>,
}

impl PaletteRole {
    fn validate(&self) -> Result<(), &'static str> {
        fn within(v: Option<f64>, lo: f64, hi: f64) -> bool {
            v.is_none_or(|x| x.is_finite() && (lo..=hi).contains(&x))
        }
        if !within(self.hue, 0.0, 360.0) {
            return Err("hue must be between 0 and 360");
        }
        if !within(self.sat, 0.0, 1.0) {
            return Err("sat must be between 0 and 1");
        }
        if !within(self.light_scale, 0.0, 3.0) {
            return Err("light_scale must be between 0 and 3");
        }
        if !within(self.light_offset, -0.5, 0.5) {
            return Err("light_offset must be between -0.5 and 0.5");
        }
        if !within(self.max_light, 0.0, 1.0) {
            return Err("max_light must be between 0 and 1");
        }
        Ok(())
    }
}

impl Palette {
    pub fn is_empty(&self) -> bool {
        self.surface.is_none() && self.accent.is_none()
    }

    /// Validates numeric ranges (only sane numbers get embedded into the script).
    pub fn validate(&self) -> Result<(), &'static str> {
        if let Some(role) = &self.surface {
            role.validate()?;
        }
        if let Some(role) = &self.accent {
            role.validate()?;
        }
        Ok(())
    }
}

/// Which Steam window a script is generated for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowRole {
    /// The main window: gets the settings panel and the bridge.
    Main,
    /// The top-left "Steam" menu popup: gets the RuSteam menu entry.
    SteamMenu,
    Other,
}

/// Content to apply to Steam pages.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Payload {
    /// CSS to add to the page as a `<style>` element. If empty, no style is added.
    pub css: String,
    /// Pauses videos that start without user interaction.
    pub block_video: bool,
    /// Mounts the RuSteam UI (panel + entry in Steam's top-left menu).
    pub ui: bool,
    /// Color palette theme (remaps colors at runtime).
    pub palette: Option<Palette>,
}

impl Payload {
    pub fn is_empty(&self) -> bool {
        self.css.is_empty() && !self.block_video && !self.ui && self.palette.is_none()
    }
}

/// Blocks autoplaying videos.
///
/// - Removes the `autoplay` attribute from videos that have it and pauses them.
/// - Pauses the video on every `play` event that starts without user interaction
///   (`navigator.userActivation.isActive`); it stays out of the way when the user presses play.
/// - Reversible: `window.__rusteam.videoBlock.stop()` removes the observers.
///   (Videos that were already paused are not restarted automatically.)
const VIDEO_BLOCK_START: &str = "(() => { \
  const W = (window.__rusteam = window.__rusteam || {}); \
  if (W.videoBlock) return; \
  const quiet = (v) => { \
    try { v.autoplay = false; v.removeAttribute('autoplay'); if (!v.paused) v.pause(); } \
    catch (_) {} \
  }; \
  const scan = (root) => { \
    if (root.querySelectorAll) root.querySelectorAll('video').forEach((v) => { \
      if (v.autoplay || v.hasAttribute('autoplay')) quiet(v); \
    }); \
  }; \
  const onPlay = (e) => { \
    const v = e.target; \
    const active = navigator.userActivation && navigator.userActivation.isActive; \
    if (v instanceof HTMLVideoElement && !active) quiet(v); \
  }; \
  const obs = new MutationObserver((muts) => { \
    for (const m of muts) { \
      if (m.type === 'attributes') { if (m.target instanceof HTMLVideoElement) quiet(m.target); continue; } \
      for (const n of m.addedNodes) { \
        if (n instanceof HTMLVideoElement) { if (n.autoplay) quiet(n); } \
        else if (n.nodeType === 1) scan(n); \
      } \
    } \
  }); \
  obs.observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ['autoplay'] }); \
  document.addEventListener('play', onPlay, true); \
  scan(document); \
  W.videoBlock = { stop() { \
    obs.disconnect(); document.removeEventListener('play', onPlay, true); delete W.videoBlock; \
  } }; \
})()";

/// In-Steam RuSteam UI (panel). Bridge: `window.rusteamBridge` (CDP binding).
const UI_MOUNT: &str = include_str!("../assets/ui.js");

/// RuSteam entry in Steam's top-left menu popup; it asks the panel to toggle over a `BroadcastChannel`.
const UI_MENU: &str = include_str!("../assets/ui_menu.js");

const MENU_DESTROY: &str = "(() => { \
  const m = window.__rusteamMenu; \
  if (m && m.destroy) m.destroy(); \
})()";

/// Game page tools; substituted for the `/*__GAME_TOOLS__*/` marker in `ui.js`.
const UI_GAME: &str = include_str!("../assets/ui_game.js");

const GAME_TOOLS_MARKER: &str = "/*__GAME_TOOLS__*/";

/// Interface translations (6 languages); inserted at the `/*__I18N__*/` marker of `ui.js`.
const UI_I18N: &str = include_str!("../assets/i18n.js");

const I18N_MARKER: &str = "/*__I18N__*/";

const UI_DESTROY: &str = "(() => { \
  const u = window.__rusteamUi; \
  if (u && u.destroy) u.destroy(); \
})()";

/// Palette engine (see `assets/palette.js`).
const PALETTE_ENGINE: &str = include_str!("../assets/palette.js");

const PALETTE_REVERT: &str = "(() => { \
  const p = window.__rusteamPalette; \
  if (p && p.revert) p.revert(); \
})()";

/// JS fragment that applies (or removes) the palette theme.
fn palette_part(payload: &Payload) -> Result<String, CdpError> {
    let Some(palette) = payload.palette.as_ref().filter(|p| !p.is_empty()) else {
        return Ok(PALETTE_REVERT.to_string());
    };
    // A JSON object containing only validated numbers; it cannot escape into code.
    let json = serde_json::to_string(palette)?;
    Ok(format!(
        "{PALETTE_ENGINE}; window.__rusteamPalette.apply({json})"
    ))
}

const VIDEO_BLOCK_STOP: &str = "(() => { \
  const W = window.__rusteam; \
  if (W && W.videoBlock) W.videoBlock.stop(); \
})()";

/// Immediate application: an expression run right away in the open page.
pub fn apply_source(payload: &Payload, role: WindowRole) -> Result<String, CdpError> {
    let style = if payload.css.is_empty() {
        remove_function()
    } else {
        apply_function(&payload.css)?
    };
    let video = if payload.block_video {
        VIDEO_BLOCK_START
    } else {
        VIDEO_BLOCK_STOP
    };
    let ui = ui_part(payload, role);
    let palette = palette_part(payload)?;
    Ok(format!(
        "(() => {{ ({style})(); {video}; {ui}; {palette}; return true; }})()"
    ))
}

/// Script registered to run in every new document. If the document root doesn't exist
/// yet, the style waits until it does.
pub fn persistent_source(payload: &Payload, role: WindowRole) -> Result<String, CdpError> {
    let style = if payload.css.is_empty() {
        remove_function()
    } else {
        apply_function(&payload.css)?
    };
    let video = if payload.block_video {
        VIDEO_BLOCK_START
    } else {
        VIDEO_BLOCK_STOP
    };
    let ui = ui_part(payload, role);
    let palette = palette_part(payload)?;
    Ok(format!(
        "(() => {{ \
           const applyStyle = {style}; \
           if (document.documentElement) {{ applyStyle(); }} \
           else {{ \
             new MutationObserver((_, o) => {{ \
               if (document.documentElement) {{ o.disconnect(); applyStyle(); }} \
             }}).observe(document, {{ childList: true }}); \
           }} \
           {video}; \
           {ui}; \
           {palette}; \
         }})()"
    ))
}

/// UI script, with the version marker substituted. If the same version is already mounted,
/// the script does nothing (so the panel doesn't close when a setting changes).
fn ui_mount_source() -> &'static str {
    static SOURCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SOURCE.get_or_init(|| {
        UI_MOUNT
            .replace(I18N_MARKER, UI_I18N)
            .replace(GAME_TOOLS_MARKER, UI_GAME)
            .replace(
                "__UI_VERSION__",
                &format!(
                    "{}-{}",
                    env!("CARGO_PKG_VERSION"),
                    UI_MOUNT.len() + UI_GAME.len() + UI_I18N.len()
                ),
            )
    })
}

fn ui_part(payload: &Payload, role: WindowRole) -> &'static str {
    match (payload.ui, role) {
        (true, WindowRole::Main) => ui_mount_source(),
        (true, WindowRole::SteamMenu) => UI_MENU,
        (_, WindowRole::SteamMenu) => MENU_DESTROY,
        _ => UI_DESTROY,
    }
}

/// Expression that undoes everything RuSteam added.
pub fn remove_source() -> String {
    format!(
        "(() => {{ ({})(); {VIDEO_BLOCK_STOP}; {UI_DESTROY}; {MENU_DESTROY}; {PALETTE_REVERT}; return true; }})()",
        remove_function()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{MAX_CSS_BYTES, STYLE_ID};

    fn payload(css: &str, block_video: bool) -> Payload {
        Payload {
            css: css.to_string(),
            block_video,
            ..Payload::default()
        }
    }

    #[test]
    fn empty_payload_is_detected() {
        assert!(Payload::default().is_empty());
        assert!(!payload("a{}", false).is_empty());
        assert!(!payload("", true).is_empty());
    }

    #[test]
    fn video_block_is_included_only_when_requested() {
        let on = apply_source(&payload("a{}", true), WindowRole::Other).unwrap();
        assert!(on.contains("videoBlock = {"));
        let off = apply_source(&payload("a{}", false), WindowRole::Other).unwrap();
        assert!(!off.contains("videoBlock = {"));
        assert!(
            off.contains("videoBlock.stop()"),
            "when disabled, the previous blocker is removed"
        );

        let on = persistent_source(&payload("", true), WindowRole::Other).unwrap();
        assert!(on.contains("videoBlock = {"));
    }

    #[test]
    fn empty_css_removes_the_style_instead_of_adding_an_empty_one() {
        for src in [
            apply_source(&payload("", true), WindowRole::Other).unwrap(),
            persistent_source(&payload("", true), WindowRole::Other).unwrap(),
        ] {
            assert!(src.contains(STYLE_ID));
            assert!(!src.contains("createElement"));
        }
    }

    #[test]
    fn css_is_embedded_as_escaped_json_string() {
        let evil = "a{} '); alert(1); (' \" \\ \n </style>";
        let literal = serde_json::to_string(evil).unwrap();
        for src in [
            apply_source(&payload(evil, true), WindowRole::Other).unwrap(),
            persistent_source(&payload(evil, true), WindowRole::Other).unwrap(),
        ] {
            assert!(src.contains(&literal));
        }
    }

    #[test]
    fn oversized_css_is_rejected() {
        let big = payload(&"a".repeat(MAX_CSS_BYTES + 1), false);
        assert!(matches!(
            apply_source(&big, WindowRole::Other),
            Err(CdpError::CssTooLarge { .. })
        ));
        assert!(matches!(
            persistent_source(&big, WindowRole::Other),
            Err(CdpError::CssTooLarge { .. })
        ));
    }

    #[test]
    fn ui_is_mounted_only_in_the_main_window_and_only_when_enabled() {
        let on = Payload {
            ui: true,
            ..Payload::default()
        };
        let main = apply_source(&on, WindowRole::Main).unwrap();
        assert!(
            main.contains("__rusteamUi = {"),
            "must be mounted in the main window"
        );
        let other = apply_source(&on, WindowRole::Other).unwrap();
        assert!(
            !other.contains("__rusteamUi = {"),
            "must not be mounted in other windows"
        );
        assert!(other.contains("u.destroy()"));
        assert!(!other.contains("__rusteamMenu = {"));

        let menu = apply_source(&on, WindowRole::SteamMenu).unwrap();
        assert!(menu.contains("__rusteamMenu = {"));
        assert!(!menu.contains("__rusteamUi = {"));
        let menu_off = apply_source(&Payload::default(), WindowRole::SteamMenu).unwrap();
        assert!(!menu_off.contains("__rusteamMenu = {"));
        assert!(menu_off.contains("m.destroy()"), "disabled: entry removed");
        assert!(remove_source().contains("m.destroy()"));

        let off = Payload::default();
        assert!(!apply_source(&off, WindowRole::Main)
            .unwrap()
            .contains("__rusteamUi = {"));
        assert!(!persistent_source(&off, WindowRole::Main)
            .unwrap()
            .contains("__rusteamUi = {"));
        assert!(persistent_source(&on, WindowRole::Main)
            .unwrap()
            .contains("__rusteamUi = {"));
    }

    #[test]
    fn there_is_no_floating_game_tools_button() {
        assert!(!UI_GAME.contains("rusteam-gamebtn"));
        assert!(!UI_MOUNT.contains("rusteam-gamebtn"));
    }

    #[test]
    fn the_steam_menu_can_be_used_with_the_keyboard() {
        for part in ["keydown", "ArrowDown", "ArrowUp", "Enter", "tabindex"] {
            assert!(UI_MENU.contains(part), "{part} missing");
        }
    }

    #[test]
    fn ui_script_is_safe_to_embed_inline() {
        // The script must be embeddable on a single line: end-of-line comments (double slash) are not allowed.
        for (n, line) in UI_MOUNT.lines().enumerate() {
            assert!(
                !line.trim_start().starts_with("//"),
                "ui.js line {}: line comments are forbidden",
                n + 1
            );
        }
        for (n, line) in UI_GAME.lines().enumerate() {
            assert!(
                !line.trim_start().starts_with("//"),
                "ui_game.js line {}: line comments are forbidden",
                n + 1
            );
        }
        assert!(!UI_GAME.contains("innerHTML"));
        for (n, line) in UI_I18N.lines().enumerate() {
            assert!(
                !line.trim_start().starts_with("//"),
                "i18n.js line {}: line comments are not allowed",
                n + 1
            );
        }
        for (n, line) in UI_MENU.lines().enumerate() {
            assert!(
                !line.trim_start().starts_with("//"),
                "ui_menu.js line {}: line comments are forbidden",
                n + 1
            );
        }
        for key in [
            "onb_text:",
            "onb_open:",
            "onb_ok:",
            "nav_general:",
            "nav_themes:",
            "nav_perf:",
            "nav_library:",
            "card_shortcuts:",
            "sc_note:",
            "toast_on:",
            "card_feedback:",
            "fb_desc:",
            "diag_copy:",
            "diag_copied:",
            "diag_failed:",
            "card_updates:",
            "upd_title:",
            "upd_text:",
            "upd_update:",
            "card_interface:",
            "if_default:",
            "if_highend:",
        ] {
            assert_eq!(
                UI_I18N.matches(key).count(),
                6,
                "{key} must exist in all 6 languages"
            );
        }
        let err_keys: Vec<&str> = UI_I18N
            .lines()
            .filter_map(|l| l.trim_start().split(':').next())
            .filter(|k| k.starts_with("err_"))
            .collect();
        assert!(err_keys.len() >= 12 * 6);
        for key in &err_keys {
            assert_eq!(
                err_keys.iter().filter(|k| *k == key).count(),
                6,
                "{key} must exist in all 6 languages"
            );
        }
        assert!(UI_MENU.trim_end().ends_with("})()"));
        assert!(!UI_MENU.contains("innerHTML"));
        assert!(UI_MOUNT.contains(I18N_MARKER));
        assert!(!ui_mount_source().contains(I18N_MARKER));
        assert!(UI_MOUNT.contains(GAME_TOOLS_MARKER));
        assert!(!ui_mount_source().contains(GAME_TOOLS_MARKER));
        assert!(UI_MOUNT.trim_end().ends_with("})()"));
        assert!(UI_MOUNT.contains("rusteamBridge"));
        assert!(UI_MOUNT.contains("__UI_VERSION__"));
        assert!(!ui_mount_source().contains("__UI_VERSION__"));
        // Dynamic content must not be inserted via innerHTML.
        assert!(!UI_MOUNT.contains("innerHTML"));
        // The panel lives in a popup window with its own DOM classes, so `instanceof` checks fail silently.
        assert!(!UI_MOUNT.contains("instanceof"));
    }

    /// The inserted files share `ui.js`'s closure: a name declared twice is a SyntaxError and no UI loads.
    #[test]
    fn assembled_ui_declares_each_top_level_name_once() {
        let mut seen = std::collections::HashSet::new();
        for line in ui_mount_source().lines() {
            let Some(rest) = ["  const ", "  let ", "  function ", "  async function "]
                .iter()
                .find_map(|prefix| line.strip_prefix(prefix))
            else {
                continue;
            };
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                .collect();
            assert!(
                name.is_empty() || seen.insert(name.clone()),
                "`{name}` is declared twice"
            );
        }
    }

    fn sample_palette() -> Palette {
        Palette {
            surface: Some(PaletteRole {
                hue: Some(265.0),
                sat: Some(0.3),
                ..PaletteRole::default()
            }),
            accent: None,
        }
    }

    #[test]
    fn palette_engine_is_included_only_when_a_palette_is_set() {
        let with = Payload {
            palette: Some(sample_palette()),
            ..Payload::default()
        };
        for src in [
            apply_source(&with, WindowRole::Other).unwrap(),
            persistent_source(&with, WindowRole::Main).unwrap(),
        ] {
            assert!(
                src.contains("__rusteamPalette = {"),
                "engine must be embedded"
            );
            assert!(src.contains("__rusteamPalette.apply({\"surface\":{\"hue\":265.0"));
        }
        let without = Payload::default();
        let src = apply_source(&without, WindowRole::Other).unwrap();
        assert!(!src.contains("__rusteamPalette = {"));
        assert!(
            src.contains("p.revert()"),
            "with no palette, the previous palette is reverted"
        );
        assert!(remove_source().contains("p.revert()"));
        assert!(without.is_empty() && !with.is_empty());
    }

    #[test]
    fn palette_validation_rejects_out_of_range_values() {
        let bad = |role: PaletteRole| {
            Palette {
                surface: Some(role),
                accent: None,
            }
            .validate()
        };
        assert!(bad(PaletteRole::default()).is_ok());
        for role in [
            PaletteRole {
                hue: Some(400.0),
                ..Default::default()
            },
            PaletteRole {
                hue: Some(-1.0),
                ..Default::default()
            },
            PaletteRole {
                sat: Some(1.5),
                ..Default::default()
            },
            PaletteRole {
                light_scale: Some(9.0),
                ..Default::default()
            },
            PaletteRole {
                light_offset: Some(0.9),
                ..Default::default()
            },
            PaletteRole {
                max_light: Some(2.0),
                ..Default::default()
            },
            PaletteRole {
                hue: Some(f64::NAN),
                ..Default::default()
            },
        ] {
            assert!(bad(role).is_err());
        }
    }

    #[test]
    fn palette_script_is_safe_to_embed_inline() {
        for (n, line) in PALETTE_ENGINE.lines().enumerate() {
            assert!(
                !line.trim_start().starts_with("//"),
                "palette.js line {}: line comments are forbidden",
                n + 1
            );
        }
        assert!(PALETTE_ENGINE.trim_end().ends_with("})()"));
        assert!(!PALETTE_ENGINE.contains("innerHTML"));
    }

    #[test]
    fn remove_source_undoes_both_features() {
        let src = remove_source();
        assert!(src.contains(STYLE_ID));
        assert!(src.contains("videoBlock.stop()"));
    }

    #[test]
    fn scripts_have_balanced_brackets() {
        // A rough check to catch syntax errors before seeing them in a real browser.
        for src in [
            apply_source(&payload("a{}", true), WindowRole::Other).unwrap(),
            persistent_source(&payload("a{}", true), WindowRole::Other).unwrap(),
            remove_source(),
        ] {
            for (open, close) in [('(', ')'), ('{', '}'), ('[', ']')] {
                let o = src.matches(open).count();
                let c = src.matches(close).count();
                // `{}` inside the CSS stays balanced because it's within a string.
                assert_eq!(o, c, "{open}{close} unbalanced: {src}");
            }
        }
    }
}
