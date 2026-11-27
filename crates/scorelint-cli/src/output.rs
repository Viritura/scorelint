use std::collections::BTreeSet;

use scorelint_core::{CoverageStatus, Severity};
use serde_json::{json, Value};

use crate::Output;

pub fn text(output: &Output) {
    for file in &output.files {
        println!("{} ({})", file.path, file.report.source_format);
        for finding in &file.report.findings {
            let location = &finding.location;
            let coordinates = match (location.line, location.column) {
                (Some(line), Some(column)) => format!(":{line}:{column}"),
                (Some(line), None) => format!(":{line}"),
                _ => String::new(),
            };
            println!(
                "  {}{}: {:?} [{}] {}",
                file.path, coordinates, finding.severity, finding.rule_id, finding.message
            );
            println!("    {}", location.selector);
            if let Some(part) = &location.part_id {
                println!(
                    "    part {}, measure {}",
                    part,
                    location.measure.as_deref().unwrap_or("?")
                );
            }
            for assumption in &finding.assumptions {
                println!("    assumption: {assumption}");
            }
            if let Some(suggestion) = &finding.suggestion {
                println!("    suggestion: {}", suggestion.description);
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
                    coverage.reasons.join("; ")
                );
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
        }
        if file.report.findings.is_empty() {
            println!("  No findings. Check coverage above before interpreting this as complete.");
        }
    }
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

pub fn sarif(output: &Output) -> Value {
    let mut rule_ids = BTreeSet::new();
    let mut results = Vec::new();
    let mut coverage = Vec::new();
    for file in &output.files {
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
            let mut result = json!({
                "ruleId": finding.rule_id,
                "level": match finding.severity {
                    Severity::Info => "note",
                    Severity::Warning => "warning",
                    Severity::Error => "error",
                },
                "message": { "text": finding.message },
                "locations": [{ "physicalLocation": physical }],
                "properties": {
                    "scorelintLocation": location,
                    "assumptions": finding.assumptions,
                    "relatedLocations": finding.related_locations,
                    "suggestion": finding.suggestion
                }
            });
            if let Some(reason) = justification {
                result["suppressions"] = json!([{"kind": "external", "justification": reason}]);
            }
            results.push(result);
        }
    }
    let rules: Vec<_> = rule_ids.into_iter().map(|id| json!({"id": id})).collect();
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
