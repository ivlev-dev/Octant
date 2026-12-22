#!/usr/bin/env bash
#
# fetch-iers-eop.sh — fetch-only downloader for IERS EOP and leap-second data.
#
# This script is the ONLY place in the project that touches the network for
# EOP/leap data. The Rust crates never fetch, never read URL environment
# variables, and never bundle IERS data. Files downloaded here are for local,
# non-redistributed use outside the repository; do not commit them to git,
# `data/`, a `.crate` archive or a release archive.
#
# Sources (hard-coded allowlist; no URL may be supplied via arguments/env):
#   * finals2000A — USNO/IERS Bulletin A/B Earth orientation parameters
#     https://datacenter.iers.org/data/latestVersion/finals2000A.all
#   * EOP 20 C04 — IERS / Paris Observatory EOP 20 C04 (0h/12h rows)
#     https://hpiers.obspm.fr/iers/eop/eopc04/eopc04.1962-now
#   * leap-seconds.list — IERS/NIST NTP leap-second table
#     https://hpiers.obspm.fr/iers/bul/bulc/ntp/leap-seconds.list
#
# Attribution / terms:
#   IERS Earth Orientation Parameters are produced by IERS (International
#   Earth Rotation and Reference Systems Service) and its product centres
#   (USNO, Paris Observatory/OP, IGN, etc.). Leap-second data are distributed
#   by IERS/NIST. This script does not relicense the data; preserve upstream
#   attribution and use conditions when using or redistributing derived
#   products. See the IERS data centre terms at <https://www.iers.org/>.
#
# Safety properties:
#   * hard-coded HTTPS URLs (`--proto '=https'`, `--proto-redir '=https'`),
#     with redirects refused (`--max-redirs 0`) so a request cannot leave the
#     allowlisted host;
#   * certificate verification is never disabled (no `curl -k`);
#   * bounded time, redirects and file size (`--max-filesize` and a local
#     byte-count check);
#   * destination must be outside this git repository (including `data/` and
#     the project root); the script refuses to write into the repository;
#   * writes to a `<file>.part` in the destination directory and renames
#     atomically; records SHA-256 in `SHA256SUMS` and provenance in
#     `manifest.json` plus per-file `<file>.json`;
#   * retries transient network failures with exponential-ish backoff;
#   * `--force` is required to overwrite an existing cached file.
#
# Usage:
#   scripts/fetch-iers-eop.sh --dest DIR [--kind finals|c04|leap|all]... \
#                             --accept-license [--force]
#   scripts/fetch-iers-eop.sh --dry-run [--dest DIR] [--kind ...]
#   scripts/fetch-iers-eop.sh --help

set -euo pipefail

URL_FINALS="https://datacenter.iers.org/data/latestVersion/finals2000A.all"
URL_C04="https://hpiers.obspm.fr/iers/eop/eopc04/eopc04.1962-now"
URL_LEAP="https://hpiers.obspm.fr/iers/bul/bulc/ntp/leap-seconds.list"

FILE_FINALS="finals2000A.all"
FILE_C04="eopc04.txt"
FILE_LEAP="leap-seconds.list"

MAX_BYTES=67108864 # 64 MiB
MAX_TIME=180
MAX_REDIRS=0
USER_AGENT="Octant-IERS-fetch/0.1 (fetch-only; local cache outside repository)"

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"

DO_FINALS=0
DO_C04=0
DO_LEAP=0
KIND_REQUESTED=0
DEST=""
ACCEPT_LICENSE=0
FORCE=0
DRY_RUN=0

usage() {
    cat <<'EOF'
usage: scripts/fetch-iers-eop.sh --dest DIR [--kind finals|c04|leap|all]...
                                 --accept-license [--force]
       scripts/fetch-iers-eop.sh --dry-run [--dest DIR] [--kind ...]
       scripts/fetch-iers-eop.sh --help

Fetch IERS EOP/leap-second files into a local cache OUTSIDE the git
repository (fetch-only; never commit or redistribute the downloaded data).

Options:
  --dest DIR, --out DIR   destination cache directory (must be outside this
                          git repository; required unless --dry-run)
  --kind K                finals | c04 | leap | all (repeatable; default all)
                            finals = finals2000A.all
                            c04    = EOP 20 C04 1962-now
                            leap   = leap-seconds.list
  --accept-license        acknowledge upstream attribution/terms; required
                          for an actual download
  --force                 replace an existing cached file (default: refuse)
  --dry-run               print the plan, URLs and attribution; no network,
                          no files written
  -h, --help              show this help

Attribution:
  IERS Earth Orientation Parameters (IERS/USNO/Paris Observatory product
  centres) and IERS/NIST leap-second data. The script does not relicense the
  data; keep upstream attribution and terms. Downloaded files must remain
  outside git, data/, .crate and release archives.

Security:
  URLs are a fixed HTTPS allowlist; no URL input or env override is accepted.
  TLS verification is on, redirects are refused, size/time are bounded,
  files are written via <file>.part + atomic rename, and SHA-256 is recorded
  in SHA256SUMS and manifest.json.
EOF
}

add_kind() {
    case "$1" in
        finals) DO_FINALS=1 ;;
        c04) DO_C04=1 ;;
        leap) DO_LEAP=1 ;;
        all)
            DO_FINALS=1
            DO_C04=1
            DO_LEAP=1
            ;;
        *)
            echo "error: unknown --kind '$1' (expected finals, c04, leap or all)" >&2
            exit 2
            ;;
    esac
    KIND_REQUESTED=1
}

while [ $# -gt 0 ]; do
    case "$1" in
        --dest|--out)
            [ $# -ge 2 ] || { echo "error: $1 requires a directory" >&2; exit 2; }
            DEST="$2"
            shift 2
            ;;
        --kind)
            [ $# -ge 2 ] || { echo "error: --kind requires a value" >&2; exit 2; }
            add_kind "$2"
            shift 2
            ;;
        --accept-license)
            ACCEPT_LICENSE=1
            shift
            ;;
        --force)
            FORCE=1
            shift
            ;;
        --dry-run)
            DRY_RUN=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "error: unknown option '$1' (try --help)" >&2
            exit 2
            ;;
    esac
done

if [ "$KIND_REQUESTED" -eq 0 ]; then
    add_kind all
fi

if [ "$DRY_RUN" -eq 0 ]; then
    if [ -z "$DEST" ]; then
        echo "error: --dest DIR is required for an actual fetch" >&2
        exit 2
    fi
    if [ "$ACCEPT_LICENSE" -ne 1 ]; then
        echo "error: pass --accept-license to acknowledge IERS/NIST attribution and terms" >&2
        echo "       (run with --dry-run to inspect the plan without downloading)" >&2
        exit 2
    fi
fi

resolve_dest() {
    local raw="$1"
    if command -v realpath >/dev/null 2>&1; then
        realpath -m -- "$raw"
    elif command -v readlink >/dev/null 2>&1; then
        readlink -m -- "$raw"
    else
        # Fallback for minimal environments: make absolute relative to PWD.
        case "$raw" in
            /*) printf '%s\n' "$raw" ;;
            *) printf '%s/%s\n' "$(pwd -P)" "$raw" ;;
        esac
    fi
}

is_in_git_repo() {
    local dir="$1"
    if ! command -v git >/dev/null 2>&1; then
        return 1
    fi
    while [ ! -e "$dir" ] && [ "$dir" != "/" ]; do
        dir="$(dirname -- "$dir")"
    done
    if [ -e "$dir" ] && git -C "$dir" rev-parse --show-toplevel >/dev/null 2>&1; then
        return 0
    fi
    return 1
}

DEST_ABS=""
if [ -n "$DEST" ]; then
    DEST_ABS="$(resolve_dest "$DEST")"
    case "$DEST_ABS" in
        "$REPO_ROOT"|"$REPO_ROOT"/*)
            echo "error: refusing to write inside the project repository: $DEST_ABS" >&2
            echo "       choose a cache directory outside $REPO_ROOT (for example ~/.cache/octant-iers)" >&2
            exit 2
            ;;
    esac
    if is_in_git_repo "$DEST_ABS"; then
        echo "error: refusing to write inside a git repository: $DEST_ABS" >&2
        exit 2
    fi
elif [ "$DRY_RUN" -eq 1 ]; then
    DEST_ABS="<cache-dir>"
fi

if [ "$DRY_RUN" -eq 1 ]; then
    echo "dry-run: no network access and no files will be written"
    echo "destination: $DEST_ABS"
    echo "attribution: IERS EOP (IERS/USNO/Paris Observatory) and IERS/NIST leap seconds;"
    echo "             preserve upstream attribution/terms; data must stay outside git/data/.crate"
    if [ "$DO_FINALS" -eq 1 ]; then
        printf 'would fetch finals: %s -> %s/%s\n' "$URL_FINALS" "$DEST_ABS" "$FILE_FINALS"
    fi
    if [ "$DO_C04" -eq 1 ]; then
        printf 'would fetch c04:    %s -> %s/%s\n' "$URL_C04" "$DEST_ABS" "$FILE_C04"
    fi
    if [ "$DO_LEAP" -eq 1 ]; then
        printf 'would fetch leap:   %s -> %s/%s\n' "$URL_LEAP" "$DEST_ABS" "$FILE_LEAP"
    fi
    echo "flags: accept_license=$ACCEPT_LICENSE force=$FORCE max_bytes=$MAX_BYTES max_time=${MAX_TIME}s max_redirs=$MAX_REDIRS"
    exit 0
fi

command -v curl >/dev/null 2>&1 || { echo "error: curl is required" >&2; exit 1; }
command -v sha256sum >/dev/null 2>&1 || { echo "error: sha256sum is required" >&2; exit 1; }

mkdir -p -- "$DEST_ABS"
DEST_ABS="$(cd -- "$DEST_ABS" && pwd -P)"
case "$DEST_ABS" in
    "$REPO_ROOT"|"$REPO_ROOT"/*)
        echo "error: refusing to write inside the project repository: $DEST_ABS" >&2
        exit 2
        ;;
esac

# Ensure the destination itself is not in a git repository after creation.
if is_in_git_repo "$DEST_ABS"; then
    echo "error: refusing to write inside a git repository: $DEST_ABS" >&2
    exit 2
fi

RUN_TIME="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
JSON_ENTRIES=()
FAILED=0

json_escape() {
    # Values are hard-coded URLs/filenames, hex digests and fixed timestamps;
    # still escape quotes/backslashes defensively.
    printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'
}

fetch_one() {
    local kind="$1"
    local source="$2"
    local url="$3"
    local file="$4"
    local target="$DEST_ABS/$file"
    local part="$target.part"
    local sums="$DEST_ABS/SHA256SUMS"

    case "$url" in
        https://*) ;;
        *)
            echo "error: internal allowlist URL is not HTTPS: $url" >&2
            return 1
            ;;
    esac

    if [ -e "$target" ] && [ "$FORCE" -ne 1 ]; then
        echo "error: $target already exists; pass --force to replace it" >&2
        return 1
    fi

    local attempt=1
    local max_attempts=3
    local ok=0
    while [ "$attempt" -le "$max_attempts" ]; do
        rm -f -- "$part"
        if curl \
            --fail \
            --location \
            --proto '=https' \
            --proto-redir '=https' \
            --tlsv1.2 \
            --max-redirs "$MAX_REDIRS" \
            --connect-timeout 20 \
            --max-time "$MAX_TIME" \
            --max-filesize "$MAX_BYTES" \
            --user-agent "$USER_AGENT" \
            --silent --show-error \
            --output "$part" \
            "$url"; then
            ok=1
            break
        fi
        rm -f -- "$part"
        if [ "$attempt" -ge "$max_attempts" ]; then
            echo "error: failed to fetch $source after $max_attempts attempts: $url" >&2
            return 1
        fi
        sleep_for=$((attempt * 2))
        echo "warning: fetch attempt $attempt failed for $source; retrying in ${sleep_for}s" >&2
        sleep "$sleep_for"
        attempt=$((attempt + 1))
    done
    [ "$ok" -eq 1 ] || return 1

    if [ ! -s "$part" ]; then
        rm -f -- "$part"
        echo "error: downloaded file is empty: $file" >&2
        return 1
    fi
    local bytes
    bytes="$(wc -c < "$part" | tr -d '[:space:]')"
    case "$bytes" in
        ''|*[!0-9]*)
            rm -f -- "$part"
            echo "error: could not determine downloaded size" >&2
            return 1
            ;;
    esac
    if [ "$bytes" -gt "$MAX_BYTES" ]; then
        rm -f -- "$part"
        echo "error: downloaded file exceeds ${MAX_BYTES} bytes: $file ($bytes)" >&2
        return 1
    fi

    local sha
    sha="$(sha256sum -- "$part" | awk '{print $1}')"
    if ! printf '%s' "$sha" | grep -Eq '^[0-9a-f]{64}$'; then
        rm -f -- "$part"
        echo "error: invalid SHA-256 output for $file" >&2
        return 1
    fi

    local fetched_at
    fetched_at="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

    # Atomic replacement in the same directory.
    mv -f -- "$part" "$target"

    # Update SHA256SUMS atomically.
    local sums_tmp="$DEST_ABS/SHA256SUMS.tmp.$$"
    {
        if [ -f "$sums" ]; then
            awk -v f="$file" '$2 != f' "$sums"
        fi
        printf '%s  %s\n' "$sha" "$file"
    } > "$sums_tmp"
    mv -f -- "$sums_tmp" "$sums"

    local escaped_url escaped_source escaped_file escaped_time escaped_sha
    escaped_url="$(json_escape "$url")"
    escaped_source="$(json_escape "$source")"
    escaped_file="$(json_escape "$file")"
    escaped_time="$(json_escape "$fetched_at")"
    escaped_sha="$(json_escape "$sha")"
    local entry
    entry="$(printf '  {\n    "kind": "%s",\n    "file": "%s",\n    "source": "%s",\n    "source_url": "%s",\n    "fetched_at": "%s",\n    "sha256": "%s",\n    "bytes": %s\n  }' \
        "$kind" "$escaped_file" "$escaped_source" "$escaped_url" "$escaped_time" "$escaped_sha" "$bytes")"
    JSON_ENTRIES+=("$entry")

    # Per-file provenance sidecar.
    printf '{\n%s\n}\n' "$entry" > "$target.json.tmp.$$"
    mv -f -- "$target.json.tmp.$$" "$target.json"

    printf 'fetched %s -> %s (%s bytes, sha256 %s)\n' "$source" "$target" "$bytes" "$sha"
    printf 'attribution: %s; preserve upstream IERS/NIST terms; do not commit the downloaded data.\n' "$source"
    return 0
}

if [ "$DO_FINALS" -eq 1 ]; then
    fetch_one "finals" "IERS finals2000A (USNO/IERS)" "$URL_FINALS" "$FILE_FINALS" || FAILED=1
fi
if [ "$DO_C04" -eq 1 ]; then
    fetch_one "c04" "IERS EOP 20 C04 (Paris Observatory/IERS)" "$URL_C04" "$FILE_C04" || FAILED=1
fi
if [ "$DO_LEAP" -eq 1 ]; then
    fetch_one "leap" "IERS/NIST leap-seconds.list" "$URL_LEAP" "$FILE_LEAP" || FAILED=1
fi

if [ "${#JSON_ENTRIES[@]}" -gt 0 ]; then
    manifest_tmp="$DEST_ABS/manifest.json.tmp.$$"
    {
        printf '{\n  "generator": "scripts/fetch-iers-eop.sh",\n'
        printf '  "fetched_at": "%s",\n' "$(json_escape "$RUN_TIME")"
        printf '  "license_notice": "IERS EOP (IERS/USNO/Paris Observatory) and IERS/NIST leap-second data; preserve attribution and terms; do not commit.",\n'
        printf '  "entries": [\n'
        first=1
        for entry in "${JSON_ENTRIES[@]}"; do
            if [ "$first" -eq 0 ]; then
                printf ',\n'
            fi
            first=0
            printf '%s' "$entry"
        done
        printf '\n  ]\n}\n'
    } > "$manifest_tmp"
    mv -f -- "$manifest_tmp" "$DEST_ABS/manifest.json"
fi

if [ "$FAILED" -ne 0 ]; then
    echo "error: one or more downloads failed" >&2
    exit 1
fi
exit 0
