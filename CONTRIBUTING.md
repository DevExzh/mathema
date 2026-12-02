# Contributing to mathema

Thank you for helping. Bug reports with a failing input are the most useful
contribution; pull requests are welcome too.

Security problems go through private reporting, not issues: see
[SECURITY.md](SECURITY.md).

## Reporting a bug

Use the issue templates. Include the smallest input that shows the problem,
the source and target formats, the API call or CLI command, what you got and
what you expected. For MTEF, attach the binary file.

## Development

The crate builds on stable Rust 1.88 or later (`rust-version` in
`Cargo.toml`); nightly is needed only for `cargo fuzz`. No feature is enabled by
default: `cli` builds the `mathema` binary, `render` adds SVG, `raster` adds
PNG and JPEG, `serde` serialises the AST and `wasm` builds the bindings.

Before opening a pull request, run the checks CI runs:

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --features cli -- -D warnings
cargo clippy --all-targets --features raster,serde -- -D warnings
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo test --features cli
cargo test --all-features
RUSTDOCFLAGS='-D warnings' cargo doc --no-deps --all-features
```

Changes to packaging, licences or dependencies should also pass:

```sh
scripts/verify_package.sh          # builds every target of the packaged .crate
scripts/check_library_consumer.sh  # a default-features dependent has no CLI crates
cargo deny check                   # licences, bans, sources and advisories (deny.toml)
```

`cargo deny` is not installed by CI yet; run it locally when you add or update
a dependency. The licence list in `deny.toml` matches the current dependency
tree, so a dependency with a new licence needs a deliberate addition there.

The tagged release workflow uses Cargo workspace publishing (Cargo 1.90 or
newer). Configure crates.io trusted publishing for both `mathema-fonts` and
`mathema` with the release workflow and its `publish` environment. Cargo stages
both crates for verification and publishes the generator before resolving its
version for the renderer. To exercise the packaged consumer on Rust 1.88, run
`scripts/verify_package.sh --msrv`. The native archive, both npm packages and
the static site carry the source fonts and both notices.

Fuzz targets live in `fuzz/`, one per reader (`cargo +nightly fuzz run
fuzz_latex`). A crash or slow input found by fuzzing becomes a fixture under
`tests/fixtures/` with a regression test.

## Pull requests

- One logical change per commit, with a message that says what changed and
  why.
- Add a regression test for every bug fix, and keep test fixtures in
  `tests/fixtures/` with a README naming their source and licence. Fixtures
  ship in the published crate, so only add files that may be redistributed.
- Record user-visible changes in `CHANGELOG.md` under `[Unreleased]`.
- New source files are licensed under Apache-2.0, like the rest of the crate.
