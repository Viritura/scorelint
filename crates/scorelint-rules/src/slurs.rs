use std::collections::BTreeSet;

use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::{Confidence, Finding, Suggestion};
use scorelint_core::model::{Event, EventKind, Fact, Measure, Part, Score, SourceLocation};
use scorelint_core::{Rule, RuleResult, Time};

pub struct StringSlurTenutoRule;
const ID: &str = "strings/slur-tenuto";

fn at(event: &Event, location: &SourceLocation) -> bool {
    event.location.selector == location.selector
        || event
            .notes
            .iter()
            .any(|note| note.location.selector == location.selector)
}

fn adjacent(a: (&Measure, &Event), b: (&Measure, &Event)) -> bool {
    let end = a.1.start + a.1.duration;
    if a.0.index == b.0.index {
        end == b.1.start
    } else {
        b.0.index == a.0.index + 1
            && b.1.start == Time::from_integer(0)
            && a.0
                .meter
                .as_ref()
                .is_some_and(|meter| end == meter.length())
    }
}

fn check_part(part: &Part, assumption: &str, result: &mut RuleResult) {
    let mut events: Vec<_> = part
        .measures
        .iter()
        .flat_map(|measure| measure.events.iter().map(move |event| (measure, event)))
        .collect();
    events.sort_by_key(|(measure, event)| (measure.index, event.start));
    let mut reported = BTreeSet::new();
    for slur in &part.slurs {
        let start = events
            .iter()
            .position(|(_, event)| at(event, &slur.location));
        let end = events.iter().position(|(_, event)| at(event, &slur.target));
        let (Some(start), Some(end)) = (start, end) else {
            result
                .skipped
                .push(format!("{}: a slur endpoint is unavailable", part.id));
            continue;
        };
        let first = events[start].1;
        let last = events[end].1;
        if end <= start || first.staff != last.staff || first.voice != last.voice {
            result.skipped.push(format!(
                "{}: cross-staff, cross-voice, or reversed slurs are not checked",
                part.id
            ));
            continue;
        }
        let passage: Vec<_> = events[start..=end]
            .iter()
            .copied()
            .filter(|(_, event)| event.staff == first.staff && event.voice == first.voice)
            .collect();
        for pair in passage.windows(2) {
            let [(_, a), (_, b)] = pair else {
                unreachable!()
            };
            if a.grace || b.grace || a.notes.len() > 1 || b.notes.len() > 1 {
                result.skipped.push(format!(
                    "{}: grace notes and chords under slurs are not checked",
                    part.id
                ));
                continue;
            }
            if a.kind != EventKind::Notes || b.kind != EventKind::Notes {
                continue;
            }
            let (Some(na), Some(nb)) = (a.notes.first(), b.notes.first()) else {
                result
                    .skipped
                    .push(format!("{}: some slurred notes are unavailable", part.id));
                continue;
            };
            if na.location.staff.is_some_and(|staff| staff != a.staff)
                || nb.location.staff.is_some_and(|staff| staff != b.staff)
            {
                result.skipped.push(format!(
                    "{}: cross-staff notes under slurs are not checked",
                    part.id
                ));
                continue;
            }
            let (Some(pa), Some(pb)) = (na.written, nb.written) else {
                result.skipped.push(format!(
                    "{}: some slurred written pitches are unavailable",
                    part.id
                ));
                continue;
            };
            if pa != pb || (na.detached && nb.detached) {
                continue;
            }
            if na.tied || nb.tied {
                // Without explicit tie endpoints, a tied note may be a
                // continuation rather than a fresh attack.
                continue;
            }
            if !adjacent(pair[0], pair[1]) {
                result.skipped.push(format!(
                    "{}: repeated slurred notes are not demonstrably consecutive",
                    part.id
                ));
                continue;
            }
            if !reported.insert((a.location.selector.clone(), b.location.selector.clone())) {
                continue;
            }
            // Standard string notation: tenuto strokes under a slur show
            // separate bow impulses on repeated notes, unlike a sustained tie.
            let mut finding = Finding::new(
                ID,
                "notation",
                format!(
                    "Repeated {pa} under a string slur lacks tenuto marks and may look like a tie"
                ),
                if na.detached {
                    b.location.clone()
                } else {
                    a.location.clone()
                },
            );
            finding.related_locations = vec![
                a.location.clone(),
                b.location.clone(),
                slur.location.clone(),
                slur.target.clone(),
            ];
            finding.assumptions = vec![
                assumption.to_owned(),
                "the slur indicates separate bow impulses, not a sustained tie".to_owned(),
            ];
            finding.confidence = Some(Confidence::Medium);
            finding.suggestion = Some(Suggestion {
                description: "Add tenuto marks to the repeated notes to show separate bow impulses; use a tie instead only if one sustained note is intended.".to_owned(),
                edit: None,
            });
            result.findings.push(finding);
        }
    }
}

impl Rule for StringSlurTenutoRule {
    fn id(&self) -> &'static str {
        ID
    }

    fn default_level(&self) -> Level {
        Level::Warning
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[
            Fact::Instrument,
            Fact::WrittenPitch,
            Fact::Slurs,
            Fact::Articulations,
            Fact::Ties,
        ]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(ID, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let Some((instrument, source)) = config.instrument(part) else {
                result.skipped.push(format!(
                    "{}: no bowed-string instrument identity is available",
                    part.id
                ));
                continue;
            };
            if !matches!(
                instrument,
                "strings.violin" | "strings.viola" | "strings.cello" | "strings.contrabass"
            ) {
                continue;
            }
            let unavailable = score.limitations.iter().any(|limit| {
                limit.part_id.as_deref().is_none_or(|id| id == part.id)
                    && (limit.fact == Fact::Articulations
                        || (limit.fact == Fact::Slurs && part.slurs.is_empty()))
            });
            if unavailable {
                continue;
            }
            result.examined += 1;
            check_part(part, source, &mut result);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{event, measure, part, score};
    use scorelint_core::analyze_with_rules;
    use scorelint_core::model::{Instrument, InstrumentSource, Slur};
    use scorelint_core::pitch::{Pitch, Step};

    fn example(detached: bool, across_bar: bool) -> Score {
        let pitch = Pitch {
            step: Step::C,
            alter: 0,
            octave: 4,
        };
        let mut a = event(
            "a",
            "1",
            if across_bar {
                Time::new(3, 4)
            } else {
                Time::from_integer(0)
            },
            Time::new(1, 4),
            &[pitch],
        );
        let mut b = event(
            "b",
            "1",
            if across_bar {
                Time::from_integer(0)
            } else {
                Time::new(1, 4)
            },
            Time::new(1, 4),
            &[pitch],
        );
        a.notes[0].detached = detached;
        b.notes[0].detached = detached;
        let measures = if across_bar {
            vec![measure(0, vec![a]), measure(1, vec![b])]
        } else {
            vec![measure(0, vec![a, b])]
        };
        let mut p = part("p", measures);
        p.instrument = Some(Instrument {
            sound_id: "strings.violin".to_owned(),
            source: InstrumentSource::Explicit,
        });
        p.slurs.push(Slur {
            location: p.measures[0].events[0].location.clone(),
            target: p
                .measures
                .last()
                .unwrap()
                .events
                .last()
                .unwrap()
                .location
                .clone(),
        });
        score(vec![p])
    }

    fn findings(score: &Score, config: &Config) -> Vec<Finding> {
        analyze_with_rules(score, config, &[&StringSlurTenutoRule])
            .unwrap()
            .findings
    }

    #[test]
    fn warns_at_missing_mark_with_suggestion_and_cross_bar_support() {
        for across_bar in [false, true] {
            let mut score = example(false, across_bar);
            let duplicate = score.parts[0].slurs[0].clone();
            score.parts[0].slurs.push(duplicate);
            let result = findings(&score, &Config::default());
            assert_eq!(result.len(), 1);
            assert_eq!(result[0].location.selector, "a");
            assert!(result[0].message.contains("may look like a tie"));
            assert!(result[0]
                .suggestion
                .as_ref()
                .unwrap()
                .description
                .contains("tenuto"));
            assert!(findings(&example(true, across_bar), &Config::default()).is_empty());
        }
    }

    #[test]
    fn ignores_other_pitches_instruments_ties_and_unrelated_voices() {
        for variant in 0..4 {
            let mut score = example(false, false);
            let p = &mut score.parts[0];
            match variant {
                0 => {
                    p.measures[0].events[1].notes[0]
                        .written
                        .as_mut()
                        .unwrap()
                        .step = Step::D
                }
                1 => p.instrument.as_mut().unwrap().sound_id = "wind.reed.oboe".to_owned(),
                2 => p.measures[0].events[0].notes[0].tied = true,
                _ => p.measures[0].events[1].voice = "2".to_owned(),
            }
            assert!(findings(&score, &Config::default()).is_empty());
        }
    }

    #[test]
    fn one_missing_mark_and_part_disable() {
        let mut score = example(false, false);
        score.parts[0].measures[0].events[0].notes[0].detached = true;
        assert_eq!(
            findings(&score, &Config::default())[0].location.selector,
            "b"
        );
        let config =
            serde_json::from_str(r#"{"parts":{"p":{"rules":{"strings/slur-tenuto":"off"}}}}"#)
                .unwrap();
        assert!(findings(&score, &config).is_empty());
    }

    #[test]
    fn longer_slurs_check_repeated_neighbors_not_just_endpoints() {
        let mut score = example(false, false);
        let p = &mut score.parts[0];
        let mut c = p.measures[0].events[1].clone();
        c.start = Time::new(1, 2);
        c.location.selector = "c".to_owned();
        p.slurs[0].target = c.location.clone();
        p.measures[0].events.push(c);
        assert_eq!(findings(&score, &Config::default()).len(), 2);
        score.parts[0].measures[0].events[1].notes[0]
            .written
            .as_mut()
            .unwrap()
            .step = Step::D;
        assert!(findings(&score, &Config::default()).is_empty());
    }

    #[test]
    fn missing_facts_and_ambiguous_passages_do_not_produce_warnings() {
        for variant in 0..6 {
            let mut score = example(false, false);
            let p = &mut score.parts[0];
            match variant {
                0 => p.measures[0].events[1].notes[0].written = None,
                1 => p.measures[0].events[1].start = Time::new(1, 2),
                2 => p.measures[0].events[1].grace = true,
                3 => {
                    let note = p.measures[0].events[1].notes[0].clone();
                    p.measures[0].events[1].notes.push(note);
                }
                4 => p.measures[0].events[1].notes[0].location.staff = Some(2),
                _ => score.limitations.push(scorelint_core::model::Limitation {
                    fact: Fact::Articulations,
                    message: "Articulations unavailable".to_owned(),
                    part_id: Some("p".to_owned()),
                    location: None,
                }),
            }
            let report =
                analyze_with_rules(&score, &Config::default(), &[&StringSlurTenutoRule]).unwrap();
            assert!(report.findings.is_empty());
            assert_ne!(
                report.coverage[0].status,
                scorelint_core::CoverageStatus::Checked
            );
        }
    }
}
