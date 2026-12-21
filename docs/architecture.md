# Octant — архитектура

Статус: архитектурный документ; отражает текущее рабочее состояние поверх
`aec3a29` (контейнер schema-6 ревизии 3, ELP2000-82B, VSOP/TOP только для загрузки;
zero-плоскости, interleaved `S`/`C`, `u16`-индексы и P6 — параллельная
валидация/overlap SHA для больших контейнеров — в рабочем дереве).
Дата: 2026-12-16.
Область: VSOP87 A–E (v0.1), ELP2000-82B (v0.2), VSOP2013/VSOP2010 и
TOP2013/TOP2010 (v0.3, только для загрузки), общие ядра `octant-series` (v0.4).
Формат данных: единый self-describing контейнер `.octant`
(`format_version = 3`, `term_schema = 6`, revision 3); release-архив
`octant-data-v3.tar.zst` (VSOP87 + ELP2000-82B).

Финальные решения, учтённые в документе:

- **B1:** по умолчанию `position/state -> Result`, вне validity — `EvalError::OutOfRange`; экстраполяция только явным `extrapolate()`; clamp отсутствует.
- **B2:** EMB (A) и Солнце (E) — полноценные (first-class) тела; feature-флаги по вариантам.
- **B6/B7:** mmap **везде** (встроенные и пользовательские пути); ядро `forbid(unsafe_code)`; загрузчик `deny(unsafe_code)` с аудированным allowlist (`mmap.rs` — 1 разрешение, `container.rs` — 3 разрешения для zero-copy `as_slice`); контрольная сумма, fstat/TOCTOU, только чтение, allowlist путей, документированный SIGBUS. Copy-fallback — опционально, не по умолчанию. Явный `OCTANT_*_FILE` требует `OCTANT_DATA_DIR` и обязан лежать внутри него.
- **B10 (v0.4, общие ядра, реализовано):** unsafe разрешён в **трёх файлах** (пять `#[allow(unsafe_code)]`): `octant-data/src/mmap.rs` (1, mmap только для чтения), `octant-data/src/container.rs` (3: `F64Array::as_slice`, `I16Array::as_slice`, `U16Array::as_slice`; проверки little-endian/длины/выравнивания, возврат `Option<&[T]>`) и `octant-series/src/sincos/x86.rs` (1, основные 256-битные AVX2-интринсики + SSE4.1 fallback-интринсики). У каждого — SAFETY-комментарии; `octant-data`/`octant-series` держат `deny(unsafe_code)` только с этими allow, а остальные крейты — `forbid(unsafe_code)`, включая все теоретические (`octant-vsop87`, `octant-elp2000`, `octant-planetary`). `sin`/`cos`, коэффициенты, редукция и диспетчеризация живут в `octant-series`; в теориях остаются только их термовые циклы. SIMD включается feature `simd` (default), отключается `force-scalar`, параллелизм — `parallel`. См. §6.3 и §9.1.
- **B5:** **VSOP87**-данные считаются общественным достоянием (public domain) по решению пользователя; явной лицензии нет; `NOTICE` + атрибуция Bretagnon & Francou (1988); код MIT/Apache; данные не перелицензируются; риск зафиксирован. Для ELP82B/MPP02 статус отдельный (не предполагать public domain автоматически).
- **B8:** отдельный data-архив `tar.zst` + manifest + `SHA256SUMS`; явный путь только внутри `OCTANT_DATA_DIR`; данные не входят в `.crate`.
- **Дорожная карта:** v0.1 VSOP87 A–E → v0.2 **ELP2000-82B** → v0.3 **VSOP2013+TOP2013+VSOP2010+TOP2010** (все четыре в одном крейте `octant-planetary`, только для загрузки) → v0.4 `octant-series` (общие ядра, **реализовано**) → v0.5 ELP/MPP02 (только официальный источник) → v0.6 JPL DE.
- **B9:** спецификация `.dat` VSOP2013/TOP2013 — v0.3, VSOP2010/TOP2010 — v0.4; в v0.1 не проектируется.
- **P6 (load-time, реализовано):** `octant-data` получил опциональную фичу `parallel` (`std` + `rayon = "=1.12.0"`), проброшенную из `parallel` у `octant`, `octant-vsop87`, `octant-elp2000`, `octant-planetary`. При `std` + `parallel` контейнеры ≥ 2 MiB и ≥ 2 секций валидируют независимые посекционные проверки на пуле rayon, результаты собираются в порядке таблицы, межсекционные проверки (перекрытия, принадлежность общей таблицы, ключи, метаданные) остаются последовательными; порядок ошибок совпадает с последовательным путём. Для `Verify::Payload` на этом пути SHA-256 полезной нагрузки считается параллельно со структурной валидацией (`rayon::join`), структурная ошибка приоритетнее `ChecksumMismatch`. Последовательный путь (включая `no_std`, сборки без `parallel` и маленькие контейнеры) остаётся без аллокаций; параллельный путь аллоцирует вектор результатов (~42 КБ для VSOP2013) и при первом использовании инициализирует глобальный пул rayon по физическим ядрам (с уважением `RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS` и чужого пула). Замеры P6 — в [`benchmarks.md`](benchmarks.md#валидация-при-загрузке-и-перекрытие-overlap-p6-2026-12).

---

## 1. Проверенные факты и уточнения

1. **Членов 208 823, а не ~150 тыс.** A–E: 42 файла, 26.6 MiB текста, 208 823 термина. По версиям: A — 42 520, B — 35 080, C — 47 766, D — 31 577, E — 51 880.
2. **Целые в строке термина.** Fortran-формат: `1x,4i1,i5,12i3,f15.11,2f18.11,f14.11,f20.11`. После четырёх служебных кодов идут **номер терма (i5) + 12 мультипликаторов (12×i3)** — всего 13 целых, если считать их вместе. Далее `S`, `K`, `A`, `B`, `C`. В контейнер идут только `A`, `B`, `C`; `S`, `K`, мультипликаторы проверяются при конвертации.
3. **Заголовок серии:** `iv` (1..5), `bo` (тело), `ic` (координата 1..3), `it` (alpha 0..5), `in` (число членов). Колонки 1-based: `iv` 18, `bo` 23–29, `ic` 42, `it` 60, `in` 61–67.
4. **Нулевые серии не пишутся.** В файлах 13–18 заголовков вместо 18 (3 координаты × 6 степеней). В контейнере отсутствующая серия просто отсутствует; вычислитель даёт нулевой вклад.
5. **`vsop87.chk`:** 500 блоков × 4 строки = 2000 строк. 420 блоков A–E (A 90, B/C/D по 80, E 90) и 80 блоков версии 0 (эллиптические элементы). Версия 0 в v0.1 не поддерживается; тест явно проверяет 420 сверенных и 80 пропущенных.
6. **Тела:**
   - A: Меркурий, Венера, Земля, EMB, Марс, Юпитер, Сатурн, Уран, Нептун (9);
   - B/C/D: Меркурий, Венера, Земля, Марс, Юпитер, Сатурн, Уран, Нептун (8);
   - E: Солнце, Меркурий, Венера, Земля, Марс, Юпитер, Сатурн, Уран, Нептун (9).
7. **Время и единицы:** AU, радианы; скорости AU/день, рад/день. `T = (JD_TDB − 2451545.0) / 365250`. API — `JulianDate<Tdb>`; UTC не принимается; TDB ≈ TT.
8. **Точность p0:** Меркурий 0.6e-8, Венера 2.5e-8, Земля 2.5e-8, Марс 10e-8, Юпитер 35e-8, Сатурн 70e-8, Уран 8e-8, Нептун 42e-8. Интервалы: внутренние ±4000 лет, Юпитер/Сатурн ±2000, Уран/Нептун ±6000. Для EMB/Солнца опубликованного p0 нет — не выдумывать.
9. **Официальные `.dat` VSOP2010/2013/TOP2010/2013 — текстовые с фиксированной шириной полей, не бинарные.** Эталонный Fortran (`VSOP2013.f`, `VSOP2010.f`, `TOP2010.f`) читает их форматированным `read`. mmap к ним применим, но это mmap текста + парсинг. Спецификация их парсинга — v0.3/v0.4 (B9); ELP82B — v0.2. Контейнерный слой от этого не зависит.
10. **Локальные данные:** все 42 файла присутствуют, все строки 132 символа. Это не отменяет проверки манифеста/SHA256/контрольных сумм.
11. **ELP:** ELP2000-82B — IMCCE, 36 файлов, 37 872 терма, arcsec/km, аргументы в файлах **D,l′,l,F**, главные аргументы до t^4, возмущения t^0..t^1, амплитуда t^0..t^2, t^3 нет; v0.2. ELP/MPP02 — официальный SYRTE/IMCCE, 6 файлов, 35 901 терм, 13 аргументов, LLR/DE405/DE406; GitHub `ytliu0/ElpMpp02` (GPL-3.0) — только сверка, не поставка.

---

## 2. Рабочее пространство (workspace) и крейты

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
│   │       ├── vsop87a.octant … vsop87e.octant   # v3, schema-6 rev3
│   │       ├── manifest.toml
│   │       └── SHA256SUMS
│   └── elp82b/                          # ELP2000-82B, вендорено byte-for-byte
│       ├── ELP1 … ELP36, README, elp82b.ps
│       ├── PROVENANCE.md, SHA256SUMS
│       └── octant/
│           ├── elp82b.octant            # v3, schema-6 rev3, 36 sections
│           ├── manifest.toml
│           └── SHA256SUMS
├── dist/                                # gitignored release output
│   ├── octant-data-v3.tar.zst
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
│   │       ├── container.rs             # parser + 3 unsafe as_slice helpers (allow)
│   │       ├── store.rs                 # DataStore, DataRoot, MmapStore, optional CopyStore
│   │       ├── error.rs                 # DataError, LoadError
│   │       ├── checksum.rs              # SHA-256 via pinned sha2
│   │       ├── ids.rs                   # theory/body/frame/coord/units enums
│   │       ├── path.rs                  # allowlist, canonicalization, fstat/TOCTOU
│   │       └── mmap.rs                  # unsafe-сайт (mmap, allow)
│   │   └── tests/{v2_container,schema6_rev3}.rs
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
│   │   └── tests/{file_env,libm_smoke}.rs  # workspace-level tests in octant-tests
│   ├── octant-elp2000/
│   │   ├── Cargo.toml
│   │   ├── src/
│   │   │   ├── lib.rs                   # Elp82b, LunarState, features
│   │   │   ├── dataset.rs               # schema-6 rev3 validation, state/state_batch
│   │   │   ├── series.rs                # MainSeries/LinearSeries, SeriesAudit
│   │   │   ├── model.rs / args.rs       # constants, argument polynomials, calibration
│   │   │   ├── precession.rs            # P/Q matrix and its derivative
│   │   │   ├── eval.rs                  # spherical sums, assembly, conversions
│   │   │   ├── math.rs                  # portable math
│   │   │   ├── kernel/mod.rs            # lanes/scalar dispatch (ядра в octant-series)
│   │   │   └── file.rs                  # std mmap/copy loader
│   │   ├── benches/elp82b.rs
│   │   └── tests/{structural,table_h,fortran_grid,kernels,batch,boundaries,file_env,libm_smoke}.rs
│   ├── octant-planetary/
│   │   ├── Cargo.toml
│   │   ├── src/
│   │   │   ├── lib.rs                   # Planetary, Strategy, Workspace, features
│   │   │   ├── dataset.rs               # container validation, state/state_batch
│   │   │   ├── series.rs                # shared/dense accumulation over schema-6 rev3 bank
│   │   │   ├── theory.rs                # GM sets, validity windows, Body/Theory
│   │   │   ├── eval.rs                  # ELLXYZ, normalise, ICRF rotation
│   │   │   ├── kernel.rs                # scalar/shared/libm dispatch
│   │   │   ├── math.rs                  # portable math helpers
│   │   │   └── file.rs                  # std mmap/copy loader
│   │   ├── benches/planetary.rs
│   │   └── tests/{structural,schema6,kernels,batch,boundaries,file_env,file_verify,libm_smoke,reference,reference_synthetic}.rs
│   ├── octant-tests/
│   │   ├── src/lib.rs
│   │   ├── benches/{eval,system}.rs
│   │   └── tests/{oracle,oracle_raw,consistency,boundaries,batch,kernels,loader,container_metadata,perf}.rs
│   └── octant/
│       ├── Cargo.toml
│       ├── src/{lib,system}.rs
│       └── tests/system.rs
├── xtask/
│   ├── Cargo.toml                       # publish = false
│   └── src/
│       ├── main.rs, config.rs, container6.rs, dump.rs
│       ├── inputs.rs, parse.rs, sha256.rs, spec.rs, sums.rs, validate.rs
│       ├── vsop87/{mod,convert6,check6,manifest_out}.rs
│       ├── elp82b/{mod,args,calibration,check6,convert6,dump,inputs,manifest6_out,parse,reference,spec}.rs
│       └── planetary/{mod,check,convert,dump,eval,inputs,manifest_out,parse,theory,writer}.rs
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
octant-data (no_std; sha2; std/mmap/copy-fallback/parallel опционально)
     ↑
octant-series (no_std без libm; simd требует std; libm опционально)
     ↑
octant-vsop87 / octant-elp2000 / octant-planetary
     ↑
octant (facade; system объединяет теории)

xtask (std; собственный SHA-256; без сети)
```

- `octant-core` — время, координаты, frame, `TimeError`.
- `octant-data` — единый контейнер, хранилища, контрольная сумма, ошибки, ID, безопасность путей, опциональная параллельная валидация больших контейнеров (`parallel`). Не знает теорий.
- `octant-series` — общие `sin`/`cos`-ядра и SIMD-dispatch; `no_std` работает без `libm` (portable fallback до `LIMIT`).
- `octant-vsop87` — семантика VSOP87 и вычислитель; `no_std` без `libm` на поставляемых данных.
- `octant-elp2000` / `octant-planetary` — ELP82B и VSOP/TOP; в `no_std` требуют `libm` для `sqrt`/`atan2` (planetary также `hypot`/`powf`).
- `octant` — фасад.
- `xtask` — конвертер/проверка, без сети.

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

- `from_jd` — не-конечное значение → `TimeError::NonFinite`.
- `from_jd_unchecked` — для `const`/внутренних нужд, инвариант finite.
- `Tdb` — маркер; `Tt`/`Utc` — будущее.

### 3.2. Координаты и фрейм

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

- `Spherical::normalized_longitude()` — явный opt-in.
- `Cartesian/Spherical::to_array`, `State::position_array/velocity_array`.

### 3.3. Ошибки

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeError { NonFinite }
```

---

## 4. `octant-data`: хранилища, контейнер, безопасность

`#![no_std]` по умолчанию; `std`/`mmap`/`copy-fallback`/`parallel` — фичи (`parallel` требует `std` и добавляет опциональный `rayon = "=1.12.0"`). `#![deny(unsafe_code)]`; в `octant-data` четыре `#[allow(unsafe_code)]` в двух файлах: один в `mmap.rs` (mmap только для чтения) и три в `container.rs` (`F64Array`/`I16Array`/`U16Array::as_slice`); ещё один allow — в `octant-series/src/sincos/x86.rs` (итого три файла / пять allow в workspace, см. §9.1 и B10).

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

- **MMAP ВЕЗДЕ.** И встроенные, и пользовательские пути открываются через mmap только для чтения (`MmapOptions::map`, не `map_mut`).
- `DataRoot::open(file_name)`:
  - `file_name` — только один normal component, без `/`, `\`, `..`, абсолютных путей; расширение `.octant`.
  - join с каноническим корнем; открыть файл только для чтения; на Unix — `O_NOFOLLOW` (через `OpenOptionsExt`, без unsafe в нашем коде); на Windows — проверка reparse point/symlink до открытия. Финальная гонка на Windows остаётся документированным остаточным риском (см. THREAT_MODEL T-02; на Unix закрыта `O_NOFOLLOW`).
  - `fstat` по fd (`File::metadata`): обычный файл, размер > 0 и ≤ `max_file_size`.
  - mmap read-only; после map — повторный `fstat`, сравнить dev/inode/size; при изменении — `LoadError::SizeChanged`.
  - SHA256 полезной нагрузки проверяется после отображения.
- `DataRoot::open_path(path)` — явный путь, но обязан быть под canonical root; иначе `LoadError::PathNotAllowed`, симлинк/reparse point — `LoadError::SymlinkNotAllowed`. Та же проверка regular/fstat/TOCTOU.
- **Allowlist путей:** разрешены только имена из `ALLOWED_FILE_NAMES` (VSOP87A–E, `elp82b.octant` и четыре планетарных контейнера только для загрузки) и только внутри `DataRoot`. Явный путь вне корня запрещён; для произвольного каталога пользователь создаёт `DataRoot::new(parent)`.
- **TOCTOU/SIGBUS:** fstat до/после отображения и контрольная сумма снижают риск, но не устраняют окно, если файл изменили/обрезали после отображения. Документированный риск: каталог данных должен быть неизменяемым/только для чтения; при усечении возможен SIGBUS. `MmapStore` не пишет.
- **`OCTANT_DATA_DIR`** → `DataRoot::new`; `a::File::open_from_env()` → root.open("vsop87a.octant"). `OCTANT_VSOP87A_FILE` … `E`, `OCTANT_ELP82B_FILE`, `OCTANT_PLANETARY_FILE` — явные пути; они разрешаются через `DataRoot::from_env()`, поэтому требуют `OCTANT_DATA_DIR` (иначе `LoadError::DataDirRequiredForExplicitPath`) и проверяются на confinement внутри него.
- **Copy-fallback опционально:** фича `copy-fallback`; `CopyStore` (`fs::read` → `Vec<u8>`) для платформ/ФС без mmap или как явный opt-in. По умолчанию выключен; основной путь — mmap.
- `CopyStore` не является вариантом по умолчанию; это лишь fallback для платформ/ФС без mmap. Граница доверия — контрольная сумма/fstat/allowlist путей, а не выбор copy/mmap.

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
    InvalidValidity { body_id: u16 },
    TheoryWindowMismatch { body_id: u16 },
    // schema-6/bank/enum variants (CorruptSection, BadBankFlags, ...) — см. error.rs
}

#[cfg(feature = "std")]
#[non_exhaustive]
#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    Data(DataError),
    DataDirNotSet,
    DataDirRequiredForExplicitPath { path: PathBuf },
    FileNotFound { path: PathBuf },
    NotAFile { path: PathBuf },
    InvalidFileName { name: String },
    EmptyFile { path: PathBuf },
    PathNotAllowed { path: PathBuf, root: PathBuf },
    SymlinkNotAllowed { path: PathBuf },
    SizeChanged { path: PathBuf },
    ConcurrentModification { path: PathBuf },
    TooLarge { path: PathBuf, size: u64, limit: u64 },
    MmapFailed { path: PathBuf, source: std::io::Error },
}
```

`Display` + `core::error::Error`/`std::error::Error`, `From<DataError>`.
`LoadError::MmapFailed` сохраняет `std::io::Error` и отдаёт его через
`Error::source()`.

### 4.3. Контрольная сумма

- В контейнере — `payload_sha256: [u8; 32]`; SHA-256 по полезной нагрузке (таблица секций + метаданные + термы).
- `octant-data` использует `sha2 = "=0.10.9"` (`default-features = false`); собственной SHA-256-реализации и CRC32C в библиотеке нет. `xtask` держит отдельную zero-dependency SHA-256 для data pipeline.
- Внешний `SHA256SUMS` — SHA-256 всего `.octant`/raw/архива; проверяется `xtask check` и installer.
- Политика: `Container::parse(bytes, Verify::Payload)` проверяет SHA-256 полезной нагрузки; `Verify::HeaderOnly` — явный opt-in без контрольной суммы, только структурная валидация. Другого варианта `Verify` нет. Для больших контейнеров на `std` + `parallel` (`bytes.len() >= 2 MiB`, `section_count >= 2`) SHA-256 полезной нагрузки считается одновременно со структурной валидацией через `rayon::join`; сравнение всё равно только после успешной структурной проверки, поэтому структурная ошибка остаётся приоритетнее `ChecksumMismatch`. `sha2` остаётся `=0.10.9` с runtime SHA-NI; `ring`/`asm`/собственный однопроходный вариант не дали выигрыша (см. P6 в `benchmarks.md`).

### 4.4. ID и перечисления метаданных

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
pub enum SeriesKind {
    Cosine = 1,        // A*cos(B+C*T)*T^alpha (prototype)
    Sine = 2,          // multi-arg sine, или S*sin(F)+C*cos(F) для schema 6
    MultiArgCosine = 3 // A*cos(B + Σ m_j*arg_j)*T^alpha
}

#[non_exhaustive]
pub enum TermSchema {
    Schema6 = 6, // OCTBANK3, revision 3 (192 B), bank_version = 3
}
```

`term_schema` принимает только `6`; любой другой идентификатор →
`DataError::UnsupportedTermSchema`. `format_version` принимает только `3`;
`format_version` 1/2 отвергаются как `DataError::UnsupportedVersion`, а
`bank_version` банка, отличный от `3`, — как `DataError::UnsupportedBankVersion`.

- `theory_id` — **на вариант**: VSOP87A..E — разные ID. Это убирает неоднозначность `body_id` и позволяет грузить только нужный файл.
- `body_id` — глобальный реестр; официальный код VSOP87 `9` маппится в `EMB` (A) или `SUN` (E); B/C/D кода 9 не имеют.
- `Frame` — из `octant-core`; в контейнере числовой ID. 1 — гелиоцентрическая эклиптика J2000, 2 — гелиоцентрическая эклиптика даты, 3 — бариоцентрическая эклиптика J2000, 4 — геоцентрическая эклиптика J2000 (ELP); в будущем: 5 — экваториальная ICRS J2000. `Frame` `#[non_exhaustive]`.
- `CoordinateSystem` — XYZ/LBR/элементы.
- `Units` — AU+rad для XYZ/LBR; AU+rad+безразмерные для элементов; `ArcsecKm` (угловые секунды, угловые секунды, км) для ELP; км+rad — в будущем.
- `TimeScale` — TDB/TT/UTC; в v0.1 — TDB.

### 4.5. Пути и переменные окружения

- Явный путь всегда приоритетен, но обязан быть внутри canonical `OCTANT_DATA_DIR` (path allowlist).
- `OCTANT_DATA_DIR` — корень с `vsop87a.octant` … `vsop87e.octant` (и другими разрешёнными именами).
- `OCTANT_VSOP87A_FILE` … `E`, `OCTANT_ELP82B_FILE`, `OCTANT_PLANETARY_FILE` — прямые пути; разрешаются через `DataRoot::from_env()` и `open_path`. Без `OCTANT_DATA_DIR` — `LoadError::DataDirRequiredForExplicitPath`; absolute/`..` escape — `PathNotAllowed`; symlink/reparse — `SymlinkNotAllowed`.
- Никаких неявных поисков; ошибка содержит ожидаемый путь/env.

---

## 5. Спецификация контейнера `.octant`

Один контейнер — одна теория/вариант (например, `vsop87a.octant`) и много секций (тело × координата × серия × alpha). Формат единственный: `format_version = 3`, `term_schema = 6`, банк ревизии 3 `OCTBANK3` (`bank_version = 3`). Все multi-byte значения — **little-endian**; выравнивание 8; скалярное декодирование через `from_le_bytes`, без опоры на выравнивание. Zero-copy `F64Array`/`I16Array`/`U16Array::as_slice` — три аудированных `allow(unsafe_code)` в `container.rs`, каждая с проверками endianness/длины/выравнивания и fallback на `from_le_bytes`; сам парсер/валидация unsafe-free.

### 5.1. Заголовок — 128 байт

| смещение | размер | поле |
|---:|---:|---|
| 0 | 8 | магическое число `OCTANT\0\0` |
| 8 | 2 | `format_version: u16 = 3` |
| 10 | 2 | `header_len: u16 = 128` |
| 12 | 4 | `endianness: u32 = 0x01020304` |
| 16 | 4 | `flags: u32` (0; bit 0 — есть metadata) |
| 20 | 2 | `theory_id: u16` (не 0) |
| 22 | 2 | зарезервировано (0) |
| 24 | 8 | `total_len: u64` |
| 32 | 8 | `section_table_offset: u64 = 128` |
| 40 | 8 | `section_table_len: u64` (= 112 × число секций) |
| 48 | 4 | `section_count: u32` |
| 52 | 4 | зарезервировано (0) |
| 56 | 32 | `payload_sha256: [u8; 32]` |
| 88 | 8 | `metadata_offset: u64` (0, если нет) |
| 96 | 8 | `metadata_len: u64` |
| 104 | 24 | зарезервировано (0) |

Инварианты:

- `header_len == 128`, `section_table_offset == 128`, `section_table_len == 112 * section_count`, `section_count > 0`.
- `total_len == bytes.len()`; `total_len % 8 == 0`.
- `terms_start = 128 + section_table_len`.
- `term_offset` каждой секции ≥ `terms_start`, 8-выровнен, `term_offset + term_len ≤ metadata_offset` (или `total_len`, если metadata нет).
- `metadata_offset == 0` ⇔ `metadata_len == 0`; если есть — 8-выровнен, после термов, заканчивается у `total_len` с < 8 байтами нулевого padding.
- `payload_sha256` = SHA256 от `bytes[128..total_len]`. Заголовок не входит; его поля валидируются структурно. Внешний SHA256 всего файла — в `SHA256SUMS`.

Другой `format_version` отвергается как `DataError::UnsupportedVersion`.

### 5.2. Таблица секций — 112 байт на секцию

| смещение | размер | поле |
|---:|---:|---|
| 0 | 2 | `body_id: u16` |
| 2 | 1 | `frame: u8` |
| 3 | 1 | `coordinate_system: u8` |
| 4 | 2 | `units: u16` |
| 6 | 1 | `time_scale: u8` |
| 7 | 1 | `kind: u8` |
| 8 | 2 | `term_schema: u16 = 6` |
| 10 | 1 | `alpha: u8` |
| 11 | 1 | `coordinate: u8` (индекс компоненты) |
| 12 | 2 | `term_size: u16 = 0` |
| 14 | 2 | зарезервировано |
| 16 | 8 | `validity_start: f64` (JD в `time_scale`) |
| 24 | 8 | `validity_end: f64` |
| 32 | 8 | `term_offset: u64` (абсолютный) |
| 40 | 8 | `term_len: u64` (байты банка) |
| 48 | 8 | `term_count: u64` |
| 56 | 8 | зарезервировано |
| 64 | 1 | `arg_count: u8` (0..=17) |
| 65 | 1 | `coef_count: u8` (0..=6) |
| 66 | 1 | `arg_set: u8` (0 — пользовательский; 1..=6 — теория) |
| 67 | 1 | `param_set: u8` (0..=6) |
| 68 | 17 | `arg_ids: [u8; 17]` |
| 85 | 1 | `arg_max_power: u8` (0..=4) |
| 86 | 1 | `cal_kind: u8` (0 — нет, 1 — main ELP82B) |
| 87 | 1 | `cal_count: u8` (0..=8) |
| 88 | 1 | `has_period: u8` (0/1) |
| 89 | 8 | `cal_param_ids: [u8; 8]` |
| 97 | 2 | `series_id: u16` |
| 99 | 1 | `time_unit: u8` (1 — тысячелетие, 2 — век) |
| 100 | 1 | `bank_mode: u8` (1 — линейный общий, 2 — линейный per-term, 3 — многоаргументный) |
| 101 | 11 | зарезервировано (0) |

Инварианты:

- `body_id != 0`; `frame`/`coordinate_system`/`units`/`time_scale`/`kind`/`time_unit`/`bank_mode` — известные enum-значения.
- `term_schema == 6`; `term_size == 0`; `term_count > 0`; `term_len > 0`.
- `alpha` 0..=20; `validity_start`/`validity_end` finite, `start <= end`.
- `term_offset` 8-выровнен; диапазоны секций не пересекаются и возрастают.
- Секции отсортированы по ключу `(body_id, coordinate, series_id, alpha)`; ключ строго возрастает; тела идут в неубывающем порядке.
- Все секции одного `body_id` имеют одинаковые `frame/coordinate_system/units/time_scale/validity`, но могут смешивать series, bank mode, counts и kind.

`arg_ids` — глобальные ID фундаментальных аргументов в порядке хранения множителей: `0 D, 1 lp, 2 l, 3 F, 4..11 Mercury..Neptune, 12 zeta, 13..17 Vesta/Iris/Bamberga/Ceres/Pallas, 18 mu`. Используются первые `arg_count`; остальные — нули, дубликаты запрещены.

`cal_param_ids` — `0 DELNU, 1 DELNP, 2 DELG, 3 DELE, 4 DELEP`; используется первые `cal_count`; `cal_count > 0` ⇔ `cal_kind != 0`.

### 5.3. Банк термов schema-6, ревизия 3 — заголовок 192 байта

| смещение | размер | поле |
|---:|---:|---|
| 0 | 8 | магическое число `OCTBANK3` |
| 8 | 8 | флаги |
| 16 | 8 | `count == term_count` |
| 24 | 8 | `args_off` (абсолютный; 0 — нет общей таблицы) |
| 32 | 8 | `args_count` (0 — нет общей таблицы; иначе `1..=65 536`) |
| 40 | 8 | `s_off` |
| 48 | 8 | `c_off` |
| 56 | 8 | `idx_off` (`u16 × count`, 2 B/терм LE) |
| 64 | 8 | `phi0_off` (на терм) |
| 72 | 8 | `phi1_off` (на терм) |
| 80 | 8 | `a_off` (многоаргументный `A`) |
| 88 | 8 | `b_off` (многоаргументный `B`) |
| 96 | 8 | `m_off` (`i16 × arg_count × count`) |
| 104 | 8 | `coef_off` (`f64 × coef_count × count`) |
| 112 | 8 | `cal_b_off` |
| 120 | 8 | `cal_partials_off` (`f64 × cal_count × count`) |
| 128 | 8 | `period_off` |
| 136 | 8 | `bank_len == term_len` |
| 144 | 2 | `bank_version = 3` |
| 146 | 46 | зарезервировано (0) |

Флаги (`BANK_FLAGS_KNOWN = 0x1FFF`; биты 13..63 запрещены): бит 0 `LINEAR`, бит 1 `MULTI_ARG`, бит 2 `SHARED_TABLE`, бит 3 `PER_TERM_PHI`, бит 4 `HAS_COEFS`, бит 5 `HAS_CAL`, бит 6 `HAS_PERIOD`, бит 7 `ZERO_S`, бит 8 `ZERO_C`, бит 9 `ZERO_A`, бит 10 `ZERO_B`, бит 11 `ZERO_CAL_B`, бит 12 `INTERLEAVED_SC`. Ровно один из `LINEAR`/`MULTI_ARG`; `bank_mode` должен соответствовать: 1 = `LINEAR|SHARED_TABLE`, 2 = `LINEAR|PER_TERM_PHI`, 3 = `MULTI_ARG`.

- Линейный банк: ровно один из `SHARED_TABLE`/`PER_TERM_PHI`; `kind = 2`; `a/b/m/coef/cal/period` нулевые; `coef_count = cal_count = 0`, `has_period = 0`; multi-флаги `ZERO_A`/`ZERO_B`/`ZERO_CAL_B` и `HAS_*` сняты. Плоскости `S`/`C` могут быть логически нулевыми (`ZERO_S`/`ZERO_C`, offset 0, байтов нет) или присутствовать; обе нулевые допустимы — полностью нулевая секция структурно валидна. Если обе присутствуют: обычно две отдельные плоскости (SoA), но для shared-банка допустим `INTERLEAVED_SC` (тогда `s_off` — одна пара-плоскость `[S_i, C_i]`, `2·count` f64 = 16 B/терм, `c_off = 0`; flag требует `SHARED_TABLE` и снятых `ZERO_S`/`ZERO_C`).
- Многоаргументный банк: есть `m`, `arg_count >= 1`; `s/c/idx/args/phi` нулевые; `HAS_COEFS` ⇔ `coef_count > 0`, `HAS_CAL` ⇔ `cal_count > 0`, `HAS_PERIOD` ⇔ `has_period`; `kind` 2 или 3; linear-флаги (`SHARED_TABLE`, `PER_TERM_PHI`, `INTERLEAVED_SC`, `ZERO_S`, `ZERO_C`) сняты. `A`/`B` zeroable через `ZERO_A`/`ZERO_B`; при `HAS_CAL` флаг `ZERO_CAL_B` делает `cal.b` логическим нулём (offset 0, `F64Array::is_zero()`, `cal.b = 0.0`), при этом `cal_partials_off` остаётся и частичные производные продолжают применяться.

**Zero-плоскости.** Для отсутствующей (all-zero) плоскости флаг `ZERO_*` установлен, offset = 0, байтов нет; плоскость не сканируется и не входит в ranges/проверки пересечений, но логический `len` равен `count`, `get`/`iter` дают `0.0`. Каноничность (все нули ⇒ флаг) обеспечивает writer (`xtask`); парсер проверяет структурную согласованность: установленный флаг требует offset 0, снятый — ненулевой offset и присутствующую плоскость в банке. Полностью нулевые секции структурно допустимы.

Вклад linear-терма: `S·sin(φ0 + φ1·T) + C·cos(φ0 + φ1·T)`, умноженное на `T^alpha`. Вклад multi-argument: `A_eff·sin_or_cos(B + Σ m_j·arg_j(T))·T^alpha`, где `A_eff = A + cal.b + Σ partials_k·Δ_k`.

### 5.4. Общая таблица, нулевые/чередующиеся плоскости, выравнивание, контрольная сумма

- `args_off` — абсолютное 8-выровненное смещение внутри банка после заголовка; две непрерывные `f64`-плоскости `phi0[0..n]`, `phi1[0..n]` (`16·n` байт); `args_count` в `1..=65 536` (`MAX_SHARED_ARGUMENTS`; 0 → `CorruptSection`, >65536 → `DataError::BadSharedArgumentCount { found }`). Каждый индекс `idx` — `u16` (`idx_off`, 2 B/терм LE) и `< args_count`; конвертер при числе аргументов >65 536 возвращает ошибку.
- Таблица — **на тело**, хранится в банке первой linear-shared секции тела; остальные linear-shared секции повторяют те же `args_off`/`args_count`. Иначе `CorruptSection`.
- Все plane offsets (`s_off`, `c_off`, `idx_off`, `phi0_off`, `phi1_off`, `a_off`, `b_off`, `m_off`, `coef_off`, `cal_b_off`, `cal_partials_off`, `period_off`): относительно банка, 8-выровнены, `>= 192`; `args_off` — абсолютный (см. выше). Плоскости (включая интерлевед `s_off`) не пересекаются; размеры следуют из counts; zero-плоскости диапазонов не занимают. Writer выравнивает плоскости на 64 байта.
- `m` хранится как `m[j*count + i]`, `coefs[j*count + i]`, `partials[k*count + i]`.
- Банк паддится до 64 байт; допускается 0..63 байт trailing zero padding (не нули или ≥64 байт — `CorruptSection`). Все присутствующие `f64` и shared table finite.
- `F64Array`: нулевая плоскость — `is_zero() == true`, `as_slice() == None`, `as_bytes() == &[]`, логические `len`/`get`/`iter`; strided-плоскость (чередование `[S_i,C_i]`) — `as_slice() == None`, `as_bytes()` возвращает всю исходную парную плоскость, `get`/`iter` читают свою компоненту с шагом 16 B. `U16Array`/`U16Iter` — `u16`-индексы с аудированным zero-copy `as_slice`; `U32Array`/`U32Iter` удалены в rev3.
- Собственной контрольной суммы у банка нет: его покрывает `payload_sha256`, а весь файл — внешний `SHA256SUMS`.

### 5.5. Метаданные (опционально)

- `metadata_offset/len` — UTF-8 blob (например, компактный TOML/JSON с именами тел, citation, source hashes). Может быть 0.
- Библиотека не обязана его парсить; внешний `manifest.toml` — основной человекочитаемый источник.
- Метаданные входят в `payload_sha256`.

### 5.6. Размеры поставляемых данных

- VSOP87 schema-6 rev3, линейный per-term банк: флаги `LINEAR|PER_TERM_PHI|ZERO_S`, заголовок 192 B + три 64-выровненных `f64`-плоскости (`C`, `phi0`, `phi1`) на секцию (S — логический ноль без байтов), то есть 24 B на терм плюс выравнивание. 208 823 терма, 726 секций, пять файлов: **5 296 256 B** (≈5.05 MiB), без метаданных. Разбивка: A 1 081 280, B 895 424, C 1 200 448, D 813 376, E 1 305 728.
- ELP2000-82B: 37 872 терма, 36 секций, многоаргументная главная проблема (`ZERO_B|ZERO_CAL_B`) + линейные per-term возмущения (`ZERO_C`): **1 134 976 B**; SHA-256 полезной нагрузки `a586d037ab5be58bf1c5d1649586b6381f3dd2dbe5c3e924a6138348a6146d63`.
- Всего committed контейнеров (VSOP87 + ELP82B): 6 431 232 B.
- Планетарные данные доступны только для загрузки (fetch-only); их контейнеры в репозиторий и архив не входят. Размеры ревизии 3: VSOP2013 52 402 008 B, VSOP2010 50 767 768 B, TOP2013 6 746 248 B, TOP2010 5 455 432 B (итого 115 371 456 B; 5 745 234 терма). 27 секций с `ZERO_S`, остальные 1 910 — `INTERLEAVED_SC`.

### 5.7. Валидация контейнера

`Container::parse(bytes, Verify::Payload)`:

1. Длина ≥ 128; magic; `format_version == 3`; маркер порядка байтов; `header_len`. `format_version` 1/2 → `UnsupportedVersion`.
2. `total_len == bytes.len()`; выравнивание; `section_table` bounds; `section_count` без overflow.
3. Каждая секция: enum-значения, `body_id`, `coordinate`, `alpha`, validity, `term_schema == 6`, `term_size == 0`, bounds/alignment, непересечение.
4. Расширение (`arg_count/coef_count/arg_set/param_set/arg_ids/arg_max_power/cal/period/series_id/time_unit/bank_mode`, зарезервированный хвост).
5. Банк: magic, `bank_version == 3` (иначе `UnsupportedBankVersion`), флаги (`0x1FFF`), `bank_len`, смещения и размеры плоскостей, инварианты zero-флагов и смещений, `INTERLEAVED_SC`, принадлежность/совпадение общей таблицы, `args_count` 1..=65536 (`BadSharedArgumentCount`), `u16` индексы, конечные `f64`, нулевой padding < 64 B.
6. Порядок ключей и per-body consistency.
7. `payload_sha256` (если `Verify::Payload`).
8. `metadata` bounds.

Все арифметики — checked; ошибки — `DataError`, без паник. `Container` не знает теорий; семантические проверки (набор тел, frame/coord для теории) — в теории-крейте.

**Параллельная валидация (P6).** Последовательный путь (все `no_std`-сборки, `std` без фичи `parallel` и контейнеры меньше порога) не аллоцирует память. При `std` + `parallel` для контейнеров `bytes.len() >= 2 MiB` и `section_count >= 2` независимые посекционные проверки (`validate_section`: enum/extension, границы/выравнивание, флаги и плоскости банка schema-6, zero-инварианты, `INTERLEAVED_SC`, структура общей таблицы, `u16` индексы, конечные `f64`) выполняются на пуле rayon; вектор результатов собирается в порядке индексов секций, затем последовательно выполняются межсекционные проверки (`validate_section_order`: перекрытие диапазонов термов, принадлежность/совпадение общей таблицы, порядок ключей и метаданные по телам). Поэтому первая ошибка по порядку таблицы совпадает с последовательным путём. `INTERLEAVED_SC` pair-plane проверяется на конечность один раз как непрерывный массив `2·count` `f64` (вместо двух strided-проходов), zero-плоскости не сканируются. На этом пути аллоцируется вектор результатов (~42 624 B для VSOP2013) и при первом использовании инициализируется глобальный пул rayon (физические ядра, если не заданы `RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS` и пул ещё не создан); сам `Container` heap не владеет. `Verify::Payload` на этом пути перекрывает SHA-256 и валидацию через `rayon::join` с сохранением приоритета ошибок.

### 5.8. ELP2000-82B в контейнере

- `theory_id = 10`, `body_id = Moon (12)`, `frame = GeocentricEclipticJ2000`, `coordinates = LBR`, `units = ArcsecKm`, `time_scale = TDB`; `arg_set=1`, `param_set=1` (фиксированные DE200/LE200), `time_unit = 2`.
- 36 секций, `series_id` = номер файла ELP1..36; `alpha` = амплитудная степень `t_power` 0..2 (t^3 в ELP82B нет).
- Главная проблема ELP1–3: многоаргументный `bank_mode = 3`, флаги `MULTI_ARG|HAS_COEFS|HAS_CAL|ZERO_B|ZERO_CAL_B`, `arg_ids=[D,lp,l,F]`, `arg_count=4`, `coef_count=6`, `arg_max_power=4`, `cal_kind=1`, `cal_count=5`; `kind=2` для λ/β, `kind=3` для r. `B` и `cal.b` — логические нули (байтов нет, `cal.b = 0.0`), `partials` хранятся и применяются.
- Возмущения ELP4–36: линейный per-term `bank_mode = 2`, флаги `LINEAR|PER_TERM_PHI|ZERO_C`, `arg_count` 4–11, `coef_count=0`, `arg_max_power=1`, без калибровки, без периода.
- В линейном банке периода нет: конвертер проверяет `2π/|phi1|` против опубликованного значения, в контейнер период не пишется. Калибровка главной проблемы (`cal.b`, `cal.partials`) применяется вычислителем.

## 6. `octant-vsop87`

`#![no_std]` при выключенном `std`, `#![forbid(unsafe_code)]` (без собственных
`unsafe`-сайтов: SIMD-ядра вынесены в `octant-series`), `#![deny(missing_docs)]`.

### 6.1. Семантика версий

| файл | theory_id | frame | coordinates | bodies |
|---|---:|---|---|---|
| `vsop87a.octant` | 1 | гелиоцентрическая эклиптика J2000 | XYZ | Меркурий..Нептун + **EMB** |
| `vsop87b.octant` | 2 | гелиоцентрическая эклиптика J2000 | LBR | Меркурий..Нептун |
| `vsop87c.octant` | 3 | гелиоцентрическая эклиптика даты | XYZ | Меркурий..Нептун |
| `vsop87d.octant` | 4 | гелиоцентрическая эклиптика даты | LBR | Меркурий..Нептун |
| `vsop87e.octant` | 5 | бариоцентрическая эклиптика J2000 | XYZ | **Солнце** + Меркурий..Нептун |

- EMB и Солнце — **полноценные (first-class) тела**, не «особые случаи»: отдельные варианты `Body::Emb`/`Body::Sun`, входят в `ALL`, тестируются оракулом и тестами согласованности.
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
        /// `Some((start_jd, end_jd))` только если все тела варианта имеют
        /// одинаковое окно; иначе `None` (per-body — `container().body_validity`).
        pub fn validity(&self) -> Option<(f64, f64)>;
    }

    pub struct Extrapolating<'a> { dataset: &'a Dataset<'a> }
    impl Extrapolating<'_> {
        pub fn position(&self, body: Body, time: JulianDate<Tdb>) -> Cartesian;
        pub fn state(&self, body: Body, time: JulianDate<Tdb>) -> State<Cartesian>;
        // batch-методы: без проверки диапазона, Result только для LengthMismatch
        pub fn states_into(&self, body: Body, times: &[JulianDate<Tdb>],
                           out: &mut [State<Cartesian>]) -> Result<(), EvalError>;
        pub fn states_for_bodies_into(&self, bodies: &[Body], time: JulianDate<Tdb>,
                                      out: &mut [State<Cartesian>]) -> Result<(), EvalError>;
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
    }
}
```

- B/D: `Spherical`/`State<Spherical>`.
- C: `Cartesian`, фрейм даты.
- E: `Body` с `Sun` (и `ALL` включает Sun); `Cartesian`, barycentric.
- `position/state`:
  - проверяют `time` в `validity_start..=validity_end`; иначе `EvalError::OutOfRange`.
  - **никакого clamp**; вне диапазона — ошибка.
- `extrapolate()` — единственный явный способ считать вне validity; возвращает заимствованный `Extrapolating`, чьи `position/state` не проверяют диапазон, а `states_into`/`states_for_bodies_into` сохраняют только проверку длины (`LengthMismatch`). Использование: `ds.extrapolate().state(body, jd)`.
- Единый контракт с ELP2000 и `octant-planetary`: `validity(...) -> Option<(f64, f64)>` (в JD TDB) и `extrapolate(&self) -> Extrapolating<'_>` — заимствованный view, а не `bool`-геттер и не owned-копия; методы view никогда не возвращают `OutOfRange`, исходный датасет продолжает проверять окно.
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
  - `term_schema = 6`, ревизия 3, `bank_mode = 2`, `time_unit = millennium`,
    per-term `phi0`/`phi1`, `S = 0` (логический `ZERO_S` или явная нулевая
    плоскость; ненулевой `S` отвергается); `ZERO_C` допустим и даёт нулевой
    вклад; любые другие раскладки отвергаются.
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
pub(crate) fn position_terms(k: KernelSet, view: &LinearView<'_>, t: f64, alpha: u8) -> f64;
pub(crate) fn state_terms(k: KernelSet, view: &LinearView<'_>, t: f64, alpha: u8) -> (f64, f64);
pub(crate) fn state_terms4(k: KernelSet, view: &LinearView<'_>, ts: [f64; 4], alpha: u8)
    -> ([f64; 4], [f64; 4]);
```

- `LinearView` — zero-copy представление одной секции schema-6 ревизии 3: плоскости
  `S`, `C`, `phi0`, `phi1` (включая логические zero-плоскости и strided
  представление `INTERLEAVED_SC`), `u64` count, фазы на терм; для
  shared-банка — `U16Array` индексов, `argument_count()` и `pair_plane()`.
- `P(T) = Σ_{α=0..5} T^α Σ_i C_i cos(phi0_i + phi1_i T)`, `V(T) = dP/dT / 365250`;
  `S = 0` проверяется при загрузке (или `ZERO_S`), поэтому достаточно одного
  прохода `KernelSet::linear_phase` с `cosine = true`; `ZERO_C`-секция даёт
  нулевой вклад без вызова ядра.
- `T^α` и производная считаются один раз на секцию (`apply_alpha`), ядро отдаёт
  суммы `Σ C cos` и `−Σ C phi1 sin`.
- Горячий путь вычисления без allocations и паник на валидных данных; загрузка
  большого контейнера при `std` + `parallel` аллоцирует только per-section
  result-вектор и пул (см. §5.7).

#### 6.3.1. Ядра и диспетчеризация

**AVX2 256-bit (4×`f64`) — основной SIMD-путь.** `Strategy::Avx2` выбирается
первым при наличии AVX2+FMA; SSE4.1 и scalar — fallback, а не равнозначная
замена.

| ядро | ширина | роль | когда |
|---|---|---|---|
| `avx2` | 4 аргумента (256 бит) | **основной SIMD-путь** | x86-64 с `avx2`+`fma` (runtime, выбирается первым) |
| `sse4.1` | 2 аргумента (128 бит) | fallback | x86-64 с `sse4.1`+`fma`, но без AVX2 |
| `scalar` | 1 | fallback | no_std, не-x86, `force-scalar` |
| `reference` | 1 | оракул / вне диапазона | аргумент > `LIMIT` (1e8 рад) или NaN; платформенный `sin`/`cos`, `libm`, либо portable fallback до `LIMIT` без `std`/`libm` |

Теории не вызывают `sin_cos` по одному значению: VSOP87, ELP-возмущения и
planetary shared-путь вызывают `KernelSet::linear_phase`, главная проблема ELP —
`KernelSet::multi_arg_phase`; для пакетной формы есть
`KernelSet::sin_cos_batch`. VSOP87 на выровненных плоскостях передаёт весь
срез, а unaligned/foreign-endian fallback декодирует по **16** термов в
стековые буферы (`TERM_CHUNK = 16` в `octant-vsop87/src/eval/mod.rs`) — это
одна полная AVX2-векторная итерация.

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
- `LIMIT = 1e8` (`octant_series::LIMIT`): выше — `reference`-ядро, чтобы квадрант не «поплыл»; с `std`/`libm` оно принимает любой конечный аргумент, без них падает в portable polynomial и точен только до `LIMIT`.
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

#### 6.3.3. Доступ к плоскостям schema-6

`Dataset` держит `Container` и выбранный `KernelSet`; он не копирует термы.
Каждая секция — линейный per-term банк schema-6 ревизии 3. `F64Array::as_slice`
возвращает `&[f64]` без копирования, когда данные little-endian и `f64`-
выровнены (поставляемые mmap/файлы всегда такие). Эти срезы напрямую
передаются в `KernelSet::linear_phase` — AVX2 обрабатывает четыре терма за
вектор, SSE4.1 — два, scalar — один.

Если контейнер лежит по невыровненному адресу (например, вложен в больший
буфер) или target big-endian, `as_slice` возвращает `None`, и evaluator
декодирует плоскости чанками по **16** термов (`TERM_CHUNK`) в стековые
массивы. Оба пути считают одну и ту же серию; различия — только в порядке
свёртки последних битов.

Отдельного предвычисленного кэша нет: плоскости уже лежат отдельными
колонками, и горячий цикл читает их на месте (zero-плоскости не читаются).
Контейнер VSOP87 занимает 5 296 256 B (≈5.05 MiB) — три `f64`-плоскости
(`C`, `phi0`, `phi1`, 24 B/терм, `ZERO_S` не хранится) плюс 192-байтные банки
и выравнивание.

### 6.4. Фичи

`octant-data`:

```toml
[features]
default = ["std", "mmap"]
std = []
mmap = ["std", "dep:memmap2"]
copy-fallback = ["std"]
parallel = ["std", "dep:rayon"]   # параллельная валидация контейнеров >= 2 MiB и >= 2 секций
```

`octant-series`:

```toml
[features]
default = ["std", "simd"]
std = []
simd = ["std"]              # run-time SSE4.1/AVX2 dispatch
force-scalar = []           # never select SIMD (code stays compiled and linted)
libm = ["dep:libm"]         # platform-quality sin/cos beyond LIMIT in no_std
```

`octant-vsop87`:

```toml
[features]
default = ["std", "mmap", "simd", "vsop87a", "vsop87b", "vsop87c", "vsop87d", "vsop87e"]
std = ["octant-data/std", "octant-series/std"]
mmap = ["std", "octant-data/mmap"]
copy-fallback = ["std", "octant-data/copy-fallback"]
libm = ["dep:libm", "octant-series/libm"]
simd = ["std", "octant-series/simd"]
force-scalar = ["octant-series/force-scalar"]
parallel = ["std", "dep:rayon", "octant-data/parallel"]
bench-kernels = []          # measurement hooks for benches/tests, not stable API
vsop87a = []
vsop87b = []
vsop87c = []
vsop87d = []
vsop87e = []
```

`octant-elp2000` и `octant-planetary` имеют те же `std`/`mmap`/`copy-fallback`/
`simd`/`force-scalar`/`parallel`/`bench-kernels` (их `parallel` также включает
`octant-data/parallel`), а `libm` включает `octant-series/libm` и собственные
math-shims. `octant` (facade) пробрасывает `std`, `mmap`, `copy-fallback`,
`libm`, `simd`, `force-scalar`, `parallel` (включая `octant-data/parallel`),
`bench-kernels`, `vsop87a`…`e`, `elp2000`, `planetary`, `system`; `system`
включает `std`, `planetary` и `elp2000`. По умолчанию `parallel` включён
только у фасада `octant`; у `octant-data`, `octant-vsop87`, `octant-elp2000`
и `octant-planetary` — opt-in.

- `simd` (default) — runtime dispatch: `Strategy::Avx2` first, then `Sse41`, then scalar; `force-scalar` — принудительно портируемое ядро
  (для CI-матрицы и отладки). Оба флага можно включить одновременно: `force-scalar` выигрывает
  в runtime-выборе, поэтому `--all-features` остаётся валидной конфигурацией.
- `parallel` — `rayon` для `states_for_bodies_into`; результат бит-идентичен
  однопоточному, т.к. партиционирование идёт по телам. В `octant-data` фича
  включает параллельную валидацию больших контейнеров (≥ 2 MiB и ≥ 2 секций)
  и перекрытие SHA-256 со структурной проверкой; маленькие контейнеры, входы фаззера/парсера
  входы и `no_std` остаются на allocation-free последовательном пути. Для
  больших планетарных контейнеров (`VSOP2013`, `VSOP2010`, `TOP2013`,
  `TOP2010`) появляется разовая аллокация result-вектора (~42 КБ на VSOP2013)
  и инициализация пула при первом использовании; `Container` heap не владеет.
- `mmap` — default loader; `copy-fallback` — opt-in, не default.
- no_std, `octant-series`: `default-features = false` работает без `libm`; `octant-vsop87`: `default-features = false, features = ["vsop87a"]`. Reference-ядро без `std`/`libm` падает в portable polynomial и точно только до `LIMIT = 1e8` (поставляемые VSOP87-аргументы ≤ ~2.8e6). `libm` добавляет platform-quality `sin`/`cos` за `LIMIT`.
- no_std, `octant-elp2000`/`octant-planetary`: обязателен `libm` (`sqrt`/`atan2`; planetary также `hypot`/`powf`; иначе shims дают `NaN`, а `lib.rs` содержит `compile_error!`). `octant` без `libm` собирается только с VSOP87-фичами.
- std без mmap: `features = ["std", "vsop87a"]` + `Dataset::from_bytes`/`from_store`; `File` mmap-методы недоступны.
- std + copy-fallback: `features = ["std", "copy-fallback", "vsop87a"]`; `File::open_copy`.

Матрица `no_std` (сборка без `std`):

| crate | без `libm` | с `libm` | причина |
|---|---|---|---|
| `octant-core`, `octant-data`, `octant-series` | да | да | core/data не требуют тригонометрии; series падает в portable polynomial до `LIMIT` |
| `octant-vsop87` | да | да | поставляемые аргументы ≤ ~2.8e6 < `LIMIT`; `libm` нужен только для platform-quality `sin`/`cos` за `LIMIT` |
| `octant-elp2000` | нет (`compile_error!`) | да | `math.rs` использует `sqrt`/`atan2`; без `libm` они дают `NaN` |
| `octant-planetary` | нет (`compile_error!`) | да | `math.rs` использует `sqrt`/`atan2`/`hypot`/`powf`; без `libm` они дают `NaN` |
| `octant` | только с VSOP87-фичами | да | mixed/ELP/planetary включают крейты выше |

---

## 7. `xtask`: конвертер VSOP87 → `.octant`

`xtask` — только std, без сети и без внешних зависимостей (собственные SHA-256
и парсер фиксированной ширины); `publish = false`.

### 7.1. Команды

```bash
cargo xtask convert          # VSOP87 raw -> schema-6 rev3 vsop87{a..e}.octant
cargo xtask check            # VSOP87: raw hashes + воспроизводимость + validation
cargo xtask elp82b convert   # ELP2000-82B -> elp82b.octant + manifest.toml
cargo xtask elp82b check     # ELP2000-82B: hashes + воспроизводимость
cargo xtask planetary ...    # VSOP/TOP, только вне репозитория (fetch-only)
cargo xtask vsop87 convert6  # то же, явная форма команды
cargo xtask vsop87 check6    # raw hashes + byte-for-byte + term parity
```

`check` — CI; release-архив собирает `scripts/package-data.sh` (два
контейнерных семейства, merged `manifest.toml`, повторная сборка + `cmp`).

### 7.2. Манифест (вход)

`xtask/src/spec.rs` (список входных файлов — `xtask/src/inputs.rs`):

```rust
pub struct VariantSpec {
    pub letter: char,        // 'A'..'E'
    pub version: u8,         // 1..5 в raw-записях
    pub theory_id: u16,      // 1..5
    pub frame_id: u8,        // 1 J2000, 2 of date, 3 barycentric
    pub coord_id: u8,        // 1 XYZ, 2 LBR
    pub file: &'static str,  // "vsop87a.octant"
    pub bodies: &'static [BodySpec],
    pub expected_sections: usize,
    pub expected_terms: usize,
}

pub struct BodySpec {
    pub name: &'static str,  // "MERCURY"
    pub suffix: &'static str,// "mer"
    pub code: u8,            // официальный VSOP87 body code
    pub body_id: u16,        // global
    pub valid_years: i32,    // ±years
}
```

Полный набор: A 9 тел, B/C/D 8, E 9; 42 raw-файла; 726 секций; 208 823 терма. Manifest — единственный источник; missing/extra файл — ошибка.

### 7.3. Парсер и валидация VSOP87

Строгий разбор фиксированной ширины:

- ASCII/bytes; BOM/табы/не-ASCII запрещены; длина 132 после снятия `\n`/`\r\n`.
- Header: `line[16]` буква, `line[17]` код, `line[22..29]` тело, `line[41]` coord, `line[59]` alpha, `line[60..67]` count.
- Term: `line[1..5]` iv/ib/ic/it, `line[5..10]` номер, `line[10..46]` 12×i3, `line[46..61]` S, `line[61..79]` K, `line[79..97]` A, `line[97..111]` B, `line[111..131]` C.
- Проверить iv/ib/ic/it/номер/count/finite; `(coord, alpha)` не дублируется; отсутствующие серии допустимы.
- **A = sqrt(S² + K²)** (математически `hypot(S, K)`; для byte-for-byte reproducibility используется `sqrt`); допуск (например, `1e-10` абсолютный/относительный).
- **B ≈ φ0 − atan2(S, K) (mod 2π)**, где `φ0 = Σ a_i λ_i(0)`.
- **C ≈ φ1 = Σ a_i λ_i_rate**.
  - 12 mean longitudes/rates — из `vsop87.doc` (Mercury..Neptune, Moon D/F/l/Lm); те же константы, что в reference.
  - Допуски: `B` mod 2π `1e-8`; `C` `1e-8` абсолютный (подобрать по фактическим данным, но не «на глаз»).
- **Сортировка:** `|S| + |K|` не возрастает внутри серии; порядок сохраняется. Нарушение — ошибка (официальные файлы отсортированы).
- **Тело/вариант:** официальный код 9 → EMB только A, Sun только E; B/C/D код 9 запрещён. EMB/Sun не появляются не в своих версиях.
- **Не все 3×6:** секции создаются только для присутствующих `(coord, alpha)`.
- Ошибка: `path:line:column: сообщение`.

`S`, `K`, мультипликаторы не попадают в полезную нагрузку; `A/B/C` — попадают. Серии полные, усечения нет.

### 7.4. Валидность

- Для каждого тела — `validity_start/end` = J2000 ± `valid_years * 365.25` дней.
- `valid_years`: Меркурий/Венера/Земля/Марс ±4000; Юпитер/Сатурн ±2000; Уран/Нептун ±6000.
- EMB — консервативно ±4000 (p0 не опубликован; документировать).
- Sun (E) — консервативно ±4000 (p0 не опубликован; документировать).
- Все секции одного тела получают одинаковую валидность; иначе ошибка конвертера.
- `OutOfRange` использует эти границы; `extrapolate()` — обход.

### 7.5. Сборка `.octant`

1. Заголовок 128 B: magic/версия/header_len/endianness/theory_id/флаги; `section_table_offset=128`, `section_count`, `total_len` (позже), `payload_sha256` (позже), метаданные отсутствуют (0/0).
2. Таблица секций 112 × N: body_id/frame/coord/units/time_scale/kind/term_schema/alpha/term_size (=0)/validity/term_offset/term_len/term_count и расширение schema-6 (смещения 64..112).
3. Банк: 192-байтный `OCTBANK3` ревизии 3 (`bank_version = 3`), флаги `LINEAR|PER_TERM_PHI|ZERO_S`, `C`, `phi0`, `phi1` (24 B/терм; `S` — логический ноль без байтов), плоскости выровнены на 64 B.
4. Смещения: `terms_start = align8(128 + 112*N)`; секции в порядке `(body_id, coordinate, alpha)`; `term_offset` 8-выровнен и последовательно возрастает; `term_len` — длина банка.
5. `total_len = align8(end_of_last_bank)`; `metadata_offset = metadata_len = 0`.
6. `payload_sha256 = SHA-256(bytes[128..total_len])`; записать в заголовок.
7. Атомарная запись: temp + rename.

### 7.6. `manifest.toml` (выход)

Человекочитаемый:

```toml
format_version = 3
generator = "xtask"
term_schema = 6
term_layout = "schema6-rev3-linear-per-term"
bank_version = 3
time_unit = "millennium"

[[dataset]]
theory = "VSOP87A"
theory_id = 1
file = "vsop87a.octant"
frame = "heliocentric-ecliptic-j2000"
coordinates = "XYZ"
units = "AU,rad"
time_scale = "TDB"
term_schema = 6
time_unit = "millennium"
bank_mode = 2
bank_version = 3
section_count = 154
term_count = 42_520
total_len = 1_081_280
sha256 = "…"           # весь файл
payload_sha256 = "…"
source = ["VSOP87A.mer", "…"]

[[dataset.section]]
body_id = 1
coordinate = 1
series_id = 0
alpha = 0
term_schema = 6
bank_mode = 2
time_unit = "millennium"
term_count = 1449
term_offset = 17408
term_len = 35136
validity_start = 990545.0
validity_end = 3912545.0
```

- 726 секций; файл большой, но человекочитаемый.
- `SHA256SUMS` — исходные файлы, `.octant`, манифесты теорий и объединённый `manifest.toml`.
- `PROVENANCE.md` — URL, дата, citation, версия формата, NOTICE.
- `NOTICE` — атрибуция и статус public domain (B5).
- ELP2000-82B имеет собственный `manifest.toml` (`format_version = 3`, 36
  секций, calibration); в архиве оба файла переименованы в
  `manifest-vsop87.toml` и `manifest-elp82b.toml`.
- Архив дополнительно содержит объединённый `manifest.toml` — индекс шести
  датасетов (ID теории, формат контейнера, байты, SHA-256, ссылка на
  манифест теории). Его генерирует `scripts/package-data.sh` из подготовленных байтов,
  без timestamp; он детерминирован и входит в `SHA256SUMS`.

### 7.7. `check`

1. Проверить raw-файлы: набор ровно по manifest; SHA256.
2. Пересобрать все `.octant` во временный каталог.
3. Побайтово сравнить с закоммиченными `.octant`.
4. Пересобрать `manifest.toml`; сравнить.
5. Валидировать `.octant` через `octant-data::Container` (magic/version/alignment/bounds/SHA256/секции).
6. Проверить `SHA256SUMS`.
7. Ошибка с diff/первой несовпавшей секцией; CI + `git diff --exit-code`.

### 7.8. Упаковка (`scripts/package-data.sh`)

- Release-архив собирает `scripts/package-data.sh`: `dist/octant-data-v3.tar.zst`,
  13 файлов:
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
  сборки + `cmp`; SHA архива пишется в `dist/SHA256SUMS`. Текущий архив
  `octant-data-v3.tar.zst`: 2 973 500 B, SHA-256
  `5f5218991eb01e257bbf9d77efca1d92d7a3c879c403db9aad895e15948a8f98`,
  полезная нагрузка 6 684 654 B; все контейнеры `format_version = 3`, `term_schema = 6`,
  `bank_version = 3`.
- VSOP2013/VSOP2010/TOP2013/TOP2010 в архив не входят: только загрузка (fetch-only) с серверов IMCCE.

---

## 8. Поставка данных, происхождение, лицензии

### 8.1. Поставка (B8, финально)

- **Репозиторий:** исходные файлы + `.octant` + манифест + хеши (полный набор для разработки/CI).
- **Release asset:** `octant-data-v3.tar.zst` + `SHA256SUMS` + оба
  `PROVENANCE` + `NOTICE` + два манифеста теорий + объединённый `manifest.toml`;
  прикладывается к тегу. Архив содержит VSOP87 и ELP2000-82B в schema-6 rev3;
  v0.5 добавит `elpmpp02.octant` (только официальный источник).
- **Fetch-only:** VSOP2013/VSOP2010/TOP2013/TOP2010 никогда не входят в
  репозиторий, `.crate` или архив; `scripts/fetch-planetary-data.sh` пишет
  только во внешний scratch-каталог, конвертер отказывается писать в репозиторий.
- **crates.io:** только кодовые крейты; raw (26.6 MiB) и `.octant` (6 431 232 B) **не входят** в `.crate`. `cargo package --list`/size-check в CI.
- **Установка:** пользователь распаковывает архив в каталог и задаёт `OCTANT_DATA_DIR`; явный `OCTANT_*_FILE` допустим только внутри него. Библиотека не ходит в сеть.
- **Пути:** `OCTANT_DATA_DIR` → `DataRoot`; явный путь confined к нему; path allowlist; mmap read-only.
- **Почему не в `.crate`:** Cargo не устанавливает data-файлы в стабильное место; `CARGO_MANIFEST_DIR` — compile-time и ненадёжен для развёрнутого приложения. Для будущих сотен МБ это тем более неприменимо. Data-архив — единый механизм для всех теорий.

### 8.2. Лицензии и данные (B5)

- Код: `MIT OR Apache-2.0`; файлы `LICENSE-MIT`, `LICENSE-APACHE`.
- Данные VSOP87: по решению пользователя считаются **общественным достоянием (public domain)**; явной лицензии в источнике нет.
- `NOTICE` (корень и `data/vsop87/NOTICE`):
  - атрибуция: Bretagnon P., Francou G., 1988, A&A 202, 309;
  - источник: IMCCE/CDS VI/81;
  - статус: общественное достояние (public domain) по решению проекта; данные **не перелицензируются** под MIT/Apache (эти лицензии — только код);
  - риск: юридическая неопределённость; ответственность на пользователе/распространителе; не является юридической консультацией.
- `PROVENANCE.md`: URL, дата, список файлов, SHA256, citation, версия формата.
- `README.md` данных: как проверить `SHA256SUMS`, как распаковать архив, как задать `OCTANT_DATA_DIR`.
- **ELP2000-82B (v0.2):** официальные данные IMCCE; явной лицензии нет — **не предполагать общественное достояние (public domain) автоматически**; вендорить **только данные**, не Fortran/бинарники; `NOTICE`/`PROVENANCE`, атрибуция, запрос в IMCCE; код MIT/Apache, данные не перелицензировать.
- **ELP/MPP02 (v0.5):** только официальный SYRTE/IMCCE; статус лицензии проверить. GitHub `ytliu0/ElpMpp02` — GPL-3.0, только сверка/валидация, не поставка.

---

## 9. Безопасность и обработка ошибок

### 9.1. Небезопасный код (unsafe)

- `octant-core`: `#![forbid(unsafe_code)]`.
- `octant-data`: `#![deny(unsafe_code)]`; **четыре** `#[allow(unsafe_code)]` в двух файлах: один на создание mmap только для чтения в `src/mmap.rs` (один `unsafe`-блок вокруг `MmapOptions::map`) и три zero-copy помощника в `src/container.rs` (`F64Array::as_slice`, `I16Array::as_slice`, `U16Array::as_slice`). Каждый помощник проверяет little-endian, целое число элементов и выравнивание и возвращает `Option<&[T]>`; иначе вызывающий декодирует через `from_le_bytes`.
- `octant-series`: `#![deny(unsafe_code)]`; **один** `#![allow(unsafe_code)]` — модуль `src/sincos/x86.rs` (AVX2 256-bit primary `sin`/`cos`, SSE4.1 fallback). Внутри — `#[target_feature]`-функции с SAFETY-комментариями; модуль достижим только через `is_x86_feature_detected!`, поэтому безопасный API не может выполнить неподдерживаемую инструкцию.
- `octant-vsop87`, `octant-elp2000`, `octant-planetary`: `#![forbid(unsafe_code)]`, **без собственных `unsafe`-сайтов**; все SIMD-ядра берутся из `octant-series`. `octant-planetary` сохраняет `kernel.rs` только как dispatch/скалярный слой.
- `MmapStore` — только read-only mapping; никаких `map_mut`, `flush`, записи.
- `CopyStore` (optional feature) не использует unsafe.
- CI `unsafe-audit`: allow'ы только в трёх файлах (`mmap.rs` — 1, `container.rs` — 3, `sincos/x86.rs` — 1); другие `unsafe {`-блоки и любая четвёртая файловая запись — ошибка.

### 9.2. MMAP и граница доверия (B6/B7)

- **MMAP ВЕЗДЕ:** встроенные и пользовательские пути — mmap только для чтения.
- **Path allowlist:** `DataRoot` canonicalized; разрешены только ожидаемые имена `.octant`; путь должен быть под root; `..`/абсолютные/чужие расширения запрещены.
- **fstat/TOCTOU:** открытие только для чтения → fstat по fd (обычный файл, размер, dev/inode) → отображение только для чтения → снова fstat; при изменении — `SizeChanged`/`ConcurrentModification`. На Unix финальный компонент — `O_NOFOLLOW` + canonicalize; на Windows — проверка reparse point до открытия, но гонка финального компонента остаётся документированным остаточным риском (вне релизной матрицы).
- **Контрольная сумма:** SHA-256 полезной нагрузки + внешний SHA-256 всего файла; проверка после отображения, до вычисления.
- **SIGBUS:** документированный риск: если файл обрезать/изменить после отображения, возможен SIGBUS или несогласованные данные. Рекомендация: неизменяемый каталог данных только для чтения, права, контрольная сумма; библиотека не пишет. Окно TOCTOU полностью не устранимо.
- **Copy-fallback:** фича `copy-fallback` (по умолчанию выключена) для платформ/ФС без mmap; `CopyStore` читает в `Vec<u8>`; не является границей доверия.
- **Env:** `OCTANT_DATA_DIR` → `DataRoot`; явные `OCTANT_*_FILE` разрешаются через `DataRoot::from_env()` (требуют `OCTANT_DATA_DIR`, иначе `DataDirRequiredForExplicitPath`) и проверяются на confinement внутри него (`PathNotAllowed`/`SymlinkNotAllowed`). Никаких неявных поисков.

### 9.3. Проверки

- `magic`, `format_version` (только 3), `endianness`, `header_len`, `total_len`, границы `section_table`, переполнение `section_count`.
- Выравнивание 8: заголовок/таблица/термы/метаданные; `term_offset % 8 == 0`; `term_size == 0` (банк schema-6).
- Bounds: все offset/len/count через checked arithmetic; `get` вместо индексации; непересечение секций и плоскостей; zero-плоскости не занимают диапазонов.
- Значения enum: theory/frame/coord/units/time_scale/kind/schema; неизвестные → `DataError`.
- Банк: magic, `bank_version == 3`, флаги в `0x1FFF`, zero-флаги ↔ смещение 0, `INTERLEAVED_SC` только для общего линейного банка с обеими ненулевыми `S`/`C` (`c_off = 0`, `s_off` — пары `[S_i,C_i]`), `args_count` 1..=65536 (`BadSharedArgumentCount`), каждый `u16`-индекс < `args_count`, хвостовой padding < 64 B и только нули.
- `payload_sha256`; внешний SHA256.
- `validity_start/end`; `OutOfRange`.
- Никаких паник на произвольных байтах; фаззинг префиксов/усечений.
- `CopyStore` лимит размера; `MmapStore` fstat/regular/size.

### 9.4. Ошибки

- Загрузка: `LoadError` (`Io`, `DataDirNotSet`, `DataDirRequiredForExplicitPath`, `FileNotFound`, `NotAFile`, `InvalidFileName`, `EmptyFile`, `PathNotAllowed`, `SymlinkNotAllowed`, `SizeChanged`, `ConcurrentModification`, `TooLarge`, `MmapFailed { path, source }`, `Data`). `MmapFailed` отдаёт OS-причину через `Error::source()`.
- Формат: `DataError` (включая `InvalidValidity`/`TheoryWindowMismatch`; полный список — §4.2/error.rs).
- Вычисление: `EvalError::OutOfRange`.
- **B1:** `position/state` возвращают `Result`; вне validity — `OutOfRange`; `extrapolate()` — единственный явный обход; clamp нет.
- Время: `TimeError::NonFinite`.

---

## 10. Тесты

### 10.1. Контейнер (юнит-тесты `container.rs`, `octant-data/tests/{v2_container,schema6_rev3}.rs`)

- Валидный минимальный контейнер (1 секция, 1 терм) → parse/term read.
- Ошибки: короткий заголовок, неверные magic/версия/теория/frame/координаты/единицы/time_scale/kind/schema, endianness, `total_len != len`, границы `section_table`, переполнение `section_count`, выравнивание, несовпадение `term_len`, перекрытие, нарушение сортировки, дубликаты, выход диапазона термов за границы, несовпадение SHA256, границы метаданных, отсутствующее тело, несогласованная валидность, не-конечная/инвертированная валидность.
- LE-декодирование вручную сформированных байтов; fallback `as_slice` при невыравнивании/другом порядке байтов для `F64Array`/`I16Array`/`U16Array`; zero/strided `F64Array` (`is_zero`, логические `len`/`get`/`iter`, `as_slice() == None`, `as_bytes()`); `U16Array` индексы и их проверка.
- Schema-6, ревизия 3: zero-плоскости `ZERO_S`/`ZERO_C`/`ZERO_A`/`ZERO_B`/`ZERO_CAL_B`, `INTERLEAVED_SC` (пары `[S_i,C_i]`, `c_off = 0`), `args_count` 1..=65536 (`BadSharedArgumentCount`), полностью нулевые секции структурно допустимы, отклонение ревизий 1/2 (`UnsupportedVersion`/`UnsupportedBankVersion`).
- Fuzz-lite: все префиксы валидного файла не паникуют; случайные байты → `DataError`.
- SHA-256 с известным ответом (known-answer, `sha2`).

### 10.2. Оракул (`octant-tests/tests/oracle.rs`)

- `vsop87.chk`: 500 блоков; 80 version-0 пропущены; 420 A–E сверены (A 90, B/C/D 80, E 90).
- Загружает `vsop87{a..e}.octant`; для каждой версии — `Dataset::from_bytes`.
- Сравнивает 3 позиции + 3 скорости; допуск `1e-8` AU/рад и `5e-10` AU/день (рад/день).
- Проверяет покрытие всех тел/эпох, включая EMB (A) и Sun (E).
- **B1:** на границах validity — Ok; за границей — `EvalError::OutOfRange`; `extrapolate()` — считает.
- **B2:** EMB/Солнце — полноценные (first-class) тела, не пропущены в оракуле.

### 10.3. Согласованность (`tests/consistency.rs`)

- A↔B (J2000): Cartesian→Spherical, 8 тел × 10 эпох; долгота через `atan2(sin Δ, cos Δ)`.
- C↔D (эклиптика даты).
- A↔E: `E(body) − E(Sun) ≈ A(body)` для 8 планет (позиции и скорости).
- EMB (A) не имеет пары в B/C/D; проверяется оракулом/собственной выборкой.
- Допуск `1e-9`.

### 10.3a. Доступ к плоскостям schema-6 (`tests/batch.rs`, `boundaries.rs`)

- `Dataset::from_bytes` отвергает банки не per-term, ненулевой `S`
  (логический `ZERO_S` или явные нули допустимы), `time_unit != millennium`,
  чужой `bank_mode` и неверную ревизию банка; `ZERO_C`-секция даёт нулевой
  вклад без вызова ядра.
- `F64Array::as_slice` fast path (выровненные little-endian данные) и
  стековый decode (невыровненный контейнер) дают одну серию; тест
  `unaligned_container_matches_aligned` сверяет их с допуском `1e-12` AU /
  `1e-14` AU/сут.
- `boundaries.rs` вычисляет `alpha = 0` сумму при `T = 0` прямо из плоскостей
  `C`/`phi0`, независимо от evaluator.
- Отдельного предвычисленного кэша нет; `as_slice` в `container.rs` —
  единственный zero-copy путь (три allow). Zero-плоскости не читаются и в
  диапазоны/сканирование не входят.

### 10.4. Производная (`tests/consistency.rs`, проверка непрерывности)

- `state.velocity` vs центральная разность `position(T±h)` (analytic-versus-central-difference continuity probe); допуск `1e-9 + 1e-6·|v|`, наблюдённый максимум `8.9e-9`.
- alpha=0 и alpha=1 покрыты оракулом/границами.

### 10.5. `xtask`

- Парсер: valid/invalid fixed-width, count, alpha/coord, не-ASCII, дубли, обрезанные строки.
- **A=sqrt(S²+K²)**, B/C по мультипликаторам; сортировка |S|+|K|; EMB/Sun mapping.
- Converter: golden bytes маленького fixture; offsets/alignment; SHA256.
- `check`: испорченный raw/bin → ошибка; повторный `convert` байт-в-байт.

### 10.6. Безопасность/загрузчик (`octant-tests/tests/loader.rs`, `octant-*/tests/file_env.rs`, `file_verify.rs`)

- `DataRoot` path allowlist: `..`, absolute escape, symlink, чужое расширение → `LoadError`.
- `OCTANT_*_FILE` confinement: внутри `OCTANT_DATA_DIR` открывается; outside/`..` → `PathNotAllowed`; symlink → `SymlinkNotAllowed`; explicit path без `OCTANT_DATA_DIR` → `DataDirRequiredForExplicitPath`.
- fstat/TOCTOU: подмена/изменение размера между open и map → `SizeChanged`/`ConcurrentModification` (в тестируемом окне).
- mmap read-only; API не даёт записи.
- Обрезанный/изменённый файл → `DataError`/`LoadError`, не паника.
- `File::open` (mmap) и `File::open_copy` (optional copy-fallback) дают одинаковые результаты.
- Copy fallback (feature) — те же результаты; off by default.
- `OutOfRange` на границах и вне; `extrapolate()` явно.
- `unsafe` audit: allow'ы в `octant-data/src/mmap.rs` (1),
  `octant-data/src/container.rs` (3: `F64Array`/`I16Array`/`U16Array::as_slice`)
  и `octant-series/src/sincos/x86.rs` (1).
- Windows final-component TOCTOU не тестируется (документированный residual); SIGBUS не тестируется разрушающе; оба документированы.

### 10.7. Матрица фич / no_std

- `cargo test --workspace --all-features`.
- `-p octant --no-default-features`.
- `-p octant-series --no-default-features --target thumbv7em-none-eabihf` (без `libm`).
- `-p octant-vsop87 --no-default-features --features vsop87a --target thumbv7em-none-eabihf` (без `libm`).
- `-p octant --no-default-features --features vsop87a --target thumbv7em-none-eabihf` (без `libm`).
- `-p octant --no-default-features --features libm,vsop87a --target thumbv7em-none-eabihf`.
- `-p octant --no-default-features --features std,vsop87a` (без mmap; `Dataset::from_bytes`).
- `-p octant --no-default-features --features mmap,vsop87a`.
- `-p octant --no-default-features --features mmap,copy-fallback,vsop87a`.
- Каждый вариант отдельно; `-p octant-data --no-default-features`.
- `cargo test -p octant-vsop87 --no-default-features --features libm,vsop87a --test libm_smoke`.
- `octant-elp2000`/`octant-planetary` в `no_std` — только с `libm`.
- MSRV 1.85.

### 10.8. Документация

- `cargo test --doc --workspace --all-features`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features`.
- Документация: спецификация контейнера, mmap/пути/SIGBUS, no_std `&[u8]`, переменные окружения/пути, OutOfRange/extrapolate, лицензирование NOTICE.

---

## 11. Бенчмарки

`crates/octant-tests/benches/eval.rs`, `criterion`, `harness = false`, `required-features = ["std", "mmap"]`.

- Открытие `MmapStore` + `Dataset::from_bytes` (SHA256/валидация) — однократно.
- `a/earth/position`, `a/earth/state`.
- `a/all_bodies/state` (9), `d/all_bodies/state` (8), `e/all_bodies/state` (9).
- `b/earth/state`, `d/earth/state`.
- Эпохи J2000, +1000, −2000.
- `Throughput::Elements(term_count)`.
- `black_box`.
- mmap против опциональной загрузки копии; стоимость SHA256.
- no_std/libm — опционально.
- `benches/eval.rs` читает schema-6 плоскости на месте; отдельного
  предвычисленного бенча нет.

CI: `cargo bench --no-run`.

---

## 12. CI

Workflow: `.github/workflows/ci.yml`, `permissions: contents: read`.

1. `fmt` — `cargo fmt --all -- --check` + `xtask`.
2. `clippy` — `cargo clippy --workspace --all-targets --all-features -- -D warnings`.
3. `test` — `cargo test --workspace --all-features` + `xtask`.
4. `docs` — rustdoc `-D warnings`.
5. `data` — `cargo xtask check` + `git diff --exit-code`.
6. `package` — детерминированный `octant-data-v3.tar.zst` + загрузка артефакта.
7. `feature-matrix` — std/no_std, mmap, copy-fallback, smoke libm, portable/force-scalar, эталон planetary.
8. `no-std` — `thumbv7em-none-eabihf`: `octant-data`, `octant-series` и `octant`/`octant-vsop87` без `libm`; ELP/planetary с `libm`; mixed facade с `libm`.
9. `msrv` — 1.85.
10. `benches` — `cargo bench --no-run`.
11. `package-size` — `./scripts/check-crate-contents.sh`; raw/`.octant` не в `.crate`.
12. `unsafe-audit` — allow'ы только в трёх файлах: `octant-data/src/mmap.rs` (1), `octant-data/src/container.rs` (3: `F64Array`/`I16Array`/`U16Array::as_slice`), `octant-series/src/sincos/x86.rs` (1); `unsafe {`-блоки вне них запрещены.
13. `generated-constants` — `scripts/gen_sincos.py` byte-for-byte.
14. `perf-gate` — non-blocking `tests/perf.rs`.

---

## 13. Будущее расширение и дорожная карта

### 13.1. Зафиксированный порядок дорожной карты

1. **v0.1 — VSOP87 A–E.** Самодостаточен; no_std/`&[u8]`; mmap.
2. **v0.2 — ELP2000-82B.** IMCCE, 36 официальных файлов, 37 872 терма; контейнер schema-6 ревизии 3; Луна; arcsec/km; аргументы D,l′,l,F + планетные; главные аргументы до t^4, возмущения t^0..t^1, амплитуда t^0..t^2.
3. **v0.3 — VSOP2013 + VSOP2010 + TOP2013 + TOP2010.** Один крейт `octant-planetary`, schema-6 ревизии 3, linear per-term (реализовано); официальные `.dat` — **fetch-only**, в репозиторий/архив не входят.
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
  - `term_schema = 6`, ревизия 3 (реализовано, v0.3): 192-байтный `OCTBANK3`
    (`bank_version = 3`) с одной таблицей `(φ0, φ1)` на тело, `u16`
    индексами, `ZERO_S` или `INTERLEAVED_SC`, и сортировкой термов по индексу.
- ELP использует schema-6 ревизии 3 (§5.8): главная проблема в многоаргументном
  `bank_mode = 3` (`ZERO_B|ZERO_CAL_B`, `cal.b = 0`, partials применяются),
  возмущения — в линейном per-term `bank_mode = 2` (`S = A`, `ZERO_C`,
  `phi0 = B + Σ m_j·c_j0`, `phi1 = Σ m_j·c_j1`, период не хранится). Файл —
  `data/elp82b/octant/elp82b.octant`, 1 134 976 B; evaluator читает его
  напрямую.
- VSOP87 в поставляемых данных — schema-6 ревизии 3, linear per-term
  (`bank_mode = 2`, `ZERO_S`, `time_unit = 1`); конвертер `xtask vsop87
  convert6/check6`, он же `cargo xtask convert/check`, пишет
  `data/vsop87/octant/` (5 296 256 B).
- `term_schema`/`term_size` — точка расширения; неизвестная схема → `DataError::UnsupportedTermSchema`; неподдерживаемая ревизия банка → `DataError::UnsupportedBankVersion`.
- **B9:** спецификация парсинга официальных `.dat` VSOP2013/TOP2013 — **v0.3**, VSOP2010/TOP2010 — **v0.4**. В v0.2 — только ELP82B; в v0.1 — только VSOP87.

### 13.3. ELP2000-82B (v0.2)

- Источник: IMCCE `https://ftp.imcce.fr/pub/ephem/moon/elp82b/`; 36 файлов + README + `elp82b.ps` + Fortran/тесты. CDS VI/79 недоступен/редиректит; IMCCE — рабочий источник.
- Данные: 36 серий; главная проблема + фигура Земли + планетные возмущения + приливы + фигура Луны + релятивистские эффекты + эксцентриситет Солнца. Единицы: arcsec (λ, β), км (r). Пуассон-серии.
- **Порядок аргументов в файлах: D, l′, l, F** (подтверждено ELP1/ELP2); не D,F,l,l′ из README. Базис 13 аргументов: `D, lp, l, F, Me, Ve, EM, Ma, Ju, Sa, Ur, Ne, zeta`.
- **Степени разделены:** `t_power` (амплитуда) — `t^0..t^2`; `arg_max_power` (полином аргументов) — main до `t^4`, возмущения `t^0..t^1`; `t^3` в ELP82B нет.
- **Раскладки:** A (ELP1–3) 99 символов; B (ELP4–9, 22–36) 45; C (ELP10–21) 63. Всего **37 872 терма**.
- **Калибровка главной проблемы:** сырая амплитуда требует калибровки по официальному Fortran/PS. Официальные значения (таблица G/H, проверено компиляцией `ELP82B_1`): `22639.55″ → 22639.585779999783″`, `385000.52719 км → 385000.5289868033 км`, `-20905.32206 км → -20905.35504324328 км`. Исследовательские примеры `22639.38868`/`385000.518662` ошибочны (DELG применён к столбцу производной по `e`). В контейнере — `cal.b` (логический ноль через `ZERO_CAL_B`, т.е. 0.0) и `cal.partials` (DELNU/DELNP/DELG/DELE/DELEP; `B2=dA/dDELG`, `B3=dA/dDELE`, `B4=dA/dDELEP`, `-2A·DELNU/3` для всех термов ELP3), `B` хранится как `ZERO_B`; `A` остаётся сырой, partials продолжают применяться.
- **Третья числовая колонка B/C** — период в годах; официальный Fortran её не читает. В schema-6 linear bank периода нет: конвертер проверяет `2π/|phi1|` против опубликованного значения, в контейнер период не пишется.
- Контейнер: `theory_id=10`, `body_id=Moon (12)`, `frame=GeocentricEclipticJ2000`, `coordinates=LBR`, `units=ArcsecKm`, `time_scale=TDB`; банк секций/термов schema-6 rev3 (см. §5.3–5.4); `arg_set=1`, `param_set=1`; флаги главной проблемы `MULTI_ARG|HAS_COEFS|HAS_CAL|ZERO_B|ZERO_CAL_B`, линейные флаги `LINEAR|PER_TERM_PHI|ZERO_C`.
- Конвертер `xtask`: 36 файлов → `elp82b.octant` + манифест; строгий парсер раскладок A/B/C (`4i3/5i3/11i3`) + фаза/амплитуда/коэффициенты; проверка `arg_ids`, `A/cal`, `B1..B6`, `t_power`, `arg_max_power`, `period_years`, сортировка/диапазоны; **фаза ELP82B в градусах → радианы**; arcsec/km сохраняются; исходный текст — происхождение (provenance).
- API (**реализовано в v0.2**, подробности — [`elp2000.md`](elp2000.md)):
  ```rust
  // octant-elp2000
  pub struct Elp82b<'a> { /* Container + schema-6 rev3 checks + multi-arg/linear banks + kernels */ }
  impl Elp82b<'a> {
      pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DataError>;
      pub fn from_store<S: DataStore + ?Sized>(store: &'a S) -> Result<Self, DataError>;
      pub fn state(&self, time: JulianDate<Tdb>) -> Result<LunarState, EvalError>;
      pub fn state_cartesian(&self, time: JulianDate<Tdb>) -> Result<LunarCartesianState, EvalError>;
      pub fn state_batch(&self, times: &[JulianDate<Tdb>], out: &mut [LunarState]) -> Result<(), EvalError>;
      pub fn extrapolate(&self) -> Extrapolating<'_>;
      pub fn validity(&self) -> Option<(f64, f64)>; // всегда Some: окно из контейнера
  }
  ```
  `LunarState`/`LunarCartesianState` — локальные для теории типы с явными единицами (arcsec/км и км; км/сут); **не** выдавать молча `Cartesian` в а.е. `EvalError::{OutOfRange, LengthMismatch}`; ядро AVX2+FMA с `force-scalar`/`simd`/`parallel`; линейные фазы уже в контейнере, вычислитель вызывает `KernelSet::linear_phase`.
- Валидность — из официального notice ELP2000-82B; в v0.2 заполнить и документировать (исторические времена).
- Лицензирование: официальные данные IMCCE; явной лицензии нет — не предполагать public domain автоматически; **вендорить только данные, не Fortran/бинарники**; `NOTICE`/`PROVENANCE`, атрибуция; запрос в IMCCE; код MIT/Apache.

### 13.4. ELP/MPP02 (v0.5, будущее, только официальный источник)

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
  `Mpp02Model` — параметр вычисления; DE405/DE406 в источнике — одна посадка, но API различает; `param_set` в секции фиксирует 2/3/4 при предвычислении.
- `theory_id=11`, `body_id=Moon (12)`; тот же schema-6 rev3 container.
- Лицензирование: официальный источник; статус проверить; зеркало GPL-3.0 не перелицензировать и не поставлять.

### 13.5. VSOP2013/TOP2013 (v0.3) и VSOP2010/TOP2010 (v0.4)

- Официальные `.dat` — текст (см. §1.9); mmap текста + parser; опционально compact cache в `.octant`.
- Объёмы: VSOP2010 ~280 МБ, VSOP2013 solution ~290 МБ (+ ephemerides ~392 МБ/файл — не для библиотеки), TOP2010 ~58 МБ, TOP2013 ~68 МБ.
- `octant-data-v3.tar.zst` содержит только VSOP87 и ELP2000-82B. VSOP/TOP
  остаются **только для загрузки** и в архив не входят: `scripts/fetch-planetary-data.sh`
  + `cargo xtask planetary convert` пишут во внешний каталог; конвертер
  отказывается писать в репозиторий.
- Не встраивать в `.crate`/бинарник; `octant-data` только loader.
- API в будущем:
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
- ELP/MPP02 и ELP82B — геоцентрическая эклиптика; JPL DE — SPK; отдельные загрузчики, та же безопасность mmap/контрольных сумм/путей.

### 13.6. Что не добавляем в v0.1

- Общий `trait Ephemeris`/`Body`/`DataSource` в core.
- Глобальный Body enum (только numeric `body_id` + локальные enum-ы).
- Runtime-реестр/плагины.
- Сеть из библиотеки.
- Встраивание данных.
- `Elliptic`/`LunarState` в core (появятся с соответствующими теориями).
- Полезная нагрузка ELP82B/MPP02 в v0.1.
- Спецификацию `.dat` 2010/2013 (v0.3/v0.4).

---

## 14. Риски и компромиссы

| Риск | Влияние | Мера |
|---|---|---|
| Данные обязательны во runtime | без файла нет расчёта | `LoadError`, env/path, data archive, docs |
| Поставка данных vs crates.io | 27 МБ raw + 6.4 МБ bin | архив данных/release; `.crate` без данных; CI контроля размера пакета |
| mmap на экзотических платформах | нет `MmapStore` | `mmap` feature; optional `copy-fallback`; no_std slice |
| mmap SIGBUS/изменение файла | падение/мусор | только чтение, fstat/TOCTOU, контрольная сумма, неизменяемый каталог данных; риск документирован |
| Path traversal/symlink | чтение чужого файла | `DataRoot`, allowlist путей, ограничение env-путей корнем, `O_NOFOLLOW`/проверка reparse; остаточный риск Windows |
| Три файла / пять unsafe-allow | аудит | `deny(unsafe_code)`+`forbid`, allow counts 1/3/1 в `mmap.rs`/`container.rs`/`sincos/x86.rs`, CI audit |
| SHA256 больших файлов | стоимость старта | в v0.1 полный; в будущем проверки заголовка/по секциям |
| Неверный `theory_id`/`body_id` | чужие данные | numeric registry + semantic checks |
| `OutOfRange` строг | нельзя считать вне | `extrapolate()`; validity в manifest; no clamp |
| 208 823 терма × 24 B | 5 296 256 B ≈ 5.05 MiB | f64 LE плоскости `C/phi0/phi1`, `S` — `ZERO_S` без байтов; сжатие/f32 — отдельное решение |
| Формат эволюционирует | старые файлы | magic/версия/schema/term_size; неизвестное → ошибка |
| VSOP2010/2013 `.dat` — текст | неверная предпосылка | v0.3/v0.4 spec; binary variant — по spec |
| ELP82B: 36 разнородных файлов, layouts 99/45/63 | сложность конвертера | manifest по группам ELP1–3/4–9/10–21/22–33/34–36; 37 872 терма; golden tests |
| ELP82B: порядок D,l′,l,F | неверная интерпретация | arg_ids в этом порядке; подтверждено ELP1/ELP2; не брать D,F,l,l′ из README |
| ELP82B main calibration | неверные амплитуды | `cal {b, partials}`; процедура из официального Fortran/PS; примеры 22639.55→22639.38868, 385000.52719→385000.518662 |
| ELP82B third numeric column (period) | потеря/путаница | `has_period`/`period_years` optional; Fortran не читает |
| ELP82B t_power vs arg_max_power | неверные степени | раздельные поля: t_power 0..2; arg_max_power для главной проблемы 4, для возмущений 1; t^3 нет |
| ELP82B: нет явной лицензии | правовая неопределённость | NOTICE/PROVENANCE, вендорить только данные, запрос в IMCCE; не предполагать public domain |
| MPP02: официальный SYRTE недоступен | блокировка v0.5 | ждать официальный источник; mirror только validation |
| MPP02 mirror GPL-3.0 | заражение лицензии | не копировать данные/код; только сверка результатов |
| ELP arcsec/km vs AU/rad | путаница единиц | `LunarState` с явными единицами; не выдавать молча `Cartesian` AU |
| term_schema / variable term_size | ошибки парсинга | строгая формула `align8(2*arg_count+16+8*coef_count)`; bounds/fuzz |
| Сортировка | неверный порядок | VSOP87: проверять неубывание |S|+|K|; сохранять порядок; planetary shared-linear: стабильная сортировка термов по индексу аргумента (таблица и порядок секций не меняются) |
| A=sqrt(S²+K²) rounding | ложные ошибки | tolerance; B/C validation |
| EMB/Sun validity | нет p0 | conservative ±4000; docs |
| VSOP87, общественное достояние без лицензии | юридическая неопределённость | NOTICE, атрибуция, не перелицензировать; риск зафиксирован |
| ELP82B/MPP02 лицензии не подтверждены | правовая неопределённость | отдельный статус/происхождение; не предполагать общественное достояние; MPP02 только официальный источник |
| Будущие сотни МБ | RAM/диск | внешний архив, mmap/lazy, контрольные суммы |
| Преждевременная абстракция | сложность | только container/store; без Ephemeris trait |

---

## 15. Порядок реализации и критерии готовности (DoD)

1. Workspace, лицензии/NOTICE, `octant-core`, тесты времени/координат.
2. `octant-data`: `DataStore`/`DataRoot`/`MmapStore` (разрешение mmap + три разрешения `as_slice`), опциональный `CopyStore`, `DataError`/`LoadError`, SHA-256 (`sha2`), парсер контейнера, ID, allowlist путей/fstat.
2a. `octant-series`: общие SIMD `sin`/`cos`-ядра (один unsafe-модуль), runtime dispatch; `octant-vsop87`/`octant-elp2000`/`octant-planetary` используют их и не содержат `unsafe`.
3. `xtask`: манифест, парсер, валидация `A=sqrt(S²+K²)`/B/C, конвертер, `manifest.toml`, `check`; синтетические тесты формата.
4. `octant-vsop87`: semantic dataset, eval `&[u8]`, модуль A; oracle A.
5. B–E, матрица фич, оракул 420/420 (EMB/Солнце), согласованность/производная, OutOfRange/extrapolate.
6. Фасад `octant`, документация, no_std/libm, безопасность mmap/путей, архив данных.
7. Бенчмарки, CI, `cargo xtask check`, security audit.
8. v0.2 ELP2000-82B: отдельный крейт, schema-6 rev3 container; 36 файлов IMCCE; Moon.
9. v0.3 VSOP2013+TOP2013; v0.4 VSOP2010+TOP2010; v0.5 ELP/MPP02 только официальный источник; v0.6 JPL DE.

DoD v0.1:

- [ ] `cargo fmt --all -- --check`.
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings`.
- [ ] `cargo test --workspace --all-features`: oracle 420/420, 80 version-0 пропущены, format/consistency/derivative/security зелёные.
- [ ] `cargo test` с libm-путём.
- [ ] no_std build `thumbv7em-none-eabihf`: `octant-series`/`octant-vsop87` без `libm`; ELP/planetary с `libm`.
- [ ] std без mmap и с mmap; optional copy-fallback.
- [ ] `cargo xtask check` + `git diff --exit-code`: raw→`.octant`/manifest байт-в-байт; SHA256/структура сходятся.
- [ ] `cargo doc` без warnings.
- [ ] package-size: raw/`.octant` не в `.crate`.
- [ ] unsafe audit: три файла / пять allow — `octant-data/src/mmap.rs` (1), `octant-data/src/container.rs` (3) и `octant-series/src/sincos/x86.rs` (1).
- [ ] `NOTICE`/`PROVENANCE` с атрибуцией; данные не перелицензированы.
- [ ] Нет `TODO`/заглушек/отладочных принтов.
- [ ] Коммиты Conventional Commits на русском.

---

## 16. Открытые вопросы

1. **`theory_id` на вариант** (VSOP87A..E = 1..5) против family+поле `variant`. Выбран per-variant: проще, однозначнее, feature-gated файлы. Если нужен один файл на семейство — добавить `variant` в заголовок/секцию и пересмотреть ID.
2. **Validity EMB/Sun:** p0 не опубликован; консервативно ±4000 лет; при желании — separate metadata.
3. **Размер 5 296 256 B ≈ 5.05 MiB:** следствие 208 823 × 24 B (три `f64`-плоскости `C/phi0/phi1` после `ZERO_S`, плюс 192-байтные банки и выравнивание) и f64 LE. Жёсткий лимит потребует f32/квантования/сжатия — отдельное решение.
4. **B9:** формат `.dat` 2013 — v0.3, 2010 — v0.4; ELP82B — v0.2; в v0.1 только VSOP87.
5. **Юридический статус VSOP87:** пользователь решил считать его общественным достоянием (public domain); явной лицензии нет; NOTICE/риск зафиксированы; не перелицензировать.
6. **ELP82B (v0.2):** точная validity из notice; калибровочная процедура главной проблемы — из официального Fortran/PS (не угадывать); статус лицензии IMCCE проверить; вендорить только данные, не Fortran/бинарники; не предполагать общественное достояние автоматически.
7. **ELP/MPP02 (v0.5):** официальный SYRTE/IMCCE должен быть доступен; зеркало GPL-3.0 — только проверка. Параметры LLR/DE405/DE406; DE405/DE406 в источнике — одна посадка, API различает; 35 901 терм, 13 аргументов.
