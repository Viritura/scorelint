//! Staves with no notes, rests, or space in a measure.
//!
//! Standard engraving practice prints a whole-measure rest on every staff a
//! player reads when nothing sounds, so a blank measure is usually lost
//! content. The rule only proposes rests; `scorelint fix` applies them through
//! a format writer that first re-checks each measure.

use serde::Deserialize;
use serde_json::Value;

use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::{Confidence, Finding, MessageTemplate, SemanticEdit, Suggestion};
use scorelint_core::model::{EventKind, Fact, Measure, Part, Score, SourceLocation};
use scorelint_core::rules::validate_typed;
use scorelint_core::{Rule, RuleResult};

pub struct BlankMeasureRule;

const BLANK: &str = "voice/blank-measure";

const BLANK_MEASURE: MessageTemplate = MessageTemplate::new(
    "blankMeasure",
    "On staff {{staff}}, measure {{measure}} has no notes or rests; standard practice prints a whole-measure rest",
);
const BLANK_MEASURES: MessageTemplate = MessageTemplate::new(
    "blankMeasures",
    "On staff {{staff}}, measures {{first}} to {{last}} have no notes or rests; standard practice prints a whole-measure rest",
);
const CUE_MEASURE: MessageTemplate = MessageTemplate::new(
    "possibleCue",
    "On staff {{staff}}, measure {{measure}} has no notes or rests, directly before an entrance that follows rests; an edition may print cue notes here that the source does not contain",
);
const CUE_MEASURES: MessageTemplate = MessageTemplate::new(
    "possibleCues",
    "On staff {{staff}}, measures {{first}} to {{last}} have no notes or rests, directly before an entrance that follows rests; an edition may print cue notes here that the source does not contain",
);

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct BlankOptions {
    /// Longest blank run, between rests and an entrance, that is treated as a
    /// possible omitted cue rather than offered a fill. Zero disables it.
    cue_gap_measures: usize,
}

impl Default for BlankOptions {
    fn default() -> Self {
        Self {
            cue_gap_measures: 4,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Content {
    Blank,
    /// Rests or space only.
    Silent,
    Music,
    /// The reader could not represent the measure, such as a measure repeat.
    Unknown,
}

fn content(measure: &Measure, staff: u32, unknown: bool) -> Content {
    if unknown {
        return Content::Unknown;
    }
    let mut state = Content::Blank;
    for event in &measure.events {
        let crosses_in = event
            .notes
            .iter()
            .any(|note| note.location.staff == Some(staff));
        if event.staff != staff && !crosses_in {
            continue;
        }
        if crosses_in || matches!(event.kind, EventKind::Notes | EventKind::Unpitched) {
            return Content::Music;
        }
        state = Content::Silent;
    }
    state
}

fn unknown_measures(score: &Score, part: &Part) -> Option<Vec<bool>> {
    let mut unknown = vec![false; part.measures.len()];
    for limitation in &score.limitations {
        if !matches!(limitation.fact, Fact::Rhythm | Fact::Voices)
            || limitation.part_id.as_deref() != Some(&part.id)
        {
            continue;
        }
        let index = limitation.location.as_ref().and_then(|l| l.measure_index)?;
        if let Some(slot) = unknown.get_mut(index) {
            *slot = true;
        }
    }
    Some(unknown)
}

fn staves(part: &Part) -> u32 {
    part.measures
        .iter()
        .flat_map(|measure| {
            let events = measure.events.iter().flat_map(|event| {
                std::iter::once(event.staff)
                    .chain(event.notes.iter().filter_map(|note| note.location.staff))
            });
            let clefs = measure.clefs.iter().map(|clef| clef.staff);
            let keys = measure.key_signatures.iter().map(|key| key.staff);
            events.chain(clefs).chain(keys).collect::<Vec<_>>()
        })
        .max()
        .unwrap_or(1)
        .max(1)
}

fn measure_location(measure: &Measure, staff: u32) -> SourceLocation {
    let mut location = measure.location.clone().expect("checked by caller");
    location.staff = Some(staff);
    location
}

struct Run<'a> {
    staff: u32,
    measures: Vec<&'a Measure>,
    before: Option<Content>,
    after: Option<Content>,
    /// Another staff of the part has notes or rests during the run.
    beside_other_staff: bool,
}

fn finding(run: &Run<'_>, options: &BlankOptions) -> Finding {
    let length = run.measures.len();
    let location = measure_location(run.measures[0], run.staff);
    let possible_cue = !run.beside_other_staff
        && length <= options.cue_gap_measures
        && run.before == Some(Content::Silent)
        && run.after == Some(Content::Music);
    let staff = ("staff", run.staff.to_string());
    let (template, data) = match (run.measures.as_slice(), possible_cue) {
        ([only], cue) => (
            if cue { &CUE_MEASURE } else { &BLANK_MEASURE },
            vec![staff, ("measure", only.number.to_string())],
        ),
        ([first, .., last], cue) => (
            if cue { &CUE_MEASURES } else { &BLANK_MEASURES },
            vec![
                staff,
                ("first", first.number.to_string()),
                ("last", last.number.to_string()),
            ],
        ),
        ([], _) => unreachable!("a blank run has at least one measure"),
    };
    let mut finding = Finding::from_template(BLANK, "voices", template, data, location);
    if possible_cue {
        finding.confidence = Some(Confidence::Low);
        finding
            .evidence
            .push("- follows a rest and leads into an entrance, where cues are common".to_owned());
        finding
            .assumptions
            .push("No fill is offered: rests would hide that cue notes may be missing".to_owned());
    } else {
        finding.confidence = Some(Confidence::Medium);
        if run.beside_other_staff {
            finding
                .evidence
                .push("+ another staff of the part has notes or rests here".to_owned());
        }
        finding.suggestion = Some(Suggestion {
            description: if length == 1 {
                "Add a whole-measure rest".to_owned()
            } else {
                format!("Add whole-measure rests to {length} measures")
            },
            edit: Some(SemanticEdit::FillMeasureRests {
                staff: run.staff,
                measures: run
                    .measures
                    .iter()
                    .map(|measure| measure_location(measure, run.staff))
                    .collect(),
            }),
        });
    }
    finding.related_locations = run.measures[1..]
        .iter()
        .map(|measure| measure_location(measure, run.staff))
        .collect();
    finding
}

fn check_part(part: &Part, unknown: &[bool], options: &BlankOptions, findings: &mut Vec<Finding>) {
    let staff_count = staves(part);
    let grid: Vec<Vec<Content>> = (1..=staff_count)
        .map(|staff| {
            part.measures
                .iter()
                .zip(unknown)
                .map(|(measure, unknown)| content(measure, staff, *unknown))
                .collect()
        })
        .collect();
    for staff in 1..=staff_count {
        let row = &grid[(staff - 1) as usize];
        let mut index = 0;
        while index < row.len() {
            if row[index] != Content::Blank {
                index += 1;
                continue;
            }
            let start = index;
            while index < row.len() && row[index] == Content::Blank {
                index += 1;
            }
            let beside_other_staff = (start..index).any(|m| {
                grid.iter().enumerate().any(|(other, cells)| {
                    other + 1 != staff as usize
                        && matches!(cells[m], Content::Silent | Content::Music)
                })
            });
            let run = Run {
                staff,
                measures: part.measures[start..index].iter().collect(),
                before: start.checked_sub(1).map(|m| row[m]),
                after: row.get(index).copied(),
                beside_other_staff,
            };
            findings.push(finding(&run, options));
        }
    }
}

impl Rule for BlankMeasureRule {
    fn id(&self) -> &'static str {
        BLANK
    }

    fn description(&self) -> Option<&'static str> {
        Some("Flags measures where a staff has no notes, rests, or space.")
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[BLANK_MEASURE, BLANK_MEASURES, CUE_MEASURE, CUE_MEASURES]
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Rhythm, Fact::Voices]
    }

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<BlankOptions>(options)
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(BLANK, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            if part.shares_staff {
                result.skipped.push(format!(
                    "{}: shares a layout staff with another part, where blank measures usually mark an instrument that is not playing",
                    part.id
                ));
                continue;
            }
            if part.measures.iter().any(|m| m.location.is_none()) {
                result.skipped.push(format!(
                    "{}: measure locations are not available from this source",
                    part.id
                ));
                continue;
            }
            let Some(unknown) = unknown_measures(score, part) else {
                continue;
            };
            let options: BlankOptions = config.options(BLANK, Some(&part.id));
            result.examined += 1;
            check_part(part, &unknown, &options, &mut result.findings);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::analyze;
    use crate::test_support::{event, measure, part, score};
    use scorelint_core::config::Config;
    use scorelint_core::diagnostic::{Confidence, SemanticEdit};
    use scorelint_core::model::{Event, Fact, Limitation, Measure, Part, Score, SourceLocation};
    use scorelint_core::pitch::{Pitch, Step};
    use scorelint_core::{CoverageStatus, Finding, Report, Time};

    const C4: Pitch = Pitch {
        step: Step::C,
        alter: 0,
        octave: 4,
    };

    enum Bar {
        Blank,
        Rest,
        Note,
    }

    fn staff_event(index: usize, staff: u32, bar: &Bar) -> Option<Event> {
        let pitches: &[Pitch] = match bar {
            Bar::Blank => return None,
            Bar::Rest => &[],
            Bar::Note => &[C4],
        };
        let mut event = event(
            &format!("m{index}/s{staff}"),
            "1",
            Time::from_integer(0),
            Time::from_integer(1),
            pitches,
        );
        event.staff = staff;
        for note in &mut event.notes {
            note.location.staff = Some(staff);
        }
        event.full_measure_rest = matches!(bar, Bar::Rest);
        Some(event)
    }

    /// One measure per entry, with one bar per staff.
    fn located(id: &str, bars: &[&[Bar]]) -> Part {
        let measures: Vec<Measure> = bars
            .iter()
            .enumerate()
            .map(|(index, staves)| {
                let events = staves
                    .iter()
                    .enumerate()
                    .filter_map(|(staff, bar)| staff_event(index, staff as u32 + 1, bar))
                    .collect();
                let mut measure = measure(index, events);
                let mut location = SourceLocation::new(format!("/parts/0/measures/{index}"));
                location.measure_index = Some(index);
                measure.location = Some(location);
                measure
            })
            .collect();
        part(id, measures)
    }

    fn run(score: &Score, options: serde_json::Value) -> Report {
        let config: Config = serde_json::from_value(json!({
            "rules": { "voice/blank-measure": { "level": "info", "options": options } }
        }))
        .unwrap();
        analyze(score, &config).unwrap()
    }

    fn blanks(report: &Report) -> Vec<&Finding> {
        report
            .findings
            .iter()
            .filter(|finding| finding.rule_id == "voice/blank-measure")
            .collect()
    }

    fn fill(finding: &Finding) -> Option<(u32, Vec<&str>)> {
        match finding.suggestion.as_ref()?.edit.as_ref()? {
            SemanticEdit::FillMeasureRests { staff, measures } => Some((
                *staff,
                measures.iter().map(|m| m.selector.as_str()).collect(),
            )),
            _ => None,
        }
    }

    #[test]
    fn blank_run_between_rests_offers_one_fill_for_the_run() {
        use Bar::{Blank, Rest};
        let part = located("p", &[&[Rest], &[Blank], &[Blank], &[Rest]]);
        let report = run(&score(vec![part]), json!({}));
        let found = blanks(&report);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].location.selector, "/parts/0/measures/1");
        assert_eq!(found[0].location.staff, Some(1));
        assert_eq!(found[0].related_locations.len(), 1);
        assert_eq!(found[0].confidence, Some(Confidence::Medium));
        assert_eq!(
            fill(found[0]),
            Some((1, vec!["/parts/0/measures/1", "/parts/0/measures/2"]))
        );
    }

    #[test]
    fn short_gap_before_an_entrance_after_rests_is_reported_without_a_fill() {
        use Bar::{Blank, Note, Rest};
        let part = located("p", &[&[Rest], &[Blank], &[Note]]);
        let report = run(&score(vec![part.clone()]), json!({}));
        let found = blanks(&report);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].confidence, Some(Confidence::Low));
        assert!(found[0].suggestion.is_none());

        let report = run(&score(vec![part]), json!({ "cueGapMeasures": 0 }));
        assert!(fill(blanks(&report)[0]).is_some());
    }

    #[test]
    fn gap_longer_than_a_cue_or_without_preceding_rests_is_fillable() {
        use Bar::{Blank, Note, Rest};
        let long = located(
            "p",
            &[
                &[Rest],
                &[Blank],
                &[Blank],
                &[Blank],
                &[Blank],
                &[Blank],
                &[Note],
            ],
        );
        let after_music = located("q", &[&[Note], &[Blank], &[Note]]);
        let report = run(&score(vec![long, after_music]), json!({}));
        let found = blanks(&report);
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|finding| fill(finding).is_some()));
    }

    #[test]
    fn blank_staff_beside_the_other_hand_is_fillable_but_cross_staff_notes_are_not_blank() {
        use Bar::{Blank, Note, Rest};
        let mut piano = located("piano", &[&[Note, Rest], &[Note, Blank], &[Note, Blank]]);
        // The right hand's chord in the last measure reaches onto staff 2.
        piano.measures[2].events[0].notes[0].location.staff = Some(2);
        let report = run(&score(vec![piano]), json!({}));
        let found = blanks(&report);
        assert_eq!(found.len(), 1);
        assert_eq!(fill(found[0]), Some((2, vec!["/parts/0/measures/1"])));
        assert!(found[0].evidence[0].contains("another staff"));
    }

    #[test]
    fn shared_staves_unknown_measures_and_unlocated_measures_are_not_reported() {
        use Bar::{Blank, Rest};
        let mut shared = located("shared", &[&[Rest], &[Blank], &[Rest]]);
        shared.shares_staff = true;
        let repeat = located("repeat", &[&[Rest], &[Blank], &[Rest]]);
        let mut unlocated = located("unlocated", &[&[Rest], &[Blank], &[Rest]]);
        unlocated.measures[1].location = None;
        let mut score = score(vec![shared, repeat, unlocated]);
        let mut at = SourceLocation::new("/parts/1/measures/1/measureRepeat");
        at.measure_index = Some(1);
        score.limitations.push(Limitation {
            fact: Fact::Rhythm,
            message: "Measure repeats are not expanded for analysis".to_owned(),
            part_id: Some("repeat".to_owned()),
            location: Some(at),
        });
        let report = run(&score, json!({}));
        assert!(blanks(&report).is_empty());
        let coverage = report
            .coverage
            .iter()
            .find(|entry| entry.rule_id == "voice/blank-measure")
            .unwrap();
        assert_eq!(coverage.status, CoverageStatus::Partial);
        assert!(coverage
            .reasons
            .iter()
            .any(|reason| reason.starts_with("shared: shares a layout staff")));
        assert!(coverage
            .reasons
            .iter()
            .any(|reason| reason.starts_with("unlocated: measure locations")));
    }

    #[test]
    fn rule_is_off_unless_enabled() {
        use Bar::{Blank, Rest};
        let part = located("p", &[&[Rest], &[Blank], &[Rest]]);
        let report = analyze(&score(vec![part]), &Config::default()).unwrap();
        assert!(blanks(&report).is_empty());
    }
}
