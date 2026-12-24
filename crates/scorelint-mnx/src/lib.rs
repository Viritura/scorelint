//! Read a subset of MNX into Scorelint's format-independent model, and apply
//! supported semantic edits back to MNX text.

pub mod fix;
pub mod propose;
mod sequence;
mod slurs;
mod value;

use std::collections::{BTreeMap, BTreeSet};

use scorelint_core::instrument::infer_instrument;
use scorelint_core::model::{
    BeamGroup, ClefChange, Event, EventKind, Fact, Glissando, Instrument, InstrumentSource,
    Limitation, Measure, Meter, Part, Score, SourceLocation, Tie,
};
use scorelint_core::Time;
use serde_json::Value;
use thiserror::Error;

pub(crate) use sequence::Pending;
use sequence::{Context, Transposition};
use value::{
    array, bounded_integer, fraction, invalid, object, optional_integer, optional_string, required,
    staff, string,
};

#[derive(Debug, Error)]
pub enum MnxError {
    #[error("invalid MNX JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid or unsupported MNX at {pointer}: {message}")]
    Invalid { pointer: String, message: String },
}

type Result<T> = std::result::Result<T, MnxError>;

#[derive(Clone)]
struct GlobalMeasure {
    number: String,
    meter: Option<Meter>,
    meter_reason: Option<&'static str>,
    key: Option<i16>,
}

fn meter(value: &Value, path: &str) -> Result<Meter> {
    let count = bounded_integer(
        required(value, "count", path)?,
        &format!("{path}/count"),
        1,
        128,
    )?;
    let unit = bounded_integer(
        required(value, "unit", path)?,
        &format!("{path}/unit"),
        1,
        4096,
    )?;
    let mut groups = Vec::new();
    if let Some(raw) = value.pointer("/_x/viritura/beatStructure") {
        let group_path = format!("{path}/_x/viritura/beatStructure");
        for item in array(raw, &group_path)? {
            groups.push(bounded_integer(item, &group_path, 1, 128)? as u32);
        }
        if groups.iter().sum::<u32>() != count as u32 {
            return Err(invalid(
                &group_path,
                "beat groups must sum to the meter count",
            ));
        }
    }
    Ok(Meter {
        count: count as u32,
        unit: unit as u32,
        groups,
    })
}

fn globals(root: &Value) -> Result<Vec<GlobalMeasure>> {
    let global = required(root, "global", "")?;
    let measures = required(global, "measures", "/global")?;
    let mut current_meter = None;
    let mut current_meter_reason = None;
    let mut current_key = None;
    let mut previous_number = 0_i64;
    let mut result = Vec::new();
    for (index, measure) in array(measures, "/global/measures")?.iter().enumerate() {
        let path = format!("/global/measures/{index}");
        object(measure, &path)?;
        if let Some(time) = measure.get("time") {
            if optional_string(time, "display", &format!("{path}/time"))? == Some("senzaMisura") {
                current_meter = None;
                current_meter_reason = Some("Open-meter measures have no fixed beat grouping");
            } else {
                current_meter = Some(meter(time, &format!("{path}/time"))?);
                current_meter_reason = None;
            }
        }
        if let Some(key) = measure.get("key") {
            current_key = Some(bounded_integer(
                required(key, "fifths", &format!("{path}/key"))?,
                &format!("{path}/key/fifths"),
                -28,
                28,
            )? as i16);
        }
        let number = match optional_integer(measure, "number", &path)? {
            Some(number) => number,
            None => previous_number
                .checked_add(1)
                .ok_or_else(|| invalid(&path, "measure number is too large"))?,
        };
        previous_number = number;
        let open_meter = match measure.pointer("/_x/viritura/senzaMisura") {
            Some(Value::Bool(true)) => true,
            Some(_) => {
                return Err(invalid(
                    &format!("{path}/_x/viritura/senzaMisura"),
                    "expected true",
                ))
            }
            None => false,
        };
        let meter_reason = if open_meter {
            Some("Open-meter measures have no fixed beat grouping")
        } else if index == 0 && number == 0 {
            Some("Pickup beat alignment is not yet resolved from the written duration")
        } else {
            current_meter_reason
        };
        result.push(GlobalMeasure {
            number: number.to_string(),
            meter: if meter_reason.is_some() {
                None
            } else {
                current_meter.clone()
            },
            meter_reason,
            key: current_key,
        });
    }
    Ok(result)
}

fn transposition(part: &Value, path: &str) -> Result<Transposition> {
    let Some(value) = part.get("transposition") else {
        return Ok(Transposition::default());
    };
    let path = format!("{path}/transposition");
    let interval = required(value, "interval", &path)?;
    let interval_path = format!("{path}/interval");
    let diatonic = bounded_integer(
        required(interval, "staffDistance", &interval_path)?,
        &format!("{interval_path}/staffDistance"),
        -28,
        28,
    )? as i16;
    let chromatic = bounded_integer(
        required(interval, "halfSteps", &interval_path)?,
        &format!("{interval_path}/halfSteps"),
        -48,
        48,
    )? as i16;
    let flip_at = optional_integer(value, "keyFifthsFlipAt", &path)?
        .map(|n| {
            i16::try_from(n)
                .map_err(|_| invalid(&format!("{path}/keyFifthsFlipAt"), "value is too large"))
        })
        .transpose()?;
    Ok(Transposition {
        diatonic,
        chromatic,
        flip_at,
    })
}

fn written_key(key: Option<i16>, transposition: Transposition) -> (Option<i16>, Option<i16>) {
    let Some(key) = key else {
        return (None, transposition.flip_at.is_none().then_some(0));
    };
    let mut fifths = key + 7 * transposition.chromatic - 12 * transposition.diatonic;
    let mut adjustment = 0;
    if let Some(flip) = transposition.flip_at {
        if flip >= 0 && fifths >= flip {
            fifths -= 12;
            adjustment = 1;
        } else if flip < 0 && fifths <= flip {
            fifths += 12;
            adjustment = -1;
        }
    }
    (Some(fifths), Some(adjustment))
}

/// MNX section templates such as "Violins" share the generic `strings.group`
/// sound, which names no instrument, so the part name is the better signal.
fn specific(id: &str) -> Option<&str> {
    (id != "strings.group").then_some(id)
}

fn instrument(part: &Value, path: &str) -> Result<Option<Instrument>> {
    let explicit = |id: &str| {
        specific(id).map(|id| Instrument {
            sound_id: id.to_owned(),
            source: InstrumentSource::Explicit,
        })
    };
    let inferred = || -> Result<Option<Instrument>> {
        Ok(optional_string(part, "name", path)?.and_then(infer_instrument))
    };
    let extension = part.pointer("/_x/viritura");
    if let Some(extension) = extension {
        let extension_path = format!("{path}/_x/viritura");
        if let Some(id) = optional_string(extension, "instrumentId", &extension_path)? {
            return explicit(id).map_or_else(inferred, |found| Ok(Some(found)));
        }
        if let Some(initial) = optional_string(extension, "initialInstrument", &extension_path)? {
            let instruments = required(extension, "instruments", &extension_path)?;
            let definitions = object(instruments, &format!("{extension_path}/instruments"))?;
            let definition = definitions.get(initial).ok_or_else(|| {
                invalid(
                    &extension_path,
                    "initialInstrument has no instrument definition",
                )
            })?;
            let id = string(
                required(definition, "instrumentId", &extension_path)?,
                &format!("{extension_path}/instruments/{initial}/instrumentId"),
            )?;
            return explicit(id).map_or_else(inferred, |found| Ok(Some(found)));
        }
    }
    inferred()
}

fn part_location(path: &str, part_id: &str, source_id: Option<&str>) -> SourceLocation {
    let mut location = SourceLocation::new(path);
    location.part_id = Some(part_id.to_owned());
    location.element_id = source_id.map(str::to_owned);
    location
}

fn location(
    path: &str,
    part_id: &str,
    measure: &GlobalMeasure,
    index: usize,
    staff: u32,
    start: Time,
    id: Option<&str>,
) -> SourceLocation {
    let mut location = part_location(path, part_id, id);
    location.measure = Some(measure.number.clone());
    location.measure_index = Some(index);
    location.staff = Some(staff);
    location.offset = Some(start);
    location
}

struct PendingBeam {
    measure_index: usize,
    ids: Vec<String>,
    location: SourceLocation,
}

fn clefs(
    raw: &Value,
    path: &str,
    part: &str,
    global: &GlobalMeasure,
    measure_index: usize,
    pending: &mut Pending,
) -> Result<Vec<ClefChange>> {
    let mut result = Vec::new();
    let Some(raw_clefs) = raw.get("clefs") else {
        return Ok(result);
    };
    for (index, positioned) in array(raw_clefs, &format!("{path}/clefs"))?
        .iter()
        .enumerate()
    {
        let at = format!("{path}/clefs/{index}");
        let clef = required(positioned, "clef", &at)?;
        let clef_path = format!("{at}/clef");
        let sign = string(
            required(clef, "sign", &clef_path)?,
            &format!("{clef_path}/sign"),
        )?;
        let position = bounded_integer(
            required(clef, "staffPosition", &clef_path)?,
            &format!("{clef_path}/staffPosition"),
            -32,
            32,
        )? as i32;
        let octave = match clef.get("octave") {
            Some(raw) => bounded_integer(raw, &format!("{clef_path}/octave"), -3, 3)? as i8,
            None => 0,
        };
        let staff = staff(positioned, &at, 1)?;
        let start = match positioned.get("position") {
            Some(pos) => fraction(
                required(pos, "fraction", &format!("{at}/position"))?,
                &format!("{at}/position/fraction"),
            )?,
            None => Time::from_integer(0),
        };
        let id = optional_string(positioned, "id", &at)?;
        let location = location(&at, part, global, measure_index, staff, start, id);
        if positioned.pointer("/position/graceIndex").is_some() {
            pending.limit(
                Fact::Clef,
                "Clef changes positioned within grace notes are not checked",
                location,
            );
            continue;
        }
        result.push(ClefChange {
            sign: sign.to_owned(),
            staff_position: position,
            octave,
            staff,
            start,
            location,
        });
    }
    Ok(result)
}

fn beams(
    raw: &Value,
    path: &str,
    part: &str,
    global: &GlobalMeasure,
    measure_index: usize,
) -> Result<Vec<PendingBeam>> {
    let mut result = Vec::new();
    let Some(raw_beams) = raw.get("beams") else {
        return Ok(result);
    };
    for (index, beam) in array(raw_beams, &format!("{path}/beams"))?
        .iter()
        .enumerate()
    {
        let at = format!("{path}/beams/{index}");
        let ids = array(required(beam, "events", &at)?, &format!("{at}/events"))?
            .iter()
            .map(|item| string(item, &format!("{at}/events")).map(str::to_owned))
            .collect::<Result<Vec<_>>>()?;
        result.push(PendingBeam {
            measure_index,
            ids,
            location: location(
                &at,
                part,
                global,
                measure_index,
                1,
                Time::from_integer(0),
                None,
            ),
        });
    }
    Ok(result)
}

#[derive(Clone)]
struct EventSummary {
    measure: usize,
    staff: u32,
    voice: String,
    start: Time,
    in_tuplet: bool,
    grace: bool,
    notes: Vec<(Option<i16>, SourceLocation)>,
}

fn resolve(part: &mut Part, pending: &mut Pending, beams: Vec<PendingBeam>) -> Result<()> {
    let mut events = BTreeMap::new();
    let mut note_ids = BTreeSet::new();
    for measure in &part.measures {
        for event in &measure.events {
            if let Some(id) = &event.id {
                let summary = EventSummary {
                    measure: measure.index,
                    staff: event.staff,
                    voice: event.voice.clone(),
                    start: event.start,
                    in_tuplet: event.in_tuplet,
                    grace: event.grace,
                    notes: event
                        .notes
                        .iter()
                        .map(|note| (note.sounding_midi, note.location.clone()))
                        .collect(),
                };
                if events.insert(id.clone(), summary).is_some() {
                    return Err(invalid(
                        &event.location.selector,
                        format!("duplicate event ID {id:?}"),
                    ));
                }
            }
            for note in &event.notes {
                if let Some(id) = &note.id {
                    if !note_ids.insert(id.clone()) {
                        return Err(invalid(
                            &note.location.selector,
                            format!("duplicate note ID {id:?}"),
                        ));
                    }
                }
            }
        }
    }
    for target in &pending.tie_targets {
        if !note_ids.contains(target) {
            pending.limitations.push(Limitation {
                fact: Fact::Ties,
                message: format!("Tie target {target:?} was not found in part {}", part.id),
                part_id: Some(part.id.clone()),
                location: Some(part.location.clone()),
            });
        }
    }
    for measure in &mut part.measures {
        for note in measure.events.iter_mut().flat_map(|event| &mut event.notes) {
            if note
                .id
                .as_ref()
                .is_some_and(|id| pending.tie_targets.contains(id))
            {
                note.tied = true;
            }
        }
    }
    let notes: BTreeMap<_, _> = part
        .measures
        .iter()
        .flat_map(|measure| &measure.events)
        .flat_map(|event| &event.notes)
        .filter_map(|note| {
            let id = note.id.clone()?;
            Some((
                id,
                (note.sounding_midi, note.written, note.location.clone()),
            ))
        })
        .collect();
    for tie in std::mem::take(&mut pending.ties) {
        // Missing targets were reported above.
        if let Some((end_midi, end_written, target)) = notes.get(&tie.target_id) {
            part.ties.push(Tie {
                ordinary: tie.ordinary,
                start_midi: tie.start_midi,
                end_midi: *end_midi,
                start_written: tie.start_written,
                end_written: *end_written,
                location: tie.location,
                target: target.clone(),
            });
        }
    }
    for gliss in std::mem::take(&mut pending.glissandi) {
        let Some(target) = events.get(&gliss.target_id) else {
            pending.limit(
                Fact::Glissandi,
                format!("Glissando target {:?} was not found", gliss.target_id),
                gliss.location,
            );
            continue;
        };
        if let [(Some(end_midi), target_location)] = target.notes.as_slice() {
            part.glissandi.push(Glissando {
                start_midi: gliss.start_midi,
                end_midi: *end_midi,
                location: gliss.location,
                target: target_location.clone(),
            });
        } else {
            pending.limit(
                Fact::Glissandi,
                "Glissandi to chord or unpitched endpoints are not checked",
                gliss.location,
            );
        }
    }
    for beam in beams {
        let members: Option<Vec<_>> = beam.ids.iter().map(|id| events.get(id)).collect();
        let Some(members) = members else {
            pending.limit(
                Fact::Beams,
                "A beam references an unresolved event",
                beam.location,
            );
            continue;
        };
        if members.len() < 2 {
            continue;
        }
        let first = members[0];
        if members.iter().any(|member| {
            member.measure != beam.measure_index
                || member.staff != first.staff
                || member.voice != first.voice
                || member.grace
        }) {
            pending.limit(
                Fact::Beams,
                "Cross-measure, cross-staff, cross-voice, and grace beams are not checked",
                beam.location,
            );
            continue;
        }
        let mut beam_location = beam.location;
        beam_location.staff = Some(first.staff);
        beam_location.voice = Some(first.voice.clone());
        beam_location.offset = Some(first.start);
        part.measures[beam.measure_index].beams.push(BeamGroup {
            staff: first.staff,
            voice: first.voice.clone(),
            starts: members.iter().map(|event| event.start).collect(),
            in_tuplet: members.iter().any(|event| event.in_tuplet),
            location: beam_location,
        });
    }
    Ok(())
}

/// What reading one measure needs to know about its part.
struct PartContext {
    path: String,
    id: String,
    location: SourceLocation,
    transposition: Transposition,
    changes_instrument: bool,
    local_meter: bool,
}

fn changes_instrument(measure: &Value) -> bool {
    measure.pointer("/_x/viritura/instrumentChanges").is_some()
}

fn local_meter(measure: &Value) -> bool {
    measure.pointer("/_x/viritura/staffMeters").is_some()
}

fn part_context<'a>(
    raw: &'a Value,
    index: usize,
    globals: &[GlobalMeasure],
) -> Result<(PartContext, &'a [Value])> {
    let path = format!("/parts/{index}");
    object(raw, &path)?;
    let source_id = optional_string(raw, "id", &path)?;
    let part_id = source_id
        .map(str::to_owned)
        .unwrap_or_else(|| format!("part-{}", index + 1));
    let part_location = part_location(&path, &part_id, source_id);
    let raw_measures = array(
        required(raw, "measures", &path)?,
        &format!("{path}/measures"),
    )?;
    if raw_measures.len() != globals.len() {
        return Err(invalid(
            &format!("{path}/measures"),
            "part and global measure counts differ",
        ));
    }
    let transposition = transposition(raw, &path)?;
    Ok((
        PartContext {
            path,
            id: part_id,
            location: part_location,
            transposition,
            changes_instrument: raw_measures.iter().any(changes_instrument),
            local_meter: raw_measures.iter().any(local_meter),
        },
        raw_measures,
    ))
}

fn parse_part(
    raw: &Value,
    index: usize,
    globals: &[GlobalMeasure],
) -> Result<(Part, Vec<Limitation>)> {
    let (context, raw_measures) = part_context(raw, index, globals)?;
    let path = &context.path;
    let part_id = &context.id;
    let part_location = context.location.clone();
    let changes_instrument = context.changes_instrument;
    let local_meter = context.local_meter;
    let transposition = context.transposition;
    let mut pending = Pending::default();
    if changes_instrument {
        for fact in [Fact::Instrument, Fact::WrittenPitch] {
            pending.limit(
                fact,
                "Mid-part instrument or transposition changes are not evaluated",
                part_location.clone(),
            );
        }
    }
    if local_meter {
        pending.limit(
            Fact::Meter,
            "Staff-local meters are not evaluated",
            part_location.clone(),
        );
    }
    let mut part = Part {
        id: part_id.clone(),
        name: optional_string(raw, "name", path)?.map(str::to_owned),
        instrument: if changes_instrument {
            None
        } else {
            instrument(raw, path)?
        },
        transposition: (!changes_instrument).then_some(scorelint_core::model::Transposition {
            diatonic: -transposition.diatonic,
            chromatic: -transposition.chromatic,
        }),
        location: part_location,
        measures: Vec::new(),
        glissandi: Vec::new(),
        ties: Vec::new(),
        slurs: Some(Vec::new()),
        shares_staff: false,
    };
    let mut pending_beams = Vec::new();
    for (measure_index, (raw_measure, global)) in raw_measures.iter().zip(globals).enumerate() {
        let (measure, beams) =
            parse_measure(raw_measure, measure_index, global, &context, &mut pending)?;
        pending_beams.extend(beams);
        part.measures.push(measure);
    }
    resolve(&mut part, &mut pending, pending_beams)?;
    slurs::resolve(&mut part, &mut pending);
    Ok((part, pending.limitations))
}

fn parse_measure(
    raw_measure: &Value,
    measure_index: usize,
    global: &GlobalMeasure,
    context: &PartContext,
    pending: &mut Pending,
) -> Result<(Measure, Vec<PendingBeam>)> {
    let path = &context.path;
    let part_id = &context.id;
    let changes_instrument = context.changes_instrument;
    let local_meter = context.local_meter;
    let transposition = context.transposition;
    let measure_path = format!("{path}/measures/{measure_index}");
    object(raw_measure, &measure_path)?;
    if let Some(reason) = global.meter_reason {
        pending.limit(
            Fact::Meter,
            reason,
            location(
                &measure_path,
                part_id,
                global,
                measure_index,
                1,
                Time::from_integer(0),
                None,
            ),
        );
    }
    let (key, mut written_adjustment) = written_key(global.key, transposition);
    if changes_instrument {
        written_adjustment = None;
    }
    if written_adjustment.is_none() && !changes_instrument {
        pending.limit(
            Fact::WrittenPitch,
            "Written pitch depends on a key-signature flip, but the key is unspecified",
            location(
                &measure_path,
                part_id,
                global,
                measure_index,
                1,
                Time::from_integer(0),
                None,
            ),
        );
    }
    if raw_measure.get("measureRepeat").is_some() {
        let at = location(
            &format!("{measure_path}/measureRepeat"),
            part_id,
            global,
            measure_index,
            1,
            Time::from_integer(0),
            None,
        );
        for fact in [
            Fact::Rhythm,
            Fact::SoundingPitch,
            Fact::WrittenPitch,
            Fact::Ties,
            Fact::TieEndpoints,
            Fact::Beams,
            Fact::Glissandi,
            Fact::Voices,
        ] {
            pending.limit(
                fact,
                "Measure repeats are not expanded for analysis",
                at.clone(),
            );
        }
    }
    let mut measure_location = SourceLocation::new(&measure_path);
    measure_location.part_id = Some(part_id.clone());
    measure_location.measure = Some(global.number.clone());
    measure_location.measure_index = Some(measure_index);
    let mut measure = Measure {
        index: measure_index,
        number: global.number.clone(),
        location: Some(measure_location),
        meter: if local_meter {
            None
        } else {
            global.meter.clone()
        },
        written_key_fifths: if changes_instrument { None } else { key },
        key_signatures: Vec::new(),
        events: Vec::new(),
        clefs: clefs(
            raw_measure,
            &measure_path,
            part_id,
            global,
            measure_index,
            pending,
        )?,
        beams: Vec::new(),
    };
    let measure_beams = beams(raw_measure, &measure_path, part_id, global, measure_index)?;
    if let Some(sequences) = raw_measure.get("sequences") {
        let mut staff_sequence_counts = BTreeMap::<u32, u32>::new();
        for (sequence_index, raw_sequence) in
            array(sequences, &format!("{measure_path}/sequences"))?
                .iter()
                .enumerate()
        {
            let seq_path = format!("{measure_path}/sequences/{sequence_index}");
            let staff = staff(raw_sequence, &seq_path, 1)?;
            let sequence_order = staff_sequence_counts.entry(staff).or_default();
            *sequence_order += 1;
            let default_voice = format!("sequence-{}", sequence_index + 1);
            let voice =
                optional_string(raw_sequence, "voice", &seq_path)?.unwrap_or(&default_voice);
            let ctx = Context {
                part: part_id,
                measure: &global.number,
                measure_index,
                voice,
                staff,
                sequence_order: *sequence_order,
                transposition,
                written_adjustment,
            };
            let raw_content = required(raw_sequence, "content", &seq_path)?;
            if raw_sequence.get("fullMeasure").is_some() {
                if !array(raw_content, &format!("{seq_path}/content"))?.is_empty() {
                    return Err(invalid(
                        &seq_path,
                        "a full-measure rest must have empty content",
                    ));
                }
                let mut loc = location(
                    &seq_path,
                    part_id,
                    global,
                    measure_index,
                    staff,
                    Time::from_integer(0),
                    None,
                );
                loc.voice = Some(voice.to_owned());
                measure.events.push(Event {
                    id: None,
                    location: loc,
                    staff,
                    voice: voice.to_owned(),
                    start: Time::from_integer(0),
                    duration: global
                        .meter
                        .as_ref()
                        .map_or_else(|| Time::from_integer(0), Meter::length),
                    kind: EventKind::Rest,
                    grace: false,
                    in_tuplet: false,
                    full_measure_rest: true,
                    rhythm_known: true,
                    arpeggiated: false,
                    voice_order: None,
                    sequence_order: Some(ctx.sequence_order),
                    visible: None,
                    notes: Vec::new(),
                });
            } else {
                sequence::content(
                    raw_content,
                    &format!("{seq_path}/content"),
                    &ctx,
                    Time::from_integer(0),
                    Time::from_integer(1),
                    false,
                    false,
                    0,
                    &mut measure.events,
                    pending,
                )?;
            }
        }
    }
    if let Some(arpeggios) = raw_measure.get("arpeggios") {
        for (index, arpeggio) in array(arpeggios, &format!("{measure_path}/arpeggios"))?
            .iter()
            .enumerate()
        {
            let at = format!("{measure_path}/arpeggios/{index}/position");
            let position = required(
                arpeggio,
                "position",
                &format!("{measure_path}/arpeggios/{index}"),
            )?;
            let start = fraction(
                required(position, "fraction", &at)?,
                &format!("{at}/fraction"),
            )?;
            for event in &mut measure.events {
                if event.start == start {
                    event.arpeggiated = true;
                }
            }
        }
    }
    Ok((measure, measure_beams))
}

/// Re-reads single measures of a document `parse` accepts, so an edit to one
/// measure can be checked without reading the whole document again.
pub(crate) struct MeasureReader {
    globals: Vec<GlobalMeasure>,
    parts: Vec<PartContext>,
}

impl MeasureReader {
    pub(crate) fn new(root: &Value) -> Result<Self> {
        let globals = globals(root)?;
        let parts = array(required(root, "parts", "")?, "/parts")?
            .iter()
            .enumerate()
            .map(|(index, raw)| part_context(raw, index, &globals).map(|(context, _)| context))
            .collect::<Result<_>>()?;
        Ok(Self { globals, parts })
    }

    /// Read `raw` in place of `old`, measure `measure` of part `part`, with
    /// what it adds to the part's pending ties, slurs, and limitations. Beams
    /// are not resolved, and IDs are not compared with the rest of the part.
    /// `None` when the replacement would change how the rest of the part
    /// reads, or the measure does not exist.
    pub(crate) fn measure(
        &self,
        part: usize,
        measure: usize,
        old: &Value,
        raw: &Value,
    ) -> Option<Result<(Measure, Pending)>> {
        if changes_instrument(raw) != changes_instrument(old)
            || local_meter(raw) != local_meter(old)
        {
            return None;
        }
        let context = self.parts.get(part)?;
        let global = self.globals.get(measure)?;
        let mut pending = Pending::default();
        Some(
            parse_measure(raw, measure, global, context, &mut pending)
                .map(|(measure, _)| (measure, pending)),
        )
    }
}

/// IDs of parts that some layout draws on a staff with another part. Layouts
/// only affect presentation here, so malformed entries are ignored.
fn shared_staff_parts(root: &Value) -> BTreeSet<&str> {
    fn visit<'a>(node: &'a Value, shared: &mut BTreeSet<&'a str>) {
        match node {
            Value::Array(items) => items.iter().for_each(|item| visit(item, shared)),
            Value::Object(map) => {
                if map.get("type").and_then(Value::as_str) == Some("staff") {
                    let parts: BTreeSet<&str> = map
                        .get("sources")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|source| source.get("part").and_then(Value::as_str))
                        .collect();
                    if parts.len() > 1 {
                        shared.extend(parts);
                    }
                }
                if let Some(content) = map.get("content") {
                    visit(content, shared);
                }
            }
            _ => {}
        }
    }
    let mut shared = BTreeSet::new();
    if let Some(layouts) = root.get("layouts") {
        for layout in layouts.as_array().into_iter().flatten() {
            if let Some(content) = layout.get("content") {
                visit(content, &mut shared);
            }
        }
    }
    shared
}

/// Parse the MNX version 1 subset. Unsupported constructs are reported as limitations.
pub fn parse(input: &str) -> Result<Score> {
    let root: Value = serde_json::from_str(input)?;
    let header = required(&root, "mnx", "")?;
    let version = bounded_integer(
        required(header, "version", "/mnx")?,
        "/mnx/version",
        1,
        i64::from(i32::MAX),
    )?;
    let globals = globals(&root)?;
    let raw_parts = array(required(&root, "parts", "")?, "/parts")?;
    let mut parts = Vec::new();
    let mut limitations = Vec::new();
    if version != 1 {
        for fact in [
            Fact::Instrument,
            Fact::SoundingPitch,
            Fact::WrittenPitch,
            Fact::Key,
            Fact::Meter,
            Fact::Rhythm,
            Fact::Ties,
            Fact::TieEndpoints,
            Fact::Clef,
            Fact::Beams,
            Fact::Glissandi,
            Fact::Voices,
        ] {
            limitations.push(Limitation {
                fact,
                message: format!(
                    "MNX version {version} is interpreted using the version 1 subset and may contain unsupported semantics"
                ),
                part_id: None,
                location: Some(SourceLocation::new("/mnx/version")),
            });
        }
    }
    let shared = shared_staff_parts(&root);
    let mut ids = BTreeSet::new();
    for (index, raw) in raw_parts.iter().enumerate() {
        let (mut part, part_limits) = parse_part(raw, index, &globals)?;
        part.shares_staff = shared.contains(part.id.as_str());
        if !ids.insert(part.id.clone()) {
            return Err(invalid(
                &part.location.selector,
                format!("duplicate part ID {:?}", part.id),
            ));
        }
        parts.push(part);
        limitations.extend(part_limits);
    }
    Ok(Score {
        source_format: "mnx".to_owned(),
        source_sha256: Some(scorelint_core::model::source_sha256(input)),
        parts,
        limitations,
    })
}
