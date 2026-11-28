# Representation comparison: custom model, MNX, or MusicXML

This report records the research and spike behind the choice of Scorelint's
shared representation. It separates three questions that earlier discussion
blurred together:

1. **Standard coverage**: can the format express the facts rules need?
2. **Exporter fidelity**: do real applications write those facts correctly?
3. **Native fixability**: can a finding be traced back to an element in the
   user's source file so that a fix edits that file?

## Method

- **Coverage**: the W3C Music Notation Reference concept list (852 concepts)
  joined with the official MusicXML and MNX coverage tables. Where the MNX table
  lagged the current schema (tempo, text expressions), the schema was checked
  directly.
- **Fidelity**: three real MuseScore 4.4+ scores (Hyrule Field, Touhou 11
  Suite, Xenoblade Main Theme), the local orchestral demo, and nine Dorico probe
  projects. Each was read by the native Scorelint reader and compared with the
  application's own MusicXML export (MuseScore 4.7.7 command line, Dorico export
  dialog). The MusicXML exports were also converted to MNX with Viritura's
  current importer (`includeVendorExtensions: true`).
- **Spike**: the same five rules were written three times, once per input,
  and run on the whole corpus.

| Rule | Facts needed |
| ---- | ------------ |
| R1 clef per instrument (viola bass clef, cello alto clef, contrabass C clef) | instrument identity, clef sign and line over time |
| R2 augmented second in one voice | written spelling, voice order, grace and chord exclusion |
| R3 trombone glissando wider than a tritone | instrument identity, glissando endpoints, sounding pitch |
| R4 written spelling against key direction | written key, written spelling |
| R5 notes outside the written key | written key, written spelling |

## Findings

### Standard coverage

| | MusicXML | MNX |
| --- | --- | --- |
| Concepts supported (of 852) | 673 | 335 |
| Supported only by this format | 353 | 14 |

MNX lacks, at the standard level, instrument identity, note-to-note glissando
and portamento, all string techniques (open string, pizzicato, sul ponticello,
string number), harmonics, scordatura, mutes, cues, and beat grouping. Every
orchestral rule in the catalog that names an instrument or technique therefore
needs a vendor extension when MNX is the carrier. MNX's own strengths (tie and
slur targets by ID, cross-voice ties) are about structure rather than facts
rules currently need.

### Exporter fidelity

| Score | Events | Notable losses in the MusicXML export |
| --- | --- | --- |
| Orchestral demo | 100% | Default straight glissando exported as `<slide line-type="solid">`, which a `<glissando>`-only reader misses |
| Hyrule | 98% | String section instruments mapped to `strings.group` by MuseScore's instrument template; part names double escaped |
| Touhou | 100% | Clarinet, sax, horn and trumpet staves show concert keys beside written pitches, exactly as MuseScore displays the score |
| Xenoblade | n/a | MuseScore's command line cannot open the file (exit 1320, every format); the native reader parses it in 0.2 s |
| Dorico probes | about 100% | Empty bar becomes an explicit rest (the 6/8 difference was a malformed probe input, see below) |

Spike results (finding counts; native and MNX agree exactly everywhere):

| Score | Rule | Native | MNX via export | Raw MusicXML |
| --- | --- | --- | --- | --- |
| Orchestral demo | R3 | 1 | 1 | **0** (missed `<slide>`) |
| Orchestral demo | R5 | 11 | 11 | **13** |
| Touhou | R5 | 3331 | 3331 | **5032** (see below) |
| Hyrule, Touhou, Dorico | R1, R2, R4 | equal | equal | equal |

**Correction (second).** An earlier version of this report concluded that
Touhou's transposing staves show concert keys by mistake. They do not. Touhou
is saved in concert-pitch view (`<concertPitch>1</concertPitch>` in
`score_style.mss`). MuseScore writes `<actualKey>` only when the displayed key
differs from the concert key (`TWrite::write(const KeySig*)`), and in
concert-pitch view they never differ, so the full score stores no written keys
for transposing staves. MuseScore derives them from the instrument
transposition when the view is toggled. The separately stored parts confirm
this: the B-flat clarinet part, saved in transposed view, stores
`<concertKey>-5</concertKey><actualKey>-3</actualKey>`, and all eight affected
parts have correctly transposed keys. The 1,701 extra MusicXML findings and the
64 earlier `instrument/transposed-key` warnings reflected the concert-pitch
view, not a score setup error.

The native reader now reads the pitch display from `score_style.mss` (or an
embedded `<Style>`). For concert-pitch `.mscz` files, it also reads saved part
excerpts and checks their written keys against the matching full-score part.
The eight transposing parts in Touhou have complete excerpt key coverage and
no transposed-key findings. Other keys remain not checked when no usable
excerpt is available or its key coverage is incomplete. When the display is
unknown, as for a bare `.mscx` without its style file, only stored
`actualKey` values are checked. MNX stores one concert key per measure and so
has no separate written key to check. The two other MusicXML differences are
exporter conventions, not user errors: MuseScore writes a straight glissando
as `<slide>`, and its instrument template maps section strings to
`strings.group`.

Other defects found on the way:

- **Viritura importer and exporter apply ottavas to pitch.** The MusicXML
  schema says an 8va is "indicated with an octave-shift down from the pitch
  data indicated in the notes", and the MNX comparison document says both
  formats store pitch "taking the ottava into account". Viritura's
  `convert/pitchTimeline.ts` (added in Viritura/Viritura#562) folds the octave shift into the
  pitch on import, and `export/notes.ts:105` subtracts it on export, so
  round-trips look correct while sounding pitch is one octave off. In the Hyrule
  harp, 87 notes under 8va import an octave high. Minimal reproduction: a G5
  inside `<octave-shift type="down" size="8"/>` imports as G6.
- **Scorelint native reader**: ignores `<InstrumentChange>` (Hyrule flute to
  piccolo, 104 notes an octave off) and extracts no MuseScore beams.
- **Scorelint MusicXML reader**: ignores `<slide>`, and trusts `<duration>`
  without checking it against `<type>` and `<dot>`.
- **6/8 probe input was malformed.** The compared `dorico-meter-key.musicxml`
  is the hand-written probe input, not a Dorico export. It declares
  `<divisions>2</divisions>` but writes a dotted quarter as duration 6 (should
  be 3), so every bar holds 6/4 under a 6/8 meter. Dorico imported the notated
  types (dotted quarters, 3/8 each); Scorelint's MusicXML reader trusted
  `<duration>` (3/4 each). Neither Dorico nor its reader is at fault.
- **MuseScore glissando export.** `exportmusicxml.cpp` chooses the tag from the
  line shape only: straight lines become `<slide line-type=...>`, wavy lines
  `<glissando line-type="wavy">`. The playback style (chromatic, white keys,
  black keys, diatonic, portamento) and the harp flag are not exported, so
  only the native reader can lint them. In the samples, Xenoblade's four harp
  glissandi use the chromatic playback style, which a pedal harp cannot play.

### Native fixability

| Source | Stable element identity | In MusicXML export |
| --- | --- | --- |
| MuseScore 4.4+ | `<eid>` on every note, chord, rest, clef, key, meter, dynamic and staff text in all three real files; read on load and written back unchanged (`TRead::readItemEID`, `TWrite::writeItemEid`) | none |
| Dorico | Event entity IDs; in-place edits (respelling, instrument change) kept IDs 13 to 16, while re-entered notes received new IDs | none |
| Viritura MNX | Event and note `id` | n/a (native) |

No exporter writes element IDs. A finding produced from an export can only be
mapped back positionally (part, measure, voice, onset, pitch), which requires
reading the native file anyway and fails whenever the export differs from the
source, as it did in every score above.

### Rule ergonomics

Non-blank reader lines needed in the spike to serve the five rules:

| Native custom model | MNX | MusicXML |
| --- | --- | --- |
| 25 | 61 | 48 |

MNX needed written-pitch derivation from sounding pitch and transposition,
written-key derivation, container flattening (grace, tuplet), and an ID map to
resolve glissando targets. MusicXML needed attribute state, chord handling and
start/stop pairing. Both would be absorbed by a shared query layer, so this is a
cost paid once per format, not per rule.

## Conclusions

1. **Native readers are required regardless of representation.** Fixes need
   stable source anchors, and no export carries them. Exports also lose or
   generalize facts (instrument identity, separate concert and displayed keys)
   and depend on the application opening the file headlessly. Native readers
   must report what the application displays, not what a correct score would
   show, or they hide the setup errors a linter should catch.
2. **Raw MusicXML is not a safe rule input on its own.** A reader must handle
   exporter conventions (`<slide>`, `strings.group`) to avoid missed or wrong
   findings. On Touhou, though, it was more faithful than the native and MNX
   paths, which hid a real key setup error. It remains useful as a
   read-only fallback for applications without a native reader, with findings
   marked as not fixable.
3. **MNX and the custom model carried the same facts in the spike.** The
   choice between them is therefore about cost, not correctness:
   - MNX as the carrier needs `_x` extensions for instrument identity,
     glissandi, techniques, written and displayed pitch, and a source anchor on
     nearly every element. Pitch is sounding, so written facts are derived.
   - The custom model already holds those facts directly but is a new,
     unstandardized schema.

## Recommendation

- Keep native readers as the primary path and MusicXML as a read-only fallback.
- Make rules depend on a query layer (events per voice, written and sounding
  pitch, key and clef at a position, instrument identity, spanners) rather than
  on storage. The spike shows that this layer is where format differences live.
- Keep the custom model as the storage behind that layer for now, and add an
  MNX export of it (with `_x.scorelint` for the extra facts) for
  interoperability and debugging. This keeps MNX available without making
  every rule pay MNX's derivation cost.

Revisit this if MNX 1.0 adds instrument identity, glissando and string
techniques (the coverage table lists most as planned), or if another tool needs
to consume Scorelint's intermediate form directly.

## Follow-ups

- Fix the Viritura ottava pitch handling on import and export.
- Native reader: `<InstrumentChange>`, MuseScore beams, separate displayed
  (ottava) pitch from written pitch.
- MusicXML reader: `<slide>`, check `<duration>` against `<type>` and `<dot>`.
- Map Dorico instrument IDs (`wind.clarinet.bflat`) to MusicXML sounds
  (`wind.reed.clarinet.bflat`).
