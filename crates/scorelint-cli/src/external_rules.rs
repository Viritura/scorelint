use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use scorelint_core::config::Level;
use scorelint_core::diagnostic::{Coverage, CoverageStatus, Report};
use scorelint_core::model::Score;
use scorelint_core::plugin::{enabled, PluginRequest, PluginResponse, API_VERSION};
use scorelint_core::{Config, PluginConfig};
use wait_timeout::ChildExt;

const TIMEOUT: Duration = Duration::from_secs(30);
const PIPE_TIMEOUT: Duration = Duration::from_secs(2);
const OUTPUT_LIMIT: usize = 8 * 1024 * 1024;

fn read_pipe(mut pipe: impl Read) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    pipe.by_ref()
        .take(OUTPUT_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > OUTPUT_LIMIT {
        return Err("output exceeded the 8 MiB limit".to_owned());
    }
    Ok(bytes)
}

fn execute(plugin: &PluginConfig, request: &PluginRequest) -> Result<PluginResponse, String> {
    let input = serde_json::to_vec(request).map_err(|error| error.to_string())?;
    let mut child = Command::new(&plugin.command)
        .args(&plugin.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot start {:?}: {error}", plugin.command))?;
    let mut stdin = child.stdin.take().ok_or("cannot open plugin stdin")?;
    let stdout = child.stdout.take().ok_or("cannot open plugin stdout")?;
    let stderr = child.stderr.take().ok_or("cannot open plugin stderr")?;
    let (writer_tx, writer_rx) = mpsc::channel();
    let (stdout_tx, stdout_rx) = mpsc::channel();
    let (stderr_tx, stderr_rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = writer_tx.send(stdin.write_all(&input));
    });
    thread::spawn(move || {
        let _ = stdout_tx.send(read_pipe(stdout));
    });
    thread::spawn(move || {
        let _ = stderr_tx.send(read_pipe(stderr));
    });

    let status = match child
        .wait_timeout(TIMEOUT)
        .map_err(|error| error.to_string())?
    {
        Some(status) => status,
        None => {
            child
                .kill()
                .map_err(|error| format!("cannot stop timed-out plugin: {error}"))?;
            child
                .wait()
                .map_err(|error| format!("cannot reap timed-out plugin: {error}"))?;
            return Err("plugin timed out after 30 seconds".to_owned());
        }
    };
    let receive = |name, result: Result<Result<Vec<u8>, String>, _>| {
        result
            .map_err(|error| format!("{name} did not close: {error}"))?
            .map_err(|error| format!("{name}: {error}"))
    };
    let out = receive("stdout", stdout_rx.recv_timeout(PIPE_TIMEOUT))?;
    let err = receive("stderr", stderr_rx.recv_timeout(PIPE_TIMEOUT))?;
    if !status.success() {
        return Err(format!(
            "plugin exited with {status}: {}",
            String::from_utf8_lossy(&err).trim()
        ));
    }
    if !err.is_empty() {
        eprintln!(
            "scorelint: plugin {:?}: {}",
            request.rule_id,
            String::from_utf8_lossy(&err).trim()
        );
    }
    writer_rx
        .recv_timeout(PIPE_TIMEOUT)
        .map_err(|error| format!("plugin stdin did not close: {error}"))?
        .map_err(|error| format!("cannot send plugin request: {error}"))?;
    serde_json::from_slice(&out).map_err(|error| format!("invalid plugin response: {error}"))
}

pub fn run(score: &Score, config: &Config, report: &mut Report) -> Result<(), String> {
    for (id, plugin) in &config.plugins {
        if !enabled(score, config, id) {
            report.coverage.push(Coverage {
                rule_id: id.clone(),
                status: CoverageStatus::Disabled,
                reasons: Vec::new(),
            });
            continue;
        }
        let request = PluginRequest {
            api_version: API_VERSION,
            rule_id: id.clone(),
            score: score.clone(),
            options: plugin.options.clone(),
        };
        let response =
            execute(plugin, &request).map_err(|error| format!("plugin {id:?}: {error}"))?;
        if response.api_version != API_VERSION {
            return Err(format!(
                "plugin {id:?}: incompatible protocol version {}",
                response.api_version
            ));
        }
        if response.status == CoverageStatus::Disabled
            || (matches!(
                response.status,
                CoverageStatus::Partial | CoverageStatus::NotChecked
            ) && response.reasons.is_empty())
            || (response.status == CoverageStatus::Checked && !response.reasons.is_empty())
            || (response.status == CoverageStatus::NotChecked && !response.findings.is_empty())
        {
            return Err(format!(
                "plugin {id:?}: invalid coverage status or missing reasons"
            ));
        }
        for mut finding in response.findings {
            if finding.rule_id != *id {
                return Err(format!("plugin {id:?}: finding has a different rule ID"));
            }
            if let Some(part_id) = &finding.location.part_id {
                if !score.parts.iter().any(|part| part.id == *part_id) {
                    return Err(format!(
                        "plugin {id:?}: finding references unknown part {part_id:?}"
                    ));
                }
            }
            if let Some(severity) = config
                .level(id, finding.location.part_id.as_deref(), Level::Warning)
                .severity()
            {
                let minimum = config.min_confidence(id, finding.location.part_id.as_deref());
                if let (Some(minimum), Some(confidence)) = (minimum, finding.confidence) {
                    if confidence < minimum {
                        report.below_min_confidence += 1;
                        continue;
                    }
                }
                finding.severity = severity;
                // Plugins declare no message templates, so their text is free-form.
                finding.message_id = None;
                finding.data.clear();
                report.findings.push(finding);
            }
        }
        report.coverage.push(Coverage {
            rule_id: id.clone(),
            status: response.status,
            reasons: response.reasons,
        });
    }
    Ok(())
}
