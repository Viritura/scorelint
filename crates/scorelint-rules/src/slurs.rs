use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::Value;

use scorelint_core::diagnostic::{Confidence, Finding, MessageTemplate, SemanticEdit, Suggestion};
use scorelint_core::model::{Event, Fact, Note, Score, SourceLocation, Tie};
use scorelint_core::rules::validate_typed;
use scorelint_core::{Config, Level, Rule, RuleResult};

pub struct SlurTieInteractionRule;

const ID: &str = "slur/tie-interaction";

const CHORD_TIED_FROM_EARLIER: MessageTemplate = MessageTemplate::new(
    "chordTiedFromEarlier",
    "A phrase slur targets a chord with a note tied from an earlier note; review the intended ending",
);
const ENDS_AFTER_TIE_START: MessageTemplate = MessageTemplate::new(
    "endsAfterTieStart",
    "A phrase slur ends after the first note of its target note's tie chain",
);
const CHORD_TIED_BEYOND: MessageTemplate = MessageTemplate::new(
    "chordTiedBeyond",
    "A phrase slur targets a chord with a note tied beyond the slur endpoint; review the intended ending",
);
const ENDS_BEFORE_TIE_END: MessageTemplate = MessageTemplate::new(
    "endsBeforeTieEnd",
    "A phrase slur ends before the end of its target note's tie chain",
);

#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Endpoint {
    TieStart,
    #[default]
    TieEnd,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    endpoint: Endpoint,
}

struct Chain<'a> {
    continues: bool,
    last: Option<(&'a Event, &'a Note)>,
}

fn forward(from: &SourceLocation, to: &SourceLocation) -> bool {
    match (from.measure_index, from.offset, to.measure_index, to.offset) {
        (Some(a), Some(x), Some(b), Some(y)) => (b, y) > (a, x),
        _ => false,
    }
}

fn chain_end<'a>(
    start: &SourceLocation,
    outgoing: &BTreeMap<&str, Vec<&Tie>>,
    notes: &BTreeMap<&str, (&'a Event, &'a Note)>,
    reverse: bool,
) -> Chain<'a> {
    let mut current = start;
    let mut visited = BTreeSet::new();
    let mut continues = false;
    loop {
        if !visited.insert(current.selector.as_str()) {
            return Chain {
                continues,
                last: None,
            };
        }
        let Some(edges) = outgoing.get(current.selector.as_str()) else {
            return Chain {
                continues,
                last: notes.get(current.selector.as_str()).copied(),
            };
        };
        let [tie] = edges.as_slice() else {
            return Chain {
                continues: continues
                    || edges.iter().any(|tie| {
                        tie.ordinary
                            && forward(&tie.location, &tie.target)
                            && tie.start_midi.is_some()
                            && tie.start_midi == tie.end_midi
                    }),
                last: None,
            };
        };
        if !tie.ordinary
            || !forward(&tie.location, &tie.target)
            || tie.start_midi.is_none()
            || tie.start_midi != tie.end_midi
        {
            return Chain {
                continues,
                last: None,
            };
        }
        continues = true;
        current = if reverse { &tie.location } else { &tie.target };
    }
}

impl Rule for SlurTieInteractionRule {
    fn id(&self) -> &'static str {
        ID
    }

    fn description(&self) -> Option<&'static str> {
        Some("Checks whether phrase slurs end on the first or last tied note as configured.")
    }

    fn fixable(&self) -> bool {
        true
    }

    fn default_level(&self) -> Level {
        Level::Off
    }

    fn validate_options(&self, options: &Value) -> Result<(), String> {
        validate_typed::<Options>(options)
    }

    fn required_facts(&self) -> &'static [Fact] {
        &[Fact::Slurs, Fact::Ties, Fact::TieEndpoints]
    }

    fn messages(&self) -> &'static [MessageTemplate] {
        &[
            CHORD_TIED_FROM_EARLIER,
            ENDS_AFTER_TIE_START,
            CHORD_TIED_BEYOND,
            ENDS_BEFORE_TIE_END,
        ]
    }

    fn check(&self, score: &Score, config: &Config) -> RuleResult {
        let mut result = RuleResult::default();
        for part in &score.parts {
            if config.level(ID, Some(&part.id), self.default_level()) == Level::Off {
                continue;
            }
            let Some(slurs) = &part.slurs else {
                result.skipped.push(format!(
                    "{}: authored slur endpoints are not available from this reader",
                    part.id
                ));
                continue;
            };
            result.examined += 1;
            let notes: BTreeMap<_, _> = part
                .measures
                .iter()
                .flat_map(|measure| &measure.events)
                .flat_map(|event| {
                    event
                        .notes
                        .iter()
                        .map(move |note| (note.location.selector.as_str(), (event, note)))
                })
                .collect();
            let options: Options = config.options(ID, Some(&part.id));
            let reverse = matches!(options.endpoint, Endpoint::TieStart);
            let mut links: BTreeMap<&str, Vec<&Tie>> = BTreeMap::new();
            for tie in &part.ties {
                let location = if reverse { &tie.target } else { &tie.location };
                links.entry(&location.selector).or_default().push(tie);
            }
            let complete_ties = !score.limitations.iter().any(|limit| {
                self.required_facts().contains(&limit.fact)
                    && limit.part_id.as_ref().is_none_or(|id| id == &part.id)
            });
            for slur in slurs {
                if slur.grace_to_principal {
                    continue;
                }
                let chains: Vec<_> = slur
                    .end_notes
                    .iter()
                    .map(|note| chain_end(note, &links, &notes, reverse))
                    .collect();
                if chains.iter().any(|chain| chain.last.is_none()) {
                    result.skipped.push(format!(
                        "{}: a slur target's tie chain is incomplete, branching, nonordinary, or not forward",
                        part.id
                    ));
                }
                if !chains.iter().any(|chain| chain.continues) {
                    continue;
                }
                let ambiguous = chains.len() != 1;
                let mut finding = Finding::from_fixed_template(
                    ID,
                    "notation",
                    match (reverse, ambiguous) {
                        (true, true) => &CHORD_TIED_FROM_EARLIER,
                        (true, false) => &ENDS_AFTER_TIE_START,
                        (false, true) => &CHORD_TIED_BEYOND,
                        (false, false) => &ENDS_BEFORE_TIE_END,
                    },
                    slur.location.clone(),
                );
                finding.confidence = Some(if ambiguous {
                    Confidence::Low
                } else {
                    Confidence::Medium
                });
                let position = if reverse { "first" } else { "last" };
                finding.assumptions.push(format!(
                    "The configured house style ends phrase slurs on the {position} note of a tie chain"
                ));
                finding.related_locations.extend(slur.end_notes.clone());
                if let [Chain {
                    continues: true,
                    last: Some((event, note)),
                }] = chains.as_slice()
                {
                    finding.related_locations.push(note.location.clone());
                    if !reverse && complete_ties && event.id.is_some() && note.id.is_some() {
                        finding.suggestion = Some(Suggestion {
                            description: "Move the slur endpoint to the last tied note (MNX target/endNote); review before applying".to_owned(),
                            edit: Some(SemanticEdit::MoveSlurEnd {
                                location: slur.location.clone(),
                                target: Box::new(event.location.clone()),
                                end_note: Box::new(note.location.clone()),
                            }),
                        });
                    }
                }
                result.findings.push(finding);
            }
        }
        result
    }
}
