# Pulls, builds and runs contour on Windows.
#
# From the repo folder:
#   powershell -ExecutionPolicy Bypass -File scripts\windows-run.ps1
# Straight to a map, skipping the menu:
#   powershell -ExecutionPolicy Bypass -File scripts\windows-run.ps1 -Map puit-de-laven
# Just a picture, no playing: loads the map (Puit de Laven unless -Map says
# otherwise), saves what the runner sees at the start as screenshot.png,
# closes by itself and opens the picture. A window shows for a moment
# while it draws.
#   powershell -ExecutionPolicy Bypass -File scripts\windows-run.ps1 -Render
#
# The first build compiles Bevy and takes a long time (15 to 40 minutes on
# a laptop). Later runs only rebuild what changed. Windows is not tested
# yet; say what goes wrong.

param(
    [string]$Map = "",
    [switch]$Render
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "Rust isn't installed (no cargo found). To install it:"
    Write-Host "  1. Visual Studio Build Tools, with 'Desktop development with C++':"
    Write-Host "     https://visualstudio.microsoft.com/visual-cpp-build-tools/"
    Write-Host "  2. Rust: run rustup-init.exe from https://rustup.rs and take the defaults."
    Write-Host "  3. Open a new PowerShell window and run this script again."
    exit 1
}

git pull

if ($Render) {
    if ($Map -eq "") { $Map = "puit-de-laven" }
    $shot = Join-Path (Get-Location) "screenshot.png"
    if (Test-Path $shot) { Remove-Item $shot }
    # The game saves a screenshot 30 frames after loading and quits
    # (src/screenshot.rs).
    $env:CONTOUR_SCREENSHOT = $shot
    cargo run --release -p contour-game -- "maps\$Map\map.ocd"
    Remove-Item Env:\CONTOUR_SCREENSHOT
    if (Test-Path $shot) {
        Write-Host "Saved $shot"
        Invoke-Item $shot
    } else {
        Write-Host "No screenshot was saved; the output above says why."
    }
} elseif ($Map -eq "") {
    cargo run --release -p contour-game
} else {
    cargo run --release -p contour-game -- "maps\$Map\map.ocd"
}
