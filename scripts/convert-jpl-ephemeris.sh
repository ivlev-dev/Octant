#!/usr/bin/env bash
#
# Full download + conversion helper for the JPL DE planetary ephemerides.
#
# Converts DE440s / DE440 / DE441 (and optionally DE442s/DE442) from NAIF SPK
# `.bsp` files into Octant v6 `.octant` containers outside the repository,
# defaulting to `~/.cache/jpl-kernels` (raw SPK) and `~/.cache/jpl-converted`
# (containers). Multi-part DE441 inputs are merged into a single container.
#
# Usage:
#   scripts/convert-jpl-ephemeris.sh [--source DIR] [--out DIR]
#                                    [--no-fetch] [--no-convert]
#                                    [--de440s] [--de440] [--de441]
#                                    [--de442s] [--de442] [--all]
#
# Defaults: --all of de440s de440 de441, source `~/.cache/jpl-kernels`, output
# `~/.cache/jpl-converted`. Existing kernels in the source directory are
# reused; a missing or incomplete file is fetched with
# scripts/fetch-jpl-ephemeris.sh (which resumes `.part` downloads and records
# SHA-256 digests in SHA256SUMS.jpl).
#
# Horizons small-body chunks (fetched by scripts/fetch-horizons-spk.sh) are
# converted directly with the optional provenance sidecar:
#   cargo run --release --manifest-path xtask/Cargo.toml -- spk convert \
#       --raw DEST/<target>-<name>/chunk-*.bsp \
#       --source-manifest DEST/<target>-<name>/manifest.json \
#       --out DEST/<target>-<name>/<name>.octant
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source_dir="${OCTANT_JPL_CACHE:-$HOME/.cache/jpl-kernels}"
out_dir="$HOME/.cache/jpl-converted"
fetch=1
convert=1
SELECTED=()

usage() {
    cat <<EOF
usage: $0 [--source DIR] [--out DIR] [--no-fetch] [--no-convert]
          [--de440s] [--de440] [--de441] [--de442s] [--de442] [--all]
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --source) [ $# -ge 2 ] || { usage >&2; exit 2; }; source_dir="$2"; shift 2 ;;
        --out) [ $# -ge 2 ] || { usage >&2; exit 2; }; out_dir="$2"; shift 2 ;;
        --no-fetch) fetch=0; shift ;;
        --no-convert) convert=0; shift ;;
        --de440s|--de440|--de441|--de442s|--de442)
            SELECTED+=("${1#--}"); shift ;;
        --all)
            SELECTED+=(de440s de440 de441); shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "error: unknown argument '$1'" >&2; usage >&2; exit 2 ;;
    esac
done

if [ "${#SELECTED[@]}" -eq 0 ]; then
    SELECTED=(de440s de440 de441)
fi

fetch_flags=()
for name in "${SELECTED[@]}"; do
    fetch_flags+=("--$name")
done

if [ "$fetch" -eq 1 ]; then
    "$root/scripts/fetch-jpl-ephemeris.sh" --dest "$source_dir" "${fetch_flags[@]}"
fi

[ "$convert" -eq 1 ] || { echo "fetch only: kernels are in $source_dir"; exit 0; }
mkdir -p "$out_dir"

run_measured() {
    if command -v /usr/bin/time >/dev/null 2>&1; then
        /usr/bin/time -f "convert: elapsed=%E maxrss_kb=%M" "$@"
    elif command -v python3 >/dev/null 2>&1; then
        python3 - "$@" <<'MEASURE_PY'
import os
import subprocess
import sys
import time

command = sys.argv[1:]
start = time.monotonic()
process = subprocess.Popen(command)
_, status, usage = os.wait4(process.pid, 0)
elapsed = time.monotonic() - start
print(
    f"convert: elapsed={elapsed:.2f}s maxrss_kb={usage.ru_maxrss}",
    file=sys.stderr,
)
if os.WIFEXITED(status):
    sys.exit(os.WEXITSTATUS(status))
if os.WIFSIGNALED(status):
    sys.exit(128 + os.WTERMSIG(status))
sys.exit(1)
MEASURE_PY
    else
        "$@"
    fi
}

run_convert() {
    local label="$1"
    shift
    local out="$out_dir/$label.octant"
    local raw_args=()
    for path in "$@"; do
        raw_args+=(--raw "$path")
    done
    echo
    echo "== convert $label -> $out =="
    if [ -n "${CARGO_TARGET_DIR:-}" ]; then
        echo "CARGO_TARGET_DIR=$CARGO_TARGET_DIR"
    fi
    run_measured cargo run --release --quiet --manifest-path "$root/xtask/Cargo.toml" -- \
        spk convert "${raw_args[@]}" --out "$out"
    local size sha
    size="$(wc -c < "$out")"
    sha="$(sha256sum "$out" | cut -d' ' -f1)"
    echo "$label: $out ($size bytes, sha256 $sha)"
}

for name in "${SELECTED[@]}"; do
    case "$name" in
        de440s)
            run_convert de440s "$source_dir/de440s.bsp" ;;
        de440)
            run_convert de440 "$source_dir/de440.bsp" ;;
        de441)
            run_convert de441 "$source_dir/de441_part-1.bsp" "$source_dir/de441_part-2.bsp" ;;
        de442s)
            run_convert de442s "$source_dir/de442s.bsp" ;;
        de442)
            run_convert de442 "$source_dir/de442.bsp" ;;
    esac
done

echo
echo "converted containers are in $out_dir"
