//! Browser-facing bindings for the shared Scorelint engine.

use scorelint_core::Config;
use scorelint_rules::analyze as analyze_score;
use wasm_bindgen::prelude::*;

/// Analyze a score and return the versioned report as JSON. Format is `mnx`,
/// `musicxml`, or `musescore` (uncompressed `.mscx` text).
pub fn analyze_json(source: &str, format: &str, config_json: &str) -> Result<String, String> {
    let score = match format {
        "mnx" => scorelint_mnx::parse(source).map_err(|error| error.to_string())?,
        "musicxml" => scorelint_musicxml::parse(source).map_err(|error| error.to_string())?,
        "musescore" => {
            scorelint_musescore::parse_mscx(source).map_err(|error| error.to_string())?
        }
        _ => return Err(format!("unsupported score format {format:?}")),
    };
    report_json(&score, config_json)
}

/// Analyze a compressed `.mscz` archive. The file name, if known, selects the
/// main score when the archive holds several root-level scores.
pub fn analyze_mscz_json(
    bytes: &[u8],
    file_name: Option<&str>,
    config_json: &str,
) -> Result<String, String> {
    let score =
        scorelint_musescore::parse_mscz(bytes, file_name).map_err(|error| error.to_string())?;
    report_json(&score, config_json)
}

/// Analyze a compressed MusicXML `.mxl` archive.
pub fn analyze_mxl_json(bytes: &[u8], config_json: &str) -> Result<String, String> {
    let score = scorelint_musicxml::parse_mxl(bytes).map_err(|error| error.to_string())?;
    report_json(&score, config_json)
}

fn report_json(score: &scorelint_core::model::Score, config_json: &str) -> Result<String, String> {
    let report = report(score, config_json)?;
    serde_json::to_string(&report).map_err(|error| error.to_string())
}

fn report(
    score: &scorelint_core::model::Score,
    config_json: &str,
) -> Result<scorelint_core::Report, String> {
    let config: Config = serde_json::from_str(config_json)
        .map_err(|error| format!("invalid configuration: {error}"))?;
    let mut report = analyze_score(score, &config).map_err(|error| error.to_string())?;
    scorelint_core::plugin::mark_unavailable(
        score,
        &config,
        &mut report,
        "External rule executables are unavailable in WebAssembly",
    );
    Ok(report)
}

/// Propose fixes for the findings `analyze` reports, as JSON patches against
/// the MNX source (`docs/fix-proposals.md`). Only MNX is supported.
pub fn propose_fixes_json(source: &str, format: &str, config_json: &str) -> Result<String, String> {
    if format != "mnx" {
        return Err(format!(
            "fix proposals are only available for MNX, not {format:?}"
        ));
    }
    let score = scorelint_mnx::parse(source).map_err(|error| error.to_string())?;
    let report = report(&score, config_json)?;
    let proposals = scorelint_mnx::propose::propose(source, &report.findings)
        .map_err(|error| error.to_string())?;
    serde_json::to_string(&proposals).map_err(|error| error.to_string())
}

#[wasm_bindgen(js_name = proposeFixes)]
pub fn propose_fixes_wasm(
    source: &str,
    format: &str,
    config_json: &str,
) -> Result<String, JsValue> {
    propose_fixes_json(source, format, config_json).map_err(|error| JsValue::from_str(&error))
}

#[wasm_bindgen(js_name = analyze)]
pub fn analyze_wasm(source: &str, format: &str, config_json: &str) -> Result<String, JsValue> {
    analyze_json(source, format, config_json).map_err(|error| JsValue::from_str(&error))
}

#[wasm_bindgen(js_name = analyzeMscz)]
pub fn analyze_mscz_wasm(
    bytes: &[u8],
    file_name: Option<String>,
    config_json: &str,
) -> Result<String, JsValue> {
    analyze_mscz_json(bytes, file_name.as_deref(), config_json)
        .map_err(|error| JsValue::from_str(&error))
}

#[wasm_bindgen(js_name = analyzeMxl)]
pub fn analyze_mxl_wasm(bytes: &[u8], config_json: &str) -> Result<String, JsValue> {
    analyze_mxl_json(bytes, config_json).map_err(|error| JsValue::from_str(&error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use scorelint_core::{CoverageStatus, Report};

    #[test]
    fn proposes_fixes_matching_the_report() {
        let score = include_str!("../../../fixtures/orchestral-demo.mnx");
        let config = r#"{"rules":{"rhythm/strong-boundary":"info","rhythm/beam-boundary":"info"}}"#;
        let report: serde_json::Value =
            serde_json::from_str(&analyze_json(score, "mnx", config).unwrap()).unwrap();
        let set: serde_json::Value =
            serde_json::from_str(&propose_fixes_json(score, "mnx", config).unwrap()).unwrap();
        assert_eq!(set["kind"], "scorelint-fix-proposals");
        assert_eq!(set["source"]["sha256"], report["sourceSha256"]);
        for proposal in set["proposals"].as_array().unwrap() {
            assert!(report["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|finding| {
                    finding["ruleId"] == proposal["ruleId"]
                        && finding["location"]["selector"] == proposal["location"]["selector"]
                        && finding["message"] == proposal["message"]
                        && finding["severity"] == proposal["severity"]
                }));
        }
        assert!(propose_fixes_json(score, "musicxml", "{}").is_err());
    }

    #[test]
    fn reports_message_ids_with_their_templates() {
        let score = include_str!("../../../fixtures/orchestral-demo.mnx");
        let report: serde_json::Value =
            serde_json::from_str(&analyze_json(score, "mnx", "{}").unwrap()).unwrap();
        assert_eq!(report["schemaVersion"], 2);
        let finding = &report["findings"][0];
        let rule = finding["ruleId"].as_str().unwrap();
        let id = finding["messageId"].as_str().unwrap();
        assert!(report["ruleMessages"][rule][id].is_string());
    }

    #[test]
    fn reports_disabled_external_execution_and_configuration_errors() {
        let score = r#"{"mnx":{"version":1},"global":{"measures":[]},"parts":[]}"#;
        let config = r#"{"plugins":{"custom/check":{"command":"untrusted"}}}"#;
        let report: Report =
            serde_json::from_str(&analyze_json(score, "mnx", config).unwrap()).unwrap();
        let external = report
            .coverage
            .iter()
            .find(|item| item.rule_id == "custom/check")
            .unwrap();
        assert_eq!(external.status, CoverageStatus::NotChecked);
        assert!(analyze_json(score, "mnx", r#"{"rules":{"typo":"error"}}"#).is_err());
        assert!(analyze_json(score, "unknown", "{}").is_err());
    }
}
