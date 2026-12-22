#!/usr/bin/env bash
#
# fetch-lunar-pck.sh — fetch-only downloader for lunar libration PCK files.
#
# This script downloads DAF/PCK binary kernels (.bpc) and their SPICE frame
# kernels (.tf) from a hard-coded HTTPS allowlist into a cache directory OUTSIDE
# the git repository. Nothing fetched here is committed, vendored, packaged or
# redistributed; the Rust crates never access the network.
#
# Allowlist (pinned size + SHA-256):
#   epm2021 (IAA RAS EPM2021):
#     moonlibr_epm2021.bpc  11,985,920 B
#       https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE/moonlibr_epm2021.bpc
#     moonlibr_epm2021.tf   2,290 B
#       https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE/moonlibr_epm2021.tf
#   inpop21a-m100 (IMCCE INPOP21a, +/-100 yr archive):
#     inpop21a_TDB_m100_p100_spice.tar.gz  24,194,181 B
#       https://ftp.imcce.fr/pub/ephem/planets/inpop21a/inpop21a_TDB_m100_p100_spice.tar.gz
#     -> extracts inpop21a_TDB_m100_p100_spice.bpc (2,400,256 B)
#        and inpop21a_TDB_m100_p100_spice.tf (541 B)
#   naif-de421 (optional NAIF reference kernel):
#     moon_pa_de421_1900-2050.bpc  1,770,496 B
#       https://naif.jpl.nasa.gov/pub/naif/generic_kernels/pck/moon_pa_de421_1900-2050.bpc
#
# EPM2021H (~852 MiB .bpc) and INPOP21a m1000 (~24 MiB .bpc) are NOT fetched by
# this script; fetch those manually if needed.
#
# Terms of use:
#   * EPM2021: IAA RAS Terms of Use — scientific use with attribution and
#     acknowledgement of the EPM project; do not redistribute the kernels.
#   * INPOP21a: IMCCE Legal Notice — reproduction and commercial/professional
#     use require prior authorisation from IMCCE; local fetch-only use.
#   * NAIF DE421: NASA/JPL public data; local reference tests only, never in an
#     Octant release archive or crate.
#   --accept-license is required before any real download. Data stays local.
#
# TLS policy (mirrors scripts/fetch-numerical-sources.sh):
#   * ftp.imcce.fr and naif.jpl.nasa.gov: verified TLS only (no -k);
#   * ftp.iaaras.ru: verified TLS first; on a TLS failure (or when
#     OCTANT_FETCH_INSECURE_TLS=1) retried once with `curl -k` and an explicit
#     stderr warning, recorded as tls_mode = "insecure-fallback" in manifest.json.
#     Size and pinned SHA-256 are always verified.
#
# Usage:
#   scripts/fetch-lunar-pck.sh [--dest DIR] --accept-license \
#       [--source epm|inpop|naif|all] [--force] [--dry-run]
#   scripts/fetch-lunar-pck.sh --dry-run [--dest DIR] [--source ...]
#   scripts/fetch-lunar-pck.sh --help
#
# Defaults:
#   --dest   $OCTANT_PCK_CACHE, else ~/.cache/octant-pck (or /tmp/octant-pck)
#   --source all (epm + inpop + naif); --source may be repeated or given
#            as epm|epm2021, inpop|inpop21a-m100, naif|naif-de421, all
#
# Cache layout (all atomically written via .part + fsync + rename):
#   DEST/moonlibr_epm2021.bpc, DEST/moonlibr_epm2021.tf
#   DEST/inpop21a_TDB_m100_p100_spice.tar.gz
#   DEST/inpop21a_TDB_m100_p100_spice.bpc, DEST/inpop21a_TDB_m100_p100_spice.tf
#   DEST/moon_pa_de421_1900-2050.bpc (if --source naif/all)
#   DEST/SHA256SUMS, DEST/SHA256SUMS.pck
#   DEST/manifest.json  (schema 1; usable as --source-manifest for xtask pck)
#
# Env:
#   OCTANT_PCK_CACHE                default destination cache directory
#   OCTANT_FETCH_MAX_TIME           curl --max-time per request (3600)
#   OCTANT_LUNAR_PCK_ATTEMPTS       download attempts incl. retries (3)
#   OCTANT_LUNAR_PCK_BACKOFF        initial retry backoff seconds (2)
#   OCTANT_FETCH_CONTACT            optional contact appended to User-Agent
#   OCTANT_FETCH_INSECURE_TLS=1     EPM host only: skip verified TLS attempt
#   SOURCE_DATE_EPOCH               fixes manifest fetched_at for repro
#
set -euo pipefail

SCRIPT_VERSION="1.0.0"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd -P)"

DEST="${OCTANT_PCK_CACHE:-}"
if [ -z "$DEST" ]; then
    if [ -n "${HOME:-}" ]; then
        DEST="$HOME/.cache/octant-pck"
    else
        DEST="/tmp/octant-pck"
    fi
fi

MAX_TIME="${OCTANT_FETCH_MAX_TIME:-3600}"
ATTEMPTS="${OCTANT_LUNAR_PCK_ATTEMPTS:-3}"
BACKOFF_BASE="${OCTANT_LUNAR_PCK_BACKOFF:-2}"

SELECT_EPM=0
SELECT_INPOP=0
SELECT_NAIF=0
SELECTED_ANY=0
FORCE=0
DRY_RUN=0
ACCEPT_LICENSE=0

EPM_BPC_FILE="moonlibr_epm2021.bpc"
EPM_BPC_URL="https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE/$EPM_BPC_FILE"
EPM_BPC_BYTES=11985920
EPM_BPC_SHA="20c5408c6dba6dda56d320b3b70cfa3bdda7a9cbd01498a9672477b0d4efd56b"
EPM_TF_FILE="moonlibr_epm2021.tf"
EPM_TF_URL="https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE/$EPM_TF_FILE"
EPM_TF_BYTES=2290
EPM_TF_SHA="11c1c3567bd546a44752ab89b1186b0dc2dcef37570ff84d866913d2655edb6a"
EPM_LICENSE="IAA RAS Terms of Use: scientific use with attribution and acknowledgement of EPM; do not redistribute. Fetch-only: keep outside the repository."

INPOP_ARCHIVE_FILE="inpop21a_TDB_m100_p100_spice.tar.gz"
INPOP_ARCHIVE_URL="https://ftp.imcce.fr/pub/ephem/planets/inpop21a/$INPOP_ARCHIVE_FILE"
INPOP_ARCHIVE_BYTES=24194181
INPOP_ARCHIVE_SHA="63502ef870a173e6573ad41a85d946d2d9e23a73fb66ca51bab1410aac9e7673"
INPOP_BPC_FILE="inpop21a_TDB_m100_p100_spice.bpc"
INPOP_BPC_BYTES=2400256
INPOP_BPC_SHA="b672da760cb286306f997052e88c189cc0244df703cd500d3be5eb79b1eebd15"
INPOP_TF_FILE="inpop21a_TDB_m100_p100_spice.tf"
INPOP_TF_BYTES=541
INPOP_TF_SHA="6d99a05b62d9a8d7290c92cfcf541ebd4e295f1494e8b455a91dedd44ffed354"
INPOP_LICENSE="IMCCE Legal Notice: reproduction and commercial/professional use require prior authorisation; local fetch-only use; do not redistribute."

NAIF_BPC_FILE="moon_pa_de421_1900-2050.bpc"
NAIF_BPC_URL="https://naif.jpl.nasa.gov/pub/naif/generic_kernels/pck/$NAIF_BPC_FILE"
NAIF_BPC_BYTES=1770496
NAIF_BPC_SHA="656f90616403d75a75f0cd6c8830fc5b44f8cb4facb5ccb8915e752b397520cf"
NAIF_LICENSE="NASA/JPL NAIF public data: local reference tests only; do not commit, vendor or redistribute in Octant archives."

usage() {
    sed -n '2,71p' "$0" | sed 's/^# \{0,1\}//'
}

die() {
    echo "error: $*" >&2
    exit 2
}

add_source() {
    case "$1" in
        epm|epm2021)
            SELECT_EPM=1; SELECTED_ANY=1 ;;
        inpop|inpop21a|inpop21a-m100)
            SELECT_INPOP=1; SELECTED_ANY=1 ;;
        naif|naif-de421)
            SELECT_NAIF=1; SELECTED_ANY=1 ;;
        all)
            SELECT_EPM=1; SELECT_INPOP=1; SELECT_NAIF=1; SELECTED_ANY=1 ;;
        *)
            die "unknown --source '$1' (accepted: epm, inpop, naif, all)" ;;
    esac
}

while [ $# -gt 0 ]; do
    case "$1" in
        --dest)
            [ $# -ge 2 ] || die "--dest requires a directory"
            DEST="$2"; shift 2 ;;
        --source)
            [ $# -ge 2 ] || die "--source requires epm|inpop|naif|all"
            add_source "$2"; shift 2 ;;
        --force|--overwrite)
            FORCE=1; shift ;;
        --dry-run)
            DRY_RUN=1; shift ;;
        --accept-license)
            ACCEPT_LICENSE=1; shift ;;
        -h|--help)
            usage; exit 0 ;;
        *)
            echo "error: unknown argument '$1'" >&2
            usage >&2
            exit 2 ;;
    esac
done

if [ "$SELECTED_ANY" -eq 0 ]; then
    SELECT_EPM=1
    SELECT_INPOP=1
    SELECT_NAIF=1
fi

for value in "$MAX_TIME" "$ATTEMPTS" "$BACKOFF_BASE"; do
    [[ "$value" =~ ^[0-9]+$ ]] || die "expected a non-negative integer, got '$value'"
done
[ "$ATTEMPTS" -ge 1 ] || die "OCTANT_LUNAR_PCK_ATTEMPTS must be >= 1"

if [ "$DRY_RUN" -eq 0 ] && [ "$ACCEPT_LICENSE" -eq 0 ]; then
    echo "error: downloading lunar PCK files requires --accept-license" >&2
    echo "       EPM2021: IAA RAS Terms of Use; INPOP21a: IMCCE Legal Notice;" >&2
    echo "       NAIF DE421: NASA/JPL public data. Fetch-only: data stays outside git." >&2
    echo "       Use --dry-run to preview the plan and license notices without network." >&2
    exit 2
fi

command -v python3 >/dev/null 2>&1 || die "python3 is required"
if [ "$DRY_RUN" -eq 0 ]; then
    for tool in curl sha256sum stat mv mkdir sync; do
        command -v "$tool" >/dev/null 2>&1 || die "$tool is required"
    done
fi

USER_AGENT="octant/$SCRIPT_VERSION (fetch-lunar-pck; +https://github.com/ivlev-dev/Octant"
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
#   realpath      canonical path
#   old-tls       read tls_mode from an existing manifest.json source entry
#   commit        fsync + atomic rename of a verified temporary file
#   extract-inpop validate archive members and atomically extract only .bpc/.tf
#   manifest      verify files and atomically write SHA256SUMS(.pck) + manifest
# ---------------------------------------------------------------------------
py_run() {
    python3 - "$@" <<'PY'
import datetime
import hashlib
import json
import os
import sys
import tarfile
import tempfile


class UserError(Exception):
    pass


def fail(message):
    raise UserError(message)


def sha256_file(path, limit):
    digest = hashlib.sha256()
    total = 0
    with open(path, "rb") as handle:
        while True:
            block = handle.read(1024 * 1024)
            if not block:
                break
            total += len(block)
            if total > limit:
                fail(f"file '{path}' exceeds limit {limit} bytes")
            digest.update(block)
    return digest.hexdigest(), total


def atomic_write(path, payload, mode=0o644):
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


def mode_realpath(args):
    if len(args) != 1:
        fail("realpath expects one argument")
    print(os.path.realpath(args[0]))


def mode_old_tls(args):
    if len(args) != 2:
        fail("old-tls expects DEST SOURCE")
    dest, source = args
    path = os.path.join(dest, "manifest.json")
    try:
        with open(path, "rb") as handle:
            raw = handle.read(4 * 1024 * 1024 + 1)
    except OSError as exc:
        fail(
            f"cannot read '{path}' to determine tls_mode for cached source "
            f"'{source}': {exc}; rerun with --force to download again"
        )
    if len(raw) > 4 * 1024 * 1024:
        fail(
            f"'{path}' exceeds the 4 MiB manifest limit; cannot determine "
            f"tls_mode for cached source '{source}'; rerun with --force"
        )
    try:
        manifest = json.loads(raw.decode("utf-8"))
    except Exception as exc:
        fail(
            f"cannot parse '{path}' to determine tls_mode for cached source "
            f"'{source}': {exc}; rerun with --force to download again"
        )
    if not isinstance(manifest, dict):
        fail(f"'{path}' is not a JSON object; rerun with --force to download again")
    sources = manifest.get("sources")
    if not isinstance(sources, dict):
        fail(
            f"'{path}' has no 'sources' object; cannot determine tls_mode for "
            f"cached source '{source}'; rerun with --force"
        )
    entry = sources.get(source)
    if not isinstance(entry, dict):
        fail(
            f"'{path}' has no source entry '{source}'; cannot determine "
            f"tls_mode for cached source; rerun with --force"
        )
    value = entry.get("tls_mode")
    if value not in ("verified", "insecure-fallback"):
        fail(
            f"'{path}' source '{source}' has invalid tls_mode {value!r}; "
            "rerun with --force to download again"
        )
    print(value)


def mode_commit(args):
    if len(args) != 2:
        fail("commit expects SRC DST")
    src, dst = args
    parent = os.path.dirname(os.path.abspath(dst))
    try:
        with open(src, "rb") as handle:
            os.fsync(handle.fileno())
    except OSError:
        pass
    os.replace(src, dst)
    try:
        dir_fd = os.open(parent, os.O_RDONLY)
        try:
            os.fsync(dir_fd)
        finally:
            os.close(dir_fd)
    except OSError:
        pass


def mode_extract_inpop(args):
    if len(args) != 8:
        fail("extract-inpop expects ARCHIVE DEST BPC_NAME BPC_BYTES BPC_SHA TF_NAME TF_BYTES TF_SHA")
    archive, dest, bpc_name, bpc_bytes, bpc_sha, tf_name, tf_bytes, tf_sha = args
    expected = {
        bpc_name: (int(bpc_bytes), bpc_sha),
        tf_name: (int(tf_bytes), tf_sha),
    }
    for name in expected:
        if "/" in name or "\\" in name or name in (".", "..") or "\x00" in name:
            fail("unsafe expected member name")
    if not os.path.isfile(archive) or os.path.islink(archive):
        fail(f"archive '{archive}' is missing or not a regular file")
    os.makedirs(dest, exist_ok=True)
    found = {}
    temps = {}
    try:
        with tarfile.open(archive, mode="r:gz") as tar:
            for member in tar:
                name = member.name
                if name not in expected:
                    continue
                if name in found:
                    fail(f"duplicate archive member '{name}'")
                if not member.isfile():
                    fail(f"archive member '{name}' is not a regular file")
                size, sha = expected[name]
                if member.size != size:
                    fail(f"archive member '{name}' size {member.size} != expected {size}")
                source = tar.extractfile(member)
                if source is None:
                    fail(f"cannot read archive member '{name}'")
                fd, temp = tempfile.mkstemp(prefix=".part-", dir=dest)
                temps[name] = temp
                digest = hashlib.sha256()
                total = 0
                with os.fdopen(fd, "wb") as out:
                    while True:
                        block = source.read(1024 * 1024)
                        if not block:
                            break
                        total += len(block)
                        if total > size:
                            fail(f"archive member '{name}' exceeds expected size {size}")
                        digest.update(block)
                        out.write(block)
                    out.flush()
                    os.fsync(out.fileno())
                if total != size:
                    fail(f"archive member '{name}' short read: {total} != {size}")
                if digest.hexdigest() != sha:
                    fail(f"archive member '{name}' SHA-256 mismatch")
                os.chmod(temp, 0o644)
                found[name] = (total, digest.hexdigest())
        for name in expected:
            if name not in found:
                fail(f"archive is missing expected member '{name}'")
        for name, temp in temps.items():
            target = os.path.join(dest, name)
            os.replace(temp, target)
            temps[name] = None
        try:
            dir_fd = os.open(dest, os.O_RDONLY)
            try:
                os.fsync(dir_fd)
            finally:
                os.close(dir_fd)
        except OSError:
            pass
        for name in (bpc_name, tf_name):
            total, digest = found[name]
            print(f"extracted {name} bytes={total} sha256={digest}")
    finally:
        for temp in temps.values():
            if temp:
                try:
                    os.unlink(temp)
                except OSError:
                    pass


def mode_manifest(args):
    if len(args) != 3:
        fail("manifest expects DEST FETCHED_AT ROWS")
    dest, fetched_at, rows_text = args
    rows = []
    for line in rows_text.splitlines():
        if not line:
            continue
        fields = line.split("\t")
        if len(fields) != 22:
            fail(f"internal error: manifest row has {len(fields)} fields")
        rows.append(fields)
    if not rows:
        fail("no sources were fetched")
    sources = {}
    files = []
    upstream_hashes = []
    licenses = []
    any_insecure = False
    names = []
    for fields in rows:
        (
            source,
            label,
            pck_type,
            class_id,
            body_id,
            coverage_start,
            coverage_end,
            bpc_file,
            bpc_url,
            bpc_bytes,
            bpc_sha,
            tf_file,
            tf_url,
            tf_bytes,
            tf_sha,
            archive_file,
            archive_url,
            archive_bytes,
            archive_sha,
            license_text,
            tls_mode,
            source_fetched_at,
        ) = fields
        if tls_mode not in ("verified", "insecure-fallback"):
            fail(f"internal error: invalid tls_mode '{tls_mode}'")
        if tls_mode == "insecure-fallback":
            any_insecure = True
        names.append(source)
        if license_text not in licenses:
            licenses.append(license_text)

        def verified_entry(rel_file, url, size_text, sha):
            if not rel_file:
                return None
            path = os.path.join(dest, rel_file)
            if not os.path.isfile(path) or os.path.islink(path):
                fail(f"missing or non-regular file '{rel_file}' in cache")
            size = int(size_text)
            digest, actual = sha256_file(path, size)
            if actual != size:
                fail(f"file '{rel_file}' size {actual} != expected {size}")
            if digest != sha:
                fail(f"file '{rel_file}' SHA-256 mismatch")
            entry = {
                "source": source,
                "file": rel_file,
                "url": url or None,
                "bytes": actual,
                "sha256": digest,
                "tls_mode": tls_mode,
                "license": license_text,
            }
            files.append(entry)
            if digest not in upstream_hashes:
                upstream_hashes.append(digest)
            return entry

        bpc_entry = verified_entry(bpc_file, bpc_url, bpc_bytes, bpc_sha)
        tf_entry = verified_entry(tf_file, tf_url, tf_bytes, tf_sha) if tf_file else None
        archive_entry = (
            verified_entry(archive_file, archive_url, archive_bytes, archive_sha)
            if archive_file
            else None
        )
        start_et = float(coverage_start)
        end_et = float(coverage_end)
        source_entry = {
            "name": label,
            "source_url": bpc_url,
            "sha256": bpc_sha,
            "bytes": int(bpc_bytes),
            "file": bpc_file,
            "pck_type": int(pck_type),
            "class_id": int(class_id),
            "body_id": int(body_id),
            "coverage": {
                "start_et": start_et,
                "end_et": end_et,
                "start_jd": 2451545.0 + start_et / 86400.0,
                "end_jd": 2451545.0 + end_et / 86400.0,
            },
            "license": license_text,
            "tls_mode": tls_mode,
            "fetched_at": source_fetched_at,
            "files": [bpc_entry] if bpc_entry is not None else [],
        }
        if tf_entry is not None:
            source_entry["tf_file"] = tf_entry["file"]
            source_entry["tf_url"] = tf_entry["url"]
            source_entry["tf_bytes"] = tf_entry["bytes"]
            source_entry["tf_sha256"] = tf_entry["sha256"]
            source_entry["files"].append(tf_entry)
        if archive_entry is not None:
            source_entry["archive"] = archive_entry
            source_entry["files"].append(archive_entry)
        sources[source] = source_entry

    manifest = {
        "schema": 1,
        "source": " + ".join(sources[source]["name"] for source in names),
        "generator": "scripts/fetch-lunar-pck.sh",
        "script_version": "1.0.0",
        "license": " | ".join(licenses),
        "fetched_at": fetched_at,
        "tls_mode": "insecure-fallback" if any_insecure else "verified",
        "upstream_sha256": upstream_hashes,
        "files": files,
        "sources": sources,
    }
    if len(rows) == 1:
        only = sources[names[0]]
        manifest["source_url"] = only["source_url"]
        manifest["sha256"] = only["sha256"]
        manifest["bytes"] = only["bytes"]
        manifest["pck_type"] = only["pck_type"]
        manifest["class_id"] = only["class_id"]
        manifest["body_id"] = only["body_id"]
        manifest["coverage"] = only["coverage"]
        if "tf_sha256" in only:
            manifest["tf_sha256"] = only["tf_sha256"]

    sums_lines = []
    for entry in sorted(files, key=lambda item: item["file"]):
        sums_lines.append(f"{entry['sha256']}  {entry['file']}")
    sums_payload = ("\n".join(sums_lines) + "\n").encode("ascii")
    atomic_write(os.path.join(dest, "SHA256SUMS"), sums_payload)
    atomic_write(os.path.join(dest, "SHA256SUMS.pck"), sums_payload)
    manifest_payload = (
        json.dumps(manifest, indent=2, sort_keys=True, ensure_ascii=False) + "\n"
    ).encode("utf-8")
    atomic_write(os.path.join(dest, "manifest.json"), manifest_payload)
    print(
        "manifest: "
        f"{os.path.join(dest, 'manifest.json')} sources={len(sources)} "
        f"files={len(files)} tls_mode={manifest['tls_mode']}"
    )


MODES = {
    "realpath": mode_realpath,
    "old-tls": mode_old_tls,
    "commit": mode_commit,
    "extract-inpop": mode_extract_inpop,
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
    except (OSError, ValueError, KeyError, tarfile.TarError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        sys.exit(2)


if __name__ == "__main__":
    main()
PY
}

# ---------------------------------------------------------------------------
# Destination guard: never write into any git repository or worktree.
# ---------------------------------------------------------------------------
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

REPO_TOP="$(git -C "$REPO_ROOT" rev-parse --show-toplevel 2>/dev/null || printf '%s' "$REPO_ROOT")"
DEST_REAL="$(py_run realpath "$DEST")"
for root in "$REPO_ROOT" "$REPO_TOP"; do
    case "$DEST_REAL" in
        "$root"|"$root"/*)
            die "refusing to write inside the repository: $DEST_REAL (use a cache outside the repo)" ;;
    esac
done
if is_in_git_repo "$DEST_REAL"; then
    die "refusing to write inside a git repository: $DEST_REAL (use a cache outside the repo)"
fi
case "$DEST_REAL" in
    */.git|*/.git/*)
        die "refusing to write inside .git: $DEST_REAL" ;;
esac
if [ -L "$DEST" ]; then
    die "--dest must not be a symlink: $DEST"
fi
if [ -e "$DEST_REAL" ] && [ ! -d "$DEST_REAL" ]; then
    die "--dest exists and is not a directory: $DEST_REAL"
fi

# ---------------------------------------------------------------------------
# License notices.
# ---------------------------------------------------------------------------
notice_epm() {
    cat <<'EOF'
== EPM2021 lunar libration PCK (IAA RAS) ====================================
Source: https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE/
Terms:  IAA RAS Terms of Use — scientific use is allowed with attribution and
  acknowledgement of the EPM project and its publications. Do not redistribute
  the kernels as part of Octant or any other product.
  FETCH-ONLY: keep these files outside the repository; do not commit, vendor,
  package or ship them in release archives. Use them locally with
  `cargo xtask pck convert` and remove the cache when no longer needed.
EOF
}

notice_inpop() {
    cat <<'EOF'
== INPOP21a m100 lunar libration PCK (IMCCE / Observatoire de Paris) ========
Source: https://ftp.imcce.fr/pub/ephem/planets/inpop21a/
Terms:  https://www.imcce.fr/mentions-legales
  Use of these data is subject to the IMCCE Legal Notice. Reproduction and
  commercial/professional use require prior authorisation from IMCCE.
  FETCH-ONLY: keep these files outside the repository; do not commit, vendor,
  package or redistribute them. Only the .bpc/.tf members are extracted from
  the official archive; the archive itself is kept locally for verification.
EOF
}

notice_naif() {
    cat <<'EOF'
== NAIF DE421 lunar PCK (NASA/JPL) ==========================================
Source: https://naif.jpl.nasa.gov/pub/naif/generic_kernels/pck/
Terms:  NASA/JPL public data; for local reference tests only. Do not commit,
  vendor, bundle or redistribute in Octant crates or release archives.
EOF
}

if [ "$SELECT_EPM" -eq 1 ]; then notice_epm; fi
if [ "$SELECT_INPOP" -eq 1 ]; then notice_inpop; fi
if [ "$SELECT_NAIF" -eq 1 ]; then notice_naif; fi

if [ "$DRY_RUN" -eq 1 ]; then
    echo "dry-run: destination: $DEST_REAL (no network, no files written)"
    if [ "$SELECT_EPM" -eq 1 ]; then
        echo "dry-run: epm2021 GET $EPM_BPC_URL -> $DEST_REAL/$EPM_BPC_FILE ($EPM_BPC_BYTES bytes, sha256 $EPM_BPC_SHA)"
        echo "dry-run: epm2021 GET $EPM_TF_URL -> $DEST_REAL/$EPM_TF_FILE ($EPM_TF_BYTES bytes, sha256 $EPM_TF_SHA)"
    fi
    if [ "$SELECT_INPOP" -eq 1 ]; then
        echo "dry-run: inpop21a GET $INPOP_ARCHIVE_URL -> $DEST_REAL/$INPOP_ARCHIVE_FILE ($INPOP_ARCHIVE_BYTES bytes, sha256 $INPOP_ARCHIVE_SHA)"
        echo "dry-run: inpop21a extract $INPOP_BPC_FILE ($INPOP_BPC_BYTES bytes, sha256 $INPOP_BPC_SHA)"
        echo "dry-run: inpop21a extract $INPOP_TF_FILE ($INPOP_TF_BYTES bytes, sha256 $INPOP_TF_SHA)"
    fi
    if [ "$SELECT_NAIF" -eq 1 ]; then
        echo "dry-run: naif-de421 GET $NAIF_BPC_URL -> $DEST_REAL/$NAIF_BPC_FILE ($NAIF_BPC_BYTES bytes, sha256 $NAIF_BPC_SHA)"
    fi
    echo "dry-run: would write $DEST_REAL/SHA256SUMS, SHA256SUMS.pck and manifest.json"
    exit 0
fi

mkdir -p -- "$DEST_REAL"
DEST_REAL="$(py_run realpath "$DEST_REAL")"
for root in "$REPO_ROOT" "$REPO_TOP"; do
    case "$DEST_REAL" in
        "$root"|"$root"/*)
            die "refusing to write inside the repository: $DEST_REAL" ;;
    esac
done
if is_in_git_repo "$DEST_REAL"; then
    die "refusing to write inside a git repository: $DEST_REAL"
fi

# ---------------------------------------------------------------------------
# Download helpers.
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

curl_tls_retryable() {
    case "$1" in
        35|51|53|54|56|58|59|60|66|77|80) return 0 ;;
        *) return 1 ;;
    esac
}

# fetch_pinned URL DEST EXPECTED_BYTES EXPECTED_SHA ALLOW_EPM_FALLBACK SOURCE_KEY
# Downloads atomically into DEST.part; sets RESULT_TLS_MODE. Existing cached
# files with matching size and pinned SHA-256 are reused unless --force.
RESULT_TLS_MODE="verified"
fetch_pinned() {
    local url="$1" dest="$2" expected_bytes="$3" expected_sha="$4"
    local allow_fallback="$5" source_key="$6"
    local part="$dest.part"
    local attempt=1 use_insecure=0 rc=0 resume=()
    local delay jitter sha_ok=0

    if [ -L "$dest" ]; then
        die "refusing to write to symlinked destination file: $dest"
    fi
    if [ -L "$part" ]; then
        die "refusing to use symlinked partial file: $part"
    fi

    if [ "$FORCE" -eq 0 ] && verify_file "$dest" "$expected_bytes" "$expected_sha"; then
        echo "   cached $dest ($expected_bytes bytes, sha256 $expected_sha)"
        resolve_old_tls "$source_key" || return 1
        return 0
    fi

    if [ -f "$part" ]; then
        local partial_size
        partial_size="$(file_size "$part")"
        if [ "$partial_size" -eq "$expected_bytes" ] && verify_file "$part" "$expected_bytes" "$expected_sha"; then
            py_run commit "$part" "$dest" || return 1
            echo "   ok (completed partial, $expected_bytes bytes, sha256 $expected_sha)"
            resolve_old_tls "$source_key" || return 1
            return 0
        elif [ "$partial_size" -gt "$expected_bytes" ]; then
            echo "   discard oversized partial ($partial_size > $expected_bytes)" >&2
            rm -f -- "$part"
        fi
    fi

    if [ "$allow_fallback" -eq 1 ] && [ "${OCTANT_FETCH_INSECURE_TLS:-0}" = "1" ]; then
        echo "   warning: OCTANT_FETCH_INSECURE_TLS=1: TLS verification disabled for EPM host $url" >&2
        use_insecure=1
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
        local curl_args=(
            -fSs
            --proto '=https' --proto-redir '=https' --max-redirs 0
            --tlsv1.2 --connect-timeout 30 --max-time "$MAX_TIME"
            --max-filesize "$expected_bytes"
            -A "$USER_AGENT"
        )
        if [ -L "$part" ]; then
            die "refusing to use symlinked partial file: $part"
        fi
        echo "   fetch $url ($expected_bytes bytes)"
        rc=0
        if [ "$use_insecure" -eq 1 ]; then
            curl -k "${curl_args[@]}" "${resume[@]}" -o "$part" "$url" || rc=$?
        else
            curl "${curl_args[@]}" "${resume[@]}" -o "$part" "$url" || rc=$?
        fi
        if [ "$rc" -eq 0 ]; then
            if verify_file "$part" "$expected_bytes" "$expected_sha"; then
                py_run commit "$part" "$dest" || return 1
                if [ "$use_insecure" -eq 1 ]; then
                    RESULT_TLS_MODE="insecure-fallback"
                else
                    RESULT_TLS_MODE="verified"
                fi
                echo "   ok ($expected_bytes bytes, sha256 $expected_sha, tls_mode $RESULT_TLS_MODE)"
                return 0
            fi
            echo "   FAIL: downloaded file failed pinned size/SHA-256 check; removing partial" >&2
            rm -f -- "$part"
            return 1
        fi

        if [ "$rc" -eq 33 ] && [ "${#resume[@]}" -gt 0 ]; then
            rm -f -- "$part"
            continue
        fi

        if [ "$allow_fallback" -eq 1 ] && [ "$use_insecure" -eq 0 ] && curl_tls_retryable "$rc"; then
            echo "   warning: curl failed for $url (exit $rc); retrying with -k (TLS certificate verification disabled; size and pinned SHA-256 are still verified)" >&2
            use_insecure=1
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

combine_tls() {
    if [ "$1" = "insecure-fallback" ] || [ "$2" = "insecure-fallback" ]; then
        printf 'insecure-fallback'
    else
        printf 'verified'
    fi
}

resolve_old_tls() {
    local value
    if ! value="$(py_run old-tls "$DEST_REAL" "$1")"; then
        return 1
    fi
    RESULT_TLS_MODE="$value"
}

SOURCE_ROWS=""
append_source_row() {
    local IFS=$'\t'
    SOURCE_ROWS="${SOURCE_ROWS}$*"$'\n'
}

# ---------------------------------------------------------------------------
# Sources.
# ---------------------------------------------------------------------------
fetch_epm() {
    echo "source epm2021 -> $DEST_REAL"
    fetch_pinned "$EPM_BPC_URL" "$DEST_REAL/$EPM_BPC_FILE" \
        "$EPM_BPC_BYTES" "$EPM_BPC_SHA" 1 "epm2021" || return 1
    local bpc_tls="$RESULT_TLS_MODE"
    fetch_pinned "$EPM_TF_URL" "$DEST_REAL/$EPM_TF_FILE" \
        "$EPM_TF_BYTES" "$EPM_TF_SHA" 1 "epm2021" || return 1
    local tf_tls="$RESULT_TLS_MODE"
    local tls_mode
    tls_mode="$(combine_tls "$bpc_tls" "$tf_tls")"
    append_source_row "epm2021" "IAA RAS EPM2021 lunar libration PCK" "20" "1800304" "301" "-6699844800" "6778555200" \
        "$EPM_BPC_FILE" "$EPM_BPC_URL" "$EPM_BPC_BYTES" "$EPM_BPC_SHA" \
        "$EPM_TF_FILE" "$EPM_TF_URL" "$EPM_TF_BYTES" "$EPM_TF_SHA" \
        "" "" "" "" "$EPM_LICENSE" "$tls_mode" "$FETCHED_AT"
}

fetch_inpop() {
    echo "source inpop21a-m100 -> $DEST_REAL"
    local bpc_path="$DEST_REAL/$INPOP_BPC_FILE"
    local tf_path="$DEST_REAL/$INPOP_TF_FILE"
    local tls_mode
    if [ "$FORCE" -eq 0 ] \
        && verify_file "$bpc_path" "$INPOP_BPC_BYTES" "$INPOP_BPC_SHA" \
        && verify_file "$tf_path" "$INPOP_TF_BYTES" "$INPOP_TF_SHA"; then
        echo "   cached $bpc_path ($INPOP_BPC_BYTES bytes, sha256 $INPOP_BPC_SHA)"
        echo "   cached $tf_path ($INPOP_TF_BYTES bytes, sha256 $INPOP_TF_SHA)"
        if ! tls_mode="$(py_run old-tls "$DEST_REAL" "inpop21a")"; then
            return 1
        fi
    else
        local archive_path="$DEST_REAL/$INPOP_ARCHIVE_FILE"
        fetch_pinned "$INPOP_ARCHIVE_URL" "$archive_path" \
            "$INPOP_ARCHIVE_BYTES" "$INPOP_ARCHIVE_SHA" 0 "inpop21a" || return 1
        local archive_tls="$RESULT_TLS_MODE"
        py_run extract-inpop "$archive_path" "$DEST_REAL" \
            "$INPOP_BPC_FILE" "$INPOP_BPC_BYTES" "$INPOP_BPC_SHA" \
            "$INPOP_TF_FILE" "$INPOP_TF_BYTES" "$INPOP_TF_SHA" || return 1
        if ! verify_file "$bpc_path" "$INPOP_BPC_BYTES" "$INPOP_BPC_SHA" \
            || ! verify_file "$tf_path" "$INPOP_TF_BYTES" "$INPOP_TF_SHA"; then
            die "extracted INPOP21a files failed pinned size/SHA-256 verification"
        fi
        tls_mode="$archive_tls"
    fi
    append_source_row "inpop21a" "IMCCE INPOP21a m100 lunar libration PCK" "2" "1900301" "301" "-3234816000" "3234816000" \
        "$INPOP_BPC_FILE" "$INPOP_ARCHIVE_URL" "$INPOP_BPC_BYTES" "$INPOP_BPC_SHA" \
        "$INPOP_TF_FILE" "" "$INPOP_TF_BYTES" "$INPOP_TF_SHA" \
        "$INPOP_ARCHIVE_FILE" "$INPOP_ARCHIVE_URL" "$INPOP_ARCHIVE_BYTES" "$INPOP_ARCHIVE_SHA" \
        "$INPOP_LICENSE" "$tls_mode" "$FETCHED_AT"
}

fetch_naif() {
    echo "source naif-de421 -> $DEST_REAL"
    fetch_pinned "$NAIF_BPC_URL" "$DEST_REAL/$NAIF_BPC_FILE" \
        "$NAIF_BPC_BYTES" "$NAIF_BPC_SHA" 0 "naif-de421" || return 1
    local tls_mode="$RESULT_TLS_MODE"
    append_source_row "naif-de421" "NAIF DE421 lunar PA PCK (reference)" "2" "31006" "301" "-3155716800" "1609416000" \
        "$NAIF_BPC_FILE" "$NAIF_BPC_URL" "$NAIF_BPC_BYTES" "$NAIF_BPC_SHA" \
        "" "" "" "" "" "" "" "" \
        "$NAIF_LICENSE" "$tls_mode" "$FETCHED_AT"
}

if [ "$SELECT_EPM" -eq 1 ]; then
    fetch_epm || die "failed to fetch EPM2021 lunar PCK"
fi
if [ "$SELECT_INPOP" -eq 1 ]; then
    fetch_inpop || die "failed to fetch INPOP21a lunar PCK"
fi
if [ "$SELECT_NAIF" -eq 1 ]; then
    fetch_naif || die "failed to fetch NAIF DE421 lunar PCK"
fi

py_run manifest "$DEST_REAL" "$FETCHED_AT" "$SOURCE_ROWS" || die "failed to write manifest"
