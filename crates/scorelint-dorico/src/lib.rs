//! Experimental, read-only reader for Dorico projects (`.dorico`).
//!
//! A project is a ZIP archive whose `score.dtn` entry holds the music as an
//! undocumented binary tree. Its layout and meaning were inferred, for
//! interoperability, from projects saved by Dorico 4 through 6; the reader
//! validates strictly and reports what it cannot interpret as limitations. It
//! never writes projects.

mod archive;
mod bars;
mod clefs;
mod dtn;
mod flow;
mod part;
mod players;
mod spelling;
mod streams;
mod value;

use std::collections::BTreeSet;

use scorelint_core::model::{Fact, Limitation, Score, SourceLocation};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DoricoError {
    #[error("invalid Dorico project archive: {0}")]
    Archive(String),
    #[error("invalid Dorico score data at byte {offset}: {message}")]
    Tree { offset: usize, message: String },
    #[error("unsupported Dorico score data: {0}")]
    UnsupportedFormat(String),
    #[error("unexpected Dorico score structure: {0}")]
    Invalid(String),
}

pub(crate) type Result<T> = std::result::Result<T, DoricoError>;

/// Limitations, deduplicated by fact, message, and part.
#[derive(Default)]
pub(crate) struct Limits {
    seen: BTreeSet<(String, String, Option<String>)>,
    list: Vec<Limitation>,
}

impl Limits {
    pub(crate) fn add(&mut self, fact: Fact, message: &str, location: SourceLocation) {
        let key = (
            format!("{fact:?}"),
            message.to_owned(),
            location.part_id.clone(),
        );
        if self.seen.insert(key) {
            self.list.push(Limitation {
                fact,
                message: message.to_owned(),
                part_id: location.part_id.clone(),
                location: Some(location),
            });
        }
    }
}

/// Parse a `.dorico` project archive.
pub fn parse_dorico(bytes: &[u8]) -> Result<Score> {
    let dtn = archive::score_dtn(bytes)?;
    read(&dtn, scorelint_core::model::source_sha256_bytes(bytes))
}

/// Parse a `score.dtn` entry extracted from a project.
pub fn parse_dtn(bytes: &[u8]) -> Result<Score> {
    read(bytes, scorelint_core::model::source_sha256_bytes(bytes))
}

fn read(dtn: &[u8], hash: String) -> Result<Score> {
    let tree = dtn::decode(dtn)?;
    let root = tree.root();
    let instruments = players::read(root)?;
    let flows: Vec<_> = root
        .child("flows")
        .ok_or_else(|| DoricoError::Invalid("missing flows".to_owned()))?
        .items()
        .collect();
    let mut limits = Limits::default();
    let mut parts = Vec::new();
    for (index, node) in flows.iter().enumerate() {
        let input = flow::FlowInput {
            index,
            flow: *node,
            instruments: &instruments,
            named: flows.len() > 1,
        };
        parts.extend(flow::read(&input, &mut limits)?);
    }
    if parts.is_empty() {
        return Err(DoricoError::Invalid("project contains no music".to_owned()));
    }
    Ok(Score {
        source_format: "dorico".to_owned(),
        source_sha256: Some(hash),
        parts,
        limitations: limits.list,
    })
}

#[cfg(test)]
mod tests {
    use scorelint_core::model::Time;

    use super::*;
    use crate::dtn::tests::Builder;

    fn scalars(b: &mut Builder, parent: u32, pairs: &[(&str, &str)]) {
        for (key, value) in pairs {
            b.scalar(parent, key, value);
        }
    }

    fn wrapped(b: &mut Builder, parent: u32, key: &str) -> u32 {
        let object = b.nest(parent, key, false);
        b.nest(object, "array", true)
    }

    fn note(
        b: &mut Builder,
        events: u32,
        id: &str,
        position: &str,
        duration: &str,
        pitch: &str,
        letter: &str,
    ) {
        let event = b.nest(events, "NoteEventDefinition", false);
        scalars(
            b,
            event,
            &[
                ("eventID", id),
                ("position", position),
                ("duration", duration),
                ("pitch", pitch),
            ],
        );
        let table = b.nest(event, "propertyTable", false);
        let entries = b.nest(table, "entries", true);
        let entry = b.nest(entries, "entry", false);
        b.scalar(entry, "propertyType", "kNoteSpelling");
        let context = b.nest(entry, "context", false);
        b.scalar(
            context,
            "layoutIDWithFrameChainID",
            "steamVariantList:list: {int: -1}, {int: -1}",
        );
        b.scalar(entry, "value", &format!("string: \"{letter}\""));
    }

    /// A block holding `events`, placed at zero by an instance of the same ID.
    fn block(b: &mut Builder, blocks: u32, instances: u32, id: &str) -> u32 {
        let block = b.nest(blocks, "block", false);
        b.scalar(block, "blockID", id);
        let instance = b.nest(instances, "blockInstance", false);
        scalars(
            b,
            instance,
            &[("blockInstanceID", id), ("blockID", id), ("position", "0")],
        );
        b.nest(block, "events", true)
    }

    fn instrument(
        b: &mut Builder,
        players: u32,
        id: &str,
        entity: &str,
        clef: &str,
        transposition: Option<&str>,
    ) {
        let player = b.nest(players, "scorePlayer", false);
        let list = b.nest(player, "instruments", true);
        let node = b.nest(list, "instrument", false);
        scalars(b, node, &[("instrumentID", id), ("entityID", entity)]);
        let clefs = b.nest(node, "clefs", true);
        let default = b.nest(clefs, "clef", false);
        b.scalar(default, "idForTransposingLayouts", clef);
        if let Some(interval) = transposition {
            let node = b.nest(node, "transposition", false);
            b.scalar(node, "intervalForTransposingScores", interval);
        }
    }

    fn flow_instrument(
        b: &mut Builder,
        players: u32,
        id: &str,
        stave_stream: &str,
        voice_stream: &str,
    ) {
        let player = b.nest(players, "flowPlayer", false);
        let list = b.nest(player, "flowPlayerInstruments", true);
        let entry = b.nest(list, "entry", false);
        b.scalar(entry, "instrumentID", id);
        let staves = b.nest(entry, "staveStreamInfos", true);
        let stave = b.nest(staves, "info", false);
        let stave_id = format!("S{id}");
        scalars(
            b,
            stave,
            &[
                ("ossia", "kNone"),
                ("nthStaveInInstrument", "0"),
                ("staveStreamID", stave_stream),
                ("staveID", &stave_id),
            ],
        );
        let voices = b.nest(entry, "voiceStreamInfos", true);
        let voice = b.nest(voices, "info", false);
        scalars(
            b,
            voice,
            &[
                ("defaultLogicalStaveID", &stave_id),
                ("voiceStreamID", voice_stream),
            ],
        );
    }

    /// A viola and a B-flat clarinet over two bars of 4/4 in D major.
    fn project() -> Vec<u8> {
        let mut b = Builder::new();
        let root = b.object("kScore");
        let players = wrapped(&mut b, root, "scorePlayers");
        instrument(
            &mut b,
            players,
            "1",
            "instrument.strings.viola",
            "clef.alto",
            None,
        );
        let major_second =
            r#"steamVariantList:list: {int: 2}, {string: "kIntervalMajorOrPerfect"}"#;
        instrument(
            &mut b,
            players,
            "2",
            "instrument.wind.clarinet.bflat",
            "clef.treble",
            Some(major_second),
        );

        let flows = wrapped(&mut b, root, "flows");
        let flow = b.nest(flows, "flow", false);
        b.scalar(flow, "flowID", "0");
        let minimum = b.nest(flow, "minimumNotatedLength", false);
        b.scalar(minimum, "length", "8");

        let tables = wrapped(&mut b, flow, "elementTables");
        let table = b.nest(tables, "barDivisions", true);
        let division = b.nest(table, "BarDivisionElementDefinition", false);
        b.scalar(division, "elementID", "1");
        let data = b.nest(division, "barDivisionData", false);
        let signature = b.nest(data, "timeSignature", false);
        let list = b.nest(signature, "timeSignaturesAndDivisions", true);
        let item = b.nest(list, "item", false);
        let meter = b.nest(item, "timeSignature", false);
        scalars(&mut b, meter, &[("numerator", "4"), ("denominator", "4")]);
        let table = b.nest(tables, "tonalities", true);
        let tonality = b.nest(table, "TonalityDivisionElementDefinition", false);
        b.scalar(tonality, "elementID", "2");
        let data = b.nest(tonality, "tonalityDivisionData", false);
        let key = b.nest(data, "keySignature", false);
        let accidentals = b.nest(key, "accidentals", true);
        for name in ["F", "C"] {
            let accidental = b.nest(accidentals, "accidental", false);
            let note = b.nest(accidental, "noteNameAndAccidental", false);
            scalars(
                &mut b,
                note,
                &[
                    ("noteName", name),
                    ("accidentalID", "accidental.12et.western.sharp"),
                ],
            );
        }

        let blocks = wrapped(&mut b, flow, "blocks");
        let instances = wrapped(&mut b, flow, "blockInstances");
        let global = block(&mut b, blocks, instances, "0");
        let event = b.nest(global, "BarDivisionEventDefinition", false);
        scalars(
            &mut b,
            event,
            &[
                ("eventID", "100"),
                ("position", "0"),
                ("barDivisionElementID", "1"),
            ],
        );
        let event = b.nest(global, "TonalityDivisionEventDefinition", false);
        scalars(
            &mut b,
            event,
            &[
                ("eventID", "101"),
                ("position", "0"),
                ("tonalityDivisionElementID", "2"),
            ],
        );

        let viola_stave = block(&mut b, blocks, instances, "1");
        let clef = b.nest(viola_stave, "ClefEventDefinition", false);
        scalars(&mut b, clef, &[("eventID", "20"), ("position", "4")]);
        let entities = b.nest(clef, "entityIDs", false);
        b.scalar(entities, "idForTransposingLayouts", "clef.bass");
        let viola_voice = block(&mut b, blocks, instances, "2");
        note(&mut b, viola_voice, "10", "3", "2", "60", "C");
        note(&mut b, viola_voice, "11", "5", "1", "64", "E");
        let glissando = b.nest(viola_voice, "GlissandoLineEventDefinition", false);
        scalars(
            &mut b,
            glissando,
            &[
                ("eventID", "12"),
                ("position", "3"),
                ("duration", "2"),
                (
                    "fromNoteEventAndBlockInstanceIDs",
                    "steamVariantList:list: {int: 10}, {int: 2}",
                ),
                (
                    "toNoteEventAndBlockInstanceIDs",
                    "steamVariantList:list: {int: 11}, {int: 2}",
                ),
            ],
        );
        block(&mut b, blocks, instances, "3");
        let clarinet_voice = block(&mut b, blocks, instances, "4");
        note(&mut b, clarinet_voice, "30", "0", "4", "72", "C");

        let streams = wrapped(&mut b, flow, "eventStreams");
        for (id, kind) in [
            ("0", "kGlobalTimebaseStream"),
            ("1", ""),
            ("2", ""),
            ("3", ""),
            ("4", ""),
        ] {
            let stream = b.nest(streams, "eventStream", false);
            scalars(
                &mut b,
                stream,
                &[
                    ("streamID", id),
                    ("eventStreamType", kind),
                    ("blockInstanceIDs", id),
                ],
            );
        }
        let flow_players = wrapped(&mut b, flow, "flowPlayers");
        flow_instrument(&mut b, flow_players, "1", "1", "2");
        flow_instrument(&mut b, flow_players, "2", "3", "4");
        b.encode()
    }

    #[test]
    fn reads_parts_ties_transposition_clefs_and_glissandi() {
        let score = parse_dtn(&project()).unwrap();
        let [viola, clarinet] = score.parts.as_slice() else {
            panic!("expected two parts, found {}", score.parts.len());
        };
        assert_eq!(viola.id, "F0.I1");
        assert_eq!(viola.instrument.as_ref().unwrap().sound_id, "strings.viola");
        assert_eq!(viola.measures.len(), 2);
        assert_eq!(
            viola.measures[0].meter.as_ref().map(|m| (m.count, m.unit)),
            Some((4, 4))
        );
        assert_eq!(viola.measures[0].written_key_fifths, Some(2));

        let split: Vec<_> = viola
            .measures
            .iter()
            .flat_map(|measure| &measure.events)
            .filter(|event| {
                event
                    .notes
                    .first()
                    .is_some_and(|note| note.sounding_midi == Some(60))
            })
            .map(|event| (event.start, event.duration, event.notes[0].tied))
            .collect();
        let quarter = Time::new(1, 4);
        assert_eq!(
            split,
            [
                (quarter * 3, quarter, true),
                (Time::from_integer(0), quarter, true)
            ]
        );

        let clefs: Vec<_> = viola
            .measures
            .iter()
            .flat_map(|measure| &measure.clefs)
            .map(|clef| clef.sign.as_str())
            .collect();
        assert_eq!(clefs, ["C", "F"]);
        assert_eq!(
            viola
                .glissandi
                .iter()
                .map(|g| (g.start_midi, g.end_midi))
                .collect::<Vec<_>>(),
            [(60, 64)]
        );

        assert_eq!(clarinet.measures[0].written_key_fifths, Some(4));
        let written = clarinet.measures[0].events[0].notes[0]
            .written
            .as_ref()
            .unwrap();
        assert_eq!(written.to_string(), "D5");
        assert_eq!(
            clarinet.measures[0].events[0].notes[0].sounding_midi,
            Some(72)
        );
    }
}
