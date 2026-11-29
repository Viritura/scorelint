//! Built-in rules implemented exclusively through Scorelint's public API.

mod clefs;
mod harp;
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

pub use clefs::ClefRule;
pub use harp::HarpGlissandoStyleRule;
pub use instrument::{TransposedKeyRule, TranspositionRule};
pub use range::RangeRule;
pub use rhythm::{BeamRule, MidBarRule};
pub use slurs::StringSlurTenutoRule;
pub use spelling::{ChromaticRule, ChurnRule, MelodicIntervalRule};
pub use stops::StringStopsRule;
pub use ties::TiePitchRule;
pub use trombone::TromboneGlissRule;
pub use voices::{SecondaryWithoutPrimaryRule, StrayRestRule};

/// The default rule pack, in diagnostic reporting order.
pub fn builtin_rules() -> Vec<Box<dyn Rule>> {
    vec![
        Box::new(ClefRule),
        Box::new(TranspositionRule),
        Box::new(TransposedKeyRule),
        Box::new(RangeRule),
        Box::new(StringStopsRule),
        Box::new(StringSlurTenutoRule),
        Box::new(HarpGlissandoStyleRule),
        Box::new(TromboneGlissRule),
        Box::new(MidBarRule),
        Box::new(BeamRule),
        Box::new(TiePitchRule),
        Box::new(ChromaticRule),
        Box::new(ChurnRule),
        Box::new(MelodicIntervalRule),
        Box::new(SecondaryWithoutPrimaryRule),
        Box::new(StrayRestRule),
    ]
}

/// Analyze with the default pack. Hosts can instead select or extend
/// [`builtin_rules`] and pass their rules to [`analyze_with_rules`].
pub fn analyze(score: &Score, config: &Config) -> Result<Report, AnalysisError> {
    let rules = builtin_rules();
    let refs: Vec<&dyn Rule> = rules.iter().map(|rule| rule.as_ref()).collect();
    analyze_with_rules(score, config, &refs)
}
