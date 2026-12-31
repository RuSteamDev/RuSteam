# Privacy Policy

RuSteam is local-first and has **zero telemetry**. It has no server of its own, no account, no usage analytics, no
crash reporting and no advertising.

## What is not collected

RuSteam and its authors do not collect personal data, Steam credentials or usage analytics. RuSteam never asks for your
Steam password.

## What stays on your computer

Settings (`config.toml`, including your SteamGridDB API key if you add one), `state.toml`, caches, logs and save backups
are stored locally, or in the backup folder you choose (if that folder is synced, for example by OneDrive, your sync
provider receives the copies). To read your library and find save folders, RuSteam reads local Steam files and settings.
It talks to Steam's interface through the debug port on `127.0.0.1`.

## Network requests

RuSteam's own requests use HTTPS and go only to the services below. Like any web request, each one shows your IP address
to that service.

| Service | When | What is sent |
| :-- | :-- | :-- |
| GitHub (`api.github.com`) | **Automatically**, at most once per start, to check for a newer release. On by default; you can turn it off in the settings panel (`[updates] check = false`). | A plain request for the latest release. |
| GitHub (`github.com`, `githubusercontent.com`) | When you press **Update**. | A download request for the installer and its checksums. |
| PCGamingWiki (`pcgamingwiki.com`) | When you open a game tools feature that needs game data, and for save backups, including automatic backups if you enabled them. | The Steam app ID or wiki page name of the game. |
| Steam Store (`store.steampowered.com`) | When you freeze a game's updates or restore its saves, and when a game starts while Sleep Mode is on. Cached for a week. | The Steam app ID of the game. |
| SteamGridDB (`steamgriddb.com` and its subdomains) | When you add your API key or search for and apply artwork. | Your API key, the Steam app ID and the artwork you pick. |
| HowLongToBeat (`howlongtobeat.com`) | Only if you turn on **HowLongToBeat times**, when a game is open. Cached for 30 days. | The game's name. |
| doesitrun (`doesitrun.com`) | Only if you turn on **FPS estimate**, when a game is open. | The Steam app ID and this PC's CPU, graphics card and RAM size. |

Links you open (release notes, feedback, wiki pages) open in your web browser. The feedback link pre-fills the RuSteam
version and your Windows version on GitHub; nothing is submitted unless you submit it.

## What this policy does not cover

The Steam client and Windows make their own network requests. Theme CSS that would load remote content is refused, but
install themes only from sources you trust. GitHub, PCGamingWiki and SteamGridDB apply their own privacy policies.

## Contact

<rusteam45@gmail.com>
