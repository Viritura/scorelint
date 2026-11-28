use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::Finding;
use scorelint_core::model::{Fact, Score, Transposition};

use scorelint_core::rules::validate_typed;
use scorelint_core::{Rule, RuleResult};

pub struct TransposedKeyRule;
pub struct TranspositionRule;

const KEY: &str = "instrument/transposed-key";
const TRANSPOSITION: &str = "instrument/transposition";

/// Accepted transpositions per sound ID, usually supplied by a preset. The
/// first entry is the one named in messages.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct TranspositionOptions {
    instruments: BTreeMap<String, Vec<Transposition>>,
}

#[cfg(test)]
const fn interval(diatonic: i16, chromatic: i16) -> Transposition {
    Transposition {
        diatonic,
        chromatic,
    }
}

fn describe(t: Transposition) -> String {
    if t == Transposition::NONE {
        return "sounds as written".to_owned();
    }
    let steps = t.diatonic.unsigned_abs();
    let octaves = steps / 7;
    let simple = steps % 7;
    let semitones = t.chromatic.unsigned_abs().saturating_sub(12 * octaves);
    const NAMES: [(u16, u16, &str); 14] = [
        (0, 0, "a perfect unison"),
        (0, 1, "an augmented unison"),
        (1, 1, "a minor second"),
        (1, 2, "a major second"),
        (2, 3, "a minor third"),
        (2, 4, "a major third"),
        (3, 5, "a perfect fourth"),
        (3, 6, "an augmented fourth"),
        (4, 6, "a diminished fifth"),
        (4, 7, "a perfect fifth"),
        (5, 8, "a minor sixth"),
        (5, 9, "a major sixth"),
        (6, 10, "a minor seventh"),
        (6, 11, "a major seventh"),
    ];
    let base = NAMES
        .iter()
        .find(|(d, c, _)| *d == simple && *c == semitones)
        .map_or_else(
            || {
                format!(
                    "{} diatonic steps and {} semitones",
                    steps,
                    t.chromatic.abs()
                )
            },
            |(_, _, name)| (*name).to_owned(),
        );
    let size = match (simple, semitones, octaves) {
        (0, 0, 1) => "an octave".to_owned(),
        (0, 0, n) => format!("{n} octaves"),
        (_, _, 0) => base,
        (_, _, 1) => format!("an octave and {base}"),
        (_, _, n) => format!("{n} octaves and {base}"),
    };
    let direction = if t.chromatic < 0 || (t.chromatic == 0 && t.diatonic < 0) {
        "lower"
    } else {
        "higher"
    };
    format!("sounds {size} {direction} than written")
}

/// Choose the enharmonic key with the fewest accidentals.
fn simplest_key(fifths: i16) -> i16 {
    let mut key = fifths.rem_euclid(12);
    if key > 6 {
        key -= 12;
    }
    key
}

fn key_name(fifths: i16) -> String {
    match fifths {
        0 => "no sharps or flats".to_owned(),
        1 => "1 sharp".to_owned(),
        -1 => "1 flat".to_owned(),
        n if n > 0 => format!("{n} sharps"),
        n => format!("{} flats", -n),
    }
}

impl Rule for TransposedKeyRule {
    fn id(&self) -> &'static str {
        KEY
    }

    fn default_level(&self) -> Level {
        Level::Warning
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Key]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(KEY, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let signatures: Vec<_> = part
                .measures
                .iter()
                .flat_map(|measure| &measure.key_signatures)
                .collect();
            if signatures.is_empty() {
                continue;
            }
            let Some(transposition) = part.transposition else {
                result
                    .skipped
                    .push(format!("{}: instrument transposition is unknown", part.id));
                continue;
            };
            if signatures.iter().all(|key| key.concert_fifths.is_none()) {
                result
                    .skipped
                    .push(format!("{}: concert key is unavailable", part.id));
                continue;
            }
            result.examined += 1;
            for key in signatures {
                let Some(concert) = key.concert_fifths else {
                    continue;
                };
                let expected = transposition.written_key(concert);
                if (key.written_fifths - expected).rem_euclid(12) == 0 {
                    continue;
                }
                let expected = simplest_key(expected);
                let shown = key_name(key.written_fifths);
                let message = if key.written_fifths == concert {
                    format!(
                        "Key signature is at concert pitch ({shown}) on a transposing staff; \
                         the written key should have {}",
                        key_name(expected)
                    )
                } else {
                    format!(
                        "Key signature shows {shown}, but the concert key transposed for this \
                         instrument has {}",
                        key_name(expected)
                    )
                };
                let mut finding = Finding::new(KEY, "setup", message, key.location.clone());
                finding
                    .assumptions
                    .push(format!("instrument {}", describe(transposition)));
                if key.implicit {
                    finding.assumptions.push(
                        "no key signature element is present, so the source's default key applies"
                            .to_owned(),
                    );
                }
                result.findings.push(finding);
            }
        }
        result
    }
}

impl Rule for TranspositionRule {
    fn id(&self) -> &'static str {
        TRANSPOSITION
    }

    fn default_level(&self) -> Level {
        Level::Warning
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Instrument]
    }

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<TranspositionOptions>(options)
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(TRANSPOSITION, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let options: TranspositionOptions = config.options(TRANSPOSITION, Some(&part.id));
            let Some((instrument, source)) = config.instrument(part) else {
                result
                    .skipped
                    .push(format!("{}: instrument identity is unknown", part.id));
                continue;
            };
            let Some(transposition) = part.transposition else {
                result
                    .skipped
                    .push(format!("{}: instrument transposition is unknown", part.id));
                continue;
            };
            result.examined += 1;
            let Some(standard) = options
                .instruments
                .get(instrument)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if standard.contains(&transposition) {
                continue;
            }
            let mut finding = Finding::new(
                TRANSPOSITION,
                "setup",
                format!(
                    "Part {}, but {instrument} normally {}",
                    describe(transposition),
                    describe(standard[0])
                ),
                part.location.clone(),
            );
            finding.assumptions.push(source.to_owned());
            finding.assumptions.push(format!(
                "standard transposition from the {} preset or configuration",
                config
                    .preset
                    .as_deref()
                    .unwrap_or(scorelint_core::presets::DEFAULT)
            ));
            result.findings.push(finding);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_compound_transpositions() {
        assert_eq!(
            describe(interval(-1, -2)),
            "sounds a major second lower than written"
        );
        assert_eq!(
            describe(interval(-8, -14)),
            "sounds an octave and a major second lower than written"
        );
        assert_eq!(
            describe(interval(7, 12)),
            "sounds an octave higher than written"
        );
    }

    #[test]
    fn transpositions_follow_the_preset() {
        use crate::{analyze, test_support};
        use scorelint_core::model::{Instrument, InstrumentSource};

        let mut part = test_support::part("tbn", vec![test_support::measure(0, Vec::new())]);
        part.instrument = Some(Instrument {
            sound_id: "brass.trombone".to_owned(),
            source: InstrumentSource::Explicit,
        });
        part.transposition = Some(interval(-8, -14));
        let score = test_support::score(vec![part]);
        let count = |preset: &str| {
            let config: Config = serde_json::from_str(preset).unwrap();
            analyze(&score, &config)
                .unwrap()
                .findings
                .iter()
                .filter(|f| f.rule_id == TRANSPOSITION)
                .count()
        };
        assert_eq!(count("{}"), 1);
        assert_eq!(count(r#"{"preset": "brass-band"}"#), 0);
    }

    #[test]
    fn written_keys_compare_enharmonically() {
        let clarinet = interval(-1, -2);
        assert_eq!(simplest_key(clarinet.written_key(-5)), -3);
        assert_eq!(simplest_key(clarinet.written_key(5)), -5);
        assert_eq!(simplest_key(interval(-7, -12).written_key(3)), 3);
    }
}
