use crate::config::{Config, Level};
use crate::diagnostic::Finding;
use crate::model::{EventKind, Fact, Meter, Score, Time};

use super::{Rule, RuleResult};

pub struct MidBarRule;
pub struct BeamRule;

const MID_BAR: &str = "rhythm/strong-boundary";
const BEAMS: &str = "rhythm/beam-boundary";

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
    if meter.unit >= 8 && meter.count >= 6 && meter.count % 3 == 0 {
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

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(MID_BAR, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            for measure in &part.measures {
                let Some(meter) = &measure.meter else {
                    result
                        .skipped
                        .push(format!("{}: some measures have no known meter", part.id));
                    continue;
                };
                let Some(points) = boundaries(meter) else {
                    result.skipped.push(format!(
                        "{}: meter {}/{} needs an explicit beat grouping",
                        part.id, meter.count, meter.unit
                    ));
                    continue;
                };
                result.examined += 1;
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
                    if !points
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

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        result
            .skipped
            .push("Only explicit primary beam groups are checked".to_owned());
        for part in &score.parts {
            if config.level(BEAMS, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            for measure in &part.measures {
                let Some(points) = measure.meter.as_ref().and_then(boundaries) else {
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
