# Octant — архитектура

Статус: архитектурный документ; отражает состояние после `9109b42`
(`octant-series`, v2-архив, ELP2000-82B, VSOP/TOP fetch-only).
Дата: 2026-12-14.
Область: VSOP87 A–E (v0.1), ELP2000-82B (v0.2), VSOP2013/VSOP2010 и
TOP2013/TOP2010 (v0.3, fetch-only), общие ядра `octant-series` (v0.4).
Формат данных: единый self-describing контейнер `.octant` v1/v2; release-архив
`octant-data-v2.tar.zst` (VSOP87 + ELP2000-82B).

Финальные решения, учтённые в документе:

- **B1:** по умолчанию `position/state -> Result`, вне validity — `EvalError::OutOfRange`; экстраполяция только явным `extrapolate()`; clamp отсутствует.
- **B2:** EMB (A) и Sun (E) — first-class тела; feature-флаги по вариантам.
- **B6/B7:** mmap **везде** (bundled и пользовательские пути); core `forbid(unsafe_code)`; loader `deny(unsafe_code)` + ровно один `#[allow(unsafe_code)]`; checksum, fstat/TOCTOU, read-only, path allowlist, документированный SIGBUS. Copy fallback — опционально, не по умолчанию.
- **B10 (v0.4, общие ядра, реализовано):** ровно **два** unsafe-сайта в workspace: `octant-data/src/mmap.rs` (mmap) и `octant-series/src/sincos/x86.rs` (AVX2 256-bit primary + SSE4.1 fallback intrinsics). Каждый — один `#[allow(unsafe_code)]` + SAFETY-комментарии; всё остальное `forbid(unsafe_code)`, включая все теоретические крейты (`octant-vsop87`, `octant-elp2000`, `octant-planetary`). `sin`/`cos`, коэффициенты, редукция и dispatch живут в `octant-series`; в теориях остаются только их термовые циклы. SIMD включается feature `simd` (default), отключается `force-scalar`, параллелизм — `parallel`. См. §6.3 и §9.1.
- **B5:** **VSOP87**-данные считаются public domain по решению пользователя; явной лицензии нет; `NOTICE` + атрибуция Bretagnon & Francou (1988); код MIT/Apache; данные не перелицензируются; риск зафиксирован. Для ELP82B/MPP02 статус отдельный (не предполагать public domain автоматически).
- **B8:** отдельный data-архив `tar.zst` + manifest + `SHA256SUMS`; явный путь/`OCTANT_DATA_DIR`; данные не входят в `.crate`.
- **Roadmap:** v0.1 VSOP87 A–E → v0.2 **ELP2000-82B** → v0.3 **VSOP2013+TOP2013+VSOP2010+TOP2010** (все четыре в одном крейте `octant-planetary`, fetch-only) → v0.4 `octant-series` (общие ядра, **реализовано**) → v0.5 ELP/MPP02 (official-only) → v0.6 JPL DE.
- **B9:** спецификация `.dat` VSOP2013/TOP2013 — v0.3, VSOP2010/TOP2010 — v0.4; в v0.1 не проектируется.

---

## 1. Проверенные факты и уточнения

1. **Членов 208 823, а не ~150 тыс.** A–E: 42 файла, 26.6 MiB текста, 208 823 термина. По версиям: A — 42 520, B — 35 080, C — 47 766, D — 31 577, E — 51 880.
2. **Целые в строке термина.** Fortran-формат: `1x,4i1,i5,12i3,f15.11,2f18.11,f14.11,f20.11`. После четырёх служебных кодов идут **номер терма (i5) + 12 мультипликаторов (12×i3)** — всего 13 целых, если считать их вместе. Далее `S`, `K`, `A`, `B`, `C`. В контейнер идут только `A`, `B`, `C`; `S`, `K`, мультипликаторы проверяются при конвертации.
3. **Заголовок серии:** `iv` (1..5), `bo` (тело), `ic` (координата 1..3), `it` (alpha 0..5), `in` (число членов). Колонки 1-based: `iv` 18, `bo` 23–29, `ic` 42, `it` 60, `in` 61–67.
4. **Нулевые серии не пишутся.** В файлах 13–18 заголовков вместо 18 (3 координаты × 6 степеней). В контейнере отсутствующая серия просто отсутствует; вычислитель даёт нулевой вклад.
5. **`vsop87.chk`:** 500 блоков × 4 строки = 2000 строк. 420 блоков A–E (A 90, B/C/D по 80, E 90) и 80 блоков версии 0 (эллиптические элементы). Версия 0 в v0.1 не поддерживается; тест явно проверяет 420 сверенных и 80 пропущенных.
6. **Тела:**
   - A: Mercury, Venus, Earth, EMB, Mars, Jupiter, Saturn, Uranus, Neptune (9);
   - B/C/D: Mercury, Venus, Earth, Mars, Jupiter, Saturn, Uranus, Neptune (8);
   - E: Sun, Mercury, Venus, Earth, Mars, Jupiter, Saturn, Uranus, Neptune (9).
7. **Время и единицы:** AU, радианы; скорости AU/день, рад/день. `T = (JD_TDB − 2451545.0) / 365250`. API — `JulianDate<Tdb>`; UTC не принимается; TDB ≈ TT.
8. **Точность p0:** Mercury 0.6e-8, Venus 2.5e-8, Earth 2.5e-8, Mars 10e-8, Jupiter 35e-8, Saturn 70e-8, Uranus 8e-8, Neptune 42e-8. Интервалы: внутренние ±4000 лет, Jupiter/Saturn ±2000, Uranus/Neptune ±6000. Для EMB/Sun опубликованного p0 нет — не выдумывать.
9. **Официальные `.dat` VSOP2010/2013/TOP2010/2013 — текстовые fixed-width, не бинарные.** Reference Fortran (`VSOP2013.f`, `VSOP2010.f`, `TOP2010.f`) читает их форматированным `read`. mmap к ним применим, но это mmap текста + парсинг. Спецификация их парсинга — v0.3/v0.4 (B9); ELP82B — v0.2. Контейнерный слой от этого не зависит.
10. **Локальные данные:** все 42 файла присутствуют, все строки 132 символа. Это не отменяет manifest/SHA256/checksum-проверки.
11. **ELP:** ELP2000-82B — IMCCE, 36 файлов, 37 872 терма, arcsec/km, аргументы в файлах **D,l′,l,F**, main args до t^4, возмущения t^0..t^1, амплитуда t^0..t^2, t^3 нет; v0.2. ELP/MPP02 — официальный SYRTE/IMCCE, 6 файлов, 35 901 терм, 13 аргументов, LLR/DE405/DE406; GitHub `ytliu0/ElpMpp02` (GPL-3.0) — только сверка, не поставка.

---

## 2. Workspace и crates

```
Octant/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── rustfmt.toml
├── .gitattributes
├── .gitignore
├── README.md
├── LICENSE-MIT
├── LICENSE-APACHE
├── NOTICE
├── CHANGELOG.md
├── .github/workflows/ci.yml
├── data/
│   ├── vsop87/                          # VSOP87, вендорено byte-for-byte
│   │   ├── README, vsop87.doc, vsop87.chk
│   │   ├── VSOP87A.mer … VSOP87E.sun    # 42 raw-файла
│   │   ├── PROVENANCE.md, SHA256SUMS
│   │   └── octant/
│   │       ├── vsop87a.octant … vsop87e.octant   # container v1
│   │       ├── manifest.toml
│   │       └── SHA256SUMS
│   └── elp82b/                          # ELP2000-82B, вендорено byte-for-byte
│       ├── ELP1 … ELP36, README, elp82b.ps
│       ├── PROVENANCE.md, SHA256SUMS
│       └── octant/
│           ├── elp82b.octant            # container v2, 36 sections
│           ├── manifest.toml
│           └── SHA256SUMS
├── dist/                                # gitignored release output
│   ├── octant-data-v2.tar.zst
│   └── SHA256SUMS
├── crates/
│   ├── octant-core/
│   │   ├── Cargo.toml
│   │   └── src/{lib.rs,time.rs,coords.rs,frame.rs,error.rs}
│   ├── octant-series/                   # sin/cos: AVX2 primary, SSE4.1/scalar fallback
│   │   ├── Cargo.toml
│   │   └── src/{lib.rs,sincos/{mod,coeffs,portable,reference,x86,bank,tests}.rs}
│   ├── octant-data/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── container.rs             # generic header/section/terms
│   │       ├── store.rs                 # DataStore, DataRoot, MmapStore, optional CopyStore
│   │       ├── error.rs                 # DataError, LoadError
│   │       ├── checksum.rs              # SHA256/CRC32C helpers
│   │       ├── ids.rs                   # theory/body/frame/coord/units enums
│   │       ├── path.rs                  # allowlist, canonicalization, fstat/TOCTOU
│   │       └── mmap.rs                  # unsafe-сайт №1 (mmap)
│   ├── octant-vsop87/
│   │   ├── Cargo.toml
│   │   ├── src/
│   │   │   ├── lib.rs
│   │   │   ├── error.rs                 # EvalError
│   │   │   ├── eval/{mod.rs,tests.rs}   # термовой цикл; ядра — в octant-series
│   │   │   ├── dataset.rs               # generic VSOP87 dataset over container
│   │   │   ├── file.rs                  # std mmap/copy loader
│   │   │   ├── variant.rs               # macro для A–E
│   │   │   └── vsop87/{mod.rs,a.rs,b.rs,c.rs,d.rs,e.rs}
│   │   └── tests/{format.rs,oracle.rs,consistency.rs,derivative.rs,security.rs}
│   ├── octant-elp2000/
│   │   ├── Cargo.toml
│   │   ├── src/
│   │   │   ├── lib.rs                   # Elp82b, LunarState, features
│   │   │   ├── dataset.rs               # v2 validation, state/state_batch
│   │   │   ├── series.rs                # SeriesView, SeriesAudit, linear-phase cache
│   │   │   ├── model.rs / args.rs       # constants, argument polynomials, calibration
│   │   │   ├── precession.rs            # P/Q matrix and its derivative
│   │   │   ├── eval.rs                  # spherical sums, assembly, conversions
│   │   │   ├── math.rs / bytes.rs       # portable math, byte views
│   │   │   ├── kernel/mod.rs            # lanes/scalar dispatch (ядра в octant-series)
│   │   │   └── file.rs                  # std mmap/copy loader
│   │   ├── benches/elp82b.rs
│   │   └── tests/{structural,table_h,fortran_grid,kernels,batch,boundaries,libm_smoke}.rs
│   ├── octant-planetary/
│   │   ├── Cargo.toml
│   │   ├── src/
│   │   │   ├── lib.rs                   # Planetary, Strategy, Workspace, features
│   │   │   ├── dataset.rs               # container validation, state/state_batch
│   │   │   ├── series.rs                # shared/dense accumulation over schema-6 rev2 bank
│   │   │   ├── theory.rs                # GM sets, validity windows, Body/Theory
│   │   │   ├── eval.rs                  # ELLXYZ, normalise, ICRF rotation
│   │   │   ├── kernel.rs                # scalar/shared/libm dispatch
│   │   │   ├── math.rs                  # portable math helpers
│   │   │   └── file.rs                  # std mmap/copy loader
│   │   ├── benches/planetary.rs
│   │   └── tests/{structural,kernels,batch,boundaries,libm_smoke,reference}.rs
│   ├── octant-tests/
│   │   └── benches/eval.rs
│   └── octant/
│       ├── Cargo.toml
│       └── src/lib.rs
├── xtask/
│   ├── Cargo.toml                       # publish = false
│   └── src/
│       ├── main.rs, config.rs, container.rs, container6.rs, convert.rs, dump.rs
│       ├── inputs.rs, manifest_out.rs, package.rs, parse.rs
│       ├── sha256.rs, spec.rs, sums.rs, validate.rs
│       ├── elp82b/{mod,calibration,check,container,convert,dump,inputs,manifest_out,parse,reference,spec}.rs
│       ├── planetary/{mod,check,convert,dump,eval,inputs,manifest_out,parse,theory,writer}.rs
│       └── vsop87/{mod,convert6,check6,manifest_out}.rs
├── fuzz/                                # cargo-fuzz targets + fuzz_like fallback
└── docs/
    ├── architecture.md
    ├── container.md                     # спецификация контейнера
    ├── data.md
    ├── licenses.md
    ├── planetary.md
    ├── elp2000.md
    ├── system.md
    └── benchmarks.md
```

### Граф зависимостей

```
octant-core (no_std, без зависимостей)
     ↑
octant-data (no_std; std/mmap опционально)
     ↑
octant-vsop87 (no_std; std/mmap/libm; per-variant features)
     ↑
octant (facade)

xtask (std; зависит от octant-data для валидации формата)
```

- `octant-core` — время, координаты, frame, `TimeError`.
- `octant-data` — unified container, stores, checksum, ошибки, IDs, path security. Не знает теорий.
- `octant-vsop87` — семантика VSOP87 и вычислитель.
- `octant` — facade.
- `xtask` — конвертер/проверка/упаковка, без сети.

Публикуются `octant-core`, `octant-data`, `octant-vsop87`, `octant`; lockstep `0.1.x`. `xtask` — `publish = false`.

---

## 3. `octant-core`

`#![no_std]`, `#![forbid(unsafe_code)]`, без зависимостей.

### 3.1. Время

```rust
pub const JD_J2000: f64 = 2_451_545.0;
pub const DAYS_PER_JULIAN_MILLENNIUM: f64 = 365_250.0;

pub trait Scale: sealed::Sealed + Copy + 'static {}
pub struct Tdb;
impl Scale for Tdb {}

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct JulianDate<S: Scale> {
    jd: f64,
    _scale: PhantomData<fn() -> S>,
}

impl<S: Scale> JulianDate<S> {
    pub const fn from_jd_unchecked(jd: f64) -> Self;
    pub fn from_jd(jd: f64) -> Result<Self, TimeError>;
    pub const fn to_jd(self) -> f64;
    pub fn julian_centuries(self) -> f64;
    pub fn julian_millennia(self) -> f64;
}

impl JulianDate<Tdb> {
    pub const J2000: Self;
}
```

- `from_jd` — non-finite → `TimeError::NonFinite`.
- `from_jd_unchecked` — для `const`/внутренних нужд, инвариант finite.
- `Tdb` — маркер; `Tt`/`Utc` — будущее.

### 3.2. Координаты и frame

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cartesian { pub x: f64, pub y: f64, pub z: f64 } // AU

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spherical {
    pub longitude: f64, // rad, не нормализуется
    pub latitude: f64,  // rad
    pub radius: f64,    // AU
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State<C> {
    pub position: C,
    pub velocity: C,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    HeliocentricEclipticJ2000,
    HeliocentricEclipticOfDate,
    BarycentricEclipticJ2000,
}
```

- `Spherical::normalized_longitude()` — opt-in.
- `Cartesian/Spherical::to_array`, `State::position_array/velocity_array`.

### 3.3. Ошибки

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeError { NonFinite }
```

---

## 4. `octant-data`: stores, container, security

`#![no_std]` по умолчанию; `std`/`mmap` — features. `#![deny(unsafe_code)]`; ровно один `#[allow(unsafe_code)]` в `mmap.rs` (unsafe-сайт №1).

### 4.1. `DataStore`, `DataRoot`, `MmapStore`

```rust
pub trait DataStore {
    fn as_bytes(&self) -> &[u8];
}

impl DataStore for [u8] { /* … */ }
impl<const N: usize> DataStore for [u8; N] { /* … */ }

#[cfg(feature = "std")]
pub struct DataRoot {
    root: PathBuf,          // canonicalized
    max_file_size: u64,
}

#[cfg(feature = "std")]
impl DataRoot {
    pub fn new(root: impl AsRef<Path>) -> Result<Self, LoadError>;
}

#[cfg(feature = "mmap")]
impl DataRoot {
    pub fn open(&self, file_name: &str) -> Result<MmapStore, LoadError>;
    pub fn open_path(&self, path: impl AsRef<Path>) -> Result<MmapStore, LoadError>;
}

#[cfg(all(feature = "std", feature = "copy-fallback"))]
impl DataRoot {
    pub fn open_copy(&self, file_name: &str) -> Result<CopyStore, LoadError>;
    pub fn open_path_copy(&self, path: impl AsRef<Path>) -> Result<CopyStore, LoadError>;
}

#[cfg(feature = "mmap")]
pub struct MmapStore {
    file: std::fs::File,    // kept for fstat/lifetime
    mmap: memmap2::Mmap,    // read-only
    /* metadata snapshot: dev/inode/size */
}

#[cfg(feature = "mmap")]
impl MmapStore {
    pub fn as_bytes(&self) -> &[u8];
}
#[cfg(feature = "mmap")]
impl DataStore for MmapStore { /* … */ }

#[cfg(all(feature = "std", feature = "copy-fallback"))]
pub struct CopyStore { bytes: Vec<u8> }
#[cfg(all(feature = "std", feature = "copy-fallback"))]
impl CopyStore {
    pub fn open_user(root: &DataRoot, file_name: &str) -> Result<Self, LoadError>;
    pub fn as_bytes(&self) -> &[u8];
}

#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub enum Store {
    #[cfg(feature = "mmap")] Mmap(MmapStore),
    #[cfg(feature = "copy-fallback")] Copy(CopyStore),
}
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
impl DataStore for Store { /* … */ }
```

- **MMAP ВЕЗДЕ.** И bundled, и пользовательские пути открываются через read-only mmap (`MmapOptions::map`, не `map_mut`).
- `DataRoot::open(file_name)`:
  - `file_name` — только один normal component, без `/`, `\`, `..`, абсолютных путей; расширение `.octant`.
  - join с canonical root; открыть file read-only; на Unix — `O_NOFOLLOW` (через `OpenOptionsExt`, без unsafe в нашем коде); на Windows — проверка reparse point/symlink.
  - `fstat` по fd (`File::metadata`): regular file, размер > 0 и ≤ `max_file_size`.
  - mmap read-only; после map — повторный `fstat`, сравнить dev/inode/size; при изменении — `LoadError::SizeChanged`.
  - SHA256 payload проверяется после map.
- `DataRoot::open_path(path)` — явный путь, но обязан быть под canonical root; иначе `LoadError::PathNotAllowed`. Та же проверка symlink/regular/fstat/TOCTOU.
- **Path allowlist:** разрешены только ожидаемые имена (`vsop87a.octant` … `vsop87e.octant`, будущие — по manifest) и только внутри `DataRoot`. Явный путь вне root запрещён; для произвольного каталога пользователь создаёт `DataRoot::new(parent)`.
- **TOCTOU/SIGBUS:** fstat до/после map и checksum снижают риск, но не устраняют окно, если файл изменили/обрезали после map. Документированный риск: data-каталог должен быть immutable/read-only; при truncate возможен SIGBUS. `MmapStore` не пишет.
- **`OCTANT_DATA_DIR`** → `DataRoot::new`; `a::File::open_from_env()` → root.open("vsop87a.octant"). `OCTANT_VSOP87A_FILE` … `E` — явный путь, проверяется через parent root.
- **Copy fallback опционально:** feature `copy-fallback`; `CopyStore` (`fs::read` → `Vec<u8>`) для платформ/ФС без mmap или как явный opt-in. По умолчанию выключен; основной путь — mmap.
- `CopyStore` не является default; это лишь fallback для платформ/ФС без mmap. Trust boundary — checksum/fstat/path allowlist, а не выбор copy/mmap.

### 4.2. Ошибки

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataError {
    InvalidMagic,
    UnsupportedVersion { found: u16, supported: u16 },
    UnsupportedTheory { found: u16 },
    UnsupportedFrame { found: u8 },
    UnsupportedCoordinateSystem { found: u8 },
    UnsupportedUnits { found: u16 },
    UnsupportedTimeScale { found: u8 },
    UnsupportedSeriesKind { found: u8 },
    UnsupportedTermSchema { found: u16 },
    UnsupportedEndianness,
    Truncated { needed: usize, available: usize },
    InvalidHeader,
    InvalidSection,
    InvalidIndex,
    SectionOverlap,
    Unaligned,
    ChecksumMismatch { expected: [u8; 32], actual: [u8; 32] },
    MissingTheory { expected: u16, found: u16 },
    MissingBody { body_id: u16 },
    InconsistentValidity { body_id: u16 },
}

#[cfg(feature = "std")]
#[non_exhaustive]
#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    Data(DataError),
    DataDirNotSet,
    FileNotFound { path: PathBuf },
    NotAFile { path: PathBuf },
    PathNotAllowed { path: PathBuf, root: PathBuf },
    SymlinkNotAllowed { path: PathBuf },
    SizeChanged { path: PathBuf },
    TooLarge { path: PathBuf, size: u64, limit: u64 },
    MmapFailed { path: PathBuf },
}
```

`Display` + `core::error::Error`/`std::error::Error`, `From<DataError>`.

### 4.3. Checksum

- В контейнере — `payload_sha256: [u8; 32]`; SHA256 по payload (section table + metadata + terms).
- `octant-data` содержит no_std SHA256 (self-contained, без зависимостей) для проверки контейнера; в std можно использовать тот же код.
- Внешний `SHA256SUMS` — SHA256 всего `.octant`/raw/архива; проверяется `xtask check` и installer.
- Политика: `Container::parse` по умолчанию проверяет payload SHA256. Для будущих сотен МБ — `Verify::HeaderOnly`/`Verify::Section(index)` как opt-in; в v0.1 VSOP87 (~1 MB/файл) полная проверка дешева.
- `crc32c` — helper для future per-section checksums; в v0.1 не обязателен.

### 4.4. IDs и metadata enums

```rust
pub mod theory_id {
    pub const VSOP87A: u16 = 1;
    pub const VSOP87B: u16 = 2;
    pub const VSOP87C: u16 = 3;
    pub const VSOP87D: u16 = 4;
    pub const VSOP87E: u16 = 5;
    pub const VSOP2010: u16 = 6;
    pub const VSOP2013: u16 = 7;
    pub const TOP2010: u16 = 8;
    pub const TOP2013: u16 = 9;
    pub const ELP2000_82B: u16 = 10;
    pub const ELP_MPP02: u16 = 11;
    pub const JPL_DE: u16 = 12;
}

pub mod body_id {
    pub const MERCURY: u16 = 1;
    pub const VENUS: u16 = 2;
    pub const EARTH: u16 = 3;
    pub const MARS: u16 = 4;
    pub const JUPITER: u16 = 5;
    pub const SATURN: u16 = 6;
    pub const URANUS: u16 = 7;
    pub const NEPTUNE: u16 = 8;
    pub const EMB: u16 = 9;
    pub const SUN: u16 = 10;
    pub const PLUTO: u16 = 11;
    pub const MOON: u16 = 12;
    // 100+ — спутники/прочие тела
}

#[non_exhaustive]
pub enum CoordinateSystem { Xyz = 1, Lbr = 2, Elements = 3 }

#[non_exhaustive]
pub enum Units { AuRad = 1, AuRadElements = 2, KmRad = 3, ArcsecKm = 4 }

#[non_exhaustive]
pub enum TimeScale { Tdb = 1, Tt = 2, Utc = 3 }

#[non_exhaustive]
pub enum SeriesKind { Cosine = 1 } // A*cos(B+C*T)*T^alpha

#[non_exhaustive]
pub enum TermSchema {
    V1 = 1,                // A, B, C f64 (24 B, AoS) — VSOP87
    Bank = 3,              // 80-byte header + SoA column planes — ELP2000-82B
    SharedLinearPhase = 6, // OCTBANK3, revision 1 (128 B) / revision 2 (192 B)
}
```

`term_schema` принимает только `1`, `3`, `6`; ранние прототипы `2` и `5`
удалены, неизвестное значение → `DataError::UnsupportedTermSchema`.

- `theory_id` — **на вариант**: VSOP87A..E — разные ID. Это убирает неоднозначность `body_id` и позволяет грузить только нужный файл.
- `body_id` — глобальный реестр; официальный код VSOP87 `9` маппится в `EMB` (A) или `SUN` (E); B/C/D кода 9 не имеют.
- `Frame` — из `octant-core`; в контейнере numeric ID. v0.1: 1 heliocentric ecliptic J2000, 2 heliocentric ecliptic of date, 3 barycentric ecliptic J2000. v0.2 (ELP): 4 geocentric ecliptic J2000; future: 5 ICRS equatorial J2000. `Frame` `#[non_exhaustive]`.
- `CoordinateSystem` — XYZ/LBR/elements.
- `Units` — AU+rad для XYZ/LBR; AU+rad+dimensionless для elements; `ArcsecKm` (arcsec, arcsec, km) для ELP; km+rad — future.
- `TimeScale` — TDB/TT/UTC; v0.1 TDB.

### 4.5. Пути и env

- Явный путь всегда приоритетен, но обязан быть под `DataRoot` (path allowlist).
- `OCTANT_DATA_DIR` — корень с `vsop87a.octant` … `vsop87e.octant`.
- `OCTANT_VSOP87A_FILE` … `E` — прямые пути; проверяются через `DataRoot::new(parent)`.
- Никаких неявных поисков; ошибка содержит ожидаемый путь/env.

---

## 5. Спецификация контейнера `.octant`

Один контейнер — одна теория/вариант (например, `vsop87a.octant`) и много секций (body × coordinate × alpha). Header задаёт `theory_id`; section table — `body_id`/`frame`/`coordinate_system`/`units`/`time_scale`/`validity`/`kind`/`alpha`. Все multi-byte значения — **little-endian**; выравнивание 8; декодирование через `from_le_bytes`, без reliance на выравнивание и без `unsafe`.

### 5.1. Header — 128 байт

| offset | size | field |
|---:|---:|---|
| 0 | 8 | magic `OCTANT\0\0` |
| 8 | 2 | `format_version: u16 = 1` |
| 10 | 2 | `header_len: u16 = 128` |
| 12 | 4 | `endianness: u32 = 0x01020304` |
| 16 | 4 | `flags: u32` (0; bit 0 — есть metadata) |
| 20 | 2 | `theory_id: u16` |
| 22 | 2 | reserved |
| 24 | 8 | `total_len: u64` |
| 32 | 8 | `section_table_offset: u64 = 128` |
| 40 | 8 | `section_table_len: u64` (= 64 × section_count для v1; 112 × section_count для v2) |
| 48 | 4 | `section_count: u32` |
| 52 | 4 | reserved |
| 56 | 32 | `payload_sha256: [u8; 32]` |
| 88 | 8 | `metadata_offset: u64` (0, если нет) |
| 96 | 8 | `metadata_len: u64` |
| 104 | 24 | reserved |

Инварианты:

- `header_len == 128`, `section_table_offset == 128`, `section_table_len == 64 * section_count` для v1 и `112 * section_count` для v2; `section_count > 0`.
- `total_len == bytes.len()`; `total_len % 8 == 0`.
- `terms_start = align8(128 + section_table_len)`.
- `term_offset` каждой секции ≥ `terms_start`, 8-выровнен, `term_offset + term_len ≤ metadata_offset` (или `total_len`, если metadata нет).
- `metadata_offset == 0` ⇔ `metadata_len == 0`; если есть — 8-выровнен, после термов, `metadata_offset + metadata_len == total_len` (с padding до 8).
- `payload_sha256` = SHA256 от `bytes[128..total_len]` (section table + metadata + terms + padding). Header не входит; его поля валидируются структурно. Внешний SHA256 всего файла — в `SHA256SUMS`.

### 5.2. Section table — 64 байта на секцию

| offset | size | field |
|---:|---:|---|
| 0 | 2 | `body_id: u16` |
| 2 | 1 | `frame: u8` |
| 3 | 1 | `coordinate_system: u8` |
| 4 | 2 | `units: u16` |
| 6 | 1 | `time_scale: u8` |
| 7 | 1 | `kind: u8` |
| 8 | 2 | `term_schema: u16` |
| 10 | 1 | `alpha: u8` |
| 11 | 1 | reserved |
| 12 | 2 | `term_size: u16` |
| 14 | 2 | reserved |
| 16 | 8 | `validity_start: f64` (JD в `time_scale`) |
| 24 | 8 | `validity_end: f64` |
| 32 | 8 | `term_offset: u64` (абсолютный) |
| 40 | 8 | `term_len: u64` (байты) |
| 48 | 8 | `term_count: u64` |
| 56 | 8 | reserved |

Инварианты:

- `body_id != 0`; `frame`/`coordinate_system`/`units`/`time_scale`/`kind` — известные enum-значения.
- `term_schema == 1` в v0.1; `term_size == 24`; `term_len == term_count * term_size`; `term_count > 0`.
- `alpha` 0..=20 (v0.1 0..=5).
- `validity_start`/`validity_end` finite, `start <= end`.
- `term_offset` 8-выровнен; `term_len > 0`; диапазоны секций не пересекаются.
- Секции отсортированы по ключу `(body_id, coordinate_system, alpha)`; ключ строго возрастает. `term_offset` возрастает вместе с порядком (детерминизм).
- Все секции одного `body_id` имеют одинаковые `frame/coordinate_system/units/time_scale/validity`; иначе `DataError::InconsistentValidity`/`InvalidSection`.

### 5.3. Term schema v1 — 24 байта

| offset | size | field |
|---:|---:|---|
| 0 | 8 | `A: f64` LE |
| 8 | 8 | `B: f64` LE, rad |
| 16 | 8 | `C: f64` LE, rad / юлианское тысячелетие |

Вклад: `A * cos(B + C*T) * T^alpha`.
Термы одной секции непрерывны, в порядке исходного файла (для VSOP87 — по убыванию `|S| + |K|`).

- `term_schema`/`term_size` — extension point. Schema 3 (ELP SoA bank) и schema 6 (shared linear-phase) добавляют мультипликаторы, калибровку и общую таблицу аргументов (§5.7); неизвестная схема → `DataError::UnsupportedTermSchema`.
- `alpha` хранится в секции, не в каждом терме.
- `A/B/C` — f64; `alpha` 0..5 для VSOP87.

### 5.4. Metadata (опционально)

- `metadata_offset/len` — UTF-8 blob (например, компактный TOML/JSON с именами тел, citation, source hashes). Может быть 0.
- Библиотека не обязана его парсить; внешний `manifest.toml` — основной человекочитаемый источник.
- Metadata входит в `payload_sha256`.

### 5.5. Размер VSOP87

- 208 823 × 24 = 5 011 752 B.
- Секции: 726 × 64 = 46 464 B.
- Header 128 B.
- Итого ~5 058 344 B (≈5.06 MB, 4.82 MiB) плюс metadata. Оценка «~4 MB» была для ~150k термов; при 208 823 и f64 LE — ~5 MB. Уменьшение до ~4 MB потребует f32/квантования/сжатия и меняет точность/random-access.

### 5.6. Валидация контейнера

`Container::parse(bytes, Verify::Payload)`:

1. Длина ≥ 128; magic; `format_version`; endianness marker; `header_len`.
2. Диспетчеризация по `format_version`:
   - `1` — section 64 B, `term_schema=1` (VSOP87);
   - `2` — section 112 B, `term_schema` 1, 3 или 6 (ELP, planetary).
3. `total_len == bytes.len()`; выравнивание; `section_table` bounds; `section_count` без overflow.
4. Каждая секция: enum-значения, `body_id`, `alpha`, `term_schema/term_size`, `term_len == term_count*term_size` для schema 1 (у банков `term_size == 0`, `term_len` — длина банка), `term_offset` bounds/alignment, `validity`, непересечение.
5. Для v2: section extension (`arg_count/coef_count/arg_ids/arg_max_power/cal/period`); `term_size == 0` для schema-3/6 банков, extension-поля проверяются по своей схеме.
6. `payload_sha256` (если `Verify::Payload`).
7. `metadata` bounds.
8. Все арифметики — checked; ошибки — `DataError`, без паник.
9. `Container` не знает теорий; семантические проверки (набор тел, frame/coord для теории) — в теории-крейте.

### 5.7. Container v2 и term schema 3/6 (ELP2000-82B; VSOP/TOP; MPP02 later)

**v1 не меняется.** VSOP87 A–E остаются `format_version=1`, section 64 B, term 24 B (`term_schema = 1`). v2 — тот же header/magic/endianness/`payload_sha256`/`total_len`, но section **112 B**. Reader диспетчеризует по `format_version`; v1-файлы читаются без изменений.

Текущее состояние `term_schema` (источник истины — [`container.md`](container.md) §4–§6):

| id | раскладка | используется |
|---:|---|---|
| `1` | AoS, 24 B: `A`, `B`, `C` f64 | VSOP87 A–E (`format_version = 1`) |
| `3` | SoA bank: 80-байтный header + колонки | ELP2000-82B (`elp82b.octant`) |
| `6` | `OCTBANK3`: revision 1 (128 B) / revision 2 (192 B) shared linear-phase | VSOP2013/2010 и TOP2013/2010 — **revision 2 каноническая** |

- `term_schema = 2` и `term_schema = 5` (ранние прототипы) удалены; контейнер
  с таким значением отвергается как `UnsupportedTermSchema`.
- План: ELP2000-82B переводится на schema 6 (multi-argument `bank_mode = 3`
  для main problem, linear `bank_mode = 1` для возмущений), VSOP87 остаётся
  на schema 1 в поставляемых данных.
- Эксперимент Stage 2a: `cargo xtask vsop87 convert6` пишет пять контейнеров
  VSOP87 в schema-6 revision 2 linear per-term (`time_unit = 1`,
  `bank_mode = 2`, `LINEAR|PER_TERM_PHI`, `S = 0`, `C = A`, `phi0 = B`,
  `phi1 = C`, без shared table) только в `/tmp/opencode/vsop87-schema6`;
  `check6` проверяет байт-в-байт воспроизводимость и побитовый parity термов.
  Общая обвязка header/section/bank/checksum вынесена в
  `xtask/src/container6.rs` и используется также planetary-конвертером.
- Schema-6 revision 1 читается до финального перехода, но `xtask` её не пишет.

#### v2 section — 112 байт

Первые 64 байта совпадают с v1 (§5.2), со значениями:

- `term_schema = 3` (ELP, SoA bank) или `6` (planetary, `OCTBANK3`);
- `kind = 2` (multi-arg sine) или `3` (multi-arg cosine) для ELP; `1` для cosine;
- `units = ArcsecKm` (4) для ELP, `AuRadElements` (2) для планет;
- `coordinate_system = LBR` (2) для ELP, `Elements` (3) для планет;
- `frame = GeocentricEclipticJ2000` (4) для ELP;
- `alpha` = **амплитудная** степень `t_power`: ELP82B 0..2; MPP02 0..3;
- `term_size = 0` — термы лежат в банке своей схемы, а не в записях
  фиксированного размера.

Extension 64..112:

| offset | size | field |
|---:|---:|---|
| 64 | 1 | `arg_count: u8` (1..=17) |
| 65 | 1 | `coef_count: u8` (0..=6) |
| 66 | 1 | `arg_set: u8` (1=ELP82B; 2=MPP02; 0=custom) |
| 67 | 1 | `param_set: u8` (0=API-selected; 1=ELP82B DE200; 2=MPP02 LLR; 3=MPP02 DE405; 4=MPP02 DE406) |
| 68 | 17 | `arg_ids: [u8; 17]` |
| 85 | 1 | `arg_max_power: u8` (0..=4) |
| 86 | 1 | `cal_kind: u8` (0=none, 1=ELP82B main) |
| 87 | 1 | `cal_count: u8` (0..=8) |
| 88 | 1 | `has_period: u8` (0/1) |
| 89 | 8 | `cal_param_ids: [u8; 8]` |
| 97 | 15 | reserved |

`arg_ids` — глобальные ID фундаментальных аргументов в порядке **D, lp, l, F**:

```
0 D, 1 lp (= l'), 2 l, 3 F, 4 Me, 5 Ve, 6 EM, 7 Ma,
8 Ju, 9 Sa, 10 Ur, 11 Ne, 12 zeta
```

Используются первые `arg_count`; остальные нули. Дубликаты среди используемых `arg_ids` запрещены. Порядок колонок в официальных файлах ELP82B — **D, l′, l, F**; конвертер не переставляет их «по README».

`cal_param_ids` — ID параметров калибровки:

```
0 DELNU, 1 DELNP, 2 DELG, 3 DELE, 4 DELEP
```

`cal_kind=1` — main problem ELP82B; `cal_count=5`; процедура — из официального Fortran/PS, не угадывается.

#### v2 term banks

- **schema 3 (ELP2000-82B):** SoA-банк с 80-байтным header и колонками
  `A` (сырая амплитуда), `B` (фаза, rad), `C` (линейный коэффициент),
  `multipliers` (`i16 × arg_count`), `coefs` (B1..B6), `cal.b`,
  `cal.partials`, `period_years` (опционально).
  Точная раскладка — [`container.md`](container.md) §5.
- **schema 6 (planetary):** 192-байтный `OCTBANK3` header
  (`bank_version = 2`, `LINEAR|SHARED_TABLE`), одна таблица `(φ0, φ1)` на
  тело, `S`/`C` f64 и `idx` u32 на терм — 20 B/term плюс 16 B на уникальный
  аргумент. Revision 1 — тот же банк со 128-байтным header без
  `bank_version`.

Вклад:

- schema 3, `kind=2`: `A_eff * sin(B + Σ i_j * arg_j(t)) * T^t_power`;
- schema 3, `kind=3`: `A_eff * cos(B + Σ i_j * arg_j(t)) * T^t_power`;
- schema 6: `S·sin(φ0 + φ1·T) + C·cos(φ0 + φ1·T)`, умноженное на `T^alpha`.

`A_eff`:
- если `cal_count=0`: `A_eff = A`;
- если `cal_kind=1`: `A_eff = cal.b + Σ cal.partials[k] * Δparam[k]`, где `Δparam` — отклонения модели от референсной; `cal.b`/`partials` получены официальной процедурой ELP82B.
- `coefs` B1..B6 хранятся отдельно для provenance/альтернативной калибровки; не смешивать с `cal`.

`arg_j(t)` — фундаментальные аргументы, полиномы степени `arg_max_power` (ELP82B main — до `t^4`; возмущения — `t^0..t^1`). `t_power` (поле `alpha`) — степень амплитуды: ELP82B `t^0..t^2`; `t^3` в ELP82B нет.

#### ELP2000-82B в v2

- `theory_id = 10`, `body_id = Moon (12)`, `frame = GeocentricEclipticJ2000`, `coordinates = LBR`, `units = ArcsecKm`, `time_scale = TDB`; `arg_set=1`, `param_set=1` (DE200/LE200 fixed).
- Layouts: A (ELP1–3) 99 символов; B (ELP4–9, 22–36) 45; C (ELP10–21) 63. Всего **37 872 терма**.
- 36 официальных файлов → один `elp82b.octant` с секциями:
  - main problem (ELP1–3): `arg_ids=[D,lp,l,F]`, `arg_count=4`, `coef_count=6`, `arg_max_power=4`, `t_power=0`, `kind` sine для λ/β, cosine для r;
  - Earth figure / tides / Moon figure / relativity (ELP4–9, 22–33): `arg_ids=[zeta,D,lp,l,F]` (или подмножество), `arg_count` 4–5, `coef_count=0`, `B=phase`, `arg_max_power=1`, `t_power` 0/1;
  - planetary (ELP10–21): `arg_ids` — 8 планет + D/lp/l или 7 планет + D,lp,l,F, `arg_count=11`, `coef_count=0`, `B=phase`, `arg_max_power=1`, `t_power` 0/1;
  - solar eccentricity (ELP34–36): `arg_count` 4–5, `arg_max_power=1`, `t_power=2`.
- **Main problem:** сырая амплитуда требует калибровки. Примеры: `22639.55″ → 22639.38868″`; `385000.52719 км → 385000.518662 км`. `A` — сырое значение; `cal.b` — калиброванное; `cal.partials` — производные по DELNU/DELNP/DELG/DELE/DELEP. Формулу брать из официального Fortran/PS, не угадывать.
- **Третья числовая колонка B/C** — период в годах; официальный Fortran её не читает; хранить опционально (`has_period=1`, `period_years`), для provenance/валидации.
- Точное соответствие файлов секциям и `arg_ids` — в `xtask/elp82b_manifest.rs`; конвертер не «угадывает».
- `validity_start/end` — из официального notice ELP2000-82B (v0.2); для исторических времён документировать отдельно.

#### ELP/MPP02 (future, official-only)

- `theory_id = 11`, `body_id = Moon`, тот же v2 container; `arg_set=2`, `param_set=0/2/3/4`.
- Официально **6 файлов** SYRTE/IMCCE; **35 901 терм**; 13 аргументов `D,lp,l,F,Me,Ve,EM,Ma,Ju,Sa,Ur,Ne,zeta`; `coef_count=6` для main, 0 для perturbations; `t_power` 0..3; `arg_max_power` — по официальному коду.
- Параметры `LLR`, `DE405`, `DE406` — **параметр вычисления**, не отдельный `theory_id`. API:
  ```rust
  pub enum Mpp02Model { Llr, De405, De406 }
  ```
  `param_set` в секции: 0 (API-selected) или 2/3/4, если данные предвычислены под модель. Один `elpmpp02.octant` может обслуживать все три, если хранит raw `A/B1..B5`; API применяет `f*` и поправки аргументов.
- Официальный сервер SYRTE/IMCCE сейчас недоступен; v0.5 ждёт. GitHub-зеркало `ytliu0/ElpMpp02` — **только сверка/валидация**, не поставка. Оно под GPL-3.0; его данные/код не включать в репозиторий/архив.

### 5.8. Размер ELP82B (оценка)

- **37 872 терма**; v2 term ~40–128 B (main с `cal`/`period` — 128 B; возмущения — 40/48 B) → ~2–4 MB `.octant`.
- Точный размер — после конвертера v0.2; данные не встраиваются в `.crate`.

---

## 6. `octant-vsop87`

`#![no_std]` при выключенном `std`, `#![deny(unsafe_code)]` (без собственных
`unsafe`-сайтов: SIMD-ядра вынесены в `octant-series`), `#![deny(missing_docs)]`.

### 6.1. Семантика версий

| файл | theory_id | frame | coordinates | bodies |
|---|---:|---|---|---|
| `vsop87a.octant` | 1 | heliocentric ecliptic J2000 | XYZ | Mercury..Neptune + **EMB** |
| `vsop87b.octant` | 2 | heliocentric ecliptic J2000 | LBR | Mercury..Neptune |
| `vsop87c.octant` | 3 | heliocentric ecliptic of date | XYZ | Mercury..Neptune |
| `vsop87d.octant` | 4 | heliocentric ecliptic of date | LBR | Mercury..Neptune |
| `vsop87e.octant` | 5 | barycentric ecliptic J2000 | XYZ | **Sun** + Mercury..Neptune |

- EMB и Sun — **first-class тела**, не «особые случаи»: отдельные варианты `Body::Emb`/`Body::Sun`, входят в `ALL`, тестируются oracle/consistency.
- `body_id` — глобальные ID (§4.4); официальный код 9 маппится в EMB (A) или Sun (E).
- `validity_start/end` — per body; конвертер ставит по p0-таблице; для EMB/Sun — консервативно.
- Не все серии 3×6: отсутствующая `(coord, alpha)` не эмитится; вычислитель даёт 0.

### 6.2. API версии

```rust
pub mod a {
    #[non_exhaustive]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Body { Mercury, Venus, Earth, Emb, Mars, Jupiter, Saturn, Uranus, Neptune }

    impl Body {
        pub const ALL: [Body; 9]; // включает Emb
        pub const fn name(self) -> &'static str;
    }

    pub const THEORY_ID: u16 = 1;
    pub const FRAME: Frame = Frame::HeliocentricEclipticJ2000;
    pub const COORDINATES: CoordinateSystem = CoordinateSystem::Xyz;

    pub struct Dataset<'a> { /* Container<'a> + typed checks */ }

    impl<'a> Dataset<'a> {
        pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DataError>;
        pub fn from_store<S: DataStore + ?Sized>(store: &'a S) -> Result<Self, DataError>;

        pub fn position(&self, body: Body, time: JulianDate<Tdb>)
            -> Result<Cartesian, EvalError>;
        pub fn state(&self, body: Body, time: JulianDate<Tdb>)
            -> Result<State<Cartesian>, EvalError>;

        /// Батч по датам: четыре эпохи за проход (AVX2), без аллокаций.
        pub fn states_into(&self, body: Body, times: &[JulianDate<Tdb>],
                           out: &mut [State<Cartesian>]) -> Result<(), EvalError>;
        /// Батч по телам на один момент; под feature `parallel` — через rayon.
        pub fn states_for_bodies_into(&self, bodies: &[Body], time: JulianDate<Tdb>,
                                      out: &mut [State<Cartesian>]) -> Result<(), EvalError>;

        pub fn extrapolate(&self) -> Extrapolating<'_>;

        /// Opt-in: один раз копирует термы в SoA-колонки (feature `prepared`).
        #[cfg(feature = "prepared")]
        pub fn prepare(&self) -> PreparedDataset<'a>;
    }

    /// Датасет с термами в трёх колонках `f64`; тот же API запросов.
    #[cfg(feature = "prepared")]
    pub struct PreparedDataset<'a> { /* Dataset<'a> + SoA-колонки */ }
    impl PreparedDataset<'_> {
        pub fn container(&self) -> &Container<'_>;
        pub fn kernel_name(&self) -> &'static str;
        pub fn term_count(&self) -> usize;
        pub fn column_bytes(&self) -> usize;
        pub fn position(&self, body: Body, time: JulianDate<Tdb>)
            -> Result<Cartesian, EvalError>;
        pub fn state(&self, body: Body, time: JulianDate<Tdb>)
            -> Result<State<Cartesian>, EvalError>;
        pub fn states_into(&self, body: Body, times: &[JulianDate<Tdb>],
                           out: &mut [State<Cartesian>]) -> Result<(), EvalError>;
        pub fn states_for_bodies_into(&self, bodies: &[Body], time: JulianDate<Tdb>,
                                      out: &mut [State<Cartesian>]) -> Result<(), EvalError>;
    }

    pub struct Extrapolating<'a> { dataset: &'a Dataset<'a> }
    impl Extrapolating<'_> {
        pub fn position(&self, body: Body, time: JulianDate<Tdb>) -> Cartesian;
        pub fn state(&self, body: Body, time: JulianDate<Tdb>) -> State<Cartesian>;
    }

    #[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
    pub struct File { /* Store + DataRoot */ }

    #[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
    impl File {
        pub const FILE_NAME: &'static str = "vsop87a.octant";

        #[cfg(feature = "mmap")]
        pub fn open(root: &DataRoot) -> Result<Self, LoadError>;
        #[cfg(feature = "mmap")]
        pub fn open_path(root: &DataRoot, path: impl AsRef<Path>) -> Result<Self, LoadError>;
        #[cfg(feature = "copy-fallback")]
        pub fn open_copy(root: &DataRoot) -> Result<Self, LoadError>;

        pub fn open_from_env() -> Result<Self, LoadError>;

        pub fn dataset(&self) -> Result<Dataset<'_>, DataError>;

        /// `dataset()` + `prepare()` одним вызовом.
        #[cfg(feature = "prepared")]
        pub fn prepared(&self) -> Result<PreparedDataset<'_>, DataError>;
    }
}
```

- B/D: `Spherical`/`State<Spherical>`.
- C: `Cartesian`, frame of date.
- E: `Body` с `Sun` (и `ALL` включает Sun); `Cartesian`, barycentric.
- `position/state`:
  - проверяют `time` в `validity_start..=validity_end`; иначе `EvalError::OutOfRange`.
  - **никакого clamp**; вне диапазона — ошибка.
- `extrapolate()` — единственный явный способ считать вне validity; возвращает `Extrapolating`, чьи `position/state` не проверяют диапазон. Использование: `ds.extrapolate().state(body, jd)`.
- `EvalError`:

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EvalError {
    OutOfRange { body_id: u16, start_jd: f64, end_jd: f64, jd: f64 },
    /// Длина выходного среза не совпадает с длиной входного.
    LengthMismatch { expected: usize, found: usize },
}
```

- `Dataset::from_bytes` проверяет:
  - `theory_id` соответствует версии;
  - frame/coordinate/units/time_scale;
  - обязательные `body_id` присутствуют (включая EMB/Sun для A/E);
  - все секции тела имеют одинаковые metadata/validity;
  - `term_schema`/`term_size` поддерживаются.
- Батчи (`states_into`, `states_for_bodies_into`):
  - пишут в срез вызывающего, ничего не аллоцируют, работают в no_std;
  - **сначала** валидируют все входы, потом пишут: при ошибке `out` не изменён;
  - `LengthMismatch` вместо паники;
  - `states_into` даёт значения, отличающиеся от одиночного `state` на последние биты
    (другой порядок суммирования), `states_for_bodies_into` — бит-идентичен `state`.
- `File` не является self-referential: он владеет `Store` + `DataRoot`, `dataset()` возвращает заимствованный `Dataset<'_>`.
- Для no_std/embedded: `a::Dataset::from_bytes(flash_slice)`.
- Для std: `a::File::open(&root)` (mmap), `a::File::open_copy(&root)` (опциональный copy-fallback) или `Dataset::from_bytes(&bytes)`.

### 6.3. Вычислитель

Разбит на слои: `eval/mod.rs` (термовой цикл VSOP87, `T^α`, производная,
проверка диапазона аргумента) и **`octant-series`** — общие `sin`/`cos`-ядра,
коэффициенты, редукция и runtime-dispatch (`sincos/{mod,coeffs,portable,reference,x86}.rs`).

```rust
pub(crate) fn position_terms(k: &Kernels, terms: &[u8], t: f64, alpha: u8) -> f64;
pub(crate) fn state_terms(k: &Kernels, terms: &[u8], t: f64, alpha: u8) -> (f64, f64);
pub(crate) fn state_terms4(k: &Kernels, terms: &[u8], ts: [f64; 4], alpha: u8)
    -> ([f64; 4], [f64; 4]);
```

- `terms.len() % 24 == 0` гарантировано контейнером; внутри `chunks_exact(24)` + `from_le_bytes`
  (скалярные ядра) либо прямая загрузка `f64` (x86, little-endian).
- `P(T) = Σ_{α=0..5} T^α Σ_i A_i cos(B_i + C_i T)`, `V(T) = dP/dT / 365250`.
- `T^α` и производная считаются один раз на секцию (`apply_alpha`), ядро отдаёт только
  суммы `Σ A cos` и `Σ A C sin`.
- Нет allocations, нет паник на валидных данных.

#### 6.3.1. Ядра и dispatch

**AVX2 256-bit (4×`f64`) — основной SIMD-путь.** `Strategy::Avx2` выбирается
первым при наличии AVX2+FMA; SSE4.1 и scalar — fallback, а не равнозначная
замена.

| ядро | ширина | роль | когда |
|---|---|---|---|
| `avx2` | 4 аргумента (256 бит) | **основной SIMD-путь** | x86-64 с `avx2`+`fma` (runtime, выбирается первым) |
| `sse4.1` | 2 аргумента (128 бит) | fallback | x86-64 с `sse4.1`+`fma`, но без AVX2 |
| `scalar` | 1 | fallback | no_std, не-x86, `force-scalar` |
| `reference` | 1 (libm) | оракул / вне диапазона | аргумент > `LIMIT` (1e8 рад) или NaN; оракул в тестах |

Теории не вызывают `sin_cos` по одному значению: они собирают аргументы чанком
(32–64 значения) и делают один `KernelSet::sin_cos_batch` — иначе накладные
расходы вызова удваивают стоимость ядра.

- Выбор делается **один раз** в `Dataset::from_bytes` (`KernelSet::select(max_argument)`),
  результат — `KernelSet` (три указателя на функции) в `Dataset`. В горячем цикле —
  предсказуемый непрямой вызов на чанк.
- Диспетчеризация: `Strategy::select` в `octant-series` через
  `is_x86_feature_detected!`; порядок фиксирован: при конечном аргументе
  `≤ LIMIT` — `Strategy::Avx2` → `Strategy::Sse41` → `Strategy::Scalar`.
  `Strategy::Reference` выбирается только при `NaN`/`> LIMIT`.
  `OnceLock` не нужен, потому что `KernelSet` — `Copy` и живёт в `Dataset`.
- `force-scalar` — runtime-переключатель (SIMD-код всё равно компилируется и линтуется);
  `simd = ["std"]`, потому что детекция требует `std`.
- AVX-512 не реализован; структура `#[target_feature]` позволяет добавить ядро одной функцией.
  XOP/FMA4/3DNow! не используются: на Zen+ их нет, AMD-специфичного ускорения не существует.

#### 6.3.2. Точность

- `sin`/`cos`: собственные Remez-коэффициенты (`scripts/gen_sincos.py`, 40-значная
  арифметика, генерация детерминирована), степени 5 по `u = r²` (13/14 по `r`).
  Измеренная ошибка готового ядра — **1 ULP**, с FMA и без.
- Редукция: два fused multiply-add к 106-битному `π/2`, погрешность `≈0.5 ULP` от `|r| ≤ π/4`.
  Без аппаратного FMA — три константы (`PIO2_1` усечён до 24 бит, произведение `k·PIO2_1` точно),
  погрешность `8.5e-18` при `|x| = 2.8e6` и ≤ 2 ULP при `|x| = 1e8`.
- `MAX_SAFE_ARGUMENT = 1e8`: выше — `reference`-ядро (libm), чтобы квадрант не «поплыл».
  Консервативная оценка `max|B| + max|C|·max|T|` для реальных данных достигает `2.82e6`
  (B), `2.50e6` (D), `2.35e6` (A/C/E); фактический максимум по термам — `1.9e6`
  (запас 35×); проверяется
  один раз при загрузке
  (`eval::max_argument`, один проход по термам).
- Без аппаратного FMA скалярное ядро не может слить `C·T + B`, поэтому аргумент округляется
  один раз (≤ 0.5 ULP его величины). На VSOP87 это ≤ `2.6e-10` AU на краю валидности; SIMD-ядра
  и любая сборка с `+fma` свободны от этого. Зафиксировано в тесте `kernels.rs`.

Измеренная разница ядер на всех данных (тест `crates/octant-tests/tests/kernels.rs`):

| ядро | позиция, AU | скорость, AU/сут |
|---|---|---|
| `reference` (оракул) | 0 | 0 |
| `avx2` / `sse4.1` | ≤ 5.7e-14 (A/C/E); ≤ 1.6e-10 абс. на компоненте `L ≈ 9e4` рад в B/D (1.7e-15 отн.) | ≤ 2.1e-16 |
| `scalar` (без FMA) | ≤ 7.3e-12 | ≤ 2.3e-13 |

#### 6.3.3. Prepared (SoA) dataset

Обычный `Dataset` читает термы из контейнера как есть: `term_schema v1` —
24-байтовые `(A, B, C)` записи, и AVX2-ядро каждый шаг транспонирует четыре
записи в три 256-битных вектора (`load_triples4`: 6 загрузок, 6 `shuffle`,
3 `insertf128`). Плюс на каждый вызов `position/state` заново декодируются
секции тела.

`Dataset::prepare()` (feature `prepared`, требует `std`) один раз:

- копирует все термы в три общих `Vec<f64>` (`a`, `b`, `c`), по элементу на
  терм — те же 24 байта на терм, что и в контейнере; диапазон секции —
  `Range<usize>` в план-векторе;
- строит план: на тело — `validity`, на секцию — `coordinate`, `alpha`,
  диапазон колонок. Метаданные, frame/units/time_scale и валидность остаются
  контейнерными.

Оценка: `KernelSet::triple_soa_epochs1/4` в `octant-series` (`TripleSoa`):
AVX2 256-bit (4 терма на вектор без транспонирования), SSE4.1 128-bit
(2 терма; четырёхэпоховая форма — четыре однопроходных вызова), scalar для
`no_std`/`force-scalar`. Точность: однопроходное скалярное и AVX2-ядро
**бит-идентичны** AoS-ядру той же стратегии; четырёхэпоховая SoA-форма
отличается от AoS-формы только порядком свёртки хвоста (последние биты).

Что это даёт (Ryzen 5 3500U, release, AVX2+FMA): `state` на одну дату
**+15 %** (Earth 16 %, Venus 15 %, Saturn 13–18 % по прогонам); батч на 64 даты
— **±2 %**: там транспонирования нет (четыре эпохи лежат в четырёх линиях), и SoA
нечего убрать из горячего цикла. С `force-scalar` prepared быстрее в 1.5–2×
(скалярное ядро декодирует `f64` побайтно, а колонки — готовые срезы `f64`).
Default `Dataset` — zero-copy, без аллокатора — не меняется.

### 6.4. Features

`octant-data`:

```toml
[features]
default = ["std", "mmap"]
std = []
mmap = ["std", "dep:memmap2"]
copy-fallback = ["std"]
```

`octant-vsop87`:

```toml
[features]
default = ["std", "mmap", "simd", "prepared", "vsop87a", "vsop87b", "vsop87c", "vsop87d", "vsop87e"]
std = ["octant-data/std"]
mmap = ["std", "octant-data/mmap"]
copy-fallback = ["std", "octant-data/copy-fallback"]
libm = ["dep:libm"]
simd = ["std"]              # AVX2 primary + SSE4.1/scalar fallback, runtime dispatch
force-scalar = []           # never select SIMD (code stays compiled and linted)
parallel = ["std", "dep:rayon"]
prepared = []               # opt-in SoA prepared dataset; needs an allocator
bench-kernels = []          # measurement hooks for benches/tests, not stable API
vsop87a = []
vsop87b = []
vsop87c = []
vsop87d = []
vsop87e = []
```

`octant` (facade) пробрасывает:

```toml
[features]
default = ["std", "mmap", "simd", "prepared", "vsop87a", "vsop87b", "vsop87c", "vsop87d", "vsop87e"]
std = ["octant-vsop87/std"]
mmap = ["octant-vsop87/mmap"]
copy-fallback = ["octant-vsop87/copy-fallback"]
libm = ["octant-vsop87/libm"]
simd = ["std", "octant-vsop87/simd"]
force-scalar = ["octant-vsop87/force-scalar"]
parallel = ["std", "octant-vsop87/parallel"]
prepared = ["octant-vsop87/prepared"]
bench-kernels = ["octant-vsop87/bench-kernels"]
vsop87a = ["octant-vsop87/vsop87a"]
vsop87b = ["octant-vsop87/vsop87b"]
vsop87c = ["octant-vsop87/vsop87c"]
vsop87d = ["octant-vsop87/vsop87d"]
vsop87e = ["octant-vsop87/vsop87e"]
```

- `std` → intrinsic `sin_cos`; no_std → `libm` (compile_error, если варианты включены, а `std`/`libm` нет).
- `simd` (default) — runtime dispatch: `Strategy::Avx2` first, then `Sse41`, then scalar; `force-scalar` — принудительно портируемое ядро
  (для CI-матрицы и отладки). Оба флага можно включить одновременно: `force-scalar` выигрывает
  в runtime-выборе, поэтому `--all-features` остаётся валидной конфигурацией.
- `parallel` — `rayon` для `states_for_bodies_into`; результат бит-идентичен
  однопоточному, т.к. партиционирование идёт по телам.
- `prepared` (default) — `Dataset::prepare()`/`File::prepared()`: opt-in
  SoA-копия термов (§6.3.3). Копия 24 байта на терм; нужен аллокатор (`std` или
  `no_std` + `alloc`). Default `Dataset` остаётся zero-copy и работает без
  аллокатора.
- `mmap` — default loader; `copy-fallback` — opt-in, не default.
- no_std: `default-features = false, features = ["libm", "vsop87a"]` + `&[u8]`.
- std без mmap: `features = ["std", "vsop87a"]` + `Dataset::from_bytes`/`from_store`; `File` mmap-методы недоступны.
- std + copy-fallback: `features = ["std", "copy-fallback", "vsop87a"]`; `File::open_copy`.

---

## 7. `xtask`: конвертер VSOP87 → `.octant`

`xtask` — std-only, без сети и без внешних зависимостей (собственные SHA-256,
fixed-width parser и ustar writer); `publish = false`.

### 7.1. Команды

```bash
cargo xtask convert          # VSOP87 raw -> vsop87{a..e}.octant + manifest.toml
cargo xtask check            # VSOP87: raw hashes + воспроизводимость + validation
cargo xtask elp82b convert   # ELP2000-82B -> elp82b.octant + manifest.toml
cargo xtask elp82b check     # ELP2000-82B: hashes + воспроизводимость
cargo xtask planetary ...    # VSOP/TOP, только вне репозитория (fetch-only)
cargo xtask vsop87 convert6  # экспериментальный VSOP87 schema-6 rev2 в /tmp
cargo xtask vsop87 check6    # raw hashes + byte-for-byte + term parity
cargo xtask package          # legacy octant-data-v1.tar.zst
```

`check` — CI; release-архив v2 собирает `scripts/package-data.sh` (два
контейнерных семейства, merged `manifest.toml`, повторная сборка + `cmp`).

### 7.2. Manifest (вход)

`xtask/src/manifest.rs`:

```rust
pub struct VariantSpec {
    pub letter: char,        // 'A'..'E'
    pub theory_id: u16,      // 1..5
    pub kind: CoordKind,     // Cartesian | Spherical
    pub frame: Frame,
    pub file: &'static str,  // "vsop87a.octant"
    pub bodies: &'static [BodySpec],
}

pub struct BodySpec {
    pub name: &'static str,  // "MERCURY"
    pub suffix: &'static str,// "mer"
    pub body_id: u16,        // global
    pub valid_years: i32,    // ±years
}
```

Полный набор: A 9 тел, B/C/D 8, E 9; 42 raw-файла; 726 секций; 208 823 терма. Manifest — единственный источник; missing/extra файл — ошибка.

### 7.3. Парсер и валидация VSOP87

Строгий fixed-width:

- ASCII/bytes; BOM/табы/не-ASCII запрещены; длина 132 после снятия `\n`/`\r\n`.
- Header: `line[16]` буква, `line[17]` код, `line[22..29]` тело, `line[41]` coord, `line[59]` alpha, `line[60..67]` count.
- Term: `line[1..5]` iv/ib/ic/it, `line[5..10]` номер, `line[10..46]` 12×i3, `line[46..61]` S, `line[61..79]` K, `line[79..97]` A, `line[97..111]` B, `line[111..131]` C.
- Проверить iv/ib/ic/it/номер/count/finite; `(coord, alpha)` не дублируется; отсутствующие серии допустимы.
- **A = hypot(S, K)**; допуск (например, `1e-10` абсолютный/относительный).
- **B ≈ φ0 − atan2(S, K) (mod 2π)**, где `φ0 = Σ a_i λ_i(0)`.
- **C ≈ φ1 = Σ a_i λ_i_rate**.
  - 12 mean longitudes/rates — из `vsop87.doc` (Mercury..Neptune, Moon D/F/l/Lm); те же константы, что в reference.
  - Допуски: `B` mod 2π `1e-8`; `C` `1e-8` абсолютный (подобрать по фактическим данным, но не «на глаз»).
- **Сортировка:** `|S| + |K|` не возрастает внутри серии; порядок сохраняется. Нарушение — ошибка (официальные файлы отсортированы).
- **Тело/вариант:** официальный код 9 → EMB только A, Sun только E; B/C/D код 9 запрещён. EMB/Sun не появляются не в своих версиях.
- **Не все 3×6:** секции создаются только для присутствующих `(coord, alpha)`.
- Ошибка: `path:line:column: сообщение`.

`S`, `K`, мультипликаторы не попадают в payload; `A/B/C` — попадают. Полные серии, truncation нет.

### 7.4. Validity

- Для каждого тела — `validity_start/end` = J2000 ± `valid_years * 365.25` дней.
- `valid_years`: Mercury/Venus/Earth/Mars ±4000; Jupiter/Saturn ±2000; Uranus/Neptune ±6000.
- EMB — консервативно ±4000 (p0 не опубликован; документировать).
- Sun (E) — консервативно ±4000 (p0 не опубликован; документировать).
- Все секции одного тела получают одинаковые validity; иначе converter error.
- `OutOfRange` использует эти границы; `extrapolate()` — обход.

### 7.5. Сборка `.octant`

1. Header 128 B: magic/version/header_len/endianness/theory_id/flags; `section_table_offset=128`, `section_count`, `total_len` (позже), `payload_sha256` (позже), metadata (0 или blob).
2. Section table 64 × N: body_id/frame/coord/units/time_scale/kind/term_schema/alpha/term_size/validity/term_offset/term_len/term_count.
3. Термы: `A,B,C` f64 LE, 24 B; в порядке raw-файла.
4. Offsets: `terms_start = align8(128 + 64*N)`; секции в порядке `(body_id, coord, alpha)`; `term_offset` последовательно; `term_len = term_count*24`; `metadata_offset = align8(end_of_terms)`.
5. `total_len = metadata_offset + metadata_len`, padding до 8.
6. `payload_sha256 = SHA256(bytes[128..total_len])`; записать в header.
7. Атомарная запись: temp + rename.

### 7.6. `manifest.toml` (выход)

Человекочитаемый:

```toml
format_version = 1
theory = "VSOP87A"
theory_id = 1
file = "vsop87a.octant"
total_len = 1050000
sha256 = "…"           # весь файл
payload_sha256 = "…"
source = ["VSOP87A.mer", "…"]

[[section]]
body = "MERCURY"
body_id = 1
frame = "heliocentric-ecliptic-j2000"
coordinates = "XYZ"
units = "AU,rad"
time_scale = "TDB"
alpha = 0
kind = "cosine"
term_schema = 1
term_count = 6359
term_offset = 128+...
```

- 726 секций; файл большой, но человекочитаемый.
- `SHA256SUMS` — raw, `.octant`, theory manifests и merged `manifest.toml`.
- `PROVENANCE.md` — URL, дата, citation, версия формата, NOTICE.
- `NOTICE` — атрибуция и статус public domain (B5).
- ELP2000-82B имеет собственный `manifest.toml` (`format_version = 2`, 36
  секций, calibration); в архиве оба файла переименованы в
  `manifest-vsop87.toml` и `manifest-elp82b.toml`.
- Архив дополнительно содержит merged `manifest.toml` — индекс шести
  датасетов (theory id, container format, bytes, SHA-256, ссылка на
  theory-manifest). Его генерирует `scripts/package-data.sh` из staged bytes,
  без timestamp; он детерминирован и входит в `SHA256SUMS`.

### 7.7. `check`

1. Проверить raw-файлы: набор ровно по manifest; SHA256.
2. Пересобрать все `.octant` во временный каталог.
3. Побайтово сравнить с закоммиченными `.octant`.
4. Пересобрать `manifest.toml`; сравнить.
5. Валидировать `.octant` через `octant-data::Container` (magic/version/alignment/bounds/SHA256/секции).
6. Проверить `SHA256SUMS`.
7. Ошибка с diff/первой несовпавшей секцией; CI + `git diff --exit-code`.

### 7.8. `package`

- Release-архив v2 собирает `scripts/package-data.sh` (не `cargo xtask
  package`): `dist/octant-data-v2.tar.zst`, 13 файлов:
  ```
  NOTICE
  PROVENANCE-vsop87.md
  PROVENANCE-elp82b.md
  SHA256SUMS
  manifest.toml            # merged index
  manifest-vsop87.toml
  manifest-elp82b.toml
  vsop87a.octant … vsop87e.octant
  elp82b.octant
  ```
- Детерминизм: ustar (mode 0644, uid/gid 0, mtime 0), `zstd -19 -T1`, две
  сборки + `cmp`; SHA архива пишется в `dist/SHA256SUMS`.
- `cargo xtask package` остаётся legacy-сборщиком v1-архива.
- VSOP2013/VSOP2010/TOP2013/TOP2010 в архив не входят: fetch-only (IMCCE).

---

## 8. Поставка данных, provenance, лицензии

### 8.1. Поставка (B8, финально)

- **Репозиторий:** raw + `.octant` + manifest + hashes (полный набор для разработки/CI).
- **Release asset:** `octant-data-v2.tar.zst` + `SHA256SUMS` + оба
  `PROVENANCE` + `NOTICE` + два theory-manifest + merged `manifest.toml`;
  прикладывается к тегу. v2 содержит VSOP87 v1 и ELP2000-82B v2; v0.5 добавит
  `elpmpp02.octant` (official-only).
- **Fetch-only:** VSOP2013/VSOP2010/TOP2013/TOP2010 никогда не входят в
  репозиторий, `.crate` или архив; `scripts/fetch-planetary-data.sh` пишет
  только во внешний scratch-каталог, конвертер отказывается писать в репозиторий.
- **crates.io:** только кодовые крейты; raw (26.6 MiB) и `.octant` (~5 MB) **не входят** в `.crate`. `cargo package --list`/size-check в CI.
- **Установка:** пользователь распаковывает архив в каталог и задаёт `OCTANT_DATA_DIR` или явный путь; библиотека не ходит в сеть.
- **Пути:** `OCTANT_DATA_DIR`/явный путь → `DataRoot`; path allowlist; mmap read-only.
- **Почему не в `.crate`:** Cargo не устанавливает data-файлы в стабильное место; `CARGO_MANIFEST_DIR` — compile-time и ненадёжен для развёрнутого приложения. Для будущих сотен МБ это тем более неприменимо. Data-архив — единый механизм для всех теорий.

### 8.2. Лицензии и данные (B5)

- Код: `MIT OR Apache-2.0`; файлы `LICENSE-MIT`, `LICENSE-APACHE`.
- Данные VSOP87: по решению пользователя считаются **public domain**; явной лицензии в источнике нет.
- `NOTICE` (корень и `data/vsop87/NOTICE`):
  - атрибуция: Bretagnon P., Francou G., 1988, A&A 202, 309;
  - источник: IMCCE/CDS VI/81;
  - статус: public domain по решению проекта; данные **не перелицензируются** под MIT/Apache (эти лицензии — только код);
  - риск: юридическая неопределённость; ответственность на пользователе/распространителе; не является юридической консультацией.
- `PROVENANCE.md`: URL, дата, список файлов, SHA256, citation, версия формата.
- `README.md` данных: как проверить `SHA256SUMS`, как распаковать архив, как задать `OCTANT_DATA_DIR`.
- **ELP2000-82B (v0.2):** официальные данные IMCCE; явной лицензии нет — **не предполагать public domain автоматически**; вендорить **только данные**, не Fortran/бинарники; `NOTICE`/`PROVENANCE`, атрибуция, запрос в IMCCE; код MIT/Apache, данные не перелицензировать.
- **ELP/MPP02 (v0.5):** только официальный SYRTE/IMCCE; статус лицензии проверить. GitHub `ytliu0/ElpMpp02` — GPL-3.0, только сверка/валидация, не поставка.

---

## 9. Security и обработка ошибок

### 9.1. Unsafe

- `octant-core`: `#![forbid(unsafe_code)]`.
- `octant-data`: `#![deny(unsafe_code)]`; **ровно один** `#[allow(unsafe_code)]` — на функцию создания read-only mmap в `src/mmap.rs`; внутри один `unsafe`-блок вокруг `MmapOptions::map`. Это unsafe-сайт №1.
- `octant-series`: `#![deny(unsafe_code)]`; **ровно один** `#![allow(unsafe_code)]` — модуль `src/sincos/x86.rs` (AVX2 256-bit primary `sin`/`cos`, SSE4.1 fallback). Внутри — `#[target_feature]`-функции с SAFETY-комментариями; модуль достижим только через `is_x86_feature_detected!`, поэтому безопасный API не может выполнить неподдерживаемую инструкцию. Это unsafe-сайт №2.
- `octant-vsop87`, `octant-elp2000`, `octant-planetary`: `#![deny(unsafe_code)]`, **без собственных `unsafe`-сайтов**; все SIMD-ядра берутся из `octant-series`. `octant-planetary` сохраняет `kernel.rs` только как dispatch/скалярный слой.
- `MmapStore` — только read-only mapping; никаких `map_mut`, `flush`, записи.
- `CopyStore` (optional feature) не использует unsafe.
- CI `unsafe-audit`: `unsafe` только в `octant-data/src/mmap.rs` и `octant-series/src/sincos/x86.rs`, по одному allow в каждом. Любой третий сайт — ошибка.

### 9.2. MMAP и trust boundary (B6/B7)

- **MMAP ВЕЗДЕ:** bundled и пользовательские пути — read-only mmap.
- **Path allowlist:** `DataRoot` canonicalized; разрешены только ожидаемые имена `.octant`; путь должен быть под root; `..`/абсолютные/чужие расширения запрещены.
- **fstat/TOCTOU:** open read-only → fstat fd (regular, size, dev/inode) → map read-only → fstat again; при изменении — `SizeChanged`. На Unix `O_NOFOLLOW`; на Windows — проверка reparse point.
- **Checksum:** SHA256 payload + внешний SHA256 всего файла; проверка после map, до eval.
- **SIGBUS:** документированный риск: если файл обрезать/изменить после map, возможен SIGBUS/неконсистентные данные. Рекомендация: immutable/read-only data dir, права, checksum; библиотека не пишет. TOCTOU-окно полностью не устранимо.
- **Copy fallback:** feature `copy-fallback` (off by default) для платформ/ФС без mmap; `CopyStore` читает в `Vec<u8>`; не является trust boundary.
- **Env:** `OCTANT_DATA_DIR` → `DataRoot`; явный путь проверяется через parent root. Никаких неявных поисков.

### 9.3. Проверки

- `magic`, `format_version`, `endianness`, `header_len`, `total_len`, `section_table` bounds, `section_count` overflow.
- Alignment 8: header/table/terms/metadata; `term_offset % 8 == 0`; `term_len == term_count*term_size`.
- Bounds: все offset/len/count через checked arithmetic; `get` вместо индексации; непересечение секций.
- Enum-значения: theory/frame/coord/units/time_scale/kind/schema; неизвестные → `DataError`.
- `payload_sha256`; внешний SHA256.
- `validity_start/end`; `OutOfRange`.
- Никаких паник на произвольных байтах; fuzz prefix/truncation.
- `CopyStore` лимит размера; `MmapStore` fstat/regular/size.

### 9.4. Ошибки

- Загрузка: `LoadError` (`Io`, `DataDirNotSet`, `FileNotFound`, `NotAFile`, `PathNotAllowed`, `SymlinkNotAllowed`, `SizeChanged`, `TooLarge`, `MmapFailed`, `Data`).
- Формат: `DataError` (список §4.2).
- Вычисление: `EvalError::OutOfRange`.
- **B1:** `position/state` возвращают `Result`; вне validity — `OutOfRange`; `extrapolate()` — единственный явный обход; clamp нет.
- Время: `TimeError::NonFinite`.

---

## 10. Тесты

### 10.1. Контейнер (`tests/format.rs`)

- Валидный минимальный контейнер (1 секция, 1 терм) → parse/term read.
- Ошибки: короткий header, bad magic/version/theory/frame/coord/units/time_scale/kind/schema, endianness, `total_len != len`, `section_table` bounds, `section_count` overflow, alignment, `term_len` mismatch, overlap, unsorted, duplicate, term range out of bounds, SHA256 mismatch, metadata bounds, missing body, inconsistent validity.
- LE-декодирование вручную сформированных байтов.
- Fuzz-lite: все префиксы валидного файла не паникуют; случайные байты → `DataError`.
- SHA256 known-answer.

### 10.2. Oracle (`tests/oracle.rs`)

- `vsop87.chk`: 500 блоков; 80 version-0 пропущены; 420 A–E сверены (A 90, B/C/D 80, E 90).
- Загружает `vsop87{a..e}.octant`; для каждой версии — `Dataset::from_bytes`.
- Сравнивает 3 позиции + 3 скорости; допуск `5e-10` (AU/рад, AU/день, рад/день).
- Проверяет покрытие всех тел/эпох, включая EMB (A) и Sun (E).
- **B1:** на границах validity — Ok; за границей — `EvalError::OutOfRange`; `extrapolate()` — считает.
- **B2:** EMB/Sun — first-class, не пропущены в oracle.

### 10.3. Согласованность (`tests/consistency.rs`)

- A↔B (J2000): Cartesian→Spherical, 8 тел × 10 эпох; долгота через `atan2(sin Δ, cos Δ)`.
- C↔D (of date).
- A↔E: `E(body) − E(Sun) ≈ A(body)` для 8 планет (позиции и скорости).
- EMB (A) не имеет пары в B/C/D; проверяется oracle/собственной выборкой.
- Допуск `1e-9`.

### 10.3a. Prepared dataset (`tests/prepared.rs`)

- `Dataset::prepare()` против `Dataset` для всех вариантов/тел/эпох: позиция,
  скорость, `position`-only — допуск `1e-12` (фактически бит-идентично).
- Метаданные, `theory_id`, validity и `kernel_name` совпадают; `term_count` и
  `column_bytes` = 24 байта на терм.
- `OutOfRange` совпадает; `states_into` (длины 1..=9) и
  `states_for_bodies_into` совпадают с одиночными вызовами (второй —
  бит-идентичен), в том числе с `--features parallel`.
- Те же 420 записей `vsop87.chk` через prepared (`oracle.rs`).

### 10.4. Производная (`tests/derivative.rs`)

- `state.velocity` vs центральная разность `position(T±h)`, `h=1e-7` тысячелетий (~0.0365 дня), делитель `2h*365250`; допуск `1e-6`.
- alpha=0 и alpha=1 отдельно.

### 10.5. `xtask`

- Парсер: valid/invalid fixed-width, count, alpha/coord, не-ASCII, дубли, обрезанные строки.
- **A=hypot(S,K)**, B/C по мультипликаторам; сортировка |S|+|K|; EMB/Sun mapping.
- Converter: golden bytes маленького fixture; offsets/alignment; SHA256.
- `check`: испорченный raw/bin → ошибка; повторный `convert` байт-в-байт.
- `package`: tar.zst содержит ожидаемые файлы; SHA256SUMS.

### 10.6. Security/loader (`tests/security.rs`)

- `DataRoot` path allowlist: `..`, absolute, symlink, чужое расширение → `LoadError`.
- fstat/TOCTOU: подмена/изменение размера между open и map → `SizeChanged` (в тестируемом окне).
- mmap read-only; API не даёт записи.
- Обрезанный/изменённый файл → `DataError`/`LoadError`, не паника.
- `File::open` (mmap) и `File::open_copy` (optional copy-fallback) дают одинаковые результаты.
- Copy fallback (feature) — те же результаты; off by default.
- `OutOfRange` на границах и вне; `extrapolate()` явно.
- `unsafe` audit: ровно два allow — `octant-data/src/mmap.rs` и `octant-series/src/sincos/x86.rs`.
- SIGBUS не тестируется разрушающе; документирован.

### 10.7. Feature matrix / no_std

- `cargo test --workspace --all-features`.
- `-p octant --no-default-features`.
- `-p octant --no-default-features --features libm,vsop87a --target thumbv7em-none-eabihf`.
- `-p octant --no-default-features --features std,vsop87a` (без mmap; `Dataset::from_bytes`).
- `-p octant --no-default-features --features mmap,vsop87a`.
- `-p octant --no-default-features --features mmap,copy-fallback,vsop87a`.
- Каждый вариант отдельно.
- `-p octant-data --no-default-features`.
- `cargo test -p octant-vsop87 --no-default-features --features libm,vsop87a --test oracle`.
- MSRV 1.82.

### 10.8. Docs

- `cargo test --doc --workspace --all-features`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features`.
- Docs: container spec, mmap/path/SIGBUS, no_std `&[u8]`, env/path, OutOfRange/extrapolate, licensing NOTICE.

---

## 11. Бенчмарки

`crates/octant-tests/benches/eval.rs`, `criterion`, `harness = false`, `required-features = ["std", "mmap"]`.

- `MmapStore` open + `Dataset::from_bytes` (SHA256/validation) — one-time.
- `a/earth/position`, `a/earth/state`.
- `a/all_bodies/state` (9), `d/all_bodies/state` (8), `e/all_bodies/state` (9).
- `b/earth/state`, `d/earth/state`.
- Эпохи J2000, +1000, −2000.
- `Throughput::Elements(term_count)`.
- `black_box`.
- mmap vs optional copy load; SHA256 cost.
- no_std/libm — опционально.
- `benches/prepared.rs` — prepared (SoA) против borrowed на 1 дату и 64 даты
  (Earth/Venus/Saturn); группы `prepared/one-date`, `prepared/dates-64`.

CI: `cargo bench --no-run`.

---

## 12. CI

1. `fmt` — `cargo fmt --all -- --check`.
2. `clippy` — `cargo clippy --workspace --all-targets --all-features -- -D warnings`.
3. `data` — `cargo xtask check` + `git diff --exit-code`.
4. `test` — `cargo test --workspace --all-features`.
5. `test-libm` — oracle на libm-пути.
6. `no-std` — `thumbv7em-none-eabihf` с `libm,vsop87a`, отдельно `octant-elp2000` с `libm,linear-phase`.
7. `feature-matrix` — каждый вариант, std без mmap, mmap, copy-fallback, без вариантов.
8. `msrv` — 1.82.
9. `docs` — rustdoc `-D warnings`.
10. `bench-build` — `cargo bench --no-run`.
11. `package-size` — `cargo package --list`/размер; raw/`.octant` не в `.crate`.
12. `unsafe-audit` — `unsafe` только в `octant-data/src/mmap.rs` и `octant-series/src/sincos/x86.rs`, по одному `#[allow(unsafe_code)]`.

---

## 13. Future extensibility и roadmap

### 13.1. Зафиксированный порядок roadmap

1. **v0.1 — VSOP87 A–E.** Контейнер v1; self-contained; no_std/`&[u8]`; mmap.
2. **v0.2 — ELP2000-82B.** IMCCE, 36 официальных файлов, 37 872 терма; v2 container; Moon; arcsec/km; аргументы D,l′,l,F + планетные; main args до t^4, возмущения t^0..t^1, амплитуда t^0..t^2.
3. **v0.3 — VSOP2013 + VSOP2010 + TOP2013 + TOP2010.** Один крейт `octant-planetary`, schema-6 revision-2 linear-phase (реализовано); официальные `.dat` — **fetch-only**, в репозиторий/архив не входят.
4. **v0.4 — `octant-series`.** Общие `sin`/`cos`-ядра и SIMD dispatch; теории без собственного `unsafe` (реализовано в `9109b42`).
5. **v0.5 — ELP/MPP02.** Позже; **только официальный SYRTE/IMCCE источник**; 6 файлов; параметры LLR/DE405/DE406; GitHub-зеркало — только сверка.
6. **v0.6 — JPL DE.** SPK/бинарные ядра; отдельный loader; не смешивать с ELP/VSOP.

Порядок может сдвигаться только по явному решению; ELP82B не откладывать за 2010/2013.

### 13.2. Единый контейнер для будущих теорий

- VSOP2010/2013, TOP2010/2013 используют тот же `.octant`:
  - `theory_id` 6..9;
  - `coordinate_system = Elements` для эллиптических элементов;
  - `units = AuRadElements`;
  - `body_id` глобальные (Pluto=11, etc.);
  - `frame` J2000; `time_scale` TDB;
  - `validity` по документации теории;
  - `term_schema = 6` revision 2 (реализовано, v0.3): 192-байтный `OCTBANK3`
    с одной таблицей `(φ0, φ1)` на тело.
- ELP использует v2 container с `term_schema=3` (SoA bank, §5.7); план —
  schema 6 revision 2: main problem в multi-argument `bank_mode = 3`,
  возмущения — в linear `bank_mode = 1`.
- VSOP87 в поставляемых данных остаётся на `term_schema = 1` (A/B/C/alpha);
  schema-6 revision 2 linear per-term (`bank_mode = 2`) реализован как
  экспериментальный конвертер `xtask vsop87 convert6/check6` с выводом в
  `/tmp/opencode/vsop87-schema6`; перевод поставляемых файлов не выполнялся.
- `term_schema`/`term_size` — extension point; неизвестная схема → `DataError::UnsupportedTermSchema`.
- **B9:** спецификация парсинга официальных `.dat` VSOP2013/TOP2013 — **v0.3**, VSOP2010/TOP2010 — **v0.4**. В v0.2 — только ELP82B; в v0.1 — только VSOP87.

### 13.3. ELP2000-82B (v0.2)

- Источник: IMCCE `https://ftp.imcce.fr/pub/ephem/moon/elp82b/`; 36 файлов + README + `elp82b.ps` + Fortran/тесты. CDS VI/79 недоступен/редиректит; IMCCE — рабочий источник.
- Данные: 36 серий; main problem + Earth figure + planetary perturbations + tides + Moon figure + relativity + solar eccentricity. Единицы: arcsec (λ, β), km (r). Пуассон-серии.
- **Порядок аргументов в файлах: D, l′, l, F** (подтверждено ELP1/ELP2); не D,F,l,l′ из README. Базис 13 аргументов: `D, lp, l, F, Me, Ve, EM, Ma, Ju, Sa, Ur, Ne, zeta`.
- **Степени разделены:** `t_power` (амплитуда) — `t^0..t^2`; `arg_max_power` (полином аргументов) — main до `t^4`, возмущения `t^0..t^1`; `t^3` в ELP82B нет.
- **Layouts:** A (ELP1–3) 99 символов; B (ELP4–9, 22–36) 45; C (ELP10–21) 63. Всего **37 872 терма**.
- **Main problem calibration:** сырая амплитуда требует калибровки по официальному Fortran/PS. Официальные значения (Table G/H, проверено компиляцией `ELP82B_1`): `22639.55″ → 22639.585779999783″`, `385000.52719 км → 385000.5289868033 км`, `-20905.32206 км → -20905.35504324328 км`. Research-примеры `22639.38868`/`385000.518662` ошибочны (DELG применён к столбцу производной по `e`). В v2 — `cal.b` и `cal.partials` (DELNU/DELNP/DELG/DELE/DELEP; `B2=dA/dDELG`, `B3=dA/dDELE`, `B4=dA/dDELEP`, `-2A·DELNU/3` для всех термов ELP3); `A` остаётся сырой.
- **Третья числовая колонка B/C** — период в годах; официальный Fortran её не читает; хранить опционально (`has_period`, `period_years`) для provenance/валидации.
- Контейнер: `theory_id=10`, `body_id=Moon (12)`, `frame=GeocentricEclipticJ2000`, `coordinates=LBR`, `units=ArcsecKm`, `time_scale=TDB`; v2 section/term schema (см. §5.7); `arg_set=1`, `param_set=1`.
- `xtask` converter: 36 файлов → `elp82b.octant` + manifest; строгий парсер layouts A/B/C (`4i3/5i3/11i3`) + phase/amplitude/coefs; проверка `arg_ids`, `A/cal`, `B1..B6`, `t_power`, `arg_max_power`, `period_years`, сортировка/диапазоны; **фаза ELP82B в градусах → радианы**; arcsec/km сохраняются; raw-текст — provenance.
- API (**реализовано в v0.2**, подробности — [`elp2000.md`](elp2000.md)):
  ```rust
  // octant-elp2000
  pub struct Elp82b<'a> { /* Container + v2 checks + kernels + linear-phase cache */ }
  impl Elp82b<'a> {
      pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DataError>;
      pub fn from_store<S: DataStore + ?Sized>(store: &'a S) -> Result<Self, DataError>;
      pub fn state(&self, time: JulianDate<Tdb>) -> Result<LunarState, EvalError>;
      pub fn state_cartesian(&self, time: JulianDate<Tdb>) -> Result<LunarCartesianState, EvalError>;
      pub fn state_batch(&self, times: &[JulianDate<Tdb>], out: &mut [LunarState]) -> Result<(), EvalError>;
      pub fn extrapolate(&self) -> Extrapolating<'_>;
      pub fn validity(&self) -> (f64, f64);
  }
  ```
  `LunarState`/`LunarCartesianState` — теория-локальные типы с явными единицами (arcsec/km и km; km/day); **не** выдавать молча `Cartesian` в AU. `EvalError::{OutOfRange, LengthMismatch}`; ядро AVX2+FMA с `force-scalar`/`simd`/`parallel`, линейные фазы — feature `linear-phase`.
- Validity — из официального notice ELP2000-82B; в v0.2 заполнить и документировать (исторические времена).
- Лицензирование: официальные данные IMCCE; явной лицензии нет — не предполагать public domain автоматически; **вендорить только данные, не Fortran/бинарники**; `NOTICE`/`PROVENANCE`, атрибуция; запрос в IMCCE; код MIT/Apache.

### 13.4. ELP/MPP02 (v0.5, future, official-only)

- Источник: официальный SYRTE/IMCCE (6 файлов + PDF + Fortran). Официальный сервер сейчас недоступен; при недоступности v0.5 ждёт, **не** подменять зеркалом.
- GitHub `ytliu0/ElpMpp02`: 14 обработанных файлов (main/perturbations, LLR и DE405/DE406). Лицензия репозитория — **GPL-3.0**; использовать **только для сверки/валидации**, не для поставки данных/кода. Не копировать его файлы в `data/`, `.crate` или архив.
- Данные: 6 официальных файлов; **35 901 терм**; main/perturbations; 13 аргументов `D,lp,l,F,Me,Ve,EM,Ma,Ju,Sa,Ur,Ne,zeta`; `t_power` 0..3; arcsec/km.
- API:
  ```rust
  // octant-elpmpp02 (future)
  pub enum Mpp02Model { Llr, De405, De406 }
  pub struct ElpMpp02<'a> { /* Container + model */ }
  impl ElpMpp02<'a> {
      pub fn from_bytes(bytes: &'a [u8], model: Mpp02Model) -> Result<Self, DataError>;
      pub fn state(&self, time: JulianDate<Tdb>) -> Result<LunarState, EvalError>;
      pub fn extrapolate(&self) -> Extrapolating<'_>;
  }
  ```
  `Mpp02Model` — параметр вычисления; DE405/DE406 в источнике — одна посадка, но API различает; `param_set` в v2-секции фиксирует 2/3/4 при предвычислении.
- `theory_id=11`, `body_id=Moon (12)`; v2 container.
- Лицензирование: официальный источник; статус проверить; зеркало GPL-3.0 не перелицензировать и не поставлять.

### 13.5. VSOP2013/TOP2013 (v0.3) и VSOP2010/TOP2010 (v0.4)

- Официальные `.dat` — текст (см. §1.9); mmap текста + parser; опционально compact cache в `.octant`.
- Объёмы: VSOP2010 ~280 МБ, VSOP2013 solution ~290 МБ (+ ephemerides ~392 МБ/файл — не для библиотеки), TOP2010 ~58 МБ, TOP2013 ~68 МБ.
- `octant-data-v2.tar.zst` содержит только VSOP87 и ELP2000-82B. VSOP/TOP
  остаются **fetch-only** и в архив не входят: `scripts/fetch-planetary-data.sh`
  + `cargo xtask planetary convert` пишут во внешний каталог; конвертер
  отказывается писать в репозиторий.
- Не встраивать в `.crate`/бинарник; `octant-data` только loader.
- API future:
  ```rust
  // octant-vsop2013 (future; spec v0.3)
  pub struct Vsop2013 { /* Store + Container */ }
  impl Vsop2013 {
      pub fn open(root: &DataRoot) -> Result<Self, LoadError>;
      pub fn elements(&self, body: Body, time: JulianDate<Tdb>)
          -> Result<[f64; 6], EvalError>;
      pub fn state(&self, body: Body, time: JulianDate<Tdb>)
          -> Result<State<Cartesian>, EvalError>;
      pub fn extrapolate(&self) -> Extrapolating<'_>;
  }
  ```
- Отдельные крейты: `octant-vsop2010`, `octant-vsop2013`, `octant-top2010`, `octant-top2013`, `octant-elp2000`, `octant-elpmpp02`, `octant-jpl`.
- `octant` facade: features `elp2000`, `elpmpp02`, `vsop2010`, `vsop2013`, `top2010`, `top2013`, `jpl`, по умолчанию выключены.
- Никакой общей `trait Ephemeris` в v0.1; появится при ≥2 стабильных backend-ах.
- `Body` локальный для теории; `Frame`/`State`/`JulianDate` — из core; `Container`/`Store`/`DataError` — из data.
- ELP/MPP02 и ELP82B — geocentric ecliptic; JPL DE — SPK; отдельные loader-ы, тот же mmap/checksum/path security.

### 13.6. Что не добавляем в v0.1

- Общий `trait Ephemeris`/`Body`/`DataSource` в core.
- Глобальный Body enum (только numeric `body_id` + локальные enum-ы).
- Runtime-реестр/плагины.
- Сеть из библиотеки.
- Встраивание данных.
- `Elliptic`/`LunarState` в core (появятся с соответствующими теориями).
- ELP82B/MPP02 payload в v0.1.
- Спецификацию `.dat` 2010/2013 (v0.3/v0.4).

---

## 14. Риски и компромиссы

| Риск | Влияние | Мера |
|---|---|---|
| Данные обязательны во runtime | без файла нет расчёта | `LoadError`, env/path, data archive, docs |
| Поставка данных vs crates.io | 27 МБ raw + 5 МБ bin | data archive/release; `.crate` без данных; package-size CI |
| mmap на экзотических платформах | нет `MmapStore` | `mmap` feature; optional `copy-fallback`; no_std slice |
| mmap SIGBUS/изменение файла | падение/мусор | read-only, fstat/TOCTOU, checksum, immutable data dir; риск документирован |
| Path traversal/symlink | чтение чужого файла | `DataRoot`, path allowlist, `O_NOFOLLOW`/reparse check |
| Два unsafe-блока | аудит | `deny(unsafe_code)`, по одному allow в `octant-data/src/mmap.rs` и `octant-series/src/sincos/x86.rs` |
| SHA256 больших файлов | startup cost | v0.1 full; future header/per-section checks |
| Неверный `theory_id`/`body_id` | чужие данные | numeric registry + semantic checks |
| `OutOfRange` строг | нельзя считать вне | `extrapolate()`; validity в manifest; no clamp |
| 208 823 терма × f64 | ~5.06 MB, не 4 MB | f64 LE требование; сжатие/f32 — отдельное решение |
| Формат эволюционирует | старые файлы | magic/version/schema/term_size; unknown → error |
| VSOP2010/2013 `.dat` — текст | неверная предпосылка | v0.3/v0.4 spec; binary variant — по spec |
| ELP82B: 36 разнородных файлов, layouts 99/45/63 | сложность конвертера | manifest по группам ELP1–3/4–9/10–21/22–33/34–36; 37 872 терма; golden tests |
| ELP82B: порядок D,l′,l,F | неверная интерпретация | arg_ids в этом порядке; подтверждено ELP1/ELP2; не брать D,F,l,l′ из README |
| ELP82B main calibration | неверные амплитуды | `cal {b, partials}`; процедура из официального Fortran/PS; примеры 22639.55→22639.38868, 385000.52719→385000.518662 |
| ELP82B third numeric column (period) | потеря/путаница | `has_period`/`period_years` optional; Fortran не читает |
| ELP82B t_power vs arg_max_power | неверные степени | раздельные поля: t_power 0..2; arg_max_power main 4, возм. 1; t^3 нет |
| ELP82B: нет явной лицензии | правовая неопределённость | NOTICE/PROVENANCE, вендорить только данные, запрос в IMCCE; не предполагать public domain |
| MPP02: официальный SYRTE недоступен | блокировка v0.5 | ждать официальный источник; mirror только validation |
| MPP02 mirror GPL-3.0 | заражение лицензии | не копировать данные/код; только сверка результатов |
| ELP arcsec/km vs AU/rad | путаница единиц | `LunarState` с явными единицами; не выдавать молча `Cartesian` AU |
| term_schema v2 variable term_size | ошибки парсинга | строгая формула `align8(2*arg_count+16+8*coef_count)`; bounds/fuzz |
| Сортировка | неверный порядок | validate |S|+|K| non-increasing; preserve |
| A=hypot(S,K) rounding | ложные ошибки | tolerance; B/C validation |
| EMB/Sun validity | нет p0 | conservative ±4000; docs |
| VSOP87 public domain без лицензии | юридическая неопределённость | NOTICE, attribution, не перелицензировать; риск зафиксирован |
| ELP82B/MPP02 лицензии не подтверждены | правовая неопределённость | отдельный статус/provenance; не предполагать public domain; MPP02 official-only |
| Будущие сотни МБ | RAM/диск | external archive, mmap/lazy, checksums |
| Преждевременная абстракция | сложность | только container/store; без Ephemeris trait |

---

## 15. Порядок реализации и DoD

1. Workspace, лицензии/NOTICE, `octant-core`, тесты времени/координат.
2. `octant-data`: `DataStore`/`DataRoot`/`MmapStore` (один unsafe), optional `CopyStore`, `DataError`/`LoadError`, SHA256, container parser, IDs, path allowlist/fstat.
2a. `octant-series`: общие SIMD `sin`/`cos`-ядра (один unsafe-модуль), runtime dispatch; `octant-vsop87`/`octant-elp2000`/`octant-planetary` используют их и не содержат `unsafe`.
3. `xtask`: manifest, parser, `A=hypot(S,K)`/B/C validation, converter, `manifest.toml`, `check`, `package`; synthetic format tests.
4. `octant-vsop87`: semantic dataset, eval `&[u8]`, модуль A; oracle A.
5. B–E, feature matrix, oracle 420/420 (EMB/Sun), consistency/derivative, OutOfRange/extrapolate.
6. Facade `octant`, docs, no_std/libm, mmap/path security, data archive.
7. Бенчмарки, CI, `cargo xtask check`, security audit.
8. v0.2 ELP2000-82B: отдельный крейт, v2 container/term_schema; 36 файлов IMCCE; Moon.
9. v0.3 VSOP2013+TOP2013; v0.4 VSOP2010+TOP2010; v0.5 ELP/MPP02 official-only; v0.6 JPL DE.

DoD v0.1:

- [ ] `cargo fmt --all -- --check`.
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings`.
- [ ] `cargo test --workspace --all-features`: oracle 420/420, 80 version-0 пропущены, format/consistency/derivative/security зелёные.
- [ ] `cargo test` с libm-путём.
- [ ] no_std build `thumbv7em-none-eabihf` (`libm`, `&[u8]`).
- [ ] std без mmap и с mmap; optional copy-fallback.
- [ ] `cargo xtask check` + `git diff --exit-code`: raw→`.octant`/manifest байт-в-байт; SHA256/структура сходятся.
- [ ] `cargo doc` без warnings.
- [ ] package-size: raw/`.octant` не в `.crate`.
- [ ] unsafe audit: ровно два allow — `octant-data/src/mmap.rs` и `octant-series/src/sincos/x86.rs`.
- [ ] `NOTICE`/`PROVENANCE` с атрибуцией; данные не перелицензированы.
- [ ] Нет `TODO`/заглушек/отладочных принтов.
- [ ] Коммиты Conventional Commits на русском.

---

## 16. Открытые вопросы

1. **`theory_id` на вариант** (VSOP87A..E = 1..5) vs family+`variant` field. Выбран per-variant: проще, однозначнее, feature-gated файлы. Если нужен один файл на семейство — добавить `variant` в header/section и пересмотреть ID.
2. **Validity EMB/Sun:** p0 не опубликован; консервативно ±4000 лет; при желании — separate metadata.
3. **Размер ~5.06 MB, не ~4 MB:** следствие 208 823 × 24 B и f64 LE. Жёсткий лимит ~4 MB потребует f32/квантования/сжатия — отдельное решение.
4. **B9:** формат `.dat` 2013 — v0.3, 2010 — v0.4; ELP82B — v0.2; в v0.1 только VSOP87.
5. **Юридический статус VSOP87:** пользователь решил считать public domain; явной лицензии нет; NOTICE/риск зафиксированы; не перелицензировать.
6. **ELP82B (v0.2):** точная validity из notice; калибровочная процедура main problem — из официального Fortran/PS (не угадывать); статус лицензии IMCCE проверить; вендорить только данные, не Fortran/бинарники; не предполагать public domain автоматически.
7. **ELP/MPP02 (v0.5):** официальный SYRTE/IMCCE должен быть доступен; зеркало GPL-3.0 — только validation. Параметры LLR/DE405/DE406; DE405/DE406 в источнике — одна посадка, API различает; 35 901 терм, 13 аргументов.
