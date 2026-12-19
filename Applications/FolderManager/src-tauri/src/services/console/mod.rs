// The address-bar terminals: the built-ins, the user's custom commands kept outside any storage, and starting them in a folder.
mod builtin;
pub mod commandline;

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::domain::error::{FmError, R};
use crate::services::watch::local_data_dir;
pub use commandline::Custom;

const FILE: &str = "console-commands.json";

fn fail(message: String) -> FmError {
    FmError::Internal { message }
}

// A file outside the storage, so a storage that someone else made can never carry a command into this app.
fn file() -> R<PathBuf> {
    Ok(local_data_dir()?.join(FILE))
}

pub fn custom() -> R<Vec<Custom>> {
    let text = match std::fs::read_to_string(file()?) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(fail(format!("Could not read the custom commands: {e}"))),
    };
    let list: Vec<Custom> = serde_json::from_str(&text).map_err(|e| fail(format!("The custom commands file is damaged: {e}")))?;
    // A hand-edited file that breaks the rules is ignored whole rather than half run.
    commandline::validate(&list).map(|()| list).map_err(|e| fail(format!("The custom commands file is not valid: {e}")))
}

pub fn save(list: &[Custom]) -> R<()> {
    commandline::validate(list).map_err(fail)?;
    let path = file()?;
    let dir = path.parent().ok_or_else(|| fail("No local app data folder found".to_string()))?;
    std::fs::create_dir_all(dir).map_err(|e| fail(format!("Could not save the custom commands: {e}")))?;
    let temp = path.with_extension("tmp");
    let text = serde_json::to_string_pretty(list).map_err(|e| fail(e.to_string()))?;
    std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, &path)).map_err(|e| fail(format!("Could not save the custom commands: {e}")))
}

// The built-ins this machine has, then the custom names, in the order the bar lists them.
pub fn names() -> R<Vec<String>> {
    let found = commandline::BUILTIN_NAMES.iter().filter(|n| builtin::find(n).is_some()).map(|n| n.to_string());
    // A damaged custom file must not hide the built-ins.
    Ok(found.chain(custom().unwrap_or_default().into_iter().map(|c| c.name)).collect())
}

fn program_path(program: &str) -> R<PathBuf> {
    if program.contains(['\\', '/', ':']) {
        return Ok(PathBuf::from(program));
    }
    builtin::on_path(program).ok_or_else(|| fail(format!("\"{program}\" was not found on the PATH")))
}

#[cfg(windows)]
fn shell_command(c: &Custom, folder: &Path) -> R<Command> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    let mut cmd = Command::new(builtin::find("cmd").ok_or_else(|| fail("cmd.exe was not found".to_string()))?);
    // The folder travels in the environment, so the text cmd parses never holds it.
    let line = c.command.replace(commandline::PATH_TOKEN, "\"%ANT_PATH%\"");
    // The line rides in a variable too: expanded here it would hold the folder, and the new window's cmd would read its % a second time.
    let line = if c.own_window {
        cmd.env("ANT_LINE", &line);
        "start \"\" /D \"%ANT_PATH%\" cmd.exe /k %ANT_LINE%".to_string()
    } else {
        line
    };
    cmd.arg("/c").raw_arg(line).env("ANT_PATH", folder).creation_flags(crate::platform::windows::powershell::CREATE_NO_WINDOW);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(cmd)
}

#[cfg(not(windows))]
fn shell_command(_: &Custom, _: &Path) -> R<Command> {
    Err(fail("Running through a shell needs Windows".to_string()))
}

// Inside the quotes only " and % still act in cmd, and a trailing \\ would escape the closing quote for the program.
pub(crate) fn quotable(arg: &str) -> Result<String, String> {
    if arg.contains(['"', '%']) || arg.ends_with('\\') || arg.chars().any(char::is_control) {
        return Err(format!("The argument {arg:?} cannot hold a double quote, %, a final backslash or control characters"));
    }
    Ok(format!("\"{arg}\""))
}

// The text after `cmd /c`: `start` gives the program a console with its own handles, which a spawn from a piped or GUI parent would not.
pub(crate) fn start_line(exe: &Path, args: &[String]) -> Result<String, String> {
    let quoted = std::iter::once(exe.to_string_lossy().into_owned()).chain(args.iter().cloned()).map(|a| quotable(&a)).collect::<Result<Vec<_>, _>>()?;
    // The title is the exe path, which is what Explorer gives and what conhost matches to the user's HKCU\\Console look.
    Ok(format!("/c start {} /D \"%ANT_PATH%\" {}", quoted.first().map(String::as_str).unwrap_or_default(), quoted.join(" ")))
}

// The program starts through cmd.exe; the folder reaches both /D and the program through the environment and the working directory only.
#[cfg(windows)]
fn spawn(exe: &Path, args: &[String], folder: &Path, new_console: bool) -> R<Command> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    const CREATE_NO_WINDOW: u32 = crate::platform::windows::powershell::CREATE_NO_WINDOW;
    let mut cmd;
    if new_console {
        cmd = Command::new(builtin::find("cmd").ok_or_else(|| fail("cmd.exe was not found".to_string()))?);
        cmd.raw_arg(start_line(exe, args).map_err(fail)?).env("ANT_PATH", folder).creation_flags(CREATE_NO_WINDOW);
    } else {
        cmd = Command::new(exe);
        cmd.args(args).creation_flags(CREATE_NO_WINDOW);
    }
    // No handle is inherited from a parent whose pipes are closed or invalid.
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(cmd)
}

#[cfg(not(windows))]
fn spawn(exe: &Path, args: &[String], _: &Path, _: bool) -> R<Command> {
    let mut cmd = Command::new(exe);
    cmd.args(args);
    Ok(cmd)
}

// Starts the named command with the folder as working directory; the caller sends only the name, never a command line.
pub fn run(name: &str, folder: &Path) -> R<()> {
    let mut cmd = match commandline::BUILTIN_NAMES.iter().find(|n| n.eq_ignore_ascii_case(name)) {
        Some(n) => spawn(&builtin::find(n).ok_or_else(|| fail(format!("{n} is not installed")))?, &[], folder, !builtin::has_own_window(n))?,
        None => {
            let list = custom()?;
            let c = list.iter().find(|c| c.name.eq_ignore_ascii_case(name)).ok_or_else(|| fail(format!("No command named \"{name}\"")))?;
            if c.shell {
                shell_command(c, folder)?
            } else {
                let (program, args) = commandline::expand(&c.command, &folder.to_string_lossy()).map_err(fail)?;
                spawn(&program_path(&program)?, &args, folder, c.own_window)?
            }
        }
    };
    cmd.current_dir(folder);
    cmd.spawn().map(|_| ()).map_err(|e| fail(format!("Could not start \"{name}\": {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_line_quotes_every_part_and_keeps_the_folder_out_of_the_text() {
        let line = start_line(Path::new(r"C:\Program Files\PowerShell\7\pwsh.exe"), &["-NoLogo".into(), "a & b $x".into()]).unwrap();
        assert_eq!(line, r#"/c start "C:\Program Files\PowerShell\7\pwsh.exe" /D "%ANT_PATH%" "C:\Program Files\PowerShell\7\pwsh.exe" "-NoLogo" "a & b $x""#);
    }

    #[test]
    fn arguments_that_could_escape_their_quotes_are_refused() {
        for bad in ["a\"b", "50%", "%ANT_PATH%", "dir\\", "a\nb"] {
            assert!(quotable(bad).is_err(), "{bad:?}");
        }
        assert!(start_line(Path::new("x.exe"), &["C:\\My 100% Dir".into()]).is_err());
        assert_eq!(quotable(r"C:\a b").unwrap(), r#""C:\a b""#);
    }
}
