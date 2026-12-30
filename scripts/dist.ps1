# Builds the RuSteam release packages: the single-file installer (crates\rusteam-installer) and the portable zip.
# Usage:  powershell -ExecutionPolicy Bypass -File scripts\dist.ps1
# Output (written to the project root): RuSteam-<version>-setup.exe, RuSteam-<version>-portable.zip, SHA256SUMS.txt
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$versionMatch = Select-String -Path 'Cargo.toml' -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
if (-not $versionMatch) { throw 'Could not read the version from Cargo.toml.' }
$version = $versionMatch.Matches[0].Groups[1].Value
Write-Host "Building RuSteam $version ..."
# The installer embeds these two executables, so it is built last (below), once they are staged and signed.
cargo build --release -p rusteam-core --locked
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

# Optional code signing. Set RUSTEAM_SIGN_PFX (path to a .pfx) and RUSTEAM_SIGN_PASSWORD to sign the executables,
# and the installer (which also becomes the uninstaller) with signtool.exe (Windows SDK). Without them the packages are built unsigned.
# See docs/CODE_SIGNING.md.
$signtool = $null
$signing = $env:RUSTEAM_SIGN_PFX -and (Test-Path $env:RUSTEAM_SIGN_PFX)
if ($signing) {
  $signtool = (Get-Command signtool -ErrorAction SilentlyContinue).Source
  if (-not $signtool) {
    $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Recurse -Filter signtool.exe -ErrorAction SilentlyContinue |
      Where-Object { $_.FullName -match '\\x64\\' } | Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
  }
  if (-not $signtool) { throw 'RUSTEAM_SIGN_PFX is set but signtool.exe was not found (install the Windows SDK).' }
}
function Sign-File([string]$path) {
  if (-not $signing) { return }
  & $signtool sign /f $env:RUSTEAM_SIGN_PFX /p $env:RUSTEAM_SIGN_PASSWORD /fd sha256 /tr http://timestamp.digicert.com /td sha256 /d 'RuSteam' $path
  if ($LASTEXITCODE -ne 0) { throw "signing failed: $path" }
}

$stage = Join-Path $root 'target\dist-staging'
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null
foreach ($f in 'rusteam.exe', 'rusteam-core.exe', 'update.exe') {
  if (-not (Test-Path "target\release\$f")) { throw "target\release\$f was not produced by the build." }
  Copy-Item "target\release\$f" $stage
}
foreach ($f in 'rusteam.exe', 'rusteam-core.exe', 'update.exe') { Sign-File (Join-Path $stage $f) }
Copy-Item 'themes' (Join-Path $stage 'themes') -Recurse
foreach ($f in 'README.md', 'CREDITS.md', 'THIRD_PARTY_NOTICES.md', 'CHANGELOG.md', 'LICENSE') { Copy-Item $f $stage }

# Remove artifacts of older builds so the project root only holds the current release files.
Get-ChildItem $root -File | Where-Object { $_.Name -match '^RuSteam-.*-(setup\.exe|portable\.zip)$' -or $_.Name -eq 'SHA256SUMS.txt' } | Remove-Item -Force

# Portable build: portable.flag keeps config.toml, themes\ and the log next to the exe.
$portable = Join-Path $root 'target\dist-portable'
if (Test-Path $portable) { Remove-Item $portable -Recurse -Force }
Copy-Item $stage $portable -Recurse
Set-Content -Path (Join-Path $portable 'portable.flag') -Value 'This file makes RuSteam portable: config.toml, themes\ and the log are kept in this folder.' -Encoding ASCII
$zip = Join-Path $root "RuSteam-$version-portable.zip"
Compress-Archive -Path (Join-Path $portable '*') -DestinationPath $zip
if (-not (Test-Path $zip)) { throw "Portable zip was not created: $zip" }
Remove-Item $portable -Recurse -Force

# Installer: one standalone exe with the staged (and signed) files embedded; its build.rs fails if rusteam.exe or
# rusteam-core.exe is missing from the folder. The uninstaller it leaves behind is a copy of this signed file.
$env:RUSTEAM_PAYLOAD_DIR = $stage
cargo build --release -p rusteam-installer --locked
$installerBuild = $LASTEXITCODE
Remove-Item Env:RUSTEAM_PAYLOAD_DIR
if ($installerBuild -ne 0) { throw 'installer build failed' }
$setup = Join-Path $root "RuSteam-$version-setup.exe"
Copy-Item 'target\release\rusteam-installer.exe' $setup -Force
if (-not (Test-Path $setup)) { throw "The installer was not created: $setup" }
Sign-File $setup
Remove-Item $stage -Recurse -Force

Get-ChildItem $root -File | Where-Object { $_.Name -match '^RuSteam-.*-(setup\.exe|portable\.zip)$' } | ForEach-Object {
  '{0}  {1}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
} | Set-Content (Join-Path $root 'SHA256SUMS.txt') -Encoding ASCII
Write-Host "Done. Files in ${root}:"
Get-ChildItem $root -File | Where-Object { $_.Name -match '^RuSteam-|^SHA256SUMS' } | Select-Object Name, @{n='MB';e={[math]::Round($_.Length/1MB,2)}}
