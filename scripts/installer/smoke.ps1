# Smoke test of the installer, run by the Installers workflow on a fresh GitHub machine:
#
#   pwsh scripts/installer/smoke.ps1 -Setup <setup.exe> [-Renamed <setup.exe>]
#
#  1. The setup installs silently for this Windows user, into folders that do not carry the name of the app.
#  2. At the first start the app writes its settings, creates its own database, starts it and says it runs on it
#     (PostgreSQL of the pinned version on 127.0.0.1).
#  3. The setup refuses to go on while the app runs, and leaves the app running.
#  4. The app is ended as a crash or a power cut would end it, so its database is left running.
#  5. Uninstalling stops that database and keeps the data folder.
#  6. Installed again, the app starts the same database without creating another one.
#  7. With -Renamed, the same app built under another name: it updates the installed copy in place, on the same data, and
#     no shortcut and no line in Windows' list of programs keeps the old name (decision 0009).
# A graceful Quit that stops the database is proven by the engine's tests, which the checks run on Windows too.
# Any failure prints the app's log and the database's logs.
param([Parameter(Mandatory = $true)] [string] $Setup, [string] $Renamed)

$ErrorActionPreference = 'Stop'

$settings = Get-Content (Join-Path $PSScriptRoot '..\postgresql\postgresql.env') -Raw | ConvertFrom-StringData
$data = Join-Path $env:APPDATA 'TradeMirroring'
$installed = Join-Path $env:LOCALAPPDATA 'TradeMirroring'
$program = Join-Path $installed 'trade-mirroring.exe'
$startMenu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\TradeMirroring'
$leftRunning = Join-Path $data 'database\postmaster.pid'
$script:app = $null

# The app log's text. The app keeps the file open, so it is read with sharing allowed.
function Read-AppLog {
    $folder = Join-Path $data 'logs'
    if (-not (Test-Path -LiteralPath $folder)) { return '' }
    $text = foreach ($file in Get-ChildItem -LiteralPath $folder -Filter 'app.*.log' -File) {
        $stream = [IO.FileStream]::new($file.FullName, 'Open', 'Read', 'ReadWrite, Delete')
        $reader = [IO.StreamReader]::new($stream)
        try { $reader.ReadToEnd() } finally { $reader.Dispose() }
    }
    return ($text -join "`n")
}

function Fail([string] $Why) {
    Write-Output "::error::$Why"
    Write-Output '--- app log'
    Write-Output (Read-AppLog)
    Write-Output '--- database logs'
    $folder = Join-Path $data 'logs\database'
    if (Test-Path -LiteralPath $folder) {
        Get-ChildItem -LiteralPath $folder -File | ForEach-Object {
            Write-Output "- $($_.Name)"
            Get-Content -LiteralPath $_.FullName -Tail 40
        }
    }
    if ($script:app -and -not $script:app.HasExited) { Stop-Process -Id $script:app.Id -Force }
    exit 1
}

# How many lines of the app log carry the event.
function Count-Event([string] $Name) {
    return ([regex]::Matches((Read-AppLog), [regex]::Escape("`"event`":`"$Name`""))).Count
}

function Wait-ForEvent([string] $Name, [int] $Wanted, [int] $Seconds) {
    for ($second = 0; $second -lt $Seconds; $second++) {
        if ((Count-Event $Name) -ge $Wanted) { return }
        if ($script:app.HasExited) { Fail "the app ended before its log said $Name" }
        Start-Sleep -Seconds 1
    }
    Fail "the app log has no $Name (number $Wanted) after $Seconds s"
}

function Invoke-Setup([string] $File = $Setup) {
    return (Start-Process -FilePath $File -ArgumentList '/S' -Wait -PassThru).ExitCode
}

function Start-App {
    $script:app = Start-Process -FilePath $program -PassThru
}

Write-Output 'Install silently'
$code = Invoke-Setup
if ($code -ne 0) { Fail "the setup ended with code $code" }
if (-not (Test-Path -LiteralPath $program)) { Fail "the setup did not install $program" }

Write-Output 'First start: the app writes its settings, creates its own database and starts it'
Start-App
Wait-ForEvent 'app.start' 1 240
$carried = & (Join-Path $installed 'postgresql\bin\postgres.exe') --version
if ($carried -notmatch [regex]::Escape($settings.PG_VERSION)) { Fail "the installer carries $carried, not $($settings.PG_VERSION)" }
foreach ($name in 'pg_dump', 'pg_restore') {
    # Without them the app makes no backup.
    $carried = & (Join-Path $installed "postgresql\bin\$name.exe") --version
    if ($carried -notmatch [regex]::Escape($settings.PG_VERSION)) { Fail "the installer carries $name $carried, not $($settings.PG_VERSION)" }
}
foreach ($wanted in '^own_server = true', '^host = "127\.0\.0\.1"') {
    if (-not (Select-String -LiteralPath (Join-Path $data 'settings.toml') -Pattern $wanted -Quiet)) {
        Fail "settings.toml has no line $wanted"
    }
}
if ((Count-Event 'database.created') -ne 1) { Fail 'the app log does not say the database was created once' }
if ((Count-Event 'database.started') -ne 1) { Fail 'the app log does not say the database was started once' }

Write-Output 'The setup refuses while the app runs'
$code = Invoke-Setup
if ($code -eq 0) { Fail 'the setup went on while the app was running' }
if ($script:app.HasExited) { Fail 'the setup closed the app' }
Write-Output "The setup stopped with code $code and left the app running"

Write-Output 'End the app as a crash would; its database stays running'
Stop-Process -Id $script:app.Id -Force
$script:app.WaitForExit()
if (-not (Test-Path -LiteralPath $leftRunning)) { Fail 'the database did not stay running after the app was ended' }

Write-Output 'Uninstall: it stops the database left running and keeps the data folder'
# _?= runs the uninstaller in place, so it is waited for (it then cannot delete itself).
$uninstaller = Join-Path $installed 'uninstall.exe'
$code = (Start-Process -FilePath $uninstaller -ArgumentList '/S', "_?=$installed" -Wait -PassThru).ExitCode
if ($code -ne 0) { Fail "the uninstaller ended with code $code" }
if (Test-Path -LiteralPath $program) { Fail "the uninstaller left $program" }
if (Test-Path -LiteralPath $leftRunning) { Fail 'the uninstaller did not stop the database left running' }
foreach ($kept in 'settings.toml', 'database\PG_VERSION', 'logs') {
    if (-not (Test-Path -LiteralPath (Join-Path $data $kept))) { Fail "the uninstaller removed $kept from the data folder" }
}

Write-Output 'Install again: the app starts the same database'
$code = Invoke-Setup
if ($code -ne 0) { Fail "the second setup ended with code $code" }
Start-App
Wait-ForEvent 'app.start' 2 180
if ((Count-Event 'database.created') -ne 1) { Fail 'the second install created another database' }
if ((Count-Event 'database.started') -ne 2) { Fail 'the second start did not start the database' }
Stop-Process -Id $script:app.Id -Force
$script:app.WaitForExit()

if ($Renamed) {
    Write-Output 'The setup with a new name updates the installed copy in place'
    $oldName = (Get-ItemProperty -LiteralPath $uninstallKey).DisplayName
    $code = Invoke-Setup $Renamed
    if ($code -ne 0) { Fail "the renamed setup ended with code $code" }
    $newName = (Get-ItemProperty -LiteralPath $uninstallKey).DisplayName
    if ($newName -eq $oldName) { Fail "Windows' list of programs still says $oldName" }
    foreach ($old in "$oldName.lnk", "Reset $oldName admin password.lnk") {
        if (Test-Path -LiteralPath (Join-Path $startMenu $old)) { Fail "the Start menu still has $old" }
    }
    foreach ($new in "$newName.lnk", "Reset $newName admin password.lnk") {
        if (-not (Test-Path -LiteralPath (Join-Path $startMenu $new))) { Fail "the Start menu has no $new" }
    }
    Start-App
    Wait-ForEvent 'app.start' 3 180
    if ((Count-Event 'database.created') -ne 1) { Fail 'the renamed app created another database' }
    Stop-Process -Id $script:app.Id -Force
}

Write-Output "Smoke test passed: PostgreSQL $($settings.PG_VERSION), in $data\database"
