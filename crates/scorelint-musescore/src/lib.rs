//! Read MuseScore 4.4+ scores (`.mscx`, and `.mscz` archives) into Scorelint's
//! format-independent model, so findings point at the MuseScore source itself.
//!
//! Older files are rejected rather than migrated: MuseScore upgrades its own
//! files when they are opened and saved in a current version.

mod archive;
mod beaming;
mod glissando_style;
mod ottava;
mod parts;
mod pitch_display;
mod spanners;
mod spelling;
mod staff;
mod voice;
mod xml;

use std::collections::{BTreeMap, BTreeSet};

use roxmltree::{Document, Node};
use scorelint_core::model::{
    Fact, GlissandoStyle, KeySignature, Limitation, Measure, Part, Score, SourceLocation,
    Transposition,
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
    Ok(parse_document(
        input,
        &Source::new(input, None),
        hash,
        PitchDisplay::Unknown,
        None,
    )?
    .score)
}

/// Parse an uncompressed `.mscx` score with the text of its `score_style.mss`.
pub fn parse_mscx_with_style(input: &str, style: &str) -> Result<Score> {
    let hash = scorelint_core::model::source_sha256(input);
    let display = pitch_display::from_style_file(style)?;
    let glissando_style = glissando_style::from_style_file(style)?;
    Ok(parse_document(
        input,
        &Source::new(input, None),
        hash,
        display,
        Some(glissando_style),
    )?
    .score)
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
    let mut parsed = parse_document(
        &main.text,
        &Source::new(&main.text, Some(main.entry.clone())),
        hash.clone(),
        display,
        Some(match &main.style {
            Some(style) => glissando_style::from_style_file(style)?,
            None => GlissandoStyle::Straight,
        }),
    )?;
    let mut excerpt_keys = BTreeMap::<String, ExcerptKeys>::new();
    archive::visit_excerpts(bytes, |entry, text| {
        let source = Source::new(&text, Some(entry.to_owned()));
        // Excerpts store written keys independently of the full-score pitch
        // display; trust actualKey, but do not infer missing written keys.
        match parse_document(&text, &source, hash.clone(), PitchDisplay::Unknown, None) {
            Ok(excerpt) => collect_excerpt_keys(&mut excerpt_keys, excerpt),
            Err(error) => parsed.score.limitations.push(Limitation {
                fact: Fact::Key,
                message: format!(
                    "A saved part excerpt could not be analyzed for written key signatures: {error}"
                ),
                part_id: None,
                location: Some(SourceLocation::new(format!("{entry}#/museScore"))),
            }),
        }
        Ok(())
    })?;
    merge_excerpt_keys(&mut parsed, excerpt_keys);
    Ok(parsed.score)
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

struct ParsedDocument {
    score: Score,
    unverifiable_key_positions: BTreeMap<String, Vec<usize>>,
}

#[derive(Default)]
struct ExcerptKeys {
    signatures: Vec<KeySignature>,
    unverifiable_count: usize,
    transposition: Option<Transposition>,
}

fn parse_document(
    text: &str,
    source: &Source,
    hash: String,
    display: PitchDisplay,
    glissando_style: Option<GlissandoStyle>,
) -> Result<ParsedDocument> {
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
    let mut spanners = Spanners::new(glissando_style::resolve(score, glissando_style)?);
    let mut parts = Vec::new();
    let mut unverifiable_key_positions = BTreeMap::new();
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
        let measure_count = read.first().map_or(0, Vec::len);
        let mut unverifiable_positions = Vec::new();
        for measure_index in 0..measure_count {
            for staff in &read {
                let count = staff[measure_index].unverifiable_key_signatures;
                unverifiable_positions.extend(std::iter::repeat_n(measure_index, count));
            }
        }
        if !unverifiable_positions.is_empty() {
            unverifiable_key_positions.insert(info.id.clone(), unverifiable_positions);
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
    Ok(ParsedDocument {
        score: Score {
            source_format: "musescore".to_owned(),
            source_sha256: Some(hash),
            parts,
            limitations: limits.list,
        },
        unverifiable_key_positions,
    })
}

fn collect_excerpt_keys(excerpts: &mut BTreeMap<String, ExcerptKeys>, excerpt: ParsedDocument) {
    for part in excerpt.score.parts {
        let signatures: Vec<_> = part
            .measures
            .into_iter()
            .flat_map(|measure| measure.key_signatures)
            .collect();
        let candidate = ExcerptKeys {
            signatures,
            unverifiable_count: excerpt
                .unverifiable_key_positions
                .get(&part.id)
                .map_or(0, Vec::len),
            transposition: part.transposition,
        };
        let replace = excerpts.get(&part.id).is_none_or(|current| {
            candidate.signatures.len() > current.signatures.len()
                || (candidate.signatures.len() == current.signatures.len()
                    && candidate.unverifiable_count < current.unverifiable_count)
        });
        if replace {
            excerpts.insert(part.id, candidate);
        }
    }
}

fn merge_excerpt_keys(parsed: &mut ParsedDocument, excerpts: BTreeMap<String, ExcerptKeys>) {
    const CONCERT_VIEW_LIMITATION: &str =
        "Written keys of transposing staves are derived by MuseScore in concert-pitch view";
    for (part_id, excerpt) in excerpts {
        let Some(positions) = parsed.unverifiable_key_positions.get(&part_id) else {
            continue;
        };
        let expected_count = positions.len();
        let Some(part) = parsed
            .score
            .parts
            .iter_mut()
            .find(|part| part.id == part_id)
        else {
            continue;
        };
        if excerpt.transposition != part.transposition {
            parsed.score.limitations.push(Limitation {
                fact: Fact::Key,
                message: "The saved part excerpt has a different instrument transposition and its keys are not checked"
                    .to_owned(),
                part_id: Some(part_id.clone()),
                location: Some(part.location.clone()),
            });
            continue;
        }
        // Full-score keys on transposing staves were intentionally omitted, so
        // all excerpt signatures can be appended without duplicating them.
        let mut attached_count = 0;
        let all_concert_keys_known = excerpt
            .signatures
            .iter()
            .all(|signature| signature.concert_fifths.is_some());
        for (index, signature) in excerpt.signatures.into_iter().enumerate() {
            let measure_index = positions
                .get(index)
                .copied()
                .or_else(|| positions.last().copied());
            if let Some(target) = measure_index.and_then(|index| part.measures.get_mut(index)) {
                target.key_signatures.push(signature);
                attached_count += 1;
            }
        }
        let fully_covered = attached_count >= expected_count
            && excerpt.unverifiable_count == 0
            && all_concert_keys_known;
        parsed.score.limitations.retain(|limitation| {
            !(fully_covered
                && limitation.fact == Fact::Key
                && limitation.part_id.as_deref() == Some(part_id.as_str())
                && limitation.message.starts_with(CONCERT_VIEW_LIMITATION))
        });
        if !fully_covered && attached_count > 0 {
            for limitation in &mut parsed.score.limitations {
                if limitation.fact == Fact::Key
                    && limitation.part_id.as_deref() == Some(part_id.as_str())
                    && limitation.message.starts_with(CONCERT_VIEW_LIMITATION)
                {
                    limitation.message = format!(
                        "Saved part excerpt verifies {attached_count} of {expected_count} key signatures; the remaining keys are derived in concert-pitch view and are not checked"
                    );
                }
            }
        }
    }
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
        slurs: Vec::new(),
        glissando_marks: Vec::new(),
    }
}
