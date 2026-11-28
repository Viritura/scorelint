//! One score staff: the measure loop, signatures, clefs, and instrument changes.
//! Chords and rests are read by [`crate::voice`].

use roxmltree::Node;
use scorelint_core::model::{
    BeamGroup, ClefChange, Event, Fact, KeySignature, Meter, SourceLocation, Transposition,
};
use scorelint_core::Time;

use crate::ottava::Ottavas;
use crate::parts::{PartInfo, StaffGroup};
use crate::pitch_display::PitchDisplay;
use crate::spanners::Spanners;
use crate::spelling::{clef, ClefKind};
use crate::voice::{Env, Voice};
use crate::xml::{child, children, flag, fraction, invalid, optional_integer, optional_text};
use crate::{Context, Limits, Result};

/// MuseScore 4.5 began writing end-of-measure signature changes explicitly and
/// marking courtesy signatures; earlier files only wrote courtesy copies there.
const EXPLICIT_COURTESY_VERSION: u32 = 450;

pub(crate) struct Staff<'a, 'input> {
    pub(crate) node: Node<'a, 'input>,
    pub(crate) part: &'a PartInfo,
    pub(crate) part_index: usize,
    /// One-based staff number within the part.
    pub(crate) local: u32,
    /// One-based staff number within the score.
    pub(crate) score_staff: i64,
}

/// What one staff contributes to a measure, before staves are merged.
pub(crate) struct StaffMeasure {
    pub(crate) meter: Option<Meter>,
    pub(crate) key: Option<i16>,
    pub(crate) key_signatures: Vec<KeySignature>,
    pub(crate) unverifiable_key_signatures: usize,
    pub(crate) has_key_signature_at_start: bool,
    pub(crate) events: Vec<Event>,
    pub(crate) clefs: Vec<ClefChange>,
    pub(crate) beams: Vec<BeamGroup>,
}

impl Staff<'_, '_> {
    pub(crate) fn group(&self) -> StaffGroup {
        self.part.staves[self.local as usize - 1].group
    }
}

pub(crate) struct StaffRead {
    pub(crate) measures: Vec<StaffMeasure>,
    pub(crate) instrument_changed: bool,
}

/// Location context shared by everything read inside one measure of a staff.
pub(crate) struct Scope<'a, 'input> {
    pub(crate) staff: &'a Staff<'a, 'input>,
    pub(crate) context: &'a Context<'a>,
    pub(crate) measure: usize,
}

impl Scope<'_, '_> {
    pub(crate) fn location(
        &self,
        node: Node<'_, '_>,
        selector: &str,
        voice: Option<usize>,
        offset: Option<Time>,
    ) -> SourceLocation {
        let mut location = self
            .context
            .source
            .location(node, selector, &self.staff.part.id);
        location.measure = Some(self.context.labels[self.measure].clone());
        location.measure_index = Some(self.measure);
        location.staff = Some(self.staff.local);
        location.voice = voice.map(|voice| (voice + 1).to_string());
        location.offset = offset;
        location
    }
}

/// A key signature element as MuseScore stores it.
#[derive(Clone, Copy)]
struct StoredKey {
    concert: Option<i16>,
    /// The displayed key, stored only when it differs from the concert key.
    actual: Option<i16>,
}

/// A key signature as the written (transposed) view shows it on one staff.
#[derive(Clone, Copy)]
struct ShownKey {
    concert: Option<i16>,
    written: Option<i16>,
    /// The stored data describes the written view, so it can be checked.
    verifiable: bool,
}

fn transposes_keys(transposition: Transposition) -> bool {
    transposition.chromatic.rem_euclid(12) != 0
}

/// The written key MuseScore derives from a concert key, when no enharmonic
/// preference could change it. Keys of five or more accidentals have an
/// equivalent that the part's sharp/flat preference may select instead.
fn derived_written_key(concert: i16, transposition: Transposition) -> Option<i16> {
    let key = (transposition.written_key(concert) + 6).rem_euclid(12) - 6;
    (key.abs() <= 4).then_some(key)
}

fn resolve_key(stored: StoredKey, display: PitchDisplay, transposition: Transposition) -> ShownKey {
    let shown = |written, verifiable| ShownKey {
        concert: stored.concert,
        written,
        verifiable,
    };
    match (stored.concert, stored.actual) {
        // MuseScore stores `actualKey` only in transposed view.
        (_, Some(actual)) => shown(Some(actual), true),
        (None, None) => shown(Some(0), true),
        (Some(concert), None) if !transposes_keys(transposition) => shown(Some(concert), true),
        (Some(concert), None) => match display {
            PitchDisplay::Transposed => shown(Some(concert), true),
            PitchDisplay::Concert => shown(derived_written_key(concert, transposition), false),
            PitchDisplay::Unknown => shown(None, false),
        },
    }
}

fn unverifiable_key_message(display: PitchDisplay) -> &'static str {
    match display {
        PitchDisplay::Unknown => {
            "The pitch display is unknown without score_style.mss, so keys stored at concert \
             pitch on transposing staves are not checked"
        }
        _ => {
            "Written keys of transposing staves are derived by MuseScore in concert-pitch view \
             and are not checked"
        }
    }
}

/// Signatures and transposition in effect on a staff.
struct State {
    meter: Option<Meter>,
    key: Option<ShownKey>,
    chromatic: i16,
    diatonic: i16,
    clef: Option<String>,
    /// The staff default clef was assumed and no explicit clef replaced it yet.
    default_clef: bool,
    pending_meter: Option<Option<Meter>>,
    pending_key: Option<Option<ShownKey>>,
    pending_clefs: Vec<(String, SourceLocation)>,
    instrument_changed: bool,
}

/// Where a signature or clef sits within its measure.
enum Placement {
    Start,
    End,
    Middle,
}

fn placement(offset: Time, length: Time) -> Placement {
    if offset == Time::from_integer(0) {
        Placement::Start
    } else if offset >= length {
        Placement::End
    } else {
        Placement::Middle
    }
}

fn meter(node: Node<'_, '_>, at: &SourceLocation, limits: &mut Limits) -> Result<Option<Meter>> {
    let count = optional_integer(node, "sigN", 1, 128)?
        .ok_or_else(|| invalid(node, "time signature requires <sigN>"))?;
    let unit = optional_integer(node, "sigD", 1, 4096)?
        .ok_or_else(|| invalid(node, "time signature requires <sigD>"))?;
    let stretch_n = optional_integer(node, "stretchN", 1, 4096)?.unwrap_or(1);
    let stretch_d = optional_integer(node, "stretchD", 1, 4096)?.unwrap_or(1);
    if stretch_n != stretch_d {
        limits.add(
            Fact::Meter,
            "Staff-local time signatures are not evaluated",
            at.clone(),
        );
        return Ok(None);
    }
    let groups: Vec<u32> = optional_text(node, "textN")
        .filter(|text| text.contains('+'))
        .and_then(|text| {
            text.split('+')
                .map(|group| group.trim().parse::<u32>().ok().filter(|g| *g > 0))
                .collect::<Option<Vec<_>>>()
        })
        .filter(|groups| groups.iter().sum::<u32>() == count as u32)
        .unwrap_or_default();
    Ok(Some(Meter {
        count: count as u32,
        unit: unit as u32,
        groups,
    }))
}

/// MuseScore stores the concert key and, when the displayed key differs, the
/// displayed key as `actualKey`.
fn stored_key(
    node: Node<'_, '_>,
    at: &SourceLocation,
    limits: &mut Limits,
) -> Result<Option<StoredKey>> {
    if flag(node, "custom") || optional_text(node, "mode").as_deref() == Some("none") {
        limits.add(
            Fact::Key,
            "Custom and atonal key signatures are not checked",
            at.clone(),
        );
        return Ok(None);
    }
    let actual = optional_integer(node, "actualKey", -7, 7)?.map(|key| key as i16);
    let key = match optional_integer(node, "concertKey", -7, 7)? {
        Some(concert) => StoredKey {
            concert: Some(concert as i16),
            actual,
        },
        // Legacy `accidental` stores the written key; MuseScore derives the
        // concert key from it, which Scorelint does not guess.
        None => StoredKey {
            concert: None,
            actual: Some(
                actual
                    .or(optional_integer(node, "accidental", -7, 7)?.map(|key| key as i16))
                    .unwrap_or(0),
            ),
        },
    };
    Ok(Some(key))
}

impl State {
    fn transposition(&self) -> Transposition {
        Transposition {
            diatonic: self.diatonic,
            chromatic: self.chromatic,
        }
    }

    fn written_key(&self, group: StaffGroup) -> Option<i16> {
        if group == StaffGroup::Percussion {
            return None;
        }
        self.key.and_then(|key| key.written)
    }
}

struct Reader<'s, 'a, 'input> {
    scope: Scope<'a, 'input>,
    state: &'s mut State,
    out: StaffMeasure,
    /// Actual measure length, from the `len` attribute or the meter.
    explicit_length: Option<Time>,
}

impl Reader<'_, '_, '_> {
    fn length(&self) -> Time {
        self.explicit_length
            .or_else(|| self.state.meter.as_ref().map(Meter::length))
            .unwrap_or_else(|| Time::new(1, 1))
    }

    fn emit_clef(
        &mut self,
        name: String,
        start: Time,
        location: SourceLocation,
        limits: &mut Limits,
    ) {
        if self.state.clef.as_deref() == Some(name.as_str()) {
            return;
        }
        match clef(&name) {
            Some(ClefKind::Pitched(sign, staff_position, octave)) => {
                self.out.clefs.push(ClefChange {
                    sign: sign.to_owned(),
                    staff_position,
                    octave,
                    staff: self.scope.staff.local,
                    start,
                    location,
                })
            }
            Some(ClefKind::Percussion | ClefKind::Tablature) => limits.add(
                Fact::Clef,
                "Percussion and tablature clefs are not checked",
                location,
            ),
            None => limits.add(
                Fact::Clef,
                "This MuseScore clef type is not recognized",
                location,
            ),
        }
        self.state.clef = Some(name);
    }

    fn clef(&mut self, node: Node<'_, '_>, at: SourceLocation, offset: Time, limits: &mut Limits) {
        if flag(node, "isCourtesy") {
            return;
        }
        let Some(name) = optional_text(node, "transposingClefType")
            .or_else(|| optional_text(node, "concertClefType"))
        else {
            return;
        };
        if self.scope.measure == 0 && offset == Time::from_integer(0) && self.state.default_clef {
            // An explicit initial clef replaces the assumed staff default.
            self.state.default_clef = false;
            if !self.out.clefs.is_empty() {
                self.out.clefs.remove(0);
            }
            self.state.clef = None;
        }
        match placement(offset, self.length()) {
            Placement::End => self.state.pending_clefs.push((name, at)),
            _ => self.emit_clef(name, offset, at, limits),
        }
    }

    /// Apply a signature by its placement. Returns the value only when it
    /// takes effect at the start of this measure.
    fn signature(
        &mut self,
        node: Node<'_, '_>,
        offset: Time,
        at: &SourceLocation,
        fact: Fact,
        limits: &mut Limits,
    ) -> Option<Placement> {
        let courtesy_marked = self.scope.context.version >= EXPLICIT_COURTESY_VERSION;
        if courtesy_marked && flag(node, "isCourtesy") {
            return None;
        }
        match placement(offset, self.length()) {
            Placement::End if !courtesy_marked => None,
            Placement::Middle => {
                limits.add(
                    fact,
                    "Signature changes in the middle of a measure are not checked",
                    at.clone(),
                );
                Some(Placement::Middle)
            }
            other => Some(other),
        }
    }

    fn time_signature(
        &mut self,
        node: Node<'_, '_>,
        offset: Time,
        at: SourceLocation,
        limits: &mut Limits,
    ) -> Result<()> {
        let Some(place) = self.signature(node, offset, &at, Fact::Meter, limits) else {
            return Ok(());
        };
        let value = meter(node, &at, limits)?;
        match place {
            Placement::Start => {
                self.state.meter = value.clone();
                self.out.meter = value;
            }
            Placement::End => self.state.pending_meter = Some(value),
            Placement::Middle => {
                self.state.meter = value;
                self.out.meter = None;
            }
        }
        Ok(())
    }

    fn key_signature(
        &mut self,
        node: Node<'_, '_>,
        offset: Time,
        at: SourceLocation,
        limits: &mut Limits,
    ) -> Result<()> {
        let Some(place) = self.signature(node, offset, &at, Fact::Key, limits) else {
            return Ok(());
        };
        let stored = stored_key(node, &at, limits)?;
        let display = self.scope.context.pitch_display;
        let value = stored.map(|stored| resolve_key(stored, display, self.state.transposition()));
        if matches!(place, Placement::Start) && offset == Time::from_integer(0) {
            self.out.has_key_signature_at_start = true;
        }
        if let (Some(key), StaffGroup::Pitched) = (value, self.scope.staff.group()) {
            match key.written {
                Some(written) if key.verifiable => self.out.key_signatures.push(KeySignature {
                    staff: self.scope.staff.local,
                    start: offset,
                    written_fifths: written,
                    concert_fifths: key.concert,
                    implicit: false,
                    location: at,
                }),
                _ => {
                    self.out.unverifiable_key_signatures += 1;
                    limits.add(Fact::Key, unverifiable_key_message(display), at);
                }
            }
        }
        match place {
            Placement::Start => {
                self.state.key = value;
                self.out.key = self.state.written_key(self.scope.staff.group());
            }
            Placement::End => self.state.pending_key = Some(value),
            Placement::Middle => {
                self.state.key = value;
                self.out.key = None;
            }
        }
        Ok(())
    }

    fn instrument_change(
        &mut self,
        node: Node<'_, '_>,
        at: SourceLocation,
        limits: &mut Limits,
    ) -> Result<()> {
        self.state.instrument_changed = true;
        limits.add(
            Fact::Instrument,
            "Parts with instrument changes are not checked against one instrument",
            at,
        );
        if let Some(instrument) = child(node, "Instrument") {
            self.state.chromatic =
                optional_integer(instrument, "transposeChromatic", -48, 48)?.unwrap_or(0) as i16;
            self.state.diatonic =
                optional_integer(instrument, "transposeDiatonic", -48, 48)?.unwrap_or(0) as i16;
        }
        Ok(())
    }
}

impl Reader<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)] // dispatching one element needs every collector
    fn element(
        &mut self,
        node: Node<'_, '_>,
        voice: &mut Voice,
        ottavas: &mut Ottavas,
        spanners: &mut Spanners,
        limits: &mut Limits,
    ) -> Result<()> {
        let name = node.tag_name().name();
        let selector = voice.selector(name);
        let offset = voice.position;
        let at = || {
            self.scope
                .location(node, &selector, Some(voice.index()), Some(offset))
        };
        match name {
            "Clef" => {
                let at = at();
                self.clef(node, at, offset, limits);
            }
            "TimeSig" => {
                let at = at();
                self.time_signature(node, offset, at, limits)?;
            }
            "KeySig" => {
                let at = at();
                self.key_signature(node, offset, at, limits)?;
            }
            "InstrumentChange" => {
                let at = at();
                self.instrument_change(node, at, limits)?;
            }
            "Spanner" if child(node, "Ottava").is_some() => {
                let staff = self.scope.staff.score_staff;
                if !ottavas.spanner(node, staff, self.scope.measure as i64, offset)? {
                    limits.add(
                        Fact::SoundingPitch,
                        "An ottava line could not be resolved",
                        at(),
                    );
                }
            }
            _ => {
                let env = Env {
                    group: self.scope.staff.group(),
                    chromatic: self.state.chromatic,
                    length: self.length(),
                    ottavas,
                };
                voice.element(
                    node,
                    &selector,
                    &self.scope,
                    &env,
                    &mut self.out,
                    spanners,
                    limits,
                )?;
            }
        }
        Ok(())
    }
}

/// Read every measure of one staff.
pub(crate) fn read(
    staff: &Staff<'_, '_>,
    context: &Context<'_>,
    spanners: &mut Spanners,
    limits: &mut Limits,
) -> Result<StaffRead> {
    let info = &staff.part.staves[staff.local as usize - 1];
    let transposition = Transposition {
        diatonic: staff.part.transpose_diatonic,
        chromatic: staff.part.transpose_chromatic,
    };
    // Without a key signature element, MuseScore stores concert C.
    let opening_key = resolve_key(
        StoredKey {
            concert: Some(0),
            actual: None,
        },
        context.pitch_display,
        transposition,
    );
    let mut state = State {
        meter: Some(Meter {
            count: 4,
            unit: 4,
            groups: Vec::new(),
        }),
        key: Some(opening_key),
        chromatic: transposition.chromatic,
        diatonic: transposition.diatonic,
        clef: None,
        default_clef: true,
        pending_meter: None,
        pending_key: None,
        pending_clefs: Vec::new(),
        instrument_changed: false,
    };
    let mut ottavas = Ottavas::default();
    let mut measures = Vec::new();
    for (index, node) in children(staff.node, "Measure").enumerate() {
        if index >= context.labels.len() {
            return Err(invalid(
                node,
                "staff has more measures than the first staff",
            ));
        }
        let selector = format!(
            "/museScore/Score/Staff[{}]/Measure[{}]",
            staff.score_staff,
            index + 1
        );
        if let Some(meter) = state.pending_meter.take() {
            state.meter = meter;
        }
        if let Some(key) = state.pending_key.take() {
            state.key = key;
        }
        let explicit_length = node
            .attribute("len")
            .map(|raw| fraction(node, raw))
            .transpose()?;
        let out = StaffMeasure {
            meter: state.meter.clone(),
            key: state.written_key(staff.group()),
            key_signatures: Vec::new(),
            unverifiable_key_signatures: 0,
            has_key_signature_at_start: false,
            events: Vec::new(),
            clefs: Vec::new(),
            beams: Vec::new(),
        };
        let pending_clefs = std::mem::take(&mut state.pending_clefs);
        let mut reader = Reader {
            scope: Scope {
                staff,
                context,
                measure: index,
            },
            state: &mut state,
            out,
            explicit_length,
        };
        if index == 0 && info.group == StaffGroup::Pitched {
            // The part-level default clef takes effect at the first barline.
            let mut location = info.clef_location.clone();
            location.measure = Some(context.labels[0].clone());
            location.measure_index = Some(0);
            location.staff = Some(staff.local);
            location.offset = Some(Time::from_integer(0));
            reader.emit_clef(
                info.default_clef.clone(),
                Time::from_integer(0),
                location,
                limits,
            );
        } else if index == 0 {
            reader.state.clef = Some(info.default_clef.clone());
        }
        for (name, location) in pending_clefs {
            reader.emit_clef(name, Time::from_integer(0), location, limits);
        }
        for (voice_index, raw_voice) in children(node, "voice").enumerate() {
            let mut voice = Voice::new(
                voice_index,
                format!("{selector}/voice[{}]", voice_index + 1),
            );
            for element in raw_voice.children().filter(Node::is_element) {
                reader.element(element, &mut voice, &mut ottavas, spanners, limits)?;
            }
            voice.finish(&mut reader.out);
        }
        reader.state.default_clef = false;
        let mut out = reader.out;
        let opens_without_key = !out.has_key_signature_at_start;
        if index == 0 && info.group == StaffGroup::Pitched && opens_without_key {
            let mut location = context.source.location(node, &selector, &staff.part.id);
            location.measure = Some(context.labels[0].clone());
            location.measure_index = Some(0);
            location.staff = Some(staff.local);
            location.offset = Some(Time::from_integer(0));
            match opening_key.written {
                Some(written) if opening_key.verifiable => out.key_signatures.insert(
                    0,
                    KeySignature {
                        staff: staff.local,
                        start: Time::from_integer(0),
                        written_fifths: written,
                        concert_fifths: Some(0),
                        implicit: true,
                        location,
                    },
                ),
                _ => {
                    out.unverifiable_key_signatures += 1;
                    limits.add(
                        Fact::Key,
                        unverifiable_key_message(context.pitch_display),
                        location,
                    );
                }
            }
        }
        if let Some(length) = explicit_length {
            if out.meter.as_ref().map(Meter::length) != Some(length) {
                out.meter = None;
                limits.add(
                    Fact::Meter,
                    "Pickup or irregular measure beat alignment is not yet resolved",
                    context.source.location(node, &selector, &staff.part.id),
                );
            }
        }
        measures.push(out);
    }
    Ok(StaffRead {
        measures,
        instrument_changed: state.instrument_changed,
    })
}
