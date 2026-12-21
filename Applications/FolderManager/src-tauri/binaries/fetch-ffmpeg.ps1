# Downloads the pinned LGPL ffmpeg build the Windows bundle carries as its sidecar, checked against a hash kept in the repo.
$ErrorActionPreference = "Stop"
# BtbN prunes old autobuild tags; bumping means a new tag, name and hash together.
$base = "https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-12-20-12-53"
$name = "ffmpeg-n9.1-55-g7b14643730-win64-lgpl-9.1"
$expected = "73d47bd4e22331c0512db0c772e449aec9c623d70dbc94fe8fc4981cabe5204c"
$here = $PSScriptRoot
$tmp = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$zip = Join-Path $tmp "$name.zip"
Invoke-WebRequest "$base/$name.zip" -OutFile $zip
$actual = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
if ($actual -ne $expected) { throw "ffmpeg checksum mismatch: got $actual, expected $expected" }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
try {
  $entry = $archive.Entries | Where-Object { $_.FullName -eq "$name/bin/ffmpeg.exe" }
  if (-not $entry) { throw "ffmpeg.exe not found in $name.zip" }
  [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $here "ffmpeg-x86_64-pc-windows-msvc.exe"), $true)
} finally {
  $archive.Dispose()
}
