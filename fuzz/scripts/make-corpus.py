#!/usr/bin/env python3
"""Generate deterministic seed corpora for the Octant v6 container fuzzers.

Usage:
    fuzz/scripts/make-corpus.py [--out DIR]

Default output: fuzz/corpus/{vsop87,elp82b,synthetic,negative}.

The real seeds are copied byte-for-byte from the committed v6 containers (five
VSOP87 variants and ELP2000-82B), with prefixes at every structural boundary.
The `synthetic` group contains compact hand-built v6 containers that contain no
real ephemeris values:

* `planetary-shared.octant` — the fetch-only planetary layout: linear-shared
  `OCTBANK5` banks with body-level argument tables, interleaved S/C pairs,
  `ZERO_S`/`ZERO_C` zero planes, `u16` argument indices and an optional
  `OCTIDX1` container index;
* `elpmpp02-synthetic.octant` — a multi-argument ELP/MPP02-shaped seed;
* `catalog-chiron.octant` — a one-entry Chiron `OCTCAT1` small-body catalog
  (`bank_kind = 3`, service section, elements, key/id indexes, string pool);
* `pck-orientation*.octant` — synthetic `OCTAUX1` (`aux_kind = 3`,
  `aux_schema = 1`) + `OCTPCK1` lunar orientation payloads (one and two
  segments, body 301, frame classes 1800304/1900301, base frame 1, Chebyshev
  coefficients and container metadata);
* `numeric-*.octant` — one tiny `OCTNUM5` numerical container per encoding
  (ChebUniformFixed stored/derived, ChebTable with and without block index,
  ChebVelocity normalized/unnormalized, Tabular Lagrange/Lagrange18/Hermite/
  split-Hermite including uniform grids and block indexes, MDA/type 1 and
  SPK type 21 shapes, Kepler uniform/nonuniform and Elements 12/17
  parameters), covering every numeric flag and record accessor.

The `negative` group contains valid v5 containers (downgraded from the
synthetic v6 seeds: format version 5, `term_schema = 8`, `OCTBANK4`/`OCTNUM4`
and the v5 chunked root domain). The v6 parser must reject every one of them
with `UnsupportedVersion { found: 5, supported: 6 }`; their prefixes and
mutations must still never panic.

The IMCCE planetary containers are licence-restricted and must never be
committed, even as fuzz seeds. The parser accepts only `format_version = 6`,
`term_schema = 9`, bank version 5 and the v6 chunked SHA-256 table/root, so
no legacy fixtures are accepted as valid inputs.
"""

from __future__ import annotations

import argparse
import hashlib
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

HEADER_LEN = 128
SECTION_LEN = 128
BANK_HEADER_LEN = 192
NUMERIC_HEADER_LEN = 256
FORMAT_VERSION = 6
CHUNK_SIZE = 4 * 1024 * 1024
CHUNK_DIGEST_LEN = 32
ROOT_DOMAIN = b"OCTANT-V6-CHUNKED-SHA256"
V5_ROOT_DOMAIN = b"OCTANT-V5-CHUNKED-SHA256"
V5_FORMAT_VERSION = 5
V5_TERM_SCHEMA = 8
V5_BANK_VERSION = 4
V5_NUMERIC_BANK_VERSION = 4
V5_ANALYTICAL_BANK_MAGIC = b"OCTBANK4"
V5_NUMERIC_BANK_MAGIC = b"OCTNUM4\0"
HEADER_FLAG_CHUNKED = 4
TERM_SCHEMA = 9
BANK_VERSION = 5
NUMERIC_BANK_VERSION = 5

# Analytical bank flags.
FLAG_LINEAR = 1 << 0
FLAG_SHARED_TABLE = 1 << 2
FLAG_ZERO_S = 1 << 7
FLAG_ZERO_C = 1 << 8
FLAG_INTERLEAVED_SC = 1 << 12

# Numerical bank flags.
NUM_FLAG_UNIFORM_GRID = 1 << 0
NUM_FLAG_STORED_VELOCITY = 1 << 1
NUM_FLAG_DERIVED_VELOCITY = 1 << 2
NUM_FLAG_LAGRANGE = 1 << 3
NUM_FLAG_SPLIT_HERMITE = 1 << 4
NUM_FLAG_VELOCITY_ONLY = 1 << 5
NUM_FLAG_HAS_BLOCK_INDEX = 1 << 6
NUM_FLAG_NORMALIZED_KM = 1 << 7
NUM_FLAG_LAGRANGE18 = 1 << 8

# NumericEncoding ids and their SeriesKind ids.
ENCODING_SERIES_KIND = {
    1: 4,  # ChebUniformFixed -> Chebyshev
    2: 4,  # ChebTable -> Chebyshev
    3: 4,  # ChebVelocity -> Chebyshev
    4: 5,  # Tabular
    5: 6,  # Mda
    6: 7,  # Kepler
    7: 8,  # Elements
}


def align(value: int, alignment: int) -> int:
    return (value + alignment - 1) // alignment * alignment


def pad64(buf: bytearray) -> None:
    buf.extend(bytes((-len(buf)) % 64))


def chunk_root(hashed_len: int, digests: list[bytes], domain: bytes = ROOT_DOMAIN) -> bytes:
    root = bytearray(domain)
    root.extend(struct.pack("<QQQ", CHUNK_SIZE, hashed_len, len(digests)))
    for digest in digests:
        root.extend(digest)
    return hashlib.sha256(root).digest()


def seal_container(buf: bytearray, domain: bytes = ROOT_DOMAIN) -> bytes:
    """Appends the chunk table and padding, patching header fields."""
    content_len = len(buf)
    if content_len <= HEADER_LEN or content_len % 64 != 0:
        raise ValueError("content length must be 64-aligned and non-empty")
    hashed_len = content_len - HEADER_LEN
    digests = [
        hashlib.sha256(bytes(buf[HEADER_LEN + start:HEADER_LEN + end])).digest()
        for start, end in (
            (i, min(i + CHUNK_SIZE, hashed_len))
            for i in range(0, hashed_len, CHUNK_SIZE)
        )
    ]
    table_end = content_len + len(digests) * CHUNK_DIGEST_LEN
    total_len = align(table_end, 64)
    struct.pack_into("<Q", buf, 120, content_len)
    struct.pack_into("<Q", buf, 24, total_len)
    flags = struct.unpack_from("<I", buf, 16)[0] | HEADER_FLAG_CHUNKED
    struct.pack_into("<I", buf, 16, flags)
    root = chunk_root(hashed_len, digests, domain)
    buf[56:88] = root
    for digest in digests:
        buf.extend(digest)
    buf.extend(bytes(total_len - len(buf)))
    return bytes(buf)


def boundaries(container: bytes) -> list[int]:
    """Structural offsets where a truncation is interesting."""
    if len(container) < HEADER_LEN:
        return list(range(len(container) + 1))
    section_count = struct.unpack_from("<I", container, 48)[0]
    table_end = HEADER_LEN + SECTION_LEN * section_count

    offsets = {
        0, 1, 2, 3, 4, 7, 8, 9, 10, 11, 12, 15, 16, 20, 22, 24, 32, 40, 48,
        52, 56, 64, 88, 96, 104, 112, 120, 124, 127, 128, 129,
        HEADER_LEN + 1, HEADER_LEN + SECTION_LEN - 1, HEADER_LEN + SECTION_LEN,
        HEADER_LEN + SECTION_LEN + 1,
        table_end - 1, table_end, table_end + 1,
        len(container) - 2, len(container) - 1, len(container),
    }
    if len(container) >= HEADER_LEN:
        chunk_table_offset = struct.unpack_from("<Q", container, 120)[0]
        if 0 < chunk_table_offset <= len(container):
            for offset in (
                chunk_table_offset - 1,
                chunk_table_offset,
                chunk_table_offset + 1,
                chunk_table_offset + 31,
                chunk_table_offset + 32,
                len(container) - 32,
            ):
                offsets.add(offset)
    for index in range(section_count):
        base = HEADER_LEN + index * SECTION_LEN
        if base + SECTION_LEN > len(container):
            break
        term_offset, term_len = struct.unpack_from("<QQ", container, base + 32)
        for offset in (
            term_offset,
            term_offset + 1,
            term_offset + BANK_HEADER_LEN - 1,
            term_offset + BANK_HEADER_LEN,
            term_offset + BANK_HEADER_LEN + 1,
            term_offset + term_len - 1,
            term_offset + term_len,
            term_offset + term_len + 1,
        ):
            offsets.add(offset)
    index_offset, index_len = struct.unpack_from("<QQ", container, 104)
    if index_len:
        for offset in (index_offset, index_offset + 1, index_offset + index_len - 1,
                       index_offset + index_len):
            offsets.add(offset)
    offsets = {offset for offset in offsets if 0 <= offset <= len(container)}
    return sorted(offsets)


def write_seed(directory: Path, name: str, data: bytes) -> int:
    directory.mkdir(parents=True, exist_ok=True)
    (directory / name).write_bytes(data)
    return 1


def linear_shared_bank(
    arguments: list[tuple[float, float]],
    terms: list[tuple[int, float, float]],
    *,
    own_table: bool,
    zero_s: bool = False,
    zero_c: bool = False,
    interleaved: bool = False,
) -> bytes:
    """Build one v6 linear-shared `OCTBANK5` bank with a body-level table."""
    count = len(terms)
    arg_count = len(arguments)
    buf = bytearray(BANK_HEADER_LEN)
    if own_table:
        buf.extend(bytes(arg_count * 16))
        for slot, (phase0, phase1) in enumerate(arguments):
            struct.pack_into("<d", buf, BANK_HEADER_LEN + slot * 8, phase0)
            struct.pack_into(
                "<d", buf, BANK_HEADER_LEN + arg_count * 8 + slot * 8, phase1
            )

    def plane(items: int, size: int) -> int:
        padding = (-len(buf)) % 64
        buf.extend(bytes(padding))
        offset = len(buf)
        buf.extend(bytes(items * size))
        return offset

    flags = FLAG_LINEAR | FLAG_SHARED_TABLE
    s_offset = 0
    c_offset = 0
    if interleaved:
        if zero_s or zero_c:
            raise ValueError("interleaved S/C cannot also be a zero plane")
        flags |= FLAG_INTERLEAVED_SC
        s_offset = plane(count * 2, 8)
        for slot, (_, sine, cosine) in enumerate(terms):
            struct.pack_into("<d", buf, s_offset + slot * 16, sine)
            struct.pack_into("<d", buf, s_offset + slot * 16 + 8, cosine)
    else:
        if zero_s:
            flags |= FLAG_ZERO_S
        else:
            s_offset = plane(count, 8)
            for slot, (_, sine, _) in enumerate(terms):
                struct.pack_into("<d", buf, s_offset + slot * 8, sine)
        if zero_c:
            flags |= FLAG_ZERO_C
        else:
            c_offset = plane(count, 8)
            for slot, (_, _, cosine) in enumerate(terms):
                struct.pack_into("<d", buf, c_offset + slot * 8, cosine)
    index_offset = plane(count, 2)
    for slot, (slot_index, _, _) in enumerate(terms):
        if not 0 <= slot_index < arg_count:
            raise ValueError("argument index is outside the shared table")
        struct.pack_into("<H", buf, index_offset + slot * 2, slot_index)
    buf.extend(bytes((-len(buf)) % 64))

    buf[0:8] = b"OCTBANK5"
    struct.pack_into("<Q", buf, 8, flags)
    struct.pack_into("<Q", buf, 16, count)
    struct.pack_into("<Q", buf, 24, 0)  # patched with the absolute table offset
    struct.pack_into("<Q", buf, 32, arg_count)
    struct.pack_into("<Q", buf, 40, s_offset)
    struct.pack_into("<Q", buf, 48, c_offset)
    struct.pack_into("<Q", buf, 56, index_offset)
    struct.pack_into("<Q", buf, 136, len(buf))
    struct.pack_into("<H", buf, 144, BANK_VERSION)
    return bytes(buf)


def attach_index(
    container: bytes,
    pairs: list[tuple[int, int, int, int, int, int]],
    edges: list[tuple[int, int, int]],
) -> bytes:
    """Append a valid `OCTIDX1` index blob to a complete v6 container."""
    pairs_offset = 0 if not pairs else align(64, 8)
    pairs_len = len(pairs) * 32
    edges_offset = 0 if not edges else align(64 + pairs_len, 8)
    edges_len = len(edges) * 16
    index_len = align(64 + pairs_len + edges_len, 8)
    index = bytearray(index_len)
    index[0:8] = b"OCTIDX1\0"
    struct.pack_into("<HH", index, 8, 1, 64)
    struct.pack_into("<II", index, 16, len(pairs), len(edges))
    struct.pack_into("<QQQQ", index, 24, pairs_offset, pairs_len, edges_offset, edges_len)
    for i, (target, center, sec_start, sec_count, edge_start, edge_count) in enumerate(pairs):
        base = pairs_offset + i * 32
        struct.pack_into(
            "<iiIIIIQ", index, base, target, center, sec_start, sec_count,
            edge_start, edge_count, 0,
        )
    for i, (target, center, pair_index) in enumerate(edges):
        base = edges_offset + i * 16
        struct.pack_into("<iiII", index, base, target, center, pair_index, 0)

    old_chunk_offset = struct.unpack_from("<Q", container, 120)[0]
    bytes_out = bytearray(container[:old_chunk_offset])
    index_offset = align(len(bytes_out), 8)
    content_len = align(index_offset + len(index), 64)
    bytes_out.extend(bytes(content_len - len(bytes_out)))
    bytes_out[index_offset:index_offset + len(index)] = index
    struct.pack_into("<QQ", bytes_out, 104, index_offset, len(index))
    flags = struct.unpack_from("<I", bytes_out, 16)[0]
    struct.pack_into("<I", bytes_out, 16, flags | 2)
    return seal_container(bytes_out)


def write_section_header(
    container: bytearray,
    base: int,
    *,
    body_id: int,
    coordinate: int,
    term_offset: int,
    term_len: int,
    term_count: int,
    target: int,
    center: int,
    bank_kind: int,
    kind: int,
    bank_mode: int,
    time_unit: int,
    validity: tuple[float, float],
    coordinate_system: int = 1,
    units: int = 1,
    series_id: int = 0,
    alpha: int = 0,
) -> None:
    struct.pack_into("<H", container, base, body_id)
    container[base + 2] = 0  # Octant frame scheme
    container[base + 3] = coordinate_system
    struct.pack_into("<H", container, base + 4, units)
    container[base + 6] = 1  # TDB
    container[base + 7] = kind
    struct.pack_into("<H", container, base + 8, TERM_SCHEMA)
    container[base + 10] = bank_kind
    container[base + 11] = coordinate
    struct.pack_into("<i", container, base + 12, 1)  # Octant frame id 1
    struct.pack_into("<d", container, base + 16, validity[0])
    struct.pack_into("<d", container, base + 24, validity[1])
    struct.pack_into("<Q", container, base + 32, term_offset)
    struct.pack_into("<Q", container, base + 40, term_len)
    struct.pack_into("<Q", container, base + 48, term_count)
    struct.pack_into("<i", container, base + 56, target)
    struct.pack_into("<i", container, base + 60, center)
    struct.pack_into("<I", container, base + 64, series_id)
    struct.pack_into("<H", container, base + 68, bank_mode)
    container[base + 70] = alpha
    container[base + 71] = time_unit



def multi_arg_bank(
    amplitudes: list[float],
    phases: list[float],
    multipliers: list[int],
    arg_count: int,
) -> bytes:
    """Build one synthetic `OCTBANK5` multi-argument bank (no coefs/cal)."""
    count = len(amplitudes)
    if len(phases) != count or len(multipliers) != count * arg_count:
        raise ValueError("multi-arg column lengths disagree")
    buf = bytearray(BANK_HEADER_LEN)
    flags = 1 << 1  # MULTI_ARG
    zero_a = all(value == 0.0 for value in amplitudes)
    zero_b = all(value == 0.0 for value in phases)

    def plane(values, size, fmt):
        padding = (-len(buf)) % 64
        buf.extend(bytes(padding))
        offset = len(buf)
        for value in values:
            buf.extend(struct.pack(fmt, value))
        return offset

    if zero_a:
        flags |= 1 << 9  # ZERO_A
        a_offset = 0
    else:
        a_offset = plane(amplitudes, 8, "<d")
    if zero_b:
        flags |= 1 << 10  # ZERO_B
        b_offset = 0
    else:
        b_offset = plane(phases, 8, "<d")
    m_offset = plane(multipliers, 2, "<h")
    buf.extend(bytes((-len(buf)) % 64))
    buf[0:8] = b"OCTBANK5"
    struct.pack_into("<Q", buf, 8, flags)
    struct.pack_into("<Q", buf, 16, count)
    struct.pack_into("<Q", buf, 80, a_offset)
    struct.pack_into("<Q", buf, 88, b_offset)
    struct.pack_into("<Q", buf, 96, m_offset)
    struct.pack_into("<Q", buf, 136, len(buf))
    struct.pack_into("<H", buf, 144, BANK_VERSION)
    return bytes(buf)


def synthetic_mpp02_container() -> bytes:
    """Synthetic ELP/MPP02-shaped v6 container (no real ephemeris data).

    Three main multi-argument sections (`series_id = 1`, `alpha = 0`) plus
    three `alpha = 0` perturbation sections (`series_id = 2`), exercising
    `arg_set = 2`, `param_set = 2`, 4- and 13-argument banks, `ZERO_A`/`ZERO_B`
    planes and the MPP02 section metadata.
    """
    validity = (2_451_545.0 - 36_525.0, 2_451_545.0 + 36_525.0)
    sections = []
    # (coordinate, series_id, alpha, kind, arg_count, amplitudes, phases, multipliers)
    lon_main_mult = [0] * (4 * 1)
    lon_main_mult[2] = 1
    pert_mult = [0] * (13 * 1)
    pert_mult[0] = 2
    sections.append((1, 1, 0, 2, 4, [1000.0], [0.0], lon_main_mult))
    sections.append((2, 1, 0, 2, 4, [0.0], [0.0], [0] * 4))
    sections.append((3, 1, 0, 3, 4, [1.0], [0.0], [0] * 4))
    sections.append((1, 2, 0, 2, 13, [10.0], [0.25], pert_mult))
    sections.append((2, 2, 0, 2, 13, [0.0], [0.5], [0] * 13))
    sections.append((3, 2, 0, 2, 13, [0.0], [0.5], [0] * 13))
    sections.sort(key=lambda item: (item[0], item[1], item[2]))
    banks = [
        multi_arg_bank(amps, phases, mult, arg_count)
        for (_, _, _, _, arg_count, amps, phases, mult) in sections
    ]
    table_len = SECTION_LEN * len(sections)
    cursor = HEADER_LEN + table_len
    offsets = []
    for bank in banks:
        cursor = align(cursor, 64)
        offsets.append(cursor)
        cursor += len(bank)
    total_len = align(cursor, 64)
    container = bytearray(total_len)
    container[0:8] = b"OCTANT\0\0"
    struct.pack_into("<H", container, 8, FORMAT_VERSION)
    struct.pack_into("<H", container, 10, HEADER_LEN)
    struct.pack_into("<I", container, 12, 0x0102_0304)
    struct.pack_into("<H", container, 20, 11)  # ELP/MPP02 theory id
    struct.pack_into("<Q", container, 24, total_len)
    struct.pack_into("<Q", container, 32, HEADER_LEN)
    struct.pack_into("<Q", container, 40, table_len)
    struct.pack_into("<I", container, 48, len(sections))
    for index, ((coordinate, series_id, alpha, kind, arg_count,
                 _amps, _phases, _mult), bank) in enumerate(zip(sections, banks)):
        base = HEADER_LEN + index * SECTION_LEN
        struct.pack_into("<H", container, base, 12)  # Moon
        container[base + 2] = 0
        container[base + 3] = 2  # LBR
        struct.pack_into("<H", container, base + 4, 4)  # arcsec + km
        container[base + 6] = 1  # TDB
        container[base + 7] = kind
        struct.pack_into("<H", container, base + 8, TERM_SCHEMA)
        container[base + 10] = 1  # analytical
        container[base + 11] = coordinate
        struct.pack_into("<i", container, base + 12, 4)  # geocentric ecliptic J2000
        struct.pack_into("<d", container, base + 16, validity[0])
        struct.pack_into("<d", container, base + 24, validity[1])
        struct.pack_into("<Q", container, base + 32, offsets[index])
        struct.pack_into("<Q", container, base + 40, len(bank))
        struct.pack_into("<Q", container, base + 48, len(_amps))
        struct.pack_into("<i", container, base + 56, 0)
        struct.pack_into("<i", container, base + 60, 0)
        struct.pack_into("<I", container, base + 64, series_id)
        struct.pack_into("<H", container, base + 68, 3)  # multi-argument
        container[base + 70] = alpha
        container[base + 71] = 2  # Julian century
        struct.pack_into("<I", container, base + 72, 0)  # section flags
        container[base + 80] = arg_count
        container[base + 81] = 0  # coef_count
        container[base + 82] = 2  # arg_set ELP/MPP02
        container[base + 83] = 2  # param_set LLR
        for slot in range(arg_count):
            container[base + 84 + slot] = slot
        container[base + 101] = 4  # arg_max_power
        container[base + 102] = 0  # cal_kind
        container[base + 103] = 0  # cal_count
        container[base + 104] = 0  # has_period
        container[offsets[index]:offsets[index] + len(bank)] = bank
    return seal_container(container)

def synthetic_shared_container(with_index: bool = False) -> bytes:
    """A minimal analytical v6 container with linear-shared `OCTBANK5` banks.

    Exercises `u16` argument indices, a body-level shared `(phi0, phi1)` table,
    an interleaved `[S_i, C_i]` pair plane and the `ZERO_S`/`ZERO_C` logical
    zero planes across two bodies. It contains no real ephemeris values.
    """
    theory_id = 7  # VSOP2013
    validity = (260_045.0, 4_643_045.0)  # documented VSOP2013 window

    table_a = [(0.0, 1.0), (0.5, 0.25)]
    table_b = [(0.2, 0.4)]
    section_specs = [
        {
            "body_id": 1,
            "coordinate": 1,
            "arguments": table_a,
            "terms": [(0, 1.0, 0.25), (1, 0.5, -0.1)],
            "own_table": True,
            "interleaved": True,
        },
        {
            "body_id": 1,
            "coordinate": 2,
            "arguments": table_a,
            "terms": [(1, 0.0, 0.3), (0, 0.0, -0.4)],
            "own_table": False,
            "zero_s": True,
        },
        {
            "body_id": 2,
            "coordinate": 1,
            "arguments": table_b,
            "terms": [(0, 0.9, 0.0)],
            "own_table": True,
            "zero_c": True,
        },
    ]
    # The parser requires sections sorted by the v6 key and banks laid out in
    # the same order.
    section_specs.sort(key=lambda s: (s["body_id"], 0, 0, 0, 1, s["coordinate"], 0, 0))

    banks = []
    for spec in section_specs:
        banks.append(
            linear_shared_bank(
                spec["arguments"],
                spec["terms"],
                own_table=spec["own_table"],
                zero_s=spec.get("zero_s", False),
                zero_c=spec.get("zero_c", False),
                interleaved=spec.get("interleaved", False),
            )
        )

    table_len = SECTION_LEN * len(section_specs)
    cursor = HEADER_LEN + table_len
    offsets = []
    for bank in banks:
        cursor = align(cursor, 64)
        offsets.append(cursor)
        cursor += len(bank)
    total_len = align(cursor, 64)
    container = bytearray(total_len)

    container[0:8] = b"OCTANT\0\0"
    struct.pack_into("<H", container, 8, FORMAT_VERSION)
    struct.pack_into("<H", container, 10, HEADER_LEN)
    struct.pack_into("<I", container, 12, 0x0102_0304)
    struct.pack_into("<I", container, 16, 0)  # no metadata
    struct.pack_into("<H", container, 20, theory_id)
    struct.pack_into("<Q", container, 24, total_len)
    struct.pack_into("<Q", container, 32, HEADER_LEN)
    struct.pack_into("<Q", container, 40, table_len)
    struct.pack_into("<I", container, 48, len(section_specs))

    owner_tables: dict[int, int] = {}
    for index, (spec, bank) in enumerate(zip(section_specs, banks)):
        body_id = spec["body_id"]
        if spec["own_table"]:
            args_offset = offsets[index] + BANK_HEADER_LEN
            owner_tables[body_id] = args_offset
        else:
            args_offset = owner_tables[body_id]
        bank = bytearray(bank)
        struct.pack_into("<Q", bank, 24, args_offset)

        base = HEADER_LEN + index * SECTION_LEN
        write_section_header(
            container,
            base,
            body_id=body_id,
            coordinate=spec["coordinate"],
            term_offset=offsets[index],
            term_len=len(bank),
            term_count=len(spec["terms"]),
            target=0,
            center=0,
            bank_kind=1,
            kind=2,
            bank_mode=1,  # LinearShared
            time_unit=1,
            validity=validity,
            coordinate_system=1,
            units=1,
        )
        container[offsets[index]:offsets[index] + len(bank)] = bank

    result = seal_container(container)
    if with_index:
        result = attach_index(result, [(0, 0, 0, len(section_specs), 0, 1)], [(0, 0, 0)])
    return result


# --------------------------------------------------------------------------
# Synthetic OCTNUM5 numerical containers (one tiny bank per file).
# --------------------------------------------------------------------------

def numeric_bank(
    *,
    encoding: int,
    flags: int,
    target: int,
    center: int,
    priority: int = 0,
    record_count: int,
    data_off: int = 0,
    data_len: int = 0,
    grid_init: float = 0.0,
    grid_step: float = 0.0,
    grid_inv: float = 0.0,
    pos_coeffs: int = 0,
    vel_coeffs: int = 0,
    component_count: int = 0,
    degree_or_window: int = 0,
    record_stride: int = 0,
    descriptor_stride: int = 0,
    descriptor_off: int = 0,
    time_tags_off: int = 0,
    index_off: int = 0,
    index_len: int = 0,
    aux_off: int = 0,
    gm: float = 0.0,
    dscale: float = 0.0,
    tscale: float = 0.0,
) -> bytearray:
    header = bytearray(NUMERIC_HEADER_LEN)
    header[0:8] = b"OCTNUM5\0"
    struct.pack_into("<HHHH", header, 8, NUMERIC_BANK_VERSION, NUMERIC_HEADER_LEN, 2, encoding)
    struct.pack_into("<IiiI", header, 16, flags, target, center, priority)
    struct.pack_into("<Q", header, 32, 0)  # bank_len patched by caller
    struct.pack_into("<Q", header, 40, record_count)
    struct.pack_into("<QQ", header, 48, data_off, data_len)
    struct.pack_into("<ddd", header, 64, grid_init, grid_step, grid_inv)
    struct.pack_into(
        "<HHHH", header, 88, pos_coeffs, vel_coeffs, component_count, degree_or_window
    )
    struct.pack_into("<II", header, 96, record_stride, descriptor_stride)
    struct.pack_into("<QQ", header, 104, descriptor_off, time_tags_off)
    struct.pack_into("<QQ", header, 120, index_off, index_len)
    struct.pack_into("<Q", header, 136, aux_off)
    struct.pack_into("<ddd", header, 144, gm, dscale, tscale)
    return header


def container_from_numeric_bank(bank: bytearray, *, encoding: int, record_count: int,
                                target: int, center: int,
                                validity: tuple[float, float] | None = None) -> bytes:
    bank = bytearray(bank)
    struct.pack_into("<Q", bank, 32, len(bank))
    total_len = align(HEADER_LEN + SECTION_LEN + len(bank), 64)
    container = bytearray(total_len)
    container[0:8] = b"OCTANT\0\0"
    struct.pack_into("<H", container, 8, FORMAT_VERSION)
    struct.pack_into("<H", container, 10, HEADER_LEN)
    struct.pack_into("<I", container, 12, 0x0102_0304)
    struct.pack_into("<H", container, 20, 12)  # JPL_DE theory id
    struct.pack_into("<Q", container, 24, total_len)
    struct.pack_into("<Q", container, 32, HEADER_LEN)
    struct.pack_into("<Q", container, 40, SECTION_LEN)
    struct.pack_into("<I", container, 48, 1)
    base = HEADER_LEN
    write_section_header(
        container,
        base,
        body_id=0,  # generic NAIF target
        coordinate=1,
        term_offset=HEADER_LEN + SECTION_LEN,
        term_len=len(bank),
        term_count=record_count,
        target=target,
        center=center,
        bank_kind=2,
        kind=ENCODING_SERIES_KIND[encoding],
        bank_mode=encoding,
        time_unit=3,
        validity=validity
        if validity is not None
        else (2_451_545.0, 2_451_545.0 + 2_000_000.0 / 86_400.0),
        coordinate_system=1,
        units=3,  # KmRad
    )
    container[HEADER_LEN + SECTION_LEN:HEADER_LEN + SECTION_LEN + len(bank)] = bank
    return seal_container(container)


def build_enc1(stored: bool) -> bytes:
    kp = 3
    record_count = 2
    payload = 3 * kp * 8 * (2 if stored else 1)
    # Compact fixed records: exact payload stride, 8-byte aligned.
    stride = payload
    flags = NUM_FLAG_UNIFORM_GRID | (
        NUM_FLAG_STORED_VELOCITY if stored else NUM_FLAG_DERIVED_VELOCITY
    )
    bank = numeric_bank(
        encoding=1, flags=flags, target=-82, center=0, priority=0,
        record_count=record_count, data_off=256, data_len=record_count * stride,
        grid_init=1000.0, grid_step=100.0, grid_inv=0.01,
        pos_coeffs=kp, vel_coeffs=kp if stored else 0, component_count=3,
        record_stride=stride, gm=1.0,
    )
    bank.extend(bytes(record_count * stride))
    for record in range(record_count):
        base = 256 + record * stride
        for component in range(3):
            for k in range(kp):
                value = float(record * 100 + component * 10 + k)
                struct.pack_into("<d", bank, base + (component * kp + k) * 8, value)
                if stored:
                    vel_base = 3 * kp * 8
                    struct.pack_into(
                        "<d", bank, base + vel_base + (component * kp + k) * 8, value * 0.5
                    )
    pad64(bank)
    return container_from_numeric_bank(bank, encoding=1, record_count=record_count,
                                       target=-82, center=0)


def build_enc2(with_index: bool) -> bytes:
    record_count = 2
    pos_count = 3
    desc_off = 256
    bank = bytearray(desc_off + record_count * 32)
    coeff_offsets = []
    coeff_cursor = align(len(bank), 64)
    for i in range(record_count):
        coeff_cursor = align(coeff_cursor, 64)
        if coeff_cursor > len(bank):
            bank.extend(bytes(coeff_cursor - len(bank)))
        stored = i == 1
        count = pos_count * (6 if stored else 3)
        coeff_offsets.append((coeff_cursor, stored))
        bank.extend(bytes(count * 8))
        for j in range(count):
            struct.pack_into("<d", bank, coeff_cursor + j * 8, float(i * 10 + j))
        coeff_cursor += count * 8
    pad64(bank)
    index_off = 0
    index_len = 0
    if with_index:
        pad64(bank)
        index_off = len(bank)
        bank.extend(bytes(8))
        struct.pack_into("<d", bank, index_off, 300.0)
        index_len = 8
    pad64(bank)
    for i, (coeff_off, stored) in enumerate(coeff_offsets):
        base = desc_off + i * 32
        midpoint = 0.0 if i == 0 else 200.0
        struct.pack_into("<ddQHH", bank, base, midpoint, 100.0, coeff_off,
                         pos_count, pos_count if stored else 0)
        bank[base + 28] = 1 if stored else 0
    header = numeric_bank(
        encoding=2, flags=NUM_FLAG_HAS_BLOCK_INDEX if with_index else 0,
        target=399, center=0, priority=7, record_count=record_count,
        descriptor_stride=32, descriptor_off=desc_off,
        index_off=index_off, index_len=index_len,
    )
    header.extend(bank[256:])
    return container_from_numeric_bank(header, encoding=2, record_count=record_count,
                                       target=399, center=0)


def build_enc3(normalized: bool) -> bytes:
    k = 3
    record_count = 2
    payload = 3 * (k + 1) * 8
    stride = payload
    flags = NUM_FLAG_UNIFORM_GRID | NUM_FLAG_VELOCITY_ONLY
    if normalized:
        flags |= NUM_FLAG_NORMALIZED_KM
    bank = numeric_bank(
        encoding=3, flags=flags, target=-82, center=0, priority=0,
        record_count=record_count, data_off=256, data_len=record_count * stride,
        grid_init=0.0, grid_step=50.0, grid_inv=0.02,
        pos_coeffs=k, vel_coeffs=0, component_count=3, record_stride=stride,
        dscale=0.0 if normalized else 1.0, tscale=0.0 if normalized else 1.0,
    )
    bank.extend(bytes(record_count * stride))
    for record in range(record_count):
        base = 256 + record * stride
        for component in range(3):
            for j in range(k + 1):
                struct.pack_into(
                    "<d", bank, base + (component * (k + 1) + j) * 8,
                    float(record * 100 + component * 10 + j),
                )
    pad64(bank)
    return container_from_numeric_bank(bank, encoding=3, record_count=record_count,
                                       target=-82, center=0)


def build_tabular(flags: int, components: int, degree: int, record_count: int,
                  uniform: bool, with_index: bool) -> bytes:
    bank = numeric_bank(
        encoding=4,
        flags=flags
        | (NUM_FLAG_UNIFORM_GRID if uniform else 0)
        | (NUM_FLAG_HAS_BLOCK_INDEX if with_index else 0),
        target=301, center=399, priority=2, record_count=record_count,
        component_count=components, degree_or_window=degree,
    )
    bank.extend(bytes(NUMERIC_HEADER_LEN - len(bank)))
    time_tags_off = 0
    if not uniform:
        time_tags_off = len(bank)
        for i in range(record_count):
            bank.extend(struct.pack("<d", i * 25.0))
    pad64(bank)
    data_off = len(bank)
    plane_size = align(record_count * 8, 64)
    data_len = components * plane_size
    bank.extend(bytes(data_len))
    for c in range(components):
        for i in range(record_count):
            struct.pack_into("<d", bank, data_off + c * plane_size + i * 8, float(c * 100 + i))
    index_off = 0
    index_len = 0
    if with_index:
        pad64(bank)
        index_off = len(bank)
        bank.extend(bytes(8))
        index_len = 8
        last = record_count - 1
        expected = last * 10.0 if uniform else last * 25.0
        struct.pack_into("<d", bank, index_off, expected)
    pad64(bank)
    struct.pack_into("<Q", bank, 48, data_off)
    struct.pack_into("<Q", bank, 56, data_len)
    struct.pack_into("<d", bank, 64, 0.0)
    struct.pack_into("<d", bank, 72, 10.0 if uniform else 0.0)
    struct.pack_into("<d", bank, 80, 0.1 if uniform else 0.0)
    struct.pack_into("<Q", bank, 112, time_tags_off)
    struct.pack_into("<QQ", bank, 120, index_off, index_len)
    return container_from_numeric_bank(bank, encoding=4, record_count=record_count,
                                       target=301, center=399)


def build_enc5(maxdim: int) -> bytes:
    """Build an SPK type 1/21 MDA seed (`DLSIZE = 4 * MAXDIM + 11`)."""
    dlsize = 4 * maxdim + 11
    record_count = 2
    stride = dlsize * 8
    data_off = 256
    data_len = record_count * stride
    tags_off = align(data_off + data_len, 64)
    bank_len = align(tags_off + record_count * 8, 64)
    epochs = [1000.0, 1100.0]
    target = 1 if maxdim == 15 else 20_002_060
    bank = numeric_bank(
        encoding=5, flags=0, target=target, center=0, priority=0,
        record_count=record_count, data_off=data_off, data_len=data_len,
        component_count=6, degree_or_window=dlsize, record_stride=stride,
        time_tags_off=tags_off,
    )
    bank.extend(bytes(bank_len - len(bank)))
    kqmax1 = maxdim + 1
    kq = [min(5, maxdim)] * 3
    for record in range(record_count):
        line = [0.0] * dlsize
        line[0] = epochs[record] - 250.0
        for j in range(1, kqmax1 - 1):
            line[j] = 1.0 + 0.01 * (record + j)
        ref_base = maxdim + 1
        for slot in range(6):
            line[ref_base + slot] = 0.5 + 0.1 * (record + slot)
        dt_base = maxdim + 7
        for slot in range(3 * maxdim):
            line[dt_base + slot] = 0.001 * (slot + 1 + record)
        line[4 * maxdim + 7] = float(kqmax1)
        line[4 * maxdim + 8] = float(kq[0])
        line[4 * maxdim + 9] = float(kq[1])
        line[4 * maxdim + 10] = float(kq[2])
        base = data_off + record * stride
        for slot, value in enumerate(line):
            struct.pack_into("<d", bank, base + slot * 8, value)
    for record, epoch in enumerate(epochs):
        struct.pack_into("<d", bank, tags_off + record * 8, epoch)
    validity = (2_451_545.0, 2_451_545.0 + epochs[-1] / 86_400.0)
    return container_from_numeric_bank(bank, encoding=5, record_count=record_count,
                                       target=target, center=0, validity=validity)


def build_enc6(uniform: bool) -> bytes:
    record_count = 3
    plane_size = align(record_count * 8, 64)
    data_off = 256
    components = 6
    data_len = components * plane_size
    tags_off = 0 if uniform else data_off + data_len
    bank = numeric_bank(
        encoding=6, flags=NUM_FLAG_UNIFORM_GRID if uniform else 0,
        target=5, center=0, priority=0, record_count=record_count,
        data_off=data_off, data_len=data_len,
        grid_init=0.0, grid_step=100.0 if uniform else 0.0,
        grid_inv=0.01 if uniform else 0.0, component_count=6,
        time_tags_off=tags_off, gm=398_600.0,
    )
    bank.extend(bytes(data_off + data_len - len(bank)))
    for c in range(components):
        for i in range(record_count):
            struct.pack_into("<d", bank, data_off + c * plane_size + i * 8, float(c * 10 + i))
    if not uniform:
        for i in range(record_count):
            bank.extend(struct.pack("<d", i * 100.0))
    pad64(bank)
    return container_from_numeric_bank(bank, encoding=6, record_count=record_count,
                                       target=5, center=0)


def build_enc7(count: int) -> bytes:
    aux_off = 256
    bank = numeric_bank(
        encoding=7, flags=0, target=15, center=10, priority=0,
        record_count=1, component_count=count, aux_off=aux_off,
    )
    for i in range(count):
        bank.extend(struct.pack("<d", (i + 1) * 0.1))
    pad64(bank)
    return container_from_numeric_bank(bank, encoding=7, record_count=1,
                                       target=15, center=10)


def synthetic_catalog_container() -> bytes:
    """One-entry synthetic Chiron catalog in a v6 container (`OCTCAT1`)."""
    entry_count = 1
    has_elements = True
    name = "2060 Chiron"
    key = "chiron"
    name_bytes = name.encode("utf-8")
    key_bytes = key.encode("utf-8")
    pool = name_bytes + key_bytes
    name_off = 0
    key_off = len(name_bytes)

    entry_off = 256
    aligned_base = align(entry_count * 20, 8)
    entry_len = aligned_base + (entry_count * 64 if has_elements else 0)
    key_index_off = align(entry_off + entry_len, 8)
    key_index_len = entry_count * 16
    id_index_off = align(key_index_off + key_index_len, 8)
    id_index_len = entry_count * 16
    string_off = align(id_index_off + id_index_len, 8)
    string_len = len(pool)
    bank_len = align(string_off + string_len, 64)
    bank = bytearray(bank_len)

    bank[0:8] = b"OCTCAT1\0"
    struct.pack_into("<HHHH", bank, 8, 1, 256, 3, 1)
    struct.pack_into("<I", bank, 16, 1)  # CATALOG_FLAG_HAS_ELEMENTS
    struct.pack_into("<III", bank, 20, entry_count, entry_count, entry_count)
    struct.pack_into("<Q", bank, 32, bank_len)
    struct.pack_into("<QQ", bank, 40, entry_off, entry_len)
    struct.pack_into("<QQ", bank, 56, key_index_off, key_index_len)
    struct.pack_into("<QQ", bank, 72, id_index_off, id_index_len)
    struct.pack_into("<QQ", bank, 88, string_off, string_len)
    bank[104] = 1  # NAIF
    bank[105] = 2  # TT
    struct.pack_into("<H", bank, 106, 0)
    struct.pack_into("<i", bank, 108, 17)  # ECLIPJ2000
    struct.pack_into("<II", bank, 112, 0, 0)
    struct.pack_into("<QQQ", bank, 120, 0, 0, 0)

    spk_off = entry_off
    legacy_off = spk_off + 4
    class_off = legacy_off + 4
    cond_off = class_off + 1
    flags_off = cond_off + 1
    reserved8_off = flags_off + 1
    name_off_col = reserved8_off + 1
    name_len_col = name_off_col + 4
    reserved16_col = name_len_col + 2
    struct.pack_into("<i", bank, spk_off, 20_002_060)
    struct.pack_into("<i", bank, legacy_off, 2_002_060)
    bank[class_off] = 2
    bank[cond_off] = 0
    bank[flags_off] = 3  # elements valid + has name
    bank[reserved8_off] = 0
    struct.pack_into("<I", bank, name_off_col, name_off)
    struct.pack_into("<H", bank, name_len_col, len(name_bytes))
    struct.pack_into("<H", bank, reserved16_col, 0)

    elements_base = entry_off + aligned_base
    elements = [2_461_041.5, 13.7, 0.38, 0.12, 0.5, 1.0, 2.0, 0.001]
    for column, value in enumerate(elements):
        struct.pack_into("<d", bank, elements_base + column * entry_count * 8, value)

    struct.pack_into(
        "<IHBBII", bank, key_index_off,
        key_off, len(key_bytes), 0, 100, 0, 0,
    )
    struct.pack_into(
        "<iIBBH", bank, id_index_off,
        20_002_060, 0, 0, 100, 0,
    )
    struct.pack_into("<I", bank, id_index_off + 12, 0)
    bank[string_off:string_off + string_len] = pool

    bank_offset = align(HEADER_LEN + SECTION_LEN, 64)
    metadata = (
        b'{"format_version":6,"term_schema":9,'
        b'"generator":"fuzz/scripts/make-corpus.py",'
        b'"source":"synthetic Chiron catalog"}'
    )
    metadata_offset = align(bank_offset + bank_len, 8)
    content_len = align(metadata_offset + len(metadata), 64)
    container = bytearray(content_len)
    container[0:8] = b"OCTANT\0\0"
    struct.pack_into("<H", container, 8, FORMAT_VERSION)
    struct.pack_into("<H", container, 10, HEADER_LEN)
    struct.pack_into("<I", container, 12, 0x0102_0304)
    struct.pack_into("<I", container, 16, 1)  # metadata flag; seal sets chunked
    struct.pack_into("<H", container, 20, 0)  # theory_id
    struct.pack_into("<Q", container, 24, content_len)
    struct.pack_into("<Q", container, 32, HEADER_LEN)
    struct.pack_into("<Q", container, 40, SECTION_LEN)
    struct.pack_into("<I", container, 48, 1)
    struct.pack_into("<I", container, 52, 0)
    struct.pack_into("<Q", container, 88, metadata_offset)
    struct.pack_into("<Q", container, 96, len(metadata))

    base = HEADER_LEN
    struct.pack_into("<H", container, base + 8, TERM_SCHEMA)
    container[base + 10] = 3  # catalog service section
    struct.pack_into("<d", container, base + 16, 2_451_545.0)
    struct.pack_into("<d", container, base + 24, 2_451_600.0)
    struct.pack_into("<Q", container, base + 32, bank_offset)
    struct.pack_into("<Q", container, base + 40, bank_len)
    struct.pack_into("<Q", container, base + 48, entry_count)
    struct.pack_into("<I", container, base + 64, 1)  # catalog service id 1
    struct.pack_into("<H", container, base + 68, 1)  # catalog schema/mode 1

    container[bank_offset:bank_offset + bank_len] = bank
    container[metadata_offset:metadata_offset + len(metadata)] = metadata
    return seal_container(container)


def pck_orientation_container(
    segments: list[dict], metadata: bytes
) -> bytes:
    """Build a synthetic v6 container with `OCTAUX1` + `OCTPCK1` payload."""
    if not 1 <= len(segments) <= 64:
        raise ValueError("pck seed needs 1..=64 segments")
    descriptors_off = 128
    descriptors_len = len(segments) * 64
    records_off = descriptors_off + descriptors_len
    offsets = []
    cursor = records_off
    for segment in segments:
        offset = align(cursor, 64)
        offsets.append(offset)
        stride = 3 * (int(segment["degree"]) + 1) * 8
        cursor = offset + int(segment["records"]) * stride
    data_len = cursor
    payload = bytearray(data_len)

    total_records = sum(int(segment["records"]) for segment in segments)
    coverage_start = min(float(segment["start_et"]) for segment in segments)
    coverage_end = max(
        float(segment["start_et"])
        + float(segment["interval_et"]) * float(segment["records"])
        for segment in segments
    )
    payload[0:8] = b"OCTPCK1\0"
    struct.pack_into("<HHIHHHH", payload, 8, 1, 128, 0, 1, 1, 1, 1)
    struct.pack_into("<II", payload, 24, len(segments), total_records)
    struct.pack_into("<dd", payload, 32, coverage_start, coverage_end)
    struct.pack_into(
        "<QQQQ",
        payload,
        48,
        descriptors_off,
        descriptors_len,
        records_off,
        data_len - records_off,
    )
    for index, segment in enumerate(segments):
        degree = int(segment["degree"])
        records = int(segment["records"])
        start_et = float(segment["start_et"])
        interval_et = float(segment["interval_et"])
        end_et = start_et + interval_et * records
        descriptor = descriptors_off + index * 64
        struct.pack_into(
            "<iiibB", payload, descriptor,
            int(segment["body_id"]), int(segment["frame_class_id"]),
            int(segment["base_frame_id"]), int(segment.get("base_frame_scheme", 1)), 0,
        )
        struct.pack_into(
            "<dddQIH",
            payload, descriptor + 16,
            start_et, end_et, interval_et, offsets[index], records, degree,
        )
        coefficients = degree + 1
        stride = 3 * coefficients * 8
        for record in range(records):
            base = offsets[index] + record * stride
            for angle in range(3):
                for k in range(coefficients):
                    if k == 0:
                        if angle == 1:
                            value = 0.5 + 0.01 * record
                        elif angle == 2:
                            value = 1.0 + 0.02 * record
                        else:
                            value = 0.25 + 0.03 * record
                    else:
                        value = 0.001 * (angle + 1) * k
                    struct.pack_into(
                        "<d", payload, base + (angle * coefficients + k) * 8, value
                    )

    bank = bytearray(128 + len(payload))
    bank[128:] = payload
    bank_len = align(len(bank), 64)
    bank.extend(bytes(bank_len - len(bank)))
    bank[0:8] = b"OCTAUX1\0"
    struct.pack_into("<HHHHHH", bank, 8, 1, 128, 4, 3, 1, 0)
    struct.pack_into("<I", bank, 20, total_records)
    struct.pack_into("<QQQQQQQ", bank, 24, bank_len, 128, len(payload), 0, 0, 0, 0)
    struct.pack_into("<Q", bank, 80, 0)

    start_jd = 2_451_545.0 + coverage_start / 86_400.0
    end_jd = 2_451_545.0 + coverage_end / 86_400.0
    bank_offset = align(HEADER_LEN + SECTION_LEN, 64)
    metadata_offset = align(bank_offset + bank_len, 8)
    content_len = align(metadata_offset + len(metadata), 64)
    container = bytearray(content_len)
    container[0:8] = b"OCTANT\0\0"
    struct.pack_into("<H", container, 8, FORMAT_VERSION)
    struct.pack_into("<H", container, 10, HEADER_LEN)
    struct.pack_into("<I", container, 12, 0x0102_0304)
    struct.pack_into("<I", container, 16, 1)  # metadata flag; seal sets chunked
    struct.pack_into("<Q", container, 24, content_len)
    struct.pack_into("<Q", container, 32, HEADER_LEN)
    struct.pack_into("<Q", container, 40, SECTION_LEN)
    struct.pack_into("<I", container, 48, 1)
    struct.pack_into("<QQ", container, 88, metadata_offset, len(metadata))

    base = HEADER_LEN
    struct.pack_into("<H", container, base + 8, TERM_SCHEMA)
    container[base + 10] = 4  # aux table section
    struct.pack_into("<dd", container, base + 16, start_jd, end_jd)
    struct.pack_into("<QQQ", container, base + 32, bank_offset, bank_len, total_records)
    struct.pack_into("<I", container, base + 64, 4)  # PCK orientation service id
    struct.pack_into("<H", container, base + 68, 3)  # aux_kind = 3 (bank_mode)

    container[bank_offset:bank_offset + bank_len] = bank
    container[metadata_offset:metadata_offset + len(metadata)] = metadata
    return seal_container(container)


def synthetic_pck_seeds() -> dict[str, bytes]:
    single_segment = [
        {
            "body_id": 301,
            "frame_class_id": 1_900_301,
            "base_frame_id": 1,
            "start_et": 0.0,
            "interval_et": 86_400.0,
            "records": 2,
            "degree": 2,
        }
    ]
    multi_segments = [
        {
            "body_id": 301,
            "frame_class_id": 1_800_304,
            "base_frame_id": 1,
            "start_et": 0.0,
            "interval_et": 43_200.0,
            "records": 2,
            "degree": 1,
        },
        {
            "body_id": 301,
            "frame_class_id": 1_900_301,
            "base_frame_id": 1,
            "start_et": 100_000.0,
            "interval_et": 86_400.0,
            "records": 3,
            "degree": 2,
        },
    ]
    single_metadata = (
        b'{"format_version":6,"term_schema":9,'
        b'"generator":"fuzz/scripts/make-corpus.py",'
        b'"source":"synthetic lunar PCK orientation",'
        b'"bank_magic":"OCTAUX1","payload_magic":"OCTPCK1",'
        b'"body_id":301,"frame_class_id":1900301}'
    )
    multi_metadata = (
        b'{"format_version":6,"term_schema":9,'
        b'"generator":"fuzz/scripts/make-corpus.py",'
        b'"source":"synthetic lunar PCK orientation (two segments)",'
        b'"bank_magic":"OCTAUX1","payload_magic":"OCTPCK1",'
        b'"body_id":301,"frame_classes":[1800304,1900301]}'
    )
    return {
        "pck-orientation.octant": pck_orientation_container(
            single_segment, single_metadata
        ),
        "pck-orientation-multi.octant": pck_orientation_container(
            multi_segments, multi_metadata
        ),
    }


def star_catalog_container(entries: list[dict], metadata: bytes) -> bytes:
    """Build a synthetic v6 container with `OCTAUX1` + `OCTSTR1` payload."""
    count = len(entries)
    if not 1 <= count <= 10_000_000:
        raise ValueError("star catalog seed needs 1..=10_000_000 entries")
    entries = sorted(entries, key=lambda entry: int(entry["source_id"]))

    column_sizes = [8, 8, 8, 8, 8, 8, 8, 4, 8, 1, 4, 2, 2]
    starts = []
    cursor = 128
    for size in column_sizes:
        cursor = align(cursor, 8)
        starts.append(cursor)
        cursor += size * count
    astrometry_len = align(cursor, 64) - 128

    names = []
    total_name_len = 0
    for entry in entries:
        name = entry.get("name", "")
        offset = total_name_len if name else 0
        names.append((offset, name))
        total_name_len += len(name)

    name_pool_off = 128 + astrometry_len if total_name_len else 0
    name_pool_len = total_name_len
    payload_len = 128 + astrometry_len + name_pool_len
    payload = bytearray(payload_len)

    min_epoch = min((int(e["epoch_day"]), float(e["epoch_sec"])) for e in entries)
    max_epoch = max((int(e["epoch_day"]), float(e["epoch_sec"])) for e in entries)

    payload[0:8] = b"OCTSTR1\0"
    struct.pack_into("<HHIHHHH", payload, 8, 1, 128, 0, 1, 1, 1, 1)
    struct.pack_into("<II", payload, 24, count, 0)
    struct.pack_into(
        "<QQQQ",
        payload,
        32,
        128,
        astrometry_len,
        name_pool_off,
        name_pool_len,
    )
    struct.pack_into(
        "<iidd",
        payload,
        64,
        min_epoch[0],
        max_epoch[0],
        min_epoch[1],
        max_epoch[1],
    )

    for index, entry in enumerate(entries):
        name_off, name = names[index]
        flags = int(entry["flags"])
        if name:
            flags |= 0x02
        values = (
            ("<Q", 0, "source_id"),
            ("<d", 1, "ra"),
            ("<d", 2, "dec"),
            ("<d", 3, "pm_ra"),
            ("<d", 4, "pm_dec"),
            ("<d", 5, "parallax"),
            ("<d", 6, "rv"),
            ("<i", 7, "epoch_day"),
            ("<d", 8, "epoch_sec"),
        )
        for fmt, column, key in values:
            value = entry[key]
            if column == 7:
                value = int(value)
            elif column == 0:
                value = int(value)
            else:
                value = float(value)
            struct.pack_into(fmt, payload, starts[column] + index * column_sizes[column], value)
        payload[starts[9] + index] = flags
        struct.pack_into("<I", payload, starts[10] + index * 4, name_off)
        struct.pack_into("<H", payload, starts[11] + index * 2, len(name))
        struct.pack_into("<H", payload, starts[12] + index * 2, 0)

    # Name pool starts at `name_pool_off` in the payload and is packed in order.
    if name_pool_len:
        pool = bytearray()
        for _, name in names:
            pool.extend(name.encode("utf-8"))
        payload[name_pool_off:name_pool_off + name_pool_len] = pool

    bank = bytearray(128 + len(payload))
    bank[128:] = payload
    bank_len = align(len(bank), 64)
    bank.extend(bytes(bank_len - len(bank)))
    bank[0:8] = b"OCTAUX1\0"
    struct.pack_into("<HHHHHH", bank, 8, 1, 128, 4, 4, 1, 0)
    struct.pack_into("<I", bank, 20, count)
    struct.pack_into(
        "<QQQQQQQ",
        bank,
        24,
        bank_len,
        128,
        len(payload),
        0,
        0,
        0,
        0,
    )
    struct.pack_into("<Q", bank, 80, 0)

    start_jd = 2_451_544.5 + min_epoch[0] + min_epoch[1] / 86_400.0
    end_jd = 2_451_544.5 + max_epoch[0] + max_epoch[1] / 86_400.0
    bank_offset = align(HEADER_LEN + SECTION_LEN, 64)
    metadata_offset = align(bank_offset + bank_len, 8)
    content_len = align(metadata_offset + len(metadata), 64)
    container = bytearray(content_len)
    container[0:8] = b"OCTANT\0\0"
    struct.pack_into("<H", container, 8, FORMAT_VERSION)
    struct.pack_into("<H", container, 10, HEADER_LEN)
    struct.pack_into("<I", container, 12, 0x0102_0304)
    struct.pack_into("<I", container, 16, 1)  # metadata flag; seal sets chunked
    struct.pack_into("<Q", container, 24, content_len)
    struct.pack_into("<Q", container, 32, HEADER_LEN)
    struct.pack_into("<Q", container, 40, SECTION_LEN)
    struct.pack_into("<I", container, 48, 1)
    struct.pack_into("<QQ", container, 88, metadata_offset, len(metadata))

    base = HEADER_LEN
    struct.pack_into("<H", container, base + 8, TERM_SCHEMA)
    container[base + 10] = 4  # aux table section
    struct.pack_into("<dd", container, base + 16, start_jd, end_jd)
    struct.pack_into("<QQQ", container, base + 32, bank_offset, bank_len, count)
    struct.pack_into("<I", container, base + 64, 5)  # star catalog service id
    struct.pack_into("<H", container, base + 68, 4)  # aux_kind = 4 (bank_mode)

    container[bank_offset:bank_offset + bank_len] = bank
    container[metadata_offset:metadata_offset + len(metadata)] = metadata
    return seal_container(container)


def synthetic_star_seeds() -> dict[str, bytes]:
    entries = [
        {
            "source_id": 32349,
            "ra": 1.7678185359,
            "dec": -0.2916993748,
            "pm_ra": -2.6471311802261773e-6,
            "pm_dec": -5.929610689546401e-6,
            "parallax": 0.37921,
            "rv": 0.0,
            "epoch_day": -3196,
            "epoch_sec": 48600.0,
            "flags": 0x04,  # Hipparcos, HAS_NAME added by the writer
            "name": "HIP 32349",
        },
        {
            "source_id": 91262,
            "ra": 4.8735545728,
            "dec": 0.6768909262,
            "pm_ra": 9.741846108215017e-7,
            "pm_dec": 1.387682199439825e-6,
            "parallax": 0.13023,
            "rv": 0.0,
            "epoch_day": -3196,
            "epoch_sec": 48600.0,
            "flags": 0x04,
            "name": "HIP 91262",
        },
        {
            "source_id": 2947050466531873024,
            "ra": 1.7677851035758358,
            "dec": -0.2918353265829168,
            "pm_ra": -2.237756958776532e-6,
            "pm_dec": -4.433716238562344e-6,
            "parallax": 0.37448958852876103,
            "rv": -5.0,
            "epoch_day": 5844,
            "epoch_sec": 43200.0,
            "flags": 0x09,  # Gaia | HAS_RV
            "name": "",
        },
    ]
    metadata = (
        b'{"format_version":6,"term_schema":9,'
        b'"generator":"fuzz/scripts/make-corpus.py",'
        b'"source":"synthetic star catalog",'
        b'"bank_magic":"OCTAUX1","payload_magic":"OCTSTR1",'
        b'"entry_count":3}'
    )
    return {"star-catalog.octant": star_catalog_container(entries, metadata)}


def synthetic_numeric_seeds() -> dict[str, bytes]:
    seeds: dict[str, bytes] = {}
    seeds["numeric-enc1-derived.octant"] = build_enc1(False)
    seeds["numeric-enc1-stored.octant"] = build_enc1(True)
    seeds["numeric-enc2.octant"] = build_enc2(False)
    seeds["numeric-enc2-index.octant"] = build_enc2(True)
    seeds["numeric-enc3.octant"] = build_enc3(False)
    seeds["numeric-enc3-normalized.octant"] = build_enc3(True)
    # Tabular variants: Lagrange uniform+index, Lagrange nonuniform,
    # Lagrange18 nonuniform, plain Hermite uniform, split Hermite 12-component.
    seeds["numeric-enc4-lagrange-index.octant"] = build_tabular(
        NUM_FLAG_LAGRANGE, 6, 2, 4, True, True
    )
    seeds["numeric-enc4-lagrange.octant"] = build_tabular(
        NUM_FLAG_LAGRANGE, 6, 2, 4, False, False
    )
    seeds["numeric-enc4-lagrange18.octant"] = build_tabular(
        NUM_FLAG_LAGRANGE | NUM_FLAG_LAGRANGE18, 6, 2, 4, False, False
    )
    seeds["numeric-enc4-hermite18.octant"] = build_tabular(
        NUM_FLAG_LAGRANGE18, 6, 2, 4, False, False
    )
    seeds["numeric-enc4-hermite.octant"] = build_tabular(0, 6, 2, 3, True, False)
    seeds["numeric-enc4-split-hermite.octant"] = build_tabular(
        NUM_FLAG_SPLIT_HERMITE, 12, 2, 3, True, False
    )
    seeds["numeric-enc5-mda-type1.octant"] = build_enc5(15)
    seeds["numeric-enc5-mda-type21.octant"] = build_enc5(25)
    seeds["numeric-enc6-kepler-uniform.octant"] = build_enc6(True)
    seeds["numeric-enc6-kepler-nonuniform.octant"] = build_enc6(False)
    seeds["numeric-enc7-elements12.octant"] = build_enc7(12)
    seeds["numeric-enc7-elements17.octant"] = build_enc7(17)
    return seeds


def downgrade_to_v5(container: bytes) -> bytes:
    """Rewrite a valid v6 synthetic container into a valid v5 negative seed."""
    if struct.unpack_from("<H", container, 8)[0] != FORMAT_VERSION:
        raise ValueError("not a v6 container")
    chunk_offset = struct.unpack_from("<Q", container, 120)[0]
    content = bytearray(container[:chunk_offset])
    struct.pack_into("<H", content, 8, V5_FORMAT_VERSION)
    struct.pack_into("<I", content, 52, 0)  # v5 reserved field
    section_count = struct.unpack_from("<I", content, 48)[0]
    for index in range(section_count):
        base = HEADER_LEN + index * SECTION_LEN
        if base + SECTION_LEN > len(content):
            raise ValueError("section table exceeds content")
        struct.pack_into("<H", content, base + 8, V5_TERM_SCHEMA)
        bank_kind = content[base + 10]
        term_offset = struct.unpack_from("<Q", content, base + 32)[0]
        if bank_kind == 1:
            if term_offset + BANK_HEADER_LEN > len(content):
                raise ValueError("analytical bank exceeds content")
            content[term_offset:term_offset + 8] = V5_ANALYTICAL_BANK_MAGIC
            struct.pack_into("<H", content, term_offset + 144, V5_BANK_VERSION)
            content[term_offset + 152:term_offset + 192] = bytes(40)
        elif bank_kind == 2:
            if term_offset + NUMERIC_HEADER_LEN > len(content):
                raise ValueError("numeric bank exceeds content")
            content[term_offset:term_offset + 8] = V5_NUMERIC_BANK_MAGIC
            struct.pack_into("<H", content, term_offset + 8, V5_NUMERIC_BANK_VERSION)
            content[term_offset + 168:term_offset + NUMERIC_HEADER_LEN] = bytes(
                NUMERIC_HEADER_LEN - 168
            )
    return seal_container(content, V5_ROOT_DOMAIN)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT / "fuzz" / "corpus")
    arguments = parser.parse_args()

    output = arguments.out
    if output.exists():
        for child in sorted(output.rglob("*"), reverse=True):
            if child.is_file():
                child.unlink()
            elif child.is_dir():
                child.rmdir()

    sources = {
        "vsop87": [
            ROOT / "data" / "vsop87" / "octant" / f"vsop87{letter}.octant"
            for letter in "abcde"
        ],
        "elp82b": [ROOT / "data" / "elp82b" / "octant" / "elp82b.octant"],
    }

    written = 0
    for group, paths in sources.items():
        for path in paths:
            if not path.is_file():
                print(f"error: missing {path}")
                return 1
            container = path.read_bytes()
            version = struct.unpack_from("<H", container, 8)[0]
            if version != FORMAT_VERSION:
                print(
                    f"error: {path} has format_version {version}, "
                    f"expected {FORMAT_VERSION}"
                )
                return 1
            written += write_seed(output / group, path.name, container)
            # Store only small structural prefixes for the committed multi-MB
            # containers; `fuzz_like` still checks every prefix length in
            # memory, and libFuzzer gets the full container plus all header /
            # section-table / first-bank boundaries.
            for offset in boundaries(container):
                if offset <= 65_536:
                    name = f"{path.stem}-prefix-{offset:08d}.octant"
                    written += write_seed(output / group, name, container[:offset])

    synthetic_seeds: dict[str, bytes] = {
        "planetary-shared.octant": synthetic_shared_container(False),
        "planetary-shared-index.octant": synthetic_shared_container(True),
        "elpmpp02-synthetic.octant": synthetic_mpp02_container(),
        "catalog-chiron.octant": synthetic_catalog_container(),
    }
    synthetic_seeds.update(synthetic_numeric_seeds())
    synthetic_seeds.update(synthetic_pck_seeds())
    synthetic_seeds.update(synthetic_star_seeds())
    for name, seed in synthetic_seeds.items():
        written += write_seed(output / "synthetic", name, seed)
        for offset in boundaries(seed):
            written += write_seed(
                output / "synthetic", f"{Path(name).stem}-prefix-{offset:08d}.octant",
                seed[:offset],
            )

    negative_seeds: dict[str, bytes] = {
        "v5-planetary-shared.octant": downgrade_to_v5(
            synthetic_seeds["planetary-shared.octant"]
        ),
        "v5-analytical.octant": downgrade_to_v5(
            synthetic_seeds["elpmpp02-synthetic.octant"]
        ),
        "v5-numeric-mda-type1.octant": downgrade_to_v5(
            synthetic_seeds["numeric-enc5-mda-type1.octant"]
        ),
        "v5-numeric-mda-type21.octant": downgrade_to_v5(
            synthetic_seeds["numeric-enc5-mda-type21.octant"]
        ),
    }
    for name, seed in negative_seeds.items():
        written += write_seed(output / "negative", name, seed)
        for offset in boundaries(seed):
            written += write_seed(
                output / "negative", f"{Path(name).stem}-prefix-{offset:08d}.octant",
                seed[:offset],
            )

    print(f"wrote {written} seeds under {output}")
    for group in ("vsop87", "elp82b", "synthetic", "negative"):
        directory = output / group
        count = sum(1 for path in directory.iterdir() if path.is_file())
        print(
            f"  {group}: {count} files, "
            f"{sum(p.stat().st_size for p in directory.iterdir())} bytes"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
