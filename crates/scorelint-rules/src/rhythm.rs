use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::Finding;
use scorelint_core::model::{EventKind, Fact, Meter, Score, Time};

use scorelint_core::rules::validate_typed;
use scorelint_core::{Rule, RuleResult};

pub struct MidBarRule;
pub struct BeamRule;

const MID_BAR: &str = "rhythm/strong-boundary";
const BEAMS: &str = "rhythm/beam-boundary";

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

/// Beat onsets: explicit group starts, dotted beats in compound meters, or
/// every unit in simple meters.
fn beats(meter: &Meter) -> Vec<Time> {
    let unit = i64::from(meter.unit);
    if !meter.groups.is_empty() {
        let mut sum = 0_u32;
        return meter
            .groups
            .iter()
            .map(|group| {
                let start = Time::new(i64::from(sum), unit);
                sum += group;
                start
            })
            .collect();
    }
    let step = if compound(meter) { 3 } else { 1 };
    (0..meter.count)
        .step_by(step)
        .map(|n| Time::new(i64::from(n), unit))
        .collect()
}

fn compound(meter: &Meter) -> bool {
    meter.unit >= 8 && meter.count >= 6 && meter.count % 3 == 0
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
    if compound(meter) {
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

    fn default_level(&self) -> Level {
        Level::Info
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Rhythm, Fact::Meter]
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
                let Some(points) = boundaries(meter) else {
                    result.skipped.push(format!(
                        "{}: meter {}/{} needs an explicit beat grouping",
                        part.id, meter.count, meter.unit
                    ));
                    continue;
                };
                result.examined += 1;
                let on_beat = beats(meter);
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
                    let ends_on_boundary = end == meter.length() || points.contains(&end);
                    let conventional_three_beats = meter.count == 4
                        && meter.unit <= 4
                        && (meter.groups.is_empty() || meter.groups == [2, 2])
                        && end == Time::new(3, i64::from(meter.unit));
                    if opening
                        && ((event.kind == EventKind::Notes
                            && (ends_on_boundary || conventional_three_beats))
                            || (event.kind == EventKind::Rest && end == meter.length()))
                    {
                        continue;
                    }
                    let syncopation = options.allow_syncopation
                        && event.kind == EventKind::Notes
                        && on_beat.contains(&event.start)
                        && (end == meter.length() || on_beat.contains(&end));
                    if syncopation
                        || !points
                            .iter()
                            .any(|point| event.start < *point && end > *point)
                    {
                        continue;
                    }
                    let item = if event.kind == EventKind::Rest {
                        "rest"
                    } else {
                        "note value"
                    };
                    let mut finding = Finding::new(
                        MID_BAR,
                        "readability",
                        format!("This {item} crosses a strong beat boundary; consider a split"),
                        event.location.clone(),
                    );
                    finding.assumptions.push(
                        "conventional grouping; syncopation or a house style may be intentional"
                            .to_owned(),
                    );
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

    fn default_level(&self) -> Level {
        Level::Info
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Beams, Fact::Meter]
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
                    let crosses = points.iter().any(|point| {
                        beam.starts.iter().any(|start| start < point)
                            && beam.starts.iter().any(|start| start >= point)
                    });
                    if crosses {
                        let mut finding = Finding::new(
                            BEAMS,
                            "readability",
                            "An explicit beam crosses a strong beat boundary",
                            beam.location.clone(),
                        );
                        finding
                            .assumptions
                            .push("beam grouping may be an intentional override".to_owned());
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
    fn meter_groups_supply_missing_groupings() {
        let five = || bar((5, 8), &[(0, 2, true), (2, 3, true)]);
        assert!(flagged("{}", five()).is_empty());
        let groups = r#"{"rules": {"rhythm/strong-boundary": {"options": {"meterGroups": {"5/8": [3, 2]}}}}}"#;
        assert_eq!(flagged(groups, five()), ["e1"]);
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
