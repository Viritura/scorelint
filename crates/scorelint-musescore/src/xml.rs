use num_traits::CheckedDiv;
use roxmltree::Node;
use scorelint_core::model::SourceLocation;
use scorelint_core::Time;

use crate::{MuseScoreError, Result};

/// Where element selectors point: a plain `.mscx` file, or an entry in a `.mscz`.
pub(crate) struct Source {
    pub(crate) archive_entry: Option<String>,
    /// Byte offsets of line starts, so positions resolve without rescanning.
    line_starts: Vec<usize>,
}

impl Source {
    pub(crate) fn new(text: &str, archive_entry: Option<String>) -> Self {
        let line_starts = if archive_entry.is_some() {
            Vec::new()
        } else {
            std::iter::once(0)
                .chain(text.match_indices('\n').map(|(index, _)| index + 1))
                .collect()
        };
        Self {
            archive_entry,
            line_starts,
        }
    }

    pub(crate) fn location(
        &self,
        node: Node<'_, '_>,
        selector: &str,
        part_id: &str,
    ) -> SourceLocation {
        let mut location = match &self.archive_entry {
            Some(entry) => SourceLocation::new(format!("{entry}#{selector}")),
            None => {
                let offset = node.range().start;
                let line = self.line_starts.partition_point(|start| *start <= offset);
                let line_start = self.line_starts[line - 1];
                let text = node.document().input_text();
                let mut location = SourceLocation::new(selector);
                // Line and column only identify text in an uncompressed file;
                // inside an archive they would point into binary data.
                location.line = Some(line);
                location.column = Some(text[line_start..offset].chars().count() + 1);
                location
            }
        };
        location.part_id = Some(part_id.to_owned());
        location.element_id = optional_text(node, "eid");
        location
    }
}

pub(crate) fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

pub(crate) fn children<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'input>> + 'a {
    node.children()
        .filter(move |child| child.is_element() && child.tag_name().name() == name)
}

pub(crate) fn invalid(node: Node<'_, '_>, message: impl Into<String>) -> MuseScoreError {
    let position = node.document().text_pos_at(node.range().start);
    MuseScoreError::Invalid {
        line: position.row as usize,
        column: position.col as usize,
        message: message.into(),
    }
}

pub(crate) fn required<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Result<Node<'a, 'input>> {
    child(node, name).ok_or_else(|| invalid(node, format!("missing <{name}>")))
}

/// Text of a direct child, trimmed; markup inside the child is concatenated.
pub(crate) fn optional_text(node: Node<'_, '_>, name: &str) -> Option<String> {
    let child = child(node, name)?;
    let text: String = child
        .descendants()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

pub(crate) fn optional_integer(
    node: Node<'_, '_>,
    name: &str,
    min: i64,
    max: i64,
) -> Result<Option<i64>> {
    let Some(raw) = optional_text(node, name) else {
        return Ok(None);
    };
    let value = raw
        .parse::<i64>()
        .ok()
        .filter(|value| (min..=max).contains(value))
        .ok_or_else(|| {
            invalid(
                required(node, name).unwrap_or(node),
                format!("<{name}> must be an integer between {min} and {max}, got {raw:?}"),
            )
        })?;
    Ok(Some(value))
}

pub(crate) fn flag(node: Node<'_, '_>, name: &str) -> bool {
    optional_text(node, name).is_some_and(|value| value != "0" && value != "false")
}

/// Parse a MuseScore `n/d` fraction of a whole note. Numerators may be negative.
pub(crate) fn fraction(node: Node<'_, '_>, raw: &str) -> Result<Time> {
    let bad = || invalid(node, format!("invalid fraction {raw:?}"));
    let (numerator, denominator) = raw.trim().split_once('/').ok_or_else(bad)?;
    let numerator = numerator.trim().parse::<i64>().map_err(|_| bad())?;
    let denominator = denominator.trim().parse::<i64>().map_err(|_| bad())?;
    if denominator <= 0 || numerator.abs() > 1 << 40 || denominator > 1 << 40 {
        return Err(bad());
    }
    Time::from_integer(numerator)
        .checked_div(&Time::from_integer(denominator))
        .ok_or_else(bad)
}

pub(crate) fn optional_fraction(node: Node<'_, '_>, name: &str) -> Result<Option<Time>> {
    match child(node, name) {
        Some(raw) => optional_text(node, name)
            .map(|text| fraction(raw, &text))
            .transpose(),
        None => Ok(None),
    }
}
