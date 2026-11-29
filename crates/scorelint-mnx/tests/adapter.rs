use scorelint_core::model::Fact;
use scorelint_core::pitch::{Pitch, Step};
use scorelint_core::Time;

#[test]
fn harp_glissando_style_does_not_require_resolved_single_note_endpoints() {
    for (style, expected) in [(None, 1), (Some("straight"), 1), (Some("wavy"), 0)] {
        let mut gliss = serde_json::json!({"target":"missing"});
        if let Some(style) = style {
            gliss["style"] = serde_json::json!(style);
        }
        let source = serde_json::json!({
            "mnx":{"version":1}, "global":{"measures":[{"time":{"count":4,"unit":4}}]},
            "parts":[{"id":"p", "name":"Harp", "measures":[{"sequences":[{"content":[{
                "id":"a", "duration":{"base":"quarter"},
                "notes":[{"pitch":{"step":"C","octave":4}},{"pitch":{"step":"E","octave":4}}],
                "_x":{"viritura":{"glissandos":[gliss]}}
            }]}]}]}]
        });
        let parsed = scorelint_mnx::parse(&source.to_string()).unwrap();
        assert!(parsed.parts[0].glissandi.is_empty());
        let report = scorelint_rules::analyze(&parsed, &Default::default()).unwrap();
        let findings: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.rule_id == "harp/glissando-style")
            .collect();
        assert_eq!(findings.len(), expected);
        if let Some(finding) = findings.first() {
            assert_eq!(
                finding.location.selector,
                "/parts/0/measures/0/sequences/0/content/0/_x/viritura/glissandos/0"
            );
        }
        let mut portamento = source;
        portamento["parts"][0]["measures"][0]["sequences"][0]["content"][0]["_x"]["viritura"]
            ["glissandos"][0]["kind"] = serde_json::json!("portamento");
        let parsed = scorelint_mnx::parse(&portamento.to_string()).unwrap();
        assert!(parsed.parts[0].glissando_marks.is_empty());
    }
}

#[test]
fn repeated_string_slurs_need_tenuto_and_unresolved_targets_are_reported() {
    for marking in ["", "tenuto", "staccato", "staccatissimo"] {
        let markings = if marking.is_empty() {
            serde_json::json!({})
        } else {
            serde_json::json!({marking: {}})
        };
        let source = serde_json::json!({
            "mnx": {"version": 1},
            "global": {"measures": [{"time": {"count": 4, "unit": 4}}]},
            "parts": [{"id": "p", "name": "Violin", "measures": [{"sequences": [{
                "content": [
                    {"id": "a", "duration": {"base": "quarter"}, "notes": [{"pitch": {"step": "C", "octave": 4}}],
                     "slurs": [{"target": "b"}], "markings": markings},
                    {"id": "b", "duration": {"base": "quarter"}, "notes": [{"pitch": {"step": "C", "octave": 4}}],
                     "markings": markings}
                ]
            }]}]}]
        });
        let parsed = scorelint_mnx::parse(&source.to_string()).unwrap();
        assert_eq!(parsed.parts[0].slurs.len(), 1);
        let report = scorelint_rules::analyze(&parsed, &Default::default()).unwrap();
        let findings: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.rule_id == "strings/slur-tenuto")
            .collect();
        assert_eq!(findings.len(), usize::from(marking.is_empty()));
        if let Some(finding) = findings.first() {
            assert_eq!(
                finding.location.selector,
                "/parts/0/measures/0/sequences/0/content/0"
            );
        }
        let mut missing = source;
        missing["parts"][0]["measures"][0]["sequences"][0]["content"][0]["slurs"][0]["target"] =
            serde_json::json!("missing");
        let parsed = scorelint_mnx::parse(&missing.to_string()).unwrap();
        assert!(parsed
            .limitations
            .iter()
            .any(|limit| limit.fact == Fact::Slurs));
        let report = scorelint_rules::analyze(&parsed, &Default::default()).unwrap();
        assert!(report
            .coverage
            .iter()
            .any(|c| c.rule_id == "strings/slur-tenuto"
                && c.status == scorelint_core::CoverageStatus::NotChecked));
    }
}

#[test]
fn voice_checks_use_per_staff_sequence_order_only_when_requested() {
    let input = r#"{
      "mnx":{"version":1},
      "global":{"measures":[{"time":{"count":4,"unit":4}},{},{}]},
      "parts":[{"id":"p","measures":[
        {"sequences":[
          {"voice":"primary","content":[],"fullMeasure":{}},
          {"staff":2,"content":[{"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":3}}]}]},
          {"voice":"secondary","content":[{"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}]}
        ]},
        {"sequences":[
          {"staff":2,"content":[{"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":3}}]}]},
          {"voice":"primary","content":[{"duration":{"base":"whole"},"rest":{}}]},
          {"voice":"secondary","content":[{"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}]}
        ]},
        {"sequences":[
          {"content":[{"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}]},
          {"content":[],"fullMeasure":{}}
        ]}
      ]}]
    }"#;
    let score = scorelint_mnx::parse(input).unwrap();
    let first = &score.parts[0].measures[0].events;
    assert_eq!(
        first
            .iter()
            .map(|event| (event.staff, event.sequence_order))
            .collect::<Vec<_>>(),
        [(1, Some(1)), (2, Some(1)), (1, Some(2))]
    );
    let default = scorelint_rules::analyze(&score, &Default::default()).unwrap();
    for rule in ["voice/secondary-without-primary", "voice/stray-rest"] {
        assert!(default.coverage.iter().any(|entry| {
            entry.rule_id == rule && entry.status == scorelint_core::CoverageStatus::NotChecked
        }));
    }

    let one_rule = serde_json::from_str(
        r#"{"rules":{"voice/secondary-without-primary":{"options":{"assumeMnxSequenceOrder":true}}}}"#,
    )
    .unwrap();
    let one_report = scorelint_rules::analyze(&score, &one_rule).unwrap();
    assert!(one_report.coverage.iter().any(|entry| {
        entry.rule_id == "voice/stray-rest"
            && entry.status == scorelint_core::CoverageStatus::NotChecked
    }));

    let config = serde_json::from_str(
        r#"{"rules":{
          "voice/secondary-without-primary":{"options":{"assumeMnxSequenceOrder":true}},
          "voice/stray-rest":{"options":{"assumeMnxSequenceOrder":true}}
        }}"#,
    )
    .unwrap();
    let report = scorelint_rules::analyze(&score, &config).unwrap();
    let findings: Vec<_> = report
        .findings
        .iter()
        .filter(|finding| finding.rule_id.starts_with("voice/"))
        .collect();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rule_id, "voice/secondary-without-primary");
    assert_eq!(
        findings[0].location.selector,
        "/parts/0/measures/0/sequences/2/content/0"
    );
    assert!(findings[0]
        .assumptions
        .iter()
        .any(|assumption| assumption.contains("sequences are treated as ordered")));
    for rule in ["voice/secondary-without-primary", "voice/stray-rest"] {
        assert!(report.coverage.iter().any(|entry| {
            entry.rule_id == rule
                && entry.status == scorelint_core::CoverageStatus::Partial
                && entry
                    .reasons
                    .iter()
                    .any(|reason| reason.contains("omitted"))
        }));
    }
    assert!(report.coverage.iter().any(|entry| {
        entry.rule_id == "voice/stray-rest"
            && entry
                .reasons
                .iter()
                .any(|reason| reason.contains("rest visibility"))
    }));
}

#[test]
fn cross_staff_sequence_order_is_not_guessed() {
    let input = r#"{
      "mnx":{"version":1},"global":{"measures":[{"time":{"count":4,"unit":4}}]},
      "parts":[{"id":"p","measures":[{"sequences":[
        {"content":[{"staff":2,"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}]}
      ]}]}]
    }"#;
    let score = scorelint_mnx::parse(input).unwrap();
    assert_eq!(score.parts[0].measures[0].events[0].sequence_order, None);
    let config = serde_json::from_str(
        r#"{"rules":{"voice/secondary-without-primary":{"options":{"assumeMnxSequenceOrder":true}}}}"#,
    )
    .unwrap();
    let report = scorelint_rules::analyze(&score, &config).unwrap();
    assert!(report.coverage.iter().any(|entry| {
        entry.rule_id == "voice/secondary-without-primary"
            && entry.status == scorelint_core::CoverageStatus::NotChecked
    }));
}

#[test]
fn unsupported_tremolo_breaks_secondary_voice_runs() {
    let input = r#"{
      "mnx":{"version":1},
      "global":{"measures":[{"time":{"count":4,"unit":4}},{},{}]},
      "parts":[{"id":"p","measures":[
        {"sequences":[
          {"content":[],"fullMeasure":{}},
          {"content":[{"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}]}
        ]},
        {"sequences":[
          {"content":[{
            "type":"tremolo","marks":2,"outer":{"multiple":1,"duration":{"base":"whole"}},
            "content":[
              {"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]},
              {"duration":{"base":"whole"},"notes":[{"pitch":{"step":"D","octave":4}}]}
            ]
          }]},
          {"content":[{"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}]}
        ]},
        {"sequences":[
          {"content":[],"fullMeasure":{}},
          {"content":[{"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}]}
        ]}
      ]}]
    }"#;
    let score = scorelint_mnx::parse(input).unwrap();
    let config = serde_json::from_str(
        r#"{"rules":{"voice/secondary-without-primary":{"options":{"assumeMnxSequenceOrder":true}}}}"#,
    )
    .unwrap();
    let report = scorelint_rules::analyze(&score, &config).unwrap();
    assert!(!report
        .findings
        .iter()
        .any(|finding| finding.rule_id == "voice/secondary-without-primary"));
    assert!(report.coverage.iter().any(|entry| {
        entry.rule_id == "voice/secondary-without-primary"
            && entry
                .reasons
                .iter()
                .any(|reason| reason.contains("tremolo"))
    }));
}

#[test]
fn measure_repeats_are_not_checked_as_written_voices() {
    let input = r#"{
      "mnx":{"version":1},
      "global":{"measures":[{"time":{"count":4,"unit":4}},{},{}]},
      "parts":[{"id":"p","measures":[
        {"sequences":[
          {"content":[{"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}]}
        ]},
        {"measureRepeat":{"number":1},"sequences":[
          {"content":[],"fullMeasure":{}},
          {"content":[{"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}]}
        ]},
        {"measureRepeat":{"number":1},"sequences":[
          {"content":[],"fullMeasure":{}},
          {"content":[{"duration":{"base":"whole"},"notes":[{"pitch":{"step":"C","octave":4}}]}]}
        ]}
      ]}]
    }"#;
    let score = scorelint_mnx::parse(input).unwrap();
    let config = serde_json::from_str(
        r#"{"rules":{"voice/secondary-without-primary":{"options":{"assumeMnxSequenceOrder":true}}}}"#,
    )
    .unwrap();
    let report = scorelint_rules::analyze(&score, &config).unwrap();
    assert!(!report
        .findings
        .iter()
        .any(|finding| finding.rule_id == "voice/secondary-without-primary"));
    assert!(report.coverage.iter().any(|entry| {
        entry.rule_id == "voice/secondary-without-primary"
            && entry
                .reasons
                .iter()
                .any(|reason| reason.contains("repeats"))
    }));
}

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
fn empty_tie_is_a_limitation_rather_than_an_error() {
    let input = r#"{
      "mnx":{"version":1},"global":{"measures":[{"time":{"count":4,"unit":4}}]},
      "parts":[{"id":"p","measures":[{"sequences":[{"content":[
        {"type":"event","duration":{"base":"whole"},
         "notes":[{"pitch":{"step":"C","octave":4},"ties":[{}]}]}
      ]}]}]}]
    }"#;
    let score = scorelint_mnx::parse(input).unwrap();
    assert!(score.parts[0].measures[0].events[0].notes[0].tied);
    assert!(score
        .limitations
        .iter()
        .any(|item| item.fact == Fact::TieEndpoints && item.message.contains("unknown note")));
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
        r#"{"duration":{"base":"quarter"},"rest":{}},
        {"duration":{"base":"eighth"},"rest":{}},
        {"duration":{"base":"half"},"notes":[{"pitch":{"step":"C","octave":4}}]},
        {"duration":{"base":"eighth"},"rest":{}}"#,
    );
    let after = score(
        r#"{"duration":{"base":"quarter"},"rest":{}},
        {"duration":{"base":"eighth"},"rest":{}},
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
