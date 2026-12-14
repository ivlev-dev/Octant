#!/usr/bin/env bash
# Verify a packaged Octant data archive without trusting its metadata.
#
#   ./scripts/verify-data.sh [--quiet] [archive]
#
# Default archive: dist/octant-data-v2.tar.zst.
#
# Checks performed:
#
#   1. the tar stream is well formed and decompresses cleanly;
#   2. the member set is exactly the expected one: five VSOP87 v1 containers,
#      elp82b.octant (v2), NOTICE, both PROVENANCE files, the two theory
#      manifests, the merged `manifest.toml` index and SHA256SUMS; no
#      fetch-only VSOP2013/VSOP2010/TOP2013/TOP2010 data;
#   3. every member is a regular file named without path separators, with mode
#      0644, uid/gid 0, mtime 0 and empty owner names (deterministic archive);
#   4. every digest in SHA256SUMS matches the archived bytes, and SHA256SUMS
#      lists exactly the ten payload files (seven containers, three manifests);
#   5. every `.octant` file has a valid header: magic, format version, header
#      length, endianness marker, 8-byte alignment, section-table bounds,
#      theory identifier and the payload SHA-256;
#   6. the merged `manifest.toml` agrees with the archived files (names, sizes,
#      digests, theory ids, container formats) when Python has `tomllib`;
#   7. the archive file itself is reported with its SHA-256.
#
# Only zstd, python3 and sha256sum are required. Nothing is written to disk.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

quiet=0
archive=""
usage() {
    echo "usage: $0 [--quiet] [archive]" >&2
}

for argument in "$@"; do
    case "$argument" in
        --quiet | -q) quiet=1 ;;
        -h | --help)
            echo "Verify a packaged Octant data archive (default: dist/octant-data-v2.tar.zst)."
            echo
            echo "usage: $0 [--quiet] [archive]"
            echo
            echo "  --quiet, -q   print only the final result"
            echo "  -h, --help    show this help"
            exit 0
            ;;
        -*)
            usage
            exit 2
            ;;
        *)
            if [[ -n "$archive" ]]; then
                usage
                exit 2
            fi
            archive="$argument"
            ;;
    esac
done

archive="${archive:-dist/octant-data-v2.tar.zst}"

for tool in python3 zstd sha256sum; do
    command -v "$tool" >/dev/null 2>&1 || {
        echo "error: $tool is required to verify the data archive" >&2
        exit 1
    }
done

[[ -f "$archive" ]] || {
    echo "error: $archive does not exist" >&2
    exit 1
}

python3 - "$archive" "$quiet" <<'PY'
import hashlib
import os
import struct
import subprocess
import sys
import tarfile

try:
    import tomllib
except ModuleNotFoundError:  # Python < 3.11: fall back to structural checks
    tomllib = None

archive_path = sys.argv[1]
quiet = sys.argv[2] == "1"

NOTICE = "NOTICE"
PROVENANCE = {"PROVENANCE-vsop87.md", "PROVENANCE-elp82b.md"}
MANIFESTS = {"manifest-vsop87.toml", "manifest-elp82b.toml"}
MERGED = "manifest.toml"
SUMS = "SHA256SUMS"
VSOP = [f"vsop87{letter}.octant" for letter in "abcde"]
CONTAINERS = set(VSOP) | {"elp82b.octant"}
DATASETS = {
    "vsop87a.octant": ("VSOP87A", 1, 1),
    "vsop87b.octant": ("VSOP87B", 2, 1),
    "vsop87c.octant": ("VSOP87C", 3, 1),
    "vsop87d.octant": ("VSOP87D", 4, 1),
    "vsop87e.octant": ("VSOP87E", 5, 1),
    "elp82b.octant": ("ELP2000-82B", 10, 2),
}
EXPECTED = {NOTICE, SUMS, MERGED} | PROVENANCE | MANIFESTS | CONTAINERS
FORBIDDEN = ("vsop2013", "vsop2010", "top2013", "top2010")

HEADER_LEN = 128
MAGIC = b"OCTANT\x00\x00"
ENDIANNESS = 0x01020304
V1_SECTION_LEN = 64
V2_SECTION_LEN = 112

def fail(message):
    print(f"error: {message}", file=sys.stderr)
    sys.exit(1)

def sha256(data):
    return hashlib.sha256(data).hexdigest()

def check_container(name, data):
    if len(data) < HEADER_LEN:
        fail(f"{name}: shorter than the 128-byte header")
    if data[:8] != MAGIC:
        fail(f"{name}: bad magic")
    version, header_len = struct.unpack_from("<HH", data, 8)
    (endianness,) = struct.unpack_from("<I", data, 12)
    (flags,) = struct.unpack_from("<I", data, 16)
    (theory_id,) = struct.unpack_from("<H", data, 20)
    (total_len,) = struct.unpack_from("<Q", data, 24)
    (table_offset,) = struct.unpack_from("<Q", data, 32)
    (table_len,) = struct.unpack_from("<Q", data, 40)
    (section_count,) = struct.unpack_from("<I", data, 48)
    payload_digest = data[56:88]
    (metadata_offset,) = struct.unpack_from("<Q", data, 88)
    (metadata_len,) = struct.unpack_from("<Q", data, 96)

    if header_len != HEADER_LEN:
        fail(f"{name}: header_len is {header_len}, expected 128")
    if endianness != ENDIANNESS:
        fail(f"{name}: bad endianness marker 0x{endianness:08x}")
    if flags & ~1:
        fail(f"{name}: reserved header flag bits are set: 0x{flags:08x}")
    if flags & 1 and metadata_len == 0:
        fail(f"{name}: metadata flag is set but metadata_len is 0")
    if total_len != len(data):
        fail(f"{name}: total_len {total_len} does not match file size {len(data)}")
    if total_len % 8 != 0:
        fail(f"{name}: total_len {total_len} is not a multiple of 8")
    if table_offset != HEADER_LEN:
        fail(f"{name}: section table offset {table_offset}")
    if section_count == 0:
        fail(f"{name}: no sections")
    record_len = {1: V1_SECTION_LEN, 2: V2_SECTION_LEN}.get(version)
    if record_len is None:
        fail(f"{name}: unsupported format version {version}")
    if table_len != record_len * section_count:
        fail(f"{name}: section table length {table_len} does not match {section_count} sections")
    terms_start = HEADER_LEN + table_len
    if terms_start > total_len:
        fail(f"{name}: section table runs past the file")
    if metadata_len == 0:
        if metadata_offset != 0:
            fail(f"{name}: metadata offset without metadata")
    else:
        if flags & 1 == 0:
            fail(f"{name}: metadata present but flag bit 0 is clear")
        if metadata_offset + metadata_len != total_len:
            fail(f"{name}: metadata does not end at total_len")
        if metadata_offset < terms_start or metadata_offset % 8 != 0:
            fail(f"{name}: metadata is not 8-aligned after the terms")

    actual = sha256(data[HEADER_LEN:total_len])
    if actual != payload_digest.hex():
        fail(f"{name}: payload SHA-256 {actual} does not match header")

    expected_version = 1 if name in VSOP else 2
    if version != expected_version:
        fail(f"{name}: format version {version}, expected {expected_version}")
    if name in VSOP:
        if theory_id not in (1, 2, 3, 4, 5):
            fail(f"{name}: unexpected VSOP87 theory_id {theory_id}")
    else:
        if theory_id != 10:
            fail(f"{name}: unexpected ELP2000-82B theory_id {theory_id}")

    if not quiet:
        print(f"  {name}: v{version}, theory {theory_id}, {section_count} sections, {len(data)} bytes")

process = subprocess.Popen(
    ["zstd", "-dc", "--", archive_path],
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
)
if process.stdout is None:
    fail("cannot read the zstd stream")

members = {}
sizes = {}
try:
    with tarfile.open(fileobj=process.stdout, mode="r|") as tar:
        for member in tar:
            name = member.name
            if not member.isfile():
                fail(f"{name}: not a regular file")
            if name != name.strip() or "/" in name or "\\" in name or name in (".", ".."):
                fail(f"unsafe member name {name!r}")
            if name in members:
                fail(f"duplicate member {name}")
            if any(word in name for word in FORBIDDEN):
                fail(f"{name}: fetch-only planetary data must not be archived")
            if member.mode != 0o644:
                fail(f"{name}: mode {member.mode:o}, expected 644")
            if member.uid != 0 or member.gid != 0:
                fail(f"{name}: uid/gid {member.uid}/{member.gid}, expected 0/0")
            if member.uname or member.gname:
                fail(f"{name}: owner names must be empty")
            if member.mtime != 0:
                fail(f"{name}: mtime {member.mtime}, expected 0")
            if member.size == 0:
                fail(f"{name}: empty file")
            extracted = tar.extractfile(member)
            if extracted is None:
                fail(f"{name}: cannot read the member")
            data = extracted.read()
            if len(data) != member.size:
                fail(f"{name}: truncated member")
            members[name] = data
            sizes[name] = len(data)
except (tarfile.TarError, EOFError) as error:
    fail(f"invalid tar stream: {error}")
finally:
    if process.stdout is not None:
        process.stdout.close()
    stderr = process.stderr.read().decode("utf-8", "replace") if process.stderr else ""
    code = process.wait()
    if code != 0:
        fail(f"zstd failed ({code}): {stderr.strip()}")

found = set(members)
if found != EXPECTED:
    missing = sorted(EXPECTED - found)
    extra = sorted(found - EXPECTED)
    fail(f"member set mismatch; missing {missing}, unexpected {extra}")

sums_text = members[SUMS].decode("ascii", "replace")
listed = {}
for line in sums_text.splitlines():
    if not line:
        continue
    parts = line.split("  ")
    if len(parts) != 2 or len(parts[0]) != 64 or any(c not in "0123456789abcdef" for c in parts[0]):
        fail(f"{SUMS}: malformed line {line!r}")
    digest, name = parts
    if name in listed:
        fail(f"{SUMS}: duplicate entry {name}")
    listed[name] = digest
expected_payload = CONTAINERS | MANIFESTS | {MERGED}
if set(listed) != expected_payload:
    fail(f"{SUMS}: entries {sorted(listed)} do not match the payload set")
for name, digest in listed.items():
    actual = sha256(members[name])
    if actual != digest:
        fail(f"{name}: SHA-256 {actual} does not match {SUMS}")

for name in sorted(CONTAINERS):
    check_container(name, members[name])

for manifest in sorted(MANIFESTS):
    text = members[manifest].decode("utf-8", "replace")
    if "do not edit by hand" not in text:
        fail(f"{manifest}: does not look like a generated manifest")
    if not text.startswith("#"):
        fail(f"{manifest}: missing generated header")

merged_text = members[MERGED].decode("utf-8", "replace")
if not merged_text.startswith("#"):
    fail(f"{MERGED}: missing generated header")
if "do not edit by hand" not in merged_text:
    fail(f"{MERGED}: does not look like a generated manifest")

if tomllib is None:
    # Structural fallback for Python 3.9/3.10: names and digests are already
    # covered by SHA256SUMS, so only require the index header here.
    if f"dataset_count = {len(CONTAINERS)}" not in merged_text:
        fail(f"{MERGED}: missing dataset_count = {len(CONTAINERS)}")
else:
    try:
        index = tomllib.loads(merged_text)
    except tomllib.TOMLDecodeError as error:
        fail(f"{MERGED}: invalid TOML: {error}")
    if index.get("format_version") != 2:
        fail(f"{MERGED}: format_version is not 2")
    if index.get("archive") != os.path.basename(archive_path):
        fail(f"{MERGED}: archive name {index.get('archive')!r} does not match the file")
    if index.get("generator") != "xtask":
        fail(f"{MERGED}: generator is not xtask")
    if index.get("container_format_versions") != [1, 2]:
        fail(f"{MERGED}: container_format_versions is not [1, 2]")
    if index.get("dataset_count") != len(CONTAINERS):
        fail(f"{MERGED}: dataset_count does not match {len(CONTAINERS)}")
    if set(index.get("manifests", [])) != MANIFESTS:
        fail(f"{MERGED}: manifests list does not match the archive")
    datasets = index.get("dataset")
    if not isinstance(datasets, list) or len(datasets) != len(CONTAINERS):
        fail(f"{MERGED}: dataset table is missing or incomplete")
    seen = set()
    for dataset in datasets:
        name = dataset.get("file")
        if name not in CONTAINERS:
            fail(f"{MERGED}: unexpected dataset file {name!r}")
        if name in seen:
            fail(f"{MERGED}: duplicate dataset file {name!r}")
        seen.add(name)
        theory, theory_id, container_format = DATASETS[name]
        if dataset.get("theory") != theory:
            fail(f"{MERGED}: {name}: theory is not {theory}")
        if dataset.get("theory_id") != theory_id:
            fail(f"{MERGED}: {name}: theory_id is not {theory_id}")
        if dataset.get("container_format") != container_format:
            fail(f"{MERGED}: {name}: container_format is not {container_format}")
        if dataset.get("bytes") != sizes[name]:
            fail(f"{MERGED}: {name}: bytes do not match the archived file")
        if dataset.get("sha256") != sha256(members[name]):
            fail(f"{MERGED}: {name}: sha256 does not match the archived file")
        if dataset.get("manifest") not in MANIFESTS:
            fail(f"{MERGED}: {name}: manifest is not one of the theory manifests")
    if seen != CONTAINERS:
        fail(f"{MERGED}: dataset set does not match the container set")

archive_size = len(open(archive_path, "rb").read())
if not quiet:
    print(f"  payload: {sum(sizes.values())} bytes across {len(sizes)} files")
    print(f"  archive: {archive_size} bytes, sha256 {sha256(open(archive_path, 'rb').read())}")
print(f"ok: {archive_path} is a valid Octant data archive v2 ({len(sizes)} files, {archive_size} bytes)")
PY

if [[ "$quiet" != 1 ]]; then
    name="$(basename "$archive")"
    sums_path="$(dirname "$archive")/SHA256SUMS"
    if [[ -f "$sums_path" ]] && grep -Eq "^[0-9a-f]{64}  ${name//./\\.}$" "$sums_path"; then
        echo "verifying $sums_path"
        (
            cd "$(dirname "$archive")"
            sha256sum --quiet -c SHA256SUMS
        )
        echo "ok: $name matches the SHA256SUMS next to it"
    fi
fi
