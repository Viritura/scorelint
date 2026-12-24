use scorelint_core::diagnostic::SemanticEdit;
use scorelint_core::fix::{ChangeStatus, Rewrite};
use scorelint_core::pitch::{Pitch, Step};
use scorelint_core::{analyze_with_rules, Config, SourceLocation};
use scorelint_mnx::fix::apply;
use scorelint_rules::SlurTieInteractionRule;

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
        sounding_midi: 61,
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
            "no longer sounds as MIDI pitch 61",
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

fn respell(selector: &str, written: Pitch, sounding_midi: i16) -> SemanticEdit {
    SemanticEdit::Respell {
        location: SourceLocation::new(selector),
        written,
        sounding_midi,
    }
}

fn pitch(step: Step, alter: i16, octave: i16) -> Pitch {
    Pitch {
        step,
        alter,
        octave,
    }
}

#[test]
fn respelling_rewrites_the_stored_spelling_and_keeps_the_sounding_pitch() {
    let note = |pitch: &str| {
        format!(
            r#"{{"type":"event","duration":{{"base":"quarter"}},"notes":[{{"pitch":{pitch}}}]}}"#
        )
    };
    let content = [
        note(r#"{"step":"C","octave":4}"#),
        note(r#"{ "alter": 1, "step": "G", "octave": 4 }"#),
        note(r#"{"step":"D","octave":4}"#),
        note(r#"{"step":"E","alter":-1,"octave":4}"#),
    ]
    .join(",");
    // A B-flat clarinet: G-sharp 4 sounds, A-sharp 4 is written.
    let input = score(
        &format!(
            r#"{{"id":"cl","transposition":{{"interval":{{"staffDistance":1,"halfSteps":2}}}},"measures":[{{"sequences":[{{"content":[{content}]}}]}}]}}"#
        ),
        1,
    );
    let at = |index: usize| format!("/parts/0/measures/0/sequences/0/content/{index}/notes/0");
    let edits = [
        respell(&at(0), pitch(Step::C, 1, 5), 60),
        respell(&at(1), pitch(Step::B, -1, 4), 68),
        respell(&at(1), pitch(Step::B, -1, 4), 68),
        respell(&at(2), pitch(Step::F, 1, 4), 62),
        respell(&at(3), pitch(Step::F, 0, 4), 63),
        respell(&at(3), pitch(Step::G, -2, 4), 63),
    ];
    let rewrite = apply(&input, &edits).unwrap();
    let expect = [
        (0, Some("would change the pitch")),
        (1, None),
        (2, Some("already respelled")),
        (3, Some("would change the pitch")),
        (4, Some("is already written as F4")),
        (5, None),
    ];
    for (change, (edit, reason)) in rewrite.changes.iter().zip(expect) {
        assert_eq!(change.edit, edit);
        match (&change.status, reason) {
            (ChangeStatus::Applied, None) => {}
            (ChangeStatus::Skipped { reason }, Some(want)) => {
                assert!(reason.contains(want), "{reason}");
            }
            (status, _) => panic!("edit {edit}: {status:?}"),
        }
    }
    let output = String::from_utf8(rewrite.source).unwrap();
    assert_eq!(
        output,
        input
            .replacen(
                r#"{ "alter": 1, "step": "G", "octave": 4 }"#,
                r#"{ "alter": -1, "step": "A", "octave": 4 }"#,
                1
            )
            .replacen(
                r#"{"step":"E","alter":-1,"octave":4}"#,
                r#"{"step":"F","alter":-2,"octave":4}"#,
                1
            )
    );
    let score = scorelint_mnx::parse(&output).unwrap();
    let notes: Vec<_> = score.parts[0].measures[0]
        .events
        .iter()
        .map(|event| &event.notes[0])
        .collect();
    assert_eq!(notes[1].written, Some(pitch(Step::B, -1, 4)));
    assert_eq!(notes[1].sounding_midi, Some(68));
    assert_eq!(notes[3].written, Some(pitch(Step::G, -2, 4)));
}

#[test]
fn a_new_alteration_is_added_when_the_stored_pitch_has_none() {
    let input = score(
        &format!(r#"{{"id":"p","measures":[{{"sequences":[{{"content":[{NOTE}]}}]}}]}}"#),
        1,
    );
    let rewrite = apply(
        &input,
        &[respell(
            "/parts/0/measures/0/sequences/0/content/0/notes/0",
            pitch(Step::B, 1, 3),
            60,
        )],
    )
    .unwrap();
    assert_eq!(rewrite.applied(), 1);
    assert_eq!(
        String::from_utf8(rewrite.source).unwrap(),
        input.replacen(
            r#"{"step":"C","octave":4}"#,
            r#"{"step":"B","octave":3, "alter": 1}"#,
            1
        )
    );
}

#[test]
fn a_slur_moves_to_the_last_tied_note_that_the_rule_proposed() {
    let event = |id: &str, note: &str, extra: &str| {
        format!(
            r#"{{"id":"{id}","duration":{{"base":"quarter"}},"notes":[{{"id":"{note}","pitch":{{"step":"G","octave":4}}{extra}}}]}}"#
        )
    };
    let first = event("e1", "n1", "").replacen(
        r#"{"id":"e1","#,
        r#"{"id":"e1","slurs":[ {"target": "e2", "side": "up"} ],"#,
        1,
    );
    let content = [
        first,
        event("e2", "n2", r#","ties":[{"target":"n3"}]"#),
        event("e3", "n3", r#","ties":[{"target":"n4"}]"#),
        event("e4", "n4", ""),
    ]
    .join(",");
    let input = score(
        &format!(r#"{{"id":"p","measures":[{{"sequences":[{{"content":[{content}]}}]}}]}}"#),
        1,
    );
    let config: Config = serde_json::from_str(
        r#"{"extends":["scorelint:orchestral-modern"],"rules":{"slur/tie-interaction":"warning"}}"#,
    )
    .unwrap();
    let findings = |source: &str| {
        let score = scorelint_mnx::parse(source).unwrap();
        analyze_with_rules(&score, &config, &[&SlurTieInteractionRule])
            .unwrap()
            .findings
    };
    let proposed = findings(&input);
    let edit = proposed[0]
        .suggestion
        .as_ref()
        .unwrap()
        .edit
        .clone()
        .unwrap();
    let SemanticEdit::MoveSlurEnd {
        location,
        target,
        end_note,
    } = edit.clone()
    else {
        panic!("expected a slur move")
    };
    let mut stale_note = *end_note.clone();
    stale_note.selector = "/parts/0/measures/0/sequences/0/content/0/notes/0".to_owned();
    stale_note.element_id = Some("n1".to_owned());
    let stale = SemanticEdit::MoveSlurEnd {
        location: location.clone(),
        target: Box::new(SourceLocation::new(
            "/parts/0/measures/0/sequences/0/content/0",
        )),
        end_note: Box::new(stale_note),
    };
    let mut renamed = *target.clone();
    renamed.element_id = Some("other".to_owned());
    let wrong_id = SemanticEdit::MoveSlurEnd {
        location,
        target: Box::new(renamed),
        end_note,
    };
    let rewrite = apply(&input, &[stale, wrong_id, edit.clone(), edit]).unwrap();
    let reasons = skipped(&rewrite);
    assert_eq!(rewrite.applied(), 1, "{reasons:?}");
    for (reason, want) in reasons.iter().zip([
        "no longer ends on a note tied through",
        "is no longer the target event",
        "already moved by an earlier edit",
    ]) {
        assert!(reason.1.contains(want), "{reason:?}");
    }
    let output = String::from_utf8(rewrite.source).unwrap();
    assert_eq!(
        output,
        input.replacen(
            r#"{"target": "e2", "side": "up"}"#,
            r#"{"target": "e4", "side": "up", "endNote": "n4"}"#,
            1
        )
    );
    assert!(findings(&output).is_empty());
}

fn split(selector: &str, quarters: usize) -> SemanticEdit {
    SemanticEdit::SplitEvent {
        location: SourceLocation::new(selector),
        durations: vec![scorelint_core::Time::new(1, 4); quarters],
    }
}

/// One part of 4/4 measures, each given as its sequence's content.
fn measures(contents: &[&str]) -> String {
    let measures: Vec<String> = contents
        .iter()
        .map(|content| format!(r#"{{"sequences":[{{"content":[{content}]}}]}}"#))
        .collect();
    score(
        &format!(r#"{{"id":"p","measures":[{}]}}"#, measures.join(",")),
        contents.len(),
    )
}

const QUARTER: &str =
    r#"{"type":"event","duration":{"base":"quarter"},"notes":[{"pitch":{"step":"C","octave":4}}]}"#;

fn content(source: &[u8], measure: usize) -> Vec<serde_json::Value> {
    let written: serde_json::Value = serde_json::from_slice(source).unwrap();
    written["parts"][0]["measures"][measure]["sequences"][0]["content"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn split_notes_keep_markings_lyrics_and_slurs_where_engravers_place_them() {
    // A slur from the previous measure ends on the half note, which starts
    // its own slur to the next note and carries a lyric and markings.
    let from = r#"{"type":"event","id":"w","duration":{"base":"whole"},"slurs":[{"target":"x","endNote":"n"}],"notes":[{"id":"m","pitch":{"step":"C","octave":4}}]}"#;
    let half = r#"{"type":"event","id":"x","duration":{"base":"half"},
        "markings":{"accent":{},"tenuto":{},"staccato":{},"tremolo":{"marks":2},"_x":{"viritura":{"arpeggio":{}}}},
        "lyrics":{"lines":{"1":{"text":"la","type":"single"}}},
        "slurs":[{"target":"y","side":"up"}],
        "notes":[{"id":"n","pitch":{"step":"D","octave":4}}]}"#;
    let next = r#"{"type":"event","id":"y","duration":{"base":"quarter"},"notes":[{"id":"o","pitch":{"step":"E","octave":4}}]}"#;
    let source = measures(&[from, &format!("{QUARTER},{half},{next}")]);
    let rewrite = apply(
        &source,
        &[split("/parts/0/measures/1/sequences/0/content/1", 2)],
    )
    .unwrap();
    assert_eq!(skipped(&rewrite), []);
    let content = content(&rewrite.source, 1);
    assert_eq!(
        content[1],
        serde_json::json!({
            "type": "event",
            "duration": { "base": "quarter" },
            "markings": { "accent": {}, "tenuto": {}, "tremolo": { "marks": 2 }, "_x": { "viritura": { "arpeggio": {} } } },
            "lyrics": { "lines": { "1": { "text": "la", "type": "single" } } },
            "slurs": [{ "target": "y", "side": "up" }],
            "notes": [{ "id": "n-1", "pitch": { "step": "D", "octave": 4 }, "ties": [{ "target": "n" }] }]
        })
    );
    // The incoming slur's target and end note now name the end of the tie.
    assert_eq!(
        content[2],
        serde_json::json!({
            "type": "event",
            "id": "x",
            "duration": { "base": "quarter" },
            "markings": { "staccato": {}, "tremolo": { "marks": 2 } },
            "notes": [{ "id": "n", "pitch": { "step": "D", "octave": 4 } }]
        })
    );
    let score = scorelint_mnx::parse(std::str::from_utf8(&rewrite.source).unwrap()).unwrap();
    let ends: Vec<Vec<&str>> = score.parts[0]
        .slurs
        .as_ref()
        .unwrap()
        .iter()
        .map(|slur| {
            slur.end_notes
                .iter()
                .map(|note| note.selector.as_str())
                .collect()
        })
        .collect();
    assert_eq!(
        ends,
        [
            ["/parts/0/measures/1/sequences/0/content/2/notes/0"],
            ["/parts/0/measures/1/sequences/0/content/3/notes/0"],
        ]
    );
}

#[test]
fn a_tied_note_keeps_its_id_where_ties_and_slurs_start_from_it() {
    // The note is tied into and starts a slur, so its ID stays on the first
    // piece; a slur ending on the event without naming a note still moves.
    let tied = r#"{"type":"event","duration":{"base":"half","dots":1},"notes":[{"id":"a","pitch":{"step":"C","octave":4},"ties":[{"target":"b"}]}]}"#;
    let half = r#"{"type":"event","id":"x","duration":{"base":"half"},"slurs":[{"target":"y","startNote":"b"}],"notes":[{"id":"b","pitch":{"step":"C","octave":4}}]}"#;
    let back = r#"{"type":"event","id":"y","duration":{"base":"quarter"},"slurs":[{"target":"x"}],"notes":[{"pitch":{"step":"E","octave":4}}]}"#;
    let source = measures(&[
        &format!("{tied},{QUARTER}"),
        &format!("{QUARTER},{half},{back}"),
    ]);
    let rewrite = apply(
        &source,
        &[split("/parts/0/measures/1/sequences/0/content/1", 2)],
    )
    .unwrap();
    assert_eq!(skipped(&rewrite), []);
    let content = content(&rewrite.source, 1);
    assert_eq!(content[1].get("id"), None);
    assert_eq!(
        content[1]["slurs"],
        serde_json::json!([{ "target": "y", "startNote": "b" }])
    );
    assert_eq!(
        content[1]["notes"][0],
        serde_json::json!({ "id": "b", "pitch": { "step": "C", "octave": 4 }, "ties": [{ "target": "b-2" }] })
    );
    assert_eq!(content[2]["id"], "x");
    assert_eq!(content[2]["notes"][0]["id"], "b-2");
}

#[test]
fn split_rests_keep_their_markings_on_the_engraved_piece() {
    let rest = r#"{"type":"event","duration":{"base":"half"},"rest":{},"markings":{"breath":{},"strongAccent":{}}}"#;
    let source = measures(&[&format!("{QUARTER},{rest},{QUARTER}")]);
    let rewrite = apply(
        &source,
        &[split("/parts/0/measures/0/sequences/0/content/1", 2)],
    )
    .unwrap();
    assert_eq!(skipped(&rewrite), []);
    let content = content(&rewrite.source, 0);
    assert_eq!(
        content[1]["markings"],
        serde_json::json!({ "strongAccent": {} })
    );
    assert_eq!(content[2]["markings"], serde_json::json!({ "breath": {} }));
}

#[test]
fn events_with_markings_or_references_it_cannot_place_are_not_split() {
    let half = |extra: &str| {
        format!(
            r#"{{"type":"event","id":"x","duration":{{"base":"half"}}{extra},"notes":[{{"id":"n","pitch":{{"step":"C","octave":4}}}}]}}"#
        )
    };
    let cases = [
        (
            half(r#","markings":{"accent":{},"bowDirection":{"direction":"up"}}"#),
            String::new(),
            r#"markings with "bowDirection" are not split"#,
        ),
        (
            half(r#","markings":{"_x":{"viritura":{"trill":{}}}}"#),
            String::new(),
            r#"markings with "_x.viritura.trill" are not split"#,
        ),
        (
            half(r#","markings":{"tremolo":{"id":"t","marks":3}}"#),
            String::new(),
            r#"a "tremolo" marking with an ID cannot be repeated"#,
        ),
        // A slur ends on the note, which is also tied into.
        (
            half(""),
            r#"{"type":"event","id":"w","duration":{"base":"whole"},"slurs":[{"target":"x","endNote":"n"}],"notes":[{"id":"m","pitch":{"step":"C","octave":4},"ties":[{"target":"n"}]}]}"#.to_owned(),
            r#"a slur ends on note "n", which a tie or slur also starts from or reaches"#,
        ),
    ];
    for (event, before, reason) in cases {
        let measure = format!("{QUARTER},{event},{QUARTER}");
        let source = if before.is_empty() {
            measures(&[&measure])
        } else {
            measures(&[&before, &measure])
        };
        let selector = format!(
            "/parts/0/measures/{}/sequences/0/content/1",
            usize::from(!before.is_empty())
        );
        let rewrite = apply(&source, &[split(&selector, 2)]).unwrap();
        assert_eq!(skipped(&rewrite), [(selector.as_str(), reason)]);
        assert_eq!(rewrite.source, source.as_bytes());
    }
}
