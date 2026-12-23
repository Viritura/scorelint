use serde::Deserialize;
use serde_json::Value;

use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::{Finding, MessageTemplate};
use scorelint_core::model::{Fact, Score, Tie};

use scorelint_core::rules::validate_typed;
use scorelint_core::{Rule, RuleResult};

pub struct TiePitchRule;

const TIE_PITCH: &str = "rhythm/tie-pitch";

const DIFFERENT_PITCH: MessageTemplate =
    MessageTemplate::new("differentPitch", "A tie links {{from}} to {{to}}");
const ENHARMONIC: MessageTemplate = MessageTemplate::new(
    "enharmonic",
    "A tie links {{from}} to its enharmonic {{to}}",
);

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct TieOptions {
    allow_enharmonic: bool,
}

impl Default for TieOptions {
    fn default() -> Self {
        Self {
            allow_enharmonic: true,
        }
    }
}

fn describe(midi: Option<i16>, written: Option<scorelint_core::pitch::Pitch>) -> String {
    match (written, midi) {
        (Some(pitch), _) => pitch.to_string(),
        (None, Some(midi)) => format!("MIDI {midi}"),
        (None, None) => "an unknown pitch".to_owned(),
    }
}

/// The finding template and its data, or None when the tie joins the same pitch.
fn mismatch(
    tie: &Tie,
    allow_enharmonic: bool,
) -> Option<(&'static MessageTemplate, [(&'static str, String); 2])> {
    let data = || {
        [
            ("from", describe(tie.start_midi, tie.start_written)),
            ("to", describe(tie.end_midi, tie.end_written)),
        ]
    };
    match (tie.start_midi, tie.end_midi) {
        (Some(a), Some(b)) if a != b => Some((&DIFFERENT_PITCH, data())),
        (Some(_), Some(_)) if !allow_enharmonic => {
            let (Some(a), Some(b)) = (tie.start_written, tie.end_written) else {
                return None;
            };
            (a != b).then(|| (&ENHARMONIC, data()))
        }
        _ => None,
    }
}

impl Rule for TiePitchRule {
    fn id(&self) -> &'static str {
        TIE_PITCH
    }

    fn description(&self) -> Option<&'static str> {
        Some("Flags ties that connect notes of different pitches.")
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::TieEndpoints, Fact::SoundingPitch]
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[DIFFERENT_PITCH, ENHARMONIC]
    }

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<TieOptions>(options)
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(TIE_PITCH, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let options: TieOptions = config.options(TIE_PITCH, Some(&part.id));
            let tied = part
                .measures
                .iter()
                .flat_map(|m| &m.events)
                .flat_map(|e| &e.notes)
                .any(|n| n.tied);
            // Tied notes without paired endpoints leave nothing to check; the
            // adapter's limitation explains why.
            if tied && part.ties.is_empty() {
                continue;
            }
            result.examined += 1;
            for tie in &part.ties {
                if tie.start_midi.is_none() || tie.end_midi.is_none() {
                    result.skipped.push(format!(
                        "{}: some tied notes have no known sounding pitch",
                        part.id
                    ));
                    continue;
                }
                let Some((template, data)) = mismatch(tie, options.allow_enharmonic) else {
                    continue;
                };
                let mut finding = Finding::from_template(
                    TIE_PITCH,
                    "correctness",
                    template,
                    data,
                    tie.location.clone(),
                );
                finding.related_locations.push(tie.target.clone());
                result.findings.push(finding);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze;
    use crate::test_support::{part, score};
    use scorelint_core::model::SourceLocation;
    use scorelint_core::pitch::{Pitch, Step};

    fn tie(from: Pitch, to: Pitch) -> Tie {
        Tie {
            ordinary: true,
            start_midi: Some(from.midi()),
            end_midi: Some(to.midi()),
            start_written: Some(from),
            end_written: Some(to),
            location: SourceLocation::new("start"),
            target: SourceLocation::new("end"),
        }
    }

    fn messages(config: &str, ties: Vec<Tie>) -> Vec<String> {
        let mut part = part("p", Vec::new());
        part.ties = ties;
        let config: Config = serde_json::from_str(config).unwrap();
        analyze(&score(vec![part]), &config)
            .unwrap()
            .findings
            .into_iter()
            .filter(|f| f.rule_id == TIE_PITCH)
            .map(|f| f.message)
            .collect()
    }

    #[test]
    fn ties_must_join_one_pitch() {
        let p = |step, alter| Pitch {
            step,
            alter,
            octave: 4,
        };
        let ties = || {
            vec![
                tie(p(Step::C, 0), p(Step::D, 0)),
                tie(p(Step::G, 1), p(Step::A, -1)),
                tie(p(Step::E, 0), p(Step::E, 0)),
            ]
        };
        assert_eq!(messages("{}", ties()), ["A tie links C4 to D4"]);
        let strict = r#"{"rules": {"rhythm/tie-pitch": {"options": {"allowEnharmonic": false}}}}"#;
        assert_eq!(
            messages(strict, ties()),
            [
                "A tie links C4 to D4",
                "A tie links G#4 to its enharmonic Ab4"
            ]
        );
    }
}
