# Code signing

RuSteam's executables are currently **unsigned**. That is the main reason Microsoft Defender's machine-learning
heuristics sometimes flag `rusteam.exe` as a false positive (for example `Behavior:Win32/Persistence.A!ml`): an
unsigned program that can start with Windows and talks to another program's debug port looks suspicious to them.

A signature does not make a program "safe" by itself, and a brand-new certificate starts with little reputation, so
warnings may fade over weeks rather than instantly. It is still the proper fix, together with a false-positive report.

## Code signing policy

Releases are unsigned.

**Application status:** the SignPath Foundation application of 24 December 2026 was declined because the project is not
widely known yet (no problem was found with the project itself). It can be submitted again later.

**Team roles** (multi-factor authentication is required for GitHub and SignPath access):

| Role | Member |
| :-- | :-- |
| Author | [RuSteamDev](https://github.com/RuSteamDev) |
| Reviewer | [RuSteamDev](https://github.com/RuSteamDev) |
| Approver | [RuSteamDev](https://github.com/RuSteamDev) |

**Signed artifacts.** Only files built by CI from this repository are submitted for signing:

| Artifact | Status |
| :-- | :-- |
| `RuSteam-<version>-setup.exe` | Would be signed in CI after a future approval. |
| `rusteam.exe`, `rusteam-core.exe` (inside the installer and the portable zip) | Planned; needs the two-stage flow described below. |

**Privacy.** RuSteam has zero telemetry. The network requests it makes, including the update check that is on by default,
are listed in the [Privacy Policy](../PRIVACY.md).

## Options

1. **SignPath Foundation (free for open source).** Apply at <https://signpath.org/foundation>. Typical requirements:
   an OSI-approved license, a public repository with build automation, no bundled proprietary components, and a
   documented release process. RuSteam already builds in CI (`.github/workflows/release.yml`). Once approved, signing
   runs inside SignPath; the private key never leaves their HSM. Check the current terms on their website.
2. **A commercial or "open source" certificate** from a public CA (for example Certum's open-source code-signing
   certificate, or an OV/EV certificate), or Microsoft's Trusted Signing service where it is available for your country.
   Prices and eligibility change; compare before buying.
3. **Self-signed certificates do not help users.** Windows and Defender do not trust them, so they are only useful for
   testing the signing pipeline on your own machine.

## Signing in CI (SignPath)

`.github/workflows/release.yml` has three steps that sign the installer with SignPath and rewrite `SHA256SUMS.txt` from the
signed file. They are skipped until you set the repository **variable** `SIGNPATH_ORGANIZATION_ID` and the **secret**
`SIGNPATH_API_TOKEN`, and the SignPath project uses the slugs `rusteam` and `release-signing` (change them in the workflow if
yours differ). The in-app update does not depend on Authenticode: it uses the minisign signature described below.

Only the installer is signed in CI today. The two-stage flow (sign `rusteam.exe` and `rusteam-core.exe`, build the installer
around them, then sign the installer) needs `scripts/dist.ps1` split in two and is not done yet.

## Self-update signature

The in-app updater trusts one minisign (Ed25519) key. It is separate from Authenticode and costs nothing.

1. On your own PC: `cargo install rsign2 --version 0.7.0 --locked`, then `rsign generate -E -W -p rusteam.pub -s rusteam.key`.
2. Paste the second line of `rusteam.pub` as a new line in `crates/rusteam-core/update_key.pub` and commit it.
3. Store the whole `rusteam.key` file as the repository secret `RUSTEAM_UPDATE_KEY`: `Get-Content rusteam.key -Raw | gh secret set RUSTEAM_UPDATE_KEY`.
4. Keep an offline copy of `rusteam.key` and delete the one on disk. Anyone who has it can push code to every user; if it is lost or leaked, ship a new public key in a release that users install by hand.

The release workflow then publishes `RuSteam-<version>-portable.zip.minisig`. Without the secret a release has no signature and the updater refuses it.

## Signing a local build

`scripts/dist.ps1` signs the executables and the installer (the uninstaller is a copy of it) when a certificate file is provided:

```powershell
$env:RUSTEAM_SIGN_PFX      = 'C:\path\to\certificate.pfx'
$env:RUSTEAM_SIGN_PASSWORD = '...'      # never commit this
powershell -ExecutionPolicy Bypass -File scripts\dist.ps1
```

It needs `signtool.exe` from the Windows SDK and uses SHA-256 with a DigiCert timestamp. Without the variables the packages are
built unsigned as before. Verify a result with `signtool verify /pa /v RuSteam-<version>-setup.exe`.

## After signing

- Report any remaining false positive at <https://www.microsoft.com/wdsi/filesubmission> ("Software developer").
- Keep publishing `SHA256SUMS.txt` so users can verify downloads.