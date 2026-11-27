use std::io::{self, Write};
use std::process::ExitCode;

use scorelint_core::diagnostic::{CoverageStatus, Finding};
use scorelint_core::model::Fact;
use scorelint_core::plugin::{PluginRequest, PluginResponse, API_VERSION};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Options {
    threshold_midi: i16,
}

impl Default for Options {
    fn default() -> Self {
        Self { threshold_midi: 84 }
    }
}

fn run() -> Result<(), String> {
    let request: PluginRequest =
        serde_json::from_reader(io::stdin()).map_err(|error| error.to_string())?;
    if request.api_version != API_VERSION {
        return Err(format!(
            "unsupported protocol version {}",
            request.api_version
        ));
    }
    let options: Options = if request.options.is_null() {
        Options::default()
    } else {
        serde_json::from_value(request.options).map_err(|error| error.to_string())?
    };
    if !(0..=127).contains(&options.threshold_midi) {
        return Err("thresholdMidi must be between 0 and 127".to_owned());
    }
    let mut findings = Vec::new();
    let mut unavailable = request
        .score
        .limitations
        .iter()
        .any(|entry| entry.fact == Fact::SoundingPitch);
    for part in &request.score.parts {
        for note in part
            .measures
            .iter()
            .flat_map(|m| &m.events)
            .flat_map(|e| &e.notes)
        {
            let Some(midi) = note.sounding_midi else {
                unavailable = true;
                continue;
            };
            if midi > options.threshold_midi {
                findings.push(Finding::new(
                    &request.rule_id,
                    "example",
                    format!(
                        "Sounding pitch {midi} exceeds the example threshold {}",
                        options.threshold_midi
                    ),
                    note.location.clone(),
                ));
            }
        }
    }
    let response = PluginResponse {
        api_version: API_VERSION,
        findings,
        status: if unavailable {
            CoverageStatus::Partial
        } else {
            CoverageStatus::Checked
        },
        reasons: if unavailable {
            vec!["Some sounding pitches are unavailable".to_owned()]
        } else {
            Vec::new()
        },
    };
    serde_json::to_writer(io::stdout().lock(), &response).map_err(|error| error.to_string())?;
    io::stdout()
        .write_all(b"\n")
        .map_err(|error| error.to_string())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("scorelint-example-plugin: {error}");
            ExitCode::FAILURE
        }
    }
}
