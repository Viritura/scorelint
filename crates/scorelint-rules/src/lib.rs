//! Built-in rules implemented exclusively through Scorelint's public API.

mod blank_measures;
mod clefs;
mod instrument;
mod range;
mod rhythm;
mod slurs;
mod spelling;
mod stops;
#[cfg(test)]
mod test_support;
mod ties;
mod trombone;
mod voices;

use scorelint_core::{analyze_with_rules, AnalysisError, Config, Report, Rule, Score};

pub use blank_measures::BlankMeasureRule;
pub use clefs::ClefRule;
pub use instrument::{TransposedKeyRule, TranspositionRule};
pub use range::RangeRule;
pub use rhythm::{BeamRule, MidBarRule, RestGroupingRule};
pub use slurs::SlurTieInteractionRule;
pub use spelling::{ChromaticRule, ChurnRule, MelodicIntervalRule};
pub use stops::StringStopsRule;
pub use ties::TiePitchRule;
pub use trombone::TromboneGlissRule;
pub use voices::{EmptyVoiceRule, SecondaryWithoutPrimaryRule, StrayRestRule};

/// The default rule pack, in diagnostic reporting order.
pub fn builtin_rules() -> Vec<Box<dyn Rule>> {
    vec![
        Box::new(ClefRule),
        Box::new(TranspositionRule),
        Box::new(TransposedKeyRule),
        Box::new(RangeRule),
        Box::new(StringStopsRule),
        Box::new(TromboneGlissRule),
        Box::new(MidBarRule),
        Box::new(BeamRule),
        Box::new(RestGroupingRule),
        Box::new(TiePitchRule),
        Box::new(SlurTieInteractionRule),
        Box::new(ChromaticRule),
        Box::new(ChurnRule),
        Box::new(MelodicIntervalRule),
        Box::new(SecondaryWithoutPrimaryRule),
        Box::new(EmptyVoiceRule),
        Box::new(StrayRestRule),
        Box::new(BlankMeasureRule),
    ]
}

/// Analyze with the default pack. Hosts can instead select or extend
/// [`builtin_rules`] and pass their rules to [`analyze_with_rules`].
pub fn analyze(score: &Score, config: &Config) -> Result<Report, AnalysisError> {
    let rules = builtin_rules();
    let refs: Vec<&dyn Rule> = rules.iter().map(|rule| rule.as_ref()).collect();
    analyze_with_rules(score, config, &refs)
}
