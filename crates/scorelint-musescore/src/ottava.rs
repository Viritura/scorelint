//! Ottava lines. MuseScore stores note pitches without the ottava shift and
//! applies it at playback, so sounding pitch must add it back.

use std::collections::BTreeMap;

use roxmltree::Node;
use scorelint_core::Time;

use crate::xml::{child, optional_fraction, optional_integer, optional_text};
use crate::Result;

/// Measure index and offset within the measure.
type Position = (i64, Time);

struct Range {
    start: Position,
    end: Position,
    shift: i16,
}

#[derive(Default)]
pub(crate) struct Ottavas {
    by_staff: BTreeMap<i64, Vec<Range>>,
}

fn shift(subtype: &str) -> Option<i16> {
    Some(match subtype {
        "8va" => 12,
        "8vb" => -12,
        "15ma" => 24,
        "15mb" => -24,
        "22ma" => 36,
        "22mb" => -36,
        _ => return None,
    })
}

impl Ottavas {
    /// Record a voice-level `<Spanner type="Ottava">` start. Returns false when
    /// the start cannot be interpreted.
    pub(crate) fn spanner(
        &mut self,
        node: Node<'_, '_>,
        staff: i64,
        measure: i64,
        offset: Time,
    ) -> Result<bool> {
        let Some(ottava) = child(node, "Ottava") else {
            return Ok(true);
        };
        let Some(next) = child(node, "next").and_then(|n| child(n, "location")) else {
            return Ok(false);
        };
        let subtype = optional_text(ottava, "subtype").unwrap_or_else(|| "8va".to_owned());
        let Some(shift) = shift(&subtype) else {
            return Ok(false);
        };
        let measures = optional_integer(next, "measures", -100_000, 100_000)?.unwrap_or(0);
        let fractions =
            optional_fraction(next, "fractions")?.unwrap_or_else(|| Time::from_integer(0));
        self.by_staff.entry(staff).or_default().push(Range {
            start: (measure, offset),
            end: (measure + measures, offset + fractions),
            shift,
        });
        Ok(true)
    }

    pub(crate) fn shift(&self, staff: i64, measure: i64, offset: Time) -> i16 {
        let at = (measure, offset);
        self.by_staff.get(&staff).map_or(0, |ranges| {
            ranges
                .iter()
                .filter(|range| range.start <= at && at < range.end)
                .map(|range| range.shift)
                .sum()
        })
    }
}
