#!/usr/bin/env bash
#
# Fetch official JPL numerical ephemeris SPK kernels from NAIF into a scratch
# directory. The files are large (DE440s ~31 MiB, DE440 ~114 MiB,
# DE441 ~3.1 GiB total) and MUST NOT be committed to this repository.
#
# NAIF publishes the kernels without a per-file digest table next to them, so
# this script:
#   * verifies the downloaded byte count against the server Content-Length;
#   * resumes an interrupted download from `<file>.part` with `curl -C -`;
#   * computes SHA-256 locally and stores it next to each file
#     (`<file>.sha256`) and in `<dest>/SHA256SUMS.jpl`;
#   * reuses a cached file only when its size matches and its saved digest
#     still matches (a complete cached file without a digest gets its digest
#     recomputed and recorded).
#
# Usage:
#   scripts/fetch-jpl-ephemeris.sh [--dest DIR] [--de440s|--de440|--de441|...]
#                                  [--satellites] [--asteroids] [--comets]
#                                  [--spacecraft] [--all] [--kernel NAME]...
#   scripts/fetch-jpl-ephemeris.sh --all
#
# Dest defaults to /tmp/octant-jpl-ephemeris (or $OCTANT_JPL_CACHE). With no
# selection only DE440s is fetched; nothing large is downloaded by default.
#
# Planetary kernels: de440s, de440, de441, de442s, de442, de430, de432s,
# de435, de438, de431, plus older a_old_versions kernels de405, de405s,
# de406s, de410, de410s, de414, de418, de421, de423.
# Representative category groups:
#   --satellites  sat393_daphnis, sat480, mar099s, jup349
#   --asteroids   codes_300ast_20100725
#   --comets      siding_spring_s46, c2013a1_s105_merged, ison
#   --spacecraft  juno_pred_orbit (JUNO SPK directory)
# Individual satellites from NAIF's satellites directory can be selected with
# `--kernel sat415`, `--kernel sat441`, `--kernel jup365`, etc.
#
# `--all` selects the five main planetary kernels (de440s de440 de441 de442s
# de442) plus the representative satellite, asteroid, comet and spacecraft
# kernels above. It is intentionally explicit: multi-GiB downloads happen
# only when requested.
#
set -euo pipefail

BASE="https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/planets"
SATELLITES_BASE="https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/satellites"
ASTEROIDS_BASE="https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/asteroids"
COMETS_BASE="https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/comets"
SPACECRAFT_BASE="https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/spacecraft"
JUNO_BASE="https://naif.jpl.nasa.gov/pub/naif/JUNO/kernels/spk"
DEST="${OCTANT_JPL_CACHE:-/tmp/octant-jpl-ephemeris}"
SELECTED=()

usage() {
    cat <<EOF
usage: $0 [--dest DIR] [--all]
          [--de440s] [--de440] [--de441] [--de442s] [--de442]
          [--de430] [--de432s] [--de435] [--de438] [--de431]
          [--de405] [--de405s] [--de406s] [--de410] [--de410s]
          [--de414] [--de418] [--de421] [--de423]
          [--satellites] [--asteroids] [--comets] [--spacecraft]
          [--kernel NAME]...
EOF
}

url_for() {
    case "$1" in
        de440s|de440|de441|de441_part-1|de441_part-2|de442s|de442|de430|de432s|de435|de438|de431|de431_part-1|de431_part-2)
            echo "$BASE/$1.bsp" ;;
        de405|de405s|de406s|de410|de410s|de414|de418|de421|de423)
            echo "$BASE/a_old_versions/$1.bsp" ;;
        sat393_daphnis|sat480|sat415|sat441|jup349|jup365|mar099s)
            echo "$SATELLITES_BASE/$1.bsp" ;;
        codes_300ast_20100725)
            echo "$ASTEROIDS_BASE/$1.bsp" ;;
        siding_spring_s46|c2013a1_s105_merged|ison)
            echo "$COMETS_BASE/$1.bsp" ;;
        juno_pred_orbit)
            echo "$JUNO_BASE/$1.bsp" ;;
        juno_rec_orbit)
            echo "$JUNO_BASE/$1.bsp" ;;
        *)
            # Allow any other kernel name under the generic spacecraft
            # directory (future missions) if its name is a safe basename.
            case "$1" in
                *[!A-Za-z0-9_.-]*|.*|*..*) return 1 ;;
                *) echo "$SPACECRAFT_BASE/$1.bsp" ;;
            esac ;;
    esac
}

while [ $# -gt 0 ]; do
    case "$1" in
        --dest)
            [ $# -ge 2 ] || { echo "error: --dest requires a directory" >&2; exit 2; }
            DEST="$2"; shift 2 ;;
        --kernel)
            [ $# -ge 2 ] || { echo "error: --kernel requires a name" >&2; exit 2; }
            SELECTED+=("$2"); shift 2 ;;
        --satellites)
            SELECTED+=(sat393_daphnis sat480 mar099s jup349); shift ;;
        --asteroids)
            SELECTED+=(codes_300ast_20100725); shift ;;
        --comets)
            SELECTED+=(siding_spring_s46 c2013a1_s105_merged ison); shift ;;
        --spacecraft)
            SELECTED+=(juno_pred_orbit); shift ;;
        --all)
            SELECTED+=(de440s de440 de441 de442s de442
                       sat393_daphnis sat480 mar099s jup349
                       codes_300ast_20100725
                       siding_spring_s46 c2013a1_s105_merged ison
                       juno_pred_orbit); shift ;;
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

for tool in curl sha256sum awk stat; do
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

file_size() {
    stat -c %s "$1" 2>/dev/null || wc -c < "$1"
}

echo "== JPL DE/SPK kernel fetch =================================================="
echo "planets base: $BASE"
echo "destination:  $DEST"
echo "The SPK kernels are large binary files; keep them outside the repository."
echo "=============================================================================="

failed=0
declare -A DIGESTS=()
for name in "${FILES[@]}"; do
    file="$DEST/$name.bsp"
    digest_file="$file.sha256"
    url="$(url_for "$name")" || { echo "error: no URL for kernel '$name'" >&2; failed=$((failed + 1)); continue; }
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
        actual_size="$(file_size "$file")"
        if [ "$actual_size" = "$content_length" ]; then
            actual="$(sha256_of "$file")"
            if [ -s "$digest_file" ]; then
                saved="$(awk '{print $1}' "$digest_file")"
                if [ "$saved" = "$actual" ]; then
                    cached=1
                    DIGESTS["$name"]="$actual"
                    echo "   ok (cached, $actual_size bytes, sha256 $actual)"
                fi
            else
                printf '%s  %s.bsp\n' "$actual" "$name" > "$digest_file"
                cached=1
                DIGESTS["$name"]="$actual"
                echo "   ok (cached, $actual_size bytes, sha256 $actual; recorded digest)"
            fi
        else
            echo "   size mismatch for cached file ($actual_size != $content_length), refetching"
            rm -f "$file"
        fi
    fi

    if [ "$cached" -eq 0 ]; then
        tmp="$file.part"
        if [ -f "$tmp" ]; then
            tmp_size="$(file_size "$tmp")"
            if [ "$tmp_size" -eq "$content_length" ]; then
                echo "   resume: partial already complete ($tmp_size bytes)"
            elif [ "$tmp_size" -gt "$content_length" ]; then
                echo "   discard oversized partial ($tmp_size > $content_length)"
                rm -f "$tmp"
            else
                echo "   resume $url at $tmp_size of $content_length bytes"
            fi
        else
            echo "   fetch $url ($content_length bytes)"
        fi
        if [ ! -f "$tmp" ] || [ "$(file_size "$tmp")" -ne "$content_length" ]; then
            # -C - resumes an existing .part; when the file is absent curl starts at 0.
            if ! curl -fsSL -C - --retry 5 --retry-delay 5 --connect-timeout 30 --max-time 7200 -o "$tmp" "$url"; then
                echo "   FAIL: download failed (partial kept at $tmp for resume)" >&2
                failed=$((failed + 1)); continue
            fi
        fi
        actual_size="$(file_size "$tmp")"
        if [ "$actual_size" != "$content_length" ]; then
            echo "   FAIL: got $actual_size bytes, server reported $content_length" >&2
            failed=$((failed + 1)); continue
        fi
        digest="$(sha256_of "$tmp")"
        mv "$tmp" "$file"
        printf '%s  %s.bsp\n' "$digest" "$name.bsp" > "$digest_file"
        DIGESTS["$name"]="$digest"
        echo "   ok ($actual_size bytes, sha256 $digest)"
    fi
done

if [ "${#DIGESTS[@]}" -gt 0 ]; then
    {
        echo "# JPL SPK kernels; generated by scripts/fetch-jpl-ephemeris.sh"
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
echo "next: cargo xtask spk convert --raw $DEST/de440s.bsp --out $DEST/de440s.octant"
echo "      (for DE441 pass --raw $DEST/de441_part-1.bsp $DEST/de441_part-2.bsp --out $DEST/de441.octant)"
echo "      or use scripts/convert-jpl-ephemeris.sh for full download + conversion."
