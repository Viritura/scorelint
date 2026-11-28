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
    assume_mnx_sequence_order: bool,
}

impl Default for SecondaryOptions {
    fn default() -> Self {
        Self {
            min_measures: 2,
            assume_mnx_sequence_order: false,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct StrayRestOptions {
    assume_mnx_sequence_order: bool,
    duplicate_rests: bool,
}

impl Default for StrayRestOptions {
    fn default() -> Self {
        Self {
            assume_mnx_sequence_order: false,
            duplicate_rests: true,
        }
    }
}

fn sounds(event: &Event) -> bool {
    !event.grace && matches!(event.kind, EventKind::Notes | EventKind::Unpitched)
}

fn voice_order(event: &Event, assume_mnx_sequence_order: bool) -> Option<u32> {
    event.voice_order.or_else(|| {
        assume_mnx_sequence_order
            .then_some(event.sequence_order)
            .flatten()
    })
}

/// Events of one measure grouped by staff, then by voice order. Returns None
/// when the source does not order voices.
fn by_staff(
    events: &[Event],
    assume_mnx_sequence_order: bool,
) -> Option<BTreeMap<u32, BTreeMap<u32, Vec<&Event>>>> {
    let mut staves: BTreeMap<u32, BTreeMap<u32, Vec<&Event>>> = BTreeMap::new();
    for event in events {
        if event.kind == EventKind::Space {
            continue;
        }
        staves
            .entry(event.staff)
            .or_default()
            .entry(voice_order(event, assume_mnx_sequence_order)?)
            .or_default()
            .push(event);
    }
    Some(staves)
}

fn unavailable_measure(score: &Score, part: &Part, index: usize) -> bool {
    score.limitations.iter().any(|limitation| {
        limitation.fact == Fact::Voices
            && limitation.part_id.as_deref() == Some(&part.id)
            && limitation
                .location
                .as_ref()
                .is_some_and(|location| location.measure_index == Some(index))
    })
}

fn ordered(part: &Part, result: &mut RuleResult, assume_mnx_sequence_order: bool) -> bool {
    let known =
        part.measures.iter().flat_map(|m| &m.events).all(|e| {
            e.kind == EventKind::Space || voice_order(e, assume_mnx_sequence_order).is_some()
        });
    if !known {
        result.skipped.push(format!("{}: {NO_ORDER}", part.id));
    } else if assume_mnx_sequence_order {
        result.skipped.push(format!(
            "{}: MNX sequence order assumes the first present sequence per staff is voice 1; omitted or reordered voices cannot be verified",
            part.id
        ));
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
            if config.level(SECONDARY, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let options: SecondaryOptions = config.options(SECONDARY, Some(&part.id));
            let assume_order = score.source_format == "mnx" && options.assume_mnx_sequence_order;
            if !ordered(part, &mut result, assume_order) {
                continue;
            }
            result.examined += 1;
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
                if assume_order {
                    finding.assumptions.push(
                        "MNX sequences are treated as ordered voices within each staff".to_owned(),
                    );
                }
                result.findings.push(finding);
            };
            for measure in &part.measures {
                if unavailable_measure(score, part, measure.index) {
                    for run in std::mem::take(&mut runs).into_values() {
                        report(Some(run), &mut result);
                    }
                    continue;
                }
                let staves = by_staff(&measure.events, assume_order).unwrap_or_default();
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

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<StrayRestOptions>(options)
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(STRAY_REST, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let options: StrayRestOptions = config.options(STRAY_REST, Some(&part.id));
            let assume_order = score.source_format == "mnx" && options.assume_mnx_sequence_order;
            if !ordered(part, &mut result, assume_order) {
                continue;
            }
            result.examined += 1;
            let mut unknown_visibility = false;
            let mut push = |message: String, event: &Event, assumption: &str| {
                let mut finding =
                    Finding::new(STRAY_REST, "voices", message, event.location.clone());
                finding.assumptions.push(assumption.to_owned());
                if assume_order {
                    finding.assumptions.push(
                        "MNX sequences are treated as ordered voices within each staff".to_owned(),
                    );
                }
                result.findings.push(finding);
            };
            for measure in &part.measures {
                if unavailable_measure(score, part, measure.index) {
                    continue;
                }
                for voices in by_staff(&measure.events, assume_order)
                    .unwrap_or_default()
                    .values()
                {
                    let mut rest_only = Vec::new();
                    for (order, events) in voices.range(2..) {
                        if events.iter().any(|e| e.kind != EventKind::Rest) {
                            continue;
                        }
                        rest_only.push(*order);
                        let rests = events.iter().filter(|e| e.visible != Some(false));
                        let Some(first) = rests.clone().find(|e| e.visible == Some(true)) else {
                            unknown_visibility |= rests.count() > 0;
                            continue;
                        };
                        push(
                            format!("Voice {order} has only visible rests in this measure"),
                            first,
                            "an unused secondary voice is usually deleted or hidden",
                        );
                    }
                    if !options.duplicate_rests {
                        continue;
                    }
                    for (order, events) in voices.range(2..) {
                        if rest_only.contains(order) {
                            continue;
                        }
                        let mut duplicates = Vec::new();
                        for rest in events
                            .iter()
                            .filter(|e| e.kind == EventKind::Rest && !e.grace)
                            .filter(|e| e.visible != Some(false))
                        {
                            let partner = voices
                                .range(..*order)
                                .filter(|(other, _)| !rest_only.contains(other))
                                .flat_map(|(other, events)| events.iter().map(move |e| (*other, e)))
                                .find(|(_, e)| {
                                    e.kind == EventKind::Rest
                                        && !e.grace
                                        && e.visible != Some(false)
                                        && e.start == rest.start
                                        && e.duration == rest.duration
                                });
                            let Some((other, partner)) = partner else {
                                continue;
                            };
                            if rest.visible.is_none() || partner.visible.is_none() {
                                unknown_visibility = true;
                                continue;
                            }
                            duplicates.push((rest, other));
                        }
                        let Some(&(first, other)) = duplicates.first() else {
                            continue;
                        };
                        let message = if duplicates.len() == 1 {
                            format!(
                                "Voice {order} rest duplicates a voice {other} rest at the same \
                                 position"
                            )
                        } else {
                            format!(
                                "Voice {order} has {} rests duplicating rests in another voice \
                                 at the same positions",
                                duplicates.len()
                            )
                        };
                        push(
                            message,
                            first,
                            "when voices rest together, one rest is usually shown and the other \
                             hidden",
                        );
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
    fn coincident_rests_in_two_voices_are_duplicates() {
        let at = |selector: &str, order: u32, beat: i64, pitched: bool, visible| {
            let mut e = voiced(selector, order, pitched, visible);
            e.start = Time::new(beat, 4);
            e.duration = Time::new(1, 4);
            e
        };
        let bar = vec![
            at("v1/rest", 1, 0, false, Some(true)),
            at("v1/note", 1, 1, true, Some(true)),
            at("v2/rest", 2, 0, false, Some(true)),
            at("v2/note", 2, 1, true, Some(true)),
            // Coincident, but one rest is hidden.
            at("v1/rest2", 1, 2, false, Some(true)),
            at("v2/rest2", 2, 2, false, Some(false)),
            // Rests at different positions are each voice's own entry.
            at("v1/note3", 1, 3, true, Some(true)),
            at("v2/rest3", 2, 3, false, Some(true)),
        ];
        let (findings, _) = run(super::STRAY_REST, vec![measure(0, bar)]);
        assert_eq!(findings, ["v2/rest"]);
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
