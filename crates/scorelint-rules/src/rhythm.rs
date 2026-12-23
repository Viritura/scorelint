use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::{Finding, MessageTemplate, SemanticEdit, Suggestion};
use scorelint_core::model::{single_note_value, Event, EventKind, Fact, Meter, Score, Time};

use scorelint_core::rules::validate_typed;
use scorelint_core::{Rule, RuleResult};

mod rest_grouping;

pub struct MidBarRule;
pub struct BeamRule;

const MID_BAR: &str = "rhythm/strong-boundary";
const BEAMS: &str = "rhythm/beam-boundary";

const REST_HIDES_BEATS: MessageTemplate = MessageTemplate::new(
    "restHidesBeats",
    "This rest hides the beat grouping; consider a split",
);
const NOTE_CROSSES_BEAT: MessageTemplate = MessageTemplate::new(
    "noteCrossesBeat",
    "This note value crosses a strong beat boundary; consider a split",
);
const BEAM_CROSSES_BEAT: MessageTemplate = MessageTemplate::new(
    "beamCrossesBeat",
    "An explicit beam crosses a strong beat boundary",
);

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct MidBarOptions {
    meter_groups: BTreeMap<String, Vec<u32>>,
    allow_syncopation: bool,
}

impl Default for MidBarOptions {
    fn default() -> Self {
        Self {
            meter_groups: BTreeMap::new(),
            allow_syncopation: true,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct BeamOptions {
    meter_groups: BTreeMap<String, Vec<u32>>,
}

/// Checks `meterGroups` after `validate_typed` has accepted the options' shape.
fn validate_groups(options: &Value) -> Result<(), String> {
    let Some(groups) = options.get("meterGroups") else {
        return Ok(());
    };
    let groups: BTreeMap<String, Vec<u32>> =
        serde_json::from_value(groups.clone()).map_err(|e| e.to_string())?;
    for (meter, beats) in &groups {
        let (count, unit) = meter
            .split_once('/')
            .and_then(|(c, u)| Some((c.parse::<u32>().ok()?, u.parse::<u32>().ok()?)))
            .ok_or_else(|| format!("meterGroups key {meter:?} is not a meter such as \"7/8\""))?;
        if unit == 0 || beats.contains(&0) || beats.iter().sum::<u32>() != count {
            return Err(format!(
                "meterGroups {meter:?} must be positive groups summing to {count}"
            ));
        }
    }
    Ok(())
}

/// The meter, with groups from `meterGroups` when the source gives none.
fn grouped(meter: &Meter, groups: &BTreeMap<String, Vec<u32>>) -> Meter {
    let mut meter = meter.clone();
    if meter.groups.is_empty() {
        if let Some(beats) = groups.get(&format!("{}/{}", meter.count, meter.unit)) {
            meter.groups.clone_from(beats);
        }
    }
    meter
}

fn valid(meter: &Meter) -> bool {
    meter.count > 0
        && meter.unit > 0
        && (meter.groups.is_empty()
            || (meter.groups.iter().sum::<u32>() == meter.count && !meter.groups.contains(&0)))
}

fn rest_finding(event: &Event, rests: &[Time]) -> Finding {
    let written = rests
        .iter()
        .map(|rest| rest_grouping::name(*rest))
        .collect::<Vec<_>>()
        .join(" + ");
    let mut finding = Finding::from_fixed_template(
        MID_BAR,
        "readability",
        &REST_HIDES_BEATS,
        event.location.clone(),
    );
    finding
        .assumptions
        .push("conventional rest grouping; a house style may differ".to_owned());
    finding.suggestion = Some(Suggestion {
        description: format!("Write {written} rests"),
        edit: split(event, rests),
    });
    finding
}

/// A proposal to split `event` into `durations`, when each one can be
/// written as a single note value.
fn split(event: &Event, durations: &[Time]) -> Option<SemanticEdit> {
    durations
        .iter()
        .all(|duration| single_note_value(*duration).is_some())
        .then(|| SemanticEdit::SplitEvent {
            location: event.location.clone(),
            durations: durations.to_vec(),
        })
}

/// The pieces of `event` between the `points` it crosses.
fn pieces(event: &Event, points: &[Time]) -> Vec<Time> {
    let end = event.start + event.duration;
    let mut position = event.start;
    let mut durations = Vec::new();
    for point in points
        .iter()
        .filter(|point| event.start < **point && **point < end)
    {
        durations.push(*point - position);
        position = *point;
    }
    durations.push(end - position);
    durations
}

fn boundaries(meter: &Meter) -> Option<Vec<Time>> {
    if meter.unit == 0 || meter.count == 0 {
        return None;
    }
    if !meter.groups.is_empty() {
        if meter.groups.iter().sum::<u32>() != meter.count || meter.groups.contains(&0) {
            return None;
        }
        let mut sum = 0_u32;
        let mut points = Vec::new();
        for group in meter.groups.iter().take(meter.groups.len() - 1) {
            sum += group;
            points.push(Time::new(i64::from(sum), i64::from(meter.unit)));
        }
        return Some(points);
    }
    if meter.is_compound() {
        return Some(
            (3..meter.count)
                .step_by(3)
                .map(|n| Time::new(i64::from(n), i64::from(meter.unit)))
                .collect(),
        );
    }
    if meter.count % 2 == 0 && meter.unit <= 4 {
        return Some(vec![Time::new(
            i64::from(meter.count / 2),
            i64::from(meter.unit),
        )]);
    }
    if meter.count <= 3 {
        return Some(Vec::new());
    }
    None
}

impl Rule for MidBarRule {
    fn id(&self) -> &'static str {
        MID_BAR
    }

    fn description(&self) -> Option<&'static str> {
        Some("Flags notes and rests that obscure a strong beat boundary.")
    }

    fn fixable(&self) -> bool {
        true
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Rhythm, Fact::Meter]
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[REST_HIDES_BEATS, NOTE_CROSSES_BEAT]
    }

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<MidBarOptions>(options)?;
        validate_groups(options)
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(MID_BAR, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let options: MidBarOptions = config.options(MID_BAR, Some(&part.id));
            for measure in &part.measures {
                let Some(meter) = &measure.meter else {
                    result
                        .skipped
                        .push(format!("{}: some measures have no known meter", part.id));
                    continue;
                };
                let meter = &grouped(meter, &options.meter_groups);
                if !valid(meter) {
                    result.skipped.push(format!(
                        "{}: meter {}/{} has an unusable beat grouping",
                        part.id, meter.count, meter.unit
                    ));
                    continue;
                }
                result.examined += 1;
                let primary = meter.primary_boundaries();
                let points = &primary[1..primary.len() - 1];
                let on_beat = meter.beats();
                for event in &measure.events {
                    if !event.rhythm_known {
                        result.skipped.push(format!(
                            "{}: some written note values cannot be checked",
                            part.id
                        ));
                        continue;
                    }
                    if event.in_tuplet {
                        result.skipped.push(format!(
                            "{}: rhythmic grouping inside tuplets is not checked",
                            part.id
                        ));
                        continue;
                    }
                    if event.grace
                        || event.full_measure_rest
                        || !matches!(event.kind, EventKind::Notes | EventKind::Rest)
                    {
                        continue;
                    }
                    let end = event.start + event.duration;
                    let opening = event.start == Time::from_integer(0);
                    if event.kind == EventKind::Rest {
                        if opening && end == meter.length() {
                            continue;
                        }
                        let rests = rest_grouping::rests(meter, event.start, event.duration);
                        if rests.len() > 1 {
                            result.findings.push(rest_finding(event, &rests));
                        }
                        continue;
                    }
                    let ends_on_boundary = end == meter.length() || points.contains(&end);
                    let conventional_three_beats = meter.count == 4
                        && meter.unit <= 4
                        && (meter.groups.is_empty() || meter.groups == [2, 2])
                        && end == Time::new(3, i64::from(meter.unit));
                    if opening && (ends_on_boundary || conventional_three_beats) {
                        continue;
                    }
                    let syncopation = options.allow_syncopation
                        && on_beat.contains(&event.start)
                        && (end == meter.length() || on_beat.contains(&end));
                    if syncopation
                        || !points
                            .iter()
                            .any(|point| event.start < *point && end > *point)
                    {
                        continue;
                    }
                    let mut finding = Finding::from_fixed_template(
                        MID_BAR,
                        "readability",
                        &NOTE_CROSSES_BEAT,
                        event.location.clone(),
                    );
                    finding.assumptions.push(
                        "conventional grouping; syncopation or a house style may be intentional"
                            .to_owned(),
                    );
                    let durations = pieces(event, points);
                    if let Some(edit) = split(event, &durations) {
                        let written = durations
                            .iter()
                            .map(|duration| rest_grouping::name(*duration))
                            .collect::<Vec<_>>()
                            .join(" + ");
                        finding.suggestion = Some(Suggestion {
                            description: format!("Write tied {written} notes"),
                            edit: Some(edit),
                        });
                    }
                    result.findings.push(finding);
                }
            }
        }
        result
    }
}

impl Rule for BeamRule {
    fn id(&self) -> &'static str {
        BEAMS
    }

    fn description(&self) -> Option<&'static str> {
        Some("Flags explicitly notated beams that cross a strong beat boundary.")
    }

    fn fixable(&self) -> bool {
        true
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Beams, Fact::Meter]
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[BEAM_CROSSES_BEAT]
    }

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<BeamOptions>(options)?;
        validate_groups(options)
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        result
            .skipped
            .push("Only explicit primary beam groups are checked".to_owned());
        for part in &score.parts {
            if config.level(BEAMS, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let options: BeamOptions = config.options(BEAMS, Some(&part.id));
            for measure in &part.measures {
                let Some(points) = measure
                    .meter
                    .as_ref()
                    .and_then(|meter| boundaries(&grouped(meter, &options.meter_groups)))
                else {
                    result.skipped.push(format!(
                        "{}: some beam groups have no known metric grouping",
                        part.id
                    ));
                    continue;
                };
                result.examined += 1;
                for beam in &measure.beams {
                    if beam.in_tuplet {
                        result.skipped.push(format!(
                            "{}: beams containing tuplets are not checked",
                            part.id
                        ));
                        continue;
                    }
                    let crossed: Vec<Time> = points
                        .iter()
                        .filter(|point| {
                            beam.starts.iter().any(|start| start < point)
                                && beam.starts.iter().any(|start| start >= point)
                        })
                        .copied()
                        .collect();
                    if !crossed.is_empty() {
                        let mut finding = Finding::from_fixed_template(
                            BEAMS,
                            "readability",
                            &BEAM_CROSSES_BEAT,
                            beam.location.clone(),
                        );
                        finding
                            .assumptions
                            .push("beam grouping may be an intentional override".to_owned());
                        finding.suggestion = Some(Suggestion {
                            description: "Split the beam at the beat boundary".to_owned(),
                            edit: Some(SemanticEdit::SplitBeam {
                                location: beam.location.clone(),
                                at: crossed,
                            }),
                        });
                        result.findings.push(finding);
                    }
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze;
    use crate::test_support::{event, measure, part, score};
    use scorelint_core::model::Measure;
    use scorelint_core::pitch::{Pitch, Step};

    const C4: Pitch = Pitch {
        step: Step::C,
        alter: 0,
        octave: 4,
    };

    /// One measure from `(start, duration, is_note)` triples in eighths.
    fn bar(meter: (u32, u32), events: &[(i64, i64, bool)]) -> Measure {
        let events = events
            .iter()
            .enumerate()
            .map(|(n, &(start, length, note))| {
                let pitches: &[Pitch] = if note { &[C4] } else { &[] };
                event(
                    &format!("e{n}"),
                    "1",
                    Time::new(start, 8),
                    Time::new(length, 8),
                    pitches,
                )
            })
            .collect();
        let mut measure = measure(0, events);
        measure.meter = Some(Meter {
            count: meter.0,
            unit: meter.1,
            groups: Vec::new(),
        });
        measure
    }

    fn flagged(config: &str, measure: Measure) -> Vec<String> {
        let config: Config = serde_json::from_str(config).unwrap();
        analyze(&score(vec![part("p", vec![measure])]), &config)
            .unwrap()
            .findings
            .into_iter()
            .filter(|f| f.rule_id == MID_BAR)
            .map(|f| f.location.selector)
            .collect()
    }

    #[test]
    fn syncopation_on_beats_is_allowed_by_default() {
        let quarter_half_quarter = || bar((4, 4), &[(0, 2, true), (2, 4, true), (6, 2, true)]);
        assert!(flagged("{}", quarter_half_quarter()).is_empty());
        let strict =
            r#"{"rules": {"rhythm/strong-boundary": {"options": {"allowSyncopation": false}}}}"#;
        assert_eq!(flagged(strict, quarter_half_quarter()), ["e1"]);
        // Rests are never exempt: a half rest on beat 2.
        let rest = bar((4, 4), &[(0, 2, true), (2, 4, false), (6, 2, true)]);
        assert_eq!(flagged("{}", rest), ["e1"]);
        // A half note on the second eighth of 6/8 does not start on a beat.
        let compound = bar((6, 8), &[(0, 1, true), (1, 4, true), (5, 1, true)]);
        assert_eq!(flagged("{}", compound), ["e1"]);
    }

    #[test]
    fn half_values_follow_the_metric_model() {
        // 3/4: a half note on beat 2 is fine; a half rest there is split.
        let note = bar((3, 4), &[(0, 2, true), (2, 4, true)]);
        assert!(flagged("{}", note).is_empty());
        let rest = bar((3, 4), &[(0, 2, true), (2, 4, false)]);
        assert_eq!(flagged("{}", rest), ["e1"]);
        // 4/4: half rests on beats 1 and 3 are conventional.
        let rests = bar((4, 4), &[(0, 4, false), (4, 4, false)]);
        assert!(flagged("{}", rests).is_empty());
        // A dotted quarter rest in simple time is written as quarter + eighth.
        let config: Config = serde_json::from_str("{}").unwrap();
        let dotted = bar((4, 4), &[(0, 3, false), (3, 1, true), (4, 4, true)]);
        let findings = analyze(&score(vec![part("p", vec![dotted])]), &config)
            .unwrap()
            .findings;
        let suggestion = findings[0].suggestion.as_ref().unwrap();
        assert_eq!(suggestion.description, "Write quarter + eighth rests");
    }

    #[test]
    fn meter_groups_supply_missing_groupings() {
        let five = || bar((5, 8), &[(0, 2, true), (2, 3, true)]);
        // The default 3+2 grouping is primary, so a note across 3/8 is split.
        assert_eq!(flagged("{}", five()), ["e1"]);
        let groups = r#"{"rules": {"rhythm/strong-boundary": {"options": {"meterGroups": {"5/8": [2, 3]}}}}}"#;
        assert!(flagged(groups, five()).is_empty());
        let bad = r#"{"rules": {"rhythm/strong-boundary": {"options": {"meterGroups": {"5/8": [3, 3]}}}}}"#;
        let config: Config = serde_json::from_str(bad).unwrap();
        assert!(analyze(&score(vec![part("p", vec![five()])]), &config).is_err());
    }

    #[test]
    fn boundaries_follow_compound_and_explicit_groups() {
        assert_eq!(
            boundaries(&Meter {
                count: 6,
                unit: 8,
                groups: vec![],
            }),
            Some(vec![Time::new(3, 8)])
        );
        assert_eq!(
            boundaries(&Meter {
                count: 5,
                unit: 8,
                groups: vec![3, 2],
            }),
            Some(vec![Time::new(3, 8)])
        );
        assert_eq!(
            boundaries(&Meter {
                count: 5,
                unit: 8,
                groups: vec![],
            }),
            None
        );
    }
}
