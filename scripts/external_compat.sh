#!/usr/bin/env bash
set -euo pipefail

require_command() {
    if ! command -v "$1" >/dev/null 2>&1; then
        printf 'external compatibility check requires %s\n' "$1" >&2
        exit 2
    fi
}

require_command cargo
require_command pdflatex
require_command xmllint

mathml_xsd=${MATHEMA_MATHML_XSD:-}
omml_xsd=${MATHEMA_OMML_XSD:-}
xml_xsd=${MATHEMA_XML_XSD:-}
if [[ -z "$mathml_xsd" || -z "$omml_xsd" || -z "$xml_xsd" ]]; then
    cat >&2 <<'EOF'
set MATHEMA_MATHML_XSD to MathML 3's mathml3.xsd and MATHEMA_OMML_XSD to
ECMA-376's shared-math.xsd, and MATHEMA_XML_XSD to W3C's XML namespace
schema before running the external compatibility check.
EOF
    exit 2
fi
[[ -f "$mathml_xsd" ]] || { printf 'MathML schema does not exist: %s\n' "$mathml_xsd" >&2; exit 2; }
[[ -f "$omml_xsd" ]] || { printf 'OMML schema does not exist: %s\n' "$omml_xsd" >&2; exit 2; }
[[ -f "$xml_xsd" ]] || { printf 'XML namespace schema does not exist: %s\n' "$xml_xsd" >&2; exit 2; }

# Run one ignored test by its exact name and fail unless it ran: a filter
# that matches nothing (a renamed test) would otherwise pass with 0 tests.
run_exact() {
    local target=$1 name=$2 log
    log=$(mktemp)
    if ! cargo test --locked --test "$target" -- "$name" --exact --ignored --nocapture 2>&1 | tee "$log"; then
        rm -f -- "$log"
        exit 1
    fi
    if ! grep -q '^test result: ok\. 1 passed' "$log"; then
        printf '%s::%s did not run exactly once\n' "$target" "$name" >&2
        rm -f -- "$log"
        exit 1
    fi
    rm -f -- "$log"
}

# The checked-in profile test uses Config::with_latex_profile with the public
# PdfLaTeX profile. It compiles ordinary, mixed, hexadecimal, nested, boxed,
# script, fraction, and colored expressions with the declared package set.
cargo test --quiet --locked --test latex_profile -- --include-ignored --nocapture

# The MathML profile test uses ConvertResult::to_mathml_with_options with the
# schema-oriented MathML 3 profile. The ordinary CLI route intentionally keeps
# private round-trip metadata, so validating it here would test the wrong
# public contract.
MATHEMA_MATHML_XSD="$mathml_xsd" \
    run_exact mathml_profile standard_profile_validates_with_external_mathml_schema

# The checked-in OMML integration test emits and round-trips pure OMML,
# WordprocessingML host properties, and DrawingML host properties. Its ignored
# test uses the supplied ECMA schema directory and XML namespace schema. The
# Rust test retains its small fallback stubs for local runs without the full
# archive.
MATHEMA_XML_XSD="$xml_xsd" \
    cargo test --quiet --locked --test omml_round_trip --test omml_fixtures

MATHEMA_OMML_XSD="$omml_xsd" \
MATHEMA_OMML_SCHEMA_DIR="$(dirname -- "$omml_xsd")" \
MATHEMA_XML_XSD="$xml_xsd" \
    run_exact omml_fixtures writer_output_validates_against_omml_xsd

printf 'external compatibility checks passed\n'
