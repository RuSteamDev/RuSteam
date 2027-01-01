# Credits and sources

RuSteam is an independent project written in pure Rust. We learned **ideas and approaches** from the projects below;
no code was copied from them, except the Adwaita theme's CSS (see the table). These projects are MIT-licensed and are
credited here out of respect for their copyright.

## Contributors

- **[@msad12](https://github.com/msad12)**: author of the first pull request,
  [#1 "Harden RuSteam: bug fixes, tests and a gated release"](https://github.com/RuSteamDev/RuSteam/pull/1). It fixed
  serious bugs and security problems (safe save restores, PID verification before process tuning, debug flag ownership,
  large image limits in SteamGridDB, CDP hardening), added tests, keyboard access for the Steam UI, new themes,
  `CONTRIBUTING.md`, issue and PR templates, and a release process that only publishes after the checks pass.
  Thank you! His contributions are part of RuSteam under its GPL-3.0-only license, with his agreement.
- **RuSteam contributors**: everyone who reports issues, translates or sends changes.

## Projects that inspired us

| Project | License | What we learned / how we used it |
|---------|---------|----------------------------------|
| [Project Millennium](https://github.com/SteamClientHomebrew/Millennium) — © 2026 Project Millennium | MIT | The idea of injecting CSS/JS into Steam's CEF layer, the theme folder layout (`theme.toml` + CSS), and version-compatibility concerns. RuSteam instead uses only the local CDP (Chrome DevTools Protocol) and pure Rust. |
| [steam-easygrid](https://github.com/luthor112/steam-easygrid) — © 2025 luthor112 | MIT | The approach of applying custom Steam artwork with `SetCustomArtworkForApp`; converting images to PNG before applying them, because WebP images can crash Steam (RuSteam does this with the `image` library); and the idea of keeping artwork settings backup-friendly. |
| [glass-dusk](https://github.com/Yareli0i/glass-dusk), [Adwaita for Steam](https://github.com/tkashkin/Adwaita-for-Steam), [Steam Enhanced](https://github.com/NVHT/Steam-Enhanced) | MIT | The Adwaita theme ships Adwaita for Steam's CSS (© 2022 Anatoliy Kashkin); Glass Dusk and Steam Enhanced presets are our own rules inspired by the others. Full notices: [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). |

## Data and services

- **[PCGamingWiki](https://www.pcgamingwiki.com/)** — the technical info card on the game page (FOV, 60 FPS cap,
  21:9 support, ...) and save locations come from PCGamingWiki data. The data is licensed under
  [CC BY-NC-SA 3.0](https://creativecommons.org/licenses/by-nc-sa/3.0/); RuSteam is non-commercial,
  shows the source in the UI, and uses a meaningful `User-Agent` on every query. Results are cached
  locally (the limit of at most 60 requests per minute is respected).
- **[SteamGridDB](https://www.steamgriddb.com/)** — artwork search/download. Each user enters their own free API
  key; the key is stored only on the user's computer. The artwork belongs to its artists.
- **[HowLongToBeat](https://howlongtobeat.com/)** — completion times submitted by its users (opt-in, cached).
- **[doesitrun](https://doesitrun.com/)** — FPS estimates from its public API (opt-in).

## Libraries

Main Rust libraries: `tokio`, `serde`, `toml`, `tracing`, `tokio-tungstenite`, `ureq`, `image`, `zip`,
`windows-sys`, `winreg`, `directories`, `thiserror`; the installer also uses `eframe`/`egui` and `rfd`. All are
distributed under permissive licenses such as MIT and/or Apache-2.0, which are compatible with RuSteam's
GPL-3.0-only license; for details, see `Cargo.lock` and each library's crates.io page. The installer window also
embeds the fonts that ship with `egui` (Ubuntu-Light, Hack, Noto Emoji and emoji-icon-font), and HTTPS connections use
Mozilla's root certificates through `webpki-roots` (CDLA-Permissive-2.0). The license texts of these are in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## No official affiliation

RuSteam is **not affiliated** with Valve Corporation, and is not endorsed or supported by it. "Steam" and the
Steam logo are trademarks of Valve Corporation.
