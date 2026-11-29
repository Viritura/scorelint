use crate::model::{Instrument, InstrumentSource};

/// Name inference is deliberately narrow; callers must retain its uncertainty.
pub fn infer_instrument(name: &str) -> Option<Instrument> {
    let name = name.trim().to_lowercase();
    if name.contains("clarinet")
        || name.contains("bassoon")
        || name.contains("piccolo")
        || name.contains("d'amore")
        || name.contains("da gamba")
    {
        return None;
    }
    let sound_id = if name.starts_with("violin") {
        "strings.violin"
    } else if name.starts_with("viola") {
        "strings.viola"
    } else if name.starts_with("cello") || name.starts_with("violoncello") {
        "strings.cello"
    } else if name.starts_with("double bass") || name.starts_with("contrabass") {
        "strings.contrabass"
    } else if name.starts_with("bass trombone") || name.starts_with("trombone bass") {
        "brass.trombone.bass"
    } else if name.starts_with("trombone") || name.starts_with("tenor trombone") {
        "brass.trombone"
    } else if name == "harp" || name.starts_with("harp ") {
        "pluck.harp"
    } else {
        return None;
    };
    Some(Instrument {
        sound_id: sound_id.to_owned(),
        source: InstrumentSource::InferredFromName,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inference_does_not_confuse_specialized_instruments() {
        assert!(infer_instrument("Viola d'amore").is_none());
        assert!(infer_instrument("Double Bass Clarinet").is_none());
        assert!(infer_instrument("Violoncello Piccolo").is_none());
        assert!(infer_instrument("Harpsichord").is_none());
        assert_eq!(infer_instrument("Harp 1").unwrap().sound_id, "pluck.harp");
        assert_eq!(
            infer_instrument("Trombone Bass").unwrap().sound_id,
            "brass.trombone.bass"
        );
        assert_eq!(
            infer_instrument("Viola II").unwrap().sound_id,
            "strings.viola"
        );
    }
}
