# Rule catalog

Candidate rules, collected before the query layer is designed, so that the
layer is shaped by what rules need rather than by what readers happen to
produce. This is a discussion catalog, not a commitment to implement every
candidate. Each rule lists the musical facts it may need.

**Built** means a prototype exists, not that its behavior is settled. Priorities
for candidates are **P1** (valuable and relatively well-defined), **P2**
(valuable but needs more musical context or data), and **P3** (niche,
subjective, or exploratory).

Rule behavior should be configurable as allowed, warning, or error where a
house style or ensemble convention changes the answer. Ensemble presets can
provide defaults, but users must be able to override them. Adapter-specific
instrument IDs should map to a shared taxonomy when possible, not force source
formats to use MusicXML IDs. Unknown or intentionally generic instruments,
patches, reductions, and choir parts must remain representable.

Separate deterministic notation checks from opt-in musical analyses. A
playability or performance analysis needs explicit assumptions, should expose
uncertainty, and should not present a performer-dependent judgment as a
definite error. Fixes may be automatic only when the intended correction is
unambiguous.

## Instrument setup

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `instrument/transposition` | Part transposition matches the selected ensemble or score convention, with per-part overrides for historical and other exceptions | INST, TRANS | configurable | built prototype |
| `instrument/transposed-key` | Displayed key on transposing staves matches the configured written-pitch convention; allow disabling for polytonal works | INST, TRANS, KEY | configurable | built prototype |
| `instrument/identity` | Optional mapping from source-native instrument identity to a shared family; do not require a match for patches, reductions, choir, or custom instruments | INST, NAME | suggest | P2 |
| `instrument/part-labeling` | Part and player labels are plausible in context, including doubled parts and multi-instrument books such as Reed 1 | INST, NAME, PLAYER | suggest | P3 |
| `instrument/change-consistency` | Instrument changes remain consistent with clef, transposition, and range, regardless of whether the source uses a new staff or an in-staff change | INSTCHG, CLEF, TRANS | suggest | P2 |
| `instrument/score-order` | Part order follows the selected ensemble preset, such as orchestral or band order | INST, ORDER | suggest | P3 |

## Range and register

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `orchestral/range` | Sounding pitch outside a configured instrument's known range, only when instrument mapping and transposition are reliable | INST, PITCH | configurable | built prototype |

## Clefs

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `orchestral/clef` | Clef conventions per instrument and ensemble, including octave clefs; each convention can be allowed, warned, or disallowed by house style | INST, CLEF | configurable | built prototype |
| `clef/choice` | Advisory analysis of clef changes and ledger-line burden; can flag likely unnecessary changes or suggest a clef change, using context such as the share of notes in an extended range | CLEF, PITCH, DUR | suggest | P2 |
| `clef/change-position` | Place a clef change before the barline when only rests or empty space precede it; otherwise immediately before the note that needs it, following engraving practice | CLEF, BEAM | suggest | P2 |

## Strings

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `strings/playability` | Reassess the existing stop-check prototype as an opt-in analysis of stops, harmonics, and open-string constraints using instrument tuning and technique assumptions; do not require explicit divisi or treat a written divisi/stop as binding on player choices | INST, PITCH, TECH, TUNING | analysis | P2 |
| `strings/technique-state` | Check explicitly marked technique changes for contradictions, without assuming pizz/arco changes require a rest or that every technique must be cancelled at a section boundary | TECH | suggest | P3 |

## Woodwinds and brass

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `orchestral/trombone-glissando` | Optional glissando analysis using configured trombone type, slide positions, and F or bass triggers; report uncertainty when configuration is unknown | INST, GLISS, CONFIG | analysis | built prototype |
| `winds/breathing` | Optional phrase analysis for breath planning, not a fixed rule that every phrase needs a rest of a prescribed length | INST, DUR, TEMPO, PHRASE | analysis | P3 |
| `brass/technique-notation` | Candidate notation-consistency checks for explicit brass techniques; do not infer a player's choice to lip-trill, or enforce subjective extreme-range limits | INST, PITCH, TECH, ORN | configurable | P3 |

## Harp, keyboards and percussion

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `harp/pedal-feasibility` | Exploratory, opt-in pedal analysis only when pedal state and assumptions are available; avoid default warnings from inferred feasibility | INST, PITCH, SPELL, TEMPO, PEDAL | analysis | P3 |
| `keyboard/hand-span` | Optional hand-span analysis across both staves, accounting for notes split between staves and a configurable reach | INST, PITCH, STAVES, HAND | analysis | P2 |
| `timpani/drums` | Optional analysis against an explicitly configured drum inventory and tuning assumptions | INST, PITCH, TEMPO, CONFIG | analysis | P3 |
| `percussion/notehead-map` | Defer portable linting until source-specific percussion maps and notehead conventions can be normalized reliably | INST, PERC | none | deferred |

## Spelling

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `spelling/horizontal-contour` | Suggest spellings whose diatonic interval reflects melodic distance, while considering key, phrase direction, and minimizing needless respelling; augmented seconds are one example, not the whole rule | SPELL, KEY, PHRASE | suggest | built prototypes, needs redesign |
| `spelling/redundant-accidental` | Accidentals that repeat the key or the bar's state without a courtesy reason | SPELL, KEY, ACC | auto | P1 |
| `spelling/missing-courtesy` | Courtesy accidentals after a bar line, a tie, or an alteration in another octave | SPELL, KEY, ACC, TIE | auto | P1 |
| `spelling/double-accidental` | Double sharps and flats where a simple spelling has the same function | SPELL, KEY | suggest | P1 |
| `spelling/unison-consistency` | Parts doubling a line at the unison or octave spell it the same way (after transposition) | SPELL, TRANS, XPART | auto | P1 |
| `spelling/transposed-key-extreme` | Suggest a conventional enharmonic transposed key only when the selected ensemble profile supports it; allow overrides for historical and polytonal writing | KEY, TRANS | suggest | P2 |
| `spelling/harmonic-function` | Harmony-aware spelling such as leading-tone function | SPELL, KEY, HARMONY, XPART | suggest | deferred, substantial analysis |

## Rhythm and notation

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `rhythm/strong-boundary` | Notes cross the middle of the bar in 4/4 and similar | METER, DUR | auto | built |
| `rhythm/beam-boundary` | Beams follow the meter's beat groups | METER, BEAM | auto | built |
| `rhythm/rest-grouping` | Rests show beat structure (no half rest on beat 2 of 4/4, no dotted rests in simple meter mid-beat) | METER, DUR | auto | P1 |
| `rhythm/compound-grouping` | Compound meters show the dotted beat (6/8 as 3+3, not 2+2+2) | METER, DUR, BEAM | auto | P1 |
| `rhythm/voice-fill` | Each voice fills the bar exactly, or uses hidden or omitted rests deliberately | METER, DUR, VOICE | suggest | P1 |
| `rhythm/full-measure-rest` | Whole bar rests use the full-measure form, not a rest with the meter's duration | METER, DUR | auto | P1 |
| `rhythm/tie-pitch` | Tied notes have the same pitch; ties are not used where a slur is meant | TIE, PITCH | suggest | P1 |
| `rhythm/tuplet-sanity` | Tuplet ratios and contents add up; tuplets do not cross the beat or bar unnecessarily | TUPLET, METER | none | P2 |
| `rhythm/meter-grouping` | Additive meters (7/8 as 2+2+3) are beamed by the declared group | METER, BEAM | auto | P2 |

## Articulation, dynamics and spanners

| Rule | Checks | Facts | Mode | Status |
| --- | --- | --- | --- | --- |
| `dynamics/entry` | Suggest a dynamic at entries after long rests or at a part's first note, without treating its absence as inherently wrong | DYN, DUR, TEMPO | suggest | P1 |
| `dynamics/hairpin-direction` | Flag a hairpin that conflicts with an explicit target dynamic; do not require every hairpin to end at a dynamic | DYN | suggest | P2 |
| `articulation/notation` | Check only defined notation inconsistencies; distinguish a staccato mark from an augmentation dot, which may validly coexist | ART, TIE | configurable | P2 |
| `slur/tie-interaction` | Optional house-style check that a slur extends to the end of a tied note rather than stopping at the tie's first note; allow editions with different conventions | SLUR, TIE | configurable | P2 |
| `technique/state-consistency` | Flag explicit contradictions in technique markings; do not require a technique to be cancelled at a section boundary or the end of a movement | TECH | suggest | P3 |

Playback settings are out of scope for portable notation linting because
software playback semantics vary. A source-specific playback analyzer could
be a separate tool, but should not be mixed with notation checks.

## Facts

| Code | Fact | Available today |
| --- | --- | --- |
| PITCH | Written and sounding pitch per note | yes |
| DUR | Start and duration per event | yes |
| METER | Meter, including beat groups | yes |
| KEY | Displayed and concert key per staff | yes (MuseScore, partial elsewhere) |
| CLEF | Clef per staff over time | yes |
| INST | Source-native instrument mapped to a shared taxonomy when possible | partial; source-specific IDs and user overrides needed |
| TRANS | Part transposition | yes |
| SPELL | Step, alter, octave per note | yes |
| BEAM | Beam groups | partial (missing for MuseScore) |
| VOICE | Voice membership | yes |
| GLISS | Notated glissando endpoints and line appearance | endpoints only; playback settings out of scope |
| TIE | Tie start and target | flag only, no target |
| TUPLET | Tuplet ratio and span | flag only |
| NAME | Part and instrument names | partial |
| STAVES | Staves per part | partial |
| TEMPO | Tempo map, to convert beats to seconds | no |
| DYN | Dynamics and hairpins | no |
| TECH | Persistent technique state: arco/pizz, brass mutes, harmonics, stopped, sul pont. | no |
| INSTCHG | Instrument changes over time | no |
| SLUR | Slurs | no |
| ART | Articulations | no |
| ORN | Ornaments, trills | no |
| ACC | Displayed accidentals, including courtesy and editorial | no |
| OTTAVA | Ottava spans, separate from pitch | no |
| SECTION | Solo or section (from instrument or name) | no |
| XPART | Vertical slices across parts at a time | no (query layer) |
| PEDAL | Harp pedal state, where represented by a source format | no |
| PERC | Percussion map and noteheads | no |
| ORDER | Score order of parts | implicit |
| PLAYER | Player/book relationship, including multi-instrument books | no |
| CONFIG | Instrument configuration such as trombone triggers or timpani inventory | no |
| TUNING | String instrument tuning and technique assumptions | no |
| HAND | Configurable hand-span assumptions across staves | no |
| PHRASE | Musical phrases distinct from slurs and bowing | no |
| HARMONY | Harmonic function and chord context | no |

## What this means for the query layer

1. **Keep rules configurable.** Ensemble presets provide defaults, while
   per-rule allow, warning, and error settings accommodate house style,
   historical notation, and intentional exceptions.
2. **Do not collapse native identities.** Readers map source-specific
   instruments into a shared vocabulary where possible and preserve the
   original identity and user override. Many parts will intentionally remain
   unmapped.
3. **Separate lint from analysis.** Mechanical notation checks can produce
   deterministic findings. Playability and performance analysis needs
   instrument configuration, explicit assumptions, and an uncertainty-aware
   result rather than a blanket error.
4. **Model positions and spans.** State changes and spanners still need source
   anchors. The rule set does not yet justify a single broad query API; define
   only the queries required by a prioritized, testable first batch.
5. **Preserve printed spelling and source identity.** A spelling suggestion
   must target the written note and preserve the displayed accidental and
   source anchor. Harmony-aware respelling is a later, substantial analysis.

The strongest first candidates remain rhythm grouping, tie consistency,
configurable instrument and clef conventions, and source-aware spelling
suggestions. Defer subjective playability rules, software-specific percussion
maps, broad performance judgments, and playback lint until a concrete user
workflow and its assumptions are defined.
