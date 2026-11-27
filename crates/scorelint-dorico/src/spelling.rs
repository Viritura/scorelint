//! Dorico note spellings and instrument transpositions.
//!
//! Dorico stores each note at concert pitch as a MIDI number plus a concert
//! letter name, and each transposing instrument as a signed interval number
//! and quality, so written pitch = concert pitch + interval.

use scorelint_core::pitch::{Pitch, Step};

use crate::value;

/// Spell a concert MIDI pitch with a letter, choosing the octave whose
/// natural note of that letter lies nearest.
pub(crate) fn concert_pitch(letter: &str, midi: i16) -> Option<Pitch> {
    let step: Step = letter.parse().ok()?;
    let octave = midi.div_euclid(12) - 1;
    (octave - 1..=octave + 1)
        .map(|octave| Pitch::from_diatonic_and_midi(octave * 7 + step.index(), midi))
        .min_by_key(|pitch| pitch.alter.abs())
}

/// Written minus concert pitch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Interval {
    pub(crate) diatonic: i16,
    pub(crate) chromatic: i16,
}

impl Interval {
    pub(crate) const UNISON: Self = Self {
        diatonic: 0,
        chromatic: 0,
    };

    /// Position of the interval on the circle of fifths.
    pub(crate) fn fifths(self) -> i16 {
        Pitch::from_diatonic_and_midi(28 + self.diatonic, 60 + self.chromatic).fifths()
    }

    pub(crate) fn is_octaves(self) -> bool {
        self.diatonic % 7 == 0 && self.chromatic % 12 == 0
    }
}

pub(crate) enum Transposition {
    Known(Interval),
    /// An interval quality not observed in real projects.
    Unrecognized(String),
}

/// Parse `steamVariantList:list: {int: 2}, {string: "kIntervalMajorOrPerfect"}`,
/// where the number counts the written note as one more than a unison.
pub(crate) fn transposition(text: &str) -> Option<Transposition> {
    let number = *value::variant_ints(text).first()?;
    let quality = value::variant_strings(text).first().copied()?.to_owned();
    if number == 0 || number.abs() > 50 {
        return None;
    }
    let diatonic = (number.abs() - 1) as i16;
    // Other qualities (for example the minor third of a clarinet in A) have
    // not been observed in a saved project, so their names are not guessed.
    if quality != "kIntervalMajorOrPerfect" {
        return Some(Transposition::Unrecognized(quality));
    }
    let simple = [0, 2, 4, 5, 7, 9, 11][(diatonic % 7) as usize];
    let chromatic = diatonic / 7 * 12 + simple;
    let sign = number.signum() as i16;
    Some(Transposition::Known(Interval {
        diatonic: sign * diatonic,
        chromatic: sign * chromatic,
    }))
}

/// Written key signature of a transposing part. When the project prefers
/// enharmonic keys with fewer accidentals, keys beyond six accidentals are
/// respelled; the returned diatonic shift applies the same respelling to notes.
pub(crate) fn written_key(concert: i16, interval: Interval, prefer_fewer: bool) -> (i16, i16) {
    let mut key = concert + interval.fifths();
    let mut respell = 0;
    if interval == Interval::UNISON || interval.is_octaves() {
        return (key, 0);
    }
    let limit = if prefer_fewer { 6 } else { 7 };
    while key > limit {
        key -= 12;
        respell += 1;
    }
    while key < -limit {
        key += 12;
        respell -= 1;
    }
    (key, respell)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(text: &str) -> Interval {
        match transposition(text) {
            Some(Transposition::Known(interval)) => interval,
            _ => panic!("expected a known interval for {text}"),
        }
    }

    #[test]
    fn letters_spell_concert_pitches_in_the_nearest_octave() {
        let spelled = |letter, midi| concert_pitch(letter, midi).map(|p| p.to_string());
        assert_eq!(spelled("C", 60).as_deref(), Some("C4"));
        assert_eq!(spelled("G", 66).as_deref(), Some("Gb4"));
        assert_eq!(spelled("B", 60).as_deref(), Some("B#3"));
        assert_eq!(spelled("C", 59).as_deref(), Some("Cb4"));
        assert_eq!(spelled("H", 60), None);
    }

    #[test]
    fn intervals_follow_observed_instrument_definitions() {
        let list = |n: i64| {
            format!(r#"steamVariantList:list: {{int: {n}}}, {{string: "kIntervalMajorOrPerfect"}}"#)
        };
        // B-flat clarinet: concert C5 is written D5.
        let clarinet = known(&list(2));
        let written = concert_pitch("C", 72)
            .unwrap()
            .transpose(clarinet.diatonic, clarinet.chromatic);
        assert_eq!(written.to_string(), "D5");
        assert_eq!(
            known(&list(5)),
            Interval {
                diatonic: 4,
                chromatic: 7
            }
        );
        assert_eq!(
            known(&list(13)),
            Interval {
                diatonic: 12,
                chromatic: 21
            }
        );
        assert_eq!(
            known(&list(-15)),
            Interval {
                diatonic: -14,
                chromatic: -24
            }
        );
        assert!(matches!(
            transposition(r#"steamVariantList:list: {int: 3}, {string: "kIntervalMinor"}"#),
            Some(Transposition::Unrecognized(_))
        ));
    }

    #[test]
    fn transposed_keys_prefer_fewer_accidentals() {
        let clarinet = Interval {
            diatonic: 1,
            chromatic: 2,
        };
        assert_eq!(written_key(-1, clarinet, true), (1, 0));
        // Concert B major reads as D-flat rather than C-sharp major.
        assert_eq!(written_key(5, clarinet, true), (-5, 1));
        assert_eq!(written_key(5, clarinet, false), (7, 0));
        let piccolo = Interval {
            diatonic: -7,
            chromatic: -12,
        };
        assert_eq!(written_key(7, piccolo, true), (7, 0));
    }
}
