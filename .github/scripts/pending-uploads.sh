#!/usr/bin/env bash
set -euo pipefail

version=${RELEASE_TAG#v}
for package in "$@"; do
  case "$package" in
    fonts) url="https://crates.io/api/v1/crates/mathema-fonts/$version" ;;
    main) url="https://crates.io/api/v1/crates/mathema/$version" ;;
    npm) url="https://registry.npmjs.org/@devexzh%2fmathema/$version" ;;
    *) exit 2 ;;
  esac
  status=$(curl --silent --show-error --retry 3 --max-time 30 --output /dev/null \
    --user-agent "mathema-release ($GITHUB_REPOSITORY)" --write-out '%{http_code}' "$url")
  case "$status" in
    200) echo "$package=false" >> "$GITHUB_OUTPUT" ;;
    404) echo "$package=true" >> "$GITHUB_OUTPUT" ;;
    *) echo "::error::$url returned HTTP $status"; exit 1 ;;
  esac
done
