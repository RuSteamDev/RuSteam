<p align="center"><img src="assets/logo.png" width="220" alt="RuSteam Logo"></p>

<div align="center">

# RuSteam

**A pure-Rust mod for the Steam client: themes, a lighter interface, and handy game tools, all inside Steam itself.**

No Electron · No bundled Chromium · Never touches game processes · 100% free and ad-free

![Version](https://badgen.net/github/tag/RuSteamDev/RuSteam?label=version&color=orange)
![Rust](https://img.shields.io/badge/rust-1.88%2B-dea584?logo=rust)
![Platform](https://img.shields.io/badge/platform-Windows-0078D6)
![License](https://img.shields.io/badge/license-GPL--3.0--only-blue)

</div>

> [!WARNING]
> RuSteam is **early software** and is **not affiliated with, endorsed by, or supported by Valve**.
> It uses Steam's built-in developer debug port, which Valve could change at any time. While that port is open, any
> program on your computer can control the Steam interface (see [Security](#security)). Try it on a spare Steam
> account first.

---

## Contents

- [What is RuSteam?](#what-is-rusteam)
- [Screenshots](#screenshots)
- [Features](#features)
- [Installation](#installation)
- [Uninstalling](#uninstalling)
- [Using RuSteam](#using-rusteam)
- [SteamGridDB API key](#steamgriddb-api-key)
- [Languages](#languages)
- [Anti-cheat policy](#anti-cheat-policy)
- [Memory and Sleep Mode](#memory-and-sleep-mode)
- [Themes](#themes)
- [Configuration](#configuration)
- [Command line](#command-line)
- [Security](#security)
- [Building from source](#building-from-source)
- [Contributing](#contributing)
- [Credits](#credits)
- [License](#license)
- [Disclaimer](#disclaimer)

---

## What is RuSteam?

RuSteam is **not a launcher** and does not replace Steam. It runs next to the official Steam client and customizes
Steam's own interface, similar in spirit to [Millennium](https://steambrew.app/) and [Vencord](https://vencord.dev/),
but with a native Rust service instead of a bundled runtime.

Steam's interface is an embedded Chromium (CEF) page. When Steam is started with its debug flag file, it opens a local
**Chrome DevTools Protocol** port on `127.0.0.1:8080`. RuSteam connects to that port and injects CSS and JavaScript into
the Steam interface only: a **RuSteam** entry in Steam's top-left menu, themes, and a "game tools" window on every game page.

**Principles**

| Principle | What it means |
| :-- | :-- |
| Pure Rust locally | The background service, installer helper and tools are Rust. The injected layer is plain CSS/JS. |
| Games are never touched | No DLL injection, no memory access, no hooks. Game processes and game files are left alone. |
| Free and open source | No ads, no subscriptions, no paywalls. Licensed under GPL-3.0-only. |
| Transparent and reversible | Everything RuSteam changes can be undone from the panel or by the uninstaller. |

---

## Screenshots

The same Steam library, before and after a theme (the palette engine recolors Steam live, nothing is restarted):

| Default Steam | AMOLED Black | Old VGUI |
| :-: | :-: | :-: |
| ![Default Steam](docs/img/theme-default.png) | ![AMOLED Black theme](docs/img/theme-amoled-black.png) | ![Old VGUI theme](docs/img/theme-2004.png) |

<details>
<summary>More bundled themes</summary>

| Midnight Purple | Red Black | Neon |
| :-: | :-: | :-: |
| ![Midnight Purple theme](docs/img/gallery-midnight-purple.png) | ![Red Black theme](docs/img/gallery-red-black.png) | ![Neon theme](docs/img/gallery-neon.png) |

| Sunset | Forest Green | Arctic Teal |
| :-: | :-: | :-: |
| ![Sunset theme](docs/img/gallery-sunset.png) | ![Forest Green theme](docs/img/gallery-forest-green.png) | ![Arctic Teal theme](docs/img/gallery-arctic-teal.png) |

</details>

The settings panel opens in its own Steam window from **Steam → RuSteam**, with a Steam-Settings-style sidebar (General / Status, Themes & Custom CSS, Performance & Sleep Mode, Library & Tools):

![RuSteam settings panel](docs/img/panel-sidebar.png)

**Game tools** (the **RuSteam: game tools** entry in a game's right-click menu, or `Alt+G` on a game or store page) opens technical info from PCGamingWiki, saves, update freezing and artwork. Freezing is refused for games with anti-cheat (AC Safe Mode):

| Technical info | Updates (anti-cheat game) |
| :-: | :-: |
| ![Game tools: technical info](docs/img/tools-technical.png) | ![Game tools: updates](docs/img/tools-updates.png) |

---

## Features

✅ = verified on a real Steam client

| Feature | Status |
| :-- | :-- |
| **RuSteam entry and settings panel** inside Steam's top-left menu | ✅ |
| **6 interface languages** (English, Türkçe, Русский, Français, Español, Português), switchable instantly in the panel | ✅ |
| **Potato Mode**: disables animations, blocks autoplay videos, removes blur and shadows for low-end PCs | ✅ |
| **Themes**: 16 bundled themes (AMOLED Black, Midnight Purple, Neon, Classic, Old VGUI, Glass Dusk, Adwaita, Steam Enhanced and more), live reload, your own CSS themes | ✅ |
| **Game Tools window** on every library and store game page (technical info, saves, updates, artwork) | ✅ |
| **SteamGridDB artwork**: search and apply covers, heroes and logos with your own free API key | ✅ |
| **PCGamingWiki card**: widescreen, 21:9, FOV, 60/120 FPS cap and more | ✅ |
| **Estimated FPS and HowLongToBeat times** on the library game page (opt-in, third-party data) | ✅ |
| **Save tools**: open the save folder, back up and restore saves as zip files to any folder (D:\, OneDrive, ...) | ✅ |
| Automatic backup when a game closes | ✅ |
| **Disk manager** (games by size or last played) and backup space per game | 🧪 new in 0.3.0 |
| **Sleep Mode**: limits the Steam interface's physical memory while a game runs (physical RAM ≈ 480 → ≈ 90 MB in tests) | ✅ |
| **AC Safe Mode**: detects EAC / BattlEye / Vanguard and never intervenes in those games | ✅ |
| **Series grouping**: groups your library into "Series: …" collections using Steam's franchise data | ✅ |
| **Update freezer** for modded games (Steam's "update only on launch" + read-only manifest + queue guard) | ✅ |
| **Download manager**: download only while the PC is idle; sleep or shut down when a download finishes | ✅ |
| **Version lock**: pauses itself on untested Steam builds and asks "Try anyway?" | ✅ |
| Installer, **uninstaller** and portable build | ✅ |

---

## Installation

Download the latest files from the [Releases page](https://github.com/RuSteamDev/RuSteam/releases):

| Package | For whom |
| :-- | :-- |
| **`RuSteam-<version>-setup.exe`** | Most users. A single self-contained file (native Rust window, nothing else to download). Installs per user (no administrator rights) with **Install / Update**, **Repair** and **Uninstall**, finds your Steam folder, and offers a **"Start RuSteam with Windows"** checkbox and an optional desktop shortcut. It speaks the same six languages and replaces an older Inno Setup install in place. |
| **`RuSteam-<version>-portable.zip`** | No installation. Extract anywhere and run `rusteam.exe`. A `portable.flag` file (or a `config.toml`) next to the exe keeps `config.toml`, `themes\` and the log **next to the exe**; nothing is written to `%APPDATA%`. |

Verify downloads against `SHA256SUMS.txt`.

**First run.** Start `rusteam.exe` (no console window opens). It asks three yes/no questions; answering *No* skips that step:

1. *Enable debug mode?* Creates an empty `.cef-enable-remote-debugging` file in your Steam folder.
2. *Restart Steam now?* The flag is only read when Steam starts. **Steam is never restarted while a game is running.**
3. *Start with Windows?*

Then open Steam: click **Steam** (top left); **RuSteam** appears above *Settings*.

**Antivirus warnings.** RuSteam is not code-signed yet (see [docs/CODE_SIGNING.md](docs/CODE_SIGNING.md)), and it does things security software finds suspicious (it can start with Windows, talks to Steam's debug port and edits Steam's interface). Microsoft Defender's machine-learning heuristics may therefore occasionally flag rusteam.exe (for example as `Behavior:Win32/Persistence.A!ml`) even though it is a false positive. The source is fully open, you can build it yourself (see [Building from source](#building-from-source)) and compare checksums. If Defender blocks a download, you can report it as a false positive at <https://www.microsoft.com/wdsi/filesubmission>.

---

## Uninstalling

**Installed version:** use *Settings → Apps → RuSteam → Uninstall* (or run the setup file again and press **Uninstall**). Files you added yourself, such as your own themes in the install folder, are left in place.
The uninstaller first stops RuSteam and then runs `rusteam-core cleanup`, which

- removes everything RuSteam injected into the open Steam windows (menu entry, panel, themes, styles),
- unfreezes games frozen with the update freezer (clears the read-only attribute on their `appmanifest_<id>.acf` and restores Steam's default update setting),
- deletes the "Series: …" collections RuSteam created,
- removes the "Start with Windows" registry entry,
- removes the debug flag file **only if RuSteam created it** (a flag file you made yourself is left alone, so other tools keep working).

It then asks whether you also want to delete your settings, themes and cache (default: **No**), and finally removes the program files.
Artwork you applied through Steam's own artwork feature is stored by Steam; reset it from the *Artwork* tab of the game tools window before uninstalling if you want the default images back.

**Portable version:** close RuSteam, run `rusteam-core.exe cleanup` from the extracted folder, then delete the folder.

---

## Using RuSteam

**Settings panel.** Click **Steam → RuSteam** (top-left menu); it opens in its own window, above any Steam page. Cards: *Language*, *Status*, *Performance*, *Memory*, *Downloads*, *Library series*, *Steam launch (experimental)* and *Themes*. Changes apply immediately and are saved to `config.toml`.

**Game Tools.** Right-click a game in your library and pick **RuSteam: game tools**, or press `Alt+G` on a game's library or store page:

| Tab | What it does |
| :-- | :-- |
| **Technical info** | PCGamingWiki badges (widescreen, 21:9, FOV, 60/120 FPS cap, borderless window, VSync, HDR) and notes. |
| **Saves** | Locate and open the save folder; back up now; choose a backup folder (**Browse** or type it); automatic backup on game exit; restore (a safety copy of the current saves is made first and no file is ever deleted). |
| **Updates** | Freeze or unfreeze updates for this game (not available for games with anti-cheat). |
| **Artwork** | Pick covers, hero banners and logos from SteamGridDB; reset to defaults. |

---

## SteamGridDB API key

Artwork search needs a **free** SteamGridDB API key. Every user uses their own key.

1. Create a free account at [steamgriddb.com](https://www.steamgriddb.com/) and sign in.
2. Open [Preferences → API](https://www.steamgriddb.com/profile/preferences/api) and click **Generate API key**.
3. In Steam, right-click a game, pick **RuSteam: game tools** (or press `Alt+G`), open **Artwork**, paste the key and click **Save**. RuSteam checks the key before storing it.
4. Pick a category (portrait cover, landscape cover, hero, logo), click an image, and it is downloaded, converted to PNG and applied. No Steam restart is needed. **Reset to default** reverts it.

Your key stays on your computer in `config.toml` (`[sgdb] api_key`). It is **never sent to the Steam page**: RuSteam's Rust service does all the searching and downloading, only from `https://*.steamgriddb.com`. To replace the key use **Change API key**. Never commit or share your `config.toml`.

---

## Languages

The panel and the Game Tools window are fully translated into **English (default), Türkçe, Русский, Français, Español and Português**.
Pick one under **RUSTEAM → Language**; the whole interface updates instantly and the choice is saved (`[ui] language` in `config.toml`).
The last entry of the list, *Other Languages (TBH)*, is an informational placeholder for languages that may be added later.
The installer is available in the same six languages. Error messages coming from the RuSteam service itself are in English.

---

## Anti-cheat policy

RuSteam only touches the Steam **interface**. It never touches game processes, game files or game memory.

Anything that targets a running game (Sleep Mode, update freezing) is additionally protected by **AC Safe Mode**:

| Situation | Behavior |
| :-- | :-- |
| EAC or BattlEye files found in the game folder, or an anti-cheat named on the game's store page | No intervention. The panel shows "AC Safe Mode". Freezing updates and restoring saves are refused. |
| Vanguard (`vgc.exe`) is running | Same. |
| No anti-cheat found | Features work as configured. |
| Install folder or status unknown | Default is **no intervention**. |
| Store page unreachable and not cached | Freezing is refused; Sleep Mode relies on the local check. |

`rusteam-core anticheat <APPID>` prints the result for a game. VAC has no local signature, so RuSteam can only say that it does not touch the game; a store-category lookup is not implemented yet. The command shows the local check only, not the store notice.
There is no "zero risk" guarantee: anti-cheat systems and Steam's rules can change. If in doubt, close RuSteam while you play.

---

## Memory and Sleep Mode

Measured on one PC (Windows 10, Steam build 1797451042). Numbers indicate direction, not guarantees. Details: [`docs/findings.md`](docs/findings.md).

The Steam interface normally uses about **900–1000 MB of private memory** (≈ 800 MB resident) across 7–8 `steamwebhelper` processes. RuSteam could **not** bring that down to 300–450 MB; here is what works and what does not:

**Trim memory when hidden** (optional, off by default) frees the Steam interface's physical memory while its window is minimized or in the tray. Measured on the same PC (8 `steamwebhelper` processes; the same counters Task Manager shows):

| Steam window visible | Steam window minimized |
| :-: | :-: |
| ![Memory card, window visible: 535 MB physical](docs/img/ram-before.png) | ![Memory card, window minimized: 77 MB physical](docs/img/ram-after.png) |

Only physical memory (working set) drops; private commit stays about the same, and the working set grows back after you open the window again.

Real Task Manager captures (Windows 10, Turkish UI; the **Steam Client WebHelper** group, one sample each, so treat them as illustrations, not benchmarks):

| Performance options all off | Potato Mode, no animations and no autoplay video on | Game running, Sleep Mode active |
| :-: | :-: | :-: |
| ![Task Manager, options off: 19.2% CPU, 428.5 MB](docs/img/taskmgr-1.png) | ![Task Manager, options on: 1.4% CPU, 428.7 MB](docs/img/taskmgr-2.png) | ![Task Manager, game running with Sleep Mode: 117.6 MB](docs/img/taskmgr-3.png) |

The performance options lower the interface's **CPU** use (19.2% → 1.4% here) but not its memory (428.5 → 428.7 MB). **Sleep Mode** is what shrinks memory, and only while a game runs (428 → 118 MB here).

<details>
<summary>What works and what does not (measurements)</summary>

| Method | Result |
| :-- | :-- |
| **Sleep Mode**: per-process working-set limit + EcoQoS while a game runs | ✅ Physical memory ≈ 476 → ≈ 86 MB. Private commit does not drop (Windows pages the rest out). Removed when the game exits or RuSteam quits. Only Steam's own `steamwebhelper.exe` processes are touched. |
| Always-on hard limit | ❌ Too expensive (page faults and +10–20% CPU), so it is applied only during games. |
| Job Object limit | ❌ Not possible: most Steam helper processes already live in Chromium sandbox Job Objects. |
| **Clean memory** button | ≈ 0–90 MB, varies. |
| `-cef-disable-gpu-compositing` (optional launch flag) | 🧪 Honored by Steam. GPU process ≈ 224 → 107 MB and lower private memory, but higher resident memory; CPU impact not conclusively measured. Off by default. |
| `--renderer-process-limit=2` | ❌ Steam does not forward this flag. |

</details>

---

## Themes

Steam paints its interface with literal `rgb()` colors and hashed class names, so classic CSS-variable themes do not work.
RuSteam therefore ships a **palette engine** that remaps Steam's colors in HSL at runtime. A palette theme needs no CSS:

```toml
name = "Neon"
[palette.surface]      # dark backgrounds and panels
hue = 268.0            # 0-360
sat = 0.38             # 0-1
light_scale = 0.75     # optional: light_offset, max_light
[palette.accent]       # the Steam blue accent color
hue = 186.0
sat = 1.00
```

The look is picked in two independent parts, so any interface works with any color theme (`[theme] interface` and `[theme] active`).

- **Interfaces:** `adwaita`, `steam-2013`, `vgui-2004`, and for high-end PCs `glass` and `modern`. All but Adwaita need the in-Steam UI (`[ui] enabled = true`). A custom one sets `kind = "interface"` in its `theme.toml`.
- **Color themes:** `amoled-black`, `midnight-purple`, `neon`, Old VGUI (`army-green-2004`), Classic (`dark-grey-2010`), Classic Blue (`blue-black-2013`), `glass-dusk`, `steam-enhanced`, `red-black`, `forest-green`, `sunset`, `arctic-teal`, `crimson-dusk` and `desert-sand`.
Select one under **Steam → RuSteam → Themes & Custom CSS**. Your own themes go in `themes\<name>\` next to `config.toml` (`%APPDATA%\rusteam\RuSteam\config\themes` for the installed version):

```text
themes\my-theme\
├── theme.toml    # optional: name, author, version, description, files = ["theme.css", ...]
└── theme.css
```

Theme names may only contain letters, digits, `-`, `_` and `.`; CSS files must be relative `.css` paths inside the theme folder and at most 2 MiB in total.
With `[theme] hot_reload = true`, saving a file updates Steam instantly; a broken save keeps the last working CSS.
Theme CSS is checked before it is loaded: a file with `@import`, a `url(...)` other than `data:` or `#fragment`, `image-set()`, `expression()`, `-moz-binding` or `behavior` is refused. Still install themes only from sources you trust: CSS can restyle or hide anything in Steam.

---

## Configuration

`config.toml` is created on first run. Location, in order of priority: `RUSTEAM_CONFIG_DIR`; next to the exe in portable mode; `%APPDATA%\rusteam\RuSteam\config\config.toml`.
Missing keys fall back to defaults. Most settings can also be changed from the panel.

<details>
<summary>Full <code>config.toml</code> reference</summary>

```toml
[general]
log_level = "info"
# steam_path = 'D:\Games\Steam'   # only if Steam is not detected automatically

[injector]
enabled = true
debug_port = 8080

[theme]
# active = "neon"
hot_reload = false

[performance]
potato_mode = false
disable_animations = false
block_background_video = false
sleep_mode = false                # limit interface memory while a game runs
sleep_cap_mb = 96                 # per-process physical memory limit in MB
trim_when_hidden = false          # free memory while the Steam window is hidden

[compat]
mode = "block"                    # block | warn | off, for untested Steam builds
allowed_builds = []

[ui]
enabled = true
language = "en"                   # en | tr | ru | fr | es | pt

[sgdb]
# api_key = "..."                 # your own SteamGridDB key; stays on this computer

[backup]
# dir = 'D:\Backups'              # where save backups are written
auto = false                      # back up automatically when a game closes
prune = false                     # remove old backups (off: nothing is removed)
keep = 10                         # backups kept per game when prune is on

[launch]
disable_gpu_compositing = false   # start Steam with -cef-disable-gpu-compositing (experimental)

[downloads]
idle_only = false
idle_minutes = 5

[freezer]
apps = []                         # frozen games (managed from the panel)
```

</details>

**Version lock.** RuSteam only injects into Steam builds it has been tested on (currently `1794536281` and `1797451042`). When Steam updates to an unknown build, RuSteam removes everything it injected and `rusteam.exe` asks **"Try anyway?"**; answering yes adds the build to `allowed_builds`. Use `mode = "warn"` to be warned but continue, or `"off"` to disable the check.

**Environment variables:** `RUSTEAM_CONFIG_DIR` overrides the config folder; `RUST_LOG` overrides the log level.

---

## Command line

`rusteam.exe` is the normal, console-less app. `rusteam-core.exe` is the developer / advanced CLI:

<details>
<summary>All commands</summary>

| Command | What it does |
| :-- | :-- |
| *(none)* | Run the service in the console (applies the theme, stays connected, reverts on Ctrl+C). |
| `status` | Show Steam folder, version, compatibility, flag file and port state. |
| `flag enable` / `flag disable` | Create / remove the debug flag file (only removes a flag RuSteam created). |
| `inject [FILE]` / `uninject` | One-off CSS injection (without `FILE`, a test stylesheet that rotates colors) and removal of the CSS RuSteam injected. |
| `themes` | List themes. |
| `art set APPID KIND FILE` / `art clear APPID KIND` | Set or reset custom artwork (`portrait`, `hero`, `logo`, `landscape`; PNG or JPEG up to 16 MiB). |
| `anticheat APPID` | Show the anti-cheat status RuSteam sees for a game. |
| `cleanup` | Undo everything RuSteam changed (used by the uninstaller). |
| `help` | Show the command list. |

</details>

---

## Security

1. **Fixed port 8080.** The flag file makes Steam open the debug port on a fixed port; RuSteam cannot choose another. If another program already uses 8080, Steam cannot open it. `status` shows this.
2. **The port is open to local programs.** While the flag exists, Steam starts with `--remote-allow-origins=*`. The port listens on `127.0.0.1` only (not reachable from the network), but **any program running on your PC** can connect and execute code in the Steam interface. This is Steam's behavior, not RuSteam's. To close it: *Uninstall*, or run `rusteam-core flag disable` and restart Steam.
3. **The flag is per Steam client, not per account.**
4. **Ownership tracking.** RuSteam records in `state.toml` whether it created the flag file and **never deletes a flag file it did not create**.
5. **Minimal bridge.** The panel talks to the service through a CDP binding (no extra network port). Only a fixed list of commands is accepted, setting keys are allow-listed, only Steam's main window is connected, web links open only on `pcgamingwiki.com` and `steamgriddb.com` over `https`, and downloads come only from `*.steamgriddb.com` without redirects.
6. **Restore safety.** Restoring saves never deletes files, rejects unsafe zip paths and takes a safety backup first.
7. **Path validation.** The Steam path must be absolute, contain no `..`, and contain `steam.exe`.

Report vulnerabilities privately as described in [`SECURITY.md`](SECURITY.md).

---

## Building from source

Requirements: Windows 10/11, Steam, [Rust](https://rustup.rs/) 1.88+. The installer is built by `scripts\dist.ps1` itself; no extra tools are needed (a plain `cargo build` produces an installer with no files embedded).

```powershell
git clone https://github.com/RuSteamDev/RuSteam.git
cd RuSteam
cargo build --release                                          # target\release\rusteam.exe and rusteam-core.exe
powershell -ExecutionPolicy Bypass -File scripts\dist.ps1      # setup.exe + portable.zip + SHA256SUMS.txt in the project root
```

Checks (also run by CI): `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
Tests never touch a real Steam installation; they use fake Steam folders and mock servers.

```text
RuSteam/
├── crates/rusteam-core/        service, GUI app (rusteam.exe), CLI (rusteam-core.exe), game tools backend
├── crates/rusteam-injector/    CDP client, payloads, bridge, assets (ui.js, ui_game.js, i18n.js, palette.js)
├── themes/                     bundled themes
├── crates/rusteam-installer/   single-file installer + uninstaller (egui, 6 languages)
├── scripts/dist.ps1            builds the release packages
└── docs/findings.md            technical findings verified on a real Steam client
```

---

## Contributing

Bug reports, ideas and pull requests are welcome; see [`CONTRIBUTING.md`](CONTRIBUTING.md). Please make sure `fmt`, `clippy` and `test` pass, explain what your change does and why, and keep these rules:
local components are pure Rust; anything that writes to a real Steam install must be explicit and reversible; never delete files RuSteam did not create; when in doubt, default to off.
To add a language, add a block to `crates/rusteam-injector/assets/i18n.js` with the same keys as `en`.

---

## Credits

Thanks to [@msad12](https://github.com/msad12), who sent the first pull request ([#1](https://github.com/RuSteamDev/RuSteam/pull/1)) with the hardening, bug and security fixes. RuSteam learned from [Project Millennium](https://github.com/SteamClientHomebrew/Millennium) (MIT) and [steam-easygrid](https://github.com/luthor112/steam-easygrid) (MIT); no code was copied from them. The Adwaita theme is the CSS of [Adwaita for Steam](https://github.com/tkashkin/Adwaita-for-Steam); the Glass Dusk and Steam Enhanced presets are inspired by [glass-dusk](https://github.com/Yareli0i/glass-dusk) and [Steam Enhanced](https://github.com/NVHT/Steam-Enhanced) (all MIT); their license texts are in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). Game data comes from [PCGamingWiki](https://www.pcgamingwiki.com/) (CC BY-NC-SA 3.0) and artwork from [SteamGridDB](https://www.steamgriddb.com/). See [`CREDITS.md`](CREDITS.md).

---

## License

RuSteam is licensed under the [GNU General Public License v3.0 only](LICENSE) (`GPL-3.0-only`). Unless you state otherwise, contributions you submit are licensed the same way.

[Privacy Policy](PRIVACY.md) · [Code Signing Policy](docs/CODE_SIGNING.md)

---

## Disclaimer

- RuSteam is an **independent community project**. It has **no affiliation with, approval from, or partnership with Valve Corporation**. "Steam" and the Steam logo are trademarks of Valve Corporation. The name RuSteam comes from "Rust" and "Steam".
- The software is provided **as is, without warranty**. Modifying the Steam client may conflict with Valve's terms or future Steam updates; you use RuSteam at your own risk.
- No mod can guarantee zero risk. Do not risk accounts you care about; test with a spare account.
