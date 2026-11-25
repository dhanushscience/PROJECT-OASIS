# Summarises "Smart typing:" lines from OASIS security.log (and security.log.old).
# Usage: smart-typing-report.ps1 [-Days 7] [-LogFolder <folder>]
# Times in the log are UTC. Fallback = paste failed and text was typed instead.
# Switch = typing direct from now on. The typed text is never in these lines.
param(
    [ValidateRange(1, 3650)] [int]$Days = 7,
    [string]$LogFolder = (Join-Path $env:APPDATA 'ProjectOASIS')
)

$cutoff = (Get-Date).ToUniversalTime().AddDays(-$Days)
$inv = [System.Globalization.CultureInfo]::InvariantCulture
$files = @(
    (Join-Path $LogFolder 'security.log.old'),
    (Join-Path $LogFolder 'security.log')
) | Where-Object { Test-Path -LiteralPath $_ }

# Old file first, so $rows stays in chronological order.
$rows = @()
foreach ($file in $files) {
    foreach ($line in Get-Content -LiteralPath $file) {
        if ($line -notmatch 'Smart typing: ') { continue }
        if ($line -notmatch '^(\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2})Z - ') { continue }
        $time = [datetime]::MinValue
        if (-not [datetime]::TryParseExact($matches[1], 'yyyy-MM-dd HH:mm:ss', $inv, [System.Globalization.DateTimeStyles]::None, [ref]$time)) { continue }
        if ($time -lt $cutoff) { continue }
        $program = ([regex]::Match($line, 'Smart typing: (\S+)')).Groups[1].Value
        if (-not $program) { $program = '(unknown)' }
        $rows += [pscustomobject]@{
            Program  = $program
            Time     = $time
            Line     = $line
            Fallback = $line -like '*typed instead*'
            Switch   = $line -like '*direct typing from now on*'
        }
    }
}

if ($rows.Count -eq 0) {
    Write-Output "No Smart typing lines were found in the last $Days days. That means pastes worked, or the fields could not be read."
    return
}

Write-Output "Smart typing report: last $Days days, from $LogFolder (times UTC)"
Write-Output ''
$table = $rows | Group-Object Program | Sort-Object Name | ForEach-Object {
    $g = @($_.Group | Sort-Object Time)
    [pscustomobject]@{
        Program   = $_.Name
        Fallbacks = @($g | Where-Object { $_.Fallback }).Count
        Switches  = @($g | Where-Object { $_.Switch }).Count
        FirstSeen = $g[0].Time.ToString('yyyy-MM-dd HH:mm')
        LastSeen  = $g[-1].Time.ToString('yyyy-MM-dd HH:mm')
    }
}
Write-Output ($table | Format-Table -AutoSize | Out-String -Width 200).TrimEnd()
Write-Output ''
Write-Output 'Last 10 raw lines:'
$rows | Select-Object -Last 10 | ForEach-Object { Write-Output $_.Line }
