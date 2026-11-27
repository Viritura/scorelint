//! One Dorico flow: its bar grid, each instrument's staves and voices, and
//! the glissandi that connect their notes.

use std::collections::HashMap;

use num_traits::Zero;
use scorelint_core::model::{Fact, Glissando, Part, SourceLocation};

use crate::bars::{self, GridInput};
use crate::dtn::Node;
use crate::part::{self, Built, PartInput, Stave, Voice};
use crate::players::InstrumentInfo;
use crate::streams::{self, Stream};
use crate::value::{self, Quarters};
use crate::{DoricoError, Limits, Result};

pub(crate) struct FlowInput<'a, 't> {
    pub(crate) index: usize,
    pub(crate) flow: Node<'t>,
    pub(crate) instruments: &'a HashMap<String, InstrumentInfo>,
    pub(crate) named: bool,
}

fn is_normal_stave(info: Node<'_>) -> bool {
    info.str("ossia") == Some("kNone")
        && info
            .str("divisiIndex/index")
            .is_none_or(|index| index == "-1")
        && info
            .str("extraStaveIndex/index")
            .is_none_or(|index| index == "-1")
}

fn flow_end(flow: Node<'_>, streams: &HashMap<&str, Stream<'_>>) -> Quarters {
    let minimum = flow
        .str("minimumNotatedLength/length")
        .and_then(value::rational)
        .unwrap_or_else(Quarters::zero);
    streams
        .values()
        .flat_map(|stream| stream.events.iter().map(|event| event.end()))
        .fold(minimum, Quarters::max)
}

pub(crate) fn read(input: &FlowInput<'_, '_>, limits: &mut Limits) -> Result<Vec<Part>> {
    let flow = input.flow;
    let streams = streams::read(flow)?;
    let location = SourceLocation::new(format!("/flows/{}", input.index));
    let global = streams
        .values()
        .find(|stream| stream.kind == "kGlobalTimebaseStream")
        .map(|stream| stream.events.as_slice())
        .unwrap_or_default();
    let grid = bars::read(
        &GridInput {
            flow,
            global,
            end: flow_end(flow, &streams),
            location: &location,
        },
        limits,
    )?;
    let prefer_fewer_accidentals = flow.str(
        "notationOptions/partTranspositionOptions/preferEnharmonicEquivalentWithFewerAccidentals",
    ) == Some("true");
    let flow_id = flow.str("flowID").unwrap_or("0");
    let flow_name = flow.str("flowName").unwrap_or("").trim();
    let stream = |id: Option<&str>| id.and_then(|id| streams.get(id));
    let mut built: Vec<Built> = Vec::new();
    for player in flow.child("flowPlayers").into_iter().flat_map(Node::items) {
        for entry in player
            .child("flowPlayerInstruments")
            .into_iter()
            .flat_map(Node::items)
        {
            let instrument_id = entry.str("instrumentID").ok_or_else(|| {
                DoricoError::Invalid("flow instrument without an instrumentID".to_owned())
            })?;
            let info = input.instruments.get(instrument_id).ok_or_else(|| {
                DoricoError::Invalid(format!(
                    "flow references missing instrument {instrument_id}"
                ))
            })?;
            let id = format!("F{flow_id}.I{instrument_id}");
            let mut part_location = location.clone();
            part_location.part_id = Some(id.clone());
            let mut skipped = false;
            let mut staves = Vec::new();
            let mut stave_ids = HashMap::new();
            for stave in entry
                .child("staveStreamInfos")
                .into_iter()
                .flat_map(Node::items)
            {
                let nth: Option<u32> = stave
                    .str("nthStaveInInstrument")
                    .and_then(|n| n.parse().ok());
                match (
                    is_normal_stave(stave),
                    nth,
                    stream(stave.str("staveStreamID")),
                ) {
                    (true, Some(nth), Some(stream)) => {
                        if let Some(stave_id) = stave.str("staveID") {
                            stave_ids.insert(stave_id, nth + 1);
                        }
                        staves.push(Stave {
                            staff: nth + 1,
                            stream,
                        });
                    }
                    _ => skipped = true,
                }
            }
            staves.sort_by_key(|stave| stave.staff);
            let mut voices = Vec::new();
            for voice in entry
                .child("voiceStreamInfos")
                .into_iter()
                .flat_map(Node::items)
            {
                let staff = voice
                    .str("defaultLogicalStaveID")
                    .and_then(|id| stave_ids.get(id))
                    .copied();
                let normal = voice.str("ossia").is_none_or(|ossia| ossia == "kNone");
                match (
                    normal,
                    staff,
                    voice.str("voiceStreamID"),
                    stream(voice.str("voiceStreamID")),
                ) {
                    (true, Some(staff), Some(id), Some(stream)) => {
                        voices.push(Voice { id, staff, stream })
                    }
                    _ => skipped = true,
                }
            }
            if skipped {
                limits.add(
                    Fact::SoundingPitch,
                    "Music on Dorico ossia, divisi, and extra staves is not evaluated",
                    part_location.clone(),
                );
            }
            let name = match (input.named && !flow_name.is_empty(), info.name.is_empty()) {
                (true, false) => format!("{} ({flow_name})", info.name),
                (true, true) => flow_name.to_owned(),
                (false, _) => info.name.clone(),
            };
            let part_input = PartInput {
                flow_index: input.index,
                id,
                name,
                instrument_id,
                info,
                grid: &grid,
                prefer_fewer_accidentals,
                staves,
                voices,
                stave_ids,
            };
            if let Some(part) = part::build(&part_input, built.len(), limits) {
                built.push(part);
            }
        }
    }
    Ok(connect(built, limits))
}

/// Attach each glissando to the part of the note it leaves from.
fn connect(built: Vec<Built>, limits: &mut Limits) -> Vec<Part> {
    let mut notes = HashMap::new();
    let mut pending = Vec::new();
    let mut parts = Vec::new();
    for item in built {
        notes.extend(item.notes);
        pending.extend(item.glissandi);
        parts.push(item.part);
    }
    for glissando in pending {
        match (notes.get(&glissando.from), notes.get(&glissando.to)) {
            (Some(from), Some(to)) => parts[from.part].glissandi.push(Glissando {
                start_midi: from.midi,
                end_midi: to.midi,
                location: from.location.clone(),
                target: to.location.clone(),
            }),
            _ => limits.add(
                Fact::Glissandi,
                "Some Dorico glissandi connect notes that could not be resolved",
                glissando.location,
            ),
        }
    }
    parts
}
