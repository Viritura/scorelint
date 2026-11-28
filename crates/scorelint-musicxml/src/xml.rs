use num_traits::{CheckedDiv, CheckedMul};
use roxmltree::Node;
use scorelint_core::model::SourceLocation;
use scorelint_core::Time;

use crate::{MusicXmlError, Result};

pub fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

pub fn children<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'input>> + 'a {
    node.children()
        .filter(move |child| child.is_element() && child.tag_name().name() == name)
}

pub fn invalid(node: Node<'_, '_>, message: impl Into<String>) -> MusicXmlError {
    let position = node.document().text_pos_at(node.range().start);
    MusicXmlError::Invalid {
        line: position.row as usize,
        column: position.col as usize,
        message: message.into(),
    }
}

pub fn required<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Result<Node<'a, 'input>> {
    child(node, name).ok_or_else(|| invalid(node, format!("missing <{name}>")))
}

pub fn text(node: Node<'_, '_>) -> Result<String> {
    let text = node.text().unwrap_or("").trim();
    if text.is_empty() {
        return Err(invalid(
            node,
            format!("<{}> is empty", node.tag_name().name()),
        ));
    }
    Ok(text.to_owned())
}

pub fn optional_text(node: Node<'_, '_>, name: &str) -> Result<Option<String>> {
    child(node, name).map(text).transpose()
}

/// Descriptive text such as a name or sound ID, where exporters write an
/// empty element to mean that the value is unset.
pub fn optional_label(node: Node<'_, '_>, name: &str) -> Option<String> {
    child(node, name)
        .and_then(|node| node.text())
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

pub fn integer(node: Node<'_, '_>, min: i64, max: i64) -> Result<i64> {
    let raw = text(node)?;
    let value = raw
        .parse::<i64>()
        .map_err(|_| invalid(node, format!("expected an integer, got {raw:?}")))?;
    if !(min..=max).contains(&value) {
        return Err(invalid(
            node,
            format!("expected an integer between {min} and {max}"),
        ));
    }
    Ok(value)
}

pub fn optional_integer(node: Node<'_, '_>, name: &str, min: i64, max: i64) -> Result<Option<i64>> {
    child(node, name)
        .map(|child| integer(child, min, max))
        .transpose()
}

pub fn decimal(node: Node<'_, '_>) -> Result<Time> {
    let raw = text(node)?;
    let negative = raw.starts_with('-');
    let unsigned = raw.trim_start_matches(['-', '+']);
    let mut pieces = unsigned.split('.');
    let whole = pieces.next().unwrap_or("");
    let fractional = pieces.next().unwrap_or("");
    if pieces.next().is_some()
        || (whole.is_empty() && fractional.is_empty())
        || !whole.chars().all(|c| c.is_ascii_digit())
        || !fractional.chars().all(|c| c.is_ascii_digit())
        || fractional.len() > 6
    {
        return Err(invalid(node, format!("unsupported decimal {raw:?}")));
    }
    let whole_value = if whole.is_empty() {
        0
    } else {
        whole
            .parse::<i64>()
            .map_err(|_| invalid(node, "decimal is too large"))?
    };
    if whole_value > 1_000_000_000 {
        return Err(invalid(node, "decimal is too large"));
    }
    let denominator = 10_i64.pow(fractional.len() as u32);
    let fractional_value = if fractional.is_empty() {
        0
    } else {
        fractional
            .parse::<i64>()
            .map_err(|_| invalid(node, "invalid fractional digits"))?
    };
    let numerator = whole_value * denominator + fractional_value;
    Ok(Time::new(
        if negative { -numerator } else { numerator },
        denominator,
    ))
}

pub fn duration(node: Node<'_, '_>, divisions: Option<Time>) -> Result<Time> {
    let divisions = divisions.ok_or_else(|| invalid(node, "duration appears before divisions"))?;
    let amount = decimal(required(node, "duration")?)?;
    if amount <= Time::from_integer(0) {
        return Err(invalid(node, "duration must be positive"));
    }
    let denominator = divisions
        .checked_mul(&Time::from_integer(4))
        .ok_or_else(|| invalid(node, "divisions exceed supported precision"))?;
    amount
        .checked_div(&denominator)
        .ok_or_else(|| invalid(node, "duration exceeds supported precision"))
}

thread_local! {
    // `text_pos_at` rescans from the start of the document, which is quadratic
    // across a large score, so line starts are indexed once per input.
    static LINE_STARTS: std::cell::RefCell<(usize, usize, Vec<usize>)> =
        const { std::cell::RefCell::new((0, 0, Vec::new())) };
}

fn line_and_column(node: Node<'_, '_>) -> (usize, usize) {
    let text = node.document().input_text();
    let offset = node.range().start;
    LINE_STARTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let key = (text.as_ptr() as usize, text.len());
        if (cache.0, cache.1) != key {
            *cache = (
                key.0,
                key.1,
                std::iter::once(0)
                    .chain(text.match_indices('\n').map(|(index, _)| index + 1))
                    .collect(),
            );
        }
        let line = cache.2.partition_point(|start| *start <= offset);
        let line_start = cache.2[line - 1];
        (line, text[line_start..offset].chars().count() + 1)
    })
}

pub fn location(node: Node<'_, '_>, selector: String, part_id: &str) -> SourceLocation {
    let (line, column) = line_and_column(node);
    let mut location = SourceLocation::new(selector);
    location.part_id = Some(part_id.to_owned());
    location.element_id = node.attribute("id").map(str::to_owned);
    location.line = Some(line);
    location.column = Some(column);
    location
}
