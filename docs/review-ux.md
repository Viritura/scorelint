# Review UX proposal

This is a design for a future Viritura integration. The current proof of concept
ships a CLI and WebAssembly bridge, not an editor panel.

## Where review lives

Offer one Issues panel in both Edit and Engrave modes. The panel and results are
shared, so switching modes does not change policy or lose review state. Edit is
appropriate for semantic corrections such as pitches and ties; Engrave is
appropriate for a final proofread. Neither mode should silently apply fixes.

Group findings by severity, rule, and part, with filters for the current
selection and affected measures. Show an obvious separate coverage summary for
partial or unavailable rules, including why a check was skipped. An empty
finding list must not imply a clean, fully checked score.

## Review and resolution

Selecting a finding navigates to the score location and shows:

- The rule, severity, musical location, and affected instruments.
- The relevant notes or passage and any assumptions, such as tuning or
  F-attachment availability.
- A concise rationale and, when available, a semantic suggestion.
- Actions to preview a correction, dismiss one occurrence with a reason, or
  change the rule policy for the part or document.

Before applying a suggestion, translate it to an editor transaction, validate
it against the current score revision, and display a before/after preview.
The current engine's suggestions are not source patches. The CLI's
`scorelint fix` applies a few through format writers that re-check the source,
but an editor still needs its own transaction and preview. Applying a change
must support the editor's normal undo.

Revision-bound sidecar ignores work in the CLI today but intentionally become
unmatched after any source edit. For a live editor, design a durable musical
anchor and an explicit revalidation workflow before promising persistent
single-occurrence dismissals. Show stale exceptions rather than silently moving
them to a different passage. Keep broader per-part and per-document overrides
editable and reversible.

## Runtime and trust

Run the WASM engine in a worker on a debounced score snapshot. Tag every request
and response with its revision and discard results for obsolete snapshots.
Keep navigation anchored to the analyzed revision, not a stale JSON pointer.
Use the score's existing selection and editing mechanisms rather than editing
raw serialized text.

Browser execution cannot launch native rules. A host should clearly distinguish
unavailable external rules from completed checks. Installing and trusting a
third-party rule is an explicit user action; opening a score or sidecar must not
run arbitrary code. A desktop host would need its own permission, isolation,
distribution, and update design.
