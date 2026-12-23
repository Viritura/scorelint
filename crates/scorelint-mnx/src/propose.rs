//! Fix proposals: each proposed edit as a JSON patch against the analyzed
//! MNX source.
//!
//! Every edit is applied on its own by the MNX writer, with the writer's usual
//! re-checks, and the result is compared with the source. Only edits that
//! apply in full, and only change a measure's beams or its existing
//! sequences' content, become proposals. A patch replaces or adds values in place,
//! appends to the end of an array with `-`, or inserts or removes array items
//! at or after its own target. Proposals are listed from the end of the
//! document back, so applying any subset in the listed order, one after
//! another to the same source, keeps every later patch's paths valid.

use scorelint_core::fix::ChangeStatus;
use scorelint_core::model::source_sha256;
use scorelint_core::Finding;
use serde_json::{json, Map, Value};

use crate::fix::{apply, pointer_key};
use crate::Result;

pub const SCHEMA_VERSION: u32 = 1;
pub const KIND: &str = "scorelint-fix-proposals";

fn escape(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

/// RFC 6902 operations that turn `before` into `after`.
pub fn diff(path: &str, before: &Value, after: &Value, patch: &mut Vec<Value>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(old), Value::Object(new)) => {
            for key in old.keys().filter(|key| !new.contains_key(*key)) {
                patch.push(json!({ "op": "remove", "path": format!("{path}/{}", escape(key)) }));
            }
            for (key, value) in new {
                let at = format!("{path}/{}", escape(key));
                match old.get(key) {
                    Some(previous) => diff(&at, previous, value, patch),
                    None => patch.push(json!({ "op": "add", "path": at, "value": value })),
                }
            }
        }
        (Value::Array(old), Value::Array(new)) => {
            let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
            let room = old.len().min(new.len()) - prefix;
            let suffix = old
                .iter()
                .rev()
                .zip(new.iter().rev())
                .take(room)
                .take_while(|(a, b)| a == b)
                .count();
            let old_middle = old.len() - prefix - suffix;
            let new_middle = new.len() - prefix - suffix;
            let paired = old_middle.min(new_middle);
            for offset in 0..paired {
                let index = prefix + offset;
                diff(&format!("{path}/{index}"), &old[index], &new[index], patch);
            }
            let appends = suffix == 0;
            for offset in paired..new_middle {
                let index = prefix + offset;
                let at = if appends {
                    format!("{path}/-")
                } else {
                    format!("{path}/{index}")
                };
                patch.push(json!({ "op": "add", "path": at, "value": new[index] }));
            }
            for offset in (paired..old_middle).rev() {
                patch
                    .push(json!({ "op": "remove", "path": format!("{path}/{}", prefix + offset) }));
            }
        }
        _ => patch.push(json!({ "op": "replace", "path": path, "value": after })),
    }
}

/// Whether `path` lies in a part measure's `beams`, or in the `content` of
/// one of its existing sequences. Hosts can commit such a patch as a
/// measure edit; an edit that adds a sequence or changes voice settings, such
/// as a whole-measure rest fill, is left to `scorelint fix`.
fn measure_local(path: &str) -> bool {
    let tokens: Vec<&str> = path.split('/').collect();
    let number = |token: &str| {
        !token.is_empty()
            && token.bytes().all(|b| b.is_ascii_digit())
            && (token == "0" || !token.starts_with('0'))
    };
    match tokens.as_slice() {
        ["", "parts", part, "measures", measure, rest @ ..] if number(part) && number(measure) => {
            matches!(rest, ["beams", ..])
                || matches!(rest, ["sequences", sequence, "content", ..] if number(sequence))
        }
        _ => false,
    }
}

/// The proposal set for `findings` reported on `input`, in the
/// `scorelint-fix-proposals` format described in `docs/fix-proposals.md`.
pub fn propose(input: &str, findings: &[Finding]) -> Result<Value> {
    let before: Value = serde_json::from_str(input)?;
    let mut proposals = Vec::new();
    for finding in findings {
        let Some(suggestion) = &finding.suggestion else {
            continue;
        };
        let Some(edit) = &suggestion.edit else {
            continue;
        };
        let rewrite = apply(input, std::slice::from_ref(edit))?;
        if rewrite.changes.is_empty()
            || rewrite
                .changes
                .iter()
                .any(|change| change.status != ChangeStatus::Applied)
        {
            continue;
        }
        let after: Value = serde_json::from_slice(&rewrite.source)?;
        let mut patch = Vec::new();
        diff("", &before, &after, &mut patch);
        if !patch
            .iter()
            .all(|op| op["path"].as_str().is_some_and(measure_local))
        {
            continue;
        }
        let Some(first) = patch.first().and_then(|op| op["path"].as_str()) else {
            continue;
        };
        let order = pointer_key(first);
        let mut proposal = Map::new();
        proposal.insert(
            "id".to_owned(),
            json!(format!(
                "{}:{}:{}",
                finding.rule_id,
                finding.message_id.as_deref().unwrap_or("fix"),
                finding.location.selector
            )),
        );
        proposal.insert("ruleId".to_owned(), json!(finding.rule_id));
        proposal.insert("severity".to_owned(), json!(finding.severity));
        proposal.insert("message".to_owned(), json!(finding.message));
        if let Some(id) = &finding.message_id {
            proposal.insert("messageId".to_owned(), json!(id));
        }
        if !finding.data.is_empty() {
            proposal.insert("data".to_owned(), json!(finding.data));
        }
        proposal.insert("description".to_owned(), json!(suggestion.description));
        proposal.insert("location".to_owned(), json!(finding.location));
        proposal.insert("patch".to_owned(), Value::Array(patch));
        proposals.push((order, Value::Object(proposal)));
    }
    proposals.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(json!({
        "schemaVersion": SCHEMA_VERSION,
        "kind": KIND,
        "source": { "format": "mnx", "sha256": source_sha256(input) },
        "proposals": proposals.into_iter().map(|(_, proposal)| proposal).collect::<Vec<_>>(),
    }))
}
