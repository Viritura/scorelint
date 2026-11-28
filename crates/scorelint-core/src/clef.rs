//! Conventional clef names used by configuration and findings.

use crate::model::ClefChange;

/// Every name accepted by clef configuration.
pub const NAMES: [&str; 23] = [
    "treble",
    "bass",
    "alto",
    "tenor",
    "soprano",
    "mezzo-soprano",
    "baritone",
    "percussion",
    "tab",
    "treble-8vb",
    "treble-8va",
    "treble-15mb",
    "treble-15ma",
    "bass-8vb",
    "bass-8va",
    "bass-15mb",
    "bass-15ma",
    "alto-8vb",
    "alto-8va",
    "tenor-8vb",
    "tenor-8va",
    "soprano-8vb",
    "soprano-8va",
];

/// The conventional name of a clef, or None for an unnamed position.
pub fn name(clef: &ClefChange) -> Option<String> {
    let base = match (clef.sign.as_str(), clef.staff_position) {
        ("G", -2) => "treble",
        ("F", 2) => "bass",
        ("C", 0) => "alto",
        ("C", 2) => "tenor",
        ("C", -4) => "soprano",
        ("C", -2) => "mezzo-soprano",
        ("F", 0) | ("C", 4) => "baritone",
        ("percussion", _) => return (clef.octave == 0).then(|| "percussion".to_owned()),
        ("TAB", _) => return (clef.octave == 0).then(|| "tab".to_owned()),
        _ => return None,
    };
    let suffix = match clef.octave {
        0 => "",
        -1 => "-8vb",
        1 => "-8va",
        -2 => "-15mb",
        2 => "-15ma",
        _ => return None,
    };
    let name = format!("{base}{suffix}");
    NAMES.contains(&name.as_str()).then_some(name)
}
