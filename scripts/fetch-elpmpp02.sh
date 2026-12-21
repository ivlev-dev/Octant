#!/usr/bin/env bash
#
# Fetch the official ELP/MPP02 lunar theory files from IMCCE/SYRTE into a
# user cache directory.
#
# THE SERIES ARE NOT RELICENSED AND HAVE NO EXPLICIT OPEN LICENCE.
# -------------------------------------------------------------------------
# Source: https://polac.obspm.fr/pub/2_lunar_solutions/2_elpmpp02/
# Reference: Chapront J., Francou G., 2003, "The lunar theory ELP revisited.
#            Introduction of new planetary perturbations", A&A 404, 735.
#
# The files are fetched into a cache outside the repository and must not be
# committed, vendored in a crate or redistributed without permission from the
# Observatoire de Paris / IMCCE / SYRTE. `cargo xtask elpmpp02 convert` refuses
# to write inside a git repository.
#
# The SHA-256 digests and byte sizes below are pinned; they match
# `xtask/src/elpmpp02/inputs.rs`. A silent upstream revision is therefore
# detected instead of changing the generated containers.
#
# Usage:
#   scripts/fetch-elpmpp02.sh [--dest DIR]
#
# DEST defaults to $OCTANT_ELPMPP02_CACHE, else ~/.cache/elpmpp02 (or
# /tmp/elpmpp02 when HOME is unset).
#
set -euo pipefail

BASE="https://polac.obspm.fr/pub/2_lunar_solutions/2_elpmpp02"
DEST="${OCTANT_ELPMPP02_CACHE:-}"
if [ -z "$DEST" ]; then
    if [ -n "${HOME:-}" ]; then
        DEST="$HOME/.cache/elpmpp02"
    else
        DEST="/tmp/elpmpp02"
    fi
fi

while [ $# -gt 0 ]; do
    case "$1" in
        --dest)
            [ $# -ge 2 ] || { echo "error: --dest requires a directory" >&2; exit 2; }
            DEST="$2"
            shift 2
            ;;
        -h|--help)
            sed -n '3,31p' "$0"
            exit 0
            ;;
        *)
            echo "error: unknown argument '$1'" >&2
            exit 2
            ;;
    esac
done

for tool in curl sha256sum awk wc; do
    command -v "$tool" >/dev/null 2>&1 || {
        echo "error: $tool is required" >&2
        exit 1
    }
done

# file<TAB>bytes<TAB>sha256
read -r -d '' MANIFEST <<'EOF' || true
README.TXT	4445	aee2edbd7cc679fd6f1e871fb017493f075a6befc7f720f4f6bb8ee2b56e7fd8
ELPMPP02.for	28112	3a95c77de63dddc4d438765da3f91598ddd4f1ce3601683cb2c1af8e4acd838f
elpmpp02.pdf	215008	08b988dda14deb8850f82ea4077115a6d44251c325dd48de137b15bc5c0c2c93
ELP_MAIN.S1	103360	3602147c43b77f86394c9034ea0e66807c6a674eeac87ada2a23aecd328706f1
ELP_MAIN.S2	92755	c06fca782f973a5365a4a19dd8b8a2a5ce711063e007ad929be6206686e459b8
ELP_MAIN.S3	71141	22f2cebde62d7451bc984ea67716b32091848c6f33ce746a9d1ba5de76074a56
ELP_PERT.S1	1209918	222b2895f476370e93b05c50bc207d5f637ca3cd7002f848054ff44b9f1742ba
ELP_PERT.S2	668038	0fd9af9d5e79fb9315c2ea295c8abe8f1ca385401fa93c8a032d64eb45c7d209
ELP_PERT.S3	1281928	15123e2eb0683ebffacc2b67339693532060a4db1f9c26eba502e0dad941d216
EOF

cat <<BANNER
== ELP/MPP02 lunar series (IMCCE/SYRTE, Observatoire de Paris) ===============
The data have no explicit open licence; treat them as fetch-only IMCCE/SYRTE
data. Do not commit, vendor or redistribute them.
Attribution: Chapront & Francou, 2003, A&A 404, 735; ELP/MPP02 files, Dec 2002.
destination: $DEST
==============================================================================
BANNER

mkdir -p "$DEST"

failures=0
while IFS=$'\t' read -r name bytes digest; do
    [ -z "${name:-}" ] && continue
    target="$DEST/$name"
    if [ -f "$target" ]; then
        actual_bytes="$(wc -c < "$target" | tr -d ' ')"
        actual_digest="$(sha256sum "$target" | awk '{print $1}')"
        if [ "$actual_bytes" = "$bytes" ] && [ "$actual_digest" = "$digest" ]; then
            echo "ok    $name (cached, $bytes bytes)"
            printf '%s  %s\n' "$digest" "$name" > "$DEST/$name.sha256"
            continue
        fi
        echo "stale $name (size $actual_bytes, sha256 $actual_digest); refetching"
        rm -f "$target" "$DEST/$name.sha256"
    fi

    echo "fetch $name ($bytes bytes)"
    headers="$target.headers.tmp"
    part="$target.part"
    rm -f "$headers" "$part"
    if ! curl -fsSL --retry 3 --connect-timeout 30 --max-time 600 \
        -D "$headers" -o "$part" "$BASE/$name"; then
        echo "FAIL  $name" >&2
        rm -f "$headers" "$part"
        failures=$((failures + 1))
        continue
    fi

    actual_bytes="$(wc -c < "$part" | tr -d ' ')"
    actual_digest="$(sha256sum "$part" | awk '{print $1}')"
    content_length="$(tr -d '\r' < "$headers" | awk 'tolower($1)=="content-length:"{value=$2} END{print value}')"
    rm -f "$headers"

    if [ "$actual_bytes" != "$bytes" ]; then
        echo "FAIL  $name: downloaded $actual_bytes bytes, pinned $bytes" >&2
        rm -f "$part"
        failures=$((failures + 1))
        continue
    fi
    if [ -n "$content_length" ] && [ "$content_length" != "$bytes" ]; then
        echo "FAIL  $name: Content-Length $content_length, pinned $bytes" >&2
        rm -f "$part"
        failures=$((failures + 1))
        continue
    fi
    if [ "$actual_digest" != "$digest" ]; then
        echo "FAIL  $name: sha256 $actual_digest, expected $digest" >&2
        rm -f "$part"
        failures=$((failures + 1))
        continue
    fi

    mv "$part" "$target"
    printf '%s  %s\n' "$digest" "$name" > "$DEST/$name.sha256"
    echo "ok    $name ($bytes bytes, sha256 $digest)"
done <<< "$MANIFEST"

if [ "$failures" -ne 0 ]; then
    echo >&2
    echo "error: $failures file(s) failed; the set is incomplete" >&2
    exit 1
fi

{
    echo "# ELP/MPP02 raw files; generated by scripts/fetch-elpmpp02.sh"
    echo "# Source: $BASE"
    echo "# IMCCE/SYRTE data, fetch-only; do not redistribute"
    while IFS=$'\t' read -r name bytes digest; do
        [ -z "${name:-}" ] && continue
        printf '%s  %s\n' "$digest" "$name"
    done <<< "$MANIFEST"
} > "$DEST/SHA256SUMS.elpmpp02"

echo
echo "done: $(du -sh "$DEST" | cut -f1) in $DEST"
echo "next: cargo xtask elpmpp02 convert --raw $DEST --out /tmp/elpmpp02-converted --variant all"
