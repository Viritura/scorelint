use std::collections::BTreeMap;

use roxmltree::Node;
use scorelint_core::model::{BeamGroup, Event, Fact, Measure, SourceLocation};
use scorelint_core::Time;

use crate::xml::{children, invalid, text};
use crate::Result;

use super::State;

pub(super) struct BeamStart {
    pub(super) location: SourceLocation,
    starts: Vec<Time>,
    in_tuplet: bool,
    open_count: usize,
    ambiguous: bool,
}

pub(super) fn beam(
    node: Node<'_, '_>,
    event: &Event,
    open: &mut BTreeMap<(u32, String), BeamStart>,
    measure: &mut Measure,
    state: &mut State,
) -> Result<()> {
    for beam in children(node, "beam") {
        let number = beam.attribute("number").unwrap_or("1");
        if number != "1" {
            continue;
        }
        if event.grace {
            state.limit(
                Fact::Beams,
                "Grace-note beams are not checked",
                event.location.clone(),
            );
            continue;
        }
        let key = (event.staff, event.voice.clone());
        match text(beam)?.as_str() {
            "begin" => {
                if let Some(start) = open.get_mut(&key) {
                    start.open_count += 1;
                    start.ambiguous = true;
                    state.limit(
                        Fact::Beams,
                        "Overlapping primary beams are not checked",
                        event.location.clone(),
                    );
                } else {
                    open.insert(
                        key,
                        BeamStart {
                            location: event.location.clone(),
                            starts: vec![event.start],
                            in_tuplet: event.in_tuplet,
                            open_count: 1,
                            ambiguous: false,
                        },
                    );
                }
            }
            "continue" | "end" => {
                let kind = text(beam)?;
                if let Some(start) = open.get_mut(&key) {
                    start.starts.push(event.start);
                    start.in_tuplet |= event.in_tuplet;
                } else {
                    state.limit(
                        Fact::Beams,
                        "A beam continuation has no matching start",
                        event.location.clone(),
                    );
                    continue;
                }
                if kind == "end" {
                    let start = open.get_mut(&key).expect("beam was just found");
                    start.open_count -= 1;
                    if start.open_count != 0 {
                        continue;
                    }
                    let start = open.remove(&key).expect("beam was just found");
                    if start.ambiguous {
                        continue;
                    }
                    measure.beams.push(BeamGroup {
                        staff: key.0,
                        voice: key.1,
                        starts: start.starts,
                        in_tuplet: start.in_tuplet,
                        location: start.location,
                    });
                }
            }
            "forward hook" | "backward hook" => {}
            other => return Err(invalid(beam, format!("invalid beam value {other:?}"))),
        }
    }
    Ok(())
}
