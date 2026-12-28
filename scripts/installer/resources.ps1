# Puts what the installer carries beside the app into target/bundle-resources, where src-tauri/tauri.release.conf.json
# takes it from: PostgreSQL and THIRD-PARTY-NOTICES.txt. Needs the UI packages ("just setup") and cargo-about.
#
# Usage: pwsh scripts/installer/resources.ps1 [-Postgres <folder made by scripts/postgresql/fetch.ps1>]
param([string] $Postgres)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$resources = Join-Path $root 'target/bundle-resources'
$carried = Join-Path $resources 'postgresql'
$rustNotices = Join-Path $resources 'rust-notices.txt'

if (Test-Path -LiteralPath $resources) { Remove-Item -Recurse -Force -LiteralPath $resources }
New-Item -ItemType Directory -Force -Path $resources | Out-Null
if ($Postgres) {
    Copy-Item -Recurse -LiteralPath $Postgres -Destination $carried
} else {
    & (Join-Path $root 'scripts/postgresql/fetch.ps1') -Destination $carried
}

Push-Location $root
try {
    # Every crate first, so cargo-about reads their licences without going online.
    cargo fetch --locked
    cargo-about generate --offline --locked -m src-tauri/Cargo.toml -c scripts/installer/about.toml `
        -o $rustNotices scripts/installer/about.hbs
    node ui/scripts/notices.mjs --postgres $carried --rust $rustNotices `
        --out (Join-Path $resources 'THIRD-PARTY-NOTICES.txt')
} finally {
    Pop-Location
}
