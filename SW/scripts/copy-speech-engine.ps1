# Copies the speech-engine files OASIS needs for push-to-talk into a `native` folder beside the
# program: sherpa-onnx **2.0.2** (the C structs in oasis-voice/src/sherpa.rs mirror its c-api.h; any
# other version reads garbage) and Microsoft's own, Microsoft-signed ONNX Runtime. Run once after building:
#
#   .\scripts\copy-speech-engine.ps1 -From "C:\path\to\sherpa-onnx-v2.0.2-win-x64-shared-MT-Release-no-tts\lib"
#
# -From is the `lib` folder of the GitHub release asset sherpa-onnx-v2.0.2-win-x64-shared-MT-Release-no-tts
# (k2-fsa/sherpa-onnx): only its sherpa-onnx-c-api.dll is taken.
#
# ONNX Runtime comes from Microsoft's NuGet package, not from sherpa-onnx: sherpa's copy is unsigned,
# and Smart App Control blocks unsigned files on testers' PCs (2026-12-05). ONNX Runtime keeps its C API
# backward compatible, so a newer one serves sherpa-onnx 2.0.2 (checked: same text on 20 recordings).
param(
    [Parameter(Mandatory = $true)][string]$From,
    [string]$To = (Join-Path $PSScriptRoot "..\target\debug\native"),
    [string]$OnnxRuntimeVersion = "1.29.0"
)
$ErrorActionPreference = "Stop"

$sherpa = "sherpa-onnx-c-api.dll"
$source = @($From, (Join-Path $From "runtimes\win-x64\native")) |
    Where-Object { Test-Path (Join-Path $_ $sherpa) } | Select-Object -First 1
if (-not $source) { throw "Could not find $sherpa under $From." }
New-Item -ItemType Directory -Force $To | Out-Null
Copy-Item (Join-Path $source $sherpa) (Join-Path $To $sherpa) -Force
"copied $sherpa"

# Microsoft's package, read straight from nuget.org; only the two Windows x64 files are taken out.
$package = Join-Path ([IO.Path]::GetTempPath()) "microsoft.ml.onnxruntime.$OnnxRuntimeVersion.nupkg"
if (-not (Test-Path $package)) {
    $url = "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/$OnnxRuntimeVersion/microsoft.ml.onnxruntime.$OnnxRuntimeVersion.nupkg"
    Invoke-WebRequest $url -OutFile $package -UseBasicParsing
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead($package)
try {
    foreach ($f in "onnxruntime.dll", "onnxruntime_providers_shared.dll") {
        $entry = $zip.Entries | Where-Object { $_.FullName -eq "runtimes/win-x64/native/$f" }
        if (-not $entry) { throw "$f is not in the ONNX Runtime $OnnxRuntimeVersion package." }
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $To $f), $true)
        "copied $f (ONNX Runtime $OnnxRuntimeVersion)"
    }
} finally { $zip.Dispose() }

& (Join-Path $PSScriptRoot "check-signed-runtime.ps1") -Folder $To
"Done. Speech engine files are in $To"
