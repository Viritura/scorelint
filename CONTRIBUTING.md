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

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/)
(`feat:`, `fix:`, `docs:`, `refactor:`).

## License

By contributing, you agree that your contributions are licensed under the
[MIT License](LICENSE).
