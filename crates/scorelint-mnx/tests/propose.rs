use scorelint_core::{Config, Finding};
use scorelint_mnx::{fix::apply, parse, propose::propose};
use serde_json::{json, Value};

fn note(id: &str, base: &str, step: &str) -> String {
    let id = if id.is_empty() {
        String::new()
    } else {
        format!(r#""id":"{id}","#)
    };
    format!(
        r#"{{"type":"event",{id}"duration":{{"base":"{base}"}},"notes":[{{"pitch":{{"step":"{step}","octave":5}}}}]}}"#
    )
}

fn eighths(prefix: &str) -> String {
    (0..8)
        .map(|n| note(&format!("{prefix}{n}"), "eighth", "C"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Measure 1 has an off-beat rest and a note across the half bar in one
/// sequence; measure 2 has two beams across it in one beam list, one of which
/// leaves only single notes; measure 3 has a marked note that is not split.
fn input() -> String {
    let rest = r#"{"type":"event","duration":{"base":"quarter"},"rest":{}}"#;
    let tied = r#"{"type":"event","duration":{"base":"quarter","dots":1},"notes":[{"id":"d","pitch":{"step":"D","octave":4},"accidentalDisplay":{"show":true}}]}"#;
    let marked = r#"{"type":"event","duration":{"base":"half"},"markings":{"bowDirection":{"direction":"up"}},"notes":[{"pitch":{"step":"E","octave":4}}]}"#;
    let first = format!(
        r#"{{"sequences":[{{"content":[{},{rest},{tied},{rest}]}}]}}"#,
        note("", "eighth", "C")
    );
    let second = format!(
        r#"{{"sequences":[{{"content":[{}]}},{{"voice":"2","content":[{}]}}],
  "beams":[{{"events":["a0","a1"]}},{{"events":["a2","a3","a4","a5"]}},{{"events":["b3","b4"]}},{{"events":["b6","b7"]}}]}}"#,
        eighths("a"),
        eighths("b")
    );
    let quarter =
        note("", "quarter", "C").replace(r#""base":"quarter""#, r#""base":"quarter","dots":1"#);
    let eighth = note("", "eighth", "C");
    let third = format!(r#"{{"sequences":[{{"content":[{quarter},{marked},{eighth}]}}]}}"#);
    let globals = [r#"{"time":{"count":4,"unit":4}}"#; 3].join(",");
    format!(
        r#"{{"mnx":{{"version":1}},"global":{{"measures":[{globals}]}},"parts":[{{"id":"p","measures":[
{first},
{second},
{third}
]}}]}}"#
    )
}

fn findings(source: &str) -> Vec<Finding> {
    let config: Config = serde_json::from_value(json!({
        "rules": { "rhythm/strong-boundary": "info", "rhythm/beam-boundary": "info" }
    }))
    .unwrap();
    scorelint_rules::analyze(&parse(source).unwrap(), &config)
        .unwrap()
        .findings
        .into_iter()
        .filter(|finding| finding.rule_id.starts_with("rhythm/"))
        .collect()
}

fn tokens(path: &str) -> Vec<String> {
    path[1..]
        .split('/')
        .map(|token| token.replace("~1", "/").replace("~0", "~"))
        .collect()
}

fn index(token: &str, length: usize, append: bool) -> usize {
    if append && token == "-" {
        return length;
    }
    let index: usize = token.parse().expect("array index");
    assert!(
        index < length || (append && index == length),
        "{token} out of range"
    );
    index
}

/// The editor's applier: add, remove, and replace, with no index rebasing.
fn apply_operation(root: &mut Value, op: &Value) {
    let path = tokens(op["path"].as_str().unwrap());
    let kind = op["op"].as_str().unwrap();
    let mut parent = root;
    for token in &path[..path.len() - 1] {
        parent = match parent {
            Value::Array(items) => {
                let at = index(token, items.len(), false);
                &mut items[at]
            }
            Value::Object(map) => map.get_mut(token).expect("path exists"),
            _ => panic!("path does not exist"),
        };
    }
    let key = path.last().unwrap();
    match parent {
        Value::Array(items) => {
            let at = index(key, items.len(), kind == "add");
            match kind {
                "add" => items.insert(at, op["value"].clone()),
                "remove" => {
                    items.remove(at);
                }
                _ => items[at] = op["value"].clone(),
            }
        }
        Value::Object(map) => {
            assert!(
                kind == "add" || map.contains_key(key),
                "{key} does not exist"
            );
            if kind == "remove" {
                map.remove(key);
            } else {
                map.insert(key.clone(), op["value"].clone());
            }
        }
        _ => panic!("path does not exist"),
    }
}

#[test]
fn regrouping_replaces_overlapping_rest_splits_with_one_measure_patch() {
    let rest =
        |base, dots| json!({"type": "event", "duration": {"base": base, "dots": dots}, "rest": {}});
    let source = json!({
        "mnx": {"version": 1},
        "global": {"measures": [{"time": {"count": 4, "unit": 4}}]},
        "parts": [{"id": "p", "measures": [{"sequences": [{"content": [
            rest("eighth", 0), rest("eighth", 1), rest("16th", 0),
            serde_json::from_str::<Value>(&note("", "eighth", "C")).unwrap(),
            serde_json::from_str::<Value>(&note("", "half", "C")).unwrap()
        ]}]}]}]
    });
    let text = source.to_string();
    let findings = findings(&text);
    assert!(findings
        .iter()
        .any(|finding| finding.rule_id == "rhythm/strong-boundary"));
    let proposals = propose(&text, &findings).unwrap()["proposals"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0]["ruleId"], "rhythm/rest-grouping");
    let mut patched = source.clone();
    for op in proposals[0]["patch"].as_array().unwrap() {
        apply_operation(&mut patched, op);
    }
    let edits: Vec<_> = findings
        .iter()
        .filter_map(|finding| finding.suggestion.as_ref()?.edit.clone())
        .collect();
    let fixed = apply(&text, &edits).unwrap();
    assert_eq!(fixed.applied(), 1);
    assert_eq!(
        serde_json::from_slice::<Value>(&fixed.source).unwrap(),
        patched
    );
    assert_eq!(
        patched["parts"][0]["measures"][0]["sequences"][0]["content"][0]["duration"]["base"],
        "quarter"
    );

    // Adding a marking after linting makes the original edit unsafe.
    let mut marked = source;
    marked["parts"][0]["measures"][0]["sequences"][0]["content"][2]["markings"] =
        json!({"breath": {}});
    let edit = edits
        .iter()
        .find(|edit| {
            matches!(
                edit,
                scorelint_core::diagnostic::SemanticEdit::RegroupRests(_)
            )
        })
        .unwrap();
    let before = marked.to_string();
    let checked = apply(&before, std::slice::from_ref(edit)).unwrap();
    assert_eq!(checked.applied(), 0);
    assert_eq!(checked.source, before.as_bytes());
}

#[test]
fn rhythm_fixes_apply_together_in_listed_order() {
    let source = input();
    let before = findings(&source);
    let set = propose(&source, &before).unwrap();
    assert_eq!(set["schemaVersion"], 1);
    assert_eq!(set["kind"], "scorelint-fix-proposals");
    assert_eq!(set["source"]["format"], "mnx");
    assert_eq!(
        set["source"]["sha256"],
        parse(&source).unwrap().source_sha256.unwrap()
    );
    let proposals = set["proposals"].as_array().unwrap();
    let selectors: Vec<&str> = proposals
        .iter()
        .map(|proposal| proposal["location"]["selector"].as_str().unwrap())
        .collect();
    assert_eq!(
        selectors,
        [
            "/parts/0/measures/1/beams/2",
            "/parts/0/measures/1/beams/1",
            "/parts/0/measures/0/sequences/0/content/2",
            "/parts/0/measures/0/sequences/0/content/1",
        ]
    );
    for proposal in proposals {
        assert!(
            before.iter().any(|finding| {
                finding.rule_id == proposal["ruleId"]
                    && finding.location.selector == proposal["location"]["selector"]
                    && finding.message == proposal["message"]
                    && proposal["severity"] == json!(finding.severity)
            }),
            "{proposal}"
        );
        assert!(proposal["patch"].as_array().unwrap().iter().all(|op| {
            op["path"]
                .as_str()
                .unwrap()
                .starts_with("/parts/0/measures/")
        }));
    }
    // The marked note is reported but has no proposal.
    assert!(before
        .iter()
        .any(|finding| finding.location.selector == "/parts/0/measures/2/sequences/0/content/1"));

    let all: Vec<Value> = proposals
        .iter()
        .flat_map(|p| p["patch"].as_array().unwrap().clone())
        .collect();
    assert!(editor_commits(
        &serde_json::from_str(&source).unwrap(),
        &all
    ));
    let mut patched: Value = serde_json::from_str(&source).unwrap();
    for op in &all {
        apply_operation(&mut patched, op);
    }
    let fixed = serde_json::to_string(&patched).unwrap();
    let remaining: Vec<String> = findings(&fixed)
        .iter()
        .map(|finding| finding.location.selector.clone())
        .collect();
    assert_eq!(remaining, ["/parts/0/measures/2/sequences/0/content/1"]);

    let content = &patched["parts"][0]["measures"][0]["sequences"][0]["content"];
    assert_eq!(content.as_array().unwrap().len(), 6);
    assert_eq!(content[1]["duration"], json!({ "base": "eighth" }));
    assert_eq!(content[2]["duration"], json!({ "base": "eighth" }));
    assert_eq!(
        content[3]["notes"][0],
        json!({
            "id": "d",
            "pitch": { "step": "D", "octave": 4 },
            "accidentalDisplay": { "show": true },
            "ties": [{ "target": "d-2" }]
        })
    );
    assert_eq!(
        content[4]["notes"][0],
        json!({ "id": "d-2", "pitch": { "step": "D", "octave": 4 } })
    );
    assert_eq!(content[4]["duration"], json!({ "base": "quarter" }));
    assert_eq!(
        patched["parts"][0]["measures"][1]["beams"],
        json!([
            { "events": ["a0", "a1"] },
            { "events": ["a2", "a3"] },
            { "events": ["b6", "b7"] },
            { "events": ["a4", "a5"] }
        ])
    );

    // The CLI writer applying every edit at once gives the same score.
    let edits: Vec<_> = before
        .iter()
        .filter_map(|finding| finding.suggestion.as_ref()?.edit.clone())
        .collect();
    let rewrite = apply(&source, &edits).unwrap();
    assert_eq!(rewrite.applied(), 4);
    let written: Value = serde_json::from_slice(&rewrite.source).unwrap();
    assert_eq!(written, patched);
}

#[test]
fn events_referred_to_by_beams_are_not_split() {
    let globals = r#"{"time":{"count":4,"unit":4}}"#;
    let beamed = |id: &str, base: &str| {
        format!(
            r#"{{"type":"event","id":"{id}","duration":{{"base":"{base}"}},"notes":[{{"pitch":{{"step":"C","octave":5}}}}]}}"#
        )
    };
    let content = [
        beamed("q", "quarter"),
        beamed("e1", "eighth"),
        beamed("h", "half"),
        beamed("e2", "eighth"),
    ]
    .join(",");
    let source = format!(
        r#"{{"mnx":{{"version":1}},"global":{{"measures":[{globals}]}},"parts":[{{"id":"p","measures":[
{{"sequences":[{{"content":[{content}]}}],"beams":[{{"events":["e1","h"],"hooks":[{{"event":"e1","direction":"right"}}]}}]}}]}}]}}"#
    );
    let found = findings(&source);
    assert!(found
        .iter()
        .any(|finding| finding.rule_id == "rhythm/strong-boundary"));
    let set = propose(&source, &found).unwrap();
    assert_eq!(set["proposals"], json!([]));
}

/// Mirrors the editor's `buildFixCommit`: every path is inside a part
/// measure, and each touched measure changes only `beams` or the `content` of
/// sequences it already has.
fn editor_commits(before: &Value, patch: &[Value]) -> bool {
    let mut after = before.clone();
    let mut touched = Vec::new();
    for op in patch {
        let path = tokens(op["path"].as_str().unwrap());
        if path.len() < 5 || path[0] != "parts" || path[2] != "measures" {
            return false;
        }
        touched.push((
            path[1].parse::<usize>().unwrap(),
            path[3].parse::<usize>().unwrap(),
        ));
        apply_operation(&mut after, op);
    }
    touched.iter().all(|(part, measure)| {
        let old = before["parts"][part]["measures"][measure]
            .as_object()
            .unwrap();
        let new = after["parts"][part]["measures"][measure]
            .as_object()
            .unwrap();
        old.keys().chain(new.keys()).all(|key| {
            if old.get(key) == new.get(key) || key == "beams" {
                return true;
            }
            let (Some(Value::Array(a)), Some(Value::Array(b))) = (old.get(key), new.get(key))
            else {
                return false;
            };
            key == "sequences"
                && a.len() == b.len()
                && a.iter().zip(b).all(|(x, y)| {
                    let strip = |v: &Value| {
                        let mut v = v.clone();
                        v.as_object_mut().map(|m| m.remove("content"));
                        v
                    };
                    strip(x) == strip(y)
                })
        })
    })
}

#[test]
fn fixes_the_editor_cannot_commit_are_not_proposed() {
    let note = |base: &str, dots: u32| {
        format!(
            r#"{{"type":"event","duration":{{"base":"{base}","dots":{dots}}},"notes":[{{"pitch":{{"step":"C","octave":5}}}}]}}"#
        )
    };
    let crossing = format!(
        r#"{{"sequences":[{{"content":[{},{},{}]}}]}}"#,
        note("eighth", 0),
        note("half", 0),
        note("quarter", 1)
    );
    let globals = [r#"{"time":{"count":4,"unit":4}}"#; 2].join(",");
    let source = format!(
        r#"{{"mnx":{{"version":1}},"global":{{"measures":[{globals}]}},"parts":[{{"id":"p","measures":[{{}},{crossing}]}}]}}"#
    );
    let config: Config = serde_json::from_value(json!({
        "rules": { "rhythm/strong-boundary": "info", "voice/blank-measure": "warning" }
    }))
    .unwrap();
    let findings = scorelint_rules::analyze(&parse(&source).unwrap(), &config)
        .unwrap()
        .findings;
    let blank = findings
        .iter()
        .find(|finding| finding.rule_id == "voice/blank-measure")
        .expect("blank measure is reported");
    // The CLI writer can fill the measure, but only by adding a sequence.
    let edit = blank.suggestion.as_ref().unwrap().edit.clone().unwrap();
    let filled = apply(&source, &[edit]).unwrap();
    assert!(filled
        .changes
        .iter()
        .all(|change| change.status == scorelint_core::fix::ChangeStatus::Applied));

    let set = propose(&source, &findings).unwrap();
    let proposals = set["proposals"].as_array().unwrap();
    let rules: Vec<_> = proposals
        .iter()
        .map(|p| p["ruleId"].as_str().unwrap())
        .collect();
    assert_eq!(rules, ["rhythm/strong-boundary"]);
    let before: Value = serde_json::from_str(&source).unwrap();
    for proposal in proposals {
        assert!(editor_commits(
            &before,
            proposal["patch"].as_array().unwrap()
        ));
    }
}
