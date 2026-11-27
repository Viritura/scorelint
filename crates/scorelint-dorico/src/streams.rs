//! A flow's event streams. Each stream is a sequence of block instances, and
//! each block holds events positioned relative to its instance.

use std::collections::HashMap;

use crate::dtn::Node;
use crate::value::{self, Quarters};
use crate::{DoricoError, Result};

/// An event placed on its stream's timeline.
#[derive(Clone, Copy)]
pub(crate) struct Placed<'t> {
    pub(crate) node: Node<'t>,
    pub(crate) id: &'t str,
    pub(crate) instance: &'t str,
    pub(crate) position: Quarters,
    pub(crate) duration: Quarters,
}

impl<'t> Placed<'t> {
    pub(crate) fn kind(&self) -> &'t str {
        self.node.key()
    }

    pub(crate) fn end(&self) -> Quarters {
        self.position + self.duration
    }
}

pub(crate) struct Stream<'t> {
    pub(crate) kind: &'t str,
    pub(crate) events: Vec<Placed<'t>>,
}

fn rational(node: Node<'_>, key: &str) -> Result<Quarters> {
    let text = node.str(key).unwrap_or("0");
    value::rational(text).ok_or_else(|| {
        DoricoError::Invalid(format!("{} has an invalid {key} {text:?}", node.key()))
    })
}

fn required<'t>(node: Node<'t>, key: &str) -> Result<&'t str> {
    node.str(key)
        .ok_or_else(|| DoricoError::Invalid(format!("{} is missing {key}", node.key())))
}

/// All streams of a flow, keyed by `streamID`, with events sorted by position.
pub(crate) fn read<'t>(flow: Node<'t>) -> Result<HashMap<&'t str, Stream<'t>>> {
    let mut blocks = HashMap::new();
    for block in flow.child("blocks").into_iter().flat_map(Node::items) {
        blocks.insert(required(block, "blockID")?, block);
    }
    let mut instances = HashMap::new();
    for instance in flow
        .child("blockInstances")
        .into_iter()
        .flat_map(Node::items)
    {
        let id = required(instance, "blockInstanceID")?;
        let block = required(instance, "blockID")?;
        instances.insert(id, (block, rational(instance, "position")?));
    }
    let mut streams = HashMap::new();
    for stream in flow.child("eventStreams").into_iter().flat_map(Node::items) {
        let id = required(stream, "streamID")?;
        let kind = stream.str("eventStreamType").unwrap_or("");
        let mut events = Vec::new();
        let list = stream.str("blockInstanceIDs").unwrap_or("");
        for instance_id in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let &(block_id, offset) = instances.get(instance_id).ok_or_else(|| {
                DoricoError::Invalid(format!(
                    "stream {id} references missing block instance {instance_id}"
                ))
            })?;
            let block = *blocks.get(block_id).ok_or_else(|| {
                DoricoError::Invalid(format!(
                    "block instance {instance_id} references missing block {block_id}"
                ))
            })?;
            for event in block.child("events").into_iter().flat_map(Node::items) {
                events.push(Placed {
                    node: event,
                    id: event.str("eventID").unwrap_or(""),
                    instance: instance_id,
                    position: offset + rational(event, "position")?,
                    duration: rational(event, "duration")?,
                });
            }
        }
        events.sort_by_key(|event| event.position);
        streams.insert(id, Stream { kind, events });
    }
    Ok(streams)
}
