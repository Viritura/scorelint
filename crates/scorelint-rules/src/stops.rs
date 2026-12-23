use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::{Finding, MessageTemplate};
use scorelint_core::model::{EventKind, Fact, Score};

use scorelint_core::{Rule, RuleResult};

pub struct StringStopsRule;
const ID: &str = "orchestral/string-stops";

const NO_FINGERING: MessageTemplate = MessageTemplate::new(
    "noFingering",
    "No fingering was found by the simplified adjacent-string model",
);

fn standard_strings(id: &str) -> Option<&'static [i16]> {
    match id {
        "strings.violin" => Some(&[55, 62, 69, 76]),
        "strings.viola" => Some(&[48, 55, 62, 69]),
        "strings.cello" => Some(&[36, 43, 50, 57]),
        "strings.contrabass" => Some(&[28, 33, 38, 43]),
        _ => None,
    }
}

/// Default first-to-fourth-finger span in semitones. On violin and viola one
/// hand frame covers a perfect fourth, which makes adjacent-string octaves a
/// standard stop; the larger cello and bass fingerboards cover less.
fn standard_spread(id: Option<&str>) -> i16 {
    match id {
        Some("strings.violin" | "strings.viola") => 5,
        _ => 4,
    }
}

fn assignment_exists(pitches: &[i16], strings: &[i16], max_spread: i16) -> bool {
    fn visit(
        pitches: &[i16],
        strings: &[i16],
        max_spread: i16,
        used: &mut Vec<usize>,
        stopped: &mut Vec<i16>,
    ) -> bool {
        if used.len() == pitches.len() {
            let Some(min_string) = used.iter().min() else {
                return true;
            };
            let max_string = used.iter().max().expect("nonempty assignment");
            let adjacent = max_string - min_string + 1 == used.len();
            let span = match (stopped.iter().min(), stopped.iter().max()) {
                (Some(min), Some(max)) => max - min,
                _ => 0,
            };
            return adjacent && span <= max_spread;
        }
        let pitch = pitches[used.len()];
        for (index, open) in strings.iter().enumerate() {
            let position = pitch - open;
            if used.contains(&index) || !(0..=24).contains(&position) {
                continue;
            }
            used.push(index);
            if position > 0 {
                stopped.push(position);
            }
            let possible = visit(pitches, strings, max_spread, used, stopped);
            if position > 0 {
                stopped.pop();
            }
            used.pop();
            if possible {
                return true;
            }
        }
        false
    }
    if pitches.len() > strings.len() {
        return false;
    }
    visit(
        pitches,
        strings,
        max_spread,
        &mut Vec::new(),
        &mut Vec::new(),
    )
}

impl Rule for StringStopsRule {
    fn id(&self) -> &'static str {
        ID
    }

    fn description(&self) -> Option<&'static str> {
        Some("Flags bowed-string chords with no fingering on adjacent strings within the allowed hand stretch.")
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Instrument, Fact::SoundingPitch]
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[NO_FINGERING]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(ID, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let settings = config.part(&part.id);
            let identity = config.instrument(part);
            let configured = settings.and_then(|p| p.open_strings_midi.as_deref());
            let defaults = identity.and_then(|(id, _)| standard_strings(id));
            if configured.is_none() && identity.is_none() {
                result
                    .skipped
                    .push(format!("{}: instrument identity is unknown", part.id));
                continue;
            }
            let Some(strings) = configured.or(defaults) else {
                result.examined += 1;
                continue;
            };
            let max_spread = settings
                .and_then(|p| p.max_stopped_spread)
                .unwrap_or_else(|| standard_spread(identity.map(|(id, _)| id)));
            result.examined += 1;
            for event in part.measures.iter().flat_map(|m| &m.events) {
                if event.kind != EventKind::Notes || event.notes.len() < 2 {
                    continue;
                }
                if event.arpeggiated {
                    result.skipped.push(format!(
                        "{}: arpeggiated chords are not checked as sustained stops",
                        part.id
                    ));
                    continue;
                }
                if event
                    .notes
                    .iter()
                    .any(|note| note.location.staff != Some(event.staff))
                {
                    result.skipped.push(format!(
                        "{}: cross-staff chords are not checked as single-player stops",
                        part.id
                    ));
                    continue;
                }
                let pitches: Option<Vec<_>> =
                    event.notes.iter().map(|note| note.sounding_midi).collect();
                let Some(pitches) = pitches else {
                    result.skipped.push(format!(
                        "{}: a chord has an unavailable sounding pitch",
                        part.id
                    ));
                    continue;
                };
                if assignment_exists(&pitches, strings, max_spread) {
                    continue;
                }
                let mut finding = Finding::from_fixed_template(
                    ID,
                    "playability",
                    &NO_FINGERING,
                    event.location.clone(),
                );
                finding.assumptions.push(format!(
                    "single player; open strings {strings:?}; stopped-position spread at most {max_spread} semitones"
                ));
                finding.assumptions.push(
                    "does not model divisi, rolled chords, scordatura beyond configured tuning, harmonics, or special techniques"
                        .to_owned(),
                );
                if let Some((_, source)) = identity {
                    finding.assumptions.push(source.to_owned());
                }
                result.findings.push(finding);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_open_double_stops_and_rejects_nonadjacent_open_strings() {
        let violin = [55, 62, 69, 76];
        assert!(assignment_exists(&[55, 62], &violin, 4));
        assert!(!assignment_exists(&[55, 100], &violin, 4));
        assert!(assignment_exists(&[55, 62, 69], &violin, 4));
    }

    #[test]
    fn allows_adjacent_string_octaves_on_violin() {
        let violin = [55, 62, 69, 76];
        let spread = standard_spread(Some("strings.violin"));
        assert!(assignment_exists(&[65, 77], &violin, spread));
        assert!(!assignment_exists(&[65, 79], &violin, spread));
    }

    #[test]
    fn allows_open_strings_without_counting_them_as_hand_span() {
        assert!(assignment_exists(&[62, 81], &[55, 62, 69, 76], 4));
    }
}
