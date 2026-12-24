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

## Local System API & Dependency Transparency
- **`sysinfo`:** Used locally to read `steamwebhelper.exe` memory usage (RAM monitoring), to list running processes (to see whether Steam, a game or an anti-cheat is running) and to read the Windows version. Process and memory data never leave the device; the Windows version is only pre-filled into the GitHub issue link when you press a feedback button.
- **`Win32_UI_Input_KeyboardAndMouse` (`GetLastInputInfo`):** Used solely to read the OS idle timestamp so the Idle Download Manager knows when the user is AFK. RuSteam never logs, hooks, or records keystrokes or mouse clicks.

## Custom CSS Sandboxing
Theme CSS is untrusted. Before it reaches Steam it is read the way a browser reads it (comments removed, escapes decoded, case ignored) and the whole theme is **refused** if it contains:
- `@import`,
- `url(...)` holding anything but `data:` or `#fragment` (so no remote, protocol-relative, relative or `var()` targets),
- `image-set()`, `image()` or `src()`,
- `expression()`, `-moz-binding` or `behavior`.

Nothing is rewritten; the previous theme stays in effect. This stops a theme from sending data off the machine or running script. It does not stop a theme from hiding or imitating parts of the interface.

## Anti-cheat and file safety
- A game's anti-cheat is judged from its folder, running processes and the notice on its Steam store page. For such games RuSteam refuses to freeze updates or restore saves and does not apply Sleep Mode.
- Save paths come from PCGamingWiki and are not trusted: network (`\\host\share`) paths and paths that would select a whole profile, `Documents`, `AppData` or a drive are ignored.
- "Series: ..." collections are changed or deleted only if RuSteam created them (their IDs are kept in `state.toml`).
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
