use scorelint_core::diagnostic::SemanticEdit;
use scorelint_core::fix::{ChangeStatus, Rewrite};
use scorelint_core::pitch::{Pitch, Step};
use scorelint_core::{analyze_with_rules, Config, Level, SourceLocation};
use scorelint_musicxml::fix::apply;
use scorelint_rules::{BlankMeasureRule, RestGroupingRule};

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

fn assert_skipped(rewrite: &Rewrite, expect: &[(&str, &str)]) {
    let reasons = skipped(rewrite);
    assert_eq!(reasons.len(), expect.len(), "{reasons:?}");
    for ((selector, reason), (want_selector, want_reason)) in reasons.iter().zip(expect) {
        assert_eq!(selector, want_selector);
        assert!(reason.contains(want_reason), "{selector}: {reason}");
    }
}

const PIANO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes>
        <divisions>2</divisions>
        <time><beats>3</beats><beat-type>4</beat-type></time>
        <staves>2</staves>
        <clef number="2"><sign>F</sign><line>4</line></clef>
      </attributes>
      <note>
        <pitch><step>C</step><octave>4</octave></pitch>
        <duration>6</duration>
        <voice>1</voice>
        <type>half</type><dot/>
        <staff>1</staff>
      </note>
      <barline location="right"><bar-style>light-heavy</bar-style></barline>
    </measure>
    <measure number="2"/>
  </part>
</score-partwise>
"#;

#[test]
fn rests_are_spliced_into_blank_staves_without_touching_other_text() {
    let mut config = Config::default();
    config
        .rules
        .insert("voice/blank-measure".to_owned(), Level::Warning.into());
    let findings = |source: &str| {
        let score = scorelint_musicxml::parse(source).unwrap();
        analyze_with_rules(&score, &config, &[&BlankMeasureRule])
            .unwrap()
            .findings
    };
    let mut edits: Vec<SemanticEdit> = findings(PIANO)
        .iter()
        .filter_map(|finding| finding.suggestion.as_ref()?.edit.clone())
        .collect();
    assert_eq!(edits.len(), 2, "{edits:?}");
    let measure =
        |index: usize| SourceLocation::new(format!("/score-partwise/part[1]/measure[{index}]"));
    edits.push(SemanticEdit::FillMeasureRests {
        staff: 1,
        measures: vec![measure(1), measure(2)],
    });
    edits.push(SemanticEdit::FillMeasureRests {
        staff: 3,
        measures: vec![measure(1), measure(9)],
    });
    let rewrite = apply(PIANO, &edits).unwrap();
    assert_eq!(rewrite.applied(), 3);
    assert_skipped(
        &rewrite,
        &[
            ("/score-partwise/part[1]/measure[1]", "is no longer blank"),
            (
                "/score-partwise/part[1]/measure[2]",
                "already filled by an earlier edit",
            ),
            ("/score-partwise/part[1]/measure[1]", "has no staff 3"),
            ("/score-partwise/part[1]/measure[9]", "is not in the score"),
        ],
    );
    let output = String::from_utf8(rewrite.source).unwrap();
    let rest = |voice: u32, staff: u32| {
        format!(
            r#"<note><rest measure="yes"/><duration>6</duration><voice>{voice}</voice><staff>{staff}</staff></note>"#
        )
    };
    let expected = PIANO
        .replacen(
            "        <staff>1</staff>\n      </note>\n",
            r#"        <staff>1</staff>
      </note>
      <backup>
        <duration>6</duration>
      </backup>
      <note>
        <rest measure="yes"/>
        <duration>6</duration>
        <voice>2</voice>
        <staff>2</staff>
      </note>
"#,
            1,
        )
        .replacen(
            r#"<measure number="2"/>"#,
            &format!(
                r#"<measure number="2">{}<backup><duration>6</duration></backup>{}</measure>"#,
                rest(1, 1),
                rest(2, 2)
            ),
            1,
        );
    assert_eq!(output, expected);
    assert!(findings(&output).is_empty());

    let crlf = apply(&PIANO.replace('\n', "\r\n"), &edits).unwrap();
    assert_eq!(
        String::from_utf8(crlf.source).unwrap(),
        expected.replace('\n', "\r\n")
    );
}

#[test]
fn a_measure_without_a_known_length_is_skipped() {
    let input = PIANO.replacen(
        r#"<measure number="2"/>"#,
        r#"<measure number="2" implicit="yes"></measure>"#,
        1,
    );
    let rewrite = apply(
        &input,
        &[SemanticEdit::FillMeasureRests {
            staff: 1,
            measures: vec![SourceLocation::new("/score-partwise/part[1]/measure[2]")],
        }],
    )
    .unwrap();
    assert_skipped(
        &rewrite,
        &[(
            "/score-partwise/part[1]/measure[2]",
            "no single known time signature",
        )],
    );
    assert_eq!(String::from_utf8(rewrite.source).unwrap(), input);
}

fn pitch(step: Step, alter: i16, octave: i16) -> Pitch {
    Pitch {
        step,
        alter,
        octave,
    }
}

#[test]
fn regrouping_in_compound_time_preserves_divisions_and_other_edits() {
    let source = r#"<score-partwise version="4.0">
<part-list><score-part id="P1"><part-name>Flute</part-name></score-part></part-list><part id="P1">
<measure number="1"><attributes><divisions>4</divisions><key><fifths>0</fifths></key><time><beats>6</beats><beat-type>8</beat-type></time></attributes>
<note><rest/><duration>2</duration><voice>2</voice><type>eighth</type></note>
<note><rest/><duration>4</duration><voice>2</voice><type>quarter</type></note>
<note><pitch><step>C</step><alter>1</alter><octave>4</octave></pitch><duration>6</duration><voice>2</voice><type>quarter</type><dot/><accidental>sharp</accidental></note>
</measure></part></score-partwise>"#;
    let mut config = Config::default();
    config
        .rules
        .insert("rhythm/rest-grouping".to_owned(), Level::Info.into());
    let score = scorelint_musicxml::parse(source).unwrap();
    let report = analyze_with_rules(&score, &config, &[&RestGroupingRule]).unwrap();
    let merge = report.findings[0]
        .suggestion
        .as_ref()
        .unwrap()
        .edit
        .clone()
        .unwrap();
    let note = &score.parts[0].measures[0].events[2].notes[0];
    let respell = SemanticEdit::Respell {
        location: note.location.clone(),
        written: pitch(Step::D, -1, 4),
        sounding_midi: 61,
    };
    let rewrite = apply(source, &[merge.clone(), respell]).unwrap();
    assert_eq!(rewrite.applied(), 2, "{:?}", skipped(&rewrite));
    let output = String::from_utf8(rewrite.source).unwrap();
    let score = scorelint_musicxml::parse(&output).unwrap();
    let events = &score.parts[0].measures[0].events;
    assert_eq!(events[0].duration, scorelint_core::Time::new(3, 8));
    assert_eq!(events[0].voice, "2");
    assert_eq!(events[1].start, scorelint_core::Time::new(3, 8));
    assert_eq!(events[1].notes[0].written, Some(pitch(Step::D, -1, 4)));
    assert!(output.contains("<type>quarter</type>\n  <dot/>"));

    let with_direction = source.replacen(
        "</note>",
        "</note><direction><direction-type><words>Keep</words></direction-type></direction>",
        1,
    );
    let rewrite = apply(&with_direction, &[merge]).unwrap();
    assert_eq!(rewrite.applied(), 0);
    assert_eq!(rewrite.source, with_direction.as_bytes());
}

#[test]
fn respelling_rewrites_the_pitch_and_its_accidental() {
    let note = |pitch: &str, accidental: &str| {
        format!(
            "      <note><pitch>{pitch}</pitch><duration>1</duration><voice>1</voice><type>quarter</type>{accidental}<stem>up</stem></note>\n"
        )
    };
    let notes = [
        note(
            "<step>D</step><alter>1</alter><octave>5</octave>",
            r#"<accidental cautionary="yes">sharp</accidental>"#,
        ),
        note(
            "<step>E</step>\n        <alter>1</alter><octave>4</octave>",
            "<accidental>sharp</accidental>",
        ),
        note("<step>C</step> <octave>5</octave>", ""),
        note("<step>D</step><octave>4</octave>", ""),
        note("<step>A</step><alter>2</alter><octave>4</octave>", ""),
    ]
    .concat();
    let input = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>Flute</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>1</divisions><key><fifths>-1</fifths></key><time><beats>5</beats><beat-type>4</beat-type></time></attributes>
{notes}    </measure>
  </part>
</score-partwise>
"#
    );
    let respell = |index: usize, written: Pitch, sounding_midi: i16| SemanticEdit::Respell {
        location: SourceLocation::new(format!("/score-partwise/part[1]/measure[1]/note[{index}]")),
        written,
        sounding_midi,
    };
    let edits = [
        respell(1, pitch(Step::E, -1, 5), 75),
        respell(1, pitch(Step::E, -1, 5), 75),
        respell(2, pitch(Step::F, 0, 4), 65),
        respell(3, pitch(Step::B, 1, 4), 72),
        respell(4, pitch(Step::E, -2, 4), 62),
        respell(5, pitch(Step::B, 0, 4), 71),
        respell(4, pitch(Step::C, 2, 4), 61),
    ];
    let rewrite = apply(&input, &edits).unwrap();
    assert_eq!(rewrite.applied(), 3);
    let at = |index: usize| format!("/score-partwise/part[1]/measure[1]/note[{index}]");
    assert_skipped(
        &rewrite,
        &[
            (&at(1), "already respelled by an earlier edit"),
            (
                &at(4),
                "an earlier edit respelled a note at the staff position of D4 or Ebb4",
            ),
            (
                &at(5),
                "an earlier edit respelled a note at the staff position of Ax4 or B4",
            ),
            (&at(4), "no longer sounds as MIDI pitch 61"),
        ]
        .map(|(selector, reason)| (selector.as_str(), reason)),
    );
    let output = String::from_utf8(rewrite.source).unwrap();
    let expected = input
        .replacen(
            r#"<step>D</step><alter>1</alter><octave>5</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><accidental cautionary="yes">sharp</accidental>"#,
            r#"<step>E</step><alter>-1</alter><octave>5</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><accidental cautionary="yes">flat</accidental>"#,
            1,
        )
        .replacen(
            "<step>E</step>\n        <alter>1</alter><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><accidental>sharp</accidental>",
            "<step>F</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type>",
            1,
        )
        .replacen(
            "<step>C</step> <octave>5</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type>",
            "<step>B</step> <alter>1</alter> <octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><accidental>sharp</accidental>",
            1,
        );
    assert_eq!(output, expected);
}

#[test]
fn later_notes_on_the_affected_staff_positions_get_the_accidentals_they_now_need() {
    let note = |step: &str, alter: i16, accidental: &str, extra: &str| {
        let alter = if alter == 0 {
            String::new()
        } else {
            format!("<alter>{alter}</alter>")
        };
        let accidental = if accidental.is_empty() {
            String::new()
        } else {
            format!("<accidental>{accidental}</accidental>")
        };
        format!(
            "<note><pitch><step>{step}</step>{alter}<octave>4</octave></pitch><duration>1</duration>{extra}<voice>1</voice><type>quarter</type>{accidental}</note>"
        )
    };
    let notes = [
        note("D", -1, "flat", ""),
        note("D", 0, "natural", ""),
        note("D", -1, "flat", ""),
        note("C", 0, "", ""),
        note("D", -1, "", ""),
    ]
    .concat();
    let input = format!(
        r#"<score-partwise version="4.0"><part-list><score-part id="P1"><part-name>Flute</part-name></score-part></part-list><part id="P1"><measure number="1"><attributes><divisions>1</divisions><key><fifths>0</fifths></key><time><beats>5</beats><beat-type>4</beat-type></time></attributes>{notes}</measure></part></score-partwise>"#
    );
    let rewrite = apply(
        &input,
        &[SemanticEdit::Respell {
            location: SourceLocation::new("/score-partwise/part[1]/measure[1]/note[1]"),
            written: pitch(Step::C, 1, 4),
            sounding_midi: 61,
        }],
    )
    .unwrap();
    assert_eq!(rewrite.applied(), 1, "{:?}", skipped(&rewrite));
    let expected = [
        note("C", 1, "sharp", ""),
        // The natural and the flat that follow are kept as shown.
        note("D", 0, "natural", ""),
        note("D", -1, "flat", ""),
        // C natural now follows C sharp.
        note("C", 0, "natural", ""),
        note("D", -1, "", ""),
    ]
    .concat();
    assert_eq!(
        String::from_utf8(rewrite.source).unwrap(),
        input.replacen(&notes, &expected, 1)
    );
}

#[test]
fn a_tie_from_the_previous_bar_does_not_carry_its_accidental_to_a_respelled_note() {
    let note = |pitch: &str, tie: &str, accidental: &str| {
        format!(
            "<note><pitch>{pitch}</pitch><duration>2</duration>{tie}<voice>1</voice><type>half</type>{accidental}</note>"
        )
    };
    let sharp = "<step>F</step><alter>1</alter><octave>4</octave>";
    let input = format!(
        r#"<score-partwise version="4.0"><part-list><score-part id="P1"><part-name>Flute</part-name></score-part></part-list><part id="P1"><measure number="1"><attributes><divisions>1</divisions><key><fifths>0</fifths></key><time><beats>4</beats><beat-type>4</beat-type></time></attributes>{}{}</measure><measure number="2">{}{}</measure></part></score-partwise>"#,
        note(sharp, "", "<accidental>sharp</accidental>"),
        note(sharp, r#"<tie type="start"/>"#, ""),
        note(sharp, r#"<tie type="stop"/>"#, ""),
        note(
            "<step>G</step><alter>-1</alter><octave>4</octave>",
            "",
            "<accidental>flat</accidental>"
        ),
    );
    let rewrite = apply(
        &input,
        &[SemanticEdit::Respell {
            location: SourceLocation::new("/score-partwise/part[1]/measure[2]/note[2]"),
            written: pitch(Step::F, 1, 4),
            sounding_midi: 66,
        }],
    )
    .unwrap();
    assert_eq!(rewrite.applied(), 1, "{:?}", skipped(&rewrite));
    assert_eq!(
        String::from_utf8(rewrite.source).unwrap(),
        input.replacen(
            "<step>G</step><alter>-1</alter><octave>4</octave></pitch><duration>2</duration><voice>1</voice><type>half</type><accidental>flat</accidental>",
            "<step>F</step><alter>1</alter><octave>4</octave></pitch><duration>2</duration><voice>1</voice><type>half</type><accidental>sharp</accidental>",
            1
        )
    );
}
