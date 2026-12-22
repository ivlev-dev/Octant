#!/usr/bin/env bash
#
# Fetch (optional) and convert external numerical ephemerides to Octant v5
# `.octant` containers. Inputs and outputs live in per-user cache directories
# outside the repository; no kernel data or generated containers belong in git.
#
# Supported sources:
#   * INPOP21a (IMCCE, France): SPICE `.bsp` extracted from the official
#     `inpop21a_TDB_m100_p100_spice.tar.gz` (+-100 yr) or
#     `inpop21a_TDB_m1000_p1000_spice.tar.gz` (+-1000 yr) archive. Both the
#     planetary SPK and the bundled TT-TDB SPK are converted; the lunar
#     libration PCK (`.bpc`) is not read by the SPK converter.
#   * EPM2021 (IAA RAS, Russia): `epm2021.bsp`, 1787-2214, SPK type 20
#     velocity-only Chebyshev segments (plus TT-TDB). `moonlibr_epm2021.bpc`
#     is fetched by the fetch script but is not converted (PCK unsupported).
#   * EPM2021H (IAA RAS): `epm2021h.bsp`, 13199 BC - AD 17191, ~10.9 GiB.
#
# Licence notices (full text is printed by scripts/fetch-numerical-sources.sh):
#   * INPOP21a: IMCCE Legal Notice https://www.imcce.fr/mentions-legales --
#     reproduction and commercial/professional use require authorisation;
#     fetch-only, do not redistribute or vendor.
#   * EPM2021/EPM2021H: IAA RAS Terms of Use -- scientific use with attribution
#     and acknowledgement of the EPM project; do not redistribute as part of
#     Octant.
#
# Usage:
#   scripts/convert-numerical-sources.sh [--inpop21a] [--span 100|1000|both]
#                                        [--epm2021] [--epm2021h]
#                                        [--out DIR] [--no-fetch] [--no-convert]
#
# Defaults:
#   source caches:  ~/.cache/inpop21a-kernels, ~/.cache/epm-kernels,
#                   ~/.cache/epm2021h-kernels (override with OCTANT_INPOP_CACHE,
#                   OCTANT_EPM_CACHE, OCTANT_EPM2021H_CACHE)
#   converted out:  ~/.cache/inpop21a-converted, ~/.cache/epm-converted
#                   (override with --out DIR)
#
# Examples:
#   scripts/convert-numerical-sources.sh --inpop21a --span 100
#   scripts/convert-numerical-sources.sh --epm2021
#   CARGO_TARGET_DIR=/path/to/target scripts/convert-numerical-sources.sh \
#       --epm2021h --no-fetch --out /scratch/octant-converted
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
inpop_source="${OCTANT_INPOP_CACHE:-$HOME/.cache/inpop21a-kernels}"
epm_source="${OCTANT_EPM_CACHE:-$HOME/.cache/epm-kernels}"
epmh_source="${OCTANT_EPM2021H_CACHE:-$HOME/.cache/epm2021h-kernels}"
out_override=""
SPAN="100"
fetch=1
convert=1
SELECTED=()

usage() {
    cat <<'EOF'
usage: scripts/convert-numerical-sources.sh [--inpop21a] [--span 100|1000|both]
                                            [--epm2021] [--epm2021h]
                                            [--out DIR] [--no-fetch] [--no-convert]

  --inpop21a     convert INPOP21a SPICE archive (downloads unless --no-fetch)
  --span SPAN    INPOP21a span: 100 (default), 1000, or both
  --epm2021      convert EPM2021 epm2021.bsp (downloads unless --no-fetch)
  --epm2021h     convert EPM2021H epm2021h.bsp (~10.9 GiB; downloads unless
                 --no-fetch)
  --out DIR      output directory for all .octant containers
  --no-fetch     use already downloaded kernels only
  --no-convert   fetch only, then exit
  -h, --help     show this help

The resulting containers are v5 with chunked SHA-256 and are readable by
octant-spk / octant-jpl. PCK (lunar libration .bpc) is not converted.
See the header of scripts/fetch-numerical-sources.sh for source terms.
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --inpop21a) SELECTED+=(inpop21a); shift ;;
        --epm2021) SELECTED+=(epm2021); shift ;;
        --epm2021h) SELECTED+=(epm2021h); shift ;;
        --span)
            [ $# -ge 2 ] || { echo "error: --span requires 100, 1000 or both" >&2; exit 2; }
            case "$2" in
                100|1000|both) SPAN="$2" ;;
                *) echo "error: --span must be 100, 1000 or both (got '$2')" >&2; exit 2 ;;
            esac
            shift 2 ;;
        --out)
            [ $# -ge 2 ] || { echo "error: --out requires a directory" >&2; exit 2; }
            out_override="$2"; shift 2 ;;
        --no-fetch) fetch=0; shift ;;
        --no-convert) convert=0; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "error: unknown argument '$1'" >&2; usage >&2; exit 2 ;;
    esac
done

if [ "${#SELECTED[@]}" -eq 0 ]; then
    echo "error: select at least one source (--inpop21a, --epm2021 or --epm2021h)" >&2
    usage >&2
    exit 2
fi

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
    f"convert: elapsed={elapsed:.3f}s maxrss_kb={usage.ru_maxrss}",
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

# run_convert LABEL OUT_DIR RAW_INPUT...
run_convert() {
    local label="$1" out_dir="$2"
    shift 2
    mkdir -p "$out_dir"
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

inpop_spans() {
    case "$SPAN" in
        100) echo 100 ;;
        1000) echo 1000 ;;
        both) echo 100 1000 ;;
    esac
}

want_inpop=0
want_epm2021=0
want_epm2021h=0
for source in "${SELECTED[@]}"; do
    case "$source" in
        inpop21a) want_inpop=1 ;;
        epm2021) want_epm2021=1 ;;
        epm2021h) want_epm2021h=1 ;;
    esac
done

if [ "$fetch" -eq 1 ]; then
    if [ "$want_inpop" -eq 1 ]; then
        "$root/scripts/fetch-numerical-sources.sh" --inpop21a --span "$SPAN" --dest "$inpop_source"
    fi
    if [ "$want_epm2021" -eq 1 ]; then
        "$root/scripts/fetch-numerical-sources.sh" --epm2021 --dest "$epm_source"
    fi
    if [ "$want_epm2021h" -eq 1 ]; then
        "$root/scripts/fetch-numerical-sources.sh" --epm2021h --dest "$epmh_source"
    fi
fi

if [ "$convert" -eq 0 ]; then
    echo "fetch only: kernels are in $inpop_source, $epm_source, $epmh_source"
    exit 0
fi

for source in "${SELECTED[@]}"; do
    case "$source" in
        inpop21a)
            out_dir="${out_override:-$HOME/.cache/inpop21a-converted}"
            for span in $(inpop_spans); do
                extract="$inpop_source/inpop21a_TDB_m${span}_p${span}_spice"
                if [ ! -d "$extract" ]; then
                    echo "error: missing extracted INPOP21a directory $extract (run without --no-fetch)" >&2
                    exit 1
                fi
                if ! find "$extract" -maxdepth 1 -type f -name '*.bsp' -print -quit | grep -q .; then
                    echo "error: no .bsp files in $extract" >&2
                    exit 1
                fi
                run_convert "inpop21a_m${span}_p${span}" "$out_dir" "$extract"
            done ;;
        epm2021)
            raw="$epm_source/epm2021.bsp"
            if [ ! -f "$raw" ]; then
                echo "error: missing EPM2021 SPK $raw (run without --no-fetch)" >&2
                exit 1
            fi
            out_dir="${out_override:-$HOME/.cache/epm-converted}"
            run_convert epm2021 "$out_dir" "$raw" ;;
        epm2021h)
            raw="$epmh_source/epm2021h.bsp"
            if [ ! -f "$raw" ]; then
                echo "error: missing EPM2021H SPK $raw (run without --no-fetch)" >&2
                exit 1
            fi
            out_dir="${out_override:-$HOME/.cache/epm-converted}"
            run_convert epm2021h "$out_dir" "$raw" ;;
    esac
done

echo
echo "converted containers are in: ${out_override:-$HOME/.cache/inpop21a-converted / $HOME/.cache/epm-converted}"
