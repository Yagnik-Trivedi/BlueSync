# BlueSync developer setup for Windows.
# Installs (if missing): Git, Rust (rustup, MSVC toolchain), Visual Studio 2022 Build Tools (C++ + Windows SDK).
# Then builds a hello-world Rust program to prove the toolchain works.
# Run: powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
# Safe to re-run: already-installed tools are skipped.

$ErrorActionPreference = "Stop"
Start-Transcript -Path (Join-Path $PSScriptRoot "..\setup.log") -Force | Out-Null

function Step($msg) { Write-Host "`n==> $msg" -ForegroundColor Cyan }
function Ok($msg)   { Write-Host "    OK: $msg" -ForegroundColor Green }
function Warn($msg) { Write-Host "    !! $msg" -ForegroundColor Yellow }

function Refresh-Path {
    $env:Path = [Environment]::GetEnvironmentVariable("Path", "Machine") + ";" +
                [Environment]::GetEnvironmentVariable("Path", "User") + ";" +
                "$env:USERPROFILE\.cargo\bin"
}

function Has($cmd) { [bool](Get-Command $cmd -ErrorAction SilentlyContinue) }

Step "Checking winget"
if (-not (Has "winget")) {
    throw "winget not found. Install 'App Installer' from the Microsoft Store, then re-run."
}
Ok (winget --version)

Step "Git"
if (Has "git") { Ok (git --version) }
else {
    winget install --id Git.Git -e --source winget --accept-package-agreements --accept-source-agreements
    Refresh-Path; Ok (git --version)
}

Step "Visual Studio 2022 Build Tools (C++ compiler + Windows SDK)"
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$vcPath = $null
if (Test-Path $vswhere) {
    $vcPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
}
if ($vcPath) { Ok "found at $vcPath" }
else {
    Warn "Not found. Installing (several GB, 10-30 min). Approve the admin prompt when it appears."
    winget install --id Microsoft.VisualStudio.2022.BuildTools -e --source winget `
        --accept-package-agreements --accept-source-agreements `
        --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
    $vcPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (-not $vcPath) { throw "Build Tools install did not complete. Re-run this script." }
    Ok "installed at $vcPath"
}

Step "Rust (rustup, stable MSVC toolchain)"
Refresh-Path
if (-not (Has "rustup")) {
    winget install --id Rustlang.Rustup -e --source winget --accept-package-agreements --accept-source-agreements
    Refresh-Path
}
rustup default stable-x86_64-pc-windows-msvc
rustup update stable
rustup component add rustfmt clippy
Ok (rustc --version)
Ok (cargo --version)

Step "Build test: hello-world Rust program"
$tmp = Join-Path $env:TEMP "bluesync-toolchain-check"
if (Test-Path $tmp) { Remove-Item $tmp -Recurse -Force }
cargo new $tmp --bin --quiet
Push-Location $tmp
cargo run --quiet
Pop-Location
Remove-Item $tmp -Recurse -Force
Ok "Rust compiles and links with MSVC"

Step "VB-CABLE (needed for Theater mode; optional for Earphone mode)"
$cable = Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue | Where-Object { $_.FriendlyName -like "*CABLE*" }
if ($cable) { Ok "VB-CABLE detected" }
else {
    Warn "Not installed. Download it from https://vb-audio.com/Cable/ , unzip, right-click VBCABLE_Setup_x64.exe > Run as administrator > Install Driver, then reboot."
}

Write-Host "`nSetup complete. Open a NEW terminal so PATH changes apply." -ForegroundColor Green
Stop-Transcript | Out-Null
