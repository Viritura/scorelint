//! Format-independent score model, diagnostics, and musical checks.

pub mod clef;
pub mod config;
pub mod diagnostic;
pub mod instrument;
pub mod model;
pub mod pitch;
pub mod plugin;
pub mod presets;
pub mod rules;

pub use config::{Config, Level, PartConfig, PluginConfig, RuleSetting};
pub use diagnostic::{Coverage, CoverageStatus, Finding, Report, Severity, Suggestion};
pub use model::{Fact, Limitation, Score, SourceLocation, Time};
pub use rules::{analyze, builtin_rules, AnalysisError, Rule, RuleResult};
