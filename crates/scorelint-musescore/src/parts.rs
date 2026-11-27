//! Part, instrument, and staff metadata from `<Score>/<Part>`.

use roxmltree::Node;
use scorelint_core::instrument::infer_instrument;
use scorelint_core::model::{Instrument, InstrumentSource, SourceLocation};

use crate::spelling::PreferSharpFlat;
use crate::xml::{child, children, optional_integer, optional_text, Source};
use crate::Result;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StaffGroup {
    Pitched,
    Percussion,
    Tablature,
}

pub(crate) struct StaffInfo {
    /// Written clef in effect before any clef element, as a MuseScore name.
    pub(crate) default_clef: String,
    pub(crate) clef_location: SourceLocation,
    pub(crate) group: StaffGroup,
}

pub(crate) struct PartInfo {
    pub(crate) id: String,
    pub(crate) name: Option<String>,
    pub(crate) instrument: Option<Instrument>,
    /// Concert pitch minus written pitch, in semitones and diatonic steps.
    pub(crate) transpose_chromatic: i16,
    pub(crate) transpose_diatonic: i16,
    pub(crate) prefer: PreferSharpFlat,
    pub(crate) location: SourceLocation,
    pub(crate) staves: Vec<StaffInfo>,
}

/// MuseScore section templates share the `strings.group` sound, so the template
/// identifier is the only reliable instrument signal for them.
fn section_sound(template: &str) -> Option<&'static str> {
    Some(match template {
        "violin" | "violins" => "strings.violin",
        "viola" | "violas" => "strings.viola",
        "violoncello" | "violoncellos" | "cello" | "cellos" => "strings.cello",
        "contrabass" | "contrabasses" | "double-bass" => "strings.contrabass",
        _ => return None,
    })
}

fn instrument(raw: Node<'_, '_>, part_name: Option<&str>) -> Option<Instrument> {
    let explicit = optional_text(raw, "instrumentId").filter(|id| id != "strings.group");
    let template = raw.attribute("id").and_then(section_sound);
    match (template, explicit) {
        (Some(sound), _) => Some(sound.to_owned()),
        (None, Some(sound)) => Some(sound),
        (None, None) => None,
    }
    .map(|sound_id| Instrument {
        sound_id,
        source: InstrumentSource::Explicit,
    })
    .or_else(|| {
        optional_text(raw, "longName")
            .as_deref()
            .and_then(infer_instrument)
            .or_else(|| part_name.and_then(infer_instrument))
    })
}

fn staff(
    raw: Node<'_, '_>,
    selector: &str,
    part_id: &str,
    drumset: bool,
    source: &Source,
) -> StaffInfo {
    let group = match child(raw, "StaffType").and_then(|t| t.attribute("group")) {
        Some("tablature") => StaffGroup::Tablature,
        _ if drumset => StaffGroup::Percussion,
        Some("percussion") => StaffGroup::Percussion,
        _ => StaffGroup::Pitched,
    };
    // Prefer the transposing clef: Scorelint checks the written part.
    let named = ["defaultTransposingClef", "defaultClef"]
        .into_iter()
        .find_map(|tag| optional_text(raw, tag).map(|clef| (tag, clef)));
    let (default_clef, clef_location) = match named {
        Some((tag, clef)) => (
            clef,
            source.location(
                child(raw, tag).expect("tag was found"),
                &format!("{selector}/{tag}"),
                part_id,
            ),
        ),
        None => ("G".to_owned(), source.location(raw, selector, part_id)),
    };
    let default_clef = match group {
        StaffGroup::Pitched => default_clef,
        StaffGroup::Percussion => "PERC".to_owned(),
        StaffGroup::Tablature => "TAB".to_owned(),
    };
    StaffInfo {
        default_clef,
        clef_location,
        group,
    }
}

pub(crate) fn read(score: Node<'_, '_>, source: &Source) -> Result<Vec<PartInfo>> {
    let mut parts: Vec<PartInfo> = Vec::new();
    for (index, raw) in children(score, "Part").enumerate() {
        let selector = format!("/museScore/Score/Part[{}]", index + 1);
        let mut id = raw
            .attribute("id")
            .filter(|id| !id.is_empty())
            .map_or_else(|| format!("P{}", index + 1), |id| format!("P{id}"));
        if parts.iter().any(|part| part.id == id) {
            id = format!("{id}-{}", index + 1);
        }
        let raw_instrument = child(raw, "Instrument");
        let name = optional_text(raw, "trackName")
            .or_else(|| raw_instrument.and_then(|i| optional_text(i, "longName")));
        let drumset = raw_instrument.is_some_and(|i| crate::xml::flag(i, "useDrumset"));
        let staves = children(raw, "Staff")
            .enumerate()
            .map(|(staff_index, staff_node)| {
                staff(
                    staff_node,
                    &format!("{selector}/Staff[{}]", staff_index + 1),
                    &id,
                    drumset,
                    source,
                )
            })
            .collect();
        let transpose = |tag| match raw_instrument {
            Some(i) => optional_integer(i, tag, -48, 48).map(|v| v.unwrap_or(0) as i16),
            None => Ok(0),
        };
        let transpose_chromatic = transpose("transposeChromatic")?;
        let transpose_diatonic = transpose("transposeDiatonic")?;
        let prefer = match optional_text(raw, "preferSharpFlat").as_deref() {
            Some("sharps") => PreferSharpFlat::Sharps,
            Some("flats") => PreferSharpFlat::Flats,
            Some("none") => PreferSharpFlat::None,
            _ => PreferSharpFlat::Auto,
        };
        let instrument = match raw_instrument {
            Some(i) if !drumset => instrument(i, name.as_deref()),
            _ => None,
        };
        parts.push(PartInfo {
            location: source.location(raw, &selector, &id),
            id,
            name,
            instrument,
            transpose_chromatic,
            transpose_diatonic,
            prefer,
            staves,
        });
    }
    Ok(parts)
}
