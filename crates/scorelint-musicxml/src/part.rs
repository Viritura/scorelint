mod beams;
mod slurs;

use std::collections::BTreeMap;
use std::str::FromStr;

use beams::{beam, BeamStart};
use num_traits::{CheckedAdd, CheckedMul, CheckedSub};
use roxmltree::Node;
use scorelint_core::model::{
    ClefChange, Event, EventKind, Fact, Glissando, GlissandoMark, GlissandoStyle, Limitation,
    Measure, Meter, Note, Part, SourceLocation, Transposition,
};
use scorelint_core::pitch::{Pitch, Step};
use scorelint_core::Time;

use crate::xml::{
    child, children, decimal, duration, integer, invalid, location, optional_integer,
    optional_text, required, text,
};
use crate::{PartInfo, Result};

struct MeasureCursor {
    position: Time,
    last_event: Option<usize>,
    open_beams: BTreeMap<(u32, String), BeamStart>,
}

impl MeasureCursor {
    fn new() -> Self {
        Self {
            position: Time::from_integer(0),
            last_event: None,
            open_beams: BTreeMap::new(),
        }
    }
}

struct GlissStart {
    midi: Option<i16>,
    location: SourceLocation,
    open_count: usize,
    ambiguous: bool,
}

struct State {
    divisions: Option<Time>,
    meter: Option<Meter>,
    key: Option<i16>,
    sounding_shift: Option<i16>,
    /// Part-wide transposition; None once it varies or cannot be represented.
    transposition: Option<Transposition>,
    unknown_sounding: bool,
    unknown_written: bool,
    staff_meters: bool,
    staff_keys: bool,
    glissandi: BTreeMap<String, GlissStart>,
    slurs: slurs::Slurs,
    limitations: Vec<Limitation>,
}

impl State {
    fn limit(&mut self, fact: Fact, message: impl Into<String>, location: SourceLocation) {
        self.limitations.push(Limitation {
            fact,
            message: message.into(),
            part_id: location.part_id.clone(),
            location: Some(location),
        });
    }
}

fn meter(
    node: Node<'_, '_>,
    state: &mut State,
    location: &SourceLocation,
) -> Result<Option<Meter>> {
    if child(node, "senza-misura").is_some() {
        state.limit(
            Fact::Meter,
            "Senza misura has no metric grouping to check",
            location.clone(),
        );
        return Ok(None);
    }
    let beats: Vec<_> = children(node, "beats").collect();
    let units: Vec<_> = children(node, "beat-type").collect();
    if beats.len() != 1 || units.len() != 1 {
        state.limit(
            Fact::Meter,
            "Composite time signatures with multiple denominators are not checked",
            location.clone(),
        );
        return Ok(None);
    }
    let raw = text(beats[0])?;
    let mut groups = Vec::new();
    for group in raw.split('+') {
        let value = group
            .trim()
            .parse::<u32>()
            .map_err(|_| invalid(beats[0], "invalid beats"))?;
        if !(1..=128).contains(&value) {
            return Err(invalid(beats[0], "beat groups must be between 1 and 128"));
        }
        groups.push(value);
    }
    let count = groups.iter().sum::<u32>();
    if count > 128 {
        return Err(invalid(beats[0], "meter count exceeds 128"));
    }
    let unit = integer(units[0], 1, 4096)? as u32;
    if groups.len() == 1 {
        groups.clear();
    }
    Ok(Some(Meter {
        count,
        unit,
        groups,
    }))
}

fn attributes(
    node: Node<'_, '_>,
    selector: &str,
    part_id: &str,
    measure: &mut Measure,
    cursor: Time,
    state: &mut State,
) -> Result<()> {
    let mut at = location(node, selector.to_owned(), part_id);
    at.measure = Some(measure.number.clone());
    at.measure_index = Some(measure.index);
    at.offset = Some(cursor);
    let after_music = cursor != Time::from_integer(0) || !measure.events.is_empty();

    if let Some(raw) = child(node, "divisions") {
        let new_divisions = decimal(raw)?;
        if new_divisions <= Time::from_integer(0) {
            return Err(invalid(raw, "divisions must be positive"));
        }
        if after_music && state.divisions.is_some_and(|old| old != new_divisions) {
            return Err(invalid(
                raw,
                "changes to divisions after music in a measure are not supported",
            ));
        }
        state.divisions = Some(new_divisions);
    }
    let times: Vec<_> = children(node, "time").collect();
    if times.len() > 1 {
        state.staff_meters = true;
    }
    for time in times {
        let next = meter(time, state, &at)?;
        state.meter = next.clone();
        if time.attribute("number").is_some() {
            state.staff_meters = true;
        }
        measure.meter = if after_music || state.staff_meters {
            None
        } else {
            next
        };
        if after_music {
            state.limit(
                Fact::Meter,
                "Mid-measure time changes are not checked",
                at.clone(),
            );
        }
    }
    let keys: Vec<_> = children(node, "key").collect();
    if keys.len() > 1 {
        state.staff_keys = true;
    }
    for key in keys {
        let next = optional_integer(key, "fifths", -28, 28)?.map(|v| v as i16);
        if next.is_none() {
            state.limit(
                Fact::Key,
                "Nontraditional key signatures are not checked",
                at.clone(),
            );
        }
        state.key = next;
        if key.attribute("number").is_some() {
            state.staff_keys = true;
        }
        measure.written_key_fifths = if after_music || state.staff_keys || state.unknown_written {
            None
        } else {
            next
        };
        if after_music {
            state.limit(
                Fact::Key,
                "Mid-measure key changes are not checked",
                at.clone(),
            );
        }
    }
    for (index, clef) in children(node, "clef").enumerate() {
        let mut clef_loc = location(clef, format!("{selector}/clef[{}]", index + 1), part_id);
        clef_loc.measure = Some(measure.number.clone());
        clef_loc.measure_index = Some(measure.index);
        clef_loc.offset = Some(cursor);
        let staff = match clef.attribute("number") {
            Some(raw) => raw
                .parse::<u32>()
                .ok()
                .filter(|value| (1..=128).contains(value))
                .ok_or_else(|| invalid(clef, "invalid clef staff number"))?,
            None => 1,
        };
        clef_loc.staff = Some(staff);
        if clef.attribute("additional") == Some("yes") {
            state.limit(Fact::Clef, "Additional cue clefs are not checked", clef_loc);
            continue;
        }
        let sign = text(required(clef, "sign")?)?;
        let Some(line) = optional_integer(clef, "line", 1, 5)? else {
            state.limit(Fact::Clef, "Clef without a line is not checked", clef_loc);
            continue;
        };
        let octave = optional_integer(clef, "clef-octave-change", -3, 3)?.unwrap_or(0) as i8;
        measure.clefs.push(ClefChange {
            sign,
            staff_position: (line as i32) * 2 - 6,
            octave,
            staff,
            start: cursor,
            location: clef_loc,
        });
    }
    let transpositions: Vec<_> = children(node, "transpose").collect();
    if transpositions.len() > 1 {
        state.unknown_sounding = true;
        state.transposition = None;
        state.limit(
            Fact::SoundingPitch,
            "Multiple simultaneous transpositions are not checked",
            at.clone(),
        );
    }
    for transpose in transpositions {
        if transpose.attribute("number").is_some()
            || child(transpose, "double").is_some()
            || after_music
        {
            state.unknown_sounding = true;
            state.transposition = None;
            state.limit(
                Fact::SoundingPitch,
                "Staff-specific, doubled, or mid-measure transpositions are not checked",
                at.clone(),
            );
        }
        let chromatic = decimal(required(transpose, "chromatic")?)?;
        let octave = optional_integer(transpose, "octave-change", -8, 8)?.unwrap_or(0);
        let diatonic = optional_integer(transpose, "diatonic", -28, 28)?;
        if *chromatic.denom() != 1 || !(-48..=48).contains(chromatic.numer()) {
            state.sounding_shift = None;
            state.transposition = None;
            state.limit(
                Fact::SoundingPitch,
                "Fractional or unusually large transpositions are not checked",
                at.clone(),
            );
        } else {
            let semitones = *chromatic.numer() as i16 + 12 * octave as i16;
            state.sounding_shift = Some(semitones);
            let interval = diatonic.map(|steps| Transposition {
                diatonic: steps as i16 + 7 * octave as i16,
                chromatic: semitones,
            });
            let opening = measure.index == 0 && !after_music;
            if interval.is_none() || (!opening && interval != state.transposition) {
                state.transposition = None;
            } else if opening && state.transposition.is_some() {
                state.transposition = interval;
            }
        }
    }
    if child(node, "for-part").is_some() {
        state.unknown_written = true;
        measure.written_key_fifths = None;
        state.limit(
            Fact::WrittenPitch,
            "MusicXML for-part written-pitch overrides are not checked",
            at.clone(),
        );
    }
    for style in children(node, "measure-style") {
        if child(style, "measure-repeat").is_some() {
            for fact in [
                Fact::Rhythm,
                Fact::SoundingPitch,
                Fact::WrittenPitch,
                Fact::Ties,
                Fact::Slurs,
                Fact::Articulations,
                Fact::GlissandoStyles,
                Fact::Beams,
                Fact::Glissandi,
            ] {
                state.limit(
                    fact,
                    "Measure repeats are not expanded for analysis",
                    at.clone(),
                );
            }
        }
    }
    Ok(())
}

fn pitch(
    node: Node<'_, '_>,
    at: &SourceLocation,
    state: &mut State,
) -> Result<(Option<Pitch>, Option<i16>)> {
    let raw = required(node, "pitch")?;
    let step =
        Step::from_str(&text(required(raw, "step")?)?).map_err(|message| invalid(raw, message))?;
    let octave = integer(required(raw, "octave")?, 0, 9)? as i16;
    let alter = match child(raw, "alter") {
        Some(alter) => decimal(alter)?,
        None => Time::from_integer(0),
    };
    if *alter.denom() != 1 || !(-12..=12).contains(alter.numer()) {
        state.limit(
            Fact::WrittenPitch,
            "Microtonal pitch spelling is not checked",
            at.clone(),
        );
        state.limit(
            Fact::SoundingPitch,
            "Microtonal sounding pitch is not checked",
            at.clone(),
        );
        return Ok((None, None));
    }
    let written = Pitch {
        step,
        alter: *alter.numer() as i16,
        octave,
    };
    let harmonic = node
        .descendants()
        .any(|child| child.is_element() && child.tag_name().name() == "harmonic");
    if harmonic {
        state.limit(
            Fact::SoundingPitch,
            "String harmonic sounding pitches are not interpreted",
            at.clone(),
        );
    }
    let sounding = if harmonic || state.unknown_sounding {
        None
    } else {
        state.sounding_shift.map(|shift| written.midi() + shift)
    };
    Ok(((!state.unknown_written).then_some(written), sounding))
}

fn notated_duration(node: Node<'_, '_>) -> Result<Option<Time>> {
    let Some(kind) = optional_text(node, "type")? else {
        return Ok(None);
    };
    let base = match kind.as_str() {
        "maxima" => Time::from_integer(8),
        "long" => Time::from_integer(4),
        "breve" => Time::from_integer(2),
        "whole" => Time::from_integer(1),
        "half" => Time::new(1, 2),
        "quarter" => Time::new(1, 4),
        "eighth" => Time::new(1, 8),
        "16th" => Time::new(1, 16),
        "32nd" => Time::new(1, 32),
        "64th" => Time::new(1, 64),
        "128th" => Time::new(1, 128),
        "256th" => Time::new(1, 256),
        "512th" => Time::new(1, 512),
        "1024th" => Time::new(1, 1024),
        _ => return Ok(None),
    };
    let dots = children(node, "dot").count();
    if dots > 5 {
        return Ok(None);
    }
    let denominator = 1_i64 << dots;
    Ok(base.checked_mul(&Time::new(denominator * 2 - 1, denominator)))
}

fn glissando(
    node: Node<'_, '_>,
    midi: Option<i16>,
    at: &SourceLocation,
    part: &mut Part,
    state: &mut State,
) -> Result<()> {
    let markings: Vec<_> = children(node, "notations")
        .flat_map(|notations| notations.children())
        .filter(|n| n.is_element())
        .collect();
    if markings.iter().any(|n| n.tag_name().name() == "slide") {
        state.limit(
            Fact::Glissandi,
            "MusicXML slide and portamento markings are not checked",
            at.clone(),
        );
    }
    let glissandi: Vec<_> = markings
        .into_iter()
        .filter(|n| n.tag_name().name() == "glissando")
        .collect();
    for kind in ["stop", "start"] {
        for marker in &glissandi {
            let marker_kind = marker
                .attribute("type")
                .ok_or_else(|| invalid(*marker, "glissando requires a type"))?;
            if marker_kind != "start" && marker_kind != "stop" {
                return Err(invalid(*marker, "glissando type must be start or stop"));
            }
            if marker_kind != kind {
                continue;
            }
            let key = marker.attribute("number").unwrap_or("1").to_owned();
            if kind == "start" {
                let style = match marker.attribute("line-type") {
                    None | Some("wavy") => GlissandoStyle::Wavy,
                    Some("solid") => GlissandoStyle::Straight,
                    Some("dashed") => GlissandoStyle::Dashed,
                    Some("dotted") => GlissandoStyle::Dotted,
                    Some(_) => return Err(invalid(*marker, "unknown glissando line-type")),
                };
                part.glissando_marks.push(GlissandoMark {
                    style: Some(style),
                    location: at.clone(),
                });
                if let Some(start) = state.glissandi.get_mut(&key) {
                    start.open_count += 1;
                    start.ambiguous = true;
                    state.limit(
                        Fact::Glissandi,
                        format!("Overlapping glissandi with number {key} cannot be paired"),
                        at.clone(),
                    );
                } else {
                    state.glissandi.insert(
                        key,
                        GlissStart {
                            midi,
                            location: at.clone(),
                            open_count: 1,
                            ambiguous: false,
                        },
                    );
                }
            } else if let Some(start) = state.glissandi.get_mut(&key) {
                start.open_count -= 1;
                if start.open_count != 0 {
                    continue;
                }
                let start = state
                    .glissandi
                    .remove(&key)
                    .expect("glissando was just found");
                if start.ambiguous {
                    continue;
                }
                if let (Some(start_midi), Some(end_midi)) = (start.midi, midi) {
                    part.glissandi.push(Glissando {
                        start_midi,
                        end_midi,
                        location: start.location,
                        target: at.clone(),
                    });
                } else {
                    state.limit(
                        Fact::Glissandi,
                        "A glissando endpoint has no sounding pitch",
                        at.clone(),
                    );
                }
            } else {
                state.limit(
                    Fact::Glissandi,
                    format!("Glissando stop {key} has no matched start"),
                    at.clone(),
                );
            }
        }
    }
    Ok(())
}

fn note(
    node: Node<'_, '_>,
    selector: String,
    part: &mut Part,
    measure: &mut Measure,
    cursor: &mut MeasureCursor,
    state: &mut State,
) -> Result<()> {
    let voice = optional_text(node, "voice")?.unwrap_or_else(|| "1".to_owned());
    let staff = optional_integer(node, "staff", 1, 128)?.unwrap_or(1) as u32;
    let grace = child(node, "grace").is_some();
    let chord_flag = child(node, "chord").is_some();
    let chord = chord_flag && cursor.last_event.is_some();
    let duration = if grace {
        Time::from_integer(0)
    } else {
        duration(node, state.divisions)?
    };
    let start = match cursor.last_event {
        Some(index) if chord => measure.events[index].start,
        _ => cursor.position,
    };
    let mut at = location(node, selector, &part.id);
    at.measure = Some(measure.number.clone());
    at.measure_index = Some(measure.index);
    at.staff = Some(staff);
    at.voice = Some(voice.clone());
    at.offset = Some(start);
    if chord_flag && !chord {
        // Some exporters mark the first note of a measure as a chord member.
        state.limit(
            Fact::Rhythm,
            "A chord note with no preceding note is read as a new note",
            at.clone(),
        );
    }
    let rest = child(node, "rest");
    let raw_pitch = child(node, "pitch");
    let unpitched = child(node, "unpitched").is_some();
    let kind = if rest.is_some() {
        EventKind::Rest
    } else if raw_pitch.is_some() {
        EventKind::Notes
    } else if unpitched {
        EventKind::Unpitched
    } else {
        return Err(invalid(node, "note requires pitch, unpitched, or rest"));
    };
    let arpeggiated = node
        .descendants()
        .any(|n| n.is_element() && n.tag_name().name() == "arpeggiate");
    let in_tuplet = child(node, "time-modification").is_some()
        || node
            .descendants()
            .any(|n| n.is_element() && n.tag_name().name() == "tuplet");
    let full_measure_rest = rest.is_some_and(|rest| rest.attribute("measure") == Some("yes"));
    let rhythm_known = if grace || in_tuplet || full_measure_rest {
        true
    } else {
        let known = notated_duration(node)? == Some(duration);
        if !known {
            state.limit(
                Fact::Rhythm,
                "A written note value is absent or differs from its MusicXML duration",
                at.clone(),
            );
        }
        known
    };
    let mut notes = Vec::new();
    if kind == EventKind::Notes {
        let (written, sounding_midi) = pitch(node, &at, state)?;
        let tied = child(node, "tie").is_some()
            || node
                .descendants()
                .any(|n| n.is_element() && n.tag_name().name() == "tied");
        notes.push(Note {
            id: node.attribute("id").map(str::to_owned),
            location: at.clone(),
            written,
            sounding_midi,
            tied,
            detached: children(node, "notations")
                .flat_map(|notations| children(notations, "articulations"))
                .flat_map(|articulations| articulations.children())
                .any(|mark| {
                    mark.is_element()
                        && matches!(
                            mark.tag_name().name(),
                            "tenuto" | "staccato" | "staccatissimo" | "detached-legato"
                        )
                }),
        });
        glissando(node, sounding_midi, &at, part, state)?;
    }
    state.slurs.read(node, &at, part)?;
    let event = Event {
        id: node.attribute("id").map(str::to_owned),
        location: at.clone(),
        staff,
        voice: voice.clone(),
        start,
        duration,
        kind,
        grace,
        in_tuplet,
        full_measure_rest,
        rhythm_known,
        arpeggiated,
        voice_order: None,
        sequence_order: None,
        visible: Some(node.attribute("print-object") != Some("no")),
        notes,
    };
    if chord {
        let index = cursor
            .last_event
            .expect("preceding chord event was checked");
        let previous = &mut measure.events[index];
        if previous.kind == EventKind::Notes
            && event.kind == EventKind::Notes
            && previous.duration == event.duration
            && previous.voice == event.voice
            && previous.grace == event.grace
        {
            previous.arpeggiated |= event.arpeggiated;
            previous.in_tuplet |= event.in_tuplet;
            previous.rhythm_known &= event.rhythm_known;
            previous.notes.extend(event.notes);
        } else {
            state.limit(
                Fact::Rhythm,
                "Chord notes with different durations or voices are not grouped",
                at.clone(),
            );
            state.limit(
                Fact::SoundingPitch,
                "Chord notes with different durations or voices are not analyzed as a stop",
                at,
            );
            measure.events.push(event);
        }
    } else {
        cursor.position = cursor
            .position
            .checked_add(&duration)
            .ok_or_else(|| invalid(node, "musical time exceeds supported precision"))?;
        beam(node, &event, &mut cursor.open_beams, measure, state)?;
        measure.events.push(event);
        cursor.last_event = Some(measure.events.len() - 1);
    }
    Ok(())
}

pub fn parse(
    node: Node<'_, '_>,
    part_index: usize,
    info: &PartInfo,
    concert_score: bool,
) -> Result<(Part, Vec<Limitation>)> {
    let id = node.attribute("id").expect("part id was validated");
    let part_selector = format!("/score-partwise/part[{}]", part_index + 1);
    let part_location = location(node, part_selector.clone(), id);
    let instrument_change = node
        .descendants()
        .any(|n| n.is_element() && n.tag_name().name() == "instrument-change");
    let mut state = State {
        divisions: None,
        meter: None,
        key: None,
        sounding_shift: Some(0),
        transposition: (!instrument_change).then_some(Transposition::NONE),
        unknown_sounding: false,
        unknown_written: concert_score,
        staff_meters: false,
        staff_keys: false,
        glissandi: BTreeMap::new(),
        slurs: slurs::Slurs::default(),
        limitations: Vec::new(),
    };
    if concert_score {
        state.limit(
            Fact::WrittenPitch,
            "Written pitches are not derived from MusicXML concert-score documents",
            part_location.clone(),
        );
    }
    if info.multiple_instruments || instrument_change {
        state.limit(
            Fact::Instrument,
            "Parts containing multiple instruments or instrument changes are not resolved",
            part_location.clone(),
        );
    }
    let mut part = Part {
        id: id.to_owned(),
        name: info.name.clone(),
        instrument: if info.multiple_instruments || instrument_change {
            None
        } else {
            info.instrument.clone()
        },
        transposition: None,
        location: part_location,
        measures: Vec::new(),
        glissandi: Vec::new(),
        ties: Vec::new(),
        slurs: Vec::new(),
        glissando_marks: Vec::new(),
    };
    for (measure_index, raw) in children(node, "measure").enumerate() {
        let number = raw
            .attribute("number")
            .filter(|n| !n.is_empty())
            .ok_or_else(|| invalid(raw, "measure requires a number"))?
            .to_owned();
        let measure_selector = format!("{part_selector}/measure[{}]", measure_index + 1);
        let mut measure = Measure {
            index: measure_index,
            number,
            meter: state.meter.clone(),
            written_key_fifths: if state.unknown_written {
                None
            } else {
                state.key
            },
            key_signatures: Vec::new(),
            events: Vec::new(),
            clefs: Vec::new(),
            beams: Vec::new(),
        };
        let mut cursor = MeasureCursor::new();
        let mut note_index = 0;
        let mut attributes_index = 0;
        for element in raw.children().filter(Node::is_element) {
            match element.tag_name().name() {
                "attributes" => {
                    attributes_index += 1;
                    attributes(
                        element,
                        &format!("{measure_selector}/attributes[{attributes_index}]"),
                        id,
                        &mut measure,
                        cursor.position,
                        &mut state,
                    )?;
                    cursor.last_event = None;
                }
                "backup" | "forward" => {
                    let amount = duration(element, state.divisions)?;
                    cursor.position = if element.tag_name().name() == "backup" {
                        cursor.position.checked_sub(&amount)
                    } else {
                        cursor.position.checked_add(&amount)
                    }
                    .ok_or_else(|| invalid(element, "musical time exceeds supported precision"))?;
                    if cursor.position < Time::from_integer(0) {
                        return Err(invalid(
                            element,
                            "backup moves before the start of the measure",
                        ));
                    }
                    cursor.last_event = None;
                }
                "note" => {
                    note_index += 1;
                    note(
                        element,
                        format!("{measure_selector}/note[{note_index}]"),
                        &mut part,
                        &mut measure,
                        &mut cursor,
                        &mut state,
                    )?;
                }
                _ => {}
            }
        }
        for start in cursor.open_beams.into_values() {
            state.limit(
                Fact::Beams,
                "Cross-measure or unclosed beam groups are not checked",
                start.location,
            );
        }
        if raw.attribute("implicit") == Some("yes") || (measure_index == 0 && measure.number == "0")
        {
            measure.meter = None;
            state.limit(
                Fact::Meter,
                "Pickup or implicit measure beat alignment is not yet resolved",
                location(raw, measure_selector, id),
            );
        }
        part.measures.push(measure);
    }
    state
        .limitations
        .extend(std::mem::take(&mut state.slurs).finish());
    if state.staff_meters {
        state.limit(
            Fact::Meter,
            "Staff-local meters are not evaluated",
            part.location.clone(),
        );
        for measure in &mut part.measures {
            measure.meter = None;
        }
    }
    if state.staff_keys || state.unknown_written {
        if state.staff_keys {
            state.limit(
                Fact::Key,
                "Staff-local key signatures are not evaluated",
                part.location.clone(),
            );
        }
        for measure in &mut part.measures {
            measure.written_key_fifths = None;
            if state.unknown_written {
                for note in measure.events.iter_mut().flat_map(|event| &mut event.notes) {
                    note.written = None;
                }
            }
        }
    }
    if state.unknown_sounding {
        for note in part
            .measures
            .iter_mut()
            .flat_map(|m| &mut m.events)
            .flat_map(|e| &mut e.notes)
        {
            note.sounding_midi = None;
        }
        part.glissandi.clear();
        state.limit(
            Fact::Glissandi,
            "Glissandi cannot be checked with unresolved transpositions",
            part.location.clone(),
        );
    }
    for start in std::mem::take(&mut state.glissandi).into_values() {
        state.limit(
            Fact::Glissandi,
            "A glissando has no matched stop",
            start.location,
        );
    }
    let tied = part
        .measures
        .iter()
        .flat_map(|m| &m.events)
        .flat_map(|e| &e.notes)
        .any(|n| n.tied);
    if tied {
        state.limit(
            Fact::TieEndpoints,
            "MusicXML pairs ties by pitch, so a tie between different pitches cannot be expressed",
            part.location.clone(),
        );
    }
    part.transposition = state.transposition;
    Ok((part, state.limitations))
}
