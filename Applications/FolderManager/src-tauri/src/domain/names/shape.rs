// Fixed and editable parts of node and workboard names, plus the legacy workboard shape a migration reads.
use crate::domain::config::WKB_IDENTIFIERS;
use crate::domain::error::{FmError, R};
use crate::domain::names::FORBIDDEN;

// Windows rejects longer path components.
pub const MAX_EDITABLE_CHARS: usize = 200;
const RESERVED_DEVICES: &[&str] = &["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameShape {
    pub fixed: String,
    pub editable: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LegacyWorkboard {
    pub fixed: String,
    pub date: Option<String>,
    pub breadcrumb: Option<String>,
    pub holder: Option<String>,
    pub kind: Option<String>,
    pub name: String,
}

// "PJ.145" from "PJ.145_Rest" in any letter case, with the rest after the underscore.
fn split_tracker(name: &str) -> Option<(&str, &str)> {
    let tracker = WKB_IDENTIFIERS.iter().find(|t| name.get(..t.len()).is_some_and(|h| h.eq_ignore_ascii_case(t)))?;
    let digits = name[tracker.len()..].bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let end = tracker.len() + digits;
    match name.as_bytes().get(end) {
        None => Some((name, "")),
        Some(b'_') => Some((&name[..end], &name[end + 1..])),
        Some(_) => None,
    }
}

pub fn split_node(name: &str) -> NameShape {
    let digits = name.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && name.as_bytes().get(digits) == Some(&b'.') {
        return NameShape { fixed: name[..=digits].to_string(), editable: name[digits + 1..].to_string() };
    }
    NameShape { fixed: String::new(), editable: name.to_string() }
}

pub fn split_workboard(name: &str) -> Option<NameShape> {
    let (head, rest) = split_tracker(name)?;
    Some(NameShape { fixed: format!("{head}_"), editable: rest.to_string() })
}

// An empty editable part leaves a workboard as its bare tracker, "PJ.145".
pub fn compose(shape: &NameShape) -> String {
    if shape.editable.is_empty() && shape.fixed.ends_with('_') {
        return shape.fixed.trim_end_matches('_').to_string();
    }
    format!("{}{}", shape.fixed, shape.editable)
}

// The new shape holds no spaces, brackets or dated prefix, so any of them marks a legacy name.
pub fn is_legacy_workboard(name: &str) -> bool {
    split_tracker(name).is_some_and(|(_, rest)| rest.contains([' ', '[', '(']) || rest.matches('_').count() >= 2)
}

// Every legacy piece is optional, so a partly renamed folder still parses.
pub fn parse_legacy_workboard(name: &str) -> Option<LegacyWorkboard> {
    let (head, mut rest) = split_tracker(name)?;
    let mut out = LegacyWorkboard { fixed: format!("{head}_"), ..Default::default() };
    if let Some(after) = rest.strip_prefix('(') {
        if let Some((date, tail)) = after.split_once(')') {
            out.date = Some(date.trim().to_string());
            rest = tail.trim_start();
        }
    }
    if let Some((before, after)) = rest.split_once('[') {
        if let Some((holder, tail)) = after.split_once(']') {
            out.breadcrumb = Some(before.trim()).filter(|b| !b.is_empty()).map(str::to_string);
            out.holder = Some(holder.trim().to_string());
            rest = tail.trim_start_matches('_');
        }
    }
    let is_kind = |k: &str| !k.is_empty() && k.bytes().all(|b| b.is_ascii_uppercase());
    // Without a holder the breadcrumb sits right before the kind: "Plans_DOC_Name".
    if out.holder.is_none() {
        let mut parts = rest.splitn(3, '_');
        if let (Some(crumb), Some(kind), Some(tail)) = (parts.next(), parts.next(), parts.next()) {
            if is_kind(kind) && !crumb.trim().is_empty() {
                out.breadcrumb = Some(crumb.trim().to_string());
                out.kind = Some(kind.to_string());
                rest = tail;
            }
        }
    }
    if let Some((kind, tail)) = rest.split_once('_').filter(|_| out.kind.is_none()) {
        if is_kind(kind) {
            out.kind = Some(kind.to_string());
            rest = tail;
        }
    }
    out.name = rest.trim().to_string();
    Some(out)
}

pub fn validate_editable(editable: &str) -> R<()> {
    let fail = |reason: &str| Err(FmError::InvalidName { name: editable.to_string(), reason: reason.to_string() });
    if editable.trim().is_empty() {
        return fail("The name is empty");
    }
    if editable.chars().count() > MAX_EDITABLE_CHARS {
        return fail("The name is too long");
    }
    if editable.chars().any(|c| FORBIDDEN.contains(&c) || c.is_control()) {
        return fail("The name holds a character Windows does not allow");
    }
    if editable.ends_with(['.', ' ']) || editable.starts_with(' ') {
        return fail("The name cannot start with a space or end with a dot or space");
    }
    let stem = editable.split('.').next().unwrap_or(editable);
    if RESERVED_DEVICES.iter().any(|d| stem.eq_ignore_ascii_case(d)) {
        return fail("The name is reserved by Windows");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_round_trip() {
        let s = split_node("03.Toki");
        assert_eq!((s.fixed.as_str(), s.editable.as_str()), ("03.", "Toki"));
        assert_eq!(compose(&s), "03.Toki");
        assert_eq!(split_node("Plain").fixed, "");
    }

    #[test]
    fn workboard_round_trip() {
        let s = split_workboard("PJ.145_Some-Project-Name").unwrap();
        assert_eq!((s.fixed.as_str(), s.editable.as_str()), ("PJ.145_", "Some-Project-Name"));
        assert_eq!(compose(&s), "PJ.145_Some-Project-Name");
        assert_eq!(compose(&NameShape { fixed: "PJ.145_".into(), editable: String::new() }), "PJ.145");
        assert_eq!(split_workboard("pj.7").unwrap().fixed, "pj.7_");
        assert!(split_workboard("03.Toki").is_none());
        assert!(split_workboard("PJ.x_Name").is_none());
    }

    #[test]
    fn legacy_full() {
        let name = "PJ.145_(25-11-14) Plans [Holder-A]_DOC_Some Project Name";
        assert!(is_legacy_workboard(name));
        let l = parse_legacy_workboard(name).unwrap();
        assert_eq!(l.fixed, "PJ.145_");
        assert_eq!(l.date.as_deref(), Some("25-11-14"));
        assert_eq!(l.breadcrumb.as_deref(), Some("Plans"));
        assert_eq!(l.holder.as_deref(), Some("Holder-A"));
        assert_eq!(l.kind.as_deref(), Some("DOC"));
        assert_eq!(l.name, "Some Project Name");
    }

    #[test]
    fn legacy_partial() {
        let l = parse_legacy_workboard("PJ.9_[Holder]_Name Only").unwrap();
        assert_eq!((l.date, l.breadcrumb, l.holder.as_deref(), l.kind, l.name.as_str()), (None, None, Some("Holder"), None, "Name Only"));
        assert!(!is_legacy_workboard("PJ.145_Some-Project-Name"));
    }

    #[test]
    fn editable_validation() {
        assert!(validate_editable("Some-Project-Name").is_ok());
        assert!(validate_editable("").is_err());
        assert!(validate_editable("a:b").is_err());
        assert!(validate_editable("trailing.").is_err());
        assert!(validate_editable("con").is_err());
        assert!(validate_editable(&"x".repeat(MAX_EDITABLE_CHARS + 1)).is_err());
    }
}
