# Scorelint

Scorelint is an experimental, editor-independent linter for musical content. It
normalizes MNX, partwise MusicXML, and MuseScore 4.4+ scores into a shared
model, applies the same Rust rules to every format, and emits findings with
locations, assumptions, suggestions, and coverage. It is a proof of concept,
not a substitute for a musician's judgment or a complete MNX, MusicXML, or
MuseScore validator.

## Try the demo

Install the CLI with npm (requires Node.js 18 or newer):

```sh
npm install -g @viritura/scorelint
```

The package supports Windows, macOS, and glibc-based Linux on x64 and ARM64.
Linux binaries are built on Ubuntu 22.04; Alpine Linux is not supported.

Download and run the demo (use `curl.exe` instead of `curl` in Windows
PowerShell):

```sh
curl -fL -o orchestral-demo.mnx https://raw.githubusercontent.com/Viritura/scorelint/main/fixtures/orchestral-demo.mnx
scorelint orchestral-demo.mnx
```

For more detail or machine-readable output:

```sh
scorelint --verbose orchestral-demo.mnx
scorelint --format json orchestral-demo.mnx
scorelint --format sarif orchestral-demo.mnx
```

The demo is also available in
[MusicXML](https://raw.githubusercontent.com/Viritura/scorelint/main/fixtures/orchestral-demo.musicxml)
and [MuseScore](https://raw.githubusercontent.com/Viritura/scorelint/main/fixtures/orchestral-demo.mscx).
All three contain the same deliberate issues and produce the same 12 findings
with the default `orchestra` preset. The CLI exits with status 1 because the
demo includes an error. The findings include viola
bass clef (an error), cello alto clef, double bass tenor clef, a range warning,
a rest and beam crossing the middle of a bar, ascending and descending
chromatic spellings, the F-natural/F-sharp versus E-sharp case, and an
augmented second. The demos also contain a difficult viola stop and a
questionable trombone glissando; those two rules are off by default and report
them once enabled. These examples demonstrate heuristics, not universal
prohibitions.

A separate `@viritura/scorelint-wasm` package exposes the MNX,
MusicXML, and MuseScore readers to Node.js and browsers; Dorico and external
plugins are unavailable in WebAssembly.

Pass one or more `.mnx`, `.musicxml`, uncompressed `.xml`, compressed `.mxl`,
`.mscx`, `.mscz`, or `.dorico` files to `scorelint`, or directories, which are
searched recursively. Hidden entries are skipped, and a plain `.xml` file is
included only when it has a MusicXML root. Linting never modifies a file; only
`scorelint fix` writes, as described in [Applying fixes](#applying-fixes). An `.mxl` is
read through its `META-INF/container.xml`, which names the score.
Score-timewise MusicXML is not supported.

`--rule` runs only the named rules, given as repeated flags or one
comma-separated list, for example
`scorelint --rule orchestral/clef,orchestral/range score.mnx`. External rules
are selected by their plugin ID. The whole configuration is still validated,
while settings, ignores, and plugins for other rules are skipped. Selection
does not override levels, so a rule configured `off` stays disabled. An unknown
rule ID is an error.

The exit status is 0 when no finding is an error, 1 when one is (or, with
`--strict`, when a check is incomplete), and 2 when a score or configuration
cannot be read. A score that cannot be read is reported on standard error, and
the other scores are still analyzed.

### Applying fixes

Rules propose edits; a writer for the score's format decides whether each one
can be applied safely. `scorelint fix` runs the same rules, with the same
configuration, `--rule`, and `--extends` options, then applies what it can:

```sh
scorelint fix --dry-run --rule voice/blank-measure score.mnx   # preview only
scorelint fix --rule voice/blank-measure score.mnx
```

Writers exist for MNX and uncompressed MusicXML (`.musicxml` or `.xml`) files;
edits for compressed `.mxl`, MuseScore, and Dorico files are reported as
skipped. Only enabled rules propose edits, so `voice/blank-measure` and
`slur/tie-interaction` must be turned on in configuration (`--rule` selects
rules but does not change their levels). Each writer re-reads the file,
re-checks every target, and splices the change into the original text, so the
rest of the file is kept byte for byte.

| Edit | Proposed by | MNX | MusicXML |
|---|---|---|---|
| `fillMeasureRests` | `voice/blank-measure` | yes | yes |
| `regroupRests` | `rhythm/rest-grouping` | yes | yes |
| `respell` | `spelling/*` | yes | yes |
| `moveSlurEnd` | `slur/tie-interaction` | yes | not proposed, since slurs are not read |
| `splitEvent` | `rhythm/strong-boundary` | yes | skipped |
| `splitBeam` | `rhythm/beam-boundary` | yes | skipped |

Hosts can preview MNX fixes before applying them: `proposeFixes` in the
WebAssembly package returns each fix that only changes a measure's beams or
sequence content as a JSON patch tied to its finding, as described in
[Fix proposals](docs/fix-proposals.md). Whole-measure rest fills and
conversions change more than sequence content, so they are applied only
with `scorelint fix`.

- **Filling blank measures:** the staff must still be blank in that measure, the
  part must not share a layout staff, and the reader must fully represent the
  measure. MNX gets a `fullMeasure` sequence. MusicXML gets a
  `<rest measure="yes"/>` note lasting the whole measure, after a `<backup>`
  to the start of the bar when needed, so the measure needs a known time
  signature and divisions.
- **Regrouping rests:** `scorelint fix --rule rhythm/rest-grouping score.mnx`
  combines adjacent plain rests in one voice without changing the timing.
  The writer skips rests with markings or references, and MusicXML rests
  separated by elements such as directions. A voice that rests for the
  entire measure can use a whole-measure rest.
- **Respelling:** the note must still sound the pitch the rule saw, the new
  spelling must keep the written pitch, and tied notes are not respelled. MNX
  stores sounding pitch, so its spelling moves by the same number of staff
  steps as the written one, which keeps any transposition and
  `written.diatonicDelta`. In MusicXML the written step, alteration, and
  octave are replaced, and accidentals on the old and new staff positions are
  laid out again for the rest of the bar from the key signature: the respelled
  note shows an accidental only when it needs one, and a later note that now
  needs one is given one. Accidentals already shown on later notes are kept. A
  second respelling that touches the same staff positions in the same bar is
  skipped.
- **Slur ends:** the MNX slur must still end on a single note whose chain of
  ordinary ties leads to the proposed note. Its `target` and `endNote` are
  then set to the last tied note.
- **Splits:** an MNX note or rest is split into tied notes or separate rests
  at the crossed boundaries, outside tuplets and grace groups. Markings
  follow the tie as engraved: accents, marcato, soft accents, stress,
  unstress, tenuto, and Viritura arpeggios stay on the first piece;
  staccato, staccatissimo, spiccato, and breath marks go on the last; a
  single-note tremolo is repeated on every piece. A lyric syllable and the
  slurs the note starts stay on the first piece, and slurs that end on it end
  on the last. Events with other markings or properties are skipped.

The rewritten file is read again before it is saved. Each target is listed as
applied or skipped with a reason. Findings without a proposal, such as a blank
run that may stand for omitted cues, are never filled. `--dry-run` writes
nothing. The exit status is 0 unless a score cannot be read or written.

### MuseScore files

MuseScore scores are read directly rather than through a MusicXML export, so
findings point at the MuseScore source and can later anchor fixes there. An
`.mscz` is a ZIP archive; Scorelint reads its main root-level `.mscx` score and
reports locations as `<entry>#<selector>` without line numbers. Only files saved
by MuseScore 4.4 or newer are accepted. Older files are rejected: open and save
them in a current MuseScore, which owns the migration of its own formats.

## Experimental Dorico reading

`scorelint` also reads Dorico projects (`.dorico`) directly, without an export
step:

```sh
scorelint "project.dorico"
```

Dorico's `score.dtn` format is undocumented. For interoperability, this reader
was built by examining project files saved by Dorico 4 to 6 and checking them
against MusicXML exports of the same music. It contains no Steinberg code, is
read-only, and can break with any Dorico release. Scorelint is not affiliated
with or endorsed by Steinberg; Dorico is a trademark of Steinberg Media
Technologies GmbH. It reads players and instruments, bar and key divisions, notes, grace
notes, rests, chords, clefs, glissandi, and transposing instruments that move by
major or perfect intervals.

Some material is reported as a limitation instead:

- Dorico derives notated rhythm, beaming, and most ties from stored
  durations, so the rhythm and beam rules are only partially checked. Ties are
  known only where a note crosses a barline.
- Ossia, divisi, and extra staves are skipped.
- Instruments that transpose by minor intervals, such as the clarinet in A, have
  no written pitch or key.
- Aggregate time signatures, atonal or custom keys, and layout-specific
  respellings are not evaluated, and mid-bar key changes take effect from the
  next bar.

Dorico pitches are read as concert pitch.

The default text output shows one compact line per finding with its part, bar,
beat, staff, voice, rule, message, and confidence where available, followed
by incomplete checks and a summary per rule. Beats follow the bar's time
signature (dotted beats in compound meters); `beat 2 + 1/2` means half a beat
after beat 2. Without a time signature the position is an offset from the
start of the bar in whole notes (for example, `offset 3/8`).
Source selectors identify findings without a bar or position.
Use `-v` or `--verbose` to include source coordinates and selectors, musical
excerpts, assumptions, suggestions, and evidence. Findings are never grouped
or dropped to shorten the output. Verbosity does not affect JSON, SARIF,
analysis, or exit status.
JSON has a top-level
`schemaVersion` (currently 2) and `files` array, each with a path and a report.
SARIF 2.1.0
stores Scorelint coverage and limitations in run properties, and maps
confidence to result `rank` (30, 60, or 90). Exit status is 0
unless there is an error-severity finding, 1 for error findings or incomplete
checks with `--strict`, and 2 for invalid input, configuration, or plugin errors.
Warnings and informational findings alone do not fail a command.

### Message IDs

Each built-in rule declares its message templates, like ESLint's
`meta.messages`: a stable ID per kind of message, with `{{name}}`
placeholders for the parts that vary. Rust hosts read them from
`Rule::messages`, and each report lists the templates of the rules that ran
in `ruleMessages`, keyed by rule ID and then message ID. A finding keeps its
rendered `message` and adds the `messageId` and the `data` (string values by
placeholder name) that produced it, so tools can group findings by message
kind and show only what differs:

```json
{
  "ruleId": "instrument/transposition",
  "messageId": "unexpectedTransposition",
  "data": {
    "actual": "sounds as written",
    "instrument": "wind.reed.clarinet.bflat",
    "expected": "sounds a major second lower than written"
  },
  "message": "Part sounds as written, but wind.reed.clarinet.bflat normally sounds a major second lower than written"
}
```

The report's `ruleMessages["instrument/transposition"]["unexpectedTransposition"]`
is `"Part {{actual}}, but {{instrument}} normally {{expected}}"`. A message ID
is stable within its rule; its wording may change. Findings from external
rules have no `messageId` or `data`. SARIF output gives each rule
`messageStrings` with positional `{0}` placeholders, and each result a
`message.id` and `message.arguments` in placeholder order. Schema version 2
added these fields; version 1 reports had none.

## Rules

| Rule ID | Default | Options | Proof-of-concept behavior |
| --- | --- | --- | --- |
| `orchestral/clef` | warning | `instruments`, `clefs` | Clef policy per instrument from the preset. Each clef can be `off` (accepted) or carry its own level, such as viola bass clef as an error. |
| `orchestral/range` | info | | Approximate sounding ranges for the strings and tenor trombone. |
| `orchestral/string-stops` | off | | Simplified adjacent-string assignment and hand-span model for simultaneous stops. |
| `orchestral/trombone-glissando` | off | | Approximate single-partial slide paths for tenor trombone, optionally including F attachment. |
| `instrument/transposition` | warning | `instruments` | Part transpositions that differ from the preset's transpositions for the instrument. |
| `instrument/transposed-key` | warning | `allowNoKeyFor` | Displayed key signatures that do not match the concert key transposed for the part. `allowNoKeyFor` accepts a written key with no sharps or flats for the listed instrument sound IDs. MuseScore concert-pitch scores use saved part excerpts when available. |
| `rhythm/tie-pitch` | warning | `allowEnharmonic` | Ties between different pitches. Enharmonic ties such as G-sharp to A-flat are allowed by default. |
| `slur/tie-interaction` | off | `endpoint` | House-style check for a phrase slur ending on the `tie-start` or `tie-end` (the default option). Enabled by `orchestral-modern`. MNX only; grace-to-principal slurs are exempt. |
| `rhythm/strong-boundary` | info | `meterGroups`, `allowSyncopation` | Notes and rests crossing strong metric boundaries. |
| `rhythm/beam-boundary` | info | `meterGroups` | Explicit primary beams crossing those boundaries. |
| `rhythm/rest-grouping` | info | `meterGroups` | Adjacent rests in one voice that conventional grouping can write with fewer rests, such as two quarter rests on beats 1 and 2 of 4/4 or a bar of rests that can become a whole-measure rest. |
| `spelling/melodic-interval` | info | `allow` | Augmented and diminished melodic intervals, with a respelling that keeps both neighbouring intervals ordinary. `A1`, `A4`, and `d5` are allowed by default. |
| `spelling/chromatic-direction` | info | `minLength` | Ascending-sharp and descending-flat advice for chromatic runs of at least `minLength` notes (default 4), tempered by the written key. |
| `spelling/accidental-churn` | info | | Adjacent accidental changes on one letter where another spelling fits the key signature. |
| `voice/secondary-without-primary` | info | `minMeasures`, `assumeMnxSequenceOrder` | A secondary voice holding notes while voice 1 is empty for `minMeasures` consecutive measures (default 2). |
| `voice/empty-voice` | info | | A voice containing only space beside notes on the same staff; some notation applications may still count it during multi-voice layout. |
| `voice/stray-rest` | info | `assumeMnxSequenceOrder`, `duplicateRests` | Visible rests in a secondary voice that has no notes in the measure, rest-only voices of unrecorded visibility beside notes on the same staff, and secondary-voice rests that duplicate a visible rest in another voice at the same position and duration (`duplicateRests`, default true). |
| `voice/blank-measure` | off | `cueGapMeasures` | A staff with no notes, rests, or space in one or more measures. Runs that may be omitted cues are reported without a fix; other runs carry a `fillMeasureRests` proposal. MNX and MusicXML only. |

`checked`, `partial`, `notChecked`, and `disabled` are reported per rule.
`checked` means the implemented subset was examined, not that every possible
musical interpretation was proven. For example, only explicit primary beams are
checked; tuplets, ambiguous meters, tied melodic passages, and chords can make
other checks partial. Melodic spelling passages follow one voice on one staff
and continue across a barline when the voice is continuous. `rhythm/tie-pitch`
is not checked for MusicXML or Dorico, which pair ties by pitch. A `--strict`
run also fails for an unmatched ignore.

MuseScore records voice order. MNX sequences represent voices, but MNX voice
names are opaque and do not specify which voice is primary. For scores that
use Viritura's per-staff sequence order, opt in for
`voice/secondary-without-primary` and the ordered checks in `voice/stray-rest`
with `"options": { "assumeMnxSequenceOrder": true }`. The first present
sequence on each staff is treated as voice 1. Coverage remains partial because
omitted or reordered sequences cannot establish the original voice order.
Parts with cross-staff events cannot currently use this sequence-order check.
`voice/empty-voice` does not need voice order: it reports a voice containing
only `space` events in a measure when another voice on the same staff has
notes. It does not report a voice that also contains notes or rests.
MNX does not record whether a rest is actually rendered. Without voice order,
`voice/stray-rest` still reports a sequence of only rests that shares a staff
with a sequence of notes, because the extra voice can fix the notes' stem
directions even if its rests are hidden. It does not claim those rests are
visible, and it does not report duplicate rests of unknown visibility.

`voice/blank-measure` is off by default because a blank measure can be
intentional. Enable it to find staves that print neither notes nor a rest in a
measure, and to receive a `fillMeasureRests` proposal that a host or script can
apply as whole-measure rests. Linting never rewrites the score; `scorelint fix`
applies the proposal to MNX and MusicXML files (see [Applying fixes](#applying-fixes)). A blank run
of at most `cueGapMeasures` measures (default 4) that follows a rest and leads
into an entrance is reported with low confidence and no fix, because an edition
may print cue notes there that the source does not contain. Parts drawn on a
staff shared with another part, such as an MNX layout staff for a player's
doubling instruments or condensed parts, are not checked: their blank measures
usually mark an instrument that is not playing.

For example, to opt in both rules in a score's configuration:

```json
{
  "version": 1,
  "rules": {
    "voice/secondary-without-primary": { "options": { "assumeMnxSequenceOrder": true } },
    "voice/stray-rest": { "options": { "assumeMnxSequenceOrder": true } }
  }
}
```

Instrument names are inferred narrowly when an explicit sound ID is unavailable.
Overrides are important for ambiguous names, scordatura, player abilities, and
different orchestral conventions. Spelling suggestions are local, conservative
proposals. They do not optimize an entire phrase or change the score.

The strong-boundary check uses the same metric model as Viritura's editor.
Meters without explicit groups use conventional beats (3+2 for 5/8, 3+2+2 for
7/8, 3+3+2 for 8/8, dotted beats for 6/8, 9/8, 12/8, and 6/4). Explicit,
`meterGroups`, or irregular groupings make every group boundary primary, so
8/8 is never split at 4/8; meters with equal beats expose the half bar when
the number of beats is even, and otherwise only the barline is primary.

Rests follow conventional rest grouping: a rest starting on a beat may extend
to the next primary boundary, and a rest starting off the beat stops at the
next beat. Simple meters use undotted rests that start on a multiple of their
own value, so a half rest on beat 2 of 4/4 or 3/4 becomes quarter + quarter,
and a dotted quarter rest becomes quarter + eighth. Compound meters allow
dotted rests. A rest that fills the bar is never flagged. Each rest finding
suggests the conventional rests.

Notes may start at the barline and fill the bar or end on a primary boundary,
and a dotted half may open ordinary 4/4. A half note at the start of 6/8 is
flagged because it hides the second dotted-quarter beat. With
`allowSyncopation` (default true), a note that starts and ends on beats may
cross a boundary, as in quarter, half, quarter in 4/4, or a half note on beat 2
of 3/4.

## Configuration

Run `scorelint score.mnx` with the default bundle, or try another preset without
writing a config:

```sh
scorelint --extends scorelint:orchestral-modern score.mnx
scorelint --extends scorelint:recommended --extends scorelint:brass-band score.mnx
scorelint init --preset orchestral-traditional
```

`init` writes `scorelint.json` in the current directory. It references
`scorelint:default` unless you select another built-in preset, and refuses to
overwrite an existing file unless you pass `--force`.

The CLI finds the nearest `scorelint.json` from the score's directory upward,
then overlays `<complete-score-filename>.scorelint.json`.
For example, `quartet.mnx` can have `quartet.mnx.scorelint.json`, and
`quartet.musicxml` can have `quartet.musicxml.scorelint.json`.
`--config path` selects the project layer instead of discovery; `--no-sidecar`
disables the per-score layer. Later layers override individual rules and part
properties; ignore lists are appended.

```json
{
  "version": 1,
  "extends": ["scorelint:default"],
  "rules": {
    "orchestral/clef": "error",
    "spelling/melodic-interval": { "level": "info", "options": { "allow": ["A1", "A2", "A4", "d5"] } },
    "rhythm/strong-boundary": { "options": { "meterGroups": { "7/8": [2, 2, 3] } } }
  },
  "parts": {
    "PViola": {
      "instrument": "strings.viola",
      "allowedClefs": ["alto", "treble"],
      "openStringsMidi": [48, 55, 62, 69],
      "maxStoppedSpread": 5,
      "range": { "minMidi": 48, "maxMidi": 88 },
      "rules": { "orchestral/range": "warning" }
    },
    "PCello": {
      "rules": { "orchestral/clef": { "options": { "clefs": { "alto": "error" } } } }
    },
    "PTrombone": { "tromboneFAttachment": true }
  }
}
```

`extends` accepts built-in names and local JSON files. Paths are relative to
the file declaring them, or to the working directory for CLI flags. Parents
are applied in order, then the declaring file overrides them. Local files can
extend other files; missing files, unknown presets, and cycles are errors.
The base is supplied by repeatable `--extends` flags, if present, or by the
implicit `scorelint:default` if the project config does not declare parents.
Project and sidecar settings, including their own parents, layer on top. A
project with `"extends": []` and no CLI extensions starts with all built-ins
off. Existing configs using `preset` still work, but cannot combine it with
`extends` in the same file.

| Preset | What it supplies |
| --- | --- |
| `scorelint:default` | `recommended` plus `orchestra`. Used when no other base is selected. |
| `scorelint:recommended` | Baseline rule levels, without ensemble-specific options. |
| `scorelint:orchestra` | Orchestral clef and transposition options only. |
| `scorelint:brass-band` | `orchestra` with British brass band options. Combine it with `recommended` to enable the baseline rules. |
| `scorelint:orchestral-traditional` | `default` with selected historical horn and trumpet transpositions and keyless parts allowed for those instruments. Slur checking stays off. |
| `scorelint:orchestral-modern` | `default` with C trumpet at pitch and the tie-end slur rule enabled at `warning`. |

A rule setting is a level or an object with `level` and `options`. Setting
only the level preserves inherited options. Option objects merge key by key;
arrays replace rather than append. Part overrides take precedence. Each rule
validates its options.

For `orchestral/clef`, a level on a listed clef wins over the rule level. The
rule level applies to clefs the policy does not list. `allowedClefs` on a part
is shorthand for setting those clefs to `off`.

Levels are `off`, `info`, `warning` (also `warn`), and `error`. Part keys are
the part IDs in the source; an MNX part without an ID receives `part-1`,
`part-2`, and so on, and a MuseScore part with `id="3"` is `P3`.
`maxStoppedSpread` is the largest distance in semitones between stopped
positions in one hand frame; it defaults to 5 for violin and viola and 4 for
cello and double bass. See [the configuration example](fixtures/custom.scorelint.json).
Invalid settings and unknown rules are errors, not silently ignored.

Heuristic rules rate each finding `low`, `medium`, or `high` confidence and
explain why in `evidence`. A rule or part setting such as
`{ "level": "info", "minConfidence": "medium" }`, or the CLI flag
`--min-confidence medium`, hides findings below that level and reports how
many were hidden. Findings without a confidence are never hidden. The spelling
rules currently provide confidence; see
[the spelling signals](docs/initial-rules.md#spelling).

### Intentional exceptions

An exact finding can be ignored without erasing its history. Copy its `ruleId`
and `location.selector`, along with the report's `sourceSha256`, into a
score-specific sidecar:

```json
{
  "version": 1,
  "ignore": [{
    "rule": "orchestral/clef",
    "selector": "/parts/0/measures/0/clefs/0",
    "sourceSha256": "<64 hexadecimal characters from the report>",
    "reason": "Intentional for this passage"
  }]
}
```

Replace the digest placeholder. Suppressed findings remain in `suppressed` and
SARIF carries their justification. An ignore is bound to the exact source bytes:
even a whitespace edit invalidates it. This conservative first version avoids
suppressing a different finding after selectors move. Unmatched entries are
reported in `unmatchedIgnores` and require review. Rule or per-part `off`
settings are broader exceptions.

### Why a JSON sidecar?

The same configuration applies to every input format and is not embedded in any
of them. A `.lint.mnx` name might imply that the configuration is itself an MNX
score, so this experiment uses the format-neutral `.scorelint.json` suffix.
The eventual name and whether MNX should have an embedded reference remain open
questions for discussion with the MNX community. A user can still explicitly
pass any JSON filename with `--config`.

## Extending rules

All built-in checks live in [the `scorelint-rules` crate](crates/scorelint-rules)
and use only the public `scorelint-core` API. Core owns the score model,
configuration, diagnostics, and rule runner; it does not register built-in
rules. The CLI and WASM bridge select the same default rule pack.

Rust hosts can call `scorelint_rules::analyze` for that pack, or implement
`scorelint_core::Rule` and compose their rules with
`scorelint_rules::builtin_rules` through `scorelint_core::analyze_with_rules`.
Individual built-in rule types are also public, so a host can select a subset.
The typed option validator is public at `scorelint_core::rules::validate_typed`.
The API remains experimental and can evolve as the query layer is developed.
Existing Rust callers should replace `scorelint_core::analyze` with
`scorelint_rules::analyze`; `builtin_rules` has moved to the rule crate as well.
Preset defaults for unselected rules are ignored by the runner, but explicit
configuration for an unregistered rule remains an error.

The CLI also supports a versioned JSON protocol for
external rule executables, demonstrated by
[the example plugin](crates/scorelint-example-plugin). Build it and put the
resulting executable on `PATH`, then run:

```sh
cargo build -p scorelint-example-plugin
scorelint --allow-plugins --config fixtures/plugin.scorelint.json fixtures/orchestral-demo.mnx
```

**External rules are unsandboxed programs.** They can read files, access the
network, and inherit the CLI's environment and permissions. They are never
executed by default. `--allow-plugins` grants execution to every enabled command
in the discovered project and sidecar configuration, so use it only after
reviewing all those files and trusting their authors. A score alone never
starts a plugin. The browser bridge does not execute external commands.
The [protocol documentation](docs/plugin-protocol.md) specifies the request,
response, limits, and error behavior. The protocol is experimental.

## WebAssembly

The same rules and adapters compile to `wasm32-unknown-unknown`.
`scorelint_wasm::analyze(source, format, configJson)` returns report JSON or
throws an error. Format is `mnx`, `musicxml`, or `musescore` (`.mscx` text).
`analyzeMscz(bytes, fileName, configJson)` takes a `.mscz` as a `Uint8Array`,
and `analyzeMxl(bytes, configJson)` takes a compressed MusicXML `.mxl`.
`proposeFixes(source, "mnx", configJson)` returns
[fix proposals](docs/fix-proposals.md) as JSON patches. External plugins are marked `notChecked` in this environment.

`describeRules(configJson)` returns the [rule catalog API](npm/scorelint-wasm/README.md#rule-catalog)
as JSON without a score, including rule descriptions, level sources, and part overrides.

To create JavaScript bindings, use the `wasm-bindgen-cli` version matching the
`wasm-bindgen` version in `Cargo.lock`:

```sh
rustup target add wasm32-unknown-unknown
cargo build -p scorelint-wasm --target wasm32-unknown-unknown
wasm-bindgen target/wasm32-unknown-unknown/debug/scorelint_wasm.wasm --target web --out-dir target/wasm-web
```

For a Node smoke test, generate with `--target nodejs --out-dir target/wasm-node`
instead and run `node scripts/wasm-smoke.cjs`. Prebuilt bindings are available
in `@viritura/scorelint-wasm`; the repository does not yet include a Viritura
panel. See the
[review UX design](docs/review-ux.md).

## Limits

The adapters do not validate the full input schemas. Unsupported or ambiguous
material is reported when recognized, but not every possible MNX or MusicXML
feature has been audited. MNX sounding pitch and MusicXML written pitch are
normalized with their respective transposition conventions. MNX versions other
than 1 are read using the version 1 subset and explicitly marked incomplete.
Mid-part instrument
changes, staff-specific or mid-measure MusicXML transpositions, microtones,
harmonic sounding pitches, measure repeats, some multi-staff contexts, and
ambiguous or cross-measure beams have limited support. Per-staff meters and
complex meter changes are not evaluated.
Pickup or open-meter measures are skipped by the metric-boundary rules until
their beat alignment can be established safely.

The MuseScore reader does not re-derive automatic beaming, so only explicit beam
modes are checked. Measure repeats, mid-measure signature changes, custom key
signatures, microtonal tuning, and harmonics are reported as limitations.
Instrument changes clear the part's instrument identity. Ottava lines adjust
sounding pitch, and `tpc2` supplies the written spelling of transposing parts.

MusicXML `<glissando>` start/stop pairs, MuseScore glissando spanners, and
Viritura's MNX `_x.viritura.glissandos` target references are supported when
their endpoints can be determined. Core MNX `slideIn` and `slideOut` markings are indeterminate
and cannot be treated as targeted glissandi. MNX targeted glissandi are still
under discussion in [w3c-cg/mnx#117](https://github.com/w3c-cg/mnx/issues/117).

String stop and trombone models deliberately simplify real technique. They do
not model all alternate fingerings, divisi, rolls, harmonics, valve changes, lip
effects, or extended techniques. Redundant ties are not yet analyzed. Any
finding may be intentional. Suggestions are semantic proposals, not validated
source patches; `scorelint fix` applies only those a format writer can
re-check, which today means MNX and uncompressed MusicXML files.

## Development

Building from the repository requires Rust and Cargo 1.85 or newer. To install
the CLI from a local checkout, run
`cargo install --path crates/scorelint-cli --locked`.

```sh
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```
