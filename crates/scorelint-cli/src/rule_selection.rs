//! `--rule` narrows a run to the named built-in or external rules.

use std::collections::BTreeSet;

use scorelint_core::{Config, Rule};

/// Rules to run and the configuration reduced to them. With no selection, every
/// rule runs and the configuration is unchanged.
pub fn select(
    rules: Vec<Box<dyn Rule>>,
    mut config: Config,
    selection: &[String],
) -> Result<(Vec<Box<dyn Rule>>, Config), String> {
    if selection.is_empty() {
        return Ok((rules, config));
    }
    // Validate the whole configuration first, so selecting a rule never hides a
    // mistake in settings that a full run would report.
    let builtin_ids: Vec<&str> = rules.iter().map(|rule| rule.id()).collect();
    config
        .validate(&builtin_ids)
        .map_err(|error| error.to_string())?;
    let selected: BTreeSet<&str> = selection.iter().map(String::as_str).collect();
    let unknown: Vec<&str> = selected
        .iter()
        .copied()
        .filter(|id| !builtin_ids.contains(id) && !config.plugins.contains_key(*id))
        .collect();
    if !unknown.is_empty() {
        let mut known: Vec<&str> = builtin_ids.clone();
        known.extend(config.plugins.keys().map(String::as_str));
        return Err(format!(
            "unknown rule {}; expected one of {}",
            unknown
                .iter()
                .map(|id| format!("{id:?}"))
                .collect::<Vec<_>>()
                .join(", "),
            known.join(", ")
        ));
    }
    let keep = |id: &str| selected.contains(id);
    config.rules.retain(|id, _| keep(id));
    config.plugins.retain(|id, _| keep(id));
    config.ignore.retain(|entry| keep(&entry.rule));
    for part in config.parts.values_mut() {
        part.rules.retain(|id, _| keep(id));
    }
    let rules = rules.into_iter().filter(|rule| keep(rule.id())).collect();
    Ok((rules, config))
}
