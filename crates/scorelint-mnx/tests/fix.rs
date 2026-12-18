use scorelint_core::diagnostic::SemanticEdit;
use scorelint_core::fix::{ChangeStatus, Rewrite};
use scorelint_core::pitch::{Pitch, Step};
use scorelint_core::SourceLocation;
use scorelint_mnx::fix::apply;

fn fill(staff: u32, selectors: &[&str]) -> SemanticEdit {
    SemanticEdit::FillMeasureRests {
        staff,
        measures: selectors
            .iter()
            .map(|selector| SourceLocation::new(*selector))
            .collect(),
    }
}

fn skipped(rewrite: &Rewrite) -> Vec<(&str, &str)> {
    rewrite
        .changes
        .iter()
        .filter_map(|change| match &change.status {
            ChangeStatus::Skipped { reason } => {
                Some((change.location.selector.as_str(), reason.as_str()))
            }
            ChangeStatus::Applied => None,
        })
        .collect()
}

const NOTE: &str =
    r#"{"type":"event","duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}"#;

fn score(parts: &str, measures: usize) -> String {
    let globals = vec![r#"{"time":{"count":4,"unit":4}}"#; measures].join(",");
    format!(r#"{{"mnx":{{"version":1}},"global":{{"measures":[{globals}]}},"parts":[{parts}]}}"#)
}

#[test]
fn rests_are_spliced_into_each_blank_measure_without_touching_other_text() {
    let input = score(
        &format!(
            r#"{{"id":"a","staves":2,"measures":[
  {{ "sequences": [] }},
  {{}},
  {{ "clefs": [{{"clef":{{"sign":"G","staffPosition":-2}}}}] }},
  {{ "sequences": [ {{"content":[{NOTE}]}} ] }}
]}}"#
        ),
        4,
    );
    let edits = [
        fill(1, &["/parts/0/measures/0", "/parts/0/measures/1"]),
        fill(1, &["/parts/0/measures/2"]),
        fill(2, &["/parts/0/measures/3"]),
    ];
    let rewrite = apply(&input, &edits).unwrap();
    let rest = r#"{ "content": [], "fullMeasure": {} }"#;
    let expected = input
        .replacen(
            r#"{ "sequences": [] }"#,
            &format!(r#"{{ "sequences": [{rest}] }}"#),
            1,
        )
        .replacen("{},", &format!(r#"{{"sequences": [{rest}]}},"#), 1)
        .replacen(
            r#"-2}}] }"#,
            &format!(r#"-2}}}}], "sequences": [{rest}] }}"#),
            1,
        )
        .replacen(
            &format!("[{NOTE}]}} ]"),
            &format!(r#"[{NOTE}]}}, {{ "staff": 2, "content": [], "fullMeasure": {{}} }} ]"#),
            1,
        );
    assert_eq!(String::from_utf8(rewrite.source).unwrap(), expected);
    assert_eq!(rewrite.changes.len(), 4);
    assert!(rewrite
        .changes
        .iter()
        .all(|change| change.status == ChangeStatus::Applied));
}

#[test]
fn targets_that_are_not_safely_blank_are_skipped_and_left_unchanged() {
    let blank = r#"{"measures":[{}]}"#;
    let shared = r#"{"id":"shared","measures":[{}]}"#;
    let mut input = score(
        &format!(
            r#"{{"id":"played","measures":[{{"sequences":[{{"content":[{NOTE}]}}]}}]}},
{blank},{shared},{{"id":"repeat","measures":[{{"measureRepeat":{{"times":1}}}}]}}"#
        ),
        1,
    );
    input = input.replace(
        r#""parts":"#,
        r#""layouts":[{"id":"l","content":[{"type":"staff","sources":[{"part":"shared"},{"part":"played"}]}]}],"parts":"#,
    );
    let respell = SemanticEdit::Respell {
        location: SourceLocation::new("/parts/0/measures/0/sequences/0/content/0/notes/0"),
        written: Pitch {
            step: Step::B,
            alter: 1,
            octave: 3,
        },
        sounding_midi: 60,
    };
    let edits = [
        fill(1, &["/parts/0/measures/0"]),
        fill(1, &["/parts/1/measures/0", "/parts/1/measures/0"]),
        fill(3, &["/parts/1/measures/0"]),
        fill(1, &["/parts/2/measures/0"]),
        fill(1, &["/parts/3/measures/0"]),
        fill(1, &["/parts/9/measures/0", "/global/measures/0"]),
        respell,
    ];
    let rewrite = apply(&input, &edits).unwrap();
    assert_eq!(rewrite.applied(), 1);
    let reasons = skipped(&rewrite);
    let expect = [
        ("/parts/0/measures/0", "shares a layout staff"),
        ("/parts/1/measures/0", "already filled by an earlier edit"),
        ("/parts/1/measures/0", "has no staff 3"),
        ("/parts/2/measures/0", "shares a layout staff"),
        ("/parts/3/measures/0", "cannot represent"),
        ("/parts/9/measures/0", "is not in the score"),
        ("/global/measures/0", "is not an MNX part measure"),
        (
            "/parts/0/measures/0/sequences/0/content/0/notes/0",
            "cannot respell",
        ),
    ];
    assert_eq!(reasons.len(), expect.len(), "{reasons:?}");
    for ((selector, reason), (want_selector, want_reason)) in reasons.iter().zip(expect) {
        assert_eq!(*selector, want_selector);
        assert!(reason.contains(want_reason), "{selector}: {reason}");
    }
    let output = String::from_utf8(rewrite.source).unwrap();
    assert_eq!(
        output,
        input.replacen(
            blank,
            r#"{"measures":[{"sequences": [{ "content": [], "fullMeasure": {} }]}]}"#,
            1
        )
    );
}

#[test]
fn a_measure_with_content_on_the_staff_is_no_longer_blank() {
    let input = score(
        &format!(
            r#"{{"id":"p","measures":[{{"sequences":[{{"content":[{NOTE}]}},{{"staff":2,"content":[],"fullMeasure":{{}}}}]}}]}}"#
        ),
        1,
    );
    let rewrite = apply(
        &input,
        &[
            fill(1, &["/parts/0/measures/0"]),
            fill(2, &["/parts/0/measures/0"]),
        ],
    )
    .unwrap();
    assert_eq!(rewrite.applied(), 0);
    let reasons = skipped(&rewrite);
    assert!(reasons
        .iter()
        .all(|(_, reason)| reason.contains("is no longer blank")));
    assert_eq!(String::from_utf8(rewrite.source).unwrap(), input);
}
