#!/usr/bin/env bash
#
# Fetch MPCORB.DAT.gz and/or JPL SBDB records for the Octant small-body
# catalog (fetch-only; never commit the cache or the generated container).
#
# Sources and licensing:
#   * MPCORB.DAT: Minor Planet Center, https://minorplanetcenter.net/iau/MPCORB/
#   * SBDB:       NASA/JPL Small-Body Database, https://ssd.jpl.nasa.gov/sbdb.cgi
# Both sources are external and governed by their own terms of use; the script
# requires --accept-license before any network request and writes only to a
# cache directory outside the repository.
#
# Fair Use and safety:
#   * strictly sequential HTTPS requests with TLS verification;
#   * MPCORB is one GET (gzip, bounded decompression); SBDB per-object queries
#     are one GET per object with configurable retry/backoff and Retry-After;
#   * bounded response sizes and decompressed size, strict JSON validation,
#     atomic writes via .part + fsync + rename, no execution of data;
#   * repeated runs reuse a verified cache unless --force is given.
#
# Usage:
#   scripts/fetch-small-body-catalog.sh --mpcorb --accept-license \
#       [--dest DIR] [--force] [--no-build] [--dry-run]
#   scripts/fetch-small-body-catalog.sh --sbdb --sbdb-object Chiron \
#       --accept-license [--dest DIR]
#   scripts/fetch-small-body-catalog.sh --all --sbdb-object 2060 \
#       --sbdb-object 95P --accept-license [--dest DIR]
#   scripts/fetch-small-body-catalog.sh --sbdb --sbdb-file local-sbdb.json \
#       [--dest DIR]
#
# Options:
#   --mpcorb              download MPCORB.DAT.gz and decompress to MPCORB.DAT
#   --sbdb                fetch SBDB records (see --sbdb-object/--sbdb-file)
#   --all                 both --mpcorb and --sbdb
#   --sbdb-object SSTR    SBDB object to query (repeatable; default: 2060)
#   --sbdb-objects LIST   comma/space separated SBDB object list
#   --sbdb-file FILE      local pre-downloaded SBDB JSON/CSV export (no network
#                         for SBDB); copied to DEST/sbdb.json
#   --dest DIR            cache directory (default: $OCTANT_SMALL_BODY_CATALOG_CACHE
#                         or ~/.cache/octant-small-bodies)
#   --force               ignore a valid cache and re-download
#   --accept-license      confirm MPC/SBDB terms of use before downloading
#   --no-build            only fetch/update cache and manifest.json
#   --dry-run             print planned requests/paths without network/writes
#   -h, --help            print this help
#
# Env:
#   OCTANT_SMALL_BODY_CATALOG_CACHE     default cache directory
#   OCTANT_FETCH_MAX_TIME               curl --max-time per request (3600)
#   OCTANT_CATALOG_ATTEMPTS             attempts per request (3)
#   OCTANT_CATALOG_BACKOFF              initial retry backoff seconds (2)
#   OCTANT_CATALOG_PAUSE                pause between requests seconds (2)
#   OCTANT_CATALOG_MAX_MPCORB_GZ_BYTES  compressed MPCORB limit (536870912)
#   OCTANT_CATALOG_MAX_MPCORB_BYTES     decompressed MPCORB limit (2147483648)
#   OCTANT_CATALOG_MAX_SBDB_BYTES       SBDB response/file limit (268435456)
#   OCTANT_FETCH_CONTACT                optional contact appended to User-Agent
#   SOURCE_DATE_EPOCH                   fixes manifest fetched_at for repro
#
# Cache layout:
#   DEST/mpcorb/MPCORB.DAT.gz(.meta.json)
#   DEST/mpcorb/MPCORB.DAT
#   DEST/sbdb/<NNN>-<object>.json
#   DEST/sbdb.json                     array of SBDB responses for xtask build
#   DEST/provenance/*.json             per-source metadata
#   DEST/manifest.json                 merged provenance manifest
#   DEST/small-bodies.octant           built by `cargo xtask catalog build`
#                                      unless --no-build
#
# Input formats accepted by `xtask catalog build --sbdb FILE`:
#   SBDB API JSON (object+orbit), array/wrapper of responses, sbdb_query.api
#   {fields,data}, flat JSON objects, or CSV with a header row.
#
set -euo pipefail

SCRIPT_VERSION="1.2.0"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd -P)"

MPCORB_URL="https://minorplanetcenter.net/iau/MPCORB/MPCORB.DAT.gz"
SBDB_API_URL="https://ssd-api.jpl.nasa.gov/sbdb.api"

DEST="${OCTANT_SMALL_BODY_CATALOG_CACHE:-}"
if [ -z "$DEST" ]; then
    if [ -n "${HOME:-}" ]; then
        DEST="$HOME/.cache/octant-small-bodies"
    else
        DEST="/tmp/octant-small-bodies"
    fi
fi

MAX_TIME="${OCTANT_FETCH_MAX_TIME:-3600}"
ATTEMPTS="${OCTANT_CATALOG_ATTEMPTS:-3}"
BACKOFF_BASE="${OCTANT_CATALOG_BACKOFF:-2}"
PAUSE_SECONDS="${OCTANT_CATALOG_PAUSE:-2}"
MAX_MPCORB_GZ_BYTES="${OCTANT_CATALOG_MAX_MPCORB_GZ_BYTES:-536870912}"
MAX_MPCORB_BYTES="${OCTANT_CATALOG_MAX_MPCORB_BYTES:-2147483648}"
MAX_SBDB_BYTES="${OCTANT_CATALOG_MAX_SBDB_BYTES:-268435456}"

FETCH_MPCORB=0
FETCH_SBDB=0
FORCE=0
ACCEPT_LICENSE=0
NO_BUILD=0
DRY_RUN=0
SBDB_FILE=""
SBDB_OBJECTS=()

usage() {
    sed -n '2,76p' "$0" | sed 's/^# \{0,1\}//'
}

die() {
    echo "error: $*" >&2
    exit 2
}

add_sbdb_object() {
    local value="$1"
    [ -n "$value" ] || die "--sbdb-object requires a non-empty object"
    if ! [[ "$value" =~ ^[A-Za-z0-9_.+/-]{1,64}$ ]]; then
        die "invalid SBDB object '$value' (allowed: letters, digits, _ . + / -)"
    fi
    SBDB_OBJECTS+=("$value")
}

while [ $# -gt 0 ]; do
    case "$1" in
        --mpcorb) FETCH_MPCORB=1; shift ;;
        --sbdb) FETCH_SBDB=1; shift ;;
        --all) FETCH_MPCORB=1; FETCH_SBDB=1; shift ;;
        --sbdb-object|--sbdb-command)
            [ $# -ge 2 ] || die "$1 requires an object"
            add_sbdb_object "$2"; shift 2 ;;
        --sbdb-objects)
            [ $# -ge 2 ] || die "--sbdb-objects requires a list"
            IFS=',' read -ra _parts <<< "$2"
            for _part in "${_parts[@]}"; do
                _trimmed="$(echo "$_part" | tr -d '[:space:]')"
                [ -n "$_trimmed" ] && add_sbdb_object "$_trimmed"
            done
            shift 2 ;;
        --sbdb-file)
            [ $# -ge 2 ] || die "--sbdb-file requires a path"
            SBDB_FILE="$2"; shift 2 ;;
        --dest)
            [ $# -ge 2 ] || die "--dest requires a directory"
            DEST="$2"; shift 2 ;;
        --force|--overwrite) FORCE=1; shift ;;
        --accept-license) ACCEPT_LICENSE=1; shift ;;
        --no-build) NO_BUILD=1; shift ;;
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *)
            echo "error: unknown argument '$1'" >&2
            usage >&2
            exit 2 ;;
    esac
done

if [ "$FETCH_MPCORB" -eq 0 ] && [ "$FETCH_SBDB" -eq 0 ]; then
    die "select at least one source: --mpcorb, --sbdb or --all"
fi
if [ "$FETCH_SBDB" -eq 0 ] && { [ -n "$SBDB_FILE" ] || [ "${#SBDB_OBJECTS[@]}" -gt 0 ]; }; then
    die "--sbdb-object/--sbdb-objects/--sbdb-file require --sbdb or --all"
fi
if [ -n "$SBDB_FILE" ] && [ "${#SBDB_OBJECTS[@]}" -gt 0 ]; then
    die "--sbdb-file cannot be combined with --sbdb-object/--sbdb-objects"
fi
if [ "$FETCH_SBDB" -eq 1 ] && [ -z "$SBDB_FILE" ] && [ "${#SBDB_OBJECTS[@]}" -eq 0 ]; then
    SBDB_OBJECTS=("2060")
fi

for value in "$MAX_TIME" "$ATTEMPTS" "$BACKOFF_BASE" "$PAUSE_SECONDS" \
             "$MAX_MPCORB_GZ_BYTES" "$MAX_MPCORB_BYTES" "$MAX_SBDB_BYTES"; do
    [[ "$value" =~ ^[0-9]+$ ]] || die "expected a non-negative integer, got '$value'"
done
[ "$ATTEMPTS" -ge 1 ] || die "OCTANT_CATALOG_ATTEMPTS must be >= 1"
[ "$MAX_MPCORB_GZ_BYTES" -ge 1024 ] || die "MPCORB gzip size limit is too small"
[ "$MAX_MPCORB_BYTES" -ge 1024 ] || die "MPCORB size limit is too small"
[ "$MAX_SBDB_BYTES" -ge 1024 ] || die "SBDB size limit is too small"

NEEDS_NETWORK=0
if [ "$FETCH_MPCORB" -eq 1 ]; then NEEDS_NETWORK=1; fi
if [ "$FETCH_SBDB" -eq 1 ] && [ -z "$SBDB_FILE" ]; then NEEDS_NETWORK=1; fi
if [ "$NEEDS_NETWORK" -eq 1 ] && [ "$ACCEPT_LICENSE" -eq 0 ] && [ "$DRY_RUN" -eq 0 ]; then
    echo "error: downloading MPCORB/SBDB requires --accept-license" >&2
    echo "       MPCORB: Minor Planet Center terms of use; SBDB: NASA/JPL terms." >&2
    echo "       Data is fetch-only: do not commit the cache or generated container." >&2
    exit 2
fi

for tool in python3; do
    command -v "$tool" >/dev/null 2>&1 || die "$tool is required"
done
if [ "$DRY_RUN" -eq 0 ]; then
    for tool in curl sha256sum awk mv mkdir sync stat; do
        command -v "$tool" >/dev/null 2>&1 || die "$tool is required"
    done
fi

LAST_REQUEST_SECONDS=""
USER_AGENT="octant/$SCRIPT_VERSION (fetch-small-body-catalog; +https://github.com/ivlev-dev/Octant"
if [ -n "${OCTANT_FETCH_CONTACT:-}" ]; then
    USER_AGENT="$USER_AGENT; contact: $OCTANT_FETCH_CONTACT"
fi
USER_AGENT="$USER_AGENT)"

# ---------------------------------------------------------------------------
# Embedded Python helper (standard library only).
#   realpath        canonical path without requiring realpath(1)
#   quote           URL-encode one SBDB object
#   meta-write      atomically write a provenance metadata JSON file
#   manifest        merge provenance metadata into DEST/manifest.json
#   gunzip-bounded  bounded gzip decompression with .part + fsync + rename
#   validate-json   strict bounded JSON validation (SBDB response/file)
#   validate-sbdb   validate a local SBDB JSON/CSV export
#   combine-json    combine raw SBDB responses into a JSON array file
#   copy-atomic     atomically copy a local file into the cache
#   verify-meta     check a cached file (and optional decompressed file) vs meta
# ---------------------------------------------------------------------------
py_run() {
    python3 - "$@" <<'PY'
import datetime
import gzip
import hashlib
import json
import os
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
            chunk = handle.read(1024 * 1024)
            if not chunk:
                break
            total += len(chunk)
            if limit is not None and total > limit:
                fail(f"file '{path}' exceeds limit {limit} bytes")
            digest.update(chunk)
    return digest.hexdigest(), total


def atomic_write_bytes(path, payload, mode=0o644):
    parent = os.path.dirname(os.path.abspath(path))
    os.makedirs(parent, exist_ok=True)
    fd, temp = tempfile.mkstemp(prefix=".part-", dir=parent)
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(payload)
            handle.flush()
            os.fsync(handle.fileno())
        os.chmod(temp, mode)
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


def load_json_strict(raw, what):
    def no_duplicates(pairs):
        out = {}
        for key, value in pairs:
            if key in out:
                fail(f"{what}: duplicate JSON key '{key}'")
            out[key] = value
        return out

    def reject_constant(token):
        fail(f"{what}: non-finite JSON constant {token}")

    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        fail(f"{what}: not valid UTF-8")
    try:
        return json.loads(
            text,
            object_pairs_hook=no_duplicates,
            parse_constant=reject_constant,
        )
    except UserError:
        raise
    except (json.JSONDecodeError, ValueError) as exc:
        fail(f"{what}: invalid JSON: {exc}")


def read_limited(path, limit, what):
    try:
        st = os.lstat(path)
    except OSError as exc:
        fail(f"cannot stat {what} '{path}': {exc}")
    if os.path.islink(path) or not os.path.isfile(path):
        fail(f"{what} '{path}' is not a regular file")
    if st.st_size > limit:
        fail(f"{what} '{path}' is {st.st_size} bytes, exceeds limit {limit}")
    with open(path, "rb") as handle:
        data = handle.read(limit + 1)
    if len(data) > limit:
        fail(f"{what} '{path}' exceeds limit {limit}")
    return data


def mode_realpath(args):
    if len(args) != 1:
        fail("realpath expects one argument")
    print(os.path.realpath(args[0]))


def mode_quote(args):
    if len(args) != 1:
        fail("quote expects one argument")
    print(urllib.parse.quote(args[0], safe=""))


def mode_meta_write(args):
    if len(args) < 10:
        fail("meta-write expects metadata arguments")
    path, kind, url, rel_file, size, sha, etag, last_modified, content_type, fetched_at = args[:10]
    extra_raw = args[10] if len(args) > 10 else "{}"
    try:
        extra = json.loads(extra_raw)
    except ValueError:
        fail("meta-write: invalid extra JSON")
    meta = {
        "kind": kind,
        "url": url or None,
        "file": rel_file,
        "bytes": int(size),
        "sha256": sha,
        "etag": etag or None,
        "last_modified": last_modified or None,
        "content_type": content_type or None,
        "fetched_at": fetched_at,
    }
    if extra:
        meta.update(extra)
    payload = (json.dumps(meta, indent=2, sort_keys=True, ensure_ascii=False) + "\n").encode("utf-8")
    atomic_write_bytes(path, payload)


def mode_manifest(args):
    if len(args) < 2:
        fail("manifest expects DEST and FETCHED_AT")
    dest, fetched_at = args[0], args[1]
    prov_dir = os.path.join(dest, "provenance")
    entries = []
    if os.path.isdir(prov_dir):
        for name in sorted(os.listdir(prov_dir)):
            if not name.endswith(".json"):
                continue
            path = os.path.join(prov_dir, name)
            with open(path, "rb") as handle:
                raw = handle.read(4 * 1024 * 1024)
            meta = load_json_strict(raw, f"provenance {name}")
            if not isinstance(meta, dict):
                fail(f"provenance {name} is not an object")
            entries.append((name, meta))
    mpcorb = None
    sbdb = None
    responses = []
    for name, meta in entries:
        kind = meta.pop("kind", None)
        if kind == "mpcorb":
            mpcorb = meta
        elif kind == "sbdb":
            sbdb = meta
        elif kind == "sbdb-response":
            responses.append((name, meta))
        else:
            fail(f"unknown provenance kind in {name}")
    if sbdb is not None and responses:
        sbdb["responses"] = [meta for _, meta in sorted(responses, key=lambda item: item[0])]
    sources = {}
    if mpcorb is not None:
        sources["mpcorb"] = mpcorb
    if sbdb is not None:
        sources["sbdb"] = sbdb
    if not sources:
        fail("no provenance sources found")
    if mpcorb is not None and sbdb is not None:
        source_name = "MPCORB (Minor Planet Center) + JPL SBDB"
    elif mpcorb is not None:
        source_name = "MPCORB (Minor Planet Center)"
    else:
        source_name = "JPL SBDB"
    manifest = {
        "schema": 1,
        "generator": "scripts/fetch-small-body-catalog.sh",
        "source": source_name,
        "license": "Fetch-only external data: MPCORB (Minor Planet Center) and/or JPL SBDB (NASA/JPL); governed by their respective terms of use; do not commit or redistribute the cache/container.",
        "fetched_at": fetched_at,
        "sources": sources,
    }
    payload = (json.dumps(manifest, indent=2, sort_keys=True, ensure_ascii=False) + "\n").encode("utf-8")
    atomic_write_bytes(os.path.join(dest, "manifest.json"), payload)


def mode_gunzip_bounded(args):
    if len(args) != 3:
        fail("gunzip-bounded expects INPUT OUTPUT MAX")
    src, dst, max_size = args[0], args[1], int(args[2])
    part = dst + ".part"
    digest = hashlib.sha256()
    total = 0
    try:
        with open(src, "rb") as raw_in:
            magic = raw_in.read(2)
            if magic != b"\x1f\x8b":
                fail("input is not a gzip stream")
            raw_in.seek(0)
            with gzip.GzipFile(fileobj=raw_in, mode="rb") as stream:
                with open(part, "wb") as handle:
                    while True:
                        chunk = stream.read(1024 * 1024)
                        if not chunk:
                            break
                        total += len(chunk)
                        if total > max_size:
                            fail(f"decompressed size exceeds limit {max_size} bytes")
                        digest.update(chunk)
                        handle.write(chunk)
                    handle.flush()
                    os.fsync(handle.fileno())
        if total == 0:
            fail("decompressed MPCORB is empty")
        os.replace(part, dst)
    except BaseException:
        try:
            os.unlink(part)
        except OSError:
            pass
        raise
    print(f"{digest.hexdigest()} {total}")


def validate_sbdb_response_value(value, what):
    if not isinstance(value, dict):
        fail(f"{what}: SBDB response must be a JSON object")
    for bad in ("error", "error_message", "message"):
        if bad in value and isinstance(value[bad], str) and value[bad].strip():
            fail(f"{what}: SBDB error: {value[bad]}")
    if "object" in value:
        obj = value["object"]
        if not isinstance(obj, dict):
            fail(f"{what}: 'object' must be an object")
        if not any(key in obj for key in ("spkid", "des", "pdes", "fullname", "shortname", "name")):
            fail(f"{what}: SBDB object lacks identity fields")
        if "orbit" in value and not isinstance(value["orbit"], dict):
            fail(f"{what}: 'orbit' must be an object")
        return
    if "fields" in value and "data" in value:
        if not isinstance(value["fields"], list) or not isinstance(value["data"], list):
            fail(f"{what}: sbdb_query fields/data must be arrays")
        return
    if any(key in value for key in ("spkid", "des", "pdes", "full_name", "fullname", "shortname", "name")):
        return
    if "responses" in value and isinstance(value["responses"], list):
        for index, item in enumerate(value["responses"]):
            validate_sbdb_response_value(item, f"{what} response {index}")
        return
    if "data" in value and isinstance(value["data"], list):
        for index, item in enumerate(value["data"]):
            validate_sbdb_response_value(item, f"{what} item {index}")
        return
    fail(f"{what}: unrecognized SBDB JSON structure")


def mode_validate_json(args):
    if len(args) != 2:
        fail("validate-json expects PATH MAX_BYTES")
    path, limit = args[0], int(args[1])
    raw = read_limited(path, limit, "SBDB response")
    value = load_json_strict(raw, "SBDB response")
    validate_sbdb_response_value(value, "SBDB response")


def mode_validate_sbdb(args):
    if len(args) != 2:
        fail("validate-sbdb expects PATH MAX_BYTES")
    path, limit = args[0], int(args[1])
    raw = read_limited(path, limit, "SBDB file")
    stripped = raw.lstrip()
    if stripped.startswith(b"{") or stripped.startswith(b"["):
        value = load_json_strict(raw, "SBDB file")
        if isinstance(value, list):
            if not value:
                fail("SBDB file: empty JSON array")
            for index, item in enumerate(value):
                validate_sbdb_response_value(item, f"SBDB file item {index}")
        else:
            validate_sbdb_response_value(value, "SBDB file")
        return
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        fail("SBDB CSV is not valid UTF-8")
    lines = [line for line in text.splitlines() if line.strip()]
    if len(lines) < 2:
        fail("SBDB CSV needs a header and at least one row")
    header = [cell.strip().lower().lstrip("\ufeff") for cell in lines[0].split(",")]
    if not any(name in header for name in ("spkid", "spk_id", "des", "pdes", "full_name", "fullname", "name", "shortname")):
        fail("SBDB CSV header lacks identity columns (spkid/des/full_name/name)")
    for number, line in enumerate(lines[1:], start=2):
        if len(line) > 65536:
            fail(f"SBDB CSV line {number} exceeds row limit")


def mode_combine_json(args):
    if len(args) < 2:
        fail("combine-json expects OUTPUT FILE...")
    out = args[0]
    files = args[1:]
    values = []
    for path in files:
        raw = read_limited(path, 268435456, f"SBDB response '{path}'")
        value = load_json_strict(raw, f"SBDB response '{path}'")
        validate_sbdb_response_value(value, f"SBDB response '{path}'")
        values.append(value)
    if not values:
        fail("combine-json: no responses")
    payload = (json.dumps(values, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n").encode("utf-8")
    atomic_write_bytes(out, payload)


def mode_copy_atomic(args):
    if len(args) != 3:
        fail("copy-atomic expects SRC DST MAX_BYTES")
    src, dst, limit = args[0], args[1], int(args[2])
    raw = read_limited(src, limit, "SBDB file")
    atomic_write_bytes(dst, raw)
    digest = hashlib.sha256(raw).hexdigest()
    print(f"{digest} {len(raw)}")


def mode_verify_meta(args):
    if len(args) not in (2, 4):
        fail("verify-meta expects META FILE [DECOMPRESSED_META DECOMPRESSED_FILE]")
    meta_path, file_path = args[0], args[1]
    try:
        with open(meta_path, "rb") as handle:
            meta = json.loads(handle.read(4 * 1024 * 1024).decode("utf-8"))
    except Exception:
        sys.exit(1)
    if not os.path.isfile(file_path) or os.path.islink(file_path):
        sys.exit(1)
    digest, size = sha256_file(file_path)
    if size != meta.get("bytes") or digest != meta.get("sha256"):
        sys.exit(1)
    if len(args) == 4:
        meta2_path, file2 = args[2], args[3]
        try:
            with open(meta2_path, "rb") as handle:
                meta2 = json.loads(handle.read(4 * 1024 * 1024).decode("utf-8"))
        except Exception:
            sys.exit(1)
        if not os.path.isfile(file2) or os.path.islink(file2):
            sys.exit(1)
        digest2, size2 = sha256_file(file2)
        decomp = meta2.get("decompressed") or {}
        if size2 != decomp.get("bytes") or digest2 != decomp.get("sha256"):
            sys.exit(1)


MODES = {
    "realpath": mode_realpath,
    "quote": mode_quote,
    "meta-write": mode_meta_write,
    "manifest": mode_manifest,
    "gunzip-bounded": mode_gunzip_bounded,
    "validate-json": mode_validate_json,
    "validate-sbdb": mode_validate_sbdb,
    "combine-json": mode_combine_json,
    "copy-atomic": mode_copy_atomic,
    "verify-meta": mode_verify_meta,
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
    except (OSError, ValueError, KeyError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        sys.exit(2)


if __name__ == "__main__":
    main()
PY
}

# ---------------------------------------------------------------------------
# Destination and provenance helpers.
# ---------------------------------------------------------------------------

resolve_dest() {
    local candidate="$1" resolved
    resolved="$(py_run realpath "$candidate")"
    case "$resolved" in
        "$REPO_ROOT"|"$REPO_ROOT"/*)
            die "refusing to write inside the repository: $resolved (use a cache outside the repo)" ;;
    esac
    printf '%s\n' "$resolved"
}

file_size() {
    stat -c %s -- "$1"
}

sha256_of() {
    sha256sum -- "$1" | awk '{print $1}'
}

FETCHED_AT=""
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

DEST_REAL="$(resolve_dest "$DEST")"
if [ "$DRY_RUN" -eq 0 ]; then
    if [ -e "$DEST_REAL" ] && [ ! -d "$DEST_REAL" ]; then
        die "--dest exists and is not a directory: $DEST_REAL"
    fi
    if [ -L "$DEST_REAL" ]; then
        die "--dest must not be a symlink: $DEST_REAL"
    fi
    mkdir -p -- "$DEST_REAL"
    DEST_REAL="$(resolve_dest "$DEST_REAL")"
fi

header_value() {
    local headers="$1" name="$2"
    tr -d '\r' < "$headers" \
        | awk -F': ' -v n="$name" 'tolower($1)==tolower(n){value=$2} END{if (value != "") print value}'
}

# Fetch one HTTPS URL sequentially with bounded size, retries/backoff and
# Retry-After support. Writes the response body to OUT.part on success only
# (OUT is not replaced by this function; caller validates and renames).
fetch_url() {
    local url="$1" out="$2" max_bytes="$3" expected_type="$4"
    local headers="$out.headers.part" err_file="$out.err.part"
    local attempt=1 code="" rc=0 reason="" retryable=0 delay=0
    local actual_size ctype retry_after retry_epoch now_epoch elapsed jitter

    while [ "$attempt" -le "$ATTEMPTS" ]; do
        if [ -n "$LAST_REQUEST_SECONDS" ] && [ "$PAUSE_SECONDS" -gt 0 ]; then
            elapsed=$((SECONDS - LAST_REQUEST_SECONDS))
            if [ "$elapsed" -lt "$PAUSE_SECONDS" ]; then
                sleep "$((PAUSE_SECONDS - elapsed))"
            fi
        fi
        rm -f -- "$out.part" "$headers" "$err_file"
        code=""
        rc=0
        if code="$(curl -sS \
            --proto '=https' --proto-redir '=https' --max-redirs 0 \
            --tlsv1.2 \
            --connect-timeout 30 --max-time "$MAX_TIME" \
            --max-filesize "$max_bytes" \
            -A "$USER_AGENT" \
            -D "$headers" \
            -o "$out.part" \
            -w '%{http_code}' \
            --url "$url" 2>"$err_file")"; then
            rc=0
        else
            rc=$?
        fi
        LAST_REQUEST_SECONDS="$SECONDS"

        if [ "$rc" -eq 0 ] && [ "$code" = "200" ]; then
            if [ ! -f "$out.part" ]; then
                echo "   FAIL: curl returned HTTP 200 but wrote no body" >&2
                rm -f -- "$out.part" "$headers" "$err_file"
                return 1
            fi
            actual_size="$(file_size "$out.part")"
            if [ "$actual_size" -gt "$max_bytes" ]; then
                rm -f -- "$out.part" "$headers" "$err_file"
                echo "   FAIL: response is $actual_size bytes, limit is $max_bytes" >&2
                return 1
            fi
            ctype="$(header_value "$headers" "Content-Type" | tr '[:upper:]' '[:lower:]')"
            case "$expected_type" in
                gzip)
                    case "$ctype" in
                        application/x-gzip*|application/gzip*|application/octet-stream*) ;;
                        *)
                            rm -f -- "$out.part" "$headers" "$err_file"
                            echo "   FAIL: unexpected Content-Type '$ctype' (expected gzip)" >&2
                            return 1 ;;
                    esac ;;
                json)
                    case "$ctype" in
                        application/json*|application/*+json*) ;;
                        *)
                            rm -f -- "$out.part" "$headers" "$err_file"
                            echo "   FAIL: unexpected Content-Type '$ctype' (expected application/json)" >&2
                            return 1 ;;
                    esac ;;
            esac
            sync -- "$out.part" 2>/dev/null || true
            rm -f -- "$err_file"
            return 0
        fi

        if [ "$rc" -ne 0 ]; then
            if [ "$rc" -eq 63 ]; then
                reason="response exceeds --max-filesize limit (curl exit 63)"
                retryable=0
            else
                reason="curl exit $rc: $(tr '\n' ' ' < "$err_file" 2>/dev/null | cut -c1-300)"
                retryable=1
            fi
        else
            reason="HTTP $code"
            case "$code" in
                408|429|500|502|503|504) retryable=1 ;;
                *) retryable=0 ;;
            esac
        fi
        if [ "$retryable" -eq 1 ] && [ "$attempt" -lt "$ATTEMPTS" ]; then
            delay=$((BACKOFF_BASE * (1 << (attempt - 1))))
            retry_after=""
            if [ -f "$headers" ]; then
                retry_after="$(header_value "$headers" "Retry-After" | tr -d '[:space:]')"
            fi
            if [[ "$retry_after" =~ ^[0-9]+$ ]] && [ "$retry_after" -gt 0 ]; then
                delay="$retry_after"
            elif [ -n "$retry_after" ]; then
                retry_epoch="$(date -u -d "$retry_after" +%s 2>/dev/null || true)"
                if [[ "$retry_epoch" =~ ^[0-9]+$ ]]; then
                    now_epoch="$(date -u +%s)"
                    if [ "$retry_epoch" -gt "$now_epoch" ]; then
                        delay=$((retry_epoch - now_epoch))
                    fi
                fi
            fi
            jitter=$((RANDOM % 3))
            delay=$((delay + jitter))
            if [ "$delay" -gt 300 ]; then delay=300; fi
            if [ "$delay" -lt 0 ]; then delay=0; fi
            echo "   retry $attempt/$ATTEMPTS after $reason; waiting ${delay}s" >&2
            sleep "$delay"
            attempt=$((attempt + 1))
            continue
        fi
        rm -f -- "$out.part" "$headers" "$err_file"
        echo "   FAIL: $reason" >&2
        return 1
    done
    return 1
}

# ---------------------------------------------------------------------------
# MPCORB source.
# ---------------------------------------------------------------------------
MPCORB_DIR="$DEST_REAL/mpcorb"
MPCORB_GZ="$MPCORB_DIR/MPCORB.DAT.gz"
MPCORB_DAT="$MPCORB_DIR/MPCORB.DAT"
MPCORB_META="$MPCORB_DIR/MPCORB.DAT.gz.meta.json"
MPCORB_PROV="$DEST_REAL/provenance/mpcorb.json"

fetch_mpcorb() {
    local cached=0
    if [ "$FORCE" -eq 0 ] && [ -f "$MPCORB_GZ" ] && [ -f "$MPCORB_META" ]; then
        if py_run verify-meta "$MPCORB_META" "$MPCORB_GZ"; then
            # Decompressed file is verified through the meta's decompressed field.
            if [ -f "$MPCORB_DAT" ]; then
                local expected_size expected_sha actual_size actual_sha
                expected_size="$(python3 - "$MPCORB_META" <<'PY'
import json, sys
with open(sys.argv[1], "rb") as handle:
    meta = json.loads(handle.read(4 * 1024 * 1024).decode("utf-8"))
print((meta.get("decompressed") or {}).get("bytes", -1))
PY
)"
                expected_sha="$(python3 - "$MPCORB_META" <<'PY'
import json, sys
with open(sys.argv[1], "rb") as handle:
    meta = json.loads(handle.read(4 * 1024 * 1024).decode("utf-8"))
print((meta.get("decompressed") or {}).get("sha256", ""))
PY
)"
                actual_size="$(file_size "$MPCORB_DAT")"
                actual_sha="$(sha256_of "$MPCORB_DAT")"
                if [ "$actual_size" = "$expected_size" ] && [ "$actual_sha" = "$expected_sha" ]; then
                    cached=1
                fi
            fi
        fi
    fi
    if [ "$cached" -eq 1 ]; then
        echo "mpcorb: cached $MPCORB_DAT"
        if [ -f "$MPCORB_PROV" ] && [ "$DRY_RUN" -eq 0 ]; then return 0; fi
        if [ "$DRY_RUN" -eq 0 ]; then
            # Rebuild the manifest provenance entry from the verified meta.
            local ctype etag last_modified gz_sha gz_size dec_sha dec_size fetched
            ctype="$(python3 - "$MPCORB_META" <<'PY'
import json, sys
with open(sys.argv[1], "rb") as h: print(json.loads(h.read()).get("content_type") or "")
PY
)"
            etag="$(python3 - "$MPCORB_META" <<'PY'
import json, sys
with open(sys.argv[1], "rb") as h: print(json.loads(h.read()).get("etag") or "")
PY
)"
            last_modified="$(python3 - "$MPCORB_META" <<'PY'
import json, sys
with open(sys.argv[1], "rb") as h: print(json.loads(h.read()).get("last_modified") or "")
PY
)"
            fetched="$(python3 - "$MPCORB_META" <<'PY'
import json, sys
with open(sys.argv[1], "rb") as h: print(json.loads(h.read()).get("fetched_at") or "")
PY
)"
            gz_sha="$(sha256_of "$MPCORB_GZ")"
            gz_size="$(file_size "$MPCORB_GZ")"
            dec_sha="$(sha256_of "$MPCORB_DAT")"
            dec_size="$(file_size "$MPCORB_DAT")"
            py_run meta-write "$MPCORB_PROV" mpcorb "$MPCORB_URL" "mpcorb/MPCORB.DAT.gz" \
                "$gz_size" "$gz_sha" "$etag" "$last_modified" "$ctype" "$fetched" \
                "{\"decompressed\":{\"file\":\"mpcorb/MPCORB.DAT\",\"bytes\":$dec_size,\"sha256\":\"$dec_sha\"}}"
        fi
        return 0
    fi
    if [ "$DRY_RUN" -eq 1 ]; then
        echo "dry-run: GET $MPCORB_URL -> $MPCORB_GZ -> $MPCORB_DAT"
        return 0
    fi
    mkdir -p -- "$MPCORB_DIR" "$DEST_REAL/provenance"
    echo "mpcorb: GET $MPCORB_URL"
    fetch_url "$MPCORB_URL" "$MPCORB_GZ" "$MAX_MPCORB_GZ_BYTES" gzip || return 1
    # Validate gzip and decompress with a bounded stream.
    local dec_out dec_sha dec_size
    dec_out="$(py_run gunzip-bounded "$MPCORB_GZ.part" "$MPCORB_DAT" "$MAX_MPCORB_BYTES")" || {
        rm -f -- "$MPCORB_GZ.part" "$MPCORB_GZ.headers.part"
        return 1
    }
    dec_sha="$(echo "$dec_out" | awk '{print $1}')"
    dec_size="$(echo "$dec_out" | awk '{print $2}')"
    sync -- "$MPCORB_DAT" 2>/dev/null || true
    mv -f -- "$MPCORB_GZ.part" "$MPCORB_GZ"
    local headers="$MPCORB_GZ.headers.part"
    local etag last_modified ctype gz_sha gz_size
    etag="$(header_value "$headers" "ETag")"
    last_modified="$(header_value "$headers" "Last-Modified")"
    ctype="$(header_value "$headers" "Content-Type" | tr '[:upper:]' '[:lower:]')"
    rm -f -- "$headers" "$MPCORB_GZ.err.part"
    gz_sha="$(sha256_of "$MPCORB_GZ")"
    gz_size="$(file_size "$MPCORB_GZ")"
    py_run meta-write "$MPCORB_META" mpcorb "$MPCORB_URL" "mpcorb/MPCORB.DAT.gz" \
        "$gz_size" "$gz_sha" "$etag" "$last_modified" "$ctype" "$FETCHED_AT" \
        "{\"decompressed\":{\"file\":\"mpcorb/MPCORB.DAT\",\"bytes\":$dec_size,\"sha256\":\"$dec_sha\"}}"
    py_run meta-write "$MPCORB_PROV" mpcorb "$MPCORB_URL" "mpcorb/MPCORB.DAT.gz" \
        "$gz_size" "$gz_sha" "$etag" "$last_modified" "$ctype" "$FETCHED_AT" \
        "{\"decompressed\":{\"file\":\"mpcorb/MPCORB.DAT\",\"bytes\":$dec_size,\"sha256\":\"$dec_sha\"}}"
    echo "mpcorb: wrote $MPCORB_DAT ($dec_size bytes, sha256 $dec_sha)"
}

# ---------------------------------------------------------------------------
# SBDB source.
# ---------------------------------------------------------------------------
SBDB_DIR="$DEST_REAL/sbdb"
SBDB_COMBINED="$DEST_REAL/sbdb.json"
SBDB_PROV="$DEST_REAL/provenance/sbdb.json"

write_sbdb_combined_meta() {
    local sha size
    sha="$(sha256_of "$SBDB_COMBINED")"
    size="$(file_size "$SBDB_COMBINED")"
    py_run meta-write "$SBDB_PROV" sbdb "${SBDB_LAST_URL:-}" "sbdb.json" \
        "$size" "$sha" "" "" "application/json" "$FETCHED_AT" \
        "{\"format\":\"json-array\",\"entries\":${SBDB_RESPONSE_COUNT:-0}}"
}

fetch_sbdb_objects() {
    mkdir -p -- "$SBDB_DIR" "$DEST_REAL/provenance"
    local index=0
    local -a response_files=()
    local obj quoted url safe rel file meta prov had_network=0
    for obj in "${SBDB_OBJECTS[@]}"; do
        index=$((index + 1))
        printf -v index_text '%03d' "$index"
        quoted="$(py_run quote "$obj")"
        url="$SBDB_API_URL?sstr=$quoted&full-prec=true"
        safe="$(printf '%s' "$obj" | tr -c 'A-Za-z0-9_.-' '_')"
        rel="sbdb/sbdb-$index_text-$safe.json"
        file="$DEST_REAL/$rel"
        meta="$file.meta.json"
        prov="$DEST_REAL/provenance/sbdb-response-$index_text.json"
        response_files+=("$file")
        if [ "$FORCE" -eq 0 ] && [ -f "$meta" ] && py_run verify-meta "$meta" "$file" >/dev/null 2>&1; then
            echo "sbdb: cached $file"
            if [ "$DRY_RUN" -eq 0 ]; then
                local ctype etag last_modified sha size fetched
                sha="$(sha256_of "$file")"
                size="$(file_size "$file")"
                ctype="$(python3 - "$meta" <<'PY'
import json, sys
with open(sys.argv[1], "rb") as h: print(json.loads(h.read()).get("content_type") or "")
PY
)"
                etag="$(python3 - "$meta" <<'PY'
import json, sys
with open(sys.argv[1], "rb") as h: print(json.loads(h.read()).get("etag") or "")
PY
)"
                last_modified="$(python3 - "$meta" <<'PY'
import json, sys
with open(sys.argv[1], "rb") as h: print(json.loads(h.read()).get("last_modified") or "")
PY
)"
                fetched="$(python3 - "$meta" <<'PY'
import json, sys
with open(sys.argv[1], "rb") as h: print(json.loads(h.read()).get("fetched_at") or "")
PY
)"
                py_run meta-write "$prov" sbdb-response "$url" "$rel" "$size" "$sha" \
                    "$etag" "$last_modified" "$ctype" "$fetched" \
                    "{\"object\":\"$obj\"}"
                # keep the combined provenance entry's URL on the last request
                SBDB_LAST_URL="$url"
            fi
            continue
        fi
        if [ "$DRY_RUN" -eq 1 ]; then
            echo "dry-run: GET $url -> $file"
            continue
        fi
        had_network=1
        echo "sbdb: GET $url"
        fetch_url "$url" "$file" "$MAX_SBDB_BYTES" json || return 1
        py_run validate-json "$file.part" "$MAX_SBDB_BYTES" || {
            rm -f -- "$file.part" "$file.headers.part"
            return 1
        }
        sync -- "$file.part" 2>/dev/null || true
        mv -f -- "$file.part" "$file"
        local headers="$file.headers.part"
        local etag last_modified ctype sha size
        etag="$(header_value "$headers" "ETag")"
        last_modified="$(header_value "$headers" "Last-Modified")"
        ctype="$(header_value "$headers" "Content-Type" | tr '[:upper:]' '[:lower:]')"
        rm -f -- "$headers" "$file.err.part"
        sha="$(sha256_of "$file")"
        size="$(file_size "$file")"
        py_run meta-write "$meta" sbdb-response "$url" "$rel" "$size" "$sha" \
            "$etag" "$last_modified" "$ctype" "$FETCHED_AT" "{\"object\":\"$obj\"}"
        py_run meta-write "$prov" sbdb-response "$url" "$rel" "$size" "$sha" \
            "$etag" "$last_modified" "$ctype" "$FETCHED_AT" "{\"object\":\"$obj\"}"
        SBDB_LAST_URL="$url"
        echo "sbdb: wrote $file ($size bytes, sha256 $sha)"
    done
    if [ "$DRY_RUN" -eq 1 ]; then
        return 0
    fi
    py_run combine-json "$SBDB_COMBINED" "${response_files[@]}"
    SBDB_RESPONSE_COUNT="${#response_files[@]}"
    write_sbdb_combined_meta
    echo "sbdb: wrote $SBDB_COMBINED (${#response_files[@]} responses)"
}

fetch_sbdb_file() {
    if [ ! -e "$SBDB_FILE" ]; then
        die "--sbdb-file does not exist: $SBDB_FILE"
    fi
    if [ "$DRY_RUN" -eq 1 ]; then
        echo "dry-run: validate local SBDB file $SBDB_FILE -> $SBDB_COMBINED"
        return 0
    fi
    py_run validate-sbdb "$SBDB_FILE" "$MAX_SBDB_BYTES"
    mkdir -p -- "$DEST_REAL/provenance"
    local out sha size
    out="$(py_run copy-atomic "$SBDB_FILE" "$SBDB_COMBINED" "$MAX_SBDB_BYTES")"
    sha="$(echo "$out" | awk '{print $1}')"
    size="$(echo "$out" | awk '{print $2}')"
    py_run meta-write "$SBDB_PROV" sbdb "file://$(py_run realpath "$SBDB_FILE")" "sbdb.json" \
        "$size" "$sha" "" "" "" "$FETCHED_AT" "{\"source_file\":\"local\"}"
    echo "sbdb: copied $SBDB_FILE -> $SBDB_COMBINED ($size bytes, sha256 $sha)"
}

if [ "$FETCH_MPCORB" -eq 1 ]; then
    fetch_mpcorb || die "failed to fetch MPCORB"
fi
if [ "$FETCH_SBDB" -eq 1 ]; then
    if [ -n "$SBDB_FILE" ]; then
        fetch_sbdb_file
    else
        fetch_sbdb_objects || die "failed to fetch SBDB"
    fi
fi

if [ "$DRY_RUN" -eq 1 ]; then
    exit 0
fi

py_run manifest "$DEST_REAL" "$FETCHED_AT"

if [ "$NO_BUILD" -eq 0 ]; then
    command -v cargo >/dev/null 2>&1 || die "cargo is required for the build step (use --no-build to skip)"
    build_args=(catalog build --out "$DEST_REAL/small-bodies.octant" --provenance "$DEST_REAL/manifest.json")
    if [ "$FETCH_MPCORB" -eq 1 ] && [ -f "$MPCORB_DAT" ]; then
        build_args+=(--mpcorb "$MPCORB_DAT")
    fi
    if [ "$FETCH_SBDB" -eq 1 ] && [ -f "$SBDB_COMBINED" ]; then
        build_args+=(--sbdb "$SBDB_COMBINED")
    fi
    echo "catalog: building $DEST_REAL/small-bodies.octant"
    (cd "$REPO_ROOT" && cargo xtask "${build_args[@]}")
else
    echo "note: --no-build set; build with:"
    _hint=(cargo xtask catalog build --provenance "$DEST_REAL/manifest.json" --out "$DEST_REAL/small-bodies.octant")
    if [ "$FETCH_MPCORB" -eq 1 ] && [ -f "$MPCORB_DAT" ]; then _hint+=(--mpcorb "$MPCORB_DAT"); fi
    if [ "$FETCH_SBDB" -eq 1 ] && [ -f "$SBDB_COMBINED" ]; then _hint+=(--sbdb "$SBDB_COMBINED"); fi
    printf '  '; printf '%q ' "${_hint[@]}"; printf '\n'
fi
