//! Apply semantic edits to uncompressed partwise MusicXML text.
//!
//! `fillMeasureRests`, `regroupRests`, and `respell` are supported. Each target is re-checked
//! against the current source before it is changed, and every change is a
//! splice at the byte range of an element, so unrelated content and
//! formatting are kept byte for byte. Slurs are not read from MusicXML, so
//! `moveSlurEnd` is never proposed for it and is reported as skipped.

use std::collections::{BTreeMap, BTreeSet};

use roxmltree::{Document, Node, ParsingOptions};
use scorelint_core::diagnostic::SemanticEdit;
use scorelint_core::fix::{Change, ChangeStatus, Rewrite};
use scorelint_core::model::{
    single_note_value, Event, Fact, Measure, Note, Part, Score, SourceLocation,
};
use scorelint_core::pitch::{key_alter, Pitch};
use scorelint_core::rest_grouping::RegroupRests;
use scorelint_core::Time;

use crate::xml::{child, children, decimal, duration};
use crate::{parse, MusicXmlError, Result};

/// Elements that may precede `<accidental>` in a `<note>`.
const BEFORE_ACCIDENTAL: [&str; 14] = [
    "grace",
    "cue",
    "chord",
    "pitch",
    "unpitched",
    "rest",
    "duration",
    "tie",
    "instrument",
    "footnote",
    "level",
    "voice",
    "type",
    "dot",
];

struct Splice {
    start: usize,
    end: usize,
    text: String,
    /// Orders insertions at the same position.
    order: usize,
}

#[derive(Default)]
struct Edits {
    splices: Vec<Splice>,
    /// Part index, measure index, and staff of each filled measure.
    filled: BTreeSet<(usize, usize, u32)>,
    /// Voices given to new rests, by part and measure index.
    voices: BTreeMap<(usize, usize), Vec<String>>,
    /// Self-closing measures that have been given an end tag.
    opened: BTreeSet<(usize, usize)>,
    /// Applied respellings by note selector.
    respelled: BTreeMap<String, (Pitch, i16)>,
    /// Part, measure, staff, and staff position of each respelled note,
    /// before and after, since a changed accidental carries through the bar.
    lines: BTreeSet<(usize, usize, Option<u32>, i16)>,
    regrouped: Vec<Regrouped>,
}

struct Regrouped {
    part: usize,
    measure: usize,
    last_note: usize,
    edit: RegroupRests,
    original: Event,
}

impl Edits {
    fn push(&mut self, start: usize, end: usize, text: impl Into<String>) {
        let order = self.splices.len();
        self.splices.push(Splice {
            start,
            end,
            text: text.into(),
            order,
        });
    }
}

/// Apply the edits this writer supports to `input`. Unsupported edits and
/// targets that are no longer safe to change are reported as skipped. An error
/// means the input could not be read, and nothing should be written.
pub fn apply(input: &str, edits: &[SemanticEdit]) -> Result<Rewrite> {
    let score = parse(input)?;
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(input, options)?;
    let writer = Writer {
        input,
        score: &score,
        root: document.root_element(),
    };
    let mut state = Edits::default();
    let mut changes = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        let mut record = |location: &SourceLocation, result: std::result::Result<(), String>| {
            changes.push(Change {
                edit: index,
                location: location.clone(),
                status: match result {
                    Ok(()) => ChangeStatus::Applied,
                    Err(reason) => ChangeStatus::Skipped { reason },
                },
            });
        };
        match edit {
            SemanticEdit::FillMeasureRests { staff, measures } => {
                for location in measures {
                    record(location, writer.fill(&mut state, *staff, location));
                }
            }
            SemanticEdit::RegroupRests(edit) => {
                if let Some(first) = edit.rests.first() {
                    record(first, writer.regroup(&mut state, edit, first));
                } else {
                    record(
                        &SourceLocation::new(""),
                        Err("no rests were selected".to_owned()),
                    );
                }
            }
            SemanticEdit::Respell {
                location,
                written,
                sounding_midi,
            } => record(
                location,
                writer.respell(&mut state, location, *written, *sounding_midi),
            ),
            SemanticEdit::MoveSlurEnd { location, .. } => record(
                location,
                Err("the MusicXML writer cannot move slur ends".to_owned()),
            ),
            SemanticEdit::SplitEvent { location, .. }
            | SemanticEdit::SplitBeam { location, .. } => record(
                location,
                Err("the MusicXML writer cannot split notes or beams".to_owned()),
            ),
        }
    }
    let text = splice(input, &mut state.splices)?;
    verify(&text, &state)?;
    Ok(Rewrite {
        source: text.into_bytes(),
        changes,
    })
}

fn failure(message: impl Into<String>) -> MusicXmlError {
    MusicXmlError::Fix(message.into())
}

fn splice(input: &str, splices: &mut [Splice]) -> Result<String> {
    // An insertion goes before a replacement that starts at the same byte.
    splices.sort_by_key(|splice| (splice.start, splice.end > splice.start, splice.order));
    let mut text = String::with_capacity(input.len());
    let mut at = 0;
    for splice in splices.iter() {
        if splice.start < at {
            return Err(failure("two edits overlap in the source"));
        }
        text.push_str(&input[at..splice.start]);
        text.push_str(&splice.text);
        at = splice.end;
    }
    text.push_str(&input[at..]);
    Ok(text)
}

/// Confirm the rewritten source still reads and contains each change.
fn verify(text: &str, state: &Edits) -> Result<()> {
    let score = parse(text)
        .map_err(|error| failure(format!("the rewritten score would not be valid: {error}")))?;
    for &(part, measure, staff) in &state.filled {
        let has_rest = score.parts[part].measures[measure]
            .events
            .iter()
            .any(|event| event.staff == staff && event.full_measure_rest);
        if !has_rest {
            return Err(failure(format!(
                "the rewritten measure {} of part {} has no full-measure rest on staff {staff}",
                score.parts[part].measures[measure].number, score.parts[part].id
            )));
        }
    }
    for Regrouped {
        part,
        measure,
        edit,
        original,
        ..
    } in &state.regrouped
    {
        let events = &score.parts[*part].measures[*measure].events;
        let mut start = original.start;
        for &duration in &edit.durations {
            if !events
                .iter()
                .any(|piece| edit.matches_piece(piece, original, start, duration))
            {
                return Err(failure(
                    "the rewritten measure does not contain the expected rests",
                ));
            }
            start += duration;
        }
    }
    for (selector, (written, sounding_midi)) in &state.respelled {
        let note = note_selector(selector).and_then(|(part, measure, note)| {
            let shift: usize = state
                .regrouped
                .iter()
                .filter(|group| {
                    group.part == part && group.measure == measure && group.last_note < note
                })
                .map(|group| group.edit.rests.len() - group.edit.durations.len())
                .sum();
            find_note(
                &score,
                &format!(
                    "/score-partwise/part[{}]/measure[{}]/note[{}]",
                    part + 1,
                    measure + 1,
                    note + 1 - shift
                ),
            )
        });
        if note.is_none_or(|note| {
            note.written != Some(*written) || note.sounding_midi != Some(*sounding_midi)
        }) {
            return Err(failure(format!(
                "the rewritten note at {selector} is not written as {written}"
            )));
        }
    }
    Ok(())
}

/// One-based `name[n]` as a zero-based index.
fn indexed(segment: &str, name: &str) -> Option<usize> {
    let digits = segment
        .strip_prefix(name)?
        .strip_prefix('[')?
        .strip_suffix(']')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || digits.starts_with('0') {
        return None;
    }
    digits.parse::<usize>().ok()?.checked_sub(1)
}

fn segments(selector: &str) -> Option<Vec<&str>> {
    let segments: Vec<_> = selector
        .strip_prefix("/score-partwise/")?
        .split('/')
        .collect();
    Some(segments)
}

fn measure_selector(selector: &str) -> Option<(usize, usize)> {
    match segments(selector)?.as_slice() {
        [part, measure] => Some((indexed(part, "part")?, indexed(measure, "measure")?)),
        _ => None,
    }
}

fn note_selector(selector: &str) -> Option<(usize, usize, usize)> {
    match segments(selector)?.as_slice() {
        [part, measure, note] => Some((
            indexed(part, "part")?,
            indexed(measure, "measure")?,
            indexed(note, "note")?,
        )),
        _ => None,
    }
}

fn find_note<'a>(score: &'a Score, selector: &str) -> Option<&'a Note> {
    let (part, measure, _) = note_selector(selector)?;
    score
        .parts
        .get(part)?
        .measures
        .get(measure)?
        .events
        .iter()
        .flat_map(|event| &event.notes)
        .find(|note| note.location.selector == selector)
}

fn has_content(measure: &Measure, staff: u32) -> bool {
    measure.events.iter().any(|event| {
        event.staff == staff
            || event
                .notes
                .iter()
                .any(|note| note.location.staff == Some(staff))
    })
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

/// Whether a note continues a tie, so it shows no accidental of its own.
fn continues_tie(note: Node<'_, '_>) -> bool {
    children(note, "tie").any(|tie| tie.attribute("type") == Some("stop"))
}

/// A count of divisions, when it is a whole number.
fn whole(value: Time) -> Option<i64> {
    value.is_integer().then(|| value.to_integer())
}

fn accidental_name(alter: i16) -> Option<&'static str> {
    Some(match alter {
        -2 => "flat-flat",
        -1 => "flat",
        0 => "natural",
        1 => "sharp",
        2 => "double-sharp",
        _ => return None,
    })
}

/// The whitespace that indents the line containing `at`, when only
/// whitespace precedes `at` on that line.
fn line_indent(input: &str, at: usize) -> Option<&str> {
    let start = input[..at].rfind('\n')? + 1;
    let indent = &input[start..at];
    indent
        .bytes()
        .all(|b| b == b' ' || b == b'\t')
        .then_some(indent)
}

/// The position just after the start tag of the element at `start`.
fn start_tag_end(input: &str, start: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, byte) in input.as_bytes()[start..].iter().enumerate() {
        match (quote, byte) {
            (Some(open), _) if open == *byte => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(*byte),
            (None, b'>') => return Some(start + offset + 1),
            (None, _) => {}
        }
    }
    None
}

/// The line ending the source uses, so inserted lines match it.
fn newline(input: &str) -> &'static str {
    if input.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// How new elements are laid out inside a measure.
struct Layout {
    inline: bool,
    newline: &'static str,
    indent: String,
    unit: String,
    measure_indent: String,
}

impl Layout {
    fn of(input: &str, measure: Node<'_, '_>) -> Self {
        let range = measure.range();
        let inline = !input[range.clone()].contains('\n');
        let measure_indent = line_indent(input, range.start).unwrap_or("").to_owned();
        let indent = measure
            .children()
            .rev()
            .find(Node::is_element)
            .and_then(|last| line_indent(input, last.range().start))
            .map_or_else(|| format!("{measure_indent}  "), str::to_owned);
        let unit = indent
            .strip_prefix(measure_indent.as_str())
            .filter(|unit| !unit.is_empty())
            .unwrap_or("  ")
            .to_owned();
        Self {
            inline,
            newline: newline(input),
            indent,
            unit,
            measure_indent,
        }
    }

    fn element(&self, name: &str, children: &[String]) -> String {
        if self.inline {
            format!("<{name}>{}</{name}>", children.concat())
        } else {
            let mut text = format!("<{name}>");
            for child in children {
                text.push_str(&format!(
                    "{}{}{}{child}",
                    self.newline, self.indent, self.unit
                ));
            }
            text.push_str(&format!("{}{}</{name}>", self.newline, self.indent));
            text
        }
    }

    fn lines(&self, items: &[String]) -> String {
        items
            .iter()
            .map(|item| {
                if self.inline {
                    item.clone()
                } else {
                    format!("{}{}{item}", self.newline, self.indent)
                }
            })
            .collect()
    }
}

struct Writer<'a, 'input> {
    input: &'input str,
    score: &'a Score,
    root: Node<'a, 'input>,
}

/// Divisions and staves in force, and the time position at the end of a
/// measure, read as the MusicXML reader does.
struct Context {
    divisions: Option<Time>,
    staves: u32,
    end: Time,
}

fn scan(measure: Node<'_, '_>, context: &mut Context) -> Option<()> {
    let mut position = Time::from_integer(0);
    let mut after_note = false;
    for element in measure.children().filter(Node::is_element) {
        match element.tag_name().name() {
            "attributes" => {
                if let Some(divisions) = child(element, "divisions") {
                    context.divisions = Some(decimal(divisions).ok()?);
                }
                if let Some(staves) = child(element, "staves") {
                    context.staves = staves.text()?.trim().parse().ok()?;
                }
                after_note = false;
            }
            "backup" => {
                position -= duration(element, context.divisions).ok()?;
                after_note = false;
            }
            "forward" => {
                position += duration(element, context.divisions).ok()?;
                after_note = false;
            }
            "note" => {
                let chord = child(element, "chord").is_some() && after_note;
                if child(element, "grace").is_none() && !chord {
                    position += duration(element, context.divisions).ok()?;
                }
                after_note = true;
            }
            _ => {}
        }
    }
    context.end = position;
    Some(())
}

impl<'a, 'input> Writer<'a, 'input> {
    fn measure_node(&self, part: usize, measure: usize) -> Option<Node<'a, 'input>> {
        children(self.root, "part")
            .nth(part)
            .and_then(|part| children(part, "measure").nth(measure))
    }

    fn regroup(
        &self,
        state: &mut Edits,
        edit: &RegroupRests,
        first: &SourceLocation,
    ) -> std::result::Result<(), String> {
        let (part, measure, note) =
            note_selector(&first.selector).ok_or("the rest is not a MusicXML note")?;
        let model = self
            .score
            .parts
            .get(part)
            .ok_or("the part could not be located")?;
        let original = edit.validate(
            model
                .measures
                .get(measure)
                .ok_or("the measure could not be located")?,
        )?;
        let node = self
            .measure_node(part, measure)
            .ok_or("the measure could not be located")?;
        let first = children(node, "note")
            .nth(note)
            .ok_or("the rest could not be located")?;
        let mut current = first;
        for (index, at) in edit.rests.iter().enumerate() {
            if note_selector(&at.selector) != Some((part, measure, note + index))
                || !current.has_tag_name("note")
            {
                return Err("regrouped rests must be adjacent MusicXML notes".to_owned());
            }
            if !self.plain_rest(current) {
                return Err(
                    "MusicXML rests with markings or extra properties are not regrouped".to_owned(),
                );
            }
            if index + 1 < edit.rests.len() {
                let next = current
                    .next_sibling_element()
                    .ok_or("a rest is no longer adjacent")?;
                if !self.input[current.range().end..next.range().start]
                    .trim()
                    .is_empty()
                {
                    return Err("the rests have intervening MusicXML content".to_owned());
                }
                current = next;
            }
        }
        if current
            .next_sibling_element()
            .is_some_and(|next| next.has_tag_name("note") && child(next, "chord").is_some())
        {
            return Err("a chord member follows the rests".to_owned());
        }
        let start = first.range().start;
        let end = current.range().end;
        if state
            .splices
            .iter()
            .any(|splice| splice.start < end && splice.end > start)
        {
            return Err("the rests overlap an earlier edit".to_owned());
        }
        // Adjacent notes use the same divisions. Recover the exact scale
        // from the original rest without scanning earlier measures.
        let written_duration = child(first, "duration")
            .ok_or("the rest has no MusicXML duration")
            .and_then(|duration| {
                decimal(duration).map_err(|_| "the rest has an invalid MusicXML duration")
            })?;
        let scale = written_duration / original.duration;
        let layout = Layout::of(self.input, node);
        let render = |&value: &Time| {
            let duration = whole(value * scale)
                .ok_or("a regrouped rest is not a whole number of divisions")?;
            let mut fields = vec![
                if edit.whole_measure {
                    r#"<rest measure="yes"/>"#
                } else {
                    "<rest/>"
                }
                .to_owned(),
                format!("<duration>{duration}</duration>"),
            ];
            let saved = |name| child(first, name).map(|child| self.input[child.range()].to_owned());
            fields.extend(saved("voice"));
            if !edit.whole_measure {
                let (base, dots) =
                    single_note_value(value).ok_or("the rest has no written value")?;
                let name = crate::part::note_type(base)
                    .ok_or("the rest has no supported MusicXML type")?;
                fields.push(format!("<type>{name}</type>"));
                fields.extend((0..dots).map(|_| "<dot/>".to_owned()));
            }
            fields.extend(saved("staff"));
            Ok(layout.element("note", &fields))
        };
        let pieces = edit
            .durations
            .iter()
            .map(render)
            .collect::<std::result::Result<Vec<_>, &str>>()?;
        state.push(
            start,
            end,
            format!("{}{}", pieces[0], layout.lines(&pieces[1..])),
        );
        state.regrouped.push(Regrouped {
            part,
            measure,
            last_note: note + edit.rests.len() - 1,
            edit: edit.clone(),
            original: original.clone(),
        });
        Ok(())
    }

    fn plain_rest(&self, note: Node<'a, 'input>) -> bool {
        let plain_tag = |node: Node<'_, '_>, name: &str| {
            self.input[node.range()]
                .strip_prefix('<')
                .and_then(|tag| tag.strip_prefix(name))
                .and_then(|tag| tag.split_once('>'))
                .is_some_and(|(tag, _)| matches!(tag.trim(), "" | "/"))
        };
        if !plain_tag(note, "note") {
            return false;
        }
        let mut seen = BTreeSet::new();
        note.children().all(|node| {
            if !node.is_element() {
                return node.is_text() && node.text().is_some_and(|text| text.trim().is_empty());
            }
            let name = node.tag_name().name();
            if !plain_tag(node, name) || !node.children().all(|child| child.is_text()) {
                return false;
            }
            match name {
                "dot" => node.text().is_none_or(|text| text.trim().is_empty()),
                "rest" => {
                    node.text().is_none_or(|text| text.trim().is_empty()) && seen.insert(name)
                }
                "duration" | "voice" | "type" | "staff" => seen.insert(name),
                _ => false,
            }
        })
    }

    /// Re-check one measure and insert its rest, or explain why it was skipped.
    fn fill(
        &self,
        state: &mut Edits,
        staff: u32,
        location: &SourceLocation,
    ) -> std::result::Result<(), String> {
        let selector = &location.selector;
        let (part_index, measure_index) = measure_selector(selector)
            .ok_or_else(|| format!("{selector} is not a MusicXML part measure"))?;
        let missing = || format!("{selector} is not in the score");
        let part = self.score.parts.get(part_index).ok_or_else(missing)?;
        let measure = part.measures.get(measure_index).ok_or_else(missing)?;
        let node = self
            .measure_node(part_index, measure_index)
            .ok_or_else(missing)?;
        let number = &measure.number;
        let key = (part_index, measure_index);
        if state.filled.contains(&(part_index, measure_index, staff)) {
            return Err(format!(
                "staff {staff} of measure {number} was already filled by an earlier edit"
            ));
        }
        if unrepresented(self.score, part, measure_index) {
            return Err(format!(
                "measure {number} contains content the MusicXML reader cannot represent"
            ));
        }
        let mut context = Context {
            divisions: None,
            staves: 1,
            end: Time::from_integer(0),
        };
        for index in 0..=measure_index {
            let raw = self.measure_node(part_index, index).ok_or_else(missing)?;
            scan(raw, &mut context)
                .ok_or_else(|| format!("measure {} could not be read", index + 1))?;
        }
        if staff == 0 || staff > context.staves {
            return Err(format!("part {} has no staff {staff}", part.id));
        }
        if has_content(measure, staff) {
            return Err(format!(
                "staff {staff} of measure {number} is no longer blank"
            ));
        }
        let meter = measure
            .meter
            .as_ref()
            .ok_or_else(|| format!("measure {number} has no single known time signature"))?;
        let divisions = context
            .divisions
            .ok_or_else(|| format!("measure {number} has no divisions"))?;
        let per_whole = divisions * Time::from_integer(4);
        let length = whole(meter.length() * per_whole).filter(|length| *length > 0);
        let end = if state.opened.contains(&key) || state.voices.contains_key(&key) {
            length
        } else {
            whole(context.end * per_whole)
        };
        let (Some(length), Some(end)) = (length, end) else {
            return Err(format!(
                "measure {number} is not a whole number of divisions"
            ));
        };
        let voice = self.voice(part, measure, staff, state.voices.get(&key));

        let layout = Layout::of(self.input, node);
        let mut items = Vec::new();
        if end > 0 {
            items.push(layout.element("backup", &[format!("<duration>{end}</duration>")]));
        }
        let mut note = vec![
            r#"<rest measure="yes"/>"#.to_owned(),
            format!("<duration>{length}</duration>"),
            format!("<voice>{voice}</voice>"),
        ];
        if context.staves > 1 {
            note.push(format!("<staff>{staff}</staff>"));
        }
        items.push(layout.element("note", &note));
        let text = layout.lines(&items);

        let range = node.range();
        let elements: Vec<_> = node.children().filter(Node::is_element).collect();
        let trailing = elements
            .iter()
            .rev()
            .take_while(|element| element.tag_name().name() == "barline")
            .count();
        if let Some(anchor) = elements[..elements.len() - trailing].last() {
            state.push(anchor.range().end, anchor.range().end, text);
        } else if self.input[range.clone()].ends_with("/>") {
            let end = range.end;
            if state.opened.insert(key) {
                state.push(end - 2, end - 1, "");
                let close = if layout.inline {
                    "</measure>".to_owned()
                } else {
                    format!("{}{}</measure>", layout.newline, layout.measure_indent)
                };
                state.splices.push(Splice {
                    start: end,
                    end,
                    text: close,
                    order: usize::MAX,
                });
            }
            state.push(end, end, text);
        } else {
            let at = start_tag_end(self.input, range.start)
                .ok_or_else(|| format!("{selector} could not be located in the source"))?;
            state.push(at, at, text);
        }
        state.filled.insert((part_index, measure_index, staff));
        state.voices.entry(key).or_default().push(voice);
        Ok(())
    }

    /// The voice the part most often uses on `staff`, or the lowest number
    /// that no other event in the measure uses.
    fn voice(
        &self,
        part: &Part,
        measure: &Measure,
        staff: u32,
        added: Option<&Vec<String>>,
    ) -> String {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for event in part.measures.iter().flat_map(|measure| &measure.events) {
            if event.staff == staff && !event.grace {
                *counts.entry(event.voice.as_str()).or_default() += 1;
            }
        }
        let used: BTreeSet<&str> = measure
            .events
            .iter()
            .map(|event| event.voice.as_str())
            .chain(added.into_iter().flatten().map(String::as_str))
            .collect();
        counts
            .into_iter()
            .max_by_key(|&(voice, count)| (count, std::cmp::Reverse(voice)))
            .map(|(voice, _)| voice)
            .filter(|voice| !used.contains(voice))
            .map(str::to_owned)
            .unwrap_or_else(|| {
                (1..)
                    .map(|number: u32| number.to_string())
                    .find(|voice| !used.contains(voice.as_str()))
                    .expect("a voice number is free")
            })
    }

    /// Re-check one note and rewrite its spelling and accidental, or explain
    /// why it was skipped. MusicXML stores the written pitch, so the step,
    /// alteration, and octave are replaced directly. Accidentals on the old
    /// and new staff positions are then laid out again for the rest of the
    /// bar: the respelled note shows one only when the key or an earlier note
    /// requires it, and a later note that now needs one is given one.
    fn respell(
        &self,
        state: &mut Edits,
        location: &SourceLocation,
        wanted: Pitch,
        sounding_midi: i16,
    ) -> std::result::Result<(), String> {
        let selector = &location.selector;
        if state.respelled.contains_key(selector) {
            return Err(format!(
                "the note at {selector} was already respelled by an earlier edit"
            ));
        }
        let (part_index, measure_index, note_index) =
            note_selector(selector).ok_or_else(|| format!("{selector} is not a MusicXML note"))?;
        let changed = || format!("{selector} is no longer the note the rule examined");
        let measure = self
            .score
            .parts
            .get(part_index)
            .and_then(|part| part.measures.get(measure_index))
            .ok_or_else(changed)?;
        let note = find_note(self.score, selector)
            .filter(|note| {
                location
                    .element_id
                    .as_ref()
                    .is_none_or(|id| note.id.as_ref() == Some(id))
            })
            .ok_or_else(changed)?;
        let node = self
            .measure_node(part_index, measure_index)
            .and_then(|measure| children(measure, "note").nth(note_index))
            .ok_or_else(changed)?;
        if note.sounding_midi != Some(sounding_midi) {
            return Err(format!(
                "the note no longer sounds as MIDI pitch {sounding_midi}"
            ));
        }
        let current = note
            .written
            .ok_or("the note's written pitch is not known")?;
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
        let number = &measure.number;
        let fifths = measure
            .written_key_fifths
            .ok_or_else(|| format!("the key signature of measure {number} is not known"))?;
        let lines = [current.diatonic_number(), wanted.diatonic_number()];
        let staff = note.location.staff;
        if lines.iter().any(|&line| {
            state
                .lines
                .contains(&(part_index, measure_index, staff, line))
        }) {
            return Err(format!(
                "an earlier edit respelled a note at the staff position of {current} or {wanted} in measure {number}"
            ));
        }
        let measure_node = self
            .measure_node(part_index, measure_index)
            .ok_or_else(changed)?;
        // Notes on the affected staff positions, in time order, since an
        // accidental holds for the rest of the bar on its own staff.
        let mut affected = Vec::new();
        for other in measure.events.iter().flat_map(|event| &event.notes) {
            let Some(written) = other.written else {
                continue;
            };
            if other.location.staff != staff || !lines.contains(&written.diatonic_number()) {
                continue;
            }
            let index = note_selector(&other.location.selector)
                .map(|(_, _, index)| index)
                .ok_or_else(changed)?;
            let pitch = if other.location.selector == *selector {
                wanted
            } else {
                written
            };
            affected.push((other.location.offset, index, pitch));
        }
        affected.sort_by_key(|&(offset, index, _)| (offset, index));

        let pitch = child(node, "pitch").ok_or_else(changed)?;
        let step = child(pitch, "step").ok_or_else(changed)?;
        let octave = child(pitch, "octave").ok_or_else(changed)?;
        let mut splices = vec![
            (step.range(), format!("<step>{:?}</step>", wanted.step)),
            (
                octave.range(),
                format!("<octave>{}</octave>", wanted.octave),
            ),
        ];
        match (child(pitch, "alter"), wanted.alter) {
            (Some(alter), 0) => splices.push((self.with_space_before(alter), String::new())),
            (Some(alter), value) => {
                splices.push((alter.range(), format!("<alter>{value}</alter>")));
            }
            (None, 0) => {}
            (None, value) => {
                let at = step.range().end;
                let space = step
                    .next_sibling_element()
                    .map(|next| &self.input[at..next.range().start])
                    .filter(|space| space.trim().is_empty())
                    .unwrap_or("");
                splices.push((at..at, format!("{space}<alter>{value}</alter>")));
            }
        }

        let mut alterations = BTreeMap::new();
        for (_, index, pitch) in affected {
            let line = pitch.diatonic_number();
            let carried = *alterations
                .entry(line)
                .or_insert_with(|| key_alter(pitch.step, fifths));
            let other = children(measure_node, "note")
                .nth(index)
                .ok_or_else(changed)?;
            let tied = continues_tie(other);
            // A tie carries its accidental only to the tied note, so a note
            // tied from the previous bar sets no accidental for the rest of
            // this one.
            if !tied {
                alterations.insert(line, pitch.alter);
            }
            let needed = pitch.alter != carried;
            let name = accidental_name(pitch.alter)
                .ok_or_else(|| format!("{pitch} in measure {number} has no standard accidental"))?;
            if index == note_index {
                splices.extend(self.set_accidental(node, needed.then_some(name))?);
            } else if needed && !tied && child(other, "accidental").is_none() {
                // Later notes keep any accidental they already show, which at
                // worst becomes a courtesy accidental.
                splices.extend(self.set_accidental(other, Some(name))?);
            }
        }
        for (range, text) in splices {
            state.push(range.start, range.end, text);
        }
        state
            .respelled
            .insert(selector.clone(), (wanted, sounding_midi));
        for line in lines {
            state.lines.insert((part_index, measure_index, staff, line));
        }
        Ok(())
    }

    /// Splices that make the accidental of `note` show `name`, or remove it.
    fn set_accidental(
        &self,
        note: Node<'_, '_>,
        name: Option<&str>,
    ) -> std::result::Result<Vec<(std::ops::Range<usize>, String)>, String> {
        let splice = match (child(note, "accidental"), name) {
            (Some(accidental), Some(name)) => {
                let text = accidental
                    .first_child()
                    .filter(|text| text.is_text() && accidental.children().count() == 1);
                match text {
                    Some(text) => (text.range(), name.to_owned()),
                    None => (
                        accidental.range(),
                        format!("<accidental>{name}</accidental>"),
                    ),
                }
            }
            (Some(accidental), None) => (self.with_space_before(accidental), String::new()),
            (None, Some(name)) => {
                let anchor = note
                    .children()
                    .filter(Node::is_element)
                    .take_while(|element| BEFORE_ACCIDENTAL.contains(&element.tag_name().name()))
                    .last()
                    .ok_or("a note has no pitch to place an accidental after")?;
                let at = anchor.range().end;
                let space = line_indent(self.input, anchor.range().start)
                    .map(|indent| format!("{}{indent}", newline(self.input)))
                    .unwrap_or_default();
                (at..at, format!("{space}<accidental>{name}</accidental>"))
            }
            (None, None) => return Ok(Vec::new()),
        };
        Ok(vec![splice])
    }

    /// The range of `node` with any whitespace that separates it from the
    /// previous element, for removing it.
    fn with_space_before(&self, node: Node<'_, '_>) -> std::ops::Range<usize> {
        let range = node.range();
        let start = node
            .prev_sibling_element()
            .map(|previous| previous.range().end)
            .filter(|&end| self.input[end..range.start].trim().is_empty())
            .unwrap_or(range.start);
        start..range.end
    }
}

#[cfg(test)]
mod tests {
    use super::{measure_selector, note_selector};

    #[test]
    fn only_plain_one_based_selectors_are_accepted() {
        assert_eq!(
            measure_selector("/score-partwise/part[2]/measure[10]"),
            Some((1, 9))
        );
        assert_eq!(
            note_selector("/score-partwise/part[1]/measure[1]/note[3]"),
            Some((0, 0, 2))
        );
        for selector in [
            "/score-partwise/part[0]/measure[1]",
            "/score-partwise/part[01]/measure[1]",
            "/score-partwise/part[1]/measure[1]/attributes[1]",
            "/score-partwise/part[1]/measure[]",
            "/score-timewise/part[1]/measure[1]",
        ] {
            assert_eq!(measure_selector(selector), None, "{selector}");
        }
    }
}
