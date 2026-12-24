//! Built-in ensemble presets: notation conventions applied beneath user
//! configuration. A preset describes common practice for an ensemble type,
//! not performer ability or musical intent.

use serde_json::{json, Value};

use crate::config::{Config, Level, RuleSetting};

pub const DEFAULT: &str = "default";
pub const NAMES: [&str; 6] = [
    DEFAULT,
    "recommended",
    "orchestra",
    "brass-band",
    "orchestral-traditional",
    "orchestral-modern",
];

pub fn preset(name: &str) -> Option<Config> {
    match name {
        DEFAULT => Some(default_bundle()),
        "recommended" => Some(recommended()),
        "orchestra" => Some(orchestra()),
        "brass-band" => {
            let mut config = orchestra();
            config.overlay(brass_band());
            Some(config)
        }
        "orchestral-traditional" => Some(traditional()),
        "orchestral-modern" => Some(modern()),
        _ => None,
    }
}

fn recommended() -> Config {
    let mut config = Config::default();
    for id in [
        "orchestral/clef",
        "instrument/transposition",
        "instrument/transposed-key",
        "rhythm/tie-pitch",
    ] {
        config.rules.insert(id.to_owned(), Level::Warning.into());
    }
    for id in [
        "orchestral/range",
        "rhythm/strong-boundary",
        "rhythm/beam-boundary",
        "rhythm/rest-grouping",
        "spelling/melodic-interval",
        "spelling/chromatic-direction",
        "spelling/accidental-churn",
        "voice/secondary-without-primary",
        "voice/empty-voice",
        "voice/stray-rest",
    ] {
        config.rules.insert(id.to_owned(), Level::Info.into());
    }
    for id in [
        "slur/tie-interaction",
        "orchestral/string-stops",
        "orchestral/trombone-glissando",
        "voice/blank-measure",
    ] {
        config.rules.insert(id.to_owned(), Level::Off.into());
    }
    config
}

fn default_bundle() -> Config {
    let mut config = recommended();
    config.overlay(orchestra());
    config
}

fn traditional() -> Config {
    let mut config = default_bundle();
    config.overlay(rules(vec![
        (
            "instrument/transposition",
            json!({ "instruments": {
                "brass.french-horn": [
                    interval(-4, -7), interval(-1, -2), interval(-2, -3),
                    interval(-3, -5), interval(-3, -6), interval(-5, -8),
                    interval(-5, -9), interval(-6, -10), interval(-7, -12),
                    interval(0, 0)
                ],
                "brass.trumpet.bflat": [
                    interval(-1, -2), interval(0, 0), interval(1, 2),
                    interval(2, 3), interval(2, 4), interval(3, 5), interval(-2, -3)
                ]
            }}),
        ),
        (
            "instrument/transposed-key",
            json!({ "allowNoKeyFor": ["brass.french-horn", "brass.trumpet.bflat", "brass.trumpet.c"] }),
        ),
    ]));
    config
}

fn modern() -> Config {
    let mut config = default_bundle();
    config.overlay(rules(vec![(
        "instrument/transposition",
        json!({ "instruments": {
            "brass.trumpet.c": [interval(0, 0)]
        }}),
    )]));
    config.rules.insert(
        "slur/tie-interaction".to_owned(),
        RuleSetting {
            level: Some(Level::Warning),
            options: json!({ "endpoint": "tie-end" }),
            ..RuleSetting::default()
        },
    );
    config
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
