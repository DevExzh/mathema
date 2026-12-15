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

### Required and optional test data

A green run must not imply coverage that did not run. A test whose data is
in the repository or provided by CI fails when that data is missing. A test
whose data is local is `#[ignore]`d with a reason naming the data, so
`cargo test` reports it as ignored, and it fails when run with `--ignored`
without that data.

| Test | Data | Class |
| --- | --- | --- |
| `tests/*_fixtures.rs`, `tests/mtef.rs`, `tests/mtef_ole.rs` | `tests/fixtures/` (left out of the crate archive, with the test targets) | Required |
| `cross_roundtrip::seeds_settle`, `tests/latex_fuzz_seeds.rs` | `fuzz/seeds/`, `fuzz/dict/` | Required in a checkout; prints `SKIPPED` only in the extracted crate, which has no `fuzz/` (detected by Cargo's `Cargo.toml.orig`) |
| `latex_profile::portable_*` | `pdflatex` | Required in CI: ignored by default, run by `scripts/external_compat.sh` with `--include-ignored` |
| `mathml_profile::standard_profile_validates_with_external_mathml_schema`, `omml_fixtures::writer_output_validates_against_omml_xsd` | `xmllint`, `MATHEMA_MATHML_XSD`, `MATHEMA_OMML_XSD`, `MATHEMA_XML_XSD` | Required in CI: ignored by default, run by `scripts/external_compat.sh` |
| `find_unsupported::{find_unsupported_commands, katex_corpus_no_new_unsupported_commands, katex_corpus_renders_without_error}`, `render_svg::legacy_vs_arena_render_divergence_baseline`, `visual_regression::render_third_party_visual_fixture_pngs` | `tests/data/katex_corpus.json`, `tests/data/formulas.json` (third-party, not in the repository) | Optional, local: ignored |
| `mtef::corpus` | a directory of MTEF `.bin` files named by `MATHEMA_MTEF_CORPUS` (not redistributable) | Optional, local: ignored |

Run an optional test with its data in place, for example
`cargo test --features render --test find_unsupported -- --ignored` or
`MATHEMA_MTEF_CORPUS=/path/to/bins cargo test --test mtef -- --ignored corpus`.
Property tests that assert only on inputs a step accepts reject or count
the other inputs and fail when too few are checked, so they cannot pass
vacuously. `tests/proptest_roundtrip.rs` fails when `MathNode` gains a
variant that its generator neither builds nor excludes with a reason.

Fuzz targets live in `fuzz/`, one per reader (`cargo +nightly fuzz run
fuzz_latex`). A crash or slow input found by fuzzing becomes a fixture under
`tests/fixtures/` with a regression test.

## Publishing a release

The `Publish Mathema` workflow (`.github/workflows/crates-io.yml`) first
requires a successful run of the full CI workflow (`ci.yml`) for exactly the
tagged commit: a run started by a push or by `workflow_dispatch` (a pull
request run tests a merge commit instead), with every job successful,
including Miri, fuzz smoke, external compatibility and the renderer
goldens. It waits up to 340 minutes for a run still in progress, and fails
when there is none or the wait runs out. It then verifies the tagged commit, its ancestry on
`main`, each crate's version and the dated changelog heading before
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

The public npm package is `@devexzh/mathema`. The workflow publishes it
only through npm trusted publishing (OIDC); no npm token is stored in the
repository. npm can register a trusted publisher only for a package that
already exists, so an owner uploads the first version by hand (see First
release by hand). A new configuration expires unless it publishes within
two days, so register the publisher shortly before pushing the next release
tag (and re-create it if it lapsed), with npm 11.15.0 or later and
two-factor authentication:

```sh
npm trust github @devexzh/mathema --file crates-io.yml \
  --repo DevExzh/mathema --env publish --allow-publish
```

The same settings (repository, workflow filename `crates-io.yml`,
environment `publish`, direct `npm publish` allowed) can be entered in the
package settings on npmjs.com instead. npm does not check the
configuration when saved, so a typo shows only as a failed publish. Afterwards, consider setting the package to
require two-factor authentication and disallow tokens. The npm job uses a
GitHub-hosted runner and Node 24 (npm 11.5.1 or later), and uploads the
verified tarball with `--access public --provenance`.
[npm trusted publishers](https://docs.npmjs.com/trusted-publishers/)

### Publish v0.1.0

The first release includes the W3C-generated MathML entities, their licence,
the Latin Modern notices and the scoped npm package. When preparing the tag,
replace `Unreleased` on the `[0.1.0]` changelog heading with the release date
(`## [0.1.0] - YYYY-MM-DD`); the workflow refuses a heading that says
`Unreleased` or has no date. Land that release commit on `main` and **wait
for its CI run to go green before tagging**: Miri alone takes 2.5 to 4
hours. Then check the commit out locally, confirm its SHA, and run the
workflow's own checks. `versions` checks the crate, macro crate and web app versions, the exact
`mathema-fonts` dependency and the changelog heading; `ci` checks that
`ci.yml` passed for the commit (it needs the GitHub CLI, signed in).

```sh
git show -s --oneline HEAD
scripts/check_release.py versions
scripts/check_release.py ci --commit "$(git rev-parse HEAD)" --wait 300
git tag -a v0.1.0 -m "Mathema 0.1.0" HEAD
git push origin refs/tags/v0.1.0
```

If the publish run fails at the CI gate, nothing was uploaded: the gate runs
before every other job. When the gate timed out waiting for CI, wait for
that CI run to pass, then rerun the publish run with `gh run rerun <run-id>`.
When the commit has no CI run of its own (it was pushed together with later
commits, or the tag was pushed before GitHub registered the push run), start
CI on the tag with `gh workflow run ci.yml --ref v0.1.0`, and rerun the
publish run once that passes.

The tag push starts `crates-io.yml`. It checks the tag and main ancestry,
verifies the extracted crates on Rust 1.88, and tests the scoped npm tarball.
It publishes `mathema-fonts` and waits for indexing, publishes `mathema` with
its exact font dependency, then publishes `@devexzh/mathema` (by hand the
first time: see First release by hand). Meanwhile
`release-binaries.yml` builds the CLI with fat LTO on native runners for
Linux (glibc 2.35+), macOS (11+) and Windows, each on x86_64 and aarch64,
runs every binary once and packages it with the licence notices
(`scripts/package_release.sh`). After the registry jobs succeed, the
archives (`.tar.gz`, `.zip` for Windows), one `.sha256` file each and a
combined `SHA256SUMS` are attached to the GitHub Release. The release is
created only when all six builds pass; the registries are not held back by
them. If a build fails, or to attach the binaries to an existing release,
run the binaries workflow on its own from `main` (not `--ref` the tag):

```sh
gh workflow run release-binaries.yml -f tag=v0.1.0
sha256sum --check --ignore-missing SHA256SUMS   # after downloading
```

### First release by hand

The owner may upload the first crates.io release from a local checkout
instead of the workflow (no registry token in CI is then needed for it).
Do it from exactly the commit that will be tagged, after its CI run is
green and both `scripts/check_release.py` checks pass:

```sh
git switch --detach <release-sha>
git status --short                      # must print nothing
scripts/check_release.py versions
scripts/check_release.py ci --commit "$(git rev-parse HEAD)"
cargo publish --locked -p mathema-fonts --dry-run
cargo publish --locked -p mathema-fonts
cargo publish --locked -p mathema --dry-run   # once mathema-fonts is indexed
cargo publish --locked -p mathema
```

`mathema` pins `mathema-fonts` exactly, so publish the font crate first and
wait until `cargo search mathema-fonts` shows `0.1.0`. Then tag that commit
and push the tag as above: the workflow finds both crate versions already on
crates.io and skips them, builds and verifies the npm tarball, and attaches
the CLI binaries to the GitHub Release once npm has the version.

The first npm upload is also by hand, because a trusted publisher needs an
existing package. Publish the tarball the tag run verified (its
`mathema-npm` artifact), so npm receives exactly the checked bytes:

```sh
gh run download <tag-run-id> -n mathema-npm -D npm-release
npm publish --access public --ignore-scripts npm-release/mathema.tgz
```

A local upload carries no provenance; later versions published by the
workflow do. Register the crates.io trusted publishers afterwards, and the
npm one shortly before the next release, as described in Registry setup.
If the tag run's npm job failed before the package existed, rerun its
failed jobs (`gh run rerun <tag-run-id> --failed`): the npm job then finds
the version already published and skips it, and the release job runs.
A tag older than the binaries workflow (v0.1.0) attaches only a Linux
archive that way; attach the six CLI builds with
`gh workflow run release-binaries.yml -f tag=<tag>` from `main`.

Manual dispatch uses the same tag guards. A dry run rehearses the pending
uploads. A publishing retry rechecks each registry and skips versions it
already has. Select the release tag as the workflow ref so npm provenance
identifies the packaged commit.

```sh
gh workflow run crates-io.yml --ref v0.1.0 -f tag=v0.1.0 -f dry_run=true
gh workflow run crates-io.yml --ref v0.1.0 -f tag=v0.1.0 -f dry_run=false
```

## Pull requests

- One logical change per commit, with a message that says what changed and
  why.
- Add a regression test for every bug fix, and keep test fixtures in
  `tests/fixtures/` with a README naming their source and licence, and a row
  in `tests/fixtures/PROVENANCE.md`. Only add files that may be redistributed
  in the repository; prefer a synthetic file to an excerpt of a document.
  Put new tests that read these files in a `tests/*_fixtures.rs` target so
  Cargo runs them in the checkout and excludes them from the crate archive.
- Record user-visible changes in `CHANGELOG.md` in the unreleased version section.
- New source files are licensed under Apache-2.0, like the rest of the crate.
