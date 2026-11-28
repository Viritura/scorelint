//! Compressed MusicXML (`.mxl`): a ZIP container whose
//! `META-INF/container.xml` names the score as its first root file.

use roxmltree::Document;
use scorelint_core::model::Score;
use scorelint_zip::{Archive, ZipError};

use crate::{parse, MusicXmlError, Result};

const CONTAINER: &str = "META-INF/container.xml";

fn archive_error(error: ZipError) -> MusicXmlError {
    MusicXmlError::Archive(error.to_string())
}

/// The first root file listed in the container, which the MusicXML
/// specification defines as the main score.
fn root_file(container: &str) -> Result<String> {
    let document = Document::parse(container)?;
    document
        .descendants()
        .find(|node| node.has_tag_name("rootfile"))
        .and_then(|node| node.attribute("full-path"))
        .map(str::to_owned)
        .ok_or_else(|| MusicXmlError::Archive(format!("{CONTAINER} names no rootfile")))
}

/// Parse a compressed `.mxl` archive.
pub fn parse_mxl(bytes: &[u8]) -> Result<Score> {
    let archive = Archive::open(bytes).map_err(archive_error)?;
    let container = archive
        .read_text(CONTAINER)
        .map_err(archive_error)?
        .ok_or_else(|| MusicXmlError::Archive(format!("archive has no {CONTAINER}")))?;
    let path = root_file(&container)?;
    let score = archive
        .read_text(&path)
        .map_err(archive_error)?
        .ok_or_else(|| MusicXmlError::Archive(format!("root file {path} is missing")))?;
    parse(score.trim_start_matches('\u{feff}'))
}

#[cfg(test)]
mod tests {
    use super::parse_mxl;

    const CONTAINER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<container><rootfiles>
  <rootfile full-path="score/piece.musicxml" media-type="application/vnd.recordare.musicxml+xml"/>
  <rootfile full-path="score/piece.pdf" media-type="application/pdf"/>
</rootfiles></container>"#;

    const SCORE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>Viola</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
    <attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time>
      <clef><sign>C</sign><line>3</line></clef></attributes>
    <note><rest measure="yes"/><duration>4</duration></note>
  </measure></part>
</score-partwise>"#;

    #[test]
    fn reads_the_first_root_file() {
        let bytes = scorelint_zip::store(&[
            ("mimetype", b"application/vnd.recordare.musicxml"),
            ("META-INF/container.xml", CONTAINER.as_bytes()),
            ("score/piece.musicxml", SCORE.as_bytes()),
        ]);
        let score = parse_mxl(&bytes).unwrap();
        assert_eq!(score.parts.len(), 1);
        assert_eq!(score.parts[0].id, "P1");
    }

    #[test]
    fn reports_a_missing_container() {
        let bytes = scorelint_zip::store(&[("score.musicxml", SCORE.as_bytes())]);
        let error = parse_mxl(&bytes).unwrap_err().to_string();
        assert!(error.contains("META-INF/container.xml"), "{error}");
    }
}
