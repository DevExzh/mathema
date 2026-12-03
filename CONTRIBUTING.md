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

The `Publish Mathema` workflow (`.github/workflows/crates-io.yml`) verifies
the tagged commit, its ancestry on `main`, and each crate's version before
packaging. Set registry secrets and trusted publishers for the GitHub
environment named `publish`. Verification uses public registry lookups.
HTTP 200 skips an existing version, 404 schedules an upload, and other
responses fail the run so a registry outage cannot authorize an upload.

### Registry setup

crates.io requires a first release before a crate owner can register a trusted
publisher. For a new crate, create a short-lived crates.io API token with
`publish-new` permission. If the same run also updates an existing crate,
include `publish-update` for that crate. Set the token as the environment
secret `CARGO_REGISTRY_TOKEN`. Publish with the workflow below. In each
crate's settings, register `DevExzh/mathema`, workflow `crates-io.yml`, and
environment `publish`. Remove the secret and revoke the bootstrap token
afterwards. With the secret unset the workflow requests a short-lived OIDC
token. [crates.io trusted publishing](https://crates.io/docs/trusted-publishing)

The public npm package is `@devexzh/mathema`. For its first upload, set
`NPM_TOKEN` to a granular token with write access to the scope and permission
to bypass 2FA for CI. For subsequent releases, an owner can configure a
GitHub Actions trusted publisher in the package settings with the same
repository, workflow filename and environment, then remove and revoke the
token. The npm job uses a GitHub-hosted runner, Node 24 and npm with OIDC
support. It uploads the verified tarball with `--access public --provenance`.
[npm trusted publishers](https://docs.npmjs.com/trusted-publishers/)

### Publish v0.1.0 from the historical source

1. Land the dispatch workflow on `main`. From a clone with the historical
   commit, create and push its annotated tag.

   ```sh
   git tag -a v0.1.0 67977c6b -m "Mathema 0.1.0"
   git push origin refs/tags/v0.1.0
   ```

2. Rehearse the historical release using the workflow definition on `main`.

   ```sh
   gh workflow run crates-io.yml --ref main -f tag=v0.1.0 -f dry_run=true
   ```

3. After the dry-run succeeds, dispatch the same tag for publication.

   ```sh
   gh workflow run crates-io.yml --ref main -f tag=v0.1.0 -f dry_run=false
   ```

Pushing this tag starts no workflow. The only workflow in `67977c6b` is
`ci.yml`, which runs on pushes to the `main` branch and on pull requests.
The dispatch checks out the tag. Its single MIT-licensed `mathema` crate
uses Rust 1.88.0 for formatting, the default, all-feature and no-default
tests, and `cargo publish --dry-run --locked`. The real run publishes only
that crate with `cargo publish --locked`. This tree has no font crate or npm
package builder.

### Publish v0.2.0

After the reviewed 0.2.0 commit lands on `main`, create its annotated
`v0.2.0` tag and push it. This tag contains the guarded `crates-io.yml`, so
the tag push starts verification and publication. The workflow builds the
workspace archives, checks the extracted crates on the MSRV, tests the npm
tarball and builds the native archive. It uploads `mathema-fonts` first and
waits for indexing before publishing `mathema`, then publishes the npm
tarball and attaches the native archive to the GitHub Release.

Retries skip package versions already accepted by their registries. The
workspace dry-run can stage both new crates together. If only the renderer
is pending, its exact font dependency must already be indexed. For a manual
retry that publishes npm, select the release tag as the workflow ref so the
provenance names the commit in the tarball.

```sh
gh workflow run crates-io.yml --ref v0.2.0 -f tag=v0.2.0 -f dry_run=false
```

## Pull requests

- One logical change per commit, with a message that says what changed and
  why.
- Add a regression test for every bug fix, and keep test fixtures in
  `tests/fixtures/` with a README naming their source and licence. Fixtures
  ship in the published crate, so only add files that may be redistributed.
- Record user-visible changes in `CHANGELOG.md` under `[Unreleased]`.
- New source files are licensed under Apache-2.0, like the rest of the crate.
