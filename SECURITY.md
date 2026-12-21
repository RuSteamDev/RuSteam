# Security

RuSteam is a tool that injects code into Steam's UI layer. For this reason, security principles are part of the project.

## Security principles

- Game processes (`.exe`, `.dll`, memory, DirectX/Vulkan) are never touched.
- Injection targets only the Steam UI layer (`steamwebhelper` / CEF).
- The CEF debug port is used only over `127.0.0.1`.
- Paths coming from the config (`steam_path`, `theme.active`) are validated; nothing outside `themes/` can be reached.
- Every change made in the Steam directory is made with the user's consent and can be reverted.
- Release files are built on GitHub Actions and published with SHA-256 checksums.
- The page-to-Rust bridge accepts only a fixed list of commands. The page never supplies a URL to open for updates or feedback; those links are built in Rust, and the generic `open_url` command accepts only a short list of hosts.

## Updates
- RuSteam checks GitHub Releases once per start (turn it off with `[updates] check = false` or the switch in the panel). It never downloads anything until you press **Update** in the notice.
- **Upgrade-only:** a release is offered only if its version is strictly newer than the installed one. The same, older or pre-release versions are ignored, so a downgrade cannot be pushed through the updater. The comparison runs again right before the download.
- Downloads follow at most five redirects and every hop must stay on `github.com` or `githubusercontent.com` over HTTPS.
- Before the installer is started, its SHA-256 must match `SHA256SUMS.txt` from the same release, and Windows must report a valid Authenticode signature whose signer is the SignPath Foundation. Otherwise the file is deleted and nothing runs. Until releases are signed (see `docs/CODE_SIGNING.md`), the in-app **Update** button therefore refuses to install and the notice's release link is the way to update.
- The installer then asks again before it replaces anything.

## Known limitations

- The application is not digitally signed; Windows SmartScreen may show a warning.
- Modding the Steam UI is a gray area under Valve's terms of use. RuSteam touches nothing in games that use anti-cheat, but a "zero risk" guarantee is not given.

## Reporting a vulnerability

If you find a security vulnerability, please do not open a public issue. Use GitHub's private vulnerability reporting (**Security > Report a vulnerability**) on the repository (it will be enabled when the repository is published). If that is not available, email <rusteam45@gmail.com> instead.

Please include the following in your report:
- The affected version and your Windows version
- Step-by-step reproduction instructions
- Expected and actual behavior
