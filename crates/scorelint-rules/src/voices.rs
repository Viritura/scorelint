use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::{Finding, MessageTemplate};
use scorelint_core::model::{Event, EventKind, Fact, Part, Score};

use scorelint_core::rules::validate_typed;
use scorelint_core::{Rule, RuleResult};

pub struct SecondaryWithoutPrimaryRule;
pub struct EmptyVoiceRule;
pub struct StrayRestRule;

const SECONDARY: &str = "voice/secondary-without-primary";
const EMPTY_VOICE: &str = "voice/empty-voice";
const STRAY_REST: &str = "voice/stray-rest";
const NO_ORDER: &str = "voice order is not available from this source";

const SECONDARY_ONLY: MessageTemplate = MessageTemplate::new(
    "secondaryOnly",
    "Voice {{voice}} carries the music for {{measures}} measures while voice 1 on this staff has no notes",
);
const SPACE_ONLY: MessageTemplate = MessageTemplate::new(
    "spaceOnly",
    "A voice contains only space while another voice on this staff has notes",
);
const RESTS_BESIDE_NOTES: MessageTemplate = MessageTemplate::new(
    "restsBesideNotes",
    "Voice {{voice}} has only rests while another voice on this staff has notes",
);
const UNORDERED_RESTS_BESIDE_NOTES: MessageTemplate = MessageTemplate::new(
    "unorderedRestsBesideNotes",
    "A voice with only rests accompanies notes on this staff",
);
const VISIBLE_RESTS_ONLY: MessageTemplate = MessageTemplate::new(
    "visibleRestsOnly",
    "Voice {{voice}} has only visible rests in this measure",
);
const DUPLICATE_REST: MessageTemplate = MessageTemplate::new(
    "duplicateRest",
    "Voice {{voice}} rest duplicates a voice {{other}} rest at the same position",
);
const DUPLICATE_RESTS: MessageTemplate = MessageTemplate::new(
    "duplicateRests",
    "Voice {{voice}} has {{count}} rests duplicating rests in another voice at the same positions",
);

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

/// Rest-only voices with unrecorded rest visibility that accompany notes on
/// the same staff, as each voice's first rest and its key. Voices are keyed by
/// rank when `ranked`, otherwise by source sequence position, so the check
/// does not depend on which voice is primary. Returns None when an event has
/// no key, such as a cross-staff event.
fn rest_voices_beside_notes(events: &[Event], ranked: Option<bool>) -> Option<Vec<(&Event, u32)>> {
    let mut staves: BTreeMap<u32, BTreeMap<u32, Vec<&Event>>> = BTreeMap::new();
    for event in events.iter().filter(|e| e.kind != EventKind::Space) {
        let key = match ranked {
            Some(assume_order) => voice_order(event, assume_order),
            None => event.sequence_order,
        }?;
        staves
            .entry(event.staff)
            .or_default()
            .entry(key)
            .or_default()
            .push(event);
    }
    let mut found = Vec::new();
    for voices in staves.values() {
        if !voices.values().flatten().any(|e| sounds(e)) {
            continue;
        }
        for (key, events) in voices {
            // A ranked voice 1 of rests beside a secondary voice of notes is
            // the primary voice's own rest; that pattern belongs to
            // voice/secondary-without-primary.
            if ranked.is_some() && *key == 1 {
                continue;
            }
            if events
                .iter()
                .all(|e| e.kind == EventKind::Rest && e.visible.is_none())
            {
                found.push((events[0], *key));
            }
        }
    }
    Some(found)
}

fn space_voices_beside_notes(events: &[Event]) -> Vec<&Event> {
    let mut staves: BTreeMap<u32, BTreeMap<&str, Vec<&Event>>> = BTreeMap::new();
    for event in events {
        staves
            .entry(event.staff)
            .or_default()
            .entry(&event.voice)
            .or_default()
            .push(event);
    }
    let mut found = Vec::new();
    for voices in staves.values() {
        if !voices.values().flatten().any(|event| sounds(event)) {
            continue;
        }
        for voice_events in voices.values() {
            if voice_events
                .iter()
                .all(|event| event.kind == EventKind::Space)
            {
                found.push(voice_events[0]);
            }
        }
    }
    found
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

    fn description(&self) -> Option<&'static str> {
        Some("Flags secondary voices carrying notes while the primary voice is empty for consecutive measures.")
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[SECONDARY_ONLY]
    }

    fn default_level(&self) -> Level {
        Level::Off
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
                let mut finding = Finding::from_template(
                    SECONDARY,
                    "voices",
                    &SECONDARY_ONLY,
                    [
                        ("voice", voice.to_string()),
                        ("measures", length.to_string()),
                    ],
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

    fn description(&self) -> Option<&'static str> {
        Some("Flags potentially redundant rests in secondary or rest-only voices.")
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[
            RESTS_BESIDE_NOTES,
            UNORDERED_RESTS_BESIDE_NOTES,
            VISIBLE_RESTS_ONLY,
            DUPLICATE_REST,
            DUPLICATE_RESTS,
        ]
    }

    fn default_level(&self) -> Level {
        Level::Off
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
            let is_ordered = ordered(part, &mut result, assume_order);
            let ranked = is_ordered.then_some(assume_order);
            let mut examined = is_ordered;
            let mut unkeyed = false;
            let mut unknown_visibility = false;
            let mut findings = Vec::new();
            let mut push = |template: &MessageTemplate,
                            data: Vec<(&str, String)>,
                            event: &Event,
                            assumption: &str| {
                let mut finding = Finding::from_template(
                    STRAY_REST,
                    "voices",
                    template,
                    data,
                    event.location.clone(),
                );
                finding.assumptions.push(assumption.to_owned());
                if assume_order && is_ordered {
                    finding.assumptions.push(
                        "MNX sequences are treated as ordered voices within each staff".to_owned(),
                    );
                }
                findings.push(finding);
            };
            for measure in &part.measures {
                if unavailable_measure(score, part, measure.index) {
                    continue;
                }
                // The rests may be hidden, but an extra voice on a staff still
                // calls for fixed multi-voice stem directions rather than
                // directions chosen from the notes' staff positions.
                match rest_voices_beside_notes(&measure.events, ranked) {
                    Some(found) => {
                        examined |= measure.events.iter().any(|e| e.kind != EventKind::Space);
                        for (first, key) in found {
                            let (template, data) = if ranked.is_some() {
                                (&RESTS_BESIDE_NOTES, vec![("voice", key.to_string())])
                            } else {
                                (&UNORDERED_RESTS_BESIDE_NOTES, Vec::new())
                            };
                            push(
                                template,
                                data,
                                first,
                                "rest visibility is not recorded; a rest-only voice beside notes \
                                 is often left over from editing and can fix the other voice's \
                                 stem directions",
                            );
                        }
                    }
                    None => unkeyed = true,
                }
                if !is_ordered {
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
                            &VISIBLE_RESTS_ONLY,
                            vec![("voice", order.to_string())],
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
                        let (template, data) = if duplicates.len() == 1 {
                            (
                                &DUPLICATE_REST,
                                vec![("voice", order.to_string()), ("other", other.to_string())],
                            )
                        } else {
                            (
                                &DUPLICATE_RESTS,
                                vec![
                                    ("voice", order.to_string()),
                                    ("count", duplicates.len().to_string()),
                                ],
                            )
                        };
                        push(
                            template,
                            data,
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
            if unkeyed && examined {
                result.skipped.push(format!(
                    "{}: cross-staff events prevent checking rest-only voices in some measures",
                    part.id
                ));
            }
            if examined {
                result.examined += 1;
            }
            result.findings.append(&mut findings);
        }
        result
    }
}

impl Rule for EmptyVoiceRule {
    fn id(&self) -> &'static str {
        EMPTY_VOICE
    }

    fn description(&self) -> Option<&'static str> {
        Some("Flags voices containing only space when another voice on the same staff has notes.")
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[SPACE_ONLY]
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Voices]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(EMPTY_VOICE, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            for measure in &part.measures {
                if unavailable_measure(score, part, measure.index) {
                    continue;
                }
                result.examined += 1;
                for event in space_voices_beside_notes(&measure.events) {
                    let mut finding = Finding::from_fixed_template(
                        EMPTY_VOICE,
                        "voices",
                        &SPACE_ONLY,
                        event.location.clone(),
                    );
                    finding.assumptions.push(
                        "a space-only voice beside notes is usually leftover sequence content and \
                         may affect multi-voice layout in some notation applications"
                            .to_owned(),
                    );
                    result.findings.push(finding);
                }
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
    use scorelint_core::model::{Event, EventKind, Measure};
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

    fn sequenced(selector: &str, sequence: u32, kind: EventKind, staff: u32) -> Event {
        let mut event = voiced(selector, 0, kind == EventKind::Notes, None);
        event.voice = sequence.to_string();
        event.voice_order = None;
        event.sequence_order = Some(sequence);
        event.kind = kind;
        event.staff = staff;
        event.duration = Time::from_integer(1);
        event
    }

    #[test]
    fn rest_only_sequence_beside_notes_without_voice_order() {
        use EventKind::{Notes, Rest, Space};
        let mut full_measure = sequenced("m3/2", 2, Rest, 1);
        full_measure.full_measure_rest = true;
        let mut hidden = sequenced("m6/2", 2, Rest, 1);
        hidden.visible = Some(false);
        let mut cross_staff = sequenced("m7/1", 1, Notes, 2);
        cross_staff.sequence_order = None;
        let (findings, status) = run(
            super::STRAY_REST,
            vec![
                measure(
                    0,
                    vec![
                        sequenced("m1/1", 1, Notes, 1),
                        sequenced("m1/2", 2, Rest, 1),
                    ],
                ),
                // Either sequence order: MNX does not say which voice is primary.
                measure(
                    1,
                    vec![
                        sequenced("m2/1", 1, Rest, 1),
                        sequenced("m2/2", 2, Notes, 1),
                    ],
                ),
                measure(2, vec![sequenced("m3/1", 1, Notes, 1), full_measure]),
                // Spacers, rests on another staff, and hidden rests are not reported.
                measure(
                    3,
                    vec![
                        sequenced("m4/1", 1, Notes, 1),
                        sequenced("m4/2", 2, Space, 1),
                    ],
                ),
                measure(
                    4,
                    vec![
                        sequenced("m5/1", 1, Notes, 1),
                        sequenced("m5/2", 1, Rest, 2),
                    ],
                ),
                measure(5, vec![sequenced("m6/1", 1, Notes, 1), hidden]),
                // A cross-staff event has no sequence position on its staff.
                measure(6, vec![sequenced("m7/2", 2, Rest, 1), cross_staff]),
            ],
        );
        assert_eq!(findings, ["m1/2", "m2/1", "m3/2"]);
        assert_eq!(status, CoverageStatus::Partial);
    }

    #[test]
    fn ranked_rest_voice_with_unknown_visibility() {
        let bar = |name: &str, rests_in: u32| {
            measure(
                0,
                vec![
                    voiced(&format!("{name}/1"), 1, rests_in != 1, None),
                    voiced(&format!("{name}/2"), 2, rests_in != 2, None),
                ],
            )
        };
        let (findings, _) = run(super::STRAY_REST, vec![bar("a", 2), bar("b", 1)]);
        // Voice 1 rests beside voice 2 notes are the primary voice's own rests.
        assert_eq!(findings, ["a/2"]);
    }

    #[test]
    fn space_only_voice_beside_notes_is_reported_without_voice_order() {
        use EventKind::{Notes, Rest, Space};
        let mut mixed_space_and_rest = sequenced("m2/2-space", 2, Space, 1);
        mixed_space_and_rest.voice = "2".to_owned();
        let mut rest = sequenced("m2/2-rest", 2, Rest, 1);
        rest.voice = "2".to_owned();
        let mut mixed_space_and_note = sequenced("m3/2-space", 2, Space, 1);
        mixed_space_and_note.voice = "2".to_owned();
        let mut note = sequenced("m3/2-note", 2, Notes, 1);
        note.voice = "2".to_owned();

        let (findings, status) = run(
            super::EMPTY_VOICE,
            vec![
                measure(
                    0,
                    vec![
                        sequenced("m1/1", 1, Notes, 1),
                        sequenced("m1/2", 2, Space, 1),
                    ],
                ),
                measure(
                    1,
                    vec![sequenced("m2/1", 1, Notes, 1), mixed_space_and_rest, rest],
                ),
                measure(
                    2,
                    vec![sequenced("m3/1", 1, Notes, 1), mixed_space_and_note, note],
                ),
                measure(3, vec![sequenced("m4/1", 1, Space, 1)]),
                measure(
                    4,
                    vec![
                        sequenced("m5/1", 1, Notes, 1),
                        sequenced("m5/2", 2, Space, 2),
                    ],
                ),
                measure(
                    5,
                    vec![
                        sequenced("m6/1", 1, Notes, 1),
                        sequenced("m6/2", 2, Rest, 1),
                    ],
                ),
            ],
        );
        assert_eq!(findings, ["m1/2"]);
        assert_eq!(status, CoverageStatus::Checked);
    }
}
