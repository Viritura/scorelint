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
    /// Sign, staff position in half-line steps from the middle line, and
    /// octave transposition.
    Pitched(&'static str, i32, i8),
    Percussion,
    Tablature,
}

/// Map MuseScore clef names to their sign, written staff position, and octave
/// transposition. Historical glyph variants keep their base position.
pub(crate) fn clef(name: &str) -> Option<ClefKind> {
    let kind = match name {
        "G" => ClefKind::Pitched("G", -2, 0),
        "G8vb" | "G8vbo" | "G8vbp" | "G8vbc" => ClefKind::Pitched("G", -2, -1),
        "G8va" => ClefKind::Pitched("G", -2, 1),
        "G15mb" => ClefKind::Pitched("G", -2, -2),
        "G15ma" => ClefKind::Pitched("G", -2, 2),
        "G1" => ClefKind::Pitched("G", -4, 0),
        "C1" | "C1_F18C" | "C1_F20C" => ClefKind::Pitched("C", -4, 0),
        "C2" => ClefKind::Pitched("C", -2, 0),
        "C3" | "C3_F18C" | "C3_F20C" => ClefKind::Pitched("C", 0, 0),
        "C4" | "C4_F18C" | "C4_F20C" => ClefKind::Pitched("C", 2, 0),
        "C4_8VB" => ClefKind::Pitched("C", 2, -1),
        "C5" => ClefKind::Pitched("C", 4, 0),
        "F" | "F_F18C" | "F_19C" => ClefKind::Pitched("F", 2, 0),
        "F8vb" => ClefKind::Pitched("F", 2, -1),
        "F8va" => ClefKind::Pitched("F", 2, 1),
        "F15mb" => ClefKind::Pitched("F", 2, -2),
        "F15ma" => ClefKind::Pitched("F", 2, 2),
        "F3" => ClefKind::Pitched("F", 0, 0),
        "F5" => ClefKind::Pitched("F", 4, 0),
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
