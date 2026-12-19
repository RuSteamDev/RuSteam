# Verification findings

This file records our assumptions as tested against a real Steam client.
Test date: 2026-12-16 · Windows 10 (19045) · Steam build `1794536281` · CEF Chrome/126.0.6478.183

Method: read-only inspection only (process command line, listening ports, `GET /json`). Nothing was written to Steam.

## Confirmed

| Assumption | Result |
| :-- | :-- |
| The flag file opens the CEF debug port | **True.** With a `.cef-enable-remote-debugging` file (empty, 0 bytes) in the Steam directory, `steamwebhelper` runs with these flags: `--remote-debugging-port=8080 --remote-debugging-address=127.0.0.1 --remote-allow-origins=*` |
| Default port is 8080 | **True.** `127.0.0.1:8080` is listening, owned by `steamwebhelper`. |
| Bound to the loopback interface only | **True.** The address is `127.0.0.1`, not `0.0.0.0`. |
| CDP is reachable | **True.** `GET /json/version` and `GET /json` respond (Protocol 1.3, V8 12.6). |
| The Steam version can be read from the manifest | **True.** `"version"` in `package\steam_client_win64.manifest` = `1794536281`; it matches the running Steam's `-buildid` value and `PACKAGE_CL`. |

## CDP targets (`/json`)
Main injection candidates:
- `SharedJSContext` (`https://steamloopback.host/index.html?...`) — the main JS context of the Steam UI
- `Steam` (main window)
- Menu windows: `Store/Library/Community/Profile Supernav`, `Account Menu`, `Notifications Menu`, `Root Menu`s

Note: many targets have a URL of `about:blank?createflags=...`; targets will need to be matched by `title` and `type`, not by URL.

## Security findings
1. **The port is fixed (8080) and cannot be randomized.** The flag file lets Steam choose the port. The earlier "random port" proposal cannot be implemented this way. An alternative needs to be researched.
2. **`--remote-allow-origins=*`** is supplied by Steam. While the flag file exists and Steam is running, any local process on the machine can run code in the Steam UI through CDP. This is outside RuSteam's control; it must be stated clearly to the user, and the flag file should only be left in place when needed.
3. **Port conflict:** 8080 is a common development port. If another program holds 8080, Steam may be unable to open the debug port; RuSteam should detect this and report a clear error.
4. **The flag file already existed on this machine independently of RuSteam** (created: 2026-12-16 19:01). If RuSteam did not create the file itself, it must not delete it ("ownership" tracking is required).
5. While the debug port is open, every session tied to the Steam account is affected; the flag file is per-client, not per-account. A secondary account (rusteamdev) protects the main account's security but does not reduce the risk of the port being open.

## Step 3 findings (CSS injection)
Test: 2026-12-16, `rusteamdev` account, no game running.

- Adding a `<style id="rusteam-style">` with `Runtime.evaluate` **works**: it succeeded on 15 of 15 page targets. `getComputedStyle(document.documentElement).filter` returned `hue-rotate(180deg)` (verified in the main `Steam` window). `uninject` removed it from all of them; a second run reported "nothing to do".
- **Steam's HTTP server ignores the `Connection: close` request and keeps the connection open.** The response has a `Content-Length:` header (with no space after the colon). Waiting for EOF led to a timeout; the client has to read exactly `Content-Length` bytes.
- Most targets are menu windows with `about:blank?…` URLs; all are `type: page`. `SharedJSContext` is also listed as `page`.
- Each newly attached CDP session to a target worked independently; no conflict with Steam's own connections was observed.
- The `<style>` added to the page exists only in memory; nothing is written to Steam's files.
- A screenshot (`Page.captureScreenshot`) did not respond while the Steam window was not visible; do not rely on it in automated tests.

## Step 4 findings (persistence, live reload)
Test: 2026-12-16, `rusteamdev` account, no game running, service mode.

- **`Page.enable` is required.** `Page.addScriptToEvaluateOnNewDocument` registers without the Page domain being enabled but **does not run**: without `Page.enable` there was no `<style>` after a page navigation, while with `Page.enable` it was present even after two consecutive navigations.
- The registration is tied to the session: it stays valid as long as RuSteam keeps the connection open, and Steam removes it when the service shuts down. For persistence, the service therefore has to stay running.
- A new target opened with `GET /json/new?about:blank` (PUT) was found within the scan interval (1 s) and received the CSS. So windows that Steam opens later are picked up.
- Live reload: within ~1–2 s of saving `theme.css`, the `hue-rotate` value changed on all targets. The old registration is removed and a new one added.
- **Menu windows (`Help Root Menu`, `Account Menu`) disappear after `Page.reload`**; Steam recreates them when needed. These targets are not suitable for the persistence test; newly created pages were used instead.
- Shutdown: the service shut itself down on Ctrl+Break, and the `<style>` disappeared from the main `Steam` window (`has:false`, `filter:none`). Console events were tested by sending them from a child process using `AttachConsole` + `GenerateConsoleCtrlEvent`.
- If the service is killed abruptly with `taskkill`/Task Manager, the shutdown cleanup does not run; it can be reverted manually with `uninject`.

## Step 5 findings (performance options)
Test: 2026-12-16, `rusteamdev`, no game running, debug build.

**Functional verification** (a `data:` test page in a newly opened blank target; the page has `animation: 5s infinite`, `transition: 2s`, `box-shadow`, `backdrop-filter: blur`, and a `<video autoplay>` fed by `canvas.captureStream()` + a scripted `play()` after 500 ms):

| Condition | video | animation/transition | shadow / blur |
| :-- | :-- | :-- | :-- |
| Control (no RuSteam) | playing | 5 s / 2 s | present / present |
| `disable_animations` | playing | **0 s / 0 s** | present / present |
| `block_background_video` | **paused, `autoplay` attribute removed** | 5 s / 2 s | present / present |
| `potato_mode` | **paused** | **0 s / 0 s** | **absent / absent** |

- The options worked independently of each other (video kept playing with animations off, and vice versa).
- `video.play()` called through `Runtime.evaluate` with `userGesture: true` was not blocked (it counts as user interaction).
- The service shut down on Ctrl+Break; the process terminated in every condition.

**CPU/memory measurement** (sum of all `steamwebhelper` processes with the same test page open, 12 s average CPU, instantaneous private memory; one measurement per condition):

| Condition | CPU | Private memory |
| :-- | :-- | :-- |
| Control | 73.4% | 1087.6 MB |
| `disable_animations` | 19.7% | 1101.1 MB |
| `block_background_video` | 68.6% | 1096.1 MB |
| `potato_mode` | 4.7% | 1097.7 MB |
| Control (repeat) | 56.0% | 1096.4 MB |

Interpretation and limits:
- The difference between the two controls (73% / 56%) shows that **measurement noise is large**; small differences (e.g. the video block) should not be treated as evidence. Large differences (56–73% → ≈20% → ≈5%) point in a consistent direction.
- The video block made no difference on this page because the test video is a cheap canvas stream; the real load comes from the spinning/blurred elements. It was **not measured** with real trailers (store page).
- **Memory:** no meaningful change with any option (±15 MB, within noise). No claim of RAM savings should be made.
### Measurement in the real Steam UI
The main Steam window was brought to the front (`Page.bringToFront`) with the library open. Sum of all `steamwebhelper` processes; the service was restarted for each condition, and the CSS was reverted on shutdown.

**Idle CPU** (UI still; 20 s average taken 20 s after the service started):

| Condition | Measurements (CPU %) |
| :-- | :-- |
| Control (no RuSteam) | 10, 11.9, 8, 9.3, 12.5, 4.8 |
| `disable_animations` | 0.2, 1.2 |
| `block_background_video` | 9.4, 0.9 (inconsistent) |
| `potato_mode` | 0.2, 0.2 |

- `disable_animations` and `potato_mode`: idle CPU consistently dropped from ≈5–12% to ≈0–1%. Even at idle, there is an animation running continuously in the Steam UI.
- `block_background_video`: the two measurements do not agree (9.4 / 0.9); since there is no video in the library, no effect is expected. The result is **unproven** and should not be counted as a difference.
- The control measurements' own range (4.8–12.5%) is wide; small differences should not be interpreted.

**Active use** (selecting a game in the library list every 700 ms, 28 s average): control 85.2% and 71.2%; `disable_animations` 70.2% / 67.6%; `block_background_video` 65.8% / 67.8%; `potato_mode` 65.7% / 63.7%. That the video block came out low even in this test suggests that most of the difference is **order/temperature/noise**; it cannot be said that the options give a gain during active use.

**Memory:** No meaningful difference with any option. At idle it is in the 1205–1270 MB range, with control and option measurements interleaved (e.g. control 1221 MB, potato 1229 MB). In long tests, total memory drifted from 1350 to 1600 MB over time (as game images loaded); this drift is independent of the conditions.
The memory cost of the service keeping 15 CDP sessions open is not measurable (≈±15 MB, within noise).

### Video block on a real store page
`store.steampowered.com/app/...` (has 5 `<video>` elements), after the page was reloaded:

| Condition | Playing | `autoplay` attribute |
| :-- | :-- | :-- |
| No RuSteam | 1 (at 3.8 s) | 4 |
| `potato_mode` | 0 | 0 |

Visual check: with RuSteam active, the trailer sits at 0:00 with the play icon showing; the library layout was not broken by `potato_mode` (only the blurred transition under the game title and the button shadows went away).

## Step 6 findings (version lock)
Test: without touching the real Steam, by pointing `steam_path` at a fake folder (only `steam.exe` + `package\steam_client_win64.manifest`). The service was connected to the real Steam (8080); it read the version from the fake manifest.

| Step | Fake build | Expected | Result |
| :-- | :-- | :-- | :-- |
| 1 | `1` (untested) | no injection | no `<style>` |
| 2 | `1794536281` (tested) | injection | `<style>` present (within ≤13 s) |
| 3 | `1794536999` (Steam "updated") | rollback | `<style>` removed |
| 4 | `1794536281` | return | `<style>` came back |
| 5 | service shut down | cleanup | no `<style>` |

- `status`: the block / warn / allowed_builds / off modes and an unreadable manifest were labeled correctly. `inject` was refused on a blocked build; `uninject` was unaffected.
- The version polling interval is 10 s. Triggering on a real Steam update was **not tried** (we can't update Steam); only a manifest change was simulated.
- Important: Steam may change the manifest after writing the update to disk but **before restarting**. In that case RuSteam reverts the injection from the running (old) UI; after the restart it stays blocked on the new version too. This behavior errs on the safe side, but it was not verified during a real update.

### `potato_mode` on community and profile pages (visual check)
- **Community home page:** screenshots with `potato_mode` on/off are so similar that they cannot be told apart by eye; the layout was not broken.
- **Profile edit page:** the first comparison was inconclusive: in the second screenshot the name field was different (`rusteam45` → `ruSteamDev`) and "Favorite Group" was missing from the left menu. The user was typing the profile name by hand at that moment; the difference comes from user interaction, not from RuSteam (RuSteam does not touch the fields).
- **Profile page (retest):** with no user interaction, the same profile page with RuSteam off/on: the two screenshots cannot be told apart by eye, and the layout is the same.

## Step 7 findings (game artwork)
Test: 2026-12-16, Stardew Valley (413150); every step was done through Steam's own API and then reverted.

- `SteamClient.Apps` has `SetCustomArtworkForApp`, `ClearCustomArtworkForApp`, `SetCustomLogoPositionForApp`, `ClearCustomLogoPositionForApp`. They work on the `SharedJSContext` target.
- `SetCustomArtworkForApp(appid, base64, "png"|"jpg", assetType)` returns a `Promise`; Steam writes the file under `userdata\<account>\config\grid\`. **Verified mapping** (from the resulting file names):

| assetType | File | Type |
| :-- | :-- | :-- |
| 0 | `413150p.png` | portrait cover (`portrait`) |
| 1 | `413150_hero.png` | hero |
| 2 | `413150_logo.png` | logo |
| 3 | `413150.png` | landscape cover (`landscape`) |
| 4, 5, 6 | — | **rejected** (`{result: 2, message: ""}`), with both `png` and `jpg` |

- So a **custom icon cannot be set with this API**; it is not supported.
- The artwork appeared **immediately** (Steam was not restarted): the hero changed to the green test image, and the logo to the text "LOGO". `ClearCustomArtworkForApp` deleted all the files and the UI went back to the default artwork (verified with a screenshot).
- The `grid` folder is created by Steam on first use; an empty folder remains after clearing.
- When the API rejects a call, it throws a `{result, message}` object rather than an `Error`; RuSteam turns this into a readable error message.
- Invalid inputs (nonexistent file, non-PNG/JPEG content, unknown type, invalid appid) are rejected without sending a request to Steam.

## Phase 1 findings (in-Steam UI)
Test: 2026-12-16, rusteamdev, real Steam.

- **Bridge:** `Runtime.enable` + `Runtime.addBinding {name: "rusteamBridge"}` added `window.rusteamBridge(text)` to the page; calls arrived as `Runtime.bindingCalled` events, and replies went back via `Runtime.evaluate` calling `window.__rusteamUi.onReply(...)`. No extra port. The binding stays on the page until it is reloaded (even after the service shuts down, `typeof window.rusteamBridge === "function"`); it is harmless, just a global function.
- **Navigation row structure:** Each top tab (STORE, LIBRARY, ...) is a single-child chain inside a container `div`; the text leaf has `text-transform: uppercase`. The class names are per-build hashes (`_19axKc...`), so tabs are located by **structure, not class name** (the common parent above, carrying ≥3 uppercase items). The active tab is distinguished by `::after` (a 3 px blue bar) and the `#1a9fff` text color; this highlight is dimmed while the panel is open.
- **End-to-end verification:** tab added → clicking opened the panel (4 cards) → the Potato switch was written to `config.toml` and the CSS applied instantly → the panel **stayed open** when a setting changed (the UI script is not reinstalled if it is the same version; on the first attempt every setting change closed the panel) → "Clear memory": 1.20 → 1.13 GB (−73 MB) → theme selection applied instantly → after Ctrl+Break the tab, panel, styles and global were removed.
- **Memory measurement (panel):** private memory is shown via `sysinfo` (`virtual_memory`), and physical memory separately as (`memory`). At idle ≈1.2 GB private / ≈520 MB working set, 8 `steamwebhelper` processes.
- **Memory analysis** (experiments run to inform a decision): all Steam windows share **a single renderer** process (≈480 MB; the JS heap is only ≈74 MB); the GPU process is ≈480 MB; a separate renderer for store/community is ≈67 MB. `HeapProfiler.collectGarbage`: −39 MB. `Memory.simulatePressureNotification(critical)`: −91 MB (7%), did not refill for 30 s. `EmptyWorkingSet` (8 processes): working set 791 → 50 MB, **private memory unchanged**; after 20 s it had only climbed back to 66 MB. The real-world benefit of working-set trimming under genuine RAM pressure was **not measured**; Windows does this on its own under low RAM anyway.

## Consoleless app findings (`rusteam.exe`)
Test: 2026-12-16, rusteamdev, real Steam (the flag already existed and the port was open; the first-run question `autostart_asked` was skipped by marking it in advance).

- The build output uses the **GUI subsystem** (PE `Subsystem = 2`); `rusteam-core.exe` is console (3). While the process runs, the window handle is 0 and there is no console.
- The log is written to the `rusteam.log` file.
- **Single-instance protection** (named mutex): the second launch exited immediately with code 0, and the first instance was unaffected.
- The tab appeared, and the **"Start with Windows"** and **"Quit RuSteam"** rows showed up in the panel.
- The "Start with Windows" switch wrote the `HKCU\...\Run\RuSteam` value (full quoted path) and deleted it when turned off; after the test the registry was as before.
- The "Quit RuSteam" button terminated the service with exit code 0; the tab, panel and styles were gone from Steam.
- **Not verified:** (1) The first-run flow with real dialogs (enabling debug mode, restarting Steam): the logic was verified in unit tests with a fake environment (creating/reverting the flag, not restarting while a game is running, port conflict, one-time question), but a real Steam restart was **not tried**. (2) Auto-start at Windows sign-in.

## Not yet verified
- When exactly the manifest changes during a real Steam update (during download, or on restart).
- The effect of `potato_mode` on the layout of other form pages such as Settings.
- Does a Steam update delete the flag file?
- Does the service reconnect on its own when Steam is restarted? (Unit tests cover the port closing and reopening; not tried on real Steam.)
- The effect of staying attached to the Steam UI while a game is running (especially one with anti-cheat): to be handled in v0.2 with anti-cheat detection.
- Do target IDs change after Steam is restarted? (Most likely yes)
- The effect of Potato Mode on the total RAM of `steamwebhelper` (measurement to be done).


---

## Phase 2 findings (memory, anti-cheat, game tools, library)

Environment: Windows 10, Steam build `1797451042` (CEF Chrome/126), account `rusteamdev`. Measurements are from a single machine; they indicate direction.

### "RuSteam not showing" after Steam auto-updated
Steam updated itself to build `1797451042`; since this build was not on the tested list, the version lock (`block`) silently stopped injection.
Fix: the build was tested and added to `TESTED_BUILDS`; in addition, the GUI app now asks **"Try anyway?"** on a blocked build and, if the answer is yes, writes it to `allowed_builds`.

### A memory limit via Job Object is not possible
- 6 of the 7 `steamwebhelper` processes are already in Chromium sandbox Job Objects: `AssignProcessToJobObject` → `ERROR_ACCESS_DENIED (5)`.
- When a working-set limit is applied as a hard limit (`SetProcessWorkingSetSizeEx` + `HARDWS_MAX_ENABLE`), a process that exceeds the limit gets `1816 (ERROR_NOT_ENOUGH_QUOTA)`.
- EcoQoS (`SetProcessInformation`, `ProcessPowerThrottling`) works on all processes.

### A permanent hard limit is expensive
With the working set pinned at 300 MB, page faults were ≈ 3.5k/s; at 150 MB, 300–22,000/s and CPU +10–20%, with JS timing unchanged.
For this reason the limit is applied **only while a game is running** and is lifted when the game ends or RuSteam exits.

### Sleep mode (real Steam)
When active, physical memory 476 → 86 MB (per-process limit 96 MB, 7 processes, EcoQoS). Private memory (commit ≈ 930 MB) does not drop.
With an anti-cheat game (GTA V Enhanced, BattlEye), AC Safe Mode kicked in and no intervention was made. The limit was reverted on game exit and on shutdown.
Test hook (debug builds only): `RUSTEAM_FAKE_RUNNING_APP_FILE`.

### `Memory.simulatePressureNotification`
−0…−90 MB, variable.

### Launch flags
- `-cef-disable-gpu-compositing` is **forwarded** by Steam (`--disable-gpu-compositing` on the webhelper command line). GPU process ≈ 224 → 107 MB; in two repeated measurements total private memory went 977/968 → 738/812 MB, but physical memory went 810/802 → 880/1027 MB (it rose). The CPU measurement is invalid: the measurement window coincided with Steam's startup load (meaningless values like 22–160%), so there is **no claim** about CPU cost.
- `--renderer-process-limit=2` is **not forwarded** (absent from the command line); in the trial, private memory was 1167 MB with 3 renderers.

### Anti-cheat detection
EAC/BattlEye via file signatures in the game folder (depth ≤ 3), Vanguard via the `vgc.exe` process; if the install folder is unknown, no intervention is made. Verified on real games: Brawlhalla, GTA V Enhanced (BattlEye), Gamble With Your Friends, DDNet, McOsu. There is no local trace for VAC; a store category query does not exist yet.

### PCGamingWiki
- `cargoquery` now requires a bot-password login (anonymous use is not possible).
- What works anonymously: `action=idlookup&field=steamappid` (Steam appid → page name) and `action=parse&prop=wikitext`. RuSteam parses the `{{Video}}` and `{{Game data/saves}}` templates with these two.
- The data is CC BY-NC-SA 3.0; a meaningful `User-Agent`, a local cache (14 days), ≤ 60 requests per minute. On real Steam, the Stardew Valley card and the save location (`%APPDATA%\StardewValley\Saves`) were verified.

### SteamGridDB
API v2 (`/games/steam/{id}`, `/grids|heroes|logos/game/{id}`, `Authorization: Bearer`). The client downloads only from `https://*.steamgriddb.com` addresses, without following redirects, and converts every image to PNG. No CSP violation event was seen on the Steam page when loading thumbnails through `<img>`. **Not tested end-to-end with a real API key.**

### In-Steam APIs (`SharedJSContext`)
`SteamClient` in the main "Steam" window is restricted; the full API is on the `SharedJSContext` target.
- `SteamClient.Apps.SetAppAutoUpdateBehavior(appid, 1)` writes `"AutoUpdateBehavior" "1"` to the manifest (delayed, ≈ 1–3 s). **It cannot write if the manifest is read-only**; so the setting is applied first, then the lock.
- `SteamClient.Downloads.PauseAppUpdate/ResumeAppUpdate/…` and `downloadsStore.LocalDownloadOverview` (`update_state`, `paused`, `update_appid`) exist; when idle, `update_state = "None"`.
- `collectionStore.NewUnsavedCollection(name, undefined, [])` + `AddApps(appOverview[])` + `await Save()` creates a collection; `Delete()` removes it. (Passing appids as the third argument does not add the apps; `AddApps` wants overview objects.)
- After `appDetailsStore.RequestAssociationData(appid)`, `GetAppData(appid).associationData.rgFranchises` gives the franchise names.
- On an open game page, the main window's page URL contains a `/library/app/<appid>` trace; for now RuSteam extracts the appid from the path of the largest Steam image on screen.

### Update freezer
Steam setting + read-only `appmanifest_<id>.acf`: with a read-only manifest, **the game starts normally** (tried with DDNet); as a side effect, `LastPlayed` cannot be written to the manifest. Since no real update was awaited, "does it actually block the update" is **not verified**; that is why the third layer (pause if it gets queued) exists.

### Packaging
The former Inno Setup installer (replaced by `crates/rusteam-installer`; per-user, `/VERYSILENT` install + uninstall tried): the "Start with Windows" entry was written at install and removed at uninstall, and the user's own debug flag was preserved. Portable zip: with `portable.flag`, the settings were created next to the exe.

## Still not verified (current)
- The SteamGridDB live API.
- Pause/resume on a real download; sleep/shutdown when it finishes (the power action was deliberately not tested).
- A read-only manifest actually blocking a real update.
- Automatic backup on game exit working end-to-end with a real game.
- The store category query for VAC (not implemented).

### Which game page is open (game tools button)
The main window's content is a separate view whose target URL always reflects the active tab: the library exposes a tracking target ending in `/library/app/<id>` and the store target is `https://store.steampowered.com/app/<id>/...`; only one of them exists at a time. RuSteam reads the app id from these target URLs (`current_app` bridge command). The earlier approach (largest Steam artwork on screen) failed whenever two artworks were similarly large or custom artwork was used. Verified: the button appears for all 19 library games of the test account and on a store app page.

## v0.1.2 findings (Steam menu, panel window, Community palette)
Test: 2026-12-19, Windows 10, Steam build `1797451042`, CEF Chrome/126, Turkish UI.

- **The top-left Steam menu is a separate popup target** titled `Steam Root Menu` (like `Account Menu`, `Help Root Menu`, ...). It exists even while hidden, its DOM stays between openings, and it is on `https://steamloopback.host`. Its content is `#popup_target` with `div[role=menuitem]` rows separated by `<hr>`; the last row is *Exit* and the one before it is *Settings*, so a row is found by position, not by its (translated) label. A cloned row keeps Steam's hover style, but its React click handler is not cloned, so we add our own.
- **Main window and popups share one origin** (`steamloopback.host`), so a `BroadcastChannel` reaches the main window from the menu popup without a new bridge. `SteamClient.Window.HideWindow()` closes the menu popup.
- **Community/Profile pages are native views**, separate page targets (e.g. `Steam Topluluğu`, `https://steamcommunity.com/`), with no element in the main window's DOM. A `position: fixed` panel in the main window is hidden behind them; `z-index` cannot help.
- **`window.open` from the main window returns `null`, but works through `window.opener`** (SharedJSContext), which is how Steam opens its own windows: `about:blank?createflags=4114&minwidth=..&minheight=..&centerOnBrowserID=<main browser id>` with features `width,height,resizeable,status=0,toolbar=0,menubar=0,location=0` (`4114` is what Steam's Settings window uses; see `CreatePopup` in Steam's `chunk~1fa4b8f2ff.js`). The window is created hidden and frameless: call `popup.SteamClient.Window.ShowWindow()`, draw a title bar with `-webkit-app-region: drag` and close it with `SteamClient.Window.Close()`. The popup has the loopback origin, so the main window can build its DOM and keep the event handlers and the bridge itself.
- **Community stylesheets are cross-origin** (17 of 20 on the home page): `sheet.cssRules` throws, and `fetch(href, {mode: 'cors'})` fails. The CSS domain works: `CSS.enable` replays `CSS.styleSheetAdded` for existing sheets, `CSS.getStyleSheetText` and `CSS.setStyleSheetText` read and rewrite them. Remapping is done by the page's palette engine on a constructed `CSSStyleSheet`, so selectors that look like colours (`#fade`) are never changed; sheets with `@import` are skipped. Verified with *Midnight Purple*: the body background changed `rgb(27, 40, 56)` → `rgb(39, 29, 54)`, and quitting RuSteam restored it.
- **A page can set `document.title = "Steam"`.** Roles are therefore decided from the title *and* the target URL; pages loaded from the web never get the bridge.
- Steam's own windows list `about:blank?createflags=...` as their target URL, even though their real location is `steamloopback.host`.
