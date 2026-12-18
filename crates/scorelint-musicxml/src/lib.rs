//! Read partwise MusicXML into Scorelint's format-independent model.

mod container;
pub mod fix;
mod part;
mod xml;

pub use container::parse_mxl;

use std::collections::{BTreeMap, BTreeSet};

use roxmltree::{Document, ParsingOptions};
use scorelint_core::instrument::infer_instrument;
use scorelint_core::model::{Instrument, InstrumentSource, Score};
use thiserror::Error;

use xml::{child, children, invalid, optional_label};

#[derive(Debug, Error)]
pub enum MusicXmlError {
    #[error("invalid MusicXML: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("invalid or unsupported MusicXML at {line}:{column}: {message}")]
    Invalid {
        line: usize,
        column: usize,
        message: String,
    },
    #[error("invalid compressed MusicXML: {0}")]
    Archive(String),
    #[error("cannot apply fixes: {0}")]
    Fix(String),
}

type Result<T> = std::result::Result<T, MusicXmlError>;

#[derive(Default)]
struct PartInfo {
    name: Option<String>,
    instrument: Option<Instrument>,
    multiple_instruments: bool,
}

fn part_info(root: roxmltree::Node<'_, '_>) -> Result<BTreeMap<String, PartInfo>> {
    let list = xml::required(root, "part-list")?;
    let mut result = BTreeMap::new();
    for raw in children(list, "score-part") {
        let id = raw
            .attribute("id")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| invalid(raw, "score-part requires an id"))?;
        let name = optional_label(raw, "part-name");
        let instruments: Vec<_> = children(raw, "score-instrument").collect();
        let multiple_instruments = instruments.len() > 1;
        let instrument = if instruments.len() == 1 {
            let raw_instrument = instruments[0];
            if let Some(sound) = optional_label(raw_instrument, "instrument-sound") {
                Some(Instrument {
                    sound_id: sound,
                    source: InstrumentSource::Explicit,
                })
            } else {
                optional_label(raw_instrument, "instrument-name")
                    .as_deref()
                    .and_then(infer_instrument)
                    .or_else(|| name.as_deref().and_then(infer_instrument))
            }
        } else if multiple_instruments {
            None
        } else {
            name.as_deref().and_then(infer_instrument)
        };
        if result
            .insert(
                id.to_owned(),
                PartInfo {
                    name,
                    instrument,
                    multiple_instruments,
                },
            )
            .is_some()
        {
            return Err(invalid(raw, format!("duplicate score-part ID {id:?}")));
        }
    }
    Ok(result)
}

/// Parse uncompressed partwise MusicXML. Unsupported constructs are reported.
pub fn parse(input: &str) -> Result<Score> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(input, options)?;
    let root = document.root_element();
    if root.tag_name().name() != "score-partwise" {
        return Err(invalid(
            root,
            "only score-partwise MusicXML is supported; score-timewise is not yet supported",
        ));
    }
    let info = part_info(root)?;
    let concert_score = child(root, "defaults")
        .and_then(|defaults| child(defaults, "concert-score"))
        .is_some();
    let mut parts = Vec::new();
    let mut limitations = Vec::new();
    let mut ids = BTreeSet::new();
    for (index, node) in children(root, "part").enumerate() {
        let id = node
            .attribute("id")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| invalid(node, "part requires an id"))?;
        if !ids.insert(id.to_owned()) {
            return Err(invalid(node, format!("duplicate part ID {id:?}")));
        }
        let part_info = info
            .get(id)
            .ok_or_else(|| invalid(node, format!("part {id:?} is absent from part-list")))?;
        let (part, part_limits) = part::parse(node, index, part_info, concert_score)?;
        parts.push(part);
        limitations.extend(part_limits);
    }
    if parts.is_empty() {
        return Err(invalid(root, "score contains no parts"));
    }
    Ok(Score {
        source_format: "musicxml".to_owned(),
        source_sha256: Some(scorelint_core::model::source_sha256(input)),
        parts,
        limitations,
    })
}
