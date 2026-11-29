//! One instrument's music in a flow, as a Scorelint part.

use std::collections::{BTreeMap, HashMap};

use num_traits::Zero;
use scorelint_core::model::{
    ClefChange, Event, EventKind, Fact, Measure, Note, Part, SourceLocation, Time,
};

use crate::bars::Grid;
use crate::clefs;
use crate::players::InstrumentInfo;
use crate::spelling::{self, Interval};
use crate::streams::{Placed, Stream};
use crate::value::{self, Quarters};
use crate::Limits;

pub(crate) struct Stave<'a, 't> {
    pub(crate) staff: u32,
    pub(crate) stream: &'a Stream<'t>,
}

pub(crate) struct Voice<'a, 't> {
    pub(crate) id: &'t str,
    pub(crate) staff: u32,
    pub(crate) stream: &'a Stream<'t>,
}

pub(crate) struct PartInput<'a, 't> {
    pub(crate) flow_index: usize,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) instrument_id: &'t str,
    pub(crate) info: &'a InstrumentInfo,
    pub(crate) grid: &'a Grid,
    pub(crate) prefer_fewer_accidentals: bool,
    pub(crate) staves: Vec<Stave<'a, 't>>,
    pub(crate) voices: Vec<Voice<'a, 't>>,
    /// Staff number of each of the instrument's `staveID`s, for cross-staff notes.
    pub(crate) stave_ids: HashMap<&'t str, u32>,
}

/// A note that a glissando may start or end on.
pub(crate) struct NoteRef {
    pub(crate) part: usize,
    pub(crate) location: SourceLocation,
    pub(crate) midi: i16,
}

/// Glissando endpoints as (eventID, blockInstanceID) pairs.
pub(crate) struct GlissandoRef {
    pub(crate) from: (i64, i64),
    pub(crate) to: (i64, i64),
    pub(crate) location: SourceLocation,
}

pub(crate) struct Built {
    pub(crate) part: Part,
    pub(crate) notes: HashMap<(i64, i64), NoteRef>,
    pub(crate) glissandi: Vec<GlissandoRef>,
}

fn whole(quarters: Quarters) -> Time {
    quarters / 4
}

/// A sounding note or explicit rest before chords are grouped.
struct Sound<'t> {
    event: Placed<'t>,
    grace: bool,
    secondary: Quarters,
    staff: u32,
    midi: Option<i16>,
}

type ChordKey = (Quarters, Quarters, bool, u32, Quarters, bool);

struct Builder<'a, 'b, 't> {
    input: &'a PartInput<'b, 't>,
    part_index: usize,
    measures: Vec<Measure>,
    notes: HashMap<(i64, i64), NoteRef>,
    limits: &'a mut Limits,
    /// Diatonic respelling of each bar's written notes, from its written key.
    respell: Vec<i16>,
}

impl Builder<'_, '_, '_> {
    fn location(
        &self,
        event_id: &str,
        bar: usize,
        staff: u32,
        voice: Option<&str>,
        offset: Time,
    ) -> SourceLocation {
        let mut location = SourceLocation::new(format!(
            "/flows/{}/events/{event_id}",
            self.input.flow_index
        ));
        location.part_id = Some(self.input.id.clone());
        location.measure = Some(self.measures[bar].number.clone());
        location.measure_index = Some(bar);
        location.staff = Some(staff);
        location.voice = voice.map(str::to_owned);
        location.offset = Some(offset);
        location.element_id = Some(event_id.to_owned());
        location
    }

    fn part_location(&self) -> SourceLocation {
        let mut location = SourceLocation::new(format!(
            "/flows/{}/instruments/{}",
            self.input.flow_index, self.input.instrument_id
        ));
        location.part_id = Some(self.input.id.clone());
        location
    }

    fn written(
        &mut self,
        event: Placed<'_>,
        midi: i16,
        bar: usize,
    ) -> Option<scorelint_core::pitch::Pitch> {
        let info = self.input.info;
        if info.unrecognized_transposition.is_some() {
            return None;
        }
        let mut global = None;
        let mut layout_specific = false;
        for entry in event
            .node
            .get("propertyTable/entries")
            .into_iter()
            .flat_map(|n| n.items())
        {
            if entry.str("propertyType") != Some("kNoteSpelling") {
                continue;
            }
            let context = entry
                .str("context/layoutIDWithFrameChainID")
                .map(value::variant_ints)
                .unwrap_or_default();
            if context.iter().take(2).all(|&id| id == -1) {
                global = entry.str("value").and_then(value::property_string);
            } else {
                layout_specific = true;
            }
        }
        if layout_specific {
            self.limits.add(
                Fact::WrittenPitch,
                "Layout-specific Dorico respellings are not evaluated; the score spelling is used",
                self.part_location(),
            );
        }
        let Some(concert) = global.and_then(|letter| spelling::concert_pitch(letter, midi)) else {
            self.limits.add(
                Fact::WrittenPitch,
                "Some Dorico notes have no stored spelling",
                self.part_location(),
            );
            return None;
        };
        Some(match info.transposition {
            Some(Interval {
                diatonic,
                chromatic,
            }) => concert
                .transpose(diatonic, chromatic)
                .respell(self.respell[bar]),
            None => concert,
        })
    }

    fn sounds<'t>(&self, voice: &Voice<'_, 't>) -> (Vec<Sound<'t>>, Vec<(Quarters, Quarters)>) {
        let mut sounds = Vec::new();
        let mut tuplets = Vec::new();
        for &event in &voice.stream.events {
            let staff = || {
                event
                    .node
                    .str("logicalStaveIDOverride")
                    .and_then(|id| self.input.stave_ids.get(id))
                    .copied()
                    .unwrap_or(voice.staff)
            };
            let pitch = || {
                event
                    .node
                    .str("pitch")
                    .and_then(|p| p.trim().parse::<i16>().ok())
            };
            match event.kind() {
                "NoteEventDefinition" => sounds.push(Sound {
                    event,
                    grace: false,
                    secondary: Quarters::zero(),
                    staff: staff(),
                    midi: pitch(),
                }),
                "GraceNoteEventDefinition" => sounds.push(Sound {
                    event: Placed {
                        duration: Quarters::zero(),
                        ..event
                    },
                    grace: true,
                    secondary: event
                        .node
                        .str("secondaryPosition")
                        .and_then(value::rational)
                        .unwrap_or_else(Quarters::zero),
                    staff: staff(),
                    midi: pitch(),
                }),
                "RestEventDefinition" | "BarRestEventDefinition" => sounds.push(Sound {
                    event,
                    grace: false,
                    secondary: Quarters::zero(),
                    staff: staff(),
                    midi: None,
                }),
                "TupletEventDefinition" => tuplets.push((event.position, event.end())),
                _ => {}
            }
        }
        (sounds, tuplets)
    }

    fn voice(&mut self, voice: &Voice<'_, '_>) {
        let (sounds, tuplets) = self.sounds(voice);
        let mut chords: BTreeMap<ChordKey, Vec<Sound<'_>>> = BTreeMap::new();
        for sound in sounds {
            let rest = sound.midi.is_none();
            let key = (
                sound.event.position,
                sound.secondary,
                !sound.grace,
                sound.staff,
                sound.event.duration,
                rest,
            );
            chords.entry(key).or_default().push(sound);
        }
        let voice_name = format!("v{}", voice.id);
        for ((position, _, _, staff, duration, rest), members) in chords {
            let grace = members[0].grace;
            let in_tuplet = !grace
                && tuplets
                    .iter()
                    .any(|&(start, end)| position >= start && position < end);
            let bar_rest = members[0].event.kind() == "BarRestEventDefinition";
            let segments = self.segments(position, duration, grace);
            let tied = segments.len() > 1;
            for (segment, &(bar, start, length)) in segments.iter().enumerate() {
                let bar_start = self.input.grid.bars[bar].start;
                let offset = whole(start - bar_start);
                let first = members[0].event.id;
                let event_id = match segment {
                    0 => first.to_owned(),
                    n => format!("{first}+{n}"),
                };
                let location = self.location(&event_id, bar, staff, Some(&voice_name), offset);
                let kind = match (rest, self.input.info.unpitched) {
                    (true, _) => EventKind::Rest,
                    (false, true) => EventKind::Unpitched,
                    (false, false) => EventKind::Notes,
                };
                let mut notes = Vec::new();
                if kind == EventKind::Notes {
                    for member in &members {
                        let midi = member.midi.unwrap_or_default();
                        let written = self.written(member.event, midi, bar);
                        let note_location =
                            self.location(member.event.id, bar, staff, Some(&voice_name), offset);
                        if segment == 0 {
                            self.track(member.event, &note_location, midi);
                        }
                        notes.push(Note {
                            id: Some(member.event.id.to_owned()),
                            location: note_location,
                            written,
                            sounding_midi: Some(midi),
                            tied,
                            detached: false,
                        });
                    }
                }
                self.measures[bar].events.push(Event {
                    id: Some(event_id),
                    location,
                    staff,
                    voice: voice_name.clone(),
                    start: offset,
                    duration: if grace { Time::zero() } else { whole(length) },
                    kind,
                    grace,
                    in_tuplet,
                    full_measure_rest: bar_rest,
                    rhythm_known: false,
                    arpeggiated: false,
                    voice_order: None,
                    sequence_order: None,
                    visible: None,
                    notes,
                });
            }
        }
    }

    /// Record a note's onset as a possible glissando endpoint.
    fn track(&mut self, event: Placed<'_>, location: &SourceLocation, midi: i16) {
        let (Ok(id), Ok(instance)) = (event.id.parse::<i64>(), event.instance.parse::<i64>())
        else {
            return;
        };
        self.notes.entry((id, instance)).or_insert_with(|| NoteRef {
            part: self.part_index,
            location: location.clone(),
            midi,
        });
    }

    /// Split a duration at barlines into (bar, start, length) pieces.
    fn segments(
        &self,
        position: Quarters,
        duration: Quarters,
        grace: bool,
    ) -> Vec<(usize, Quarters, Quarters)> {
        let bars = &self.input.grid.bars;
        let mut bar = self.input.grid.bar_at(position);
        if grace || duration.is_zero() {
            return vec![(bar, position, Quarters::zero())];
        }
        let end = position + duration;
        let mut start = position;
        let mut pieces = Vec::new();
        while start < end && bar < bars.len() {
            let bar_end = bars[bar].start + bars[bar].length;
            let stop = if bar + 1 == bars.len() {
                end
            } else {
                end.min(bar_end)
            };
            pieces.push((bar, start, stop - start));
            start = stop;
            bar += 1;
        }
        pieces
    }

    fn clefs(&mut self) {
        if self.input.info.unpitched {
            return;
        }
        for stave in &self.input.staves {
            let mut has_opening = false;
            for event in &stave.stream.events {
                if event.kind() != "ClefEventDefinition" {
                    continue;
                }
                let Some(entity) = event.node.str("entityIDs/idForTransposingLayouts") else {
                    continue;
                };
                has_opening |= event.position.is_zero();
                let bar = self.input.grid.bar_at(event.position);
                let offset = whole(event.position - self.input.grid.bars[bar].start);
                let location = self.location(event.id, bar, stave.staff, None, offset);
                self.push_clef(entity, bar, stave.staff, offset, location);
            }
            if !has_opening {
                let index = (stave.staff - 1) as usize;
                if let Some(entity) = self.input.info.default_clefs.get(index).cloned() {
                    let mut location = self.part_location();
                    location.selector =
                        format!("/instruments/{}/clefs/{index}", self.input.instrument_id);
                    location.measure = Some(self.measures[0].number.clone());
                    location.measure_index = Some(0);
                    location.staff = Some(stave.staff);
                    self.push_clef(&entity, 0, stave.staff, Time::zero(), location);
                }
            }
        }
    }

    fn push_clef(
        &mut self,
        entity: &str,
        bar: usize,
        staff: u32,
        start: Time,
        location: SourceLocation,
    ) {
        if let Some((sign, staff_position, octave)) = clefs::clef(entity) {
            let clefs = &mut self.measures[bar].clefs;
            clefs.push(ClefChange {
                sign,
                staff_position,
                octave,
                staff,
                start,
                location,
            });
            clefs.sort_by_key(|clef| (clef.start, clef.staff));
        }
    }

    fn glissandi(&self) -> Vec<GlissandoRef> {
        let mut list = Vec::new();
        for voice in &self.input.voices {
            for event in &voice.stream.events {
                if event.kind() != "GlissandoLineEventDefinition" {
                    continue;
                }
                let pair = |key| match event.node.str(key).map(value::variant_ints).as_deref() {
                    Some([id, instance, ..]) => Some((*id, *instance)),
                    _ => None,
                };
                if let (Some(from), Some(to)) = (
                    pair("fromNoteEventAndBlockInstanceIDs"),
                    pair("toNoteEventAndBlockInstanceIDs"),
                ) {
                    let bar = self.input.grid.bar_at(event.position);
                    let offset = whole(event.position - self.input.grid.bars[bar].start);
                    let location = self.location(
                        event.id,
                        bar,
                        voice.staff,
                        Some(&format!("v{}", voice.id)),
                        offset,
                    );
                    list.push(GlissandoRef { from, to, location });
                }
            }
        }
        list
    }
}

/// Build a part, or `None` when the instrument has no music in the flow.
pub(crate) fn build(
    input: &PartInput<'_, '_>,
    part_index: usize,
    limits: &mut Limits,
) -> Option<Built> {
    let has_music = input.voices.iter().any(|voice| {
        voice.stream.events.iter().any(|event| {
            matches!(
                event.kind(),
                "NoteEventDefinition" | "GraceNoteEventDefinition" | "RestEventDefinition"
            )
        })
    });
    if !has_music {
        return None;
    }
    let grid = input.grid;
    let mut respell = Vec::with_capacity(grid.bars.len());
    let measures = grid
        .bars
        .iter()
        .enumerate()
        .map(|(index, bar)| {
            let concert = grid.concert_key(index);
            let key = match (
                input.info.transposition,
                &input.info.unrecognized_transposition,
            ) {
                (_, Some(_)) => None,
                (Some(interval), None) => concert.map(|concert| {
                    let (key, shift) =
                        spelling::written_key(concert, interval, input.prefer_fewer_accidentals);
                    respell.push(shift);
                    key
                }),
                (None, None) => concert,
            };
            if respell.len() == index {
                respell.push(0);
            }
            Measure {
                index,
                number: (index + 1).to_string(),
                meter: bar.meter.clone(),
                written_key_fifths: if input.info.unpitched { None } else { key },
                key_signatures: Vec::new(),
                events: Vec::new(),
                clefs: Vec::new(),
                beams: Vec::new(),
            }
        })
        .collect();
    let mut builder = Builder {
        input,
        part_index,
        measures,
        notes: HashMap::new(),
        limits,
        respell,
    };
    let location = builder.part_location();
    if let Some(quality) = &input.info.unrecognized_transposition {
        builder.limits.add(
            Fact::WrittenPitch,
            &format!("Dorico transposition {quality:?} is not recognized; written pitch and key are not evaluated"),
            location.clone(),
        );
    }
    if grid.mid_bar_keys {
        builder.limits.add(
            Fact::Key,
            "Mid-bar Dorico key changes take effect from the next bar",
            location.clone(),
        );
    }
    for voice in &input.voices {
        builder.voice(voice);
    }
    builder.clefs();
    let glissandi = builder.glissandi();
    for (fact, message) in [
        (Fact::Rhythm, "Dorico notates durations automatically from stored lengths; notated rhythm is not evaluated"),
        (Fact::Beams, "Dorico beams automatically; beam groups are not evaluated"),
        (Fact::Ties, "Dorico stores tied notes as one event; only ties across barlines are known"),
        (Fact::TieEndpoints, "Dorico derives ties from note lengths, so their endpoints always match"),
        (Fact::Slurs, "Dorico slurs are not yet read"),
        (Fact::Articulations, "Dorico articulation marks are not yet read"),
        (Fact::GlissandoStyles, "Dorico glissando line styles are not yet read"),
    ] {
        builder.limits.add(fact, message, location.clone());
    }
    let Builder {
        mut measures,
        notes,
        ..
    } = builder;
    for measure in &mut measures {
        measure
            .events
            .sort_by(|a, b| (a.staff, &a.voice, a.start).cmp(&(b.staff, &b.voice, b.start)));
    }
    Some(Built {
        part: Part {
            id: input.id.clone(),
            name: Some(input.name.clone()),
            instrument: input.info.instrument.clone(),
            transposition: input.info.unrecognized_transposition.is_none().then(|| {
                let written = input.info.transposition.unwrap_or(Interval::UNISON);
                scorelint_core::model::Transposition {
                    diatonic: -written.diatonic,
                    chromatic: -written.chromatic,
                }
            }),
            location,
            measures,
            glissandi: Vec::new(),
            ties: Vec::new(),
            slurs: Vec::new(),
            glissando_marks: Vec::new(),
        },
        notes,
        glissandi,
    })
}
