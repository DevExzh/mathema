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

Fuzz targets live in `fuzz/`, one per reader (`cargo +nightly fuzz run
fuzz_latex`). A crash or slow input found by fuzzing becomes a fixture under
`tests/fixtures/` with a regression test.

## Publishing a release

The `Publish Mathema` workflow in `.github/workflows/crates-io.yml` handles
`v*` tag pushes and manual runs. The tag must point to a commit on `main`,
and both crate versions must match the tag. Verification and packaging run
against that commit. For a tagged push, verification also builds the native
archive attached to the GitHub Release.

Configure crates.io trusted publishing for both `mathema-fonts` and `mathema`
with this workflow and the `publish` environment. Cargo 1.90 or newer stages
both crates for the workspace dry-run. During publication Cargo uploads
`mathema-fonts`, waits for the registry index, then uploads the renderer.
The renderer alone requires the exact generator version in the index even for
a dry-run. To exercise the extracted archives locally, run
`scripts/verify_package.sh --msrv`.

For tags with `wasm/build-npm.mjs`, verification builds and tests the npm
tarball from that tree. After the crates publish, npm uploads the verified
tarball with public access and provenance. Set the `NPM_TOKEN` secret in the
`publish` environment to an npm granular access token with publishing access
to `mathema` and permission to bypass 2FA for automated publishing. GitHub's
OIDC token signs the provenance statement.

### Publishing the historical 0.1.0 crates

Use `v0.1.0` at the last intended 0.1.0 commit on `main`. Pushing that tag
can also start the publication workflow stored in the historical commit.
To rehearse first, protect the `publish` environment with required approval
before pushing the tag and cancel the historical push run while it awaits
approval. Select the workflow from `main` for the manual rehearsal.

```sh
gh workflow run crates-io.yml --ref main -f tag=v0.1.0 -f dry_run=true
```

Manual runs default to a dry-run. Set `dry_run=false` to publish the checked
tag. The 0.1.0 tree publishes the two Rust crates. For a real manual npm
release select the release tag itself as the workflow ref so npm provenance
identifies the source commit. For example, use `--ref v0.2.0 -f tag=v0.2.0`.
The native archive, npm tarball and static site each carry the original fonts
and their notices.

## Pull requests

- One logical change per commit, with a message that says what changed and
  why.
- Add a regression test for every bug fix, and keep test fixtures in
  `tests/fixtures/` with a README naming their source and licence. Fixtures
  ship in the published crate, so only add files that may be redistributed.
- Record user-visible changes in `CHANGELOG.md` under `[Unreleased]`.
- New source files are licensed under Apache-2.0, like the rest of the crate.
