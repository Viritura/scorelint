//! Experimental protocol for explicitly trusted external rule executables.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{Config, Level};
use crate::diagnostic::{Coverage, CoverageStatus, Finding, Report};
use crate::model::Score;

pub const API_VERSION: u32 = 1;
pub const DEFAULT_LEVEL: Level = Level::Warning;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRequest {
    pub api_version: u32,
    pub rule_id: String,
    pub score: Score,
    pub options: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginResponse {
    pub api_version: u32,
    #[serde(default)]
    pub findings: Vec<Finding>,
    pub status: CoverageStatus,
    #[serde(default)]
    pub reasons: Vec<String>,
}

pub fn enabled(score: &Score, config: &Config, rule_id: &str) -> bool {
    if score.parts.is_empty() {
        config.level(rule_id, None, DEFAULT_LEVEL) != Level::Off
    } else {
        score
            .parts
            .iter()
            .any(|part| config.level(rule_id, Some(&part.id), DEFAULT_LEVEL) != Level::Off)
    }
}

pub fn mark_unavailable(score: &Score, config: &Config, report: &mut Report, reason: &str) {
    for rule_id in config.plugins.keys() {
        let is_enabled = enabled(score, config, rule_id);
        report.coverage.push(Coverage {
            rule_id: rule_id.clone(),
            status: if is_enabled {
                CoverageStatus::NotChecked
            } else {
                CoverageStatus::Disabled
            },
            reasons: if is_enabled {
                vec![reason.to_owned()]
            } else {
                Vec::new()
            },
        });
    }
}
