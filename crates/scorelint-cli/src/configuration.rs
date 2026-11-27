use std::fs;
use std::path::{Path, PathBuf};

use scorelint_core::Config;

fn read(path: &Path) -> Result<Config, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read configuration {}: {error}", path.display()))?;
    let config: Config = serde_json::from_str(&text)
        .map_err(|error| format!("invalid configuration {}: {error}", path.display()))?;
    if let Some(version) = config.version {
        if version != 1 {
            return Err(format!(
                "configuration {} has unsupported version {version}",
                path.display()
            ));
        }
    }
    Ok(config)
}

fn exists(path: &Path) -> Result<bool, String> {
    path.try_exists()
        .map_err(|error| format!("cannot inspect {}: {error}", path.display()))
}

fn discover(score: &Path) -> Result<Option<PathBuf>, String> {
    let parent = score
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let directory = fs::canonicalize(parent)
        .map_err(|error| format!("cannot inspect {}: {error}", parent.display()))?;
    for ancestor in directory.ancestors() {
        let candidate = ancestor.join("scorelint.json");
        if exists(&candidate)? {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

pub fn load(score: &Path, explicit: Option<&Path>, sidecar: bool) -> Result<Config, String> {
    let project = match explicit {
        Some(path) => Some(path.to_path_buf()),
        None => discover(score)?,
    };
    let mut config = match project {
        Some(path) => read(&path)?,
        None => Config::default(),
    };
    if sidecar {
        let mut name = score.as_os_str().to_os_string();
        name.push(".scorelint.json");
        let path = PathBuf::from(name);
        if exists(&path)? {
            config.overlay(read(&path)?);
        }
    }
    Ok(config)
}
