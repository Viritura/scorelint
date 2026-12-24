use scorelint_core::model::Score;
use scorelint_core::rest_grouping::RegroupRests;
use serde_json::Value;

use super::split::{event_indices, note_value_json};
use super::{unrepresented, Json, References, Reread, Scope, INVALID};

pub(crate) fn regroup_rests(
    score: &Score,
    scope: &Scope<'_>,
    references: &References<'_>,
    reread: &dyn Reread,
    text: &mut String,
    edit: &RegroupRests,
) -> Result<(), String> {
    let [part, measure, sequence, item] = edit
        .rests
        .first()
        .and_then(|at| event_indices(&at.selector))
        .ok_or("the rests are not in a sequence's top-level content")?;
    let model = score
        .parts
        .get(part)
        .ok_or("the part could not be located")?;
    let original = edit.validate(
        model
            .measures
            .get(measure)
            .ok_or("the measure could not be located")?,
    )?;
    if unrepresented(score, model, measure) {
        return Err("the measure contains content the MNX reader cannot represent".to_owned());
    }
    let sequence_path = format!("/parts/{part}/measures/{measure}/sequences/{sequence}");
    let content_path = format!("{sequence_path}/content");
    let fields = |index| format!("{content_path}/{index}");
    let mut first_raw = None;
    for (offset, at) in edit.rests.iter().enumerate() {
        let expected = fields(item + offset);
        if at.selector != expected {
            return Err("regrouped rests must be adjacent in the same MNX sequence".to_owned());
        }
        let raw = scope
            .root
            .pointer(
                scope
                    .local(&expected)
                    .ok_or("the rest source could not be located")?,
            )
            .and_then(Value::as_object)
            .ok_or("a rest could not be located in the source")?;
        if raw.get("type").and_then(Value::as_str) != Some("event")
            || !raw
                .get("rest")
                .and_then(Value::as_object)
                .is_some_and(|rest| rest.is_empty())
            || raw
                .keys()
                .any(|key| !matches!(key.as_str(), "type" | "id" | "rest" | "duration" | "staff"))
            || raw
                .get("duration")
                .and_then(Value::as_object)
                .is_none_or(|value| {
                    value
                        .keys()
                        .any(|key| !matches!(key.as_str(), "base" | "dots"))
                })
        {
            return Err("rests with markings or extra properties are not regrouped".to_owned());
        }
        if raw
            .get("id")
            .is_some_and(|id| id.as_str().is_none_or(|id| !references.is_unreferenced(id)))
        {
            return Err("a rest is referenced elsewhere in the MNX source".to_owned());
        }
        first_raw.get_or_insert(raw);
    }
    let json = Json(text.as_bytes());
    let span = |path: &str| {
        let start = json
            .pointer(
                scope
                    .local(path)
                    .ok_or("the rest source could not be located")?,
            )
            .ok_or("the rest source could not be located")?;
        let end = json.end(start).ok_or("the rest source could not be read")?;
        Ok::<_, &str>(start..end)
    };
    let mut rewritten = text.clone();
    if edit.whole_measure {
        let content = scope
            .root
            .pointer(
                scope
                    .local(&content_path)
                    .ok_or("the rest source could not be located")?,
            )
            .and_then(Value::as_array);
        if item != 0 || !content.is_some_and(|items| items.len() == edit.rests.len()) {
            return Err("a whole-measure rest must replace the entire sequence content".to_owned());
        }
        rewritten.replace_range(span(&content_path)?, r#"[], "fullMeasure": {}"#);
    } else {
        let first = first_raw.ok_or("no rest was selected")?;
        let pieces = edit
            .durations
            .iter()
            .enumerate()
            .map(|(index, duration)| {
                let value =
                    note_value_json(*duration).ok_or("a rest has no supported MNX value")?;
                let mut raw = first.clone();
                if index != 0 {
                    raw.remove("id");
                }
                raw.insert("duration".to_owned(), value);
                Ok(serde_json::to_string(&raw).expect("values serialize"))
            })
            .collect::<Result<Vec<_>, &str>>()?;
        let start = span(&fields(item))?.start;
        let end = span(&fields(item + edit.rests.len() - 1))?.end;
        rewritten.replace_range(start..end, &pieces.join(", "));
    }
    let check = reread
        .measure(&rewritten, part, measure)
        .map_err(|error| format!("{INVALID}: {error}"))?
        .ok_or("the rewritten measure could not be read")?;
    let mut start = original.start;
    for (index, &duration) in edit.durations.iter().enumerate() {
        let path = if edit.whole_measure {
            sequence_path.clone()
        } else {
            fields(item + index)
        };
        if !check.events.iter().any(|piece| {
            piece.location.selector == path && edit.matches_piece(piece, original, start, duration)
        }) {
            return Err("the rewritten measure does not contain the expected rests".to_owned());
        }
        start += duration;
    }
    *text = rewritten;
    Ok(())
}
