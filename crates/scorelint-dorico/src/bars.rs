//! The bar grid and key signatures of a flow, from its global stream.
//!
//! Dorico has no stored bars: time signatures start bars, which then repeat
//! at the meter's length until the next time signature or the end of the flow.

use std::collections::HashMap;

use num_traits::{ToPrimitive, Zero};
use scorelint_core::model::{Fact, Meter, SourceLocation};

use crate::dtn::Node;
use crate::streams::Placed;
use crate::value::{self, Quarters};
use crate::{DoricoError, Limits, Result};

/// Upper bound on bars per flow, guarding against corrupt positions.
const MAX_BARS: usize = 100_000;

pub(crate) struct Bar {
    pub(crate) start: Quarters,
    pub(crate) length: Quarters,
    pub(crate) meter: Option<Meter>,
}

pub(crate) struct Grid {
    pub(crate) bars: Vec<Bar>,
    /// Concert key changes in fifths, `None` for keys that are not
    /// conventional sharp or flat signatures.
    keys: Vec<(Quarters, Option<i16>)>,
    /// Bars that begin after a mid-bar key change.
    pub(crate) mid_bar_keys: bool,
}

impl Grid {
    /// Index of the bar containing `position`.
    pub(crate) fn bar_at(&self, position: Quarters) -> usize {
        self.bars
            .partition_point(|bar| bar.start <= position)
            .saturating_sub(1)
    }

    pub(crate) fn concert_key(&self, bar: usize) -> Option<i16> {
        let start = self.bars[bar].start;
        let index = self
            .keys
            .partition_point(|(position, _)| *position <= start);
        match index {
            0 => Some(0),
            _ => self.keys[index - 1].1,
        }
    }
}

/// Element definitions referenced by global events, keyed by table and ID.
fn elements<'t>(flow: Node<'t>) -> HashMap<(&'t str, &'t str), Node<'t>> {
    let mut map = HashMap::new();
    for table in flow
        .child("elementTables")
        .into_iter()
        .flat_map(Node::items)
    {
        for element in table.items() {
            if let Some(id) = element.str("elementID") {
                map.insert((element.key(), id), element);
            }
        }
    }
    map
}

fn beat_unit(name: &str) -> Option<Quarters> {
    let quarters = match name {
        "kBreve" => Quarters::from_integer(8),
        "kSemibreve" => Quarters::from_integer(4),
        "kMinim" => Quarters::from_integer(2),
        "kCrotchet" => Quarters::from_integer(1),
        "kQuaver" => Quarters::new(1, 2),
        "kSemiquaver" => Quarters::new(1, 4),
        "kDemisemiquaver" => Quarters::new(1, 8),
        _ => return None,
    };
    Some(quarters)
}

/// Parse a time signature. Additive numerators such as `3+2` and unequal beat
/// groups become explicit groups in units of the denominator.
fn meter(signature: Node<'_>) -> Option<Meter> {
    let numerator = signature.str("numerator")?;
    let unit: u32 = signature.str("denominator")?.trim().parse().ok()?;
    let parts: Vec<u32> = numerator
        .split('+')
        .map(|part| part.trim().parse().ok())
        .collect::<Option<_>>()?;
    let count: u32 = parts.iter().sum();
    if count == 0 || !unit.is_power_of_two() || unit > 128 {
        return None;
    }
    let mut groups = if parts.len() > 1 { parts } else { Vec::new() };
    let grouping = signature.get("beatGroupingAndOptions/beatGrouping");
    if let (true, Some(grouping)) = (groups.is_empty(), grouping) {
        let beat = grouping.str("beatUnit").and_then(beat_unit);
        let lengths = grouping
            .str("beatLengthsInUnits")
            .map(value::variant_ints)
            .unwrap_or_default();
        let denominator = Quarters::new(4, i64::from(unit));
        if let Some(beat) = beat {
            let converted: Option<Vec<u32>> = lengths
                .iter()
                .map(|&n| {
                    let groups = Quarters::from_integer(n) * beat / denominator;
                    groups
                        .is_integer()
                        .then(|| groups.to_integer().to_u32())
                        .flatten()
                })
                .collect();
            if let Some(converted) = converted {
                let unequal = converted.windows(2).any(|pair| pair[0] != pair[1]);
                if unequal && converted.iter().sum::<u32>() == count {
                    groups = converted;
                }
            }
        }
    }
    Some(Meter {
        count,
        unit,
        groups,
    })
}

/// A bar-division element's time signature: `Ok(None)` when it holds none,
/// and `Err(())` when it holds an aggregate or unreadable one.
fn division_meter(element: Node<'_>) -> std::result::Result<Option<Meter>, ()> {
    let Some(list) = element.get("barDivisionData/timeSignature/timeSignaturesAndDivisions") else {
        return Ok(None);
    };
    let signatures: Vec<_> = list.items().collect();
    match signatures.as_slice() {
        [] => Ok(None),
        [single] => single
            .child("timeSignature")
            .and_then(meter)
            .map(Some)
            .ok_or(()),
        _ => Err(()),
    }
}

/// Concert key in fifths from a key signature's explicit accidentals.
fn concert_fifths(element: Node<'_>) -> Option<i16> {
    let signature = element.get("tonalityDivisionData/keySignature")?;
    let names: Vec<(&str, &str)> = signature
        .child("accidentals")
        .into_iter()
        .flat_map(Node::items)
        .map(|accidental| {
            let note = accidental.get("noteNameAndAccidental")?;
            Some((note.str("noteName")?, note.str("accidentalID")?))
        })
        .collect::<Option<_>>()?;
    let (order, sign, accidental) = match names.first() {
        None => return Some(0),
        Some((_, "accidental.12et.western.sharp")) => {
            ("FCGDAEB", 1, "accidental.12et.western.sharp")
        }
        Some((_, "accidental.12et.western.flat")) => {
            ("BEADGCF", -1, "accidental.12et.western.flat")
        }
        _ => return None,
    };
    let conventional = names.len() <= 7
        && names
            .iter()
            .zip(order.chars())
            .all(|((name, id), expected)| {
                *id == accidental && name.len() == 1 && name.starts_with(expected)
            });
    conventional.then_some(sign * names.len() as i16)
}

pub(crate) struct GridInput<'a, 't> {
    pub(crate) flow: Node<'t>,
    pub(crate) global: &'a [Placed<'t>],
    pub(crate) end: Quarters,
    pub(crate) location: &'a SourceLocation,
}

pub(crate) fn read(input: &GridInput<'_, '_>, limits: &mut Limits) -> Result<Grid> {
    let elements = elements(input.flow);
    let mut divisions: Vec<(Quarters, Option<Meter>)> = Vec::new();
    let mut keys = Vec::new();
    let mut unreadable_meter = false;
    for event in input.global {
        match event.kind() {
            "BarDivisionEventDefinition" => {
                let Some(element) = event
                    .node
                    .str("barDivisionElementID")
                    .and_then(|id| elements.get(&("BarDivisionElementDefinition", id)))
                else {
                    continue;
                };
                match division_meter(*element) {
                    Ok(meter) => divisions.push((event.position, meter)),
                    Err(()) => {
                        unreadable_meter = true;
                        divisions.push((event.position, None));
                    }
                }
            }
            "TonalityDivisionEventDefinition" => {
                if let Some(element) = event
                    .node
                    .str("tonalityDivisionElementID")
                    .and_then(|id| elements.get(&("TonalityDivisionElementDefinition", id)))
                {
                    keys.push((event.position, concert_fifths(*element)));
                }
            }
            _ => {}
        }
    }
    if unreadable_meter {
        limits.add(
            Fact::Meter,
            "Aggregate or unreadable Dorico time signatures are not evaluated",
            input.location.clone(),
        );
    }
    if keys.iter().any(|(_, key)| key.is_none()) {
        limits.add(
            Fact::Key,
            "Atonal and custom Dorico key signatures are not evaluated",
            input.location.clone(),
        );
    }
    if divisions
        .first()
        .is_none_or(|(position, _)| !position.is_zero())
    {
        limits.add(
            Fact::Meter,
            "The flow has no opening time signature; bars assume 4/4",
            input.location.clone(),
        );
        divisions.insert(
            0,
            (
                Quarters::zero(),
                Some(Meter {
                    count: 4,
                    unit: 4,
                    groups: Vec::new(),
                }),
            ),
        );
    }
    let bars = bars(&divisions, input.end)?;
    let mid_bar_keys = keys
        .iter()
        .any(|(position, _)| bars.iter().all(|bar| bar.start != *position));
    Ok(Grid {
        bars,
        keys,
        mid_bar_keys,
    })
}

fn bars(divisions: &[(Quarters, Option<Meter>)], end: Quarters) -> Result<Vec<Bar>> {
    let mut bars: Vec<Bar> = Vec::new();
    let mut current: Option<Meter> = None;
    for (index, (start, meter)) in divisions.iter().enumerate() {
        // A division without a time signature is a barline that keeps the meter.
        if meter.is_some() || index == 0 {
            current = meter.clone();
        }
        let next = divisions.get(index + 1).map(|(position, _)| *position);
        let stop = next.unwrap_or(end);
        let length = current
            .as_ref()
            .map(|meter| meter.length() * 4)
            .filter(|length| *length > Quarters::zero());
        let mut position = *start;
        loop {
            if next.is_none() && position >= end && !bars.is_empty() {
                break;
            }
            let full = length.unwrap_or_else(|| (stop - position).max(Quarters::from_integer(4)));
            let bar_end = match next {
                Some(next) => (position + full).min(next),
                None => position + full,
            };
            if bar_end <= position {
                break;
            }
            bars.push(Bar {
                start: position,
                length: bar_end - position,
                meter: current.clone(),
            });
            if bars.len() > MAX_BARS {
                return Err(DoricoError::Invalid("flow has too many bars".to_owned()));
            }
            position = bar_end;
            if position >= stop {
                break;
            }
        }
    }
    Ok(bars)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meter(count: u32, unit: u32) -> Option<Meter> {
        Some(Meter {
            count,
            unit,
            groups: Vec::new(),
        })
    }

    #[test]
    fn bars_repeat_until_the_next_time_signature_and_the_flow_end() {
        let q = Quarters::from_integer;
        let divisions = [(q(0), meter(4, 4)), (q(6), meter(3, 4)), (q(9), None)];
        let bars = bars(&divisions, q(13)).unwrap();
        let shape: Vec<_> = bars
            .iter()
            .map(|bar| {
                (
                    bar.start.to_integer(),
                    bar.length.to_integer(),
                    bar.meter.as_ref().map(|m| m.count),
                )
            })
            .collect();
        // The second 4/4 bar is cut short by the 3/4 signature at beat 6.
        assert_eq!(
            shape,
            [
                (0, 4, Some(4)),
                (4, 2, Some(4)),
                (6, 3, Some(3)),
                (9, 3, Some(3)),
                (12, 3, Some(3))
            ]
        );
    }
}
