#!/usr/bin/env bash
# Build the distributable Octant data archive.
#
#   ./scripts/package-data.sh [--no-check]
#
# Runs the reproducibility check (unless --no-check), builds
# dist/octant-data-v1.tar.zst via `xtask package`, and verifies the resulting
# archive against dist/SHA256SUMS. Everything is done locally; no network access.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

run_check=1
for argument in "$@"; do
    case "$argument" in
        --no-check) run_check=0 ;;
        *) echo "usage: $0 [--no-check]" >&2; exit 2 ;;
    esac
done

command -v zstd >/dev/null 2>&1 || {
    echo "error: zstd is required to build the data archive" >&2
    exit 1
}
command -v sha256sum >/dev/null 2>&1 || {
    echo "error: sha256sum is required to verify the data archive" >&2
    exit 1
}

if [[ "$run_check" == 1 ]]; then
    cargo run --quiet --manifest-path xtask/Cargo.toml -- check
fi

cargo run --quiet --manifest-path xtask/Cargo.toml -- package

echo "verifying dist/SHA256SUMS"
(
    cd dist
    sha256sum -c SHA256SUMS
)

echo
echo "data archive is ready:"
ls -lh dist/octant-data-v1.tar.zst
cat dist/SHA256SUMS
