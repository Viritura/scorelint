mod configuration;
mod discovery;
mod external_rules;
mod fix;
mod output;
mod rule_selection;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use scorelint_core::{
    analyze_with_rules, Confidence, CoverageStatus, Report, Rule, Score, Severity,
};
use scorelint_rules::builtin_rules;
use serde::Serialize;

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Text,
    Json,
    Sarif,
}

#[derive(Parser)]
#[command(
    version,
    subcommand_negates_reqs = true,
    args_conflicts_with_subcommands = true,
    about = "Analyze musical content in MNX, MusicXML, MuseScore 4.4+, and Dorico scores"
)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    /// Scores or directories to analyze (.mnx, .musicxml, .xml, .mxl, .mscz,
    /// .mscx, or .dorico). Directories are searched recursively.
    #[arg(required = true, value_name = "SCORE")]
    scores: Vec<PathBuf>,
    #[command(flatten)]
    analysis: Analysis,
    /// Return a nonzero status when any enabled rule is partially or not checked.
    #[arg(long)]
    strict: bool,
    /// Select the output representation.
    #[arg(short, long, value_enum, default_value_t = Format::Text)]
    format: Format,
    /// Show full finding details in text output. JSON and SARIF are unchanged.
    #[arg(short, long)]
    verbose: bool,
    /// Print the parsed analysis model as JSON instead of analyzing it.
    #[arg(long, hide = true)]
    dump_model: bool,
}

/// Options that choose which rules run and how, shared by linting and fixing.
#[derive(clap::Args)]
struct Analysis {
    /// Select a project configuration instead of searching parent directories.
    #[arg(short, long, value_name = "JSON")]
    config: Option<PathBuf>,
    /// Extend a built-in preset (scorelint:NAME) or local JSON config. Repeat to compose.
    #[arg(long = "extends", value_name = "PRESET_OR_PATH")]
    extensions: Vec<String>,
    /// Ignore score-specific sidecars.
    #[arg(long)]
    no_sidecar: bool,
    /// Run only these rules, given as repeated flags or a comma-separated list,
    /// such as `--rule harp/glissando-style,orchestral/range`.
    #[arg(long = "rule", value_name = "ID", value_delimiter = ',')]
    rules: Vec<String>,
    /// Execute configured external commands. Only use with trusted configuration.
    #[arg(long)]
    allow_plugins: bool,
    /// Hide findings whose rule rates them below this confidence.
    #[arg(long, value_enum, value_name = "LEVEL")]
    min_confidence: Option<MinConfidence>,
}

#[derive(Subcommand)]
enum Command {
    /// Create a scorelint.json file in the current directory.
    Init {
        /// Built-in preset to reference.
        #[arg(long, default_value = scorelint_core::presets::DEFAULT)]
        preset: String,
        /// Overwrite an existing scorelint.json.
        #[arg(long)]
        force: bool,
    },
    /// Apply the edits that enabled rules propose, where a writer for the
    /// score's format can apply them safely. MNX and uncompressed MusicXML
    /// files can be written.
    Fix {
        /// Scores or directories to fix. Directories are searched recursively.
        #[arg(required = true, value_name = "SCORE")]
        scores: Vec<PathBuf>,
        #[command(flatten)]
        analysis: Analysis,
        /// Show the changes that would be made without writing any file.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum MinConfidence {
    Low,
    Medium,
    High,
}

impl From<MinConfidence> for Confidence {
    fn from(level: MinConfidence) -> Self {
        match level {
            MinConfidence::Low => Self::Low,
            MinConfidence::Medium => Self::Medium,
            MinConfidence::High => Self::High,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileReport {
    path: String,
    report: Report,
    /// Beat position of each finding, for compact text output.
    #[serde(skip)]
    beats: Vec<Option<String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    schema_version: u32,
    files: Vec<FileReport>,
}

fn text(source: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(source).map_err(|_| "the file is not valid UTF-8".to_owned())
}

fn parse(path: &std::path::Path, source: &[u8]) -> Result<Score, String> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "mnx" => scorelint_mnx::parse(text(source)?).map_err(|error| error.to_string()),
        "musicxml" | "xml" => {
            scorelint_musicxml::parse(text(source)?).map_err(|error| error.to_string())
        }
        "mscx" => {
            // MuseScore's uncompressed folder format saves the style beside the score.
            let style_path = path.with_file_name("score_style.mss");
            let result = match fs::read_to_string(&style_path) {
                Ok(style) => scorelint_musescore::parse_mscx_with_style(text(source)?, &style),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    scorelint_musescore::parse_mscx(text(source)?)
                }
                Err(error) => return Err(format!("cannot read {}: {error}", style_path.display())),
            };
            result.map_err(|error| error.to_string())
        }
        "mscz" => {
            let name = path.file_name().and_then(|name| name.to_str());
            scorelint_musescore::parse_mscz(source, name).map_err(|error| error.to_string())
        }
        "dorico" => scorelint_dorico::parse_dorico(source).map_err(|error| error.to_string()),
        "mxl" => scorelint_musicxml::parse_mxl(source).map_err(|error| error.to_string()),
        _ => Err(
            "unsupported file extension; expected .mnx, .musicxml, .xml, .mxl, .mscz, .mscx, or .dorico"
                .to_owned(),
        ),
    }
}

/// Run the selected rules over a parsed score, applying ignores and the
/// confidence floor.
fn analyze(path: &Path, score: &Score, analysis: &Analysis) -> Result<Report, String> {
    let config = configuration::load(
        path,
        analysis.config.as_deref(),
        !analysis.no_sidecar,
        &analysis.extensions,
    )?;
    let (rules, config) = rule_selection::select(builtin_rules(), config, &analysis.rules)?;
    let rules: Vec<&dyn Rule> = rules.iter().map(|rule| rule.as_ref()).collect();
    let mut report =
        analyze_with_rules(score, &config, &rules).map_err(|error| error.to_string())?;
    if analysis.allow_plugins {
        external_rules::run(score, &config, &mut report)?;
    } else {
        scorelint_core::plugin::mark_unavailable(
            score,
            &config,
            &mut report,
            "External rules require explicit --allow-plugins trust",
        );
    }
    scorelint_core::rules::apply_ignores(score, &config, &mut report);
    if let Some(floor) = analysis.min_confidence.map(Confidence::from) {
        let before = report.findings.len();
        report
            .findings
            .retain(|finding| finding.confidence.is_none_or(|level| level >= floor));
        report.below_min_confidence += before - report.findings.len();
    }
    Ok(report)
}

/// Analyze one score, or print its model when `--dump-model` is set.
fn lint(path: &Path, args: &Args) -> Result<Option<FileReport>, String> {
    let source = fs::read(path).map_err(|error| format!("cannot read: {error}"))?;
    let score = parse(path, &source)?;
    if args.dump_model {
        println!(
            "{}",
            serde_json::to_string(&score).map_err(|error| error.to_string())?
        );
        return Ok(None);
    }
    let report = analyze(path, &score, &args.analysis)?;
    let beats = report
        .findings
        .iter()
        .map(|finding| output::beat(&score, &finding.location))
        .collect();
    Ok(Some(FileReport {
        path: path.to_string_lossy().into_owned(),
        report,
        beats,
    }))
}

fn fails(report: &Report, strict: bool) -> bool {
    report
        .findings
        .iter()
        .any(|finding| finding.severity == Severity::Error)
        || (strict
            && (!report.unmatched_ignores.is_empty()
                || report.coverage.iter().any(|entry| {
                    matches!(
                        entry.status,
                        CoverageStatus::Partial | CoverageStatus::NotChecked
                    )
                })))
}

/// A score that cannot be read or analyzed is reported, and the remaining
/// scores are still analyzed; the run then exits with status 2.
fn run(args: Args) -> Result<ExitCode, String> {
    if let Some(Command::Init { preset, force }) = &args.command {
        configuration::init(preset, *force)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(Command::Fix {
        scores,
        analysis,
        dry_run,
    }) = &args.command
    {
        return fix::run(&discovery::expand(scores)?, analysis, *dry_run);
    }
    let paths = discovery::expand(&args.scores)?;
    let mut files = Vec::new();
    let mut errors = 0;
    for path in &paths {
        match lint(path, &args) {
            Ok(Some(file)) => files.push(file),
            Ok(None) => {}
            Err(error) => {
                eprintln!("scorelint: {}: {error}", path.display());
                errors += 1;
            }
        }
    }
    if args.dump_model {
        return Ok(ExitCode::from(if errors > 0 { 2 } else { 0 }));
    }
    let failed = files.iter().any(|file| fails(&file.report, args.strict));
    let output = Output {
        schema_version: scorelint_core::SCHEMA_VERSION,
        files,
    };
    match args.format {
        Format::Text => output::text(&output, args.verbose),
        Format::Json => println!(
            "{}",
            serde_json::to_string_pretty(&output).map_err(|error| error.to_string())?
        ),
        Format::Sarif => println!(
            "{}",
            serde_json::to_string_pretty(&output::sarif(&output))
                .map_err(|error| error.to_string())?
        ),
    }
    Ok(ExitCode::from(match (errors, failed) {
        (0, false) => 0,
        (0, true) => 1,
        _ => 2,
    }))
}

fn main() -> ExitCode {
    run(Args::parse()).unwrap_or_else(|error| {
        eprintln!("scorelint: {error}");
        ExitCode::from(2)
    })
}
