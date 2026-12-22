#!/usr/bin/env bash
#
# fetch-star-catalog.sh — fetch-only star catalog data for Octant (Hipparcos-2
# and optional Gaia subsets). Nothing fetched or copied here is committed,
# vendored, packaged or redistributed; the Rust crates and xtask never access
# the network.
#
# Sources, pinned sizes/SHA-256 and licensing:
#   * Hipparcos-2 (CDS I/311, van Leeuwen 2007):
#       ReadMe    10,375 B
#         https://vizier.cfa.harvard.edu/ftp/cats/I/311/ReadMe
#         sha256 6c017925d658447d40983da3b459ba16bf9789c8f7573e263952c75692622499
#       hip2.dat.gz 8,977,907 B
#         https://vizier.cfa.harvard.edu/ftp/cats/I/311/hip2.dat.gz
#         sha256 8e624f843d4254a9b7c2e8dda8e3158dbe825bf98f6bf3dbbae7f0d0b73d6858
#       -> hip2.dat 32,673,535 B
#         sha256 c45d6325bd59dd691764af173a9702e543804a2b6c1d9fea59210e8332e50a4a
#       The canonical CDS path https://cdsarc.cds.unistra.fr/ftp/I/311/ was
#       verified unreachable (HTTP 404) on 2026-12-22; CfA VizieR mirror is
#       pinned. The ReadMe contains no explicit open license text (license
#       unclear); use is fetch-only with attribution to van Leeuwen 2007,
#       A&A 474, 653 and CDS I/311.
#   * Gaia (DR2/DR3/EDR3/DR4 subsets):
#       License: CC BY-NC 3.0 IGO (ESA/Gaia/DPAC), non-commercial; attribution
#       required. Never download the full gaia_source table (~1.8 billion rows,
#       hundreds of GB). Only a local export (--gaia-file) or one explicit ADQL
#       query with TOP N (--gaia-query) is allowed; no pagination is performed.
#       Default max rows: 200000; default max response/file: 256 MiB.
#
# Requirements: bash, python3 (standard library only); curl (HTTPS with
# certificate verification, never -k) for network sources; sha256sum/stat for
# local verification.
#
# Usage:
#   scripts/fetch-star-catalog.sh [--dest DIR] --accept-license \
#       [--hipparcos] [--gaia] [--gaia-file FILE] [--gaia-query FILE] \
#       [--all] [--force] [--dry-run]
#   scripts/fetch-star-catalog.sh --dry-run [--dest DIR] [--hipparcos] \
#       [--gaia-file FILE | --gaia-query FILE] [--all]
#   scripts/fetch-star-catalog.sh --help
#
# Options:
#   --dest DIR          cache directory (default: $OCTANT_STARS_CACHE, else
#                       $HOME/.cache/octant-stars, else /tmp/octant-stars);
#                       refused inside git repositories/Octant tree and inside
#                       data/, dist/, .crate or .git components
#   --hipparcos         fetch pinned Hipparcos-2 (hip2.dat.gz, ReadMe, bounded
#                       gunzip -> hip2.dat)
#   --gaia              select Gaia (requires --gaia-file or --gaia-query)
#   --gaia-file FILE    register/copy a local Gaia CSV/TSV/ECSV subset
#                       (regular file, not symlink, <= OCTANT_GAIA_MAX_BYTES)
#   --gaia-query FILE   validate an ADQL file with SELECT and TOP N
#                       (1 <= N <= OCTANT_GAIA_MAX_ROWS), send one HTTPS GET to
#                       the Gaia TAP sync endpoint, verify the CSV header and
#                       save gaia/gaia-subset.csv
#   --all               Hipparcos + Gaia (requires --gaia-file/--gaia-query)
#   --accept-license    confirm source terms (required for any real run,
#                       including local Gaia registration; --dry-run does not)
#   --force             ignore a valid cache and re-download/re-copy
#   --dry-run           print the plan and license notices without network or
#                       writes
#   -h, --help          print this help
#
# Cache layout (atomic .part/fsync/rename):
#   DEST/hipparcos2/hip2.dat, hip2.dat.gz, ReadMe
#   DEST/gaia/gaia-subset.csv|tsv|ecsv
#   DEST/SHA256SUMS, DEST/SHA256SUMS.stars
#   DEST/manifest.json  (schema 1; compatible with `xtask stars convert
#                        --provenance DEST/manifest.json`)
#
# Env:
#   OCTANT_STARS_CACHE                  default cache directory
#   OCTANT_FETCH_MAX_TIME               curl --max-time per request (3600)
#   OCTANT_STARS_ATTEMPTS               attempts per request (3)
#   OCTANT_STARS_BACKOFF                initial backoff seconds (2)
#   OCTANT_STARS_MAX_HIP_DECOMP_BYTES   max gunzip output bytes (67108864);
#                                       pinned hip2.dat is 32673535 bytes
#   OCTANT_GAIA_MAX_BYTES               max local/response Gaia bytes (268435456)
#   OCTANT_GAIA_MAX_ROWS                max TOP N for --gaia-query (200000;
#                                       hard ceiling 10000000)
#   OCTANT_GAIA_QUERY_MAX_BYTES         max ADQL file bytes (65536)
#   OCTANT_FETCH_CONTACT                optional contact appended to User-Agent
#   SOURCE_DATE_EPOCH                   fixes manifest fetched_at for repro
#
set -euo pipefail

SCRIPT_VERSION="1.0.0"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd -P)"

DEST="${OCTANT_STARS_CACHE:-}"
if [ -z "$DEST" ]; then
    if [ -n "${HOME:-}" ]; then
        DEST="$HOME/.cache/octant-stars"
    else
        DEST="/tmp/octant-stars"
    fi
fi

MAX_TIME="${OCTANT_FETCH_MAX_TIME:-3600}"
ATTEMPTS="${OCTANT_STARS_ATTEMPTS:-3}"
BACKOFF_BASE="${OCTANT_STARS_BACKOFF:-2}"
MAX_HIP_DECOMP="${OCTANT_STARS_MAX_HIP_DECOMP_BYTES:-67108864}"
MAX_GAIA_BYTES="${OCTANT_GAIA_MAX_BYTES:-268435456}"
MAX_GAIA_ROWS="${OCTANT_GAIA_MAX_ROWS:-200000}"
MAX_GAIA_QUERY_BYTES="${OCTANT_GAIA_QUERY_MAX_BYTES:-65536}"

SELECT_HIPPARCOS=0
SELECT_GAIA=0
GAIA_FILE=""
GAIA_QUERY=""
FORCE=0
DRY_RUN=0
ACCEPT_LICENSE=0

HIP_CATALOG="I/311"
HIP_NAME="Hipparcos, the New Reduction (van Leeuwen, 2007)"
HIP_EPOCH="J1991.25"
HIP_GZ_URL="https://vizier.cfa.harvard.edu/ftp/cats/I/311/hip2.dat.gz"
HIP_GZ_BYTES=8977907
HIP_GZ_SHA="8e624f843d4254a9b7c2e8dda8e3158dbe825bf98f6bf3dbbae7f0d0b73d6858"
HIP_README_URL="https://vizier.cfa.harvard.edu/ftp/cats/I/311/ReadMe"
HIP_README_BYTES=10375
HIP_README_SHA="6c017925d658447d40983da3b459ba16bf9789c8f7573e263952c75692622499"
HIP_RAW_BYTES=32673535
HIP_RAW_SHA="c45d6325bd59dd691764af173a9702e543804a2b6c1d9fea59210e8332e50a4a"
HIP_LICENSE="Hipparcos-2: van Leeuwen 2007 / CDS I/311; license unclear; fetch-only; do not redistribute"
HIP_ATTRIBUTION="van Leeuwen F., 2007, A&A 474, 653; CDS I/311"
TAP_URL="https://gea.esac.esa.int/tap-server/tap/sync"
GAIA_LICENSE="CC BY-NC 3.0 IGO (ESA/Gaia/DPAC); fetch-only; non-commercial responsibility of the user"
GAIA_ATTRIBUTION="ESA/Gaia/DPAC"

usage() {
    sed -n '2,/^set -euo pipefail$/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'
}

die() {
    echo "error: $*" >&2
    exit 2
}

while [ $# -gt 0 ]; do
    case "$1" in
        --hipparcos)
            SELECT_HIPPARCOS=1; shift ;;
        --gaia)
            SELECT_GAIA=1; shift ;;
        --gaia-file)
            [ $# -ge 2 ] || die "--gaia-file requires a file path"
            [ -z "$GAIA_FILE" ] || die "--gaia-file may be given only once"
            GAIA_FILE="$2"; SELECT_GAIA=1; shift 2 ;;
        --gaia-query)
            [ $# -ge 2 ] || die "--gaia-query requires a file path"
            [ -z "$GAIA_QUERY" ] || die "--gaia-query may be given only once"
            GAIA_QUERY="$2"; SELECT_GAIA=1; shift 2 ;;
        --all)
            SELECT_HIPPARCOS=1; SELECT_GAIA=1; shift ;;
        --dest)
            [ $# -ge 2 ] || die "--dest requires a directory"
            DEST="$2"; shift 2 ;;
        --force|--overwrite)
            FORCE=1; shift ;;
        --accept-license)
            ACCEPT_LICENSE=1; shift ;;
        --dry-run)
            DRY_RUN=1; shift ;;
        -h|--help)
            usage; exit 0 ;;
        *)
            echo "error: unknown argument '$1'" >&2
            usage >&2
            exit 2 ;;
    esac
done

if [ "$SELECT_HIPPARCOS" -eq 0 ] && [ "$SELECT_GAIA" -eq 0 ]; then
    die "select at least one source: --hipparcos, --gaia-file/--gaia-query or --all"
fi
if [ -n "$GAIA_FILE" ] && [ -n "$GAIA_QUERY" ]; then
    die "--gaia-file and --gaia-query are mutually exclusive"
fi
if [ "$SELECT_GAIA" -eq 1 ] && [ -z "$GAIA_FILE" ] && [ -z "$GAIA_QUERY" ]; then
    die "--gaia/--all requires --gaia-file FILE or --gaia-query FILE"
fi

for value in "$MAX_TIME" "$ATTEMPTS" "$BACKOFF_BASE" "$MAX_HIP_DECOMP" \
             "$MAX_GAIA_BYTES" "$MAX_GAIA_ROWS" "$MAX_GAIA_QUERY_BYTES"; do
    [[ "$value" =~ ^[0-9]+$ ]] || die "expected a non-negative integer, got '$value'"
done
[ "$ATTEMPTS" -ge 1 ] || die "OCTANT_STARS_ATTEMPTS must be >= 1"
[ "$MAX_HIP_DECOMP" -ge "$HIP_RAW_BYTES" ] || die "decompression limit is smaller than the pinned hip2.dat size"
[ "$MAX_GAIA_BYTES" -ge 1024 ] || die "Gaia size limit is too small"
[ "$MAX_GAIA_ROWS" -ge 1 ] || die "OCTANT_GAIA_MAX_ROWS must be >= 1"
[ "$MAX_GAIA_ROWS" -le 10000000 ] || die "OCTANT_GAIA_MAX_ROWS must not exceed 10000000"
[ "$MAX_GAIA_QUERY_BYTES" -ge 256 ] || die "query size limit is too small"

NEEDS_NETWORK=0
if [ "$SELECT_HIPPARCOS" -eq 1 ]; then NEEDS_NETWORK=1; fi
if [ "$SELECT_GAIA" -eq 1 ] && [ -n "$GAIA_QUERY" ]; then
    NEEDS_NETWORK=1
fi
if [ "$NEEDS_NETWORK" -eq 1 ] && [ "$DRY_RUN" -eq 0 ] && [ "$ACCEPT_LICENSE" -eq 0 ]; then
    echo "error: fetching/registering star catalog data requires --accept-license" >&2
    echo "       Hipparcos-2: van Leeuwen 2007 / CDS I/311; license unclear; fetch-only." >&2
    echo "       Gaia: CC BY-NC 3.0 IGO (ESA/Gaia/DPAC); never download the full gaia_source." >&2
    echo "       Data is fetch-only: keep the cache outside git and do not redistribute." >&2
    echo "       Use --dry-run to preview the plan and license notices without network." >&2
    exit 2
fi

if [ "$DRY_RUN" -eq 0 ] && [ "$SELECT_GAIA" -eq 1 ] && [ "$ACCEPT_LICENSE" -eq 0 ]; then
    die "registering Gaia data requires --accept-license"
fi

command -v python3 >/dev/null 2>&1 || die "python3 is required"
if [ "$DRY_RUN" -eq 0 ]; then
    for tool in sha256sum stat mv mkdir sync; do
        command -v "$tool" >/dev/null 2>&1 || die "$tool is required"
    done
    if [ "$NEEDS_NETWORK" -eq 1 ]; then
        command -v curl >/dev/null 2>&1 || die "curl is required for network sources"
    fi
fi

USER_AGENT="octant/$SCRIPT_VERSION (fetch-star-catalog; +https://github.com/ivlev-dev/Octant"
if [ -n "${OCTANT_FETCH_CONTACT:-}" ]; then
    USER_AGENT="$USER_AGENT; contact: $OCTANT_FETCH_CONTACT"
fi
USER_AGENT="$USER_AGENT)"

if [ -n "${SOURCE_DATE_EPOCH:-}" ]; then
    [[ "$SOURCE_DATE_EPOCH" =~ ^[0-9]+$ ]] || die "SOURCE_DATE_EPOCH must be a non-negative integer"
    FETCHED_AT="$(python3 - "$SOURCE_DATE_EPOCH" <<'PY'
import datetime, sys
print(datetime.datetime.fromtimestamp(int(sys.argv[1]), datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"))
PY
)"
else
    FETCHED_AT="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
fi

# ---------------------------------------------------------------------------
# Embedded Python helper (standard library only).
#   realpath           canonical absolute path
#   commit             fsync + atomic rename of a verified temporary file
#   decompress-hip     bounded gzip decompression with pinned size/SHA-256
#   copy-local         copy a local Gaia export atomically with size/SHA-256
#   validate-query     validate ADQL (SELECT + TOP N) and build the TAP URL
#   validate-gaia-csv  verify response header is CSV with required columns
#   cached-gaia-tap    return cached TAP subset if manifest/query hash match
#   manifest           verify files and atomically write SHA256SUMS(.stars)
#                      and manifest.json (merging other verified cached sources)
# ---------------------------------------------------------------------------
py_run() {
    python3 - "$@" <<'PY'
import csv
import gzip
import hashlib
import json
import os
import re
import sys
import tempfile
import urllib.parse


class UserError(Exception):
    pass


def fail(message):
    raise UserError(message)


def sha256_file(path, limit=None):
    digest = hashlib.sha256()
    total = 0
    with open(path, "rb") as handle:
        while True:
            block = handle.read(1024 * 1024)
            if not block:
                break
            total += len(block)
            if limit is not None and total > limit:
                fail(f"file '{path}' exceeds limit {limit} bytes")
            digest.update(block)
    return digest.hexdigest(), total


def atomic_write(path, payload, mode=0o644):
    parent = os.path.dirname(os.path.abspath(path))
    os.makedirs(parent, exist_ok=True)
    if os.path.islink(parent):
        fail(f"parent directory is a symlink: {parent}")
    fd, temp = tempfile.mkstemp(prefix=".part-", dir=parent)
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(payload)
            handle.flush()
            os.fsync(handle.fileno())
        os.chmod(temp, mode)
        if os.path.islink(path):
            fail(f"refusing to overwrite symlinked file: {path}")
        os.replace(temp, path)
        try:
            dir_fd = os.open(parent, os.O_RDONLY)
            try:
                os.fsync(dir_fd)
            finally:
                os.close(dir_fd)
        except OSError:
            pass
    except BaseException:
        try:
            os.unlink(temp)
        except OSError:
            pass
        raise


def regular_file(path, what):
    try:
        info = os.lstat(path)
    except OSError as exc:
        fail(f"{what} '{path}': {exc}")
    if os.path.islink(path) or not os.path.isfile(path):
        fail(f"{what} '{path}' must be a regular file (not a symlink or directory)")
    return info


def safe_relative(rel):
    if not rel or rel.startswith("/") or "\\" in rel or "\x00" in rel:
        fail(f"unsafe relative path '{rel}'")
    parts = rel.split("/")
    if any(part in ("", ".", "..") for part in parts):
        fail(f"unsafe relative path '{rel}'")
    return rel


def sync_parent(path):
    parent = os.path.dirname(os.path.abspath(path))
    try:
        dir_fd = os.open(parent, os.O_RDONLY)
        try:
            os.fsync(dir_fd)
        finally:
            os.close(dir_fd)
    except OSError:
        pass


def mode_realpath(args):
    if len(args) != 1:
        fail("realpath expects one argument")
    print(os.path.realpath(args[0]))


def mode_commit(args):
    if len(args) != 2:
        fail("commit expects SRC DST")
    src, dst = args
    if os.path.islink(src):
        fail(f"refusing to commit symlinked temporary file: {src}")
    if os.path.islink(dst):
        fail(f"refusing to overwrite symlinked destination: {dst}")
    try:
        with open(src, "rb") as handle:
            os.fsync(handle.fileno())
    except OSError:
        pass
    os.replace(src, dst)
    sync_parent(dst)


def mode_decompress_hip(args):
    if len(args) != 5:
        fail("decompress-hip expects GZ DEST EXPECTED_BYTES EXPECTED_SHA LIMIT")
    source, dest, expected_bytes, expected_sha, limit_text = args
    expected_bytes = int(expected_bytes)
    limit = int(limit_text)
    regular_file(source, "gzip input")
    if os.path.islink(dest):
        fail(f"refusing to overwrite symlink: {dest}")
    parent = os.path.dirname(os.path.abspath(dest))
    os.makedirs(parent, exist_ok=True)
    if os.path.islink(parent):
        fail(f"parent directory is a symlink: {parent}")
    fd, temp = tempfile.mkstemp(prefix=".part-", dir=parent)
    try:
        digest = hashlib.sha256()
        total = 0
        with gzip.open(source, "rb") as gz, os.fdopen(fd, "wb") as out:
            while True:
                block = gz.read(1024 * 1024)
                if not block:
                    break
                total += len(block)
                if total > limit or total > expected_bytes:
                    fail(
                        f"decompressed hip2.dat exceeds limit {limit} / expected {expected_bytes} bytes"
                    )
                digest.update(block)
                out.write(block)
            out.flush()
            os.fsync(out.fileno())
        if total != expected_bytes:
            fail(f"decompressed hip2.dat size {total} != expected {expected_bytes}")
        actual_sha = digest.hexdigest()
        if actual_sha != expected_sha:
            fail(f"decompressed hip2.dat SHA-256 {actual_sha} != expected {expected_sha}")
        os.chmod(temp, 0o644)
        if os.path.islink(dest):
            fail(f"refusing to overwrite symlink: {dest}")
        os.replace(temp, dest)
        sync_parent(dest)
        print(f"extracted {dest} bytes={total} sha256={actual_sha}")
    finally:
        try:
            os.unlink(temp)
        except OSError:
            pass


def mode_copy_local(args):
    if len(args) != 4:
        fail("copy-local expects SRC DST LIMIT EXPECTED_EXT")
    source, dest, limit_text, extension = args
    limit = int(limit_text)
    regular_file(source, "local Gaia input")
    if os.path.islink(dest):
        fail(f"refusing to overwrite symlink: {dest}")
    parent = os.path.dirname(os.path.abspath(dest))
    os.makedirs(parent, exist_ok=True)
    if os.path.islink(parent):
        fail(f"parent directory is a symlink: {parent}")
    fd, temp = tempfile.mkstemp(prefix=".part-", dir=parent)
    try:
        digest = hashlib.sha256()
        total = 0
        with open(source, "rb") as inp, os.fdopen(fd, "wb") as out:
            while True:
                block = inp.read(1024 * 1024)
                if not block:
                    break
                total += len(block)
                if total > limit:
                    fail(f"local Gaia file '{source}' exceeds limit {limit} bytes")
                digest.update(block)
                out.write(block)
            out.flush()
            os.fsync(out.fileno())
        if total == 0:
            fail(f"local Gaia file '{source}' is empty")
        os.chmod(temp, 0o644)
        if os.path.islink(dest):
            fail(f"refusing to overwrite symlink: {dest}")
        os.replace(temp, dest)
        sync_parent(dest)
        print(f"{digest.hexdigest()} {total}")
    finally:
        try:
            os.unlink(temp)
        except OSError:
            pass


def strip_sql_comments_and_literals(text):
    """Replaces SQL comments and quoted literals/identifiers with spaces.

    Keeps newlines so line comments end correctly; rejects unterminated
    strings, quoted identifiers and block comments.
    """
    out = []
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        if ch in ("'", '"'):
            quote = ch
            out.append(" ")
            i += 1
            closed = False
            while i < n:
                c = text[i]
                if c == quote:
                    if i + 1 < n and text[i + 1] == quote:
                        out.append("  ")
                        i += 2
                        continue
                    out.append(" ")
                    i += 1
                    closed = True
                    break
                out.append("\n" if c == "\n" else " ")
                i += 1
            if not closed:
                fail("query has an unterminated quoted literal")
        elif ch == "-" and i + 1 < n and text[i + 1] == "-":
            out.append("  ")
            i += 2
            while i < n and text[i] != "\n":
                out.append(" ")
                i += 1
        elif ch == "/" and i + 1 < n and text[i + 1] == "*":
            out.append("  ")
            i += 2
            closed = False
            while i < n:
                if text[i] == "*" and i + 1 < n and text[i + 1] == "/":
                    out.append("  ")
                    i += 2
                    closed = True
                    break
                out.append("\n" if text[i] == "\n" else " ")
                i += 1
            if not closed:
                fail("query has an unterminated block comment")
        else:
            out.append(ch)
            i += 1
    return "".join(out)


def mode_validate_query(args):
    if len(args) != 3:
        fail("validate-query expects QUERY_FILE MAX_QUERY_BYTES MAX_ROWS")
    path, max_bytes_text, max_rows_text = args
    max_bytes = int(max_bytes_text)
    max_rows = int(max_rows_text)
    regular_file(path, "query file")
    info = os.stat(path)
    if info.st_size > max_bytes:
        fail(f"query file '{path}' is {info.st_size} bytes, exceeding limit {max_bytes}")
    with open(path, "rb") as handle:
        raw = handle.read(max_bytes + 1)
    if len(raw) > max_bytes:
        fail(f"query file '{path}' exceeds limit {max_bytes} bytes")
    try:
        query = raw.decode("utf-8")
    except UnicodeDecodeError:
        fail(f"query file '{path}' is not valid UTF-8")
    if "\x00" in query:
        fail("query contains NUL bytes")
    stripped = query.strip()
    if not stripped:
        fail("query file is empty")
    code = strip_sql_comments_and_literals(stripped).strip()
    if not code:
        fail("query contains no SQL after removing comments and literals")
    selects = re.findall(r"(?i)\bselect\b", code)
    if not selects:
        fail("query must contain SELECT")
    if len(selects) > 1:
        fail("query must contain exactly one SELECT statement")
    if re.search(r"(?i)\bunion\b", code):
        fail("query must not use UNION")
    tops = list(re.finditer(r"(?i)\btop\b", code))
    if not tops:
        fail("query must contain TOP N (full gaia_source downloads are refused)")
    if len(tops) > 1:
        fail("query must contain exactly one TOP N clause")
    after_top = code[tops[0].end():]
    match = re.match(r"\s+([0-9]+)(?![A-Za-z0-9_.])", after_top)
    if not match:
        fail("query TOP must be followed by an integer row limit")
    rows = int(match.group(1))
    if rows < 1 or rows > max_rows or rows > 10000000:
        fail(f"query TOP {rows} is outside 1..=min({max_rows}, 10000000)")
    semicolons = [m.start() for m in re.finditer(r";", code)]
    if semicolons:
        if len(semicolons) > 1 or semicolons[0] != len(code) - 1:
            fail("query must be a single statement (no embedded semicolons)")
    endpoint = "https://gea.esac.esa.int/tap-server/tap/sync"
    url = endpoint + "?" + urllib.parse.urlencode(
        [
            ("REQUEST", "doQuery"),
            ("LANG", "ADQL"),
            ("FORMAT", "csv"),
            ("QUERY", stripped),
        ]
    )
    print(url)


def first_header_line(path):
    with open(path, "rb") as handle:
        line = handle.readline(65537)
    if len(line) > 65536:
        fail("Gaia response header exceeds 64 KiB")
    if line.startswith(b"\xef\xbb\xbf"):
        line = line[3:]
    try:
        text = line.decode("utf-8")
    except UnicodeDecodeError:
        fail("Gaia response header is not valid UTF-8")
    return text.rstrip("\r\n")


def parse_gaia_header(path):
    header = first_header_line(path)
    stripped = header.lstrip()
    if not stripped:
        fail("Gaia response has an empty header line")
    if stripped.startswith("<") or "<!doctype" in stripped.lower():
        fail("Gaia response looks like HTML/XML/VOTable, not CSV")
    try:
        row = next(csv.reader([header]))
    except csv.Error as exc:
        fail(f"cannot parse Gaia CSV header: {exc}")
    columns = []
    seen = set()
    required = {"source_id", "ra", "dec", "parallax", "pmra", "pmdec"}
    for raw in row:
        name = raw.strip().strip("\"'").strip().lower()
        columns.append(name)
        if name in required:
            if name in seen:
                fail(f"duplicate required Gaia column '{name}'")
            seen.add(name)
    missing = required - seen
    if missing:
        fail("Gaia CSV header missing columns: " + ", ".join(sorted(missing)))


def mode_validate_gaia_csv(args):
    if len(args) != 2:
        fail("validate-gaia-csv expects PATH MAX_BYTES")
    path, max_bytes_text = args
    max_bytes = int(max_bytes_text)
    regular_file(path, "Gaia response")
    info = os.stat(path)
    if info.st_size <= 0:
        fail("Gaia response is empty")
    if info.st_size > max_bytes:
        fail(f"Gaia response is {info.st_size} bytes, exceeding limit {max_bytes}")
    parse_gaia_header(path)
    digest, total = sha256_file(path, max_bytes)
    if total <= 0:
        fail("Gaia response is empty")
    print(f"{digest} {total}")


def read_manifest(dest):
    path = os.path.join(dest, "manifest.json")
    if not os.path.exists(path):
        return None
    regular_file(path, "manifest")
    info = os.stat(path)
    if info.st_size > 1024 * 1024:
        fail("existing manifest.json exceeds 1 MiB")
    with open(path, "rb") as handle:
        raw = handle.read(1024 * 1024 + 1)
    if len(raw) > 1024 * 1024:
        fail("existing manifest.json exceeds 1 MiB")
    try:
        manifest = json.loads(raw.decode("utf-8"))
    except Exception as exc:
        fail(f"existing manifest.json is invalid JSON: {exc}")
    if not isinstance(manifest, dict):
        fail("existing manifest.json is not a JSON object")
    if manifest.get("schema") != 1 or manifest.get("format") != "octant-v6/stars-fetch":
        fail("existing manifest.json has an unexpected schema/format")
    if not isinstance(manifest.get("sources"), dict):
        fail("existing manifest.json has no sources object")
    if not isinstance(manifest.get("files"), list):
        fail("existing manifest.json has no files array")
    return manifest


def mode_cached_gaia_tap(args):
    if len(args) != 3:
        fail("cached-gaia-tap expects DEST QUERY_FILE MAX_QUERY_BYTES")
    dest, query_path, max_text = args
    max_bytes = int(max_text)
    try:
        manifest = read_manifest(dest)
        if manifest is None:
            return
        source = manifest["sources"].get("gaia")
        if not isinstance(source, dict) or source.get("mode") != "tap-query":
            return
        regular_file(query_path, "query file")
        info = os.stat(query_path)
        if info.st_size > max_bytes:
            return
        query_sha, _ = sha256_file(query_path, max_bytes)
        if source.get("query_sha256") != query_sha:
            return
        rel = safe_relative(source.get("file", ""))
        path = os.path.join(dest, rel)
        regular_file(path, "cached Gaia file")
        actual_sha, actual_bytes = sha256_file(path, 1024 * 1024 * 1024)
        if actual_sha != source.get("sha256") or actual_bytes != source.get("bytes"):
            return
        print(f"{actual_sha} {actual_bytes}")
    except UserError:
        return


def verify_relative_file(dest, rel, expected_bytes, expected_sha, max_bytes=None):
    rel = safe_relative(rel)
    path = os.path.join(dest, rel)
    regular_file(path, "cache file")
    limit = max_bytes if max_bytes is not None else max(int(expected_bytes), 1024 * 1024 * 1024)
    digest, total = sha256_file(path, limit)
    if total != int(expected_bytes):
        fail(f"cache file '{rel}' size {total} != expected {expected_bytes}")
    if digest != expected_sha:
        fail(f"cache file '{rel}' SHA-256 {digest} != expected {expected_sha}")
    return {"path": rel, "bytes": total, "sha256": digest}


def mode_manifest(args):
    if len(args) != 6:
        fail("manifest expects DEST FETCHED_AT FORCE ROWS SELECTED USER_AGENT")
    dest, fetched_at, force_text, rows_text, _selected, user_agent = args
    force = force_text == "1"
    tls_mode = "verified (curl HTTPS, --tlsv1.2, --proto =https, --proto-redir =https, --max-redirs 0, default CA bundle, no -k)"
    local_tls_mode = "n/a (local file; no network/TLS)"
    rows = [line for line in rows_text.splitlines() if line]
    if not rows:
        fail("no sources were fetched")
    sources = {}
    files = {}

    def add_file(rel, expected_bytes, expected_sha, max_bytes=None):
        entry = verify_relative_file(dest, rel, expected_bytes, expected_sha, max_bytes)
        files[entry["path"]] = entry
        return entry

    for line in rows:
        fields = line.split("\t")
        kind = fields[0]
        if kind == "hipparcos2":
            if len(fields) != 12:
                fail(f"internal error: hipparcos manifest row has {len(fields)} fields")
            (
                _kind,
                url,
                raw_file,
                raw_bytes,
                raw_sha,
                comp_file,
                comp_bytes,
                comp_sha,
                readme_file,
                readme_bytes,
                readme_sha,
                source_fetched_at,
            ) = fields
            add_file(raw_file, raw_bytes, raw_sha)
            add_file(comp_file, comp_bytes, comp_sha)
            add_file(readme_file, readme_bytes, readme_sha)
            sources["hipparcos2"] = {
                "catalog": "I/311",
                "name": "Hipparcos, the New Reduction (van Leeuwen, 2007)",
                "epoch": "J1991.25",
                "url": url,
                "file": raw_file,
                "bytes": int(raw_bytes),
                "sha256": raw_sha,
                "compressed_file": comp_file,
                "compressed_bytes": int(comp_bytes),
                "compressed_sha256": comp_sha,
                "readme_file": readme_file,
                "readme_bytes": int(readme_bytes),
                "readme_sha256": readme_sha,
                "license": "Hipparcos-2: van Leeuwen 2007 / CDS I/311; license unclear; fetch-only; do not redistribute",
                "attribution": "van Leeuwen F., 2007, A&A 474, 653; CDS I/311",
                "transport": "https",
                "tls_verified": True,
                "tls_mode": tls_mode,
                "user_agent": user_agent,
                "fetched_at": source_fetched_at,
                "files": [raw_file, comp_file, readme_file],
            }
        elif kind == "gaia-local":
            if len(fields) != 4:
                fail(f"internal error: gaia-local row has {len(fields)} fields")
            _kind, rel, size, sha = fields
            add_file(rel, size, sha, 256 * 1024 * 1024)
            sources["gaia"] = {
                "mode": "local-file",
                "release": "unknown/DR3",
                "file": rel,
                "bytes": int(size),
                "sha256": sha,
                "license": "CC BY-NC 3.0 IGO (ESA/Gaia/DPAC); fetch-only",
                "attribution": "ESA/Gaia/DPAC",
                "transport": "local-file",
                "tls_verified": "n/a",
                "tls_mode": local_tls_mode,
                "user_agent": "n/a (local file; no network request)",
                "fetched_at": fetched_at,
                "files": [rel],
            }
        elif kind == "gaia-tap":
            if len(fields) != 7:
                fail(f"internal error: gaia-tap row has {len(fields)} fields")
            _kind, rel, size, sha, endpoint, query_path, rows_limit = fields
            add_file(rel, size, sha, 256 * 1024 * 1024)
            regular_file(query_path, "query file")
            if os.stat(query_path).st_size > 65536:
                fail("query file exceeds 64 KiB when building manifest")
            with open(query_path, "rb") as handle:
                raw_query = handle.read(65536 + 1)
            if len(raw_query) > 65536:
                fail("query file exceeds 64 KiB when building manifest")
            query_text = raw_query.decode("utf-8").strip()
            query_sha = hashlib.sha256(raw_query).hexdigest()
            sources["gaia"] = {
                "mode": "tap-query",
                "release": "unknown/DR3",
                "url": endpoint,
                "query": query_text,
                "query_sha256": query_sha,
                "rows_limit": int(rows_limit),
                "file": rel,
                "bytes": int(size),
                "sha256": sha,
                "license": "CC BY-NC 3.0 IGO (ESA/Gaia/DPAC); fetch-only",
                "attribution": "ESA/Gaia/DPAC",
                "transport": "https",
                "tls_verified": True,
                "tls_mode": tls_mode,
                "user_agent": user_agent,
                "fetched_at": fetched_at,
                "files": [rel],
            }
        else:
            fail(f"internal error: unknown manifest row kind '{kind}'")

    if not force:
        try:
            existing = read_manifest(dest)
        except UserError as exc:
            fail(f"{exc}; rerun with --force to replace the manifest")
        if existing is not None:
            old_files = {}
            for item in existing["files"]:
                if isinstance(item, dict) and isinstance(item.get("path"), str):
                    old_files[item["path"]] = item
            for key, old_source in existing["sources"].items():
                if key in sources or not isinstance(old_source, dict):
                    continue
                old_paths = old_source.get("files")
                if not isinstance(old_paths, list):
                    continue
                verified = True
                added = []
                for rel in old_paths:
                    if not isinstance(rel, str):
                        verified = False
                        break
                    old_entry = old_files.get(rel)
                    if not isinstance(old_entry, dict):
                        verified = False
                        break
                    try:
                        entry = verify_relative_file(
                            dest, rel, old_entry.get("bytes", -1), old_entry.get("sha256", "")
                        )
                    except (UserError, ValueError):
                        verified = False
                        break
                    added.append(entry)
                if verified:
                    sources[key] = old_source
                    for entry in added:
                        files[entry["path"]] = entry

    ordered_sources = {key: sources[key] for key in sorted(sources)}
    ordered_files = [files[path] for path in sorted(files)]
    licenses = []
    for key in sorted(ordered_sources):
        value = ordered_sources[key].get("license")
        if isinstance(value, str) and value not in licenses:
            licenses.append(value)
    upstream = []
    for key in sorted(ordered_sources):
        value = ordered_sources[key].get("sha256")
        if isinstance(value, str) and value not in upstream:
            upstream.append(value)
    manifest = {
        "schema": 1,
        "format": "octant-v6/stars-fetch",
        "generator": "scripts/fetch-star-catalog.sh",
        "script_version": "1.0.0",
        "fetched_at": fetched_at,
        "license": " | ".join(licenses),
        "upstream_sha256": upstream,
        "sources": ordered_sources,
        "files": ordered_files,
    }
    manifest_payload = (
        json.dumps(manifest, indent=2, sort_keys=True, ensure_ascii=False) + "\n"
    ).encode("utf-8")
    if len(manifest_payload) > 1024 * 1024:
        fail("manifest.json exceeds 1 MiB")
    sums_lines = [f"{entry['sha256']}  {entry['path']}" for entry in ordered_files]
    sums_payload = ("\n".join(sums_lines) + "\n").encode("ascii")
    atomic_write(os.path.join(dest, "SHA256SUMS"), sums_payload)
    atomic_write(os.path.join(dest, "SHA256SUMS.stars"), sums_payload)
    atomic_write(os.path.join(dest, "manifest.json"), manifest_payload)
    print(
        f"manifest: {os.path.join(dest, 'manifest.json')} "
        f"sources={len(ordered_sources)} files={len(ordered_files)}"
    )


MODES = {
    "realpath": mode_realpath,
    "commit": mode_commit,
    "decompress-hip": mode_decompress_hip,
    "copy-local": mode_copy_local,
    "validate-query": mode_validate_query,
    "validate-gaia-csv": mode_validate_gaia_csv,
    "cached-gaia-tap": mode_cached_gaia_tap,
    "manifest": mode_manifest,
}


def main():
    if len(sys.argv) < 2:
        fail("missing helper mode")
    mode = sys.argv[1]
    args = sys.argv[2:]
    if mode not in MODES:
        fail(f"unknown helper mode '{mode}'")
    try:
        MODES[mode](args)
    except UserError as exc:
        print(f"error: {exc}", file=sys.stderr)
        sys.exit(2)
    except (OSError, ValueError, KeyError, UnicodeError, csv.Error, gzip.BadGzipFile) as exc:
        print(f"error: {exc}", file=sys.stderr)
        sys.exit(2)


if __name__ == "__main__":
    main()
PY
}

# ---------------------------------------------------------------------------
# Destination guard: never write into git/Octant repositories, data/, dist/,
# .crate or .git components, symlinks, or other repositories.
# ---------------------------------------------------------------------------
has_git_marker() {
    local dir="$1"
    while [ ! -e "$dir" ] && [ "$dir" != "/" ]; do
        dir="$(dirname -- "$dir")"
    done
    while :; do
        if [ -e "$dir/.git" ]; then
            return 0
        fi
        [ "$dir" = "/" ] && return 1
        dir="$(dirname -- "$dir")"
    done
}

is_in_git_repo() {
    local dir="$1"
    if has_git_marker "$dir"; then
        return 0
    fi
    if command -v git >/dev/null 2>&1; then
        local probe="$dir"
        while [ ! -e "$probe" ] && [ "$probe" != "/" ]; do
            probe="$(dirname -- "$probe")"
        done
        if [ -e "$probe" ] && git -C "$probe" rev-parse --show-toplevel >/dev/null 2>&1; then
            return 0
        fi
    fi
    return 1
}

REPO_TOP="$(git -C "$REPO_ROOT" rev-parse --show-toplevel 2>/dev/null || printf '%s' "$REPO_ROOT")"
DEST_REAL="$(py_run realpath "$DEST")"

check_dest_guard() {
    local dest_real="$1"
    for root in "$REPO_ROOT" "$REPO_TOP"; do
        case "$dest_real" in
            "$root"|"$root"/*)
                die "refusing to write inside the repository: $dest_real (use a cache outside the repo)" ;;
        esac
    done
    if is_in_git_repo "$dest_real"; then
        die "refusing to write inside a git repository: $dest_real (use a cache outside the repo)"
    fi
    case "$dest_real" in
        */data|*/data/*|*/dist|*/dist/*|*/.crate|*/.crate/*|*/.git|*/.git/*)
            die "refusing to write into data/, dist/, .crate or .git: $dest_real" ;;
    esac
}

if [ -L "$DEST" ]; then
    die "--dest must not be a symlink: $DEST"
fi
if [ -e "$DEST" ] && [ ! -d "$DEST" ]; then
    die "--dest exists and is not a directory: $DEST"
fi
check_dest_guard "$DEST_REAL"

# ---------------------------------------------------------------------------
# License notices.
# ---------------------------------------------------------------------------
notice_hipparcos() {
    cat <<'EOF'
== Hipparcos-2 (CDS I/311, van Leeuwen 2007) ================================
Source: https://vizier.cfa.harvard.edu/ftp/cats/I/311/ (official VizieR mirror;
  canonical CDS path https://cdsarc.cds.unistra.fr/ftp/I/311/ returned 404 on
  2026-12-22). Pinned ReadMe and hip2.dat.gz sizes/SHA-256 are verified.
Terms:  The ReadMe contains no explicit open license text (license unclear;
  primitive data from ESA Hipparcos; van Leeuwen 2007, A&A 474, 653).
  FETCH-ONLY: keep these files outside the repository; do not commit, vendor,
  package or ship them in release archives. Use locally with
  `cargo xtask stars convert --hipparcos DEST/hipparcos2/hip2.dat`.
EOF
}

notice_gaia() {
    cat <<'EOF'
== Gaia subset (ESA/Gaia/DPAC) ==============================================
License: CC BY-NC 3.0 IGO (https://www.cosmos.esa.int/web/gaia-users/license);
  attribution: ESA/Gaia/DPAC. Non-commercial use is the user's responsibility;
  Octant does not relicense Gaia data.
Fair Use: only a local export (--gaia-file) or one explicit ADQL query with
  TOP N (--gaia-query) is accepted. Full gaia_source (~1.8 billion rows,
  hundreds of GB) is refused/never downloaded; no pagination is performed.
  FETCH-ONLY: keep these files outside the repository; do not commit, vendor,
  package or ship them in release archives.
EOF
}

if [ "$SELECT_HIPPARCOS" -eq 1 ]; then notice_hipparcos; fi
if [ "$SELECT_GAIA" -eq 1 ]; then notice_gaia; fi
if [ "$SELECT_HIPPARCOS" -eq 1 ] && [ "$SELECT_GAIA" -eq 1 ]; then
    echo "Note: Hipparcos and Gaia records use separate source_id spaces; no cross-matching is performed."
fi

# Validate local Gaia input/query up front (also in dry-run).
GAIA_LOCAL_EXT=""
GAIA_QUERY_URL=""
if [ "$SELECT_GAIA" -eq 1 ] && [ -n "$GAIA_FILE" ]; then
    if [ ! -e "$GAIA_FILE" ]; then
        die "local Gaia file does not exist: $GAIA_FILE"
    fi
    if [ -L "$GAIA_FILE" ]; then
        die "local Gaia file must not be a symlink: $GAIA_FILE"
    fi
    if [ ! -f "$GAIA_FILE" ]; then
        die "local Gaia file is not a regular file: $GAIA_FILE"
    fi
    local_size="$(stat -c %s -- "$GAIA_FILE" 2>/dev/null || wc -c < "$GAIA_FILE")"
    if [ "$local_size" -le 0 ]; then
        die "local Gaia file is empty: $GAIA_FILE"
    fi
    if [ "$local_size" -gt "$MAX_GAIA_BYTES" ]; then
        die "local Gaia file is $local_size bytes, exceeding limit $MAX_GAIA_BYTES"
    fi
    base="${GAIA_FILE##*/}"
    ext="${base##*.}"
    ext="${ext,,}"
    case "$ext" in
        csv|tsv|ecsv) ;;
        *) ext="csv" ;;
    esac
    GAIA_LOCAL_EXT="$ext"
fi
if [ "$SELECT_GAIA" -eq 1 ] && [ -n "$GAIA_QUERY" ]; then
    GAIA_QUERY_URL="$(py_run validate-query "$GAIA_QUERY" "$MAX_GAIA_QUERY_BYTES" "$MAX_GAIA_ROWS")"
fi

if [ "$DRY_RUN" -eq 1 ]; then
    echo "dry-run: destination: $DEST_REAL (no network, no files written)"
    if [ "$SELECT_HIPPARCOS" -eq 1 ]; then
        echo "dry-run: hipparcos2 GET $HIP_GZ_URL -> $DEST_REAL/hipparcos2/hip2.dat.gz ($HIP_GZ_BYTES bytes, sha256 $HIP_GZ_SHA)"
        echo "dry-run: hipparcos2 GET $HIP_README_URL -> $DEST_REAL/hipparcos2/ReadMe ($HIP_README_BYTES bytes, sha256 $HIP_README_SHA)"
        echo "dry-run: hipparcos2 gunzip -> $DEST_REAL/hipparcos2/hip2.dat ($HIP_RAW_BYTES bytes, sha256 $HIP_RAW_SHA; limit $MAX_HIP_DECOMP)"
    fi
    if [ "$SELECT_GAIA" -eq 1 ] && [ -n "$GAIA_FILE" ]; then
        echo "dry-run: gaia local-file copy $GAIA_FILE -> $DEST_REAL/gaia/gaia-subset.$GAIA_LOCAL_EXT (limit $MAX_GAIA_BYTES bytes; sha256 verified on copy)"
    fi
    if [ "$SELECT_GAIA" -eq 1 ] && [ -n "$GAIA_QUERY" ]; then
        echo "dry-run: gaia tap-query $TAP_URL (FORMAT=csv, max rows $MAX_GAIA_ROWS, max response $MAX_GAIA_BYTES bytes)"
        echo "dry-run: gaia query file: $GAIA_QUERY -> $DEST_REAL/gaia/gaia-subset.csv (one HTTPS GET, no pagination)"
    fi
    echo "dry-run: would write $DEST_REAL/SHA256SUMS, SHA256SUMS.stars and manifest.json"
    exit 0
fi

mkdir -p -- "$DEST_REAL"
DEST_REAL="$(py_run realpath "$DEST_REAL")"
if [ -L "$DEST_REAL" ]; then
    die "--dest resolved to a symlink: $DEST_REAL"
fi
check_dest_guard "$DEST_REAL"
REPO_TOP="$(git -C "$REPO_ROOT" rev-parse --show-toplevel 2>/dev/null || printf '%s' "$REPO_ROOT")"

# ---------------------------------------------------------------------------
# Helpers.
# ---------------------------------------------------------------------------
file_size() {
    stat -c %s -- "$1" 2>/dev/null || wc -c < "$1"
}

sha256_of() {
    sha256sum -- "$1" | awk '{print $1}'
}

verify_file() {
    local path="$1" expected_bytes="$2" expected_sha="$3"
    [ -f "$path" ] && [ ! -L "$path" ] || return 1
    [ "$(file_size "$path")" = "$expected_bytes" ] || return 1
    [ "$(sha256_of "$path")" = "$expected_sha" ] || return 1
}

prepare_subdir() {
    local name="$1"
    local dir="$DEST_REAL/$name"
    if [ -L "$dir" ]; then
        die "destination directory is a symlink: $dir"
    fi
    if [ -e "$dir" ] && [ ! -d "$dir" ]; then
        die "destination entry is not a directory: $dir"
    fi
    mkdir -p -- "$dir"
    local real
    real="$(py_run realpath "$dir")"
    case "$real" in
        "$DEST_REAL"/*) ;;
        *) die "destination subdirectory escapes cache: $real" ;;
    esac
    if [ -L "$real" ]; then
        die "destination subdirectory is a symlink: $real"
    fi
}

check_target_file() {
    local path="$1"
    if [ -L "$path" ]; then
        die "refusing to use symlinked destination file: $path"
    fi
    if [ -e "$path" ] && [ ! -f "$path" ]; then
        die "destination exists and is not a regular file: $path"
    fi
}

fetch_pinned() {
    local url="$1" dest="$2" expected_bytes="$3" expected_sha="$4"
    local part="$dest.part"
    local attempt=1 rc=0 resume=()
    local delay jitter

    check_target_file "$dest"
    if [ -L "$part" ]; then
        die "refusing to use symlinked partial file: $part"
    fi
    if [ "$FORCE" -eq 0 ] && verify_file "$dest" "$expected_bytes" "$expected_sha"; then
        echo "   cached $dest ($expected_bytes bytes, sha256 $expected_sha)"
        return 0
    fi
    if [ -f "$part" ]; then
        local partial_size
        partial_size="$(file_size "$part")"
        if [ "$partial_size" -eq "$expected_bytes" ] && verify_file "$part" "$expected_bytes" "$expected_sha"; then
            py_run commit "$part" "$dest" || return 1
            echo "   ok (completed partial, $expected_bytes bytes, sha256 $expected_sha)"
            return 0
        elif [ "$partial_size" -gt "$expected_bytes" ]; then
            echo "   discard oversized partial ($partial_size > $expected_bytes)" >&2
            rm -f -- "$part"
        fi
    fi

    while [ "$attempt" -le "$ATTEMPTS" ]; do
        resume=()
        if [ -f "$part" ]; then
            local partial_size
            partial_size="$(file_size "$part")"
            if [ "$partial_size" -gt 0 ] && [ "$partial_size" -lt "$expected_bytes" ]; then
                resume=(-C -)
            fi
        fi
        if [ -L "$part" ]; then
            die "refusing to use symlinked partial file: $part"
        fi
        echo "   fetch $url ($expected_bytes bytes)"
        rc=0
        curl -fSs \
            --proto '=https' --proto-redir '=https' --max-redirs 0 \
            --tlsv1.2 --connect-timeout 30 --max-time "$MAX_TIME" \
            --max-filesize "$expected_bytes" \
            -A "$USER_AGENT" \
            "${resume[@]}" -o "$part" "$url" || rc=$?
        if [ "$rc" -eq 0 ]; then
            if verify_file "$part" "$expected_bytes" "$expected_sha"; then
                py_run commit "$part" "$dest" || return 1
                echo "   ok ($expected_bytes bytes, sha256 $expected_sha)"
                return 0
            fi
            echo "   FAIL: downloaded file failed pinned size/SHA-256 check; removing partial" >&2
            rm -f -- "$part"
            return 1
        fi
        if [ "$rc" -eq 33 ] && [ "${#resume[@]}" -gt 0 ]; then
            rm -f -- "$part"
            if [ "$attempt" -ge "$ATTEMPTS" ]; then
                echo "   FAIL: range resume was rejected (curl exit 33)" >&2
                return 1
            fi
            sleep 1
            attempt=$((attempt + 1))
            continue
        fi
        if [ "$attempt" -lt "$ATTEMPTS" ]; then
            delay=$((BACKOFF_BASE * (1 << (attempt - 1))))
            jitter=$((RANDOM % 3))
            delay=$((delay + jitter))
            if [ "$delay" -gt 300 ]; then delay=300; fi
            echo "   retry $attempt/$ATTEMPTS after curl exit $rc; waiting ${delay}s" >&2
            sleep "$delay"
            attempt=$((attempt + 1))
            continue
        fi
        echo "   FAIL: download failed (curl exit $rc); partial kept for resume at $part" >&2
        return 1
    done
    return 1
}

SOURCE_ROWS=""
append_source_row() {
    local IFS=$'\t'
    SOURCE_ROWS="${SOURCE_ROWS}$*"$'\n'
}

# ---------------------------------------------------------------------------
# Sources.
# ---------------------------------------------------------------------------
fetch_hipparcos() {
    echo "source hipparcos2 -> $DEST_REAL"
    prepare_subdir "hipparcos2"
    local dir="$DEST_REAL/hipparcos2"
    local gz="$dir/hip2.dat.gz"
    local readme="$dir/ReadMe"
    local raw="$dir/hip2.dat"
    fetch_pinned "$HIP_GZ_URL" "$gz" "$HIP_GZ_BYTES" "$HIP_GZ_SHA" || return 1
    fetch_pinned "$HIP_README_URL" "$readme" "$HIP_README_BYTES" "$HIP_README_SHA" || return 1
    check_target_file "$raw"
    if [ "$FORCE" -eq 0 ] && verify_file "$raw" "$HIP_RAW_BYTES" "$HIP_RAW_SHA"; then
        echo "   cached $raw ($HIP_RAW_BYTES bytes, sha256 $HIP_RAW_SHA)"
    else
        py_run decompress-hip "$gz" "$raw" "$HIP_RAW_BYTES" "$HIP_RAW_SHA" "$MAX_HIP_DECOMP" || return 1
    fi
    verify_file "$raw" "$HIP_RAW_BYTES" "$HIP_RAW_SHA" \
        || die "decompressed hip2.dat failed pinned size/SHA-256 verification"
    append_source_row "hipparcos2" "$HIP_GZ_URL" "hipparcos2/hip2.dat" "$HIP_RAW_BYTES" "$HIP_RAW_SHA" \
        "hipparcos2/hip2.dat.gz" "$HIP_GZ_BYTES" "$HIP_GZ_SHA" \
        "hipparcos2/ReadMe" "$HIP_README_BYTES" "$HIP_README_SHA" "$FETCHED_AT"
}

fetch_gaia_local() {
    echo "source gaia (local-file) -> $DEST_REAL"
    prepare_subdir "gaia"
    local rel="gaia/gaia-subset.$GAIA_LOCAL_EXT"
    local dst="$DEST_REAL/$rel"
    check_target_file "$dst"
    local src_real dst_real
    src_real="$(py_run realpath "$GAIA_FILE")"
    dst_real="$(py_run realpath "$dst")"
    if [ "$src_real" = "$dst_real" ]; then
        die "local Gaia source is the cache destination itself: $GAIA_FILE (copy from another path)"
    fi
    local out
    out="$(py_run copy-local "$GAIA_FILE" "$dst" "$MAX_GAIA_BYTES" "$GAIA_LOCAL_EXT")" || return 1
    local sha bytes
    read -r sha bytes <<< "$out"
    if [ -z "$sha" ] || [ -z "$bytes" ]; then
        die "internal error: copy-local returned '$out'"
    fi
    verify_file "$dst" "$bytes" "$sha" || die "copied Gaia subset failed verification"
    echo "   ok $dst ($bytes bytes, sha256 $sha)"
    append_source_row "gaia-local" "$rel" "$bytes" "$sha"
}

fetch_gaia_query() {
    echo "source gaia (tap-query) -> $DEST_REAL"
    prepare_subdir "gaia"
    local rel="gaia/gaia-subset.csv"
    local dst="$DEST_REAL/$rel"
    local part="$dst.part"
    check_target_file "$dst"
    if [ -L "$part" ]; then
        die "refusing to use symlinked partial file: $part"
    fi
    if [ "$FORCE" -eq 0 ]; then
        local cached=""
        cached="$(py_run cached-gaia-tap "$DEST_REAL" "$GAIA_QUERY" "$MAX_GAIA_QUERY_BYTES")" || true
        if [ -n "$cached" ]; then
            local sha bytes
            read -r sha bytes <<< "$cached"
            if verify_file "$dst" "$bytes" "$sha"; then
                echo "   cached $dst ($bytes bytes, sha256 $sha; query unchanged)"
                append_source_row "gaia-tap" "$rel" "$bytes" "$sha" "$TAP_URL" "$GAIA_QUERY" "$MAX_GAIA_ROWS"
                return 0
            fi
        fi
    fi

    local attempt=1 rc=0
    local delay jitter
    while [ "$attempt" -le "$ATTEMPTS" ]; do
        if [ -L "$part" ]; then
            die "refusing to use symlinked partial file: $part"
        fi
        rm -f -- "$part"
        echo "   fetch Gaia TAP sync (FORMAT=csv, max rows $MAX_GAIA_ROWS, max $MAX_GAIA_BYTES bytes)"
        local content_type=""
        rc=0
        content_type="$(curl -fSs \
            --proto '=https' --proto-redir '=https' --max-redirs 0 \
            --tlsv1.2 --connect-timeout 30 --max-time "$MAX_TIME" \
            --max-filesize "$MAX_GAIA_BYTES" \
            -A "$USER_AGENT" \
            -o "$part" -w '%{content_type}' "$GAIA_QUERY_URL")" || rc=$?
        if [ "$rc" -eq 0 ]; then
            local lower_type="${content_type,,}"
            case "$lower_type" in
                *html*|*xml*|*votable*)
                    rm -f -- "$part"
                    echo "   FAIL: unexpected Gaia response content-type '$content_type'" >&2
                    return 1 ;;
            esac
            local out
            if ! out="$(py_run validate-gaia-csv "$part" "$MAX_GAIA_BYTES")"; then
                rm -f -- "$part"
                return 1
            fi
            local sha bytes
            read -r sha bytes <<< "$out"
            if [ -z "$sha" ] || [ -z "$bytes" ]; then
                rm -f -- "$part"
                die "internal error: validate-gaia-csv returned '$out'"
            fi
            verify_file "$part" "$bytes" "$sha" || {
                rm -f -- "$part"
                die "Gaia response failed verification"
            }
            py_run commit "$part" "$dst" || return 1
            echo "   ok $dst ($bytes bytes, sha256 $sha)"
            append_source_row "gaia-tap" "$rel" "$bytes" "$sha" "$TAP_URL" "$GAIA_QUERY" "$MAX_GAIA_ROWS"
            return 0
        fi
        rm -f -- "$part"
        if [ "$attempt" -lt "$ATTEMPTS" ]; then
            delay=$((BACKOFF_BASE * (1 << (attempt - 1))))
            jitter=$((RANDOM % 3))
            delay=$((delay + jitter))
            if [ "$delay" -gt 300 ]; then delay=300; fi
            echo "   retry $attempt/$ATTEMPTS after curl exit $rc; waiting ${delay}s" >&2
            sleep "$delay"
            attempt=$((attempt + 1))
            continue
        fi
        echo "   FAIL: Gaia TAP request failed (curl exit $rc)" >&2
        return 1
    done
    return 1
}

if [ "$SELECT_HIPPARCOS" -eq 1 ]; then
    fetch_hipparcos || die "failed to fetch Hipparcos-2"
fi
if [ "$SELECT_GAIA" -eq 1 ]; then
    if [ -n "$GAIA_FILE" ]; then
        fetch_gaia_local || die "failed to register local Gaia file"
    else
        fetch_gaia_query || die "failed to fetch Gaia TAP subset"
    fi
fi

py_run manifest "$DEST_REAL" "$FETCHED_AT" "$FORCE" "$SOURCE_ROWS" "selected" "$USER_AGENT" \
    || die "failed to write manifest"
