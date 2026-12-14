use scorelint_core::{analyze_with_rules, Config, CoverageStatus, Report, Severity};
use scorelint_rules::SlurTieInteractionRule;
use serde_json::{json, Value};

const ID: &str = "slur/tie-interaction";

fn fixture() -> Value {
    let note = |id, target: Option<&str>| {
        let mut note = json!({"id": id, "pitch": {"step": "C", "octave": 4}});
        if let Some(target) = target {
            note["ties"] = json!([{"target": target}]);
        }
        note
    };
    let event = |id, notes| json!({"id": id, "duration": {"base": "half"}, "notes": notes});
    let mut source = event("source", vec![note("source-note", None)]);
    source["slurs"] = json!([{"target": "first", "side": "up"}]);
    json!({
        "mnx": {"version": 1},
        "global": {"measures": [{"time": {"count": 4, "unit": 4}}, {}]},
        "parts": [{"id": "p", "measures": [
            {"sequences": [{"content": [source, event("first", vec![note("n1", Some("n2"))])]}]},
            {"sequences": [{"content": [
                event("middle", vec![note("n2", Some("n3"))]),
                event("last", vec![note("n3", None)])
            ]}]}
        ]}]
    })
}

fn event(input: &mut Value, measure: usize, index: usize) -> &mut Value {
    &mut input["parts"][0]["measures"][measure]["sequences"][0]["content"][index]
}

fn analyze(input: &Value, config: &str) -> Report {
    let score = scorelint_mnx::parse(&input.to_string()).unwrap();
    let before = serde_json::to_value(&score).unwrap();
    let mut config: Config = serde_json::from_str(config).unwrap();
    if config.extends.is_none() {
        config.extends = Some(vec!["scorelint:orchestral-modern".to_owned()]);
    }
    let report = analyze_with_rules(&score, &config, &[&SlurTieInteractionRule]).unwrap();
    assert_eq!(before, serde_json::to_value(&score).unwrap());
    report
}

#[test]
fn phrase_slur_proposes_last_note_across_a_barline_without_mutation() {
    let mut input = fixture();
    // The final event is a chord; the proposal must still name n3, not just its event.
    event(&mut input, 1, 1)["notes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "other", "pitch": {"step": "E", "octave": 4}}));
    let report = analyze(&input, "{}");
    assert_eq!(report.coverage[0].status, CoverageStatus::Checked);
    let [finding] = report.findings.as_slice() else {
        panic!("expected one finding")
    };
    assert_eq!(finding.rule_id, ID);
    assert_eq!(finding.severity, Severity::Warning);
    assert!(finding.location.selector.ends_with("/content/0/slurs/0"));
    let edit = serde_json::to_value(&finding.suggestion.as_ref().unwrap().edit).unwrap();
    assert_eq!(edit["kind"], "moveSlurEnd");
    assert_eq!(edit["target"]["elementId"], "last");
    assert_eq!(edit["endNote"]["elementId"], "n3");
    assert!(edit["endNote"]["selector"]
        .as_str()
        .unwrap()
        .ends_with("/content/1/notes/0"));
    assert_eq!(
        finding.related_locations.last().unwrap().measure_index,
        Some(1)
    );
    event(&mut input, 0, 0)["slurs"][0] = json!({"target": "middle"});
    let middle = analyze(&input, "{}");
    assert_eq!(middle.findings.len(), 1);
    assert!(middle.findings[0].suggestion.is_some());
    event(&mut input, 1, 1)
        .as_object_mut()
        .unwrap()
        .remove("id");
    assert!(analyze(&input, "{}").findings[0].suggestion.is_none());

    let score = scorelint_mnx::parse(&fixture().to_string()).unwrap();
    assert!(!scorelint_rules::analyze(&score, &Config::default())
        .unwrap()
        .findings
        .iter()
        .any(|finding| finding.rule_id == ID));
}

#[test]
fn traditional_preset_leaves_slurs_off_but_projects_can_enforce_tie_start() {
    let mut input = fixture();
    let traditional = r#"{"extends":["scorelint:orchestral-traditional"]}"#;
    let strict = r#"{
        "extends":["scorelint:orchestral-traditional"],
        "rules":{"slur/tie-interaction":{"level":"warning","options":{"endpoint":"tie-start"}}}
    }"#;
    assert_eq!(
        analyze(&input, traditional).coverage[0].status,
        CoverageStatus::Disabled
    );
    assert!(analyze(&input, strict).findings.is_empty());
    event(&mut input, 0, 0)["slurs"][0] = json!({"target": "last", "endNote": "n3"});
    let report = analyze(&input, strict);
    assert_eq!(report.findings.len(), 1);
    assert!(report.findings[0].message.contains("after the first note"));
    assert_eq!(
        report.findings[0].related_locations[1]
            .element_id
            .as_deref(),
        Some("n1")
    );
}

#[test]
fn chord_end_note_disambiguates_and_unresolved_chords_never_get_an_edit() {
    let mut input = fixture();
    event(&mut input, 0, 1)["notes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "untied", "pitch": {"step": "D", "octave": 4}}));
    let ambiguous = analyze(&input, "{}");
    assert_eq!(ambiguous.findings.len(), 1);
    assert!(ambiguous.findings[0].suggestion.is_none());
    event(&mut input, 0, 0)["slurs"][0]["endNote"] = json!("untied");
    assert!(analyze(&input, "{}").findings.is_empty());
    event(&mut input, 0, 0)["slurs"][0]["endNote"] = json!("n1");
    assert!(analyze(&input, "{}").findings[0].suggestion.is_some());
}

#[test]
fn grace_to_principal_is_exempt_and_tuplet_phrase_slurs_are_checked() {
    let mut input = fixture();
    let source = event(&mut input, 0, 0).clone();
    event(&mut input, 0, 0).clone_from(&json!({"type": "grace", "content": [source.clone()]}));
    assert!(analyze(&input, "{}").findings.is_empty());
    event(&mut input, 0, 0).clone_from(&json!({
        "type": "tuplet", "content": [source],
        "inner": {"multiple": 3, "duration": {"base": "half"}},
        "outer": {"multiple": 2, "duration": {"base": "half"}}
    }));
    let report = analyze(&input, "{}");
    assert_eq!(report.findings.len(), 1);
    assert!(report.findings[0]
        .location
        .selector
        .ends_with("/content/0/content/0/slurs/0"));
}

#[test]
fn terminal_or_untied_targets_do_not_warn_and_configuration_is_respected() {
    let mut input = fixture();
    event(&mut input, 0, 0)["slurs"][0] = json!({"target": "last", "endNote": "n3"});
    assert!(analyze(&input, "{}").findings.is_empty());
    event(&mut input, 0, 0)["slurs"][0] = json!({"target": "first"});
    event(&mut input, 0, 1)["notes"][0]
        .as_object_mut()
        .unwrap()
        .remove("ties");
    assert!(analyze(&input, "{}").findings.is_empty());
    assert!(analyze(
        &fixture(),
        r#"{"parts":{"p":{"rules":{"slur/tie-interaction":"off"}}}}"#
    )
    .findings
    .is_empty());
    let elevated = analyze(&fixture(), r#"{"rules":{"slur/tie-interaction":"error"}}"#);
    assert_eq!(elevated.findings[0].severity, Severity::Error);
}

#[test]
fn incomplete_branching_and_cyclic_chains_do_not_get_edits() {
    for ties in [
        json!([{"target": "missing"}]),
        json!([{}]),
        json!([{"target": "n1"}]),
        json!([{"target": "n3"}, {"target": "n1"}]),
    ] {
        let mut input = fixture();
        event(&mut input, 1, 0)["notes"][0]["ties"] = ties;
        let report = analyze(&input, "{}");
        assert_eq!(report.findings.len(), 1);
        assert!(report.findings[0].suggestion.is_none());
        assert_eq!(report.coverage[0].status, CoverageStatus::Partial);
    }
}

#[test]
fn unsupported_or_invalid_endpoints_are_explicitly_incomplete() {
    for slur in [
        json!({"target": "missing"}),
        json!({"target": "first", "endNote": "n3"}),
    ] {
        let mut input = fixture();
        event(&mut input, 0, 0)["slurs"][0] = slur;
        let report = analyze(&input, "{}");
        assert!(report.findings.is_empty());
        assert_eq!(report.coverage[0].status, CoverageStatus::Partial);
    }
    for ties in [
        json!([{"target": "n2", "targetType": "crossJump"}]),
        json!([{"target": "n2", "targetType": "arpeggio"}]),
        json!([{"target": "n2", "lv": true}]),
    ] {
        let mut input = fixture();
        event(&mut input, 0, 1)["notes"][0]["ties"] = ties;
        let report = analyze(&input, "{}");
        assert!(report.findings.is_empty());
        assert_eq!(report.coverage[0].status, CoverageStatus::Partial);
    }
    let mut score = scorelint_mnx::parse(&fixture().to_string()).unwrap();
    score.parts[0].slurs = None;
    let config = serde_json::from_str(r#"{"extends":["scorelint:orchestral-modern"]}"#).unwrap();
    let report = analyze_with_rules(&score, &config, &[&SlurTieInteractionRule]).unwrap();
    assert_eq!(report.coverage[0].status, CoverageStatus::NotChecked);
    assert!(!report.coverage[0].reasons.is_empty());
}
