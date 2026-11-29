use std::collections::BTreeSet;
use std::str::FromStr;

use scorelint_core::model::{
    Event, EventKind, Fact, GlissandoMark, GlissandoStyle, Limitation, Note, SourceLocation,
};
use scorelint_core::pitch::{Pitch, Step};
use scorelint_core::Time;
use serde_json::Value;

use crate::value::{
    add, array, bounded_integer, divide, fraction, invalid, multiply, note_value, object,
    optional_integer, optional_string, quantity, required, staff, string,
};
use crate::Result;

#[derive(Clone, Copy, Default)]
pub struct Transposition {
    pub diatonic: i16,
    pub chromatic: i16,
    pub flip_at: Option<i16>,
}

pub struct Context<'a> {
    pub part: &'a str,
    pub measure: &'a str,
    pub measure_index: usize,
    pub voice: &'a str,
    pub staff: u32,
    pub sequence_order: u32,
    pub transposition: Transposition,
    pub written_adjustment: Option<i16>,
}

impl Context<'_> {
    fn location(
        &self,
        selector: &str,
        start: Time,
        staff: u32,
        id: Option<&str>,
    ) -> SourceLocation {
        let mut location = SourceLocation::new(selector);
        location.part_id = Some(self.part.to_owned());
        location.measure = Some(self.measure.to_owned());
        location.measure_index = Some(self.measure_index);
        location.staff = Some(staff);
        location.voice = Some(self.voice.to_owned());
        location.offset = Some(start);
        location.element_id = id.map(str::to_owned);
        location
    }
}

pub struct PendingGliss {
    pub start_midi: i16,
    pub location: SourceLocation,
    pub target_id: String,
}

pub struct PendingTie {
    pub start_midi: Option<i16>,
    pub start_written: Option<Pitch>,
    pub location: SourceLocation,
    pub target_id: String,
}

pub struct PendingSlur {
    pub location: SourceLocation,
    pub target_id: String,
}

#[derive(Default)]
pub struct Pending {
    pub tie_targets: BTreeSet<String>,
    pub ties: Vec<PendingTie>,
    pub glissandi: Vec<PendingGliss>,
    pub slurs: Vec<PendingSlur>,
    pub glissando_marks: Vec<GlissandoMark>,
    pub limitations: Vec<Limitation>,
}

impl Pending {
    pub fn limit(&mut self, fact: Fact, message: impl Into<String>, location: SourceLocation) {
        self.limitations.push(Limitation {
            fact,
            message: message.into(),
            part_id: location.part_id.clone(),
            location: Some(location),
        });
    }
}

fn note(
    value: &Value,
    path: &str,
    ctx: &Context<'_>,
    start: Time,
    inherited_staff: u32,
    pending: &mut Pending,
) -> Result<Note> {
    object(value, path)?;
    let id = optional_string(value, "id", path)?;
    let note_staff = staff(value, path, inherited_staff)?;
    let location = ctx.location(path, start, note_staff, id);
    let raw_pitch = required(value, "pitch", path)?;
    let pitch_path = format!("{path}/pitch");
    let step = Step::from_str(string(
        required(raw_pitch, "step", &pitch_path)?,
        &format!("{pitch_path}/step"),
    )?)
    .map_err(|message| invalid(&format!("{pitch_path}/step"), message))?;
    let octave = bounded_integer(
        required(raw_pitch, "octave", &pitch_path)?,
        &format!("{pitch_path}/octave"),
        0,
        9,
    )? as i16;
    let alter = optional_integer(raw_pitch, "alter", &pitch_path)?.unwrap_or(0);
    if !(-3..=3).contains(&alter) {
        return Err(invalid(
            &format!("{pitch_path}/alter"),
            "expected an alteration between -3 and 3 semitones",
        ));
    }
    let sounding = Pitch {
        step,
        alter: alter as i16,
        octave,
    };
    let written_delta = match object(value, path)?.get("written") {
        Some(written) => {
            let raw = optional_integer(written, "diatonicDelta", &format!("{path}/written"))?
                .unwrap_or(0);
            if !(-28..=28).contains(&raw) {
                return Err(invalid(
                    &format!("{path}/written/diatonicDelta"),
                    "diatonic delta is outside the supported range",
                ));
            }
            raw as i16
        }
        None => 0,
    };
    let written = ctx.written_adjustment.map(|adjustment| {
        sounding
            .transpose(ctx.transposition.diatonic, ctx.transposition.chromatic)
            .respell(adjustment + written_delta)
    });

    let mut tied = false;
    if let Some(ties) = object(value, path)?.get("ties") {
        for (index, tie) in array(ties, &format!("{path}/ties"))?.iter().enumerate() {
            let tie_path = format!("{path}/ties/{index}");
            object(tie, &tie_path)?;
            tied = true;
            if let Some(target) = optional_string(tie, "target", &tie_path)? {
                pending.tie_targets.insert(target.to_owned());
                pending.ties.push(PendingTie {
                    start_midi: Some(sounding.midi()),
                    start_written: written,
                    location: location.clone(),
                    target_id: target.to_owned(),
                });
            } else if tie.get("lv").and_then(Value::as_bool) != Some(true) {
                pending.limit(
                    Fact::TieEndpoints,
                    "A tie without a target or lv is read as tied to an unknown note",
                    location.clone(),
                );
            }
        }
    }
    if value
        .pointer("/markings/slideIn")
        .or_else(|| value.pointer("/markings/slideOut"))
        .is_some()
    {
        pending.limit(
            Fact::Glissandi,
            "MNX slide-in and slide-out markings do not encode a target pitch",
            location.clone(),
        );
    }
    Ok(Note {
        id: id.map(str::to_owned),
        location,
        written,
        sounding_midi: Some(sounding.midi()),
        tied,
        detached: false,
    })
}

#[allow(clippy::too_many_arguments)]
fn event(
    value: &Value,
    path: &str,
    ctx: &Context<'_>,
    start: Time,
    scale: Time,
    grace: bool,
    in_tuplet: bool,
    pending: &mut Pending,
) -> Result<Event> {
    object(value, path)?;
    let id = optional_string(value, "id", path)?;
    let event_staff = staff(value, path, ctx.staff)?;
    let duration = note_value(
        required(value, "duration", path)?,
        &format!("{path}/duration"),
    )?;
    let duration = if grace {
        Time::from_integer(0)
    } else {
        multiply(duration, scale, path)?
    };
    let location = ctx.location(path, start, event_staff, id);
    let mut notes = Vec::new();
    if let Some(raw_notes) = value.get("notes") {
        for (index, raw_note) in array(raw_notes, &format!("{path}/notes"))?
            .iter()
            .enumerate()
        {
            notes.push(note(
                raw_note,
                &format!("{path}/notes/{index}"),
                ctx,
                start,
                event_staff,
                pending,
            )?);
        }
    }
    let kind = if value.get("rest").is_some() {
        if !notes.is_empty() {
            return Err(invalid(
                path,
                "an event cannot contain both notes and a rest",
            ));
        }
        EventKind::Rest
    } else if !notes.is_empty() {
        EventKind::Notes
    } else if value.get("kitNotes").is_some() {
        EventKind::Unpitched
    } else {
        EventKind::Space
    };
    if let Some(glissandi) = value.pointer("/_x/viritura/glissandos") {
        for (index, gliss) in array(glissandi, &format!("{path}/_x/viritura/glissandos"))?
            .iter()
            .enumerate()
        {
            let gliss_path = format!("{path}/_x/viritura/glissandos/{index}");
            let target = string(
                required(gliss, "target", &gliss_path)?,
                &format!("{gliss_path}/target"),
            )?;
            let portamento = optional_string(gliss, "kind", &gliss_path)? == Some("portamento");
            if !portamento {
                let style = match optional_string(gliss, "style", &gliss_path)? {
                    None | Some("straight") => GlissandoStyle::Straight,
                    Some("wavy") => GlissandoStyle::Wavy,
                    Some(_) => {
                        return Err(invalid(
                            &format!("{gliss_path}/style"),
                            "expected straight or wavy",
                        ))
                    }
                };
                pending.glissando_marks.push(GlissandoMark {
                    style: Some(style),
                    location: ctx.location(&gliss_path, start, event_staff, None),
                });
            }
            if portamento {
                pending.limit(
                    Fact::Glissandi,
                    "Portamento is not evaluated as an ordinary trombone glissando",
                    location.clone(),
                );
            } else if notes.len() != 1 {
                pending.limit(
                    Fact::Glissandi,
                    "Glissandi from chord or unpitched endpoints are not checked",
                    location.clone(),
                );
            } else if let Some(start_midi) = notes[0].sounding_midi {
                pending.glissandi.push(PendingGliss {
                    start_midi,
                    location: location.clone(),
                    target_id: target.to_owned(),
                });
            }
        }
    }
    if let Some(slurs) = value.get("slurs") {
        for (index, slur) in array(slurs, &format!("{path}/slurs"))?.iter().enumerate() {
            let slur_path = format!("{path}/slurs/{index}");
            object(slur, &slur_path)?;
            if slur.get("startNote").is_some() || slur.get("endNote").is_some() {
                pending.limit(
                    Fact::Slurs,
                    "Note-specific MNX slur endpoints are not checked",
                    location.clone(),
                );
                continue;
            }
            let target = string(
                required(slur, "target", &slur_path)?,
                &format!("{slur_path}/target"),
            )?;
            pending.slurs.push(PendingSlur {
                location: location.clone(),
                target_id: target.to_owned(),
            });
        }
    }
    if let Some(markings) = value.get("markings") {
        object(markings, &format!("{path}/markings"))?;
        let mut detached = false;
        for name in ["tenuto", "staccato", "staccatissimo"] {
            if let Some(mark) = markings.get(name) {
                object(mark, &format!("{path}/markings/{name}"))?;
                detached = true;
            }
        }
        for note in &mut notes {
            note.detached = detached;
        }
    }
    let sequence_order = (event_staff == ctx.staff
        && notes
            .iter()
            .all(|note| note.location.staff == Some(ctx.staff)))
    .then_some(ctx.sequence_order);
    Ok(Event {
        id: id.map(str::to_owned),
        location,
        staff: event_staff,
        voice: ctx.voice.to_owned(),
        start,
        duration,
        kind,
        grace,
        in_tuplet,
        full_measure_rest: false,
        rhythm_known: true,
        arpeggiated: false,
        voice_order: None,
        sequence_order,
        visible: None,
        notes,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn content(
    raw: &Value,
    path: &str,
    ctx: &Context<'_>,
    mut position: Time,
    scale: Time,
    grace: bool,
    in_tuplet: bool,
    depth: usize,
    events: &mut Vec<Event>,
    pending: &mut Pending,
) -> Result<Time> {
    if depth > 4 {
        return Err(invalid(
            path,
            "nested sequence depth exceeds the supported limit",
        ));
    }
    for (index, item) in array(raw, path)?.iter().enumerate() {
        let item_path = format!("{path}/{index}");
        let kind = optional_string(item, "type", &item_path)?.unwrap_or("event");
        match kind {
            "event" => {
                let parsed = event(
                    item, &item_path, ctx, position, scale, grace, in_tuplet, pending,
                )?;
                position = add(position, parsed.duration, &item_path)?;
                events.push(parsed);
            }
            "space" => {
                let duration = multiply(
                    fraction(
                        required(item, "duration", &item_path)?,
                        &format!("{item_path}/duration"),
                    )?,
                    scale,
                    &item_path,
                )?;
                let id = optional_string(item, "id", &item_path)?;
                let location = ctx.location(&item_path, position, ctx.staff, id);
                events.push(Event {
                    id: id.map(str::to_owned),
                    location,
                    staff: ctx.staff,
                    voice: ctx.voice.to_owned(),
                    start: position,
                    duration,
                    kind: EventKind::Space,
                    grace,
                    in_tuplet,
                    full_measure_rest: false,
                    rhythm_known: true,
                    arpeggiated: false,
                    voice_order: None,
                    sequence_order: Some(ctx.sequence_order),
                    visible: None,
                    notes: Vec::new(),
                });
                position = add(position, duration, &item_path)?;
            }
            "tuplet" => {
                let inner = quantity(
                    required(item, "inner", &item_path)?,
                    &format!("{item_path}/inner"),
                )?;
                let outer = quantity(
                    required(item, "outer", &item_path)?,
                    &format!("{item_path}/outer"),
                )?;
                let ratio = divide(outer, inner, &item_path)?;
                position = content(
                    required(item, "content", &item_path)?,
                    &format!("{item_path}/content"),
                    ctx,
                    position,
                    multiply(scale, ratio, &item_path)?,
                    grace,
                    true,
                    depth + 1,
                    events,
                    pending,
                )?;
            }
            "grace" => {
                content(
                    required(item, "content", &item_path)?,
                    &format!("{item_path}/content"),
                    ctx,
                    position,
                    scale,
                    true,
                    in_tuplet,
                    depth + 1,
                    events,
                    pending,
                )?;
            }
            "tremolo" => {
                let duration = multiply(
                    quantity(
                        required(item, "outer", &item_path)?,
                        &format!("{item_path}/outer"),
                    )?,
                    scale,
                    &item_path,
                )?;
                let location = ctx.location(&item_path, position, ctx.staff, None);
                for fact in [
                    Fact::Rhythm,
                    Fact::SoundingPitch,
                    Fact::WrittenPitch,
                    Fact::Ties,
                    Fact::TieEndpoints,
                    Fact::Slurs,
                    Fact::Articulations,
                    Fact::GlissandoStyles,
                    Fact::Beams,
                    Fact::Glissandi,
                    Fact::Voices,
                ] {
                    pending.limit(
                        fact,
                        "Multi-note tremolo contents are not checked",
                        location.clone(),
                    );
                }
                events.push(Event {
                    id: None,
                    location,
                    staff: ctx.staff,
                    voice: ctx.voice.to_owned(),
                    start: position,
                    duration,
                    kind: EventKind::Space,
                    grace,
                    in_tuplet,
                    full_measure_rest: false,
                    rhythm_known: false,
                    arpeggiated: false,
                    voice_order: None,
                    sequence_order: Some(ctx.sequence_order),
                    visible: None,
                    notes: Vec::new(),
                });
                position = add(position, duration, &item_path)?;
            }
            other => {
                return Err(invalid(
                    &item_path,
                    format!("unsupported sequence type {other:?}"),
                ))
            }
        }
    }
    Ok(position)
}
