#!/usr/bin/env bash
# Fail if a published crate would contain data files.
#
# The data layer ships as a separate `octant-data-v6.tar.zst` release asset; raw
# series files and generated `.octant` containers must never end up in a .crate.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

crates=(octant-core octant-data octant-series octant-vsop87 octant-elp2000 octant-elpmpp02 octant-planetary octant-spk octant-jpl octant-catalog octant-time octant-frames octant)
temporary="$(mktemp -d)"
trap 'rm -rf "$temporary"' EXIT

status=0
for crate in "${crates[@]}"; do
    list="$temporary/$crate.txt"
    cargo package --list --allow-dirty --locked -p "$crate" >"$list"

    if grep -Eq '(^|/)(data|dist)/|\.octant$|\.tar\.zst$' "$list"; then
        echo "error: $crate would package data files:" >&2
        grep -En '(^|/)(data|dist)/|\.octant$|\.tar\.zst$' "$list" >&2
        status=1
    fi
    if grep -Eq '^target/' "$list"; then
        echo "error: $crate would package build output" >&2
        status=1
    fi
    if [ "$crate" = "octant-time" ] || [ "$crate" = "octant-frames" ]; then
        for required in LICENSE-ERFA src/tables.rs; do
            if ! grep -qx "$required" "$list"; then
                echo "error: $crate .crate is missing $required" >&2
                status=1
            fi
        done
    fi
    echo "$crate: $(wc -l <"$list") files, no data payload"
done

exit "$status"
