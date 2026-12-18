# Code signing

RuSteam's executables are currently **unsigned**. That is the main reason Microsoft Defender's machine-learning
heuristics sometimes flag `rusteam.exe` as a false positive (for example `Behavior:Win32/Persistence.A!ml`): an
unsigned program that can start with Windows and talks to another program's debug port looks suspicious to them.

A signature does not make a program "safe" by itself, and a brand-new certificate starts with little reputation, so
warnings may fade over weeks rather than instantly. It is still the proper fix, together with a false-positive report.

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