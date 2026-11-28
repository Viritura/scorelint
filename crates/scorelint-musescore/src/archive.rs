//! MuseScore `.mscz` container layout on top of the shared ZIP reader.

use scorelint_zip::{Archive, ZipError};

use crate::MuseScoreError;

fn archive_error(error: ZipError) -> MuseScoreError {
    MuseScoreError::Archive(error.to_string())
}

fn text(archive: &Archive, name: &str) -> Result<String, MuseScoreError> {
    archive
        .read_text(name)
        .map_err(archive_error)?
        .ok_or_else(|| MuseScoreError::Archive(format!("{name} is missing")))
}

/// The main score and the score's root-level style file, if any.
pub(crate) struct MainScore {
    pub(crate) entry: String,
    pub(crate) text: String,
    pub(crate) style: Option<String>,
}

/// Visit saved part excerpts one at a time to avoid retaining their XML in
/// memory alongside the full score.
pub(crate) fn visit_excerpts(
    bytes: &[u8],
    mut visit: impl FnMut(&str, String) -> Result<(), MuseScoreError>,
) -> Result<(), MuseScoreError> {
    let archive = Archive::open(bytes).map_err(archive_error)?;
    for name in archive.names().filter(|name| {
        let lower = name.to_ascii_lowercase();
        name.starts_with("Excerpts/") && lower.ends_with(".mscx") && !lower.contains("do_not_use")
    }) {
        visit(name, text(&archive, name)?)?;
    }
    Ok(())
}

/// Select the main score the way MuseScore does: the root-level `.mscx` named
/// after the archive, otherwise the first root-level `.mscx`. Excerpts live in
/// subfolders and are ignored.
pub(crate) fn main_score(
    bytes: &[u8],
    archive_name: Option<&str>,
) -> Result<MainScore, MuseScoreError> {
    let archive = Archive::open(bytes).map_err(archive_error)?;
    let style = archive
        .read_text("score_style.mss")
        .map_err(archive_error)?;
    let root_scores: Vec<_> = archive
        .names()
        .filter(|name| !name.contains('/') && name.to_ascii_lowercase().ends_with(".mscx"))
        .collect();
    let preferred = archive_name.map(|name| {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
        format!("{stem}.mscx")
    });
    let entry = preferred
        .and_then(|wanted| root_scores.iter().find(|name| **name == wanted))
        .or_else(|| root_scores.first())
        .ok_or_else(|| {
            MuseScoreError::Archive("archive contains no root-level .mscx score".to_owned())
        })?;
    Ok(MainScore {
        entry: (*entry).to_owned(),
        text: text(&archive, entry)?,
        style,
    })
}
