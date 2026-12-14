#!/usr/bin/env python3
"""Generate deterministic seed corpora for the Octant container fuzzers.

Usage:
    fuzz/scripts/make-corpus.py [--out DIR]

Default output: fuzz/corpus/{v1,v2,schema5}.

The generator never invents data. It copies the committed containers and writes
prefixes of them at every structural boundary, then adds two small synthetic
schema-5 containers built here so that the linear-phase bank parser
(`OCTBANK2`, bank offsets, optional multiplier plane) is reachable without the
fetch-only VSOP2013/TOP2013 files.

Prefixes are the point of the exercise: a truncated mmap, a short read or an
interrupted download must produce a typed error, never a panic or an
out-of-bounds read.
"""

from __future__ import annotations

import argparse
import hashlib
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

MAGIC = b"OCTANT\x00\x00"
ENDIANNESS = 0x01020304
HEADER_LEN = 128
V1_SECTION_LEN = 64
V2_SECTION_LEN = 112

# A fixed, small, structurally valid schema-5 container: Mars, one elliptic
# element, three linear-phase terms. Values are finite and otherwise arbitrary;
# they are seeds for a parser, not for an ephemeris.
PHI0 = (0.1, -2.3, 1.7)
PHI1 = (1.0e-4, -3.0e-5, 2.0e-5)
SINE = (1.0e-6, -2.0e-7, 3.0e-8)
COSINE = (4.0e-7, 5.0e-8, -6.0e-9)


def write_u16(buffer: bytearray, offset: int, value: int) -> None:
    struct.pack_into("<H", buffer, offset, value)


def write_u32(buffer: bytearray, offset: int, value: int) -> None:
    struct.pack_into("<I", buffer, offset, value)


def write_u64(buffer: bytearray, offset: int, value: int) -> None:
    struct.pack_into("<Q", buffer, offset, value)


def write_f64(buffer: bytearray, offset: int, value: float) -> None:
    struct.pack_into("<d", buffer, offset, value)


def build_schema5(multipliers: bool) -> bytes:
    count = len(PHI0)
    bank_len = 128 + 4 * count * 8
    multiplier_offset = 0
    if multipliers:
        multiplier_offset = bank_len
        bank_len += 17 * count * 4
        bank_len = (bank_len + 63) // 64 * 64

    total_len = HEADER_LEN + V2_SECTION_LEN + bank_len
    payload = bytearray(total_len - HEADER_LEN)

    # Section record, relative to the start of the payload.
    body_id = 4  # Mars
    write_u16(payload, 0, body_id)
    payload[2] = 1  # frame: heliocentric ecliptic J2000
    payload[3] = 3  # coordinate system: elliptic elements
    write_u16(payload, 4, 2)  # units: AU, rad, dimensionless
    payload[6] = 1  # TDB
    payload[7] = 2  # kind: S*sin + C*cos
    write_u16(payload, 8, 5)  # term_schema
    payload[10] = 0  # alpha
    payload[11] = 1  # coordinate
    write_u16(payload, 12, 0)  # term_size: banks use 0
    write_f64(payload, 16, 990545.0)
    write_f64(payload, 24, 3912545.0)
    write_u64(payload, 32, HEADER_LEN + V2_SECTION_LEN)
    write_u64(payload, 40, bank_len)
    write_u64(payload, 48, count)

    payload[64] = 1  # arg_count
    payload[65] = 0  # coef_count
    payload[66] = 3  # arg_set: VSOP2013
    payload[67] = 0  # param_set
    payload[68] = 4  # arg_ids[0]: Mercury
    payload[85] = 1  # arg_max_power
    payload[86] = 0  # cal_kind
    payload[87] = 0  # cal_count
    payload[88] = 0  # has_period
    write_u16(payload, 97, 0)  # series_id

    # Bank.
    bank = V2_SECTION_LEN
    payload[bank : bank + 8] = b"OCTBANK2"
    write_u64(payload, bank + 8, count)
    write_u64(payload, bank + 16, 128)
    write_u64(payload, bank + 24, 128 + 8 * count)
    write_u64(payload, bank + 32, 128 + 16 * count)
    write_u64(payload, bank + 40, 128 + 24 * count)
    write_u64(payload, bank + 48, multiplier_offset)
    write_u64(payload, bank + 56, 1 if multipliers else 0)
    write_u64(payload, bank + 64, bank_len)
    for index in range(count):
        write_f64(payload, bank + 128 + 8 * index, PHI0[index])
        write_f64(payload, bank + 128 + 8 * count + 8 * index, PHI1[index])
        write_f64(payload, bank + 128 + 16 * count + 8 * index, SINE[index])
        write_f64(payload, bank + 128 + 24 * count + 8 * index, COSINE[index])
    if multipliers:
        plane = bank + multiplier_offset
        for argument in range(17):
            for index in range(count):
                value = 1 if argument == 0 else 0
                struct.pack_into("<i", payload, plane + 4 * (argument * count + index), value)

    header = bytearray(HEADER_LEN)
    header[:8] = MAGIC
    write_u16(header, 8, 2)  # format_version
    write_u16(header, 10, HEADER_LEN)
    write_u32(header, 12, ENDIANNESS)
    write_u32(header, 16, 0)  # flags
    write_u16(header, 20, 7)  # theory_id: VSOP2013 (prototype)
    write_u64(header, 24, total_len)
    write_u64(header, 32, HEADER_LEN)
    write_u64(header, 40, V2_SECTION_LEN)
    write_u32(header, 48, 1)  # section_count
    header[56:88] = hashlib.sha256(payload).digest()

    container = bytes(header) + bytes(payload)
    assert len(container) == total_len
    return container


def boundaries(container: bytes) -> list[int]:
    """Structural offsets where a truncation is interesting."""
    version = struct.unpack_from("<H", container, 8)[0]
    record_len = V1_SECTION_LEN if version == 1 else V2_SECTION_LEN
    section_count = struct.unpack_from("<I", container, 48)[0]
    table_len = record_len * section_count
    table_end = HEADER_LEN + table_len

    offsets = {
        0, 1, 2, 3, 4, 7, 8, 9, 10, 11, 12, 15, 16, 20, 24, 32, 40, 48, 56,
        64, 88, 96, 104, 112, 120, 127, 128, 129,
        HEADER_LEN + 1, HEADER_LEN + record_len - 1, HEADER_LEN + record_len,
        HEADER_LEN + record_len + 1,
        table_end - 1, table_end, table_end + 1,
        table_end + 7, table_end + 8, table_end + 9,
        len(container) - 2, len(container) - 1, len(container),
    }
    offsets = {offset for offset in offsets if 0 <= offset <= len(container)}
    return sorted(offsets)


def write_seed(directory: Path, name: str, data: bytes) -> int:
    directory.mkdir(parents=True, exist_ok=True)
    (directory / name).write_bytes(data)
    return 1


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
        "v1": [
            ROOT / "data" / "vsop87" / "octant" / f"vsop87{letter}.octant"
            for letter in "abcde"
        ],
        "v2": [ROOT / "data" / "elp82b" / "octant" / "elp82b.octant"],
    }

    written = 0
    for group, paths in sources.items():
        for path in paths:
            if not path.is_file():
                print(f"error: missing {path}", file=sys.stderr)
                return 1
            container = path.read_bytes()
            written += write_seed(output / group, path.name, container)
            for offset in boundaries(container):
                name = f"{path.stem}-prefix-{offset:08d}.octant"
                written += write_seed(output / group, name, container[:offset])

    synthetic = {
        "schema5-basic.octant": build_schema5(multipliers=False),
        "schema5-multipliers.octant": build_schema5(multipliers=True),
    }
    seeds_dir = ROOT / "fuzz" / "seeds"
    for name, container in synthetic.items():
        # The cargo-fuzz targets embed these two fixtures with include_bytes!.
        # They are small, generated and committed so that schema 5 is reachable
        # without the fetch-only VSOP/TOP files.
        written += write_seed(seeds_dir, name, container)
        written += write_seed(output / "schema5", name, container)
        for offset in boundaries(container):
            written += write_seed(
                output / "schema5",
                f"{name[:-len('.octant')]}-prefix-{offset:08d}.octant",
                container[:offset],
            )

    print(f"wrote {written} seeds under {output}")
    for group in ("v1", "v2", "schema5"):
        directory = output / group
        count = sum(1 for path in directory.iterdir() if path.is_file())
        print(f"  {group}: {count} files, {sum(p.stat().st_size for p in directory.iterdir())} bytes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
