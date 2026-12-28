# Builds Meow, puts it into the folder Meow in your user folder and adds it to the Start menu. No administrator needed.
# Run it again to update.
#   -Voice      also fetches the speech files (about 690 MB)
#   -To folder  puts it somewhere else
#   -FilesOnly  leaves the Start menu alone and does not open Meow
param([string]$To = "$HOME\Meow", [switch]$Voice, [switch]$FilesOnly)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path "$PSScriptRoot\..").Path

$cargo = (Get-Command cargo -ErrorAction SilentlyContinue).Source
if (-not $cargo) { $cargo = "$HOME\.cargo\bin\cargo.exe" }
if (-not (Test-Path $cargo)) { throw 'Meow is built with Rust, which is not on this computer. Get it from https://rustup.rs, open a new PowerShell and run this again.' }
Write-Host 'Building Meow. The first time takes a few minutes.'
& $cargo build --release --locked --manifest-path "$repo\Cargo.toml" --target-dir "$repo\target"
if ($LASTEXITCODE) { throw 'Meow could not be built. The lines above say why.' }

New-Item -ItemType Directory -Force $To | Out-Null
$To = (Resolve-Path $To).Path
$exe = "$To\meow.exe"
# A program that runs cannot be replaced, so the old Meow ends first.
if (Get-Process meow -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) { Start-Process $exe '--exit' -Wait }
for ($i = 1; ; $i++) {
    try { Copy-Item "$repo\target\release\meow.exe" $exe -Force; break }
    catch { if ($i -ge 20) { throw 'The old Meow is still running. Right-click the cat, choose Exit Meow, and run this again.' }; Start-Sleep -Milliseconds 500 }
}
Copy-Item "$repo\assets\meow.ico" "$To\meow.ico" -Force

if (-not ((Get-Command claude -ErrorAction SilentlyContinue) -or (Test-Path "$HOME\.local\bin\claude.exe"))) {
    Write-Host 'Claude Code is still missing. Get it with: irm https://claude.ai/install.ps1 | iex'
    Write-Host 'Then sign in with: claude auth login'
}
if (-not $FilesOnly) {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut("$([Environment]::GetFolderPath('Programs'))\Meow.lnk")
    $link.TargetPath = $exe
    $link.WorkingDirectory = $To
    $link.IconLocation = "$To\meow.ico"
    $link.Description = 'Ask Meow to do things on this computer'
    $link.Save()
}
if ($Voice) {
    try { & "$repo\scripts\get-voice.ps1" -To "$To\voice" }
    catch { Write-Host "$_"; Write-Host 'The speech files are not complete. Run this again with -Voice to go on.' }
}
elseif (-not (Test-Path "$To\voice\encoder.int8.onnx")) { Write-Host 'Typing works. To talk to Meow as well, run this again with -Voice.' }
Write-Host "Meow is in $To"
if (-not $FilesOnly) {
    Start-Process $exe
    Write-Host 'It is in your Start menu too, and it opens now.'
}
