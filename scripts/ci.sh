#!/usr/bin/env bash
# One-command local CI sequence for nim-claude, adapted from Free Claude
# Code's scripts/ci.sh workflow: format check, lint, tests, then build.
set -euo pipefail

cd "$(dirname "$0")/.."

echo "==> cargo fmt --all -- --check"
cargo fmt --all -- --check

echo "==> cargo clippy --all-targets -- -D warnings"
cargo clippy --all-targets -- -D warnings

echo "==> cargo test"
cargo test

echo "==> cargo build"
cargo build

echo "All CI checks passed."
