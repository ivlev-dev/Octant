# Octant — архитектура

Статус: архитектурный документ текущего рабочего дерева. Формат данных —
универсальный `.octant` v4 (`format_version = 4`, `term_schema = 8`):
аналитический банк `OCTBANK4` (`bank_kind = 1`, `bank_version = 4`) и
численный банк `OCTNUM4` (`bank_kind = 2`, `bank_version = 4`). Release-архив
— `octant-data-v4.tar.zst` (VSOP87 + ELP2000-82B). VSOP2013/VSOP2010/TOP2013/
TOP2010 и JPL DE/SPK — fetch-only, в репозиторий и архив не входят.

Ключевые решения:

- **B1:** по умолчанию `position/state -> Result`, вне validity —
  `EvalError::OutOfRange`; экстраполяция только явным `extrapolate()` (для
  аналитических теорий). В численных `octant-spk`/`octant-jpl` экстраполяции
  нет. Clamp отсутствует.
- **B2:** EMB (A) и Sun (E) — first-class тела.
- **B6/B7:** mmap везде; core/теории `forbid(unsafe_code)`; `octant-data` и
  `octant-series` — `deny(unsafe_code)` с аудированной allowlist; checksum,
  fstat/TOCTOU, read-only, path allowlist; опциональный copy-fallback; явные
  `OCTANT_*_FILE` требуют `OCTANT_DATA_DIR` и confined внутри него.
- **B8:** отдельный data-архив `tar.zst` + manifest + `SHA256SUMS`; данные не
  входят в `.crate`.
- **Universal v4:** один контейнер для аналитических и численных эфемерид;
  аналитический payload/flags/плоскости совпадают с прежней schema-6 rev3
  (изменились magic/version/секция/term_schema), численный добавлен как
  `OCTNUM4` (7 encoding, SPK-типы 1/2/3/5/8/9/12/13/14/15/17/18/19/20/21).
  Старые v1..v3 и `OCTBANK3`/`OCTCHEB1` удалены (явные typed errors).
- **Generic numerical:** `octant-spk` — общий граф-читатель `OCTNUM4` с
  произвольными `Target(i32)`/`Center(i32)`, прямыми/обратными рёбрами,
  `preferred`/priority/series, покрытием, батчами, `Workspace`, SIMD
  Chebyshev; `octant-jpl` — DE-фасад (Body, AU/AU-day и km/km-s).
- **Streaming converter:** `xtask spk convert` (алиас `jpl convert`) читает
  DAF/SPK входы через mmap, pass-1 планирование, слияние `(target, center)` в
  `BTreeMap`, поздний приоритет, half-open интервалы, атомарная запись с
  инкрементальным SHA-256; RAM не зависит от размера входа.
- **Unsafe:** 3 файла / 5 `#[allow(unsafe_code)]` в крейтах + 1 отдельный
  allow в `xtask/src/spk/mmap.rs` (mmap SPK-входов); CI `unsafe-audit` пинит
  оба списка.

---

## 1. Workspace и крейты

```
Octant/
├── Cargo.toml / Cargo.lock / rust-toolchain.toml / rustfmt.toml
├── README.md, CHANGELOG.md, NOTICE, LICENSE-MIT, LICENSE-APACHE
├── THREAT_MODEL.md, SECURITY.md, docs/, fuzz/, scripts/, dist/
├── data/
│   ├── vsop87/                 # raw byte-exact + octant/ (v4, OCTBANK4)
│   └── elp82b/                 # raw byte-exact + octant/ (v4, OCTBANK4)
├── crates/
│   ├── octant-core/            # время, координаты, Frame, State, ошибки
│   ├── octant-data/            # контейнер v4, OCTBANK4/OCTNUM4/OCTIDX1, DataRoot, Verify
│   ├── octant-series/          # sin/cos + Chebyshev SIMD-ядра (x86.rs, chebyshev.rs)
│   ├── octant-vsop87/          # VSOP87 A–E
│   ├── octant-elp2000/         # ELP2000-82B
│   ├── octant-planetary/       # VSOP2013/2010, TOP2013/2010 (fetch-only данные)
│   ├── octant-spk/             # generic численный OCTNUM4 reader/evaluator
│   ├── octant-jpl/             # DE-фасад над octant-spk
│   ├── octant/                 # фасад; features spk/jpl опциональны
│   ├── octant-tests/           # интеграционные тесты и бенчмарки
│   └── (xtask — отдельный workspace, publish = false)
└── xtask/
    └── src/
        ├── main.rs, config.rs, container4.rs, dump.rs, inputs.rs, parse.rs,
        │   sha256.rs, spec.rs, sums.rs, validate.rs
        ├── vsop87/, elp82b/, planetary/
        └── spk/{mod.rs, daf.rs, convert.rs, mmap.rs, tests.rs}
```

Граф зависимостей:

```
octant (facade)
 ├─ octant-vsop87 ── octant-data ── octant-core
 │        │               └── sha2, libc(unix), memmap2(mmap), rayon(parallel)
 │        └── octant-series ── octant-core (+ libm опц.)
 ├─ octant-elp2000 ── octant-data, octant-series
 ├─ octant-planetary ── octant-data, octant-series
 ├─ octant-spk ── octant-data, octant-series
 ├─ octant-jpl ── octant-spk
 ├─ octant-elp2000? / octant-planetary? / octant-spk? / octant-jpl?
 └─ octant-system
```

`octant-core` не имеет зависимостей. Теории не зависят друг от друга;
`octant-spk`/`octant-jpl` не зависят от аналитических теорий. `xtask` —
отдельный workspace с `memmap2 = "=0.9.12"` (mmap SPK-входов), не публикуется
и может собираться до появления библиотечных крейтов.

### 1.1. Public API (сводно)

- `octant-core`: `JulianDate<Tdb>`, `Cartesian`, `Spherical`, `State<C>`,
  `Frame`, `AU_KM`, `JD_J2000`, `TimeError`.
- `octant-data`: `Container::parse(bytes, Verify)`, `Header`, `Section`,
  `Schema6Bank`/`Schema6View`, `LinearView`, `MultiArgView`, `NumericBank`,
  `UniformRecord`, `ChebTableRecord`, `StatePlanes`, `ContainerIndex`,
  `F64Array`/`I16Array`/`U16Array`, `DataStore`, `DataRoot::new`/
  `new_numeric`/`from_env`, `Store`, `MmapStore`, `CopyStore`, `Verify`,
  `DataError`, `LoadError`, `sha256`, `verify_sha256`.
- `octant-vsop87`: варианты `a`..`e`, `Body`, `Dataset` (`position`, `state`,
  `states_into`, `states_for_bodies_into`, `validity`, `extrapolate`), `File`.
- `octant-elp2000`: `Elp82b` (`state`, `state_cartesian`, `state_batch`,
  `validity`, `extrapolate`, audit `series`), `File`, `LunarState`,
  `LunarCartesianState`.
- `octant-planetary`: `Planetary` (`state`, `state_with`, `state_xyz`,
  `state_icrf`, `elements`, батчи, `validity(body)`, `extrapolate`),
  `Strategy::{Shared, Dense}`, `Theory`, `Body`, `Workspace`, `File`.
- `octant-spk`: `Target`, `Center`, `SSB`, `Ephemeris` (`state_km*`,
  `state_au*`, батчи, `states_many*`, `coverage`, `validity`, `segments`,
  `path*`, `paths`), `Workspace`, `File`, `Query`, `QueryEt`, `SegmentInfo`,
  `PathStep`, `PathEdge`, `EvalError`.
- `octant-jpl`: `Body`, `Ephemeris` (AU/AU-day и km/km-s, bary/helio/geo,
  батчи, `coverage(body)`, `validity`, `segments`, `container`, `spk`), `File`,
  `EvalError`; реэкспорт `octant_spk` как `spk`, типов `Target`/`Center`/`SSB`/
  `Query`/`Workspace`.
- `octant::system`: `System::new().with_planetary(...).with_moon(...)`,
  `Target`, `SystemState`, `SystemUnits`, `SystemBatch`,
  `Parallelism::{Auto, Sequential, Dates, Targets, Both}`.
- `octant`: `DataRoot`, `Verify`, `JulianDate`, `Tdb`, `Frame`, `State`,
  `Vsop87`, `vsop87`, `elp2000`, `planetary`, `system`, `spk` (feature `spk`),
  `jpl` (feature `jpl`).

---

## 2. `octant-data`: контейнер и загрузка

### 2.1. Формат v4 (подробно — [`container.md`](container.md))

- Header 128 B: magic `OCTANT\0\0`, `format_version = 4`, `header_len = 128`,
  `endianness = 0x01020304`, `flags` (bit 0 metadata, bit 1 index),
  `theory_id` (информативный), `total_len` (`% 64 == 0`), `section_table_offset
  = 128`, `section_table_len = 128 * section_count`, `section_count > 0`,
  `payload_sha256` (`bytes[128..total_len]`), `metadata_offset/len`,
  `index_offset/len`.
- Section 128 B: `body_id` (`0..=12`), `frame_scheme` (0 Octant / 1 NAIF),
  `coordinate_system`, `units`, `time_scale`, `kind`, `term_schema = 8`,
  `bank_kind` (1/2), `coordinate`, `frame_id: i32`, `validity_start/end`,
  `term_offset` (64-aligned), `term_len` (`% 64 == 0`), `term_count`,
  `target: i32`, `center: i32`, `series_id: u32`, `bank_mode: u16`, `alpha`,
  `time_unit`, `flags` (bit 0 alias, bit 1 preferred), аналитическое extension
  (`arg_count`..`cal_param_ids`). `term_size` удалён.
- Ключ сортировки:
  `(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`.
- Аналитические секции: `target = center = 0`, `frame_scheme = 0`,
  `time_unit` 1/2, `kind` 2/3, `bank_mode` 1..3; секции одного тела согласуют
  frame/coordinate/units/time_scale/validity.
- Численные секции: XYZ, `coordinate = 1`, `alpha = 0`, `time_unit = 3`
  (TDB-секунды от J2000), `kind` 4..8, `bank_mode = encoding`, `target !=
  center` (произвольные `i32`, включая отрицательные); extension нулевой;
  допускаются несколько банков на пару `(target, center)`.
- `OCTBANK4`: 192 B header, `bank_version = 4`, magic `OCTBANK4`, flags
  `0x1FFF` (LINEAR/MULTI_ARG/SHARED_TABLE/PER_TERM_PHI/HAS_COEFS/HAS_CAL/
  HAS_PERIOD/ZERO_S/ZERO_C/ZERO_A/ZERO_B/ZERO_CAL_B/INTERLEAVED_SC), planes,
  zero/stride `F64Array`, `u16` shared-индексы, shared table per body.
  Раскладка и payload идентичны schema-6 rev3.
- `OCTNUM4`: 256 B header, magic `OCTNUM4\0`, `bank_version = 4`,
  `encoding` 1..7, flags bits 0..8 (`UNIFORM_GRID`, `STORED_VELOCITY`,
  `DERIVED_VELOCITY`, `LAGRANGE`, `SPLIT_HERMITE`, `VELOCITY_ONLY`,
  `HAS_BLOCK_INDEX`, `NORMALIZED_KM`, `LAGRANGE18`), `target/center/priority`,
  `bank_len/record_count/data_off/data_len`, grid, counts, strides,
  descriptor/time-tags/index/aux offsets, `gm/dscale/tscale`.
- Кодировки: 1 `ChebUniformFixed` (SPK 2/3), 2 `ChebTable` (14), 3
  `ChebVelocity` (20), 4 `Tabular` (8/9/12/13/18/19-expanded), 5 `MDA` (1/21),
  6 `Kepler` (5), 7 `Elements` (15/17). Fixed-кодировки 1/3/5 пишутся
  компактно: `record_stride == payload` (кратно 8, без 64-байтного
  per-record padding), legacy padded-записи принимаются с нулевым хвостом;
  регионы/плоскости/`time_tags`/`aux` и конец банка остаются 64-выровненными.
- `OCTIDX1`: 64 B header + 32 B pair entries + 16 B edge entries;
  интервальный поиск пар с десятками тысяч банков.
- Metadata: опциональный blob (JSON у `spk convert`), не разбирается
  библиотекой.
- Legacy v1..v3 отклоняется с `UnsupportedVersion { found, supported: 4 }`,
  старые term schema / bank revision / numeric encoding — типизированными
  ошибками; fallback-ридера нет.

### 2.2. Валидация и параллелизм

Последовательный путь (все `no_std`, `std` без `parallel`, контейнеры < 2 MiB
или < 2 секций) allocation-free. Порядок проверок — `docs/container.md` §8:
header, bounds, per-section enum/frame/coordinate/validity/term bounds,
extension, банк (`OCTBANK4` или `OCTNUM4`: offsets/stride/descriptor/tags/
block index/aux/плоскости/finite/zero padding), cross-section checks
(непересечение term-диапазонов, shared-table ownership/equality, порядок
ключей, per-body metadata), `payload_sha256` (при `Verify::Payload`), хвост
< 64 B нулевой.

При `std` + `parallel` контейнеры `bytes.len() >= 2 MiB` и `section_count >= 2`
выполняют независимые per-section проверки (аналитические и численные банки)
на rayon-пуле; результаты собираются в порядке таблицы, cross-section проверки
остаются последовательными — первая ошибка совпадает с последовательным путём.
Если `section_count < 2 × threads` (мало больших секций), большие численные
record-банки (`ChebUniformFixed`, `ChebVelocity`, `MDA`, SoA `Tabular`, ≥ 1 MiB,
`threads > 1`) дополнительно делятся на чанки
(`validate_record_payloads_parallel` / `validate_finite_region_parallel`);
ошибка выбирает минимальный offset и даёт `CorruptSection` детерминированно.
Маленькие/последовательные/`no_std`/fuzz-входы остаются на прежнем
allocation-free цикле. `Verify::Payload` перекрывает SHA-256 и структурную
валидацию через `rayon::join`; структурная ошибка приоритетнее
`ChecksumMismatch`. Пул инициализируется лениво, размер — physical cores, с
уважением `RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS` и чужого пула. Параллельный
путь аллоцирует result-вектор (~42 КБ для VSOP2013), ограниченный результат
чанков (≤ `4 × threads`) и потоки пула; `Container` heap не владеет.

### 2.3. Загрузчики, env, лимиты

- `DataRoot::new` (аналитические загрузчики): лимит по умолчанию 128 MiB
  (`DEFAULT_MAX_FILE_SIZE`).
- `DataRoot::new_numeric` (`octant-spk`/`octant-jpl`): лимит 16 GiB
  (`DEFAULT_MAX_FILE_SIZE_NUMERIC`) для многогигабайтных DE.
- `OCTANT_MAX_FILE_SIZE` (байты) переопределяет лимит для обоих.
- `OCTANT_DATA_DIR` — canonical корень; `DataRoot::from_env` требуется явным
  `OCTANT_*_FILE` (иначе `DataDirRequiredForExplicitPath`).
- `OCTANT_VSOP87A_FILE`…`E`, `OCTANT_ELP82B_FILE`, `OCTANT_PLANETARY_FILE`,
  `OCTANT_SPK_FILE`, `OCTANT_JPL_FILE` (`OCTANT_SPK_FILE` приоритетнее
  `OCTANT_JPL_FILE` для численных загрузчиков; затем
  `OCTANT_DATA_DIR/jpl_de.octant`).
- Path allowlist: `vsop87a.octant`…`vsop87e.octant`, `elp82b.octant`,
  `vsop2013.octant`, `vsop2010.octant`, `top2013.octant`, `top2010.octant`,
  `jpl_de.octant`. Выходы из root → `PathNotAllowed`, symlink/reparse →
  `SymlinkNotAllowed`.
- Все загрузчики по умолчанию `Verify::Payload`; `*_with_verify(HeaderOnly)` —
  opt-in пропуск только SHA-256 с отложенным `verify_payload()`.
  Аналитические `File::dataset()` в `Payload`-режиме **один раз** парсят и
  валидируют `Container` и строят датасет из него (`from_container`),
  кэшируя исход `Ok`/`Err` в `OnceLock`; повторный `dataset()` при `Ok`
  переиспользует digest, но заново проходит структурный разбор, при `Err`
  возвращает кэшированную ошибку. `HeaderOnly` делает один `HeaderOnly`-parse;
  повторный `dataset()` на таком handle снова делает структурный parse
  (кэшируется только SHA-256). При конкурентном первом вызове возможен
  параллельный parse до установки `OnceLock` (корректность сохраняется);
  standalone `verify_payload()` не изменился. Численные
  `File::ephemeris()` (`octant-spk`/`octant-jpl`) парсят и валидируют контейнер
  один раз (`Ephemeris::from_container`) и кэшируют `Ok` (ошибка `parse` из
  этого пути не кэшируется, кэшированный `Err` возможен после
  `verify_payload()`); двойного парса в `Payload`-режиме нет.
- `MmapStore` — read-only mmap; `CopyStore` — опциональный `copy-fallback`.
  fstat/TOCTOU-снимки до/после open/map; Unix `O_NOFOLLOW`; Windows
  pre-open reparse check (финальная гонка — документированный residual).
- Ошибки: `DataError` (структурные и семантические варианты, включая новые
  `UnsupportedNumericEncoding`, `UnsupportedBankKind`, `CorruptIndex`,
  `CorruptSection`, `BadBankMode`, `BadBankFlags`, `BadTimeUnit`, ...),
  `LoadError` (`Io`, `Data`, `DataDirNotSet`, `DataDirRequiredForExplicitPath`,
  `FileNotFound`, `NotAFile`, `InvalidFileName`, `EmptyFile`, `PathNotAllowed`,
  `SymlinkNotAllowed`, `SizeChanged`, `ConcurrentModification`, `TooLarge`,
  `MmapFailed { path, source }`), `EvalError` теорий и `octant-spk`/`octant-jpl`.

---

## 3. `octant-series`: общие ядра

- `sincos/{mod,coeffs,portable,reference,x86}.rs`: собственные Remez
  `sin`/`cos` (1 ULP), редукция `π/2`, `Strategy::select` (`Avx2` → `Sse41`
  → `Scalar`; `Reference` при `NaN`/`|x| > LIMIT = 1e8`), `KernelSet`:
  `linear_phase`, `multi_arg_phase`, `sin_cos_batch`, `sin_cos_4dates`,
  `sum_terms_4dates` и single-date безопасные `sum_terms_1date_u16`/
  `sum_terms_1date_pairs`/`sum_terms_1date_sine`/`sum_terms_1date_cosine`
  (AVX2 `hadd_pd`+permute, SSE4.1/portable fallback, бит-в-бит со скаляром,
  векторная проверка индексов); `force-scalar` pins scalar, `simd` требует
  `std`.
- `sincos/chebyshev.rs`: `chebyshev_eval_4dates` (4 даты × 3 компоненты) и
  `chebyshev_eval_4queries` / `chebyshev_eval_4queries_state` (4 произвольных
  запроса) — AVX2+FMA с SSE4.1/скалярными fallback, safe-код (без новых
  `unsafe`), runtime dispatch через feature detection. Добавлены
  const-generic AVX2+FMA ядра `K = 1..16` с 3-компонентными вариантами
  (`chebyshev_eval_3comp_*`, 4 даты/4 запроса) и одноразовый runtime-dispatch
  `ChebKernel`.
- `x86.rs` — единственный SIMD `unsafe`-модуль воркспейса (1 allow).

---

## 4. Аналитические теории

### 4.1. VSOP87 (`octant-vsop87`)

- Варианты A–E, `theory_id` 1–5, 42 raw-файла, 726 секций, 208 823 терма,
  5 307 712 B v4 (payload банков без изменений).
- Секции `LINEAR | PER_TERM_PHI | ZERO_S`, `bank_mode = 2`, `time_unit = 1`
  (Julian millennium), плоскости `C`, `phi0`, `phi1` (24 B/терм; `S = 0`).
- `Dataset` кэширует `Container` и выбранный `KernelSet`; `state`/`position`
  используют zero-copy `F64Array::as_slice` на aligned little-endian или
  стековый decode (chunk 16, `TERM_CHUNK`); батчи `states_into` (4 даты/проход)
  и `states_for_bodies_into` (`parallel`).
- Точность: `vsop87.chk` 420/420; расхождения ядер — `≤5.7e-14 AU` (A/C/E),
  `≤1.6e-10 AU` на L B/D, `≤2.3e-13 AU/day`.

### 4.2. ELP2000-82B (`octant-elp2000`)

- `theory_id = 10`, Moon `body_id = 12`, frame 4 (geocentric ecliptic J2000),
  LBR, arcsec+km, `time_unit = 2`, 36 секций, 37 872 терма, 1 135 552 B.
- ELP1–3: multi-arg (`OCTBANK4`, `MULTI_ARG|HAS_COEFS|HAS_CAL|ZERO_B|
  ZERO_CAL_B`; `A`, `m`, `B1..B6`, 5 partials; `B`/`cal.b` — логические нули,
  partials применяются); ELP4–36: linear per-term (`LINEAR|PER_TERM_PHI|
  ZERO_C`; `S=A`, `phi0`, `phi1`).
- Калибровка Table G/H, точность Table H 5.241e-6 km; `state`/`state_cartesian`,
  `state_batch`, `SeriesAudit`, `extrapolate`.
- `no_std` требует `libm` (`sqrt`/`atan2`), аллокатор для подготовленных
  амплитуд/таблиц.

### 4.3. Планетарные теории (`octant-planetary`)

- VSOP2013/2010, TOP2013/2010: `theory_id` 6–9, эллиптические элементы →
  `ELLXYZ` → гелиоцентрические J2000 состояния; `state_icrf` — поворот к
  ICRF; `Strategy::Shared` (по умолчанию, `sin`/`cos` на уникальный аргумент)
  и `Dense`; `Workspace`; батчи по датам, 4-датная блокировка, optional
  `parallel`. Одиночный `Shared`-путь использует SIMD
  `KernelSet::sum_terms_1date_*` (AVX2/SSE4.1/portable, бит-в-бит со
  скаляром); `Dense`/4-датные/параллельные пути не тронуты. Загрузчик
  `File::dataset()` парсит `Container` один раз в `Payload`-режиме (см. §2.3).
- v4 контейнеры fetch-only (VSOP2013 52 411 520 B, VSOP2010 50 777 280 B,
  TOP2013 6 752 320 B, TOP2010 5 461 440 B; всего 115 402 560 B; 27 секций
  `ZERO_S`, 1 910 `INTERLEAVED_SC`).
- Валидность из секций + runtime `InvalidValidity`/`TheoryWindowMismatch`;
  `.ctl` worst 5.106e-11 (tol 5.198e-11), long-range 4.814e-9 au (tol 1e-8).

### 4.4. `octant::system`

Смешанные цели (планеты нескольких теорий + Луна) в date-major матрицу;
`Parallelism::{Auto, Sequential, Dates, Targets, Both}`; длинные серии (≥4
дат) используют 4-датный batch-путь; единицы нормализуются
`SystemState::to_cartesian_au()`; атомарная валидация длин/дат; см.
[`system.md`](system.md).

---

## 5. Численный конвейер: `octant-spk`, `octant-jpl`, `xtask spk`

### 5.1. `octant-spk`

- Читает только численные секции v4 (`bank_kind = 2`, canonical frame
  `frame_scheme = 0`, `frame_id = 5`, XYZ, km/km-s, TDB); отклоняет чужие
  frame/units/coordinate/time scale на этапе `Ephemeris::build`.
- Граф `(target, center)`: BFS с обратными рёбрами (обратный шаг вычитает
  состояние), произвольная глубина, отрицательные ID, обнаружение циклов;
  выбор банка при нескольких на паре — `preferred`, затем `priority`, затем
  `series_id`. Отсутствие пути — `MissingSegment`; вне покрытия —
  `OutOfRange`. При `build_graph` для графов ≤ 64 узлов предвычисляются
  all-pairs кратчайшие пути (для больших контейнеров — direct-edge fallback),
  есть компактный `FastPathCache` для коротких путей.
- `state_km`, `state_km_et`, `state_au`, `state_au_et` и `_with(Workspace)`;
  батчи `state_batch`/`state_et_batch`/`state_km_batch`/`state_km_et_batch`
  (проверяют длину, конечность времени, покрытие всех дат до записи);
  `states_many*` для произвольных `Query`/`QueryEt` (группы по 4 одинаковых
  `(target, center)` векторизуются). `Workspace` (растёт ~3–4 КБ) кэширует
  топологию пути/`FastPathCache`, tabular/MDA brackets, Hermite-план
  (обратные знаменатели) и Newton-коэффициенты, разобранную MDA-запись.
  Батчи/`states_many` имеют быстрые пути без BFS и повторной валидации.
  `path`/`path_et`/`paths` доступны при `std`.
- Evaluator'ы encoding 1..7 — портированные SPICE-алгоритмы
  (`SPKE01/05/08/09/12/13/14/15/17/18/19/20/21`), Clenshaw для Chebyshev,
  `LAGRANGE18` — boundary-truncated окно SPKR18/SPKR19; encoding 7 требует
  `std`/`libm`. Uniform Chebyshev читается через zero-copy `ChebFast`
  (предвычисленные offsets/step/inverse radius/records, O(1) индекс без
  `floor`/`while`; записи кратны 8, 64-байтного выравнивания записи не
  требуется); type 17 — через `EquinoctialFast`; плоскости читаются
  через `as_slice` вместо `get`.
- SIMD: uniform Chebyshev — O(1) индекс записи + const-generic AVX2+FMA
  Clenshaw `K = 1..16` и 3-компонентные 4-датные/4-запросные ядра (dispatch
  один раз через `ChebKernel`); `force-scalar` — portability fallback.
  Производительность и точность — [`benchmarks.md`](benchmarks.md) и
  [`jpl.md`](jpl.md).
- `File`: `OCTANT_SPK_FILE` → `OCTANT_JPL_FILE` → `OCTANT_DATA_DIR/
  jpl_de.octant`; default `Verify::Payload`; численный лимит 16 GiB;
  `ephemeris()` парсит один раз (`from_container`), кэширует `Ok` (кэш
  ошибки — только через `verify_payload()`).
- `EvalError::{Container, MissingSegment, OutOfRange, UnsupportedFrame,
  NonFiniteTime, LengthMismatch, UnsupportedEncoding, InvalidRecord}`.

### 5.2. `octant-jpl`

- `Body` (`Mercury`…`Pluto`, `Earth`, `Moon`, `Sun`, `Emb`,
  `*Barycenter`); `state*` (AU/AU-day) и `*_km*`; `state_helio*`,
  `state_geo*`, батчи; `coverage(body)`, `validity`, `segments`, `container`,
  `spk`.
- Планетные варианты используют сегмент планеты (`199`/`299`/`399`/`499`/…)
  при наличии, иначе барицентр; Earth `399←3←0`, Moon `301←3←0`; Солнце `10←0`.
  DE-ядра обычно хранят только барицентры гигантов/Плутона (разница до ~1754
  км у Плутона).
- `EvalError` — надмножество `octant-spk` с `body_id` и `UnsupportedBody`.
- `octant` фасад: `spk`/`jpl` выключены по умолчанию.

### 5.3. `xtask spk convert` (streaming)

1. `--raw <spk|dir>...` (каталог → отсортированные `*.bsp`), mmap read-only;
2. pass 1 — DAF summary directory (`ND=2, NI=6`, LE/BE), типы
   1/2/3/5/8/9/12/13/14/15/17/18/19/20/21, type 19 раскрывается в отдельные
   банки; type 4/6/7/10/16/unknown → `UnsupportedSpkType`;
3. фреймы: NAIF 1 identity, 17 ECLIPJ2000 (rotX 84381.448″), 1900017
   ECLIPJ2000_DE405 (rotX 84381.412″), пользовательские `--fixed-frame`;
   поворот коэффициентов/состояний (type 17 — RA/Dec полюса); MDA при
   не-identity → `UnsupportedFrameRotation`; динамические/body-fixed →
   `UnsupportedDynamicFrame` или `--skip-unsupported-frames` с записью в
   metadata;
4. `plan_banks`: слияние по `(target, center)`/раскладке в `BTreeMap`
   (O(n log n)), поздний вход приоритетнее, half-open интервалы, соседние
   границы сохраняются; `series_id` назначается per pair;
5. запись во временный файл: header placeholder → таблица секций → банки
   (64-aligned) → metadata JSON → padding до 64; payload форматируется в
   4 MiB staging-буферы, выделенный worker пишет их и считает инкрементальный
   SHA-256 (producer/consumer, byte-identical); входной SHA-256 считается в
   фоновых scoped-потоках параллельно разбору/записи; seek header; `sync_all`;
   atomic `rename`;
6. `spk inspect`, `spk dump` для просмотра SPK/контейнеров; алиас `jpl`.

### 5.4. `xtask` аналитические конвертеры

- `convert`/`check` = `vsop87 convert6`/`check6`; `elp82b convert/check`/
  `convert6`/`check6`/`dump`; `planetary convert/check`; общий
  `xtask/src/container4.rs` (запись v4 header/section/`OCTBANK4`/`OCTNUM4`,
  checksum, атомарная запись). `check` пересобирает байт-в-байт, сверяет
  manifest/SHA256SUMS и bit-for-bit term parity.
- Все аналитические конвертеры пишут `format_version = 4`, `term_schema = 8`,
  `OCTBANK4` `bank_version = 4`.

---

## 6. Данные и поставка

- Committed данные: VSOP87 5 307 712 B + ELP82B 1 135 552 B = 6 443 264 B;
  футер v4 (128 B секции). Архив: `dist/octant-data-v4.tar.zst` — 2 975 571 B,
  SHA-256 `31be48aa7ba380491eefcef1c376101141c5c0110cbf08a509eaa7871d1bea14`,
  13 файлов (6 контейнеров, 3 манифеста, NOTICE, 2 PROVENANCE, SHA256SUMS);
  детерминированный ustar + `zstd -19 -T1`, двойная сборка + `cmp`.
- `scripts/package-data.sh` проверяет размеры/manifest-поля v4 и вызывает
  `verify-data.sh --quiet`; `verify-data.sh` проверяет allowlist, metadata,
  `SHA256SUMS`, header v4, 128 B секции, `OCTBANK4` v4, flags/plane invariants,
  размеры и манифесты; `check-crate-contents.sh` проверяет отсутствие данных
  в `.crate` (включая `octant-spk`).
- Fetch-only: planetary (`scripts/fetch-planetary-data.sh` + `xtask planetary
  convert`) и JPL/SPK (`scripts/fetch-jpl-ephemeris.sh` + `xtask spk convert`,
  обёртка `scripts/convert-jpl-ephemeris.sh`). Конвертеры отказываются писать
  planetary-выход в репозиторий; JPL-контейнеры в репозиторий не коммитятся.
- `fuzz/`: `container`, `container_v4` (заменил `container_v3`), `theories`;
  корпус 1 065 сидов ~13 MB (7 численных encoding, `OCTIDX1`, synthetic);
  `fuzz_like` 200 мутаций/сид. CI-артефакт `octant-data-v4`.
- Лицензии: код MIT/Apache; VSOP87/ELP82B — public-domain risk acceptance, не
  перелицензируются; VSOP/TOP fetch-only (IMCCE); JPL/SPK fetch-only
  (NASA/JPL-Caltech/NAIF). См. `NOTICE`, `docs/licenses.md`.

---

## 7. Security и unsafe

### 7.1. Unsafe inventory

Крейты: ровно **3 файла / 5 `#[allow(unsafe_code)]`**:

1. `crates/octant-data/src/mmap.rs` — 1 allow: read-only `MmapOptions::map`
   (file остаётся открытым, map never writable, fstat/TOCTOU-окно проверено).
2. `crates/octant-data/src/container.rs` — 3 allow: `F64Array::as_slice`,
   `I16Array::as_slice`, `U16Array::as_slice`; проверки little-endian, целой
   длины и выравнивания, возврат `Option<&[T]>`, fallback `from_le_bytes`.
3. `crates/octant-series/src/sincos/x86.rs` — 1 allow: AVX2/FMA/SSE4.1
   intrinsics за `is_x86_feature_detected!`; scalar/portable/reference
   fallback. `sincos/chebyshev.rs` использует `x86.rs` и safe-код.

`octant-data` и `octant-series` — `#![deny(unsafe_code)]` только с этой
allowlist; `octant-core`, `octant-vsop87`, `octant-elp2000`,
`octant-planetary`, `octant-spk`, `octant-jpl`, `octant`, `octant-system` —
`#![forbid(unsafe_code)]`.

`xtask`: отдельный **1 allow** в `xtask/src/spk/mmap.rs` (read-only mmap
SPK-входов); `xtask/src/main.rs` — `#![deny(unsafe_code)]`. CI `unsafe-audit`
проверяет оба allowlist и запрещает `unsafe {` вне них.

### 7.2. Trust boundary

- Парсер/валидация: checked arithmetic, `get(..)`, никаких паник на
  произвольных байтах; fuzz-lite и unit-тесты.
- `payload_sha256` + внешний `SHA256SUMS` + `verify-data.sh`; checksum —
  целостность, не подлинность.
- mmap read-only + fstat/TOCTOU-снимки + path allowlist/confinement; SIGBUS
  после truncate — документированный residual, `copy-fallback` как обход.
- SPK converter: проверяет DAF/SPK bounds/конечность/типы, пишет только в
  `--out` через temp+rename; ошибки типизированы строками.

Подробно — [`../THREAT_MODEL.md`](../THREAT_MODEL.md),
[`../SECURITY.md`](../SECURITY.md).

---

## 8. Тесты, CI, бенчмарки

- `octant-data`: `tests/{v2_container,numeric,schema6_rev3}.rs` — header/
  section/ключи/legacy-rejection, `OCTBANK4` zero/interleaved/shared,
  `OCTNUM4` все 7 encoding/флаги/descriptor/tags/index/aux, `OCTIDX1`,
  `Verify::Payload/HeaderOnly`, parallel vs sequential.
- `octant-spk`: `synthetic.rs` (все encoding, граф/циклы/приоритеты/
  отрицательные ID, батчи-атомарность, ошибки), `writer_roundtrip.rs`
  (репозиторный тест: реальные источники `xtask/src/spk` по относительным
  путям; не для публикации крейта), `real_de440s.rs` (опционально),
  `file.rs`.
- `octant-jpl`: `synthetic.rs`, `file_env.rs`, `real_de440s.rs`
  (опционально `OCTANT_JPL_DE440S`).
- `xtask`: `spk/tests.rs` (DAF/SPK LE/BE все поддерживаемые типы, слияние,
  фреймы, ошибки), аналитические parser/rebuild тесты.
- `octant-vsop87`/`octant-elp2000`/`octant-planetary`/`octant-tests`: oracle
  `vsop87.chk` 420/420, consistency, derivative, boundaries, kernels,
  `table_h`, `fortran_grid`, `reference_synthetic`, `reference` (scheduled
  workflow), системные тесты.
- Fuzz: `container`, `container_v4`, `theories`; `run-fuzz-like.sh`.
- CI: fmt, clippy, test, docs, data check (`xtask check`/`elp82b`), package
  v4, feature matrix, no_std, MSRV, benches compile, package-size,
  unsafe-audit, generated-constants, perf-gate (non-blocking), planetary
  reference (weekly/manual).
- Бенчмарки: `octant-tests` (eval/system), `octant-elp2000`,
  `octant-planetary`; v4 regression и JPL SIMD/конвертация — в
  [`benchmarks.md`](benchmarks.md).

---

## 9. Roadmap и ограничения

- v0.1 VSOP87 A–E, v0.2 ELP2000-82B, v0.3 VSOP2013/TOP2013, v0.4 общие ядра
  `octant-series`, v0.5 ELP/MPP02 (official-only, future), v0.6 JPL DE —
  реализовано поверх universal v4 (`octant-spk` + `octant-jpl`).
- Численный слой не применяет light-time/aberration/precession/nutation; только
  геометрические состояния ICRF/J2000 equatorial в TDB.
- Не поддерживаются SPK типы 4/6/7/10/16 и динамические/body-fixed фреймы (тип
  `UnsupportedSpkType`/`UnsupportedDynamicFrame`; MDA с поворотом —
  `UnsupportedFrameRotation`).
- `de440t` на NAIF отсутствует; DE441 состоит из двух частей, сшиваемых
  конвертером.
- `octant-spk/tests/writer_roundtrip.rs` подключает исходники `xtask` через
  `../../../xtask/...`: это тест репозитория, не предназначенный для
  публикации крейта отдельно от монорепозитория.
- Документация: [`container.md`](container.md), [`jpl.md`](jpl.md),
  [`data.md`](data.md), [`benchmarks.md`](benchmarks.md),
  [`developers.md`](developers.md), [`planetary.md`](planetary.md),
  [`elp2000.md`](elp2000.md), [`system.md`](system.md),
  [`licenses.md`](licenses.md).
