// Search query syntax: `in:200.WORK exclude:node_modules ext:jpg client:Mike status: in-progress plain words`.
use crate::domain::config::OWNER_KEYS;
use crate::domain::search_filters::{kind_exts, Extra};

// The project owner can be searched by any of these names, and the `tags` list as `tag:`.
pub fn canonical_key(key: &str) -> String {
    let key = key.to_lowercase();
    if OWNER_KEYS.contains(&key.as_str()) { OWNER_KEYS[0].to_string() } else if key == "tags" { "tag".to_string() } else { key }
}

// The tags and the owners of a node are stored as one ", "-joined value, so a whole-value match looks at each of them.
pub const TAG_KEY: &str = "tag";
pub const LIST_SEPARATOR: &str = ", ";

pub fn is_list_key(key: &str) -> bool {
    key == TAG_KEY || key == OWNER_KEYS[0]
}

// `in`, its alias `from` and `exclude` complete folders rather than a field, so they are not folded into a field name.
pub fn suggest_key(key: &str) -> String {
    if ["in", "from", "exclude"].iter().any(|k| key.eq_ignore_ascii_case(k)) { "in".to_string() } else { canonical_key(key) }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub scope: Option<String>,
    pub filters: Vec<(String, String)>,
    pub text: Vec<String>,
    pub exclude: Vec<String>,
    pub exts: Vec<String>,
    pub extra: Extra,
}

impl Query {
    // An extension filter asks for files, so no folder can match it.
    pub fn wants_files_only(&self) -> bool {
        !self.exts.is_empty() || self.extra.files_only()
    }

    fn scope_path(&self) -> Option<&str> {
        self.scope.as_deref().filter(|s| s.starts_with('/') || s.trim_matches('/').contains('/')).map(|s| s.trim_matches('/'))
    }

    // How many levels below the path scope, or the storage root, a folder sits.
    pub fn levels(&self, parts: &[String]) -> usize {
        parts.len().saturating_sub(self.scope_path().map_or(0, |s| s.split('/').count()))
    }

    pub fn ext_matches(&self, name: &str) -> bool {
        self.exts.is_empty() || name.rsplit_once('.').is_some_and(|(_, ext)| self.exts.iter().any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(ext)))
    }

    // A path scope rules out every folder that is neither above it nor inside it, so a walk never enters them.
    pub fn outside_scope(&self, parts: &[String]) -> bool {
        let Some(path) = self.scope_path().map(str::to_ascii_lowercase) else { return false };
        let joined = parts.join("/").to_ascii_lowercase();
        !(joined == path || joined.starts_with(&format!("{path}/")) || path.starts_with(&format!("{joined}/")))
    }

    // A leading slash excludes that exact path and what is under it; a bare term excludes anything with a folder or name holding it.
    pub fn excludes(&self, parts: &[String]) -> bool {
        self.exclude.iter().any(|e| match e.strip_prefix('/') {
            Some(path) => {
                let (path, joined) = (path.trim_end_matches('/').to_ascii_lowercase(), parts.join("/").to_ascii_lowercase());
                joined == path || joined.starts_with(&format!("{path}/"))
            }
            None => parts.iter().any(|p| p.to_ascii_lowercase().contains(&e.to_ascii_lowercase())),
        })
    }
}

pub fn parse_query(input: &str) -> Query {
    let mut query = Query::default();
    let mut tokens = split_tokens(input).into_iter();
    while let Some(token) = tokens.next() {
        match token.split_once(':') {
            Some((key, rest)) if !key.is_empty() && !key.contains('"') => {
                // "status: in-progress" puts the value in the next token.
                let value = if rest.is_empty() { tokens.next().unwrap_or_default() } else { rest.to_string() };
                let value = unquote(&value);
                if value.is_empty() {
                    continue;
                }
                match key.to_ascii_lowercase().as_str() {
                    "in" | "from" => query.scope = Some(value),
                    "exclude" => query.exclude.push(value),
                    "ext" => query.exts.push(value),
                    "kind" => query.exts.extend(kind_exts(&value).iter().map(|e| (*e).to_string())),
                    _ if query.extra.take(key, &value) => {}
                    _ => query.filters.push((canonical_key(key), value)),
                }
            }
            _ => query.text.push(unquote(&token)),
        }
    }
    query
}

fn split_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in input.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                current.push(c);
            }
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn unquote(s: &str) -> String {
    s.trim_matches('"').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(k: &str, v: &str) -> (String, String) {
        (k.to_string(), v.to_string())
    }

    #[test]
    fn scope_and_aliased_filter() {
        let q = parse_query("in:200.WORK client:Mike");
        assert_eq!(q.scope.as_deref(), Some("200.WORK"));
        assert_eq!(q.filters, [pair("owner", "Mike")]);
        assert!(q.text.is_empty());
    }

    #[test]
    fn a_space_after_the_colon_still_binds_the_value() {
        assert_eq!(parse_query("status: in-progress").filters, [pair("status", "in-progress")]);
    }

    #[test]
    fn quoted_values_and_plain_words() {
        let q = parse_query(r#"client:"Mike W" fabi "two words""#);
        assert_eq!(q.filters, [pair("owner", "Mike W")]);
        assert_eq!(q.text, ["fabi", "two words"]);
    }

    #[test]
    fn keys_are_case_insensitive_and_empty_filters_are_dropped() {
        let q = parse_query("Status:Hold in:");
        assert_eq!(q.filters, [pair("status", "Hold")]);
        assert_eq!(q.scope, None);
    }

    #[test]
    fn exclude_drops_a_path_or_any_part_holding_a_term() {
        let q = parse_query(r#"exclude:"/300.PRESENCE/01.Web" exclude:node_modules map"#);
        assert_eq!(q.text, ["map"]);
        let parts = |p: &str| p.split('/').map(str::to_string).collect::<Vec<_>>();
        assert!(q.excludes(&parts("300.PRESENCE/01.Web/map")));
        assert!(q.excludes(&parts("100.A/app/Node_Modules/map")));
        assert!(!q.excludes(&parts("300.PRESENCE/01.Website/map")));
    }

    #[test]
    fn ext_matches_the_last_extension_in_any_case() {
        let q = parse_query("ext:jpg ext:.MP4");
        assert!(q.ext_matches("photo.JPG") && q.ext_matches("clip.v2.mp4"));
        assert!(!q.ext_matches("photo.jpeg") && !q.ext_matches("jpg"));
    }

    #[test]
    fn kind_expands_to_extensions_and_depth_counts_from_the_scope() {
        let q = parse_query(r#"kind:video in:"/400. WORK/REV. WORK" depth:1 type:folder"#);
        assert!(q.ext_matches("clip.MKV"));
        let parts = |p: &str| p.split('/').map(str::to_string).collect::<Vec<_>>();
        assert_eq!(q.levels(&parts("400. WORK/REV. WORK/work")), 1);
        assert!(q.extra.depth_ok(1) && !q.extra.depth_ok(2) && q.extra.folders_only());
    }

    #[test]
    fn type_node_and_worknode_take_only_their_tree_type() {
        let node = parse_query("type:node").extra;
        assert!(node.folders_only() && node.type_ok(Some("NODE-L3")) && !node.type_ok(Some("WKB-L3")) && !node.type_ok(None));
        let wkb = parse_query("type:worknode").extra;
        assert!(wkb.type_ok(Some("WKB")) && !wkb.type_ok(Some("NODE-L2")));
        assert!(parse_query("type:folder").extra.type_ok(None));
    }

    #[test]
    fn from_is_the_same_scope_as_in() {
        assert_eq!(parse_query(r#"from:"/300.PRESENCE""#).scope.as_deref(), Some("/300.PRESENCE"));
        assert_eq!(suggest_key("From"), "in");
    }
}
