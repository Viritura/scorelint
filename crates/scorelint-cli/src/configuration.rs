use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use scorelint_core::{presets, Config};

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

fn read_sidecar(score: &Path) -> Result<Option<(PathBuf, Config)>, String> {
    let mut name = score.as_os_str().to_os_string();
    name.push(".scorelint.json");
    let path = PathBuf::from(name);
    if exists(&path)? {
        let local = read(&path)?;
        Ok(Some((path, local)))
    } else {
        Ok(None)
    }
}

fn overlay_parents(
    config: &mut Config,
    parents: &[String],
    directory: &Path,
    active: &mut Vec<PathBuf>,
) -> Result<(), String> {
    for parent in parents {
        let layer = match parent.strip_prefix("scorelint:") {
            Some(name) => presets::preset(name).ok_or_else(|| {
                format!(
                    "unknown preset {parent:?}; expected {}",
                    presets::NAMES.join(", ")
                )
            })?,
            None => {
                if parent.trim().is_empty() {
                    return Err("configuration extension must not be empty".to_owned());
                }
                read_layer(&directory.join(parent), active)?
            }
        };
        config.overlay(layer);
    }
    Ok(())
}

fn read_layer(path: &Path, active: &mut Vec<PathBuf>) -> Result<Config, String> {
    let path = fs::canonicalize(path)
        .map_err(|error| format!("cannot resolve configuration {}: {error}", path.display()))?;
    let mut config = Config::default();
    let local = read(&path)?;
    overlay_file(&mut config, local, &path, active)?;
    Ok(config)
}

fn overlay_file(
    config: &mut Config,
    mut local: Config,
    path: &Path,
    active: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let parents = local
        .parents()
        .map_err(|error| format!("invalid configuration {}: {error}", path.display()))?;
    if active.iter().any(|entry| entry == path) {
        let chain = active
            .iter()
            .map(|entry| entry.display().to_string())
            .chain(std::iter::once(path.display().to_string()))
            .collect::<Vec<_>>()
            .join(" -> ");
        return Err(format!("configuration inheritance cycle: {chain}"));
    }
    if let Some(parents) = parents {
        let directory = path.parent().unwrap_or_else(|| Path::new("."));
        active.push(path.to_path_buf());
        let result = overlay_parents(config, &parents, directory, active)
            .map_err(|error| format!("in configuration {}: {error}", path.display()));
        active.pop();
        result?;
    }
    local.extends = None;
    local.preset = None;
    config.overlay(local);
    Ok(())
}

pub fn load(
    score: &Path,
    explicit: Option<&Path>,
    sidecar: bool,
    extensions: &[String],
) -> Result<Config, String> {
    let project = match explicit {
        Some(path) => Some(path.to_path_buf()),
        None => discover(score)?,
    };
    let mut project = project
        .as_deref()
        .map(|path| read(path).map(|local| (path, local)))
        .transpose()?;
    let mut sidecar = if sidecar { read_sidecar(score)? } else { None };
    let mut config = Config::default();
    let mut active = Vec::new();
    if !extensions.is_empty() {
        overlay_parents(&mut config, extensions, Path::new("."), &mut active)?;
    } else if project
        .as_ref()
        .is_none_or(|(_, local)| local.extends.is_none())
        && sidecar
            .as_ref()
            .is_none_or(|(_, local)| local.extends.is_none())
    {
        // Legacy sidecars select the ensemble beneath both sets of overrides.
        config.preset = sidecar.as_mut().and_then(|(_, local)| local.preset.take());
        let project_preset = project.as_mut().and_then(|(_, local)| local.preset.take());
        config.preset = config.preset.or(project_preset);
        config = config.effective().map_err(|error| error.to_string())?;
    } else if project
        .as_ref()
        .is_none_or(|(_, local)| local.extends.is_none() && local.preset.is_none())
    {
        config = config.effective().map_err(|error| error.to_string())?;
    }
    if let Some((path, local)) = project {
        apply_file(&mut config, path, local, &mut active)?;
    }
    if let Some((path, local)) = sidecar {
        apply_file(&mut config, &path, local, &mut active)?;
    }
    config.extends = Some(Vec::new());
    Ok(config)
}

fn apply_file(
    config: &mut Config,
    path: &Path,
    local: Config,
    active: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let path = fs::canonicalize(path)
        .map_err(|error| format!("cannot resolve configuration {}: {error}", path.display()))?;
    overlay_file(config, local, &path, active)
}

pub fn init(preset: &str, force: bool) -> Result<(), String> {
    if !presets::NAMES.contains(&preset) {
        return Err(format!(
            "unknown preset {preset:?}; expected {}",
            presets::NAMES.join(", ")
        ));
    }
    let path = "scorelint.json";
    let contents = format!("{{\n  \"extends\": [\"scorelint:{preset}\"]\n}}\n");
    let mut options = OpenOptions::new();
    options.write(true);
    if force {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    let mut file = options.open(path).map_err(|error| {
        if !force && error.kind() == ErrorKind::AlreadyExists {
            format!("{path} already exists; use --force to overwrite it")
        } else {
            format!("cannot open {path} for writing: {error}")
        }
    })?;
    file.write_all(contents.as_bytes())
        .map_err(|error| format!("cannot write {path}: {error}"))?;
    println!("Created {path}");
    Ok(())
}
