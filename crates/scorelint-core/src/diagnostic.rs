use std::collections::{BTreeMap, BTreeSet};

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
    /// How likely the finding reflects a real problem, when the rule can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    /// Observations that raised or lowered the confidence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
    /// A short rendering of the surrounding music, such as nearby pitches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<String>,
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
            confidence: None,
            evidence: Vec::new(),
            excerpt: None,
            level: None,
        }
    }
}

/// Ordered from least to most reliable, so `>=` filters by a minimum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

impl Confidence {
    fn raised(self) -> Self {
        match self {
            Self::Low => Self::Medium,
            Self::Medium | Self::High => Self::High,
        }
    }
}

/// Raise the confidence of findings whose suggested edit another rule
/// independently proposes, since separate heuristics agreeing is evidence.
pub fn corroborate(findings: &mut [Finding]) {
    let key = |finding: &Finding| match finding.suggestion.as_ref()?.edit.as_ref()? {
        SemanticEdit::Respell {
            location, written, ..
        } => Some((location.selector.clone(), written.to_string())),
        SemanticEdit::MoveSlurEnd { .. } | SemanticEdit::FillMeasureRests { .. } => None,
    };
    let keys: Vec<_> = findings.iter().map(key).collect();
    let mut rules_by_edit: BTreeMap<&(String, String), BTreeSet<&str>> = BTreeMap::new();
    for (finding, key) in findings.iter().zip(&keys) {
        if let Some(key) = key {
            rules_by_edit
                .entry(key)
                .or_default()
                .insert(&finding.rule_id);
        }
    }
    let support: Vec<Vec<String>> = findings
        .iter()
        .zip(&keys)
        .map(|(finding, key)| {
            key.as_ref()
                .and_then(|key| rules_by_edit.get(key))
                .map(|rules| {
                    rules
                        .iter()
                        .filter(|rule| **rule != finding.rule_id)
                        .map(|rule| (*rule).to_owned())
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect();
    for (finding, rules) in findings.iter_mut().zip(support) {
        if rules.is_empty() {
            continue;
        }
        if let Some(confidence) = finding.confidence {
            finding.confidence = Some(confidence.raised());
        }
        finding.evidence.push(format!(
            "+ the same respelling is independently suggested by {}",
            rules.join(", ")
        ));
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub description: String,
    /// A semantic proposal. Analysis never rewrites the source; an explicit
    /// fix run hands the proposal to a format-specific writer, which applies
    /// it only after re-checking the current source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<SemanticEdit>,
}

/// A proposed change in musical terms. Rules emit these; a writer for the
/// source format decides whether each one can safely be applied (see
/// [`crate::fix`]). Kinds without a writer for a format are reported as
/// skipped.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SemanticEdit {
    /// Proposal for a host to end the slur on `target` instead.
    MoveSlurEnd {
        location: SourceLocation,
        target: Box<SourceLocation>,
        #[serde(rename = "endNote")]
        end_note: Box<SourceLocation>,
    },
    Respell {
        location: SourceLocation,
        written: Pitch,
        sounding_midi: i16,
    },
    /// Proposal to give each listed blank measure a whole-measure rest on
    /// `staff`. The MNX and MusicXML writers apply it to measures that are
    /// still blank.
    FillMeasureRests {
        staff: u32,
        measures: Vec<SourceLocation>,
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
    /// Findings hidden because they fell below a rule's `minConfidence`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub below_min_confidence: usize,
    pub coverage: Vec<Coverage>,
    pub limitations: Vec<Limitation>,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuppressedFinding {
    pub finding: Finding,
    pub reason: String,
}
