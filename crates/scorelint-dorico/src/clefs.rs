//! Dorico clef entity IDs.

/// Sign and staff position, in half-line steps from the middle line, of a
/// pitched clef. Octave-transposing variants keep their base position.
/// Percussion and tablature clefs return `None`.
pub(crate) fn clef(entity: &str) -> Option<(String, i32)> {
    let base = entity
        .strip_prefix("clef.")
        .unwrap_or(entity)
        .split('.')
        .next()
        .unwrap_or("");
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
        _ => return Some((entity.to_owned(), 0)),
    };
    Some((sign.to_owned(), position))
}

#[cfg(test)]
mod tests {
    use super::clef;

    #[test]
    fn clef_entities_map_to_sign_and_position() {
        assert_eq!(clef("clef.alto"), Some(("C".to_owned(), 0)));
        assert_eq!(clef("clef.treble.8vb"), Some(("G".to_owned(), -2)));
        assert_eq!(clef("clef.percussion"), None);
        assert_eq!(clef("clef.unusual"), Some(("clef.unusual".to_owned(), 0)));
    }
}
