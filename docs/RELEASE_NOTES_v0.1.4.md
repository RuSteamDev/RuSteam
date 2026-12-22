# RuSteam v0.1.4 (pre-alpha)

Keyboard shortcuts, classic layout themes, a darker installer, feedback buttons and an update notice.

## Highlights

- **Classic layouts.** The 2004, 2010 and 2013 themes now change shapes, borders and scrollbars, not only colors.
- **Keyboard shortcuts** inside Steam: `Alt+R` panel, `Alt+P` Potato Mode, `Alt+S` Sleep Mode, `Alt+G` Game tools.
- **Update notice.** RuSteam checks GitHub once per start and offers Update / Later. You can turn the check off.
- **Feedback buttons** that open a pre-filled GitHub issue.
- **Installer** with a dark title bar and dark inputs.
- **Privacy and code signing policies.**

The full list is in [`CHANGELOG.md`](https://github.com/RuSteamDev/RuSteam/blob/main/CHANGELOG.md).

## Downloads

| File | Description |
| :-- | :-- |
| `RuSteam-0.1.4-setup.exe` | Per-user installer and uninstaller (no admin rights) |
| `RuSteam-0.1.4-portable.zip` | No installation; settings stay next to the exe |
| `SHA256SUMS.txt` | Checksums |

## Code signing (SignPath)

This release is **not signed yet**. A SignPath Foundation application is planned after v0.1.4.

The in-app updater only starts an installer signed by SignPath Foundation. Until signed releases exist, you will see the
notice for a newer version, but **Update** will report an error. Download the new version from the
[Releases page](https://github.com/RuSteamDev/RuSteam/releases) instead.

## Good to know

- Windows 10/11 and the official Steam client are required.
- The menu entry can be clicked but is not reachable with the keyboard yet (`Alt+R` opens the panel).
- Microsoft Defender may show a false-positive warning because the files are unsigned (see the README).
- While Steam's debug flag is active, local programs can reach Steam's debug port (`127.0.0.1:8080`). Read the [Security section](https://github.com/RuSteamDev/RuSteam#security).
