//! Conventional rest grouping. A rest starting on a beat may extend to the
//! next primary boundary, such as the half bar in 4/4; a rest starting off
//! the beat stops at the next beat. Compound meters allow dotted rests;
//! simple meters use undotted rests aligned to their own value, so a half
//! rest never starts on beat 2 of 4/4 or 3/4.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::model::{single_note_value, Event, EventKind, Measure, Meter, SourceLocation, Time};

/// A duration-preserving replacement for a run of rests.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegroupRests {
    pub rests: Vec<SourceLocation>,
    pub durations: Vec<Time>,
    pub whole_measure: bool,
    /// Effective meter, including configured groups when the source has none.
    pub meter: Meter,
}

impl RegroupRests {
    /// Re-check the musical target and requested grouping before writing.
    pub fn validate<'a>(&self, measure: &'a Measure) -> Result<&'a Event, &'static str> {
        let meter = &self.meter;
        if measure.meter.as_ref().is_none_or(|current| {
            current.count != meter.count
                || current.unit != meter.unit
                || (!current.groups.is_empty() && current.groups != meter.groups)
        }) || meter.count == 0
            || meter.unit == 0
            || (!meter.groups.is_empty()
                && (meter.groups.contains(&0)
                    || meter
                        .groups
                        .iter()
                        .copied()
                        .try_fold(0_u32, u32::checked_add)
                        != Some(meter.count)))
        {
            return Err("the measure no longer has the proposed meter or grouping");
        }
        if self.durations.is_empty() || self.durations.len() >= self.rests.len() {
            return Err("the replacement must use fewer rests");
        }
        let selectors: BTreeSet<_> = self.rests.iter().map(|at| at.selector.as_str()).collect();
        let mut found = measure
            .events
            .iter()
            .filter(|event| selectors.contains(event.location.selector.as_str()))
            .collect::<Vec<_>>();
        found.sort_by_key(|event| event.start);
        let Some(first) = found.first().copied() else {
            return Err("the rests could not be located in the measure");
        };
        let start = first.start;
        let mut end = start;
        if found.len() != self.rests.len() {
            return Err("the rests could not be located in the measure");
        }
        for (event, at) in found.into_iter().zip(&self.rests) {
            if !combinable_rest(event)
                || event.staff != first.staff
                || event.voice != first.voice
                || event.start != end
                || event.location.selector != at.selector
                || at
                    .element_id
                    .as_ref()
                    .is_some_and(|id| event.id.as_ref() != Some(id))
                || at.offset.is_some_and(|offset| offset != event.start)
                || at.staff.is_some_and(|staff| staff != event.staff)
                || at.voice.as_ref().is_some_and(|voice| *voice != event.voice)
            {
                return Err("the targets are no longer adjacent ordinary rests in one voice");
            }
            end += event.duration;
        }
        if start < Time::from_integer(0) || end > meter.length() {
            return Err("the rests extend outside the measure");
        }
        if measure.events.iter().any(|event| {
            event.staff == first.staff
                && event.voice == first.voice
                && !selectors.contains(event.location.selector.as_str())
                && (self.whole_measure
                    || (event.start < end
                        && (event.start >= start || event.start + event.duration > start)))
        }) {
            return Err("other events in the voice overlap the replacement");
        }
        let valid = if self.whole_measure {
            start == Time::from_integer(0)
                && end == meter.length()
                && self.durations == [meter.length()]
        } else {
            self.durations == rests(meter, start, end - start)
                && preserves_grouping(meter, start, &self.durations)
        };
        if !valid {
            return Err("the replacement no longer fits the duration and grouping of the rests");
        }
        Ok(first)
    }

    /// Whether a rewritten event is one of the proposed rests in the
    /// expected voice and position.
    pub fn matches_piece(
        &self,
        piece: &Event,
        original: &Event,
        start: Time,
        duration: Time,
    ) -> bool {
        piece.kind == EventKind::Rest
            && piece.rhythm_known
            && !piece.grace
            && !piece.in_tuplet
            && piece.visible != Some(false)
            && piece.full_measure_rest == self.whole_measure
            && piece.staff == original.staff
            && piece.voice == original.voice
            && piece.start == start
            && piece.duration == duration
    }
}

/// Longest note value, a duplex maxima, in whole notes.
const LONGEST: i64 = 16;
/// Halvings from the duplex maxima down to the 4096th note.
const HALVINGS: u32 = 16;

fn bases() -> impl Iterator<Item = Time> {
    (0..=HALVINGS).map(|k| Time::new(LONGEST, 1 << k))
}

/// The conventional rests for `duration` of silence starting at `start`.
pub fn rests(meter: &Meter, start: Time, duration: Time) -> Vec<Time> {
    let beats = meter.beat_boundaries();
    let primary = meter.primary_boundaries();
    let dotted = meter.is_compound();
    let mut pieces = Vec::new();
    let mut position = start;
    let mut remaining = duration;
    while remaining > Time::from_integer(0) {
        let bounds = if beats.contains(&position) {
            &primary
        } else {
            &beats
        };
        let span = bounds
            .iter()
            .find(|boundary| **boundary > position)
            .map_or(remaining, |boundary| (*boundary - position).min(remaining));
        if dotted {
            dotted_rests(span, &mut pieces);
        } else {
            let region = primary
                .iter()
                .rev()
                .find(|boundary| **boundary <= position)
                .copied()
                .unwrap_or_else(|| Time::from_integer(0));
            aligned_rests(span, position - region, &mut pieces);
        }
        remaining -= span;
        position += span;
    }
    pieces
}

/// The largest values first, with up to two dots.
fn dotted_rests(span: Time, pieces: &mut Vec<Time>) {
    let mut remaining = span;
    while remaining > Time::from_integer(0) {
        let Some(base) = bases().find(|base| *base <= remaining) else {
            pieces.push(remaining);
            return;
        };
        let piece = [base * Time::new(7, 4), base * Time::new(3, 2)]
            .into_iter()
            .find(|piece| *piece <= remaining)
            .unwrap_or(base);
        pieces.push(piece);
        remaining -= piece;
    }
}

/// Undotted values, each starting on a multiple of itself measured from the
/// start of its primary division.
fn aligned_rests(span: Time, start: Time, pieces: &mut Vec<Time>) {
    let mut remaining = span;
    let mut position = start;
    while remaining > Time::from_integer(0) {
        let Some(base) = bases().find(|base| *base <= remaining && (position / *base).is_integer())
        else {
            pieces.push(remaining);
            return;
        };
        pieces.push(base);
        remaining -= base;
        position += base;
    }
}

/// A note value name such as `dotted quarter`, or the fraction of a whole
/// note when it has no conventional name.
pub fn name(value: Time) -> String {
    const NAMES: [&str; 17] = [
        "duplex maxima",
        "maxima",
        "longa",
        "breve",
        "whole",
        "half",
        "quarter",
        "eighth",
        "16th",
        "32nd",
        "64th",
        "128th",
        "256th",
        "512th",
        "1024th",
        "2048th",
        "4096th",
    ];
    let dots = [
        ("", Time::from_integer(1)),
        ("dotted ", Time::new(3, 2)),
        ("double-dotted ", Time::new(7, 4)),
    ];
    for (base, label) in bases().zip(NAMES) {
        for (prefix, factor) in dots {
            if base * factor == value {
                return format!("{prefix}{label}");
            }
        }
    }
    format!("{value} of a whole note")
}

/// Whether this event can be included in a regrouping of ordinary rests.
pub fn combinable_rest(event: &Event) -> bool {
    event.kind == EventKind::Rest
        && event.duration > Time::from_integer(0)
        && event.rhythm_known
        && !event.in_tuplet
        && !event.grace
        && !event.full_measure_rest
        && event.visible != Some(false)
        && event.notes.is_empty()
}

/// Whether each written value can stand on its own without hiding a beat.
pub fn preserves_grouping(meter: &Meter, mut start: Time, values: &[Time]) -> bool {
    values.iter().all(|&value| {
        let valid = single_note_value(value).is_some() && rests(meter, start, value) == [value];
        start += value;
        valid
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meter(count: u32, unit: u32) -> Meter {
        Meter {
            count,
            unit,
            groups: Vec::new(),
        }
    }

    fn names(meter: &Meter, start: (i64, i64), duration: (i64, i64)) -> Vec<String> {
        rests(
            meter,
            Time::new(start.0, start.1),
            Time::new(duration.0, duration.1),
        )
        .into_iter()
        .map(name)
        .collect()
    }

    #[test]
    fn rests_follow_the_half_bar_and_beats() {
        let common = meter(4, 4);
        assert_eq!(names(&common, (0, 1), (1, 2)), ["half"]);
        assert_eq!(names(&common, (1, 2), (1, 2)), ["half"]);
        assert_eq!(names(&common, (1, 4), (1, 2)), ["quarter", "quarter"]);
        assert_eq!(names(&common, (0, 1), (3, 8)), ["quarter", "eighth"]);
        assert_eq!(names(&common, (1, 8), (1, 4)), ["eighth", "eighth"]);
        assert_eq!(names(&common, (1, 16), (3, 16)), ["16th", "eighth"]);
        let three = meter(3, 4);
        assert_eq!(names(&three, (0, 1), (1, 2)), ["half"]);
        assert_eq!(names(&three, (1, 4), (1, 2)), ["quarter", "quarter"]);
    }

    #[test]
    fn compound_meters_allow_dotted_rests() {
        let six = meter(6, 8);
        assert_eq!(names(&six, (0, 1), (3, 8)), ["dotted quarter"]);
        assert_eq!(names(&six, (1, 8), (1, 4)), ["quarter"]);
        assert_eq!(names(&six, (1, 4), (1, 4)), ["eighth", "eighth"]);
        let twelve = meter(12, 8);
        assert_eq!(names(&twelve, (0, 1), (3, 4)), ["dotted half"]);
        assert_eq!(
            names(&twelve, (3, 8), (3, 4)),
            ["dotted quarter", "dotted quarter"]
        );
    }

    #[test]
    fn explicit_groups_are_primary() {
        let grouped = Meter {
            count: 4,
            unit: 4,
            groups: vec![1, 1, 1, 1],
        };
        assert_eq!(names(&grouped, (0, 1), (1, 2)), ["quarter", "quarter"]);
    }

    #[test]
    fn irregular_groups_are_primary_and_aligned_within_their_group() {
        let five = meter(5, 8);
        assert_eq!(
            names(&five, (0, 1), (5, 8)),
            ["quarter", "eighth", "quarter"]
        );
        assert_eq!(names(&five, (3, 8), (1, 4)), ["quarter"]);
        let eight = meter(8, 8);
        assert_eq!(
            names(&eight, (3, 8), (5, 8)),
            ["quarter", "eighth", "quarter"]
        );
    }
}
