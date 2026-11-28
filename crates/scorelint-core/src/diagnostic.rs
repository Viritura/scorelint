use serde::{Deserialize, Serialize};

use crate::config::{Ignore, Level};
use crate::model::{Limitation, SourceLocation};
use crate::pitch::Pitch;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub rule_id: String,
    pub severity: Severity,
    pub category: String,
    pub message: String,
    pub location: SourceLocation,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related_locations: Vec<SourceLocation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumptions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<Suggestion>,
    /// A level chosen by the rule's own policy, such as a per-clef level. It
    /// replaces the rule level unless the rule is off for this part.
    #[serde(skip)]
    pub level: Option<Level>,
}

impl Finding {
    pub fn new(
        rule_id: &str,
        category: &str,
        message: impl Into<String>,
        location: SourceLocation,
    ) -> Self {
        Self {
            rule_id: rule_id.to_owned(),
            severity: Severity::Info,
            category: category.to_owned(),
            message: message.into(),
            location,
            related_locations: Vec::new(),
            assumptions: Vec::new(),
            suggestion: None,
            level: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub description: String,
    /// A semantic proposal, not an instruction to rewrite the source automatically.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<SemanticEdit>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SemanticEdit {
    Respell {
        location: SourceLocation,
        written: Pitch,
        sounding_midi: i16,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CoverageStatus {
    Checked,
    Partial,
    NotChecked,
    Disabled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub rule_id: String,
    pub status: CoverageStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub schema_version: u32,
    pub source_format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha256: Option<String>,
    pub findings: Vec<Finding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suppressed: Vec<SuppressedFinding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmatched_ignores: Vec<Ignore>,
    pub coverage: Vec<Coverage>,
    pub limitations: Vec<Limitation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuppressedFinding {
    pub finding: Finding,
    pub reason: String,
}
