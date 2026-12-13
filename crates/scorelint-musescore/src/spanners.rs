//! Note-anchored spanners: ties mark notes, and glissandi pair endpoints.
//!
//! MuseScore writes each note spanner endpoint with a location relative to the
//! note that holds it. Endpoints are resolved once the whole score is read,
//! because a glissando may end on a staff that is written earlier.

use std::collections::BTreeMap;

use roxmltree::Node;
use scorelint_core::model::{Fact, Glissando, Limitation, Part, SourceLocation, Tie};
use scorelint_core::pitch::Pitch;
use scorelint_core::Time;

use crate::xml::{child, children, optional_fraction, optional_integer};
use crate::Result;

/// Absolute position of a note: score staff, voice, measure index, offset in
/// the measure, grace index (None for the main chord), and note in the chord.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Anchor {
    pub(crate) staff: i64,
    pub(crate) voice: i64,
    pub(crate) measure: i64,
    pub(crate) offset: Time,
    pub(crate) grace: Option<i64>,
    pub(crate) note: i64,
}

impl Anchor {
    fn relative(&self, location: Node<'_, '_>) -> Result<Self> {
        let delta = |name| optional_integer(location, name, -100_000, 100_000);
        Ok(Self {
            staff: self.staff + delta("staves")?.unwrap_or(0),
            voice: self.voice + delta("voices")?.unwrap_or(0),
            measure: self.measure + delta("measures")?.unwrap_or(0),
            offset: self.offset
                + optional_fraction(location, "fractions")?
                    .unwrap_or_else(|| Time::from_integer(0)),
            // The grace index is absolute even in relative locations.
            grace: delta("grace")?,
            note: self.note + delta("notes")?.unwrap_or(0),
        })
    }
}

struct Start {
    part: usize,
    midi: i16,
    location: SourceLocation,
    target: Anchor,
}

/// One endpoint of a tie: sounding pitch, written pitch, and location.
type TieNote = (Option<i16>, Option<Pitch>, SourceLocation);

#[derive(Default)]
pub(crate) struct Spanners {
    starts: Vec<Start>,
    ends: BTreeMap<Anchor, (i16, SourceLocation)>,
    tie_starts: Vec<(usize, TieNote, Anchor)>,
    tie_ends: BTreeMap<Anchor, TieNote>,
    limitations: Vec<Limitation>,
}

fn limit(limitations: &mut Vec<Limitation>, message: &str, location: SourceLocation) {
    limit_fact(limitations, Fact::Glissandi, message, location);
}

fn limit_fact(
    limitations: &mut Vec<Limitation>,
    fact: Fact,
    message: &str,
    location: SourceLocation,
) {
    limitations.push(Limitation {
        fact,
        message: message.to_owned(),
        part_id: location.part_id.clone(),
        location: Some(location),
    });
}

impl Spanners {
    /// Record the spanners on one note and report whether it carries a tie.
    /// `midi` includes any ottava; `tie_note` is the note's sounding and
    /// written pitch, each None when uncertain.
    pub(crate) fn note(
        &mut self,
        note: Node<'_, '_>,
        part: usize,
        anchor: &Anchor,
        midi: i16,
        tie_note: (Option<i16>, Option<Pitch>),
        location: &SourceLocation,
    ) -> Result<bool> {
        let mut tied = false;
        let endpoint = || (tie_note.0, tie_note.1, location.clone());
        for spanner in children(note, "Spanner") {
            match spanner.attribute("type") {
                Some(kind @ ("Tie" | "PartialTie")) => {
                    tied = true;
                    if kind == "PartialTie" {
                        continue;
                    }
                    if let Some(next) = child(spanner, "next").and_then(|n| child(n, "location")) {
                        self.tie_starts
                            .push((part, endpoint(), anchor.relative(next)?));
                    }
                    if child(spanner, "prev").is_some() {
                        self.tie_ends.insert(anchor.clone(), endpoint());
                    }
                }
                Some("Glissando") => {
                    if let Some(next) = child(spanner, "next").and_then(|n| child(n, "location")) {
                        self.starts.push(Start {
                            part,
                            midi,
                            location: location.clone(),
                            target: anchor.relative(next)?,
                        });
                    }
                    if child(spanner, "prev").is_some()
                        && self
                            .ends
                            .insert(anchor.clone(), (midi, location.clone()))
                            .is_some()
                    {
                        limit(
                            &mut self.limitations,
                            "Several glissandi end on one note and cannot be paired",
                            location.clone(),
                        );
                    }
                }
                _ => {}
            }
        }
        Ok(tied)
    }

    pub(crate) fn resolve(mut self, parts: &mut [Part]) -> Vec<Limitation> {
        for (part, (start_midi, start_written, location), target) in self.tie_starts {
            match self.tie_ends.remove(&target) {
                Some((end_midi, end_written, target)) => parts[part].ties.push(Tie {
                    ordinary: true,
                    start_midi,
                    end_midi,
                    start_written,
                    end_written,
                    location,
                    target,
                }),
                None => limit_fact(
                    &mut self.limitations,
                    Fact::TieEndpoints,
                    "A tie end could not be located",
                    location,
                ),
            }
        }
        for start in self.starts {
            match self.ends.remove(&start.target) {
                Some((end_midi, target)) => parts[start.part].glissandi.push(Glissando {
                    start_midi: start.midi,
                    end_midi,
                    location: start.location,
                    target,
                }),
                None => limit(
                    &mut self.limitations,
                    "A glissando end could not be located",
                    start.location,
                ),
            }
        }
        for (_, location) in self.ends.into_values() {
            limit(
                &mut self.limitations,
                "A glissando end has no matching start",
                location,
            );
        }
        self.limitations
    }
}
