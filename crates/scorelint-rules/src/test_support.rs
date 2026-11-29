//! Builders for small in-memory scores in rule tests.
#![allow(dead_code)] // Shared builders; each rule's tests use a different subset.

use scorelint_core::model::{Event, EventKind, Measure, Meter, Note, Part, Score, SourceLocation};
use scorelint_core::pitch::Pitch;
use scorelint_core::Time;

pub fn score(parts: Vec<Part>) -> Score {
    Score {
        source_format: "test".to_owned(),
        source_sha256: None,
        parts,
        limitations: Vec::new(),
    }
}

pub fn part(id: &str, measures: Vec<Measure>) -> Part {
    let mut location = SourceLocation::new(id);
    location.part_id = Some(id.to_owned());
    let mut part = Part {
        id: id.to_owned(),
        name: None,
        instrument: None,
        transposition: None,
        location,
        measures,
        glissandi: Vec::new(),
        ties: Vec::new(),
        slurs: Vec::new(),
        glissando_marks: Vec::new(),
    };
    for measure in &mut part.measures {
        for event in &mut measure.events {
            event.location.part_id = Some(id.to_owned());
        }
        for clef in &mut measure.clefs {
            clef.location.part_id = Some(id.to_owned());
        }
    }
    part
}

pub fn measure(index: usize, events: Vec<Event>) -> Measure {
    Measure {
        index,
        number: (index + 1).to_string(),
        meter: Some(Meter {
            count: 4,
            unit: 4,
            groups: Vec::new(),
        }),
        written_key_fifths: Some(0),
        key_signatures: Vec::new(),
        events,
        clefs: Vec::new(),
        beams: Vec::new(),
    }
}

/// A note or chord event; pass no pitches for a rest.
pub fn event(selector: &str, voice: &str, start: Time, duration: Time, pitches: &[Pitch]) -> Event {
    let location = SourceLocation::new(selector);
    Event {
        id: None,
        location: location.clone(),
        staff: 1,
        voice: voice.to_owned(),
        start,
        duration,
        kind: if pitches.is_empty() {
            EventKind::Rest
        } else {
            EventKind::Notes
        },
        grace: false,
        in_tuplet: false,
        full_measure_rest: false,
        rhythm_known: true,
        arpeggiated: false,
        voice_order: None,
        sequence_order: None,
        visible: None,
        notes: pitches
            .iter()
            .map(|pitch| Note {
                id: None,
                location: location.clone(),
                written: Some(*pitch),
                sounding_midi: Some(pitch.midi()),
                tied: false,
                detached: false,
            })
            .collect(),
    }
}
