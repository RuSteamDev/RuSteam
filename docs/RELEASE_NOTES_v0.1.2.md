# RuSteam v0.1.2 (pre-alpha)

RuSteam now lives in Steam's own menu, and its panel and themes work on Community and Profile pages.

## Highlights

- **RuSteam is in Steam's top-left menu.** Click **Steam → RuSteam** (between *Restore game backup* and *Settings*). The RUSTEAM tab in the top bar is gone.
- **The panel opens in its own window**, always above Community, Profile and Store pages (before, those pages covered it). Opening RuSteam again brings the same window to the front.
- **Palette themes colour Community and Profile pages**, and are restored when RuSteam quits. Images, such as a profile's custom background, are not recoloured.
- **First-run callout.** A small bubble under the Steam menu tells you where to find RuSteam, in all six languages. It is shown once (`onboarding_shown` in `state.toml`), also after updating from an older version.
- **Security fix.** A web page could name itself "Steam" and receive the bridge to RuSteam. The bridge and the UI now go only to Steam's own windows. Updating is recommended.

The full list is in [`CHANGELOG.md`](https://github.com/RuSteamDev/RuSteam/blob/main/CHANGELOG.md).

## Downloads

| File | Description |
| :-- | :-- |
| `RuSteam-0.1.2-setup.exe` | Per-user installer and uninstaller (no admin rights) |
| `RuSteam-0.1.2-portable.zip` | No installation; settings stay next to the exe |
| `SHA256SUMS.txt` | Checksums |

## Good to know

- Windows 10/11 and the official Steam client are required.
- The menu entry can be clicked but, unlike the old tab, is not reachable with the keyboard yet.
- RuSteam is unsigned, so Microsoft Defender may show a false-positive warning (see the README).
- While Steam's debug flag is active, local programs can reach Steam's debug port (`127.0.0.1:8080`). Read the [Security section](https://github.com/RuSteamDev/RuSteam#security).
