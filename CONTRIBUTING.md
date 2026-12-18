# Contributing

Thanks for helping. RuSteam is Windows-only (it uses the registry, Win32 APIs and Steam's Windows client), so building and testing needs Windows 10/11.

## Build and test

Requirements: Rust **1.88 or newer** (the minimum supported version, see `rust-version` in `Cargo.toml`).

```powershell
cargo build
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`fmt`, `clippy` (with warnings as errors) and `test` must all pass; CI runs the same checks.
Tests must never touch a real Steam installation, the registry or the network. Use the existing fakes (`steam::testing` and `net::testing` in `rusteam-core`, `testing` in `rusteam-injector`) and temporary folders.

## Guidelines

- Local components are pure Rust; the injected layer is plain CSS/JS.
- Anything that writes to a real Steam install must be explicit and reversible.
- Never delete files RuSteam did not create. When in doubt, default to off.
- Release builds use `panic = "abort"`, so avoid `unwrap`/`expect` on runtime data; return an error instead.
- Keep pull requests small and focused, and explain what changed and why.
- Documentation, comments and messages are in English.
- RuSteam is licensed under GPL-3.0-only; contributions you submit are licensed the same way. Do not add code under a license that is incompatible with GPL-3.0.
- To add a language, add a block to `crates/rusteam-injector/assets/i18n.js` with the same keys as `en`, and a matching block in `crates/rusteam-installer/src/i18n.rs`.

## Reporting security issues

Do not open a public issue; follow [`SECURITY.md`](SECURITY.md).
