use crate::config::{Config, Level};
use crate::diagnostic::Finding;
use crate::model::{Fact, Score};

use super::{Rule, RuleResult};

pub struct ClefRule;
const ID: &str = "orchestral/clef";

fn standard_clefs(instrument: &str) -> Option<&'static [&'static str]> {
    match instrument {
        "strings.violin" => Some(&["treble"]),
        "strings.viola" => Some(&["alto", "treble"]),
        "strings.cello" => Some(&["bass", "tenor", "treble"]),
        "strings.contrabass" => Some(&["bass", "treble"]),
        _ => None,
    }
}

fn clef_name(sign: &str, position: i32) -> Option<&'static str> {
    match (sign, position) {
        ("G", -2) => Some("treble"),
        ("F", 2) => Some("bass"),
        ("C", 0) => Some("alto"),
        ("C", 2) => Some("tenor"),
        _ => None,
    }
}

impl Rule for ClefRule {
    fn id(&self) -> &'static str {
        ID
    }

    fn default_level(&self) -> Level {
        Level::Warning
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Instrument, Fact::Clef]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(ID, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let configured = config.part(&part.id).and_then(|p| p.allowed_clefs.as_ref());
            let identity = config.instrument(part);
            let defaults = identity.and_then(|(id, _)| standard_clefs(id));
            if configured.is_none() && identity.is_none() {
                result
                    .skipped
                    .push(format!("{}: instrument identity is unknown", part.id));
                continue;
            }
            if configured.is_none() && defaults.is_none() {
                result.examined += 1;
                continue;
            }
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
            for clef in clefs {
                let name = clef_name(&clef.sign, clef.staff_position);
                let allowed = match (configured, name) {
                    (Some(list), Some(name)) => list.iter().any(|item| item == name),
                    (None, Some(name)) => defaults.is_some_and(|list| list.contains(&name)),
                    _ => false,
                };
                if allowed {
                    continue;
                }
                let displayed = name.map(str::to_owned).unwrap_or_else(|| {
                    format!("{} clef at position {}", clef.sign, clef.staff_position)
                });
                let mut finding = Finding::new(
                    ID,
                    "convention",
                    format!("{displayed} is not in this part's configured clef convention"),
                    clef.location.clone(),
                );
                finding.assumptions.push(
                    if configured.is_some() {
                        "clef policy supplied by configuration"
                    } else {
                        "built-in orchestral string clef convention"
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
