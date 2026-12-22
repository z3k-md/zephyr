#!/usr/bin/env bash
# Which halves of the app a set of changed paths touches, so Checks and scripts/check.sh can skip
# the half a change can't affect. Reads paths on stdin, prints `rust=true|false`, `web=true|false`
# and `docs=true|false`. Anything that changes the toolchain or the checks themselves turns on
# everything. docs only builds the site, which reads nothing outside docs/; the stale-page check
# (docs-check) runs whatever changed.
set -euo pipefail

rust=false
web=false
docs=false
while IFS= read -r path; do
  case "$path" in
    "") ;;
    .github/* | rust-toolchain.toml | package.json | bun.lock | scripts/changes.sh | scripts/check.sh)
      rust=true
      web=true
      docs=true
      ;;
    # The extension's scripts have tests in the frontend suite.
    extension/*.js)
      web=true
      docs=true
      ;;
    docs/* | README.md | extension/* | scripts/docs-check*.mjs) docs=true ;;
    src-tauri/*) rust=true ;;
    src/* | index.html | vite.config.ts | vitest.config.ts | tsconfig*.json) web=true ;;
  esac
done

echo "rust=$rust"
echo "web=$web"
echo "docs=$docs"
