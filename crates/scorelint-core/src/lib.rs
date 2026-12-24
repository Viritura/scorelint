//! Format-independent score model, configuration, diagnostics, and rule engine.

pub mod clef;
pub mod config;
pub mod diagnostic;
pub mod fix;
pub mod instrument;
pub mod model;
pub mod pitch;
pub mod plugin;
pub mod presets;
pub mod rest_grouping;
pub mod rules;

pub use config::{Config, Level, PartConfig, PluginConfig, RuleSetting};
pub use diagnostic::{
    Confidence, Coverage, CoverageStatus, Finding, MessageTemplate, Report, Severity, Suggestion,
    SCHEMA_VERSION,
};
pub use model::{Fact, Limitation, Score, SourceLocation, Time};
pub use rules::{analyze_with_rules, AnalysisError, Rule, RuleResult};
