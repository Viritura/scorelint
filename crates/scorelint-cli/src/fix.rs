//! `scorelint fix` hands the edits that rules propose to a writer for the
//! score's format, then writes the result unless `--dry-run` is set.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use scorelint_core::diagnostic::SemanticEdit;
use scorelint_core::fix::{Change, ChangeStatus, Rewrite};
use scorelint_core::{Finding, Report};

use crate::output::compact_location;
use crate::{analyze, parse, text, Analysis};

fn action(edit: &SemanticEdit) -> &'static str {
    match edit {
        SemanticEdit::FillMeasureRests { .. } => "add a whole-measure rest",
        SemanticEdit::Respell { .. } => "respell the note",
        SemanticEdit::MoveSlurEnd { .. } => "move the slur end",
    }
}

/// Report every target of every edit as skipped, for formats without a writer.
fn unsupported(edits: &[SemanticEdit], format: &str) -> Vec<Change> {
    let reason = format!("no writer for {format} sources yet");
    edits
        .iter()
        .enumerate()
        .flat_map(|(index, edit)| {
            let targets = match edit {
                SemanticEdit::FillMeasureRests { measures, .. } => measures.clone(),
                SemanticEdit::Respell { location, .. }
                | SemanticEdit::MoveSlurEnd { location, .. } => vec![location.clone()],
            };
            targets
                .into_iter()
                .map(|location| Change::skipped(index, location, reason.clone()))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Replace `path` through a sibling temporary file, so an interrupted write
/// never leaves a truncated score.
fn replace(path: &Path, contents: &[u8]) -> Result<(), String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = path.with_file_name(format!(".{name}.scorelint-fix"));
    fs::write(&temporary, contents)
        .and_then(|()| fs::rename(&temporary, path))
        .map_err(|error| {
            let _ = fs::remove_file(&temporary);
            format!("cannot write: {error}")
        })
}

fn fix_file(path: &Path, analysis: &Analysis, dry_run: bool) -> Result<(), String> {
    let source = fs::read(path).map_err(|error| format!("cannot read: {error}"))?;
    let score = parse(path, &source)?;
    let report: Report = analyze(path, &score, analysis)?;
    let (proposed, unproposed): (Vec<&Finding>, Vec<&Finding>) =
        report.findings.iter().partition(|finding| {
            finding
                .suggestion
                .as_ref()
                .is_some_and(|suggestion| suggestion.edit.is_some())
        });
    let edits: Vec<SemanticEdit> = proposed
        .iter()
        .filter_map(|finding| finding.suggestion.as_ref()?.edit.clone())
        .collect();
    println!("{} ({})", path.display(), report.source_format);
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let rewrite = if edits.is_empty() {
        None
    } else {
        Some(match extension.as_str() {
            "mnx" => {
                scorelint_mnx::fix::apply(text(&source)?, &edits).map_err(|e| e.to_string())?
            }
            "musicxml" | "xml" => {
                scorelint_musicxml::fix::apply(text(&source)?, &edits).map_err(|e| e.to_string())?
            }
            _ => Rewrite {
                source: source.clone(),
                changes: unsupported(
                    &edits,
                    if extension == "mxl" {
                        "compressed MusicXML (.mxl)"
                    } else {
                        &report.source_format
                    },
                ),
            },
        })
    };
    let applied = rewrite.as_ref().map_or(0, Rewrite::applied);
    for change in rewrite.iter().flat_map(|rewrite| &rewrite.changes) {
        let finding = proposed[change.edit];
        let at = compact_location(&change.location, None);
        match &change.status {
            ChangeStatus::Applied => println!(
                "  {} [{}] {at}: {}",
                if dry_run { "Would apply" } else { "Applied" },
                finding.rule_id,
                action(&edits[change.edit])
            ),
            ChangeStatus::Skipped { reason } => {
                println!("  Skipped [{}] {at}: {reason}", finding.rule_id);
            }
        }
    }
    if let Some(rewrite) = rewrite.as_ref().filter(|_| applied > 0 && !dry_run) {
        replace(path, &rewrite.source)?;
    }
    let skipped = rewrite.as_ref().map_or(0, |r| r.changes.len()) - applied;
    let verb = if dry_run {
        "would be applied"
    } else {
        "applied"
    };
    if rewrite.is_some() {
        println!("  {applied} changes {verb}, {skipped} skipped");
    } else {
        println!("  No edits proposed");
    }
    if !unproposed.is_empty() {
        println!(
            "  {} findings without a proposed edit were left for review",
            unproposed.len()
        );
    }
    Ok(())
}

/// Fix each score in turn. A score that cannot be read or written is reported
/// and the rest are still processed; the run then exits with status 2.
pub fn run(paths: &[PathBuf], analysis: &Analysis, dry_run: bool) -> Result<ExitCode, String> {
    let mut errors = 0;
    for path in paths {
        if let Err(error) = fix_file(path, analysis, dry_run) {
            eprintln!("scorelint: {}: {error}", path.display());
            errors += 1;
        }
    }
    Ok(ExitCode::from(if errors > 0 { 2 } else { 0 }))
}
