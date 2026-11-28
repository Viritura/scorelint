# Rule catalog

Candidate rules, collected before the query layer is designed, so that the
layer is shaped by what rules need rather than by what readers happen to
produce. Each rule lists the musical facts it depends on. The fact codes are
defined in [Facts](#facts) and tallied at the end.

Status: **built** (exists in `scorelint-core/src/rules`), or a priority for
new rules: **P1** (high value, facts mostly available), **P2** (high value,
needs new facts), **P3** (useful, heuristic or niche).

Fix: **auto** (one unambiguous edit), **suggest** (an edit the user picks
from), **none** (report only).

## Instrument setup

| Rule | Checks | Facts | Fix | Status |
| --- | --- | --- | --- | --- |
| `instrument/transposition` | Part transposition matches the instrument's standard (Bb clarinet, F horn, piccolo octave) | INST, TRANS | auto | built |
| `instrument/transposed-key` | Displayed key on transposing staves equals concert key transposed | INST, TRANS, KEY | auto | built |
| `instrument/identity` | Part has a specific instrument, not a generic template (`strings.group`, "Instrument 1") | INST, NAME | suggest | P1 |
| `instrument/name-numbering` | Doubled parts are numbered consistently (Fl. 1, Fl. 2), names match instruments | INST, NAME | suggest | P3 |
| `instrument/change-setup` | After an instrument change, clef, transposition and range follow the new instrument | INSTCHG, CLEF, TRANS | auto | P2 |
| `instrument/change-time` | Enough time to switch instruments (flute to piccolo, clarinet in Bb to A, mute on/off) | INSTCHG, TECH, TEMPO | none | P2 |
| `instrument/staff-count` | Harp, piano, celesta, organ use grand staves; single-line instruments use one | INST, STAVES | none | P3 |
| `instrument/score-order` | Standard orchestral order: woodwinds, brass, percussion, keyboards, harp, voices, strings | INST, ORDER | suggest | P3 |

## Range and register

| Rule | Checks | Facts | Fix | Status |
| --- | --- | --- | --- | --- |
| `orchestral/range` | Sounding pitch within the instrument's absolute range | INST, PITCH | none | built |
| `range/tessitura` | Time spent at range extremes (sustained high trumpet, low oboe) | INST, PITCH, DUR, TEMPO | none | P2 |
| `range/dynamic-register` | Dynamics impossible in a register: pp at the bottom of oboe or bassoon, pp at the top of trumpet, ff low flute | INST, PITCH, DYN | none | P2 |
| `range/brass-endurance` | Brass playing without rest for too long, especially high | INST, PITCH, DUR, TEMPO | none | P3 |
| `range/ottava-usage` | Ledger lines beyond about 4 where an ottava or clef change is standard; ottavas on instruments that never use them | INST, PITCH, CLEF, OTTAVA | suggest | P2 |

## Clefs

| Rule | Checks | Facts | Fix | Status |
| --- | --- | --- | --- | --- |
| `orchestral/clef` | Allowed clefs per instrument (no bass clef for viola, no alto for cello, treble not tenor for bass) | INST, CLEF | auto | built |
| `clef/churn` | Clef changes for only a few notes, or alternating clefs, where ledger lines would read better | CLEF, PITCH, DUR | suggest | P1 |
| `clef/ledger-excess` | Passages sitting far outside the staff in the current clef | CLEF, PITCH | suggest | P1 |
| `clef/change-position` | Clef changes placed after the barline instead of before the downbeat, or mid-beam | CLEF, BEAM | auto | P3 |

## Strings

| Rule | Checks | Facts | Fix | Status |
| --- | --- | --- | --- | --- |
| `orchestral/string-stops` | Double and triple stops playable on adjacent strings within a hand span | INST, PITCH | none | built |
| `strings/divisi` | Chords in a section part without div. or a stop-playable voicing | INST, SECTION, PITCH, TECH | suggest | P2 |
| `strings/harmonics` | Natural harmonics on real nodes; artificial harmonics with a fourth (or fifth/third) stretch | INST, PITCH, TECH | suggest | P2 |
| `strings/pizz-arco` | Pizz/arco state is clear, and switching has time | TECH, TEMPO | auto | P2 |
| `strings/bow-length` | Slurred passage too long for one bow at the dynamic and tempo | SLUR, DUR, DYN, TEMPO | none | P3 |
| `strings/open-string-technique` | Techniques that need an open string (open-string drones, some pizz chords) used on notes below the open string | INST, PITCH, TECH | none | P3 |

## Woodwinds and brass

| Rule | Checks | Facts | Fix | Status |
| --- | --- | --- | --- | --- |
| `orchestral/trombone-glissando` | Glissandi within one slide position range (no more than a tritone on one partial) | INST, GLISS | none | built |
| `winds/breath` | Phrases without a rest longer than a breath at the tempo | INST, DUR, TEMPO, SLUR | none | P2 |
| `winds/mute-time` | Mute on/off with enough rest | TECH, TEMPO | none | P2 |
| `winds/trill-viability` | Known hard or impossible trills (clarinet throat break, low flute) | INST, PITCH, ORN | none | P3 |
| `brass/horn-stopped` | Stopped horn notation consistent (+ and o), not in extreme low range | INST, PITCH, TECH | none | P3 |
| `brass/lip-trill` | Brass trills only between adjacent harmonics in the right register | INST, PITCH, ORN | none | P3 |

## Harp, keyboards and percussion

| Rule | Checks | Facts | Fix | Status |
| --- | --- | --- | --- | --- |
| `harp/glissando-style` | Harp glissando playback style is pedal-based, not chromatic or portamento | INST, GLISS | auto | P1 |
| `harp/pedal-feasibility` | Concurrent notes do not need two settings of one pedal (B and Bb together); pedal changes per beat stay realistic | INST, PITCH, SPELL, TEMPO | suggest | P2 |
| `harp/pedal-diagram` | Pedal setting shown at the start and when it changes | INST, PEDAL | suggest | P3 |
| `keyboard/hand-span` | Chords per hand within about a tenth | INST, PITCH, STAVES | none | P1 |
| `timpani/drums` | Distinct concurrent pitches no more than the drum count; retuning has time; pitches in each drum's range | INST, PITCH, TEMPO | none | P2 |
| `percussion/notehead-map` | Unpitched instruments use consistent staff positions and noteheads | INST, PERC | none | P3 |

## Spelling

| Rule | Checks | Facts | Fix | Status |
| --- | --- | --- | --- | --- |
| `spelling/chromatic-direction` | Sharps ascending, flats descending in chromatic lines | SPELL, KEY | auto | built |
| `spelling/accidental-churn` | Fewest respellings (E# rather than alternating F and F#) | SPELL, KEY | auto | built |
| `spelling/augmented-second` | Augmented seconds that should be minor thirds | SPELL | auto | built |
| `spelling/redundant-accidental` | Accidentals that repeat the key or the bar's state without a courtesy reason | SPELL, KEY, ACC | auto | P1 |
| `spelling/missing-courtesy` | Courtesy accidentals after a bar line, a tie, or an alteration in another octave | SPELL, KEY, ACC, TIE | auto | P1 |
| `spelling/double-accidental` | Double sharps and flats where a simple spelling has the same function | SPELL, KEY | suggest | P1 |
| `spelling/unison-consistency` | Parts doubling a line at the unison or octave spell it the same way (after transposition) | SPELL, TRANS, XPART | auto | P1 |
| `spelling/transposed-key-extreme` | Transposed part keys beyond 6 sharps or flats where an enharmonic key is standard (Bb clarinet in C# major) | KEY, TRANS | suggest | P2 |
| `spelling/harmonic-function` | Spelling matches the harmony (leading tone sharpened, not flattened submediant) | SPELL, KEY, XPART | suggest | P3 |

## Rhythm and notation

| Rule | Checks | Facts | Fix | Status |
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

| Rule | Checks | Facts | Fix | Status |
| --- | --- | --- | --- | --- |
| `dynamics/entry` | Every entry after a long rest, and every part's first note, has a dynamic | DYN, DUR, TEMPO | suggest | P1 |
| `dynamics/hairpin-target` | Hairpins end in a dynamic, or the next dynamic matches their direction | DYN | suggest | P2 |
| `dynamics/ensemble-consistency` | Parts playing the same material together have matching dynamics | DYN, XPART | suggest | P2 |
| `articulation/conflict` | Contradictory articulations (staccato with fermata, accent on a tie continuation) | ART, TIE | auto | P2 |
| `slur/sanity` | Slurs over a single note, over rests, or connecting the same pitch (likely a tie) | SLUR, PITCH, TIE | suggest | P2 |
| `technique/state-clear` | Techniques that persist (con sord., pizz., sul pont., 8va) are cancelled or restated after section breaks | TECH | suggest | P3 |

## Playback coherence

These matter for scores whose audio is the deliverable (mockups, rehearsal
tracks). They need native readers because MusicXML exports drop the data.

| Rule | Checks | Facts | Fix | Status |
| --- | --- | --- | --- | --- |
| `playback/glissando-style` | Glissando playback style suits the instrument (portamento for trombone and strings, pedal or diatonic for harp) | INST, GLISS | auto | P1 |
| `playback/notation-mismatch` | Playback overrides that contradict the notation (velocity overrides against a printed dynamic) | DYN, PLAY | suggest | P3 |

## Facts

| Code | Fact | Available today |
| --- | --- | --- |
| PITCH | Written and sounding pitch per note | yes |
| DUR | Start and duration per event | yes |
| METER | Meter, including beat groups | yes |
| KEY | Displayed and concert key per staff | yes (MuseScore, partial elsewhere) |
| CLEF | Clef per staff over time | yes |
| INST | Instrument identity | yes (generic templates lose it) |
| TRANS | Part transposition | yes |
| SPELL | Step, alter, octave per note | yes |
| BEAM | Beam groups | partial (missing for MuseScore) |
| VOICE | Voice membership | yes |
| GLISS | Glissando endpoints, line type, playback style, harp flag | endpoints only |
| TIE | Tie start and target | flag only, no target |
| TUPLET | Tuplet ratio and span | flag only |
| NAME | Part and instrument names | partial |
| STAVES | Staves per part | partial |
| TEMPO | Tempo map, to convert beats to seconds | no |
| DYN | Dynamics and hairpins | no |
| TECH | Persistent technique state: arco/pizz, mutes, harmonics, stopped, sul pont. | no |
| INSTCHG | Instrument changes over time | no |
| SLUR | Slurs | no |
| ART | Articulations | no |
| ORN | Ornaments, trills | no |
| ACC | Displayed accidentals, including courtesy and editorial | no |
| OTTAVA | Ottava spans, separate from pitch | no |
| SECTION | Solo or section (from instrument or name) | no |
| XPART | Vertical slices across parts at a time | no (query layer) |
| PEDAL | Harp pedal diagrams | no |
| PERC | Percussion map and noteheads | no |
| ORDER | Score order of parts | implicit |
| PLAY | Playback overrides | no |

### Fact tally

Rules needing each missing fact (P1 and P2 only):

| Fact | P1 | P2 | Comment |
| --- | --- | --- | --- |
| TEMPO | 1 | 7 | Unlocks every time-based check: changes, breath, retuning, pedals |
| XPART | 1 | 1 | A query-layer capability, not a reader fact |
| DYN | 1 | 3 | Plus hairpins |
| TECH | 0 | 5 | State over time, same shape as clef and key |
| ACC | 2 | 0 | Spelling fixes need it to edit displayed accidentals |
| INSTCHG | 0 | 2 | Also fixes the Hyrule piccolo pitch error |
| GLISS (style) | 2 | 0 | MuseScore native only |
| TIE target | 2 | 2 | Spanners with start and end anchors |
| SLUR | 0 | 2 | Same spanner shape as ties |
| OTTAVA | 0 | 1 | Needed anyway for correct displayed pitch |

## What this means for the query layer

1. **State over time is the main shape.** Clef, key, instrument, technique,
   mute, pedal setting, ottava and dynamic are all "value in effect at this
   position on this staff". One generic timeline query serves them all.
2. **Time in seconds.** A tempo map that converts score position to seconds
   is needed by eight P1/P2 rules and is cheap to provide.
3. **Vertical slices.** Cross-part queries ("what sounds at this moment, in
   which parts") serve unison spelling, ensemble dynamics, timpani, harp
   pedals and divisi.
4. **Spanners as first-class.** Slurs, ties, hairpins, glissandi, ottavas and
   tuplets need start and end anchors with source locations, both for rules and
   for fixes.
5. **Displayed accidentals.** Spelling fixes must change what is printed, so
   the model needs the displayed accidental, not just the alteration.

Suggested first batch, using facts that already exist or are cheap to add:
`harp/glissando-style`, `playback/glissando-style`, `instrument/identity`,
`rhythm/rest-grouping`, `rhythm/full-measure-rest`, `rhythm/voice-fill`,
`rhythm/tie-pitch`, `keyboard/hand-span`, `clef/churn`, and
`spelling/unison-consistency` (the first vertical-slice query). Then add TEMPO
and DYN together for `dynamics/entry` and the time-based checks.
