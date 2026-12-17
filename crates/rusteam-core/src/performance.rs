//! Translates performance options (Potato Mode etc.) into the content applied to Steam.
//!
//! Each option is separate and independent. `potato_mode` is a bundle that turns them all on with one switch:
//!
//! | Option                   | Effect                                                                |
//! | :----------------------- | :-------------------------------------------------------------------- |
//! | `disable_animations`     | Shortens CSS animations and transitions to nothing (zero duration)    |
//! | `block_background_video` | Stops videos that start without user interaction                      |
//! | `potato_mode`            | Both of the above + disables blur (`backdrop-filter`) and shadows     |
//! | `sleep_mode`             | Limits the Steam UI's memory while a game is running (see `sleep`)    |

use rusteam_injector::payload::Payload;

use crate::config::PerformanceConfig;
use crate::theme::ThemeContent;

/// Disables animations and transitions.
///
/// Instead of `animation: none` we set the duration to zero: `none` leaves elements that rely on
/// the "forwards" fill mode (e.g. those that start at `opacity: 0` and appear via animation)
/// invisible. A zero-duration animation, on the other hand, reaches its final state immediately.
pub const ANIMATIONS_CSS: &str = "\
*, *::before, *::after {
  animation-duration: 0s !important;
  animation-delay: 0s !important;
  animation-iteration-count: 1 !important;
  transition-duration: 0s !important;
  transition-delay: 0s !important;
  scroll-behavior: auto !important;
}
";

/// The visual burdens Potato Mode removes: blur and shadows.
pub const POTATO_EXTRA_CSS: &str = "\
*, *::before, *::after {
  backdrop-filter: none !important;
  box-shadow: none !important;
  text-shadow: none !important;
}
";

/// Features that are actually enabled according to the config (including the `potato_mode` bundle).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Features {
    pub animations: bool,
    pub video: bool,
    pub effects: bool,
}

impl Features {
    pub fn from_config(cfg: &PerformanceConfig) -> Self {
        Self {
            animations: cfg.disable_animations || cfg.potato_mode,
            video: cfg.block_background_video || cfg.potato_mode,
            effects: cfg.potato_mode,
        }
    }

    pub fn any(&self) -> bool {
        self.animations || self.video || self.effects
    }
}

/// Combines the theme CSS and the performance options into a single payload.
/// The performance CSS comes after the theme; if the theme tries to change the same property, performance wins.
pub fn payload(theme: Option<&ThemeContent>, cfg: &PerformanceConfig) -> Payload {
    let features = Features::from_config(cfg);
    let mut css = String::new();
    if let Some(theme) = theme.map(|t| t.css.as_str()) {
        css.push_str(theme);
        if !css.ends_with('\n') {
            css.push('\n');
        }
    }
    if features.animations {
        css.push_str(ANIMATIONS_CSS);
    }
    if features.effects {
        css.push_str(POTATO_EXTRA_CSS);
    }
    Payload {
        css,
        block_video: features.video,
        ui: false,
        palette: theme.and_then(|t| t.palette.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(css: &str) -> ThemeContent {
        ThemeContent {
            css: css.to_string(),
            palette: None,
        }
    }

    fn cfg(potato: bool, anim: bool, video: bool) -> PerformanceConfig {
        PerformanceConfig {
            potato_mode: potato,
            disable_animations: anim,
            block_background_video: video,
            ..PerformanceConfig::default()
        }
    }

    #[test]
    fn everything_off_by_default_produces_nothing() {
        let p = payload(None, &PerformanceConfig::default());
        assert!(p.is_empty());
        assert!(!Features::from_config(&PerformanceConfig::default()).any());
    }

    #[test]
    fn options_are_independent() {
        let anim = payload(None, &cfg(false, true, false));
        assert!(anim.css.contains("animation-duration"));
        assert!(!anim.css.contains("backdrop-filter"));
        assert!(!anim.block_video);

        let video = payload(None, &cfg(false, false, true));
        assert!(video.css.is_empty());
        assert!(video.block_video);
    }

    #[test]
    fn potato_mode_enables_the_whole_bundle() {
        let p = payload(None, &cfg(true, false, false));
        assert!(p.css.contains("animation-duration"));
        assert!(p.css.contains("backdrop-filter"));
        assert!(p.css.contains("box-shadow"));
        assert!(p.block_video);
    }

    #[test]
    fn animations_are_shortened_not_removed() {
        // `animation: none` can leave elements invisible; a zero duration must be used.
        assert!(!ANIMATIONS_CSS.contains("animation: none"));
        assert!(ANIMATIONS_CSS.contains("animation-duration: 0s"));
    }

    #[test]
    fn theme_comes_first_so_performance_css_wins() {
        let p = payload(Some(&content("a{color:red}")), &cfg(false, true, false));
        let theme_at = p.css.find("a{color:red}").unwrap();
        let perf_at = p.css.find("animation-duration").unwrap();
        assert!(theme_at < perf_at);
    }

    #[test]
    fn theme_alone_passes_through() {
        let p = payload(Some(&content("a{}")), &PerformanceConfig::default());
        assert_eq!(p.css.trim(), "a{}");
        assert!(!p.block_video);
    }
}
