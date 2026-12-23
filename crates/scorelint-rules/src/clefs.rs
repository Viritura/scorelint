use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use scorelint_core::clef;
use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::{Finding, MessageTemplate};
use scorelint_core::model::{Fact, Score};

use scorelint_core::rules::validate_typed;
use scorelint_core::{Rule, RuleResult};

pub struct ClefRule;
const ID: &str = "orchestral/clef";

const NOT_IN_CONVENTION: MessageTemplate = MessageTemplate::new(
    "notInConvention",
    "{{clef}} is not in this part's clef convention",
);

/// Clef name to level; `off` allows the clef.
type ClefPolicy = BTreeMap<String, Level>;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct ClefOptions {
    /// Policies per sound ID, usually supplied by a preset.
    instruments: BTreeMap<String, ClefPolicy>,
    /// Entries that override the instrument policy for the configured scope.
    clefs: Option<ClefPolicy>,
}

impl Rule for ClefRule {
    fn id(&self) -> &'static str {
        ID
    }

    fn description(&self) -> Option<&'static str> {
        Some("Flags clefs that are unusual or disallowed for the instrument.")
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Instrument, Fact::Clef]
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[NOT_IN_CONVENTION]
    }

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<ClefOptions>(options)?;
        let options: ClefOptions = serde_json::from_value(options.clone()).unwrap_or_default();
        let policies = options.instruments.values().chain(options.clefs.as_ref());
        for name in policies.flat_map(BTreeMap::keys) {
            if !clef::NAMES.contains(&name.as_str()) {
                return Err(format!(
                    "unknown clef {name:?}; expected one of {}",
                    clef::NAMES.join(", ")
                ));
            }
        }
        Ok(())
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(ID, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let options: ClefOptions = config.options(ID, Some(&part.id));
            let identity = config.instrument(part);
            let allowed = config.part(&part.id).and_then(|p| p.allowed_clefs.as_ref());
            let mut policy = match allowed {
                Some(list) => Some(list.iter().map(|name| (name.clone(), Level::Off)).collect()),
                None => identity.and_then(|(id, _)| options.instruments.get(id).cloned()),
            };
            let configured = allowed.is_some() || options.clefs.is_some();
            if let Some(overrides) = options.clefs {
                policy.get_or_insert_with(ClefPolicy::new).extend(overrides);
            }
            let Some(policy) = policy else {
                if identity.is_none() {
                    result
                        .skipped
                        .push(format!("{}: instrument identity is unknown", part.id));
                } else {
                    result.examined += 1;
                }
                continue;
            };
            let clefs = part
                .measures
                .iter()
                .flat_map(|m| &m.clefs)
                .collect::<Vec<_>>();
            if clefs.is_empty() {
                result
                    .skipped
                    .push(format!("{}: no explicit clef was available", part.id));
                continue;
            }
            result.examined += 1;
            for change in clefs {
                let name = clef::name(change);
                let level = name.as_ref().and_then(|name| policy.get(name)).copied();
                if level == Some(Level::Off) {
                    continue;
                }
                let displayed = name.unwrap_or_else(|| {
                    format!("{} clef at position {}", change.sign, change.staff_position)
                });
                let mut finding = Finding::from_template(
                    ID,
                    "convention",
                    &NOT_IN_CONVENTION,
                    [("clef", displayed)],
                    change.location.clone(),
                );
                finding.level = level;
                finding.assumptions.push(if configured {
                    "clef policy supplied by configuration".to_owned()
                } else {
                    "clef convention from the active preset or configuration".to_owned()
                });
                if let Some((_, source)) = identity {
                    finding.assumptions.push(source.to_owned());
                }
                result.findings.push(finding);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use crate::analyze;
    use crate::test_support::{measure, part, score};
    use scorelint_core::config::Config;
    use scorelint_core::diagnostic::Severity;
    use scorelint_core::model::{ClefChange, Instrument, InstrumentSource, Score};
    use scorelint_core::Time;

    fn string_part(
        id: &str,
        sound_id: &str,
        clefs: &[(&str, i32, i8)],
    ) -> scorelint_core::model::Part {
        let mut part = part(id, vec![measure(0, Vec::new())]);
        part.instrument = Some(Instrument {
            sound_id: sound_id.to_owned(),
            source: InstrumentSource::Explicit,
        });
        part.measures[0].clefs = clefs
            .iter()
            .enumerate()
            .map(|(index, (sign, position, octave))| ClefChange {
                sign: (*sign).to_owned(),
                staff_position: *position,
                octave: *octave,
                staff: 1,
                start: Time::new(index as i64, 4),
                location: scorelint_core::SourceLocation::new(format!("{id}/clef/{index}")),
            })
            .collect();
        part
    }

    fn findings(score: &Score, config: &str) -> Vec<(String, Severity)> {
        let config: Config = serde_json::from_str(config).unwrap();
        analyze(score, &config)
            .unwrap()
            .findings
            .into_iter()
            .filter(|f| f.rule_id == "orchestral/clef")
            .map(|f| (f.location.selector, f.severity))
            .collect()
    }

    #[test]
    fn orchestra_preset_levels_each_clef() {
        let score = score(vec![
            string_part(
                "va",
                "strings.viola",
                &[("C", 0, 0), ("G", -2, 0), ("F", 2, 0)],
            ),
            string_part(
                "vc",
                "strings.cello",
                &[("F", 2, 0), ("C", 2, 0), ("C", 0, 0)],
            ),
            string_part("cb", "strings.contrabass", &[("C", 2, 0)]),
            string_part("vn", "strings.violin", &[("G", -2, 1)]),
        ]);
        assert_eq!(
            findings(&score, "{}"),
            vec![
                ("va/clef/2".to_owned(), Severity::Error),
                ("vc/clef/2".to_owned(), Severity::Warning),
                ("cb/clef/0".to_owned(), Severity::Warning),
                ("vn/clef/0".to_owned(), Severity::Warning),
            ]
        );
    }

    #[test]
    fn part_and_house_style_overrides() {
        let score = score(vec![
            string_part("cb", "strings.contrabass", &[("C", 2, 0)]),
            string_part("vc", "strings.cello", &[("C", 0, 0)]),
        ]);
        let config = r#"{
            "rules": {"orchestral/clef": {"options": {"instruments": {"strings.cello": {"alto": "error"}}}}},
            "parts": {"cb": {"rules": {"orchestral/clef": {"options": {"clefs": {"tenor": "off"}}}}}}
        }"#;
        assert_eq!(
            findings(&score, config),
            vec![("vc/clef/0".to_owned(), Severity::Error)]
        );
        assert!(findings(&score, r#"{"rules": {"orchestral/clef": "off"}}"#).is_empty());
    }

    #[test]
    fn none_preset_checks_only_explicit_policy() {
        let score = score(vec![string_part("va", "strings.viola", &[("F", 2, 0)])]);
        assert!(findings(&score, r#"{"preset": "none"}"#).is_empty());
    }

    #[test]
    fn unknown_clef_names_are_configuration_errors() {
        let score = score(Vec::new());
        let config: Config = serde_json::from_str(
            r#"{"rules": {"orchestral/clef": {"options": {"clefs": {"trebel": "off"}}}}}"#,
        )
        .unwrap();
        assert!(analyze(&score, &config).is_err());
    }
}
