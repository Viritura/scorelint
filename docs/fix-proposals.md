# Fix proposals

`proposeFixes(source, format, configJson)` in `@viritura/scorelint-wasm` (and
`scorelint_mnx::propose::propose` in Rust) lints a score and returns each
semantic suggestion that the format writer can apply as a reviewable JSON
patch. It never changes the source. Only `mnx` is supported; other formats
throw an error.

## Envelope

```json
{
  "schemaVersion": 1,
  "kind": "scorelint-fix-proposals",
  "source": { "format": "mnx", "sha256": "<SHA-256 of the exact source text>" },
  "proposals": [ ... ]
}
```

`source.sha256` equals the report's `sourceSha256` for the same text. A host
must discard the proposals if the document has changed since.

## Proposal

```json
{
  "id": "rhythm/beam-boundary:beamCrossesBeat:/parts/0/measures/1/beams/0",
  "ruleId": "rhythm/beam-boundary",
  "severity": "info",
  "message": "An explicit beam crosses a strong beat boundary",
  "messageId": "beamCrossesBeat",
  "description": "Split the beam at the beat boundary",
  "location": { "selector": "/parts/0/measures/1/beams/0" },
  "patch": [
    { "op": "replace", "path": "/parts/0/measures/1/beams/0/events", "value": ["e1", "e2"] },
    { "op": "add", "path": "/parts/0/measures/1/beams/-", "value": { "events": ["e3", "e4"] } }
  ]
}
```

`ruleId`, `severity`, `message`, `messageId`, `data` (when present), and
`location` are copied from the finding that proposed the fix, so `[ruleId, location.selector,
message]` identifies the finding in the report. `id` is stable for that finding
and kind of fix. `description` is the suggestion's text.

`patch` is an [RFC 6902](https://www.rfc-editor.org/rfc/rfc6902) patch using
only `add`, `remove`, and `replace`. Paths start with `/`; `add` may use `-`
to append to an array. The patch is the difference between the source and the
result of the format writer applying that one edit, so it carries the
writer's re-checks.

The source is read once. Each edit is then applied to, re-read from, and
compared within only the measure it targets, so proposing takes time roughly
proportional to the score's size plus the number of fixes. An edit that
cannot be settled from its measure alone is applied to the whole document
instead, with the same result.

Every patch path lies inside one part measure, in its `beams` or in the
`content` of a sequence it already has, so a host can commit each proposal as
a measure edit. An edit that would add or remove a sequence, or change
anything else, is not proposed even when `scorelint fix` can apply it.

## Applying several proposals

Proposals are listed in reverse document order. Each one changes or shifts
array indices only at or after its own target, and new beam groups are
appended with `-`. Applying any subset of proposals in the listed order, all
to the same document, therefore gives the same result as applying their edits
together with `scorelint fix`. Applying them in another order may not.

## Supported fixes

| Rule | Fix | Patch touches |
|---|---|---|
| `rhythm/strong-boundary` | Split a note or rest into tied notes or separate rests at the crossed primary boundaries | the sequence's `content` |
| `rhythm/beam-boundary` | Split a beam at the crossed beat boundaries, including its secondary beams | the measure's `beams` |
| `rhythm/rest-grouping` | Write adjacent plain rests as fewer rests without changing the voice or timing | the sequence's `content` |
| `spelling/*` | Respell a note | the note's `pitch` |
| `slur/tie-interaction` | Move a slur end to the end of its tie chain | the slur on its event |

Whole-measure rest changes are not proposed: `voice/blank-measure` adds a
sequence, and `rhythm/rest-grouping` adds a `fullMeasure` field to the existing
sequence. Apply them with `scorelint fix`. For other regroupings, an applicable
regrouping proposal takes precedence over a split proposal for the same rest.

A split is proposed only when every piece is a single note value (up to two
dots). The writer skips it, and no proposal is returned, when:

- the event is a grace note, in a tuplet, or not directly in a sequence's
  `content`;
- the event or its notes have properties the writer does not know how to
  divide, including markings other than those listed below;
- the event's ID is referenced other than by a slur or lyric extender that
  ends on it, for example by a beam; a note ID is referenced other than by a
  tie `target` or a slur's `startNote` or `endNote`; or a slur ends on a note
  that is also tied into or starts a slur;
- a beam has hooks or unknown properties, or splitting it would leave a
  secondary beam on one note.

Tied notes keep each note's ID on the first piece and get new unique IDs on
the later pieces. The original ties move to the last piece, and
`accidentalDisplay` stays on the first piece.

Markings and other attachments follow the tie as engravers place them:

| Attachment | Piece |
|---|---|
| `accent`, `strongAccent`, `softAccent`, `stress`, `unstress`, `tenuto` | first |
| `staccato`, `staccatissimo`, `spiccato`, `breath` | last |
| `tremolo` (single-note) | every piece |
| `markings._x.viritura.arpeggio` | first |
| `lyrics` | first |
| `slurs` the event starts | first |

Slurs and lyric extenders that end on the event end on its last piece: the
event's ID moves to the last piece, as does the ID of a note named by a slur's
`endNote`, and the first piece gets a new note ID instead. Nothing outside the
event changes, so every patch still stays in its measure. Rests follow the
same table.
