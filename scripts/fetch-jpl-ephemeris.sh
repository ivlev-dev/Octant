#!/usr/bin/env bash
#
# Fetch official JPL DE numerical ephemeris SPK kernels from NAIF into a
# scratch directory. The files are large (DE440s ~31 MiB, DE440 ~114 MiB,
# DE441 ~3.1 GiB total) and MUST NOT be committed to this repository.
#
# NAIF publishes the kernels without a per-file digest table next to them, so
# this script:
#   * verifies the downloaded byte count against the server Content-Length;
#   * computes SHA-256 locally and stores it next to each file
#     (`<file>.sha256`) and in `<dest>/SHA256SUMS.jpl`;
#   * reuses a cached file only when its size and saved digest still match.
#
# Usage:
#   scripts/fetch-jpl-ephemeris.sh [--dest DIR] [--de440s|--de440|--de441|...]...
#   scripts/fetch-jpl-ephemeris.sh --all
#
# Dest defaults to /tmp/octant-jpl-ephemeris (or $OCTANT_JPL_CACHE).
# Supported kernels: de440s, de440, de441, de442s, de442, de430, de432s,
# de435, de438, de431, plus older a_old_versions kernels de405, de405s,
# de406s, de410, de410s, de414, de418, de421, de423.
# `--all` selects de440s de440 de441 de442s de442.
#
set -euo pipefail

BASE="https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/planets"
DEST="${OCTANT_JPL_CACHE:-/tmp/octant-jpl-ephemeris}"
SELECTED=()

usage() {
    cat <<EOF
usage: $0 [--dest DIR] [--all] [--de440s] [--de440] [--de441] [--de442s]
          [--de442] [--de430] [--de432s] [--de435] [--de438] [--de431]
          [--de405] [--de405s] [--de406s] [--de410] [--de410s] [--de414]
          [--de418] [--de421] [--de423]
EOF
}

url_for() {
    case "$1" in
        de440s|de440|de441|de442s|de442|de430|de432s|de435|de438|de431)
            echo "$BASE/$1.bsp" ;;
        de405|de405s|de406s|de410|de410s|de414|de418|de421|de423)
            echo "$BASE/a_old_versions/$1.bsp" ;;
        *) return 1 ;;
    esac
}

while [ $# -gt 0 ]; do
    case "$1" in
        --dest)
            [ $# -ge 2 ] || { echo "error: --dest requires a directory" >&2; exit 2; }
            DEST="$2"; shift 2 ;;
        --all)
            SELECTED+=(de440s de440 de441 de442s de442); shift ;;
        --de440s|--de440|--de441|--de442s|--de442|--de430|--de432s|--de435|--de438|--de431|--de405|--de405s|--de406s|--de410|--de410s|--de414|--de418|--de421|--de423)
            SELECTED+=("${1#--}"); shift ;;
        -h|--help)
            usage; exit 0 ;;
        *)
            echo "error: unknown argument '$1'" >&2; usage >&2; exit 2 ;;
    esac
done

if [ "${#SELECTED[@]}" -eq 0 ]; then
    SELECTED=(de440s)
fi

for tool in curl sha256sum awk; do
    command -v "$tool" >/dev/null 2>&1 || { echo "error: $tool is required" >&2; exit 1; }
done
mkdir -p "$DEST"

# Expand aliases (de441 and de431 have two part files).
FILES=()
for name in "${SELECTED[@]}"; do
    case "$name" in
        de441) FILES+=(de441_part-1 de441_part-2) ;;
        de431) FILES+=(de431_part-1 de431_part-2) ;;
        *) FILES+=("$name") ;;
    esac
done

sha256_of() {
    sha256sum "$1" | awk '{print $1}'
}

echo "== JPL DE SPK fetch =========================================================="
echo "source:      $BASE"
echo "destination: $DEST"
echo "The SPK kernels are large binary files; keep them outside the repository."
echo "=============================================================================="

failed=0
declare -A DIGESTS=()
for name in "${FILES[@]}"; do
    file="$DEST/$name.bsp"
    digest_file="$file.sha256"
    url="$(url_for "$name")"
    echo "-- $name"
    if ! content_length="$(curl -fsSI --retry 3 --connect-timeout 30 --max-time 60 "$url" \
        | tr -d '\r' | awk -F': ' 'tolower($1)=="content-length"{print $2}' | tail -n 1)"; then
        echo "   FAIL: cannot query $url" >&2
        failed=$((failed + 1)); continue
    fi
    if ! [[ "$content_length" =~ ^[0-9]+$ ]] || [ "$content_length" -le 0 ]; then
        echo "   FAIL: server did not report a valid Content-Length for $url" >&2
        failed=$((failed + 1)); continue
    fi

    cached=0
    if [ -f "$file" ]; then
        actual_size="$(stat -c %s "$file" 2>/dev/null || wc -c < "$file")"
        if [ "$actual_size" = "$content_length" ]; then
            if [ -s "$digest_file" ]; then
                saved="$(awk '{print $1}' "$digest_file")"
                actual="$(sha256_of "$file")"
                if [ "$saved" = "$actual" ]; then
                    cached=1
                    DIGESTS["$name"]="$actual"
                    echo "   ok (cached, $actual_size bytes, sha256 $actual)"
                fi
            fi
        fi
    fi

    if [ "$cached" -eq 0 ]; then
        tmp="$file.part"
        rm -f "$tmp"
        echo "   fetch $url ($content_length bytes)"
        if ! curl -fsSL --retry 3 --connect-timeout 30 --max-time 3600 -o "$tmp" "$url"; then
            echo "   FAIL: download failed" >&2
            rm -f "$tmp"
            failed=$((failed + 1)); continue
        fi
        actual_size="$(stat -c %s "$tmp" 2>/dev/null || wc -c < "$tmp")"
        if [ "$actual_size" != "$content_length" ]; then
            echo "   FAIL: got $actual_size bytes, server reported $content_length" >&2
            rm -f "$tmp"
            failed=$((failed + 1)); continue
        fi
        digest="$(sha256_of "$tmp")"
        mv "$tmp" "$file"
        printf '%s  %s\n' "$digest" "$name.bsp" > "$digest_file"
        DIGESTS["$name"]="$digest"
        echo "   ok ($actual_size bytes, sha256 $digest)"
    fi
done

if [ "${#DIGESTS[@]}" -gt 0 ]; then
    {
        echo "# JPL DE SPK kernels; generated by scripts/fetch-jpl-ephemeris.sh"
        for name in "${FILES[@]}"; do
            if [ -n "${DIGESTS[$name]:-}" ]; then
                printf '%s  %s.bsp\n' "${DIGESTS[$name]}" "$name"
            fi
        done
    } > "$DEST/SHA256SUMS.jpl"
fi

if [ "$failed" -ne 0 ]; then
    echo "error: $failed kernel(s) failed; the requested set is incomplete" >&2
    exit 1
fi

echo "done: $(du -sh "$DEST" | cut -f1) in $DEST"
echo "next: cargo xtask jpl convert --raw $DEST/de440s.bsp --out /tmp/jpl-de.octant"
echo "      (for DE441 pass --raw $DEST/de441_part-1.bsp $DEST/de441_part-2.bsp --out ...)"
