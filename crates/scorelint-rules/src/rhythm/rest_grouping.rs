//! Conventional rest grouping. A rest starting on a beat may extend to the
//! next primary boundary, such as the half bar in 4/4; a rest starting off
//! the beat stops at the next beat. Compound meters allow dotted rests;
//! simple meters use undotted rests aligned to their own value, so a half
//! rest never starts on beat 2 of 4/4 or 3/4.

use scorelint_core::model::{Meter, Time};

/// Longest note value, a duplex maxima, in whole notes.
const LONGEST: i64 = 16;
/// Halvings from the duplex maxima down to the 4096th note.
const HALVINGS: u32 = 16;

fn bases() -> impl Iterator<Item = Time> {
    (0..=HALVINGS).map(|k| Time::new(LONGEST, 1 << k))
}

/// The conventional rests for `duration` of silence starting at `start`.
pub(super) fn rests(meter: &Meter, start: Time, duration: Time) -> Vec<Time> {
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
pub(super) fn name(value: Time) -> String {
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
