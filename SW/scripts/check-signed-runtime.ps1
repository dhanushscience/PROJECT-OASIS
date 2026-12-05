# Stops a build whose ONNX Runtime is not Microsoft's signed one: an unsigned copy is blocked by
# Smart App Control on testers' PCs and voice does not start (2026-12-05).
param([Parameter(Mandatory = $true)][string]$Folder)
foreach ($f in "onnxruntime.dll", "onnxruntime_providers_shared.dll") {
    $s = Get-AuthenticodeSignature (Join-Path $Folder $f)
    if ($s.Status -ne "Valid" -or $s.SignerCertificate.Subject -notmatch "O=Microsoft Corporation") {
        throw "$f in $Folder is not signed by Microsoft ($($s.Status)). Run copy-speech-engine.ps1 again."
    }
    "$f signed by Microsoft"
}
