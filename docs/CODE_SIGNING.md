# Code signing

RuSteam's executables are currently **unsigned**. That is the main reason Microsoft Defender's machine-learning
heuristics sometimes flag `rusteam.exe` as a false positive (for example `Behavior:Win32/Persistence.A!ml`): an
unsigned program that can start with Windows and talks to another program's debug port looks suspicious to them.

A signature does not make a program "safe" by itself, and a brand-new certificate starts with little reputation, so
warnings may fade over weeks rather than instantly. It is still the proper fix, together with a false-positive report.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by
[SignPath Foundation](https://signpath.org/).

This applies once the SignPath Foundation approves the project; until then releases are unsigned.

**Application status:** submitted on 24 December 2026, approval pending. After approval, add the repository variable
`SIGNPATH_ORGANIZATION_ID` and the secret `SIGNPATH_API_TOKEN` (see [Signing in CI](#signing-in-ci-signpath)).

**Team roles** (multi-factor authentication is required for GitHub and SignPath access):

| Role | Member |
| :-- | :-- |
| Author | [RuSteamDev](https://github.com/RuSteamDev) |
| Reviewer | [RuSteamDev](https://github.com/RuSteamDev) |
| Approver | [RuSteamDev](https://github.com/RuSteamDev) |

**Signed artifacts.** Only files built by CI from this repository are submitted for signing:

| Artifact | Status |
| :-- | :-- |
| `RuSteam-<version>-setup.exe` | Signed in CI after approval. |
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
yours differ). The in-app updater requires this signature (signer: SignPath Foundation), so it only works for signed releases.

Only the installer is signed in CI today. The two-stage flow (sign `rusteam.exe` and `rusteam-core.exe`, build the installer
around them, then sign the installer) needs `scripts/dist.ps1` split in two and is not done yet.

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