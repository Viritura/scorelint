use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::diagnostic::Severity;
use crate::model::{InstrumentSource, Part};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Off,
    Info,
    #[serde(alias = "warn")]
    Warning,
    Error,
}

impl Level {
    pub fn severity(self) -> Option<Severity> {
        match self {
            Self::Off => None,
            Self::Info => Some(Severity::Info),
            Self::Warning => Some(Severity::Warning),
            Self::Error => Some(Severity::Error),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Config {
    pub version: Option<u32>,
    pub rules: BTreeMap<String, Level>,
    pub parts: BTreeMap<String, PartConfig>,
    pub plugins: BTreeMap<String, PluginConfig>,
    pub ignore: Vec<Ignore>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Ignore {
    pub rule: String,
    pub selector: String,
    pub source_sha256: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct PartConfig {
    /// Overrides an absent or incorrect source instrument identity.
    pub instrument: Option<String>,
    pub allowed_clefs: Option<Vec<String>>,
    /// Open strings, from lowest to highest, as sounding MIDI note numbers.
    pub open_strings_midi: Option<Vec<i16>>,
    pub max_stopped_spread: Option<i16>,
    pub trombone_f_attachment: Option<bool>,
    pub range: Option<PitchRange>,
    pub rules: BTreeMap<String, Level>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PitchRange {
    pub min_midi: i16,
    pub max_midi: i16,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct PluginConfig {
    pub command: String,
    pub args: Vec<String>,
    pub options: Value,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("unsupported configuration version {0}; expected 1")]
    UnsupportedVersion(u32),
    #[error("unknown rule {rule:?}{scope}")]
    UnknownRule { rule: String, scope: String },
    #[error("plugin {0:?} has the same ID as a built-in rule")]
    DuplicatePlugin(String),
    #[error("plugin {0:?} needs a non-empty command")]
    EmptyPluginCommand(String),
    #[error("invalid configuration for part {part:?}: {message}")]
    InvalidPart { part: String, message: String },
    #[error("invalid ignore entry: {0}")]
    InvalidIgnore(String),
}

impl Config {
    /// Later layers override individual rules and part properties.
    pub fn overlay(&mut self, later: Config) {
        if later.version.is_some() {
            self.version = later.version;
        }
        self.rules.extend(later.rules);
        self.plugins.extend(later.plugins);
        self.ignore.extend(later.ignore);
        for (id, incoming) in later.parts {
            let current = self.parts.entry(id).or_default();
            if incoming.instrument.is_some() {
                current.instrument = incoming.instrument;
            }
            if incoming.allowed_clefs.is_some() {
                current.allowed_clefs = incoming.allowed_clefs;
            }
            if incoming.open_strings_midi.is_some() {
                current.open_strings_midi = incoming.open_strings_midi;
            }
            if incoming.max_stopped_spread.is_some() {
                current.max_stopped_spread = incoming.max_stopped_spread;
            }
            if incoming.trombone_f_attachment.is_some() {
                current.trombone_f_attachment = incoming.trombone_f_attachment;
            }
            if incoming.range.is_some() {
                current.range = incoming.range;
            }
            current.rules.extend(incoming.rules);
        }
    }

    pub fn level(&self, rule: &str, part: Option<&str>, default: Level) -> Level {
        part.and_then(|id| self.parts.get(id))
            .and_then(|part| part.rules.get(rule))
            .or_else(|| self.rules.get(rule))
            .copied()
            .unwrap_or(default)
    }

    pub fn part(&self, id: &str) -> Option<&PartConfig> {
        self.parts.get(id)
    }

    pub fn instrument<'a>(&'a self, part: &'a Part) -> Option<(&'a str, &'static str)> {
        if let Some(instrument) = self.part(&part.id).and_then(|p| p.instrument.as_deref()) {
            return Some((instrument, "instrument identity supplied by configuration"));
        }
        part.instrument.as_ref().map(|instrument| {
            let source = match instrument.source {
                InstrumentSource::Explicit => "instrument identity supplied by the score",
                InstrumentSource::InferredFromName => "instrument inferred from the part name",
            };
            (instrument.sound_id.as_str(), source)
        })
    }

    pub fn validate(&self, builtin_ids: &[&str]) -> Result<(), ConfigError> {
        if let Some(version) = self.version {
            if version != 1 {
                return Err(ConfigError::UnsupportedVersion(version));
            }
        }
        let builtins: BTreeSet<_> = builtin_ids.iter().copied().collect();
        for (id, plugin) in &self.plugins {
            if builtins.contains(id.as_str()) {
                return Err(ConfigError::DuplicatePlugin(id.clone()));
            }
            if plugin.command.trim().is_empty() {
                return Err(ConfigError::EmptyPluginCommand(id.clone()));
            }
        }
        let is_known = |id: &str| builtins.contains(id) || self.plugins.contains_key(id);
        for id in self.rules.keys() {
            if !is_known(id) {
                return Err(ConfigError::UnknownRule {
                    rule: id.clone(),
                    scope: String::new(),
                });
            }
            let mut ignored = BTreeSet::new();
            for entry in &self.ignore {
                if !is_known(&entry.rule) {
                    return Err(ConfigError::UnknownRule {
                        rule: entry.rule.clone(),
                        scope: " in ignore entry".to_owned(),
                    });
                }
                if entry.selector.trim().is_empty()
                    || entry.reason.trim().is_empty()
                    || entry.source_sha256.len() != 64
                    || !entry
                        .source_sha256
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit())
                {
                    return Err(ConfigError::InvalidIgnore(
                        "selector and reason are required, and sourceSha256 must be a SHA-256 hex digest"
                            .to_owned(),
                    ));
                }
                if !ignored.insert((
                    &entry.rule,
                    &entry.selector,
                    entry.source_sha256.to_ascii_lowercase(),
                )) {
                    return Err(ConfigError::InvalidIgnore(
                        "duplicate rule, selector, and source digest".to_owned(),
                    ));
                }
            }
        }
        for (id, part) in &self.parts {
            for rule in part.rules.keys() {
                if !is_known(rule) {
                    return Err(ConfigError::UnknownRule {
                        rule: rule.clone(),
                        scope: format!(" in part {id:?}"),
                    });
                }
            }
            let invalid = |message: &str| ConfigError::InvalidPart {
                part: id.clone(),
                message: message.to_owned(),
            };
            if part
                .instrument
                .as_ref()
                .is_some_and(|s| s.trim().is_empty())
            {
                return Err(invalid("instrument cannot be empty"));
            }
            if let Some(clefs) = &part.allowed_clefs {
                if clefs
                    .iter()
                    .any(|s| !["treble", "bass", "alto", "tenor"].contains(&s.as_str()))
                {
                    return Err(invalid("allowedClefs accepts treble, bass, alto, or tenor"));
                }
            }
            if let Some(strings) = &part.open_strings_midi {
                if !(2..=6).contains(&strings.len())
                    || strings.iter().any(|n| !(0..=127).contains(n))
                    || strings.windows(2).any(|pair| pair[0] >= pair[1])
                {
                    return Err(invalid(
                        "openStringsMidi must contain 2 to 6 ascending MIDI pitches",
                    ));
                }
            }
            if part
                .max_stopped_spread
                .is_some_and(|spread| !(0..=24).contains(&spread))
            {
                return Err(invalid("maxStoppedSpread must be between 0 and 24"));
            }
            if part.range.as_ref().is_some_and(|range| {
                !(0..=127).contains(&range.min_midi)
                    || !(0..=127).contains(&range.max_midi)
                    || range.min_midi > range.max_midi
            }) {
                return Err(invalid("range must have ordered MIDI bounds from 0 to 127"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_merge_part_options_and_rules() {
        let mut base: Config = serde_json::from_str(
            r#"{"parts":{"p1":{"instrument":"strings.viola","rules":{"x":"warning"}}}}"#,
        )
        .unwrap();
        let later: Config = serde_json::from_str(
            r#"{"parts":{"p1":{"allowedClefs":["alto"],"rules":{"y":"off"}}}}"#,
        )
        .unwrap();
        base.overlay(later);
        let part = &base.parts["p1"];
        assert_eq!(part.instrument.as_deref(), Some("strings.viola"));
        assert_eq!(part.allowed_clefs.as_ref().unwrap(), &["alto"]);
        assert_eq!(part.rules["x"], Level::Warning);
        assert_eq!(part.rules["y"], Level::Off);
    }

    #[test]
    fn unknown_rules_and_invalid_tunings_are_errors() {
        let config: Config = serde_json::from_str(r#"{"rules":{"typo":"warning"}}"#).unwrap();
        assert!(matches!(
            config.validate(&["known"]),
            Err(ConfigError::UnknownRule { .. })
        ));
        let config: Config =
            serde_json::from_str(r#"{"parts":{"p1":{"openStringsMidi":[60,55]}}}"#).unwrap();
        assert!(matches!(
            config.validate(&["known"]),
            Err(ConfigError::InvalidPart { .. })
        ));
    }
}
