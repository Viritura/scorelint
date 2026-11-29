use scorelint_core::model::{EventKind, Fact, Score};
use scorelint_core::pitch::Step;
use scorelint_core::Time;
use scorelint_musescore::{parse_mscx, parse_mscz, MuseScoreError};

fn score(version: &str, instrument: &str, measures: &[&str]) -> String {
    let measures: String = measures
        .iter()
        .map(|voice| format!("<Measure><voice>{voice}</voice></Measure>"))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<museScore version="{version}">
  <Score>
    <Part id="1">
      <Staff id="1"><StaffType group="pitched"/></Staff>
      <trackName>Test</trackName>
      <Instrument id="test">{instrument}</Instrument>
    </Part>
    <Staff id="1">{measures}</Staff>
  </Score>
</museScore>"#
    )
}

const START: &str = "<TimeSig><sigN>4</sigN><sigD>4</sigD></TimeSig>";
const REST: &str = "<Rest><durationType>measure</durationType><duration>4/4</duration></Rest>";

fn chord(duration: &str, inner: &str) -> String {
    format!("<Chord><durationType>{duration}</durationType>{inner}</Chord>")
}

fn note(pitch: u8, tpc: u8, inner: &str) -> String {
    format!("<Note>{inner}<pitch>{pitch}</pitch><tpc>{tpc}</tpc></Note>")
}

fn parse(measures: &[&str]) -> Score {
    parse_mscx(&score("4.70", "", measures)).unwrap()
}

#[test]
fn accepts_only_musescore_4_4_and_newer() {
    let old = parse_mscx(&score("4.20", "", &[REST]));
    assert!(matches!(old, Err(MuseScoreError::UnsupportedVersion(_))));
    assert!(parse_mscx(&score("4.4", "", &[REST])).is_ok());
}

fn clarinet_score(voice: &str) -> Score {
    let clarinet = "<instrumentId>wind.reed.clarinet.bflat</instrumentId>\
        <transposeDiatonic>-1</transposeDiatonic><transposeChromatic>-2</transposeChromatic>";
    parse_mscx(&score("4.70", clarinet, &[voice])).unwrap()
}

fn rule_findings(score: &Score, rule: &str) -> Vec<String> {
    scorelint_rules::analyze(score, &Default::default())
        .unwrap()
        .findings
        .into_iter()
        .filter(|finding| finding.rule_id == rule)
        .map(|finding| finding.location.selector)
        .collect()
}

#[test]
fn harp_glissando_type_is_not_playback_style_and_honors_saved_defaults() {
    let harp = "<instrumentId>pluck.harp</instrumentId>";
    for (definition, expected) in [
        ("<glissandoType>0</glissandoType>", 1),
        ("<glissandoType>1</glissandoType>", 0),
    ] {
        let voice = chord("quarter", &note(60, 14, &format!(
            "<Spanner type=\"Glissando\"><Glissando>{definition}<glissandoStyle>1</glissandoStyle></Glissando></Spanner>"
        )));
        let parsed = parse_mscx(&score("4.70", harp, &[&voice])).unwrap();
        assert_eq!(
            rule_findings(&parsed, "harp/glissando-style").len(),
            expected
        );
    }
    let voice = chord("quarter", &note(60, 14,
        "<Spanner type=\"Glissando\"><Glissando><glissandoStyle>1</glissandoStyle></Glissando></Spanner>"));
    let source = score("4.70", harp, &[&voice]);
    let parsed = parse_mscx(&source).unwrap();
    let report = scorelint_rules::analyze(&parsed, &Default::default()).unwrap();
    assert!(rule_findings(&parsed, "harp/glissando-style").is_empty());
    assert!(report
        .coverage
        .iter()
        .any(|c| c.rule_id == "harp/glissando-style"
            && c.status == scorelint_core::CoverageStatus::NotChecked));
    for (style, expected) in [
        (
            r#"<museScore version="4.70"><Style><glissandoType>1</glissandoType></Style></museScore>"#,
            0,
        ),
        (r#"<museScore version="4.70"><Style/></museScore>"#, 1),
    ] {
        let parsed = scorelint_musescore::parse_mscx_with_style(&source, style).unwrap();
        assert_eq!(
            rule_findings(&parsed, "harp/glissando-style").len(),
            expected
        );
        let archive = stored_zip(&[
            ("piece.mscx", source.as_bytes()),
            ("score_style.mss", style.as_bytes()),
        ]);
        let parsed = parse_mscz(&archive, Some("piece.mscz")).unwrap();
        assert_eq!(
            rule_findings(&parsed, "harp/glissando-style").len(),
            expected
        );
    }
    let archive = stored_zip(&[("piece.mscx", source.as_bytes())]);
    let parsed = parse_mscz(&archive, Some("piece.mscz")).unwrap();
    assert_eq!(rule_findings(&parsed, "harp/glissando-style").len(), 1);
    let embedded = source.replace(
        "<Score>",
        "<Score><Style><glissandoType>1</glissandoType></Style>",
    );
    let parsed = parse_mscx(&embedded).unwrap();
    assert!(rule_findings(&parsed, "harp/glissando-style").is_empty());
}

#[test]
fn repeated_string_slurs_use_chord_anchors_and_articulations() {
    for marking in [
        "",
        "articTenutoAbove",
        "articStaccatoBelow",
        "articTenutoStaccatoAbove",
    ] {
        let articulation = if marking.is_empty() {
            String::new()
        } else {
            format!("<Articulation><subtype>{marking}</subtype></Articulation>")
        };
        let start = r#"<Spanner type="Slur"><Slur/><next><location><fractions>1/4</fractions></location></next></Spanner>"#;
        let end = r#"<Spanner type="Slur"><prev><location><fractions>-1/4</fractions></location></prev></Spanner>"#;
        let voice = format!(
            "{START}{}{}",
            chord(
                "quarter",
                &format!("{}{start}{articulation}", note(60, 14, ""))
            ),
            chord(
                "quarter",
                &format!("{}{end}{articulation}", note(60, 14, ""))
            )
        );
        let parsed = parse_mscx(&score(
            "4.70",
            "<instrumentId>strings.viola</instrumentId>",
            &[&voice],
        ))
        .unwrap();
        assert_eq!(parsed.parts[0].slurs.len(), 1);
        let findings = rule_findings(&parsed, "strings/slur-tenuto");
        assert_eq!(findings.len(), usize::from(marking.is_empty()));
        if let Some(selector) = findings.first() {
            assert!(selector.ends_with("/Chord[1]"));
        }
        let missing = voice.replace("<fractions>1/4</fractions>", "<fractions>3/4</fractions>");
        let parsed = parse_mscx(&score(
            "4.70",
            "<instrumentId>strings.viola</instrumentId>",
            &[&missing],
        ))
        .unwrap();
        assert!(parsed
            .limitations
            .iter()
            .any(|limit| limit.fact == Fact::Slurs));
    }
}

#[test]
fn spells_written_pitch_and_key_for_a_transposing_instrument() {
    // Concert Bb3 (tpc 12) is written C4 (tpc2 14) in concert key Bb major.
    let voice = format!(
        "<KeySig><concertKey>-2</concertKey><actualKey>0</actualKey></KeySig>{START}{}",
        chord(
            "whole",
            "<Note><pitch>58</pitch><tpc>12</tpc><tpc2>14</tpc2></Note>"
        )
    );
    let parsed = clarinet_score(&voice);
    let measure = &parsed.parts[0].measures[0];
    assert_eq!(measure.written_key_fifths, Some(0));
    let note = &measure.events[0].notes[0];
    let written = note.written.unwrap();
    assert_eq!(
        (written.step, written.alter, written.octave),
        (Step::C, 0, 4)
    );
    assert_eq!(note.sounding_midi, Some(58));
    assert!(rule_findings(&parsed, "instrument/transposed-key").is_empty());
    assert!(rule_findings(&parsed, "instrument/transposition").is_empty());
}

const TRANSPOSED_STYLE: &str = r#"<museScore version="4.70"><Style/></museScore>"#;
const CONCERT_STYLE: &str =
    r#"<museScore version="4.70"><Style><concertPitch>1</concertPitch></Style></museScore>"#;

fn clarinet_score_with_style(voice: &str, style: &str) -> Score {
    let clarinet = "<instrumentId>wind.reed.clarinet.bflat</instrumentId>\
        <transposeDiatonic>-1</transposeDiatonic><transposeChromatic>-2</transposeChromatic>";
    scorelint_musescore::parse_mscx_with_style(&score("4.70", clarinet, &[voice]), style).unwrap()
}

fn key_limitations(score: &Score) -> Vec<&str> {
    score
        .limitations
        .iter()
        .filter(|limitation| limitation.fact == Fact::Key)
        .map(|limitation| limitation.message.as_str())
        .collect()
}

#[test]
fn reports_concert_key_signatures_on_transposing_staves() {
    // In transposed view, a missing actualKey means MuseScore displays the
    // concert key on the clarinet staff.
    let concert_only = clarinet_score_with_style(
        &format!("<KeySig><concertKey>-2</concertKey></KeySig>{START}{REST}"),
        TRANSPOSED_STYLE,
    );
    assert_eq!(
        concert_only.parts[0].measures[0].written_key_fifths,
        Some(-2)
    );
    assert_eq!(
        rule_findings(&concert_only, "instrument/transposed-key"),
        ["/museScore/Score/Staff[1]/Measure[1]/voice[1]/KeySig[1]"]
    );

    // With no key signature at all, the staff shows concert C instead of D major.
    let missing = clarinet_score_with_style(&format!("{START}{REST}"), TRANSPOSED_STYLE);
    assert_eq!(
        rule_findings(&missing, "instrument/transposed-key"),
        ["/museScore/Score/Staff[1]/Measure[1]"]
    );
}

#[test]
fn concert_pitch_view_derives_written_keys_instead_of_flagging_them() {
    // Concert-pitch saves never store actualKey; MuseScore derives the written
    // key, so Bb major concert is C major for the clarinet.
    let concert_key = format!("<KeySig><concertKey>-2</concertKey></KeySig>{START}{REST}");
    let parsed = clarinet_score_with_style(&concert_key, CONCERT_STYLE);
    assert_eq!(parsed.parts[0].measures[0].written_key_fifths, Some(0));
    assert!(rule_findings(&parsed, "instrument/transposed-key").is_empty());
    assert!(key_limitations(&parsed)
        .iter()
        .any(|message| message.contains("concert-pitch view")));

    // Five flats concert is three flats written, as in an orchestral full score.
    let flats = format!("<KeySig><concertKey>-5</concertKey></KeySig>{START}{REST}");
    let parsed = clarinet_score_with_style(&flats, CONCERT_STYLE);
    assert_eq!(parsed.parts[0].measures[0].written_key_fifths, Some(-3));
    assert!(rule_findings(&parsed, "instrument/transposed-key").is_empty());

    // An embedded style takes precedence over the separate style file.
    let embedded = score(
        "4.70",
        "<transposeDiatonic>-1</transposeDiatonic><transposeChromatic>-2</transposeChromatic>",
        &[&flats],
    )
    .replace(
        "<Score>",
        "<Score><Style><concertPitch>1</concertPitch></Style>",
    );
    let parsed = scorelint_musescore::parse_mscx_with_style(&embedded, TRANSPOSED_STYLE).unwrap();
    assert!(rule_findings(&parsed, "instrument/transposed-key").is_empty());
}

#[test]
fn unknown_pitch_display_trusts_only_stored_written_keys() {
    let concert_only = clarinet_score(&format!(
        "<KeySig><concertKey>-2</concertKey></KeySig>{START}{REST}"
    ));
    assert_eq!(concert_only.parts[0].measures[0].written_key_fifths, None);
    assert!(rule_findings(&concert_only, "instrument/transposed-key").is_empty());
    assert!(key_limitations(&concert_only)
        .iter()
        .any(|message| message.contains("pitch display is unknown")));

    // actualKey is only stored in transposed view, so a wrong one is reported.
    let wrong_actual = clarinet_score(&format!(
        "<KeySig><concertKey>-2</concertKey><actualKey>1</actualKey></KeySig>{START}{REST}"
    ));
    assert_eq!(
        rule_findings(&wrong_actual, "instrument/transposed-key"),
        ["/museScore/Score/Staff[1]/Measure[1]/voice[1]/KeySig[1]"]
    );
}

#[test]
fn reports_transpositions_that_do_not_match_the_instrument() {
    let violin_in_b_flat = "<instrumentId>strings.violin</instrumentId>\
        <transposeDiatonic>-1</transposeDiatonic><transposeChromatic>-2</transposeChromatic>";
    let parsed = parse_mscx(&score("4.70", violin_in_b_flat, &[REST])).unwrap();
    assert_eq!(
        rule_findings(&parsed, "instrument/transposition"),
        ["/museScore/Score/Part[1]"]
    );
}

#[test]
fn reads_tuplets_location_moves_ties_and_ottavas() {
    let triplet = "<Tuplet><normalNotes>2</normalNotes><actualNotes>3</actualNotes>\
        <baseNote>eighth</baseNote></Tuplet>";
    let tie = "<Spanner type=\"Tie\"><Tie/><next><location><fractions>1/4</fractions>\
        </location></next></Spanner>";
    let ottava = "<Spanner type=\"Ottava\"><Ottava><subtype>8va</subtype></Ottava>\
        <next><location><fractions>1/4</fractions></location></next></Spanner>";
    let eighth = chord("eighth", &note(60, 14, ""));
    let voice = format!(
        "{START}{triplet}{eighth}{eighth}{eighth}<endTuplet/>\
         <location><fractions>1/4</fractions></location>{}{ottava}{}",
        chord("quarter", &note(62, 16, tie)),
        chord("quarter", &note(62, 16, "")),
    );
    let parsed = parse(&[&voice]);
    let events: Vec<_> = parsed.parts[0].measures[0]
        .events
        .iter()
        .filter(|event| event.kind == EventKind::Notes)
        .collect();
    let starts: Vec<_> = events.iter().map(|event| event.start).collect();
    let at = |n, d| Time::new(n, d);
    assert_eq!(starts, [at(0, 1), at(1, 12), at(1, 6), at(1, 2), at(3, 4)]);
    assert!(events[..3].iter().all(|event| event.in_tuplet));
    assert_eq!(events[0].duration, at(1, 12));
    assert!(events[3].notes[0].tied);
    assert_eq!(events[3].notes[0].sounding_midi, Some(62));
    assert_eq!(events[4].notes[0].sounding_midi, Some(74));
    assert_eq!(events[4].notes[0].written.unwrap().octave, 4);
}

#[test]
fn pairs_a_glissando_across_a_barline() {
    let start = "<Spanner type=\"Glissando\"><Glissando/><next><location>\
        <measures>1</measures><fractions>-3/4</fractions></location></next></Spanner>";
    let end = "<Spanner type=\"Glissando\"><prev><location>\
        <measures>-1</measures><fractions>3/4</fractions></location></prev></Spanner>";
    let first = format!(
        "{START}<Rest><durationType>half</durationType></Rest>\
         <Rest><durationType>quarter</durationType></Rest>{}",
        chord("quarter", &note(48, 14, start))
    );
    let second = format!(
        "{}<Rest><durationType>half</durationType></Rest>\
         <Rest><durationType>quarter</durationType></Rest>",
        chord("quarter", &note(55, 15, end))
    );
    let parsed = parse(&[&first, &second]);
    let glissandi = &parsed.parts[0].glissandi;
    assert_eq!(glissandi.len(), 1);
    assert_eq!((glissandi[0].start_midi, glissandi[0].end_midi), (48, 55));
    assert_eq!(glissandi[0].target.measure_index, Some(1));
    assert!(!parsed
        .limitations
        .iter()
        .any(|limitation| limitation.fact == Fact::Glissandi));
}

#[test]
fn pairs_tie_endpoints_to_check_their_pitches() {
    let start = "<Spanner type=\"Tie\"><Tie/><next><location><fractions>1/4</fractions>\
        </location></next></Spanner>";
    let end = "<Spanner type=\"Tie\"><prev><location><fractions>-1/4</fractions>\
        </location></prev></Spanner>";
    let voice = format!(
        "{START}{}{}<Rest><durationType>half</durationType></Rest>",
        chord("quarter", &note(60, 14, start)),
        chord("quarter", &note(62, 16, end)),
    );
    let parsed = parse(&[&voice]);
    assert_eq!(parsed.parts[0].ties.len(), 1);
    assert_eq!(rule_findings(&parsed, "rhythm/tie-pitch").len(), 1);
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// A minimal stored (uncompressed) ZIP archive.
fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (name, data) in entries {
        let offset = u32::try_from(out.len()).unwrap();
        let size = u32::try_from(data.len()).unwrap();
        let name_len = u16::try_from(name.len()).unwrap();
        let mut common = Vec::new();
        common.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        common.extend_from_slice(&crc32(data).to_le_bytes());
        common.extend_from_slice(&size.to_le_bytes());
        common.extend_from_slice(&size.to_le_bytes());
        common.extend_from_slice(&name_len.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&common);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        directory.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        directory.extend_from_slice(&[20, 0]);
        directory.extend_from_slice(&common);
        directory.extend_from_slice(&[0; 10]);
        directory.extend_from_slice(&offset.to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
    }
    let start = u32::try_from(out.len()).unwrap();
    let count = u16::try_from(entries.len()).unwrap();
    let length = u32::try_from(directory.len()).unwrap();
    out.extend_from_slice(&directory);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn reads_the_main_score_from_a_compressed_archive() {
    let excerpt = score("4.70", "", &[REST, REST]);
    let other = score("4.70", "", &[REST, REST, REST]);
    let main = score("4.70", "", &[REST]);
    let archive = stored_zip(&[
        ("META-INF/container.xml", b"<container/>"),
        ("Excerpts/Part/Part.mscx", excerpt.as_bytes()),
        ("other.mscx", other.as_bytes()),
        ("piece.mscx", main.as_bytes()),
    ]);
    let parsed = parse_mscz(&archive, Some("piece.mscz")).unwrap();
    assert_eq!(parsed.parts[0].measures.len(), 1);
    let location = &parsed.parts[0].measures[0].events[0].location;
    assert!(location.selector.starts_with("piece.mscx#/museScore/"));
    assert_eq!(location.line, None);
    assert_eq!(
        parse_mscz(&archive, None).unwrap().parts[0].measures.len(),
        3
    );

    let mut corrupt = archive.clone();
    let data = archive
        .windows(main.len())
        .position(|window| window == main.as_bytes())
        .unwrap();
    corrupt[data + 100] ^= 1;
    assert!(parse_mscz(&corrupt, Some("piece.mscz")).is_err());
}

#[test]
fn reads_the_pitch_display_from_the_archive_style() {
    let clarinet = "<instrumentId>wind.reed.clarinet.bflat</instrumentId>\
        <transposeDiatonic>-1</transposeDiatonic><transposeChromatic>-2</transposeChromatic>";
    let voice = format!("<KeySig><concertKey>-2</concertKey></KeySig>{START}{REST}");
    let main = score("4.70", clarinet, &[&voice]);
    let findings = |style: &str| {
        let archive = stored_zip(&[
            ("score_style.mss", style.as_bytes()),
            ("piece.mscx", main.as_bytes()),
        ]);
        rule_findings(
            &parse_mscz(&archive, Some("piece.mscz")).unwrap(),
            "instrument/transposed-key",
        )
        .len()
    };
    assert_eq!(findings(CONCERT_STYLE), 0);
    assert_eq!(findings(TRANSPOSED_STYLE), 1);
}

#[test]
fn concert_pitch_archive_checks_written_keys_from_saved_parts() {
    let clarinet = "<instrumentId>wind.reed.clarinet.bflat</instrumentId>\
        <transposeDiatonic>-1</transposeDiatonic><transposeChromatic>-2</transposeChromatic>";
    let concert_voice = format!("<KeySig><concertKey>-2</concertKey></KeySig>{START}{REST}");
    let main = score("4.70", clarinet, &[&concert_voice]).replace(
        "<Score>",
        "<Score><Style><concertPitch>1</concertPitch></Style>",
    );
    let excerpt_for = |actual_key: Option<i16>| {
        let actual =
            actual_key.map_or(String::new(), |key| format!("<actualKey>{key}</actualKey>"));
        let voice = format!("<KeySig><concertKey>-2</concertKey>{actual}</KeySig>{START}{REST}");
        score("4.70", clarinet, &[&voice])
    };
    let lint = |excerpt: &str, path: &str| {
        let archive = stored_zip(&[("piece.mscx", main.as_bytes()), (path, excerpt.as_bytes())]);
        parse_mscz(&archive, Some("piece.mscz")).unwrap()
    };

    let correct = lint(&excerpt_for(Some(0)), "Excerpts/Clarinet/Clarinet.mscx");
    assert!(rule_findings(&correct, "instrument/transposed-key").is_empty());
    assert!(
        !key_limitations(&correct)
            .iter()
            .any(|message| message.contains("concert-pitch view")),
        "{:?}",
        key_limitations(&correct)
    );
    assert!(correct.parts[0].measures[0].key_signatures[0]
        .location
        .selector
        .starts_with("Excerpts/Clarinet/Clarinet.mscx#"));

    let incorrect = lint(&excerpt_for(Some(1)), "Excerpts/Clarinet/Clarinet.mscx");
    assert_eq!(
        rule_findings(&incorrect, "instrument/transposed-key"),
        ["Excerpts/Clarinet/Clarinet.mscx#/museScore/Score/Staff[1]/Measure[1]/voice[1]/KeySig[1]"]
    );

    let incomplete = lint(&excerpt_for(None), "Excerpts/Clarinet/Clarinet.mscx");
    assert!(rule_findings(&incomplete, "instrument/transposed-key").is_empty());
    assert!(key_limitations(&incomplete)
        .iter()
        .any(|message| message.contains("concert-pitch view")));

    let ignored = lint(&excerpt_for(Some(1)), "Excerpts/do_not_use/Clarinet.mscx");
    assert!(rule_findings(&ignored, "instrument/transposed-key").is_empty());
    assert!(key_limitations(&ignored)
        .iter()
        .any(|message| message.contains("concert-pitch view")));
}

#[test]
fn voice_order_and_rest_visibility_drive_voice_rules() {
    let quarter_rest = "<Rest><durationType>quarter</durationType></Rest>";
    let hidden_rest = "<Rest><visible>0</visible><durationType>quarter</durationType></Rest>";
    let notes = chord("whole", &note(60, 14, ""));
    // Measures 1-2: notes only in voice 2. Measure 3: a stray visible rest in
    // voice 2. Measure 4: a hidden voice 2 rest.
    let measures = [
        format!("<voice>{START}{REST}</voice><voice>{notes}</voice>"),
        format!("<voice>{REST}</voice><voice>{notes}</voice>"),
        format!("<voice>{notes}</voice><voice>{quarter_rest}</voice>"),
        format!("<voice>{notes}</voice><voice>{hidden_rest}</voice>"),
    ];
    let measures: String = measures
        .iter()
        .map(|m| format!("<Measure>{m}</Measure>"))
        .collect();
    let source = score("4.70", "", &[]).replace(
        r#"<Staff id="1"></Staff>"#,
        &format!(r#"<Staff id="1">{measures}</Staff>"#),
    );
    let parsed = parse_mscx(&source).unwrap();
    let events = &parsed.parts[0].measures[3].events;
    assert_eq!(events[1].voice_order, Some(2));
    assert_eq!(events[1].visible, Some(false));
    assert_eq!(
        rule_findings(&parsed, "voice/secondary-without-primary"),
        ["/museScore/Score/Staff[1]/Measure[1]/voice[2]/Chord[1]"]
    );
    assert_eq!(
        rule_findings(&parsed, "voice/stray-rest"),
        ["/museScore/Score/Staff[1]/Measure[3]/voice[2]/Rest[1]"]
    );
}
