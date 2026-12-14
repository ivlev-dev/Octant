#!/usr/bin/env python3
"""Generate deterministic seed corpora for the Octant container fuzzers.

Usage:
    fuzz/scripts/make-corpus.py [--out DIR]

Default output: fuzz/corpus/{vsop87,elp82b,synthetic}.

The real seeds are copied byte-for-byte from the committed schema-6 revision-2
containers (five VSOP87 variants and ELP2000-82B). The `synthetic` group is a
tiny, hand-built VSOP2013 container with the body-level shared argument table
that the IMCCE containers use; the real planetary containers are fetch-only and
must never be committed, even as fuzz seeds.

Prefixes are the point of the exercise: a truncated mmap, a short read or an
interrupted download must produce a typed error, never a panic or an
out-of-bounds read. There are no synthetic legacy fixtures: the parser accepts
only `format_version = 2`, `term_schema = 6`, so a synthetic schema-1/3/5
container would only exercise the rejection path.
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


def boundaries(container: bytes) -> list[int]:
    """Structural offsets where a truncation is interesting."""
    section_count = struct.unpack_from("<I", container, 48)[0]
    table_end = HEADER_LEN + SECTION_LEN * section_count

    offsets = {
        0, 1, 2, 3, 4, 7, 8, 9, 10, 11, 12, 15, 16, 20, 24, 32, 40, 48, 56,
        64, 88, 96, 104, 112, 120, 127, 128, 129,
        HEADER_LEN + 1, HEADER_LEN + SECTION_LEN - 1, HEADER_LEN + SECTION_LEN,
        HEADER_LEN + SECTION_LEN + 1,
        table_end - 1, table_end, table_end + 1,
        table_end + BANK_HEADER_LEN - 1, table_end + BANK_HEADER_LEN,
        table_end + BANK_HEADER_LEN + 1,
        len(container) - 2, len(container) - 1, len(container),
    }
    offsets = {offset for offset in offsets if 0 <= offset <= len(container)}
    return sorted(offsets)


def write_seed(directory: Path, name: str, data: bytes) -> int:
    directory.mkdir(parents=True, exist_ok=True)
    (directory / name).write_bytes(data)
    return 1


def align(value: int, alignment: int) -> int:
    return (value + alignment - 1) // alignment * alignment


def synthetic_shared_container() -> bytes:
    """A minimal VSOP2013 container with one shared-table linear bank.

    The IMCCE planetary containers are licence-restricted and therefore not in
    the repository. This seed exercises the *layout* (`bank_mode = linear
    shared`, one body-level `(phi0, phi1)` table and `u32` term indices) with
    two terms and no real ephemeris values.
    """
    theory_id = 7  # VSOP2013
    arg_set = 3  # VSOP2013
    param_set = 5  # INPOP10A
    body_id = 1  # Mercury
    validity = (260_045.0, 4_643_045.0)  # documented VSOP2013 window

    terms = [
        (0.0, 1.0, 0.0, 0.387_098_309_884),
        (0.5, 2.0, 0.01, 0.1),
    ]
    table: list[tuple[float, float]] = []
    indices: list[int] = []
    for phase0, phase1, _, _ in terms:
        slot = next(
            (
                index
                for index, pair in enumerate(table)
                if pair == (phase0, phase1)
            ),
            None,
        )
        if slot is None:
            slot = len(table)
            table.append((phase0, phase1))
        indices.append(slot)

    count = len(terms)
    argument_count = len(table)
    bank_len = BANK_HEADER_LEN + argument_count * 16
    for size in (8, 8, 4):
        bank_len = align(bank_len, 64) + count * size
    bank_len = align(bank_len, 64)

    bank_offset = align(HEADER_LEN + SECTION_LEN, 64)
    total_len = align(bank_offset + bank_len, 8)
    container = bytearray(total_len)

    container[0:8] = b"OCTANT\0\0"
    struct.pack_into("<H", container, 8, 2)  # format_version
    struct.pack_into("<H", container, 10, HEADER_LEN)
    struct.pack_into("<I", container, 12, 0x0102_0304)  # endianness marker
    struct.pack_into("<I", container, 16, 0)  # no metadata
    struct.pack_into("<H", container, 20, theory_id)
    struct.pack_into("<Q", container, 24, total_len)
    struct.pack_into("<Q", container, 32, HEADER_LEN)
    struct.pack_into("<Q", container, 40, SECTION_LEN)
    struct.pack_into("<I", container, 48, 1)

    base = HEADER_LEN
    struct.pack_into("<H", container, base, body_id)
    container[base + 2] = 1  # heliocentric ecliptic J2000 frame
    container[base + 3] = 3  # elliptic elements
    struct.pack_into("<H", container, base + 4, 2)  # au + rad elements
    container[base + 6] = 1  # TDB
    container[base + 7] = 2  # linear sine/cosine series
    struct.pack_into("<H", container, base + 8, 6)  # schema 6
    container[base + 10] = 0  # alpha
    container[base + 11] = 2  # mean longitude
    struct.pack_into("<H", container, base + 12, 0)  # schema-6 bank
    struct.pack_into("<d", container, base + 16, validity[0])
    struct.pack_into("<d", container, base + 24, validity[1])
    struct.pack_into("<Q", container, base + 32, bank_offset)
    struct.pack_into("<Q", container, base + 40, bank_len)
    struct.pack_into("<Q", container, base + 48, count)
    container[base + 64] = 0  # fundamental argument count
    container[base + 65] = 0  # source coefficient count
    container[base + 66] = arg_set
    container[base + 67] = param_set
    container[base + 85] = 0  # max argument power
    struct.pack_into("<H", container, base + 97, 0)  # series id
    container[base + 99] = 1  # Julian millennium
    container[base + 100] = 1  # linear shared

    bank = memoryview(container)[bank_offset : bank_offset + bank_len]
    cursor = BANK_HEADER_LEN + argument_count * 16
    for phase0, phase1 in table:
        slot = table.index((phase0, phase1))
        struct.pack_into("<d", bank, BANK_HEADER_LEN + slot * 8, phase0)
        struct.pack_into("<d", bank, BANK_HEADER_LEN + argument_count * 8 + slot * 8, phase1)
    plane_offsets = []
    for size in (8, 8, 4):
        cursor = align(cursor, 64)
        plane_offsets.append(cursor)
        cursor += count * size
    sine_offset, cosine_offset, index_offset = plane_offsets
    for slot, ((_, _, sine, cosine), index) in enumerate(zip(terms, indices)):
        struct.pack_into("<d", bank, sine_offset + slot * 8, sine)
        struct.pack_into("<d", bank, cosine_offset + slot * 8, cosine)
        struct.pack_into("<I", bank, index_offset + slot * 4, index)

    bank[0:8] = b"OCTBANK3"
    struct.pack_into("<Q", bank, 8, 1 | 4)  # linear + shared table
    struct.pack_into("<Q", bank, 16, count)
    struct.pack_into("<Q", bank, 24, bank_offset + BANK_HEADER_LEN)
    struct.pack_into("<Q", bank, 32, argument_count)
    struct.pack_into("<Q", bank, 40, sine_offset)
    struct.pack_into("<Q", bank, 48, cosine_offset)
    struct.pack_into("<Q", bank, 56, index_offset)
    struct.pack_into("<Q", bank, 136, bank_len)
    struct.pack_into("<H", bank, 144, 2)  # bank_version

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
            if version != 2:
                print(f"error: {path} has format_version {version}, expected 2", file=sys.stderr)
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
        print(f"  {group}: {count} files, {sum(p.stat().st_size for p in directory.iterdir())} bytes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
