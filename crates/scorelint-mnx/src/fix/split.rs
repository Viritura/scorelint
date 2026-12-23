//! Split events and beams at metric boundaries.
//!
//! Only plain material is split: an event in a sequence's top-level content,
//! outside tuplets and grace groups, with no slurs, markings, lyrics, or other
//! fields this writer does not understand, and with nothing else referring to
//! it. A note's later pieces are tied from the piece before, and its existing
//! ties leave from its last piece. Beams with hooks are left alone, as is any
//! split that would leave a secondary beam on one note.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use scorelint_core::model::{single_note_value, EventKind, Score, SourceLocation, Time};
use serde_json::{json, Map, Value};

use super::{find_event, same_element, Json, Reread, Scope};

type Outcome = std::result::Result<(), String>;

/// How a skipped split whose result would not read back begins its reason.
pub(crate) const INVALID: &str = "the split score would not be valid";

const EVENT_KEYS: [&str; 7] = [
    "type",
    "id",
    "duration",
    "rest",
    "notes",
    "staff",
    "stemDirection",
];
const NOTE_KEYS: [&str; 5] = ["id", "pitch", "accidentalDisplay", "ties", "written"];
const BEAM_KEYS: [&str; 2] = ["events", "inner"];

fn index(token: &str) -> Option<usize> {
    (!token.is_empty()
        && token.bytes().all(|b| b.is_ascii_digit())
        && (token == "0" || !token.starts_with('0')))
    .then(|| token.parse().ok())
    .flatten()
}

/// The array indices in `selector` when it has exactly the given shape, in
/// which `#` stands for an index.
fn indices(selector: &str, shape: &[&str]) -> Option<Vec<usize>> {
    let tokens: Vec<&str> = selector.strip_prefix('/')?.split('/').collect();
    if tokens.len() != shape.len() {
        return None;
    }
    let mut found = Vec::new();
    for (token, expected) in tokens.iter().zip(shape) {
        if *expected == "#" {
            found.push(index(token)?);
        } else if token != expected {
            return None;
        }
    }
    Some(found)
}

/// How the string values in a document use one string.
#[derive(Default)]
struct Uses {
    /// String values equal to it.
    all: usize,
    /// Whether one sits under a key other than `id` or `target`.
    other: bool,
    /// Whether one sits under `id`.
    id: bool,
}

/// Every string value in a document, by the keys it sits under.
pub(crate) struct References<'a>(HashMap<&'a str, Uses>);

impl<'a> References<'a> {
    pub(crate) fn new(root: &'a Value) -> Self {
        fn visit<'a>(value: &'a Value, key: &'a str, found: &mut HashMap<&'a str, Uses>) {
            match value {
                Value::String(text) => {
                    let uses = found.entry(text).or_default();
                    uses.all += 1;
                    uses.other |= key != "id" && key != "target";
                    uses.id |= key == "id";
                }
                Value::Array(items) => items.iter().for_each(|item| visit(item, key, found)),
                Value::Object(map) => map.iter().for_each(|(key, item)| visit(item, key, found)),
                _ => {}
            }
        }
        let mut found = HashMap::new();
        visit(root, "", &mut found);
        Self(found)
    }

    fn uses(&self, text: &str) -> Option<&Uses> {
        self.0.get(text)
    }
}

fn note_value_json(duration: Time) -> Option<Value> {
    let (base, dots) = single_note_value(duration)?;
    let name = crate::value::base_name(base)?;
    Some(if dots == 0 {
        json!({ "base": name })
    } else {
        json!({ "base": name, "dots": dots })
    })
}

/// Re-check one event and replace it with its pieces. `references` covers the
/// whole document, even when `scope` is part of it.
pub(crate) fn split_event(
    score: &Score,
    scope: &Scope<'_>,
    references: &References<'_>,
    reread: &dyn Reread,
    text: &mut String,
    location: &SourceLocation,
    durations: &[Time],
) -> Outcome {
    let selector = &location.selector;
    let [part, measure, sequence, item] = indices(
        selector,
        &[
            "parts",
            "#",
            "measures",
            "#",
            "sequences",
            "#",
            "content",
            "#",
        ],
    )
    .and_then(|found| <[usize; 4]>::try_from(found).ok())
    .ok_or_else(|| format!("{selector} is not an event in a sequence's top-level content"))?;
    let event = score
        .parts
        .get(part)
        .and_then(|part| find_event(part, selector))
        .filter(|event| same_element(location, event.id.as_ref()))
        .ok_or_else(|| format!("{selector} is no longer the event the rule examined"))?;
    if location.offset.is_some_and(|offset| offset != event.start) {
        return Err("the event no longer starts where the rule saw it".to_owned());
    }
    if event.grace || event.in_tuplet || !event.rhythm_known {
        return Err("grace notes and tuplets are not split".to_owned());
    }
    if !matches!(event.kind, EventKind::Notes | EventKind::Rest) {
        return Err("only notes and rests are split".to_owned());
    }
    if durations.len() < 2 || durations.iter().sum::<Time>() != event.duration {
        return Err("the pieces no longer add up to the event's duration".to_owned());
    }
    let values = durations
        .iter()
        .map(|duration| note_value_json(*duration))
        .collect::<Option<Vec<_>>>()
        .ok_or("a piece cannot be written as a single note value")?;

    let local = scope
        .local(selector)
        .ok_or_else(|| format!("{selector} could not be located in the source"))?;
    let raw = scope
        .root
        .pointer(local)
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{selector} could not be located in the source"))?;
    if let Some(key) = raw.keys().find(|key| !EVENT_KEYS.contains(&key.as_str())) {
        return Err(format!("events with {key:?} are not split"));
    }
    if let Some(id) = raw.get("id").and_then(Value::as_str) {
        if references.uses(id).is_some_and(|uses| uses.all > 1) {
            return Err(format!(
                "event {id:?} is referred to elsewhere, such as by a beam"
            ));
        }
    }
    let notes: Vec<&Map<String, Value>> = match raw.get("notes") {
        Some(Value::Array(notes)) => notes
            .iter()
            .map(Value::as_object)
            .collect::<Option<_>>()
            .ok_or("a note is not an object")?,
        Some(_) => return Err("the event's notes are not a list".to_owned()),
        None => Vec::new(),
    };
    for note in &notes {
        if let Some(key) = note.keys().find(|key| !NOTE_KEYS.contains(&key.as_str())) {
            return Err(format!("notes with {key:?} are not split"));
        }
        if let Some(id) = note.get("id").and_then(Value::as_str) {
            if references.uses(id).is_some_and(|uses| uses.other) {
                return Err(format!("note {id:?} is referred to by more than a tie"));
            }
        }
    }

    // New IDs derive from the note's ID or source position, so proposals made
    // separately from one revision never create the same ID.
    let used = |id: &str| references.uses(id).is_some_and(|uses| uses.id);
    let mut created: Vec<String> = Vec::new();
    let mut ids: Vec<Vec<Option<String>>> = Vec::new();
    for (n, note) in notes.iter().enumerate() {
        let own = note.get("id").and_then(Value::as_str);
        let base = own.map_or_else(
            || format!("scorelint-p{part}m{measure}s{sequence}c{item}n{n}"),
            str::to_owned,
        );
        let mut piece_ids = vec![own.map(str::to_owned)];
        for j in 1..durations.len() {
            let mut id = format!("{base}-{}", j + 1);
            while used(&id) || created.contains(&id) {
                id.push('x');
            }
            created.push(id.clone());
            piece_ids.push(Some(id));
        }
        ids.push(piece_ids);
    }

    let last = durations.len() - 1;
    let pieces: Vec<Value> = values
        .into_iter()
        .enumerate()
        .map(|(j, value)| {
            let mut piece = raw.clone();
            if j > 0 {
                piece.remove("id");
            }
            piece.insert("duration".to_owned(), value);
            if !notes.is_empty() {
                let written: Vec<Value> = notes
                    .iter()
                    .enumerate()
                    .map(|(n, note)| {
                        let mut note = (*note).clone();
                        match &ids[n][j] {
                            Some(id) => {
                                note.insert("id".to_owned(), json!(id));
                            }
                            None => {
                                note.remove("id");
                            }
                        }
                        if j > 0 {
                            note.remove("accidentalDisplay");
                        }
                        if j < last {
                            let next = ids[n][j + 1].as_ref().expect("later pieces have IDs");
                            note.insert("ties".to_owned(), json!([{ "target": next }]));
                        }
                        Value::Object(note)
                    })
                    .collect();
                piece.insert("notes".to_owned(), Value::Array(written));
            }
            Value::Object(piece)
        })
        .collect();

    let json = Json(text.as_bytes());
    let start = json
        .pointer(local)
        .ok_or_else(|| format!("{selector} could not be located in the source"))?;
    let end = json
        .end(start)
        .ok_or("the event's source could not be read")?;
    let replacement = pieces
        .iter()
        .map(|piece| serde_json::to_string(piece).expect("values serialize"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut rewritten = text.clone();
    rewritten.replace_range(start..end, &replacement);

    let check = reread
        .measure(&rewritten, part, measure)
        .map_err(|error| format!("{INVALID}: {error}"))?;
    let prefix = format!("/parts/{part}/measures/{measure}/sequences/{sequence}/content");
    let mut position = event.start;
    for (j, duration) in durations.iter().enumerate() {
        let at = format!("{prefix}/{}", item + j);
        let piece = check.as_ref().and_then(|measure| {
            measure
                .events
                .iter()
                .find(|event| event.location.selector == at)
        });
        if piece.is_none_or(|piece| {
            piece.start != position || piece.duration != *duration || piece.kind != event.kind
        }) {
            return Err("the split score does not contain the expected pieces".to_owned());
        }
        position += *duration;
    }
    *text = rewritten;
    Ok(())
}

/// The beam's events in each segment between the split points, recursively
/// for secondary beams. A segment with fewer than two events gets no beam.
fn split_beam_value(
    beam: &Value,
    segment: &BTreeMap<&str, usize>,
    count: usize,
    secondary: bool,
) -> std::result::Result<Vec<Option<Value>>, String> {
    let beam = beam.as_object().ok_or("a beam is not an object")?;
    if let Some(key) = beam.keys().find(|key| !BEAM_KEYS.contains(&key.as_str())) {
        return Err(format!("beams with {key:?} are not split"));
    }
    let mut events = vec![Vec::new(); count];
    for id in beam
        .get("events")
        .and_then(Value::as_array)
        .ok_or("a beam has no event list")?
    {
        let id = id.as_str().ok_or("a beam event is not an ID")?;
        let piece = *segment
            .get(id)
            .ok_or_else(|| format!("beam event {id:?} is not in this measure"))?;
        events[piece].push(json!(id));
    }
    let mut inner = vec![Vec::new(); count];
    if let Some(beams) = beam.get("inner") {
        for beam in beams.as_array().ok_or("secondary beams are not a list")? {
            for (piece, group) in split_beam_value(beam, segment, count, true)?
                .into_iter()
                .enumerate()
            {
                inner[piece].extend(group);
            }
        }
    }
    events
        .into_iter()
        .zip(inner)
        .map(|(events, inner)| match events.len() {
            0 => Ok(None),
            1 if secondary => Err("a secondary beam would be left on one note".to_owned()),
            1 => Ok(None),
            _ => {
                let mut group = Map::new();
                group.insert("events".to_owned(), Value::Array(events));
                if !inner.is_empty() {
                    group.insert("inner".to_owned(), Value::Array(inner));
                }
                Ok(Some(Value::Object(group)))
            }
        })
        .collect()
}

/// Re-check one beam and replace it with its groups. The first group keeps
/// the beam's place and the others are appended to the measure's beams, so
/// other beams keep their indices. A beam left with no group is removed.
pub(crate) fn split_beam(
    score: &Score,
    scope: &Scope<'_>,
    reread: &dyn Reread,
    text: &mut String,
    location: &SourceLocation,
    at: &[Time],
) -> Outcome {
    let selector = &location.selector;
    let [part, measure, _] = indices(selector, &["parts", "#", "measures", "#", "beams", "#"])
        .and_then(|found| <[usize; 3]>::try_from(found).ok())
        .ok_or_else(|| format!("{selector} is not a measure's beam"))?;
    let model = score
        .parts
        .get(part)
        .and_then(|part| part.measures.get(measure))
        .ok_or_else(|| format!("{selector} is not in the score"))?;
    let group = model
        .beams
        .iter()
        .find(|beam| beam.location.selector == *selector)
        .ok_or_else(|| format!("{selector} is no longer a beam the rule examined"))?;
    if group.in_tuplet {
        return Err("beams containing tuplets are not split".to_owned());
    }
    let segment: BTreeMap<&str, usize> = model
        .events
        .iter()
        .filter_map(|event| {
            let id = event.id.as_deref()?;
            Some((id, at.iter().filter(|point| event.start >= **point).count()))
        })
        .collect();
    let local = |pointer: &str| {
        scope
            .local(pointer)
            .map(str::to_owned)
            .ok_or_else(|| format!("{selector} could not be located in the source"))
    };
    let raw = scope
        .root
        .pointer(&local(selector)?)
        .ok_or_else(|| format!("{selector} could not be located in the source"))?;
    let crossed = raw
        .get("events")
        .and_then(Value::as_array)
        .map(|events| {
            events
                .iter()
                .filter_map(|id| segment.get(id.as_str()?))
                .collect::<BTreeSet<_>>()
                .len()
        })
        .unwrap_or(0);
    if crossed < 2 {
        return Err("the beam no longer crosses the boundary".to_owned());
    }
    let groups: Vec<Value> = split_beam_value(raw, &segment, at.len() + 1, false)?
        .into_iter()
        .flatten()
        .collect();

    let json = Json(text.as_bytes());
    let array = json
        .pointer(&local(&format!("/parts/{part}/measures/{measure}/beams"))?)
        .ok_or("the measure's beams could not be located in the source")?;
    let (items, _) = json
        .items(array)
        .ok_or("the measure's beams could not be read")?;
    let start = json
        .pointer(&local(selector)?)
        .ok_or_else(|| format!("{selector} could not be located in the source"))?;
    let position = items
        .iter()
        .position(|item| item.value.0 == start)
        .ok_or_else(|| format!("{selector} could not be located in the source"))?;
    let serialize = |value: &Value| serde_json::to_string(value).expect("values serialize");
    let mut splices = Vec::new();
    match groups.split_first() {
        Some((first, rest)) => {
            let target = items[position].value;
            splices.push((target.0, target.1, serialize(first)));
            let end = items.last().expect("the beam is an item").value.1;
            let appended: String = rest
                .iter()
                .map(|group| format!(", {}", serialize(group)))
                .collect();
            splices.push((end, end, appended));
        }
        None => {
            let span = match (items.get(position + 1), position.checked_sub(1)) {
                (Some(next), _) => (items[position].value.0, next.value.0),
                (None, Some(previous)) => (items[previous].value.1, items[position].value.1),
                (None, None) => items[position].value,
            };
            splices.push((span.0, span.1, String::new()));
        }
    }
    splices.sort_by_key(|&(start, _, _)| std::cmp::Reverse(start));
    let mut rewritten = text.clone();
    for (start, end, value) in splices {
        rewritten.replace_range(start..end, &value);
    }
    reread
        .measure(&rewritten, part, measure)
        .map_err(|error| format!("{INVALID}: {error}"))?;
    *text = rewritten;
    Ok(())
}

/// Sort key that orders JSON pointers by document position, comparing array
/// indices as numbers.
pub(crate) fn pointer_key(pointer: &str) -> Vec<(u8, usize, String)> {
    pointer
        .split('/')
        .map(|token| match index(token) {
            Some(number) => (0, number, String::new()),
            None => (1, 0, token.to_owned()),
        })
        .collect()
}
