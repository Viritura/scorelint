//! Dorico `.dorico` project layout on top of the shared ZIP reader.

use scorelint_zip::Archive;

use crate::DoricoError;

/// The main score tree, which every Dorico project stores as `score.dtn`.
pub(crate) fn score_dtn(bytes: &[u8]) -> Result<Vec<u8>, DoricoError> {
    let archive = |error: scorelint_zip::ZipError| DoricoError::Archive(error.to_string());
    Archive::open(bytes)
        .map_err(archive)?
        .read("score.dtn")
        .map_err(archive)?
        .ok_or_else(|| DoricoError::Archive("archive contains no score.dtn".to_owned()))
}
