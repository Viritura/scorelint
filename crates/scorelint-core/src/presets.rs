//! Built-in ensemble presets: notation conventions applied beneath user
//! configuration. A preset describes common practice for an ensemble type,
//! not performer ability or musical intent.

use serde_json::{json, Value};

use crate::config::{Config, RuleSetting};

pub const DEFAULT: &str = "orchestra";
pub const NAMES: [&str; 3] = ["orchestra", "brass-band", "none"];

pub fn preset(name: &str) -> Option<Config> {
    match name {
        "orchestra" => Some(orchestra()),
        "brass-band" => {
            let mut config = orchestra();
            config.overlay(brass_band());
            Some(config)
        }
        "none" => Some(Config::default()),
        _ => None,
    }
}

fn rules(settings: Vec<(&str, Value)>) -> Config {
    let mut config = Config::default();
    for (rule, options) in settings {
        config.rules.insert(
            rule.to_owned(),
            RuleSetting {
                options,
                ..RuleSetting::default()
            },
        );
    }
    config
}

fn interval(diatonic: i16, chromatic: i16) -> Value {
    json!({ "diatonic": diatonic, "chromatic": chromatic })
}

fn orchestra() -> Config {
    let at_pitch = json!([interval(0, 0)]);
    let major_second = json!([interval(-1, -2)]);
    let fifth = json!([interval(-4, -7)]);
    rules(vec![
        (
            "orchestral/clef",
            json!({ "instruments": {
                "strings.violin": { "treble": "off" },
                "strings.viola": { "alto": "off", "treble": "off", "bass": "error" },
                "strings.cello": { "bass": "off", "tenor": "off", "treble": "off", "alto": "warning" },
                "strings.contrabass": { "bass": "off", "treble": "off", "tenor": "warning" },
                "brass.trombone": { "bass": "off", "tenor": "off", "alto": "off" },
                "brass.trombone.bass": { "bass": "off", "tenor": "off" },
                "brass.french-horn": { "treble": "off", "bass": "off" },
                "wind.reed.bassoon": { "bass": "off", "tenor": "off", "treble": "off" }
            }}),
        ),
        (
            "instrument/transposition",
            json!({ "instruments": {
                "wind.flutes.flute": at_pitch,
                "wind.reed.oboe": at_pitch,
                "wind.reed.bassoon": at_pitch,
                "brass.trombone": at_pitch,
                "brass.trombone.bass": at_pitch,
                "brass.tuba": at_pitch,
                "strings.violin": at_pitch,
                "strings.viola": at_pitch,
                "strings.cello": at_pitch,
                "wind.reed.clarinet.bflat": major_second,
                "wind.reed.saxophone.soprano": major_second,
                "brass.trumpet.bflat": major_second,
                "brass.flugelhorn": major_second,
                "wind.reed.clarinet.a": [interval(-2, -3)],
                "wind.reed.clarinet.eflat": [interval(2, 3)],
                // Bass clarinet also appears in bass clef, a major second lower.
                "wind.reed.clarinet.bass": [interval(-8, -14), interval(-1, -2)],
                "wind.reed.english-horn": fifth,
                "wind.flutes.flute.alto": fifth,
                "brass.french-horn": fifth,
                "wind.reed.saxophone.alto": [interval(-5, -9)],
                "wind.reed.saxophone.tenor": [interval(-8, -14)],
                "wind.reed.saxophone.baritone": [interval(-12, -21)],
                "wind.flutes.flute.piccolo": [interval(7, 12)],
                "wind.reed.contrabassoon": [interval(-7, -12)],
                "strings.contrabass": [interval(-7, -12)]
            }}),
        ),
    ])
}

/// British brass band: everything but the bass trombone reads transposed
/// treble clef.
fn brass_band() -> Config {
    let treble_only =
        json!({ "treble": "off", "bass": "warning", "tenor": "warning", "alto": "warning" });
    let b_flat_treble = json!([interval(-8, -14)]);
    rules(vec![
        (
            "orchestral/clef",
            json!({ "instruments": {
                "brass.trombone": treble_only,
                "brass.euphonium": treble_only,
                "brass.baritone-horn": treble_only,
                "brass.alto-horn": treble_only,
                "brass.cornet": treble_only,
                "brass.flugelhorn": treble_only,
                "brass.tuba": treble_only
            }}),
        ),
        (
            "instrument/transposition",
            json!({ "instruments": {
                "brass.trombone": b_flat_treble,
                "brass.euphonium": b_flat_treble,
                "brass.baritone-horn": b_flat_treble,
                "brass.alto-horn": [interval(-5, -9)],
                "brass.cornet": [interval(-1, -2)],
                // E-flat and B-flat basses share a sound ID.
                "brass.tuba": [interval(-12, -21), interval(-15, -26)]
            }}),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brass_band_replaces_trombone_conventions() {
        let config = preset("brass-band").unwrap();
        let clefs = config.raw_options("orchestral/clef", None);
        assert_eq!(
            clefs["instruments"]["brass.trombone"]["bass"],
            json!("warning")
        );
        assert_eq!(
            clefs["instruments"]["strings.viola"]["bass"],
            json!("error")
        );
        let transpositions = config.raw_options("instrument/transposition", None);
        assert_eq!(
            transpositions["instruments"]["brass.trombone"],
            json!([interval(-8, -14)])
        );
    }
}
