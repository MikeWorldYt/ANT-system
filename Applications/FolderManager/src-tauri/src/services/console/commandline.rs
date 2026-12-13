// Turns a custom command's text into a program and arguments without a shell, and checks what the settings window saves.
use serde::{Deserialize, Serialize};

pub const BUILTIN_NAMES: [&str; 5] = ["cmd", "powershell", "pwsh", "wt", "git"];
const RESERVED: [&str; 1] = ["go"];
pub const PATH_TOKEN: &str = "{path}";
const MAX_COMMANDS: usize = 32;
const MAX_NAME: usize = 32;
const MAX_LINE: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Custom {
    pub name: String,
    pub command: String,
    // Starts in a console window of its own instead of none.
    #[serde(default)]
    pub own_window: bool,
    // Hands the line to cmd /c, for builtins and pipes that only a shell understands.
    #[serde(default)]
    pub shell: bool,
}

// Quotes group words and are dropped; there are no escapes, so a Windows path keeps its backslashes.
pub fn tokenize(line: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let (mut quoted, mut started) = (false, false);
    for ch in line.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    tokens.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if quoted {
        return Err("A double quote is not closed".to_string());
    }
    if started {
        tokens.push(current);
    }
    Ok(tokens)
}

// The folder is put into the finished arguments, so whatever it holds stays inside one of them.
pub fn expand(line: &str, folder: &str) -> Result<(String, Vec<String>), String> {
    let mut tokens = tokenize(line)?.into_iter();
    let program = tokens.next().ok_or("The command line is empty")?;
    if program.contains(PATH_TOKEN) {
        return Err(format!("The program cannot contain {PATH_TOKEN}"));
    }
    Ok((program, tokens.map(|t| t.replace(PATH_TOKEN, folder)).collect()))
}

pub fn valid_name(name: &str) -> Result<(), String> {
    let lower = name.to_ascii_lowercase();
    if name.is_empty() || name.len() > MAX_NAME || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("\"{name}\" must be 1 to {MAX_NAME} letters, digits, - or _"));
    }
    if BUILTIN_NAMES.contains(&lower.as_str()) || RESERVED.contains(&lower.as_str()) {
        return Err(format!("\"{name}\" is already a command"));
    }
    Ok(())
}

fn valid_line(c: &Custom) -> Result<(), String> {
    if c.command.trim().is_empty() || c.command.len() > MAX_LINE || c.command.chars().any(char::is_control) {
        return Err(format!("{}: the command line must be 1 to {MAX_LINE} characters on one line", c.name));
    }
    if !c.shell {
        expand(&c.command, "").map_err(|e| format!("{}: {e}", c.name))?;
    }
    Ok(())
}

pub fn validate(list: &[Custom]) -> Result<(), String> {
    if list.len() > MAX_COMMANDS {
        return Err(format!("At most {MAX_COMMANDS} commands"));
    }
    for (i, c) in list.iter().enumerate() {
        valid_name(&c.name)?;
        if list[..i].iter().any(|p| p.name.eq_ignore_ascii_case(&c.name)) {
            return Err(format!("\"{}\" is used twice", c.name));
        }
        valid_line(c)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(name: &str, command: &str) -> Custom {
        Custom { name: name.into(), command: command.into(), own_window: false, shell: false }
    }

    #[test]
    fn quotes_group_words_and_are_dropped() {
        assert_eq!(tokenize(r#"code  -r "a b" x"#).unwrap(), ["code", "-r", "a b", "x"]);
        assert_eq!(tokenize(r#"tool --dir="C:\My Dir" """#).unwrap(), ["tool", r"--dir=C:\My Dir", ""]);
        assert!(tokenize("   ").unwrap().is_empty());
        assert!(tokenize(r#"code "open"#).is_err());
    }

    #[test]
    fn the_folder_stays_one_argument_whatever_it_holds() {
        for folder in ["My Docs", "a & b", "$(calc)", "x\" & calc & \"", "50% ^ done", "it's; rm -rf"] {
            let (program, args) = expand(r#"code {path} --at={path}\x"#, folder).unwrap();
            assert_eq!(program, "code");
            assert_eq!(args, [folder.to_string(), format!("--at={folder}\\x")]);
        }
        assert_eq!(expand("code .", "C:\\a b").unwrap().1, ["."]);
    }

    #[test]
    fn the_program_cannot_come_from_the_folder() {
        assert!(expand("{path}\\run.exe", "C:\\x").is_err());
        assert!(expand("", "C:\\x").is_err());
    }

    #[test]
    fn names_take_letters_digits_dash_and_underscore_only() {
        for ok in ["code", "my-term_2", "K"] {
            assert!(valid_name(ok).is_ok(), "{ok}");
        }
        let long = "a".repeat(33);
        for bad in ["", "a b", "a&b", "a.b", "é", "-x;y", long.as_str(), "go", "GO", "cmd", "PowerShell", "pwsh", "wt", "Git"] {
            assert!(valid_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_saved_list_is_checked_as_a_whole() {
        assert!(validate(&[custom("code", "code ."), custom("k", "kitty --directory {path}")]).is_ok());
        assert!(validate(&[custom("code", "code ."), custom("CODE", "x")]).is_err());
        assert!(validate(&[custom("code", "")]).is_err());
        assert!(validate(&[custom("code", "code\nx")]).is_err());
        assert!(validate(&[custom("code", "code \"x")]).is_err());
        let mut shell = custom("dirs", "dir | more");
        shell.shell = true;
        assert!(validate(&[shell]).is_ok());
        assert!(validate(&vec![custom("a", "x"); 33]).is_err());
    }
}
