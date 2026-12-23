use std::collections::{BTreeMap, BTreeSet};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use crate::config::{Config, ConfigError, Level};
use crate::diagnostic::{
    corroborate, Coverage, CoverageStatus, Finding, MessageTemplate, Report, SuppressedFinding,
    SCHEMA_VERSION,
};
use crate::model::{Fact, Score};

/// An in-process rule can be provided by any Rust host without a source adapter.
pub trait Rule: Send + Sync {
    fn id(&self) -> &'static str;
    fn default_level(&self) -> Level;
    fn required_facts(&self) -> &'static [Fact];
    fn check(&self, score: &Score, config: &Config) -> RuleResult;

    /// A short, user-facing description of what this rule checks.
    fn description(&self) -> Option<&'static str> {
        None
    }

    /// Whether this rule can suggest edits supported by the MNX proposal writer.
    fn fixable(&self) -> bool {
        false
    }

    /// The rule's message templates. Each finding the rule reports with a
    /// `messageId` must use one of these.
    fn messages(&self) -> &'static [MessageTemplate] {
        &[]
    }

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
pub fn validate_typed<T: DeserializeOwned>(options: &Value) -> Result<(), String> {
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

fn resolve_config(
    config: &Config,
    rules: &[&dyn Rule],
    visit_preset: impl FnMut(&str, &Config),
) -> Result<Config, AnalysisError> {
    let mut ids = BTreeSet::new();
    for rule in rules {
        if !ids.insert(rule.id()) {
            return Err(AnalysisError::DuplicateRule(rule.id().to_owned()));
        }
    }
    config.validate(&ids.iter().copied().collect::<Vec<_>>())?;
    let effective = config.effective_with_presets(visit_preset)?;
    validate_options(&effective, config, rules)?;
    Ok(effective)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCatalog<'a> {
    schema_version: u32,
    kind: &'static str,
    rules: Vec<RuleDescription<'a>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuleDescription<'a> {
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<&'static str>,
    default_level: Level,
    level: Level,
    #[serde(flatten)]
    source: LevelSource,
    fixable: bool,
    part_overrides: Vec<PartOverride>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "levelSource", rename_all = "lowercase")]
enum LevelSource {
    Default,
    Preset { preset: String },
    Config,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PartOverride {
    part_id: String,
    level: Level,
}

/// Describe the supplied rules and declared plugins without analyzing a score.
pub fn describe_rules<'a>(
    config: &'a Config,
    rules: &[&dyn Rule],
) -> Result<RuleCatalog<'a>, AnalysisError> {
    let mut preset_levels = BTreeMap::new();
    let effective = resolve_config(config, rules, |name, preset| {
        for (id, setting) in &preset.rules {
            if setting.level.is_some() {
                preset_levels.insert(id.clone(), name.to_owned());
            }
        }
    })?;
    let mut describe = |id, description, category, default_level, fixable| RuleDescription {
        id,
        description,
        category,
        default_level,
        level: effective.level(id, None, default_level),
        source: if config.rules.get(id).is_some_and(|s| s.level.is_some()) {
            LevelSource::Config
        } else if let Some(preset) = preset_levels.remove(id) {
            LevelSource::Preset { preset }
        } else {
            LevelSource::Default
        },
        fixable,
        part_overrides: effective
            .parts
            .iter()
            .filter_map(|(part_id, part)| {
                part.rules.get(id)?.level.map(|level| PartOverride {
                    part_id: part_id.clone(),
                    level,
                })
            })
            .collect(),
    };
    let mut entries: Vec<_> = rules
        .iter()
        .map(|rule| {
            describe(
                rule.id(),
                rule.description(),
                rule.id().split_once('/').map(|(category, _)| category),
                rule.default_level(),
                rule.fixable(),
            )
        })
        .collect();
    entries.extend(
        config
            .plugins
            .keys()
            .map(|id| describe(id, None, None, crate::plugin::DEFAULT_LEVEL, false)),
    );
    entries.sort_unstable_by_key(|rule| rule.id);
    Ok(RuleCatalog {
        schema_version: 1,
        kind: "scorelint-rules",
        rules: entries,
    })
}

/// Run the supplied rules with merged configuration and coverage reporting.
pub fn analyze_with_rules(
    score: &Score,
    config: &Config,
    rules: &[&dyn Rule],
) -> Result<Report, AnalysisError> {
    let effective = resolve_config(config, rules, |_, _| {})?;
    let config = &effective;

    let mut findings = Vec::new();
    let mut coverage = Vec::new();
    let mut rule_messages = BTreeMap::new();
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
        let messages = rule.messages();
        if !messages.is_empty() {
            rule_messages.insert(
                rule.id().to_owned(),
                messages
                    .iter()
                    .map(|template| (template.id.to_owned(), template.text.to_owned()))
                    .collect::<BTreeMap<_, _>>(),
            );
        }
        for mut finding in result.findings {
            debug_assert!(
                finding
                    .message_id
                    .as_deref()
                    .is_none_or(|id| messages.iter().any(|template| template.id == id)),
                "{} reported message ID {:?} that it does not declare",
                rule.id(),
                finding.message_id
            );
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

    corroborate(&mut findings);
    let total = findings.len();
    findings.retain(|finding| {
        let minimum = config.min_confidence(&finding.rule_id, finding.location.part_id.as_deref());
        match (minimum, finding.confidence) {
            (Some(minimum), Some(confidence)) => confidence >= minimum,
            _ => true,
        }
    });
    let below_min_confidence = total - findings.len();

    let mut report = Report {
        schema_version: SCHEMA_VERSION,
        source_format: score.source_format.clone(),
        source_sha256: score.source_sha256.clone(),
        findings,
        suppressed: Vec::new(),
        unmatched_ignores: Vec::new(),
        below_min_confidence,
        coverage,
        limitations: score.limitations.clone(),
        rule_messages,
    };
    apply_ignores(score, config, &mut report);
    Ok(report)
}

/// Check each rule's options at every scope, and reject options on rules
/// that are not registered: plugin options belong in `plugins.<id>.options`.
/// Unselected rules' preset defaults do not require those rules to be loaded.
fn validate_options(
    config: &Config,
    configured: &Config,
    rules: &[&dyn Rule],
) -> Result<(), ConfigError> {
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
    for (id, setting) in &configured.rules {
        if has_options(setting) && !known(id) {
            return Err(invalid(
                id,
                String::new(),
                "options for plugins belong in plugins.<id>.options".to_owned(),
            ));
        }
    }
    for (part, part_config) in &configured.parts {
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
