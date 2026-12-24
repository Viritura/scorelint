//! Fix proposals: each proposed edit as a JSON patch against the analyzed
//! MNX source.
//!
//! Every edit is applied on its own, with the MNX writer's usual re-checks,
//! and the result is compared with the source. Only edits that apply in full,
//! and only change a measure's beams or its existing sequences' content,
//! become proposals. A patch replaces or adds values in place, appends to the
//! end of an array with `-`, or inserts or removes array items at or after its
//! own target. Proposals are listed from the end of the document back, so
//! applying any subset in the listed order, one after another to the same
//! source, keeps every later patch's paths valid.
//!
//! The source is read once. Each edit then rewrites, re-reads, and compares
//! only the text of the measure it targets, so the cost grows with the size of
//! the document plus the number of edits rather than their product. An edit
//! whose result cannot be settled from its measure alone falls back to the
//! whole-document writer, which gives the same result more slowly.

use std::collections::{BTreeMap, HashMap, HashSet};

use scorelint_core::diagnostic::SemanticEdit;
use scorelint_core::fix::ChangeStatus;
use scorelint_core::model::{source_sha256, Event, Measure, Score};
use scorelint_core::rest_grouping::RegroupRests;
use scorelint_core::Finding;
use serde_json::{json, Map, Value};

use crate::fix::{
    apply, measure_of, measure_spans, move_slur_end, pointer_key, regroup_rests, respell,
    split_beam, split_event, References, Reread, Respelling, Scope, INVALID,
};
use crate::value::invalid;
use crate::{parse, MeasureReader, Pending, Result};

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

// Restrict array removals to this run even if a neighboring rest has the
// same JSON value as a rewritten rest.
fn regroup_patch(scope: &Scope<'_>, after: &Value, edit: &RegroupRests) -> Option<Vec<Value>> {
    let (parent, index) = edit.rests.first()?.selector.rsplit_once('/')?;
    let index = index.parse::<usize>().ok()?;
    let local = scope.local(parent)?;
    let old = scope.root.pointer(local)?.as_array()?;
    let new = after.pointer(local)?.as_array()?;
    let mut patch = Vec::new();
    for offset in 0..edit.durations.len() {
        let at = index + offset;
        diff(
            &format!("{parent}/{at}"),
            old.get(at)?,
            new.get(at)?,
            &mut patch,
        );
    }
    for at in (index + edit.durations.len()..index + edit.rests.len()).rev() {
        patch.push(json!({ "op": "remove", "path": format!("{parent}/{at}") }));
    }
    Some(patch)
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

/// The source read once, for applying edits measure by measure.
struct Document<'a> {
    input: &'a str,
    root: &'a Value,
    score: Score,
    reader: MeasureReader,
    references: References<'a>,
    spans: Vec<Vec<(usize, usize)>>,
    /// For each part, the measure holding each event ID.
    events: Vec<HashMap<String, usize>>,
    /// For each part, the measure holding each note ID.
    notes: Vec<HashMap<String, usize>>,
}

impl<'a> Document<'a> {
    /// `None` when the measures cannot be located, so every edit takes the
    /// whole-document path.
    fn new(input: &'a str, root: &'a Value, score: Score) -> Option<Self> {
        let reader = MeasureReader::new(root).ok()?;
        let spans = measure_spans(input)?;
        if spans.len() != score.parts.len()
            || spans
                .iter()
                .zip(&score.parts)
                .any(|(spans, part)| spans.len() != part.measures.len())
        {
            return None;
        }
        let mut events = Vec::new();
        let mut notes = Vec::new();
        for part in &score.parts {
            let mut part_events = HashMap::new();
            let mut part_notes = HashMap::new();
            for measure in &part.measures {
                for event in &measure.events {
                    if let Some(id) = &event.id {
                        part_events.insert(id.clone(), measure.index);
                    }
                    for id in event.notes.iter().filter_map(|note| note.id.as_ref()) {
                        part_notes.insert(id.clone(), measure.index);
                    }
                }
            }
            events.push(part_events);
            notes.push(part_notes);
        }
        Some(Self {
            input,
            root,
            score,
            reader,
            references: References::new(root),
            spans,
            events,
            notes,
        })
    }
}

/// Re-reads one rewritten measure in place of the original.
struct MeasureCheck<'d, 'a> {
    document: &'d Document<'a>,
    part: usize,
    measure: usize,
    old: &'d Value,
}

impl MeasureCheck<'_, '_> {
    /// The rewritten measure and what it adds to its part's pending ties and
    /// slurs, or an error if the part would no longer read. `None` when that
    /// cannot be settled from the measure alone.
    fn read(&self, raw: &Value) -> Option<Result<(Measure, Pending)>> {
        let (measure, pending) =
            match self
                .document
                .reader
                .measure(self.part, self.measure, self.old, raw)?
            {
                Ok(read) => read,
                Err(error) => return Some(Err(error)),
            };
        // IDs elsewhere in the part are unique already, so a repeat is one
        // that this measure repeats or takes from another measure.
        let elsewhere = |ids: &HashMap<String, usize>, id: &String| {
            ids.get(id).is_some_and(|&at| at != self.measure)
        };
        let mut events = HashSet::new();
        let mut notes = HashSet::new();
        for event in &measure.events {
            if let Some(id) = &event.id {
                if !events.insert(id) || elsewhere(&self.document.events[self.part], id) {
                    return Some(Err(invalid(
                        &event.location.selector,
                        format!("duplicate event ID {id:?}"),
                    )));
                }
            }
            for note in &event.notes {
                if let Some(id) = &note.id {
                    if !notes.insert(id) || elsewhere(&self.document.notes[self.part], id) {
                        return Some(Err(invalid(
                            &note.location.selector,
                            format!("duplicate note ID {id:?}"),
                        )));
                    }
                }
            }
        }
        Some(Ok((measure, pending)))
    }

    /// The event with `id` in the part once this measure is rewritten.
    fn event<'m>(&'m self, rewritten: &'m Measure, id: &str) -> Option<&'m Event> {
        if let Some(event) = rewritten
            .events
            .iter()
            .find(|event| event.id.as_deref() == Some(id))
        {
            return Some(event);
        }
        let &at = self.document.events[self.part].get(id)?;
        if at == self.measure {
            return None;
        }
        self.document.score.parts[self.part].measures[at]
            .events
            .iter()
            .find(|event| event.id.as_deref() == Some(id))
    }
}

impl Reread for MeasureCheck<'_, '_> {
    fn measure(&self, text: &str, part: usize, measure: usize) -> Result<Option<Measure>> {
        let undecided = || {
            invalid(
                &format!("/parts/{part}/measures/{measure}"),
                "the measure cannot be checked on its own",
            )
        };
        if (part, measure) != (self.part, self.measure) {
            return Err(undecided());
        }
        let raw: Value = serde_json::from_str(text)?;
        self.read(&raw)
            .ok_or_else(undecided)?
            .map(|(measure, _)| Some(measure))
    }
}

/// The result of applying one edit to its measure.
enum Outcome {
    Patch(Vec<Value>),
    /// The writer skips the edit.
    Skipped,
    /// Only the whole-document writer can settle the edit.
    Undecided,
}

/// Apply `edit` to the text of the measure it targets, as `apply` would apply
/// it alone to the whole document, and compare that measure with the source.
fn measure_patch(document: &Document<'_>, edit: &SemanticEdit) -> Outcome {
    let location = match edit {
        SemanticEdit::SplitEvent { location, .. }
        | SemanticEdit::SplitBeam { location, .. }
        | SemanticEdit::Respell { location, .. }
        | SemanticEdit::MoveSlurEnd { location, .. } => location,
        SemanticEdit::RegroupRests(edit) => {
            let Some(first) = edit.rests.first() else {
                return Outcome::Skipped;
            };
            first
        }
        // A rest fill adds a sequence, which is never measure-local.
        SemanticEdit::FillMeasureRests { .. } => return Outcome::Skipped,
    };
    let Some((part, measure)) = measure_of(&location.selector) else {
        return Outcome::Undecided;
    };
    let Some(&(start, end)) = document
        .spans
        .get(part)
        .and_then(|spans| spans.get(measure))
    else {
        return Outcome::Undecided;
    };
    let base = format!("/parts/{part}/measures/{measure}");
    let Some(old) = document.root.pointer(&base) else {
        return Outcome::Undecided;
    };
    let scope = Scope {
        base: &base,
        root: old,
    };
    let check = MeasureCheck {
        document,
        part,
        measure,
        old,
    };
    let score = &document.score;
    let mut text = document.input[start..end].to_owned();
    let result = match edit {
        SemanticEdit::RegroupRests(edit) => {
            regroup_rests(score, &scope, &document.references, &check, &mut text, edit)
        }
        SemanticEdit::SplitEvent { durations, .. } => split_event(
            score,
            &scope,
            &document.references,
            &check,
            &mut text,
            location,
            durations,
        ),
        SemanticEdit::SplitBeam { at, .. } => {
            split_beam(score, &scope, &check, &mut text, location, at)
        }
        SemanticEdit::Respell {
            written,
            sounding_midi,
            ..
        } => {
            let target = Respelling {
                written: *written,
                sounding_midi: *sounding_midi,
            };
            respell(score, &scope, &mut text, location, target, &BTreeMap::new())
        }
        SemanticEdit::MoveSlurEnd {
            target, end_note, ..
        } => move_slur_end(
            score,
            &scope,
            &mut text,
            location,
            target,
            end_note,
            &BTreeMap::new(),
        ),
        SemanticEdit::FillMeasureRests { .. } => unreachable!("fills are not proposed"),
    };
    match result {
        Ok(()) => {}
        Err(reason) if reason.starts_with(INVALID) => return Outcome::Undecided,
        Err(_) => return Outcome::Skipped,
    }
    let Ok(after) = serde_json::from_str::<Value>(&text) else {
        return Outcome::Undecided;
    };
    // The writer confirms that a respelling or slur move reads back as
    // intended, and fails outright if not; leave any doubt to it.
    let confirmed = match edit {
        SemanticEdit::Respell {
            written,
            sounding_midi,
            ..
        } => match check.read(&after) {
            Some(Ok((rewritten, _))) => rewritten
                .events
                .iter()
                .flat_map(|event| &event.notes)
                .find(|note| note.location.selector == location.selector)
                .is_some_and(|note| {
                    note.written == Some(*written) && note.sounding_midi == Some(*sounding_midi)
                }),
            _ => false,
        },
        SemanticEdit::MoveSlurEnd { end_note, .. } => match check.read(&after) {
            Some(Ok((rewritten, pending))) => pending
                .slurs
                .iter()
                .find(|slur| slur.selector() == location.selector)
                .and_then(|slur| Some(slur.end_notes(check.event(&rewritten, slur.target())?)))
                .is_some_and(|ends| ends.len() == 1 && ends[0].selector == end_note.selector),
            _ => false,
        },
        _ => true,
    };
    if !confirmed {
        return Outcome::Undecided;
    }
    if let SemanticEdit::RegroupRests(edit) = edit {
        return regroup_patch(&scope, &after, edit).map_or(Outcome::Undecided, Outcome::Patch);
    }
    let mut patch = Vec::new();
    diff(&base, old, &after, &mut patch);
    Outcome::Patch(patch)
}

/// Apply `edit` alone to the whole document and compare it with `before`.
/// `None` when the writer does not apply it in full.
fn document_patch(input: &str, before: &Value, edit: &SemanticEdit) -> Result<Option<Vec<Value>>> {
    let rewrite = apply(input, std::slice::from_ref(edit))?;
    if rewrite.changes.is_empty()
        || rewrite
            .changes
            .iter()
            .any(|change| change.status != ChangeStatus::Applied)
    {
        return Ok(None);
    }
    let after: Value = serde_json::from_slice(&rewrite.source)?;
    if let SemanticEdit::RegroupRests(edit) = edit {
        return Ok(regroup_patch(
            &Scope {
                base: "",
                root: before,
            },
            &after,
            edit,
        ));
    }
    let mut patch = Vec::new();
    diff("", before, &after, &mut patch);
    Ok(Some(patch))
}

/// The proposal set for `findings` reported on `input`, in the
/// `scorelint-fix-proposals` format described in `docs/fix-proposals.md`.
pub fn propose(input: &str, findings: &[Finding]) -> Result<Value> {
    proposals(input, findings, true).map(|(set, _)| set)
}

/// `propose`, with how many edits it had to apply to the whole document.
#[doc(hidden)]
pub fn propose_counting_document_edits(
    input: &str,
    findings: &[Finding],
) -> Result<(Value, usize)> {
    proposals(input, findings, true)
}

/// `propose`, applying every edit to the whole document. Slower, and kept to
/// show that `propose` gives the same result.
#[doc(hidden)]
pub fn propose_by_document(input: &str, findings: &[Finding]) -> Result<Value> {
    proposals(input, findings, false).map(|(set, _)| set)
}

fn proposals(input: &str, findings: &[Finding], by_measure: bool) -> Result<(Value, usize)> {
    let before: Value = serde_json::from_str(input)?;
    let mut document = None;
    let mut document_edits = 0;
    let mut proposals = Vec::new();
    // Let applicable regroupings claim their rests before proposing a split
    // of any of those same rests, just as the batch writer does.
    let is_regrouping = |finding: &&Finding| {
        matches!(
            finding
                .suggestion
                .as_ref()
                .and_then(|suggestion| suggestion.edit.as_ref()),
            Some(SemanticEdit::RegroupRests(_))
        )
    };
    let mut regrouped = HashSet::new();
    for finding in findings
        .iter()
        .filter(is_regrouping)
        .chain(findings.iter().filter(|finding| !is_regrouping(finding)))
    {
        let Some(suggestion) = &finding.suggestion else {
            continue;
        };
        let Some(edit) = &suggestion.edit else {
            continue;
        };
        match edit {
            SemanticEdit::RegroupRests(edit)
                if edit.whole_measure
                    || edit.rests.iter().any(|at| regrouped.contains(&at.selector)) =>
            {
                continue
            }
            SemanticEdit::SplitEvent { location, .. } if regrouped.contains(&location.selector) => {
                continue
            }
            _ => {}
        }
        let outcome = if by_measure {
            if document.is_none() {
                // The writer reads the source before applying anything, and
                // fails the same way.
                document = Some(Document::new(input, &before, parse(input)?));
            }
            match document.as_ref().and_then(Option::as_ref) {
                Some(document) => measure_patch(document, edit),
                None => Outcome::Undecided,
            }
        } else {
            Outcome::Undecided
        };
        let patch = match outcome {
            Outcome::Patch(patch) => patch,
            Outcome::Skipped => continue,
            Outcome::Undecided => {
                document_edits += 1;
                match document_patch(input, &before, edit)? {
                    Some(patch) => patch,
                    None => continue,
                }
            }
        };
        if !patch
            .iter()
            .all(|op| op["path"].as_str().is_some_and(measure_local))
        {
            continue;
        }
        let Some(first) = patch.first().and_then(|op| op["path"].as_str()) else {
            continue;
        };
        if let SemanticEdit::RegroupRests(edit) = edit {
            regrouped.extend(edit.rests.iter().map(|at| at.selector.clone()));
        }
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
    let set = json!({
        "schemaVersion": SCHEMA_VERSION,
        "kind": KIND,
        "source": { "format": "mnx", "sha256": source_sha256(input) },
        "proposals": proposals.into_iter().map(|(_, proposal)| proposal).collect::<Vec<_>>(),
    });
    Ok((set, document_edits))
}
