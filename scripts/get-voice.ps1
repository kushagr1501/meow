# Fetches the speech model and its engine (about 690 MB) and checks every file.
# Usage: scripts\get-voice.ps1 [-To folder]     The folder has to be called "voice" and lie next to meow.exe.
param([string]$To = "$PSScriptRoot\..\target\release\voice")
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # Windows PowerShell downloads many times slower with its progress bar.
$model = 'https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/1ab9323565ddb038682214b292f588070a538ce2'
$engine = 'https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.12.20/sherpa-onnx-v1.12.20-win-x64-shared.tar.bz2'
New-Item -ItemType Directory -Force $To | Out-Null
$To = (Resolve-Path $To).Path

function Test-Sum($file, $sum) { (Test-Path $file) -and (Get-FileHash $file -Algorithm SHA256).Hash -eq $sum }
function Get-Checked($address, $file, $sum) {
    if (Test-Sum $file $sum) { return }
    Write-Host "Fetching $(Split-Path $file -Leaf)"
    Invoke-WebRequest $address -OutFile "$file.part" -UseBasicParsing
    if (-not (Test-Sum "$file.part" $sum)) {
        Remove-Item "$file.part"
        throw "$(Split-Path $file -Leaf) did not arrive as it should. Nothing was kept."
    }
    Move-Item -Force "$file.part" $file
}

Get-Checked "$model/encoder.int8.onnx" "$To\encoder.int8.onnx" 'a32b12d17bbbc309d0686fbbcc2987b5e9b8333a7da83fa6b089f0a2acd651ab'
Get-Checked "$model/decoder.int8.onnx" "$To\decoder.int8.onnx" 'b6bb64963457237b900e496ee9994b59294526439fbcc1fecf705b31a15c6b4e'
Get-Checked "$model/joiner.int8.onnx" "$To\joiner.int8.onnx" '7946164367946e7f9f29a122407c3252b680dbae9a51343eb2488d057c3c43d2'
Get-Checked "$model/tokens.txt" "$To\tokens.txt" 'ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d'
if (-not ((Test-Path "$To\sherpa-onnx-c-api.dll") -and (Test-Path "$To\onnxruntime.dll"))) {
    Get-Checked $engine "$To\engine.tar.bz2" '2aa9c11f13d6a20308afedcaa8c04a678a1aaebc206b7609e4df7d7910582f56'
    # Windows' own tar, as others on the PATH take C: for the name of a computer.
    & "$env:SystemRoot\System32\tar.exe" -xjf "$To\engine.tar.bz2" -C $To
    if ($LASTEXITCODE) { throw 'The speech engine could not be unpacked.' }
    Get-ChildItem $To -Recurse -Include sherpa-onnx-c-api.dll, onnxruntime.dll | Where-Object { $_.DirectoryName -ne $To } | Move-Item -Destination $To -Force
    Remove-Item "$To\engine.tar.bz2"
    Get-ChildItem $To -Directory -Filter 'sherpa-onnx-v*' | Remove-Item -Recurse
}
Write-Host "Voice is ready in $To"
