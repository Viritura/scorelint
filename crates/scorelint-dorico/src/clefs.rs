//! Dorico clef entity IDs.

/// Sign, staff position in half-line steps from the middle line, and octave
/// transposition of a pitched clef, such as `clef.treble.8vb`. Percussion and
/// tablature clefs return `None`.
pub(crate) fn clef(entity: &str) -> Option<(String, i32, i8)> {
    let mut parts = entity.strip_prefix("clef.").unwrap_or(entity).split('.');
    let base = parts.next().unwrap_or("");
    let octave = parts
        .find_map(|part| match part {
            "8va" => Some(1),
            "8vb" => Some(-1),
            "15ma" => Some(2),
            "15mb" => Some(-2),
            _ => None,
        })
        .unwrap_or(0);
    let (sign, position) = match base {
        "treble" => ("G", -2),
        "frenchviolin" => ("G", -4),
        "bass" => ("F", 2),
        "baritonef" => ("F", 0),
        "subbass" => ("F", 4),
        "soprano" => ("C", -4),
        "mezzosoprano" => ("C", -2),
        "alto" => ("C", 0),
        "tenor" => ("C", 2),
        "baritonec" => ("C", 4),
        "percussion" | "tab" | "tablature" => return None,
        // Unknown clefs stay visible to clef rules instead of being dropped.
        _ => return Some((entity.to_owned(), 0, 0)),
    };
    Some((sign.to_owned(), position, octave))
}

#[cfg(test)]
mod tests {
    use super::clef;

    #[test]
    fn clef_entities_map_to_sign_and_position() {
        assert_eq!(clef("clef.alto"), Some(("C".to_owned(), 0, 0)));
        assert_eq!(clef("clef.treble.8vb"), Some(("G".to_owned(), -2, -1)));
        assert_eq!(clef("clef.percussion"), None);
        assert_eq!(
            clef("clef.unusual"),
            Some(("clef.unusual".to_owned(), 0, 0))
        );
    }
}
