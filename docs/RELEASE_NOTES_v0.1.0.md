# RuSteam v0.1.0 (pre-alpha)

First public release of **RuSteam**, a pure-Rust mod for the Steam client. It customizes Steam's own interface (themes, performance modes, handy game tools) and never touches game processes or game files. Free, open source (MIT or Apache-2.0), no ads. Not affiliated with Valve.

## Highlights

- **RUSTEAM tab inside Steam** with a settings panel: performance, memory, downloads, library series, themes and language.
- **6 interface languages**: English (default), Türkçe, Русский, Français, Español, Português. Switch instantly in the panel; the installer is translated too.
- **Potato Mode** for low-end PCs: no animations, no autoplay videos, no blur or shadows.
- **10 bundled themes** (AMOLED Black, Midnight Purple, Neon, 2004/2010/2013 nostalgia, ...) with live reload and your own CSS themes.
- **Game Tools window** on every library and store game page: PCGamingWiki technical info (21:9, FOV, FPS cap), save folder / backup / restore, update freezer, and **SteamGridDB artwork** with your own free API key.
- **Sleep Mode**: limits the Steam interface's physical memory while a game runs (≈ 480 → ≈ 90 MB in tests). **AC Safe Mode** never intervenes in games with EAC, BattlEye or Vanguard.
- **Series grouping**, **download manager** (download only when idle, sleep/shut down when finished).
- **Installer with uninstaller**, plus a **portable zip**. The uninstaller reverts everything RuSteam changed.

## Downloads

| File | Description |
| :-- | :-- |
| `RuSteam-0.1.0-setup.exe` | Per-user installer (no admin rights), with a "Start with Windows" option |
| `RuSteam-0.1.0-portable.zip` | No installation; settings stay next to the exe |
| `SHA256SUMS.txt` | Checksums |

## Good to know

- Windows 10/11 and the official Steam client are required. Tested with Steam build 1797451042.
- 🧪 Update freezer, download manager and automatic save backup are implemented and unit-tested but have not been verified against every real-world situation yet.
- RuSteam is unsigned, so Microsoft Defender may show a false-positive warning (see the README).
- While Steam's debug flag is active, local programs can reach Steam's debug port (`127.0.0.1:8080`). Read the [Security section](https://github.com/RuSteamDev/RuSteam#security).

Full details: [README](https://github.com/RuSteamDev/RuSteam#readme) · [CHANGELOG](https://github.com/RuSteamDev/RuSteam/blob/main/CHANGELOG.md)