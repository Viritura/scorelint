# Rule catalog

Candidate rules, collected before the query layer is designed, so that the
layer is shaped by what rules need rather than by what readers happen to
produce. This is a discussion catalog, not a commitment to implement every
candidate. Each rule lists the musical facts it may need.

**Prototype** means some related behavior exists, not that the proposed rule or
its configuration is complete. Priorities are **P1** (valuable and relatively
well-defined), **P2** (needs more context or data), and **P3** (exploratory).
Deferred items do not impose requirements on the initial model.

Rule behavior should be configurable as allowed, warning, or error where a
house style or ensemble convention changes the answer. Ensemble presets can
provide defaults, but users must be able to override them. Adapter-specific
instrument IDs should map to a shared taxonomy when possible, not force source
formats to use MusicXML IDs. Unknown or intentionally generic instruments,
patches, reductions, and choir parts must remain representable.

**Mode** distinguishes a policy check from an advisory suggestion or an
optional analysis; severity is a separate setting. A policy check is
deterministic given its inputs, but the policy itself is not a universal musical
law. Playability analyses need explicit assumptions and must not present a
performer-dependent judgment as a definite error.

In the recommended preset, `warning` means the notation is probably wrong,
and `info` flags a convention an engraver may intentionally break. A project
or a house-style preset can choose a stricter level for its own conventions.
Leave checks off by default when published practice has no consistent baseline.

The prototype emits findings and semantic suggestions. Rules never write;
`scorelint fix` hands proposals to a format writer, which re-checks each target
against the current source and applies only what it can do safely. Writers
exist for MNX (`fillMeasureRests`, `regroupRests`, `respell`, `moveSlurEnd`,
`splitEvent`, and `splitBeam`) and uncompressed MusicXML (`fillMeasureRests`,
`regroupRests`, and `respell`). Automatic fixes are not promised by
the mode or priority. A fix must preserve the intended music and be safe for
the source format.

## What makes a useful rule?

Each proposed rule should name:

1. The **observable pattern** and the score locations that demonstrate it.
2. Its applicable convention or explicit assumptions, including ordinary
   counterexamples and intentional exceptions.
3. The facts it requires and what happens when an adapter cannot supply them.
   Missing or inferred information must not be treated as certain absence.
4. At least one finding example and one non-finding example, before the rule is
   promoted to an implementation commitment.

A pattern can be observable without being wrong. For example, a beam may cross
a beat boundary intentionally, and an augmented second may be harmonically
appropriate. Prefer an advisory or opt-in policy where intent cannot be known.

## Observable pattern families

These are examples that shape the data requirements, not a proposed query API.

| Pattern | Observable evidence | Example candidates |
| --- | --- | --- |
| Element and context | An authored element and the instrument, clef, key, or style in effect at its position | Clef convention; transposed key |
| Ordered passage | Neighboring written notes or events in the same voice, including across barlines | Chromatic direction; melodic spelling; clef choice |
| Event or span and boundary | Note, rest, or beam start and end against an explicit metric grouping | Strong-beat and beam grouping |
| Linked endpoints | Explicitly related notes or spanners, with the positions of their starts and ends | Tie pitch; slur ending on a tied note |
| Simultaneity | Notes or events overlapping in time, potentially across voices or staves | Optional string and keyboard analyses |

These families can support new rules without assuming they are all needed in
the first version. In particular, simultaneity does not establish that parts
play the same musical material, which player or hand plays a note, or whether a
chord should be divided.

## Instrument setup

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `instrument/transposition` | Compare the declared instrument and transposition against a chosen writing convention; recognize A and Bb clarinets as distinct and allow historical or ensemble overrides | INST, TRANS | check | prototype with `orchestra` and `brass-band` presets |
| `instrument/transposed-key` | Compare the displayed and concert keys for a known transposition and pitch view; allow disabling for polytonal works | INST, TRANS, KEY | check | prototype; MuseScore pitch view and saved part excerpts; exceptions need work |
| `instrument/part-labeling` | Defer until a testable convention accounts for doubled parts and multi-instrument books such as Reed 1 | INST, NAME, PLAYER | deferred | deferred |
| `instrument/change-consistency` | Compare clef and transposition with the configured convention for an explicitly associated instrument change, including changes represented across staves | INSTCHG, CLEF, TRANS | suggestion | P2 |
| `instrument/score-order` | Compare the visible part order with a chosen ensemble preset, such as orchestral or band order | INST, ORDER | suggestion | P3 |

Mapping an instrument identity is a data capability, not a finding by itself.
Unmapped instruments, reductions, choir parts, and patch names can be intentional.

## Range and register

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `orchestral/range` | Report a sounding pitch outside an explicitly selected range when instrument and transposition are known; a configured threshold is not proof of physical impossibility | INST, PITCH | check | prototype uses approximate defaults |

## Clefs

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `orchestral/clef` | Compare clefs and, when available, ottava usage with instrument and ensemble conventions; distinguish octave clefs from 8va or 8vb spans | INST, CLEF; OTTAVA for spans | check | clefs and per-clef severity prototyped; ottavas pending |
| `clef/choice` | Suggest a clef or ottava change, or a return to the usual clef, based on a passage's register and ledger-line burden | INST, CLEF, OTTAVA, PITCH, DUR | suggestion | P2 |
| `clef/change-position` | Suggest placing a clef before a barline when only rests or empty space occur between the barline and the first affected note; otherwise place it immediately before that note | CLEF, DUR, VOICE | suggestion | P2 |

## Strings

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `strings/playability` | Explore stops, harmonics, and open strings under explicit tuning and technique assumptions; do not require divisi or assume a player's division choices | INST, PITCH, TECH, TUNING | optional analysis | stop-check prototype; wider analysis deferred |

## Woodwinds and brass

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `orchestral/trombone-glissando` | Explore slide paths using a configured trombone, including F and bass triggers; report uncertainty when configuration is unknown | INST, GLISS, CONFIG | optional analysis | prototype supports tenor and optional F attachment only |

The prototype's `orchestral/string-stops` and `orchestral/trombone-glissando`
rules are opt-in analyses and are off by default.

## Harp, keyboards and percussion

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `harp/pedal-feasibility` | Explore pedal feasibility only with explicit assumptions; pedal diagrams are source-specific and their absence is not an error | INST, PITCH, SPELL, PEDAL | optional analysis | deferred |
| `keyboard/hand-span` | Explore hand span across staves only when hand assignments and a reach are known; a staff is not necessarily a hand | INST, PITCH, STAVES, HAND | optional analysis | deferred |
| `timpani/drums` | Explore feasibility against an explicitly configured drum inventory and tuning assumptions | INST, PITCH, TEMPO, CONFIG | optional analysis | deferred |
| `percussion/notehead-map` | Defer portable linting until source-specific percussion maps and notehead conventions can be normalized reliably | INST, PERC | deferred | deferred |

## Spelling

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `spelling/horizontal-contour` | Suggest pitch-preserving spellings using melodic interval, chromatic direction, key, and accidental repetition; do not assume augmented intervals are always wrong | SPELL, KEY, VOICE | suggestion | split into `spelling/melodic-interval`, `spelling/chromatic-direction`, and `spelling/accidental-churn` |
| `spelling/redundant-accidental` | Suggest reviewing an explicit accidental that repeats known accidental state, without removing intentional courtesy marks | SPELL, KEY, ACC | suggestion | P2 |
| `spelling/missing-courtesy` | Suggest a courtesy accidental only under a selected house style | SPELL, KEY, ACC, TIE | suggestion | P2 |
| `spelling/double-accidental` | Suggest an alternative only with sufficient context; a double accidental may be harmonically intentional | SPELL, KEY | suggestion | P3 |
| `spelling/unison-consistency` | Compare spellings only after a reliable way to identify genuinely doubled material is defined | SPELL, TRANS, XPART | deferred | deferred |
| `spelling/transposed-key-extreme` | Suggest a conventional enharmonic transposed key only when the selected ensemble profile supports it; allow historical and polytonal exceptions | KEY, TRANS | suggestion | P2 |
| `spelling/harmonic-function` | Harmony-aware spelling such as leading-tone function | SPELL, KEY, HARMONY, XPART | deferred | substantial analysis |

`spelling/melodic-interval` covers more than augmented seconds without assuming
harmonic function: a minor third should look like a third, not a second. For
example, F-sharp to F-natural might be clearer as F-sharp to E-sharp in
context, but that is a suggestion, not a universal rule. Melodic passages
continue across barlines.

## Voices

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `voice/secondary-without-primary` | A secondary voice carries notes for several measures while the primary voice on that staff has none, which often means music was entered in the wrong voice | VOICE, DUR | suggestion | prototype; MuseScore or opt-in MNX ordering |
| `voice/empty-voice` | A voice contains only space in a measure while another voice on the same staff has notes; some notation applications may still count it during multi-voice layout | VOICE | suggestion | prototype |
| `voice/stray-rest` | A secondary voice contains only visible rests in a measure, a voice of only rests shares a staff with a voice of notes, or a visible secondary rest duplicates another voice's rest at the same position, which is often left over from editing | VOICE, DUR, VISIBLE | suggestion | prototype |
| `voice/blank-measure` | A staff has no notes, rests, or space in a measure, so nothing is printed where standard practice shows a whole-measure rest | VOICE, DUR | suggestion | prototype; off by default |

Voice roles come from the source format, not from opaque labels. MuseScore
provides voice order; MNX voice labels have no defined order. An opt-in per-staff
sequence-order assumption enables these checks for MNX with partial coverage.
`voice/empty-voice` only needs event voice labels, not voice order.

## Rhythm and notation

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `rhythm/strong-boundary` | A written note or rest crosses a configured strong beat; syncopation or other grouping may be intentional | METER, DUR | suggestion | prototype with `meterGroups` and `allowSyncopation` |
| `rhythm/beam-boundary` | An explicit beam crosses a configured beat group; intentional beam overrides are allowed | METER, BEAM | suggestion | prototype with `meterGroups` |
| `rhythm/rest-grouping` | Adjacent rests in one voice that the selected grouping convention writes with fewer rests; splitting a rest that obscures the beat is covered by `rhythm/strong-boundary` | METER, DUR, VOICE | suggestion | implemented with `meterGroups`; fixes for MNX and MusicXML |
| `rhythm/compound-grouping` | Written durations or beams conflict with a selected grouping, such as 3+3 in 6/8 | METER, DUR, BEAM | suggestion | P1 |
| `rhythm/voice-fill` | Check measure completeness only where the source and measure explicitly require a fully represented voice; allow pickups, implicit rests, and other valid omissions | METER, DUR, VOICE | check | P2 |
| `rhythm/full-measure-rest` | Suggest a whole-bar rest form where the selected notation convention requires one | METER, DUR | suggestion | P2 |
| `rhythm/tie-pitch` | Compare notes at explicitly linked tie endpoints under the source's tie semantics; do not infer that a slur was intended | TIE, PITCH, SPELL | check | prototype; MuseScore and MNX only |
| `rhythm/tuplet-sanity` | Check a represented tuplet's ratio and contents only when its span and written values are available | TUPLET, DUR | check | P2 |
| `rhythm/meter-grouping` | Compare beams in an additive meter with the declared or configured grouping, such as 2+2+3 in 7/8 | METER, BEAM | suggestion | P2 |

## Articulation, dynamics and spanners

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `dynamics/entry` | Defer until a useful, low-noise definition of an entry needing a dynamic exists | DYN, DUR | deferred | deferred |
| `dynamics/hairpin-direction` | Consider a suggestion only with comparable explicit start and end dynamics; a hairpin need not have an explicit target | DYN | suggestion | P3 |
| `articulation/notation` | Defer until a specific observable conflict is defined; staccato marks and augmentation dots are different and may coexist | ART, TIE | deferred | deferred |
| `slur/tie-interaction` | Check whether an authored phrase slur ends on the first or last note of a tie chain, as configured; exempt grace-to-principal slurs | SLUR, TIE | house-style check | MNX only; off by default, enabled in `orchestral-modern` |
| `technique/state-consistency` | Defer until specific contradictory marks are defined; no cancellation is required at a section boundary or the end of a movement | TECH | deferred | deferred |

Playback settings are out of scope for portable notation linting because
software playback semantics vary. A source-specific playback analyzer could
be a separate tool, but should not be mixed with notation checks.

## Facts

This is an inventory of possible facts, not a requirement to add all of them
to the initial model. Availability describes the local prototype's model, not
uniform support across adapters. Deferred analyses do not determine the first
query layer.

| Code | Fact | Available today |
| --- | --- | --- |
| PITCH | Written and sounding pitch per note, plus displayed register where relevant | partial; source-dependent |
| DUR | Exact event timing and separately its written note or rest value, dots, and measure-rest form | partial; written values are not fully represented |
| METER | Meter and declared or configured beat groups | partial; groups can be unknown |
| KEY | Displayed and concert key per staff | partial; MuseScore records both |
| CLEF | Clef per staff over time, including octave clefs | partial; octave clefs need representation |
| INST | Source-native instrument mapped to a shared taxonomy when possible | partial; source-specific IDs and user overrides needed |
| TRANS | Transposition and pitch view in effect over time | partial; part-level transposition only |
| SPELL | Written step, alteration, and octave per note | partial; can be unavailable |
| BEAM | Beam groups | partial (missing for MuseScore) |
| VOICE | Voice and staff membership, and a primary or secondary role where the source defines one | partial; source-dependent |
| VISIBLE | Whether a rest or note is shown | MuseScore only |
| GLISS | Notated glissando endpoints and line appearance | endpoints only; playback settings out of scope |
| TIE | Tie start and target | MNX and MuseScore link endpoints |
| TUPLET | Tuplet ratio and span | flag only |
| NAME | Part and instrument names | partial |
| STAVES | Staves per part | partial |
| TEMPO | Tempo map for deferred time-based analyses | no |
| DYN | Dynamics and hairpins | no |
| TECH | Persistent technique state: arco/pizz, brass mutes, harmonics, stopped, sul pont. | no |
| INSTCHG | Instrument changes over time | no |
| SLUR | Authored slur endpoints, including explicit chord end notes | MNX only |
| ART | Articulations | no |
| ORN | Ornaments, trills | no |
| ACC | Displayed accidentals, including courtesy and editorial | no |
| OTTAVA | Ottava spans, separate from pitch | no |
| SECTION | Solo or section, when explicitly known | no |
| XPART | Relationships across parts, not proof of shared material | no dedicated query |
| PEDAL | Harp pedal state, where represented by a source format | no |
| PERC | Percussion map and noteheads | no |
| ORDER | Visible score order of parts | part order exists; layout can differ |
| PLAYER | Player/book relationship, including multi-instrument books | no |
| CONFIG | Instrument configuration such as trombone triggers or timpani inventory | partial; tenor F attachment can be configured |
| TUNING | String instrument tuning and technique assumptions | partial; open strings can be configured |
| HAND | Configurable hand-span assumptions across staves | no |
| PHRASE | Musical phrases distinct from slurs and bowing | no |
| HARMONY | Harmonic function and chord context | no |

## Examples that define the boundary

| Observable pattern | Applicable interpretation | Non-finding or incomplete case |
| --- | --- | --- |
| A double bass part uses tenor clef | Warn if the selected house style prefers treble over tenor | The style allows tenor, or instrument identity is unknown |
| An explicit beam crosses the second dotted-quarter beat in 6/8 | Suggest a break under a 3+3 grouping convention | A different grouping or an intentional override applies, or beams were not extracted |
| A slur ends at the first note of a tied chain | Apply the selected style for slurs ending at the tie's end | An older-edition style permits it, or slur or tie endpoints are unavailable |
| A melodic interval has an unusual written spelling | Suggest a pitch-preserving alternative when the available context supports it | The spelling is intentional, or harmonic context cannot be determined |
| A trombone glissando has known endpoints | An optional analyzer can evaluate configured slide paths | Trigger configuration or playing technique is unknown; do not report impossibility |

## What this means for the query layer

The initial requirements are the smallest common capabilities exercised by
selected rule examples, not a fixed schema or a generic timeline framework:

1. **Navigate score material:** ordered notes, rests, chords, voices, staves,
   measures, and exact positions, including passages across barlines. Keep
   written rhythmic notation separate from elapsed score duration.
2. **Read context at a position:** available instrument, clef, key, meter,
   transposition, and chosen house style. Preserve source-native identities,
   user overrides, and whether a fact is explicit, inferred, or unavailable.
3. **Follow explicit links and boundaries:** ties, slurs, beams, ottavas, and
   tuplets as needed, with their endpoints and source locations. Do not invent
   missing relationships or confuse an unsupported feature with an absent one.
4. **Report evidence and coverage:** findings identify the relevant locations,
   observed values, and assumptions; unavailable facts result in partial or
   not-checked coverage rather than a clean bill of health. Severity and
   optional suggestions are separate from detection.
5. **Keep source edits separate:** source references are tied to a revision;
   native writers, when available, decide whether a proposed edit can safely
   be applied. An enharmonic suggestion must preserve sounding pitch.

The prototype already has per-rule and per-part levels, findings with related
locations and assumptions, and coverage statuses. Ensemble presets, per-clef
severity, and rule options are prototyped. Reliable source-specific
availability, complete spans, and source
writers for MuseScore and Dorico are not yet established.

## Initial version

The first version targets proofreading: rules that find observable, usually
unintended patterns with low noise. Each rule's cases are specified in
[the initial rule cases](initial-rules.md).

| Area | Rules | Mode |
| --- | --- | --- |
| Structure | `rhythm/tie-pitch` | check |
| Instrument | `orchestral/clef`, `instrument/transposition`, `instrument/transposed-key`, `orchestral/range` | check |
| Notation | `rhythm/strong-boundary`, `rhythm/beam-boundary`, `rhythm/rest-grouping` | suggestion |
| Spelling | `spelling/melodic-interval`, `spelling/chromatic-direction`, `spelling/accidental-churn` | suggestion |
| Voices | `voice/secondary-without-primary`, `voice/empty-voice`, `voice/stray-rest` | suggestion |

`spelling/melodic-interval` replaces the augmented-second prototype: it asks
whether a melodic interval is spelled as the number of staff steps a reader
expects, not whether one interval type is forbidden.

Later candidates remain in this catalog: slur, ottava, and hairpin endpoint
completeness; `rhythm/voice-fill`; `rhythm/tuplet-sanity`;
`slur/tie-interaction`; and clef choice. String stops and trombone glissandi
are kept as opt-in analyses and are off by default. Duplicate unisons are not
linted, because doubling is usually intentional.

### Customization

Rule behavior is shaped by four separate settings:

- **Policy:** what a convention allows, such as the clefs a double bass part
  may use. Presets supply policies for an ensemble type.
- **Sensitivity:** rule-specific thresholds, such as the length of a chromatic
  run or the number of measures a voice pattern must last.
- **Severity:** `off`, `info`, `warning`, or `error`. Severity changes how a
  finding is reported, not whether a pattern is detected.
- **Scope:** layers from built-in defaults, an ensemble preset, project and
  score configuration, and part overrides. Later layers win.

Options are typed and validated per rule; an unknown option is a configuration
error. A preset describes notation conventions for an ensemble, not performer
ability or musical intent. Unknown facts remain unknown regardless of
configuration.
