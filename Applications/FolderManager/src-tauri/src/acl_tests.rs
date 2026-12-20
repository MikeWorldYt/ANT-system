// Tauri refuses an ungranted command only at runtime, so this checks statically that every command is declared and each window is granted what its code calls.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use regex::Regex;

use crate::ipc_parity_tests::handler_names;

const BUILD_RS: &str = include_str!("../build.rs");
const LIB_RS: &str = include_str!("lib.rs");
const SETS: &str = include_str!("../permissions/window-commands.json");
const LIST_START: &str = "COMMANDS: &[&str] = &[";
// The module each window mounts, as boot.ts picks it; the label is the one its capability names.
const WINDOWS: [(&str, &str); 5] = [
    ("main", "main.ts"),
    ("dictionary", "components/windows/dictionary-editor.ts"),
    ("properties-*", "components/windows/properties-window.ts"),
    ("transfer", "components/organisms/transfer/transfer-window.ts"),
    ("menu-popup", "components/organisms/menus/menu-popup-window.ts"),
];

type Commands = BTreeMap<String, BTreeSet<String>>;

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("Could not read {}: {e}", path.display()))
}

// Lexical, since canonical Windows paths are verbatim and would keep `..` as a name.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn command_of(permission: &str, owner: &str) -> String {
    permission.strip_prefix("allow-").unwrap_or_else(|| panic!("{owner} holds {permission}, not an allow- permission")).replace('-', "_")
}

fn declared_commands() -> BTreeSet<String> {
    let start = BUILD_RS.find(LIST_START).expect("COMMANDS not found in build.rs") + LIST_START.len();
    let end = start + BUILD_RS[start..].find("];").expect("COMMANDS is not closed in build.rs");
    BUILD_RS[start..end].split(',').map(|s| s.trim().trim_matches('"').to_string()).filter(|s| !s.is_empty()).collect()
}

fn permission_sets() -> Commands {
    let file: serde_json::Value = serde_json::from_str(SETS).expect("window-commands.json is not valid JSON");
    let sets = file["set"].as_array().expect("window-commands.json has no set list");
    let mut out = Commands::new();
    for set in sets {
        let id = set["identifier"].as_str().expect("a set has no identifier").to_string();
        let list = set["permissions"].as_array().unwrap_or_else(|| panic!("{id} has no permissions"));
        let commands = list.iter().map(|p| command_of(p.as_str().unwrap_or_else(|| panic!("{id} holds a permission that is not a string")), &id)).collect();
        out.insert(id, commands);
    }
    out
}

fn granted() -> Commands {
    let sets = permission_sets();
    let mut out = Commands::new();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("Could not list {}: {e}", dir.display())) {
        let path = entry.unwrap_or_else(|e| panic!("Could not list {}: {e}", dir.display())).path();
        if !path.extension().is_some_and(|ext| ext == "json") {
            continue;
        }
        let capability: serde_json::Value = serde_json::from_str(&read(&path)).unwrap_or_else(|e| panic!("{} is not valid JSON: {e}", path.display()));
        let windows: Vec<&str> = capability["windows"].as_array().into_iter().flatten().filter_map(|w| w.as_str()).collect();
        for permission in capability["permissions"].as_array().into_iter().flatten().filter_map(|p| p.as_str()) {
            // Plugin permissions carry a prefix; app ones are a set or a single allow-.
            if permission.contains(':') {
                continue;
            }
            let commands = sets.get(permission).cloned().unwrap_or_else(|| BTreeSet::from([command_of(permission, &path.display().to_string())]));
            for label in &windows {
                out.entry(label.to_string()).or_default().extend(commands.iter().cloned());
            }
        }
    }
    out
}

// Every declaration in api.ts with the commands it calls, through the helpers it uses.
fn api_commands(api: &str) -> Commands {
    let decl = Regex::new(r"^(?:export\s+)?(?:async\s+)?(?:const|let|function)\s+([A-Za-z_$][\w$]*)").expect("bad regex");
    let typed = Regex::new(r"^(?:export\s+)?(?:interface|type)\s").expect("bad regex");
    let call = Regex::new(r#"\bcall(?:<[^(]*?>)?\(\s*"([a-z_]+)""#).expect("bad regex");
    let ident = Regex::new(r"[A-Za-z_$][\w$]*").expect("bad regex");
    let mut bodies: Vec<(String, String)> = Vec::new();
    let mut open = false;
    for line in api.lines() {
        if let Some(c) = decl.captures(line) {
            bodies.push((c[1].to_string(), String::new()));
            open = true;
        } else if typed.is_match(line) {
            open = false;
        }
        if let (true, Some((_, body))) = (open, bodies.last_mut()) {
            body.push_str(line);
            body.push('\n');
        }
    }
    let names: BTreeSet<&str> = bodies.iter().map(|(n, _)| n.as_str()).collect();
    let direct: BTreeMap<&str, (BTreeSet<String>, BTreeSet<&str>)> = bodies
        .iter()
        .map(|(name, body)| {
            let cmds: BTreeSet<String> = call.captures_iter(body).map(|c| c[1].to_string()).collect();
            let refs: BTreeSet<&str> = ident.find_iter(body).map(|m| m.as_str()).filter(|i| *i != name.as_str() && names.contains(i)).collect();
            (name.as_str(), (cmds, refs))
        })
        .collect();
    fn reach<'a>(name: &'a str, direct: &BTreeMap<&'a str, (BTreeSet<String>, BTreeSet<&'a str>)>, seen: &mut BTreeSet<&'a str>, out: &mut BTreeSet<String>) {
        if !seen.insert(name) {
            return;
        }
        if let Some((cmds, refs)) = direct.get(name) {
            out.extend(cmds.iter().cloned());
            for r in refs {
                reach(*r, direct, seen, out);
            }
        }
    }
    direct
        .keys()
        .map(|name| {
            let mut out = BTreeSet::new();
            reach(*name, &direct, &mut BTreeSet::new(), &mut out);
            (name.to_string(), out)
        })
        .collect()
}

fn resolve(from: &Path, spec: &str) -> Option<PathBuf> {
    if !spec.starts_with('.') {
        return None;
    }
    let base = normalize(&from.parent()?.join(spec));
    let mut with_ext = base.clone().into_os_string();
    with_ext.push(".ts");
    [base.clone(), PathBuf::from(with_ext), base.join("index.ts")].into_iter().find(|p| p.extension().is_some_and(|e| e == "ts") && p.is_file())
}

struct Scanner {
    from: Regex,
    dynamic: Regex,
    bare: Regex,
    namespace: Regex,
    named: Regex,
}

impl Scanner {
    fn new() -> Self {
        Self {
            from: Regex::new(r#"(?m)^\s*(?:import|export)\s+(type\s+)?([^;]*?)\s*from\s*["']([^"']+)["']"#).expect("bad regex"),
            dynamic: Regex::new(r#"import\(\s*["']([^"']+)["']\s*\)"#).expect("bad regex"),
            bare: Regex::new(r#"(?m)^\s*import\s+["']([^"']+)["']"#).expect("bad regex"),
            namespace: Regex::new(r"\*\s+as\s+([A-Za-z_$][\w$]*)").expect("bad regex"),
            named: Regex::new(r"\{([^}]*)\}").expect("bad regex"),
        }
    }

    fn imported_names(&self, clause: &str, src: &str) -> BTreeSet<String> {
        let mut names: BTreeSet<String> = BTreeSet::new();
        if let Some(ns) = self.namespace.captures(clause) {
            let member = Regex::new(&format!(r"\b{}\.([A-Za-z_$][\w$]*)", regex::escape(&ns[1]))).expect("bad regex");
            names.extend(member.captures_iter(src).map(|c| c[1].to_string()));
        }
        if let Some(list) = self.named.captures(clause) {
            for part in list[1].split(',').map(str::trim).filter(|p| !p.is_empty() && !p.starts_with("type ")) {
                names.insert(part.split(" as ").next().unwrap_or(part).trim().to_string());
            }
        }
        names
    }

    // Every api.ts export reached from the entry through static and dynamic imports, mapped to its commands.
    fn window_calls(&self, entry: &Path, api: &Path, commands: &Commands) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![normalize(entry)];
        let mut used: BTreeSet<String> = BTreeSet::new();
        while let Some(file) = stack.pop() {
            if !seen.insert(file.clone()) {
                continue;
            }
            let src = read(&file);
            for c in self.from.captures_iter(&src) {
                if c.get(1).is_some() {
                    continue;
                }
                let Some(dep) = resolve(&file, &c[3]) else { continue };
                if dep == api {
                    used.extend(self.imported_names(&c[2], &src));
                }
                stack.push(dep);
            }
            for c in self.dynamic.captures_iter(&src).chain(self.bare.captures_iter(&src)) {
                if let Some(dep) = resolve(&file, &c[1]) {
                    assert!(dep != api, "{} imports api.ts without names, so its commands cannot be read", file.display());
                    stack.push(dep);
                }
            }
        }
        used.iter().flat_map(|name| commands.get(name).into_iter().flatten().cloned()).collect()
    }
}

#[test]
fn build_rs_declares_every_registered_command() {
    let handlers = handler_names(LIB_RS);
    let declared = declared_commands();
    let missing: Vec<_> = handlers.difference(&declared).collect();
    let extra: Vec<_> = declared.difference(&handlers).collect();
    assert!(missing.is_empty() && extra.is_empty(), "only in generate_handler!: {missing:?}; only in build.rs: {extra:?}");
}

#[test]
fn main_window_is_granted_every_command() {
    let handlers = handler_names(LIB_RS);
    let main = granted().remove("main").unwrap_or_default();
    let missing: Vec<_> = handlers.difference(&main).collect();
    assert!(missing.is_empty(), "the main window is not granted: {missing:?}");
}

#[test]
fn permission_sets_name_only_registered_commands() {
    let handlers = handler_names(LIB_RS);
    for (set, commands) in permission_sets() {
        let unknown: Vec<_> = commands.difference(&handlers).collect();
        assert!(unknown.is_empty(), "{set} names commands that are not registered: {unknown:?}");
    }
}

#[test]
fn each_window_is_granted_what_its_code_calls() {
    let src = normalize(&Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("src"));
    let api = src.join("services").join("ipc").join("api.ts");
    let commands = api_commands(&read(&api));
    let attributed: BTreeSet<String> = commands.values().flatten().cloned().collect();
    let unattributed: Vec<_> = handler_names(LIB_RS).into_iter().filter(|h| !attributed.contains(h)).collect();
    assert!(unattributed.is_empty(), "commands no api.ts declaration calls, so no window can be checked for them: {unattributed:?}");
    let grants = granted();
    let scan = Scanner::new();
    for (label, entry) in WINDOWS {
        let calls = scan.window_calls(&src.join(entry), &api, &commands);
        assert!(!calls.is_empty(), "no commands found for the {label} window");
        let have = grants.get(label).cloned().unwrap_or_default();
        let missing: Vec<_> = calls.difference(&have).collect();
        assert!(missing.is_empty(), "the {label} window calls commands its capability does not grant: {missing:?}");
    }
}
