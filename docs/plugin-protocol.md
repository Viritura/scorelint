# Experimental external rule protocol

The native CLI can run one executable per configured rule ID. This is a
proof-of-concept process protocol, not a stable ABI, a package registry, or a
sandbox. Programs can be written in any language. See
[the Rust example](../crates/scorelint-example-plugin) and
[its configuration](../fixtures/plugin.scorelint.json).

## Trust and execution

The CLI does not launch external rules unless the caller supplies
`--allow-plugins`. The flag trusts **all enabled commands** in the effective
project and score sidecar configuration. Commands run directly, without an
implicit shell, under the CLI's OS account, working directory, environment,
and network permissions. Arguments are separate strings. A deliberately
configured shell is still a shell and has its normal risks.

Each invocation has 30 seconds; stdout and stderr are each limited to 8 MiB.
The host kills the direct process on timeout. This is a reliability limit, not
security isolation or a process-tree sandbox. Successful stderr is forwarded
to the user. Startup errors, nonzero exits, timeouts, oversized output,
malformed responses, wrong protocol versions, and invalid findings fail the
CLI with exit status 2. Without consent, enabled external rules are reported
as `notChecked`; disabled ones are `disabled`.

## Request

The process receives one UTF-8 JSON object on stdin and must read until EOF:

```json
{
  "apiVersion": 1,
  "ruleId": "example/high-note",
  "score": {
    "sourceFormat": "mnx",
    "sourceSha256": "64 hexadecimal characters",
    "parts": [],
    "limitations": []
  },
  "options": { "thresholdMidi": 84 }
}
```

The actual `score` is the format-independent Rust model serialized as JSON,
including part IDs, measure numbers, exact rational whole-note positions,
written and sounding pitch where known, locations, and limitations. Rational
times use `[numerator, denominator]`. Locations are source-revision-specific.
`sourceSha256` can be absent for a custom in-process host. `options` is the JSON
value supplied for that rule, or `null` if omitted. The host applies configured
rule levels and part overrides after the response; a rule should report its
honest findings rather than interpreting severity policy.

## Response

Write exactly one UTF-8 JSON object to stdout and exit 0:

```json
{
  "apiVersion": 1,
  "status": "checked",
  "findings": [{
    "ruleId": "example/high-note",
    "severity": "info",
    "category": "example",
    "message": "Review this pitch",
    "location": { "selector": "/parts/0/measures/0", "partId": "PViola" }
  }],
  "reasons": []
}
```

`status` is `checked`, `partial`, or `notChecked`. Partial and not-checked
responses require at least one reason; a checked response must not have reasons.
A not-checked response must not contain findings. Every finding must use the
requested rule ID; a part ID, if present, must exist in the supplied model.
Optional finding fields are `relatedLocations`, `assumptions`, `suggestion`,
`confidence` (`low`, `medium`, or `high`), `evidence` (a list of strings), and
`excerpt`. A finding with a confidence is subject to `minConfidence`.
The host replaces the supplied severity with its configured level and filters
out findings disabled for a part. Plugins declare no message templates, so the
host drops any `messageId` or `data` from their findings.

Input and output include music data, so only grant execution to programs trusted
with that data. Neither the protocol nor the current examples install packages
automatically. Distribution, package discovery, version negotiation beyond
version 1, cross-host sandboxing, and a public compatibility guarantee are
future work.
