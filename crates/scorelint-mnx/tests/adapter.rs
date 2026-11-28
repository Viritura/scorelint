use scorelint_core::model::Fact;
use scorelint_core::pitch::{Pitch, Step};
use scorelint_core::Time;

#[test]
fn transposes_sounding_pitch_and_flips_written_key() {
    let input = r#"{
      "mnx":{"version":1},
      "global":{"measures":[{"time":{"count":4,"unit":4},"key":{"fifths":5}}]},
      "parts":[{
        "id":"clarinet",
        "transposition":{"interval":{"staffDistance":1,"halfSteps":2},"keyFifthsFlipAt":7},
        "measures":[{"sequences":[{"content":[
          {"duration":{"base":"quarter"},"notes":[{"pitch":{"step":"B","octave":3}}]}
        ]}]}]
      }]
    }"#;
    let score = scorelint_mnx::parse(input).unwrap();
    let measure = &score.parts[0].measures[0];
    let note = &measure.events[0].notes[0];
    assert_eq!(note.sounding_midi, Some(59));
    assert_eq!(
        note.written,
        Some(Pitch {
            step: Step::D,
            alter: -1,
            octave: 4
        })
    );
    assert_eq!(measure.written_key_fifths, Some(-5));
    assert_eq!(
        note.location.selector,
        "/parts/0/measures/0/sequences/0/content/0/notes/0"
    );
}

#[test]
fn retains_exact_tuplet_time_and_resolves_ties_and_glissandi() {
    let input = r#"{
      "mnx":{"version":1},
      "global":{"measures":[{"time":{"count":4,"unit":4}}]},
      "parts":[{
        "id":"p1","name":"Trombone",
        "measures":[{"sequences":[{"content":[
          {"type":"tuplet","inner":{"multiple":3,"duration":{"base":"eighth"}},
           "outer":{"multiple":2,"duration":{"base":"eighth"}},"content":[
            {"id":"start","duration":{"base":"eighth"},
             "notes":[{"pitch":{"step":"C","octave":3},"ties":[{"target":"n2"}]}],
             "_x":{"viritura":{"glissandos":[{"target":"end"}]}}},
            {"duration":{"base":"eighth"},"notes":[{"id":"n2","pitch":{"step":"C","octave":3}}]},
            {"duration":{"base":"eighth"},"notes":[{"pitch":{"step":"D","octave":3}}]}
          ]},
          {"id":"end","duration":{"base":"quarter"},"notes":[{"pitch":{"step":"G","octave":3}}]}
        ]}]}]
      }]
    }"#;
    let score = scorelint_mnx::parse(input).unwrap();
    let part = &score.parts[0];
    assert_eq!(part.measures[0].events[1].start, Time::new(1, 12));
    assert_eq!(part.measures[0].events[3].start, Time::new(1, 4));
    assert!(part.measures[0].events[0].in_tuplet);
    assert!(part.measures[0].events[1].notes[0].tied);
    assert_eq!(part.glissandi.len(), 1);
    assert_eq!(part.glissandi[0].start_midi, 48);
    assert_eq!(part.glissandi[0].end_midi, 55);
    assert_eq!(part.ties.len(), 1);
    assert_eq!(
        (part.ties[0].start_midi, part.ties[0].end_midi),
        (Some(48), Some(48))
    );
}

#[test]
fn exposes_unsupported_score_features_instead_of_claiming_success() {
    let input = r#"{
      "mnx":{"version":1},"global":{"measures":[{"time":{"count":4,"unit":4}}]},
      "parts":[{"id":"p1","measures":[{
        "_x":{"viritura":{"staffMeters":[{"staff":1,"meter":{"count":3,"unit":4},"synchronization":"fitMeasure"}]}},
        "sequences":[{"content":[{
          "duration":{"base":"quarter"},"notes":[
            {"pitch":{"step":"C","octave":4},"markings":{"slideIn":{"type":"scoop"}}}
          ]
        }]}]
      }]}]
    }"#;
    let score = scorelint_mnx::parse(input).unwrap();
    assert!(score.parts[0].measures[0].meter.is_none());
    assert!(score
        .limitations
        .iter()
        .any(|entry| entry.fact == Fact::Meter));
    assert!(score
        .limitations
        .iter()
        .any(|entry| entry.fact == Fact::Glissandi));
}

#[test]
fn rejects_malformed_input_instead_of_treating_it_as_an_empty_score() {
    let error = scorelint_mnx::parse(r#"{"mnx":{"version":1},"parts":[]}"#).unwrap_err();
    assert!(error.to_string().contains("/global"));
}

#[test]
fn newer_mnx_version_is_analyzed_with_explicit_incomplete_coverage() {
    let input = r#"{
      "mnx":{"version":7},"global":{"measures":[{"time":{"count":4,"unit":4}}]},
      "parts":[{"id":"p","name":"Viola","measures":[{"sequences":[{"content":[],
        "fullMeasure":{"visualDuration":{"base":"whole"}}}]}]}]
    }"#;
    let score = scorelint_mnx::parse(input).unwrap();
    let report = scorelint_rules::analyze(&score, &Default::default()).unwrap();
    assert!(report.coverage.iter().any(|entry| {
        entry.rule_id == "rhythm/strong-boundary"
            && entry.status == scorelint_core::CoverageStatus::Partial
            && entry
                .reasons
                .iter()
                .any(|reason| reason.contains("MNX version 7"))
    }));
}

#[test]
fn pickup_and_open_meter_do_not_use_nominal_boundaries() {
    let input = r#"{
      "mnx":{"version":1},
      "global":{"measures":[
        {"number":0,"time":{"count":4,"unit":4}}, {},
        {"_x":{"viritura":{"senzaMisura":true}}}, {}
      ]},
      "parts":[{"id":"p","name":"Viola","measures":[{},{},{},{}]}]
    }"#;
    let score = scorelint_mnx::parse(input).unwrap();
    let measures = &score.parts[0].measures;
    assert!(measures[0].meter.is_none());
    assert!(measures[1].meter.is_some());
    assert!(measures[2].meter.is_none());
    assert!(measures[3].meter.is_some());
    assert_eq!(
        score
            .limitations
            .iter()
            .filter(|item| item.fact == Fact::Meter)
            .count(),
        2
    );
}

#[test]
fn middle_bar_note_is_clearer_when_split_and_tied_at_the_boundary() {
    let score = |content: &str| {
        format!(
            r#"{{"mnx":{{"version":1}},"global":{{"measures":[{{"time":{{"count":4,"unit":4}}}}]}},"parts":[{{"id":"p","name":"Viola","measures":[{{"sequences":[{{"content":[{content}]}}]}}]}}]}}"#
        )
    };
    let before = score(
        r#"{"duration":{"base":"quarter","dots":1},"rest":{}},
        {"duration":{"base":"half"},"notes":[{"pitch":{"step":"C","octave":4}}]},
        {"duration":{"base":"eighth"},"rest":{}}"#,
    );
    let after = score(
        r#"{"duration":{"base":"quarter","dots":1},"rest":{}},
        {"duration":{"base":"eighth"},"notes":[{"pitch":{"step":"C","octave":4},"ties":[{"target":"continuation"}]}]},
        {"duration":{"base":"quarter","dots":1},"notes":[{"id":"continuation","pitch":{"step":"C","octave":4}}]},
        {"duration":{"base":"eighth"},"rest":{}}"#,
    );
    let count = |input: &str| {
        let score = scorelint_mnx::parse(input).unwrap();
        scorelint_rules::analyze(&score, &Default::default())
            .unwrap()
            .findings
            .iter()
            .filter(|finding| finding.rule_id == "rhythm/strong-boundary")
            .count()
    };
    assert_eq!(count(&before), 1);
    assert_eq!(count(&after), 0);
}

#[test]
fn opening_note_must_show_compound_beat_unless_it_ends_on_a_boundary() {
    let findings = |count: u32, unit: u32, content: &str| {
        let input = format!(
            r#"{{"mnx":{{"version":1}},"global":{{"measures":[{{"time":{{"count":{count},"unit":{unit}}}}}]}},"parts":[{{"id":"p","name":"Viola","measures":[{{"sequences":[{{"content":[{content}]}}]}}]}}]}}"#
        );
        let score = scorelint_mnx::parse(&input).unwrap();
        scorelint_rules::analyze(&score, &Default::default())
            .unwrap()
            .findings
            .iter()
            .filter(|finding| finding.rule_id == "rhythm/strong-boundary")
            .count()
    };
    let six_eight_half = r#"{"duration":{"base":"half"},"notes":[{"pitch":{"step":"C","octave":4}}]},
        {"duration":{"base":"quarter"},"rest":{}}"#;
    let six_eight_tied = r#"{"duration":{"base":"quarter","dots":1},"notes":[{"pitch":{"step":"C","octave":4},"ties":[{"target":"continuation"}]}]},
        {"duration":{"base":"eighth"},"notes":[{"id":"continuation","pitch":{"step":"C","octave":4}}]},
        {"duration":{"base":"quarter"},"rest":{}}"#;
    let six_eight_full =
        r#"{"duration":{"base":"half","dots":1},"notes":[{"pitch":{"step":"C","octave":4}}]}"#;
    let nine_eight_two_beats = r#"{"duration":{"base":"half","dots":1},"notes":[{"pitch":{"step":"C","octave":4}}]},
        {"duration":{"base":"quarter","dots":1},"rest":{}}"#;
    let four_four_dotted_half = r#"{"duration":{"base":"half","dots":1},"notes":[{"pitch":{"step":"C","octave":4}}]},
        {"duration":{"base":"quarter"},"rest":{}}"#;
    let four_four_dotted_rest = r#"{"duration":{"base":"half","dots":1},"rest":{}},
        {"duration":{"base":"quarter"},"notes":[{"pitch":{"step":"C","octave":4}}]}"#;
    assert_eq!(findings(6, 8, six_eight_half), 1);
    assert_eq!(findings(6, 8, six_eight_tied), 0);
    assert_eq!(findings(6, 8, six_eight_full), 0);
    assert_eq!(findings(9, 8, nine_eight_two_beats), 0);
    assert_eq!(findings(4, 4, four_four_dotted_half), 0);
    assert_eq!(findings(4, 4, four_four_dotted_rest), 1);
}
