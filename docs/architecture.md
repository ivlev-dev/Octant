# Octant — архитектура

Статус: архитектурный документ текущего рабочего дерева. Формат данных —
универсальный `.octant` v6 (`format_version = 6`, `term_schema = 9`, чанковый
SHA-256): аналитический банк `OCTBANK5` (`bank_kind = 1`,
`bank_version = 5`), численный банк `OCTNUM5` (`bank_kind = 2`,
`bank_version = 5`) и каталог малых тел `OCTCAT1` (`bank_kind = 3`,
`bank_version = 1`); служебный `OCTAUX1` (`bank_kind = 4`) реализован для
PCK-ориентации (`aux_kind = 3`, `aux_schema = 1`, payload `OCTPCK1`) и
звёздного каталога (`aux_kind = 4`, `aux_schema = 1`, payload `OCTSTR1`);
EOP/leap и иные известные схемы отклоняются `UnsupportedAuxSchema`. Раскладки полезной нагрузки аналитических
и численных банков не изменились, добавлены поля расширения и TLV `OCTEXT1`.
Релизный архив — `octant-data-v6.tar.zst` (VSOP87 + ELP2000-82B).
VSOP2013/VSOP2010/TOP2013/TOP2010, ELP/MPP02, INPOP21a,
EPM2021/EPM2021H, JPL DE/SPK, Horizons SPK, каталог малых тел (MPCORB/SBDB)
и звёздный каталог (Hipparcos-2/Gaia) доступны только через загрузку, в
репозиторий и архив не входят.

Ключевые решения:

- **B1:** по умолчанию `position/state -> Result`, вне окна валидности —
  `EvalError::OutOfRange`; экстраполяция только явным `extrapolate()` (для
  аналитических теорий). В численных `octant-spk`/`octant-jpl` экстраполяции
  нет. Зажима нет.
- **B2:** EMB (A) и Sun (E) — полноценные тела.
- **B6/B7:** mmap везде; базовые крейты/теории — `forbid(unsafe_code)`;
  `octant-data` и `octant-series` — `deny(unsafe_code)` с проверенным белым
  списком; контрольная сумма, fstat/TOCTOU, только чтение, белый список
  путей; опциональный `copy-fallback`; явные `OCTANT_*_FILE` требуют
  `OCTANT_DATA_DIR` и ограничены им.
- **B8:** отдельный архив данных `tar.zst` + манифест + `SHA256SUMS`; данные не
  входят в `.crate`.
- **Универсальный v6:** один контейнер для аналитических, численных
  эфемерид и каталога; заголовок 128 Б, секции 128 Б, чанковый SHA-256
  (`CHUNK_SIZE = 4 MiB`, `OCTANT-V6-CHUNKED-SHA256`, бит 2 флага заголовка
  обязателен, `chunk_table_offset` в байтах 120..128, `required_features` u32
  по 52 = 0). Банки: `OCTBANK5`/`OCTNUM5` (`bank_version = 5`, раскладка
  полезной нагрузки как раньше, поля `ext_off`/`ext_len`/`required_features`
  и TLV `OCTEXT1`), `OCTCAT1` (`bank_kind = 3`) и `OCTAUX1` (`bank_kind = 4`
  с `aux_kind = 3` — PCK orientation/`OCTPCK1` и `aux_kind = 4` — звёздный
  каталог/`OCTSTR1`). Численный
  слой — 7 кодировок, SPK-типы 1/2/3/5/8/9/12/13/14/15/17/18/19/20/21;
  type 21 хранится как MDA
  encoding 5 (`MAXDIM` 15..=25, `DLSIZE = 4*MAXDIM + 11`). Старые v1..v5 и
  `OCTBANK4`/`OCTNUM4` отклоняются типизированными ошибками; двойного
  читателя и `rewrap-v5` нет (`rewrap-v6` не реализован).
- **Универсальный численный слой:** `octant-spk` — общий графовый читатель
  `OCTNUM5` с произвольными `Target(i32)`/`Center(i32)`, прямыми/обратными
  рёбрами, `preferred`/приоритетом/серией, покрытием, батчами, `Workspace`,
  SIMD Чебышёва; `octant-jpl` — фасад DE (`Body`, а. е./а. е.-сутки и км/км-с).
- **Потоковый конвертер:** `xtask spk convert` (псевдоним `jpl convert`)
  читает входы DAF/SPK через mmap, планирует в первом проходе, объединяет
  `(target, center)` в `BTreeMap`, отдаёт приоритет более позднему входу,
  использует полуоткрытые интервалы и атомарную запись с потоковым чанковым
  SHA-256 через закреплённый `sha2 = "=0.10.9"` (SHA-NI во время выполнения;
  `PayloadWriter` хеширует каждый 4-MiB чанк за один проход с записью, затем
  пишет таблицу чанков/дополнение/корень; RAM не зависит от размера входа).
  Поддерживает `--source-manifest` (provenance Horizons) и корректный
  type 21 (`MAXDIM`/`DLSIZE`/`N`/каталог); `rewrap-v5` удалён, `rewrap-v6`
  не реализован.
- **Малые тела:** `octant-catalog` — allocation-free резолвер `OCTCAT1`
  (`Catalog`, `SmallBody`, `Elements`, `Lookup`, `TargetId`, `BodyName`,
  `ResolveError`, `File`) с фичей фасада `small-bodies` (выкл. по
  умолчанию); `scripts/fetch-horizons-spk.sh` (Horizons API, чанки ≤ 200 лет,
  кэш/retry/User-Agent/`manifest.json`), `scripts/fetch-small-body-catalog.sh`
  (MPCORB/SBDB, `--accept-license`, fetch-only); `xtask catalog
  build|verify|inspect`; см. [`small-bodies.md`](small-bodies.md).
- **Звёздный каталог:** `OCTAUX1`/`OCTSTR1` (`aux_kind = 4`, `service_id = 5`)
  с 13 SoA-колонками, отсортированным `source_id`, пулом имён,
  `octant-data::StarCatalogBank`; `octant-stars` (`StarCatalog`/`File`,
  `default = []`, фичи `std`/`mmap`/`copy-fallback`, `stars.octant`);
  `cargo xtask stars inspect/convert/check` (Hipparcos-2 `hip2.dat` и Gaia
  CSV/TSV/ECSV) и fetch-only `scripts/fetch-star-catalog.sh`; реальные
  данные не входят в git/`data/`/`.crate`/архив; см.
  [`stars.md`](stars.md).
- **Астрономические события:** `octant-events` (безусловно `no_std`, без
  аллокаций, `forbid(unsafe_code)`, зависимости только `octant-time`/
  `octant-frames`/`octant-apparent`) — поиск корней/экстремумов по
  замыканиям: фазы Луны, соединения/противостояния, минимальные расстояния,
  наибольшие элонгации, угловые пересечения, геометрическая освещённость и
  координатные помощники из `ApparentPlace`; фича фасада `events`; видимая
  величина (S3) и затмения/покрытия (S4) отложены; см.
  [`events.md`](events.md).
- **Лунная PCK-ориентация:** `OCTAUX1` (`aux_kind = 3`, `aux_schema = 1`,
  payload `OCTPCK1`) хранит Чебышёвы коэффициенты углов Эйлера
  `(phi, theta, psi)` в радианах на равномерной TDB-сетке; `R = Rz(psi) ·
  Rx(theta) · Rz(phi)`, `base_frame_id = 1` (J2000). `octant-pck` — отдельный
  `no_std`-совместимый крейт (`forbid(unsafe_code)`, без аллокаций в
  вычислителе, `std`/`mmap`/`copy-fallback`, фича фасада `pck`); DAF/PCK
  type 2/20 (LE/BE) и `.tf` проверяются `xtask pck inspect/convert/check`;
  `scripts/fetch-lunar-pck.sh` — fetch-only allowlist с `--accept-license`.
  Вне покрытия/в зазоре — `OutOfRange`, экстраполяции нет.
- **Астрономический слой:** `octant-time` (двухчастные `Epoch<S>`, шкалы
  Tai/Tt/Tdb/Tcg/Tcb/Utc/Ut1, календарь Julian/Gregorian и ISO 8601,
  `LeapTable`, `EopTable` с интерполяцией `UT1−TAI`, полная геоцентрическая
  модель TDB−TT ERFA `eraDtdb`, мост к `JulianDate<Tdb>`), `octant-frames`
  (матрицы/производные, IAU 2006 P03 + IAU 2000B и IAU 2006/2000A под фичей
  `iau2000a`, ERA/GMST06/GAST06/`eors`, CIO `s06`, GCRS↔CIRS↔ITRS, WGS84,
  `observer_gcrs`), `octant-stars` (звёздные типы `Star`, `CatalogEpoch`,
  `StarError` и каталог `OCTSTR1`: `StarCatalog`/`File` с фичами
  `std`/`mmap`/`copy-fallback`), `octant-apparent` (состояния тел,
  `Site`/`ObserverState`, световое время, аберрация, солнечное отклонение,
  видимые места звёзд и тел), `octant-events` (события по замыканиям: фазы
  Луны, аспекты, расстояния, элонгации, освещённость) и `octant-observer`
  (EOP/leap-парсеры, `Weather`/`Refraction`/`refco`, `observe`/
  `ObservedPlace`, восходы/заходы и транзиты).
  `octant-time`/`octant-frames`/`octant-apparent`/`octant-events`
  безусловно `no_std`, без `alloc`/`libm`; `octant-stars` — `no_std`-ядро
  по умолчанию плюс опциональные `std`/`mmap`/`copy-fallback` (загрузчик
  `File`); `octant-observer` — `no_std` ядро плюс опциональная фича `std`
  (владеющие `EopFile`/`LeapFile` и чтение файлов); все крейты
  `forbid(unsafe_code)`. Таблицы генерируются
  из вендоренного ERFA v2.0.1 (`data/erfa/`, 6 файлов / 226 900 Б,
  `cargo xtask erfa gen/check`), включая `tables_2000a.rs` (236 092 Б,
  подключается только под `iau2000a`). Фасад получает опциональные фичи
  `time`, `frames` (подразумевает `time`), `frames-iau2000a` (подразумевает
  `frames` и пробрасывает `iau2000a` в `apparent`/`observer`/`events`),
  `apparent` (подразумевает `frames`, реэкспортирует `octant::apparent` и
  `octant::stars`), `observer` (подразумевает `apparent`, реэкспортирует
  `octant::observer`) и `events` (подразумевает `apparent`, реэкспортирует
  `octant::events`), выключенные по умолчанию; `std`/`mmap`/`copy-fallback`
  фасада пробрасываются в `octant-stars?` (`stars::File` доступен при
  `apparent`/`events` + `std` + `mmap`/`copy-fallback`), `std` также
  пробрасывает `octant-observer?/std`. Подробности —
  [`astronomy.md`](astronomy.md), [`stars.md`](stars.md),
  [`events.md`](events.md), [`observer.md`](observer.md) и
  [`pck.md`](pck.md).
- **Unsafe:** 3 файла / 5 `#[allow(unsafe_code)]` в крейтах + 1 отдельное
  разрешение в `xtask/src/spk/mmap.rs` (mmap входов SPK); CI-задача
  `unsafe-audit` проверяет оба списка.

---

## 1. Рабочая область и крейты

```
Octant/
├── Cargo.toml / Cargo.lock / rust-toolchain.toml / rustfmt.toml
├── README.md, CHANGELOG.md, NOTICE, LICENSE-MIT, LICENSE-APACHE
├── THREAT_MODEL.md, SECURITY.md, docs/, fuzz/, scripts/, dist/
├── data/
│   ├── vsop87/                 # raw byte-exact + octant/ (v6, OCTBANK5)
│   ├── elp82b/                 # raw byte-exact + octant/ (v6, OCTBANK5)
│   └── erfa/                   # вендоренный ERFA v2.0.1 (LICENSE, dat.c, dtdb.c, nut00a.c, nut00b.c, s06.c, SHA256SUMS, PROVENANCE.md)
├── crates/
│   ├── octant-core/            # время, координаты, Frame, State, ошибки
│   ├── octant-data/            # контейнер v6, OCTBANK5/OCTNUM5/OCTCAT1/OCTEXT1/OCTIDX1, DataRoot, Verify
│   ├── octant-series/          # sin/cos + Chebyshev SIMD-ядра (x86.rs, chebyshev.rs), ValidatedTermIndices
│   ├── octant-vsop87/          # VSOP87 A–E
│   ├── octant-elp2000/         # ELP2000-82B
│   ├── octant-elpmpp02/        # ELP/MPP02, LLR/DE405 (fetch-only данные)
│   ├── octant-planetary/       # VSOP2013/2010, TOP2013/2010 (fetch-only данные)
│   ├── octant-spk/             # generic численный OCTNUM5 reader/evaluator (MDA/type 21)
│   ├── octant-jpl/             # DE-фасад над octant-spk
│   ├── octant-catalog/         # резолвер малых тел OCTCAT1 (no_std, forbid unsafe)
│   ├── octant-pck/             # лунная PCK-ориентация OCTAUX1/OCTPCK1 (no_std + std/mmap)
│   ├── octant-time/            # двухчастные эпохи, шкалы времени, календарь, leap/EOP, TDB-TT
│   ├── octant-frames/          # кадры, P03+2000B/2000A, ERA/GAST, GCRS<->TIRS/ITRS, WGS84
│   ├── octant-stars/           # Star/CatalogEpoch + OCTSTR1 StarCatalog/File (no_std + std/mmap)
│   ├── octant-apparent/        # состояния тел, ObserverState, звёздная/планетная астрометрия, видимые места
│   ├── octant-events/          # фазы/аспекты/расстояния/элонгации/освещённость (безусловно no_std)
│   ├── octant-observer/        # EOP/leap-парсеры, погода/рефракция, горизонт, rise/set (no_std + std)
│   ├── octant/                 # фасад; features spk/jpl/elpmpp02/time/frames/frames-iau2000a/apparent/observer/events/small-bodies/pck опциональны
│   ├── octant-tests/           # интеграционные тесты и бенчмарки
│   └── (xtask — отдельный workspace, publish = false)
└── xtask/
    └── src/
        ├── main.rs, config.rs, container4.rs, dump.rs, inputs.rs, parse.rs,
        │   sha256.rs (sha2/SHA-NI), spec.rs, sums.rs, validate.rs
        ├── vsop87/, elp82b/, elpmpp02/, planetary/
        ├── catalog/{mod.rs, json.rs, model.rs, mpcorb.rs, reader.rs, sbdb.rs, writer.rs, tests.rs}
        ├── pck/{mod.rs, daf.rs, pck2.rs, pck20.rs, tf.rs, convert.rs, inspect.rs, check.rs, writer.rs, error.rs, tests.rs}
        ├── stars/{mod.rs, hipparcos.rs, gaia.rs, metadata.rs, writer.rs, check.rs, error.rs, tests.rs}
        ├── erfa/{mod.rs, parse.rs, tables.rs}
        └── spk/{mod.rs, daf.rs, convert.rs, source_manifest.rs, mmap.rs, tests.rs}
```

Граф зависимостей:

```
octant (facade)
 ├─ octant-vsop87 ── octant-data ── octant-core
 │        │               └── sha2, libc(unix), memmap2(mmap), rayon(parallel)
 │        └── octant-series ── octant-core (+ libm опц.)
 ├─ octant-elp2000 ── octant-data, octant-series
 ├─ octant-elpmpp02 ── octant-data, octant-series
 ├─ octant-planetary ── octant-data, octant-series
 ├─ octant-spk ── octant-data, octant-series
 ├─ octant-jpl ── octant-spk
 ├─ octant-catalog ── octant-data
 ├─ octant-pck ── octant-core, octant-data, octant-time, octant-frames
 ├─ octant-time ── octant-core (безусловно no_std, без libm/alloc)
 ├─ octant-frames ── octant-core, octant-time (безусловно no_std, без libm/alloc)
 ├─ octant-stars ── octant-data, octant-time (default no_std; опц. std/mmap/copy-fallback)
 ├─ octant-apparent ── octant-core, octant-time, octant-frames, octant-stars (безусловно no_std)
 ├─ octant-events ── octant-time, octant-frames, octant-apparent (безусловно no_std)
 ├─ octant-observer ── octant-core, octant-time, octant-frames, octant-apparent (no_std + opt std)
 ├─ octant-elp2000? / octant-elpmpp02? / octant-planetary? / octant-spk? / octant-jpl? / octant-catalog? / octant-pck? / octant-time? / octant-frames? / octant-stars? / octant-apparent? / octant-observer? / octant-events?
 └─ octant-system
```

`octant-core` не имеет зависимостей. Теории не зависят друг от друга;
`octant-spk`/`octant-jpl` не зависят от аналитических теорий;
`octant-time`/`octant-frames`/`octant-apparent`/`octant-events` не зависят
от контейнеров/данных (это API-крейты без данных); `octant-stars` зависит
от `octant-data` только как `no_std`-парсер `OCTSTR1`/`OCTAUX1` (без данных
и сети; `File` — под `std`+`mmap`/`copy-fallback`); `octant-pck` — тонкий
рантайм поверх `octant-data`/`octant-time`/`octant-frames` без сетевых
зависимостей и без данных. `xtask` —
отдельный workspace с `memmap2 = "=0.9.12"` (mmap входов SPK) и
`sha2 = "=0.10.9"` (SHA-NI для входных/выходных хешей), не публикуется
и может собираться до появления библиотечных крейтов.

### 1.1. Публичный API (сводно)

- `octant-core`: `JulianDate<Tdb>`, `Cartesian`, `Spherical`, `State<C>`,
  `Frame`, `AU_KM`, `JD_J2000`, `TimeError`.
- `octant-data`: `Container::parse(bytes, Verify)`, `Header`, `Section`,
  `Schema6Bank`/`Schema6View`, `LinearView`, `MultiArgView`, `NumericBank`,
  `UniformRecord`, `ChebTableRecord`, `StatePlanes`, `ContainerIndex`,
  `F64Array`/`I16Array`/`U16Array`, `DataStore`, `DataRoot::new`/
  `new_numeric`/`from_env`, `Store`, `MmapStore`, `CopyStore`, `Verify`,
  `DataError`, `LoadError`, `CatalogBank`, `CatalogEntry`, `CatalogElements`,
  `MdaLayout`, `TlvHeader`, `TlvEntryHeader`, `sha256`, `verify_sha256`,
  `AuxKind`, `AuxBank`, `PckBank`, `PckSegment`, `PckSegments`,
  `StarCatalogBank`, `StarRecord`, `StarEpoch`, `Stars`,
  `Section::star_catalog`, `Container::star_catalog`.
- `octant-pck`: `Pck`, `LunarOrientation`, `Orientation`, `FrameInfo`,
  `Workspace`, `PckError`, `File` (`std`); `Pck` —
  `from_bytes*`/`from_store*`/`from_file`, `orientation*`/`rotation*`,
  `orientation_batch`, `frames`/`frame`/`coverage`, `verify_payload`.
- `octant-vsop87`: варианты `a`..`e`, `Body`, `Dataset` (`position`, `state`,
  `states_into`, `states_for_bodies_into`, `validity`, `extrapolate`), `File`.
- `octant-elp2000`: `Elp82b` (`state`, `state_cartesian`, `state_batch`,
  `validity`, `extrapolate`, аудит `series`), `File`, `LunarState`,
  `LunarCartesianState`.
- `octant-elpmpp02`: `Elpmpp02` (`from_bytes`/`from_store`, `state`,
  `state_cartesian`, `state_batch`, `validity`, `extrapolate`, `variant`,
  `variant_name`, `series_count`, `term_count`, `main_terms`,
  `perturbation_terms`, `container`), `Extrapolating`, `File`, `Variant`,
  `Calibration`, `LunarState`, `LunarCartesianState`, `EvalError`.
- `octant-planetary`: `Planetary` (`state`, `state_with`, `state_xyz`,
  `state_icrf`, `elements`, батчи, `validity(body)`, `extrapolate`),
  `Strategy::{Shared, Dense}`, `Theory`, `Body`, `Workspace`, `File`.
- `octant-spk`: `Target`, `Center`, `SSB`, `Ephemeris` (`state_km*`,
  `state_au*`, батчи, `states_many*`, `coverage`, `validity`, `segments`,
  `path*`, `paths`), `Workspace`, `File`, `Query`, `QueryEt`, `SegmentInfo`,
  `PathStep`, `PathEdge`, `EvalError`.
- `octant-jpl`: `Body`, `Ephemeris` (а. е./а. е.-сутки и км/км-с,
  барицентр/гелио/гео, батчи, `coverage(body)`, `validity`, `segments`,
  `container`, `spk`), `File`, `EvalError`; реэкспорт `octant_spk` как `spk`,
  типов `Target`/`Center`/`SSB`/`Query`/`Workspace`.
- `octant-catalog`: `Catalog` (`from_bytes`/`from_store`/`from_file`, `get`,
  `resolve*`), `SmallBody`, `Elements`, `Lookup`, `TargetId`, `BodyName`,
  `ResolveError`, `File` (`open`/`open_path`/`open_from_env` + `*_with_verify`).
- `octant-time`: `Epoch<S>`, `TimeDelta`, шкалы `Tai`/`Tt`/`Tdb`/`Tcg`/
  `Tcb`/`Utc`/`Ut1`, `Calendar`, `CivilDate`, `CivilDateTime`,
  `parse_iso8601`/`format_iso8601`, `LeapEntry`/`LeapTable`,
  `Eop`/`EopSample`/`EopTable`/`EarthOrientation`,
  `tdb_minus_tt_geocentric`, `ELG`, `ELB`, `TDB0`, `TTMTAI`, `DAS2R`,
  `D2PI`, `TimeError`; `UniformScale`/`TimeScale`.
- `octant-frames`: `Mat3`, `Rot3`, `Transform`, `ReferenceFrame` и маркеры
  `Icrs`/`Gcrs`, `EquatorJ2000`, `EclipticJ2000`, `EquatorOfDate`,
  `TrueEquatorOfDate`, `Cirs`, `Tirs`, `Itrs`; `PnModel`, `FrameError`;
  `obl06`, `pfw06`, `fw2m`, `frame_bias`, `precession_bias`, `pnm`,
  `nut00b`, под фичей `iau2000a` — `nut00a`/`nut06a`; `era00`, `gmst06`,
  `gast06`, `eors`, `s06`, `c2ixys`, `gcrs_to_cirs`, `gcrs_to_itrs`,
  `itrs_to_gcrs`, `pom00`, `sp00`, `geodetic_to_itrs`, `itrs_to_geodetic`,
  `GeodeticWgs84`, `ItrsMeters`, `observer_gcrs`, `ObserverGcrs`,
  `EPS0_J2000`, `fad03`…`fapa03`.
- `octant-stars`: `Star` (RA/Dec, `μ_α*`/`μ_δ`, параллакс, лучевая
  скорость, `ref_epoch: Epoch<Tdb>`, валидация), `CatalogEpoch`
  (`J1991_25`/`J2000`/`J2016`, `from_julian_year`/`to_epoch_tdb`/
  `from_epoch_tdb`), `StarError` (`Container(DataError)`),
  `epoch_from_julian_year`, `DAYS_PER_JULIAN_YEAR`, `J2000_JULIAN_YEAR`;
  `StarCatalog`/`StarEntry`/`StarEntries` (`from_bytes*`/`from_store*`/
  `from_file`, `bytes`/`bank`/`raw_bank`/`len`/`is_empty`/`entry`/`get`/
  `iter`/`find_by_id`/`resolve_id`/`epoch_bounds`) и `File` (`stars.octant`,
  `OCTANT_STARS_FILE`, алиас `OCTANT_STAR_CATALOG_FILE`, `open*`/
  `open_path*`/`open_copy*`/`open_from_env*`, `bytes`/`root`/`verify_mode`/
  `payload_verified`/`verify_payload`/`catalog`).
- `octant-events`: `EventsError<E>`, `EventWindow` (`new`/`lunar`/
  `planetary`), `SearchOptions` (`#[non_exhaustive]`), `Phase`/`PhaseEvent`/
  `find_lunar_phases`, `Aspect`/`ConjunctionKind`/`ConjunctionEvent`/
  `CrossingEvent`/`find_longitude_aspects`/`find_minimum_separations`/
  `find_angle_crossings`/`find_first_angle_crossing`, `GreatestElongation`/
  `find_greatest_elongations`, `Illumination::{from_observer_vectors,
  from_apparent_directions, elongation_from_directions}`, `Direction`/
  `DirectionPair`/`AngleCoordinate`/`true_equator_of_date`/
  `true_ecliptic_of_date`/`longitude_rad`/`right_ascension_rad`/
  `declination_rad`, `wrap_2pi`/`wrap_pi`, `MAX_SAMPLES_HARD`/
  `MAX_EVENTS_HARD`.
- `octant-apparent`: `BarycentricState`/`GeometricState`/`EarthSunState`,
  `AU_M`/`SECONDS_PER_DAY`/`C_AU_PER_DAY`, `Site`/`ObserverState`
  (`from_tai`/`from_utc`, геттеры), `Star`/`CatalogEpoch`/`StarError`
  (реэкспорт `octant-stars`), `ab`/`ld`/`ldsun`/`ERFA_SRS_AU`, `pmpx`,
  `pmsafe`, `starpm`, `starpv`, `pvstar`, `ProperMotionResult`, `StarPv`,
  `StarWarnings`, `StarPropagationOptions`, `PropagatedStar`,
  `StarApparentOptions`, `StarExt` (`propagate_to`/`astrometric`/
  `apparent`/`apparent_with_options`), `propagate_star`, `apparent_star`,
  `apparent_star_with_options`, `astrometric_star`, `LightTimeOptions`,
  `DEFAULT_LIGHT_TIME_MAX_ITER`/`DEFAULT_LIGHT_TIME_TOL_DAYS`,
  `Deflection`, `ApparentBodyOptions`, `BarycentricEphemeris`,
  `GeometricEphemeris`, `GeometricPlace`, `AstrometricPlace`,
  `ApparentPlace`, `geometric_body`, `astrometric_body`, `apparent_body`,
  `apparent_body_geometric`, `ObserverError`, `ApparentError`.
- `octant-observer`: `eop` (модуль), `EopParseOptions`, `PredictionPolicy`,
  `EopMeta`, `ParsedEop`, `ParsedLeap`, `EopError`,
  `parse_finals2000a_into`, `parse_c04_into`, `parse_leap_seconds_into`,
  `parse_leap_dat_into`, под `std` — `EopFile`/`LeapFile`; `Weather`,
  `Refraction`, `refco`, `ObservedPlace`, `observe`, `RiseSetOptions`,
  `RiseSetKind`, `RiseSet`, `TransitSet`, `RiseSetError`,
  `find_rise_set`, `find_meridional_transits`.
- `octant::system`: `System::new().with_planetary(...).with_moon(...)`,
  `Target`, `SystemState`, `SystemUnits`, `SystemBatch`,
  `Parallelism::{Auto, Sequential, Dates, Targets, Both}`.
- `octant`: `DataRoot`, `Verify`, `JulianDate`, `Tdb`, `Frame`, `State`,
  `Vsop87`, `vsop87`, `elp2000`, `elpmpp02` (фича `elpmpp02`),
  `planetary`, `system`, `spk` (фича `spk`), `jpl` (фича `jpl`),
  `time` (фича `time`), `frames` (фича `frames`), `stars` (фича
  `apparent` или `events`), `apparent` (фича `apparent`), `observer`
  (фича `observer`), `events` (фича `events`), `catalog` (фича
  `small-bodies`), `pck` (фича `pck`, подразумевает `frames`/`time`).

---

## 2. `octant-data`: контейнер и загрузка

### 2.1. Формат v6 (подробно — [`container.md`](container.md))

- Заголовок 128 Б: magic `OCTANT\0\0`, `format_version = 6`,
  `header_len = 128`, `endianness = 0x01020304`, `flags` (бит 0 — метаданные,
  бит 1 — индекс, бит 2 — `CHUNKED_SHA256` обязателен, остальные нулевые),
  `theory_id` (информационный), `total_len` (`% 64 == 0`),
  `section_table_offset = 128`, `section_table_len = 128 * section_count`,
  `section_count > 0`, `required_features` (u32 по 52; `0` в v6 core,
  ненулевое → `UnsupportedFeature`), `payload_sha256` (корень по дайджестам
  4-MiB чанков), `metadata_offset/len`, `index_offset/len`,
  `chunk_table_offset` (байты 120..128, `% 64 == 0`).
- Чанковый SHA-256: содержимое `bytes[128..chunk_table_offset)`
  (`hashed_len > 0`), `chunk_count = ceil(hashed_len / 4 194 304)`; по
  `chunk_table_offset` таблица `chunk_count × 32 Б` дайджестов SHA-256 чанков,
  затем нулевое дополнение до
  `total_len = align64(chunk_table_offset + 32 * chunk_count)`. Корень =
  `SHA-256(DOMAIN b"OCTANT-V6-CHUNKED-SHA256" || u64 LE CHUNK_SIZE || u64 LE
  hashed_len || u64 LE chunk_count || digest[0..count])`.
- Секция 128 Б: `body_id` (`0..=12`), `frame_scheme` (0 Octant / 1 NAIF),
  `coordinate_system`, `units`, `time_scale`, `kind`, `term_schema = 9`
  (`UniversalV6`), `bank_kind` (1/2/3/4), `coordinate`, `frame_id: i32`,
  `validity_start/end`, `term_offset` (выровнен по 64), `term_len` (`% 64 ==
  0`), `term_count`, `target: i32`, `center: i32`, `series_id: u32`
  (service_id для служебных секций), `bank_mode: u16`, `alpha`, `time_unit`,
  `flags` (бит 0 — алиас, бит 1 — `preferred`), аналитическое расширение
  (`arg_count`..`cal_param_ids`). `term_size` удалён.
- Ключ сортировки:
  `(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`.
- Аналитические секции: `target = center = 0`, `frame_scheme = 0`,
  `time_unit` 1/2, `kind` 2/3, `bank_mode` 1..3; секции одного тела согласуют
  систему координат/координату/единицы/шкалу времени/валидность.
- Численные секции: XYZ, `coordinate = 1`, `alpha = 0`, `time_unit = 3`
  (секунды TDB от J2000), `kind` 4..8, `bank_mode = encoding`,
  `target != center` (произвольные `i32`, включая отрицательные); расширение
  нулевое; допускается несколько банков на пару `(target, center)`.
- Служебные секции: `bank_kind = 3` (каталог `OCTCAT1`, `series_id = 1`,
  `bank_mode = 1`) или `4` (`OCTAUX1`, `bank_mode = aux_kind`, `series_id =
  service_id(aux_kind)`; реализованы PCK `aux_kind = 3`, `aux_schema = 1` и
  звёздный каталог `aux_kind = 4`, `aux_schema = 1`); все поля
  секции/расширение нулевые, кроме `series_id`, `bank_mode`, `term_count`,
  `term_len`, `validity_start/end`, `term_schema = 9`. Для PCK
  `validity_start/end` совпадают с покрытием `OCTPCK1` в JD TDB, для
  звёздного каталога — с диапазоном `ref_epoch` записей `OCTSTR1`
  (допуск `1e-8` суток).
- `OCTBANK5`: заголовок 192 Б, `bank_version = 5`, magic `OCTBANK5`, флаги
  `0x1FFF` (LINEAR/MULTI_ARG/SHARED_TABLE/PER_TERM_PHI/HAS_COEFS/HAS_CAL/
  HAS_PERIOD/ZERO_S/ZERO_C/ZERO_A/ZERO_B/ZERO_CAL_B/INTERLEAVED_SC),
  `ext_off` (152), `ext_len` (160), `required_features` (168), плоскости,
  zero/stride `F64Array`, общие индексы `u16`, общая таблица на тело.
  Раскладка и полезная нагрузка идентичны `OCTBANK4` / schema-6 rev3.
- `OCTNUM5`: заголовок 256 Б, magic `OCTNUM5\0`, `bank_version = 5`,
  `encoding` 1..7, биты флагов 0..8 (`UNIFORM_GRID`, `STORED_VELOCITY`,
  `DERIVED_VELOCITY`, `LAGRANGE`, `SPLIT_HERMITE`, `VELOCITY_ONLY`,
  `HAS_BLOCK_INDEX`, `NORMALIZED_KM`, `LAGRANGE18`), `target/center/priority`,
  `bank_len/record_count/data_off/data_len`, сетка, счётчики, шаги, смещения
  дескрипторов/временных меток/индекса/aux, `gm/dscale/tscale`,
  `ext_off/ext_len/required_features` (168/176/184).
- Кодировки: 1 `ChebUniformFixed` (SPK 2/3), 2 `ChebTable` (14), 3
  `ChebVelocity` (20), 4 `Tabular` (8/9/12/13/18/19-раскрытый), 5 `MDA` (1/21;
  `MAXDIM` 15..=25, `DLSIZE = 4*MAXDIM+11`, `MdaLayout`), 6 `Kepler` (5), 7
  `Elements` (15/17). Фиксированные кодировки 1/3/5 пишутся компактно:
  `record_stride == payload` (кратно 8, без 64-байтового заполнения на
  запись), устаревшие дополненные записи принимаются с нулевым хвостом;
  области/плоскости/`time_tags`/`aux` и конец банка остаются выровненными по
  64 байтам.
- `OCTCAT1`: заголовок 256 Б, `bank_version = 1`, `schema = 1`, SoA-записи,
  отсортированные key/id-индексы, UTF-8 строковый пул; `OCTEXT1` TLV —
  необязательное расширение в `OCTBANK5`/`OCTNUM5`/`OCTCAT1` (версия 1,
  критический неизвестный тег → `UnsupportedExtensionTag`).
- `OCTIDX1`: заголовок 64 Б + записи пар 32 Б + записи рёбер 16 Б;
  интервальный поиск пар с десятками тысяч банков.
- Метаданные: опциональный blob (JSON у `spk convert`), не разбирается
  библиотекой.
- Устаревшие v1..v5 отклоняются с `UnsupportedVersion { found, supported: 6 }`,
  старые схемы членов / ревизии банков / численные кодировки — типизированными
  ошибками; запасного читателя/двойного читателя нет, `rewrap-v6` не
  реализован.

### 2.2. Валидация и параллелизм

Последовательный путь (все `no_std`, `std` без `parallel`, контейнеры < 2 МиБ
или < 2 секций, одночанковая полезная нагрузка) не выделяет память. Порядок
проверок — `docs/container.md` §8: заголовок v6 (`format_version = 6`, бит 2
флагов, `chunk_table_offset`, `chunk_count`/`total_len`, нулевое хвостовое
дополнение), границы (содержимое/метаданные/индекс заканчиваются не позже
`chunk_table_offset`), enum/система/координата/валидность/границы членов по
секциям, расширение, банк (`OCTBANK5`, `OCTNUM5` или `OCTCAT1`:
смещения/шаг/дескриптор/метки/блочный индекс/aux/плоскости/конечность/нулевое
дополнение), межсекционные проверки (непересечение диапазонов членов,
владение/равенство общей таблицы, порядок ключей, метаданные по телам),
дерево чанков при `Verify::Payload` (каждый 4-MiB чанк по таблице и корень).

При `std` + `parallel` контейнеры `bytes.len() >= 2 MiB` и
`section_count >= 2` выполняют независимые проверки по секциям (аналитические
и численные банки) в пуле rayon; результаты собираются в порядке таблицы,
межсекционные проверки остаются последовательными — первая ошибка совпадает с
последовательным путём. Если `section_count < 2 × threads` (мало больших
секций), большие банки численных записей (`ChebUniformFixed`, `ChebVelocity`,
`MDA`, SoA `Tabular`, ≥ 1 МиБ, `threads > 1`) дополнительно делятся на чанки
(`validate_record_payloads_parallel` / `validate_finite_region_parallel`);
ошибка выбирает минимальное смещение и детерминированно даёт
`CorruptSection`. Маленькие/последовательные/`no_std`/фаззинг-входы остаются
на прежнем цикле без выделений памяти. `Verify::Payload` перекрывает
хеширование чанков и структурную валидацию через `rayon::join`; при
`chunk_count > 1` сами чанки хешируются параллельно на rayon, дайджесты/корень
проверяются и свёртываются в порядке чанков детерминированно; структурная
ошибка приоритетнее `ChecksumMismatch`. SHA-256 — закреплённый
`sha2 = "=0.10.9"` с SHA-NI во время выполнения (~1 409 МБ/с на хосте
разработки; переносимый запасной вариант, без `asm`). Пул инициализируется
лениво, размер — по физическим ядрам, с уважением
`RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS` и чужого пула. Параллельный путь
выделяет вектор результатов (~42 КБ для VSOP2013), дайджесты по чанкам для
многочанковой верификации, ограниченные результаты по чанкам
(≤ `4 × threads`) и потоки пула; `Container` не владеет динамической памятью.

### 2.3. Загрузчики, окружение, лимиты

- `DataRoot::new` (аналитические загрузчики): лимит по умолчанию 128 МиБ
  (`DEFAULT_MAX_FILE_SIZE`).
- `DataRoot::new_numeric` (`octant-spk`/`octant-jpl` и `octant-stars::File`):
  лимит 16 ГиБ (`DEFAULT_MAX_FILE_SIZE_NUMERIC`) для многогигабайтных DE и
  крупных звёздных каталогов.
- `OCTANT_MAX_FILE_SIZE` (байты) переопределяет лимит для обоих.
- `OCTANT_DATA_DIR` — канонический корень; `DataRoot::from_env` требуется явным
  `OCTANT_*_FILE` (иначе `DataDirRequiredForExplicitPath`).
- `OCTANT_VSOP87A_FILE`…`E`, `OCTANT_ELP82B_FILE`, `OCTANT_ELPMPP02_FILE`,
  `OCTANT_PLANETARY_FILE`, `OCTANT_SPK_FILE`, `OCTANT_JPL_FILE`,
  `OCTANT_CATALOG_FILE`/`OCTANT_SMALL_BODIES_FILE` (каталог),
  `OCTANT_STARS_FILE`/`OCTANT_STAR_CATALOG_FILE` (звёздный каталог; явный
  путь внутри `OCTANT_DATA_DIR`; `OCTANT_SPK_FILE` приоритетнее
  `OCTANT_JPL_FILE` для численных загрузчиков; затем
  `OCTANT_DATA_DIR/jpl_de.octant` и `OCTANT_DATA_DIR/stars.octant`;
  `octant-elpmpp02` без явной переменной открывает `elpmpp02.octant` или
  файл варианта).
- Белый список путей: `vsop87a.octant`…`vsop87e.octant`, `elp82b.octant`,
  `elpmpp02.octant`, `elpmpp02-llr.octant`, `elpmpp02-de405.octant`,
  `vsop2013.octant`, `vsop2010.octant`, `top2013.octant`, `top2010.octant`,
  `jpl_de.octant`, `small-bodies.octant`, `lunar.octant`, `stars.octant`.
  Выходы из корня → `PathNotAllowed`,
  симлинк/точка повторного разбора → `SymlinkNotAllowed`.
- Все загрузчики по умолчанию используют `Verify::Payload` (таблица чанков +
  корень для v6); `*_with_verify(HeaderOnly)` — опциональный пропуск только
  контрольной суммы с отложенным `verify_payload()`.
  Аналитические `File::dataset()` в режиме `Payload` **один раз** разбирают и
  валидируют `Container` и строят набор данных из него (`from_container`),
  кэшируя результат `Ok`/`Err` в `OnceLock`; повторный `dataset()` при `Ok`
  переиспользует дайджест, но заново проходит структурный разбор, при `Err`
  возвращает кэшированную ошибку. `HeaderOnly` выполняет один разбор
  `HeaderOnly`; повторный `dataset()` на таком дескрипторе снова делает
  структурный разбор (кэшируется только SHA-256). При конкурентном первом
  вызове возможен параллельный разбор до установки `OnceLock` (корректность
  сохраняется); автономный `verify_payload()` не изменился. Численные
  `File::ephemeris()` (`octant-spk`/`octant-jpl`) разбирают и валидируют
  контейнер один раз (`Ephemeris::from_container`) и кэшируют `Ok` (ошибка
  разбора с этого пути не кэшируется, кэшированная `Err` возможна после
  `verify_payload()`); двойного разбора в режиме `Payload` нет.
- `MmapStore` — mmap только для чтения; `CopyStore` — опциональный
  `copy-fallback`. Снимки fstat/TOCTOU до/после открытия/отображения; Unix
  `O_NOFOLLOW`; Windows — проверка точек повторного разбора до открытия
  (финальная гонка — задокументированный остаточный риск).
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
  `sum_terms_4dates` и однодатные безопасные `sum_terms_1date_u16`/
  `sum_terms_1date_pairs`/`sum_terms_1date_sine`/`sum_terms_1date_cosine`
  (AVX2 `hadd_pd`+перестановка, запасной SSE4.1/переносимый, побитово как
  scalar, векторная проверка индексов); `force-scalar` закрепляет scalar,
  `simd` требует `std`. **Y3:** публичный `ValidatedTermIndices<'a>`
  (приватные поля; конструктор
  `KernelSet::validate_term_indices(index: &[u16], table_len) ->
  Option<ValidatedTermIndices>` — все индексы `< table_len`, предел 65 536;
  `as_slice/len/is_empty/table_len`), четыре безопасных
  `sum_terms_1date_{u16,pairs,sine,cosine}_prevalidated(..., &ValidatedTermIndices)`
  (проверка длин плоскостей и `trig.len() >= table_len` за O(1), затем SIMD без
  повторного сканирования индексов), проверяемые методы сохранены; x86-ядра
  `const CHECK: bool`; новых `unsafe`/allow нет (3 файла / 5 allow).
- **OPT-A:** публичный `PolyPhaseBank<'a>` (пять плоскостей `f64` `c0..c4` с
  шагом `count`, `cosine`, `is_consistent()`, `plane(k)`) и
  `KernelSet::poly_phase(&bank, t, amplitudes) -> (sum, rate)` для
  предвычисленной фазы `Σ_k c_k t^k`: AVX2+FMA — 8 термов за итерацию (хвосты
  4/1), SSE4.1 — 2 терма, portable/Scalar/Reference; `no_std`/`libm`;
  существующие `sin`/`cos`, `linear_phase`, `multi_arg_phase` и
  Чебышёв-ядра не менялись. `poly_phase` проверяет
  `coefficients.len() == 5*count` и `amplitudes.len() == count`; нового
  `unsafe`/allow нет (SIMD остаётся в `x86.rs`).
- `sincos/chebyshev.rs`: `chebyshev_eval_4dates` (4 даты × 3 компоненты) и
  `chebyshev_eval_4queries` / `chebyshev_eval_4queries_state` (4 произвольных
  запроса) — AVX2+FMA с запасными SSE4.1/scalar, безопасный код (без новых
  `unsafe`), диспетчеризация во время выполнения через обнаружение
  возможностей. Добавлены const-generic AVX2+FMA-ядра `K = 1..16` с
  трёхкомпонентными вариантами (`chebyshev_eval_3comp_*`, 4 даты/4 запроса) и
  одноразовая диспетчеризация `ChebKernel`.
- `x86.rs` — единственный SIMD-модуль `unsafe` в workspace (1 allow).

---

## 4. Аналитические теории

### 4.1. VSOP87 (`octant-vsop87`)

- Варианты A–E, `theory_id` 1–5, 42 исходных файла, 726 секций, 208 823 члена,
  5 308 032 Б (размер не изменился от v5; полезная нагрузка банков та же,
  изменились версия/магия/схема/домен корня и SHA-256).
- Секции `LINEAR | PER_TERM_PHI | ZERO_S`, `bank_mode = 2`, `time_unit = 1`
  (юлианское тысячелетие), плоскости `C`, `phi0`, `phi1` (24 Б/член; `S = 0`).
- `Dataset` кэширует `Container` и выбранный `KernelSet`; `state`/`position`
  используют zero-copy `F64Array::as_slice` на выровненном little-endian или
  стековое декодирование (чанк 16, `TERM_CHUNK`); батчи `states_into`
  (4 даты/проход) и `states_for_bodies_into` (`parallel`).
- **OPT-C:** валидация и построение кэша объединены в один проход
  `build_checked` (один разбор контейнера, без повторного `schema6_bank`);
  нативные срезы используются для `max_argument` и проверки sine-плоскости
  (fallback для невыровненных/BE); `states_for_bodies_into` для одного тела
  идёт без rayon, для ≥ 2 — прежний параллельный путь. Загрузка: `from_bytes`
  2,24 → 1,36 мс (0,65×), `File::dataset` warm 0,85 → 0,38 мс (0,45×).
- Точность: `vsop87.chk` 420/420; расхождения ядер — `≤5.7e-14 AU` (A/C/E),
  `≤1.6e-10 AU` на L B/D, `≤2.3e-13 AU/day`.

### 4.2. ELP2000-82B (`octant-elp2000`)

- `theory_id = 10`, Луна `body_id = 12`, система 4 (геоцентрическая эклиптика
  J2000), LBR, угл. сек+км, `time_unit = 2`, 36 секций, 37 872 члена,
  1 135 616 Б (размер v5 сохранён; SHA-256 файла `c43c9353…200ba4a3`, корень
  полезной нагрузки `f1fd0e5e…f6b228d`).
- ELP1–3: с несколькими аргументами (`OCTBANK5`, `MULTI_ARG|HAS_COEFS|HAS_CAL|ZERO_B|
  ZERO_CAL_B`; `A`, `m`, `B1..B6`, 5 частных производных; `B`/`cal.b` —
  логические нули, частные производные применяются); ELP4–36: линейные
  по-членные (`LINEAR|PER_TERM_PHI|ZERO_C`; `S=A`, `phi0`, `phi1`).
- Калибровка Table G/H, точность Table H 5,241e-6 км;
  `state`/`state_cartesian`, `state_batch`, `SeriesAudit`, `extrapolate`.
- `no_std` требует `libm` (`sqrt`/`atan2`), аллокатор для подготовленных
  амплитуд/таблиц. **OPT-C:** предвыделение `Vec` main(3) и linear(33);
  аллокации `from_bytes` 9/38 408 → 5/26 416 Б, `File` 12 → 8.

### 4.2.1. ELP/MPP02 (`octant-elpmpp02`)

- `theory_id = 11`, Луна `body_id = 12`, система 4 (геоцентрическая эклиптика
  J2000), LBR, units 4 (угл. сек + км), TDB, `time_unit = 2`, `arg_set = 2`,
  `param_set = 2` (LLR) / `3` (DE405), `bank_mode = 3` (несколько аргументов),
  `arg_max_power = 4`, `term_schema = 9`, `OCTBANK5` v5. 14 секций, 35 901
  член (основные 2 645 + возмущения 33 256), 1 444 928 Б на вариант (данные
  только через загрузку, не коммитятся; конвертер пишет v6, прежние v5-кэши
  требуется переконвертировать). Раскладка полезной нагрузки не менялась.
- Основная задача: 3 секции с 4 аргументами `[D, lp, l, F]`, синус
  долготы/широты и косинус расстояния (`kind = 3`), `ZERO_B`, калиброванные
  `A_eff` (включая `−2A·DELNU/3` в расстоянии) материализуются конвертером;
  возмущения: 13 аргументов `[D, lp, l, F, Me..Ne, zeta]`,
  `A = sqrt(S²+C²)`, `B = atan2(C, S)`, группировка по `alpha = 0..3`
  (`series_id = 2..5`; координата 2 при `alpha = 3` пуста → секции нет).
- Формулы повторяют `ELPMPP02.for` (INITIAL/READFILE/EVALUATE, поправки
  LLR/DE405 и Table 6, Laskar `P/Q`, W1/δW2/δW3, `p(1..8)`, `ζ`, `T^alpha`,
  аналитические производные; `B6` не используется). **OPT-A:** фаза каждой
  секции раскладывается один раз при загрузке в 5 полиномиальных плоскостей
  `t^0..t^4` (порядок сложения Fortran `READFILE`), `ArgumentBound` строится
  по `max|ck|`, удалены `Vec<Series>` и runtime-множители; `Elpmpp02` хранит
  коэффициенты в `Cow` (`Owned` из `from_bytes`, `Borrowed` из
  `OnceLock`-кэша `File`), `File` кэширует блок+`ArgumentBound` (повторный
  `dataset` — 0 аллокаций). Члены считает
  `octant-series::KernelSet::poly_phase` над `PolyPhaseBank` (AVX2 8
  термов/итерацию, SSE4.1 2, portable/Reference; переключение на эталонное
  ядро при экстраполяции); `state`/`state_batch` — 0 аллокаций,
  `state_batch` бит-идентичен `state`. Парные замеры MPP02 — 2,01× на
  `state_cartesian` (633 945 → 314 994 нс), 1,83–2,17× на батчах, инструкций
  ~2,15× меньше; загрузка `from_bytes` 1,64×/1,39× (`HeaderOnly`/`Payload`),
  аллокации 3 → 1 (1 436 040 Б). Точность: Table 8 без изменений, реплика
  Fortran `READFILE`/`EVALUATE` на 41+16 датах в допусках 1e-4 км /
  1e-3 км/сутки (официальная сетка в этом раунде не запускалась); см.
  [`elpmpp02.md`](elpmpp02.md).
- Валидность — консервативное окно проекта `J2000 ± 4000` лет
  (JD 990 545…3 912 545); `validity`, `extrapolate`, `state_batch`
  (`parallel`), `File` с `Verify::Payload/HeaderOnly`, env
  `OCTANT_ELPMPP02_FILE`, имена `elpmpp02.octant`/`elpmpp02-llr.octant`/
  `elpmpp02-de405.octant` в белом списке. `no_std` требует `libm`;
  `forbid(unsafe_code)`; фича фасада `elpmpp02` не по умолчанию. См.
  [`elpmpp02.md`](elpmpp02.md).

### 4.3. Планетарные теории (`octant-planetary`)

- VSOP2013/2010, TOP2013/2010: `theory_id` 6–9, эллиптические элементы →
  `ELLXYZ` → гелиоцентрические состояния J2000; `state_icrf` — поворот к ICRF;
  `Strategy::Shared` (по умолчанию, `sin`/`cos` на уникальный аргумент) и
  `Dense`; `Workspace`; батчи по датам, блокировка по 4 датам, опциональный
  `parallel`. Одиночный путь `Shared` использует SIMD
  `KernelSet::sum_terms_1date_*` (AVX2/SSE4.1/переносимое, побитово как
  scalar); 4-датные/параллельные пути в Y3 не менялись. **Y3 (историческая
  база):** `SectionData::new` один раз валидирует план индексов (нативный срез
  → `ValidatedTermIndices`; откат для невыровненных/BE — проверяемый байтовый
  путь), `sum_terms` вызывает `*_prevalidated`; `Dataset::build`/`arguments`
  документируют инвариант `trig.len() == ArgumentTable::len()`;
  `forbid(unsafe_code)` сохранён. Профиль одного Jupiter `state_with`:
  `validate_indices_u16_avx2` занимал 6,59% циклов → исчез; `sum_terms`
  66,5→73%, `batch_avx2` 11,7→14,2%, `elements_at` 12,8→10,5%, инструкций
  −1,27–1,45%; парные медианы однодатных: медиана +1,98%, геом. среднее
  +2,18% (15/16 сценариев >0), batch4/64/512, VSOP87, ELP, System 64/1000 —
  Δинструкций 0%, хеши выходов побитово идентичны. **OPT-C:** предвыделение
  `bodies`/`sections`; нативный fast-path `fill_trig_4dates` и параллельной
  заливки (без `from_le_bytes` для выровненных, fallback сохраняется);
  `Dense` (`dense_with`) батчит по 32 члена через
  `KernelSet::sin_cos_batch` вместо `sin_cos4` каждые 4 члена (порядок
  аккумуляторов/свёртки сохранён, бит-идентично): VSOP2013 EMB `Dense
  state_with` 5,071 → 3,252 мс (0,64×, −8,7% инструкций), `Dense batch64`
  551,1 → 415,8 мс (0,75×), TOP2013 Jupiter `Dense state_with` 0,715 → 0,389
  мс (0,54×); `Shared`/VSOP/ELP/System 64/1000 — паритет в шуме. Аллокации
  `from_bytes`: VSOP2013 54/333 376 → 12/148 456 Б, TOP2013 34/250 736 →
  8/94 552 Б; остаточные — `Planetary::bodies()` `Vec`, parallel-batch 4–5
  вызовов/6–7,6 КБ (rayon). Загрузчик `File::dataset()` разбирает `Container`
  один раз в режиме `Payload` (см. §2.3).
- Планетарные контейнеры доступны только через загрузку; размеры не меняются
  между v4/v5/v6 (VSOP2013 52 411 520 Б, VSOP2010 50 777 280 Б, TOP2013
  6 752 320 Б, TOP2010 5 461 440 Б; всего 115 402 560 Б; 27 секций `ZERO_S`,
  1 910 `INTERLEAVED_SC`). Конвертер пишет v6 (изменились версия/магия/схема/
  домен корня и SHA-256; локальные v5-кэши переконвертировать).
- Валидность из секций + проверка во время выполнения
  `InvalidValidity`/`TheoryWindowMismatch`; `.ctl` худшее 5,106e-11 (допуск
  5,198e-11), дальний диапазон 4,814e-9 а. е. (допуск 1e-8).

### 4.4. `octant::system`

Смешанные цели (планеты нескольких теорий + Луна) в матрицу с приоритетом
даты; `Parallelism::{Auto, Sequential, Dates, Targets, Both}`; длинные серии
(≥4 дат) используют 4-датный батч-путь; единицы нормализуются
`SystemState::to_cartesian_au()`; атомарная валидация длин/дат; см.
[`system.md`](system.md). **OPT-C:** `Plan`/`Group` хранят цели inline-списком
`InlineList` до 16 элементов (для длинных запросов — spill в heap); 1-датный
план в `Sequential`/`Dates` не аллоцирует (6/336 Б → 0/0), 64/1000
steady-state — 0/0; производительность на 64/1000 — паритет в шуме, биты
совпали; тест spill добавлен.

### 4.5. Астрономический слой (`octant-time`, `octant-frames`, `octant-stars`, `octant-apparent`, `octant-events`, `octant-observer`)

- **`octant-time`** (безусловно `no_std`, без `alloc`/`libm`, только
  `octant-core`, фич нет): `Epoch<S>` (`day: i64` от MJD 51544 + `sec: f64`)
  и `TimeDelta`; шкалы `Tai`/`Tt`/`Tdb`/`Tcg`/`Tcb`/`Utc`/`Ut1`; TAI↔TT
  (`TTMTAI = 32.184` с), TT↔TDB по полной геоцентрической модели ERFA
  `eraDtdb` (787 членов + поправка масс JPL, `tdb_minus_tt_geocentric`),
  TT↔TCG (`ELG`, эпоха 1977-01-01), TDB↔TCB (`ELB`, `TDB0`); календарь
  Julian/Gregorian (явный выбор, годы `-4799..=9999`,
  `GREGORIAN_REFORM_MJD = -100_840`) и ISO 8601
  (`parse_iso8601`/`format_iso8601`, форматирование в буфер вызывающего);
  `LeapTable::iers()` (42 записи ERFA `dat.c`: 14 drift 1960–1971 + 28
  скачков 1972–2017, `"IERS-Bulletin-C-2017"`); `EopTable`/`EopSample` с
  линейной интерполяцией `UT1−TAI` в TAI и `MissingEop` вне покрытия.
  `LeapTable::new` и `EopTable::new` валидируют непустоту, диапазон дат,
  монотонность, конечность и физические пределы (`|UT1−UTC| <= 2 с`,
  `|xp|,|yp| <= 1″`, `|dx|,|dy| <= 100 mas`; для leap — `|offset| <= 100 с`,
  `|rate| <= 1 с/сутки`, шаг `+1 с`); `Eop` имеет приватные поля,
  `Eop::new` (`|UT1−TAI| <= 1000 с`) и геттеры `ut1_minus_tai()`/
  `orientation()`. Конструкторы `Epoch` возвращают `NonFinite`/`OutOfRange`
  на экстремальных значениях; UTC `jd_parts`/`from_jd_parts` необратимы
  внутри `23:59:60` (для leap-метки — `new`/`from_civil`).
  Явный мост `Epoch<Tdb>::to_julian_date`/`from_julian_date` к
  `octant_core::JulianDate<Tdb>` (потеря ~40,2 мкс около J2000);
  детерминированная математика без `libm`/`std`/`mul_add` (doc-hidden
  `__math` для остальных крейтов): точный IEEE `fmod`, Cody–Waite до
  `6.7e9` и Payne–Hanek для больших аргументов `sin_cos` (нефинитные →
  `NaN`).
- **`octant-frames`** (`no_std`, без `alloc`, `octant-core` + `octant-time`):
  `Mat3`/`Rot3`/`Transform` с производными по TT-суткам
  (`apply_state_per_day`/`apply_state_per_second`); маркеры `Icrs`/`Gcrs`,
  `EquatorJ2000`, `EclipticJ2000`, `EquatorOfDate`, `TrueEquatorOfDate`,
  `Cirs`, `Tirs`, `Itrs`; IAU 2006 P03 (`obl06`, `pfw06`, `fw2m`,
  `frame_bias`, `precession_bias`) + IAU 2000B (`nut00b`, 77 членов) и
  `PnModel::Iau2006_2000B` по умолчанию; под фичей `iau2000a` —
  `nut00a`/`nut06a` и `PnModel::Iau2006_2000A` (678+687 членов
  `tables_2000a.rs`; без фичи `FrameError::ModelUnavailable`);
  ICRS↔EclipticJ2000 (наклонность IAU 2006 `84 381.406″`),
  ICRS↔EquatorJ2000, ICRS→средний/истинный экватор даты; `era00`,
  `gmst06`, `gast06`, `eors`, CIO `s06`, `c2ixys`, `gcrs_to_cirs`,
  `pom00`, `sp00`, `gcrs_to_itrs`/`itrs_to_gcrs` (`W·Rz(ERA)·Q`);
  `geodetic_to_itrs`/`itrs_to_geodetic` (WGS84, метры/радианы) и
  `observer_gcrs`. `c2ixys`/`eors`/геодезические функции возвращают
  `Result` и проверяют домен (`NonFinite`/`OutOfRange`/`GeodeticDomain`);
  `is_orthonormal` отклоняет нефинитные элементы и некорректный `tol`.
- **`octant-stars`** (ядро `no_std` по умолчанию `default = []`, без
  `alloc`/`libm`; фичи `std`/`mmap`/`copy-fallback`; зависит от
  `octant-data` и `octant-time`): `Star` (приватные поля, конструкторы
  `new`/`from_julian_year_tdb`, нормализация RA, пределы полей),
  `CatalogEpoch` (`J1991_25`/`J2000`/`J2016`, конвертеры), `StarError`
  (`Container(DataError)`), `StarCatalog`/`StarEntry`/`StarEntries` над
  `OCTSTR1` (`from_bytes*`/`from_store*`, `bytes`/`bank`/`raw_bank`/`len`/
  `is_empty`/`entry`/`get`/`iter`/`find_by_id`/`resolve_id`/
  `epoch_bounds`), `File` (`stars.octant`, `OCTANT_STARS_FILE`, алиас
  `OCTANT_STAR_CATALOG_FILE`, `Verify::Payload` по умолчанию, `OnceLock`-
  кэш проверки). Реальных данных в крейте нет: Hipparcos-2/Gaia —
  fetch-only (`xtask stars`, `scripts/fetch-star-catalog.sh`); схемы 1 —
  без фотометрии и углового индекса.
- **`octant-events`** (безусловно `no_std`, без `alloc`/`libm`,
  `forbid(unsafe_code)`; зависит от `octant-time`/`octant-frames`/
  `octant-apparent`, фича `iau2000a`): `EventWindow` (`new`/`lunar`/
  `planetary`), `SearchOptions` (`#[non_exhaustive]`, дефолты `max_iter=64`,
  `time_tol_seconds=1e-3`, `value_tol=1e-10`, `angular_guard_rad=π/4`,
  `derivative_step_seconds=60`, `max_depth=8`, `max_samples=100_000`,
  `max_events=256`), `EventsError<E>`; `find_lunar_phases`,
  `find_longitude_aspects`, `find_minimum_separations`,
  `find_greatest_elongations`, `find_angle_crossings`/
  `find_first_angle_crossing`; `Illumination`; `Direction`/
  `DirectionPair`/`AngleCoordinate`/`true_equator_of_date`/
  `true_ecliptic_of_date`/`longitude_rad`/`right_ascension_rad`/
  `declination_rad`. Полуоткрытое окно `[start, end)`, adaptive guard,
  Brent/golden-section, лимиты, `Ambiguous`/`NoConvergence`/`TooManyEvents`;
  видимая величина (S3) и затмения/покрытия (S4) отложены. См.
  [`events.md`](events.md).
- **`octant-apparent`** (безусловно `no_std`, `octant-core`/`octant-time`/
  `octant-frames`/`octant-stars`, фича `iau2000a`): состояния
  `BarycentricState`/`GeometricState`/`EarthSunState`, `Site`/`ObserverState`
  (`from_tai`/`from_utc`, обязательные `LeapTable`/`EopTable`, адаптер
  Земли/Солнца), порты ERFA `ab`/`ld`/`ldsun`/`pmpx`/`pmsafe`/`starpm`/
  `starpv`/`pvstar`, `StarExt` (`propagate_to`/`astrometric`/`apparent`/
  `apparent_with_options`), `apparent_star`, `geometric_body`/
  `astrometric_body`/`apparent_body`/`apparent_body_geometric`, стадии
  `GeometricPlace`/`AstrometricPlace`/`ApparentPlace`, опции светового
  времени (`max_iter=16`, `tol_days=1e-13`) и дефлекции
  (`Deflection::{Solar, None}`). `ApparentPlace` уже включает суточную
  аберрацию. Ограничения: нет планетных дефлекторов и топоцентрической
  `TDB−TT`; `exact_space_motion` → `ApparentError::UnsupportedOption`.
- **`octant-observer`** (`no_std`-ядро + `std`, `iau2000a`;
  `octant-core`/`octant-time`/`octant-frames`/`octant-apparent`):
  zero-alloc парсеры `parse_finals2000a_into`/`parse_c04_into`/
  `parse_leap_seconds_into`/`parse_leap_dat_into` (строгие форматы,
  `PredictionPolicy`, `EopMeta`, `EopError`), `std`-обёртки `EopFile`/
  `LeapFile` с чтением регулярных файлов и лимитом размера; `Weather`/
  `Refraction`/`refco`; `observe`/`ObservedPlace` (CIRS→ITRS→ENU, азимут
  N=0/E=π/2, рефракция, `hob`/`rob`/`eo`); `find_rise_set`/
  `find_meridional_transits` (сетка + bracket + Brent, `RiseSetOptions`/
  `RiseSetKind`/`RiseSet`/`TransitSet`/`RiseSetError`). Ограничения:
  C04 12h `UnsupportedSampling`, рефракция только при истинной высоте >3°
  (`RefractionDomain` отображается в `ObserverError::OutOfRange`), данные
  не загружаются библиотекой (скрипт `scripts/fetch-iers-eop.sh`).
- **Общие ограничения:** `Wdot`/`sdot` и производные поправок CIP равны
  нулю, `Qdot` и скорость ERA включены; TDB−TT только геоцентрическая;
  встроенной таблицы EOP нет, библиотека не ходит в сеть; leap seconds
  покрывают 1960–2017; `OCTAUX1` для EOP/leap (`aux_kind = 1/2`) не
  реализован; реализованы PCK-схема (`aux_kind = 3`, `aux_schema = 1`,
  `OCTPCK1`; см. [`pck.md`](pck.md)) и звёздный каталог (`aux_kind = 4`,
  `aux_schema = 1`, `OCTSTR1`; см. [`stars.md`](stars.md)); события —
  MVP без видимой величины и затмений ([`events.md`](events.md)).
- **`octant-pck` не содержит ERFA-производного кода/таблиц** и не требует
  `LICENSE-ERFA` в `.crate` (проверка `check-crate-contents.sh` его включает,
  но требуемый список для него пуст); frame bias ICRS↔J2000 берётся из
  `octant_frames::icrs_to_equator_j2000()`, а зависимость `octant-frames`
  несёт `LICENSE-ERFA`.
- **Данные ERFA v2.0.1:** `data/erfa/` (`LICENSE`, `dat.c`, `dtdb.c`,
  `nut00a.c`, `nut00b.c`, `s06.c`, `SHA256SUMS`, `PROVENANCE.md`;
  BSD-3-Clause; 6 файлов / 226 900 Б) не входит в `.crate`; таблицы
  генерируются `cargo xtask erfa gen` и проверяются `cargo xtask erfa check`
  (`crates/octant-time/src/tables.rs`, `crates/octant-frames/src/tables.rs`,
  `crates/octant-frames/src/tables_2000a.rs`); `LICENSE-ERFA` копируется в
  `octant-time`, `octant-frames`, `octant-apparent`, `octant-observer`.
  Формулы и golden-векторы — ERFA v2.0.1 (коммит
  `9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`).
- **Фасад:** `octant::time` (фича `time`), `octant::frames` (фича `frames`,
  подразумевает `time`), `frames-iau2000a` (подразумевает `frames` и
  пробрасывает `iau2000a` в `apparent`/`observer`/`events`), `apparent`
  (подразумевает `frames`, реэкспортирует `octant::apparent`/
  `octant::stars`), `observer` (подразумевает `apparent`, реэкспортирует
  `octant::observer`), `events` (подразумевает `apparent`, реэкспортирует
  `octant::events`) и `pck` (подразумевает `frames` → `time`,
  реэкспортирует `octant_pck` как `octant::pck`) — все выключены по
  умолчанию; `std`/`mmap`/`copy-fallback` фасада пробрасываются в
  `octant-stars?` (`octant::stars::File` доступен при `apparent`/`events` +
  `std` + `mmap`/`copy-fallback`), `std` также пробрасывает
  `octant-observer?/std`. `octant::Tdb` остаётся маркером `octant-core`,
  `octant::time::Tdb` — маркером эпохи. Подробно —
  [`astronomy.md`](astronomy.md), [`stars.md`](stars.md),
  [`events.md`](events.md) и [`observer.md`](observer.md).

---

## 5. Численный конвейер: `octant-spk`, `octant-jpl`, `xtask spk`

### 5.1. `octant-spk`

- Читает только численные секции v6 (`bank_kind = 2`, каноническая система
  `frame_scheme = 0`, `frame_id = 5`, XYZ, км/км-с, TDB); отклоняет чужие
  системы/единицы/координаты/шкалы времени на этапе `Ephemeris::build`.
- Граф `(target, center)`: BFS с обратными рёбрами (обратный шаг вычитает
  состояние), произвольная глубина, отрицательные ID, обнаружение циклов;
  выбор банка при нескольких на паре — `preferred`, затем `priority`, затем
  `series_id`. Отсутствие пути — `MissingSegment`; вне покрытия —
  `OutOfRange`. При `build_graph` для графов ≤ 64 узлов предвычисляются
  all-pairs кратчайшие пути (для больших контейнеров — откат к прямому ребру),
  есть компактный `FastPathCache` для коротких путей.
- `state_km`, `state_km_et`, `state_au`, `state_au_et` и `_with(Workspace)`;
  батчи `state_batch`/`state_et_batch`/`state_km_batch`/`state_km_et_batch`
  (проверяют длину, конечность времени, покрытие всех дат до записи);
  `states_many*` для произвольных `Query`/`QueryEt` (запросы группируются по
  `(target, center)` до 8 групп по 4 даты и векторизуются без heap-аллокаций).
  `Workspace` (**2880 Б**, ранее 2856 Б) кэширует топологию
  пути/`FastPathCache`, табличные/MDA-брекеты, план Эрмита (обратные
  знаменатели) и коэффициенты Ньютона, разобранную запись MDA и дескриптор
  записи `ChebTable` (`ChebTableCache`). Батчи/`states_many` имеют быстрые пути
  без BFS и повторной валидации. `path`/`path_et`/`paths` доступны при `std`.
- **OPT-B:** внутренние быстрые представления `FastCheb`
  (`ChebFast`/`ChebVelocityFast`): кодировка 3 `ChebVelocity` (SPK type 20,
  EPM2021/EPM2021H) читается как zero-copy непрерывный срез коэффициентов с
  O(1) индексом равномерной сетки и трёхкомпонентным ядром `chbigr3`
  (бит-в-бит). `Tabular` использует трёхкомпонентные ядра
  `lgresp3`/`lgrint3`/`hrmesp3`/`hrmint3`/`lgrint_planned3`/`hrmint_planned3`,
  const-generic стековые буферы (окно ≤ 8), contiguous-срезы/блочный индекс;
  plan-путь type 18 применяет кэшированный `1/denom` (последние биты
  отличаются, тесты допусков проходят). MDA — contiguous и запись прямо в
  `Workspace`; `ChebTable` — 3-компонентный Кленшоу value+derivative за проход
  с `ChebTableCache`. Загрузка: `Ephemeris::from_bytes` делает 5–6 аллокаций
  (DE440s/INPOP/EPM; было 43/43/60; `File` 46 → 9) за счёт точных ёмкостей
  `Vec`, плоского BFS без `Vec<Vec>` и `sort_unstable_by_key`.
- Вычислители кодировок 1..7 — портированные алгоритмы SPICE
  (`SPKE01/05/08/09/12/13/14/15/17/18/19/20/21`), Кленшоу для Чебышёва,
  `LAGRANGE18` — окно SPKR18/SPKR19 с усечением на границе; кодировка 7 требует
  `std`/`libm`. Равномерный Чебышёв читается через zero-copy `ChebFast`
  (предвычисленные смещения/шаг/обратный радиус/записи, O(1) индекс без
  `floor`/`while`; записи кратны 8, 64-байтового выравнивания записи не
  требуется); type 17 — через `EquinoctialFast`; плоскости читаются через
  `as_slice` вместо `get`.
- SIMD: равномерный Чебышёв — O(1) индекс записи + const-generic AVX2+FMA
  Кленшоу `K = 1..16` и трёхкомпонентные ядра на 4 даты/4 запроса
  (диспетчеризация один раз через `ChebKernel`); `force-scalar` — откат для
  переносимости. Производительность и точность — [`benchmarks.md`](benchmarks.md)
  и [`jpl.md`](jpl.md).
- `File`: `OCTANT_SPK_FILE` → `OCTANT_JPL_FILE` → `OCTANT_DATA_DIR/
  jpl_de.octant`; по умолчанию `Verify::Payload`; численный лимит 16 ГиБ;
  `ephemeris()` разбирает один раз (`from_container`), кэширует `Ok` (кэш
  ошибки — только через `verify_payload()`).
- `EvalError::{Container, MissingSegment, OutOfRange, UnsupportedFrame,
  NonFiniteTime, LengthMismatch, UnsupportedEncoding, InvalidRecord}`.
- Конвейер используется и для внешних источников только через загрузку:
  INPOP21a (IMCCE, SPK type 2, 13 секций, ±100/±1000 лет), EPM2021 (ИПА РАН,
  SPK type 20 velocity Chebyshev + TT−TDB + 9 малых тел, 22 секции) и
  EPM2021H (ИПА РАН, входной SPK 10 977 106 944 Б, type 20/2, 22 сегмента,
  покрытие JD −3 100 000 … 8 000 000; полностью скачан и потоково преобразован
  в v6-контейнер 10 941 680 064 Б, 22 секции, 81,626 с; MaxRSS 10 728 292 КБ
  включает mmap-страницы 11 ГиБ входа; сквозная проверка parse/state в release
  выполнена интегратором: `real_numerical_sources` с
  `OCTANT_EPM_SPK=…/epm2021h.octant` прошёл, 2 passed — геоцентрическая Луна
  против DE440s в допуске 10 м, parse/verify Payload, покрытие). Скрипты
  `scripts/fetch-numerical-sources.sh` и
  `scripts/convert-numerical-sources.sh`; контейнеры в
  `~/.cache/{inpop21a,epm}-converted`; `.bpc` (лунная либрация) не
  преобразуется этим SPK-конвейером — для неё отдельный `xtask pck` и
  `octant-pck` (см. §5.5 и [`pck.md`](pck.md)). Для `ftp.iaaras.ru`
  fetch-скрипт при ошибке TLS (истёкший
  сертификат/`Unexpected TLS EOF`) повторяет запрос с `curl -k` и
  предупреждением в stderr, проверяя размер и SHA-256
  (`OCTANT_FETCH_INSECURE_TLS=1` — принудительно только для EPM-хостов). См.
  [`numerical-sources.md`](numerical-sources.md).

### 5.2. `octant-jpl`

- `Body` (`Mercury`…`Pluto`, `Earth`, `Moon`, `Sun`, `Emb`, `*Barycenter`);
  `state*` (а. е./а. е.-сутки) и `*_km*`; `state_helio*`, `state_geo*`,
  батчи; `coverage(body)`, `validity`, `segments`, `container`, `spk`.
- **OPT-B:** при создании `Ephemeris` строится битовая маска planet-centered
  банков (устранён повторный скан `has_segment` в горячих путях), поэтому
  `octant-jpl` DE440s Mars/Jupiter `single` ускорены в 13,5×/14,25× (1 209 →
  89,7 нс / 1 167 → 81,9 нс), Mars `batch64` — 1,43×; Earth/Moon ~1,0×.
- Планетные варианты используют сегмент планеты
  (`199`/`299`/`399`/`499`/…) при наличии, иначе барицентр; Earth `399←3←0`,
  Moon `301←3←0`; Солнце `10←0`. Ядра DE обычно хранят только барицентры
  гигантов/Плутона (разница до ~1754 км у Плутона).
- `EvalError` — надмножество `octant-spk` с `body_id` и `UnsupportedBody`.
- Фасад `octant`: `spk`/`jpl` выключены по умолчанию.

### 5.3. `xtask spk convert` (потоковый)

1. `--raw <spk|dir>...` (каталог → отсортированные `*.bsp`), mmap только для
   чтения;
2. проход 1 — каталог сводок DAF (`ND=2, NI=6`, LE/BE), типы
   1/2/3/5/8/9/12/13/14/15/17/18/19/20/21, type 19 раскрывается в отдельные
   банки; type 4/6/7/10/16/неизвестный → `UnsupportedSpkType`;
3. системы координат: NAIF 1 тождественная, 17 ECLIPJ2000 (поворот X
   84381.448″), 1900017 ECLIPJ2000_DE405 (поворот X 84381.412″),
   пользовательские `--fixed-frame`; поворот коэффициентов/состояний (type 17
   — RA/Dec полюса); MDA при нетождественном повороте →
   `UnsupportedFrameRotation`; динамические/связанные с телом →
   `UnsupportedDynamicFrame` или `--skip-unsupported-frames` с записью в
   метаданные;
4. `plan_banks`: слияние по `(target, center)`/раскладке в `BTreeMap`
   (O(n log n)), более поздний вход приоритетнее, полуоткрытые интервалы,
   смежные границы сохраняются; `series_id` назначается на пару;
5. запись во временный файл: заголовок-заполнитель → таблица секций → банки
   (выровнены по 64) → JSON метаданных → дополнение до 64 (конец содержимого —
   `chunk_table_offset`); `PayloadWriter` форматирует содержимое в 4-MiB
   staging-буферы, выделенный работник пишет их и за один проход считает
   SHA-256 каждого 4-MiB чанка (`sha2`/SHA-NI, без дополнительного прохода),
   затем пишет таблицу чанков, нулевое дополнение и корень; входной SHA-256
   считается в фоновых ограниченных потоках параллельно разбору/записи; seek
   заголовка; `sync_all`; атомарное `rename`;
6. `spk inspect`, `spk dump` для просмотра SPK/контейнеров; псевдоним `jpl`;
   `spk convert --source-manifest FILE` переносит provenance Horizons;
   `rewrap-v5` удалён, `rewrap-v6` не реализован.

### 5.4. Аналитические конвертеры `xtask`

- `convert`/`check` = `vsop87 convert6`/`check6`; `elp82b convert/check`/
  `convert6`/`check6`/`dump`; `elpmpp02 convert/check` (только через загрузку,
  отказ писать в git-репозиторий, Table 8); `planetary convert/check`; общий
  `xtask/src/container4.rs` (запись заголовка/секции/`OCTBANK5`/`OCTNUM5` v6,
  чанковый SHA-256 v6 `seal_container_v6`, атомарная запись). `check`
  пересобирает побайтово, сверяет manifest/SHA256SUMS и побитовое совпадение
  членов.
- `scripts/fetch-elpmpp02.sh` (9 файлов, 3 674 705 Б,
  SHA-256/Content-Length), `scripts/fetch-horizons-spk.sh` (Horizons SPK
  малых тел, чанки ≤ 200 лет, `manifest.json`), `scripts/fetch-small-body-catalog.sh`
  (MPCORB/SBDB, `--accept-license`, fetch-only) и
  `scripts/{fetch,convert}-numerical-sources.sh`
  (INPOP21a/EPM2021/EPM2021H, возобновление `.part`,
  SHA256SUMS.<source>, безопасная распаковка tar, уведомления о лицензиях;
  TLS fallback `-k` только для EPM-хостов при ошибке сертификата/обрыве с
  предупреждением в stderr и проверкой размера/SHA-256,
  `OCTANT_FETCH_INSECURE_TLS=1`; конвертация через `xtask spk convert`).
- Все аналитические конвертеры пишут `format_version = 6`, `term_schema = 9`,
  `OCTBANK5` `bank_version = 5`, `CHUNKED_SHA256`, таблицу чанков/корень;
  раскладка полезной нагрузки не изменилась.

### 5.5. Лунная PCK-ориентация: `octant-pck` и `xtask pck`

- **`octant-data`:** `OCTAUX1` (`bank_kind = 4`, `aux_kind = 1..=4`,
  `service_id = 2..=5`; поддерживаются `(3, 1)` PCK и `(4, 1)` звёздный
  каталог) и zero-copy `AuxBank`/`PckBank`/`PckSegment`/
  `StarCatalogBank`/`StarRecord` (`PckBank::parse`/`StarCatalogBank::parse`,
  `AuxBank::{pck_orientation, star_catalog}`,
  `Section::{aux_bank, pck_bank, star_catalog}`, `Container::{aux_bank,
  pck_bank, star_catalog}`, `TermView::Aux`); новые ошибки
  `UnsupportedAuxKind`, `UnsupportedAuxSchema`, `CorruptAuxBank`,
  `NonFiniteAuxValue`. Лимиты
  `MAX_PCK_SEGMENTS = 65 536`, `MAX_RECORDS_PER_BANK = 10_000_000`,
  `MAX_PCK_DEGREE = 32`, `MAX_ABS_EPOCH_ET = 1e14`, `MAX_STAR_ENTRIES =
  10_000_000`, `MAX_STAR_NAME_LEN = 256`, `MAX_STAR_NAME_POOL_BYTES = 64 МиБ`;
  `OCTCAT1` не затронут.
- **`xtask pck`:** `inspect`/`convert`/`check`; DAF/PCK `ND = 2, NI = 5`,
  little/big-endian, один или несколько сегментов; PCK type 2 (коэффициенты
  углов) и type 20 (интегрирование скоростей, степень `D → D+1`, вход ≤ 31);
  `base_frame_id != 1` отклоняется; `.tf` — строгий минимальный KPL
  (`FRAME_*`, `TKFRAME_*`, только `SPEC='MATRIX'` с единичной матрицей,
  алиасы/имена — в метаданные); `--source-manifest` — строгий JSON ≤ 1 МиБ;
  запись атомарная (`tmp` + `fsync` + повторная проверка + `rename`).
- **`octant-pck`:** `#![cfg_attr(not(feature = "std"), no_std)]`,
  `forbid(unsafe_code)`, без аллокаций в вычислителе; фичи
  `default = ["std", "mmap"]`, `std`, `mmap`, `copy-fallback`; `Pck`,
  `LunarOrientation`, `Orientation`, `FrameInfo`, `Workspace`, `PckError`,
  `File` (`lunar.octant`, `OCTANT_PCK_FILE`/`OCTANT_LUNAR_PCK_FILE`,
  `Verify::Payload` по умолчанию, OnceLock-кэш проверки); Clenshaw
  значения+производной, `R = Rz(psi)·Rx(theta)·Rz(phi)`,
  `rotation_from_icrs` (frame bias ICRS↔J2000, ~20 mas), стык выбирает
  правый сегмент, зазор/вне покрытия — `OutOfRange`, без экстраполяции;
  `orientation_batch` + `Workspace`, `LengthMismatch`, `InvalidMatrix`.
- **Данные:** только fetch-only `scripts/fetch-lunar-pck.sh`
  (allowlist EPM2021/INPOP21a m100/NAIF DE421, `--accept-license`,
  `--dest` вне репозитория, `.part`, pinned size/SHA-256, `SHA256SUMS(.pck)`,
  `manifest.json`, TLS fallback `-k` только для `ftp.iaaras.ru` по ошибке TLS
  или `OCTANT_FETCH_INSECURE_TLS=1`); `.bpc/.tf` и сконвертированные
  `.octant` не входят в git/`data/`/`.crate`/архив. EPM2021H/m1000 `.bpc` не
  проверялись и не загружаются скриптом.

### 5.6. Звёздный каталог: `octant-stars` и `xtask stars`

- **`octant-data`:** `OCTSTR1` (`aux_kind = 4`, `aux_schema = 1`,
  `service_id = 5`, `bank_mode = 4`) — 128-байтовый заголовок, 13
  SoA-колонок с выравниванием 8/64 Б, канонический UTF-8 пул имён,
  сортировка/уникальность `source_id`, диапазоны/флаги/эпохи, `aux_index =
  0/0`; `StarCatalogBank::parse`, `StarRecord`, `StarEpoch`, `Stars`.
- **`octant-stars`:** `default = []` (`no_std`, без `alloc`/`libm`),
  `std`/`mmap`/`copy-fallback`; `StarCatalog`/`StarEntry`/`StarEntries`,
  `File` (`stars.octant`, `OCTANT_STARS_FILE`, алиас
  `OCTANT_STAR_CATALOG_FILE`, `Verify::Payload` по умолчанию, `OnceLock`-кэш
  проверки, `DataRoot::new_numeric`-лимит); `StarError::Container`.
  `octant::stars::File` включается через фасад при `apparent`/`events` +
  `std` + `mmap`/`copy-fallback`.
- **`xtask stars`:** `inspect --in FILE [--id ID] [--json]`, `convert
  [--hipparcos FILE] [--gaia FILE] [--provenance FILE] --out FILE
  [--gaia-epoch YEAR] [--strict] [--no-hipparcos-names]
  [--gaia-delimiter auto|csv|tsv|ecsv]`, `check --in FILE`
  (v6/сырой `OCTSTR1`/сырой `OCTAUX1`); Hipparcos-2 — сырой `hip2.dat`
  (276 Б/строка, радианы, J1991.25, без RV, `pmRA = μ_α*`); Gaia —
  CSV/TSV/ECSV (градусы, mas, пусто/NULL RV → `HAS_RV = 0`, эпоха из
  `ref_epoch`/`--gaia-epoch`); guard от git/`data/`/`dist/`/`.crate`;
  атомарная запись с повторной проверкой; провенанс/метаданные ≤ 1 МиБ.
- **Данные:** только fetch-only `scripts/fetch-star-catalog.sh`
  (`--dest` вне git, `--accept-license`, Hipparcos CfA-зеркало pinned,
  Gaia локальный файл ≤ 256 МиБ или один TAP-запрос с `TOP N` без
  пагинации, `.part`/rename, `SHA256SUMS(.stars)`/`manifest.json`);
  реальные Hipparcos/Gaia и `stars.octant` не входят в git/`data/`/`.crate`/
  архив. Подробности — [`stars.md`](stars.md).

---

## 6. Данные и поставка

- Закоммиченные данные: VSOP87 5 308 032 Б + ELP82B 1 135 616 Б = 6 443 648 Б;
  футер v6 (секции 128 Б, таблица чанков + дополнение). SHA-256 файлов v6 и
  корни полезной нагрузки — `docs/container.md` §9. Архив:
  `dist/octant-data-v6.tar.zst` — 2 980 858 Б, SHA-256
  `df6345b4ad9e1f795312296adebb8b224a35e010986245592a157d32b3356069`,
  13 файлов (6 контейнеров, 3 манифеста, NOTICE, 2 PROVENANCE, SHA256SUMS;
  архив v5 удалён); детерминированный ustar + `zstd -19 -T1`, двойная сборка
  + `cmp`.
- `scripts/package-data.sh` проверяет размеры/поля манифестов v6 и вызывает
  `verify-data.sh --quiet`; `verify-data.sh` проверяет белый список,
  метаданные, `SHA256SUMS`, заголовок v6 (`format_version = 6`,
  `required_features = 0`, `CHUNKED_SHA256`, `chunk_table_offset`), таблицу
  чанков/корень, нулевое дополнение, секции 128 Б, `OCTBANK5` v5, инварианты
  флагов/плоскостей, размеры и манифесты (v6 `container = "v6"`,
  `term_layout`, `format_version = 6`); `check-crate-contents.sh` проверяет
  отсутствие данных в `.crate` (включая `octant-spk`, `octant-catalog`,
  `octant-pck`, `octant-events` и `octant-elpmpp02`; `.bpc`/`.tf`/`.octant`
  запрещены).
- `data/erfa/` — вендоренные исходники ERFA v2.0.1 (BSD-3-Clause) для
  генерации таблиц `octant-time`/`octant-frames` (включая
  `tables_2000a.rs` из `nut00a.c`); 6 файлов, 226 900 Б,
  `SHA256SUMS`/`PROVENANCE.md`, в `.crate` и релизный архив не входят;
  проверяются `cargo xtask erfa check` (`gen` перезаписывает сгенерированные
  `tables.rs`/`tables_2000a.rs`, `check` сверяет побайтово). Лицензия —
  `LICENSE-ERFA` в `octant-time`/`octant-frames`/`octant-apparent`/
  `octant-observer`; код Octant остаётся `MIT OR Apache-2.0` и
  ERFA-производные части не перелицензирует.
- Только через загрузку: планетарные (`scripts/fetch-planetary-data.sh` +
  `xtask planetary convert`), ELP/MPP02 (`scripts/fetch-elpmpp02.sh` +
  `xtask elpmpp02 convert/check`), INPOP21a/EPM2021/EPM2021H и JPL/SPK
  (`scripts/fetch-numerical-sources.sh`,
  `scripts/convert-numerical-sources.sh`, `scripts/fetch-jpl-ephemeris.sh`,
  `scripts/convert-jpl-ephemeris.sh` + `xtask spk convert`), лунные PCK
  (`scripts/fetch-lunar-pck.sh` + `xtask pck convert`), звёздный каталог
  Hipparcos-2/Gaia (`scripts/fetch-star-catalog.sh` + `xtask stars convert`),
  а также EOP/leap-данные IERS (`scripts/fetch-iers-eop.sh`; жёсткий HTTPS allowlist,
  `--accept-license`, `.part`+rename, `SHA256SUMS`/`manifest.json`, отказ
  писать в репозиторий; библиотека данные не скачивает). Конвертеры
  отказываются писать планетарный/ELP-MPP02 вывод в репозиторий;
  JPL/INPOP/EPM-контейнеры в репозиторий не коммитятся. Закоммиченные данные
  истёк — текущие данные/архив пересобраны в v6 (`octant-data-v6.tar.zst`
  2 980 858 Б); исторические OPT-A/B/C меняли только код/тесты/документацию,
  раскладка банков была та же.
- `fuzz/`: `container`, `container_v6`, `theories`; `container_v4` удалена;
  корпус генерируется `make-corpus.py` (валидные v6-семена, синтетика,
  негативные v5-семена, префиксы; 7 численных кодировок, MDA/type 21,
  `OCTIDX1`, `OCTEXT1`, `elpmpp02-synthetic.octant`, `catalog-chiron.octant`,
  `pck-orientation*.octant` (`OCTAUX1`/`OCTPCK1`)); `TermView::Aux`/
  `PckBank`/`StarCatalogBank` обходятся в `fuzz/fuzz_targets/common.rs` и
  `fuzz_like`, генератор `make-corpus.py` добавляет синтетическое семя
  `synthetic/star-catalog.octant` (`OCTSTR1`), словарь дополнен `OCTSTR1\0`
  и пробами полей; `fuzz_like` проверяет детерминированные мутации; артефакт
  CI `octant-data-v6`.
- Лицензии: код MIT/Apache; VSOP87/ELP82B — принятие риска общественного
  достояния, не перелицензируются; VSOP/TOP только через загрузку (IMCCE);
  ELP/MPP02 только через загрузку (IMCCE/SYRTE, явной открытой лицензии нет);
  INPOP21a только через загрузку (IMCCE Legal Notice); EPM2021/EPM2021H
  только через загрузку (IAA RAS Terms of Use); JPL/SPK только через загрузку
  (NASA/JPL-Caltech/NAIF); лунные PCK `.bpc/.tf` EPM2021/INPOP21a m100/NAIF
  DE421 только через загрузку (ИПА РАН / IMCCE / NASA/JPL); Hipparcos-2
  (CDS I/311; лицензия неясна) и Gaia (CC BY-NC 3.0 IGO, ESA/Gaia/DPAC) —
  только через загрузку; MPCORB (MPC,
  copyright/атрибуция), SBDB/Horizons (NASA/JPL SSD Fair Use) — только через
  загрузку. См. `NOTICE`, `docs/licenses.md`.

---

## 7. Безопасность и unsafe

### 7.1. Инвентарь unsafe

Крейты: ровно **3 файла / 5 `#[allow(unsafe_code)]`**:

1. `crates/octant-data/src/mmap.rs` — 1 разрешение: `MmapOptions::map` только
   для чтения (`File` остаётся открытым, отображение никогда не доступно на
   запись, окно fstat/TOCTOU проверено).
2. `crates/octant-data/src/container.rs` — 3 разрешения:
   `F64Array::as_slice`, `I16Array::as_slice`, `U16Array::as_slice`; проверки
   little-endian, длины целых элементов и выравнивания, возврат
   `Option<&[T]>`, откат к `from_le_bytes`.
3. `crates/octant-series/src/sincos/x86.rs` — 1 разрешение: интринсики
   AVX2/FMA/SSE4.1 за `is_x86_feature_detected!`; запасные
   scalar/переносимый/эталонный. `sincos/chebyshev.rs` использует `x86.rs` и
   безопасный код.

`octant-data` и `octant-series` — `#![deny(unsafe_code)]` только с этим белым
списком; `octant-core`, `octant-vsop87`, `octant-elp2000`,
`octant-elpmpp02`, `octant-planetary`, `octant-spk`, `octant-jpl`,
`octant-catalog`, `octant-pck`, `octant-time`, `octant-frames`,
`octant-stars`, `octant-events`, `octant-apparent`, `octant-observer`,
`octant`, `octant-system` — `#![forbid(unsafe_code)]`. Новые крейты не
добавляют файлов/атрибутов `unsafe`; `unsafe-audit` в CI проверяет и их
`forbid(unsafe_code)`.

`xtask`: отдельное **1 разрешение** в `xtask/src/spk/mmap.rs` (mmap входов SPK
только для чтения); `xtask/src/main.rs` — `#![deny(unsafe_code)]`. CI-задача
`unsafe-audit` проверяет оба белых списка и запрещает `unsafe {` вне них.

### 7.2. Граница доверия

- Парсер/валидация: проверяемая арифметика, `get(..)`, никаких паник на
  произвольных байтах; fuzz-lite и модульные тесты.
- Чанковый `payload_sha256` v6 (корень по дайджестам 4-MiB чанков, с
  разделением домена) + внешний `SHA256SUMS` + `verify-data.sh`; проверяются
  все чанки, корень и приоритет структурных ошибок; SHA-NI через закреплённый
  `sha2 = "=0.10.9"` (включая xtask); контрольная сумма — целостность, а не
  подлинность.
- mmap только для чтения + снимки fstat/TOCTOU + белый список путей/ограничение
  путей; `SIGBUS` после усечения — задокументированный остаточный риск, обход —
  `copy-fallback`.
- Конвертер SPK: проверяет границы/конечность/типы DAF/SPK, пишет только в
  `--out` через временный файл+переименование; ошибки типизированы строками.

Подробно — [`../THREAT_MODEL.md`](../THREAT_MODEL.md),
[`../SECURITY.md`](../SECURITY.md).

---

## 8. Тесты, CI, бенчмарки

- `octant-data`: `tests/{v2_container,numeric,schema6_rev3,catalog,v6_contract,aux,stars}.rs`
  — заголовок/секции/ключи/отклонение устаревших (v1..v5), `OCTBANK5`
  нулевые/чередующиеся/общие, `OCTNUM5` все 7 кодировок (включая MDA/type 21)
  /флаги/дескриптор/метки/индекс/aux, `OCTCAT1` SoA/индексы/строки,
  `OCTEXT1` TLV, `OCTAUX1`/`OCTPCK1` и `OCTAUX1`/`OCTSTR1`
  (валидные/мутации/лимиты/ошибки/NaN/свойства),
  `OCTIDX1`, `Verify::Payload/HeaderOnly`, параллельный против
  последовательного.
- `octant-pck`: `tests/{synthetic,property,reference}.rs` — синтетические
  контейнеры `OCTAUX1`, Clenshaw/границы/стыки/зазоры/`OutOfRange`,
  `Workspace`/батч, frame bias (`from_icrs`), `File`/env и `no_std`;
  env-gated `OCTANT_LUNAR_PCK` — реальный сконвертированный `.octant`
  (EPM2021/INPOP21a/DE421 эталоны J2000).
- `xtask`: `pck/tests.rs` — синтетические DAF/PCK type 2/20 LE/BE,
  мутации/ошибки/конвертация/`--tf`/`--source-manifest`/повторное
  `Container::parse`; env-gated `OCTANT_EPM_BPC`/`OCTANT_INPOP_BPC`/
  `OCTANT_NAIF_BPC` (сырые `.bpc`); `stars/tests.rs` — `hip2.dat`/Gaia
  CSV/TSV/ECSV, `--strict`, слияние/дубликаты, провенанс/метаданные,
  `check`, guard/атомарная запись, env-gated `OCTANT_HIPPARCOS_DAT`/
  `OCTANT_GAIA_CSV`.
- `octant-catalog`: `tests/catalog.rs` — контракт `OCTCAT1`, резолвинг по
  имени/алиасу/NAIF/legacy/MPC/packed, приоритеты/неоднозначность,
  `std`-загрузчик и ошибки; `octant-spk/tests/type21.rs` — MDA layout,
  Chiron env-gated, мутации; `xtask/src/spk/tests.rs` — type 21 DAF,
  `--source-manifest`; `xtask/src/catalog/tests.rs` — MPCORB/SBDB/build/verify.
- `octant-elpmpp02`: `structural.rs`, `table8.rs` (Table 8 LLR/DE405, допуск
  1e-3), `fortran_grid.rs` (опционально, `ELPMPP02_REFERENCE_DIR`),
  `file_env.rs`, `fixtures.rs` (включая бит-идентичность `state_batch` и
  `state`), `libm_smoke.rs`; бенчмарк `benches/elpmpp02.rs`.
- `octant-spk`: `synthetic.rs` (все кодировки, граф/циклы/приоритеты/
  отрицательные ID, атомарность батчей, ошибки;
  `cheb_velocity_batch_and_workspace_are_bit_exact` —
  `ChebVelocity`/Workspace/`states_many` бит-в-бит;
  `tabular_type18_subtype1_truncates_window_like_spkr18` и
  Hermite/Workspace-тесты), `writer_roundtrip.rs`
  (репозиторный тест: реальные исходники `xtask/src/spk` по относительным
  путям; не для публикации крейта), `real_de440s.rs` (опционально),
  `real_numerical_sources.rs` (опционально,
  `OCTANT_INPOP_SPK`/`OCTANT_EPM_SPK`; Луна INPOP21a/EPM2021 против DE440s
  10 м, TT−TDB, гелиоцентрические планеты 1..10), `file.rs`.
- `octant-series`: тесты `PolyPhaseBank`/`poly_phase` (раскладка, отказ при
  неверных длинах, бит-в-бит скаляр, сходимость ядер/хвостов, Reference на
  больших фазах).
- `octant-jpl`: `synthetic.rs`, `file_env.rs`, `real_de440s.rs` (опционально
  `OCTANT_JPL_DE440S`).
- `octant-time`: `golden_erfa.rs` (ERFA v2.0.1 `t_erfa_c.c`: TAI↔TT, TCG,
  TDB↔TCB, `eraDtdb`, обратимость/монотонность TDB↔TT, смещения leap seconds
  1960/1966/1968/1972–2017, поведение leap second, границы), `calendar.rs`
  (MJD, Julian/Gregorian, реформа 1582, нормализация `Epoch`/`TimeDelta`,
  ISO 8601), `math.rs` (точность/особые значения `sin`/`cos`/`sqrt`/`atan2`,
  `fmod` и Payne–Hanek на больших аргументах, `NaN` для нефинитных входов),
  `validation.rs` (экстремальные входы конструкторов, необратимость UTC
  `jd_parts` в leap second, физические пределы `EopTable`/`Eop`/`LeapTable`),
  `property.rs` (свойства преобразований/таблиц).
- `octant-frames`: `golden_erfa.rs` (`era00`, `gmst06`, `gast06`, `obl06`,
  `pfw06`, `nut00b`, `pmat06`, `pnm` P03+2000B, `pom00`, `c2ixys`,
  `gcrs_to_itrs`/`itrs_to_gcrs`, WGS84, `fw2m`, `sp00`,
  ортонормальность/`det = +1`, взаимность эклиптического поворота;
  под `iau2000a` — `t_nut00a`/`t_nut06a`/`t_pnm06a`/`t_c2i06a`/`t_xys06a`/
  `t_gst06a` и многодатный harness; без фичи — тест недоступности 2000A),
  `property.rs` (ортонормальность/`det = +1` на сетке дат, производные против
  конечных разностей, композиция/обращение `Rot3`/`Transform`, единицы
  `per_day`/`per_second`, обратимость WGS84 и домен/ориентация;
  под `iau2000a` — производные 2000A).
- `octant-stars`: `tests/star.rs` (RA/эпохи/валидация/полюс/параллакс),
  `catalog.rs` (синтетический `OCTSTR1`: парсинг/поиск/флаги/эпохи/ошибки/
  SHA-256), `file.rs` (mmap/copy, `HeaderOnly`/отложенная проверка, env),
  `property.rs` (усечения/мутации/случайные байты без паник), `reference.rs`
  (env-gated `OCTANT_STARS_OCTANT`).
- `octant-events`: `events_synthetic.rs`, `root_search.rs`, `extrema.rs`,
  `geometry_coords.rs`, `properties.rs` — синтетические/аналитические и
  property-тесты; внешних эфемеридных golden-дат нет (план — интеграция в
  `octant-tests`, см. [`events.md`](events.md)).
- `octant-apparent`: `golden_erfa.rs` (`t_ab`/`t_ld`/`t_ldsun`/`t_pmpx`/
  `t_pmsafe`/`t_starpm`/`t_starpv`/`t_pvstar`, большие PM, предупреждения и
  ошибки), `observer_chain.rs` (`Site`, обязательность EOP, `eraApco`,
  композитная `apparent_star` против `eraAtciq`, полюсная защита, световое
  время/`apparent_body`/`apparent_body_geometric`, `dx/dy`, leap-граница),
  `property.rs` (конечность/детерминизм/устойчивость к случайным битам).
- `octant-observer`: `eop_parsers.rs` (синтетические `finals2000A`/C04/
  `leap-seconds.list`/`tai-utc.dat`, флаги/прогнозы/единицы/лимиты,
  мутации/усечения, `std`-обёртки), `golden_erfa.rs` (`Refco`, `Atio13`,
  `Atco13` под `iau2000a`, нулевое давление/домен), `horizontal.rs`
  (азимут/стороны света/южное полушарие/погода/валидация),
  `rise_set.rs` (аналитический оракул, полярные случаи, касание,
  множественные пересечения, движущееся склонение, ошибки, полная цепочка).
- `xtask`: `spk/tests.rs` (DAF/SPK LE/BE все поддерживаемые типы включая
  type 21, слияние, системы координат, ошибки, `--source-manifest`),
  `catalog/tests.rs` (MPCORB, SBDB JSON/CSV, build/verify/inspect), тесты
  разбора/пересборки аналитики; генератор таблиц ERFA (`erfa gen/check`)
  проверяется в CI (`erfa check`, расхождение с `tables.rs`/
  `tables_2000a.rs` — ошибка).
- `octant-vsop87`/`octant-elp2000`/`octant-planetary`/`octant-tests`: оракул
  `vsop87.chk` 420/420, согласованность, производные, границы, ядра,
  `table_h`, `fortran_grid`, `reference_synthetic`, `reference`
  (запланированный workflow), системные тесты; тест `System`
  `plan_spills_long_target_lists_to_the_heap`.
- Фаззинг: `container`, `container_v6`, `theories`; `run-fuzz-like.sh`.
  `StarCatalogBank`/`OCTSTR1` обходятся `common.rs`/`fuzz_like`, генератор
  корпуса добавляет синтетическое семя `synthetic/star-catalog.octant`;
  `octant-catalog`, `octant-stars`, `octant-events` и
  соответствующие фичи фасада включены в матрицу `no_std` CI
  (`thumbv7em-none-eabihf`); подробности корпуса — `fuzz/README.md`.
- CI: fmt, clippy, тесты, документация, проверка данных
  (`xtask check`/`elp82b`/`erfa check`), упаковка v6, матрица фич, `no_std`
  (включая `octant-time`, `octant-frames`, `octant-stars` с
  `std`/`mmap`/`copy-fallback`, `octant-events`, `octant-apparent`,
  `octant-observer` и фасад с `frames`/`frames-iau2000a`/`apparent`/
  `observer`/`events` для `thumbv7em-none-eabihf`), MSRV,
  компиляция бенчмарков, размер пакета, `unsafe-audit`,
  `generated-constants`, `perf-gate` (не блокирующий), планетарный эталон
  (еженедельно/вручную). Матрица также проверяет комбинации
  `apparent`/`observer`/`events`/`frames-iau2000a`/`std` для `octant` и
  крейтов.
- Бенчмарки: `octant-tests` (eval/system), `octant-elp2000`,
  `octant-elpmpp02`, `octant-planetary`; OPT-A/B/C, v5/Y2/Y3, регрессия v4 и
  JPL SIMD/конвертация — в [`benchmarks.md`](benchmarks.md).

---

## 9. План развития и ограничения

- v0.1 VSOP87 A–E, v0.2 ELP2000-82B, v0.3 VSOP2013/TOP2013, v0.4 общие ядра
  `octant-series`, v0.5 ELP/MPP02 (только через загрузку, `octant-elpmpp02`,
  LLR/DE405), v0.6 JPL DE — реализовано поверх универсального v6 (ранее v5)
  (`octant-spk` + `octant-jpl`); INPOP21a / EPM2021 / EPM2021H идут через тот
  же SPK-конвейер (только через загрузку; EPM2021H полностью скачан и
  преобразован в 22-секционный контейнер, сквозная проверка parse/state в
  release выполнена интегратором — release-тест `real_numerical_sources`
  прошёл, 2 passed).
- Численный слой не применяет световое время/аберрацию/прецессию/нутацию;
  только геометрические состояния ICRF/J2000 equatorial в TDB.
- Не поддерживаются SPK типы 4/6/7/10/16 и динамические/связанные с телом
  системы координат (тип `UnsupportedSpkType`/`UnsupportedDynamicFrame`; MDA с
  поворотом — `UnsupportedFrameRotation`).
- `de440t` на NAIF отсутствует; DE441 состоит из двух частей, сшиваемых
  конвертером.
- `octant-spk/tests/writer_roundtrip.rs` подключает исходники `xtask` через
  `../../../xtask/...`: это тест репозитория, не предназначенный для
  публикации крейта отдельно от монорепозитория.
- Астрономический слой: реализованы `octant-time`, `octant-frames`
  (включая IAU 2006/2000A под фичей `iau2000a`), `octant-stars` (типы и
  каталог `OCTSTR1`), `octant-apparent` (видимые места звёзд и тел,
  `ObserverState`), `octant-events` (MVP событий) и `octant-observer`
  (EOP/leap-парсеры, рефракция, горизонт, восходы/заходы и транзиты) с
  фичами фасада `time`/`frames`/`frames-iau2000a`/`apparent`/`observer`/
  `events`, `pck`. Реализованы контейнер v6,
  `OCTBANK5`/`OCTNUM5`/`OCTCAT1`/`OCTAUX1`/`OCTPCK1`/`OCTSTR1`/`OCTEXT1`,
  SPK type 21/MDA, Horizons SPK, каталог малых тел и фича фасада
  `small-bodies` ([`small-bodies.md`](small-bodies.md)), звёздный каталог
  (`octant-stars`, `xtask stars`, [`stars.md`](stars.md)) и лунная
  PCK-ориентация (`octant-pck`, `xtask pck`, [`pck.md`](pck.md)).
  Следующие этапы: топоцентрическая TDB−TT и ненулевые `Wdot`/`sdot`;
  планетные дефлекторы и `exact_space_motion`; бинарный `OCTAUX1` для
  EOP/leap (`aux_kind = 1/2`); видимая величина (S3), затмения/покрытия
  (S4) и внешние эфемеридные golden-даты для `octant-events`; `rewrap-v6` —
  см. [`astronomy.md`](astronomy.md), [`stars.md`](stars.md),
  [`events.md`](events.md), [`observer.md`](observer.md),
  [`design/time-frames.md`](design/time-frames.md),
  [`design/apparent-observer.md`](design/apparent-observer.md),
  [`design/star-catalog.md`](design/star-catalog.md),
  [`design/events.md`](design/events.md),
  [`design/v6-small-bodies.md`](design/v6-small-bodies.md),
  [`design/security-astronomy.md`](design/security-astronomy.md).
- Документация: [`astronomy.md`](astronomy.md), [`observer.md`](observer.md),
  [`stars.md`](stars.md), [`events.md`](events.md),
  [`container.md`](container.md), [`jpl.md`](jpl.md),
  [`numerical-sources.md`](numerical-sources.md), [`pck.md`](pck.md),
  [`data.md`](data.md),
  [`benchmarks.md`](benchmarks.md), [`developers.md`](developers.md),
  [`planetary.md`](planetary.md), [`elp2000.md`](elp2000.md),
  [`elpmpp02.md`](elpmpp02.md), [`small-bodies.md`](small-bodies.md),
  [`system.md`](system.md), [`licenses.md`](licenses.md).
