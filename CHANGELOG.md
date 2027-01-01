# Changelog

This project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.3.0] - 2027-01-01

### Added
- Disk manager in Library & Tools: installed games by size or last played date, with uninstall through Steam's own window.
- Save backups: space used per backup, per game and in total.

### Changed
- Old save backups are no longer removed by default. "Keep only the newest backups" is now a setting, and it removes only backups made from this version on.

## [0.2.2] - 2026-12-31

### Added
- HowLongToBeat times in the game page's play bar (off by default).
- Estimated low and high preset FPS and a minimum requirements note from doesitrun.com, not guaranteed (off by default).
- A panel button that restores the Steam settings changed from the panel.

### Fixed
- Game info, saves and engine were missing for games PCGamingWiki's ID lookup misses, such as Euro Truck Simulator 2.

### Changed
- Launch option templates depend on the game's engine (Source, Unity, Unreal).
- `cleanup` and uninstall put back the launch options and news popup setting the panel changed (changes made from this version on; Steam must be running).

## [0.2.1] - 2026-12-31

### Added
- Hide the library's "What's New" shelf, and Steam's news and offer popups.
- Change keyboard shortcuts in the panel.
- "What should I play?": open a random installed or never-played game, also from a dice button above the library list.
- Launch option templates in Game tools.
- Theme and interface preview cards.
- Anti-cheat badge on library and store pages.
- Export and import settings and themes as a zip.
- Signed in-app update (`update.exe`): the release must carry a valid signature. Updating from 0.2.0 or older is still manual.

### Fixed
- The service no longer exits with "nothing to apply" when only Sleep Mode or trim-when-hidden is enabled.
## [0.2.0] - 2026-12-27

### Added
- A progress bar while scanning the library for series
- **Copy diagnostics** in the panel's feedback card: RuSteam, Windows and Steam versions plus recent warnings and errors, with personal data removed
- A message after RuSteam itself crashes, offering to open the log
- Arrow keys and `Enter` work in Steam's top-left menu, including the **RuSteam** entry

### Removed
- The floating **RuSteam: game tools** button. Use the right-click menu in the library, or `Alt+G`

### Fixed
- Finding library series no longer fails with a timeout on larger libraries

## [0.1.6] - 2026-12-26

### Added
- **Interface** picker, separate from the color theme: any interface can be combined with any color theme
- Interfaces written for RuSteam: **Steam 2013** and **Steam 2004 (VGUI)**, plus **Glass** and **Modern** under "For high-end PCs". They need the in-Steam UI to be on (`[ui] enabled`)
- Steam build 1797911173 is on the tested list

### Removed
- The `Example: Hue Shift` developer theme

### Fixed
- With Adwaita, Game tools is no longer offered twice on a game page

### Changed
- Adwaita moved from the theme list to the interface list (an existing selection moves with it)
- The update notice's **Update** button opens the release page. It used to download the installer and then always refuse it, because releases are unsigned

## [0.1.5] - 2026-12-24

### Added
- **RuSteam: game tools** in a library game's right-click menu
- **Browse** button for the save backup folder
- Adwaita theme: the full interface of [Adwaita for Steam](https://github.com/tkashkin/Adwaita-for-Steam) (MIT), dark, CSS only
- Glass Dusk and Steam Enhanced presets (colours and rounded controls); `THIRD_PARTY_NOTICES.md`

### Changed
- The year-numbered themes are now called Old VGUI, Classic and Classic Blue
- Freezing updates is refused when the store page cannot be checked for anti-cheat

### Fixed
- Games that name an anti-cheat only on their store page (e.g. Brawlhalla) are now locked
- The feedback, wiki and release links opened the Documents folder instead of the browser
- Refusing to freeze an anti-cheat game is now explained in the panel's language; "TBH" in the language list is "TBA"
- A typed idle time for the download manager was lost if the window was closed right away

### Security
- Theme CSS that loads remote content or can run script is refused
- Save paths from PCGamingWiki can no longer point to a network share or a whole user profile
- "Remove series" and uninstall delete only the collections RuSteam created. Collections made by 0.1.4 and older are not tracked: delete them by hand if you no longer want them

## [0.1.4] - 2026-12-22

### Added
- A privacy policy (`PRIVACY.md`) and a code signing policy (`docs/CODE_SIGNING.md`)
- Installer: a dark custom title bar (draggable, with minimize and close), dark path field and language drop-down, and a translated "Steam not installed" message in all six languages
- Themes can ship `layout.css` next to `theme.toml` (loaded automatically after `theme.css`); the 2004, 2010 and 2013 themes now change shapes, borders and scrollbars, not only colours
- Keyboard shortcuts inside Steam, configurable under `[shortcuts]` in `config.toml`: `Alt+R` opens the panel, `Alt+P` toggles Potato Mode, `Alt+S` toggles Sleep Mode, `Alt+G` opens Game tools for the open game. They are listed in the panel
- Feedback card in the panel: one click opens a GitHub bug report or feature request with the RuSteam and Windows versions filled in; the issue templates are now YAML forms
- Update notice: RuSteam asks GitHub once per start for a newer release and shows an Update / Later notice with release and diff links. Only strictly newer versions are offered, nothing is downloaded without a click, and the installer is started only after its SHA-256 and SignPath Authenticode signature check out. Turn the check off with `[updates] check = false` or the switch in the panel
- The release workflow can sign the installer through SignPath once the project variable and secret are set

### Fixed
- Sleep Mode no longer has two code paths that could abort the service
- With the panel opened inside the main window and Steam's top bar not found, it is placed at a fixed offset instead of at the bottom

## [0.1.3] - 2026-12-20

### Added
- The settings panel has a Steam-Settings-style left sidebar with four sections: General / Status, Themes & Custom CSS, Performance & Sleep Mode, and Library & Tools (labels in all six languages). It opens on General each time
- README: screenshots of themes, the panel, the Game tools window and Task Manager, and collapsible `config.toml`, command-line and measurement sections

### Changed
- Errors with a fixed meaning (no backup folder set, no saves found, no download running, game running while restoring or restarting, and similar) are now translated in all six languages. The service sends a short code (optionally `code|detail`) and the interface maps it to a `err_*` text; unknown messages are shown unchanged
- Turkish: "Potato Modu" is now "Patates Modu"

### Fixed
- Choosing a theme in the settings panel did nothing: the panel lives in its own window, so the `instanceof HTMLInputElement` check always failed and the theme was never applied. Themes can be selected from the panel again

## [0.1.2] - 2026-12-19

### Added
- One-time callout under the top-left Steam menu ("RuSteam is active! ... Steam → RuSteam") in all six languages; dismissing it or opening RuSteam records `onboarding_shown` in `state.toml` and it is never shown again
- Palette themes now also colour Steam Community and Profile pages (`https://steamcommunity.com/`): their stylesheets come from another origin, so they are read and rewritten through the debugger's CSS domain and restored when RuSteam quits. Images, such as a profile's custom background, are not recoloured

### Changed
- The RuSteam settings panel now opens from the top-left **Steam** menu (between *Restore game backup* and *Settings*) instead of a RUSTEAM tab in the top bar
- The panel opens in its own Steam window, so it is always above Community, Profile and Store pages (those are native views that covered it before). Opening RuSteam again brings the same window to the front
- Palette engine: stylesheets may now be remapped from text; an engine left by an older RuSteam in a running Steam is replaced

### Fixed
- Security: a web page could name itself "Steam" and receive the bridge to RuSteam. The bridge and the UI are now only given to Steam's own windows, never to pages loaded from the web

## [0.1.1] - 2026-12-19

### Added
- The RuSteam logo and icon (`assets/`): shown in the README, as the icon of the executables and of the installer window, and in the installer header (now in the logo's violet colors)
- `rusteam-installer`: a single-file native Rust installer (Install / Repair / Uninstall, per user, no administrator rights) that replaces the Inno Setup installer
- Three palette themes: `arctic-teal`, `crimson-dusk` and `desert-sand`
- Keyboard access in the Steam UI: the RUSTEAM tab and artwork cards can be focused and activated, Escape closes the game tools window first
- `CONTRIBUTING.md`, issue templates, a pull request template and Dependabot
- The log file is also rotated while RuSteam is running

### Changed
- Relicensed to GPL-3.0-only: a single `LICENSE` file replaces `LICENSE-MIT` and `LICENSE-APACHE`
- `scripts/dist.ps1` and the release workflow build `rusteam-installer` instead of using Inno Setup
- Releases are only published after formatting, lint and tests pass
- `rusteam-core` refuses to start while RuSteam is already running
- A game folder that cannot be scanned completely counts as "unknown" for anti-cheat, so the game is left alone
- Auto-backup waits for two consecutive "no game" readings before it treats a game as closed

### Fixed
- Saves: a restore stops if the safety backup cannot be taken, files are replaced whole or not at all, keeping 0 backups no longer deletes the new one, and unsafe file names in a backup are skipped
- Process tuning: the process behind a PID is verified before it is changed, and limits that could not be restored are retried
- Debug flag: ownership is recognised regardless of path case and slash style, and a record for another Steam folder is kept
- A corrupt `state.toml` no longer blocks startup (it is kept as `state.toml.bak`); a UTF-8 BOM in `config.toml` or `state.toml` is ignored
- Settings that could not be saved no longer stay active in memory
- Shutdown: all Steam windows are restored together, every task is finished even if one fails, and no RUSTEAM tab is left behind
- Game tools: a late reply no longer replaces the selected tab, and a double click opens one window
- Downloads are no longer paused forever when the idle time cannot be read
- Themes reload after a temporary read error; a theme name outside the themes folder is ignored
- PCGamingWiki: save paths ending in a placeholder, links for titles with special characters, and notes containing `<`
- Series: a franchise listed twice for one game no longer creates a group
- Steam connection: invalid or oversized HTTP replies are rejected instead of waiting for a timeout

### Security
- Bridge requests from the page are validated, and U+2028/U+2029 are escaped in embedded scripts
- SteamGridDB images over 32 megapixels are refused before decoding
- Updated the `zip` library to 9.7.3, which fixes six published advisories (RuSteam did not use the affected functions)

## [0.1.0] - 2026-12-17 (first public pre-release)

### Added
- Cargo workspace skeleton (`rusteam-core`, `rusteam-injector`)
- `config.toml` management and logging
- Steam detection (config → registry → default paths), path validation, and reading the version from the manifest
- Debug flag file management and ownership tracking via `state.toml`
- Debug port probing (`Closed` / `Steam` / `Other`)
- CLI commands: `status`, `flag enable`, `flag disable`, `help`
- `docs/findings.md`: findings verified on a real Steam client
- CDP client (`/json` target list, WebSocket session) and CSS injection/removal
- CLI commands: `inject [FILE]`, `uninject`
- Theme engine: `themes/<name>/theme.toml` + CSS files, path/name validation, BOM support
- Service mode: stays attached to Steam and applies CSS to new windows and page navigations (`Page.addScriptToEvaluateOnNewDocument`)
- Live reload (`theme.hot_reload`); on a faulty save the previous CSS is kept
- On shutdown (Ctrl+C, Ctrl+Break, console close, system shutdown), the Steam UI is restored to its original state
- `themes` command, example theme `themes/example-hue-shift`
- Performance options: the `disable_animations`, `block_background_video` and `potato_mode` bundle; works without a theme too
- `rusteam_injector::payload`: CSS + fixed behaviors (video block) are applied and reverted as a single payload
- Version lock: injection is stopped and rolled back on an untested Steam build; `[compat]` setting (`mode`, `allowed_builds`), `status` compatibility line
- Game artwork: `art set APPID TYPE FILE` / `art clear APPID TYPE` (portrait, hero, logo, landscape); uses Steam's own API, no restart needed
- In-Steam UI: RUSTEAM tab and panel in the top bar (status, performance switches, memory indicator + clear, theme picker); CDP `Runtime.addBinding` bridge, no extra port; `[ui] enabled`
- The theme watcher now watches the active theme (a selection made in the UI is applied instantly); `theme::watch_active` replaces `theme::hot_reload`
- Consoleless app `rusteam.exe`: starts with a double-click, log file, single-instance protection; confirmed setup on first run (debug mode, restarting Steam, start with Windows); "Start with Windows" and "Quit RuSteam" from the panel
- The service loop was moved into `rusteam_core::daemon` (used by both programs)
- Full README
- CI workflow, `SECURITY.md`

- In-Steam RUSTEAM panel (tab in the top bar), consoleless `rusteam.exe`: first-run questions, single instance, log, start with Windows
- Palette theme engine (`[palette.surface]`, `[palette.accent]`) and 9 bundled palette themes (AMOLED, Midnight Purple, Neon, 2004/2010/2013 nostalgia, Red Black, Forest Green, Sunset)
- Version lock: on a blocked build, the GUI asks "Try anyway?"; tested builds are `1794536281`, `1797451042`
- Sleep mode: limiting the physical memory of the Steam UI processes while a game is running + EcoQoS (`sleep_mode`, `sleep_cap_mb`, `trim_when_hidden`), reverted on game exit/shutdown
- Anti-cheat detection and AC Safe Mode (EAC/BattlEye file signatures, Vanguard process); `rusteam-core anticheat APPID`
- PCGamingWiki card (video support) and save location lookup; opening the save folder, zip backup/restore (safety backup, zip-slip protected), automatic backup when the game closes
- SteamGridDB client (the user's own key; the key is never sent to the page, images are converted to PNG), "RuSteam: game tools" window on the game page
- Series grouping (Steam franchise info + game name), "Series: …" collections and one-click removal
- Update freezer (Steam setting + read-only manifest + pause if queued)
- Download manager: download only when idle (`GetLastInputInfo`), sleep/shut down when finished (cancelable countdown)
- Optional Steam launch flag `-cef-disable-gpu-compositing` and "Restart Steam" from the panel
- Installer package (Inno Setup, "Start with Windows" checkbox), portable zip (`portable.flag`), `scripts/dist.ps1`, release workflow, bundled themes copied on first launch
- `CREDITS.md` (Project Millennium, steam-easygrid, PCGamingWiki, SteamGridDB)

- Interface in 6 languages (English, Türkçe, Русский, Français, Español, Português) with a language selector in the panel; English is the default and the choice is saved in `config.toml` (`[ui] language`)
- `rusteam-core cleanup`: reverts everything RuSteam changed; the uninstaller runs it, can optionally delete settings and data, and stops the running app first
- Installer available in the same 6 languages; release packages are written to the project root (`RuSteam-<version>-setup.exe`, `RuSteam-<version>-portable.zip`, `SHA256SUMS.txt`)

### Changed
- All code comments, log and error messages, documentation and bundled theme names translated to English; theme folders renamed to English ids
- Product name written as RuSteam
- `rust-version` 1.75 → 1.88 (the minimum version required by dependencies such as `image`)
- README warning box and feature tables rewritten to match reality; experimental and impossible items are clearly marked
- Since a RAM limit via Job Object is not possible, a per-process working-set limit is used ([findings](docs/findings.md))

### Fixed
- The `RuSteam: game tools` button now appears on every game page (library and store): the current game is read from Steam's own page URLs instead of guessing from artwork on screen
- RuSteam silently stopping when Steam auto-updates (it now asks)
- Cleanup of duplicate tabs/panels and leftover UI remnants
