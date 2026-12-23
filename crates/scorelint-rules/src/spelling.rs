use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::{Confidence, Finding, MessageTemplate, SemanticEdit, Suggestion};
use scorelint_core::model::{Event, EventKind, Fact, Meter, Note, Part, Score};
use scorelint_core::pitch::{key_alter, spellings, Pitch};
use scorelint_core::Time;

use scorelint_core::rules::validate_typed;
use scorelint_core::{Rule, RuleResult};

mod confidence;

use confidence::assess;

pub struct ChromaticRule;
pub struct ChurnRule;
pub struct MelodicIntervalRule;

const CHROMATIC: &str = "spelling/chromatic-direction";
const CHURN: &str = "spelling/accidental-churn";
const INTERVAL: &str = "spelling/melodic-interval";
const GAPS: &str = "chords and tied notes are not analyzed as melodic lines";

const CLEARER_SPELLING: MessageTemplate = MessageTemplate::new(
    "clearerSpelling",
    "{{pitch}} may be clearer as {{alternative}} in this {{direction}} chromatic passage",
);
const REUSED_LETTER: MessageTemplate = MessageTemplate::new(
    "reusedLetter",
    "{{pitch}} and {{other}} reuse a letter with different accidentals; {{alternative}} keeps the letters distinct",
);
const UNUSUAL_INTERVAL: MessageTemplate = MessageTemplate::new(
    "unusualInterval",
    "{{from}} to {{to}} is spelled as {{interval}}; review its spelling",
);

/// One note of a melodic passage, with the written key of its measure.
#[derive(Clone, Copy)]
struct Entry<'a> {
    note: &'a Note,
    pitch: Pitch,
    fifths: Option<i16>,
    /// Harp spelling follows pedal settings, which these rules do not model.
    harp: bool,
}

struct Passages<'a> {
    lines: Vec<Vec<Entry<'a>>>,
    /// Chords or ties interrupted at least one line.
    gaps: bool,
}

fn melodic(event: &Event) -> Option<Pitch> {
    match (event.grace, event.kind, event.notes.as_slice()) {
        (false, EventKind::Notes, [note]) if !note.tied => note.written,
        _ => None,
    }
}

/// Single-note lines per staff and voice. A line continues across a barline
/// when the voice fills the measure and resumes at the next downbeat.
fn passages(part: &Part) -> Passages<'_> {
    type Key<'a> = (u32, &'a str);
    let mut lines = Vec::new();
    let mut gaps = false;
    let mut open: BTreeMap<Key<'_>, Vec<Entry<'_>>> = BTreeMap::new();
    for measure in &part.measures {
        let mut carried = std::mem::take(&mut open);
        let mut voices: BTreeMap<Key<'_>, Vec<&Event>> = BTreeMap::new();
        for event in &measure.events {
            voices
                .entry((event.staff, event.voice.as_str()))
                .or_default()
                .push(event);
        }
        let length = measure.meter.as_ref().map(Meter::length);
        for (key, mut events) in voices {
            events.sort_by_key(|event| event.start);
            let mut current = carried.remove(&key).unwrap_or_default();
            let mut expected = (!current.is_empty()).then(Time::default);
            for event in events {
                let pitch = melodic(event);
                if pitch.is_none() && event.kind == EventKind::Notes && !event.grace {
                    gaps = true;
                }
                if !current.is_empty() && (pitch.is_none() || expected != Some(event.start)) {
                    lines.push(std::mem::take(&mut current));
                }
                expected = None;
                if let Some(pitch) = pitch {
                    current.push(Entry {
                        note: &event.notes[0],
                        pitch,
                        fifths: measure.written_key_fifths,
                        harp: false,
                    });
                    expected = Some(event.start + event.duration);
                }
            }
            if current.is_empty() {
                continue;
            }
            if expected.is_some() && expected == length {
                open.insert(key, current);
            } else {
                lines.push(current);
            }
        }
        lines.extend(carried.into_values());
    }
    lines.extend(open.into_values());
    lines.retain(|line| !line.is_empty());
    Passages { lines, gaps }
}

fn suggestion(note: &Note, alternative: Pitch) -> Suggestion {
    Suggestion {
        description: format!("Consider writing this pitch as {alternative}"),
        edit: note
            .sounding_midi
            .map(|sounding_midi| SemanticEdit::Respell {
                location: note.location.clone(),
                written: alternative,
                sounding_midi,
            }),
    }
}

/// Nearby pitches of a line, with the flagged note in brackets and barlines
/// shown as `|`, such as `B♭4 F♯4 | B♭4 [F♯4] B♭4`.
fn excerpt(run: &[Entry<'_>], index: usize) -> String {
    const SPAN: usize = 4;
    let start = index.saturating_sub(SPAN);
    let end = (index + SPAN + 1).min(run.len());
    let mut text = String::new();
    if start > 0 {
        text.push_str("… ");
    }
    for i in start..end {
        if i > start {
            let bar = run[i].note.location.measure_index != run[i - 1].note.location.measure_index;
            text.push_str(if bar { " | " } else { " " });
        }
        if i == index {
            text.push_str(&format!("[{}]", run[i].pitch));
        } else {
            text.push_str(&run[i].pitch.to_string());
        }
    }
    if end < run.len() {
        text.push_str(" …");
    }
    text
}

/// Run the per-part loop shared by the spelling rules.
fn each_part<'a>(
    score: &'a Score,
    config: &Config,
    rule: &dyn Rule,
    mut visit: impl FnMut(&'a Part, Vec<Vec<Entry<'a>>>, &mut RuleResult),
) -> RuleResult {
    let mut result = RuleResult::default();
    for part in &score.parts {
        if config.level(rule.id(), Some(&part.id), rule.default_level()) == Level::Off {
            continue;
        }
        let mut passages = passages(part);
        if passages.gaps {
            result.skipped.push(format!("{}: {GAPS}", part.id));
        }
        if is_harp(part, config) {
            for entry in passages.lines.iter_mut().flatten() {
                entry.harp = true;
            }
        }
        result.examined += 1;
        visit(part, passages.lines, &mut result);
    }
    result
}

fn is_harp(part: &Part, config: &Config) -> bool {
    if let Some((sound_id, _)) = config.instrument(part) {
        return sound_id.split('.').any(|segment| segment == "harp");
    }
    part.name.as_deref().is_some_and(|name| {
        let name = name.to_lowercase();
        name.contains("harp") && !name.contains("harpsichord")
    })
}

fn unknown_key(part: &Part, result: &mut RuleResult) {
    result
        .skipped
        .push(format!("{}: written key signature is unavailable", part.id));
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct ChromaticOptions {
    min_length: usize,
}

impl Default for ChromaticOptions {
    fn default() -> Self {
        Self { min_length: 4 }
    }
}

fn chromatic_alternative(
    pitch: Pitch,
    previous: Option<Pitch>,
    next: Option<Pitch>,
    fifths: i16,
    direction: i16,
) -> Option<Pitch> {
    let current_distance = (pitch.alter - key_alter(pitch.step, fifths)).abs();
    if current_distance == 0
        || (direction > 0 && pitch.alter >= 0)
        || (direction < 0 && pitch.alter <= 0)
    {
        return None;
    }
    spellings(pitch.midi())
        .into_iter()
        .filter(|candidate| candidate.alter == direction)
        .filter(|candidate| {
            (candidate.alter - key_alter(candidate.step, fifths)).abs() <= current_distance
        })
        .filter(|candidate| {
            previous.is_none_or(|before| {
                (candidate.diatonic_number() - before.diatonic_number()) * direction >= 0
            }) && next.is_none_or(|after| {
                (after.diatonic_number() - candidate.diatonic_number()) * direction >= 0
            })
        })
        .min_by_key(|candidate| {
            let before = previous.map_or(0, |p| {
                (candidate.diatonic_number() - p.diatonic_number()).abs()
            });
            let after = next.map_or(0, |p| {
                (p.diatonic_number() - candidate.diatonic_number()).abs()
            });
            before + after
        })
}

impl Rule for ChromaticRule {
    fn id(&self) -> &'static str {
        CHROMATIC
    }

    fn description(&self) -> Option<&'static str> {
        Some("Flags accidentals that make ascending or descending chromatic runs harder to read.")
    }

    fn fixable(&self) -> bool {
        true
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[CLEARER_SPELLING]
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::WrittenPitch, Fact::Key, Fact::Rhythm, Fact::Ties]
    }

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<ChromaticOptions>(options)
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        each_part(score, config, self, |part, lines, result| {
            let options: ChromaticOptions = config.options(CHROMATIC, Some(&part.id));
            let mut key_missing = false;
            for run in lines {
                let mut i = 0;
                while i + 1 < run.len() {
                    let direction = run[i + 1].pitch.midi() - run[i].pitch.midi();
                    if direction.abs() != 1 {
                        i += 1;
                        continue;
                    }
                    let mut end = i + 1;
                    while end + 1 < run.len()
                        && run[end + 1].pitch.midi() - run[end].pitch.midi() == direction
                    {
                        end += 1;
                    }
                    if end - i + 1 >= options.min_length.max(2) {
                        for n in i..=end {
                            let Some(fifths) = run[n].fifths else {
                                key_missing = true;
                                continue;
                            };
                            let pitch = run[n].pitch;
                            let previous = (n > i).then(|| run[n - 1].pitch);
                            let next = (n < end).then(|| run[n + 1].pitch);
                            let Some(alternative) =
                                chromatic_alternative(pitch, previous, next, fifths, direction)
                            else {
                                continue;
                            };
                            let way = if direction > 0 {
                                "ascending"
                            } else {
                                "descending"
                            };
                            let mut finding = Finding::from_template(
                                CHROMATIC,
                                "spelling",
                                &CLEARER_SPELLING,
                                [
                                    ("pitch", pitch.to_string()),
                                    ("alternative", alternative.to_string()),
                                    ("direction", way.to_owned()),
                                ],
                                run[n].note.location.clone(),
                            );
                            finding.assumptions.push(
                                "direction and key signature are hints, not proof of tonal \
                                 context"
                                    .to_owned(),
                            );
                            finding.suggestion = Some(suggestion(run[n].note, alternative));
                            finding.excerpt = Some(excerpt(&run, n));
                            assess(&run, n, alternative).apply(&mut finding);
                            result.findings.push(finding);
                        }
                    }
                    i = end;
                }
            }
            if key_missing {
                unknown_key(part, result);
            }
        })
    }
}

/// A respelling for `pitch` on a different letter from `other`, that does
/// not reuse a letter with a different accidental beside `beyond`, the
/// note on the far side. Spellings closest to the key are preferred.
fn churn_alternative(
    pitch: Pitch,
    other: Pitch,
    beyond: Option<Pitch>,
    fifths: i16,
) -> Option<Pitch> {
    spellings(pitch.midi())
        .into_iter()
        .filter(|p| p.step != other.step && p.alter.abs() <= 1)
        .filter(|p| beyond.is_none_or(|b| b.step != p.step || b.alter == p.alter))
        .min_by_key(|p| (p.alter - key_alter(p.step, fifths)).abs())
}

impl Rule for ChurnRule {
    fn id(&self) -> &'static str {
        CHURN
    }

    fn description(&self) -> Option<&'static str> {
        Some("Flags adjacent accidental changes on the same note letter when another spelling fits the key.")
    }

    fn fixable(&self) -> bool {
        true
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[REUSED_LETTER]
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::WrittenPitch, Fact::Key, Fact::Rhythm, Fact::Ties]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        each_part(score, config, self, |part, lines, result| {
            let mut key_missing = false;
            for run in lines {
                let mut reported = vec![false; run.len()];
                for i in 0..run.len().saturating_sub(1) {
                    let (a, b) = (run[i].pitch, run[i + 1].pitch);
                    if a.step != b.step || (a.midi() - b.midi()).abs() != 1 {
                        continue;
                    }
                    let (Some(key_a), Some(key_b)) = (run[i].fifths, run[i + 1].fifths) else {
                        key_missing = true;
                        continue;
                    };
                    let a_in_key = a.alter == key_alter(a.step, key_a);
                    let b_in_key = b.alter == key_alter(b.step, key_b);
                    // Respell the note that leaves the key, never one that fits it.
                    let (index, other, beyond, fifths) = match (a_in_key, b_in_key) {
                        (false, true) => (i, b, i.checked_sub(1).map(|j| run[j].pitch), key_a),
                        (true, false) => (i + 1, a, run.get(i + 2).map(|e| e.pitch), key_b),
                        _ => continue,
                    };
                    if reported[index] {
                        continue;
                    }
                    let pitch = run[index].pitch;
                    let Some(alternative) = churn_alternative(pitch, other, beyond, fifths) else {
                        continue;
                    };
                    reported[index] = true;
                    let mut finding = Finding::from_template(
                        CHURN,
                        "spelling",
                        &REUSED_LETTER,
                        [
                            ("pitch", pitch.to_string()),
                            ("other", other.to_string()),
                            ("alternative", alternative.to_string()),
                        ],
                        run[index].note.location.clone(),
                    );
                    let neighbor = if index == i { i + 1 } else { i };
                    finding
                        .related_locations
                        .push(run[neighbor].note.location.clone());
                    finding
                        .assumptions
                        .push("the key signature reflects the local musical context".to_owned());
                    finding.suggestion = Some(suggestion(run[index].note, alternative));
                    finding.excerpt = Some(excerpt(&run, index));
                    let mut assessment = assess(&run, index, alternative);
                    if run[i].note.location.measure_index != run[i + 1].note.location.measure_index
                    {
                        assessment.doubt(
                            1,
                            "the barline between the two notes already restates accidentals"
                                .to_owned(),
                        );
                    }
                    assessment.apply(&mut finding);
                    result.findings.push(finding);
                }
            }
            if key_missing {
                unknown_key(part, result);
            }
        })
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct IntervalOptions {
    allow: Vec<String>,
}

impl Default for IntervalOptions {
    fn default() -> Self {
        Self {
            allow: ["A1", "A4", "d5"].map(str::to_owned).to_vec(),
        }
    }
}

/// Interval name, such as `M3` or `A2`, reduced to within an octave.
/// Qualities beyond augmented or diminished repeat the letter.
fn interval_name(from: Pitch, to: Pitch) -> String {
    let steps = to.diatonic_number() - from.diatonic_number();
    let direction = if steps == 0 {
        (to.midi() - from.midi()).signum().max(0) * 2 - 1
    } else {
        steps.signum()
    };
    let steps = steps.abs();
    let semitones = (to.midi() - from.midi()) * direction - 12 * (steps / 7);
    let simple = steps % 7;
    const MAJOR_OR_PERFECT: [i16; 7] = [0, 2, 4, 5, 7, 9, 11];
    let perfect = matches!(simple, 0 | 3 | 4);
    let offset = semitones - MAJOR_OR_PERFECT[simple as usize];
    let quality = match (perfect, offset) {
        (_, 0) if perfect => "P".to_owned(),
        (false, 0) => "M".to_owned(),
        (false, -1) => "m".to_owned(),
        (_, n) if n > 0 => "A".repeat(n as usize),
        (true, n) => "d".repeat((-n) as usize),
        (false, n) => "d".repeat((-n - 1) as usize),
    };
    format!("{quality}{}", simple + 1)
}

fn unusual(name: &str, allow: &[String]) -> bool {
    name.starts_with(['A', 'd']) && !allow.iter().any(|a| a == name)
}

impl Rule for MelodicIntervalRule {
    fn id(&self) -> &'static str {
        INTERVAL
    }

    fn description(&self) -> Option<&'static str> {
        Some("Flags melodic intervals spelled with an unexpected number of staff steps.")
    }

    fn fixable(&self) -> bool {
        true
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[UNUSUAL_INTERVAL]
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::WrittenPitch, Fact::Rhythm, Fact::Ties]
    }

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<IntervalOptions>(options)
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        each_part(score, config, self, |part, lines, result| {
            let options: IntervalOptions = config.options(INTERVAL, Some(&part.id));
            let allow = &options.allow;
            for run in lines {
                // A suggested respelling also fixes the note's following interval.
                let mut respelled = None;
                for i in 0..run.len().saturating_sub(1) {
                    let (a, b) = (run[i].pitch, run[i + 1].pitch);
                    let name = interval_name(a, b);
                    if !unusual(&name, allow) || respelled == Some(i) {
                        continue;
                    }
                    // Respell the second note, else the first, so that both of
                    // its intervals read normally.
                    let fits = |candidate: Pitch, before: Option<Pitch>, after: Option<Pitch>| {
                        candidate.alter.abs() <= 1
                            && before.is_none_or(|p| !unusual(&interval_name(p, candidate), allow))
                            && after.is_none_or(|p| !unusual(&interval_name(candidate, p), allow))
                    };
                    let next = run.get(i + 2).map(|e| e.pitch);
                    let previous = i.checked_sub(1).map(|j| run[j].pitch);
                    let respelling = spellings(b.midi())
                        .into_iter()
                        .find(|c| *c != b && fits(*c, Some(a), next))
                        .map(|c| (i + 1, c))
                        .or_else(|| {
                            spellings(a.midi())
                                .into_iter()
                                .find(|c| *c != a && fits(*c, previous, Some(b)))
                                .map(|c| (i, c))
                        });
                    let mut finding = Finding::from_template(
                        INTERVAL,
                        "spelling",
                        &UNUSUAL_INTERVAL,
                        [
                            ("from", a.to_string()),
                            ("to", b.to_string()),
                            ("interval", name),
                        ],
                        run[i + 1].note.location.clone(),
                    );
                    finding.related_locations.push(run[i].note.location.clone());
                    finding.assumptions.push(
                        "augmented and diminished melodic intervals can be intentional, \
                         including in harmonic minor"
                            .to_owned(),
                    );
                    finding.excerpt = Some(excerpt(&run, respelling.map_or(i + 1, |(j, _)| j)));
                    if let Some((index, alternative)) = respelling {
                        respelled = Some(index);
                        finding.suggestion = Some(suggestion(run[index].note, alternative));
                        assess(&run, index, alternative).apply(&mut finding);
                    } else {
                        finding.confidence = Some(Confidence::Low);
                        finding.evidence.push(
                            "- no other spelling reads normally against both neighbors".to_owned(),
                        );
                    }
                    result.findings.push(finding);
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::interval_name;
    use crate::analyze;
    use crate::test_support::{event, measure, part, score};
    use scorelint_core::config::Config;
    use scorelint_core::model::Measure;
    use scorelint_core::pitch::{Pitch, Step};
    use scorelint_core::{Confidence, Time};

    fn p(step: Step, alter: i16, octave: i16) -> Pitch {
        Pitch {
            step,
            alter,
            octave,
        }
    }

    /// A 4/4 measure of quarter notes in voice 1.
    fn quarters(index: usize, fifths: i16, pitches: &[Pitch]) -> Measure {
        let events = pitches
            .iter()
            .enumerate()
            .map(|(n, pitch)| {
                event(
                    &format!("m{}/{n}", index + 1),
                    "1",
                    Time::new(n as i64, 4),
                    Time::new(1, 4),
                    &[*pitch],
                )
            })
            .collect();
        let mut measure = measure(index, events);
        measure.written_key_fifths = Some(fifths);
        measure
    }

    fn findings(rule: &str, config: &str, measures: Vec<Measure>) -> Vec<(String, Option<String>)> {
        let config: Config = serde_json::from_str(config).unwrap();
        analyze(&score(vec![part("p", measures)]), &config)
            .unwrap()
            .findings
            .into_iter()
            .filter(|f| f.rule_id == rule)
            .map(|f| {
                let edit = f.suggestion.map(|s| s.description);
                (f.location.selector, edit)
            })
            .collect()
    }

    #[test]
    fn names_intervals_by_staff_distance() {
        use Step::*;
        assert_eq!(interval_name(p(F, 0, 4), p(G, 1, 4)), "A2");
        assert_eq!(interval_name(p(F, 0, 4), p(A, -1, 4)), "m3");
        assert_eq!(interval_name(p(F, 0, 4), p(F, 1, 4)), "A1");
        assert_eq!(interval_name(p(G, 1, 4), p(F, 0, 4)), "A2");
        assert_eq!(interval_name(p(C, 1, 5), p(E, -1, 5)), "d3");
        assert_eq!(interval_name(p(C, 0, 4), p(D, 0, 5)), "M2");
        assert_eq!(interval_name(p(B, 0, 3), p(F, 0, 4)), "d5");
    }

    #[test]
    fn augmented_second_suggests_a_third() {
        use Step::*;
        let line = [p(F, 0, 4), p(G, 1, 4), p(B, -1, 4), p(C, 0, 5)];
        assert_eq!(
            findings(super::INTERVAL, "{}", vec![quarters(0, 0, &line)]),
            [(
                "m1/1".to_owned(),
                Some("Consider writing this pitch as Ab4".to_owned())
            )]
        );
        let allowed =
            r#"{"rules": {"spelling/melodic-interval": {"options": {"allow": ["A2", "d3"]}}}}"#;
        assert!(findings(super::INTERVAL, allowed, vec![quarters(0, 0, &line)]).is_empty());
    }

    #[test]
    fn passages_continue_across_barlines() {
        use Step::*;
        // F4 at the end of bar 1 to G#4 at the start of bar 2.
        let bar1 = quarters(0, 0, &[p(C, 0, 4), p(D, 0, 4), p(E, 0, 4), p(F, 0, 4)]);
        let bar2 = quarters(1, 0, &[p(G, 1, 4), p(A, 0, 4), p(B, 0, 4), p(C, 0, 5)]);
        assert_eq!(
            findings(super::INTERVAL, "{}", vec![bar1, bar2])
                .into_iter()
                .map(|(selector, _)| selector)
                .collect::<Vec<_>>(),
            ["m2/0"]
        );
    }

    #[test]
    fn chromatic_runs_respect_min_length() {
        use Step::*;
        let line = [p(C, 0, 4), p(D, -1, 4), p(D, 0, 4), p(E, -1, 4)];
        let run = || vec![quarters(0, 0, &line)];
        assert_eq!(findings(super::CHROMATIC, "{}", run()).len(), 2);
        let longer =
            r#"{"rules": {"spelling/chromatic-direction": {"options": {"minLength": 5}}}}"#;
        assert!(findings(super::CHROMATIC, longer, run()).is_empty());
    }

    #[test]
    fn churn_prefers_a_neighbouring_letter() {
        use Step::*;
        // G major: F#, F natural, F#, G. E# avoids the F/F# alternation.
        let line = [p(F, 1, 4), p(F, 0, 4), p(F, 1, 4), p(G, 0, 4)];
        assert_eq!(
            findings(super::CHURN, "{}", vec![quarters(0, 1, &line)]),
            [(
                "m1/1".to_owned(),
                Some("Consider writing this pitch as E#4".to_owned())
            )]
        );
        // C, C#, D in C major: Db would collide with the following D.
        let chromatic = [p(C, 0, 4), p(C, 1, 4), p(D, 0, 4)];
        assert!(findings(super::CHURN, "{}", vec![quarters(0, 0, &chromatic)]).is_empty());
    }

    fn confidences(rule: &str, config: &str, measures: Vec<Measure>) -> Vec<Confidence> {
        let config: Config = serde_json::from_str(config).unwrap();
        analyze(&score(vec![part("p", measures)]), &config)
            .unwrap()
            .findings
            .into_iter()
            .filter(|f| f.rule_id == rule)
            .filter_map(|f| f.confidence)
            .collect()
    }

    #[test]
    fn respelling_an_in_key_note_is_low_confidence() {
        use Step::*;
        // F major: C#, F, E. E# would trade an in-key F for an unusual spelling.
        let line = [p(C, 1, 5), p(F, 0, 5), p(E, 0, 5)];
        assert_eq!(
            confidences(super::INTERVAL, "{}", vec![quarters(0, -1, &line)]),
            [Confidence::Low]
        );
    }

    #[test]
    fn falling_sharps_are_high_confidence() {
        use Step::*;
        let line = [p(D, 0, 5), p(C, 1, 5), p(C, 0, 5), p(B, 0, 4)];
        assert_eq!(
            confidences(super::CHROMATIC, "{}", vec![quarters(0, 0, &line)]),
            [Confidence::High]
        );
    }

    #[test]
    fn harp_spelling_is_less_certain() {
        use Step::*;
        let line = [p(D, 0, 5), p(C, 1, 5), p(C, 0, 5), p(B, 0, 4)];
        let harp = r#"{"parts":{"p":{"instrument":"pluck.harp"}}}"#;
        assert_eq!(
            confidences(super::CHROMATIC, harp, vec![quarters(0, 0, &line)]),
            [Confidence::Medium]
        );
    }

    #[test]
    fn a_leap_after_a_chromatic_approach_is_not_chromatic_motion() {
        use Step::*;
        // F, Gb, A: the augmented second may be modal, and the rising
        // semitone into Gb says nothing about how it should leave.
        let line = [p(F, 0, 3), p(G, -1, 3), p(A, 0, 3), p(B, -1, 3)];
        assert_eq!(
            confidences(super::INTERVAL, "{}", vec![quarters(0, 0, &line)]),
            [Confidence::Medium]
        );
    }

    #[test]
    fn agreeing_rules_corroborate_each_other() {
        use Step::*;
        let bar1 = quarters(0, 0, &[p(E, 0, 4), p(F, 1, 4), p(G, 0, 4), p(G, 1, 4)]);
        let bar2 = quarters(1, 0, &[p(B, -1, 4), p(B, 0, 4), p(C, 0, 5), p(D, 0, 5)]);
        let config: Config = serde_json::from_str("{}").unwrap();
        let report = analyze(&score(vec![part("p", vec![bar1, bar2])]), &config).unwrap();
        let corroborated: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.evidence.iter().any(|e| e.contains("independently")))
            .map(|f| (f.rule_id.as_str(), f.confidence))
            .collect();
        assert_eq!(
            corroborated,
            [
                (super::CHURN, Some(Confidence::High)),
                (super::INTERVAL, Some(Confidence::High))
            ]
        );
    }

    #[test]
    fn min_confidence_filters_and_counts() {
        use Step::*;
        let line = [p(C, 1, 5), p(F, 0, 5), p(E, 0, 5)];
        let config: Config = serde_json::from_str(
            r#"{"rules": {"spelling/melodic-interval": {"minConfidence": "medium"}}}"#,
        )
        .unwrap();
        let report = analyze(
            &score(vec![part("p", vec![quarters(0, -1, &line)])]),
            &config,
        )
        .unwrap();
        assert!(report.findings.iter().all(|f| f.rule_id != super::INTERVAL));
        assert_eq!(report.below_min_confidence, 1);
    }
}
