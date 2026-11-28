//! Confidence for respelling suggestions, from local observations only.
//!
//! Each assessment starts neutral (medium). Signals that make the original
//! spelling look deliberate lower the score; signals that make the suggested
//! spelling the conventional choice raise it. No harmonic analysis is done.

use scorelint_core::diagnostic::{Confidence, Finding};
use scorelint_core::pitch::{key_alter, Pitch};

use super::Entry;

#[derive(Default)]
pub(super) struct Assessment {
    score: i16,
    evidence: Vec<String>,
}

impl Assessment {
    pub(super) fn support(&mut self, weight: i16, reason: String) {
        self.score += weight;
        self.evidence.push(format!("+ {reason}"));
    }

    pub(super) fn doubt(&mut self, weight: i16, reason: String) {
        self.score -= weight;
        self.evidence.push(format!("- {reason}"));
    }

    pub(super) fn apply(self, finding: &mut Finding) {
        finding.confidence = Some(match self.score {
            s if s >= 1 => Confidence::High,
            0 => Confidence::Medium,
            _ => Confidence::Low,
        });
        finding.evidence.extend(self.evidence);
    }
}

/// A sharp moving down or a flat moving up reads against the convention of
/// sharps for rising and flats for falling chromatic motion.
fn against_motion(pitch: Pitch, motion: i16) -> bool {
    pitch.alter != 0 && pitch.alter.signum() != motion
}

/// Natural notes written with an accidental, such as E♯ or C♭, and double
/// accidentals are rarely easier to read unless the key requires them.
fn unusual_spelling(pitch: Pitch) -> bool {
    const WHITE: [i16; 7] = [0, 2, 4, 5, 7, 9, 11];
    pitch.alter.abs() >= 2 || (pitch.alter != 0 && WHITE.contains(&pitch.midi().rem_euclid(12)))
}

/// Signals shared by every spelling rule for writing `run[index]` as `alternative`.
pub(super) fn assess(run: &[Entry<'_>], index: usize, alternative: Pitch) -> Assessment {
    let mut assessment = Assessment::default();
    let original = run[index].pitch;
    let fits = |pitch: Pitch| {
        run[index]
            .fifths
            .is_some_and(|fifths| pitch.alter == key_alter(pitch.step, fifths))
    };
    if fits(original) && !fits(alternative) {
        assessment.doubt(
            2,
            format!("{original} fits the key signature, while {alternative} needs an accidental"),
        );
    } else if !fits(original) && fits(alternative) {
        assessment.support(1, format!("{alternative} fits the key signature"));
    }
    if unusual_spelling(alternative) && !fits(alternative) {
        assessment.doubt(1, format!("{alternative} is an unusual spelling"));
    }

    let previous = index.checked_sub(1).map(|j| run[j].pitch);
    let next = run.get(index + 1).map(|entry| entry.pitch);
    if run[index].harp {
        assessment.doubt(
            1,
            "harp spelling follows pedal settings, which this check does not model".to_owned(),
        );
    }
    if [previous, next].contains(&Some(original)) {
        assessment.doubt(
            1,
            format!("respelling one {original} would split a repeated note"),
        );
    }

    if let Some(motion) = chromatic_motion(original, previous, next) {
        let original_against = against_motion(original, motion);
        let alternative_against = against_motion(alternative, motion);
        if alternative_against && !original_against {
            assessment.doubt(
                1,
                format!(
                    "{original} follows sharps rising and flats falling; {alternative} does not"
                ),
            );
        } else if original_against && !alternative_against {
            assessment.support(
                1,
                format!("{alternative} follows sharps rising and flats falling"),
            );
        }
    }
    assessment
}

/// The direction of chromatic motion through a note, if any. The convention
/// is about where an altered note goes, so a semitone to the next note
/// decides. The approach counts only at the end of a passage: in D, C-sharp,
/// B the falling approach does not make D-flat better, since D-flat to B
/// would read as a diminished third.
fn chromatic_motion(pitch: Pitch, previous: Option<Pitch>, next: Option<Pitch>) -> Option<i16> {
    match next.map(|next| next.midi() - pitch.midi()) {
        Some(step @ (-1 | 1)) => Some(step),
        Some(_) => None,
        None => {
            let into = pitch.midi() - previous?.midi();
            (into.abs() == 1).then_some(into)
        }
    }
}
