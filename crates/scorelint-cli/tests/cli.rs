use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{json, Value};
use tempfile::TempDir;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join(name)
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scorelint"))
        .args(args)
        .output()
        .expect("scorelint must start")
}

fn parsed(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{error}; stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn copy_demo(directory: &TempDir, name: &str) -> PathBuf {
    let path = directory.path().join(name);
    fs::copy(fixture("orchestral-demo.mnx"), &path).unwrap();
    path
}

#[test]
fn extends_resolves_nested_paths_and_layers_over_the_cli_base() {
    let directory = TempDir::new().unwrap();
    copy_demo(&directory, "demo.mnx");
    let root = directory.path();
    fs::create_dir(root.join("styles")).unwrap();
    for (file, contents) in [
        (
            "styles/parent.json",
            r#"{"extends":["../strict.json"],"rules":{"orchestral/range":"info"}}"#,
        ),
        ("strict.json", r#"{"rules":{"orchestral/range":"error"}}"#),
        (
            "scorelint.json",
            r#"{"extends":["styles/parent.json","strict.json"],"rules":{"rhythm/tie-pitch":"off"}}"#,
        ),
        (
            "demo.mnx.scorelint.json",
            r#"{"parts":{"PViola":{"rules":{"orchestral/range":"warning"}}}}"#,
        ),
    ] {
        fs::write(root.join(file), contents).unwrap();
    }
    let lint = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_scorelint"))
            .current_dir(root)
            .args(["--format", "json"])
            .args(args)
            .arg("demo.mnx")
            .output()
            .unwrap();
        parsed(&output)["files"][0]["report"].clone()
    };
    let range_level = |report: &Value| {
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|finding| finding["ruleId"] == "orchestral/range")
            .unwrap()["severity"]
            .clone()
    };
    assert_eq!(
        range_level(&lint(&["--extends", "scorelint:default", "--no-sidecar"])),
        "error"
    );
    assert_eq!(
        range_level(&lint(&["--extends", "scorelint:default"])),
        "warning"
    );
    fs::write(root.join("scorelint.json"), r#"{"extends":[]}"#).unwrap();
    let clean = lint(&["--no-sidecar"]);
    assert!(clean["findings"].as_array().unwrap().is_empty());
    assert!(clean["coverage"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry["status"] == "disabled"));
    fs::remove_file(root.join("scorelint.json")).unwrap();
    let modern = lint(&[
        "--extends",
        "scorelint:orchestral-modern",
        "--extends",
        "strict.json",
        "--no-sidecar",
    ]);
    assert_eq!(range_level(&modern), "error");
    assert!(modern["coverage"].as_array().unwrap().iter().any(|entry| {
        entry["ruleId"] == "slur/tie-interaction" && entry["status"] == "checked"
    }));
}

#[test]
fn invalid_extends_report_the_reference_and_exit_nonzero() {
    let directory = TempDir::new().unwrap();
    let score = copy_demo(&directory, "demo.mnx");
    let root = directory.path();
    fs::write(
        root.join("loop.json"),
        r#"{"extends":["./scorelint.json"]}"#,
    )
    .unwrap();
    for (parent, expected) in [
        ("loop.json", "inheritance cycle"),
        ("missing.json", "missing.json"),
        ("scorelint:no-such-preset", "unknown preset"),
    ] {
        fs::write(
            root.join("scorelint.json"),
            json!({"extends": [parent]}).to_string(),
        )
        .unwrap();
        let output = run(&[score.to_str().unwrap()]);
        assert_eq!(output.status.code(), Some(2));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains(parent) && stderr.contains(expected),
            "{stderr}"
        );
    }
}

#[test]
fn legacy_sidecar_can_replace_the_project_ensemble_without_losing_rule_overrides() {
    let directory = TempDir::new().unwrap();
    let score = copy_demo(&directory, "demo.mnx");
    fs::write(
        directory.path().join("scorelint.json"),
        r#"{"preset":"orchestra","rules":{"orchestral/range":"warning"}}"#,
    )
    .unwrap();
    fs::write(
        directory.path().join("demo.mnx.scorelint.json"),
        r#"{"preset":"none"}"#,
    )
    .unwrap();
    let output = run(&["--format", "json", score.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    let report = parsed(&output);
    let findings = report["files"][0]["report"]["findings"].as_array().unwrap();
    assert!(findings
        .iter()
        .all(|finding| finding["ruleId"] != "orchestral/clef"));
    assert!(findings.iter().any(|finding| {
        finding["ruleId"] == "orchestral/range" && finding["severity"] == "warning"
    }));
}

#[test]
fn init_creates_a_preset_reference_and_requires_force_to_replace_it() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("scorelint.json");
    let init = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_scorelint"))
            .current_dir(directory.path())
            .arg("init")
            .args(args)
            .output()
            .unwrap()
    };
    let read = || serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap();
    assert!(init(&[]).status.success());
    assert_eq!(read(), json!({"extends": ["scorelint:default"]}));
    let refused = init(&["--preset", "orchestral-modern"]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("--force"));
    assert_eq!(read(), json!({"extends": ["scorelint:default"]}));
    assert!(init(&["--preset", "orchestral-modern", "--force"])
        .status
        .success());
    assert_eq!(read(), json!({"extends": ["scorelint:orchestral-modern"]}));
}

#[test]
fn compact_and_verbose_text_preserve_every_finding() {
    let score = fixture("orchestral-demo.mnx");
    let path = score.to_str().unwrap();
    let compact = run(&[path]);
    let verbose = run(&["--verbose", path]);
    let short_flag = run(&["-v", path]);
    assert_eq!(compact.status.code(), verbose.status.code());
    assert_eq!(verbose.stdout, short_flag.stdout);
    let compact = String::from_utf8(compact.stdout).unwrap();
    let verbose = String::from_utf8(verbose.stdout).unwrap();
    let report = parsed(&run(&["--format", "json", path]));
    let findings = report["files"][0]["report"]["findings"].as_array().unwrap();
    for finding in findings {
        let message = finding["message"].as_str().unwrap();
        assert_eq!(compact.matches(message).count(), 1);
        assert_eq!(verbose.matches(message).count(), 1);
    }
    assert!(compact.contains("part PViola, bar 1, beat "));
    assert!(!compact.contains("offset "));
    assert!(compact.contains("Summary: 12 findings"));
    assert!(compact.contains("Partial ["));
    assert!(!compact.contains("    assumption:"));
    assert!(!compact.contains("    suggestion:"));
    assert!(!compact.contains("    music:"));
    assert!(verbose.contains("    assumption:"));
    assert!(verbose.contains("    suggestion:"));
    assert!(verbose.contains("    music:"));
    for format in ["json", "sarif"] {
        assert_eq!(
            run(&["--format", format, path]).stdout,
            run(&["--verbose", "--format", format, path]).stdout
        );
    }
}

#[test]
fn paired_formats_produce_equivalent_findings_and_real_source_locations() {
    let mnx = fixture("orchestral-demo.mnx");
    let xml = fixture("orchestral-demo.musicxml");
    let output = run(&[
        "--format",
        "json",
        mnx.to_str().unwrap(),
        xml.to_str().unwrap(),
    ]);
    // The orchestra preset reports viola bass clef as an error.
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json = parsed(&output);
    let reports = json["files"].as_array().unwrap();
    assert_eq!(json["schemaVersion"], 2);
    assert_eq!(reports.len(), 2);
    // Every built-in finding names a template that its report declares, and
    // rendering that template with the finding's data gives its message.
    for file in reports {
        let report = &file["report"];
        for finding in report["findings"].as_array().unwrap() {
            let template = report["ruleMessages"][finding["ruleId"].as_str().unwrap()]
                [finding["messageId"].as_str().unwrap()]
            .as_str()
            .unwrap();
            let mut rendered = template.to_owned();
            for (name, value) in finding["data"].as_object().into_iter().flatten() {
                rendered = rendered.replace(&format!("{{{{{name}}}}}"), value.as_str().unwrap());
            }
            assert_eq!(rendered, finding["message"]);
        }
    }
    let signatures = |file: &Value| {
        file["report"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| {
                (
                    finding["ruleId"].as_str().unwrap().to_owned(),
                    finding["location"]["partId"].as_str().unwrap().to_owned(),
                    finding["location"]["measure"].as_str().unwrap().to_owned(),
                    finding["message"].as_str().unwrap().to_owned(),
                )
            })
            .collect::<Vec<_>>()
    };
    let expected = signatures(&reports[0]);
    assert_eq!(expected, signatures(&reports[1]));
    assert_eq!(expected.len(), 12);
    let mut counts = BTreeMap::new();
    for (rule, _, _, _) in &expected {
        *counts.entry(rule.as_str()).or_insert(0) += 1;
    }
    assert_eq!(counts["orchestral/clef"], 3);
    assert!(!counts.contains_key("orchestral/string-stops"));
    assert!(!counts.contains_key("orchestral/trombone-glissando"));
    assert_eq!(counts["orchestral/range"], 1);
    assert_eq!(counts["rhythm/strong-boundary"], 1);
    assert_eq!(counts["rhythm/beam-boundary"], 1);
    assert_eq!(counts["spelling/chromatic-direction"], 4);
    assert_eq!(counts["spelling/accidental-churn"], 1);
    assert_eq!(counts["spelling/melodic-interval"], 1);
    assert!(expected.iter().any(|entry| entry.3.contains("E#4")));
    assert!(expected
        .iter()
        .any(|entry| entry.3.contains("descending") && entry.3.contains("Eb4")));
    assert!(reports[0]["report"]["findings"][0]["location"]["selector"]
        .as_str()
        .unwrap()
        .starts_with("/parts/"));
    assert!(
        reports[1]["report"]["findings"][0]["location"]["line"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(reports[0]["report"]["coverage"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["status"] == "partial"));
}

#[test]
fn musescore_demo_matches_the_musicxml_findings() {
    let mscx = fixture("orchestral-demo.mscx");
    let xml = fixture("orchestral-demo.musicxml");
    let output = run(&[
        "--format",
        "json",
        mscx.to_str().unwrap(),
        xml.to_str().unwrap(),
    ]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json = parsed(&output);
    // MuseScore numbers parts itself, so part IDs are not compared.
    let signatures = |file: &Value| {
        file["report"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| {
                (
                    finding["ruleId"].as_str().unwrap().to_owned(),
                    finding["location"]["measure"].as_str().unwrap().to_owned(),
                    finding["message"].as_str().unwrap().to_owned(),
                )
            })
            .collect::<Vec<_>>()
    };
    let report = &json["files"][0]["report"];
    assert_eq!(report["sourceFormat"], "musescore");
    let expected = signatures(&json["files"][1]);
    assert_eq!(expected.len(), 12);
    assert_eq!(signatures(&json["files"][0]), expected);
    assert!(report["findings"][0]["location"]["line"].as_u64().unwrap() > 0);
}

#[test]
fn config_layers_change_severity_and_allow_part_exceptions() {
    let directory = TempDir::new().unwrap();
    let score = copy_demo(&directory, "piece.mnx");
    fs::write(
        directory.path().join("scorelint.json"),
        r#"{"rules":{"orchestral/clef":{"options":{"instruments":{"strings.cello":{"alto":"error"}}}}}}"#,
    )
    .unwrap();
    fs::write(
        directory.path().join("piece.mnx.scorelint.json"),
        r#"{"parts":{"PViola":{"rules":{"orchestral/clef":"off"}}}}"#,
    )
    .unwrap();
    let score_path = score.to_str().unwrap();
    let output = run(&["--format", "json", score_path]);
    assert_eq!(output.status.code(), Some(1));
    let data = parsed(&output);
    let clefs: Vec<_> = data["files"][0]["report"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["ruleId"] == "orchestral/clef")
        .map(|finding| {
            (
                finding["location"]["partId"].as_str().unwrap(),
                finding["severity"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(clefs, [("PCello", "error"), ("PBass", "warning")]);
    let without_sidecar = parsed(&run(&["--format", "json", "--no-sidecar", score_path]));
    assert_eq!(
        without_sidecar["files"][0]["report"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|finding| finding["ruleId"] == "orchestral/clef")
            .count(),
        3
    );
    fs::write(
        directory.path().join("scorelint.json"),
        r#"{"rules":{"typo":"error"}}"#,
    )
    .unwrap();
    let invalid = run(&[score_path]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("unknown rule"));
}

#[test]
fn rule_selection_runs_only_the_named_rules() {
    let directory = TempDir::new().unwrap();
    let score = copy_demo(&directory, "piece.mnx");
    // Settings for unselected rules stay valid but do not apply.
    fs::write(
        directory.path().join("scorelint.json"),
        r#"{"rules":{"orchestral/clef":"error","orchestral/range":"error"}}"#,
    )
    .unwrap();
    let path = score.to_str().unwrap();
    let rule_ids = |output: &Output, key: &str| -> BTreeSet<String> {
        parsed(output)["files"][0]["report"][key]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["ruleId"].as_str().unwrap().to_owned())
            .collect()
    };
    let full = run(&["--format", "json", path]);
    assert!(rule_ids(&full, "coverage").len() > 2);
    let listed = run(&[
        "--format",
        "json",
        "--rule",
        "orchestral/clef,spelling/melodic-interval",
        path,
    ]);
    let repeated = run(&[
        "--format",
        "json",
        "--rule",
        "orchestral/clef",
        "--rule",
        "spelling/melodic-interval",
        path,
    ]);
    assert_eq!(listed.stdout, repeated.stdout);
    let expected: BTreeSet<String> = ["orchestral/clef", "spelling/melodic-interval"]
        .map(str::to_owned)
        .into();
    assert_eq!(rule_ids(&listed, "coverage"), expected);
    let findings = rule_ids(&listed, "findings");
    assert!(findings.contains("orchestral/clef"));
    assert!(findings.is_subset(&expected));
    assert_eq!(listed.status.code(), Some(1));

    let unknown = run(&["--rule", "orchestral/typo", path]);
    assert_eq!(unknown.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains("unknown rule \"orchestral/typo\""));
    assert!(stderr.contains("orchestral/clef"));

    fs::write(
        directory.path().join("scorelint.json"),
        r#"{"rules":{"typo":"error"}}"#,
    )
    .unwrap();
    let invalid = run(&["--rule", "orchestral/clef", path]);
    assert_eq!(invalid.status.code(), Some(2));
}

#[test]
fn ignores_are_visible_revision_bound_and_exported_to_sarif() {
    let directory = TempDir::new().unwrap();
    let score = copy_demo(&directory, "piece #1.mnx");
    let score_path = score.to_str().unwrap();
    let baseline = parsed(&run(&["--format", "json", score_path]));
    let report = &baseline["files"][0]["report"];
    let selector = report["findings"][0]["location"]["selector"]
        .as_str()
        .unwrap();
    let sidecar = directory.path().join("piece #1.mnx.scorelint.json");
    fs::write(
        sidecar,
        serde_json::to_string(&json!({
            "ignore": [{
                "rule": "orchestral/clef",
                "selector": selector,
                "sourceSha256": report["sourceSha256"],
                "reason": "Intentional for this example"
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    let ignored = parsed(&run(&["--format", "json", score_path]));
    assert_eq!(
        ignored["files"][0]["report"]["findings"]
            .as_array()
            .unwrap()
            .len(),
        11
    );
    assert_eq!(
        ignored["files"][0]["report"]["suppressed"][0]["reason"],
        "Intentional for this example"
    );
    assert!(ignored["files"][0]["report"]
        .get("unmatchedIgnores")
        .is_none());
    let sarif = parsed(&run(&["--format", "sarif", score_path]));
    assert_eq!(sarif["version"], "2.1.0");
    let results = sarif["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 12);
    assert!(
        results
            .iter()
            .any(|result| result["suppressions"][0]["justification"]
                == "Intentional for this example")
    );
    let uri = results[0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"]
        .as_str()
        .unwrap();
    assert!(uri.contains("%20") && uri.contains("%23"));
    let rules = sarif["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .unwrap();
    for result in results {
        let message = &result["message"];
        let rule = rules
            .iter()
            .find(|rule| rule["id"] == result["ruleId"])
            .unwrap();
        let mut text = rule["messageStrings"][message["id"].as_str().unwrap()]["text"]
            .as_str()
            .unwrap()
            .to_owned();
        for (index, argument) in message["arguments"].as_array().unwrap().iter().enumerate() {
            text = text.replace(&format!("{{{index}}}"), argument.as_str().unwrap());
        }
        assert_eq!(text, message["text"]);
    }

    let source = fs::read_to_string(&score).unwrap();
    fs::write(&score, format!("{source}\n")).unwrap();
    let stale = parsed(&run(&["--format", "json", score_path]));
    assert_eq!(
        stale["files"][0]["report"]["findings"]
            .as_array()
            .unwrap()
            .len(),
        12
    );
    assert_eq!(
        stale["files"][0]["report"]["unmatchedIgnores"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

fn plugin_script(directory: &TempDir, response: &Value) -> (String, Vec<String>, PathBuf, PathBuf) {
    let marker = directory.path().join("executed");
    let response_path = directory.path().join("response.json");
    fs::write(&response_path, serde_json::to_vec(response).unwrap()).unwrap();
    #[cfg(windows)]
    {
        let script = directory.path().join("plugin.cmd");
        fs::write(
            &script,
            format!(
                "@echo off\r\nmore >nul\r\necho executed>\"{}\"\r\ntype \"{}\"\r\n",
                marker.display(),
                response_path.display()
            ),
        )
        .unwrap();
        (
            std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_owned()),
            vec![
                "/D".to_owned(),
                "/C".to_owned(),
                script.to_string_lossy().into_owned(),
            ],
            marker,
            response_path,
        )
    }
    #[cfg(not(windows))]
    {
        fn quote(path: &Path) -> String {
            format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
        }
        let script = directory.path().join("plugin.sh");
        fs::write(
            &script,
            format!(
                "cat >/dev/null\nprintf executed > {}\ncat {}\n",
                quote(&marker),
                quote(&response_path)
            ),
        )
        .unwrap();
        (
            "sh".to_owned(),
            vec![script.to_string_lossy().into_owned()],
            marker,
            response_path,
        )
    }
}

#[test]
fn external_rules_require_explicit_trust_and_apply_part_levels() {
    let directory = TempDir::new().unwrap();
    let score = copy_demo(&directory, "piece.mnx");
    let finding = |part| {
        json!({
            "ruleId": "example/check", "severity": "info", "category": "example",
            "message": "example finding", "location": {"selector": "/example", "partId": part}
        })
    };
    let mut doubtful = finding("PTrombone");
    doubtful["confidence"] = json!("low");
    let response = json!({
        "apiVersion": 1,
        "findings": [finding("PViola"), finding("PTrombone"), doubtful],
        "status": "checked"
    });
    let (command, args, marker, response_path) = plugin_script(&directory, &response);
    fs::write(
        directory.path().join("scorelint.json"),
        serde_json::to_vec(&json!({
            "plugins":{"example/check":{"command":command,"args":args}},
            "rules":{"example/check":{"level":"error","minConfidence":"medium"}},
            "parts":{"PViola":{"rules":{"example/check":"off"}}}
        }))
        .unwrap(),
    )
    .unwrap();
    let score_path = score.to_str().unwrap();
    let blocked = parsed(&run(&["--format", "json", score_path]));
    assert!(!marker.exists());
    assert!(blocked["files"][0]["report"]["coverage"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["ruleId"] == "example/check" && entry["status"] == "notChecked"));
    let enabled = run(&["--allow-plugins", "--format", "json", score_path]);
    assert_eq!(
        enabled.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&enabled.stderr)
    );
    assert!(marker.exists());
    let report = parsed(&enabled);
    let plugin_findings: Vec<_> = report["files"][0]["report"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["ruleId"] == "example/check")
        .collect();
    assert_eq!(plugin_findings.len(), 1);
    assert_eq!(plugin_findings[0]["location"]["partId"], "PTrombone");
    assert_eq!(plugin_findings[0]["severity"], "error");
    assert_eq!(report["files"][0]["report"]["belowMinConfidence"], 1);
    fs::write(
        response_path,
        br#"{"apiVersion":2,"findings":[],"status":"checked"}"#,
    )
    .unwrap();
    let incompatible = run(&["--allow-plugins", score_path]);
    assert_eq!(incompatible.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&incompatible.stderr).contains("incompatible protocol version"));
}

#[test]
fn strict_mode_fails_when_checks_are_incomplete() {
    let score = fixture("orchestral-demo.mnx");
    let output = run(&["--strict", score.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Partial"));
}

#[test]
fn directories_are_searched_and_unreadable_scores_do_not_stop_the_run() {
    let directory = TempDir::new().unwrap();
    copy_demo(&directory, "good.mnx");
    let broken = directory.path().join("nested").join("broken.mnx");
    fs::create_dir(broken.parent().unwrap()).unwrap();
    fs::write(&broken, "not json").unwrap();

    let output = run(&["-f", "json", directory.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(2));
    let files = parsed(&output)["files"].as_array().unwrap().clone();
    assert_eq!(files.len(), 1);
    assert!(files[0]["path"].as_str().unwrap().ends_with("good.mnx"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("broken.mnx"));
}

#[test]
fn fix_regroups_plain_rests_in_mnx_and_musicxml() {
    let dir = TempDir::new().unwrap();
    let mnx_path = dir.path().join("rests.mnx");
    let xml_path = dir.path().join("rests.musicxml");
    let note = r#"{"type":"event","id":"entrance","duration":{"base":"half"},"notes":[{"pitch":{"step":"C","octave":4}}]}"#;
    let mnx = format!(
        r#"{{"mnx":{{"version":1}},"global":{{"measures":[{{"time":{{"count":4,"unit":4}}}},{{}}]}},
        "parts":[{{"id":"P1","measures":[
        {{"sequences":[{{"content":[{quarter},{quarter},{note}]}}]}},
        {{"sequences":[{{"voice":"1","content":[{half},{half}]}}]}}
        ]}}]}}"#,
        quarter = r#"{"type":"event","duration":{"base":"quarter"},"rest":{}}"#,
        half = r#"{"type":"event","duration":{"base":"half"},"rest":{}}"#,
    );
    let xml = r#"<score-partwise version="4.0">
<part-list><score-part id="P1"><part-name>Flute</part-name></score-part></part-list><part id="P1">
<measure number="1"><attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
<note><rest/><duration>1</duration><type>quarter</type></note>
<note><rest/><duration>1</duration><type>quarter</type></note>
<note id="entrance"><pitch><step>C</step><octave>4</octave></pitch><duration>2</duration><type>half</type></note>
</measure><measure number="2"><note><rest/><duration>2</duration><type>half</type></note><note><rest/><duration>2</duration><type>half</type></note></measure>
</part></score-partwise>"#;
    fs::write(&mnx_path, &mnx).unwrap();
    fs::write(&xml_path, xml).unwrap();
    let paths = [mnx_path.to_str().unwrap(), xml_path.to_str().unwrap()];
    let preview = run(&["fix", "--dry-run", paths[0], paths[1]]);
    assert!(preview.status.success(), "{preview:?}");
    assert_eq!(
        String::from_utf8_lossy(&preview.stdout)
            .matches("Would apply [rhythm/rest-grouping]")
            .count(),
        4
    );
    assert_eq!(fs::read_to_string(&mnx_path).unwrap(), mnx);
    assert_eq!(fs::read_to_string(&xml_path).unwrap(), xml);
    let applied = run(&["fix", paths[0], paths[1]]);
    assert!(applied.status.success(), "{applied:?}");
    for path in paths {
        let output = fs::read_to_string(path).unwrap();
        let score = if path.ends_with(".mnx") {
            assert!(output.contains(note));
            scorelint_mnx::parse(&output).unwrap()
        } else {
            assert!(output.contains(r#"<note id="entrance"><pitch><step>C</step><octave>4</octave></pitch><duration>2</duration><type>half</type></note>"#));
            scorelint_musicxml::parse(&output).unwrap()
        };
        let measures = &score.parts[0].measures;
        assert_eq!(measures[0].events.len(), 2);
        assert_eq!(
            measures[0].events[0].kind,
            scorelint_core::model::EventKind::Rest
        );
        assert_eq!(
            measures[0].events[0].duration,
            scorelint_core::Time::new(1, 2)
        );
        assert_eq!(measures[0].events[1].start, scorelint_core::Time::new(1, 2));
        assert_eq!(measures[1].events.len(), 1);
        assert!(measures[1].events[0].full_measure_rest);
    }
    let rerun = run(&["fix", paths[0], paths[1]]);
    assert!(rerun.status.success(), "{rerun:?}");
    assert_eq!(
        String::from_utf8_lossy(&rerun.stdout)
            .matches("No edits proposed")
            .count(),
        2
    );
}

#[test]
fn fix_previews_with_dry_run_then_writes_mnx_and_musicxml() {
    let directory = TempDir::new().unwrap();
    let root = directory.path();
    fs::write(
        root.join("scorelint.json"),
        r#"{"rules":{"voice/blank-measure":"info"}}"#,
    )
    .unwrap();
    let rest = r#"{"content":[],"fullMeasure":{}}"#;
    let note = r#"{"content":[{"type":"event","duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}]}"#;
    let mnx = format!(
        r#"{{"mnx":{{"version":1}},"global":{{"measures":[{{"time":{{"count":4,"unit":4}}}},{{}},{{}},{{}},{{}}]}},"parts":[{{"id":"P1","measures":[
{{"sequences":[{rest}]}},
{{"sequences":[]}},
{{"sequences":[{note}]}},
{{"clefs":[]}},
{{"sequences":[{rest}]}}]}}]}}"#
    );
    let musicxml = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>Flute</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1"><attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes><note><rest measure="yes"/><duration>4</duration></note></measure>
    <measure number="2"></measure>
    <measure number="3"><note><rest measure="yes"/><duration>4</duration></note></measure>
  </part>
</score-partwise>
"#;
    fs::write(root.join("score.mnx"), &mnx).unwrap();
    fs::write(root.join("score.musicxml"), musicxml).unwrap();
    let fix = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_scorelint"))
            .current_dir(root)
            .arg("fix")
            .args(args)
            .args(["score.mnx", "score.musicxml"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };

    let preview = fix(&["--dry-run"]);
    assert!(preview.contains("Would apply [voice/blank-measure] part P1, bar 4, staff 1"));
    // The blank bar 2 before an entrance may be an omitted cue, so it has no edit.
    assert!(preview.contains("1 findings without a proposed edit were left for review"));
    assert!(preview.contains("1 changes would be applied, 0 skipped"));
    assert!(preview.contains("Would apply [voice/blank-measure] part P1, bar 2"));
    assert_eq!(fs::read_to_string(root.join("score.mnx")).unwrap(), mnx);
    assert_eq!(
        fs::read_to_string(root.join("score.musicxml")).unwrap(),
        musicxml
    );

    let applied = fix(&[]);
    assert!(applied.contains("1 changes applied, 0 skipped"));
    assert_eq!(
        fs::read_to_string(root.join("score.mnx")).unwrap(),
        mnx.replace(
            r#"{"clefs":[]}"#,
            r#"{"clefs":[], "sequences": [{ "content": [], "fullMeasure": {} }]}"#
        )
    );
    assert_eq!(
        fs::read_to_string(root.join("score.musicxml")).unwrap(),
        musicxml.replace(
            r#"<measure number="2"></measure>"#,
            r#"<measure number="2"><note><rest measure="yes"/><duration>4</duration><voice>1</voice></note></measure>"#
        )
    );

    let lint = Command::new(env!("CARGO_BIN_EXE_scorelint"))
        .current_dir(root)
        .args(["--format", "json", "score.mnx"])
        .output()
        .unwrap();
    let findings = &parsed(&lint)["files"][0]["report"]["findings"];
    assert_eq!(findings.as_array().unwrap().len(), 1);
    assert_eq!(findings[0]["location"]["measure"], "2");
    let again = fix(&[]);
    assert!(again.contains("No edits proposed"));
}
