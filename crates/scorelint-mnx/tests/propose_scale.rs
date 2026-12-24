//! Fix proposals made measure by measure match those made by applying each
//! edit to the whole document, and stay fast on large scores.

use std::time::{Duration, Instant};

use scorelint_core::diagnostic::{SemanticEdit, Suggestion};
use scorelint_core::pitch::{Pitch, Step};
use scorelint_core::{Config, Finding, SourceLocation, Time};
use scorelint_mnx::parse;
use scorelint_mnx::propose::{propose_by_document, propose_counting_document_edits};
use serde_json::{json, Value};

/// Every rule that proposes an edit, at the levels the Viritura editor uses.
fn config() -> Config {
    serde_json::from_value(json!({
        "extends": ["scorelint:default"],
        "rules": {
            "rhythm/beam-boundary": "error",
            "rhythm/strong-boundary": "error",
            "slur/tie-interaction": "warning",
            "spelling/melodic-interval": "info",
            "spelling/chromatic-direction": "info",
            "spelling/accidental-churn": "info",
            "voice/blank-measure": "warning",
        }
    }))
    .unwrap()
}

fn findings(source: &str) -> Vec<Finding> {
    findings_with(source, &config())
}

fn findings_with(source: &str, config: &Config) -> Vec<Finding> {
    scorelint_rules::analyze(&parse(source).unwrap(), config)
        .unwrap()
        .findings
}

fn text(set: &Value) -> String {
    serde_json::to_string(set).unwrap()
}

/// Both paths give byte-identical proposal sets, without whole-document
/// fallbacks when `expect_fallbacks` is zero.
fn assert_same(source: &str, findings: &[Finding], expect_fallbacks: usize) -> Value {
    let (fast, fallbacks) = propose_counting_document_edits(source, findings).unwrap();
    let slow = propose_by_document(source, findings).unwrap();
    assert_eq!(text(&fast), text(&slow));
    assert_eq!(fallbacks, expect_fallbacks);
    fast
}

fn rule_count(set: &Value, rule: &str) -> usize {
    set["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|proposal| proposal["ruleId"] == rule)
        .count()
}

/// A finding carrying `edit`, as a rule would report it.
fn finding(rule: &str, selector: &str, edit: SemanticEdit) -> Finding {
    let mut finding: Finding = serde_json::from_value(json!({
        "ruleId": rule,
        "severity": "warning",
        "category": "test",
        "message": "test finding",
        "location": { "selector": selector },
    }))
    .unwrap();
    finding.suggestion = Some(Suggestion {
        description: "test fix".to_owned(),
        edit: Some(edit),
    });
    finding
}

fn location(selector: &str, id: &str) -> SourceLocation {
    let mut location = SourceLocation::new(selector);
    location.element_id = Some(id.to_owned());
    location
}

#[test]
fn fixtures_propose_the_same_fixes_both_ways() {
    for source in [
        include_str!("../../../fixtures/orchestral-demo.mnx"),
        include_str!("../../../fixtures/rhythm-fixes.mnx"),
    ] {
        let found = findings(source);
        assert_same(source, &found, 0);
    }
}

#[test]
fn respellings_and_slur_moves_propose_the_same_fixes_both_ways() {
    // A slur from measure 0 ends on a note tied into measure 1; notes in
    // measure 1 can be respelled, but one is tied and one is a chord tone.
    let note = |id: &str, step: &str, alter: i32, tie: Option<&str>| {
        let mut note = json!({ "id": id, "pitch": { "step": step, "octave": 4, "alter": alter } });
        if let Some(target) = tie {
            note["ties"] = json!([{ "target": target }]);
        }
        note
    };
    let event = |id: &str, notes: Vec<Value>| json!({ "type": "event", "id": id, "duration": { "base": "half" }, "notes": notes });
    let mut source = event("source", vec![note("s", "C", 0, None)]);
    source["slurs"] = json!([{ "target": "first", "side": "up" }]);
    let document = json!({
        "mnx": { "version": 1 },
        "global": { "measures": [{ "time": { "count": 4, "unit": 4 } }, {}, {}] },
        "parts": [{ "id": "p", "measures": [
            { "sequences": [{ "content": [source, event("first", vec![note("n1", "C", 0, Some("n2"))])] }] },
            { "sequences": [{ "content": [
                event("middle", vec![note("n2", "C", 0, Some("n3"))]),
                event("last", vec![note("n3", "C", 0, None), note("e", "E", 0, None)])
            ] }] },
            { "sequences": [{ "content": [
                event("sharp", vec![note("g", "G", 1, None)]),
                event("plain", vec![note("f", "F", 0, None)])
            ] }] }
        ] }]
    })
    .to_string();
    let found = findings(&document);
    let slur = "/parts/0/measures/0/sequences/0/content/0/slurs/0";
    let note_at = |measure: usize, event: usize, note: usize| {
        format!("/parts/0/measures/{measure}/sequences/0/content/{event}/notes/{note}")
    };
    let pitch = |step: Step, alter: i16, octave: i16| Pitch {
        step,
        alter,
        octave,
    };
    let respell = |selector: String, id: &str, written: Pitch, sounding_midi: i16| {
        finding(
            "spelling/test",
            &selector,
            SemanticEdit::Respell {
                location: location(&selector, id),
                written,
                sounding_midi,
            },
        )
    };
    let move_slur = |event: &str, event_selector: &str, note: &str, note_selector: &str| {
        finding(
            "slur/tie-interaction",
            slur,
            SemanticEdit::MoveSlurEnd {
                location: SourceLocation::new(slur),
                target: Box::new(location(event_selector, event)),
                end_note: Box::new(location(note_selector, note)),
            },
        )
    };
    let mut all = found.clone();
    all.extend([
        // G sharp as A flat, and F as E sharp.
        respell(note_at(2, 0, 0), "g", pitch(Step::A, -1, 4), 68),
        respell(note_at(2, 1, 0), "f", pitch(Step::E, 1, 4), 65),
        // Tied notes and changed pitches are skipped.
        respell(note_at(1, 0, 0), "n2", pitch(Step::B, 1, 3), 60),
        respell(note_at(2, 1, 0), "f", pitch(Step::G, -2, 4), 66),
        // The note is no longer the one the rule saw.
        respell(note_at(2, 1, 0), "other", pitch(Step::E, 1, 4), 65),
        move_slur(
            "last",
            "/parts/0/measures/1/sequences/0/content/1",
            "n3",
            &note_at(1, 1, 0),
        ),
        move_slur(
            "middle",
            "/parts/0/measures/1/sequences/0/content/0",
            "n2",
            &note_at(1, 0, 0),
        ),
        // Not reached by the slur's ties.
        move_slur(
            "last",
            "/parts/0/measures/1/sequences/0/content/1",
            "e",
            &note_at(1, 1, 1),
        ),
    ]);
    let set = assert_same(&document, &all, 0);
    assert_eq!(rule_count(&set, "spelling/test"), 2);
    assert_eq!(rule_count(&set, "slur/tie-interaction"), 3);
}

#[test]
fn marked_and_slurred_splits_propose_the_same_fixes_both_ways() {
    // Slurs from measure 0 end on the crossing notes of measure 1, which
    // carry markings, lyrics, and slurs of their own.
    let event = |id: &str, base: &str, note: &str| {
        json!({ "type": "event", "id": id, "duration": { "base": base },
            "notes": [{ "id": note, "pitch": { "step": "C", "octave": 4 } }] })
    };
    let mut from = event("w", "half", "wn");
    from["slurs"] = json!([{ "target": "x", "endNote": "xn" }]);
    let mut other = event("v", "half", "vn");
    other["slurs"] = json!([{ "target": "x" }]);
    let mut crossing = event("x", "half", "xn");
    crossing["markings"] = json!({ "accent": {}, "staccato": {}, "tremolo": { "marks": 3 } });
    crossing["lyrics"] = json!({ "lines": { "1": { "text": "la" } } });
    crossing["slurs"] = json!([{ "target": "z" }]);
    let mut rest = json!({ "type": "event", "duration": { "base": "half" }, "rest": {} });
    rest["markings"] = json!({ "breath": {} });
    let mut unknown = event("u", "half", "un");
    unknown["markings"] = json!({ "bowDirection": { "direction": "up" } });
    let eighth = |id: &str| event(id, "eighth", &format!("{id}n"));
    let dotted = |id: &str| {
        let mut event = event(id, "quarter", &format!("{id}n"));
        event["duration"]["dots"] = json!(1);
        event
    };
    let document = json!({
        "mnx": { "version": 1 },
        "global": { "measures": [{ "time": { "count": 4, "unit": 4 } }, {}, {}, {}] },
        "parts": [{ "id": "p", "measures": [
            { "sequences": [{ "content": [from, other] }] },
            { "sequences": [{ "content": [eighth("a"), crossing, dotted("z")] }] },
            { "sequences": [{ "content": [eighth("b"), rest, dotted("c")] }] },
            { "sequences": [{ "content": [eighth("d"), unknown, dotted("e")] }] }
        ] }]
    })
    .to_string();
    let found = findings(&document);
    let set = assert_same(&document, &found, 0);
    // The marked note and rest are split; the unknown marking is not.
    let selectors: Vec<&str> = set["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|proposal| proposal["location"]["selector"].as_str().unwrap())
        .collect();
    assert_eq!(
        selectors,
        [
            "/parts/0/measures/2/sequences/0/content/1",
            "/parts/0/measures/1/sequences/0/content/1",
        ]
    );
    assert!(found
        .iter()
        .any(|finding| finding.location.selector == "/parts/0/measures/3/sequences/0/content/1"));
}

#[test]
fn edits_outside_part_measures_fall_back_to_the_whole_document() {
    let source = include_str!("../../../fixtures/rhythm-fixes.mnx");
    let edit = SemanticEdit::SplitEvent {
        location: SourceLocation::new("/global/measures/0"),
        durations: vec![Time::new(1, 4), Time::new(1, 4)],
    };
    let found = [finding("rhythm/test", "/global/measures/0", edit)];
    let set = assert_same(source, &found, 1);
    assert_eq!(set["proposals"], json!([]));
}

/// A score of `parts` parts and `measures` measures. Every `every`th measure
/// has a note and a rest across the half bar and a beam across it; the rest
/// hold plain, correctly beamed eighths.
fn synthetic(parts: usize, measures: usize, every: usize) -> String {
    let note = |id: &str, base: &str, dots: u32, step: &str| {
        format!(
            r#"{{"type":"event","id":"{id}","duration":{{"base":"{base}","dots":{dots}}},"notes":[{{"id":"{id}n","pitch":{{"step":"{step}","octave":5}}}}]}}"#
        )
    };
    let rest =
        |base: &str| format!(r#"{{"type":"event","duration":{{"base":"{base}"}},"rest":{{}}}}"#);
    let steps = ["C", "D", "E", "F", "G", "A", "B", "C"];
    let mut part_texts = Vec::new();
    for part in 0..parts {
        let mut measure_texts = Vec::new();
        for measure in 0..measures {
            let id = |n: usize| format!("p{part}m{measure}e{n}");
            let eighths: Vec<String> = (0..8)
                .map(|n| note(&id(n), "eighth", 0, steps[n]))
                .collect();
            let beam = |from: usize, to: usize| {
                let ids: Vec<String> = (from..to).map(|n| format!("\"{}\"", id(n))).collect();
                format!(r#"{{"events":[{}]}}"#, ids.join(","))
            };
            measure_texts.push(if measure % every == 0 {
                format!(
                    r#"{{"sequences":[{{"content":[{},{},{},{}]}},{{"voice":"2","content":[{}]}}],"beams":[{},{},{}]}}"#,
                    note(&id(10), "eighth", 0, "C"),
                    rest("quarter"),
                    note(&id(11), "quarter", 1, "D"),
                    rest("quarter"),
                    eighths.join(","),
                    beam(0, 2),
                    beam(2, 6),
                    beam(6, 8),
                )
            } else {
                format!(
                    r#"{{"sequences":[{{"content":[{}]}}],"beams":[{},{}]}}"#,
                    eighths.join(","),
                    beam(0, 4),
                    beam(4, 8),
                )
            });
        }
        part_texts.push(format!(
            r#"{{"id":"p{part}","name":"Flute","measures":[
{}
]}}"#,
            measure_texts.join(",\n")
        ));
    }
    let globals = vec![r#"{"time":{"count":4,"unit":4}}"#; measures].join(",");
    format!(
        r#"{{"mnx":{{"version":1}},"global":{{"measures":[{globals}]}},"parts":[
{}
]}}"#,
        part_texts.join(",\n")
    )
}

fn fixable(found: &[Finding]) -> usize {
    found
        .iter()
        .filter(|finding| {
            finding
                .suggestion
                .as_ref()
                .is_some_and(|suggestion| suggestion.edit.is_some())
        })
        .count()
}

#[test]
fn synthetic_scores_propose_the_same_fixes_both_ways() {
    let source = synthetic(2, 12, 3);
    let found = findings(&source);
    let set = assert_same(&source, &found, 0);
    // Each marked measure has a rest, a note, and a beam to split.
    assert_eq!(set["proposals"].as_array().unwrap().len(), 2 * 4 * 3);
}

/// A guard against per-edit whole-document work: on a score the size of the
/// largest the editor has met, every edit is settled within its measure, and
/// proposals take a small multiple of the time one read of the score does.
#[test]
fn large_scores_are_proposed_measure_by_measure() {
    let source = synthetic(12, 220, 7);
    assert!(source.len() > 2_000_000, "{}", source.len());
    let found = findings(&source);
    assert!(fixable(&found) > 350, "{}", fixable(&found));

    let started = Instant::now();
    parse(&source).unwrap();
    let read = started.elapsed();
    let started = Instant::now();
    let (set, fallbacks) = propose_counting_document_edits(&source, &found).unwrap();
    let proposing = started.elapsed();
    assert_eq!(fallbacks, 0);
    assert_eq!(set["proposals"].as_array().unwrap().len(), fixable(&found));
    // Whole-document proposals took several hundred reads' time here.
    assert!(
        proposing < read * 20 + Duration::from_secs(1),
        "proposing took {proposing:?}, one read {read:?}"
    );
}

fn seconds(duration: Duration) -> String {
    format!("{:.2} s", duration.as_secs_f64())
}

/// Times both paths on the large synthetic score, or on every `.mnx` file in
/// the directory named by `SCORELINT_PROPOSE_SCORES` instead, if set. The
/// whole-document path is skipped for files over `SCORELINT_ORACLE_MAX_BYTES`
/// (default 5 MB). `SCORELINT_PROPOSE_CONFIG` names a configuration file to
/// use instead of every fixing rule. Run with `cargo test --release -p scorelint-mnx --test
/// propose_scale -- --ignored --nocapture`.
#[test]
#[ignore = "benchmark"]
fn benchmark() {
    let mut sources = Vec::new();
    if let Ok(directory) = std::env::var("SCORELINT_PROPOSE_SCORES") {
        let mut paths: Vec<_> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "mnx"))
            .collect();
        paths.sort();
        for path in paths {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            sources.push((name, std::fs::read_to_string(path).unwrap()));
        }
    } else {
        sources.push((
            "synthetic 12 parts x 220 measures".to_owned(),
            synthetic(12, 220, 7),
        ));
    }
    let limit: usize = std::env::var("SCORELINT_ORACLE_MAX_BYTES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(5_000_000);
    let config = match std::env::var("SCORELINT_PROPOSE_CONFIG") {
        Ok(path) => serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap(),
        Err(_) => config(),
    };
    println!("| Score | Size | Proposals | Analyze | Measure by measure | Whole document |");
    println!("|---|---|---|---|---|---|");
    for (name, source) in sources {
        let started = Instant::now();
        let found = findings_with(&source, &config);
        let analyzing = started.elapsed();
        let started = Instant::now();
        let (fast, fallbacks) = propose_counting_document_edits(&source, &found).unwrap();
        let proposing = started.elapsed();
        let whole = if source.len() <= limit {
            let started = Instant::now();
            let slow = propose_by_document(&source, &found).unwrap();
            let elapsed = started.elapsed();
            assert_eq!(text(&fast), text(&slow), "{name}");
            seconds(elapsed)
        } else {
            "skipped".to_owned()
        };
        println!(
            "| {name} | {:.1} MB | {} ({fallbacks} whole-document) | {} | {} | {whole} |",
            source.len() as f64 / 1e6,
            fast["proposals"].as_array().unwrap().len(),
            seconds(analyzing),
            seconds(proposing),
        );
    }
}
