//! Read MuseScore 4.4+ scores (`.mscx`, and `.mscz` archives) into Scorelint's
//! format-independent model, so findings point at the MuseScore source itself.
//!
//! Older files are rejected rather than migrated: MuseScore upgrades its own
//! files when they are opened and saved in a current version.

mod archive;
mod beaming;
mod ottava;
mod parts;
mod pitch_display;
mod spanners;
mod spelling;
mod staff;
mod voice;
mod xml;

use std::collections::BTreeSet;

use roxmltree::{Document, Node};
use scorelint_core::model::{
    Fact, Limitation, Measure, Part, Score, SourceLocation, Transposition,
};
use thiserror::Error;

use parts::PartInfo;
use pitch_display::PitchDisplay;
use spanners::Spanners;
use staff::StaffMeasure;
use xml::{child, children, flag, invalid, optional_integer, Source};

/// Oldest supported file format, as `major * 100 + minor` (4.40).
const MINIMUM_VERSION: u32 = 440;

#[derive(Debug, Error)]
pub enum MuseScoreError {
    #[error("invalid MuseScore XML: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("invalid or unsupported MuseScore file at {line}:{column}: {message}")]
    Invalid {
        line: usize,
        column: usize,
        message: String,
    },
    #[error("invalid MuseScore archive: {0}")]
    Archive(String),
    #[error(
        "MuseScore file version {0} is not supported; open and save it in MuseScore 4.4 or later"
    )]
    UnsupportedVersion(String),
}

pub(crate) type Result<T> = std::result::Result<T, MuseScoreError>;

/// Limitations, deduplicated by fact, message, and part so that a construct
/// repeated on every note is reported once, at its first occurrence.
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

    fn extend(&mut self, limitations: Vec<Limitation>) {
        for limitation in limitations {
            let location = limitation
                .location
                .unwrap_or_else(|| SourceLocation::new("/museScore"));
            self.add(limitation.fact, &limitation.message, location);
        }
    }
}

/// Parse an uncompressed `.mscx` score. Unless the score embeds its style, the
/// pitch display is unknown; use [`parse_mscx_with_style`] when the
/// `score_style.mss` saved beside it is available.
pub fn parse_mscx(input: &str) -> Result<Score> {
    let hash = scorelint_core::model::source_sha256(input);
    parse_document(
        input,
        &Source::new(input, None),
        hash,
        PitchDisplay::Unknown,
    )
}

/// Parse an uncompressed `.mscx` score with the text of its `score_style.mss`.
pub fn parse_mscx_with_style(input: &str, style: &str) -> Result<Score> {
    let hash = scorelint_core::model::source_sha256(input);
    let display = pitch_display::from_style_file(style)?;
    parse_document(input, &Source::new(input, None), hash, display)
}

/// Parse a compressed `.mscz` score. The archive name, if known, selects the
/// main score when the archive holds several root-level `.mscx` files.
pub fn parse_mscz(bytes: &[u8], archive_name: Option<&str>) -> Result<Score> {
    let main = archive::main_score(bytes, archive_name)?;
    let hash = scorelint_core::model::source_sha256_bytes(bytes);
    // Without a style file MuseScore applies its default, transposed view.
    let display = match &main.style {
        Some(style) => pitch_display::from_style_file(style)?,
        None => PitchDisplay::Transposed,
    };
    parse_document(
        &main.text,
        &Source::new(&main.text, Some(main.entry.clone())),
        hash,
        display,
    )
}

fn version(root: Node<'_, '_>) -> Result<u32> {
    let raw = root.attribute("version").unwrap_or("");
    let unsupported = || MuseScoreError::UnsupportedVersion(format!("{raw:?}"));
    let (major, minor) = raw.trim().split_once('.').ok_or_else(unsupported)?;
    let major: u32 = major.parse().map_err(|_| unsupported())?;
    let minor_value: u32 = minor.parse().map_err(|_| unsupported())?;
    let minor_value = match minor.len() {
        1 => minor_value * 10,
        2 => minor_value,
        _ => return Err(unsupported()),
    };
    let version = major * 100 + minor_value;
    if version < MINIMUM_VERSION {
        return Err(unsupported());
    }
    Ok(version)
}

/// Displayed measure labels. Measures excluded from the count reuse the
/// previous number with a suffix; a leading one is the pickup, labelled 0.
fn measure_labels(first_staff: Node<'_, '_>) -> Result<Vec<String>> {
    let mut labels = Vec::new();
    let mut next = 1_i64;
    for (index, measure) in children(first_staff, "Measure").enumerate() {
        if flag(measure, "irregular") {
            labels.push(if index == 0 {
                "0".to_owned()
            } else {
                format!("{}a", next - 1)
            });
        } else {
            labels.push(next.to_string());
            next += 1;
        }
        next += optional_integer(measure, "noOffset", -100_000, 100_000)?.unwrap_or(0);
    }
    Ok(labels)
}

pub(crate) struct Context<'a> {
    pub(crate) source: &'a Source,
    pub(crate) version: u32,
    pub(crate) labels: &'a [String],
    pub(crate) pitch_display: PitchDisplay,
}

fn parse_document(
    text: &str,
    source: &Source,
    hash: String,
    display: PitchDisplay,
) -> Result<Score> {
    let document = Document::parse(text)?;
    let root = document.root_element();
    if root.tag_name().name() != "museScore" {
        return Err(invalid(root, "the root element must be <museScore>"));
    }
    let version = version(root)?;
    let score = child(root, "Score").ok_or_else(|| invalid(root, "missing <Score>"))?;
    let pitch_display = pitch_display::embedded(score).unwrap_or(display);
    let infos = parts::read(score, source)?;
    if infos.is_empty() {
        return Err(invalid(score, "score contains no parts"));
    }
    let staves: Vec<_> = children(score, "Staff").collect();
    let expected: usize = infos.iter().map(|part| part.staves.len()).sum();
    if staves.len() != expected {
        return Err(invalid(
            score,
            format!(
                "parts declare {expected} staves but the score contains {}",
                staves.len()
            ),
        ));
    }
    let labels = measure_labels(staves[0])?;
    let context = Context {
        source,
        version,
        labels: &labels,
        pitch_display,
    };
    let mut limits = Limits::default();
    let mut spanners = Spanners::default();
    let mut parts = Vec::new();
    let mut next_staff = 0;
    for (part_index, info) in infos.iter().enumerate() {
        let mut read = Vec::new();
        let mut instrument_changed = false;
        for local in 0..info.staves.len() {
            let node = staves[next_staff];
            next_staff += 1;
            let staff = staff::Staff {
                node,
                part: info,
                part_index,
                local: local as u32 + 1,
                score_staff: next_staff as i64,
            };
            let staff_read = staff::read(&staff, &context, &mut spanners, &mut limits)?;
            instrument_changed |= staff_read.instrument_changed;
            let measures = staff_read.measures;
            if measures.len() != labels.len() {
                return Err(invalid(
                    node,
                    format!(
                        "staff has {} measures but the first staff has {}",
                        measures.len(),
                        labels.len()
                    ),
                ));
            }
            read.push(measures);
        }
        let mut part = merge(info, read, &labels, &mut limits);
        if instrument_changed {
            part.instrument = None;
            part.transposition = None;
        }
        parts.push(part);
    }
    limits.extend(spanners.resolve(&mut parts));
    for part in &parts {
        limits.add(
            Fact::Beams,
            "Automatic MuseScore beaming is not re-derived; only explicit beam modes are checked",
            part.location.clone(),
        );
    }
    Ok(Score {
        source_format: "musescore".to_owned(),
        source_sha256: Some(hash),
        parts,
        limitations: limits.list,
    })
}

/// Combine a part's staves. Meters and keys must agree across staves to be
/// checked; staff-local values are reported rather than guessed.
fn merge(
    info: &PartInfo,
    staves: Vec<Vec<StaffMeasure>>,
    labels: &[String],
    limits: &mut Limits,
) -> Part {
    let mut measures: Vec<Measure> = labels
        .iter()
        .enumerate()
        .map(|(index, number)| Measure {
            index,
            number: number.clone(),
            meter: None,
            written_key_fifths: None,
            key_signatures: Vec::new(),
            events: Vec::new(),
            clefs: Vec::new(),
            beams: Vec::new(),
        })
        .collect();
    let mut meters_differ = false;
    let mut keys_differ = false;
    for (staff_index, staff) in staves.into_iter().enumerate() {
        for (measure, read) in measures.iter_mut().zip(staff) {
            if staff_index == 0 {
                measure.meter = read.meter;
                measure.written_key_fifths = read.key;
            } else {
                if measure.meter != read.meter {
                    meters_differ = true;
                }
                if measure.written_key_fifths != read.key {
                    keys_differ = true;
                }
            }
            measure.events.extend(read.events);
            measure.key_signatures.extend(read.key_signatures);
            measure.clefs.extend(read.clefs);
            measure.beams.extend(read.beams);
        }
    }
    if meters_differ {
        limits.add(
            Fact::Meter,
            "Staff-local meters are not evaluated",
            info.location.clone(),
        );
    }
    if keys_differ {
        limits.add(
            Fact::Key,
            "Staff-local key signatures are not evaluated",
            info.location.clone(),
        );
    }
    for measure in &mut measures {
        if meters_differ {
            measure.meter = None;
        }
        if keys_differ {
            measure.written_key_fifths = None;
        }
        measure
            .events
            .sort_by(|a, b| (a.staff, &a.voice, a.start).cmp(&(b.staff, &b.voice, b.start)));
    }
    Part {
        id: info.id.clone(),
        name: info.name.clone(),
        instrument: info.instrument.clone(),
        transposition: Some(Transposition {
            diatonic: info.transpose_diatonic,
            chromatic: info.transpose_chromatic,
        }),
        location: info.location.clone(),
        measures,
        glissandi: Vec::new(),
        ties: Vec::new(),
    }
}
