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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreferSharpFlat {
    Auto,
    Sharps,
    Flats,
    None,
}

/// Written key of a transposing part, derived from the concert key the way
/// MuseScore displays it: shift by the inverted instrument interval, then pick
/// the enharmonic key within the part's preferred accidental range.
pub(crate) fn written_key(
    concert: i16,
    diatonic: i16,
    chromatic: i16,
    prefer: PreferSharpFlat,
) -> i16 {
    if diatonic == 0 && chromatic == 0 {
        return concert;
    }
    let octave_only = chromatic % 12 == 0 && diatonic % 7 == 0;
    let (smallest, largest) = match prefer {
        _ if octave_only => (-7, 7),
        PreferSharpFlat::Auto => (-6, 6),
        PreferSharpFlat::Sharps => (-4, 7),
        PreferSharpFlat::Flats => (-7, 4),
        PreferSharpFlat::None => (-7, 7),
    };
    let mut key = concert - chromatic * 7 + diatonic * 12;
    while key < smallest {
        key += 12;
    }
    while key > largest {
        key -= 12;
    }
    key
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

    #[test]
    fn written_keys_follow_the_instrument_interval() {
        // B-flat clarinet in concert F major reads in G major.
        assert_eq!(written_key(-1, -1, -2, PreferSharpFlat::Auto), 1);
        // Horn in F in concert E-flat major reads in B-flat major.
        assert_eq!(written_key(-3, -4, -7, PreferSharpFlat::Auto), -2);
        // Concert B major for B-flat clarinet is respelled from C-sharp to D-flat.
        assert_eq!(written_key(5, -1, -2, PreferSharpFlat::Auto), -5);
        assert_eq!(written_key(5, -1, -2, PreferSharpFlat::None), 7);
        // Octave transpositions keep the concert key.
        assert_eq!(written_key(6, -7, -12, PreferSharpFlat::Flats), 6);
    }
}
