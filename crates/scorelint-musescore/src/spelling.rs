//! MuseScore tonal pitch classes and clef names.

use scorelint_core::pitch::{Pitch, Step};

/// MuseScore's tonal pitch class range, from F triple-flat to B triple-sharp.
const TPC_RANGE: std::ops::RangeInclusive<i64> = -8..=40;

/// Spell a MIDI pitch with a MuseScore tonal pitch class (C = 14, G = 15, F = 13).
pub(crate) fn pitch(tpc: i64, midi: i16) -> Option<Pitch> {
    if !TPC_RANGE.contains(&tpc) {
        return None;
    }
    let fifths = tpc as i16 - 14;
    let (step, natural) = match (fifths + 1).rem_euclid(7) {
        0 => (Step::F, 5),
        1 => (Step::C, 0),
        2 => (Step::G, 7),
        3 => (Step::D, 2),
        4 => (Step::A, 9),
        5 => (Step::E, 4),
        _ => (Step::B, 11),
    };
    let alter = (fifths + 1).div_euclid(7);
    let distance = midi - alter - natural;
    if distance.rem_euclid(12) != 0 {
        return None;
    }
    Some(Pitch {
        step,
        alter,
        octave: distance.div_euclid(12) - 1,
    })
}

pub(crate) enum ClefKind {
    /// Sign and staff position in half-line steps from the middle line.
    Pitched(&'static str, i32),
    Percussion,
    Tablature,
}

/// Map MuseScore clef names to their sign and written staff position. Octave
/// transposition and historical glyph variants keep their base position.
pub(crate) fn clef(name: &str) -> Option<ClefKind> {
    let kind = match name {
        "G" | "G8vb" | "G8va" | "G15mb" | "G15ma" | "G8vbo" | "G8vbp" | "G8vbc" => {
            ClefKind::Pitched("G", -2)
        }
        "G1" => ClefKind::Pitched("G", -4),
        "C1" | "C1_F18C" | "C1_F20C" => ClefKind::Pitched("C", -4),
        "C2" => ClefKind::Pitched("C", -2),
        "C3" | "C3_F18C" | "C3_F20C" => ClefKind::Pitched("C", 0),
        "C4" | "C4_8VB" | "C4_F18C" | "C4_F20C" => ClefKind::Pitched("C", 2),
        "C5" => ClefKind::Pitched("C", 4),
        "F" | "F8vb" | "F15mb" | "F8va" | "F15ma" | "F_F18C" | "F_19C" => ClefKind::Pitched("F", 2),
        "F3" => ClefKind::Pitched("F", 0),
        "F5" => ClefKind::Pitched("F", 4),
        "PERC" | "PERC2" => ClefKind::Percussion,
        "TAB" | "TAB4" | "TAB2" | "TAB4_SERIF" => ClefKind::Tablature,
        _ => return None,
    };
    Some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tonal_pitch_classes_spell_written_pitches() {
        let spelled = |tpc, midi| pitch(tpc, midi).map(|p| p.to_string());
        assert_eq!(spelled(14, 60).as_deref(), Some("C4"));
        assert_eq!(spelled(25, 65).as_deref(), Some("E#4"));
        assert_eq!(spelled(26, 60).as_deref(), Some("B#3"));
        assert_eq!(spelled(7, 59).as_deref(), Some("Cb4"));
        assert_eq!(spelled(12, 58).as_deref(), Some("Bb3"));
        assert_eq!(spelled(33, 61).as_deref(), Some("Bx3"));
        assert!(pitch(14, 61).is_none());
        assert!(pitch(41, 60).is_none());
    }
}
