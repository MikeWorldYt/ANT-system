# Downloads the LGPL ffmpeg build the Windows bundle carries as its sidecar, checked against the release's published checksum.
$ErrorActionPreference = "Stop"
$base = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest"
$here = $PSScriptRoot
# GitHub serves release assets as octet-stream, so the checksums are saved and read back as text.
$sumsFile = Join-Path $env:RUNNER_TEMP "checksums.sha256"
Invoke-WebRequest "$base/checksums.sha256" -OutFile $sumsFile
# The rolling release renames its n9.x builds on each point release, so the newest one is picked from the checksums.
$line = Get-Content $sumsFile | Where-Object { $_ -match "ffmpeg-n9\.\d+-latest-win64-lgpl-9\.\d+\.zip" } | Sort-Object { [int]($_ -replace '.*ffmpeg-n9\.(\d+)-.*', '$1') } | Select-Object -Last 1
if (-not $line) { throw "No ffmpeg n9 LGPL win64 build listed in the release checksums" }
$expected, $file = $line -split "\s+", 2
$name = $file.Trim().TrimStart("*") -replace "\.zip$", ""
$zip = Join-Path $env:RUNNER_TEMP "$name.zip"
Invoke-WebRequest "$base/$name.zip" -OutFile $zip
$actual = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
if ($actual -ne $expected.ToLower()) { throw "ffmpeg checksum mismatch: got $actual, expected $expected" }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
try {
  $entry = $archive.Entries | Where-Object { $_.FullName -eq "$name/bin/ffmpeg.exe" }
  [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $here "ffmpeg-x86_64-pc-windows-msvc.exe"), $true)
} finally {
  $archive.Dispose()
}
