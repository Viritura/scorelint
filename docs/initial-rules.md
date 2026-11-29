# Initial rule cases

These cases define the first version's rules before the query layer is
formalized. Each rule has a finding, an intentional non-finding, and an
unavailable-data case. Tests in `scorelint-rules` exercise them with small
scores, and adapter tests check that MuseScore and MNX supply the facts.
See [the rule catalog](rule-catalog.md) for candidates outside this scope.

## Configuration

A rule setting is either a level or an object with a level and options:

```json
{
  "version": 1,
  "preset": "orchestra",
  "rules": {
    "spelling/chromatic-direction": { "level": "info", "options": { "minLength": 5 } }
  },
  "parts": {
    "P3": {
      "rules": {
        "orchestral/clef": { "options": { "clefs": { "tenor": "off" } } }
      }
    }
  }
}
```

Options are layered: rule defaults, then the preset, then project and score
configuration, then part overrides. Objects merge key by key, and other
values replace earlier ones. Each rule validates its options; unknown options,
wrong types, and options on rules without options are errors.

| Preset | Conventions |
| --- | --- |
| `orchestra` (default) | Orchestral clef conventions for strings, brass, and bassoon; orchestral transpositions |
| `brass-band` | British brass band: tenor trombones and euphoniums in treble clef, transposed in B-flat |
| `none` | No instrument conventions; instrument rules check only explicit configuration |

## Structure

### `rhythm/tie-pitch` (check, warning)

- **Finding:** a tie links C4 to D4.
- **Non-finding:** a tie links G-sharp 4 to A-flat 4, which sound the same. Set
  `allowEnharmonic: false` to report enharmonic ties under a stricter house
  style.
- **Unavailable:** MusicXML pairs ties by pitch, so a mismatch cannot be
  expressed; Dorico derives ties. Both report the rule as not checked. A tie
  target that cannot be found is a limitation, not a finding.

## Instrument

### `orchestral/clef` (check, warning)

Policy is a level per clef. `off` means allowed; any other level reports the
clef at that severity. Clefs not listed for a known instrument use the rule
level. Clef names are `treble`, `bass`, `alto`, `tenor`, `soprano`,
`mezzo-soprano`, `baritone`, `percussion`, and octave forms such as
`treble-8vb` and `bass-8va`.

- **Finding:** viola in bass clef (error in the orchestra preset); cello in
  alto clef (warning); double bass in tenor clef (warning); violin in
  `treble-8va`.
- **Non-finding:** cello in tenor clef; viola in treble clef; a double bass
  part configured with `"clefs": { "tenor": "off" }`.
- **Unavailable:** unknown instrument identity, or an instrument the preset
  does not describe, with no configured policy.

Options: `instruments` maps a sound ID to clef levels; `clefs` applies to the
part being configured. The existing `allowedClefs` part setting is shorthand
for allowing exactly those clefs.

### `instrument/transposition` (check, warning)

- **Finding:** a tenor trombone written in B-flat treble clef under the
  orchestra preset.
- **Non-finding:** the same part under `brass-band`; a clarinet in A.
- **Unavailable:** unknown instrument identity or transposition.

Options: `instruments` maps a sound ID to a list of accepted transpositions,
each `{ "diatonic": n, "chromatic": n }` from written to concert pitch.

### `instrument/transposed-key` and `orchestral/range`

These keep their prototype behavior. Disable `instrument/transposed-key` for
polytonal works. Ranges remain configurable per part.

MuseScore stores written keys of transposing staves only for scores saved in
transposed view. The reader takes the pitch display from `score_style.mss` in a
`.mscz`, an embedded `<Style>`, or, in the CLI, a `score_style.mss` beside a
`.mscx`. For concert-pitch `.mscz` files, saved part excerpts are checked
against the corresponding full-score instruments when their key-signature
coverage is complete. Without a usable excerpt, written keys are derived from
the transposition and are not checked. Without style information, only stored
`actualKey` values are checked. Unchecked keys are reported as incomplete
coverage.

## Notation

### `harp/glissando-style` (check, warning)

- **Finding:** a straight harp glissando under the default wavy preference,
  or a wavy line with `"options": { "style": "straight" }`. Dashed and dotted
  MusicXML lines also differ from either preference.
- **Non-finding:** a matching harp line, a non-harp part, or portamento/slide
  rather than glissando. Instrument and rule overrides apply per part.
- **Unavailable:** an unknown instrument, Dorico line style, or an omitted
  MuseScore type without saved style settings. Unknown style is not assumed
  to be straight or wavy.

The preference is applied to each glissando even if every line in the score
uses the same nonpreferred style. It is a house-style policy, not a universal
notation requirement. The only option is `style`, accepting `wavy` (default)
or `straight`; setting the rule to `off` disables the policy.

Line-style marks are independent of pitch and endpoint resolution, so
glissandi starting on chords or with unresolved targets can still be checked.
MNX extension omission means straight; MusicXML omission means wavy.
MuseScore reads the line's `glissandoType` (not its playback
`glissandoStyle`), then embedded or external saved style. An archive without
a style file uses the format's straight default. Findings carry the source
location and an advisory style-change suggestion, not an automatic edit.

### `strings/slur-tenuto` (suggestion, warning)

- **Finding:** consecutive C4 quarter notes under a violin slur with no
  articulation strokes may look like a tie. Suggest tenuto on the repeated
  notes to show separate bow impulses.
- **Non-finding:** both notes carry tenuto, staccato, staccatissimo, or
  portato; the notes are tied; the pitches differ; or the part is not violin,
  viola, cello, or double bass. C4-D4-C4 under one slur is not a repeated pair.
- **Unavailable:** Dorico slurs and articulations are not read. Unknown
  instruments or pitches, unresolved endpoints, chords, grace notes,
  cross-staff/voice slurs, and uncertain rhythmic continuity cannot establish
  this pattern. Coverage reports those limitations instead of guessing.

MNX, MusicXML, and MuseScore supply the facts. Pairs follow one voice on one
staff and can cross a known barline. A warning points to a note missing its
mark and includes the pair and slur endpoints as related locations. Duplicate
or nested slurs do not duplicate a finding for the same pair. The suggested
change is advisory, not an automatic edit or a claim about intended bowing.
There are no rule options; set the level to `off` globally or per part when
another convention is intended.

### `rhythm/strong-boundary` and `rhythm/beam-boundary` (suggestion, info)

- **Finding:** a half note starting on the second eighth of 6/8; a beam
  across the middle of 4/4; a half rest starting on beat 2 of 4/4 or 3/4; a
  quarter rest on the second eighth of 4/4.
- **Non-finding:** quarter, half, quarter in 4/4 with `allowSyncopation`
  (default true); half rests on beats 1 and 3 of 4/4; a dotted quarter rest
  on a 6/8 beat; a beam following an explicit `2+2+3` grouping in 7/8.
- **Unavailable:** for beams, a meter without a known grouping, such as 5/8
  without groups, unless `meterGroups` supplies one. The strong-boundary check
  uses conventional default groupings instead. Tuplets are partial.

Options: `meterGroups` maps a meter such as `"7/8"` to beat groups in that
meter's unit, used when the source has none; for strong boundaries every
group boundary then becomes primary. `allowSyncopation` (strong boundary only)
allows a note, not a rest, that starts and ends on beats.

## Spelling

Melodic passages follow one voice on one staff and continue across barlines
when the voice is continuous. Rests, chords, ties, and grace notes end a
passage.

Each spelling finding carries a `confidence` of `low`, `medium`, or `high`,
the `evidence` behind it, and an `excerpt` of nearby pitches with the flagged
note in brackets and `|` at barlines. Evidence prefixed with `+` raised the
confidence and `-` lowered it. The signals are:

- whether the original or the suggested spelling fits the key signature;
- whether the suggestion is an unusual spelling such as E-sharp or C-flat;
- whether respelling would split a repeated note;
- whether the altered note moves on by semitone in the direction the
  suggestion follows, sharps rising and flats falling. A semitone approach
  counts only for the last note of a passage, so augmented seconds and other
  leaps carry no direction;
- for `accidental-churn`, whether the alternation crosses a barline, which
  already restates accidentals;
- whether the part is a harp, whose spelling follows pedal settings that
  Scorelint does not model;
- whether another spelling rule independently proposes the same respelling.

Set `minConfidence` on a rule or part to hide weaker findings, for example
`"spelling/melodic-interval": { "minConfidence": "medium" }`. The CLI flag
`--min-confidence` applies a floor to every rule. Hidden findings are counted
as `belowMinConfidence` in the report.

### `spelling/melodic-interval` (suggestion, info)

A melodic interval should be spelled as the staff distance a reader expects
from its size: three semitones read as a third, not a second.

- **Finding:** F to G-sharp (augmented second), with A-flat as a suggestion
  when that respelling does not create an unusual interval with the next note.
- **Non-finding:** F to F-sharp (augmented unison), F to B (augmented
  fourth), and intervals listed in `allow`. After a note is reported, the
  interval that follows it is not reported again, so F, G-sharp, B-flat gives
  one finding rather than two.
- **Unavailable:** written spelling is unknown.

Options: `allow` lists accepted interval names such as `"A2"` or `"d7"`.
The default is `["A1", "A4", "d5"]`.

### `spelling/chromatic-direction` (suggestion, info)

- **Finding:** an ascending chromatic run spelled with flats.
- **Non-finding:** a run shorter than `minLength`; flats that are diatonic in
  the key signature.
- **Unavailable:** key signature unknown.

Options: `minLength` is the number of notes in the run, default 4.

### `spelling/accidental-churn` (suggestion, info)

- **Finding:** F-sharp, F-natural, F-sharp in G major where E-sharp avoids
  the repeated letter change.
- **Non-finding:** the same letter alternating where no in-key alternative
  exists.
- **Unavailable:** key signature unknown.

## Voices

Voice order comes from the source. MuseScore voice 1 is primary. MNX voice
labels have no defined order. For scores using Viritura's per-staff sequence
order, each rule can opt in with `assumeMnxSequenceOrder: true`, treating the
first present sequence per staff as primary. Coverage remains partial because
omitted or reordered sequences cannot establish the original voice order.

### `voice/secondary-without-primary` (suggestion, info)

- **Finding:** voice 2 carries notes for two consecutive measures in which
  voice 1 on that staff has no notes.
- **Non-finding:** voice 2 enters for one measure while voice 1 rests; voice
  2 runs alongside notes in voice 1.
- **Unavailable:** voice order unknown.

Options: `minMeasures` is the number of consecutive measures required,
default 2. `assumeMnxSequenceOrder` is off by default.

### `voice/stray-rest` (suggestion, info)

- **Finding:** voice 2 in a measure contains only visible rests; or a visible
  voice 2 rest has the same position and duration as a visible rest in voice 1
  (one finding per voice per measure).
- **Non-finding:** hidden rests; rests in voice 1; a secondary rest where the
  other voice has notes, such as each voice's own entry point; partially
  overlapping rests.
- **Unavailable:** voice order or rest visibility unknown.

Options: `assumeMnxSequenceOrder` is off by default. `duplicateRests` is on by
default; set it to false to report only measures of rests. MNX does not record
rendered rest visibility, so unknown-visibility rests are not reported as
visible.
