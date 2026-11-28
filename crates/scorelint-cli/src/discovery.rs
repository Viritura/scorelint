use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const EXTENSIONS: [&str; 7] = ["mnx", "musicxml", "xml", "mxl", "mscz", "mscx", "dorico"];

/// Expand directories into the scores they contain, recursively and in a
/// stable order. Hidden entries, such as MuseScore autosaves and version
/// control folders, are skipped. Explicit file arguments pass through as given.
pub fn expand(arguments: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut scores = Vec::new();
    for argument in arguments {
        if argument.is_dir() {
            let before = scores.len();
            walk(argument, &mut scores)?;
            if scores.len() == before {
                return Err(format!("no scores found in {}", argument.display()));
            }
        } else {
            scores.push(argument.clone());
        }
    }
    Ok(scores)
}

fn walk(directory: &Path, scores: &mut Vec<PathBuf>) -> Result<(), String> {
    let cannot = |error: std::io::Error| format!("cannot read {}: {error}", directory.display());
    let mut entries = fs::read_dir(directory)
        .map_err(cannot)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(cannot)?;
    entries.sort();
    for path in entries {
        let hidden = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with('.'));
        if hidden {
            continue;
        }
        if path.is_dir() {
            walk(&path, scores)?;
        } else if is_score(&path) {
            scores.push(path);
        }
    }
    Ok(())
}

fn is_score(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !EXTENSIONS.contains(&extension.as_str()) {
        return false;
    }
    // Plain .xml is shared with unrelated files, so look for a MusicXML root.
    extension != "xml" || looks_like_musicxml(path)
}

fn looks_like_musicxml(path: &Path) -> bool {
    let mut head = Vec::new();
    let read = fs::File::open(path).and_then(|file| file.take(4096).read_to_end(&mut head));
    read.is_ok() && String::from_utf8_lossy(&head).contains("<score-partwise")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_scores_recursively_and_skips_hidden_and_unrelated_files() {
        let root = tempfile::tempdir().unwrap();
        let write = |name: &str, contents: &str| {
            let path = root.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        };
        write("b.mnx", "{}");
        write("a/score.musicxml", "");
        write("a/export.xml", "<?xml version=\"1.0\"?><score-partwise/>");
        write("a/settings.xml", "<settings/>");
        write("a/notes.txt", "");
        write(".git/old.mnx", "{}");
        write(".autosave.mscz", "");

        let found: Vec<_> = expand(&[root.path().to_path_buf()])
            .unwrap()
            .into_iter()
            .map(|path| {
                path.strip_prefix(root.path())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(found, ["a/export.xml", "a/score.musicxml", "b.mnx"]);

        let empty = tempfile::tempdir().unwrap();
        assert!(expand(&[empty.path().to_path_buf()]).is_err());
    }
}
