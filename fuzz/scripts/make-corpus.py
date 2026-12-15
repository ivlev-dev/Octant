#!/usr/bin/env python3
"""Generate deterministic seed corpora for the Octant container fuzzers.

Usage:
    fuzz/scripts/make-corpus.py [--out DIR]

Default output: fuzz/corpus/{vsop87,elp82b,synthetic}.

The real seeds are copied byte-for-byte from the committed schema-6 revision-3
containers (five VSOP87 variants and ELP2000-82B). The `synthetic` group is a
tiny, hand-built VSOP2013 container with three linear-shared banks: an
interleaved `[S_i, C_i]` pair plane with `u16` argument indices, a `ZERO_S`
bank and a `ZERO_C` bank, each with a body-level shared argument table. The
real planetary containers are fetch-only and must never be committed, even as
fuzz seeds.

Prefixes are the point of the exercise: a truncated mmap, a short read or an
interrupted download must produce a typed error, never a panic or an
out-of-bounds read. There are no synthetic legacy fixtures: the parser accepts
only `format_version = 3`, `term_schema = 6` and `bank_version = 3`, so a
synthetic schema-1/3/5 container would only exercise the rejection path.
"""

from __future__ import annotations

import argparse
import hashlib
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

HEADER_LEN = 128
SECTION_LEN = 112
BANK_HEADER_LEN = 192
FORMAT_VERSION = 3
BANK_VERSION = 3

FLAG_LINEAR = 1 << 0
FLAG_SHARED_TABLE = 1 << 2
FLAG_ZERO_S = 1 << 7
FLAG_ZERO_C = 1 << 8
FLAG_INTERLEAVED_SC = 1 << 12


def boundaries(container: bytes) -> list[int]:
    """Structural offsets where a truncation is interesting."""
    if len(container) < HEADER_LEN:
        return list(range(len(container) + 1))
    section_count = struct.unpack_from("<I", container, 48)[0]
    table_end = HEADER_LEN + SECTION_LEN * section_count

    offsets = {
        0, 1, 2, 3, 4, 7, 8, 9, 10, 11, 12, 15, 16, 20, 24, 32, 40, 48, 56,
        64, 88, 96, 104, 112, 120, 127, 128, 129,
        HEADER_LEN + 1, HEADER_LEN + SECTION_LEN - 1, HEADER_LEN + SECTION_LEN,
        HEADER_LEN + SECTION_LEN + 1,
        table_end - 1, table_end, table_end + 1,
        len(container) - 2, len(container) - 1, len(container),
    }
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
    offsets = {offset for offset in offsets if 0 <= offset <= len(container)}
    return sorted(offsets)


def write_seed(directory: Path, name: str, data: bytes) -> int:
    directory.mkdir(parents=True, exist_ok=True)
    (directory / name).write_bytes(data)
    return 1


def align(value: int, alignment: int) -> int:
    return (value + alignment - 1) // alignment * alignment


def linear_shared_bank(
    arguments: list[tuple[float, float]],
    terms: list[tuple[int, float, float]],
    *,
    own_table: bool,
    zero_s: bool = False,
    zero_c: bool = False,
    interleaved: bool = False,
) -> bytes:
    """Build one rev3 linear-shared bank with a body-level phase table."""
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

    buf[0:8] = b"OCTBANK3"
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


def synthetic_shared_container() -> bytes:
    """A minimal VSOP2013 container with rev3 linear-shared banks.

    The IMCCE planetary containers are licence-restricted and therefore not in
    the repository. This seed exercises `u16` argument indices, a body-level
    shared `(phi0, phi1)` table, an interleaved `[S_i, C_i]` pair plane and the
    `ZERO_S`/`ZERO_C` logical zero planes across two bodies. It contains no
    real ephemeris values.
    """
    theory_id = 7  # VSOP2013
    arg_set = 3  # VSOP2013
    param_set = 5  # INPOP10A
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
    total_len = align(cursor, 8)
    container = bytearray(total_len)

    container[0:8] = b"OCTANT\0\0"
    struct.pack_into("<H", container, 8, FORMAT_VERSION)
    struct.pack_into("<H", container, 10, HEADER_LEN)
    struct.pack_into("<I", container, 12, 0x0102_0304)  # endianness marker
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
        struct.pack_into("<H", container, base, body_id)
        container[base + 2] = 1  # heliocentric ecliptic J2000 frame
        container[base + 3] = 3  # elliptic elements
        struct.pack_into("<H", container, base + 4, 2)  # au + rad elements
        container[base + 6] = 1  # TDB
        container[base + 7] = 2  # linear sine/cosine series
        struct.pack_into("<H", container, base + 8, 6)  # schema 6
        container[base + 10] = 0  # alpha
        container[base + 11] = spec["coordinate"]
        struct.pack_into("<H", container, base + 12, 0)  # term_size (bank)
        struct.pack_into("<d", container, base + 16, validity[0])
        struct.pack_into("<d", container, base + 24, validity[1])
        struct.pack_into("<Q", container, base + 32, offsets[index])
        struct.pack_into("<Q", container, base + 40, len(bank))
        struct.pack_into("<Q", container, base + 48, len(spec["terms"]))
        container[base + 64] = 0  # fundamental argument count
        container[base + 65] = 0  # source coefficient count
        container[base + 66] = arg_set
        container[base + 67] = param_set
        container[base + 85] = 0  # max argument power
        container[base + 86] = 0  # cal_kind
        container[base + 87] = 0  # cal_count
        struct.pack_into("<H", container, base + 97, 0)  # series id
        container[base + 99] = 1  # Julian millennium
        container[base + 100] = 1  # linear shared
        container[offsets[index] : offsets[index] + len(bank)] = bank

    digest = hashlib.sha256(container[HEADER_LEN:]).digest()
    container[56:88] = digest
    return bytes(container)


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
                print(f"error: missing {path}", file=sys.stderr)
                return 1
            container = path.read_bytes()
            version = struct.unpack_from("<H", container, 8)[0]
            if version != FORMAT_VERSION:
                print(
                    f"error: {path} has format_version {version}, "
                    f"expected {FORMAT_VERSION}",
                    file=sys.stderr,
                )
                return 1
            written += write_seed(output / group, path.name, container)
            for offset in boundaries(container):
                name = f"{path.stem}-prefix-{offset:08d}.octant"
                written += write_seed(output / group, name, container[:offset])

    synthetic = synthetic_shared_container()
    written += write_seed(output / "synthetic", "planetary-shared.octant", synthetic)
    for offset in boundaries(synthetic):
        name = f"planetary-shared-prefix-{offset:08d}.octant"
        written += write_seed(output / "synthetic", name, synthetic[:offset])

    print(f"wrote {written} seeds under {output}")
    for group in ("vsop87", "elp82b", "synthetic"):
        directory = output / group
        count = sum(1 for path in directory.iterdir() if path.is_file())
        print(
            f"  {group}: {count} files, "
            f"{sum(p.stat().st_size for p in directory.iterdir())} bytes"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
