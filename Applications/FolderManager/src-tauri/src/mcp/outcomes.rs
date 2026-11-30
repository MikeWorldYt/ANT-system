// The worknode outcome tools of `write.rs`: delivering and restoring outputs, a node's Outcomes defaults and templates.
use serde::Deserialize;
use serde_json::Value;

use super::protocol::{RpcError, INVALID_PARAMS};
use super::tools::args;
use super::write::{path, plain, quoted, search};
use super::Server;
use crate::domain::config::WkbStatus;
use crate::domain::error::{FmError, R};
use crate::services::backup::stamp::local_date;
use crate::services::mutations::{self, Mutation};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CloseArgs {
    rel_parts: Vec<String>,
    date: Option<String>,
    #[serde(default)]
    all: bool,
    mark_done: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RestoreArgs {
    rel_parts: Vec<String>,
    status: Option<WkbStatus>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateArgs {
    name: String,
    identifier: Option<String>,
    description: Option<String>,
    from: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DefaultArgs {
    rel_parts: Vec<String>,
    key: String,
    value: Option<String>,
}

fn with_status(status: Option<Mutation>, mut changed: Mutation) -> Mutation {
    changed.warnings.extend(status.into_iter().flat_map(|m| m.warnings));
    changed
}

pub(super) fn call(server: &Server, name: &str, arguments: &Value) -> Result<R<Value>, RpcError> {
    Ok(match name {
        "close_worknode" => {
            let a: CloseArgs = args(name, arguments)?;
            let (rel, done, date) = (&a.rel_parts, a.mark_done.unwrap_or(true), a.date.clone().unwrap_or_else(local_date));
            let changed = format!("Delivered the output of {}{}", path(rel), if done { " and set it done" } else { "" });
            server.change(name, vec![plain(rel)], changed, search(&|root| {
                if !a.all && !mutations::pending_output(root, rel)? {
                    return Err(FmError::InvalidPath { rel_parts: rel.clone(), reason: "no output to deliver: set one with set_output, or pass `all` to deliver the whole worknode".to_string() });
                }
                // Status first, as the app does, so a retried delivery never repeats it.
                let status = done.then(|| mutations::set_details(root, rel, Some(WkbStatus::Done), None)).transpose()?;
                Ok(with_status(status, mutations::deliver(root, rel, &date, a.all)?))
            }))
        }
        "restore_output" => {
            let a: RestoreArgs = args(name, arguments)?;
            if a.status == Some(WkbStatus::Done) {
                return Err((INVALID_PARAMS, "Invalid arguments for restore_output: `status` must be an open one, not done".to_string()));
            }
            let rel = &a.rel_parts;
            server.change(name, vec![plain(rel)], format!("Restored the output of {}", path(rel)), search(&|root| {
                let status = a.status.map(|s| mutations::set_details(root, rel, Some(s), None)).transpose()?;
                Ok(with_status(status, mutations::restore(root, rel)?))
            }))
        }
        "set_outcome_default" => {
            let a: DefaultArgs = args(name, arguments)?;
            let key = match a.key.as_str() {
                "output" => mutations::DEFAULT_OUTPUT,
                "status" => mutations::DEFAULT_STATUS,
                "owner" => mutations::DEFAULT_OWNER,
                "template" => mutations::DEFAULT_TEMPLATE,
                other => return Err((INVALID_PARAMS, format!("Invalid arguments for set_outcome_default: unknown key {}", quoted(other)))),
            };
            let rel = &a.rel_parts;
            server.change(name, vec![plain(rel)], format!("Set the default {} of {}", a.key, path(rel)), search(&|root| {
                let found = mutations::outcome_defaults(root, rel)?;
                let outcomes = found.ok_or_else(|| FmError::InvalidPath { rel_parts: rel.clone(), reason: "no Outcomes folder here".to_string() })?.outcomes;
                mutations::set_default(root, &outcomes, key, a.value.as_deref())
            }))
        }
        "create_template" => {
            let a: TemplateArgs = args(name, arguments)?;
            server.change(name, Vec::new(), format!("Created the template {}", quoted(&a.name)), |root| {
                mutations::make_template(root, a.identifier.as_deref(), &a.name, a.description.as_deref(), a.from.as_deref())
            })
        }
        _ => return Err((INVALID_PARAMS, format!("Unknown tool: {name}"))),
    })
}
