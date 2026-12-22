#!/usr/bin/env bash
# Verify a packaged Octant data archive without trusting its metadata.
#
#   ./scripts/verify-data.sh [--quiet] [archive]
#
# Default archive: dist/octant-data-v6.tar.zst.
#
# Checks performed:
#
#   1. the tar stream is well formed and decompresses cleanly;
#   2. the member set is exactly the expected one: five VSOP87 containers and
#      elp82b.octant (all `format_version = 6`, `term_schema = 9`, 128-byte
#      sections, analytical `OCTBANK5` banks with `bank_version = 5`, chunked
#      SHA-256 table/root),
#      NOTICE, both PROVENANCE files, the two theory manifests, the merged
#      `manifest.toml` index and SHA256SUMS; no fetch-only
#      VSOP2013/VSOP2010/TOP2013/TOP2010 data;
#   3. every member is a regular file named without path separators, with mode
#      0644, uid/gid 0, mtime 0 and empty owner names (deterministic archive);
#   4. every digest in SHA256SUMS matches the archived bytes, and SHA256SUMS
#      lists exactly the nine payload files (six containers, three manifests);
#   5. every `.octant` file has a valid v6 header: magic, `format_version = 6`,
#      128-byte header and section records, endianness marker, flags bit 2,
#      4 MiB chunk table/root digests, zero trailing padding, bounds, theory
#      identifier and the full chunked payload SHA-256; every section record declares
#      `term_schema = 9`, sorted keys and analytical-only fields, and every
#      `OCTBANK5` bank has `bank_version = 5`, a matching `bank_len`, a known
#      flag set (`BANK_FLAGS_KNOWN = 0x1FFF`), valid zero/interleaved offset
#      invariants, 64-byte aligned planes, `u16` argument indices in range and
#      zero trailing padding;
#   6. the container sizes match the committed v6 layout (VSOP87 5 308 032 B
#      across five files, ELP82B 1 135 616 B) and the merged `manifest.toml` /
#      theory manifests agree with the archived files (names, sizes, digests,
#      theory ids, `format_version = 6`, `bank_version = 5`, `term_schema = 9`,
#      `term_layout`);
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
            echo "Verify a packaged Octant data archive (default: dist/octant-data-v6.tar.zst)."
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

archive="${archive:-dist/octant-data-v6.tar.zst}"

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
import math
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
    "vsop87a.octant": ("VSOP87A", 1, 1083776),
    "vsop87b.octant": ("VSOP87B", 2, 897600),
    "vsop87c.octant": ("VSOP87C", 3, 1202752),
    "vsop87d.octant": ("VSOP87D", 4, 815680),
    "vsop87e.octant": ("VSOP87E", 5, 1308224),
    "elp82b.octant": ("ELP2000-82B", 10, 1135616),
}
EXPECTED = {NOTICE, SUMS, MERGED} | PROVENANCE | MANIFESTS | CONTAINERS
FORBIDDEN = ("vsop2013", "vsop2010", "top2013", "top2010")

HEADER_LEN = 128
MAGIC = b"OCTANT\x00\x00"
ENDIANNESS = 0x01020304
FORMAT_VERSION = 6
SECTION_LEN = 128
TERM_SCHEMA = 9
BANK_HEADER_LEN = 192
BANK_VERSION = 5
BANK_MAGIC = b"OCTBANK5"
BANK_FLAGS_KNOWN = 0x1FFF
CHUNK_SIZE = 4 * 1024 * 1024
CHUNK_DIGEST_LEN = 32
ROOT_DOMAIN = b"OCTANT-V6-CHUNKED-SHA256"
HEADER_FLAG_CHUNKED = 1 << 2

FLAG_LINEAR = 1 << 0
FLAG_MULTI_ARG = 1 << 1
FLAG_SHARED_TABLE = 1 << 2
FLAG_PER_TERM_PHI = 1 << 3
FLAG_HAS_COEFS = 1 << 4
FLAG_HAS_CAL = 1 << 5
FLAG_HAS_PERIOD = 1 << 6
FLAG_ZERO_S = 1 << 7
FLAG_ZERO_C = 1 << 8
FLAG_ZERO_A = 1 << 9
FLAG_ZERO_B = 1 << 10
FLAG_ZERO_CAL_B = 1 << 11
FLAG_INTERLEAVED_SC = 1 << 12

LINEAR_MULTI_ONLY_FLAGS = (
    FLAG_HAS_COEFS
    | FLAG_HAS_CAL
    | FLAG_HAS_PERIOD
    | FLAG_ZERO_A
    | FLAG_ZERO_B
    | FLAG_ZERO_CAL_B
)
MULTI_LINEAR_ONLY_FLAGS = (
    FLAG_SHARED_TABLE
    | FLAG_PER_TERM_PHI
    | FLAG_INTERLEAVED_SC
    | FLAG_ZERO_S
    | FLAG_ZERO_C
)

def fail(message):
    print(f"error: {message}", file=sys.stderr)
    sys.exit(1)

def sha256(data):
    return hashlib.sha256(data).hexdigest()

def finite(value):
    return math.isfinite(value)

def plane_range(bank, label, offset, items, item_size):
    if offset == 0:
        fail(f"{label}: required plane offset is zero")
    if offset % 64 != 0 or offset < BANK_HEADER_LEN:
        fail(f"{label}: plane offset {offset} is not 64-aligned after the bank header")
    end = offset + items * item_size
    if end > len(bank):
        fail(f"{label}: plane ({offset}..{end}) runs past the bank ({len(bank)} bytes)")
    return (offset, end)

def finish_bank_ranges(bank, ranges):
    ranges.sort()
    for (start_a, end_a), (start_b, end_b) in zip(ranges, ranges[1:]):
        if end_a > start_b:
            fail(f"planes overlap: ({start_a}..{end_a}) and ({start_b}..{end_b})")
    end = ranges[-1][1] if ranges else BANK_HEADER_LEN
    if len(bank) - end >= 64:
        fail(f"bank has {len(bank) - end} bytes of trailing padding (>= 64)")
    if any(bank[end:]):
        fail("bank trailing padding is not zero")

def check_container(name, data):
    if len(data) < HEADER_LEN:
        fail(f"{name}: shorter than the 128-byte header")
    if data[:8] != MAGIC:
        fail(f"{name}: bad magic")
    version, header_len = struct.unpack_from("<HH", data, 8)
    (endianness,) = struct.unpack_from("<I", data, 12)
    (flags,) = struct.unpack_from("<I", data, 16)
    (theory_id,) = struct.unpack_from("<H", data, 20)
    (reserved16,) = struct.unpack_from("<H", data, 22)
    (total_len,) = struct.unpack_from("<Q", data, 24)
    (table_offset,) = struct.unpack_from("<Q", data, 32)
    (table_len,) = struct.unpack_from("<Q", data, 40)
    (section_count,) = struct.unpack_from("<I", data, 48)
    (reserved52,) = struct.unpack_from("<I", data, 52)
    payload_digest = data[56:88]
    (metadata_offset,) = struct.unpack_from("<Q", data, 88)
    (metadata_len,) = struct.unpack_from("<Q", data, 96)
    (index_offset,) = struct.unpack_from("<Q", data, 104)
    (index_len,) = struct.unpack_from("<Q", data, 112)
    (chunk_table_offset,) = struct.unpack_from("<Q", data, 120)

    if version != FORMAT_VERSION:
        fail(f"{name}: format_version {version}, expected {FORMAT_VERSION}")
    if header_len != HEADER_LEN:
        fail(f"{name}: header_len is {header_len}, expected {HEADER_LEN}")
    if endianness != ENDIANNESS:
        fail(f"{name}: bad endianness marker 0x{endianness:08x}")
    if reserved16 != 0 or reserved52 != 0:
        fail(f"{name}: reserved header fields are not zero")
    if flags & ~0x7:
        fail(f"{name}: unknown header flag bits are set: 0x{flags:08x}")
    if not flags & HEADER_FLAG_CHUNKED:
        fail(f"{name}: chunked SHA-256 flag bit 2 is not set")
    if table_offset != HEADER_LEN:
        fail(f"{name}: section table offset {table_offset}")
    if total_len != len(data):
        fail(f"{name}: total_len {total_len} does not match file size {len(data)}")
    if total_len % 64 != 0:
        fail(f"{name}: total_len {total_len} is not a multiple of 64")
    if section_count == 0:
        fail(f"{name}: no sections")
    if table_len != SECTION_LEN * section_count:
        fail(f"{name}: section table length {table_len} does not match {section_count} sections")
    terms_start = HEADER_LEN + table_len
    if chunk_table_offset % 64 != 0 or chunk_table_offset <= HEADER_LEN or chunk_table_offset > total_len:
        fail(f"{name}: invalid chunk_table_offset {chunk_table_offset}")
    if terms_start > chunk_table_offset:
        fail(f"{name}: section table runs past the content region")
    hashed_len = chunk_table_offset - HEADER_LEN
    chunk_count = (hashed_len + CHUNK_SIZE - 1) // CHUNK_SIZE
    chunk_table_end = chunk_table_offset + chunk_count * CHUNK_DIGEST_LEN
    if (chunk_table_end + 63) // 64 * 64 != total_len:
        fail(f"{name}: total_len {total_len} does not equal align64(chunk_table_end)")
    if any(data[chunk_table_end:total_len]):
        fail(f"{name}: trailing chunk-table padding is not zero")

    optional = []
    if metadata_len == 0:
        if metadata_offset != 0 or flags & 1:
            fail(f"{name}: metadata offset/flag inconsistent with metadata_len 0")
    else:
        if not flags & 1:
            fail(f"{name}: metadata present but flag bit 0 is clear")
        if metadata_offset % 8 != 0 or metadata_offset < terms_start:
            fail(f"{name}: metadata is not 8-aligned after the terms")
        if metadata_offset + metadata_len > chunk_table_offset:
            fail(f"{name}: metadata runs past chunk_table_offset")
        optional.append(("metadata", metadata_offset, metadata_offset + metadata_len))
    if index_len == 0:
        if index_offset != 0 or flags & 2:
            fail(f"{name}: index offset/flag inconsistent with index_len 0")
    else:
        if not flags & 2:
            fail(f"{name}: index present but flag bit 1 is clear")
        if index_offset % 8 != 0 or index_offset < terms_start:
            fail(f"{name}: index is not 8-aligned after the terms")
        if index_offset + index_len > chunk_table_offset:
            fail(f"{name}: index runs past chunk_table_offset")
        optional.append(("index", index_offset, index_offset + index_len))
    optional.sort(key=lambda item: item[1])
    for (label_a, _, end_a), (label_b, start_b, _) in zip(optional, optional[1:]):
        if end_a > start_b:
            fail(f"{name}: {label_a} overlaps {label_b}")
    terms_end = optional[0][1] if optional else chunk_table_offset
    if terms_end < terms_start:
        fail(f"{name}: terms region is empty")

    digests = []
    for index in range(chunk_count):
        start = HEADER_LEN + index * CHUNK_SIZE
        end = min(start + CHUNK_SIZE, chunk_table_offset)
        digest = hashlib.sha256(data[start:end]).digest()
        base = chunk_table_offset + index * CHUNK_DIGEST_LEN
        stored = data[base:base + CHUNK_DIGEST_LEN]
        if stored != digest:
            fail(f"{name}: chunk {index} SHA-256 does not match the chunk table")
        digests.append(digest)
    root_input = bytearray(ROOT_DOMAIN)
    root_input.extend(struct.pack("<QQQ", CHUNK_SIZE, hashed_len, chunk_count))
    for digest in digests:
        root_input.extend(digest)
    actual = hashlib.sha256(root_input).hexdigest()
    if actual != payload_digest.hex():
        fail(f"{name}: root SHA-256 {actual} does not match header")

    theory, expected_theory_id, expected_size = DATASETS[name]
    if theory_id != expected_theory_id:
        fail(f"{name}: theory_id {theory_id}, expected {expected_theory_id} ({theory})")
    if len(data) != expected_size:
        fail(f"{name}: {len(data)} bytes, expected {expected_size} for {theory}")

    body_tables = {}
    body_meta = {}
    bank_ranges = []
    previous_key = None
    for index in range(section_count):
        base = HEADER_LEN + index * SECTION_LEN
        record = data[base : base + SECTION_LEN]
        (body_id,) = struct.unpack_from("<H", record, 0)
        frame_scheme = record[2]
        coordinate_system = record[3]
        (units,) = struct.unpack_from("<H", record, 4)
        time_scale = record[6]
        kind = record[7]
        (term_schema,) = struct.unpack_from("<H", record, 8)
        bank_kind = record[10]
        coordinate = record[11]
        (frame_id,) = struct.unpack_from("<i", record, 12)
        (validity_start,) = struct.unpack_from("<d", record, 16)
        (validity_end,) = struct.unpack_from("<d", record, 24)
        (term_offset,) = struct.unpack_from("<Q", record, 32)
        (term_len,) = struct.unpack_from("<Q", record, 40)
        (term_count,) = struct.unpack_from("<Q", record, 48)
        (target,) = struct.unpack_from("<i", record, 56)
        (center,) = struct.unpack_from("<i", record, 60)
        (series_id,) = struct.unpack_from("<I", record, 64)
        (bank_mode,) = struct.unpack_from("<H", record, 68)
        alpha = record[70]
        time_unit = record[71]
        (section_flags,) = struct.unpack_from("<I", record, 72)
        (reserved76,) = struct.unpack_from("<I", record, 76)
        arg_count = record[80]
        coef_count = record[81]
        arg_set = record[82]
        param_set = record[83]
        arg_ids = record[84:101]
        arg_max_power = record[101]
        cal_kind = record[102]
        cal_count = record[103]
        has_period = record[104]
        cal_param_ids = record[105:113]

        if reserved76 != 0 or any(record[113:128]):
            fail(f"{name}: section {index}: reserved bytes are not zero")
        if term_schema != TERM_SCHEMA:
            fail(f"{name}: section {index}: term_schema {term_schema}, expected {TERM_SCHEMA}")
        if bank_kind != 1:
            fail(f"{name}: section {index}: archived container must be analytical, bank_kind {bank_kind}")
        if target != 0 or center != 0:
            fail(f"{name}: section {index}: analytical section has non-zero target/center")
        if frame_scheme != 0:
            fail(f"{name}: section {index}: analytical frame_scheme {frame_scheme}")
        if coordinate_system not in (1, 2, 3):
            fail(f"{name}: section {index}: coordinate_system {coordinate_system}")
        if time_scale != 1:
            fail(f"{name}: section {index}: time_scale {time_scale}")
        if kind not in (1, 2, 3):
            fail(f"{name}: section {index}: series kind {kind}")
        if time_unit not in (1, 2):
            fail(f"{name}: section {index}: time_unit {time_unit} is not 1 or 2")
        if bank_mode not in (1, 2, 3):
            fail(f"{name}: section {index}: bank_mode {bank_mode} is not 1, 2 or 3")
        if section_flags & ~0x3:
            fail(f"{name}: section {index}: unknown section flags 0x{section_flags:x}")
        if alpha > 20:
            fail(f"{name}: section {index}: alpha {alpha} exceeds 20")
        if not (finite(validity_start) and finite(validity_end) and validity_start < validity_end):
            fail(f"{name}: section {index}: invalid validity window")
        key = (body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)
        if previous_key is not None and key <= previous_key:
            fail(f"{name}: section {index}: keys not strictly ascending")
        previous_key = key
        meta = (
            frame_scheme,
            frame_id,
            coordinate_system,
            units,
            time_scale,
            validity_start,
            validity_end,
        )
        if body_id in body_meta:
            if body_meta[body_id] != meta:
                fail(f"{name}: section {index}: body {body_id} metadata disagrees with first section")
        else:
            body_meta[body_id] = meta
        if arg_max_power > 4:
            fail(f"{name}: section {index}: arg_max_power {arg_max_power} exceeds 4")
        if coef_count > 6:
            fail(f"{name}: section {index}: coef_count {coef_count} exceeds 6")
        if cal_kind > 1:
            fail(f"{name}: section {index}: cal_kind {cal_kind} is unknown")
        if cal_count > 8:
            fail(f"{name}: section {index}: cal_count {cal_count} exceeds 8")
        if (cal_count != 0) != (cal_kind != 0):
            fail(f"{name}: section {index}: cal_kind and cal_count disagree")
        if term_count == 0 or term_len < BANK_HEADER_LEN:
            fail(f"{name}: section {index}: empty term bank")
        if term_len % 64 != 0:
            fail(f"{name}: section {index}: bank length {term_len} is not 64-aligned")
        if term_offset < terms_start or term_offset % 64 != 0:
            fail(f"{name}: section {index}: bad term offset {term_offset}")
        if term_offset + term_len > terms_end:
            fail(f"{name}: section {index}: term bank runs past the term region")
        for (start, end, other) in bank_ranges:
            if term_offset < end and start < term_offset + term_len:
                fail(f"{name}: section {index}: bank overlaps section {other}")
        bank_ranges.append((term_offset, term_offset + term_len, index))
        bank = data[term_offset : term_offset + term_len]
        if bank[:8] != BANK_MAGIC:
            fail(f"{name}: section {index}: bad bank magic")
        (bank_flags,) = struct.unpack_from("<Q", bank, 8)
        (bank_count,) = struct.unpack_from("<Q", bank, 16)
        if bank_count != term_count:
            fail(f"{name}: section {index}: bank count {bank_count} != term_count {term_count}")
        if bank_flags & ~BANK_FLAGS_KNOWN:
            fail(f"{name}: section {index}: unknown bank flags 0x{bank_flags:016x}")
        linear = bool(bank_flags & FLAG_LINEAR)
        multi = bool(bank_flags & FLAG_MULTI_ARG)
        if linear == multi:
            fail(f"{name}: section {index}: bank must be exactly linear or multi-argument")
        expected_mode = 3 if multi else (1 if bank_flags & FLAG_SHARED_TABLE else 2)
        if bank_mode != expected_mode:
            fail(
                f"{name}: section {index}: bank_mode {bank_mode} disagrees with bank flags "
                f"0x{bank_flags:x} (expected {expected_mode})"
            )
        (bank_len,) = struct.unpack_from("<Q", bank, 136)
        if bank_len != term_len:
            fail(f"{name}: section {index}: bank_len {bank_len} != term_len {term_len}")
        (bank_version,) = struct.unpack_from("<H", bank, 144)
        if bank_version != BANK_VERSION:
            fail(
                f"{name}: section {index}: bank_version {bank_version}, "
                f"expected {BANK_VERSION}"
            )
        if bank[146:BANK_HEADER_LEN] != b"\x00" * 46:
            fail(f"{name}: section {index}: nonzero reserved bank header bytes")

        offsets = {
            name: struct.unpack_from("<Q", bank, offset)[0]
            for name, offset in (
                ("args", 24),
                ("args_count", 32),
                ("s", 40),
                ("c", 48),
                ("idx", 56),
                ("phi0", 64),
                ("phi1", 72),
                ("a", 80),
                ("b", 88),
                ("m", 96),
                ("coefs", 104),
                ("cal_b", 112),
                ("cal_partials", 120),
                ("period", 128),
            )
        }
        ranges = []

        if multi:
            if bank_flags & MULTI_LINEAR_ONLY_FLAGS:
                fail(
                    f"{name}: section {index}: multi-argument bank carries linear flags "
                    f"0x{bank_flags:x}"
                )
            for key_name in ("args", "args_count", "idx", "phi0", "phi1"):
                if offsets[key_name] != 0:
                    fail(f"{name}: section {index}: multi-argument bank carries {key_name}")
            if arg_count == 0 or arg_count > 17:
                fail(f"{name}: section {index}: multi-argument arg_count {arg_count}")
            zero_a = bool(bank_flags & FLAG_ZERO_A)
            zero_b = bool(bank_flags & FLAG_ZERO_B)
            zero_cal_b = bool(bank_flags & FLAG_ZERO_CAL_B)
            has_coefs = bool(bank_flags & FLAG_HAS_COEFS)
            has_cal = bool(bank_flags & FLAG_HAS_CAL)
            bank_has_period = bool(bank_flags & FLAG_HAS_PERIOD)
            if zero_cal_b and not has_cal:
                fail(f"{name}: section {index}: ZERO_CAL_B without HAS_CAL")
            if zero_a != (offsets["a"] == 0):
                fail(f"{name}: section {index}: ZERO_A disagrees with a_off")
            if zero_b != (offsets["b"] == 0):
                fail(f"{name}: section {index}: ZERO_B disagrees with b_off")
            if has_coefs != (coef_count != 0):
                fail(f"{name}: section {index}: HAS_COEFS disagrees with coef_count")
            if (offsets["coefs"] != 0) != has_coefs:
                fail(f"{name}: section {index}: coef_off disagrees with HAS_COEFS")
            if has_cal != (cal_count != 0) or has_cal != (cal_kind != 0):
                fail(f"{name}: section {index}: HAS_CAL disagrees with section calibration")
            if (offsets["cal_partials"] != 0) != has_cal:
                fail(f"{name}: section {index}: cal_partials_off disagrees with HAS_CAL")
            if has_cal:
                if zero_cal_b != (offsets["cal_b"] == 0):
                    fail(f"{name}: section {index}: ZERO_CAL_B disagrees with cal_b_off")
            elif offsets["cal_b"] != 0:
                fail(f"{name}: section {index}: cal_b_off without HAS_CAL")
            if bank_has_period != (has_period != 0):
                fail(f"{name}: section {index}: HAS_PERIOD disagrees with section")
            if (offsets["period"] != 0) != bank_has_period:
                fail(f"{name}: section {index}: period_off disagrees with HAS_PERIOD")
            if offsets["m"] == 0:
                fail(f"{name}: section {index}: multi-argument m_off is zero")
            ranges.append(
                checked_plane(name, index, bank, "multiplier plane", offsets["m"], arg_count * term_count, 2)
            )
            if not zero_a:
                ranges.append(
                    checked_plane(name, index, bank, "amplitude plane", offsets["a"], term_count, 8)
                )
            if not zero_b:
                ranges.append(
                    checked_plane(name, index, bank, "phase plane", offsets["b"], term_count, 8)
                )
            if has_coefs:
                ranges.append(
                    checked_plane(
                        name, index, bank, "coefficient plane",
                        offsets["coefs"], coef_count * term_count, 8,
                    )
                )
            if has_cal:
                if not zero_cal_b:
                    ranges.append(
                        checked_plane(
                            name, index, bank, "calibration bias plane",
                            offsets["cal_b"], term_count, 8,
                        )
                    )
                ranges.append(
                    checked_plane(
                        name, index, bank, "calibration partial plane",
                        offsets["cal_partials"], cal_count * term_count, 8,
                    )
                )
            if bank_has_period:
                ranges.append(
                    checked_plane(name, index, bank, "period plane", offsets["period"], term_count, 8)
                )
        else:
            if bank_flags & LINEAR_MULTI_ONLY_FLAGS:
                fail(
                    f"{name}: section {index}: linear bank carries multi-argument flags "
                    f"0x{bank_flags:x}"
                )
            if coef_count != 0 or cal_kind != 0 or cal_count != 0 or has_period != 0:
                fail(
                    f"{name}: section {index}: linear section carries coefficients, "
                    "calibration or period metadata"
                )
            for key_name in ("a", "b", "m", "coefs", "cal_b", "cal_partials", "period"):
                if offsets[key_name] != 0:
                    fail(f"{name}: section {index}: linear bank carries {key_name} plane")
            shared = bool(bank_flags & FLAG_SHARED_TABLE)
            per_term = bool(bank_flags & FLAG_PER_TERM_PHI)
            if shared == per_term:
                fail(
                    f"{name}: section {index}: linear bank must be shared or per-term, "
                    "not both or neither"
                )
            zero_s = bool(bank_flags & FLAG_ZERO_S)
            zero_c = bool(bank_flags & FLAG_ZERO_C)
            interleaved = bool(bank_flags & FLAG_INTERLEAVED_SC)
            if interleaved and (not shared or zero_s or zero_c):
                fail(
                    f"{name}: section {index}: INTERLEAVED_SC requires a shared bank "
                    "without ZERO_S/ZERO_C"
                )
            if shared:
                if offsets["phi0"] != 0 or offsets["phi1"] != 0:
                    fail(f"{name}: section {index}: shared bank carries per-term phases")
                args_offset = offsets["args"]
                args_count = offsets["args_count"]
                if args_offset == 0 or args_count == 0:
                    fail(f"{name}: section {index}: shared bank has an empty argument table")
                if args_offset % 8 != 0:
                    fail(f"{name}: section {index}: argument table is not 8-aligned")
                if args_count > 65536:
                    fail(
                        f"{name}: section {index}: shared argument table has "
                        f"{args_count} entries, exceeds 65536"
                    )
                if offsets["idx"] == 0:
                    fail(f"{name}: section {index}: shared bank has no index plane")
                table_entry = (args_offset, args_count)
                if body_id not in body_tables:
                    table_start = args_offset - term_offset
                    table_end = table_start + args_count * 16
                    if (
                        args_offset < term_offset + BANK_HEADER_LEN
                        or table_end > term_len
                    ):
                        fail(
                            f"{name}: section {index}: argument table is outside its owning bank"
                        )
                    body_tables[body_id] = table_entry
                    ranges.append((table_start, table_end))
                elif body_tables[body_id] != table_entry:
                    fail(
                        f"{name}: section {index}: argument table differs from the "
                        f"body's first shared bank"
                    )
                if interleaved:
                    if offsets["s"] == 0 or offsets["c"] != 0:
                        fail(
                            f"{name}: section {index}: interleaved S/C plane must live "
                            "at s_off with c_off zero"
                        )
                    ranges.append(
                        checked_plane(
                            name, index, bank, "interleaved S/C pair plane",
                            offsets["s"], term_count * 2, 8,
                        )
                    )
                else:
                    if not zero_s and not zero_c:
                        fail(
                            f"{name}: section {index}: shared linear bank with both "
                            "S and C present must set INTERLEAVED_SC"
                        )
                    if zero_s:
                        if offsets["s"] != 0:
                            fail(
                                f"{name}: section {index}: ZERO_S set but s_off is "
                                f"{offsets['s']}"
                            )
                    else:
                        ranges.append(
                            checked_plane(name, index, bank, "sine plane", offsets["s"], term_count, 8)
                        )
                    if zero_c:
                        if offsets["c"] != 0:
                            fail(
                                f"{name}: section {index}: ZERO_C set but c_off is "
                                f"{offsets['c']}"
                            )
                    else:
                        ranges.append(
                            checked_plane(name, index, bank, "cosine plane", offsets["c"], term_count, 8)
                        )
                idx_offset = offsets["idx"]
                ranges.append(
                    checked_plane(name, index, bank, "u16 index plane", idx_offset, term_count, 2)
                )
                for slot in range(term_count):
                    value = struct.unpack_from("<H", bank, idx_offset + slot * 2)[0]
                    if value >= args_count:
                        fail(
                            f"{name}: section {index}: argument index {value} at term "
                            f"{slot} is outside the table ({args_count} entries)"
                        )
            else:
                if interleaved:
                    fail(f"{name}: section {index}: per-term bank cannot set INTERLEAVED_SC")
                if offsets["args"] != 0 or offsets["args_count"] != 0 or offsets["idx"] != 0:
                    fail(f"{name}: section {index}: per-term bank carries a shared table")
                if offsets["phi0"] == 0 or offsets["phi1"] == 0:
                    fail(f"{name}: section {index}: per-term phase plane is missing")
                ranges.append(
                    checked_plane(name, index, bank, "phase0 plane", offsets["phi0"], term_count, 8)
                )
                ranges.append(
                    checked_plane(name, index, bank, "phase1 plane", offsets["phi1"], term_count, 8)
                )
                if zero_s:
                    if offsets["s"] != 0:
                        fail(
                            f"{name}: section {index}: ZERO_S set but s_off is "
                            f"{offsets['s']}"
                        )
                else:
                    ranges.append(
                        checked_plane(name, index, bank, "sine plane", offsets["s"], term_count, 8)
                    )
                if zero_c:
                    if offsets["c"] != 0:
                        fail(
                            f"{name}: section {index}: ZERO_C set but c_off is "
                            f"{offsets['c']}"
                        )
                else:
                    ranges.append(
                        checked_plane(name, index, bank, "cosine plane", offsets["c"], term_count, 8)
                    )
        finish_bank_ranges(bank, ranges)

    if not quiet:
        print(
            f"  {name}: v{version}, term_schema {TERM_SCHEMA}, 128-byte sections, "
            f"bank v{BANK_VERSION}, theory {theory_id}, {section_count} sections, {len(data)} bytes"
        )

def checked_plane(name, index, bank, label, offset, items, item_size):
    return plane_range(bank, f"{name}: section {index}: {label}", offset, items, item_size)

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

if tomllib is None:
    fail("python3 with tomllib (3.11+) is required to verify the manifests")

for manifest in sorted(MANIFESTS):
    text = members[manifest].decode("utf-8", "replace")
    if "do not edit" not in text:
        fail(f"{manifest}: does not look like a generated manifest")
    if not text.startswith("#"):
        fail(f"{manifest}: missing generated header")
    try:
        theory_manifest = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        fail(f"{manifest}: invalid TOML: {error}")
    if theory_manifest.get("format_version") != FORMAT_VERSION:
        fail(f"{manifest}: format_version is not {FORMAT_VERSION}")
    if theory_manifest.get("term_schema") != TERM_SCHEMA:
        fail(f"{manifest}: term_schema is not {TERM_SCHEMA}")
    if theory_manifest.get("bank_version") != BANK_VERSION:
        fail(f"{manifest}: bank_version is not {BANK_VERSION}")

    if manifest == "manifest-vsop87.toml":
        if theory_manifest.get("container") != "v6":
            fail(f"{manifest}: container is not v6")
        if theory_manifest.get("term_layout") != "octant-v6-linear-per-term":
            fail(f"{manifest}: term_layout is not octant-v6-linear-per-term")
        entries = theory_manifest.get("dataset")
        if not isinstance(entries, list) or len(entries) != len(VSOP):
            fail(f"{manifest}: expected one dataset per VSOP87 variant")
        listed_files = set()
        for entry in entries:
            name = entry.get("file")
            if name not in VSOP:
                fail(f"{manifest}: unexpected dataset file {name!r}")
            if name in listed_files:
                fail(f"{manifest}: duplicate dataset file {name!r}")
            listed_files.add(name)
            theory, theory_id, _ = DATASETS[name]
            if entry.get("theory") != theory:
                fail(f"{manifest}: {name}: theory is not {theory}")
            if entry.get("theory_id") != theory_id:
                fail(f"{manifest}: {name}: theory_id is not {theory_id}")
            if entry.get("term_schema") != TERM_SCHEMA:
                fail(f"{manifest}: {name}: term_schema is not {TERM_SCHEMA}")
            if entry.get("bank_version") != BANK_VERSION:
                fail(f"{manifest}: {name}: bank_version is not {BANK_VERSION}")
            if entry.get("total_len") != sizes[name]:
                fail(f"{manifest}: {name}: total_len does not match the archived file")
            if entry.get("sha256") != sha256(members[name]):
                fail(f"{manifest}: {name}: sha256 does not match the archived file")
            if entry.get("payload_sha256") != members[name][56:88].hex():
                fail(f"{manifest}: {name}: payload_sha256 does not match the header")
        if listed_files != set(VSOP):
            fail(f"{manifest}: dataset set does not match the VSOP87 containers")
    else:
        if theory_manifest.get("container") != "v6":
            fail(f"{manifest}: container is not v6")
        if theory_manifest.get("term_layout") != "octant-v6-analytical":
            fail(f"{manifest}: term_layout is not octant-v6-analytical")
        if theory_manifest.get("theory") != "ELP2000-82B":
            fail(f"{manifest}: theory is not ELP2000-82B")
        if theory_manifest.get("file") != "elp82b.octant":
            fail(f"{manifest}: file is not elp82b.octant")
        if theory_manifest.get("total_len") != sizes["elp82b.octant"]:
            fail(f"{manifest}: total_len does not match the archived file")
        if theory_manifest.get("sha256") != sha256(members["elp82b.octant"]):
            fail(f"{manifest}: sha256 does not match the archived file")
        if theory_manifest.get("payload_sha256") != members["elp82b.octant"][56:88].hex():
            fail(f"{manifest}: payload_sha256 does not match the header")

merged_text = members[MERGED].decode("utf-8", "replace")
if not merged_text.startswith("#"):
    fail(f"{MERGED}: missing generated header")
if "do not edit by hand" not in merged_text:
    fail(f"{MERGED}: does not look like a generated manifest")

try:
    index = tomllib.loads(merged_text)
except tomllib.TOMLDecodeError as error:
    fail(f"{MERGED}: invalid TOML: {error}")
if index.get("format_version") != FORMAT_VERSION:
    fail(f"{MERGED}: format_version is not {FORMAT_VERSION}")
if index.get("term_schema") != TERM_SCHEMA:
    fail(f"{MERGED}: term_schema is not {TERM_SCHEMA}")
if index.get("term_layout") != "octant-v6":
    fail(f"{MERGED}: term_layout is not octant-v6")
if index.get("bank_version") != BANK_VERSION:
    fail(f"{MERGED}: bank_version is not {BANK_VERSION}")
if index.get("archive") != os.path.basename(archive_path):
    fail(f"{MERGED}: archive name {index.get('archive')!r} does not match the file")
if index.get("generator") != "xtask":
    fail(f"{MERGED}: generator is not xtask")
if index.get("container_format_versions") != [FORMAT_VERSION]:
    fail(f"{MERGED}: container_format_versions is not [{FORMAT_VERSION}]")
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
    theory, theory_id, _ = DATASETS[name]
    if dataset.get("theory") != theory:
        fail(f"{MERGED}: {name}: theory is not {theory}")
    if dataset.get("theory_id") != theory_id:
        fail(f"{MERGED}: {name}: theory_id is not {theory_id}")
    if dataset.get("container_format") != FORMAT_VERSION:
        fail(f"{MERGED}: {name}: container_format is not {FORMAT_VERSION}")
    if dataset.get("term_schema") != TERM_SCHEMA:
        fail(f"{MERGED}: {name}: term_schema is not {TERM_SCHEMA}")
    if dataset.get("bank_version") != BANK_VERSION:
        fail(f"{MERGED}: {name}: bank_version is not {BANK_VERSION}")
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
print(f"ok: {archive_path} is a valid Octant data archive v6 ({len(sizes)} files, {archive_size} bytes)")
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
