#!/usr/bin/env bash
#
# Fetch a JPL Horizons small-body SPK kernel (base64 JSON API, fetch-only).
#
# The script requests SPK files for one or more small bodies/commands from the
# JPL Horizons API, splits long intervals into sequential chunks (at most 200
# years per request), validates the response JSON/DAF before writing, stores
# chunks atomically in a cache OUTSIDE the repository, and writes manifest.json
# with full provenance (top-level upstream_sha256 array, per-chunk SHA-256,
# response SHA-256, coverage, solution, etc.).
#
# Nothing fetched here is committed, vendored or redistributed. Usage of the
# JPL Horizons system is subject to NASA/JPL terms of use and Fair Use: the
# script makes strictly sequential requests (no parallelism), respects
# Retry-After, backs off on 429/5xx/network errors, and keeps requests short.
#
# Requirements: bash, curl (TLS verification always enabled), python3
# (standard library only, for strict JSON/base64/DAF parsing and the manifest),
# sha256sum, awk, stat/wc, sync.
#
# Usage:
#   scripts/fetch-horizons-spk.sh --command 2060 \
#       --start 2026-01-01 --stop 2026-03-01 --dest /tmp/octant-horizons
#   scripts/fetch-horizons-spk.sh --des 20002060 --name chiron \
#       --start 1900-01-01 --stop 2100-01-01
#   scripts/fetch-horizons-spk.sh --command 95P --start-jd 2461041.5 \
#       --stop-jd 2461100.5 --dest ~/.cache/octant-horizons
#
# Command forms accepted by --command / --des / --target:
#   2060            asteroid/comet number (<= 6 digits) -> COMMAND='2060;'
#   95P             comet designation                  -> COMMAND='95P;'
#   20002060        7+ digit SPK/legacy ID             -> COMMAND='DES=20002060;'
#   DES=20002060;   explicit Horizons DES= form
#
# Destination layout (per request):
#   DEST/<target-hint>[-<name>]/manifest.json
#   DEST/<target-hint>[-<name>]/chunk-0001.bsp
#   DEST/<target-hint>[-<name>]/chunk-0001.json
#   DEST/<target-hint>[-<name>]/chunk-0001.bsp.sha256
#   ...
#
# Defaults:
#   --dest              $OCTANT_HORIZONS_CACHE, else ~/.cache/octant-horizons
#                       (or /tmp/octant-horizons when HOME is unset)
#   --start / --stop    1900-01-01 / 2100-01-01 (TDB dates, YYYY-MM-DD)
#   --chunk-years       100
#   --max-span-years    200 (hard cap, Fair Use)
#   --overlap-days      1
#   --center            10 (sent as CENTER='500@10')
#   --frame             1 (ICRF/J2000; only frame 1 is produced by Horizons)
#
# Env:
#   OCTANT_FETCH_MAX_TIME               curl --max-time per request (3600)
#   OCTANT_HORIZONS_ATTEMPTS            attempts per request incl. retries (3)
#   OCTANT_HORIZONS_BACKOFF             initial retry backoff seconds (2)
#   OCTANT_HORIZONS_MAX_RESPONSE_BYTES  max JSON body bytes (256 MiB)
#   OCTANT_HORIZONS_MAX_DECODED_BYTES   max decoded SPK bytes (192 MiB)
#   OCTANT_FETCH_CONTACT                optional contact appended to User-Agent
#   SOURCE_DATE_EPOCH                   fixes manifest fetched_at for repro
#
set -euo pipefail

SCRIPT_VERSION="1.0.0"
API_URL="https://ssd.jpl.nasa.gov/api/horizons.api"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd -P)"

DEST="${OCTANT_HORIZONS_CACHE:-}"
if [ -z "$DEST" ]; then
    if [ -n "${HOME:-}" ]; then
        DEST="$HOME/.cache/octant-horizons"
    else
        DEST="/tmp/octant-horizons"
    fi
fi

START=""
STOP=""
START_JD=""
STOP_JD=""
CHUNK_YEARS="100"
MAX_SPAN_YEARS="200"
OVERLAP_DAYS="1"
CENTER_ARG="10"
FRAME_ID="1"
NAME=""
FORCE=0
DRY_RUN=0
ALLOW_OTHER=0
PAUSE_SECONDS="${OCTANT_HORIZONS_PAUSE:-2}"
ATTEMPTS="${OCTANT_HORIZONS_ATTEMPTS:-3}"
BACKOFF_BASE="${OCTANT_HORIZONS_BACKOFF:-2}"
MAX_TIME="${OCTANT_FETCH_MAX_TIME:-3600}"
MAX_RESPONSE_BYTES="${OCTANT_HORIZONS_MAX_RESPONSE_BYTES:-268435456}"
MAX_DECODED_BYTES="${OCTANT_HORIZONS_MAX_DECODED_BYTES:-201326592}"
REQUESTS=()

usage() {
    sed -n '3,59p' "$0"
}

die() {
    echo "error: $*" >&2
    exit 2
}

while [ $# -gt 0 ]; do
    case "$1" in
        --command|--des|--target)
            [ $# -ge 2 ] || die "$1 requires a value"
            REQUESTS+=("$2")
            shift 2 ;;
        --start)
            [ $# -ge 2 ] || die "--start requires YYYY-MM-DD"
            START="$2"; shift 2 ;;
        --stop)
            [ $# -ge 2 ] || die "--stop requires YYYY-MM-DD"
            STOP="$2"; shift 2 ;;
        --start-jd)
            [ $# -ge 2 ] || die "--start-jd requires JD TDB"
            START_JD="${2#JD}"; shift 2 ;;
        --stop-jd)
            [ $# -ge 2 ] || die "--stop-jd requires JD TDB"
            STOP_JD="${2#JD}"; shift 2 ;;
        --chunk-years)
            [ $# -ge 2 ] || die "--chunk-years requires an integer"
            CHUNK_YEARS="$2"; shift 2 ;;
        --max-span-years)
            [ $# -ge 2 ] || die "--max-span-years requires an integer"
            MAX_SPAN_YEARS="$2"; shift 2 ;;
        --overlap-days)
            [ $# -ge 2 ] || die "--overlap-days requires an integer"
            OVERLAP_DAYS="$2"; shift 2 ;;
        --center)
            [ $# -ge 2 ] || die "--center requires a NAIF ID or 500@ID"
            CENTER_ARG="$2"; shift 2 ;;
        --frame)
            [ $# -ge 2 ] || die "--frame requires an integer"
            FRAME_ID="$2"; shift 2 ;;
        --name)
            [ $# -ge 2 ] || die "--name requires a safe label"
            NAME="$2"; shift 2 ;;
        --dest)
            [ $# -ge 2 ] || die "--dest requires a directory"
            DEST="$2"; shift 2 ;;
        --force|--overwrite)
            FORCE=1; shift ;;
        --resume)
            FORCE=0; shift ;;
        --allow-other-spk-types)
            ALLOW_OTHER=1; shift ;;
        --pause-seconds)
            [ $# -ge 2 ] || die "--pause-seconds requires an integer"
            PAUSE_SECONDS="$2"; shift 2 ;;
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

if [ "${#REQUESTS[@]}" -eq 0 ]; then
    echo "error: specify at least one --command/--des/--target" >&2
    usage >&2
    exit 2
fi
if [ "${#REQUESTS[@]}" -gt 1 ] && [ -n "$NAME" ]; then
    die "--name can only be used with a single request"
fi

for value in "$CHUNK_YEARS" "$MAX_SPAN_YEARS" "$OVERLAP_DAYS" \
             "$FRAME_ID" "$PAUSE_SECONDS" "$ATTEMPTS" "$BACKOFF_BASE" \
             "$MAX_TIME" "$MAX_RESPONSE_BYTES" "$MAX_DECODED_BYTES"; do
    [[ "$value" =~ ^[0-9]+$ ]] || die "expected a non-negative integer, got '$value'"
done
[ "$CHUNK_YEARS" -ge 1 ] || die "--chunk-years must be >= 1"
[ "$MAX_SPAN_YEARS" -ge 1 ] || die "--max-span-years must be >= 1"
[ "$MAX_SPAN_YEARS" -le 200 ] || die "--max-span-years must be <= 200 (JPL Fair Use)"
[ "$CHUNK_YEARS" -le "$MAX_SPAN_YEARS" ] || die "--chunk-years must be <= --max-span-years"
[ "$FRAME_ID" -eq 1 ] || die "only --frame 1 (ICRF/J2000) is supported for Horizons SPK"
[ "$ATTEMPTS" -ge 1 ] || die "OCTANT_HORIZONS_ATTEMPTS must be >= 1"
[ "$MAX_RESPONSE_BYTES" -ge 1024 ] || die "response size limit is too small"
[ "$MAX_DECODED_BYTES" -ge 1024 ] || die "decoded size limit is too small"

case "$CENTER_ARG" in
    500@*) CENTER_ID="${CENTER_ARG#500@}" ;;
    *) CENTER_ID="$CENTER_ARG" ;;
esac
[[ "$CENTER_ID" =~ ^[0-9]+$ ]] || die "--center must be a non-negative NAIF ID"
CENTER_PARAM="500@$CENTER_ID"

USER_AGENT="octant/$SCRIPT_VERSION (fetch-horizons-spk; +https://github.com/ivlev-dev/Octant"
if [ -n "${OCTANT_FETCH_CONTACT:-}" ]; then
    USER_AGENT="$USER_AGENT; contact: $OCTANT_FETCH_CONTACT"
fi
USER_AGENT="$USER_AGENT)"

for tool in python3 curl sha256sum awk mv mkdir sync; do
    if [ "$DRY_RUN" -eq 0 ] || [ "$tool" = "python3" ]; then
        command -v "$tool" >/dev/null 2>&1 || {
            echo "error: $tool is required" >&2
            exit 1
        }
    fi
done

# ---------------------------------------------------------------------------
# Embedded Python helper (standard library only).
#   plan         normalize command, split the range, build exact query URLs
#   extract      strictly parse JSON/base64, validate DAF/SPK, write .bsp.part
#   verify-chunk validate a cached chunk against the requested range/params
#   manifest     validate chunks and atomically write .sha256 + manifest.json
#   realpath     print canonical path without requiring realpath(1)
# ---------------------------------------------------------------------------
py_run() {
    python3 - "$@" <<'PY'
import base64
import binascii
import datetime
import hashlib
import json
import math
import os
import re
import struct
import sys
import tempfile
import urllib.parse

API_URL = "https://ssd.jpl.nasa.gov/api/horizons.api"
J2000_JD = 2451545.0
COVERAGE_TOL_DAYS = 0.05
ALLOWED_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$")
ALLOWED_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$")
COMMAND_CHARS_RE = re.compile(r"^[A-Za-z0-9 ._/+\-();=]+$")


class UserError(Exception):
    pass


def fail(message):
    raise UserError(message)


def read_file_limited(path, limit, what):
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


def write_atomic(path, data, mode=0o644):
    directory = os.path.dirname(path)
    fd, tmp = tempfile.mkstemp(prefix=".tmp-", dir=directory)
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(data)
            handle.flush()
            os.fsync(handle.fileno())
        os.chmod(tmp, mode)
        os.replace(tmp, path)
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise


def sha256_hex(data):
    return hashlib.sha256(data).hexdigest()


def sha256_file(path, limit=None):
    st = os.lstat(path)
    if os.path.islink(path) or not os.path.isfile(path):
        fail(f"'{path}' is not a regular file")
    if limit is not None and st.st_size > limit:
        fail(f"'{path}' is {st.st_size} bytes, exceeds limit {limit}")
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        while True:
            block = handle.read(1024 * 1024)
            if not block:
                break
            digest.update(block)
    return digest.hexdigest(), st.st_size


def sanitize_label(raw):
    text = re.sub(r"[^A-Za-z0-9_.-]+", "_", raw)
    text = re.sub(r"\.{2,}", ".", text)
    text = text.strip(".-")
    if not text or text in (".", ".."):
        text = "object"
    return text[:64]


def normalize_command(user_command):
    raw = user_command.strip()
    if not raw:
        fail("empty command")
    if len(raw) > 128:
        fail("command is too long (max 128 chars)")
    if any(ord(ch) < 32 or ord(ch) == 127 for ch in raw):
        fail("command contains control characters")
    if not COMMAND_CHARS_RE.match(raw):
        fail("command contains unsupported characters")
    if raw.upper().startswith("DES="):
        value = raw[4:].strip().rstrip(";").strip()
        if not value or not re.fullmatch(r"[A-Za-z0-9 ._/+\-]+", value):
            fail("invalid DES= command value")
        spec = f"DES={value};"
    else:
        stripped = raw.rstrip(";").strip()
        if not stripped:
            fail("empty command")
        if re.fullmatch(r"[0-9]+", stripped):
            if len(stripped) >= 7:
                spec = f"DES={stripped};"
            else:
                spec = f"{stripped};"
        else:
            if not re.fullmatch(r"[A-Za-z0-9 ._/+\-()]+", stripped):
                fail("invalid command designation")
            spec = f"{stripped};"
    return spec


def label_for_request(spec, name):
    if name:
        if not ALLOWED_NAME_RE.match(name) or ".." in name:
            fail("--name must match ^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$ and contain no '..'")
    match = re.fullmatch(r"DES=([0-9]+);", spec)
    if match:
        hint = match.group(1)
    elif re.fullmatch(r"[0-9]{1,6};", spec):
        number = int(spec[:-1])
        hint = str(20000000 + number)
    else:
        hint = sanitize_label(spec.rstrip(";"))
    hint = sanitize_label(hint)
    label = hint if not name else f"{hint}-{name}"
    if len(label) > 128 or ".." in label or label.startswith(".") or "/" in label:
        fail("derived cache directory label is unsafe")
    return label


def parse_int_arg(value, what, minimum=None, maximum=None):
    if not re.fullmatch(r"[0-9]+", value):
        fail(f"{what} must be a non-negative integer")
    number = int(value)
    if minimum is not None and number < minimum:
        fail(f"{what} must be >= {minimum}")
    if maximum is not None and number > maximum:
        fail(f"{what} must be <= {maximum}")
    return number


def parse_date_only(value, what):
    if not re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", value):
        fail(f"{what} must be YYYY-MM-DD")
    try:
        return datetime.date.fromisoformat(value)
    except ValueError as exc:
        fail(f"invalid {what} '{value}': {exc}")


def parse_jd(value, what):
    try:
        number = float(value)
    except ValueError:
        fail(f"{what} is not a number")
    if not math.isfinite(number):
        fail(f"{what} must be finite")
    if number < -100000.0 or number > 10000000.0:
        fail(f"{what} is outside a reasonable JD range")
    return number


def date_to_jd(day):
    return day.toordinal() + 1721424.5


def add_years(day, years):
    year = day.year + years
    try:
        return day.replace(year=year)
    except ValueError:
        return day.replace(year=year, day=28)


def format_jd(value):
    text = f"{value:.10f}".rstrip("0").rstrip(".")
    if "." not in text:
        text += ".0"
    return text


def mode_plan(args):
    (
        user_command,
        name,
        start_arg,
        stop_arg,
        start_jd_arg,
        stop_jd_arg,
        chunk_years_arg,
        max_span_arg,
        overlap_arg,
        center_param,
        center_id_arg,
        frame_arg,
    ) = args

    spec = normalize_command(user_command)
    label = label_for_request(spec, name)
    chunk_years = parse_int_arg(chunk_years_arg, "--chunk-years", 1, 200)
    max_span = parse_int_arg(max_span_arg, "--max-span-years", 1, 200)
    overlap_days = parse_int_arg(overlap_arg, "--overlap-days", 0, 3660)
    if chunk_years > max_span:
        fail("--chunk-years must be <= --max-span-years")
    center_id = parse_int_arg(center_id_arg, "--center", 0)
    frame_id = parse_int_arg(frame_arg, "--frame", 1, 1)

    start = None
    stop = None
    if start_arg and start_jd_arg:
        fail("use either --start or --start-jd, not both")
    if stop_arg and stop_jd_arg:
        fail("use either --stop or --stop-jd, not both")
    if not start_arg and not start_jd_arg:
        start_arg = "1900-01-01"
    if not stop_arg and not stop_jd_arg:
        stop_arg = "2100-01-01"

    if start_arg:
        start_day = parse_date_only(start_arg, "--start")
        start = ("date", start_day)
    else:
        start = ("jd", parse_jd(start_jd_arg, "--start-jd"))
    if stop_arg:
        stop_day = parse_date_only(stop_arg, "--stop")
        stop = ("date", stop_day)
    else:
        stop = ("jd", parse_jd(stop_jd_arg, "--stop-jd"))

    chunk_rows = []

    if start[0] == "date" and stop[0] == "date":
        start_day = start[1]
        stop_day = stop[1]
        if not start_day < stop_day:
            fail("--start must be earlier than --stop")
        if overlap_days >= chunk_years * 365:
            fail("--overlap-days is too large for --chunk-years")
        k = 0
        while True:
            grid_start = add_years(start_day, k * chunk_years)
            grid_end = add_years(start_day, (k + 1) * chunk_years)
            if grid_start >= stop_day:
                break
            seg_end = min(grid_end, stop_day)
            if k == 0:
                seg_start = start_day
            else:
                seg_start = max(start_day, grid_start - datetime.timedelta(days=overlap_days))
            if seg_end <= seg_start:
                fail("empty or inverted chunk interval; check --overlap-days")
            start_time = seg_start.strftime("%Y-%m-%d")
            stop_time = seg_end.strftime("%Y-%m-%d")
            chunk_rows.append(
                (
                    start_time,
                    stop_time,
                    date_to_jd(seg_start),
                    date_to_jd(seg_end),
                )
            )
            if seg_end >= stop_day:
                break
            k += 1
            if k > 500:
                fail("too many chunks; narrow the interval or increase --chunk-years")
    else:
        if start[0] == "date":
            start_jd = date_to_jd(start[1])
        else:
            start_jd = start[1]
        if stop[0] == "date":
            stop_jd = date_to_jd(stop[1])
        else:
            stop_jd = stop[1]
        if not (math.isfinite(start_jd) and math.isfinite(stop_jd)) or not start_jd < stop_jd:
            fail("start JD must be finite and earlier than stop JD")
        if overlap_days >= chunk_years * 365:
            fail("--overlap-days is too large for --chunk-years")
        step_days = chunk_years * 365.25
        k = 0
        while True:
            grid_start = start_jd + k * step_days
            grid_end = start_jd + (k + 1) * step_days
            if grid_start >= stop_jd:
                break
            seg_end = min(grid_end, stop_jd)
            if k == 0:
                seg_start = start_jd
            else:
                seg_start = max(start_jd, grid_start - overlap_days)
            if seg_end <= seg_start:
                fail("empty or inverted chunk interval; check --overlap-days")
            start_time = f"JD{format_jd(seg_start)}"
            stop_time = f"JD{format_jd(seg_end)}"
            chunk_rows.append((start_time, stop_time, seg_start, seg_end))
            if seg_end >= stop_jd:
                break
            k += 1
            if k > 500:
                fail("too many chunks; narrow the interval or increase --chunk-years")

    print(f"LABEL\t{label}")
    print(f"SPEC\t{spec}")
    for index, (start_time, stop_time, start_jd, stop_jd) in enumerate(chunk_rows, start=1):
        params = [
            ("format", "json"),
            ("COMMAND", f"'{spec}'"),
            ("EPHEM_TYPE", "'SPK'"),
            ("CENTER", f"'{center_param}'"),
            ("START_TIME", f"'{start_time}'"),
            ("STOP_TIME", f"'{stop_time}'"),
            ("OBJ_DATA", "'NO'"),
            ("MAKE_EPHEM", "'YES'"),
        ]
        query = urllib.parse.urlencode(params)
        url = f"{API_URL}?{query}"
        print(
            "CHUNK\t"
            + "\t".join(
                [
                    f"{index:04d}",
                    start_time,
                    stop_time,
                    format_jd(start_jd),
                    format_jd(stop_jd),
                    query,
                    url,
                ]
            )
        )


def load_json_strict(raw_bytes, what):
    try:
        text = raw_bytes.decode("utf-8")
    except UnicodeDecodeError as exc:
        fail(f"{what} is not valid UTF-8: {exc}")

    def no_duplicates(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                fail(f"{what} contains duplicate JSON key '{key}'")
            result[key] = value
        return result

    def reject_constant(token):
        fail(f"{what} contains non-finite JSON constant '{token}'")

    try:
        data = json.loads(text, object_pairs_hook=no_duplicates, parse_constant=reject_constant)
    except UserError:
        raise
    except RecursionError:
        fail(f"{what} JSON is nested too deeply")
    except (json.JSONDecodeError, ValueError) as exc:
        fail(f"{what} is not valid JSON: {exc}")

    # Iterative depth/type sanity check (limit 32 as in the threat model).
    stack = [(data, 0)]
    nodes = 0
    while stack:
        value, depth = stack.pop()
        nodes += 1
        if nodes > 1000000:
            fail(f"{what} JSON has too many nodes")
        if depth > 32:
            fail(f"{what} JSON is nested too deeply")
        if isinstance(value, dict):
            for key, child in value.items():
                if not isinstance(key, str):
                    fail(f"{what} JSON has a non-string key")
                stack.append((child, depth + 1))
        elif isinstance(value, list):
            for child in value:
                stack.append((child, depth + 1))
    return data


def validate_spk_file_id(value):
    if not isinstance(value, str) or not ALLOWED_ID_RE.match(value) or ".." in value:
        fail("response spk_file_id is missing or not a safe identifier")
    return value


def parse_horizons_response(json_bytes, max_decoded_bytes, what="response"):
    data = load_json_strict(json_bytes, what)
    if not isinstance(data, dict):
        fail(f"{what} JSON root must be an object")
    error = data.get("error")
    message = data.get("message")
    if error:
        fail(f"Horizons API error: {str(error)[:2000]}")
    if message:
        fail(f"Horizons API error: {str(message)[:2000]}")
    code = data.get("code")
    if code is not None and str(code) not in ("0", "200"):
        fail(f"Horizons API returned code {code}")
    spk = data.get("spk")
    if not isinstance(spk, str) or not spk.strip():
        result = str(data.get("result", ""))[:1000]
        fail(f"Horizons response has no non-empty spk field (result: {result!r})")
    spk_file_id = validate_spk_file_id(data.get("spk_file_id"))
    spk_file_name = data.get("spk_file_name")
    if spk_file_name is not None and not isinstance(spk_file_name, str):
        fail("response spk_file_name must be a string when present")
    signature = data.get("signature")
    if signature is not None and not isinstance(signature, dict):
        fail("response signature must be an object when present")
    result_text = data.get("result")
    if result_text is not None and not isinstance(result_text, str):
        fail("response result must be a string when present")

    # Strict base64: only the standard alphabet, optional CR/LF wrapping,
    # padding only at the end, length divisible by 4.
    cleaned = spk.replace("\r", "").replace("\n", "")
    if not cleaned:
        fail("spk field is empty after removing line breaks")
    if len(cleaned) % 4 != 0:
        fail(f"spk base64 length {len(cleaned)} is not divisible by 4")
    if not re.fullmatch(r"[A-Za-z0-9+/]+={0,2}", cleaned):
        fail("spk field contains characters outside strict base64 alphabet/padding")
    padding = cleaned.count("=")
    if "=" in cleaned[:-2]:
        fail("spk field has misplaced base64 padding")
    predicted = len(cleaned) // 4 * 3 - padding
    if predicted <= 0:
        fail("spk base64 decodes to an empty file")
    if predicted > max_decoded_bytes:
        fail(f"decoded SPK would be {predicted} bytes, exceeds limit {max_decoded_bytes}")
    try:
        decoded = base64.b64decode(cleaned, validate=True)
    except (binascii.Error, ValueError) as exc:
        fail(f"strict base64 decode failed: {exc}")
    if not decoded:
        fail("decoded SPK is empty")
    if len(decoded) > max_decoded_bytes:
        fail(f"decoded SPK is {len(decoded)} bytes, exceeds limit {max_decoded_bytes}")
    return {
        "data": data,
        "spk_file_id": spk_file_id,
        "spk_file_name": spk_file_name,
        "signature": signature,
        "result": result_text,
        "decoded": decoded,
    }


def integral_value(value, what):
    if not isinstance(value, (int, float)) or isinstance(value, bool):
        fail(f"{what} is not a number")
    if not math.isfinite(float(value)) or float(value) != math.trunc(float(value)):
        fail(f"{what} is not an integral finite value")
    return int(value)


def parse_daf_info(raw, allow_other_types):
    if len(raw) < 1024:
        fail("SPK file is shorter than the 1024-byte DAF file record")
    if len(raw) % 1024 != 0:
        fail(f"SPK file length {len(raw)} is not a multiple of the 1024-byte DAF record")
    if not raw.startswith(b"DAF/SPK"):
        fail("decoded file does not start with DAF/SPK magic")
    little_ok = struct.unpack_from("<ii", raw, 8) == (2, 6)
    big_ok = struct.unpack_from(">ii", raw, 8) == (2, 6)
    fmt = raw[88:96].split(b"\0", 1)[0].decode("ascii", "replace").strip()
    if little_ok and not big_ok:
        endian = "<"
    elif big_ok and not little_ok:
        endian = ">"
    elif little_ok and big_ok:
        if fmt == "LTL-IEEE":
            endian = "<"
        elif fmt == "BIG-IEEE":
            endian = ">"
        else:
            fail("ambiguous DAF byte order (ND=2, NI=6 in both orders)")
    else:
        fail("unsupported DAF header (expected ND=2, NI=6)")
    fward, bward, _free = struct.unpack_from(endian + "iii", raw, 76)
    if fward <= 0 or bward <= 0:
        fail("SPK file has no summary records (fward/bward is zero)")
    total_records = len(raw) // 1024
    total_words = len(raw) // 8
    segments = []
    seen = set()
    current = fward
    steps = 0
    while True:
        steps += 1
        if steps > total_records:
            fail("DAF summary-record linked list contains a cycle")
        if current <= 0 or current > total_records:
            fail(f"invalid DAF summary record number {current}")
        if current in seen:
            fail("DAF summary-record linked list contains a cycle")
        seen.add(current)
        base = (current - 1) * 1024
        next_ptr, _prev_ptr, nsum_raw = struct.unpack_from(endian + "3d", raw, base)
        next_record = integral_value(next_ptr, "summary next pointer")
        _ = integral_value(_prev_ptr, "summary previous pointer")
        nsum = integral_value(nsum_raw, "summary count")
        if nsum < 0 or nsum > 25:
            fail(f"summary record {current} declares {nsum} summaries (max 25)")
        for index in range(nsum):
            offset = base + 24 + index * 40
            if offset + 40 > base + 1024:
                fail("summary record overflows its 1024-byte record")
            start_sec, end_sec = struct.unpack_from(endian + "2d", raw, offset)
            target, center, frame, spk_type, start_addr, end_addr = struct.unpack_from(
                endian + "6i", raw, offset + 16
            )
            if not math.isfinite(start_sec) or not math.isfinite(end_sec) or start_sec > end_sec:
                fail(f"segment {index} in record {current} has an invalid time interval")
            if target == center:
                fail(f"segment {index} in record {current} has target == center ({target})")
            if start_addr < 1 or end_addr < start_addr or end_addr > total_words:
                fail(
                    f"segment {target}<-{center} has invalid word range "
                    f"{start_addr}..={end_addr} for {total_words}-word file"
                )
            if spk_type != 21 and not allow_other_types:
                fail(
                    f"SPK segment type is {spk_type}, type 21 expected "
                    "(pass --allow-other-spk-types to accept other types)"
                )
            segments.append(
                {
                    "start_jd": J2000_JD + start_sec / 86400.0,
                    "end_jd": J2000_JD + end_sec / 86400.0,
                    "target": target,
                    "center": center,
                    "frame": frame,
                    "spk_type": spk_type,
                    "start_addr": start_addr,
                    "end_addr": end_addr,
                }
            )
        if next_record == 0:
            break
        current = next_record
    if not segments:
        fail("SPK file contains no segments")
    return segments, fward


def extract_comments(raw, fward):
    if fward > 2:
        region = raw[1024 : (fward - 1) * 1024]
    else:
        region = raw[1024:]
    # DAF comment records are 1024-byte blocks of 80-column ASCII-ish text with
    # control characters; turn non-printable bytes into line breaks.
    chars = []
    for byte in region:
        if 32 <= byte < 127 or byte in (10, 13, 9):
            chars.append(chr(byte))
        else:
            chars.append("\n")
    text = "".join(chars)

    solution = None
    match = re.search(r"source:\s*Horizons_SPK:([^\s}]+)", text)
    if match:
        solution = match.group(1).strip()

    target_body = None
    match = re.search(r"Target body\s*:\s*(.*?)\s*\{", text, re.S)
    if match:
        target_body = re.sub(r"\s+", " ", match.group(1)).strip()

    center_source = None
    match = re.search(r"Coord center\s*:\s*.*?\{source:\s*([^}]+)\}", text, re.S)
    if match:
        center_source = match.group(1).strip()

    perturbers = None
    match = re.search(r"Small-body perts\s*:\s*.*?\{source:\s*([^}]+)\}", text, re.S)
    if match:
        perturbers = match.group(1).strip()

    model_pars = {}
    if center_source:
        model_pars["center_source"] = center_source
    if perturbers:
        model_pars["small_body_perturbers"] = perturbers
    if not model_pars:
        model_pars = None

    short_name = None
    if target_body:
        candidate = re.sub(r"^\s*[0-9]+\s+", "", target_body)
        candidate = re.sub(r"\s*\([^()]*\)\s*$", "", candidate).strip()
        if candidate:
            short_name = candidate

    return {
        "solution": solution,
        "target_body": target_body,
        "short_name": short_name,
        "model_pars": model_pars,
    }


def summarize_segments(segments, center_id, frame_id, spk_file_id, allow_other_types, what):
    centers = {seg["center"] for seg in segments}
    frames = {seg["frame"] for seg in segments}
    targets = {seg["target"] for seg in segments}
    types = {seg["spk_type"] for seg in segments}
    if centers != {center_id}:
        fail(f"{what}: SPK center(s) {sorted(centers)} do not match expected {center_id}")
    if frames != {frame_id}:
        fail(f"{what}: SPK frame(s) {sorted(frames)} do not match expected {frame_id}")
    if len(targets) != 1:
        fail(f"{what}: SPK contains multiple targets {sorted(targets)}")
    target = next(iter(targets))
    if str(spk_file_id).isdigit() and int(spk_file_id) != target:
        fail(
            f"{what}: DAF target {target} does not match response spk_file_id {spk_file_id}"
        )
    if len(types) != 1:
        fail(f"{what}: SPK contains multiple segment types {sorted(types)}")
    spk_type = next(iter(types))
    if spk_type != 21 and not allow_other_types:
        fail(f"{what}: SPK segment type is {spk_type}, type 21 expected")
    start_jd = min(seg["start_jd"] for seg in segments)
    end_jd = max(seg["end_jd"] for seg in segments)
    return {
        "target": target,
        "center": center_id,
        "frame": frame_id,
        "spk_type": spk_type,
        "start_jd": start_jd,
        "end_jd": end_jd,
    }


def check_coverage(summary, requested_start_jd, requested_stop_jd, what):
    if abs(summary["start_jd"] - requested_start_jd) > COVERAGE_TOL_DAYS:
        fail(
            f"{what}: SPK coverage start {summary['start_jd']:.6f} does not match "
            f"requested {requested_start_jd:.6f}"
        )
    if abs(summary["end_jd"] - requested_stop_jd) > COVERAGE_TOL_DAYS:
        fail(
            f"{what}: SPK coverage stop {summary['end_jd']:.6f} does not match "
            f"requested {requested_stop_jd:.6f}"
        )


def mode_extract(args):
    (
        json_path,
        out_bsp_path,
        center_id_arg,
        frame_id_arg,
        allow_other_arg,
        max_resp_arg,
        max_decoded_arg,
        req_start_arg,
        req_stop_arg,
    ) = args
    center_id = parse_int_arg(center_id_arg, "center", 0)
    frame_id = parse_int_arg(frame_id_arg, "frame", 1, 1)
    allow_other = allow_other_arg == "1"
    max_resp = parse_int_arg(max_resp_arg, "max response", 1024)
    max_decoded = parse_int_arg(max_decoded_arg, "max decoded", 1024)
    req_start = parse_jd(req_start_arg, "requested start JD")
    req_stop = parse_jd(req_stop_arg, "requested stop JD")

    json_bytes = read_file_limited(json_path, max_resp, "Horizons response")
    parsed_resp = parse_horizons_response(json_bytes, max_decoded, "Horizons response")
    decoded = parsed_resp["decoded"]
    segments, fward = parse_daf_info(decoded, allow_other)
    summary = summarize_segments(
        segments,
        center_id,
        frame_id,
        parsed_resp["spk_file_id"],
        allow_other,
        "Horizons SPK",
    )
    check_coverage(summary, req_start, req_stop, "Horizons SPK")
    comments = extract_comments(decoded, fward)

    try:
        with open(out_bsp_path, "wb") as handle:
            handle.write(decoded)
            handle.flush()
            os.fsync(handle.fileno())
    except OSError as exc:
        fail(f"cannot write '{out_bsp_path}': {exc}")

    print(
        "ok:"
        f" spk_file_id={parsed_resp['spk_file_id']}"
        f" target={summary['target']}"
        f" center={summary['center']}"
        f" frame={summary['frame']}"
        f" spk_type={summary['spk_type']}"
        f" coverage={summary['start_jd']:.6f}..{summary['end_jd']:.6f}"
        f" bytes={len(decoded)}"
        f" solution={comments['solution'] or 'unknown'}"
    )


def mode_verify_chunk(args):
    (
        bsp_path,
        json_path,
        sha_path,
        center_id_arg,
        frame_id_arg,
        allow_other_arg,
        max_resp_arg,
        max_decoded_arg,
        req_start_arg,
        req_stop_arg,
    ) = args
    center_id = parse_int_arg(center_id_arg, "center", 0)
    frame_id = parse_int_arg(frame_id_arg, "frame", 1, 1)
    allow_other = allow_other_arg == "1"
    max_resp = parse_int_arg(max_resp_arg, "max response", 1024)
    max_decoded = parse_int_arg(max_decoded_arg, "max decoded", 1024)
    req_start = parse_jd(req_start_arg, "requested start JD")
    req_stop = parse_jd(req_stop_arg, "requested stop JD")

    raw = read_file_limited(bsp_path, max_decoded, "cached SPK")
    actual_sha, _size = sha256_file(bsp_path, max_decoded)
    try:
        sha_text = read_file_limited(sha_path, 4096, "cached SHA-256 file").decode("ascii")
    except UnicodeDecodeError as exc:
        fail(f"cached SHA-256 file is not ASCII: {exc}")
    tokens = sha_text.split()
    if not tokens or tokens[0] != actual_sha:
        fail(f"cached SHA-256 mismatch for '{bsp_path}'")

    json_bytes = read_file_limited(json_path, max_resp, "cached Horizons response")
    parsed_resp = parse_horizons_response(json_bytes, max_decoded, "cached Horizons response")
    if parsed_resp["decoded"] != raw:
        fail("cached JSON spk payload does not match cached .bsp")
    segments, _fward = parse_daf_info(raw, allow_other)
    summary = summarize_segments(
        segments,
        center_id,
        frame_id,
        parsed_resp["spk_file_id"],
        allow_other,
        "cached Horizons SPK",
    )
    check_coverage(summary, req_start, req_stop, "cached Horizons SPK")


def write_SHA256_file(directory, spk_name, digest):
    path = os.path.join(directory, f"{spk_name}.sha256")
    write_atomic(path, f"{digest}  {spk_name}\n".encode("ascii"))


def mode_manifest(args):
    (
        directory,
        api_url,
        script_version,
        user_agent,
        user_command,
        spec,
        center_param,
        center_id_arg,
        frame_id_arg,
        allow_other_arg,
        max_resp_arg,
        max_decoded_arg,
        name_arg,
        plan_text,
    ) = args
    center_id = parse_int_arg(center_id_arg, "center", 0)
    frame_id = parse_int_arg(frame_id_arg, "frame", 1, 1)
    allow_other = allow_other_arg == "1"
    max_resp = parse_int_arg(max_resp_arg, "max response", 1024)
    max_decoded = parse_int_arg(max_decoded_arg, "max decoded", 1024)

    chunk_rows = []
    for line in plan_text.splitlines():
        fields = line.split("\t")
        if not fields:
            continue
        if fields[0] == "CHUNK":
            if len(fields) != 8:
                fail("internal error: malformed chunk plan row")
            chunk_rows.append(fields[1:])
    if not chunk_rows:
        fail("internal error: empty chunk plan")

    chunks = []
    targets = set()
    centers = set()
    frames = set()
    types = set()
    spk_file_ids = set()
    solutions = set()
    model_pars_seen = []
    target_body = None
    short_name = None
    overall_start = None
    overall_end = None
    first_spk_file_name = None
    first_signature = None

    for fields in chunk_rows:
        (
            index_text,
            start_time,
            stop_time,
            req_start_text,
            req_stop_text,
            query,
            url,
        ) = fields
        if not re.fullmatch(r"[0-9]{4}", index_text):
            fail("internal error: invalid chunk index")
        req_start = parse_jd(req_start_text, "chunk start JD")
        req_stop = parse_jd(req_stop_text, "chunk stop JD")

        bsp_name = f"chunk-{index_text}.bsp"
        json_name = f"chunk-{index_text}.json"
        sha_name = f"chunk-{index_text}.bsp.sha256"
        bsp_path = os.path.join(directory, bsp_name)
        json_path = os.path.join(directory, json_name)
        sha_path = os.path.join(directory, sha_name)

        raw = read_file_limited(bsp_path, max_decoded, f"chunk {index_text} SPK")
        actual_sha, byte_count = sha256_file(bsp_path, max_decoded)
        try:
            sha_text = read_file_limited(sha_path, 4096, f"chunk {index_text} SHA-256").decode(
                "ascii"
            )
        except UnicodeDecodeError as exc:
            fail(f"chunk {index_text} SHA-256 file is not ASCII: {exc}")
        saved_tokens = sha_text.split()
        if not saved_tokens or saved_tokens[0] != actual_sha:
            fail(f"chunk {index_text}: saved SHA-256 does not match {bsp_name}")
        write_SHA256_file(directory, bsp_name, actual_sha)

        json_bytes = read_file_limited(json_path, max_resp, f"chunk {index_text} JSON")
        parsed_resp = parse_horizons_response(
            json_bytes, max_decoded, f"chunk {index_text} JSON"
        )
        # The .json payload was already matched to the .bsp by extract/verify;
        # here we only check metadata consistency and compute its digest.
        response_sha256 = sha256_hex(json_bytes)
        segments, fward = parse_daf_info(raw, allow_other)
        summary = summarize_segments(
            segments,
            center_id,
            frame_id,
            parsed_resp["spk_file_id"],
            allow_other,
            f"chunk {index_text} SPK",
        )
        check_coverage(summary, req_start, req_stop, f"chunk {index_text} SPK")
        comments = extract_comments(raw, fward)

        targets.add(summary["target"])
        centers.add(summary["center"])
        frames.add(summary["frame"])
        types.add(summary["spk_type"])
        spk_file_ids.add(parsed_resp["spk_file_id"])
        if comments["solution"]:
            solutions.add(comments["solution"])
        if comments["model_pars"] is not None:
            model_pars_seen.append(comments["model_pars"])
        if target_body is None and comments["target_body"]:
            target_body = comments["target_body"]
        if short_name is None and comments["short_name"]:
            short_name = comments["short_name"]
        if first_spk_file_name is None:
            first_spk_file_name = parsed_resp["spk_file_name"]
        if first_signature is None:
            first_signature = parsed_resp["signature"]
        if overall_start is None or summary["start_jd"] < overall_start:
            overall_start = summary["start_jd"]
        if overall_end is None or summary["end_jd"] > overall_end:
            overall_end = summary["end_jd"]

        chunks.append(
            {
                "index": int(index_text),
                "file": bsp_name,
                "json_file": json_name,
                "sha256_file": sha_name,
                "start_jd": req_start,
                "stop_jd": req_stop,
                "start_time": start_time,
                "stop_time": stop_time,
                "covered_start_jd": summary["start_jd"],
                "covered_stop_jd": summary["end_jd"],
                "bytes": byte_count,
                "sha256": actual_sha,
                "response_bytes": len(json_bytes),
                "response_sha256": response_sha256,
                "query": query,
                "url": url,
                "target": summary["target"],
                "center": summary["center"],
                "frame_id": summary["frame"],
                "spk_type": summary["spk_type"],
                "spk_file_id": parsed_resp["spk_file_id"],
                "solution": comments["solution"],
                "model_pars": comments["model_pars"],
            }
        )

    if len(targets) != 1 or len(centers) != 1 or len(frames) != 1 or len(types) != 1:
        fail("chunks disagree on target/center/frame/spk_type")
    if len(spk_file_ids) != 1:
        fail("chunks disagree on spk_file_id")
    target = next(iter(targets))
    spk_type = next(iter(types))
    spk_file_id = next(iter(spk_file_ids))

    unique_solution = None
    if len(solutions) == 1:
        unique_solution = next(iter(solutions))
    elif len(solutions) > 1:
        unique_solution = None
    model_pars = None
    if model_pars_seen:
        # Keep provenance only if all chunks agree; otherwise record first with
        # per-chunk model_pars remaining available above.
        first = json.dumps(model_pars_seen[0], sort_keys=True)
        if all(json.dumps(item, sort_keys=True) == first for item in model_pars_seen):
            model_pars = model_pars_seen[0]

    epoch_env = os.environ.get("SOURCE_DATE_EPOCH")
    if epoch_env is not None:
        if not re.fullmatch(r"[0-9]+", epoch_env):
            fail("SOURCE_DATE_EPOCH must be a non-negative integer")
        stamp = datetime.datetime.fromtimestamp(int(epoch_env), datetime.timezone.utc)
    else:
        stamp = datetime.datetime.now(datetime.timezone.utc)
    fetched_at = stamp.strftime("%Y-%m-%dT%H:%M:%SZ")

    requested_start = parse_jd(chunk_rows[0][3], "requested start JD")
    requested_stop = parse_jd(chunk_rows[-1][4], "requested stop JD")

    manifest = {
        "schema": 1,
        "source": "JPL Horizons",
        "generator": "scripts/fetch-horizons-spk.sh",
        "script_version": script_version,
        "api_url": api_url,
        "upstream_url": api_url,
        "request": {
            "command": spec,
            "user_command": user_command,
            "center": center_param,
            "frame": frame_id,
            "ephem_type": "SPK",
            "start_jd": requested_start,
            "stop_jd": requested_stop,
        },
        "spk_file_id": spk_file_id,
        "spk_file_name": first_spk_file_name,
        "target": target,
        "name": name_arg if name_arg else short_name,
        "target_body": target_body,
        "center": center_id,
        "frame_id": frame_id,
        "spk_type": spk_type,
        "coverage": {
            "start_jd": overall_start,
            "end_jd": overall_end,
        },
        "upstream_sha256": [chunk["sha256"] for chunk in chunks],
        "solution": unique_solution,
        "orbit_id": unique_solution,
        "model_pars": model_pars,
        "license": (
            "NASA/JPL Horizons; use subject to JPL Horizons terms of use. "
            "Fetch-only: do not commit, vendor or redistribute."
        ),
        "fair_use": (
            "Fetched on demand from the JPL Horizons API with sequential GET "
            "requests and <=200 years per request. Keep outside the repository."
        ),
        "provenance": {
            "fetched_at": fetched_at,
            "user_agent": user_agent,
            "tls_verified": True,
            "api_signature": first_signature,
        },
        "fetched_at": fetched_at,
        "chunks": chunks,
    }

    manifest_path = os.path.join(directory, "manifest.json")
    payload = (json.dumps(manifest, indent=2, ensure_ascii=False) + "\n").encode("utf-8")
    write_atomic(manifest_path, payload, 0o644)
    print(
        "manifest:"
        f" {manifest_path}"
        f" target={target}"
        f" spk_type={spk_type}"
        f" coverage={overall_start:.6f}..{overall_end:.6f}"
        f" chunks={len(chunks)}"
        f" solution={unique_solution or 'mixed/unknown'}"
    )


def mode_realpath(args):
    print(os.path.realpath(args[0]))


def main():
    if len(sys.argv) < 2:
        fail("missing helper mode")
    mode = sys.argv[1]
    args = sys.argv[2:]
    if mode == "plan":
        if len(args) != 12:
            fail("internal error: plan arguments")
        mode_plan(args)
    elif mode == "extract":
        if len(args) != 9:
            fail("internal error: extract arguments")
        mode_extract(args)
    elif mode == "verify-chunk":
        if len(args) != 10:
            fail("internal error: verify-chunk arguments")
        mode_verify_chunk(args)
    elif mode == "manifest":
        if len(args) != 14:
            fail("internal error: manifest arguments")
        mode_manifest(args)
    elif mode == "realpath":
        if len(args) != 1:
            fail("internal error: realpath arguments")
        mode_realpath(args)
    else:
        fail(f"unknown helper mode '{mode}'")


if __name__ == "__main__":
    try:
        main()
    except UserError as exc:
        print(f"error: {exc}", file=sys.stderr)
        sys.exit(1)
PY
}

file_size() {
    stat -c %s -- "$1" 2>/dev/null || wc -c < "$1"
}

sha256_of() {
    sha256sum -- "$1" | awk '{print $1}'
}

# Canonicalize and validate the destination: fetched data must stay outside
# the repository (including data/, dist/, .git and the repo root).
canonicalize_dest() {
    local candidate="$1" resolved
    resolved="$(py_run realpath "$candidate")"
    case "$resolved" in
        "$REPO_ROOT"|"$REPO_ROOT"/*)
            echo "error: refusing to write inside the repository: $resolved" >&2
            exit 2 ;;
    esac
    printf '%s\n' "$resolved"
}

DEST_REAL=""
if [ "$DRY_RUN" -eq 0 ]; then
    DEST_REAL="$(canonicalize_dest "$DEST")"
    if [ -e "$DEST_REAL" ] && [ ! -d "$DEST_REAL" ]; then
        die "--dest exists and is not a directory: $DEST_REAL"
    fi
    mkdir -p -- "$DEST_REAL"
    DEST_REAL="$(canonicalize_dest "$DEST_REAL")"
fi

# --- Network fetch with retries/backoff (strictly sequential) ---------------
LAST_REQUEST_SECONDS=""
fetch_json() {
    local url="$1" out="$2"
    local headers="$out.headers" err_file="$out.err"
    local attempt=1 code="" rc=0 reason="" retryable=0 delay=0
    local actual_size ctype retry_after retry_epoch now_epoch elapsed

    while [ "$attempt" -le "$ATTEMPTS" ]; do
        if [ -n "$LAST_REQUEST_SECONDS" ] && [ "$PAUSE_SECONDS" -gt 0 ]; then
            elapsed=$((SECONDS - LAST_REQUEST_SECONDS))
            if [ "$elapsed" -lt "$PAUSE_SECONDS" ]; then
                sleep "$((PAUSE_SECONDS - elapsed))"
            fi
        fi
        rm -f -- "$out" "$headers" "$err_file"
        code=""
        rc=0
        if code="$(curl -sS \
            --proto '=https' --proto-redir '=https' --max-redirs 0 \
            --tlsv1.2 \
            --connect-timeout 30 --max-time "$MAX_TIME" \
            --max-filesize "$MAX_RESPONSE_BYTES" \
            -A "$USER_AGENT" \
            -D "$headers" \
            -o "$out" \
            -w '%{http_code}' \
            --url "$url" 2>"$err_file")"; then
            rc=0
        else
            rc=$?
        fi
        LAST_REQUEST_SECONDS="$SECONDS"

        if [ "$rc" -eq 0 ] && [ "$code" = "200" ]; then
            if [ ! -f "$out" ]; then
                echo "   FAIL: curl returned HTTP 200 but wrote no body" >&2
                return 1
            fi
            actual_size="$(file_size "$out")"
            if [ "$actual_size" -gt "$MAX_RESPONSE_BYTES" ]; then
                rm -f -- "$out" "$headers" "$err_file"
                echo "   FAIL: response is $actual_size bytes, limit is $MAX_RESPONSE_BYTES" >&2
                return 1
            fi
            ctype="$(tr -d '\r' < "$headers" \
                | awk -F': ' 'tolower($1)=="content-type"{print tolower($2)}' \
                | tail -n 1)"
            case "$ctype" in
                application/json*)
                    ;;
                *)
                    rm -f -- "$out" "$headers" "$err_file"
                    echo "   FAIL: unexpected Content-Type '$ctype' (expected application/json)" >&2
                    return 1 ;;
            esac
            rm -f -- "$headers" "$err_file"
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
                408|429|500|502|503|504)
                    retryable=1 ;;
                *)
                    retryable=0 ;;
            esac
        fi

        if [ "$retryable" -eq 1 ] && [ "$attempt" -lt "$ATTEMPTS" ]; then
            delay=$((BACKOFF_BASE * (1 << (attempt - 1))))
            retry_after=""
            if [ -f "$headers" ]; then
                retry_after="$(tr -d '\r' < "$headers" \
                    | awk -F': ' 'tolower($1)=="retry-after"{print $2}' \
                    | tail -n 1 | tr -d '[:space:]')"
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
            # Spread retries with bounded non-negative jitter (0..2 s) and
            # keep the capped delay used for Retry-After as well.
            jitter=$((RANDOM % 3))
            delay=$((delay + jitter))
            if [ "$delay" -gt 300 ]; then
                delay=300
            fi
            if [ "$delay" -lt 0 ]; then
                delay=0
            fi
            echo "   retry $attempt/$ATTEMPTS after $reason; waiting ${delay}s" >&2
            if [ "$delay" -gt 0 ]; then
                sleep "$delay"
            fi
            attempt=$((attempt + 1))
            continue
        fi

        rm -f -- "$out" "$headers" "$err_file"
        echo "   FAIL: $reason" >&2
        return 1
    done
    return 1
}

# --- Process one request and all of its sequential chunks -------------------
process_request() {
    local user_command="$1"
    local plan label="" spec="" row kind idx start_time stop_time start_jd stop_jd query url
    local dir dir_real bsp json sha_file json_part bsp_part digest cached
    local -a chunk_rows=()

    plan="$(py_run plan "$user_command" "$NAME" "$START" "$STOP" "$START_JD" "$STOP_JD" \
        "$CHUNK_YEARS" "$MAX_SPAN_YEARS" "$OVERLAP_DAYS" \
        "$CENTER_PARAM" "$CENTER_ID" "$FRAME_ID")"

    while IFS=$'\t' read -r kind f1 f2 f3 f4 f5 f6 f7; do
        case "$kind" in
            LABEL) label="$f1" ;;
            SPEC) spec="$f1" ;;
            CHUNK)
                row="$kind"$'\t'"$f1"$'\t'"$f2"$'\t'"$f3"$'\t'"$f4"$'\t'"$f5"$'\t'"$f6"$'\t'"$f7"
                chunk_rows+=("$row") ;;
            "") ;;
            *) echo "error: internal plan parse error" >&2; exit 1 ;;
        esac
    done <<< "$plan"

    [ -n "$label" ] || { echo "error: internal error: no label" >&2; exit 1; }
    [ -n "$spec" ] || { echo "error: internal error: no command spec" >&2; exit 1; }
    [ "${#chunk_rows[@]}" -gt 0 ] || { echo "error: no chunks planned" >&2; exit 1; }

    if [ "$DRY_RUN" -eq 1 ]; then
        echo "dry-run: command=$spec label=$label"
        for row in "${chunk_rows[@]}"; do
            IFS=$'\t' read -r kind idx start_time stop_time start_jd stop_jd query url <<< "$row"
            echo "chunk $idx: hard=no network call"
            echo "  COMMAND='$spec' CENTER='$CENTER_PARAM' START_TIME='$start_time' STOP_TIME='$stop_time'"
            echo "  request_jd=$start_jd..$stop_jd"
            echo "  url=$url"
        done
        return 0
    fi

    dir="$DEST_REAL/$label"
    if [ -L "$dir" ]; then
        echo "error: destination directory is a symlink: $dir" >&2
        exit 2
    fi
    mkdir -p -- "$dir"
    dir_real="$(py_run realpath "$dir")"
    case "$dir_real" in
        "$DEST_REAL"/*) ;;
        *) echo "error: destination escapes cache dir: $dir_real" >&2; exit 2 ;;
    esac

    echo "== Horizons SPK: $spec =="
    echo "target dir: $dir_real"
    echo "center: $CENTER_ID frame: $FRAME_ID chunk years: $CHUNK_YEARS max span: $MAX_SPAN_YEARS"
    echo "SEQUENTIAL requests only; keep fetched files outside the repository."

    for row in "${chunk_rows[@]}"; do
        IFS=$'\t' read -r kind idx start_time stop_time start_jd stop_jd query url <<< "$row"
        bsp="$dir_real/chunk-$idx.bsp"
        json="$dir_real/chunk-$idx.json"
        sha_file="$bsp.sha256"
        json_part="$json.part"
        bsp_part="$bsp.part"
        cached=0

        if [ "$FORCE" -eq 0 ] && [ -f "$bsp" ] && [ -f "$json" ] && [ -f "$sha_file" ]; then
            if py_run verify-chunk "$bsp" "$json" "$sha_file" \
                "$CENTER_ID" "$FRAME_ID" "$ALLOW_OTHER" \
                "$MAX_RESPONSE_BYTES" "$MAX_DECODED_BYTES" \
                "$start_jd" "$stop_jd" >/dev/null 2>&1; then
                cached=1
                echo "-- chunk-$idx (cached: $start_time .. $stop_time)"
            else
                echo "-- chunk-$idx (cached files invalid/stale; refetching)"
            fi
        fi

        if [ "$cached" -eq 0 ]; then
            echo "-- chunk-$idx fetch $start_time .. $stop_time"
            rm -f -- "$json_part" "$bsp_part"
            if ! fetch_json "$url" "$json_part"; then
                rm -f -- "$json_part" "$bsp_part"
                echo "error: failed to fetch chunk $idx for $spec" >&2
                exit 1
            fi
            if ! py_run extract "$json_part" "$bsp_part" \
                "$CENTER_ID" "$FRAME_ID" "$ALLOW_OTHER" \
                "$MAX_RESPONSE_BYTES" "$MAX_DECODED_BYTES" \
                "$start_jd" "$stop_jd"; then
                rm -f -- "$json_part" "$bsp_part"
                echo "error: chunk $idx failed validation" >&2
                exit 1
            fi
            if ! sync -- "$json_part" "$bsp_part" 2>/dev/null; then
                sync
            fi
            mv -f -- "$bsp_part" "$bsp"
            mv -f -- "$json_part" "$json"
            digest="$(sha256_of "$bsp")"
            printf '%s  %s\n' "$digest" "chunk-$idx.bsp" \
                > "$sha_file.tmp.$$"
            mv -f -- "$sha_file.tmp.$$" "$sha_file"
            echo "   ok: chunk-$idx.bsp ($(file_size "$bsp") bytes, sha256 $digest)"
        fi
    done

    if ! py_run manifest "$dir_real" "$API_URL" "$SCRIPT_VERSION" "$USER_AGENT" \
        "$user_command" "$spec" "$CENTER_PARAM" "$CENTER_ID" "$FRAME_ID" \
        "$ALLOW_OTHER" "$MAX_RESPONSE_BYTES" "$MAX_DECODED_BYTES" \
        "$NAME" "$plan"; then
        echo "error: failed to write manifest for $spec" >&2
        exit 1
    fi
}

for request in "${REQUESTS[@]}"; do
    process_request "$request"
done

if [ "$DRY_RUN" -eq 0 ]; then
    echo "done: fetched files are in $DEST_REAL (outside the repository)"
    echo "note: conversion is a separate step: cargo xtask spk convert --raw <chunk-*.bsp> --out <file>.octant"
fi
