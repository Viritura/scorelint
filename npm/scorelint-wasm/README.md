# Scorelint WebAssembly

Install with `npm install @viritura/scorelint-wasm`.

In Node.js, import `analyze`, `analyzeMscz`, or `analyzeMxl`. They return JSON
strings and throw on invalid input. `analyze` accepts the score text, format
(`mnx`, `musicxml`, or `musescore`), and a JSON configuration string.
`analyzeMscz` accepts archive bytes, an optional file name, and configuration;
`analyzeMxl` accepts archive bytes and configuration.

`proposeFixes(source, "mnx", configJson)` returns the fixes Scorelint can
apply to an MNX score as JSON patches, each tied to its finding. Apply
selected proposals in the order listed. See
[Fix proposals](https://github.com/Viritura/scorelint/blob/main/docs/fix-proposals.md).

Browser consumers must initialize the WebAssembly module using its default
export before calling the functions. Make the exported
`@viritura/scorelint-wasm/scorelint_wasm_bg.wasm` asset available to the
application and pass its URL to the initializer.

Dorico and external rule executables are not supported in WebAssembly.
See the [Scorelint documentation](https://github.com/Viritura/scorelint#readme)
for configuration and rule limitations.

## Rule catalog

`describeRules(configJson)` returns versioned JSON sorted by rule ID, without
reading a score. Pass `"{}"` to use the default configuration. Invalid
configuration throws just as it does with `analyze`. Rust hosts can call
`scorelint_wasm::describe_rules_json(config_json)`.

The envelope is `{ "schemaVersion": 1, "kind": "scorelint-rules", "rules": [...] }`.
Each entry includes:

| Field | Meaning |
|---|---|
| `id` | Rule ID. |
| `description` | One sentence describing the built-in rule. Omitted for plugins. |
| `category` | The built-in rule ID's prefix, such as `rhythm`. Omitted for plugins. |
| `defaultLevel` | Level before presets or user configuration. Plugins default to `warning`. |
| `level` | Effective project-level setting: `error`, `warning`, `info`, or `off`. |
| `levelSource` | `config` for an explicit project level, `preset` for a level set by a preset, or `default` for the rule's own default. |
| `preset` | Name of the last preset that set the level, such as `scorelint:default` for the implicit bundle. Omitted unless `levelSource` is `preset`. |
| `fixable` | Whether the rule can produce edits eligible for MNX `proposeFixes`, not a guarantee of a fix for any given finding. False for plugins. |
| `partOverrides` | Explicit `{ "partId": "P3", "level": "off" }` entries sorted by part ID, or `[]`. Options-only settings don't override levels. |

Declared plugins are listed but not executed. The catalog describes configured
levels, not whether a rule can check the current score or will emit a finding.
Use `analyze` coverage for score-specific applicability.
