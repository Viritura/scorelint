use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    C,
    D,
    E,
    F,
    G,
    A,
    B,
}

impl Step {
    pub fn index(self) -> i16 {
        match self {
            Self::C => 0,
            Self::D => 1,
            Self::E => 2,
            Self::F => 3,
            Self::G => 4,
            Self::A => 5,
            Self::B => 6,
        }
    }

    fn from_index(index: i16) -> Self {
        match index.rem_euclid(7) {
            0 => Self::C,
            1 => Self::D,
            2 => Self::E,
            3 => Self::F,
            4 => Self::G,
            5 => Self::A,
            _ => Self::B,
        }
    }

    fn natural_semitones(self) -> i16 {
        [0, 2, 4, 5, 7, 9, 11][self.index() as usize]
    }

    fn fifths(self) -> i16 {
        match self {
            Self::F => -1,
            Self::C => 0,
            Self::G => 1,
            Self::D => 2,
            Self::A => 3,
            Self::E => 4,
            Self::B => 5,
        }
    }
}

impl FromStr for Step {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "C" => Ok(Self::C),
            "D" => Ok(Self::D),
            "E" => Ok(Self::E),
            "F" => Ok(Self::F),
            "G" => Ok(Self::G),
            "A" => Ok(Self::A),
            "B" => Ok(Self::B),
            _ => Err(format!("invalid pitch step {value:?}")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pitch {
    pub step: Step,
    pub alter: i16,
    pub octave: i16,
}

impl Pitch {
    pub fn midi(self) -> i16 {
        12 * (self.octave + 1) + self.step.natural_semitones() + self.alter
    }

    pub fn diatonic_number(self) -> i16 {
        self.octave * 7 + self.step.index()
    }

    pub fn fifths(self) -> i16 {
        self.step.fifths() + 7 * self.alter
    }

    pub fn from_diatonic_and_midi(diatonic: i16, midi: i16) -> Self {
        let step = Step::from_index(diatonic);
        let octave = diatonic.div_euclid(7);
        let natural = 12 * (octave + 1) + step.natural_semitones();
        Self {
            step,
            octave,
            alter: midi - natural,
        }
    }

    pub fn transpose(self, diatonic: i16, chromatic: i16) -> Self {
        Self::from_diatonic_and_midi(self.diatonic_number() + diatonic, self.midi() + chromatic)
    }

    pub fn respell(self, diatonic_delta: i16) -> Self {
        Self::from_diatonic_and_midi(self.diatonic_number() + diatonic_delta, self.midi())
    }
}

impl fmt::Display for Pitch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let step = match self.step {
            Step::C => "C",
            Step::D => "D",
            Step::E => "E",
            Step::F => "F",
            Step::G => "G",
            Step::A => "A",
            Step::B => "B",
        };
        let accidental = match self.alter {
            -2 => "bb".to_owned(),
            -1 => "b".to_owned(),
            0 => String::new(),
            1 => "#".to_owned(),
            2 => "x".to_owned(),
            n if n > 0 => format!("+{n}"),
            n => n.to_string(),
        };
        write!(f, "{step}{accidental}{}", self.octave)
    }
}

/// Alteration of a step in a conventional circle-of-fifths key signature.
pub fn key_alter(step: Step, fifths: i16) -> i16 {
    let sharp_order = [
        Step::F,
        Step::C,
        Step::G,
        Step::D,
        Step::A,
        Step::E,
        Step::B,
    ];
    let index = sharp_order.iter().position(|&s| s == step).unwrap_or(0) as i16;
    if fifths > 0 {
        ((fifths - index - 1).div_euclid(7) + 1).max(0)
    } else if fifths < 0 {
        -(((-fifths) - (6 - index) - 1).div_euclid(7) + 1).max(0)
    } else {
        0
    }
}

/// Candidate spellings of a sounding pitch, limited to double accidentals.
pub fn spellings(midi: i16) -> Vec<Pitch> {
    let approximate_octave = midi.div_euclid(12) - 1;
    let mut result = Vec::new();
    for octave in (approximate_octave - 1)..=(approximate_octave + 1) {
        for index in 0..7 {
            let candidate = Pitch::from_diatonic_and_midi(octave * 7 + index, midi);
            if candidate.alter.abs() <= 2 {
                result.push(candidate);
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transposition_preserves_diatonic_spelling() {
        let bb3 = Pitch {
            step: Step::B,
            alter: -1,
            octave: 3,
        };
        assert_eq!(
            bb3.transpose(1, 2),
            Pitch {
                step: Step::C,
                alter: 0,
                octave: 4
            }
        );
    }

    #[test]
    fn key_signature_and_enharmonics_include_e_sharp() {
        assert_eq!(key_alter(Step::E, 6), 1);
        assert_eq!(key_alter(Step::F, 6), 1);
        assert!(spellings(65).contains(&Pitch {
            step: Step::E,
            alter: 1,
            octave: 4
        }));
    }

    #[test]
    fn flat_key_signature_has_correct_order() {
        assert_eq!(key_alter(Step::B, -2), -1);
        assert_eq!(key_alter(Step::E, -2), -1);
        assert_eq!(key_alter(Step::A, -2), 0);
    }
}
