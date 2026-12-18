# RuSteam v0.1.1 (pre-alpha)

A hardening release on top of v0.1.0, with a new installer. **From this version RuSteam is licensed under GPL-3.0-only** (v0.1.0 stays under MIT or Apache-2.0).

## Highlights

- **New native installer.** One self-contained `setup.exe` (Rust, no Inno Setup): **Install / Update**, **Repair** and **Uninstall**, per user (no administrator rights), finds your Steam folder, six languages. It upgrades an older Inno Setup install in place.
- **New logo and icon** for the executables and the installer.
- **Bug and security fixes** by [@msad12](https://github.com/msad12) ([#1](https://github.com/RuSteamDev/RuSteam/pull/1)): safe save restores, process checks before tuning, debug flag ownership, large image limits, a hardened Steam connection, and a release process that only publishes after the checks pass.
- **3 new themes**: Arctic Teal, Crimson Dusk and Desert Sand (13 bundled themes in total).
- **Keyboard access** for the RUSTEAM tab and the game tools window.

The full list is in [`CHANGELOG.md`](https://github.com/RuSteamDev/RuSteam/blob/main/CHANGELOG.md).

## Downloads

| File | Description |
| :-- | :-- |
| `RuSteam-0.1.1-setup.exe` | Per-user installer and uninstaller (no admin rights) |
| `RuSteam-0.1.1-portable.zip` | No installation; settings stay next to the exe |
| `SHA256SUMS.txt` | Checksums |

## Good to know

- Windows 10/11 and the official Steam client are required.
- RuSteam is unsigned, so Microsoft Defender may show a false-positive warning (see the README).
- While Steam's debug flag is active, local programs can reach Steam's debug port (`127.0.0.1:8080`). Read the [Security section](https://github.com/RuSteamDev/RuSteam#security).
