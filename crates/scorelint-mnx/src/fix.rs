//! Apply semantic edits to MNX source text.
//!
//! Each target is re-checked against the current source before it is changed:
//! a measure must still be blank before a rest is added, a note must still
//! sound the pitch the rule saw before it is respelled, and a slur must still
//! end on a note tied to the proposed end before it is moved. New values are
//! spliced into the original text so unrelated content and formatting are kept
//! byte for byte.

use std::collections::{BTreeMap, BTreeSet};

use scorelint_core::diagnostic::SemanticEdit;
use scorelint_core::fix::{Change, ChangeStatus, Rewrite};
use scorelint_core::model::{Event, Fact, Measure, Note, Part, Score, SourceLocation};
use scorelint_core::pitch::Pitch;
use serde_json::Value;

use crate::value::invalid;
use crate::{parse, Result};

mod regroup;
mod split;

pub(crate) use regroup::regroup_rests;
pub(crate) use split::{pointer_key, References, INVALID};
pub(crate) use split::{split_beam, split_event};

/// The text an edit rewrites: the whole document, or one value in it.
pub(crate) struct Scope<'a> {
    /// JSON pointer of the text within the document, empty for the whole
    /// document.
    pub base: &'a str,
    /// The text's value before the edit.
    pub root: &'a Value,
}

impl Scope<'_> {
    /// `pointer`, a document selector, relative to this scope's text.
    pub(crate) fn local<'p>(&self, pointer: &'p str) -> Option<&'p str> {
        let rest = pointer.strip_prefix(self.base)?;
        (rest.is_empty() || rest.starts_with('/')).then_some(rest)
    }
}

/// Reads rewritten scope text back for the checks an edit makes on its
/// result.
pub(crate) trait Reread {
    /// Measure `measure` of part `part` as read from `text`, or an error if
    /// the rewritten score would not be valid.
    fn measure(&self, text: &str, part: usize, measure: usize) -> Result<Option<Measure>>;
}

struct WholeDocument;

impl Reread for WholeDocument {
    fn measure(&self, text: &str, part: usize, measure: usize) -> Result<Option<Measure>> {
        Ok(parse(text)?
            .parts
            .into_iter()
            .nth(part)
            .and_then(|part| part.measures.into_iter().nth(measure)))
    }
}

/// Apply the edits this writer supports to `input`. Unsupported edits and
/// targets that are no longer safe to change are reported as skipped. An error
/// means the input could not be read, and nothing should be written.
pub fn apply(input: &str, edits: &[SemanticEdit]) -> Result<Rewrite> {
    let score = parse(input)?;
    let root: Value = serde_json::from_str(input)?;
    let mut text = input.to_owned();
    let mut filled = BTreeSet::new();
    let mut respelled = BTreeMap::new();
    let mut moved = BTreeMap::new();
    let mut changes = Vec::new();
    let mut structural = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        match edit {
            SemanticEdit::SplitEvent { location, .. }
            | SemanticEdit::SplitBeam { location, .. } => {
                structural.push((index, location, location, false));
            }
            SemanticEdit::RegroupRests(edit) => {
                if let Some((first, rest)) = edit.rests.split_first() {
                    structural.push((index, first, rest.last().unwrap_or(first), true));
                } else {
                    changes.push(Change::skipped(
                        index,
                        SourceLocation::new(""),
                        "no rests were selected",
                    ));
                }
            }
            SemanticEdit::FillMeasureRests { staff, measures } => {
                for location in measures {
                    let status = match fill(&score, &root, &mut text, *staff, location, &filled) {
                        Ok(target) => {
                            filled.insert(target);
                            ChangeStatus::Applied
                        }
                        Err(reason) => ChangeStatus::Skipped { reason },
                    };
                    changes.push(Change {
                        edit: index,
                        location: location.clone(),
                        status,
                    });
                }
            }
            SemanticEdit::Respell {
                location,
                written,
                sounding_midi,
            } => {
                let target = Respelling {
                    written: *written,
                    sounding_midi: *sounding_midi,
                };
                let scope = Scope {
                    base: "",
                    root: &root,
                };
                let status = match respell(&score, &scope, &mut text, location, target, &respelled)
                {
                    Ok(()) => {
                        respelled.insert(location.selector.clone(), target);
                        ChangeStatus::Applied
                    }
                    Err(reason) => ChangeStatus::Skipped { reason },
                };
                changes.push(Change {
                    edit: index,
                    location: location.clone(),
                    status,
                });
            }
            SemanticEdit::MoveSlurEnd {
                location,
                target,
                end_note,
            } => {
                let scope = Scope {
                    base: "",
                    root: &root,
                };
                let status = match move_slur_end(
                    &score, &scope, &mut text, location, target, end_note, &moved,
                ) {
                    Ok(()) => {
                        moved.insert(location.selector.clone(), end_note.selector.clone());
                        ChangeStatus::Applied
                    }
                    Err(reason) => ChangeStatus::Skipped { reason },
                };
                changes.push(Change {
                    edit: index,
                    location: location.clone(),
                    status,
                });
            }
        }
    }
    // Work back from the last affected selector. A regrouping takes priority
    // over a split of one of its rests, but only if it can be applied safely.
    structural.sort_by_key(|entry| std::cmp::Reverse((pointer_key(&entry.2.selector), entry.3)));
    let mut changed_targets = BTreeSet::new();
    let mut current: Option<std::result::Result<Value, String>> = None;
    for (index, location, _, _) in structural {
        let targets = match &edits[index] {
            SemanticEdit::RegroupRests(edit) => edit.rests.as_slice(),
            _ => std::slice::from_ref(location),
        };
        let result = if !targets
            .iter()
            .any(|at| changed_targets.contains(&at.selector))
        {
            let read = current.get_or_insert_with(|| {
                serde_json::from_str::<Value>(&text).map_err(|error| error.to_string())
            });
            match read {
                Ok(current) => {
                    let scope = Scope {
                        base: "",
                        root: current,
                    };
                    match &edits[index] {
                        SemanticEdit::SplitEvent { durations, .. } => split_event(
                            &score,
                            &scope,
                            &References::new(current),
                            &WholeDocument,
                            &mut text,
                            location,
                            durations,
                        ),
                        SemanticEdit::SplitBeam { at, .. } => {
                            split_beam(&score, &scope, &WholeDocument, &mut text, location, at)
                        }
                        SemanticEdit::RegroupRests(edit) => regroup_rests(
                            &score,
                            &scope,
                            &References::new(current),
                            &WholeDocument,
                            &mut text,
                            edit,
                        ),
                        _ => unreachable!("only structural edits are deferred"),
                    }
                }
                Err(error) => Err(error.clone()),
            }
        } else {
            Err(format!("{} overlaps an earlier edit", location.selector))
        };
        if result.is_ok() {
            changed_targets.extend(targets.iter().map(|at| at.selector.clone()));
            current = None;
        }
        changes.push(Change {
            edit: index,
            location: location.clone(),
            status: match result {
                Ok(()) => ChangeStatus::Applied,
                Err(reason) => ChangeStatus::Skipped { reason },
            },
        });
    }
    changes.sort_by_key(|change| change.edit);
    verify(&text, &filled, &respelled, &moved)?;
    Ok(Rewrite {
        source: text.into_bytes(),
        changes,
    })
}

/// Part index, measure index, and staff of a filled measure.
type Target = (usize, usize, u32);

fn index(text: &str) -> Option<usize> {
    (!text.is_empty()
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text == "0" || !text.starts_with('0')))
    .then(|| text.parse().ok())
    .flatten()
}

fn measure_selector(selector: &str) -> Option<(usize, usize)> {
    let rest = selector.strip_prefix("/parts/")?;
    let (part, rest) = rest.split_once('/')?;
    let measure = rest.strip_prefix("measures/")?;
    Some((index(part)?, index(measure)?))
}

fn has_content(part: &Part, measure: usize, staff: u32) -> bool {
    part.measures[measure].events.iter().any(|event| {
        event.staff == staff
            || event
                .notes
                .iter()
                .any(|note| note.location.staff == Some(staff))
    })
}

fn uses_staff(part: &Part, staff: u32) -> bool {
    (0..part.measures.len()).any(|measure| has_content(part, measure, staff))
        || part
            .measures
            .iter()
            .any(|measure| measure.clefs.iter().any(|clef| clef.staff == staff))
}

fn unrepresented(score: &Score, part: &Part, measure: usize) -> bool {
    score.limitations.iter().any(|limitation| {
        matches!(limitation.fact, Fact::Rhythm | Fact::Voices)
            && limitation.part_id.as_ref().is_none_or(|id| *id == part.id)
            && limitation
                .location
                .as_ref()
                .and_then(|location| location.measure_index)
                .is_none_or(|index| index == measure)
    })
}

/// Re-check one measure and insert its rest, or explain why it was skipped.
fn fill(
    score: &Score,
    root: &Value,
    text: &mut String,
    staff: u32,
    location: &SourceLocation,
    filled: &BTreeSet<Target>,
) -> std::result::Result<Target, String> {
    let (part_index, measure_index) = measure_selector(&location.selector)
        .ok_or_else(|| format!("{} is not an MNX part measure", location.selector))?;
    let missing = || format!("{} is not in the score", location.selector);
    let part = score.parts.get(part_index).ok_or_else(missing)?;
    let measure = part.measures.get(measure_index).ok_or_else(missing)?;
    let number = &measure.number;
    if filled.contains(&(part_index, measure_index, staff)) {
        return Err(format!(
            "staff {staff} of measure {number} was already filled by an earlier edit"
        ));
    }
    if part.shares_staff {
        return Err(format!(
            "part {} shares a layout staff with another part",
            part.id
        ));
    }
    if unrepresented(score, part, measure_index) {
        return Err(format!(
            "measure {number} contains content the MNX reader cannot represent"
        ));
    }
    let declared = root
        .pointer(&format!("/parts/{part_index}/staves"))
        .and_then(Value::as_u64)
        .is_some_and(|count| count >= u64::from(staff));
    if staff == 0 || (staff > 1 && !declared && !uses_staff(part, staff)) {
        return Err(format!("part {} has no staff {staff}", part.id));
    }
    if has_content(part, measure_index, staff) {
        return Err(format!(
            "staff {staff} of measure {number} is no longer blank"
        ));
    }
    insert_rest(text, part_index, measure_index, staff)
        .ok_or_else(|| format!("{} could not be located in the source", location.selector))?;
    Ok((part_index, measure_index, staff))
}

/// A respelling that was applied, keyed by note selector.
#[derive(Clone, Copy)]
pub(crate) struct Respelling {
    pub written: Pitch,
    pub sounding_midi: i16,
}

/// Part and measure indices of the part measure that `selector` lies within.
pub(crate) fn measure_of(selector: &str) -> Option<(usize, usize)> {
    let mut tokens = selector.strip_prefix("/parts/")?.split('/');
    let part = index(tokens.next()?)?;
    (tokens.next()? == "measures").then_some(())?;
    Some((part, index(tokens.next()?)?))
}

/// The events of the measure that `selector` lies within. Every event and
/// note is read from inside its own measure, so its selector names it.
fn measure_events<'a>(part: &'a Part, selector: &str) -> &'a [Event] {
    measure_of(selector)
        .and_then(|(_, measure)| part.measures.get(measure))
        .map_or(&[], |measure| &measure.events)
}

fn find_note<'a>(score: &'a Score, selector: &str) -> Option<(&'a Part, &'a Event, &'a Note)> {
    let part = score.parts.get(measure_of(selector)?.0)?;
    measure_events(part, selector).iter().find_map(|event| {
        let note = event
            .notes
            .iter()
            .find(|note| note.location.selector == selector)?;
        Some((part, event, note))
    })
}

fn find_event<'a>(part: &'a Part, selector: &str) -> Option<&'a Event> {
    measure_events(part, selector)
        .iter()
        .find(|event| event.location.selector == selector)
}

/// Whether `found` is the element the edit was made for. Selectors are only
/// valid for one revision, so a recorded ID must also match.
fn same_element(expected: &SourceLocation, found: Option<&String>) -> bool {
    expected
        .element_id
        .as_ref()
        .is_none_or(|id| Some(id) == found)
}

fn raw_pitch(root: &Value, selector: &str) -> Option<Pitch> {
    let pitch = root.pointer(&format!("{selector}/pitch"))?;
    let alter = match pitch.get("alter") {
        Some(alter) => alter.as_i64()?,
        None => 0,
    };
    Some(Pitch {
        step: pitch.get("step")?.as_str()?.parse().ok()?,
        alter: i16::try_from(alter).ok()?,
        octave: i16::try_from(pitch.get("octave")?.as_i64()?).ok()?,
    })
}

/// Re-check one note and rewrite its spelling, or explain why it was skipped.
/// MNX stores sounding pitch and derives the written spelling, so the stored
/// spelling moves by the same number of staff steps as the written one, which
/// keeps any transposition and `written.diatonicDelta` in force.
pub(crate) fn respell(
    score: &Score,
    scope: &Scope<'_>,
    text: &mut String,
    location: &SourceLocation,
    target: Respelling,
    respelled: &BTreeMap<String, Respelling>,
) -> std::result::Result<(), String> {
    let selector = &location.selector;
    if respelled.contains_key(selector) {
        return Err(format!(
            "the note at {selector} was already respelled by an earlier edit"
        ));
    }
    let (_, _, note) = find_note(score, selector)
        .filter(|(_, _, note)| same_element(location, note.id.as_ref()))
        .ok_or_else(|| format!("{selector} is no longer the note the rule examined"))?;
    if note.sounding_midi != Some(target.sounding_midi) {
        return Err(format!(
            "the note no longer sounds as MIDI pitch {}",
            target.sounding_midi
        ));
    }
    let current = note
        .written
        .ok_or("the note's written pitch is not known")?;
    let wanted = target.written;
    if current == wanted {
        return Err(format!("the note is already written as {wanted}"));
    }
    if current.midi() != wanted.midi() {
        return Err(format!(
            "writing {current} as {wanted} would change the pitch"
        ));
    }
    if note.tied {
        return Err("tied notes are not respelled apart from their tie partners".to_owned());
    }
    let local = scope
        .local(selector)
        .ok_or_else(|| format!("{selector} could not be located in the source"))?;
    let stored = raw_pitch(scope.root, local)
        .ok_or_else(|| format!("{selector} has no readable pitch"))?
        .respell(wanted.diatonic_number() - current.diatonic_number());
    if !(-3..=3).contains(&stored.alter) {
        return Err(format!(
            "writing {wanted} would need a sounding alteration of {} semitones",
            stored.alter
        ));
    }
    let has_alter = scope
        .root
        .pointer(&format!("{local}/pitch/alter"))
        .is_some();
    let mut members = vec![
        ("step", format!("\"{:?}\"", stored.step)),
        ("octave", stored.octave.to_string()),
    ];
    if stored.alter != 0 || has_alter {
        members.push(("alter", stored.alter.to_string()));
    }
    set_members(text, &format!("{local}/pitch"), &members)
        .ok_or_else(|| format!("{selector} could not be located in the source"))
}

/// Re-check one slur and point it at the proposed note, or explain why it was
/// skipped. The slur must still end on a single note whose chain of ordinary
/// ties leads to the new end.
pub(crate) fn move_slur_end(
    score: &Score,
    scope: &Scope<'_>,
    text: &mut String,
    location: &SourceLocation,
    target: &SourceLocation,
    end_note: &SourceLocation,
    moved: &BTreeMap<String, String>,
) -> std::result::Result<(), String> {
    let selector = &location.selector;
    if moved.contains_key(selector) {
        return Err(format!(
            "the slur at {selector} was already moved by an earlier edit"
        ));
    }
    let (part, slur) = score
        .parts
        .iter()
        .find_map(|part| {
            let slur = part
                .slurs
                .as_ref()?
                .iter()
                .find(|slur| slur.location.selector == *selector)?;
            Some((part, slur))
        })
        .filter(|(_, slur)| same_element(location, slur.location.element_id.as_ref()))
        .ok_or_else(|| format!("{selector} is no longer the slur the rule examined"))?;
    let event = find_event(part, &target.selector)
        .filter(|event| same_element(target, event.id.as_ref()))
        .ok_or_else(|| format!("{} is no longer the target event", target.selector))?;
    let note = event
        .notes
        .iter()
        .find(|note| note.location.selector == end_note.selector)
        .filter(|note| same_element(end_note, note.id.as_ref()))
        .ok_or_else(|| format!("{} is no longer the target note", end_note.selector))?;
    let (Some(event_id), Some(note_id)) = (&event.id, &note.id) else {
        return Err("the new end note or its event has no ID to refer to".to_owned());
    };
    let [current] = slur.end_notes.as_slice() else {
        return Err("the slur does not end on a single note".to_owned());
    };
    if current.selector == end_note.selector {
        return Err("the slur already ends on that note".to_owned());
    }
    if !tied_through(part, &current.selector, &end_note.selector) {
        return Err(format!(
            "the slur no longer ends on a note tied through to {}",
            end_note.selector
        ));
    }
    let quote = |id: &str| serde_json::to_string(id).expect("strings serialize");
    let local = scope
        .local(selector)
        .ok_or_else(|| format!("{selector} could not be located in the source"))?;
    set_members(
        text,
        local,
        &[("target", quote(event_id)), ("endNote", quote(note_id))],
    )
    .ok_or_else(|| format!("{selector} could not be located in the source"))
}

/// Whether a chain of single, ordinary, forward ties leads from `from` to `to`.
fn tied_through(part: &Part, from: &str, to: &str) -> bool {
    let mut current = from;
    let mut visited = BTreeSet::new();
    while visited.insert(current) {
        let mut ties = part
            .ties
            .iter()
            .filter(|tie| tie.location.selector == current);
        let (Some(tie), None) = (ties.next(), ties.next()) else {
            return false;
        };
        if !tie.ordinary || tie.start_midi.is_none() || tie.start_midi != tie.end_midi {
            return false;
        }
        current = &tie.target.selector;
        if current == to {
            return true;
        }
    }
    false
}

/// Replace the values of `members` in the object at `pointer`, adding any
/// that are absent after its last member.
fn set_members(text: &mut String, pointer: &str, members: &[(&str, String)]) -> Option<()> {
    let json = Json(text.as_bytes());
    let start = json.pointer(pointer)?;
    let (items, _) = json.items(start)?;
    if json.0[start] != b'{' {
        return None;
    }
    let mut splices = Vec::new();
    let mut added = String::new();
    for (name, value) in members {
        match items.iter().rev().find(|item| json.key_is(item, name)) {
            Some(item) => splices.push((item.value.0, item.value.1, value.clone())),
            None => {
                if !added.is_empty() || !items.is_empty() {
                    added.push_str(", ");
                }
                added.push_str(&format!("\"{name}\": {value}"));
            }
        }
    }
    if !added.is_empty() {
        let at = items.last().map_or(start + 1, |last| last.value.1);
        splices.push((at, at, added));
    }
    splices.sort_by_key(|&(start, _, _)| std::cmp::Reverse(start));
    for (start, end, value) in splices {
        text.replace_range(start..end, &value);
    }
    Some(())
}

/// Confirm the rewritten source still reads and contains each change.
fn verify(
    text: &str,
    filled: &BTreeSet<Target>,
    respelled: &BTreeMap<String, Respelling>,
    moved: &BTreeMap<String, String>,
) -> Result<()> {
    let score = parse(text).map_err(|error| {
        invalid(
            "",
            format!("the rewritten score would not be valid: {error}"),
        )
    })?;
    for &(part, measure, staff) in filled {
        let has_rest = score.parts[part].measures[measure]
            .events
            .iter()
            .any(|event| event.staff == staff && event.full_measure_rest);
        if !has_rest {
            return Err(invalid(
                &format!("/parts/{part}/measures/{measure}"),
                format!("the rewritten measure has no full-measure rest on staff {staff}"),
            ));
        }
    }
    for (selector, target) in respelled {
        let note = find_note(&score, selector).map(|(_, _, note)| note);
        if note.is_none_or(|note| {
            note.written != Some(target.written) || note.sounding_midi != Some(target.sounding_midi)
        }) {
            return Err(invalid(
                selector,
                format!("the rewritten note is not written as {}", target.written),
            ));
        }
    }
    for (selector, end_note) in moved {
        let ends = score
            .parts
            .iter()
            .filter_map(|part| part.slurs.as_ref())
            .flatten()
            .find(|slur| slur.location.selector == *selector)
            .map(|slur| &slur.end_notes);
        if !ends.is_some_and(|ends| ends.len() == 1 && ends[0].selector == *end_note) {
            return Err(invalid(
                selector,
                format!("the rewritten slur does not end on {end_note}"),
            ));
        }
    }
    Ok(())
}

fn insert_rest(text: &mut String, part: usize, measure: usize, staff: u32) -> Option<()> {
    let sequence = if staff == 1 {
        r#"{ "content": [], "fullMeasure": {} }"#.to_owned()
    } else {
        format!(r#"{{ "staff": {staff}, "content": [], "fullMeasure": {{}} }}"#)
    };
    let json = Json(text.as_bytes());
    let start = json.find(&[
        Step::Key("parts"),
        Step::Index(part),
        Step::Key("measures"),
        Step::Index(measure),
    ])?;
    let (members, _) = json.items(start)?;
    let sequences = members
        .iter()
        .rev()
        .find(|member| json.key_is(member, "sequences"));
    let (at, insertion) = match sequences {
        Some(member) => match json.items(member.value.0)?.0.last() {
            Some(last) => (last.value.1, format!(", {sequence}")),
            None => (member.value.0 + 1, sequence),
        },
        None => match members.last() {
            Some(last) => (last.value.1, format!(r#", "sequences": [{sequence}]"#)),
            None => (start + 1, format!(r#""sequences": [{sequence}]"#)),
        },
    };
    text.insert_str(at, &insertion);
    Some(())
}

/// The byte span of each part measure in `text`, by part, or `None` if the
/// document's parts or measures cannot be located.
pub(crate) fn measure_spans(text: &str) -> Option<Vec<Vec<(usize, usize)>>> {
    let json = Json(text.as_bytes());
    let parts = json.find(&[Step::Key("parts")])?;
    let (parts, _) = json.items(parts)?;
    parts
        .iter()
        .map(|part| {
            let measures = json.find_from(part.value.0, &[Step::Key("measures")])?;
            let (measures, _) = json.items(measures)?;
            Some(measures.iter().map(|measure| measure.value).collect())
        })
        .collect()
}

enum Step<'a> {
    Key(&'a str),
    Index(usize),
}

#[derive(Clone, Copy)]
struct Item {
    key: Option<(usize, usize)>,
    value: (usize, usize),
}

/// Byte spans within JSON text that `serde_json` has already accepted.
struct Json<'a>(&'a [u8]);

impl Json<'_> {
    fn skip_space(&self, mut at: usize) -> usize {
        while matches!(self.0.get(at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            at += 1;
        }
        at
    }

    /// Members or elements of the object or array opening at `open`, and the
    /// position of its closing bracket.
    fn items(&self, open: usize) -> Option<(Vec<Item>, usize)> {
        let object = match self.0.get(open)? {
            b'{' => true,
            b'[' => false,
            _ => return None,
        };
        let mut items = Vec::new();
        let mut at = self.skip_space(open + 1);
        if matches!(self.0.get(at)?, b'}' | b']') {
            return Some((items, at));
        }
        loop {
            let key = if object {
                let end = self.end(at)?;
                let span = (at, end);
                at = self.skip_space(self.skip_space(end) + 1);
                Some(span)
            } else {
                None
            };
            let end = self.end(at)?;
            items.push(Item {
                key,
                value: (at, end),
            });
            at = self.skip_space(end);
            if *self.0.get(at)? == b',' {
                at = self.skip_space(at + 1);
            } else {
                return Some((items, at));
            }
        }
    }

    /// The position just after the value starting at `at`.
    fn end(&self, at: usize) -> Option<usize> {
        match self.0.get(at)? {
            b'"' => {
                let mut index = at + 1;
                loop {
                    match self.0.get(index)? {
                        b'\\' => index += 2,
                        b'"' => return Some(index + 1),
                        _ => index += 1,
                    }
                }
            }
            b'{' | b'[' => Some(self.items(at)?.1 + 1),
            _ => {
                let mut index = at;
                while !matches!(
                    self.0.get(index),
                    None | Some(b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r')
                ) {
                    index += 1;
                }
                Some(index)
            }
        }
    }

    fn key_is(&self, item: &Item, name: &str) -> bool {
        item.key.is_some_and(|(start, end)| {
            serde_json::from_slice::<String>(&self.0[start..end]).is_ok_and(|key| key == name)
        })
    }

    /// Start of the value at a JSON pointer, such as a source selector.
    fn pointer(&self, pointer: &str) -> Option<usize> {
        let mut path = Vec::new();
        if !pointer.is_empty() {
            for token in pointer.strip_prefix('/')?.split('/') {
                path.push(token.replace("~1", "/").replace("~0", "~"));
            }
        }
        let mut at = self.skip_space(0);
        for token in &path {
            let step = if self.0.get(at)? == &b'[' {
                if token.is_empty()
                    || !token.bytes().all(|b| b.is_ascii_digit())
                    || (token.len() > 1 && token.starts_with('0'))
                {
                    return None;
                }
                Step::Index(token.parse().ok()?)
            } else {
                Step::Key(token)
            };
            at = self.find_from(at, &[step])?;
        }
        Some(at)
    }

    /// Start of the value at `path`. Duplicate keys resolve to the last
    /// occurrence, as in `serde_json`.
    fn find(&self, path: &[Step<'_>]) -> Option<usize> {
        self.find_from(self.skip_space(0), path)
    }

    fn find_from(&self, mut at: usize, path: &[Step<'_>]) -> Option<usize> {
        for step in path {
            let (items, _) = self.items(at)?;
            let item = match step {
                Step::Key(name) => items.iter().rev().find(|item| self.key_is(item, name))?,
                Step::Index(index) if self.0[at] == b'[' => items.get(*index)?,
                Step::Index(_) => return None,
            };
            at = item.value.0;
        }
        Some(at)
    }
}

#[cfg(test)]
mod tests {
    use super::measure_selector;

    #[test]
    fn only_plain_part_measure_selectors_are_accepted() {
        assert_eq!(measure_selector("/parts/2/measures/10"), Some((2, 10)));
        for selector in [
            "/parts/2/measures/1/sequences/0",
            "/parts/-1/measures/1",
            "/parts/+1/measures/1",
            "/parts//measures/1",
            "/parts/01/measures/1",
            "/global/measures/1",
        ] {
            assert_eq!(measure_selector(selector), None, "{selector}");
        }
    }
}
