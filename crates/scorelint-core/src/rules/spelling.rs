use std::collections::BTreeMap;

use crate::config::{Config, Level};
use crate::diagnostic::{Finding, SemanticEdit, Suggestion};
use crate::model::{Event, EventKind, Fact, Measure, Note, Score};
use crate::pitch::{key_alter, spellings, Pitch};

use super::{Rule, RuleResult};

pub struct ChromaticRule;
pub struct ChurnRule;
pub struct AugmentedSecondRule;

const CHROMATIC: &str = "spelling/chromatic-direction";
const CHURN: &str = "spelling/accidental-churn";
const AUGMENTED: &str = "spelling/augmented-second";

fn melodic_runs(measure: &Measure) -> Vec<Vec<&Note>> {
    let mut voices: BTreeMap<&str, Vec<&Event>> = BTreeMap::new();
    for event in &measure.events {
        voices.entry(&event.voice).or_default().push(event);
    }
    let mut runs = Vec::new();
    for events in voices.values_mut() {
        events.sort_by(|a, b| a.start.cmp(&b.start));
        let mut current = Vec::new();
        let mut previous_end = None;
        for event in events.iter().copied() {
            let valid = !event.grace
                && event.kind == EventKind::Notes
                && event.notes.len() == 1
                && !event.notes[0].tied
                && event.notes[0].written.is_some();
            if (!valid || previous_end.is_some_and(|end| end != event.start)) && !current.is_empty()
            {
                runs.push(std::mem::take(&mut current));
            }
            if valid {
                current.push(&event.notes[0]);
                previous_end = Some(event.start + event.duration);
            } else {
                previous_end = None;
            }
        }
        if !current.is_empty() {
            runs.push(current);
        }
    }
    runs
}

fn context_gaps(measure: &Measure) -> bool {
    measure.events.iter().any(|event| {
        event.kind == EventKind::Notes
            && (event.notes.len() != 1
                || event
                    .notes
                    .iter()
                    .any(|note| note.tied || note.written.is_none()))
    })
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

    fn default_level(&self) -> Level {
        Level::Info
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::WrittenPitch, Fact::Key, Fact::Rhythm, Fact::Ties]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(CHROMATIC, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            for measure in &part.measures {
                let Some(fifths) = measure.written_key_fifths else {
                    result
                        .skipped
                        .push(format!("{}: written key signature is unavailable", part.id));
                    continue;
                };
                result.examined += 1;
                if context_gaps(measure) {
                    result.skipped.push(format!(
                        "{}: chords and tied notes are not analyzed as melodic lines",
                        part.id
                    ));
                }
                for run in melodic_runs(measure) {
                    let mut i = 0;
                    while i + 1 < run.len() {
                        let first = run[i].written.expect("melodic run has written pitches");
                        let second = run[i + 1].written.expect("melodic run has written pitches");
                        let direction = second.midi() - first.midi();
                        if direction.abs() != 1 {
                            i += 1;
                            continue;
                        }
                        let mut end = i + 1;
                        while end + 1 < run.len()
                            && run[end + 1].written.unwrap().midi()
                                - run[end].written.unwrap().midi()
                                == direction
                        {
                            end += 1;
                        }
                        if end - i >= 3 {
                            for n in i..=end {
                                let pitch = run[n].written.unwrap();
                                let previous = (n > i).then(|| run[n - 1].written.unwrap());
                                let next = (n < end).then(|| run[n + 1].written.unwrap());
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
                                let mut finding = Finding::new(
                                    CHROMATIC,
                                    "spelling",
                                    format!(
                                        "{pitch} may be clearer as {alternative} in this {way} chromatic passage"
                                    ),
                                    run[n].location.clone(),
                                );
                                finding.assumptions.push(
                                    "direction and key signature are hints, not proof of tonal context"
                                        .to_owned(),
                                );
                                finding.suggestion = Some(suggestion(run[n], alternative));
                                result.findings.push(finding);
                            }
                        }
                        i = end;
                    }
                }
            }
        }
        result
    }
}

impl Rule for ChurnRule {
    fn id(&self) -> &'static str {
        CHURN
    }

    fn default_level(&self) -> Level {
        Level::Info
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::WrittenPitch, Fact::Key, Fact::Rhythm, Fact::Ties]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(CHURN, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            for measure in &part.measures {
                let Some(fifths) = measure.written_key_fifths else {
                    result
                        .skipped
                        .push(format!("{}: written key signature is unavailable", part.id));
                    continue;
                };
                result.examined += 1;
                if context_gaps(measure) {
                    result.skipped.push(format!(
                        "{}: chords and tied notes are not analyzed as melodic lines",
                        part.id
                    ));
                }
                for run in melodic_runs(measure) {
                    for pair in run.windows(2) {
                        let a = pair[0].written.unwrap();
                        let b = pair[1].written.unwrap();
                        if a.step != b.step
                            || a.alter == b.alter
                            || (a.midi() - b.midi()).abs() != 1
                        {
                            continue;
                        }
                        let (note, pitch, other) = if a.alter != key_alter(a.step, fifths)
                            && b.alter == key_alter(b.step, fifths)
                        {
                            (pair[0], a, b)
                        } else if b.alter != key_alter(b.step, fifths)
                            && a.alter == key_alter(a.step, fifths)
                        {
                            (pair[1], b, a)
                        } else {
                            continue;
                        };
                        let Some(alternative) = spellings(pitch.midi())
                            .into_iter()
                            .find(|p| p.step != other.step && p.alter == key_alter(p.step, fifths))
                        else {
                            continue;
                        };
                        let mut finding = Finding::new(
                            CHURN,
                            "spelling",
                            format!(
                                "{pitch} and {other} reuse a letter with different accidentals; {alternative} fits the key signature"
                            ),
                            note.location.clone(),
                        );
                        finding.related_locations.push(
                            if std::ptr::eq(note, pair[0]) {
                                pair[1]
                            } else {
                                pair[0]
                            }
                            .location
                            .clone(),
                        );
                        finding.assumptions.push(
                            "the key signature reflects the local musical context".to_owned(),
                        );
                        finding.suggestion = Some(suggestion(note, alternative));
                        result.findings.push(finding);
                    }
                }
            }
        }
        result
    }
}

impl Rule for AugmentedSecondRule {
    fn id(&self) -> &'static str {
        AUGMENTED
    }

    fn default_level(&self) -> Level {
        Level::Info
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::WrittenPitch, Fact::Rhythm, Fact::Ties]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(AUGMENTED, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            for measure in &part.measures {
                result.examined += 1;
                if context_gaps(measure) {
                    result.skipped.push(format!(
                        "{}: chords and tied notes are not analyzed as melodic lines",
                        part.id
                    ));
                }
                for run in melodic_runs(measure) {
                    for pair in run.windows(2) {
                        let a = pair[0].written.unwrap();
                        let b = pair[1].written.unwrap();
                        let diatonic = b.diatonic_number() - a.diatonic_number();
                        let semitones = b.midi() - a.midi();
                        if diatonic.abs() != 1
                            || semitones.abs() != 3
                            || diatonic.signum() != semitones.signum()
                        {
                            continue;
                        }
                        let mut finding = Finding::new(
                            AUGMENTED,
                            "spelling",
                            format!("{a} to {b} is an augmented second; review its spelling"),
                            pair[1].location.clone(),
                        );
                        finding.related_locations.push(pair[0].location.clone());
                        finding.assumptions.push(
                            "augmented seconds can be intentional, including in harmonic minor"
                                .to_owned(),
                        );
                        result.findings.push(finding);
                    }
                }
            }
        }
        result
    }
}
