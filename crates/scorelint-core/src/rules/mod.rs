mod clefs;
mod instrument;
mod range;
mod rhythm;
mod spelling;
mod stops;
#[cfg(test)]
pub(crate) mod test_support;
mod ties;
mod trombone;
mod voices;

use std::collections::BTreeSet;

use serde::de::DeserializeOwned;
use serde_json::Value;
use thiserror::Error;

use crate::config::{Config, ConfigError, Level};
use crate::diagnostic::{Coverage, CoverageStatus, Finding, Report, SuppressedFinding};
use crate::model::{Fact, Score};

/// An in-process rule can be provided by any Rust host without a source adapter.
pub trait Rule: Send + Sync {
    fn id(&self) -> &'static str;
    fn default_level(&self) -> Level;
    fn required_facts(&self) -> &'static [Fact];
    fn check(&self, score: &Score, config: &Config) -> RuleResult;

    /// Check merged options at one scope. Rules without options accept none.
    fn validate_options(&self, options: &Value) -> Result<(), String> {
        match options {
            Value::Null => Ok(()),
            Value::Object(map) if map.is_empty() => Ok(()),
            _ => Err("this rule has no options".to_owned()),
        }
    }
}

/// Validate options by deserializing them into the rule's options type.
pub(crate) fn validate_typed<T: DeserializeOwned>(options: &Value) -> Result<(), String> {
    if options.is_null() {
        return Ok(());
    }
    serde_json::from_value::<T>(options.clone())
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[derive(Default)]
pub struct RuleResult {
    pub findings: Vec<Finding>,
    /// Number of relevant parts or passages actually evaluated.
    pub examined: usize,
    pub skipped: Vec<String>,
}

#[derive(Debug, Error)]
pub enum AnalysisError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("duplicate rule ID {0:?}")]
    DuplicateRule(String),
}

pub fn builtin_rules() -> Vec<Box<dyn Rule>> {
    vec![
        Box::new(clefs::ClefRule),
        Box::new(instrument::TranspositionRule),
        Box::new(instrument::TransposedKeyRule),
        Box::new(range::RangeRule),
        Box::new(stops::StringStopsRule),
        Box::new(trombone::TromboneGlissRule),
        Box::new(rhythm::MidBarRule),
        Box::new(rhythm::BeamRule),
        Box::new(ties::TiePitchRule),
        Box::new(spelling::ChromaticRule),
        Box::new(spelling::ChurnRule),
        Box::new(spelling::MelodicIntervalRule),
        Box::new(voices::SecondaryWithoutPrimaryRule),
        Box::new(voices::StrayRestRule),
    ]
}

pub fn analyze(score: &Score, config: &Config) -> Result<Report, AnalysisError> {
    let rules = builtin_rules();
    let refs: Vec<&dyn Rule> = rules.iter().map(|rule| rule.as_ref()).collect();
    analyze_with_rules(score, config, &refs)
}

pub fn analyze_with_rules(
    score: &Score,
    config: &Config,
    rules: &[&dyn Rule],
) -> Result<Report, AnalysisError> {
    let mut ids = BTreeSet::new();
    for rule in rules {
        if !ids.insert(rule.id()) {
            return Err(AnalysisError::DuplicateRule(rule.id().to_owned()));
        }
    }
    config.validate(&ids.iter().copied().collect::<Vec<_>>())?;
    let config = &config.effective()?;
    validate_options(config, rules)?;

    let mut findings = Vec::new();
    let mut coverage = Vec::new();
    for rule in rules {
        let any_enabled = if score.parts.is_empty() {
            config.level(rule.id(), None, rule.default_level()) != Level::Off
        } else {
            score.parts.iter().any(|part| {
                config.level(rule.id(), Some(&part.id), rule.default_level()) != Level::Off
            })
        };
        if !any_enabled {
            coverage.push(Coverage {
                rule_id: rule.id().to_owned(),
                status: CoverageStatus::Disabled,
                reasons: Vec::new(),
            });
            continue;
        }

        let result = rule.check(score, config);
        for mut finding in result.findings {
            let level = config.level(
                rule.id(),
                finding.location.part_id.as_deref(),
                rule.default_level(),
            );
            let level = match (level, finding.level) {
                (Level::Off, _) | (_, None) => level,
                (_, Some(policy)) => policy,
            };
            if let Some(severity) = level.severity() {
                finding.rule_id = rule.id().to_owned();
                finding.severity = severity;
                findings.push(finding);
            }
        }
        let mut reasons = result.skipped;
        for limitation in &score.limitations {
            if rule.required_facts().contains(&limitation.fact)
                && config.level(
                    rule.id(),
                    limitation.part_id.as_deref(),
                    rule.default_level(),
                ) != Level::Off
            {
                reasons.push(limitation.message.clone());
            }
        }
        reasons.sort();
        reasons.dedup();
        if result.examined == 0 && reasons.is_empty() {
            reasons.push("No applicable material was available".to_owned());
        }
        let status = if reasons.is_empty() {
            CoverageStatus::Checked
        } else if result.examined == 0 {
            CoverageStatus::NotChecked
        } else {
            CoverageStatus::Partial
        };
        coverage.push(Coverage {
            rule_id: rule.id().to_owned(),
            status,
            reasons,
        });
    }

    let mut report = Report {
        schema_version: 1,
        source_format: score.source_format.clone(),
        source_sha256: score.source_sha256.clone(),
        findings,
        suppressed: Vec::new(),
        unmatched_ignores: Vec::new(),
        coverage,
        limitations: score.limitations.clone(),
    };
    apply_ignores(score, config, &mut report);
    Ok(report)
}

/// Check each rule's options at every scope, and reject options on rules
/// that are not built in: plugin options belong in `plugins.<id>.options`.
fn validate_options(config: &Config, rules: &[&dyn Rule]) -> Result<(), ConfigError> {
    let invalid = |rule: &str, scope: String, message: String| ConfigError::InvalidOptions {
        rule: rule.to_owned(),
        scope,
        message,
    };
    let has_options = |setting: &crate::config::RuleSetting| !setting.options.is_null();
    let mut scopes = vec![None];
    scopes.extend(config.parts.keys().map(|id| Some(id.as_str())));
    for rule in rules {
        for part in &scopes {
            rule.validate_options(&config.raw_options(rule.id(), *part))
                .map_err(|message| {
                    invalid(
                        rule.id(),
                        part.map_or_else(String::new, |id| format!(" in part {id:?}")),
                        message,
                    )
                })?;
        }
    }
    let known = |id: &str| rules.iter().any(|rule| rule.id() == id);
    for (id, setting) in &config.rules {
        if has_options(setting) && !known(id) {
            return Err(invalid(
                id,
                String::new(),
                "options for plugins belong in plugins.<id>.options".to_owned(),
            ));
        }
    }
    for (part, part_config) in &config.parts {
        for (id, setting) in &part_config.rules {
            if has_options(setting) && !known(id) {
                return Err(invalid(
                    id,
                    format!(" in part {part:?}"),
                    "options for plugins belong in plugins.<id>.options".to_owned(),
                ));
            }
        }
    }
    Ok(())
}

/// Keep ignored findings visible and report stale or unmatched entries.
pub fn apply_ignores(score: &Score, config: &Config, report: &mut Report) {
    let mut matched = vec![false; config.ignore.len()];
    let matches = |finding: &Finding, entry: &crate::config::Ignore| {
        finding.rule_id == entry.rule
            && finding.location.selector == entry.selector
            && score
                .source_sha256
                .as_ref()
                .is_some_and(|digest| digest.eq_ignore_ascii_case(&entry.source_sha256))
    };
    for suppressed in &report.suppressed {
        for (index, entry) in config.ignore.iter().enumerate() {
            if matches(&suppressed.finding, entry) {
                matched[index] = true;
            }
        }
    }
    report.findings.retain(|finding| {
        let Some((index, entry)) = config
            .ignore
            .iter()
            .enumerate()
            .find(|(_, entry)| matches(finding, entry))
        else {
            return true;
        };
        matched[index] = true;
        report.suppressed.push(SuppressedFinding {
            finding: finding.clone(),
            reason: entry.reason.clone(),
        });
        false
    });
    report.unmatched_ignores = config
        .ignore
        .iter()
        .zip(matched)
        .filter(|(_, matched)| !matched)
        .map(|(entry, _)| entry.clone())
        .collect();
}
