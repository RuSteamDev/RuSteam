# Security

RuSteam is a tool that injects code into Steam's UI layer. For this reason, security principles are part of the project.

## Security principles

- Game processes (`.exe`, `.dll`, memory, DirectX/Vulkan) are never touched.
- Injection targets only the Steam UI layer (`steamwebhelper` / CEF).
- The CEF debug port is used only over `127.0.0.1`.
- Paths coming from the config (`steam_path`, `theme.active`) are validated; nothing outside `themes/` can be reached.
- Every change made in the Steam directory is made with the user's consent and can be reverted.
- Release files are built on GitHub Actions and published with SHA-256 checksums.

## Known limitations

- The application is not digitally signed; Windows SmartScreen may show a warning.
- Modding the Steam UI is a gray area under Valve's terms of use. RuSteam touches nothing in games that use anti-cheat, but a "zero risk" guarantee is not given.

## Reporting a vulnerability

If you find a security vulnerability, please do not open a public issue. Use GitHub's private vulnerability reporting (**Security > Report a vulnerability**) on the repository (it will be enabled when the repository is published). If that is not available, email <rusteam45@gmail.com> instead.

Please include the following in your report:
- The affected version and your Windows version
- Step-by-step reproduction instructions
- Expected and actual behavior
