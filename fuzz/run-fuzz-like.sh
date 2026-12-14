#!/usr/bin/env bash
# Run the deterministic fuzz-like harness without cargo-fuzz.
#
#   ./fuzz/run-fuzz-like.sh [iterations-per-seed]
#
# Generates the seed corpora from the committed containers, then runs
# fuzz/fuzz_like against them. The parser is the real `octant-data` crate built
# in release mode; nothing is downloaded and nothing in `crates/` is modified.
#
# Set OCTANT_FUZZ_CORPUS_DIR to write the generated corpus outside the
# worktree (CI does this so the checkout stays clean):
#
#   OCTANT_FUZZ_CORPUS_DIR=/tmp/octant-fuzz ./fuzz/run-fuzz-like.sh 200
#
# This is a fallback, not coverage-guided fuzzing. For real fuzzing install
# `cargo-fuzz` and use the targets in `fuzz/fuzz_targets/` (see fuzz/README.md).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
iterations="${1:-200}"
corpus="${OCTANT_FUZZ_CORPUS_DIR:-$root/fuzz/corpus}"

python3 "$root/fuzz/scripts/make-corpus.py" --out "$corpus"

cargo run --release \
    --manifest-path "$root/fuzz/fuzz_like/Cargo.toml" -- \
    "$corpus" "$iterations"
