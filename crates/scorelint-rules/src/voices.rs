use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::Finding;
use scorelint_core::model::{Event, EventKind, Fact, Part, Score};

use scorelint_core::rules::validate_typed;
use scorelint_core::{Rule, RuleResult};

pub struct SecondaryWithoutPrimaryRule;
pub struct StrayRestRule;

const SECONDARY: &str = "voice/secondary-without-primary";
const STRAY_REST: &str = "voice/stray-rest";
const NO_ORDER: &str = "voice order is not available from this source";

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct SecondaryOptions {
    min_measures: usize,
}

impl Default for SecondaryOptions {
    fn default() -> Self {
        Self { min_measures: 2 }
    }
}

fn sounds(event: &Event) -> bool {
    !event.grace && matches!(event.kind, EventKind::Notes | EventKind::Unpitched)
}

/// Events of one measure grouped by staff, then by voice order. Returns None
/// when the source does not order voices.
fn by_staff(events: &[Event]) -> Option<BTreeMap<u32, BTreeMap<u32, Vec<&Event>>>> {
    let mut staves: BTreeMap<u32, BTreeMap<u32, Vec<&Event>>> = BTreeMap::new();
    for event in events {
        if event.kind == EventKind::Space {
            continue;
        }
        staves
            .entry(event.staff)
            .or_default()
            .entry(event.voice_order?)
            .or_default()
            .push(event);
    }
    Some(staves)
}

fn ordered(part: &Part, result: &mut RuleResult) -> bool {
    let known = part
        .measures
        .iter()
        .flat_map(|m| &m.events)
        .all(|e| e.kind == EventKind::Space || e.voice_order.is_some());
    if !known {
        result.skipped.push(format!("{}: {NO_ORDER}", part.id));
    }
    known
}

impl Rule for SecondaryWithoutPrimaryRule {
    fn id(&self) -> &'static str {
        SECONDARY
    }

    fn default_level(&self) -> Level {
        Level::Info
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Voices]
    }

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<SecondaryOptions>(options)
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(SECONDARY, Some(&part.id), self.default_level()) == Level::Off
                || !ordered(part, &mut result)
            {
                continue;
            }
            result.examined += 1;
            let options: SecondaryOptions = config.options(SECONDARY, Some(&part.id));
            // Per staff: the first secondary event and length of the current run.
            let mut runs: BTreeMap<u32, (&Event, u32, usize)> = BTreeMap::new();
            let report = |run: Option<(&Event, u32, usize)>, result: &mut RuleResult| {
                let Some((first, voice, length)) = run else {
                    return;
                };
                if length < options.min_measures.max(1) {
                    return;
                }
                let mut finding = Finding::new(
                    SECONDARY,
                    "voices",
                    format!(
                        "Voice {voice} carries the music for {length} measures while voice 1 \
                         on this staff has no notes"
                    ),
                    first.location.clone(),
                );
                finding.assumptions.push(
                    "music is usually entered in voice 1; a secondary voice alone may be a \
                     voice-selection slip"
                        .to_owned(),
                );
                result.findings.push(finding);
            };
            for measure in &part.measures {
                let staves = by_staff(&measure.events).unwrap_or_default();
                let mut active = Vec::new();
                for (staff, voices) in &staves {
                    let primary = voices
                        .get(&1)
                        .is_some_and(|events| events.iter().any(|e| sounds(e)));
                    let secondary = voices.iter().filter(|(order, _)| **order > 1).find_map(
                        |(order, events)| events.iter().find(|e| sounds(e)).map(|e| (*e, *order)),
                    );
                    match (primary, secondary) {
                        (false, Some((event, order))) => {
                            active.push(*staff);
                            runs.entry(*staff)
                                .and_modify(|run| run.2 += 1)
                                .or_insert((event, order, 1));
                        }
                        _ => report(runs.remove(staff), &mut result),
                    }
                }
                let ended: Vec<_> = runs
                    .keys()
                    .copied()
                    .filter(|staff| !active.contains(staff))
                    .collect();
                for staff in ended {
                    report(runs.remove(&staff), &mut result);
                }
            }
            for run in std::mem::take(&mut runs).into_values() {
                report(Some(run), &mut result);
            }
        }
        result
    }
}

impl Rule for StrayRestRule {
    fn id(&self) -> &'static str {
        STRAY_REST
    }

    fn default_level(&self) -> Level {
        Level::Info
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Voices]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(STRAY_REST, Some(&part.id), self.default_level()) == Level::Off
                || !ordered(part, &mut result)
            {
                continue;
            }
            result.examined += 1;
            let mut unknown_visibility = false;
            for measure in &part.measures {
                for voices in by_staff(&measure.events).unwrap_or_default().values() {
                    for (order, events) in voices.range(2..) {
                        if events.iter().any(|e| e.kind != EventKind::Rest) {
                            continue;
                        }
                        let rests = events.iter().filter(|e| e.visible != Some(false));
                        let Some(first) = rests.clone().find(|e| e.visible == Some(true)) else {
                            unknown_visibility |= rests.count() > 0;
                            continue;
                        };
                        let mut finding = Finding::new(
                            STRAY_REST,
                            "voices",
                            format!("Voice {order} has only visible rests in this measure"),
                            first.location.clone(),
                        );
                        finding.assumptions.push(
                            "an unused secondary voice is usually deleted or hidden".to_owned(),
                        );
                        result.findings.push(finding);
                    }
                }
            }
            if unknown_visibility {
                result
                    .skipped
                    .push(format!("{}: rest visibility is not recorded", part.id));
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use crate::analyze;
    use crate::test_support::{event, measure, part, score};
    use scorelint_core::config::Config;
    use scorelint_core::model::{Event, Measure};
    use scorelint_core::pitch::{Pitch, Step};
    use scorelint_core::{CoverageStatus, Time};

    const C4: Pitch = Pitch {
        step: Step::C,
        alter: 0,
        octave: 4,
    };

    fn voiced(selector: &str, order: u32, pitched: bool, visible: Option<bool>) -> Event {
        let pitches: &[Pitch] = if pitched { &[C4] } else { &[] };
        let mut event = event(
            selector,
            &order.to_string(),
            Time::from_integer(0),
            Time::from_integer(1),
            pitches,
        );
        event.voice_order = Some(order);
        event.visible = visible;
        event
    }

    fn run(rule: &str, measures: Vec<Measure>) -> (Vec<String>, CoverageStatus) {
        let report = analyze(&score(vec![part("p", measures)]), &Config::default()).unwrap();
        let findings = report
            .findings
            .iter()
            .filter(|f| f.rule_id == rule)
            .map(|f| f.location.selector.clone())
            .collect();
        let status = report
            .coverage
            .iter()
            .find(|c| c.rule_id == rule)
            .unwrap()
            .status;
        (findings, status)
    }

    #[test]
    fn secondary_voice_alone_for_consecutive_measures() {
        let alone = |index, name: &str| {
            measure(
                index,
                vec![
                    voiced(&format!("{name}/1"), 1, false, Some(true)),
                    voiced(&format!("{name}/2"), 2, true, Some(true)),
                ],
            )
        };
        let (findings, _) = run(
            super::SECONDARY,
            vec![alone(0, "m1"), alone(1, "m2"), alone(2, "m3")],
        );
        assert_eq!(findings, ["m1/2"]);

        // A single measure, or voice 2 alongside voice 1 notes, is not reported.
        let together = measure(
            1,
            vec![
                voiced("m2/1", 1, true, Some(true)),
                voiced("m2/2", 2, true, Some(true)),
            ],
        );
        let (findings, _) = run(super::SECONDARY, vec![alone(0, "m1"), together]);
        assert!(findings.is_empty());
    }

    #[test]
    fn stray_rests_need_visible_secondary_rests() {
        let (findings, status) = run(
            super::STRAY_REST,
            vec![
                measure(
                    0,
                    vec![
                        voiced("m1/1", 1, true, Some(true)),
                        voiced("m1/2", 2, false, Some(true)),
                    ],
                ),
                measure(
                    1,
                    vec![
                        voiced("m2/1", 1, false, Some(true)),
                        voiced("m2/2", 2, false, Some(false)),
                    ],
                ),
            ],
        );
        assert_eq!(findings, ["m1/2"]);
        assert_eq!(status, CoverageStatus::Checked);
    }

    #[test]
    fn unordered_voices_are_not_checked() {
        let mut unordered = voiced("m1/2", 2, false, Some(true));
        unordered.voice_order = None;
        let (findings, status) = run(super::STRAY_REST, vec![measure(0, vec![unordered])]);
        assert!(findings.is_empty());
        assert_eq!(status, CoverageStatus::NotChecked);
    }
}
