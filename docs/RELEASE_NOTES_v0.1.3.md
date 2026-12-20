# RuSteam v0.1.3 (pre-alpha)

A sidebar for the settings panel, translated error messages, and a fix for theme selection.

## Highlights

- **Settings sidebar.** The panel now has a Steam-Settings-style menu on the left: General / Status, Themes & Custom CSS, Performance & Sleep Mode, and Library & Tools, in all six languages.
- **Theme selection fixed.** Choosing a theme in the panel did nothing since v0.1.2. It works again. Updating is recommended.
- **Translated errors.** Messages such as "set the backup folder first" or "there is no download right now" now follow your interface language.
- **Turkish:** "Patates Modu" instead of "Potato Modu".
- **README** now has screenshots of themes, the panel, Game tools and Task Manager.

The full list is in [`CHANGELOG.md`](https://github.com/RuSteamDev/RuSteam/blob/main/CHANGELOG.md).

## Downloads

| File | Description |
| :-- | :-- |
| `RuSteam-0.1.3-setup.exe` | Per-user installer and uninstaller (no admin rights) |
| `RuSteam-0.1.3-portable.zip` | No installation; settings stay next to the exe |
| `SHA256SUMS.txt` | Checksums |

## Good to know

- Windows 10/11 and the official Steam client are required.
- The menu entry can be clicked but is not reachable with the keyboard yet.
- RuSteam is unsigned, so Microsoft Defender may show a false-positive warning (see the README). Code signing is planned for v0.1.4.
- While Steam's debug flag is active, local programs can reach Steam's debug port (`127.0.0.1:8080`). Read the [Security section](https://github.com/RuSteamDev/RuSteam#security).
