//! Players and their instruments, from `scorePlayers`.

use std::collections::HashMap;

use scorelint_core::model::{Instrument, InstrumentSource};

use crate::dtn::Node;
use crate::spelling::{self, Interval, Transposition};
use crate::{DoricoError, Result};

pub(crate) struct InstrumentInfo {
    pub(crate) name: String,
    pub(crate) instrument: Option<Instrument>,
    pub(crate) unpitched: bool,
    pub(crate) transposition: Option<Interval>,
    /// Set when the instrument transposes by an interval this reader cannot spell.
    pub(crate) unrecognized_transposition: Option<String>,
    /// Default clef entity of each stave, for transposing layouts.
    pub(crate) default_clefs: Vec<String>,
}

/// Instruments keyed by their project-wide `instrumentID`.
pub(crate) fn read(root: Node<'_>) -> Result<HashMap<String, InstrumentInfo>> {
    let players = root
        .child("scorePlayers")
        .ok_or_else(|| DoricoError::Invalid("missing scorePlayers".to_owned()))?;
    let mut instruments = HashMap::new();
    for player in players.items() {
        let player_name = player.str("displayName").unwrap_or("").trim().to_owned();
        let list: Vec<_> = player
            .child("instruments")
            .map(|node| node.items().collect())
            .unwrap_or_default();
        let doubling = list.len() > 1;
        for node in list {
            let id = node.str("instrumentID").ok_or_else(|| {
                DoricoError::Invalid("instrument without an instrumentID".to_owned())
            })?;
            let info = instrument(node, &player_name, doubling);
            if instruments.insert(id.to_owned(), info).is_some() {
                return Err(DoricoError::Invalid(format!("duplicate instrumentID {id}")));
            }
        }
    }
    Ok(instruments)
}

fn instrument(node: Node<'_>, player_name: &str, doubling: bool) -> InstrumentInfo {
    let entity = node.str("entityID").unwrap_or("");
    let instrument_name = node.str("nameData/singularFullName").unwrap_or("").trim();
    let name = match (
        player_name.is_empty(),
        doubling && !instrument_name.is_empty(),
    ) {
        (true, _) => instrument_name.to_owned(),
        (false, true) => format!("{player_name} ({instrument_name})"),
        (false, false) => player_name.to_owned(),
    };
    let default_clefs: Vec<String> = node
        .child("clefs")
        .map(|clefs| {
            clefs
                .items()
                .map(|clef| clef.str("idForTransposingLayouts").unwrap_or("").to_owned())
                .collect()
        })
        .unwrap_or_default();
    let unpitched = default_clefs
        .first()
        .is_some_and(|c| c == "clef.percussion")
        || entity.contains(".unpitched.")
        || entity.starts_with("instrument.kit.");
    let mut transposition = None;
    let mut unrecognized_transposition = None;
    if let Some(text) = node.str("transposition/intervalForTransposingScores") {
        match spelling::transposition(text) {
            Some(Transposition::Known(interval)) => transposition = Some(interval),
            Some(Transposition::Unrecognized(quality)) => {
                unrecognized_transposition = Some(quality);
            }
            None => unrecognized_transposition = Some(text.to_owned()),
        }
    }
    InstrumentInfo {
        name,
        instrument: (!unpitched && !entity.is_empty()).then(|| Instrument {
            sound_id: sound_id(entity),
            source: InstrumentSource::Explicit,
        }),
        unpitched,
        transposition,
        unrecognized_transposition,
        default_clefs,
    }
}

/// Dorico entity IDs follow MusicXML sound IDs closely enough for the
/// orchestral rules once the prefix and the cello's name are normalized.
fn sound_id(entity: &str) -> String {
    let id = entity.strip_prefix("instrument.").unwrap_or(entity);
    match id {
        "strings.violoncello" => "strings.cello".to_owned(),
        _ => id.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_ids_map_to_rule_sound_ids() {
        assert_eq!(sound_id("instrument.strings.violoncello"), "strings.cello");
        assert_eq!(
            sound_id("instrument.brass.trombone.bass"),
            "brass.trombone.bass"
        );
        assert_eq!(sound_id("instrument.wind.flute"), "wind.flute");
    }
}
