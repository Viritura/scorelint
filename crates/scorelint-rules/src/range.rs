use scorelint_core::config::{Config, Level, PitchRange};
use scorelint_core::diagnostic::Finding;
use scorelint_core::model::{Fact, Score};

use scorelint_core::{Rule, RuleResult};

pub struct RangeRule;
const ID: &str = "orchestral/range";

fn standard_range(id: &str) -> Option<PitchRange> {
    let (min_midi, max_midi) = match id {
        "strings.violin" => (55, 105),
        "strings.viola" => (48, 88),
        "strings.cello" => (36, 88),
        "strings.contrabass" => (28, 67),
        "brass.trombone" | "brass.trombone.tenor" => (40, 77),
        _ => return None,
    };
    Some(PitchRange { min_midi, max_midi })
}

impl Rule for RangeRule {
    fn id(&self) -> &'static str {
        ID
    }

    fn default_level(&self) -> Level {
        Level::Info
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Instrument, Fact::SoundingPitch]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(ID, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let configured = config.part(&part.id).and_then(|p| p.range.as_ref());
            let identity = config.instrument(part);
            let fallback = identity.and_then(|(id, _)| standard_range(id));
            let Some(range) = configured.or(fallback.as_ref()) else {
                result
                    .skipped
                    .push(format!("{}: no instrument range is available", part.id));
                continue;
            };
            result.examined += 1;
            for note in part
                .measures
                .iter()
                .flat_map(|m| &m.events)
                .flat_map(|event| &event.notes)
            {
                let Some(midi) = note.sounding_midi else {
                    result.skipped.push(format!(
                        "{}: some sounding pitches are unavailable",
                        part.id
                    ));
                    continue;
                };
                if midi >= range.min_midi && midi <= range.max_midi {
                    continue;
                }
                let mut finding = Finding::new(
                    ID,
                    "playability",
                    format!(
                        "Sounding MIDI pitch {midi} is outside the configured range {}-{}",
                        range.min_midi, range.max_midi
                    ),
                    note.location.clone(),
                );
                finding.assumptions.push(
                    if configured.is_some() {
                        "range supplied by configuration"
                    } else {
                        "approximate built-in range, not an absolute physical limit"
                    }
                    .to_owned(),
                );
                if let Some((_, source)) = identity {
                    finding.assumptions.push(source.to_owned());
                }
                result.findings.push(finding);
            }
        }
        result
    }
}
