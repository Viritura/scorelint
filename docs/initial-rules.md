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
  "extends": ["scorelint:default"],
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

Options are layered: rule defaults, then inherited presets, then project and score
configuration, then part overrides. Objects merge key by key, and other
values replace earlier ones. Each rule validates its options; unknown options,
wrong types, and options on rules without options are errors.

See the [configuration guide](../README.md#configuration) for the preset list
and how to combine presets.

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
polytonal works. `allowNoKeyFor` lets selected instrument sound IDs use a
written key with no sharps or flats, whether implicit or explicit. Ranges
remain configurable per part.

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

### `slur/tie-interaction` (house-style check, off by default)

- **Finding:** an authored phrase slur ends on a tied note other than the one
  selected by `endpoint`. Choose `tie-start` for the first tied note or
  `tie-end` for the last. Editions vary; only use this check to enforce a house
  style. The `orchestral-modern` preset enables `tie-end` at `warning`.
- **Non-finding:** an untied target, a slur ending on the chosen tied note, or
  a grace-to-principal slur.
- **Unavailable:** readers other than MNX do not yet supply authored slurs.
  Unresolved endpoints and incomplete, branching, backward, or nonordinary
  tie chains are reported as incomplete coverage, not guessed.

MNX `endNote` selects a particular note of the `target` event. Without it, a
chord with a continuing tied note produces a low-confidence review advisory,
never a move proposal. With `tie-end`, an unambiguous endpoint with a complete ordinary
forward tie chain produces a `moveSlurEnd` semantic suggestion containing the
slur location, final event `target`, and final `endNote` locations. A host may
offer that proposal as an explicit quick fix; `scorelint fix` applies it to MNX
after re-checking that the slur still ends on a note tied through to the new
end. Proposals require IDs for
the final event and note, and are withheld when relevant reader limitations
leave the chain uncertain. As with other rules, severity and disabling can be
configured globally or per part.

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

### `rhythm/rest-grouping` (suggestion, info)

- **Finding:** two quarter rests on beats 1 and 2 of 4/4; two eighth rests on
  a beat; an eighth and a quarter rest on a 6/8 beat; a 4/4 bar written as two
  half rests.
- **Non-finding:** quarter rests on beats 2 and 3 of 4/4 or 3/4; quarter +
  eighth rests in simple time; rests in different voices, hidden rests, or
  rests in tuplets.
- **Unavailable:** measures without a known meter.

The rule uses the same conventional rest grouping as `rhythm/strong-boundary`.
When no groups are written, it inherits that rule's `meterGroups` for meters
without their own override. When both rules are on, it does not suggest a
replacement that `rhythm/strong-boundary` would split.

`scorelint fix` can apply the change to MNX and uncompressed MusicXML after
checking that the rests are still adjacent plain rests and that the replacement
preserves their timing and voice. Marked or referenced rests are skipped.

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

When the sounding pitch is known, a suggestion carries a `respell` edit that
`scorelint fix` applies to MNX and MusicXML after re-checking that the note
still sounds the same pitch.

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
  (one finding per voice per measure); or a voice contains only rests of
  unrecorded visibility while another voice on the same staff has notes. The
  last check does not need voice order: an extra voice, even with hidden
  rests, can fix the other voice's stem directions.
- **Non-finding:** hidden rests; rests in a ranked voice 1; a secondary rest where the
  other voice has notes, such as each voice's own entry point; partially
  overlapping rests; spacer-only voices; rests on a staff with no notes.
- **Unavailable:** voice order or rest visibility unknown for the
  visible-rest and duplicate checks; cross-staff events for the rest-only
  voice check.

Options: `assumeMnxSequenceOrder` is off by default. `duplicateRests` is on by
default; set it to false to report only measures of rests. MNX does not record
rendered rest visibility, so unknown-visibility rests are not reported as
visible.

### `voice/blank-measure` (suggestion, off)

- **Finding:** one or more consecutive measures in which a staff has no notes,
  rests, or space. Notes placed on it from another staff count as content. Each run is
  one finding at its first measure, with the remaining measures as related
  locations.
- **Fix proposal:** a `fillMeasureRests` semantic edit naming the staff and
  every measure of the run. A host or script may apply it as a whole-measure
  rest per measure, such as an MNX `fullMeasure` sequence. `scorelint fix`
  does this for MNX and uncompressed MusicXML after re-checking that each
  measure is still blank; other formats have no writer yet.
- **Report only:** a run of at most `cueGapMeasures` measures (default 4; 0
  disables this) that follows rests and leads into notes on the same staff,
  while no other staff of the part has content. Editions often print cue notes
  before an entrance, so the blank may stand for cues the source omits, and a
  rest would hide that.
- **Non-finding:** an explicit whole-measure rest or any rest or space; parts
  that a layout draws on a staff shared with another part, whose blank measures
  usually mark an instrument that is not playing.
- **Unavailable:** measures the reader could not represent, such as MNX
  measure repeats; readers without measure locations (MuseScore and Dorico).

### `voice/empty-voice` (suggestion, info)

- **Finding:** a voice contains only space events in a measure while another
  voice on the same staff has notes. This does not depend on voice ordering.
- **Non-finding:** a voice contains any note or rest as well as space; space
  appears on a staff with no notes in another voice.

The finding identifies likely leftover sequence content, not a guaranteed
engraving defect. Some notation applications may still count an empty voice
during multi-voice layout.
