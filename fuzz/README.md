# Fuzzing the `.octant` container parser

The parser in `crates/octant-data` is a safety boundary: it reads memory-mapped
files that may be truncated, corrupted or produced by a buggy converter. The
parsing/validation path is `no_std`, allocation-free and free of `unsafe`
(three audited zero-copy `F64Array`/`I16Array`/`U16Array::as_slice` helpers in
`container.rs` are the only `allow(unsafe_code)` there; see THREAT_MODEL T-11),
but a validation mistake would still be a correctness and availability bug (a panic, an out-of-bounds
slice, an infinite loop) or a way to make the evaluator consume non-finite
coefficients. These targets exist to keep that boundary honest.

Nothing here changes the parser. `crates/**` is untouched. The only accepted
wire format is `format_version = 5`, `term_schema = 8` with 128-byte header and
section records, analytical `OCTBANK4` banks (`bank_version = 4`), numerical
`OCTNUM4` banks (`bank_version = 4`) and an optional `OCTIDX1` container index;
there are no legacy schema-1/3/5/6 targets or seeds and legacy container versions
v1..v4 are rejected (`UnsupportedVersion { found, supported: 5 }`).

## Layout

```text
fuzz/
├── Cargo.toml                 cargo-fuzz workspace (libfuzzer-sys)
├── octant.dict                libFuzzer dictionary: magics, versions, flags
├── fuzz_targets/
│   ├── common.rs              parse + walk every accessor, edit-script helper
│   ├── container.rs           arbitrary bytes, current v5 layout
│   ├── container_v4.rs        edit script over elp82b.octant (v5)
│   └── theories.rs            Planetary/Elp82b/Dataset::from_bytes caches
├── scripts/make-corpus.py     deterministic prefix corpus generator
├── fuzz_like/                 standalone harness used when cargo-fuzz is absent
└── run-fuzz-like.sh           one-command fallback runner
```

## What is covered

| Input class | Target | Boundary exercised |
|---|---|---|
| arbitrary bytes | `container` | magic, format version, endianness, truncation |
| ELP82B prefix / field edits | `container_v4`, `container` | 128-byte section records, `OCTBANK4` bank header (bank_version 4), zero/interleaved planes, calibration/period/linear planes, `u16` indices, chunked SHA-256 table/root |
| theory caches | `theories` | `Planetary::from_bytes`, `Elp82b::from_bytes`, VSOP87 `Dataset::from_bytes`: section caches, shared argument tables, kernel bounds |
| every truncation | corpus prefixes + `edit_seed` | short reads, mmap length changes, `total_len` mismatch |
| optional index | `synthetic/planetary-shared-index.octant` | `OCTIDX1` pair/edge tables, section references, index bounds |
| numerical banks | `synthetic/numeric-*.octant` | all `OCTNUM4` encodings 1..7 (stored/derived velocity, normalized velocity, Lagrange/Lagrange18/Hermite/split-Hermite grids and block indexes, MDA, Kepler uniform/nonuniform, Elements 12/17), compact exact-payload fixed record strides (legacy 64-byte padded zero-tail strides covered by unit tests), record accessors and flags |
| unsupported legacy ids | `container` | `format_version != 5`, `term_schema != 8` and `bank_version != 4` are rejected with a typed error |

The corpus generator writes prefixes at every structural boundary: 0..128 and
the header fields, the end of the section table, every bank start/header/end,
the last byte and every 8 KiB. Prefix seeds are intentionally invalid; the
property is that they produce a typed `DataError`, never a panic.

The committed `vsop87a..e.octant` and `elp82b.octant` v5 files are the real
seeds. `make-corpus.py` generates the synthetic analytic shared-table layout
(with and without `OCTIDX1` index) and compact synthetic `OCTNUM4` seeds for
every encoding, flag family and index variant (encodings 1/3/5 use exact
compact payload strides and 64-byte-aligned banks; legacy padded zero-tail
strides are covered by the unit tests in `octant-data`). The full
corpus contains **1 185 seeds** (including the v5 chunk table/root boundaries;
~13 MB); it stays in the low double-digit megabytes. The synthetic containers contain no real ephemeris
values; they exist because the IMCCE planetary containers and JPL DE kernels
are fetch-only and cannot be committed. No synthetic legacy containers are
generated: schema-1/3/5/6 inputs would only exercise the rejection path.

## With cargo-fuzz (recommended)

Requires nightly Rust and `cargo-fuzz`:

```bash
rustup toolchain install nightly
cargo install cargo-fuzz          # network access needed
python3 fuzz/scripts/make-corpus.py

cargo +nightly fuzz run container    -- -dict=fuzz/octant.dict -max_total_time=300
cargo +nightly fuzz run container_v4 -- -dict=fuzz/octant.dict -max_total_time=300
cargo +nightly fuzz run theories fuzz/corpus/synthetic -- -dict=fuzz/octant.dict -max_total_time=300
```

The per-target corpus directories are `fuzz/corpus/<target>`. The generator
creates `vsop87`, `elp82b` and `synthetic`; point `container_v4` at the ELP
group if you prefer an explicit corpus:

```bash
cargo +nightly fuzz run container_v4 fuzz/corpus/elp82b -- -dict=fuzz/octant.dict
```

Crashes are written to `fuzz/artifacts/<target>/`. A crash is a release
blocker: reduce it (`cargo fuzz tmin ...`), add it to the seed corpus, and fix
the validator before shipping. Do not silence it by loosening the check.

## Without cargo-fuzz

`cargo-fuzz` is not installed in every environment. `fuzz_like` builds the real
parser (default features off, release mode) and runs the same corpus with a
deterministic mutation schedule derived from file content, so a failure is
reproducible from the same tree:

```bash
./fuzz/run-fuzz-like.sh 200     # 200 mutations per valid seed (100 OK reported)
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

`fuzz/scripts/make-corpus.py` copies the committed v5 containers byte-for-byte,
builds the synthetic shared-table and numeric seeds described above, and
generates prefixes for all of them. The real
VSOP2013/VSOP2010/TOP2013/TOP2010 and JPL DE series are **not** used: they are
fetch-only and must never be committed, not even as fuzz seeds. See
`docs/licenses.md`.

Generated corpora are ignored by git. `container_v4` embeds the committed ELP82B
container with `include_bytes!`, so a fresh clone builds without running the
generator; the `theories` target starts from the generated corpus directories
(`vsop87`, `elp82b`, `synthetic`). Set `OCTANT_FUZZ_CORPUS_DIR` to keep a
generated corpus outside the worktree (the CI job does this).
