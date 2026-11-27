//! Parsers for Dorico's scalar encodings, which store every value as text.

use num_rational::Ratio;

/// Musical time in quarter notes, Dorico's native unit.
pub(crate) type Quarters = Ratio<i64>;

/// Parse `"7"`, `"-5/8"`, or `"3/2"`.
pub(crate) fn rational(text: &str) -> Option<Quarters> {
    let (numerator, denominator) = match text.split_once('/') {
        Some((n, d)) => (n.trim().parse().ok()?, d.trim().parse().ok()?),
        None => (text.trim().parse().ok()?, 1),
    };
    (denominator > 0).then(|| Ratio::new(numerator, denominator))
}

/// Every `{int: N}` item of a variant list, in order, including nested lists:
/// `steamVariantList:list: {int: 2}, {string: "kIntervalMajorOrPerfect"}`.
pub(crate) fn variant_ints(text: &str) -> Vec<i64> {
    text.split("{int:")
        .skip(1)
        .filter_map(|rest| rest.split('}').next()?.trim().parse().ok())
        .collect()
}

/// Every `{string: "..."}` item of a variant list, in order.
pub(crate) fn variant_strings(text: &str) -> Vec<&str> {
    text.split("{string:")
        .skip(1)
        .filter_map(|rest| quoted(rest.trim_start()))
        .collect()
}

/// The text of a property value such as `string: "F"`.
pub(crate) fn property_string(text: &str) -> Option<&str> {
    quoted(text.strip_prefix("string:")?.trim_start())
}

fn quoted(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('"')?;
    rest.find('"').map(|end| &rest[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rationals_and_variant_lists() {
        assert_eq!(rational("1825/2"), Some(Ratio::new(1825, 2)));
        assert_eq!(rational("-5/8"), Some(Ratio::new(-5, 8)));
        assert_eq!(rational("3/0"), None);
        let tuplet =
            "steamVariantList:list: {int: 3}, {int: 2}, {list: {int: 7}, {int: 0}}, {bool: true}";
        assert_eq!(variant_ints(tuplet), [3, 2, 7, 0]);
        let interval = r#"steamVariantList:list: {int: -8}, {string: "kIntervalMajorOrPerfect"}"#;
        assert_eq!(variant_ints(interval), [-8]);
        assert_eq!(variant_strings(interval), ["kIntervalMajorOrPerfect"]);
        assert_eq!(property_string(r#"string: "F""#), Some("F"));
        assert_eq!(property_string("null: "), None);
    }
}
