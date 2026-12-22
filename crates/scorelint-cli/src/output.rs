use std::collections::{BTreeMap, BTreeSet};

use scorelint_core::model::{Meter, Time};
use scorelint_core::{Confidence, CoverageStatus, Finding, Score, Severity, SourceLocation};
use serde_json::{json, Value};

use crate::Output;

pub fn text(output: &Output, verbose: bool) {
    for file in &output.files {
        println!("{} ({})", file.path, file.report.source_format);
        for (index, finding) in file.report.findings.iter().enumerate() {
            let location = &finding.location;
            let coordinates = match (location.line, location.column) {
                (Some(line), Some(column)) => format!(":{line}:{column}"),
                (Some(line), None) => format!(":{line}"),
                _ => String::new(),
            };
            let confidence = finding
                .confidence
                .map(|confidence| format!(" ({} confidence)", confidence_name(confidence)))
                .unwrap_or_default();
            if !verbose {
                println!(
                    "  {}: {:?} [{}] {}{}",
                    compact_location(location, file.beats.get(index).cloned().flatten()),
                    finding.severity,
                    finding.rule_id,
                    finding.message,
                    confidence
                );
                continue;
            }
            println!(
                "  {}{}: {:?} [{}] {}{}",
                file.path,
                coordinates,
                finding.severity,
                finding.rule_id,
                finding.message,
                confidence
            );
            println!("    {}", location.selector);
            if let Some(part) = &location.part_id {
                println!(
                    "    part {}, measure {}",
                    part,
                    location.measure.as_deref().unwrap_or("?")
                );
            }
            if let Some(excerpt) = &finding.excerpt {
                println!("    music: {excerpt}");
            }
            for assumption in &finding.assumptions {
                println!("    assumption: {assumption}");
            }
            if let Some(suggestion) = &finding.suggestion {
                println!("    suggestion: {}", suggestion.description);
            }
            for evidence in &finding.evidence {
                println!("      {evidence}");
            }
        }
        for coverage in &file.report.coverage {
            if matches!(
                coverage.status,
                CoverageStatus::Partial | CoverageStatus::NotChecked
            ) {
                println!(
                    "  {:?} [{}]: {}",
                    coverage.status,
                    coverage.rule_id,
                    compact_reasons(&coverage.reasons).join("; ")
                );
            }
        }
        for ignored in &file.report.suppressed {
            println!(
                "  Suppressed [{}] {}: {}",
                ignored.finding.rule_id, ignored.finding.location.selector, ignored.reason
            );
        }
        for ignored in &file.report.unmatched_ignores {
            println!(
                "  Unmatched ignore [{}] {}: source revision or finding changed",
                ignored.rule, ignored.selector
            );
        }
        if file.report.below_min_confidence > 0 {
            println!(
                "  {} lower-confidence findings hidden by minConfidence",
                file.report.below_min_confidence
            );
        }
        if file.report.findings.is_empty() {
            println!("  No findings. Check coverage above before interpreting this as complete.");
        } else {
            for line in summary(&file.report.findings) {
                println!("  {line}");
            }
        }
    }
}

/// The beat of a finding, from the meter of its bar, such as `beat 2` or
/// `beat 2 + 1/2` (half a beat after beat 2).
pub fn beat(score: &Score, location: &SourceLocation) -> Option<String> {
    let offset = location.offset?;
    let index = location.measure_index?;
    let measure = score
        .parts
        .iter()
        .filter(|part| location.part_id.as_ref().is_none_or(|id| *id == part.id))
        .find_map(|part| part.measures.iter().find(|measure| measure.index == index))?;
    beat_label(measure.meter.as_ref()?, offset)
}

fn beat_label(meter: &Meter, offset: Time) -> Option<String> {
    if meter.count == 0 || meter.unit == 0 || offset < Time::from_integer(0) {
        return None;
    }
    let mut onsets = meter.beats();
    let length = meter.length();
    if offset >= length {
        return None;
    }
    onsets.push(length);
    let number = onsets.windows(2).position(|pair| offset < pair[1])?;
    let start = onsets[number];
    let fraction = (offset - start) / (onsets[number + 1] - start);
    if fraction == Time::from_integer(0) {
        Some(format!("beat {}", number + 1))
    } else {
        Some(format!("beat {} + {fraction}", number + 1))
    }
}

pub fn compact_location(location: &SourceLocation, beat: Option<String>) -> String {
    let mut fields = Vec::new();
    if let Some(part) = &location.part_id {
        fields.push(format!("part {part}"));
    }
    if let Some(measure) = &location.measure {
        fields.push(format!("bar {measure}"));
    } else if let Some(index) = location.measure_index {
        fields.push(format!("bar index {index}"));
    }
    if let Some(beat) = &beat {
        fields.push(beat.clone());
    }
    if let Some(staff) = location.staff {
        fields.push(format!("staff {staff}"));
    }
    if let Some(voice) = &location.voice {
        fields.push(format!("voice {voice}"));
    }
    if beat.is_none() {
        if let Some(offset) = location.offset {
            fields.push(format!("offset {offset}"));
        }
    }
    if location.measure.is_none() && location.measure_index.is_none() || location.offset.is_none() {
        fields.push(location.selector.clone());
    }
    fields.join(", ")
}

/// One line per rule with its finding count, split by confidence when rated.
fn summary(findings: &[Finding]) -> Vec<String> {
    let mut rules: BTreeMap<&str, [usize; 4]> = BTreeMap::new();
    for finding in findings {
        let slot = match finding.confidence {
            Some(Confidence::High) => 0,
            Some(Confidence::Medium) => 1,
            Some(Confidence::Low) => 2,
            None => 3,
        };
        rules.entry(&finding.rule_id).or_default()[slot] += 1;
    }
    let mut lines = vec![format!("Summary: {} findings", findings.len())];
    for (rule, counts) in rules {
        let total: usize = counts.iter().sum();
        let rated: Vec<String> = ["high", "medium", "low"]
            .iter()
            .zip(counts)
            .filter(|(_, count)| *count > 0)
            .map(|(name, count)| format!("{count} {name}"))
            .collect();
        if rated.is_empty() {
            lines.push(format!("  {rule}: {total}"));
        } else {
            lines.push(format!("  {rule}: {total} ({})", rated.join(", ")));
        }
    }
    lines
}

fn confidence_name(confidence: Confidence) -> &'static str {
    match confidence {
        Confidence::Low => "low",
        Confidence::Medium => "medium",
        Confidence::High => "high",
    }
}

/// Merge per-part reasons such as `P1: x` and `P2: x` into `x (P1, P2)`.
fn compact_reasons(reasons: &[String]) -> Vec<String> {
    let mut merged: Vec<(&str, Vec<&str>)> = Vec::new();
    for reason in reasons {
        let (part, text) = match reason.split_once(": ") {
            Some((part, text)) if !part.contains(' ') => (Some(part), text),
            _ => (None, reason.as_str()),
        };
        match merged.iter_mut().find(|(existing, _)| *existing == text) {
            Some((_, parts)) => parts.extend(part),
            None => merged.push((text, part.into_iter().collect())),
        }
    }
    merged
        .into_iter()
        .map(|(text, parts)| match parts.as_slice() {
            [] => text.to_owned(),
            [part] => format!("{part}: {text}"),
            parts if parts.len() > 6 => {
                format!(
                    "{text} ({}, and {} more)",
                    parts[..5].join(", "),
                    parts.len() - 5
                )
            }
            _ => format!("{text} ({})", parts.join(", ")),
        })
        .collect()
}

fn artifact_uri(path: &str) -> String {
    let path = path.replace('\\', "/");
    let mut encoded = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    if encoded.starts_with("//") {
        format!("file:{encoded}")
    } else if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else if encoded.as_bytes().get(1) == Some(&b':') {
        format!("file:///{encoded}")
    } else {
        encoded
    }
}

/// A Scorelint `{{name}}` template as a SARIF message string with positional
/// `{0}` placeholders, and the names in argument order.
fn sarif_message_string(template: &str) -> (String, Vec<String>) {
    let mut text = String::new();
    let mut names: Vec<String> = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let Some(end) = rest[start + 2..].find("}}") else {
            break;
        };
        text.push_str(&rest[..start]);
        let name = rest[start + 2..start + 2 + end].trim().to_owned();
        let index = names.iter().position(|n| *n == name).unwrap_or_else(|| {
            names.push(name);
            names.len() - 1
        });
        text.push_str(&format!("{{{index}}}"));
        rest = &rest[start + 4 + end..];
    }
    text.push_str(rest);
    (text, names)
}

pub fn sarif(output: &Output) -> Value {
    let mut rule_ids = BTreeSet::new();
    let mut message_strings: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut results = Vec::new();
    let mut coverage = Vec::new();
    for file in &output.files {
        for (rule, messages) in &file.report.rule_messages {
            message_strings
                .entry(rule.clone())
                .or_default()
                .extend(messages.iter().map(|(id, text)| (id.clone(), text.clone())));
        }
        for entry in &file.report.coverage {
            rule_ids.insert(entry.rule_id.clone());
        }
        coverage.push(json!({
            "uri": artifact_uri(&file.path),
            "coverage": file.report.coverage,
            "limitations": file.report.limitations,
            "sourceSha256": file.report.source_sha256,
            "unmatchedIgnores": file.report.unmatched_ignores
        }));
        for (finding, justification) in file
            .report
            .findings
            .iter()
            .map(|finding| (finding, None))
            .chain(
                file.report
                    .suppressed
                    .iter()
                    .map(|suppressed| (&suppressed.finding, Some(&suppressed.reason))),
            )
        {
            rule_ids.insert(finding.rule_id.clone());
            let location = &finding.location;
            let mut physical = json!({ "artifactLocation": { "uri": artifact_uri(&file.path) } });
            if let Some(line) = location.line {
                let mut region = json!({ "startLine": line });
                if let Some(column) = location.column {
                    region["startColumn"] = json!(column);
                }
                physical["region"] = region;
            }
            let mut message = json!({ "text": finding.message });
            let template = finding.message_id.as_ref().and_then(|id| {
                let text = file.report.rule_messages.get(&finding.rule_id)?.get(id)?;
                Some((id, text))
            });
            if let Some((id, text)) = template {
                let (_, names) = sarif_message_string(text);
                message["id"] = json!(id);
                message["arguments"] = json!(names
                    .iter()
                    .map(|name| finding.data.get(name).cloned().unwrap_or_default())
                    .collect::<Vec<_>>());
            }
            let mut result = json!({
                "ruleId": finding.rule_id,
                "level": match finding.severity {
                    Severity::Info => "note",
                    Severity::Warning => "warning",
                    Severity::Error => "error",
                },
                "message": message,
                "locations": [{ "physicalLocation": physical }],
                "properties": {
                    "scorelintLocation": location,
                    "assumptions": finding.assumptions,
                    "relatedLocations": finding.related_locations,
                    "suggestion": finding.suggestion,
                    "confidence": finding.confidence,
                    "evidence": finding.evidence,
                    "excerpt": finding.excerpt
                }
            });
            // SARIF rank orders results by priority from 0 to 100.
            if let Some(confidence) = finding.confidence {
                result["rank"] = json!(match confidence {
                    Confidence::Low => 30,
                    Confidence::Medium => 60,
                    Confidence::High => 90,
                });
            }
            if let Some(reason) = justification {
                result["suppressions"] = json!([{"kind": "external", "justification": reason}]);
            }
            results.push(result);
        }
    }
    let rules: Vec<_> = rule_ids
        .into_iter()
        .map(|id| {
            let mut rule = json!({"id": id});
            if let Some(messages) = message_strings.get(&id) {
                rule["messageStrings"] = messages
                    .iter()
                    .map(|(message, text)| {
                        (
                            message.clone(),
                            json!({"text": sarif_message_string(text).0}),
                        )
                    })
                    .collect();
            }
            rule
        })
        .collect();
    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {"driver": {
                "name": "Scorelint",
                "version": env!("CARGO_PKG_VERSION"),
                "rules": rules
            }},
            "results": results,
            "properties": {"scorelintFiles": coverage}
        }]
    })
}

#[cfg(test)]
mod tests {
    use scorelint_core::model::Meter;
    use scorelint_core::{Confidence, Finding, SourceLocation, Time};

    use super::{beat_label, compact_location, compact_reasons, sarif_message_string, summary};

    #[test]
    fn templates_become_positional_sarif_message_strings() {
        let (text, names) = sarif_message_string("A tie links {{from}} to {{to}}, not {{from}}");
        assert_eq!(text, "A tie links {0} to {1}, not {0}");
        assert_eq!(names, ["from", "to"]);
    }

    fn meter(count: u32, unit: u32) -> Meter {
        Meter {
            count,
            unit,
            groups: Vec::new(),
        }
    }

    #[test]
    fn beats_follow_the_meter() {
        let label = |meter: &Meter, n, d| beat_label(meter, Time::new(n, d));
        assert_eq!(label(&meter(4, 4), 0, 1).as_deref(), Some("beat 1"));
        assert_eq!(label(&meter(4, 4), 3, 8).as_deref(), Some("beat 2 + 1/2"));
        assert_eq!(label(&meter(6, 8), 3, 8).as_deref(), Some("beat 2"));
        assert_eq!(label(&meter(6, 8), 1, 8).as_deref(), Some("beat 1 + 1/3"));
        assert_eq!(label(&meter(2, 2), 3, 4).as_deref(), Some("beat 2 + 1/2"));
        assert_eq!(label(&meter(4, 4), 1, 1), None);
    }

    #[test]
    fn compact_locations_show_the_beat() {
        let mut location = SourceLocation::new("/parts/0/events/3");
        location.part_id = Some("P1".into());
        location.measure = Some("12".into());
        location.staff = Some(2);
        location.voice = Some("v2".into());
        location.offset = Some(Time::new(3, 8));
        assert_eq!(
            compact_location(&location, Some("beat 2 + 1/2".into())),
            "part P1, bar 12, beat 2 + 1/2, staff 2, voice v2"
        );
        assert_eq!(
            compact_location(&location, None),
            "part P1, bar 12, staff 2, voice v2, offset 3/8"
        );
        location.offset = None;
        assert!(compact_location(&location, None).ends_with("/parts/0/events/3"));
        assert_eq!(
            compact_location(&SourceLocation::new("/events/9"), None),
            "/events/9"
        );
    }

    #[test]
    fn merges_reasons_shared_by_parts() {
        let reasons = [
            "general note",
            "P1: chords skipped",
            "P2: chords skipped",
            "P3: other",
        ]
        .map(str::to_owned);
        assert_eq!(
            compact_reasons(&reasons),
            ["general note", "chords skipped (P1, P2)", "P3: other"]
        );
    }

    #[test]
    fn summarizes_findings_by_rule_and_confidence() {
        let finding = |rule: &str, confidence| {
            let mut finding = Finding::new(rule, "test", "", SourceLocation::new("m1"));
            finding.confidence = confidence;
            finding
        };
        let findings = [
            finding("spelling/x", Some(Confidence::Low)),
            finding("clef/y", None),
            finding("spelling/x", Some(Confidence::High)),
            finding("spelling/x", Some(Confidence::Low)),
        ];
        assert_eq!(
            summary(&findings),
            [
                "Summary: 4 findings",
                "  clef/y: 1",
                "  spelling/x: 3 (1 high, 2 low)"
            ]
        );
    }
}
