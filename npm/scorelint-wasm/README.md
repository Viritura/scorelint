# Scorelint WebAssembly

Install with `npm install @viritura/scorelint-wasm`.

In Node.js, import `analyze`, `analyzeMscz`, or `analyzeMxl`. They return JSON
strings and throw on invalid input. `analyze` accepts the score text, format
(`mnx`, `musicxml`, or `musescore`), and a JSON configuration string.
`analyzeMscz` accepts archive bytes, an optional file name, and configuration;
`analyzeMxl` accepts archive bytes and configuration.

Browser consumers must initialize the WebAssembly module using its default
export before calling the functions. Make the exported
`@viritura/scorelint-wasm/scorelint_wasm_bg.wasm` asset available to the
application and pass its URL to the initializer.

Dorico and external rule executables are not supported in WebAssembly.
See the [Scorelint documentation](https://github.com/Viritura/scorelint#readme)
for configuration and rule limitations.
