use std::collections::BTreeMap;

use scorelint_core::model::{Event, Fact, Part, Slur, SourceLocation};
use serde_json::Value;

use crate::sequence::Pending;
use crate::value::{array, optional_string, required, string};
use crate::Result;

pub struct PendingSlur {
    location: SourceLocation,
    target: String,
    end_note: Option<String>,
    grace: bool,
}

pub fn read(
    event: &Value,
    location: &SourceLocation,
    grace: bool,
    pending: &mut Pending,
) -> Result<()> {
    let Some(slurs) = event.get("slurs") else {
        return Ok(());
    };
    let path = format!("{}/slurs", location.selector);
    for (index, slur) in array(slurs, &path)?.iter().enumerate() {
        let path = format!("{path}/{index}");
        let mut at = location.clone();
        at.selector = path.clone();
        at.element_id = optional_string(slur, "id", &path)?.map(str::to_owned);
        pending.slurs.push(PendingSlur {
            location: at,
            target: string(required(slur, "target", &path)?, &format!("{path}/target"))?.to_owned(),
            end_note: optional_string(slur, "endNote", &path)?.map(str::to_owned),
            grace,
        });
    }
    Ok(())
}

impl PendingSlur {
    pub fn selector(&self) -> &str {
        &self.location.selector
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    /// The notes of `target`, the event with this slur's target ID, that the
    /// slur ends on.
    pub fn end_notes(&self, target: &Event) -> Vec<SourceLocation> {
        target
            .notes
            .iter()
            .filter(|note| self.end_note.is_none() || note.id == self.end_note)
            .map(|note| note.location.clone())
            .collect()
    }
}

pub fn resolve(part: &mut Part, pending: &mut Pending) {
    let events: BTreeMap<_, _> = part
        .measures
        .iter()
        .flat_map(|measure| &measure.events)
        .filter_map(|event| Some((event.id.as_deref()?, event)))
        .collect();
    for slur in std::mem::take(&mut pending.slurs) {
        let Some(target) = events.get(slur.target.as_str()) else {
            pending.limit(
                Fact::Slurs,
                format!("Slur target {:?} was not found", slur.target),
                slur.location,
            );
            continue;
        };
        let notes = slur.end_notes(target);
        if notes.is_empty() {
            pending.limit(
                Fact::Slurs,
                "A slur has no resolvable target note in its target event",
                slur.location,
            );
            continue;
        }
        part.slurs.as_mut().expect("MNX supplies slurs").push(Slur {
            location: slur.location,
            end_notes: notes,
            grace_to_principal: slur.grace && !target.grace,
        });
    }
}
