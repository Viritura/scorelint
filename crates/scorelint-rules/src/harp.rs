use serde::Deserialize;
use serde_json::Value;

use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::{Finding, Suggestion};
use scorelint_core::model::{Fact, GlissandoStyle, Score};
use scorelint_core::rules::validate_typed;
use scorelint_core::{Rule, RuleResult};

pub struct HarpGlissandoStyleRule;
const ID: &str = "harp/glissando-style";

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Options {
    style: GlissandoStyle,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            style: GlissandoStyle::Wavy,
        }
    }
}

impl Rule for HarpGlissandoStyleRule {
    fn id(&self) -> &'static str {
        ID
    }

    fn default_level(&self) -> Level {
        Level::Warning
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Instrument, Fact::GlissandoStyles]
    }

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<Options>(options)?;
        if options
            .get("style")
            .is_some_and(|style| style != "straight" && style != "wavy")
        {
            return Err("style must be straight or wavy".to_owned());
        }
        Ok(())
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(ID, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let Some((instrument, source)) = config.instrument(part) else {
                result.skipped.push(format!(
                    "{}: no instrument identity is available for the harp style check",
                    part.id
                ));
                continue;
            };
            if instrument != "pluck.harp" {
                continue;
            }
            if part.glissando_marks.is_empty() {
                let unavailable = score.limitations.iter().any(|limit| {
                    limit.fact == Fact::GlissandoStyles
                        && limit.part_id.as_deref().is_none_or(|id| id == part.id)
                });
                if !unavailable {
                    result.examined += 1;
                }
                continue;
            }
            let options: Options = config.options(ID, Some(&part.id));
            for mark in &part.glissando_marks {
                let Some(style) = mark.style else {
                    result.skipped.push(format!(
                        "{}: a glissando's saved or inherited line style is unavailable",
                        part.id
                    ));
                    continue;
                };
                result.examined += 1;
                if style == options.style {
                    continue;
                }
                let mut finding = Finding::new(
                    ID,
                    "notation",
                    format!(
                        "Harp glissando uses a {} line instead of the configured {} style",
                        style.name(),
                        options.style.name()
                    ),
                    mark.location.clone(),
                );
                finding.assumptions = vec![
                    source.to_owned(),
                    "line style follows the configured house style, not a universal prohibition"
                        .to_owned(),
                ];
                finding.suggestion = Some(Suggestion {
                    description: format!(
                        "Use a {} line for this harp glissando.",
                        options.style.name()
                    ),
                    edit: None,
                });
                result.findings.push(finding);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{part, score};
    use scorelint_core::analyze_with_rules;
    use scorelint_core::model::{GlissandoMark, Instrument, InstrumentSource, SourceLocation};
    use scorelint_core::CoverageStatus;

    fn example() -> Score {
        let mut p = part("p", Vec::new());
        p.instrument = Some(Instrument {
            sound_id: "pluck.harp".to_owned(),
            source: InstrumentSource::Explicit,
        });
        p.glissando_marks = [Some(GlissandoStyle::Straight), Some(GlissandoStyle::Wavy)]
            .into_iter()
            .enumerate()
            .map(|(i, style)| {
                let mut location = SourceLocation::new(format!("gliss-{i}"));
                location.part_id = Some("p".to_owned());
                GlissandoMark { style, location }
            })
            .collect();
        score(vec![p])
    }

    #[test]
    fn defaults_to_wavy_and_supports_global_and_part_preferences() {
        for (config, selector) in [
            ("{}", "gliss-0"),
            (
                r#"{"rules":{"harp/glissando-style":{"options":{"style":"straight"}}}}"#,
                "gliss-1",
            ),
            (
                r#"{"rules":{"harp/glissando-style":{"options":{"style":"straight"}}},"parts":{"p":{"rules":{"harp/glissando-style":{"options":{"style":"wavy"}}}}}}"#,
                "gliss-0",
            ),
        ] {
            let config = serde_json::from_str(config).unwrap();
            let report =
                analyze_with_rules(&example(), &config, &[&HarpGlissandoStyleRule]).unwrap();
            assert_eq!(report.findings.len(), 1);
            assert_eq!(report.findings[0].location.selector, selector);
            assert!(report.findings[0].suggestion.is_some());
        }
    }

    #[test]
    fn respects_part_identity_overrides_and_disable() {
        let mut score = example();
        score.parts[0].instrument.as_mut().unwrap().sound_id = "strings.violin".to_owned();
        assert!(
            analyze_with_rules(&score, &Config::default(), &[&HarpGlissandoStyleRule])
                .unwrap()
                .findings
                .is_empty()
        );
        let config =
            serde_json::from_str(r#"{"parts":{"p":{"instrument":"pluck.harp"}}}"#).unwrap();
        assert_eq!(
            analyze_with_rules(&score, &config, &[&HarpGlissandoStyleRule])
                .unwrap()
                .findings
                .len(),
            1
        );
        let config = serde_json::from_str(
            r#"{"parts":{"p":{"instrument":"pluck.harp","rules":{"harp/glissando-style":"off"}}}}"#,
        )
        .unwrap();
        assert!(
            analyze_with_rules(&score, &config, &[&HarpGlissandoStyleRule])
                .unwrap()
                .findings
                .is_empty()
        );
    }

    #[test]
    fn unknown_styles_are_incomplete_not_assumed_straight_or_wavy() {
        let mut score = example();
        for mark in &mut score.parts[0].glissando_marks {
            mark.style = None;
        }
        let report =
            analyze_with_rules(&score, &Config::default(), &[&HarpGlissandoStyleRule]).unwrap();
        assert!(report.findings.is_empty());
        assert_eq!(report.coverage[0].status, CoverageStatus::NotChecked);
    }

    #[test]
    fn rejects_unsupported_preferences_and_unknown_options() {
        for options in [
            serde_json::json!({"style":"dashed"}),
            serde_json::json!({"style":"zigzag"}),
            serde_json::json!({"style":true}),
            serde_json::json!({"prefer":"straight"}),
        ] {
            assert!(HarpGlissandoStyleRule.validate_options(&options).is_err());
        }
    }
}
