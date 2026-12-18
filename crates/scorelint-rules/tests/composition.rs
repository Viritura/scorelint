use scorelint_core::config::ConfigError;
use scorelint_core::model::{Part, Tie};
use scorelint_core::pitch::{Pitch, Step};
use scorelint_core::{
    analyze_with_rules, AnalysisError, Config, CoverageStatus, Fact, Finding, Level, Rule,
    RuleResult, Score, Severity, SourceLocation,
};
use scorelint_rules::{builtin_rules, TiePitchRule};

fn score() -> Score {
    Score {
        source_format: "test".to_owned(),
        source_sha256: None,
        parts: ["p1", "p2"]
            .into_iter()
            .map(|id| {
                let mut location = SourceLocation::new(id);
                location.part_id = Some(id.to_owned());
                let mut target = location.clone();
                target.selector = format!("{id}/end");
                Part {
                    id: id.to_owned(),
                    name: None,
                    instrument: None,
                    transposition: None,
                    location: location.clone(),
                    measures: Vec::new(),
                    glissandi: Vec::new(),
                    slurs: None,
                    shares_staff: false,
                    ties: vec![Tie {
                        ordinary: true,
                        start_midi: Some(68),
                        end_midi: Some(68),
                        start_written: Some(Pitch {
                            step: Step::G,
                            alter: 1,
                            octave: 4,
                        }),
                        end_written: Some(Pitch {
                            step: Step::A,
                            alter: -1,
                            octave: 4,
                        }),
                        location,
                        target,
                    }],
                }
            })
            .collect(),
        limitations: Vec::new(),
    }
}

#[test]
fn selected_rule_uses_scoped_options_without_loading_unrelated_preset_rules() {
    let score = score();
    let rules: &[&dyn Rule] = &[&TiePitchRule];
    let report = analyze_with_rules(&score, &Config::default(), rules).unwrap();
    assert!(report.findings.is_empty());
    assert_eq!(report.coverage.len(), 1);
    assert_eq!(report.coverage[0].status, CoverageStatus::Checked);

    let config: Config = serde_json::from_str(
        r#"{
            "rules": {"rhythm/tie-pitch": {
                "level": "error", "options": {"allowEnharmonic": false}
            }},
            "parts": {
                "p1": {"rules": {"rhythm/tie-pitch": "info"}},
                "p2": {"rules": {"rhythm/tie-pitch": {
                    "options": {"allowEnharmonic": true}
                }}}
            }
        }"#,
    )
    .unwrap();
    let report = analyze_with_rules(&score, &config, rules).unwrap();
    assert_eq!(report.findings.len(), 1);
    let finding = &report.findings[0];
    assert_eq!(finding.rule_id, "rhythm/tie-pitch");
    assert_eq!(finding.severity, Severity::Info);
    assert_eq!(finding.location.part_id.as_deref(), Some("p1"));
    assert_eq!(finding.related_locations[0].selector, "p1/end");
    assert_eq!(report.coverage[0].status, CoverageStatus::Checked);
}

#[test]
fn rule_selection_still_rejects_explicit_unknown_rules_and_invalid_options() {
    let rules: &[&dyn Rule] = &[&TiePitchRule];
    let unknown: Config = serde_json::from_str(r#"{"rules":{"orchestral/clef":"off"}}"#).unwrap();
    assert!(matches!(
        analyze_with_rules(&score(), &unknown, rules),
        Err(AnalysisError::Config(ConfigError::UnknownRule { .. }))
    ));

    for configured in [
        r#"{"parts":{"p1":{"rules":{"rhythm/tie-pitch":{"options":{"allowEnharmonic":"yes"}}}}}}"#,
        r#"{"plugins":{"custom/check":{"command":"unused"}},"rules":{"custom/check":{"options":{"threshold":1}}}}"#,
        r#"{"plugins":{"custom/check":{"command":"unused"}},"parts":{"p1":{"rules":{"custom/check":{"options":{"threshold":1}}}}}}"#,
    ] {
        let config: Config = serde_json::from_str(configured).unwrap();
        assert!(matches!(
            analyze_with_rules(&score(), &config, rules),
            Err(AnalysisError::Config(ConfigError::InvalidOptions { .. }))
        ));
    }
}

struct MissingPartNameRule;

impl Rule for MissingPartNameRule {
    fn id(&self) -> &'static str {
        "custom/missing-part-name"
    }

    fn default_level(&self) -> Level {
        Level::Warning
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[]
    }

    fn check(&self, score: &Score, _: &Config) -> RuleResult {
        RuleResult {
            examined: score.parts.len(),
            findings: score
                .parts
                .iter()
                .filter(|part| part.name.is_none())
                .map(|part| {
                    Finding::new(
                        self.id(),
                        "setup",
                        "Part has no name",
                        part.location.clone(),
                    )
                })
                .collect(),
            skipped: Vec::new(),
        }
    }
}

#[test]
fn custom_rules_extend_the_default_pack_through_the_same_runner() {
    let mut rules = builtin_rules();
    rules.push(Box::new(MissingPartNameRule));
    let refs: Vec<&dyn Rule> = rules.iter().map(|rule| rule.as_ref()).collect();
    let config: Config =
        serde_json::from_str(r#"{"parts":{"p2":{"rules":{"custom/missing-part-name":"off"}}}}"#)
            .unwrap();
    let report = analyze_with_rules(&score(), &config, &refs).unwrap();
    assert_eq!(report.findings.len(), 1);
    let finding = &report.findings[0];
    assert_eq!(finding.rule_id, "custom/missing-part-name");
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(finding.location.part_id.as_deref(), Some("p1"));
    let coverage = report.coverage.last().unwrap();
    assert_eq!(coverage.rule_id, "custom/missing-part-name");
    assert_eq!(coverage.status, CoverageStatus::Checked);
}
