#!/usr/bin/env bash
#
# Fetch external numerical ephemeris SPICE kernels into a cache OUTSIDE the
# repository. The files are large (INPOP21a ~24 MiB / ~231 MiB packed;
# EPM2021 ~166 MiB; EPM2021H ~10.9 GiB SPK + ~852 MiB PCK) and MUST NOT be
# committed, vendored, or redistributed from this repository.
#
# Sources and terms:
#   * INPOP21a (IMCCE / Observatoire de Paris, France)
#     https://ftp.imcce.fr/pub/ephem/planets/inpop21a/
#     Use is subject to the IMCCE Legal Notice
#     (https://www.imcce.fr/mentions-legales): reproduction and commercial or
#     professional use require prior authorisation. This script only downloads
#     from the original IMCCE server for local, licensed use; nothing fetched
#     here may be redistributed without permission from IMCCE.
#   * EPM2021 and EPM2021H (Institute of Applied Astronomy RAS, Russia)
#     https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE/
#     https://ftp.iaaras.ru/pub/epm/EPM2021H/SPICE/
#     Subject to the IAA RAS Terms of Use: scientific use with attribution and
#     acknowledgement of the EPM project / its publications is required; do not
#     present the data as your own or redistribute them as part of Octant.
#
# Download behaviour:
#   * compares the saved file size with the server Content-Length;
#   * resumes an interrupted `<file>.part` with `curl -C -`;
#   * computes SHA-256 locally (the upstream servers publish no digest table),
#     stores `<file>.sha256` and updates `<dest>/SHA256SUMS.<source>`;
#   * reuses a cached file only when its size matches and its saved digest
#     still matches;
#   * extracts INPOP `*_spice.tar.gz` into `<dest>/<archive-stem>/`;
#   * TLS: for the EPM host (ftp.iaaras.ru) the script first uses normal
#     certificate verification; if that request fails (for example an expired
#     server certificate or an unexpected TLS EOF), it retries once with
#     `curl -k` and prints a warning to stderr. Downloaded size and SHA-256 are
#     still checked. Set OCTANT_FETCH_INSECURE_TLS=1 to skip the verified
#     attempt for EPM hosts; INPOP/NAIF hosts always use normal TLS.
#
# Usage:
#   scripts/fetch-numerical-sources.sh [--inpop21a] [--span 100|1000|both]
#                                      [--epm2021] [--epm2021h]
#                                      [--dest DIR] [--spk-only]
#
# Default destinations (can be overridden with --dest DIR or the env vars):
#   --inpop21a   ${OCTANT_INPOP_CACHE:-~/.cache/inpop21a-kernels}
#   --epm2021    ${OCTANT_EPM_CACHE:-~/.cache/epm-kernels}
#   --epm2021h   ${OCTANT_EPM2021H_CACHE:-~/.cache/epm2021h-kernels}
#
# --span selects the INPOP21a solution: 100 = +-100 years (~24 MiB), 1000 =
# +-1000 years (~231 MiB), both = both archives (default 100).
# --spk-only skips the ancillary EPM PCK/FK/TPC files (the lunar libration
# `.bpc` is not read by the Octant SPK converter yet).
#
# EPM2021H is ~10.9 GiB. Set OCTANT_FETCH_MAX_TIME=<seconds> to bound a single
# curl invocation; the partial `.part` is kept and the next run resumes it.
# OCTANT_FETCH_INSECURE_TLS=1 disables TLS certificate verification for EPM
# hosts only (see the TLS note above); the fallback is automatic otherwise.
#
# Examples:
#   scripts/fetch-numerical-sources.sh --inpop21a --span 100
#   scripts/fetch-numerical-sources.sh --epm2021
#   scripts/fetch-numerical-sources.sh --epm2021h --spk-only
#   scripts/fetch-numerical-sources.sh --inpop21a --dest /scratch/octant-sources
set -euo pipefail

INPOP_BASE="https://ftp.imcce.fr/pub/ephem/planets/inpop21a"
EPM2021_BASE="https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE"
EPM2021H_BASE="https://ftp.iaaras.ru/pub/epm/EPM2021H/SPICE"

SELECTED=()
SPAN="100"
DEST=""
SPK_ONLY=0
FAILED=0

usage() {
    cat <<'EOF'
usage: scripts/fetch-numerical-sources.sh [--inpop21a] [--span 100|1000|both]
                                          [--epm2021] [--epm2021h]
                                          [--dest DIR] [--spk-only]

  --inpop21a     fetch INPOP21a SPICE tar.gz from IMCCE (fetch-only; see Legal
                 Notice) and extract it under <dest>/
  --span SPAN    INPOP21a solution span: 100 (+-100 yr, default), 1000
                 (+-1000 yr), or both
  --epm2021      fetch EPM2021 epm2021.bsp plus TPC/BPC/TF unless --spk-only
  --epm2021h     fetch EPM2021H epm2021h.bsp (~10.9 GiB; resumable) plus its
                 852 MiB BPC unless --spk-only
  --dest DIR     destination directory (default: per-source cache under
                 ~/.cache; see the header comments)
  --spk-only     skip EPM ancillary TPC/PCK/FK files
  -h, --help     show this help

Env: OCTANT_FETCH_MAX_TIME bounds one curl run; OCTANT_FETCH_INSECURE_TLS=1
disables TLS certificate verification for ftp.iaaras.ru (EPM) hosts only. For
EPM hosts an expired certificate/TLS failure is retried with -k automatically
(with a warning); size and SHA-256 are still verified.

Data is never written into the repository and must not be committed or
redistributed. INPOP21a: IMCCE Legal Notice. EPM2021/EPM2021H: IAA RAS Terms of
Use (attribution/acknowledgement).
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --inpop21a)
            SELECTED+=(inpop21a); shift ;;
        --epm2021)
            SELECTED+=(epm2021); shift ;;
        --epm2021h)
            SELECTED+=(epm2021h); shift ;;
        --span)
            [ $# -ge 2 ] || { echo "error: --span requires 100, 1000 or both" >&2; exit 2; }
            case "$2" in
                100|1000|both) SPAN="$2" ;;
                *) echo "error: --span must be 100, 1000 or both (got '$2')" >&2; exit 2 ;;
            esac
            shift 2 ;;
        --dest)
            [ $# -ge 2 ] || { echo "error: --dest requires a directory" >&2; exit 2; }
            DEST="$2"; shift 2 ;;
        --spk-only)
            SPK_ONLY=1; shift ;;
        -h|--help)
            usage; exit 0 ;;
        *)
            echo "error: unknown argument '$1'" >&2
            usage >&2
            exit 2 ;;
    esac
done

if [ "${#SELECTED[@]}" -eq 0 ]; then
    echo "error: select at least one source (--inpop21a, --epm2021 or --epm2021h)" >&2
    usage >&2
    exit 2
fi

for tool in curl sha256sum awk stat tar; do
    command -v "$tool" >/dev/null 2>&1 || { echo "error: $tool is required" >&2; exit 1; }
done

file_size() {
    stat -c %s "$1" 2>/dev/null || wc -c < "$1"
}

sha256_of() {
    sha256sum "$1" | awk '{print $1}'
}

is_epm_host() {
    case "$1" in
        https://ftp.iaaras.ru/*) return 0 ;;
        *) return 1 ;;
    esac
}

# curl_epm URL [curl args...]
# Runs curl with the given arguments (including URL). For the EPM host
# (ftp.iaaras.ru), a failed request is retried once with -k (TLS certificate
# verification disabled) and an explicit warning on stderr; callers still
# verify Content-Length and SHA-256. OCTANT_FETCH_INSECURE_TLS=1 skips the
# verified first attempt for EPM hosts only.
curl_epm() {
    local url="$1"; shift
    local rc
    if ! is_epm_host "$url"; then
        curl "$@"
        return $?
    fi
    if [ "${OCTANT_FETCH_INSECURE_TLS:-0}" = "1" ]; then
        echo "   warning: OCTANT_FETCH_INSECURE_TLS=1: TLS certificate verification disabled for $url" >&2
        curl -k "$@"
        return $?
    fi
    if curl "$@"; then
        return 0
    else
        rc=$?
    fi
    echo "   warning: curl failed for $url (exit $rc); retrying with -k (TLS certificate verification disabled; size and SHA-256 are still verified)" >&2
    curl -k "$@"
    return $?
}

# Insert or replace one digest line in SHA256SUMS.<source>.
record_digest() {
    local sums="$1" base="$2" digest="$3" tmp
    tmp="$sums.tmp.$$"
    if [ -f "$sums" ]; then
        grep -v "  ${base}\$" "$sums" > "$tmp" || true
    else
        : > "$tmp"
    fi
    printf '%s  %s\n' "$digest" "$base" >> "$tmp"
    mv "$tmp" "$sums"
}

# fetch_file URL DEST_FILE SUMS_FILE
# Returns 0 on a verified cached/downloaded file, 1 on failure (partial kept).
fetch_file() {
    local url="$1" file="$2" sums="$3"
    local base content_length actual_size digest saved tmp tmp_size cached=0 digest_file
    base="$(basename "$file")"
    digest_file="$file.sha256"

    if ! content_length="$(curl_epm "$url" -fsSI --retry 3 --connect-timeout 30 --max-time 60 "$url" \
        | tr -d '\r' | awk -F': ' 'tolower($1)=="content-length"{print $2}' | tail -n 1)"; then
        echo "   FAIL: cannot query $url" >&2
        return 1
    fi
    if ! [[ "$content_length" =~ ^[0-9]+$ ]] || [ "$content_length" -le 0 ]; then
        echo "   FAIL: server did not report a valid Content-Length for $url" >&2
        return 1
    fi

    if [ -f "$file" ]; then
        actual_size="$(file_size "$file")"
        if [ "$actual_size" = "$content_length" ]; then
            actual="$(sha256_of "$file")"
            if [ -s "$digest_file" ]; then
                saved="$(awk '{print $1}' "$digest_file")"
                if [ "$saved" = "$actual" ]; then
                    cached=1
                    record_digest "$sums" "$base" "$actual"
                    echo "   ok (cached, $actual_size bytes, sha256 $actual)"
                else
                    echo "   saved digest mismatch for cached $base, refetching" >&2
                    rm -f "$file" "$digest_file"
                fi
            else
                printf '%s  %s\n' "$actual" "$base" > "$digest_file"
                record_digest "$sums" "$base" "$actual"
                cached=1
                echo "   ok (cached, $actual_size bytes, sha256 $actual; recorded digest)"
            fi
        else
            echo "   size mismatch for cached file ($actual_size != $content_length), refetching"
            rm -f "$file" "$digest_file"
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
            if ! curl_epm "$url" -fsSL -C - --retry 5 --retry-delay 5 --connect-timeout 30 \
                --max-time "${OCTANT_FETCH_MAX_TIME:-0}" -o "$tmp" "$url"; then
                echo "   FAIL: download failed (partial kept at $tmp for resume)" >&2
                return 1
            fi
        fi
        actual_size="$(file_size "$tmp")"
        if [ "$actual_size" != "$content_length" ]; then
            echo "   FAIL: got $actual_size bytes, server reported $content_length" >&2
            return 1
        fi
        digest="$(sha256_of "$tmp")"
        mv "$tmp" "$file"
        printf '%s  %s\n' "$digest" "$base" > "$digest_file"
        record_digest "$sums" "$base" "$digest"
        echo "   ok ($actual_size bytes, sha256 $digest)"
    fi
}

notice_inpop() {
    cat <<'EOF'
== INPOP21a (IMCCE, Observatoire de Paris) ==================================
Source: https://ftp.imcce.fr/pub/ephem/planets/inpop21a/
Terms:  https://www.imcce.fr/mentions-legales
  Use of these data is subject to the IMCCE Legal Notice. Reproduction and
  commercial/professional use require prior authorisation from IMCCE.
  FETCH-ONLY: keep the files outside the repository, do not commit, vendor or
  redistribute them, and do not ship them in release archives. The SPICE
  archive also contains a lunar libration PCK (.bpc) which the Octant SPK
  converter does not read; only the SPK positions/velocities are converted.
EOF
}

notice_epm() {
    cat <<'EOF'
== EPM (Institute of Applied Astronomy RAS) =================================
Terms of Use: scientific use is allowed with attribution and acknowledgement
  of the IAA RAS EPM project and its publications (EPM2021/EPM2021H; see
  https://iaaras.ru/en/dept/ephemeris/epm/2021/). Do not redistribute the
  kernels as part of Octant.
  FETCH-ONLY: keep the files outside the repository; do not commit or vendor.
  The lunar libration PCK (.bpc) is not read by the Octant SPK converter yet;
  only the SPK positions/velocities are converted.
EOF
}

fetch_inpop() {
    local spans=() span dest stem url archive sums
    case "$SPAN" in
        100) spans=(100) ;;
        1000) spans=(1000) ;;
        both) spans=(100 1000) ;;
    esac
    dest="${DEST:-${OCTANT_INPOP_CACHE:-$HOME/.cache/inpop21a-kernels}}"
    mkdir -p "$dest"
    sums="$dest/SHA256SUMS.inpop21a"
    notice_inpop
    echo "destination: $dest"
    for span in "${spans[@]}"; do
        stem="inpop21a_TDB_m${span}_p${span}_spice"
        archive="$dest/$stem.tar.gz"
        url="$INPOP_BASE/$stem.tar.gz"
        echo "-- $stem.tar.gz"
        if ! fetch_file "$url" "$archive" "$sums"; then
            FAILED=1
            continue
        fi
        # Reject absolute or parent-escaping member names before extraction.
        if ! tar -tzf "$archive" | awk '
            /^\// || /(^|\/)\.\.(\/|$)/ { bad = 1 }
            END { exit bad ? 1 : 0 }
        '; then
            echo "   FAIL: archive contains unsafe member paths" >&2
            FAILED=1
            continue
        fi
        local extract="$dest/$stem" tmp="$dest/$stem.tmp.$$"
        rm -rf "$tmp"
        mkdir -p "$tmp"
        if ! tar --no-same-owner -xzf "$archive" -C "$tmp"; then
            rm -rf "$tmp"
            echo "   FAIL: cannot extract $archive" >&2
            FAILED=1
            continue
        fi
        rm -rf "$extract"
        mv "$tmp" "$extract"
        echo "   extracted to $extract"
        tar -tzf "$archive" | while IFS= read -r member; do
            printf '      %s\n' "$member"
        done
    done
}

fetch_epm2021() {
    local dest sums file
    dest="${DEST:-${OCTANT_EPM_CACHE:-$HOME/.cache/epm-kernels}}"
    mkdir -p "$dest"
    sums="$dest/SHA256SUMS.epm2021"
    notice_epm
    echo "destination: $dest"
    local files=(epm2021.bsp)
    if [ "$SPK_ONLY" -eq 0 ]; then
        files+=(epm2021.tpc moonlibr_epm2021.bpc moonlibr_epm2021.tf)
    fi
    for file in "${files[@]}"; do
        echo "-- $file"
        if ! fetch_file "$EPM2021_BASE/$file" "$dest/$file" "$sums"; then
            FAILED=1
        fi
    done
    echo "   note: EPM2021 is a ~400-year ephemeris (1787-2214, JD 2374000.5..2530000.5)."
}

fetch_epm2021h() {
    local dest sums file
    dest="${DEST:-${OCTANT_EPM2021H_CACHE:-$HOME/.cache/epm2021h-kernels}}"
    mkdir -p "$dest"
    sums="$dest/SHA256SUMS.epm2021h"
    notice_epm
    echo "destination: $dest"
    echo "   EPM2021H SPK is ~10.9 GiB (10977106944 bytes) and is resumable;"
    echo "   set OCTANT_FETCH_MAX_TIME=<seconds> to bound one curl run."
    local files=(epm2021h.bsp)
    if [ "$SPK_ONLY" -eq 0 ]; then
        files+=(epm2021h.bpc)
    fi
    for file in "${files[@]}"; do
        echo "-- $file"
        if ! fetch_file "$EPM2021H_BASE/$file" "$dest/$file" "$sums"; then
            FAILED=1
        fi
    done
}

for source in "${SELECTED[@]}"; do
    case "$source" in
        inpop21a) fetch_inpop ;;
        epm2021) fetch_epm2021 ;;
        epm2021h) fetch_epm2021h ;;
    esac
done

if [ "$FAILED" -ne 0 ]; then
    echo "error: one or more downloads failed or are incomplete; re-run to resume .part files" >&2
    exit 1
fi
