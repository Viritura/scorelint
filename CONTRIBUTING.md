# Contributing

Thanks for helping improve Scorelint. Bug reports, rule proposals, and pull
requests are welcome.

## Reporting problems

- For a wrong or missing finding, attach the smallest score that reproduces it
  and the command you ran. Only share files you have the right to share; a
  few bars re-entered by hand are usually enough.
- For a new rule, describe the engraving convention, its common exceptions,
  and the score facts it needs. See [the rule catalog](docs/rule-catalog.md).
- Report security issues privately as described in [SECURITY.md](SECURITY.md).

## Development

Scorelint is a Rust workspace (minimum Rust 1.85). Before opening a pull
request, run the same checks as CI:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build -p scorelint-wasm --target wasm32-unknown-unknown --locked
```

Add tests for behavior you change, ideally beside the rule or reader they
cover. Ground rule behavior in established engraving practice and describe
the convention in comments rather than a particular application's behavior.

## npm releases

The npm packaging workflow builds and tests the CLI on Windows, macOS, and
glibc-based Linux on x64 and ARM64, and builds the Node.js and browser WASM
bindings. Its artifacts contain six platform packages, the CLI launcher, and
the WASM package. Keep both npm package versions and the CLI's optional
dependency versions in sync with the Cargo workspace version. Update the
workflow's `wasm-bindgen-cli` version when the lockfile version changes.
Keep `THIRD_PARTY_NOTICES.txt` current when dependencies change. Install
`cargo-about` with `cargo install cargo-about --version 0.9.3 --locked --features cli`,
run `cargo fetch --locked`, then run
`node scripts/third-party-notices.cjs update`. Review any newly introduced
license or fallback notice before distributing it.

The workflow runs on pull requests and on pushes to main. A manual run defaults
to building artifacts without publishing. For the initial release, publish the
tested platform tarballs first, then the CLI and WASM tarballs, using an npm
account with publish permission and 2FA. Each scoped package requires
`npm publish <tarball> --access public`. Review the tarballs before publishing:
npm versions cannot be reused.

For subsequent releases, configure an npm trusted publisher for every package
using this repository, workflow `npm-packages.yml`, and environment `npm`.
Allow direct publishing if using the workflow's publish option. A new trusted
publisher expires unless it completes a successful publish within two days.
The workflow publishes only when manually requested on main; it uses OIDC
instead of an npm token. If publishing fails partway through, inspect the
registry before retrying because published versions cannot be overwritten.

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/)
(`feat:`, `fix:`, `docs:`, `refactor:`).

## License

By contributing, you agree that your contributions are licensed under the
[MIT License](LICENSE).
