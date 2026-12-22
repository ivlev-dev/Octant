#!/usr/bin/env bash
# Fail if a published crate would contain data files.
#
# The data layer ships as a separate `octant-data-v6.tar.zst` release asset; raw
# series files and generated `.octant` containers must never end up in a .crate.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

crates=(octant-core octant-data octant-series octant-vsop87 octant-elp2000 octant-elpmpp02 octant-planetary octant-spk octant-jpl octant-catalog octant-pck octant-events octant-time octant-frames octant-stars octant-apparent octant-observer octant)
temporary="$(mktemp -d)"
trap 'rm -rf "$temporary"' EXIT

status=0
for crate in "${crates[@]}"; do
    list="$temporary/$crate.txt"
    cargo package --list --allow-dirty --locked -p "$crate" >"$list"

    if grep -Eq '(^|/)(data|dist)/|\.octant$|\.tar\.zst$|\.bpc$|\.tf$' "$list"; then
        echo "error: $crate would package data files:" >&2
        grep -En '(^|/)(data|dist)/|\.octant$|\.tar\.zst$|\.bpc$|\.tf$' "$list" >&2
        status=1
    fi
    if grep -Eq '^target/' "$list"; then
        echo "error: $crate would package build output" >&2
        status=1
    fi
    required=""
    case "$crate" in
        octant-time)
            required="LICENSE-ERFA src/tables.rs"
            ;;
        octant-frames)
            required="LICENSE-ERFA src/tables.rs src/tables_2000a.rs"
            ;;
        octant-apparent | octant-observer)
            required="LICENSE-ERFA"
            ;;
    esac
    for required_file in $required; do
        if ! grep -qx "$required_file" "$list"; then
            echo "error: $crate .crate is missing $required_file" >&2
            status=1
        fi
    done
    echo "$crate: $(wc -l <"$list") files, no data payload"
done

exit "$status"
