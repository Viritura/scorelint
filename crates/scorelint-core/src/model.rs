use num_rational::Ratio;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::pitch::Pitch;

/// Musical time as an exact fraction of a whole note.
pub type Time = Ratio<i64>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    pub source_format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha256: Option<String>,
    pub parts: Vec<Part>,
    #[serde(default)]
    pub limitations: Vec<Limitation>,
}

pub fn source_sha256(source: &str) -> String {
    source_sha256_bytes(source.as_bytes())
}

/// Hash of a binary source, such as a compressed archive.
pub fn source_sha256_bytes(source: &[u8]) -> String {
    format!("{:x}", Sha256::digest(source))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fact {
    Instrument,
    SoundingPitch,
    WrittenPitch,
    Key,
    Meter,
    Rhythm,
    Ties,
    Clef,
    Beams,
    Glissandi,
    /// Voice order and event visibility.
    Voices,
    /// Which note each tie connects to.
    TieEndpoints,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limitation {
    pub fact: Fact,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<SourceLocation>,
}

/// The selector belongs to the source revision, not a persistent identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceLocation {
    pub selector: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measure: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measure_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staff: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<Time>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
}

impl SourceLocation {
    pub fn new(selector: impl Into<String>) -> Self {
        Self {
            selector: selector.into(),
            part_id: None,
            measure: None,
            measure_index: None,
            staff: None,
            voice: None,
            offset: None,
            element_id: None,
            line: None,
            column: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Instrument {
    /// MusicXML sound ID, or a user-supplied identifier.
    pub sound_id: String,
    pub source: InstrumentSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstrumentSource {
    Explicit,
    InferredFromName,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instrument: Option<Instrument>,
    /// Instrument transposition, when the part keeps one throughout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transposition: Option<Transposition>,
    pub location: SourceLocation,
    pub measures: Vec<Measure>,
    #[serde(default)]
    pub glissandi: Vec<Glissando>,
    #[serde(default)]
    pub ties: Vec<Tie>,
}

/// Concert pitch minus written pitch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transposition {
    pub diatonic: i16,
    pub chromatic: i16,
}

impl Transposition {
    pub const NONE: Self = Self {
        diatonic: 0,
        chromatic: 0,
    };

    /// Written key for a concert key, up to enharmonic equivalence.
    pub fn written_key(self, concert_fifths: i16) -> i16 {
        concert_fifths - 7 * self.chromatic + 12 * self.diatonic
    }
}

/// A key signature as displayed on a staff, with the concert key when the
/// source stores it separately.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySignature {
    pub staff: u32,
    pub start: Time,
    pub written_fifths: i16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub concert_fifths: Option<i16>,
    /// True when no element exists and the format's default key applies.
    #[serde(default)]
    pub implicit: bool,
    pub location: SourceLocation,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Measure {
    pub index: usize,
    pub number: String,
    /// Time signature inherited at the beginning of the measure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meter: Option<Meter>,
    /// Written key signature, after transposition.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub written_key_fifths: Option<i16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_signatures: Vec<KeySignature>,
    pub events: Vec<Event>,
    pub clefs: Vec<ClefChange>,
    pub beams: Vec<BeamGroup>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meter {
    pub count: u32,
    pub unit: u32,
    /// Explicit additive groups in units of `unit`, if known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<u32>,
}

impl Meter {
    pub fn length(&self) -> Time {
        Time::new(i64::from(self.count), i64::from(self.unit))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: Option<String>,
    pub location: SourceLocation,
    pub staff: u32,
    pub voice: String,
    pub start: Time,
    pub duration: Time,
    pub kind: EventKind,
    pub grace: bool,
    pub in_tuplet: bool,
    pub full_measure_rest: bool,
    #[serde(default = "yes")]
    pub rhythm_known: bool,
    #[serde(default)]
    pub arpeggiated: bool,
    /// Rank of the voice on its staff, with 1 for the primary voice, when the
    /// source orders voices rather than labelling them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_order: Option<u32>,
    /// Position of the source sequence among sequences on the same staff.
    /// This is not necessarily a semantic voice order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_order: Option<u32>,
    /// Whether the event is printed, when the source records visibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    pub notes: Vec<Note>,
}

fn yes() -> bool {
    true
}

fn is_zero(value: &i8) -> bool {
    *value == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    Notes,
    Rest,
    Unpitched,
    Space,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: Option<String>,
    pub location: SourceLocation,
    /// None when the format cannot supply a reliable spelling.
    pub written: Option<Pitch>,
    /// Chromatic sounding pitch as an integer MIDI note number.
    pub sounding_midi: Option<i16>,
    pub tied: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClefChange {
    pub sign: String,
    /// Staff position in half-line steps, with the middle line at zero.
    pub staff_position: i32,
    /// Octave transposition of an octave clef, such as -1 for treble-8vb.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub octave: i8,
    pub staff: u32,
    pub start: Time,
    pub location: SourceLocation,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeamGroup {
    pub staff: u32,
    pub voice: String,
    pub starts: Vec<Time>,
    pub in_tuplet: bool,
    pub location: SourceLocation,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Glissando {
    pub start_midi: i16,
    pub end_midi: i16,
    pub location: SourceLocation,
    pub target: SourceLocation,
}

/// A tie whose source names both of its notes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tie {
    pub start_midi: Option<i16>,
    pub end_midi: Option<i16>,
    pub start_written: Option<Pitch>,
    pub end_written: Option<Pitch>,
    pub location: SourceLocation,
    pub target: SourceLocation,
}
