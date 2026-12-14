#!/usr/bin/env bash
# Run the deterministic fuzz-like harness without cargo-fuzz.
#
#   ./fuzz/run-fuzz-like.sh [iterations-per-seed]
#
# Generates the seed corpora from the committed containers, then runs
# fuzz/fuzz_like against them. The parser is the real `octant-data` crate built
# in release mode; nothing is downloaded and nothing in `crates/` is modified.
#
# This is a fallback, not coverage-guided fuzzing. For real fuzzing install
# `cargo-fuzz` and use the targets in `fuzz/fuzz_targets/` (see fuzz/README.md).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
iterations="${1:-200}"

python3 "$root/fuzz/scripts/make-corpus.py" --out "$root/fuzz/corpus"

cargo run --release \
    --manifest-path "$root/fuzz/fuzz_like/Cargo.toml" -- \
    "$root/fuzz/corpus" "$iterations"
