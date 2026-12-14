#!/usr/bin/env python3
"""Generate deterministic seed corpora for the Octant container fuzzers.

Usage:
    fuzz/scripts/make-corpus.py [--out DIR]

Default output: fuzz/corpus/{vsop87,elp82b}.

The generator never invents data. It copies the committed schema-6 revision-2
containers (five VSOP87 variants and ELP2000-82B) and writes prefixes of them at
every structural boundary.

Prefixes are the point of the exercise: a truncated mmap, a short read or an
interrupted download must produce a typed error, never a panic or an
out-of-bounds read. There are no synthetic legacy fixtures: the parser accepts
only `format_version = 2`, `term_schema = 6`, so a synthetic schema-1/3/5
container would only exercise the rejection path.
"""

from __future__ import annotations

import argparse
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

    print(f"wrote {written} seeds under {output}")
    for group in ("vsop87", "elp82b"):
        directory = output / group
        count = sum(1 for path in directory.iterdir() if path.is_file())
        print(f"  {group}: {count} files, {sum(p.stat().st_size for p in directory.iterdir())} bytes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
