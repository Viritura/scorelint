//! Split events and beams at metric boundaries.
//!
//! Only plain material is split: an event in a sequence's top-level content,
//! outside tuplets and grace groups, with no fields this writer does not
//! understand, and with nothing but slurs and lyric extenders referring to
//! it. A note's later pieces are tied from the piece before, and its existing
//! ties leave from its last piece.
//!
//! Attachments follow the tie as engravers place them. Accents, marcato,
//! soft accents, stress, unstress, tenuto, and an arpeggio mark the attack and
//! stay on the first piece. Staccato, staccatissimo, spiccato, and a breath
//! mark belong to the release and go on the last. A single-note tremolo is
//! repeated on every piece. A lyric syllable stays on the first piece, and the
//! slurs the event starts start there too. Slurs and lyric extenders that end
//! on the event end on its last piece, so the event's ID, and the ID of any
//! note a slur names as its end, move there. Other markings and extensions
//! are not split.
//!
//! Beams with hooks are left alone, as is any split that would leave a
//! secondary beam on one note.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use scorelint_core::model::{single_note_value, EventKind, Score, SourceLocation, Time};
use serde_json::{json, Map, Value};

use super::{find_event, same_element, Json, Reread, Scope};

type Outcome = std::result::Result<(), String>;

/// How a skipped split whose result would not read back begins its reason.
pub(crate) const INVALID: &str = "the split score would not be valid";

const EVENT_KEYS: [&str; 10] = [
    "type",
    "id",
    "duration",
    "rest",
    "notes",
    "staff",
    "stemDirection",
    "markings",
    "lyrics",
    "slurs",
];
const NOTE_KEYS: [&str; 5] = ["id", "pitch", "accidentalDisplay", "ties", "written"];
const BEAM_KEYS: [&str; 2] = ["events", "inner"];

/// Which of a split event's tied pieces carries a marking or other attachment.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    First,
    Last,
    Every,
}

impl Place {
    fn holds(self, piece: usize, last: usize) -> bool {
        match self {
            Self::First => piece == 0,
            Self::Last => piece == last,
            Self::Every => true,
        }
    }
}

/// Where an event marking goes when the event becomes tied pieces.
/// Accents and tenuto mark the attack, so they stay on the first note of the
/// tie. Staccato-family marks shorten the sound where it is released, and a
/// breath mark follows the sound, so they go on the last note. A
/// single-note tremolo continues through every tied note.
fn marking_place(key: &str) -> Option<Place> {
    match key {
        "accent" | "strongAccent" | "softAccent" | "stress" | "unstress" | "tenuto" => {
            Some(Place::First)
        }
        "staccato" | "staccatissimo" | "spiccato" | "breath" => Some(Place::Last),
        "tremolo" => Some(Place::Every),
        _ => None,
    }
}

/// Viritura marking extensions under `markings/_x/viritura`. An arpeggio is
/// played at the attack, so it stays on the first note.
const VIRITURA_FIRST: [&str; 1] = ["arpeggio"];

/// The place of each marking in `markings`, or why the event is not split.
fn marking_places(markings: &Value) -> std::result::Result<Vec<(&str, Place)>, String> {
    let markings = markings
        .as_object()
        .ok_or("the event's markings are not an object")?;
    let mut places = Vec::new();
    for (key, value) in markings {
        if key == "_x" {
            let extensions = value
                .as_object()
                .ok_or("the event's marking extensions are not an object")?;
            for (vendor, extension) in extensions {
                let extension = extension
                    .as_object()
                    .filter(|_| vendor == "viritura")
                    .ok_or_else(|| format!("markings with \"_x.{vendor}\" are not split"))?;
                if let Some(name) = extension
                    .keys()
                    .find(|name| !VIRITURA_FIRST.contains(&name.as_str()))
                {
                    return Err(format!(
                        "markings with \"_x.viritura.{name}\" are not split"
                    ));
                }
            }
            places.push((key.as_str(), Place::First));
            continue;
        }
        let place =
            marking_place(key).ok_or_else(|| format!("markings with {key:?} are not split"))?;
        if place == Place::Every && value.get("id").is_some() {
            return Err(format!("a {key:?} marking with an ID cannot be repeated"));
        }
        places.push((key.as_str(), place));
    }
    Ok(places)
}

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
    /// Under `id`.
    id: usize,
    /// Slur and lyric extender `target`s, which end on the event it names.
    ends: usize,
    /// Slur `endNote`s.
    end_notes: usize,
    /// Slur `startNote`s.
    start_notes: usize,
    /// Any other `target`, such as a tie's.
    targets: usize,
}

impl Uses {
    /// Uses under any other key.
    fn other(&self) -> usize {
        self.all - self.id - self.ends - self.end_notes - self.start_notes - self.targets
    }
}

/// Every string value in a document, by the keys it sits under.
pub(crate) struct References<'a>(HashMap<&'a str, Uses>);

impl<'a> References<'a> {
    pub(crate) fn new(root: &'a Value) -> Self {
        /// `owner` is the key of the object or list that holds `key`.
        fn visit<'a>(
            value: &'a Value,
            key: &'a str,
            owner: &'a str,
            found: &mut HashMap<&'a str, Uses>,
        ) {
            match value {
                Value::String(text) => {
                    let uses = found.entry(text).or_default();
                    uses.all += 1;
                    match (key, owner) {
                        ("id", _) => uses.id += 1,
                        ("target", "slurs" | "extender") => uses.ends += 1,
                        ("endNote", "slurs") => uses.end_notes += 1,
                        ("startNote", "slurs") => uses.start_notes += 1,
                        ("target", _) => uses.targets += 1,
                        _ => {}
                    }
                }
                Value::Array(items) => items.iter().for_each(|item| visit(item, key, owner, found)),
                Value::Object(map) => map
                    .iter()
                    .for_each(|(inner, item)| visit(item, inner, key, found)),
                _ => {}
            }
        }
        let mut found = HashMap::new();
        visit(root, "", "", &mut found);
        Self(found)
    }

    fn uses(&self, text: &str) -> Option<&Uses> {
        self.0.get(text)
    }

    pub(super) fn is_unreferenced(&self, id: &str) -> bool {
        self.uses(id)
            .is_some_and(|uses| uses.all == 1 && uses.id == 1)
    }
}

pub(super) fn note_value_json(duration: Time) -> Option<Value> {
    let (base, dots) = single_note_value(duration)?;
    let name = crate::value::base_name(base)?;
    Some(if dots == 0 {
        json!({ "base": name })
    } else {
        json!({ "base": name, "dots": dots })
    })
}

pub(super) fn event_indices(selector: &str) -> Option<[usize; 4]> {
    indices(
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
    )?
    .try_into()
    .ok()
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
    let [part, measure, sequence, item] = event_indices(selector)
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
    let markings = raw
        .get("markings")
        .map(marking_places)
        .transpose()?
        .unwrap_or_default();
    if raw.get("slurs").is_some_and(|slurs| !slurs.is_array()) {
        return Err("the event's slurs are not a list".to_owned());
    }
    // Slurs and lyric extenders that end on the event end on its last piece,
    // the end of the tie, so the event's ID moves there.
    let mut event_last = false;
    if let Some(id) = raw.get("id").and_then(Value::as_str) {
        if let Some(uses) = references.uses(id) {
            if uses.id > 1 || uses.all > uses.id + uses.ends {
                return Err(format!(
                    "event {id:?} is referred to elsewhere, such as by a beam"
                ));
            }
            event_last = uses.ends > 0;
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
    let last = durations.len() - 1;
    // The piece that keeps each note's ID: the first, where ties and slurs
    // start, unless a slur ends on the note.
    let mut keepers = Vec::new();
    for note in &notes {
        if let Some(key) = note.keys().find(|key| !NOTE_KEYS.contains(&key.as_str())) {
            return Err(format!("notes with {key:?} are not split"));
        }
        let mut keeper = 0;
        if let Some(id) = note.get("id").and_then(Value::as_str) {
            if let Some(uses) = references.uses(id) {
                if uses.id > 1 || uses.ends > 0 || uses.other() > 0 {
                    return Err(format!(
                        "note {id:?} is referred to by more than a tie or slur"
                    ));
                }
                if uses.end_notes > 0 {
                    if uses.targets > 0 || uses.start_notes > 0 {
                        return Err(format!(
                            "a slur ends on note {id:?}, which a tie or slur also starts from or reaches"
                        ));
                    }
                    keeper = last;
                }
            }
        }
        keepers.push(keeper);
    }

    // New IDs derive from the note's ID or source position, so proposals made
    // separately from one revision never create the same ID.
    let used = |id: &str| references.uses(id).is_some_and(|uses| uses.id > 0);
    let mut created: Vec<String> = Vec::new();
    let mut ids: Vec<Vec<Option<String>>> = Vec::new();
    for (n, note) in notes.iter().enumerate() {
        let own = note.get("id").and_then(Value::as_str);
        let base = own.map_or_else(
            || format!("scorelint-p{part}m{measure}s{sequence}c{item}n{n}"),
            str::to_owned,
        );
        let mut piece_ids = Vec::new();
        for j in 0..durations.len() {
            if j == keepers[n] {
                piece_ids.push(own.map(str::to_owned));
                continue;
            }
            let mut id = format!("{base}-{}", j + 1);
            while used(&id) || created.contains(&id) {
                id.push('x');
            }
            created.push(id.clone());
            piece_ids.push(Some(id));
        }
        ids.push(piece_ids);
    }
    let event_ids: Vec<Option<String>> = (0..durations.len())
        .map(|j| {
            let keeper = if event_last { last } else { 0 };
            raw.get("id")
                .and_then(Value::as_str)
                .filter(|_| j == keeper)
                .map(str::to_owned)
        })
        .collect();

    let pieces: Vec<Value> = values
        .into_iter()
        .enumerate()
        .map(|(j, value)| {
            let mut piece = raw.clone();
            if event_ids[j].is_none() {
                piece.remove("id");
            }
            if j > 0 {
                // A lyric syllable is sung at the attack and its extender
                // carries it through the tie; a slur starts where the tie does.
                piece.remove("lyrics");
                piece.remove("slurs");
            }
            if let Some(Value::Object(all)) = raw.get("markings") {
                let kept: Map<String, Value> = markings
                    .iter()
                    .filter(|(_, place)| place.holds(j, last))
                    .map(|(key, _)| ((*key).to_owned(), all[*key].clone()))
                    .collect();
                if kept.is_empty() {
                    piece.remove("markings");
                } else {
                    piece.insert("markings".to_owned(), Value::Object(kept));
                }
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
            piece.start != position
                || piece.duration != *duration
                || piece.kind != event.kind
                || piece.id != event_ids[j]
                || piece.notes.len() != ids.len()
                || piece
                    .notes
                    .iter()
                    .zip(&ids)
                    .any(|(note, ids)| note.id != ids[j])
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
