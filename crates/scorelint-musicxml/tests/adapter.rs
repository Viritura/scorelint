use scorelint_core::model::{EventKind, Fact, Transposition};
use scorelint_core::pitch::{Pitch, Step};
use scorelint_core::Time;

#[test]
fn harp_glissando_style_honors_musicxml_default_and_line_types() {
    for (line_type, expected) in [
        ("", 0),
        (r#"line-type="wavy""#, 0),
        (r#"line-type="solid""#, 1),
        (r#"line-type="dashed""#, 1),
        (r#"line-type="dotted""#, 1),
    ] {
        let source = format!(
            r#"<score-partwise version="4.0">
          <part-list><score-part id="p"><part-name>Harp</part-name></score-part></part-list>
          <part id="p"><measure number="1"><attributes><divisions>1</divisions></attributes>
            <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type>
              <notations><glissando type="start" {line_type}/></notations>
            </note>
          </measure></part>
        </score-partwise>"#
        );
        let parsed = scorelint_musicxml::parse(&source).unwrap();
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
                "/score-partwise/part[1]/measure[1]/note[1]"
            );
        }
        let slide = source.replace("glissando", "slide");
        let parsed = scorelint_musicxml::parse(&slide).unwrap();
        assert!(parsed.parts[0].glissando_marks.is_empty());
    }
}

#[test]
fn repeated_string_slurs_and_articulations_are_read_across_barlines() {
    for marking in ["", "<tenuto/>", "<staccato/>", "<detached-legato/>"] {
        let source = format!(
            r#"<score-partwise version="4.0">
          <part-list><score-part id="p"><part-name>Cello</part-name></score-part></part-list>
          <part id="p">
            <measure number="1"><attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
              <note><rest/><duration>3</duration><type>half</type><dot/></note>
              <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type>
                <notations><slur type="start" number="1"/><articulations>{marking}</articulations></notations></note>
            </measure>
            <measure number="2">
              <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type>
                <notations><slur type="stop" number="1"/><articulations>{marking}</articulations></notations></note>
            </measure>
          </part>
        </score-partwise>"#
        );
        let parsed = scorelint_musicxml::parse(&source).unwrap();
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
                "/score-partwise/part[1]/measure[1]/note[2]"
            );
            assert!(finding.location.line.is_some());
        }
        let unclosed = source.replace(r#"<slur type="stop" number="1"/>"#, "");
        let parsed = scorelint_musicxml::parse(&unclosed).unwrap();
        assert!(parsed
            .limitations
            .iter()
            .any(|limit| limit.fact == Fact::Slurs));
        let overlapping = source.replace(
            r#"<slur type="start" number="1"/>"#,
            r#"<slur type="start" number="1"/><slur type="start" number="1"/>"#,
        );
        let parsed = scorelint_musicxml::parse(&overlapping).unwrap();
        assert!(parsed.parts[0].slurs.is_empty());
        assert!(parsed
            .limitations
            .iter()
            .any(|limit| limit.fact == Fact::Slurs && limit.message.contains("Overlapping")));
    }
}

#[test]
fn handles_written_pitch_transposition_chords_and_multiple_voices() {
    let input = r#"<?xml version="1.0"?>
    <!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">
    <score-partwise version="4.0">
      <part-list><score-part id="P1"><part-name>Bb Clarinet</part-name>
        <score-instrument id="I1"><instrument-name>Clarinet</instrument-name>
          <instrument-sound>wind.reed.clarinet.bflat</instrument-sound>
        </score-instrument>
      </score-part></part-list>
      <part id="P1"><measure number="1">
        <attributes><divisions>12</divisions><key><fifths>2</fifths></key>
          <time><beats>4</beats><beat-type>4</beat-type></time>
          <clef><sign>G</sign><line>2</line></clef>
          <transpose><diatonic>-1</diatonic><chromatic>-2</chromatic></transpose>
        </attributes>
        <note id="n1"><pitch><step>C</step><octave>4</octave></pitch><duration>12</duration><voice>1</voice></note>
        <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>12</duration><voice>1</voice></note>
        <note><rest/><duration>12</duration><voice>1</voice></note>
        <backup><duration>24</duration></backup>
        <note><pitch><step>G</step><octave>4</octave></pitch><duration>12</duration><voice>2</voice></note>
      </measure></part>
    </score-partwise>"#;
    let score = scorelint_musicxml::parse(input).unwrap();
    let part = &score.parts[0];
    let measure = &part.measures[0];
    assert_eq!(measure.events.len(), 3);
    assert_eq!(measure.events[0].notes.len(), 2);
    assert_eq!(measure.events[0].notes[0].sounding_midi, Some(58));
    assert_eq!(
        measure.events[0].notes[0].written,
        Some(Pitch {
            step: Step::C,
            alter: 0,
            octave: 4
        })
    );
    assert_eq!(measure.events[1].kind, EventKind::Rest);
    assert_eq!(measure.events[1].start, Time::new(1, 4));
    assert_eq!(measure.events[2].start, Time::from_integer(0));
    assert_eq!(measure.events[2].voice, "2");
    assert_eq!(measure.written_key_fifths, Some(2));
    assert_eq!(measure.clefs[0].staff_position, -2);
    assert_eq!(
        measure.events[0].location.selector,
        "/score-partwise/part[1]/measure[1]/note[1]"
    );
    assert!(measure.events[0].location.line.is_some());
    assert_eq!(
        part.transposition,
        Some(Transposition {
            diatonic: -1,
            chromatic: -2
        })
    );
    let report = scorelint_rules::analyze(&score, &Default::default()).unwrap();
    assert!(!report
        .findings
        .iter()
        .any(|finding| finding.rule_id == "instrument/transposition"));
}

#[test]
fn reports_a_transposition_that_does_not_match_the_instrument() {
    let input = r#"<score-partwise version="4.0">
      <part-list><score-part id="P1"><part-name>Violin</part-name>
        <score-instrument id="I1"><instrument-name>Violin</instrument-name>
          <instrument-sound>strings.violin</instrument-sound>
        </score-instrument>
      </score-part></part-list>
      <part id="P1"><measure number="1">
        <attributes><divisions>1</divisions>
          <transpose><diatonic>-1</diatonic><chromatic>-2</chromatic></transpose>
        </attributes>
        <note><rest/><duration>4</duration></note>
      </measure></part>
    </score-partwise>"#;
    let score = scorelint_musicxml::parse(input).unwrap();
    let report = scorelint_rules::analyze(&score, &Default::default()).unwrap();
    assert!(report
        .findings
        .iter()
        .any(|finding| finding.rule_id == "instrument/transposition"));
}

#[test]
fn pairs_glissandi_and_preserves_exact_tuplet_duration() {
    let input = r#"<score-partwise version="4.0">
      <part-list><score-part id="p"><part-name>Trombone</part-name>
        <score-instrument id="I"><instrument-name>Tenor Trombone</instrument-name>
          <instrument-sound>brass.trombone.tenor</instrument-sound>
        </score-instrument>
      </score-part></part-list>
      <part id="p"><measure number="1">
        <attributes><divisions>12</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>4</duration>
          <time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>
          <notations><glissando type="start" number="1"/></notations>
        </note>
        <note><pitch><step>G</step><octave>3</octave></pitch><duration>4</duration>
          <time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>
          <notations><glissando type="stop" number="1"/></notations>
        </note>
      </measure></part>
    </score-partwise>"#;
    let score = scorelint_musicxml::parse(input).unwrap();
    let part = &score.parts[0];
    assert_eq!(part.measures[0].events[1].start, Time::new(1, 12));
    assert!(part.measures[0].events[0].in_tuplet);
    assert_eq!(part.glissandi.len(), 1);
    assert_eq!(
        (part.glissandi[0].start_midi, part.glissandi[0].end_midi),
        (48, 55)
    );
    let mut config = scorelint_core::Config::default();
    config.rules.insert(
        "orchestral/trombone-glissando".to_owned(),
        scorelint_core::Level::Info.into(),
    );
    let report = scorelint_rules::analyze(&score, &config).unwrap();
    assert!(report
        .findings
        .iter()
        .any(|finding| finding.rule_id == "orchestral/trombone-glissando"));
}

#[test]
fn does_not_guess_mid_measure_transposition_or_staff_meter() {
    let input = r#"<score-partwise>
      <part-list><score-part id="p"><part-name>Trombone</part-name></score-part></part-list>
      <part id="p"><measure number="1">
        <attributes><divisions>1</divisions><time number="1"><beats>4</beats><beat-type>4</beat-type></time></attributes>
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration></note>
        <attributes><transpose><chromatic>-2</chromatic></transpose></attributes>
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration></note>
      </measure></part>
    </score-partwise>"#;
    let score = scorelint_musicxml::parse(input).unwrap();
    assert!(score.parts[0].measures[0].meter.is_none());
    assert!(score.parts[0].measures[0]
        .events
        .iter()
        .all(|event| event.notes[0].sounding_midi.is_none()));
    assert!(score
        .limitations
        .iter()
        .any(|entry| entry.fact == Fact::SoundingPitch));
    assert!(score
        .limitations
        .iter()
        .any(|entry| entry.fact == Fact::Meter));
}

#[test]
fn flags_microtones_and_rejects_timewise_input() {
    let input = r#"<score-partwise>
      <part-list><score-part id="p"><part-name>Flute</part-name></score-part></part-list>
      <part id="p"><measure number="1">
        <attributes><divisions>1</divisions></attributes>
        <note><pitch><step>C</step><alter>0.5</alter><octave>4</octave></pitch><duration>1</duration></note>
      </measure></part>
    </score-partwise>"#;
    let score = scorelint_musicxml::parse(input).unwrap();
    assert_eq!(score.parts[0].measures[0].events[0].notes[0].written, None);
    assert!(score
        .limitations
        .iter()
        .any(|entry| entry.fact == Fact::WrittenPitch));
    assert!(scorelint_musicxml::parse("<score-timewise/>")
        .unwrap_err()
        .to_string()
        .contains("partwise"));
}

#[test]
fn mismatched_notated_value_is_not_analyzed_as_a_confident_rhythm() {
    let input = r#"<score-partwise>
      <part-list><score-part id="p"><part-name>Viola</part-name></score-part></part-list>
      <part id="p"><measure number="1">
        <attributes><divisions>2</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>3</duration><type>quarter</type><dot/></note>
        <note><rest/><duration>2</duration><type>half</type></note>
      </measure></part>
    </score-partwise>"#;
    let score = scorelint_musicxml::parse(input).unwrap();
    assert!(score.parts[0].measures[0].events[0].rhythm_known);
    assert!(!score.parts[0].measures[0].events[1].rhythm_known);
    let report = scorelint_rules::analyze(&score, &Default::default()).unwrap();
    assert!(!report
        .findings
        .iter()
        .any(|finding| finding.rule_id == "rhythm/strong-boundary"));
    let coverage = report
        .coverage
        .iter()
        .find(|entry| entry.rule_id == "rhythm/strong-boundary")
        .unwrap();
    assert_eq!(coverage.status, scorelint_core::CoverageStatus::Partial);
}

#[test]
fn ties_paired_by_pitch_leave_tie_pitch_not_checked() {
    let input = r#"<score-partwise>
      <part-list><score-part id="p"><part-name>Viola</part-name></score-part></part-list>
      <part id="p"><measure number="1">
        <attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>2</duration><tie type="start"/><type>half</type></note>
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>2</duration><tie type="stop"/><type>half</type></note>
      </measure></part>
    </score-partwise>"#;
    let score = scorelint_musicxml::parse(input).unwrap();
    let report = scorelint_rules::analyze(&score, &Default::default()).unwrap();
    let coverage = report
        .coverage
        .iter()
        .find(|entry| entry.rule_id == "rhythm/tie-pitch")
        .unwrap();
    assert_eq!(coverage.status, scorelint_core::CoverageStatus::NotChecked);
}

#[test]
fn implicit_pickup_does_not_change_the_following_meter() {
    let input = r#"<score-partwise>
      <part-list><score-part id="p"><part-name>Viola</part-name></score-part></part-list>
      <part id="p">
        <measure number="0" implicit="yes">
          <attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
          <note><rest/><duration>1</duration><type>quarter</type></note>
        </measure>
        <measure number="1"><note><rest measure="yes"/><duration>4</duration></note></measure>
      </part>
    </score-partwise>"#;
    let score = scorelint_musicxml::parse(input).unwrap();
    assert!(score.parts[0].measures[0].meter.is_none());
    assert!(score.parts[0].measures[1].meter.is_some());
    assert!(score
        .limitations
        .iter()
        .any(|entry| entry.fact == Fact::Meter && entry.message.contains("Pickup")));
}

#[test]
fn overlapping_glissandi_are_not_paired_arbitrarily() {
    let input = r#"<score-partwise>
      <part-list><score-part id="p"><part-name>Trombone</part-name></score-part></part-list>
      <part id="p"><measure number="1">
        <attributes><divisions>1</divisions></attributes>
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><type>quarter</type><notations><glissando type="start"/></notations></note>
        <note><pitch><step>D</step><octave>3</octave></pitch><duration>1</duration><type>quarter</type><notations><glissando type="start"/></notations></note>
        <note><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><type>quarter</type><notations><glissando type="stop"/></notations></note>
        <note><pitch><step>A</step><octave>3</octave></pitch><duration>1</duration><type>quarter</type><notations><glissando type="stop"/></notations></note>
      </measure></part>
    </score-partwise>"#;
    let score = scorelint_musicxml::parse(input).unwrap();
    assert!(score.parts[0].glissandi.is_empty());
    assert!(score
        .limitations
        .iter()
        .any(|entry| entry.fact == Fact::Glissandi && entry.message.contains("Overlapping")));
}

#[test]
fn overlapping_beams_are_not_paired_arbitrarily() {
    let input = r#"<score-partwise>
      <part-list><score-part id="p"><part-name>Viola</part-name></score-part></part-list>
      <part id="p"><measure number="1">
        <attributes><divisions>2</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>eighth</type><beam>begin</beam></note>
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><type>eighth</type><beam>begin</beam></note>
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><type>eighth</type><beam>end</beam></note>
        <note><pitch><step>F</step><octave>4</octave></pitch><duration>1</duration><type>eighth</type><beam>end</beam></note>
      </measure></part>
    </score-partwise>"#;
    let score = scorelint_musicxml::parse(input).unwrap();
    assert!(score.parts[0].measures[0].beams.is_empty());
    assert!(score
        .limitations
        .iter()
        .any(|entry| entry.fact == Fact::Beams && entry.message.contains("Overlapping")));
}

#[test]
fn tolerates_exporter_quirks_seen_in_real_files() {
    // An empty instrument sound and a measure whose first note is marked as a
    // chord member both occur in Dorico MusicXML exports.
    let input = r#"<score-partwise>
      <part-list><score-part id="p"><part-name>Viola</part-name>
        <score-instrument id="p-i"><instrument-name>Viola</instrument-name><instrument-sound></instrument-sound></score-instrument>
      </score-part></part-list>
      <part id="p"><measure number="1">
        <attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
        <note><chord/><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration><type>whole</type></note>
        <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>4</duration><type>whole</type></note>
      </measure></part>
    </score-partwise>"#;
    let score = scorelint_musicxml::parse(input).unwrap();
    let part = &score.parts[0];
    assert_eq!(part.instrument.as_ref().unwrap().sound_id, "strings.viola");
    assert_eq!(part.measures[0].events.len(), 1);
    assert_eq!(part.measures[0].events[0].notes.len(), 2);
    assert!(score
        .limitations
        .iter()
        .any(|entry| entry.message.contains("no preceding note")));
}
