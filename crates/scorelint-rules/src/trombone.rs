use scorelint_core::config::{Config, Level};
use scorelint_core::diagnostic::{Finding, MessageTemplate};
use scorelint_core::model::{Fact, Score};

use scorelint_core::{Rule, RuleResult};

pub struct TromboneGlissRule;
const ID: &str = "orchestral/trombone-glissando";

const NO_SLIDE_PATH: MessageTemplate = MessageTemplate::new(
    "noSlidePath",
    "No ordinary single-partial slide path was found from MIDI {{start}} to {{end}}",
);

/// Approximate equal-tempered partials, with separate slide paths for each tubing.
fn ordinary_slide_path(start: i16, end: i16, f_attachment: bool) -> bool {
    const PARTIALS: [i16; 11] = [12, 19, 24, 28, 31, 34, 36, 38, 40, 42, 43];
    let tubes: &[i16] = if f_attachment { &[34, 29] } else { &[34] };
    tubes.iter().any(|fundamental| {
        PARTIALS.iter().any(|partial| {
            let first = fundamental + partial;
            (first - 6..=first).contains(&start) && (first - 6..=first).contains(&end)
        })
    })
}

impl Rule for TromboneGlissRule {
    fn id(&self) -> &'static str {
        ID
    }

    fn description(&self) -> Option<&'static str> {
        Some("Flags tenor trombone glissandos with no standard slide path on a single partial.")
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Instrument, Fact::SoundingPitch, Fact::Glissandi]
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[NO_SLIDE_PATH]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(ID, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            if part.glissandi.is_empty() {
                result.examined += 1;
                continue;
            }
            let Some((instrument, source)) = config.instrument(part) else {
                result.skipped.push(format!(
                    "{}: cannot check glissandi without an instrument identity",
                    part.id
                ));
                continue;
            };
            result.examined += 1;
            if !matches!(instrument, "brass.trombone" | "brass.trombone.tenor") {
                continue;
            }
            let configured = config.part(&part.id).and_then(|p| p.trombone_f_attachment);
            let has_f = configured.unwrap_or(true);
            for gliss in &part.glissandi {
                if ordinary_slide_path(gliss.start_midi, gliss.end_midi, has_f) {
                    continue;
                }
                let mut finding = Finding::from_template(
                    ID,
                    "playability",
                    &NO_SLIDE_PATH,
                    [
                        ("start", gliss.start_midi.to_string()),
                        ("end", gliss.end_midi.to_string()),
                    ],
                    gliss.location.clone(),
                );
                finding.related_locations.push(gliss.target.clone());
                finding.assumptions.push(format!(
                    "approximate tenor trombone partials; F attachment {}",
                    if has_f { "considered" } else { "not used" }
                ));
                finding.assumptions.push(
                    "does not model lip effects, valve changes, alternate instruments, or special techniques"
                        .to_owned(),
                );
                finding.assumptions.push(source.to_owned());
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
    fn checks_same_partial_not_only_interval_size() {
        assert!(ordinary_slide_path(58, 52, false));
        assert!(!ordinary_slide_path(58, 50, false));
    }

    #[test]
    fn f_attachment_adds_a_separate_tube() {
        assert!(!ordinary_slide_path(51, 57, false));
        assert!(ordinary_slide_path(51, 57, true));
    }
}
