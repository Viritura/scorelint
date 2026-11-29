use std::collections::BTreeMap;

use roxmltree::Node;
use scorelint_core::model::{Fact, Limitation, Part, Slur, SourceLocation};

use crate::xml::{children, invalid};
use crate::Result;

#[derive(Default)]
pub(super) struct Slurs {
    open: BTreeMap<String, (SourceLocation, usize, bool)>,
    limitations: Vec<Limitation>,
}

impl Slurs {
    fn limit(&mut self, message: String, location: SourceLocation) {
        self.limitations.push(Limitation {
            fact: Fact::Slurs,
            message,
            part_id: location.part_id.clone(),
            location: Some(location),
        });
    }

    pub(super) fn read(
        &mut self,
        node: Node<'_, '_>,
        at: &SourceLocation,
        part: &mut Part,
    ) -> Result<()> {
        let markers: Vec<_> = children(node, "notations")
            .flat_map(|notations| children(notations, "slur"))
            .collect();
        for kind in ["stop", "start", "continue"] {
            for marker in &markers {
                let marker_kind = marker
                    .attribute("type")
                    .ok_or_else(|| invalid(*marker, "slur requires a type"))?;
                if !matches!(marker_kind, "start" | "stop" | "continue") {
                    return Err(invalid(
                        *marker,
                        "slur type must be start, stop, or continue",
                    ));
                }
                if marker_kind != kind {
                    continue;
                }
                let number = marker.attribute("number").unwrap_or("1").to_owned();
                if kind == "continue" {
                    if !self.open.contains_key(&number) {
                        self.limit(
                            format!("Slur continuation {number} has no matched start"),
                            at.clone(),
                        );
                    }
                } else if kind == "start" {
                    if let Some((_, count, ambiguous)) = self.open.get_mut(&number) {
                        *count += 1;
                        *ambiguous = true;
                        self.limit(
                            format!("Overlapping slurs with number {number} cannot be paired"),
                            at.clone(),
                        );
                    } else {
                        self.open.insert(number, (at.clone(), 1, false));
                    }
                } else if let Some((_, count, _)) = self.open.get_mut(&number) {
                    *count -= 1;
                    if *count == 0 {
                        let (location, _, ambiguous) =
                            self.open.remove(&number).expect("slur was just found");
                        if !ambiguous {
                            part.slurs.push(Slur {
                                location,
                                target: at.clone(),
                            });
                        }
                    }
                } else {
                    self.limit(
                        format!("Slur stop {number} has no matched start"),
                        at.clone(),
                    );
                }
            }
        }
        Ok(())
    }

    pub(super) fn finish(mut self) -> Vec<Limitation> {
        for (number, (location, _, _)) in std::mem::take(&mut self.open) {
            self.limit(format!("Slur start {number} has no matched stop"), location);
        }
        self.limitations
    }
}
