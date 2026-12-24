use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::config::{Ignore, Level};
use crate::model::{Limitation, SourceLocation, Time};
use crate::pitch::Pitch;
use crate::rest_grouping::RegroupRests;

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
    /// Stable ID of the rule message template that rendered `message`.
    /// Findings whose text the rule does not control omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    /// Named arguments substituted into the template's `{{name}}` placeholders.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub data: BTreeMap<String, String>,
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

/// A rule message: an ID that is stable within the rule, and text whose
/// `{{name}}` placeholders are filled from a finding's `data`. Rules list
/// theirs in [`crate::Rule::messages`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageTemplate {
    pub id: &'static str,
    pub text: &'static str,
}

impl MessageTemplate {
    pub const fn new(id: &'static str, text: &'static str) -> Self {
        Self { id, text }
    }

    /// Fill each `{{name}}` from `data`. Unknown names are left as written.
    pub fn render(&self, data: &BTreeMap<String, String>) -> String {
        let mut rendered = String::with_capacity(self.text.len());
        let mut rest = self.text;
        while let Some(start) = rest.find("{{") {
            rendered.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            match after.find("}}") {
                Some(end) => {
                    let name = &after[..end];
                    match data.get(name.trim()) {
                        Some(value) => rendered.push_str(value),
                        None => rendered.push_str(&rest[start..start + end + 4]),
                    }
                    rest = &after[end + 2..];
                }
                None => {
                    rendered.push_str(&rest[start..]);
                    rest = "";
                }
            }
        }
        rendered.push_str(rest);
        rendered
    }

    /// Placeholder names in order of first appearance.
    pub fn placeholders(&self) -> Vec<&'static str> {
        let mut names = Vec::new();
        let mut rest = self.text;
        while let Some(start) = rest.find("{{") {
            let after = &rest[start + 2..];
            let Some(end) = after.find("}}") else {
                break;
            };
            let name = after[..end].trim();
            if !names.contains(&name) {
                names.push(name);
            }
            rest = &after[end + 2..];
        }
        names
    }
}

impl Finding {
    /// A finding whose message is rendered from one of the rule's templates.
    pub fn from_template<K: Into<String>, V: Into<String>>(
        rule_id: &str,
        category: &str,
        template: &MessageTemplate,
        data: impl IntoIterator<Item = (K, V)>,
        location: SourceLocation,
    ) -> Self {
        let data: BTreeMap<String, String> = data
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect();
        let mut finding = Self::new(rule_id, category, template.render(&data), location);
        finding.message_id = Some(template.id.to_owned());
        finding.data = data;
        finding
    }

    /// A finding from a template that has no placeholders.
    pub fn from_fixed_template(
        rule_id: &str,
        category: &str,
        template: &MessageTemplate,
        location: SourceLocation,
    ) -> Self {
        Self::from_template(
            rule_id,
            category,
            template,
            std::iter::empty::<(String, String)>(),
            location,
        )
    }

    /// A finding with free text and no message template.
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
            message_id: None,
            data: BTreeMap::new(),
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
        SemanticEdit::MoveSlurEnd { .. }
        | SemanticEdit::FillMeasureRests { .. }
        | SemanticEdit::RegroupRests(_)
        | SemanticEdit::SplitEvent { .. }
        | SemanticEdit::SplitBeam { .. } => None,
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
    /// Replace contiguous written rests with fewer rests in the same voice.
    RegroupRests(RegroupRests),
    /// Proposal to split one event into consecutive events of `durations`,
    /// which sum to its duration: a rest into rests, or notes into notes
    /// tied across each split.
    SplitEvent {
        location: SourceLocation,
        durations: Vec<Time>,
    },
    /// Proposal to split an explicit beam so that no group crosses any of
    /// `at`, offsets within the measure. A group left with one event is
    /// unbeamed.
    SplitBeam {
        location: SourceLocation,
        at: Vec<Time>,
    },
}

impl SemanticEdit {
    /// Each source element the edit changes.
    pub fn targets(&self) -> Vec<SourceLocation> {
        match self {
            Self::FillMeasureRests { measures, .. } => measures.clone(),
            Self::RegroupRests(edit) => edit.rests.clone(),
            Self::Respell { location, .. }
            | Self::MoveSlurEnd { location, .. }
            | Self::SplitEvent { location, .. }
            | Self::SplitBeam { location, .. } => vec![location.clone()],
        }
    }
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
    /// Message templates of each rule that ran, by rule ID and then message ID.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rule_messages: BTreeMap<String, BTreeMap<String, String>>,
}

/// The report schema version; 2 added message IDs, data, and `ruleMessages`.
pub const SCHEMA_VERSION: u32 = 2;

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuppressedFinding {
    pub finding: Finding,
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_render_named_arguments() {
        let template = MessageTemplate::new("tie", "A tie links {{from}} to {{ to }}; {{missing}}");
        assert_eq!(template.placeholders(), ["from", "to", "missing"]);
        let finding = Finding::from_template(
            "rule",
            "test",
            &template,
            [("from", "C4"), ("to", "D4")],
            SourceLocation::new("m1"),
        );
        assert_eq!(finding.message, "A tie links C4 to D4; {{missing}}");
        assert_eq!(finding.message_id.as_deref(), Some("tie"));
        let json = serde_json::to_value(&finding).unwrap();
        assert_eq!(json["messageId"], "tie");
        assert_eq!(json["data"]["from"], "C4");
        let plain = serde_json::to_value(Finding::new(
            "rule",
            "test",
            "text",
            SourceLocation::new("m1"),
        ))
        .unwrap();
        assert!(plain.get("messageId").is_none() && plain.get("data").is_none());
    }
}
