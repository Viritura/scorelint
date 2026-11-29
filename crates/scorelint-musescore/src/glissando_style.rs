use roxmltree::{Document, Node};
use scorelint_core::model::GlissandoStyle;

use crate::xml::{child, invalid};
use crate::Result;

pub(crate) fn explicit(node: Node<'_, '_>) -> Result<Option<GlissandoStyle>> {
    child(node, "glissandoType")
        .map(|value| match value.text().map(str::trim) {
            Some("0") => Ok(GlissandoStyle::Straight),
            Some("1") => Ok(GlissandoStyle::Wavy),
            _ => Err(invalid(
                value,
                "glissandoType must be 0 (straight) or 1 (wavy)",
            )),
        })
        .transpose()
}

pub(crate) fn from_style_file(text: &str) -> Result<GlissandoStyle> {
    let document = Document::parse(text)?;
    let style = child(document.root_element(), "Style");
    Ok(style
        .map(explicit)
        .transpose()?
        .flatten()
        .unwrap_or(GlissandoStyle::Straight))
}

pub(crate) fn resolve(
    score: Node<'_, '_>,
    external: Option<GlissandoStyle>,
) -> Result<Option<GlissandoStyle>> {
    let embedded = child(score, "Style");
    let explicit = embedded.map(explicit).transpose()?.flatten();
    Ok(explicit
        .or(external)
        .or(embedded.map(|_| GlissandoStyle::Straight)))
}
