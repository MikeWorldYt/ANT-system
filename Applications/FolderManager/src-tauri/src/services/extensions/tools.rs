// SHA-256 and unzip through the tools each system already ships, so no crate is needed.
use std::path::Path;

use super::fail;
#[cfg(any(test, not(windows)))]
use super::fetch::valid_sha256;
#[cfg(windows)]
use super::zip_limits::MAX_EXPANDED_BYTES;
use crate::domain::error::R;
#[cfg(not(windows))]
use crate::platform::process::run_with_timeout;
#[cfg(not(windows))]
use std::time::Duration;

#[cfg(any(test, not(windows)))]
pub fn hash_from(output: &str) -> R<String> {
    let hash = output.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
    if !valid_sha256(&hash) {
        return Err(fail("Could not compute the sha256 of the download".to_string()));
    }
    Ok(hash)
}

#[cfg(windows)]
pub fn sha256_file(file: &Path) -> R<String> {
    let bytes = std::fs::read(file).map_err(|e| fail(format!("Could not read the download to compute its sha256: {e}")))?;
    crate::platform::windows::updater::sha256_hex(&bytes)
}

#[cfg(not(windows))]
pub fn sha256_file(file: &Path) -> R<String> {
    let tools: [(&str, &[&str]); 2] = [("sha256sum", &[]), ("shasum", &["-a", "256"])];
    let mut last = String::new();
    for (exe, args) in tools {
        let mut cmd = std::process::Command::new(exe);
        match run_with_timeout(cmd.args(args).arg(file), exe, None, Duration::from_secs(120)) {
            Ok(out) if out.status.success() => return hash_from(&out.stdout),
            Ok(out) => last = out.stderr,
            Err(e) => last = e,
        }
    }
    Err(fail(format!("Could not compute the sha256: {last}")))
}

// The sizes in a zip's directory are only claims, so every entry is inflated to nowhere against the limit before any file is written.
#[cfg(windows)]
pub fn expand(zip: &Path, dest: &Path) -> R<()> {
    let script = "$ErrorActionPreference = 'Stop'; Add-Type -AssemblyName System.IO.Compression.FileSystem; \
        $left = [long]$env:FM_MAX; $buffer = New-Object byte[] 65536; \
        $archive = [IO.Compression.ZipFile]::OpenRead($env:FM_ZIP); \
        try { foreach ($entry in $archive.Entries) { $stream = $entry.Open(); \
            try { while (($read = $stream.Read($buffer, 0, 65536)) -gt 0) { \
                $left -= $read; if ($left -lt 0) { throw 'The archive expands past its limit' } } } \
            finally { $stream.Dispose() } } } \
        finally { $archive.Dispose() }; \
        [IO.Compression.ZipFile]::ExtractToDirectory($env:FM_ZIP, $env:FM_DEST)";
    let max = MAX_EXPANDED_BYTES.to_string();
    let env = [("FM_ZIP", zip.as_os_str()), ("FM_DEST", dest.as_os_str()), ("FM_MAX", std::ffi::OsStr::new(&max))];
    crate::platform::windows::powershell::run_powershell(script, &env, None, std::time::Duration::from_secs(120))
        .map(|_| ())
        .map_err(|e| fail(format!("Could not expand the extension: {e}")))
}

#[cfg(not(windows))]
pub fn expand(zip: &Path, dest: &Path) -> R<()> {
    let mut cmd = std::process::Command::new("unzip");
    match run_with_timeout(cmd.arg("-q").arg(zip).arg("-d").arg(dest), "unzip", None, Duration::from_secs(120)) {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(fail(format!("Could not expand the extension: {}", out.stderr))),
        Err(e) => Err(fail(format!("Could not expand the extension: {e}"))),
    }
}
