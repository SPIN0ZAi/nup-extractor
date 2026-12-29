param(
    [Parameter(Mandatory = $true)]
    [string]$ExePath,
    [string]$SourceDir = "",
    [int]$SizeMB = 64,
    [string]$WorkDir = ""
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path $ExePath)) {
    throw "Executable not found: $ExePath"
}

$exe = (Resolve-Path $ExePath).Path
$createdTemp = $false
if ([string]::IsNullOrWhiteSpace($WorkDir)) {
    $WorkDir = Join-Path ([System.IO.Path]::GetTempPath()) ("nup-bench-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
    New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null
    $createdTemp = $true
}

$cleanupSource = $false
if ([string]::IsNullOrWhiteSpace($SourceDir)) {
    $SourceDir = Join-Path $WorkDir "synthetic_game"
    New-Item -ItemType Directory -Force -Path (Join-Path $SourceDir "romfs") | Out-Null
    $cleanupSource = $true

    # Mix compressible & incompressible chunks to resemble real game assets
    $chunkMB = [math]::Max(1, [int]($SizeMB / 4))
    $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()

    $binRand = New-Object byte[] ($chunkMB * 1024 * 1024)
    $rng.GetBytes($binRand)
    [System.IO.File]::WriteAllBytes((Join-Path $SourceDir "romfs\data_random.bin"), $binRand)

    $pattern = [System.Text.Encoding]::ASCII.GetBytes(("ASSET_TABLE_ENTRY_0123456789ABCDEF`n" * 64))
    $compPath = Join-Path $SourceDir "romfs\data_structured.bin"
    $fs = [System.IO.File]::Create($compPath)
    $targetBytes = [int64](($SizeMB - $chunkMB) * 1024 * 1024)
    $written = [int64]0
    while ($written -lt $targetBytes) {
        $toWrite = [int][math]::Min($pattern.Length, $targetBytes - $written)
        $fs.Write($pattern, 0, $toWrite)
        $written += $toWrite
    }
    $fs.Close()
}

$srcBytes = (Get-ChildItem -Recurse -File $SourceDir | Measure-Object -Property Length -Sum).Sum
$srcMB = [math]::Round($srcBytes / 1MB, 2)

$outNup = Join-Path $WorkDir "bench.nup"
$outExt = Join-Path $WorkDir "extracted"

# Pack
$swPack = [System.Diagnostics.Stopwatch]::StartNew()
$pPack = Start-Process -FilePath $exe -ArgumentList @("--pack", "`"$SourceDir`"", "`"$outNup`"") -Wait -PassThru -NoNewWindow
$swPack.Stop()
if ($pPack.ExitCode -ne 0 -or -not (Test-Path $outNup)) {
    throw "Pack failed (exit $($pPack.ExitCode))."
}
$nupBytes = (Get-Item $outNup).Length
$nupMB = [math]::Round($nupBytes / 1MB, 2)
$packSec = [math]::Max(0.001, $swPack.Elapsed.TotalSeconds)
$packMBs = [math]::Round($srcMB / $packSec, 1)
$ratio = [math]::Round(($nupBytes / [math]::Max(1, $srcBytes)) * 100, 1)

# Extract
$swExt = [System.Diagnostics.Stopwatch]::StartNew()
$pExt = Start-Process -FilePath $exe -ArgumentList @("`"$outNup`"", "`"$outExt`"") -Wait -PassThru -NoNewWindow
$swExt.Stop()
if ($pExt.ExitCode -ne 0 -or -not (Test-Path $outExt)) {
    throw "Extract failed (exit $($pExt.ExitCode))."
}
$extSec = [math]::Max(0.001, $swExt.Elapsed.TotalSeconds)
$extMBs = [math]::Round($srcMB / $extSec, 1)

Write-Output "| Operation | Input Size | Archive Size | Ratio | Elapsed | Throughput |"
Write-Output "| :--- | ---: | ---: | ---: | ---: | ---: |"
Write-Output ("| Pack | {0} MiB | {1} MiB | {2}% | {3:N2} s | {4} MiB/s |" -f $srcMB, $nupMB, $ratio, $packSec, $packMBs)
Write-Output ("| Extract | {0} MiB | {1} MiB | {2}% | {3:N2} s | {4} MiB/s |" -f $srcMB, $nupMB, $ratio, $extSec, $extMBs)

if ($createdTemp -or $cleanupSource) {
    Remove-Item -Recurse -Force $WorkDir -ErrorAction SilentlyContinue
}
