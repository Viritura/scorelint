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
