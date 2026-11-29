//! One voice of one measure: the time cursor, tuplets, chords, rests, and notes.

use std::collections::BTreeMap;

use roxmltree::Node;
use scorelint_core::model::{Event, EventKind, Fact, Note, SourceLocation};
use scorelint_core::Time;

use crate::beaming::BeamRun;
use crate::ottava::Ottavas;
use crate::parts::StaffGroup;
use crate::spanners::{Anchor, Spanners};
use crate::spelling::pitch;
use crate::staff::{Scope, StaffMeasure};
use crate::xml::{child, children, invalid, optional_fraction, optional_integer, optional_text};
use crate::{Limits, Result};

const GRACE_TAGS: [&str; 8] = [
    "acciaccatura",
    "appoggiatura",
    "grace4",
    "grace16",
    "grace32",
    "grace8after",
    "grace16after",
    "grace32after",
];

/// Facts a measure repeat hides, since its content is not written out.
const REPEATED_FACTS: [Fact; 10] = [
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
];

/// Staff facts a voice needs while reading notes.
pub(crate) struct Env<'a> {
    pub(crate) group: StaffGroup,
    /// Concert minus written pitch, in semitones, for the current instrument.
    pub(crate) chromatic: i16,
    pub(crate) length: Time,
    pub(crate) ottavas: &'a Ottavas,
}

pub(crate) struct Voice {
    index: usize,
    selector: String,
    pub(crate) position: Time,
    tuplets: Vec<Time>,
    graces: i64,
    beams: BeamRun,
    siblings: BTreeMap<String, usize>,
}

fn note_value(name: &str) -> Option<Time> {
    let denominator = match name {
        "long" => return Some(Time::from_integer(4)),
        "breve" => return Some(Time::from_integer(2)),
        "whole" => 1,
        "half" => 2,
        "quarter" => 4,
        "eighth" => 8,
        "16th" => 16,
        "32nd" => 32,
        "64th" => 64,
        "128th" => 128,
        "256th" => 256,
        "512th" => 512,
        "1024th" => 1024,
        _ => return None,
    };
    Some(Time::new(1, denominator))
}

/// Written duration before tuplet scaling, and whether it fills the measure.
fn written_duration(node: Node<'_, '_>, length: Time) -> Result<(Time, bool)> {
    let kind = optional_text(node, "durationType");
    let rest = node.tag_name().name() == "Rest";
    if kind.as_deref() == Some("measure") || (kind.is_none() && rest) {
        let duration = optional_fraction(node, "duration")?.unwrap_or(length);
        return Ok((duration, true));
    }
    let kind = kind.ok_or_else(|| invalid(node, "chord requires <durationType>"))?;
    let base =
        note_value(&kind).ok_or_else(|| invalid(node, format!("unknown duration {kind:?}")))?;
    let dots = optional_integer(node, "dots", 0, 4)?.unwrap_or(0);
    let dotted = base * (Time::from_integer(2) - Time::new(1, 1 << dots));
    Ok((dotted, false))
}

fn harmonic(note: Node<'_, '_>, chord: Node<'_, '_>) -> bool {
    matches!(
        optional_text(note, "headGroup").as_deref(),
        Some("diamond" | "diamond-old")
    ) || children(chord, "Articulation")
        .any(|a| optional_text(a, "subtype").as_deref() == Some("stringsHarmonic"))
}

impl Voice {
    pub(crate) fn new(index: usize, selector: String) -> Self {
        Self {
            index,
            selector,
            position: Time::from_integer(0),
            tuplets: Vec::new(),
            graces: 0,
            beams: BeamRun::default(),
            siblings: BTreeMap::new(),
        }
    }

    pub(crate) fn index(&self) -> usize {
        self.index
    }

    /// Selector for the next child element with this name.
    pub(crate) fn selector(&mut self, name: &str) -> String {
        let count = self.siblings.entry(name.to_owned()).or_insert(0);
        *count += 1;
        format!("{}/{name}[{count}]", self.selector)
    }

    fn ratio(&self) -> Time {
        self.tuplets.iter().product()
    }

    #[allow(clippy::too_many_arguments)] // reading one element needs the staff scope and every collector
    pub(crate) fn element(
        &mut self,
        node: Node<'_, '_>,
        selector: &str,
        scope: &Scope<'_, '_>,
        env: &Env<'_>,
        out: &mut StaffMeasure,
        spanners: &mut Spanners,
        limits: &mut Limits,
    ) -> Result<()> {
        match node.tag_name().name() {
            "location" => {
                let delta =
                    optional_fraction(node, "fractions")?.unwrap_or_else(|| Time::from_integer(0));
                self.position += delta;
                if self.position < Time::from_integer(0) {
                    return Err(invalid(
                        node,
                        "location moves before the start of the measure",
                    ));
                }
            }
            "Tuplet" => {
                let normal = optional_integer(node, "normalNotes", 1, 1024)?;
                let actual = optional_integer(node, "actualNotes", 1, 1024)?;
                let (Some(normal), Some(actual)) = (normal, actual) else {
                    return Err(invalid(node, "tuplet requires normalNotes and actualNotes"));
                };
                self.tuplets.push(Time::new(normal, actual));
            }
            "endTuplet" => {
                self.tuplets.pop();
            }
            "Chord" | "Rest" => {
                self.chord_rest(node, selector, scope, env, out, spanners, limits)?
            }
            "MeasureRepeat" => {
                let at = scope.location(node, selector, Some(self.index), Some(self.position));
                for fact in REPEATED_FACTS {
                    limits.add(fact, "Measure repeats are not expanded", at.clone());
                }
                self.beams.flush(&mut out.beams);
                self.position += env.length;
            }
            _ => {}
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // see `element`
    fn chord_rest(
        &mut self,
        node: Node<'_, '_>,
        selector: &str,
        scope: &Scope<'_, '_>,
        env: &Env<'_>,
        out: &mut StaffMeasure,
        spanners: &mut Spanners,
        limits: &mut Limits,
    ) -> Result<()> {
        let rest = node.tag_name().name() == "Rest";
        let grace = !rest && GRACE_TAGS.iter().any(|tag| child(node, tag).is_some());
        let (written, full_measure_rest) = written_duration(node, env.length)?;
        let in_tuplet = !self.tuplets.is_empty();
        let duration = match (grace, full_measure_rest) {
            (true, _) => Time::from_integer(0),
            (false, true) => written,
            (false, false) => written * self.ratio(),
        };
        let start = self.position;
        let at = scope.location(node, selector, Some(self.index), Some(start));
        let kind = match (rest, env.group) {
            (true, _) => EventKind::Rest,
            (false, StaffGroup::Percussion) => EventKind::Unpitched,
            (false, _) => EventKind::Notes,
        };
        let grace_index = grace.then(|| {
            self.graces += 1;
            self.graces - 1
        });
        let mut notes = Vec::new();
        if kind == EventKind::Notes {
            let staff_move = optional_integer(node, "staffMove", -8, 8)?.unwrap_or(0);
            for (index, raw) in children(node, "Note").enumerate() {
                let anchor = Anchor {
                    staff: scope.staff.score_staff,
                    voice: self.index as i64,
                    measure: scope.measure as i64,
                    offset: start,
                    grace: grace_index,
                    note: index as i64,
                };
                let mut location = scope.location(
                    raw,
                    &format!("{selector}/Note[{}]", index + 1),
                    Some(self.index),
                    Some(start),
                );
                location.staff = Some((i64::from(scope.staff.local) + staff_move).max(1) as u32);
                notes.push(read_note(
                    raw, node, anchor, location, scope, env, spanners, limits,
                )?);
            }
            if notes.is_empty() {
                return Err(invalid(node, "chord contains no notes"));
            }
        }
        if !rest {
            spanners.event(
                node,
                scope.staff.part_index,
                Anchor {
                    staff: scope.staff.score_staff,
                    voice: self.index as i64,
                    measure: scope.measure as i64,
                    offset: start,
                    grace: grace_index,
                    note: 0,
                },
                &at,
            )?;
        }
        let event = Event {
            id: optional_text(node, "eid"),
            location: at,
            staff: scope.staff.local,
            voice: (self.index + 1).to_string(),
            start,
            duration,
            kind,
            grace,
            in_tuplet,
            full_measure_rest,
            rhythm_known: true,
            arpeggiated: child(node, "Arpeggio").is_some(),
            voice_order: Some(self.index as u32 + 1),
            sequence_order: None,
            visible: Some(optional_text(node, "visible").as_deref() != Some("0")),
            notes,
        };
        if !grace {
            self.graces = 0;
            self.position += duration;
            let beamable = !full_measure_rest && written < Time::new(1, 4);
            let mode = optional_text(node, "BeamMode");
            self.beams
                .step(mode.as_deref(), beamable, &event, &mut out.beams);
        }
        out.events.push(event);
        Ok(())
    }

    pub(crate) fn finish(mut self, out: &mut StaffMeasure) {
        self.beams.flush(&mut out.beams);
    }
}

#[allow(clippy::too_many_arguments)] // see `Voice::element`
fn read_note(
    raw: Node<'_, '_>,
    chord: Node<'_, '_>,
    anchor: Anchor,
    location: SourceLocation,
    scope: &Scope<'_, '_>,
    env: &Env<'_>,
    spanners: &mut Spanners,
    limits: &mut Limits,
) -> Result<Note> {
    let midi = optional_integer(raw, "pitch", 0, 127)?
        .ok_or_else(|| invalid(raw, "note requires <pitch>"))? as i16;
    let tpc = match optional_integer(raw, "tpc2", -9, 40)? {
        Some(tpc) => Some(tpc),
        None => optional_integer(raw, "tpc", -9, 40)?,
    };
    let written = tpc.and_then(|tpc| pitch(tpc, midi - env.chromatic));
    if written.is_none() {
        limits.add(
            Fact::WrittenPitch,
            "Some written spellings have no valid MuseScore pitch class",
            location.clone(),
        );
    }
    let shifted = midi
        + env
            .ottavas
            .shift(anchor.staff, anchor.measure, anchor.offset);
    let tuning = optional_text(raw, "tuning")
        .and_then(|text| text.parse::<f64>().ok())
        .unwrap_or(0.0);
    let sounding_midi = if tuning != 0.0 {
        limits.add(
            Fact::SoundingPitch,
            "Microtonal tunings are not checked",
            location.clone(),
        );
        None
    } else if harmonic(raw, chord) {
        limits.add(
            Fact::SoundingPitch,
            "String harmonics are not resolved to sounding pitch",
            location.clone(),
        );
        None
    } else {
        Some(shifted)
    };
    let tied = spanners.note(
        raw,
        scope.staff.part_index,
        &anchor,
        shifted,
        (sounding_midi, written),
        &location,
    )?;
    Ok(Note {
        id: optional_text(raw, "eid"),
        location,
        written,
        sounding_midi,
        tied,
        detached: children(chord, "Articulation").any(|mark| {
            optional_text(mark, "subtype").is_some_and(|name| {
                ["articTenuto", "articStaccato", "articStaccatissimo"]
                    .iter()
                    .any(|prefix| name.starts_with(prefix))
            })
        }),
    })
}
