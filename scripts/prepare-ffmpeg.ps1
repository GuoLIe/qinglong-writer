$ErrorActionPreference = "Stop"

$scriptRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$projectRoot = Split-Path -Parent $scriptRoot
$resourceDir = Join-Path $projectRoot "src-tauri\resources\ffmpeg"
$cacheDir = Join-Path $projectRoot "src-tauri\.cache\ffmpeg"
$archiveName = "ffmpeg-n8.1.2-34-g9b6c8969e0-win64-lgpl-8.1.zip"
$archiveUrl = "https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-07-31-14-10/$archiveName"
$archiveSha256 = "089e4169e93b2b3f3acbfced3c0704d24276a225641bdda04d796d28b07a2a38"
$archivePath = Join-Path $cacheDir $archiveName
$extractDir = Join-Path $cacheDir "extracted"
$targetBinary = Join-Path $resourceDir "ffmpeg.exe"
$markerPath = Join-Path $resourceDir ".prepared-sha256"

New-Item -ItemType Directory -Force -Path $resourceDir, $cacheDir | Out-Null
if ((Test-Path -LiteralPath $targetBinary) -and (Test-Path -LiteralPath $markerPath)) {
    $preparedHash = (Get-Content -LiteralPath $markerPath -Raw).Trim().ToLowerInvariant()
    if ($preparedHash -eq $archiveSha256) {
        Write-Host "Pinned FFmpeg bundle is already prepared."
        exit 0
    }
}

if (-not (Test-Path -LiteralPath $archivePath)) {
    Write-Host "Downloading pinned FFmpeg LGPL build..."
    Invoke-WebRequest -UseBasicParsing -Uri $archiveUrl -OutFile $archivePath
}
$actualHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $archivePath).Hash.ToLowerInvariant()
if ($actualHash -ne $archiveSha256) {
    Remove-Item -LiteralPath $archivePath -Force
    throw "FFmpeg archive SHA-256 mismatch. Expected $archiveSha256, got $actualHash."
}

if (Test-Path -LiteralPath $extractDir) {
    $resolvedCache = [System.IO.Path]::GetFullPath($cacheDir)
    $resolvedExtract = [System.IO.Path]::GetFullPath($extractDir)
    if (-not $resolvedExtract.StartsWith($resolvedCache, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "Refusing to clean an extraction path outside the FFmpeg cache."
    }
    Remove-Item -LiteralPath $extractDir -Recurse -Force
}
Expand-Archive -LiteralPath $archivePath -DestinationPath $extractDir -Force

$sourceBinary = Get-ChildItem -LiteralPath $extractDir -Recurse -File -Filter "ffmpeg.exe" | Select-Object -First 1
if (-not $sourceBinary) {
    throw "The verified FFmpeg archive did not contain ffmpeg.exe."
}
Copy-Item -LiteralPath $sourceBinary.FullName -Destination $targetBinary -Force

$sourceLicense = Get-ChildItem -LiteralPath $extractDir -Recurse -File | Where-Object { $_.Name -in @("LICENSE.txt", "COPYING.LGPLv2.1") } | Select-Object -First 1
$targetLicense = Join-Path $resourceDir "LICENSE.txt"
if ($sourceLicense) {
    Copy-Item -LiteralPath $sourceLicense.FullName -Destination $targetLicense -Force
} else {
    Invoke-WebRequest -UseBasicParsing -Uri "https://raw.githubusercontent.com/FFmpeg/FFmpeg/9b6c8969e05b4f0b29f0f85cd501be6b3e582e6b/COPYING.LGPLv2.1" -OutFile $targetLicense
}

$sourceNotice = @"
FFmpeg bundled executable provenance

Build provider: BtbN/FFmpeg-Builds
Build release: autobuild-2026-07-31-14-10
Build scripts commit: a99e8230eae00d1cee38f23076a7a1f55cd984e2
Archive: $archiveName
Archive SHA-256: $archiveSha256
Variant: win64 LGPL, FFmpeg 8.1 branch
Archive URL: $archiveUrl
Build scripts source: https://github.com/BtbN/FFmpeg-Builds/tree/a99e8230eae00d1cee38f23076a7a1f55cd984e2
FFmpeg source commit: 9b6c8969e05b4f0b29f0f85cd501be6b3e582e6b
FFmpeg corresponding source: https://github.com/FFmpeg/FFmpeg/archive/9b6c8969e05b4f0b29f0f85cd501be6b3e582e6b.zip
FFmpeg legal information: https://ffmpeg.org/legal.html

This executable is a separate process and is not linked into Qinglong.
The selected build is the LGPL variant and does not include libx264/libx265.
Qinglong's transcode fallback uses FFmpeg's native MPEG-4 and AAC encoders.
"@
Set-Content -LiteralPath (Join-Path $resourceDir "SOURCE.txt") -Value $sourceNotice -Encoding UTF8
Set-Content -LiteralPath $markerPath -Value $archiveSha256 -Encoding ASCII
Write-Host "Pinned FFmpeg bundle prepared at $targetBinary"
