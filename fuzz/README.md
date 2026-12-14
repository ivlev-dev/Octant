# Fuzzing the `.octant` container parser

The parser in `crates/octant-data` is a safety boundary: it reads memory-mapped
files that may be truncated, corrupted or produced by a buggy converter. It is
`no_std`, allocation-free and contains no `unsafe`, but a validation mistake
would still be a correctness and availability bug (a panic, an out-of-bounds
slice, an infinite loop) or a way to make the evaluator consume non-finite
coefficients. These targets exist to keep that boundary honest.

Nothing here changes the parser. `crates/**` is untouched.

## Layout

```text
fuzz/
├── Cargo.toml                 cargo-fuzz workspace (libfuzzer-sys)
├── octant.dict                libFuzzer dictionary: magics, versions, sizes
├── fuzz_targets/
│   ├── common.rs              parse + walk every accessor, edit-script helper
│   ├── container.rs           arbitrary bytes, all versions and schemas
│   ├── container_v1.rs        edit script over vsop87a.octant (v1, schema 1)
│   ├── container_v2.rs        edit script over elp82b.octant (v2, schema 3)
│   └── container_schema5.rs   edit script over synthetic OCTBANK2 fixtures
├── seeds/                     two generated schema-5 containers (committed)
├── scripts/make-corpus.py     deterministic corpus and fixture generator
├── fuzz_like/                 standalone harness used when cargo-fuzz is absent
└── run-fuzz-like.sh           one-command fallback runner
```

## What is covered

| Input class | Target | Boundary exercised |
|---|---|---|
| arbitrary bytes | `container` | magic, version, endianness, truncation |
| v1 prefix / field edits | `container_v1`, `container` | 128-byte header, 64-byte section records, 24-byte terms, payload SHA |
| v2 prefix / field edits | `container_v2`, `container` | 112-byte section records, v2 extension, calibration and period fields |
| schema 3 bank | `container_v2` | `OCTBANK` header, `a/b/c/m/coef/cal/period` offsets, overlap rejection |
| schema 5 bank | `container_schema5` | `OCTBANK2` header, `phi0/phi1/S/C` planes, optional `i32` multiplier plane, 64-byte padding |
| every truncation | corpus prefixes + `edit_seed` | short reads, mmap length changes, `total_len` mismatch |

The corpus generator writes prefixes at every structural boundary: 0..128 and
the header fields, the end of the section table, the first term, the last byte
and every 8 KiB. Prefix seeds are intentionally invalid; the property is that
they produce a typed `DataError`, never a panic.

## With cargo-fuzz (recommended)

Requires nightly Rust and `cargo-fuzz`:

```bash
rustup toolchain install nightly
cargo install cargo-fuzz          # network access needed
python3 fuzz/scripts/make-corpus.py

cargo +nightly fuzz run container        -- -dict=fuzz/octant.dict -max_total_time=300
cargo +nightly fuzz run container_v1     -- -dict=fuzz/octant.dict -max_total_time=300
cargo +nightly fuzz run container_v2     -- -dict=fuzz/octant.dict -max_total_time=300
cargo +nightly fuzz run container_schema5 -- -dict=fuzz/octant.dict -max_total_time=300
```

The per-target corpus directories are `fuzz/corpus/<target>`. The generator
creates `v1`, `v2` and `schema5`; point each target at its directory if you
prefer explicit corpora:

```bash
cargo +nightly fuzz run container_v2 fuzz/corpus/v2 -- -dict=fuzz/octant.dict
```

Crashes are written to `fuzz/artifacts/<target>/`. A crash is a release
blocker: reduce it (`cargo fuzz tmin ...`), add it to the seed corpus, and fix
the validator before shipping. Do not silence it by loosening the check.

## Without cargo-fuzz

`cargo-fuzz` is not installed in the current environment. `fuzz_like` builds the
real parser (default features off, release mode) and runs the same corpus with a
deterministic mutation schedule derived from file content, so a failure is
reproducible from the same tree:

```bash
./fuzz/run-fuzz-like.sh 200     # 200 mutations per valid seed
```

It checks:

1. every non-prefix seed parses with `Verify::Payload`;
2. every prefix (all lengths up to 4 KiB, then every 8 KiB, plus the tail)
   either parses or returns a typed error, and every accepted prefix is walked;
3. mutations of each valid seed (bit flips, byte writes, zero runs, block
   copies, truncation) never panic and never expose an unchecked accessor;
4. random buffers up to 4 KiB never panic.

The harness is deterministic: no clock, no OS entropy, fixed mutation budget.
It is not a substitute for coverage-guided fuzzing and does not claim to prove
absence of bugs.

## Seeds and reproducibility

`fuzz/scripts/make-corpus.py` copies the committed containers byte-for-byte and
generates the two schema-5 fixtures. The VSOP2013/VSOP2010/TOP2013/TOP2010
series are **not** used: they are fetch-only under IMCCE conditions and must
never be committed, not even as fuzz seeds. See `docs/licenses.md`.

Generated corpora are ignored by git; the two schema-5 fixtures under
`fuzz/seeds/` are committed so the cargo-fuzz targets build from a fresh clone
without running the generator.
