//! Whether the score was saved in concert-pitch or transposed view.
//!
//! MuseScore stores a key signature's `actualKey` only when the displayed key
//! differs from the concert key. In concert-pitch view the two never differ,
//! so written keys of transposing staves are not stored; MuseScore derives
//! them from the instrument transposition when the view is toggled.

use roxmltree::{Document, Node};

use crate::xml::{child, flag};
use crate::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PitchDisplay {
    Transposed,
    Concert,
    /// No style information was available, as for a bare `.mscx` file.
    Unknown,
}

fn from_style(style: Node<'_, '_>) -> Option<PitchDisplay> {
    child(style, "concertPitch").map(|_| {
        if flag(style, "concertPitch") {
            PitchDisplay::Concert
        } else {
            PitchDisplay::Transposed
        }
    })
}

/// A `<Style>` embedded in `<Score>`, when it sets the pitch display.
pub(crate) fn embedded(score: Node<'_, '_>) -> Option<PitchDisplay> {
    child(score, "Style").and_then(from_style)
}

/// The pitch display of a `score_style.mss` file. MuseScore writes only
/// non-default style values, so an absent setting means transposed view.
pub(crate) fn from_style_file(text: &str) -> Result<PitchDisplay> {
    let document = Document::parse(text)?;
    Ok(child(document.root_element(), "Style")
        .and_then(from_style)
        .unwrap_or(PitchDisplay::Transposed))
}
