# История изменений

Все значимые изменения этого проекта документируются в этом файле.

Формат основан на [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
и этот проект следует [семантическому версионированию](https://semver.org/spec/v2.0.0.html).

## [Не выпущено]

### 2026-12-22 — звёздный каталог `OCTSTR1`/`octant-stars` и астрономические события `octant-events`

#### Добавлено

- **`octant-data`: звёздный каталог `OCTAUX1`/`OCTSTR1`.** Поддержана
  схема `(aux_kind = 4, aux_schema = 1)` (`service_id = 5`,
  `bank_mode = 4`): 128-байтовый заголовок `OCTSTR1`, 13 SoA-колонок
  (`source_id u64`, `ra_rad`, `dec_rad`, `pm_ra_cosdec`, `pm_dec`,
  `parallax_arcsec`, `radial_velocity_km_per_s`, split `ref_epoch` day i32 +
  sec f64, `flags`, `name_off`/`name_len`/`reserved`), сортировка по
  `source_id`, бинарный поиск, канонический UTF-8 пул имён, `aux_index =
  0/0`; лимиты `10 000 000` записей, имя ≤ 256 Б, пул ≤ 64 МиБ; ошибки
  `UnsupportedAuxKind`/`UnsupportedAuxSchema`/`CorruptAuxBank`/
  `NonFiniteAuxValue { aux_kind: 4, row, field }` (коды полей 0..8).
  Типы `StarCatalogBank`, `StarRecord`, `StarEpoch`, `Stars`;
  `AuxBank::star_catalog`/`Section::star_catalog`/`Container::star_catalog`.
  PCK (`aux_kind = 3`) не затронут; EOP/leap (`aux_kind = 1/2`) по-прежнему
  `UnsupportedAuxSchema`. `stars.octant` добавлен в `ALLOWED_FILE_NAMES`.
- **`octant-stars`:** `StarCatalog`/`StarEntry`/`StarEntries` (zero-copy,
  `from_bytes`/`from_bytes_with_verify`/`from_store`/`from_store_with_verify`/
  `from_file`, `bytes`/`bank`/`raw_bank`/`len`/`is_empty`/`entry`/`get`/
  `iter`/`find_by_id`/`resolve_id`/`epoch_bounds`), `File` (`stars.octant`,
  `OCTANT_STARS_FILE`, алиас `OCTANT_STAR_CATALOG_FILE`, `open*`/
  `open_path*`/`open_copy*`/`open_from_env*`, `bytes`/`root`/`verify_mode`/
  `payload_verified`/`verify_payload`/`catalog`), `StarError::Container`.
  Фичи `default = []` (`no_std`-ядро, без `alloc`/`libm`), `std`, `mmap`,
  `copy-fallback`; зависимости `octant-data`/`octant-time`; данные не
  входят. `Star`/`CatalogEpoch` API сохранены.
- **`xtask stars`:** `inspect --in FILE [--id ID] [--json]`,
  `convert [--hipparcos FILE] [--gaia FILE] [--provenance FILE] --out FILE
  [--gaia-epoch YEAR] [--strict] [--no-hipparcos-names]
  [--gaia-delimiter auto|csv|tsv|ecsv]`, `check --in FILE`
  (автоопределение v6-контейнера, сырого `OCTSTR1` и сырого `OCTAUX1`);
  Hipparcos-2 — сырой `hip2.dat` (276 Б/строка; `RArad`/`DErad` в
  радианах, J1991.25, RV отсутствует, `pmRA` = `μ_α*`); Gaia —
  CSV/TSV/ECSV (`ra`/`dec` в градусах, `pmra`/`pmdec` в mas/год,
  `parallax` mas, RV km/s с пусто→`HAS_RV = 0`, эпоха из `ref_epoch` или
  `--gaia-epoch`, неполные строки пропускаются/считаются либо `--strict` →
  `MissingAstrometry`); `mas_to_rad = π / 648 000 000` (расхождение 1–2 ulp
  с литералами допустимо); слияние по `source_id` без кросс-матчинга;
  guard от записи в git-репозиторий, дерево Octant, `data/`, `dist/`,
  `.crate`; атомарная запись с `fsync`, повторной проверкой контейнера и
  SHA-256; проверка провенанса/метаданных (≤ 1 МиБ), `SOURCE_DATE_EPOCH`.
- **`scripts/fetch-star-catalog.sh`:** fetch-only загрузка закреплённого
  Hipparcos-2 с CfA-зеркала VizieR (`ReadMe` 10 375 Б, `hip2.dat.gz`
  8 977 907 Б, gunzip `hip2.dat` 32 673 535 Б; SHA-256 pinned; канонический
  CDS URL 404 указан) и регистрация локального Gaia-файла (≤ 256 МиБ) или
  одной ADQL-выборки с ровно одним `TOP N` (по умолчанию до 200 000,
  потолок 10 000 000) через один HTTPS GET к TAP sync без пагинации;
  `--dest` (по умолчанию `$OCTANT_STARS_CACHE`/`~/.cache/octant-stars`),
  `--hipparcos`/`--gaia`/`--gaia-file`/`--gaia-query`/`--all`/`--force`/
  `--dry-run`/`--help`, `--accept-license`; отказ писать в git/`data/`/
  `dist/`/`.crate`/symlink; `.part`/атомарное переименование, проверка
  заголовка Gaia CSV, `SHA256SUMS`, `SHA256SUMS.stars`, `manifest.json`
  (совместим с `--provenance`).
- **`octant-events`:** новый безусловно `no_std`, allocation-free,
  `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]` крейт с
  `default = []`, фичей `iau2000a`; `EventsError`,
  `EventWindow::{new, lunar, planetary}` (полуоткрытое `[start, end)`),
  `SearchOptions` (`#[non_exhaustive]`), `Phase`/`PhaseEvent`/
  `find_lunar_phases` (4 фазы), `Aspect`/`ConjunctionKind`/
  `ConjunctionEvent`/`find_longitude_aspects`/`find_minimum_separations`/
  `find_angle_crossings`/`find_first_angle_crossing`, `GreatestElongation`/
  `find_greatest_elongations` (восток/запад; `|z| <= value_tol` →
  `Ambiguous`), `Illumination::{from_observer_vectors,
  from_apparent_directions, elongation_from_directions}` (без `acos`),
  `Direction`/`DirectionPair`/`AngleCoordinate`/`true_equator_of_date`/
  `true_ecliptic_of_date`/`longitude_rad`/`right_ascension_rad`/
  `declination_rad`; adaptive guard, Brent, golden-section, лимиты
  `max_iter`/`max_depth`/`max_samples`/`max_events`, `retrograde_a/b`,
  `Ambiguous`/`NoConvergence`/`TooManyEvents`/`BudgetExceeded` и др.
- **Фасад `octant`:** фича `events = ["apparent", "dep:octant-events"]`
  (не в `default`, реэкспорт `octant::events`, не включает `std`/`libm`);
  `frames-iau2000a` пробрасывает `octant-events?/iau2000a`;
  `std`/`mmap`/`copy-fallback` пробрасывают `octant-stars?`;
  `octant::stars::File` доступен при `apparent` + `std` + `mmap`/
  `copy-fallback`.
- **Документация:** новые [`docs/stars.md`](docs/stars.md) и
  [`docs/events.md`](docs/events.md); обновлены `README.md`, `NOTICE`,
  `CHANGELOG.md`, `THREAT_MODEL.md`, `SECURITY.md`,
  `docs/{container,astronomy,architecture,developers,data,observer,pck,licenses}.md`
  и `fuzz/README.md` (ссылки на `docs/stars.md`/`docs/events.md`, лицензии,
  формулировки).

#### Изменено

- `octant-stars` получил зависимость `octant-data` (без default features),
  фичи `std`/`mmap`/`copy-fallback`; `default = []` и no_std-ядро
  сохранены. `octant-data::path::ALLOWED_FILE_NAMES` дополнен
  `stars.octant`; `DataRoot::new_numeric` используется загрузчиком
  `octant-stars::File`.
- CI и `scripts/check-crate-contents.sh` включают `octant-events`, а
  матрица фич проверяет `octant-stars` (`no_std`/`std`/`mmap`/
  `copy-fallback`), `octant-events` (`no_std`/`iau2000a`) и фасад с
  `events`/`events,frames-iau2000a`.
- Снимается ограничение предыдущей записи о том, что звёздный каталог
  `OCTAUX1` (`aux_kind = 4`) не реализован и отклоняется
  `UnsupportedAuxSchema`: теперь поддерживается `(aux_kind = 4,
  aux_schema = 1)` с payload `OCTSTR1` (EOP/leap `aux_kind = 1/2` и иные
  схемы по-прежнему отклоняются `UnsupportedAuxSchema`).

#### Ограничения

- Hipparcos-2 — статус лицензии неясен; Gaia — CC BY-NC 3.0 IGO
  (некоммерческое использование, атрибуция ESA/Gaia/DPAC). Реальные файлы и
  производные контейнеры (`stars.octant`, `hipparcos2.octant` и т. п.) —
  fetch-only и не входят в git/`data/`/`.crate`/fuzz/архив. Полный Gaia не
  поддерживается (только подвыборки/локальный CSV/ADQL с `TOP N`).
- Схема `OCTSTR1` закрытая (schema 1): фотометрия, ошибки, `ruwe`,
  `astrometric_params_solved` и т. п. не хранятся; `aux_schema = 2` —
  возможное расширение. Угловой индекс (`aux_index`) в схеме 1 отсутствует;
  поиск только по `source_id`/индексу. `ref_epoch` хранится как номинальная
  TDB-пара; DR4 (`2017.5`) на реальной выгрузке не проверялся; глубокая
  конверсия TCB→TDB не делается. `OCTAUX1` для EOP/leap (`aux_kind = 1/2`)
  не реализован.
- `octant-events`: видимая величина (S3), затмения/покрытия/транзиты/
  Besselian/лимб (S4) и внешние эфемеридные golden-даты реальных фаз/
  соединений отложены; в MVP только синтетические/аналитические и property-
  тесты, точность событий ограничена эфемеридой/координатной цепочкой
  вызывающего.
- Локальные размеры/SHA-256 сконвертированных Hipparcos/Gaia контейнеров
  зависят от метаданных/провенанса и не являются стабильным контрактом.
- Обновление `NOTICE` означает, что релизный архив `octant-data-v6.tar.zst`
  должен быть пересобран интегратором, а его размер/SHA-256 в
  `dist/SHA256SUMS` — синхронизированы; в этой задаче архив/`dist/`/`data/`
  не менялись.

### 2026-12-22 — лунная PCK-ориентация: `OCTAUX1`/`OCTPCK1`, `octant-pck`, `xtask pck` и fetch-only загрузка

#### Добавлено

- **`octant-data`: `OCTAUX1` и PCK schema 1.** Служебный банк `bank_kind = 4`
  поддерживает `aux_kind = 3` (PCK orientation), `aux_schema = 1`, payload
  `OCTPCK1` (Чебышёвы полиномы углов Эйлера `(phi, theta, psi)` в радианах на
  равномерной TDB-сетке). Реестр: `AuxKind::{Eop=1, LeapSeconds=2,
  PckOrientation=3, StarCatalog=4}` с `service_id` 2/3/4/5 (`service_id`
  каталога — 1); для `OCTAUX1` `section.bank_mode == aux_kind`, `series_id ==
  service_id(aux_kind)`. Новые `DataError`: `UnsupportedAuxKind { found }`,
  `UnsupportedAuxSchema { aux_kind, found }`, `CorruptAuxBank`,
  `NonFiniteAuxValue { aux_kind, row, field }` (коды полей 0..7). EOP/leap/
  star-схемы отклоняются типизированно; `OCTCAT1` не затронут. Добавлены
  `TermView::Aux`, `Section::aux_bank`/`pck_bank`, `Container::aux_bank`/
  `pck_bank`, `Container::service(s)`, zero-copy `AuxBank`/`PckBank`/
  `PckSegment`/`PckSegments`, лимиты `MAX_PCK_SEGMENTS = 65 536`,
  `MAX_RECORDS_PER_BANK = 10_000_000`, `MAX_PCK_DEGREE = 32`,
  `MAX_ABS_EPOCH_ET = 1e14`; `Container::parse` валидирует `OCTAUX1`
  нетерпеливо. Тесты `crates/octant-data/tests/aux.rs` (валидные/мутации/
  TLV/NaN/лимиты/порядок/перекрытие/свойства) и обновлённые контрактные
  тесты.
- **`octant-pck`.** Новый крейт (`#![cfg_attr(not(feature = "std"), no_std)]`,
  `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`): `Pck`,
  `LunarOrientation`, `Orientation`, `FrameInfo`, `Workspace`, `PckError`,
  `File`; фичи `default = ["std", "mmap"]`, `std`, `mmap`, `copy-fallback`.
  Читает только v6-контейнер с `OCTAUX1`/`OCTPCK1`, проверяет chunked SHA-256
  (`Verify::Payload` по умолчанию), вычисляет углы и производные
  одновременным Clenshaw, строит `Rot3` по `R = Rz(psi)·Rx(theta)·Rz(phi)`
  (`phi = RA + π/2`, `theta = π/2 − DEC`, `psi = W`), `rotation_from_icrs`
  добавляет frame bias ICRS↔J2000 (~20 mas). Стык сегментов выбирает правый,
  зазор/вне покрытия — `OutOfRange` (без экстраполяции), `base_frame_id != 1`
  — `UnsupportedBaseFrame`, неортонормальная матрица — `InvalidMatrix`.
  `Workspace` и `orientation_batch` без аллокаций; `File` — `lunar.octant`,
  `OCTANT_PCK_FILE` (алиас `OCTANT_LUNAR_PCK_FILE`), `DataRoot::new_numeric`.
  Тесты `tests/{synthetic,property,reference}.rs`; env-gated
  `OCTANT_LUNAR_PCK` (сконвертированный `.octant`).
- **Фасад `octant`:** фича `pck` (не в `default`; подразумевает
  `frames`/`time`, реэкспортирует `octant_pck` как `octant::pck`).
- **`xtask pck`.** Команды `inspect <file.bpc> [--in/--raw FILE] [--tf FILE]
  [--body ID] [--json]`, `convert --in/--raw FILE.bpc --out FILE.octant
  [--body ID] [--tf FILE] [--source-manifest FILE]`, `check --in/--raw FILE
  [--inspect]` (автоопределение сырого DAF/PCK и v6-контейнера). DAF/PCK
  `ND = 2, NI = 5`, little-/big-endian; PCK type 2 и type 20 (интегрирование
  скоростей в углы, входная степень ≤ 31 → выходная ≤ 32; EPM2021 14 → 15);
  midpoint-покрытие summary (DE421) и полная сетка; `.tf` — строгий
  минимальный KPL (MATRIX identity-цепочки, алиасы/имена только в
  метаданных); `--source-manifest` (strict JSON ≤ 1 МиБ); атомарная запись с
  повторной проверкой `Container::parse(Verify::Payload)`; `base_frame_id != 1`
  отклоняется; type 3/неизвестные типы, перекрытия и неоднородная сетка —
  типизированные ошибки. Тесты на синтетике/мутациях/LE-BE и env-gated
  `OCTANT_EPM_BPC`/`OCTANT_INPOP_BPC`/`OCTANT_NAIF_BPC`.
- **`scripts/fetch-lunar-pck.sh`.** Fetch-only allowlist: EPM2021
  `moonlibr_epm2021.bpc/.tf`, INPOP21a m100 архив
  `inpop21a_TDB_m100_p100_spice.tar.gz` (извлекаются только `.bpc`/`.tf`),
  NAIF DE421 `moon_pa_de421_1900-2050.bpc`; `--dest` (по умолчанию
  `$OCTANT_PCK_CACHE`/`~/.cache/octant-pck`), `--source
  epm|epm2021|inpop|inpop21a|inpop21a-m100|naif|naif-de421|all`,
  `--accept-license`, `--force`, `--dry-run`, `--help`. Отказ писать в
  git-репозиторий/`data/`; `<file>.part` + атомарное переименование; pinned
  размер/SHA-256; retry/backoff (`OCTANT_FETCH_MAX_TIME`,
  `OCTANT_LUNAR_PCK_ATTEMPTS`, `OCTANT_LUNAR_PCK_BACKOFF`); TLS: `ftp.imcce.fr`
  и `naif.jpl.nasa.gov` — только verified, `ftp.iaaras.ru` — verified с
  fallback `curl -k` при TLS-ошибке/`OCTANT_FETCH_INSECURE_TLS=1` и
  предупреждением; `SHA256SUMS`, `SHA256SUMS.pck`, `manifest.json` (совместим
  с `--source-manifest`). EPM2021H и INPOP21a m1000 `.bpc` не загружаются.
- **Документация:** новый [`docs/pck.md`](docs/pck.md); обновлены `README.md`,
  `NOTICE`, `THREAT_MODEL.md`, `SECURITY.md`, `CHANGELOG.md`,
  `docs/{container,astronomy,architecture,data,developers,jpl,licenses,numerical-sources,benchmarks}.md`,
  `docs/design/pck-aux.md`, `fuzz/README.md`.
- **Фаззинг/контракт:** `TermView::Aux` и `PckBank` обходятся в
  `fuzz/fuzz_targets/common.rs` и `fuzz/fuzz_like/src/main.rs`; в корпус
  добавлены синтетические PCK-семена `pck-orientation.octant` и
  `pck-orientation-multi.octant` (`OCTAUX1`/`OCTPCK1`); словарь дополнен
  `OCTAUX1\0`, `OCTPCK1\0`, `DAF/PCK `; `scripts/check-crate-contents.sh`
  включает `octant-pck` и запрещает `.bpc`/`.tf` в `.crate`.

#### Ограничения

- PCK-ориентация поддерживает только `base_frame_id = 1` (J2000), только
  `aux_kind = 3`, `aux_schema = 1` и PCK type 2/20; type 3 и прочие типы —
  `UnsupportedPckType`. `OCTAUX1` для EOP/leap/звёздного каталога
  (`aux_kind = 1/2/4`) отклоняется `UnsupportedAuxSchema`.
- Реальные `.bpc` EPM2021/INPOP21a m100/NAIF DE421 проверены локально (не в
  git); EPM2021H (`epm2021h.bpc`, 852 485 120 Б) и INPOP21a m1000 `.bpc`
  (24 000 512 Б) не проверялись и скриптом не загружаются. Данные и
  сконвертированные `.octant` — fetch-only, не входят в `.crate`/архив;
  лицензии ИПА РАН/IMCCE/NASA-JPL не перелицензируются.
- `octant-pck` не содержит собственных ERFA-производных файлов/таблиц и
  `LICENSE-ERFA` не требует (frame bias берётся из `octant-frames`).
- Абсолютные размеры/хеши локальных `*.octant` зависят от метаданных и
  провенанса и не являются стабильным контрактом; релизный архив
  `octant-data-v6.tar.zst` не содержит PCK-контейнеров (при изменении
  `NOTICE` архив должен быть пересобран, хэш синхронизируется отдельно).

### 2026-12-22 — IAU 2006/2000A, звёзды, видимые места и наблюдатель (`octant-stars`, `octant-apparent`, `octant-observer`)

#### Добавлено

- **IAU 2006/2000A в `octant-frames`:** вендорен `data/erfa/nut00a.c`
  (118 469 Б, SHA-256
  `a1538ec0277745db974ab76ca4b678a7602249bccecf9474e2b0268f9c2032ef`;
  всего 6 файлов ERFA, 226 900 Б, `data/erfa/PROVENANCE.md`/`SHA256SUMS`);
  `cargo xtask erfa gen/check` генерирует и проверяет
  `crates/octant-frames/src/tables_2000a.rs` (236 092 Б;
  `NUT00A_TERMS` — 678 luni-solar, `NUT00A_PLANET_TERMS` — 687 planetary;
  в `.crate` только как сгенерированный Rust-файл, в `lib.rs` подключается
  под `#[cfg(feature = "iau2000a")]` и не компилируется без фичи). Добавлены
  `nut00a`/`nut06a` и работа `PnModel::Iau2006_2000A` под фичами
  `octant-frames/iau2000a` и фасада `frames-iau2000a`; без feature функции
  возвращают `FrameError::ModelUnavailable`. Golden-векторы ERFA
  `t_nut00a`/`t_nut06a`/`t_pnm06a`/`t_c2i06a`/`t_xys06a`/`t_gst06a` и
  многодатный harness.
- **`octant-stars`:** новый безусловно `no_std` крейт (без `alloc`/`std`/
  `libm`, `forbid(unsafe_code)`, зависит только от `octant-time`) с типами
  `Star`, `CatalogEpoch`, `StarError`; поля/единицы — RA/Dec (рад),
  `μ_α*`/`μ_δ` (рад/год), параллакс (угл. сек), лучевая скорость (км/с),
  эпоха TDB; валидация (конечность, `|dec| <= π/2`, пределы PM/px/rv,
  нормализация RA). Парсера, контейнера, загрузчика и данных нет.
- **`octant-apparent`:** новый безусловно `no_std` крейт (без `alloc`/`std`/
  `libm`, `forbid(unsafe_code)`, `LICENSE-ERFA`), зависящий от `octant-core`/
  `octant-time`/`octant-frames`/`octant-stars` (без зависимостей на
  `octant-spk`/`octant-jpl`/`octant-planetary`/`octant-elp2000`), фича
  `iau2000a`. Состояния `BarycentricState`/`GeometricState`/`EarthSunState`
  (BCRS/ICRS, AU/AU/сутки TDB; `from_km`/`from_km_per_s`), `Site`/
  `ObserverState` (`from_tai`/`from_utc`, обязательные `LeapTable`/`EopTable`,
  адаптер Земли/Солнца), порты ERFA v2.0.1 `Ab`/`Ld`/`Ldsun`/`Pmpx`/`Pmsafe`/
  `Starpm`/`Starpv`/`Pvstar`, `StarExt` (`star.propagate_to`/`astrometric`/
  `apparent`/`apparent_with_options`), `apparent_star`/`astrometric_star`,
  `apparent_body`/`apparent_body_geometric`/`geometric_body`/
  `astrometric_body`, стадии `GeometricPlace`/`AstrometricPlace`/
  `ApparentPlace`, итерация светового времени (`max_iter=16`,
  `tol_days=1e-13`, `NoConvergence`) и `ApparentBodyOptions`/`Deflection`.
  Golden-векторы ERFA `Ab`/`Ld`/`Ldsun`/`Pmpx`/`Pmsafe`/`Starpm`/`Starpv`/
  `Pvstar` и композитная `apparent_star` (`Pco13`/`Apco`/`Atciq`).
  `ApparentPlace` включает суточную аберрацию (в `observer` она не
  повторяется).
- **`octant-observer`:** новый крейт (`#![cfg_attr(not(feature = "std"),
  no_std)]`, `forbid(unsafe_code)`, `LICENSE-ERFA`), фичи `std` и
  `iau2000a`, зависит от `octant-core`/`octant-time`/`octant-frames`/
  `octant-apparent`. Zero-alloc парсеры `parse_finals2000a_into`,
  `parse_c04_into`, `parse_leap_seconds_into`, `parse_leap_dat_into`
  (`EopParseOptions`/`EopMeta`/`PredictionPolicy`/`ParsedEop`/`ParsedLeap`/
  `EopError`): строгие форматы, единицы (`finals2000A` `xp/yp` — arcsec,
  `dX/dY` — mas; C04 `x/y/dX/dY` — arcsec), приоритет Bulletin B, флаги
  I/P и отклонение прогнозов по умолчанию, частичные CIP-поправки,
  календарная сверка/монотонность/`max_gap_mjd`, лимиты 64 MiB/1M строк/
  512 Б/64 заголовка, 0h C04 и `UnsupportedSampling` для 12h; под `std` —
  `EopFile`/`LeapFile` (parse/from_path для `finals2000A`/C04/leap-seconds/
  tai-utc.dat, проверка регулярного файла и лимита размера). `Weather`,
  `Refraction`, `refco`, `ObservedPlace`, `observe` (CIRS→ITRS→ENU, азимут
  N=0/E=π/2, CIO-согласованные `hour_angle`/`ra_observed`, `eors`),
  `find_rise_set`/`find_meridional_transits` (сетка + bracketing + Brent,
  `RiseSetOptions`/`RiseSetKind`/`RiseSet`/`TransitSet`/`RiseSetError`).
  Golden-векторы ERFA `Refco`/`Atio13`/`Atco13` (последний под
  `iau2000a`).
- **Скрипт `scripts/fetch-iers-eop.sh`:** fetch-only загрузка
  `finals2000A.all`, `eopc04.1962-now`, `leap-seconds.list` в локальный кэш
  вне git (`--dest/--out`, `--kind finals|c04|leap|all`, `--accept-license`,
  `--force`, `--dry-run`): жёсткий HTTPS allowlist без URL из аргументов/env,
  TLS без `-k`, лимиты 64 MiB/время/редиректы, `<file>.part` + атомарное
  переименование, `SHA256SUMS`, `manifest.json`, `<file>.json`; запись в
  репозиторий/`data/` запрещена. Данные IERS не входят в git/`data/`/
  `.crate`/архив.
- **Фичи фасада:** новые `apparent` (подразумевает `frames`, реэкспортирует
  `octant::apparent` и `octant::stars`) и `observer` (подразумевает
  `apparent`, реэкспортирует `octant::observer`), не входящие в `default`;
  `frames-iau2000a` пробрасывает `iau2000a` в `octant-apparent?`/
  `octant-observer?`; `std` фасада пробрасывает `octant-observer?/std`.
- **Документация:** новый [`docs/observer.md`](docs/observer.md); обновлены
  `README.md`, `NOTICE`, `SECURITY.md`, `THREAT_MODEL.md`,
  `docs/{astronomy,architecture,developers,licenses}.md`; ERFA-атрибуция
  (`LICENSE-ERFA` в `octant-apparent`/`octant-observer`, `nut00a.c`/
  `tables_2000a.rs`) и условия IERS EOP/leap зафиксированы в `NOTICE` и
  `docs/licenses.md`.

#### Изменено

- `octant-frames` c фичей `iau2000a` реализует `PnModel::Iau2006_2000A`
  (ранее всегда `ModelUnavailable`); без фичи поведение прежнее.
- `EopTable`/`LeapTable` и парсеры теперь можно получать из
  `octant-observer`; `octant-time` API не менялся.
- `octant` реэкспортирует `octant::stars` при фиче `apparent`.

#### Ограничения

- Нет планетных гравитационных дефлекторов (`eraLdn`), вторых релятивистских
  порядков и топоцентрической поправки `TDB−TT` (используется геоцентрическая
  модель); `StarApparentOptions::exact_space_motion = true` возвращает
  `ApparentError::UnsupportedOption`.
- `octant-observer`: C04 12h не поддержан (`UnsupportedSampling`);
  стандартная рефракция при ненулевом давлении ограничена истинной высотой
  >3° (нарушение — `ObserverError::OutOfRange`, проектное
  `RefractionDomain`); `EopFile`/`LeapFile` не используют `O_NOFOLLOW`
  (TOCTOU/симлинк-гонка — остаточный риск); библиотека не ходит в сеть.
- Звёздный каталог (`OCTAUX1`), Hipparcos-2/Gaia-загрузчики, PCK и
  `rewrap-v6` остаются на будущее; `Wdot`/`sdot` и производные CIP поправок
  по-прежнему нулевые.

### 2026-12-22 — контейнер v6, SPK type 21/MDA, Horizons и каталог малых тел (ломающее изменение)

#### Изменено (breaking)

- **Формат `.octant` v6** (`format_version = 6`, `term_schema = 9`):
  контейнеры v1..v5, старые схемы членов и банки `OCTBANK4`/`OCTNUM4`
  отклоняются `UnsupportedVersion { found, supported: 6 }` /
  `UnsupportedTermSchema` / `UnsupportedBankVersion`; v5-ридера и двойного
  читателя нет. 128-байтовые заголовок и записи секций, размеры и раскладка
  полезной нагрузки аналитического/численного банков сохранены.
  - `OCTBANK5` (`bank_version = 5`) и `OCTNUM5` (`bank_version = 5`), magic и
    версии обновлены; в зарезервированных хвостах заголовков добавлены
    `ext_off`/`ext_len`/`required_features` (`SUPPORTED_BANK_FEATURES_V6 = 0`);
    в заголовке контейнера `required_features: u32` по смещению 52
    (`SUPPORTED_FEATURES_V6 = 0`, ненулевое → `UnsupportedFeature`).
  - Домен корня чанкового SHA-256 — `OCTANT-V6-CHUNKED-SHA256`.
  - Необязательное TLV-расширение `OCTEXT1` (версия 1, 16-байтовый заголовок,
    записи с `tag`/`flags`/`len`/value и 8-байтовым padding; неизвестный
    критический тег → `UnsupportedExtensionTag`, битые данные →
    `CorruptExtension`).
  - `OCTIDX1` сохранён; служебные виды банков: `bank_kind = 3` — каталог
    `OCTCAT1` (`bank_version = 1`, `schema = 1`), `bank_kind = 4` (`OCTAUX1`)
    распознаётся, но не реализован и отклоняется `UnsupportedBankKind`.
  - Удалены `cargo xtask spk rewrap-v5` и цель фаззинга `container_v4`;
    `rewrap-v6` не реализован — старые контейнеры пересобираются конвертерами
    из исходных данных.
- **Данные v6:** шесть закоммиченных аналитических контейнеров пересобраны с
  теми же размерами (VSOP87 всего 5 308 032 Б, ELP82B 1 135 616 Б) и новыми
  SHA-256:
  VSOP87A `dd619432a03b1dad5d79841e8b451ccba6fb5b0c405603053267acba6714451e`,
  B `115cf8fa7549237d2e92d8cae65847b38d2bd0e943cf647e8811ea51b95f6557`,
  C `0f941a41c7f88bff757eb820263b779131c1a5ffc2bb83ecbd87840ec816ea4a`,
  D `8f18b6f5d11b144fcdecbd4d62f1dada9187fdada56d342d0fd4a6daa34a2e99`,
  E `358574c16b60cbd5fd7d20b5228ce5555aa062abb4885690776269e354a68b06`,
  ELP82B `c43c93537b06da61a36508a103d87068dfe3404ddf8315e13959e717200ba4a3`;
  манифесты `0a86be37…9fecb27` (VSOP87) и `fcc9a88a…c760e06c31` (ELP82B).
  Релизный архив — `dist/octant-data-v6.tar.zst`, **2 980 858 Б**, SHA-256
  `df6345b4ad9e1f795312296adebb8b224a35e010986245592a157d32b3356069`
  (13 файлов; v5-архив заменён и удалён). Численные кэши fetch-only
  (INPOP21a/EPM2021/EPM2021H/JPL/ELP-MPP02) требуют повторной конвертации в
  v6; их прежние v5-хеши не относятся к v6-контейнерам.
- **Крейты и фасад:** новый `octant-catalog` (v0.1, `no_std`, zero-alloc,
  `forbid(unsafe_code)`) и опциональная фича фасада `small-bodies`
  (реэкспорт `octant::catalog`); фичи `time`, `frames`, `frames-iau2000a`
  остаются опциональными и описанными в `docs/astronomy.md`.

#### Добавлено

- **SPK type 21 / MDA:** исправлен разбор трейлера type 21 (`MAXDIM`
  15..=25 по последнему слову, `DLSIZE = 4*MAXDIM + 11`, `N`, каталог
  `floor(N/100)`, проверка точного числа слов/эпох/`G`/`KQMAX1`/`KQ`),
  хранение в `OCTNUM5` encoding 5 компактным шагом `DLSIZE*8`
  (`MdaLayout`, `MAXDIM = (DLSIZE-11)/4`), рантайм-проверки `MdaLayout` и
  `mda_record`; `eval_mda` исправлен (`MAXDIM ≤ 25`, `KQMAX1 = 26`-совместимые
  буферы, `Workspace`-кэш bracket/записи, no_std/libm-free, без аллокаций).
  Нового SIMD нет (короткие циклы `MAXDIM ≤ 25` не окупают AVX2); оптимизации
  — кэш bracket/record и бинарный поиск. Тесты: `octant-spk/tests/type21.rs`,
  `octant-data/tests/numeric.rs`, `xtask/src/spk/tests.rs`.
- **Horizons SPK малых тел:** `scripts/fetch-horizons-spk.sh` (Horizons API,
  `--command 2060/95P`, `--des 20002060`, чанки ≤ 200 лет с перекрытием,
  HTTPS/TLS, ретраи с `Retry-After`/backoff, `User-Agent`, кэш вне
  репозитория, `manifest.json` с `target`/`center`/`frame`/`spk_type`/
  `coverage`/`solution`/`model_pars`/SHA-256; Fair Use). Проверка на реальном
  Chiron: `chunk-0001.bsp` 71 680 Б, `target = 20002060`, `center = 10`,
  `frame = 1`, `type = 21`, `solution = "JPL#171"`,
  `model_pars.small_body_perturbers = "SB441-N16"`.
  `cargo xtask spk convert --source-manifest FILE` проверяет JSON (≤ 1 MiB,
  глубина ≤ 32, без дублей/нефинитов) и переносит provenance в метаданные,
  отклоняя несоответствие target/center/frame/type.
- **Каталог малых тел `OCTCAT1`:** парсер/валидатор в `octant-data`
  (`CatalogBank`, SoA-entry, key/id-индексы, строковый пул UTF-8, `OCTEXT1`),
  новый крейт `octant-catalog` (`Catalog`/`File`, `TargetId`, `BodyName`,
  `Lookup`, `ResolveError`, `SmallBody`, `Elements`, `File::open_from_env` по
  `OCTANT_CATALOG_FILE`/`OCTANT_SMALL_BODIES_FILE`, env-путь внутри
  `OCTANT_DATA_DIR`), `scripts/fetch-small-body-catalog.sh` (MPCORB и/или
  SBDB, `--accept-license`/`--force`/`--no-build`/`--sbdb-file`/`--dry-run`,
  fetch-only, manifest) и `cargo xtask catalog build --mpcorb FILE --sbdb FILE
  --provenance FILE --out FILE`, `verify --in FILE`, `inspect --in FILE
  [--resolve QUERY]`. MPCORB: только нумерованные (`spk_id = 20 000 000 +
  number`, legacy `2 000 000 + number`); SBDB: JSON/CSV адаптер, алиасы
  только из полей источника (реальный SBDB Chiron не даёт `95P`/`95P/Chiron`
  без явных aliases); `packed_designation` — O(K) на `get` (известное
  ограничение); полный MPCORB не прогонялся. `small-bodies.octant` входит в
  `ALLOWED_FILE_NAMES`, поэтому `File::open_from_env`/`open` находят его и по
  имени, и по явному env-пути/`open_path`.
- **Документация:** новый [`docs/small-bodies.md`](docs/small-bodies.md);
  обновлены `README.md`, `NOTICE`, `SECURITY.md`, `THREAT_MODEL.md`,
  `docs/{architecture,astronomy,benchmarks,container,data,developers,elp2000,elpmpp02,jpl,licenses,numerical-sources,planetary}.md`
  и `fuzz/README.md`.
- **Фаззинг:** цель `container_v6` заменила `container_v4`; корпус
  `make-corpus.py` (1 591 файл, ~9,3 МБ; 28 валидных корневых семян, включая
  `catalog-chiron.octant`, 4 v5-негативных) содержит валидные v6-семена,
  синтетику (включая MDA/type 1/21) и негативные v5-семена; `fuzz_like`
  проверяет их отклонение/отсутствие паник.


### Астрономический слой: время и системы отсчёта (`octant-time`, `octant-frames`, MVP)

#### Добавлено

- **Новый крейт `octant-time`** (v0.1, безусловно `#![no_std]`, без `alloc`,
  `#![forbid(unsafe_code)]`, единственная зависимость — `octant-core` без
  default features, Cargo-фич нет). Двухчастные эпохи `Epoch<S>`
  (`day: i64` от MJD 51544 + `sec: f64`) и `TimeDelta`; шкалы
  `Tai`/`Tt`/`Tdb`/`Tcg`/`Tcb`/`Utc`/`Ut1`; преобразования TAI↔TT
  (`TTMTAI = 32.184` с), TT↔TDB по полной геоцентрической модели ERFA
  `eraDtdb` (787 членов Фэрхеда–Бретаньона + поправка масс JPL,
  `tdb_minus_tt_geocentric`), TT↔TCG (`ELG`, опорная эпоха 1977-01-01),
  TDB↔TCB (`ELB`, `TDB0`); календарь Julian/Gregorian (явный выбор,
  астрономическая нумерация, годы `-4799..=9999`, `GREGORIAN_REFORM_MJD =
  -100_840`), ISO 8601 parse/format в буфер вызывающего; `LeapTable::iers()`
  (42 записи ERFA `dat.c`: 14 drift 1960–1971 + 28 скачков 1972–2017,
  `"IERS-Bulletin-C-2017"`), `EopTable`/`EopSample`/`Eop`/`EarthOrientation`
  с линейной интерполяцией `UT1−TAI` в TAI и ошибкой `MissingEop` вне
  покрытия. `Eop` хранит поля приватно и создаётся через `Eop::new`
  (геттеры `ut1_minus_tai()`/`orientation()`), `EopTable::new` валидирует
  непустоту/id, диапазон дат, монотонность, конечность и физические пределы
  (`|UT1−UTC| <= 2 с`, `|xp|,|yp| <= 1″`, `|dx|,|dy| <= 100 mas`;
  `Eop::new` — `|UT1−TAI| <= 1000 с`), `LeapTable::new` — диапазон дат,
  `|offset| <= 100 с`, `|rate| <= 1 с/сутки` и шаг ровно `+1 с`;
  конструкторы `Epoch` возвращают `NonFinite`/`OutOfRange` на экстремальных
  значениях (безопасная бесцикловая нормализация), а UTC
  `jd_parts`/`from_jd_parts` необратимы внутри `23:59:60` (документировано в
  rustdoc и тесте); явный мост
  `Epoch<Tdb>::to_julian_date`/`from_julian_date` к
  `octant_core::JulianDate<Tdb>`; детерминированная математика без
  `libm`/`std`/`mul_add` (doc-hidden `__math` для `octant-frames`): точный
  IEEE `fmod`, Cody–Waite до `6.7e9` и Payne–Hanek для больших аргументов
  `sin_cos` (нефинитные → `NaN`); `TimeError` (`#[non_exhaustive]`,
  `core::error::Error`).
- **Новый крейт `octant-frames`** (v0.1, `#![no_std]`, без `alloc`,
  `#![forbid(unsafe_code)]`, зависимости `octant-core` и `octant-time`;
  фича `iau2000a` объявлена и зарезервирована). `Mat3`, `Rot3`, типизированные
  `Transform<F, T>` с аналитическими производными по TT-суткам
  (`apply_state_per_day`/`apply_state_per_second`); маркеры
  `Icrs`/`Gcrs`, `EquatorJ2000`, `EclipticJ2000`, `EquatorOfDate`,
  `TrueEquatorOfDate`, `Cirs`, `Tirs`, `Itrs`; IAU 2006 P03 (`obl06`,
  `pfw06`, `fw2m`, `frame_bias`, `precession_bias`) + IAU 2000B
  (`nut00b`, 77 членов) и `PnModel::Iau2006_2000B` по умолчанию;
  ICRS↔EclipticJ2000 (наклонность IAU 2006 `84 381.406″`),
  ICRS↔EquatorJ2000, ICRS→средний/истинный экватор даты; `era00`,
  `gmst06`, `gast06`, `eors`, CIO `s06`, `c2ixys`, `gcrs_to_cirs`,
  `pom00`, `sp00`, `gcrs_to_itrs`/`itrs_to_gcrs` (`W·Rz(ERA)·Q`);
  `c2ixys`/`eors` возвращают `Result` с проверкой домена/конечности;
  `is_orthonormal` отклоняет нефинитные матрицы и `tol <= 0`/`NaN`/`Inf`;
  `geodetic_to_itrs`/`itrs_to_geodetic` (WGS84, метры/радианы; границы
  домена и `fmod`-редукция долготы), `observer_gcrs` (позиция и скорость в
  GCRS); `FrameError` (`#[non_exhaustive]`, `core::error::Error`).
- **Фасад `octant`:** опциональные фичи `time`, `frames` (подразумевает
  `time`) и `frames-iau2000a` (подразумевает `frames`), все выключены по
  умолчанию; `default` не менялся; реэкспорт `octant::time`/`octant::frames`.
  Существующий `octant::Tdb` остаётся маркером `octant-core`, маркер эпохи —
  `octant::time::Tdb`.
- **Данные ERFA v2.0.1 и генерация таблиц:** вендорены `data/erfa/`
  (`LICENSE`, `dat.c`, `dtdb.c`, `nut00b.c`, `s06.c`, `SHA256SUMS`,
  `PROVENANCE.md`; тег `v2.0.1`, коммит
  `9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`, 5 файлов / 108 431 Б,
  BSD-3-Clause); `cargo xtask erfa gen` проверяет SHA256SUMS и генерирует
  `crates/octant-time/src/tables.rs` и `crates/octant-frames/src/tables.rs`,
  `cargo xtask erfa check` сверяет их побайтово; копии `LICENSE-ERFA` лежат в
  обоих крейтах для `.crate`, сам `data/erfa/` в `.crate` не входит.
- **Тесты и документация:** golden-векторы ERFA v2.0.1 (`t_erfa_c.c` и
  таблица дизайна), календарные/ISO-тесты, тесты точности математики
  (включая точный `fmod` и Payne–Hanek), тесты валидации таблиц/экстремальных
  входов (`validation.rs`), property-тесты (ортонормальность, `det = +1`,
  производные против конечных разностей, обратимость WGS84,
  композиция/обращение) в `crates/octant-time/tests/` и
  `crates/octant-frames/tests/`; новый документ
  [`docs/astronomy.md`](docs/astronomy.md), обновлены `README.md`,
  `docs/architecture.md`, `docs/developers.md`; CI проверяет `erfa check`,
  `no_std`-сборки новых крейтов и фасада с `frames`/`frames-iau2000a`,
  `forbid(unsafe_code)` для обоих крейтов. Проектные документы:
  `docs/design/time-frames.md`, `docs/design/v6-small-bodies.md`,
  `docs/design/security-astronomy.md`.

#### Ограничения MVP (не реализовано)

> Историческая запись этапа MVP. IAU 2006/2000A, видимые места,
> `octant-stars`/`octant-apparent`/`octant-observer`, EOP/leap-парсеры и
> fetch-only скрипт IERS реализованы в разделе от 2026-12-22 выше; пункты
> ниже описывают состояние именно того этапа.

- IAU 2006/2000A: `PnModel::Iau2006_2000A` существует в API, но всегда
  возвращает `FrameError::ModelUnavailable`; фичи `iau2000a` /
  `frames-iau2000a` зарезервированы под этап 2 (таблицы 2000A не добавлены).
- `Wdot`/`sdot` и производные поправок CIP равны нулю в MVP; `Qdot` и
  скорость ERA включены.
- TDB−TT только геоцентрическая (`tdb_minus_tt_geocentric`); топоцентрическая
  `tdb_minus_tt_topo` не реализована.
- Нет встроенной таблицы EOP, парсинга `finals2000A`/C04, сетевого доступа и
  загрузки данных внутри библиотеки; EOP и пользовательские leap-таблицы
  задаёт вызывающий (вне покрытия — `MissingEop`/`LeapSecondUnknown`).
  Встроенная таблица leap seconds покрывает 1960–2017 и не предсказывает
  будущие скачки.
- Нет переносов начала координат (барицентр/геоцентр/топоцентр), светового
  времени, аберрации, отклонения света и рефракции; видимые места и
  `octant-observer`/`octant-apparent` — в планах.
- Контейнер `.octant` v6, SPK type 21, каталог малых тел и Horizons были
  только архитектурным проектом `docs/design/v6-small-bodies.md` на момент
  этого этапа; они реализованы отдельным разделом от 2026-12-22 выше.

### Оптимизации OPT-A, OPT-B, OPT-C: ELP/MPP02 SIMD-фазы, SPK/JPL/INPOP/EPM, аналитика и аллокации

#### Добавлено

- **OPT-A — `PolyPhaseBank` и `KernelSet::poly_phase` в `octant-series`:**
  публичный `PolyPhaseBank<'a>` (пять плоскостей `f64` `c0..c4` с шагом
  `count`, флаг `cosine`, `is_consistent()`, `plane(k)`) и
  `KernelSet::poly_phase(&bank, t, amplitudes) -> (sum, rate)`, считающий
  `Σ A_i·trig(Σ_k c_ki·t^k)` и производную. Реализация: AVX2+FMA — 8 термов
  за итерацию (хвосты 4/1), SSE4.1 — 2 терма, переносимый/Scalar/Reference;
  `no_std` + `libm`. Существующие `sin`/`cos`, `linear_phase`,
  `multi_arg_phase` и Чебышёв-ядра не менялись; инвентарь `unsafe` тот же
  (3 файла / 5 `#[allow(unsafe_code)]` + 1 в `xtask`).
- **OPT-A — `octant-elpmpp02`:** фаза каждой секции раскладывается один раз
  при загрузке в 5 полиномиальных плоскостей (порядок Fortran `READFILE`),
  `ArgumentBound` строится по `max|ck|`, удалены `Vec<Series>` и
  runtime-множители. `Elpmpp02` хранит блок коэффициентов в `Cow` (`Owned` из
  `from_bytes`, `Borrowed` из кэша `File`); `File` кэширует блок коэффициентов
  и `ArgumentBound` в `OnceLock`. `state`/`state_batch` не выделяют память;
  `state_batch` бит-идентичен `state` (включая параллельную ветку).
- **OPT-B — быстрые пути `octant-spk`/`octant-jpl`:** кодировка 3
  `ChebVelocity` (SPK type 20, EPM2021/EPM2021H) — внутреннее zero-copy
  представление `ChebVelocityFast` (непрерывный срез коэффициентов, O(1)
  индекс) и трёхкомпонентное ядро `chbigr3` (бит-в-бит), общий enum
  `FastCheb`; `Tabular` — трёхкомпонентные ядра
  `lgresp3`/`lgrint3`/`hrmesp3`/`hrmint3`/`lgrint_planned3`/`hrmint_planned3`,
  const-generic стековые буферы (окно ≤ 8), contiguous-срезы и блочный индекс
  (plan-путь type 18 использует кэшированный `1/denom`, последние биты
  отличаются — тесты допусков проходят); MDA — contiguous и запись прямо в
  `Workspace`; `ChebTable` — кэш дескриптора `ChebTableCache` в `Workspace`,
  3-компонентный Кленшоу state+derivative за проход; `states_many` —
  группировка по `(target, center)` до 8 групп по 4 даты без heap-аллокаций;
  `octant-jpl` строит битовую маску planet-centered банков при создании
  `Ephemeris` (устранён повторный скан `has_segment`); загрузка —
  `from_bytes` аллокации 43/43/60 → 5–6 (DE440s/INPOP/EPM; `File` 46 → 9),
  точные ёмкости `Vec`, плоский BFS без `Vec<Vec>`, `sort_unstable_by_key`;
  `Workspace` 2856 → **2880 Б**. `Kepler`/`Elements` не менялись; остальные
  высоты точности и выходы бит-идентичны (кроме последних битов type 18).
- **OPT-C — аналитика, System и предвыделение:** VSOP87 — слияние валидации и
  построения кэша в один проход `build_checked` (без повторного
  `schema6_bank`), нативные срезы `max_argument`/проверки sine-плоскости
  (fallback unaligned/BE), `states_for_bodies_into` одного тела без rayon
  (≥2 — прежний parallel); ELP2000 — предвыделение `Vec` main(3)/linear(33);
  планетарные — предвыделение `bodies`/`sections`, нативный fast-path
  `fill_trig_4dates`/parallel (без `from_le_bytes` для выровненных, fallback),
  `Dense` (`dense_with`) батчит 32 члена через `KernelSet::sin_cos_batch`
  вместо `sin_cos4` каждые 4 (порядок аккумуляторов/свёртки сохранён,
  бит-идентично); System — `Plan`/`Group` с inline-хранилищем до 16 целей
  (`InlineList`, spill в heap для длинных), 1-датный план `Sequential`/`Dates`
  без аллокаций, тест spill.

#### Производительность (OPT-A/B/C; шумный хост, парные/CPU time, min)

- **OPT-A (MPP02):** paired release, `taskset`, min из 3–5: `state_cartesian`
  633 945 → 314 994 нс (**2,01×**), `state_batch[1]` 560 018 → 306 603
  (1,83×), `[4]` 618 222 → 315 948 (1,96×), `[64]` 532 316 → 272 823 (1,95×),
  `[256]` 611 090 → 281 351 (2,17×), `[1024]` 601 990 → 321 433 (1,87×);
  инструкций на `state` ~1,43M → 0,67M (**≈2,15× меньше**, ~18,6 на терм). На
  тихом хосте при прежней базе ~281 мкс ожидается ~140–150 мкс/состояние
  (прежние 281 мкс и «2,2× медленнее ELP82B» — база до OPT-A). Загрузка:
  `from_bytes` `HeaderOnly` 4,19 → 2,55 мс (1,64×), `Payload` 5,58 → 4,02 мс
  (1,39×), аллокации 3 → 1 (блок 1 436 040 Б); `File::dataset` первый — 1,
  повторный — 0 аллокаций (~0,08–0,27 мс). Точность: Table 8 PDF LLR
  4,35e-6 км / 1,72e-4 км/сутки, DE405 1,94e-5 км / 1,75e-4 км/сутки
  (допуск 1e-3); реплика Fortran `READFILE`/`EVALUATE` на 41 + 16 датах:
  LLR макс. положение ~2,0e-5/2,35e-5 км, скорость ~3,07e-4 км/сутки; DE405
  2,17e-5/3,2e-5 км, скорость ~2,9e-4 км/сутки (в допусках 1e-4 км /
  1e-3 км/сутки); официальная сетка Fortran в этом раунде не запускалась
  (`ELPMPP02_REFERENCE_DIR` не задан). Счётчики инструкций
  ELP2000/VSOP87/планетарных теорий идентичны — без регрессии.
- **OPT-B (paired min CPU time):** EPM2021 Луна `single_ws` 274,7 → 110,5 нс
  (**2,49×**), `single_nows` 318,6 → 147,5 (2,16×), `batch4` 1 112 → 468 нс
  (2,38×), `batch64` 17 324 → 6 750 нс (2,57×), `batch1024` 277 960 →
  114 304 нс (2,43×), `states_many` 4 тела 365 033 → 166 771 нс (2,19×),
  grouped 378 851 → 157 354 нс (2,41×); DE440s Луна `single` ~114 → ~112 нс
  (~1,0×), `batch4/64/1024` ~0,93–0,98, `states_many` 4 тела 150 944 →
  104 153 нс (1,45×); INPOP21a Луна `single` 59,4 → 62,7 нс (0,95×, шум),
  `batch` ~0,90–0,93, `states_many` 4 тела 121 966 → 87 808 нс (1,39×);
  `octant-jpl` DE440s Mars `single` 1 209 → 89,7 нс (**13,5×**), Jupiter
  1 167 → 81,9 нс (**14,25×**), Earth/Moon ~1,0×, Mars `batch64` 3 622 →
  2 531 нс (1,43×). Синтетика: enc3 single 2,1–2,7×/batch 2,1–2,3×, tab8
  2,3–2,4×, tab13 w4/w8 single_ws ~2×/batch 1,3×, tab18 2,2–2,8×, MDA
  1,3–1,6×, ChebTable 1,6–2,2×; Kepler/Elements без изменений. Время загрузки
  в шуме (доминирует SHA/валидация `octant-data`), выигрыш — в аллокациях.
- **OPT-C:** VSOP2013 EMB `Dense state_with` 5,071 → 3,252 мс (0,64×, −8,7 %
  инструкций), `Dense batch64` 551,1 → 415,8 мс (0,75×); TOP2013 Jupiter
  `Dense state_with` 0,715 → 0,389 мс (0,54×); `Shared`/VSOP/ELP/System
  64/1000 — паритет в шуме, биты совпали; batch4/64 планетарных −2,2 %
  инструкций (шум). Загрузка/аллокации: VSOP87A `Dataset::from_bytes`
  2,24 → 1,36 мс (0,65×), `File::dataset` warm 0,85 → 0,38 мс (0,45×), `File`
  open+dataset `Payload` 2,08 → 1,75 мс, `HeaderOnly` 1,29 → 0,97 мс; ELP82B
  `from_bytes` 9/38 408 → 5/26 416 Б (`File` 12 → 8); VSOP2013 54/333 376 →
  12/148 456 Б; TOP2013 34/250 736 → 8/94 552 Б; System 1 дата Seq/Dates
  6/336 → 0/0, 64/1000 steady 0/0. Остаточные: `File::open` 3/376 Б,
  планетарный parallel-batch 4–5 вызовов/6–7,6 КБ (rayon),
  `Planetary::bodies()` `Vec`.
- **Проверки/документация:** биты 14/14 хешей base/current совпали; оракул
  420/420, `.ctl`/дальний диапазон, ELP Table H — passed;
  `cargo test --workspace --all-features --locked` — 812 passed / 0 failed /
  2 ignored, `xtask` 103, fmt/clippy/rustdoc/`no_std`, `fuzz_like` 1264 seeds.
  Обновлены `docs/benchmarks.md` (разделы OPT-A/B/C, старые O1/O2/X1–X3/Y2/Y3
  помечены как исторические базы), `docs/elpmpp02.md`,
  `docs/numerical-sources.md`, `docs/jpl.md`, `docs/developers.md`,
  `docs/architecture.md`, `docs/elp2000.md`, `docs/planetary.md`,
  `docs/system.md`, `README.md`. Закоммиченные данные v5 и релизный архив не
  менялись (**2 976 228 Б**, SHA-256 `ffda0bac…93478`); Rust-код не
  откатывался и новых `unsafe` не добавлял.

### Лунная теория ELP/MPP02, численные источники INPOP21a и EPM2021/EPM2021H (только загрузка)

#### Добавлено

- **Новый крейт `octant-elpmpp02`** (крейт v0.1, `#![forbid(unsafe_code)]`,
  `no_std` + `libm`, фичи `std`/`mmap`/`copy-fallback`/`simd`/`force-scalar`/
  `parallel`/`bench-kernels`; фича фасада `octant` **`elpmpp02`**, по
  умолчанию выключена, реэкспортируется как `octant::elpmpp02`). Вычисляет
  официальную лунную теорию ELP/MPP02 Chapront & Francou (2003, A&A 404, 735;
  IMCCE/SYRTE, декабрь 2002) с `Variant::{Llr, De405}` (`param_set` 2/3) и
  теми же единицами/системой координат, что у ELP2000: геоцентрическая средняя
  динамическая эклиптика J2000, `LunarState`/`LunarCartesianState` в
  угл. сек/км, угл. сек/сутки, км/сутки, TDB, `t` в юлианских веках. API:
  `Elpmpp02::{from_bytes, from_bytes_with_verify, from_store, state,
  state_cartesian, state_batch, validity, extrapolate, variant, variant_name,
  series_count, term_count, main_terms, perturbation_terms, container,
  kernel_name, kernel_width}`, `File::{open*, open_variant*, open_from_env*,
  verify_payload, dataset}`, `Verify::{Payload, HeaderOnly}`, `EvalError`,
  `DataError`, `LoadError`, `Variant`, `Calibration`, `ARG_NAMES`; env
  `OCTANT_ELPMPP02_FILE` внутри `OCTANT_DATA_DIR` (по умолчанию
  `elpmpp02.octant`; загрузчики вариантов используют `elpmpp02-llr.octant` /
  `elpmpp02-de405.octant`). Суммы членов используют
  `octant-series::KernelSet::multi_arg_phase` (AVX2/переносимое/эталонное в
  зависимости от границы времени загрузки и даты).
- **Формат контейнера ELP/MPP02** использует универсальную раскладку v5 **без
  изменений на уровне байтов** (`OCTBANK4` `bank_version = 4`,
  `format_version = 5`, `term_schema = 8`): `theory_id = 11`, `body_id = 12`,
  `frame = 4` (LBR), `units = 4`, `time_scale = 1` (TDB), `time_unit = 2`
  (век), `arg_set = 2`, `param_set = 2` (LLR) / `3` (DE405), `bank_mode = 3`,
  `arg_max_power = 4`. Для каждого варианта 14 секций: основная задача —
  3 секции (4 аргумента `[D, lp, l, F]`, синус долготы/широты и косинус
  расстояния с `kind = 3`; калиброванное `A_eff` материализуется из
  `INITIAL`/`READFILE`, включая масштаб расстояния `−2A·DELNU/3`; основная
  `ZERO_B`; множители `i16`; 2 645 членов) и возмущения, сгруппированные по
  степени времени, как секции синуса с 13 аргументами
  (`[D, lp, l, F, Me, Ve, EM, Ma, Ju, Sa, Ur, Ne, zeta]`,
  `A = sqrt(S² + C²)`, `B = atan2(C, S)`, `alpha = 0..=3`; координата 2 при
  `alpha = 3` пустая, поэтому секции нет; 33 256 членов); всего **14 секций,
  35 901 член**. Формула следует `ELPMPP02.for` (`INITIAL`, `READFILE`,
  `EVALUATE`, поправки LLR/DE405 и Table 6, Laskar 1986 `P/Q`, W1/δW2/δW3,
  планетарные средние долготы `p(1..8)`, `ζ`, `T^alpha`, аналитические
  производные; `B6` игнорируется, как в Fortran). Окно валидности —
  консервативное проектное **J2000 ± 4000 юлианских лет** (JD `990 545` …
  `3 912 545`); официальное уведомление не публикует интервал.
- **Загрузка/конвертация/проверка ELP/MPP02:**
  `scripts/fetch-elpmpp02.sh` загружает 9 закреплённых файлов (`README.TXT`,
  `ELPMPP02.for`, `elpmpp02.pdf`, `ELP_MAIN.S1..S3`, `ELP_PERT.S1..S3`;
  3 674 705 Б) в `$OCTANT_ELPMPP02_CACHE` / `~/.cache/elpmpp02` /
  `/tmp/elpmpp02`, проверяет `Content-Length`/SHA-256, записывает `.sha256`
  для каждого файла и `SHA256SUMS.elpmpp02`.
  `cargo xtask elpmpp02 convert --raw <dir> --out <dir|file.octant>
  [--variant llr|de405|all]` записывает `elpmpp02-<variant>.octant`,
  `manifest.toml`, `SHA256SUMS` и **отказывается писать внутри
  git-репозитория**; `check` проверяет хеши исходников, побайтовую пересборку,
  разбор/метаданные v5, побитовое совпадение членов, manifest/SHA256SUMS и
  контроли Table 8. В `octant-data::path::ALLOWED_FILE_NAMES` добавлены
  `elpmpp02.octant`, `elpmpp02-llr.octant`, `elpmpp02-de405.octant`;
  `scripts/check-crate-contents.sh` включает `octant-elpmpp02`.
  Локально преобразованы (не в git): `elpmpp02-llr.octant` 1 444 928 Б
  SHA-256 `130a2e9c…1e934ca`, `elpmpp02-de405.octant` 1 444 928 Б SHA-256
  `bc058c93…f826a795`, manifest `7f86c9a9…` (14 секций, 35 901 член).
- **Точность/производительность ELP/MPP02:** максимумы Table 8 PDF LLR
  4,35e-6 км / 1,72e-4 км/сутки и DE405 1,94e-5 км / 1,75e-4 км/сутки
  (допуск теста 1e-3). Против официального Fortran `ELPMPP02.for` (gfortran,
  2 407 дат 1950–2060 и ±3000 лет): LLR максимум 3,108e-5 км / RMS 2,887e-6 км,
  DE405 максимум 2,357e-5 км / RMS 2,433e-6 км, максимальная скорость
  3,183e-4 км/сутки. Против DE440s/DE441 (1950–2060, 2 679 дат, шаг 15 дней,
  поворот Table 7): MPP02 LLR среднее/максимум \|Δλ\| 0,0430″/0,0542″,
  \|Δβ\| 0,0022″/0,0087″, \|Δr\| 0,0009/0,0039 км; MPP02 DE405
  0,0091″/0,0202″, 0,0018″/0,0074″, 0,0010/0,0036 км; ELP82B
  0,1926″/0,7521″, 0,0084″/0,0546″, 0,0225/0,1088 км (MPP02 LLR ≈4,5× по
  среднему / 13,9× по максимуму λ, 3,8× / 6,3× β, 25× / 28× r — улучшение;
  официальное заявление ≥3×/8×). На ±3000 лет против DE441 различия
  превышают границы PDF 50″/5″/10 км (они относятся к DE405/DE406; поворот
  Table 7) — задокументированное ограничение. Release AVX2 (база до OPT-A;
  текущие цифры — в разделе OPT-A выше): `state_cartesian`
  281 мкс (7,83 нс/член), `state` 279 мкс, батчи 1/4/64/1024
  ~275–278 мкс/состояние, доступен `parallel`; ELP82B 130 мкс (~2,2×
  быстрее до OPT-A). `octant-tests`/оракулы не тронуты; существующие результаты
  ELP2000/VSOP/планетарных теорий не изменились.
- **Внешние численные источники только через загрузку, через конвейер SPK/v5:**
  `scripts/fetch-numerical-sources.sh` (`--inpop21a --span 100|1000|both`,
  `--epm2021 [--spk-only]`, `--epm2021h --spk-only`, `--dest`; env кэша
  `OCTANT_INPOP_CACHE`/`OCTANT_EPM_CACHE`/`OCTANT_EPM2021H_CACHE`,
  `OCTANT_FETCH_MAX_TIME`, возобновляемый `.part`,
  `Content-Length`/SHA-256/`SHA256SUMS.<source>`, безопасное извлечение tar
  INPOP, уведомления; для хостов `ftp.iaaras.ru` при ошибке TLS
  (истёкший сертификат/`Unexpected TLS EOF`) — автоматический fallback
  `curl -k` с предупреждением в stderr при сохранении проверки размера и
  SHA-256, а также `OCTANT_FETCH_INSECURE_TLS=1` для принудительного режима
  только на EPM-хостах; INPOP/NAIF без изменений) и
  `scripts/convert-numerical-sources.sh`
  (`--inpop21a --span`, `--epm2021`, `--epm2021h --no-fetch`, `--out`,
  `--no-fetch`, `--no-convert`; вызывает release `xtask spk convert`, печатает
  размер/SHA-256).
- **INPOP21a (IMCCE, только загрузка):** архивы
  `inpop21a_TDB_m100_p100_spice.tar.gz` (24 194 181 Б, SHA-256 `63502ef8…`) и
  `inpop21a_TDB_m1000_p1000_spice.tar.gz` (242 035 499 Б, SHA-256
  `033a02e0…`); SPK type 2, frame 1, little-endian, `1..10,399→0`, `301→399`,
  `_time.bsp` `1000000001→1000000000` (TT−TDB). `.bpc` лунной либрации PCK не
  читается/не преобразуется. Преобразованные контейнеры (не в git):
  `inpop21a_m100_p100.octant` 26 517 440 Б SHA-256 `f56d1cdc…` (JD
  2414105..2488985, 13 секций, 0,102 с / RSS 41,4 МБ),
  `inpop21a_m1000_p1000.octant` 265 472 320 Б SHA-256 `524c631f…` (JD
  2076601..2826489, 13 секций, 0,658 с / RSS 294 МБ). Геоцентрическая Луна
  против DE440s: Δpos 1,943 м (J2000) / 2,285 м (2025), Δvel
  0,0039/0,0067 мм/с; `state` ~183–194 нс (DE440s ~143 нс) — база до OPT-B,
  текущие отношения см. OPT-B выше;
  `coverage(301, 0)` — `None` (прямой банк `301←399`);
  `state_km(301, 0/3/399)` разрешается через граф.
- **EPM2021 (ИПА РАН, только загрузка):** `epm2021.bsp` 154 278 912 Б SHA-256
  `aa848908…`, `moonlibr_epm2021.bpc` 11 985 920 Б, TPC/TF; SPK type 20
  (velocity Chebyshev) + TT−TDB type 2, frame 1, 22 сегмента: `1..10,3,399→0`,
  `301→399`, TT−TDB и 9 малых тел (`2000001` Ceres, `2000002` Pallas,
  `2000004` Vesta, `2000007` Iris, `2000324` Bamberga, `2090377` Sedna,
  `2136108` Haumea, `2136199` Eris, `2136472` Makemake). Преобразованный
  `~/.cache/epm-converted/epm2021.octant` (не в git) **153 790 400 Б**,
  SHA-256 `20330c23…`, 22 секции, покрытие JD 2374000.5..2530000.5
  (1787–2214), конвертация 0,294 с / RSS 174,9 МБ; parse/from_bytes в
  порядке; геоцентрическая Луна против DE440s 0,685/2,031 м, `state` ~848 нс
  (база до OPT-B; см. OPT-B выше);
  `.bpc` не преобразуется.
- **EPM2021H (ИПА РАН, только загрузка):** `epm2021h.bsp` **10 977 106 944 Б**
  (~10,9 ГиБ), SHA-256 `ad4d841ab5a7c64261842cb655ba0b936afb3aba9608fae33e80b851ba7796e9`;
  type 20 (планеты/малые тела/Луна/Земля) + type 2 (TT−TDB), frame 1,
  22 сегмента с тем же набором целей, что у EPM2021 (`1..10, 3, 399 → 0`,
  `301 → 399`, TT−TDB `1000000001 → 1000000000`, 9 малых тел), покрытие JD
  −3 100 000 … 8 000 000 (13 199 до н. э. – 17 191 н. э.). Файл полностью
  скачан и потоково преобразован в `~/.cache/epm-converted/epm2021h.octant`
  (не в git) **10 941 680 064 Б**, SHA-256
  `9ec36ddde2817127050fd8c8ee24c00b2d6ad9a53234de4ecb6e806ed875fa1d`, v5,
  **22 секции**; конвертация 81,626 с, MaxRSS 10 728 292 КБ (включает
  mmap-страницы 11 ГиБ входа; конвертер потоковый), например `target 301` —
  5 550 000 записей, банк 2 131 200 256 Б. Сквозная проверка parse/state в
  release выполнена интегратором: `cargo test --release -p octant-spk --test
  real_numerical_sources` с
  `OCTANT_EPM_SPK=/home/ivlev_dev/.cache/epm-converted/epm2021h.octant` прошёл
  (2 passed; геоцентрическая Луна против DE440s в допуске 10 м, parse/verify
  Payload, покрытие; отдельные цифры планетного сравнения с DE440s не
  публиковались). `epm2021h.bpc` 852 485 120 Б в
  этой работе не скачивался и не конвертируется (PCK лунной либрации не
  поддерживается SPK-контуром).
- **Тесты/документация:** опциональный env-gated
  `crates/octant-spk/tests/real_numerical_sources.rs` (`OCTANT_INPOP_SPK`,
  `OCTANT_EPM_SPK`; без env — пропуск, с env — разбор/покрытие/геоцентрическая
  Луна против DE440s с допуском 10 м/TT−TDB и покрытие гелиоцентрических
  планет 1..10); фаззинг `Elpmpp02` добавлен в `theories` с синтетическим
  `elpmpp02-synthetic.octant` (корпус **1 264 сида**). Новые
  `docs/elpmpp02.md` и `docs/numerical-sources.md`; обновлены `docs/jpl.md`,
  `docs/developers.md`, `docs/data.md`, `docs/architecture.md`,
  `docs/benchmarks.md`, `docs/elp2000.md`, `docs/container.md`,
  `docs/licenses.md`, `NOTICE`, `README.md`, `THREAT_MODEL.md`, `SECURITY.md`,
  `fuzz/README.md`. Закоммиченные данные v5 и релизный архив остаются
  **2 976 228 Б** / SHA-256 `ffda0bac…93478` (не тронуты).
- **Лицензирование/атрибуция:** коэффициенты ELP/MPP02 не имеют явной
  открытой лицензии (IMCCE/SYRTE/Observatoire de Paris; Chapront & Francou
  2003, A&A 404, 735) — только загрузка, не вендорятся/не архивируются.
  INPOP21a — под IMCCE Legal Notice (воспроизведение/коммерческое
  использование требует разрешения); EPM2021 / EPM2021H — под IAA RAS Terms
  of Use (научное использование с атрибуцией и благодарностями). Все три
  доступны только через загрузку и никогда не перелицензируются под
  MIT/Apache-2.0.

### Контейнер v5 (чанковый SHA-256), конвертер SHA-NI, предвалидированные индексы (ломающие изменения)

#### Добавлено

- **Контейнер v5** (`format_version = 5`, `term_schema = 8`): заголовок
  128 Б и записи секций 128 Б не изменились по раскладке; байты банков
  `OCTBANK4` / `OCTNUM4` (`bank_version = 4`), флаги и плоскости не
  изменились относительно v4, а содержимое `bytes[128..chunk_table_offset)`
  побайтово идентично. Флаг заголовка, бит 2 `CHUNKED_SHA256`, теперь
  обязателен; байты заголовка `120..128` хранят `chunk_table_offset`;
  содержимое разбито на чанки `CHUNK_SIZE = 4 MiB`,
  `chunk_count = ceil(hashed_len / CHUNK_SIZE)` 32-байтовых дайджестов
  SHA-256 образуют таблицу чанков по `chunk_table_offset`, за которой следует
  нулевое дополнение до
  `total_len = align64(chunk_table_offset + 32 * chunk_count)`.
  `payload_sha256` теперь является корнем
  `SHA-256(b"OCTANT-V5-CHUNKED-SHA256" || u64 LE CHUNK_SIZE || u64 LE
  hashed_len || u64 LE chunk_count || chunk digests)`. Парсер проверяет
  версию/флаг/смещение/длины/дополнение/границы содержимого;
  `Verify::Payload` проверяет каждый дайджест чанка и корень
  (`ChecksumMismatch { expected, actual }`) и при `std` + `parallel` и
  `chunk_count > 1` хеширует чанки параллельно на rayon с детерминированной
  проверкой порядка чанков и приоритетом структурных ошибок;
  одночанковый/`no_std`/без `parallel` путь остаётся последовательным без
  выделений памяти. `Verify::HeaderOnly` никогда не хеширует;
  `Container::verify_payload()` и кэши верификации `File` сохраняются.
- **SHA-NI везде в `xtask`:** рукописный программный SHA-256 заменён на
  закреплённый `sha2 = "=0.10.9"` (SHA-NI во время выполнения на x86/x86-64,
  ~1 409 МБ/с на хосте разработки; переносимый запасной вариант; без фичи
  `asm`). Потоковый `PayloadWriter` хеширует каждый 4-MiB чанк за один
  проход во время записи (без дополнительного прохода), затем записывает
  таблицу чанков/дополнение/корень; SHA-256 входа выполняется в фоновых
  ограниченных областях потоках.
- **`cargo xtask spk rewrap-v5 --in <v4.octant> --out <v5.octant>`:**
  потоковая переупаковка v4→v5 без потерь; проверяет старый SHA-256
  полезной нагрузки v4, побайтово копирует содержимое и записывает
  заголовок/таблицу чанков/корень v5 (RSS ~7,6 МБ; DE441 9,04 с, `de440`
  0,44 с, `de440s` 0,08 с, `sat441` 1,9 с, `jup365` 3,6 с, планетарные
  0,02–0,14 с). Переупакованные метаданные происхождения могут по-прежнему
  содержать старую информационную строку `format_version` v4.
- **Y3 предвалидированные индексы членов:** `octant-series` предоставляет
  `ValidatedTermIndices<'a>` (приватные поля; создаётся только через
  `KernelSet::validate_term_indices(index: &[u16], table_len: usize) ->
  Option<ValidatedTermIndices>)`, который проверяет каждый индекс
  `< table_len` (предел 65 536; аксессоры
  `as_slice`/`len`/`is_empty`/`table_len`). Четыре безопасных метода
  `sum_terms_1date_{u16,pairs,sine,cosine}_prevalidated` проверяют длины
  плоскостей и `trig.len() >= table_len` за O(1) и пропускают скан индексов
  на каждом вызове; проверяемые методы `sum_terms_1date_*` остаются, а
  x86-ядра используют `const CHECK: bool`. Новых `unsafe`/allow нет
  (workspace 3 файла / 5 allow, `xtask/src/spk/mmap.rs` 1).
  `octant-planetary` валидирует плоскость индексов каждого `SectionData` один
  раз при загрузке (native LE-срез → токен; резервный путь для
  невыровненных/big-endian байтов сохраняет проверяемый путь), `sum_terms`
  использует предвалидированные ядра, а `Dataset::build`/`arguments`
  сохраняют инвариант `trig.len() == ArgumentTable::len()`;
  `forbid(unsafe_code)` сохранён.

#### Изменено (ломающие изменения)

- **Ломающее изменение:** принимается только `format_version = 5` с флагом
  заголовка `CHUNKED_SHA256`; контейнеры v1..v4 отклоняются с
  `DataError::UnsupportedVersion { found, supported: 5 }`. Двойного ридера
  для v4 нет. Экспортируются `FORMAT_VERSION_V5`/`LATEST_FORMAT_VERSION = 5`;
  `FORMAT_VERSION_V4`/`V3` остаются только как устаревшие алиасы
  совместимости исходников, равные 5.
- **Закоммиченные аналитические данные перегенерированы в v5** (байты
  содержимого те же): VSOP87 всего **5 308 032 Б** (A 1 083 776, B 897 600,
  C 1 202 752, D 815 680, E 1 308 224; +320 Б к v4) и ELP82B
  **1 135 616 Б** (+64 Б). Релизный архив теперь
  `dist/octant-data-v5.tar.zst`: **2 976 228 Б**, SHA-256
  `ffda0bac9e6683f61fdf2ac8adb14091e32388d4ab8b14d33e472e8697893478`
  (13 файлов; архив v4 удалён). Манифесты имеют версию v5
  (`format_version = 5`, `container = "v5"`, `term_layout` v5,
  `bank_version = 4`, `term_schema = 8`); кэши `~/.cache/v5-planetary` и
  `~/.cache/jpl-converted-v5` (15 файлов; содержимое/состояния побитово равны
  v4). `package-data.sh`/`verify-data.sh` проверяют заголовки v5, таблицу
  чанков, корень, дополнение, точные размеры и манифесты;
  `check-crate-contents.sh` обновлён до v5.
- **Фаззинг:** `make-corpus.py` генерирует сиды v5 для чанкового
  запечатывания/таблицы чанков плюс синтетический сид ELP/MPP02 с
  несколькими аргументами: **1 264 сида**; `fuzz_like` 100 OK; `octant.dict`
  покрывает `format_version 5`/бит флага 2; артефакт CI —
  `octant-data-v5`.
- **Конвертер/выходные данные:** преобразованные файлы JPL v5 сохраняют
  компактное содержимое с точной полезной нагрузкой (как в компактном v4,
  5 912 367 104 байт содержимого в 15 файлах) и добавляют один 32-байтовый
  дайджест на каждый 4-MiB чанк плюс дополнение: содержимое DE441
  3 130 220 992 Б → **3 130 244 928 Б** (+23 936 Б, 747 чанков). Планетные
  контейнеры только через загрузку необходимо переконвертировать в v5
  (измеренные размеры v4: VSOP2013 52 411 520 Б, VSOP2010 50 777 280 Б,
  TOP2013 6 752 320 Б, TOP2010 5 461 440 Б).

#### Производительность (Y2/Y3; шумный хост, отношения/порядок)

- **Загрузка Y2 (v4→v5, парный release):** DE441 `Container::parse Payload`
  2254,6 → 832,1 мс (**2,71×**; изолированно 1T 2520 мс → 8T 557 мс =
  **4,53×**, 4T 754 мс); `Ephemeris::from_bytes` 2200,4 → 788,6 мс;
  `File::open_path+ephemeris` 2305,3 → 852,0 мс; отложенная
  `verify_payload` 2195,5 → 880,1 мс; `HeaderOnly` 245,7 → 254,4 мс
  (~1,04×, шум). DE440 `Payload` 81,6 → 28,4 мс (2,88×),
  `File::open+ephemeris` 84,2 → 33,0 мс; DE440s `Payload` 24,5 → 11,9 мс
  (2,05×), `open+ephemeris` 24,5 → 10,2 мс (2,39×), отложенная проверка
  25,0 → 11,2 мс; набор данных VSOP2013 42,47 → 26,19 мс (1,62×, 13 чанков),
  TOP2010 4,70 → 3,66 мс (1,28×); VSOP87A/ELP ~1,0× (один чанк, +32–64 Б);
  HeaderOnly/state без регрессий.
- **Конвертер Y2 (`xtask spk convert` с SHA-NI + чанковым хешированием):**
  `de440s` 0,691 → 0,129 с (**5,35×**), `de440` 1,832 → 0,290 с (6,32×),
  `de441` 44,414 → 6,318 с (**7,03×**), MaxRSS ~3,26 ГБ (отображённый ввод),
  детерминированный SHA выхода.
- **Y3 предвалидированные индексы:** профиль одного Jupiter `state_with`:
  `validate_indices_u16_avx2` 6,59% циклов → исчез; `sum_terms` 66,5→73%,
  `batch_avx2` 11,7→14,2%, `elements_at` 12,8→10,5%; инструкции
  −1,27–1,45%. Парные медианы: однодатные планетарные 15/16 положительных,
  медиана **+1,98%**, геом. среднее +2,18% (Mercury `state_with`
  1219,1 → 1178,7 мкс +3,43%, `state_batch1` +3,53%; Jupiter
  1393,3 → 1380,4 мкс +0,93%, `state_batch1` +3,79%; Mars +0,7–2,3%; EMB
  1249,6 → 1184,9 мкс +5,46%, `elements_with` −1,14% шум); System 1-date
  `Sequential` 5,170 → 4,992 мс (+3,56%), `Auto` 5,141 → 4,950 мс (+3,87%);
  батч 4/64/512, VSOP87, ELP, System 64/1000 Δинструкций 0% (шум ±5%);
  хеши выходов база/текущий побитово идентичны. `Dense`
  (`elements_dense`/`dense_sum`) в Y3 оставлен scalar/эталонным (в OPT-C
  получил батч 32 через `sin_cos_batch`, см. раздел OPT-C выше);
  `elements_at`/`fill_trig_planes` в Y3 не изменены; batch4/parallel в Y3 не
  тронуты.
- Документация обновлена под v5/Y2/Y3 и источники ELP/MPP02 и
  INPOP21a/EPM только через загрузку: `docs/container.md`, `docs/data.md`,
  `docs/jpl.md`, `docs/elpmpp02.md`, `docs/numerical-sources.md`,
  `docs/benchmarks.md`, `docs/developers.md`, `docs/architecture.md`,
  `docs/elp2000.md`, `docs/licenses.md`, `NOTICE`, `README.md`,
  `THREAT_MODEL.md`, `SECURITY.md`, `fuzz/README.md`.

### Историческое: универсальный `.octant` v4 и численные эфемериды SPK/JPL (заменено v5)

#### Добавлено

- **Универсальный контейнер v4** (`format_version = 4`, `term_schema = 8`):
  128-байтовый заголовок (флаги/смещения метаданных и индекса,
  `payload_sha256` по `bytes[128..]`, `total_len % 64 == 0`), 128-байтовые
  записи секций с `target: i32`, `center: i32`, `frame_scheme`,
  `frame_id: i32`, `bank_kind`, `series_id: u32`, `flags` (`preferred`,
  канонический алиас `body_id`) и `bank_mode: u16`; `term_size` удалён.
  Секции отсортированы по
  `(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`.
  Опциональный blob метаданных и опциональный графовый индекс `OCTIDX1`
  (64-байтовый заголовок, отсортированные пары `(target, center)`, рёбра,
  поиск по интервалу для пар с множеством банков).
- **Аналитический банк `OCTBANK4`** (`bank_kind = 1`, `bank_version = 4`):
  те же 192-байтовый заголовок, флаги, плоскости, правила
  нулевой плоскости/чередующихся `S`/`C` и раскладка, что в прежней
  schema-6 revision 3; изменились только magic, версия банка и
  схема секций/членов контейнера. Раскладки полезной нагрузки и бинарники
  банков VSOP87/ELP/планетарных теорий не изменились.
- **Численный банк `OCTNUM4`** (`bank_kind = 2`, `bank_version = 4`):
  256-байтовый заголовок (target/center/priority, сетка/масштабы, счётчики,
  смещения дескриптора/временных меток/блочного индекса/aux, `gm`, биты
  флагов 0..8, включая `UNIFORM_GRID`, `STORED_VELOCITY`,
  `DERIVED_VELOCITY`, `LAGRANGE`, `SPLIT_HERMITE`, `VELOCITY_ONLY`,
  `HAS_BLOCK_INDEX`, `NORMALIZED_KM`, `LAGRANGE18`/window18).
  Семь кодировок с типизированной поддержкой парсера/вычислителя:
  1. `ChebUniformFixed` (SPK 2/3, индексация записей O(1), сохранённая или
     производная скорость),
  2. `ChebTable` (SPK 14, 32-байтовые дескрипторы, опциональный блочный
     индекс),
  3. `ChebVelocity` (SPK 20, только скорость, масштабированная/нормализованная),
  4. `Tabular` (SPK 8/9/12/13/18 и раскрытый type 19, 6/12 компонент,
     Lagrange/Lagrange18/Hermite/split Hermite, равномерная сетка или
     временные метки),
  5. `MDA` (SPK 1/21),
  6. `Kepler` (SPK 5, распространение двух тел с косинусным весом),
  7. `Elements` (SPK 15/17, прецессирующая коника/эквинокциальные; требует
     `std` или `libm`).
- Новый крейт **`octant-spk`** (универсальный численный читатель,
  `#![forbid(unsafe_code)]`, `no_std` + `std`/`mmap`/`copy-fallback`/`libm`/
  `simd`/`force-scalar`/`parallel`): `Target(i32)`, `Center(i32)`, `SSB`,
  `Ephemeris::{from_bytes, from_bytes_with_verify, from_store,
  from_store_with_verify, from_verified_bytes}`,
  `state_km/state_km_et/state_au/state_au_et` (+ `_with` Workspace),
  `state_batch/state_et_batch/state_km_batch/state_km_et_batch`,
  `states_many*`, `coverage`, `validity`, `segments`,
  `path/path_et/paths`, `File` с
  `OCTANT_SPK_FILE` → `OCTANT_JPL_FILE` → `OCTANT_DATA_DIR/jpl_de.octant`.
  Разрешение графа вперёд/назад произвольной глубины (BFS, отрицательные
  id, циклы, выбор `preferred`/приоритета/серии, покрытие интервалов), батчи
  проверяют все входы до записи, экстраполяции нет.
- Новые SIMD-примитивы в `octant-series`: `chebyshev_eval_4dates`,
  `chebyshev_eval_4queries`, `chebyshev_eval_4queries_state` (AVX2+FMA,
  запасные SSE4.1/scalar) в `sincos/chebyshev.rs` (нового `unsafe` нет).
- Переписан крейт **`octant-jpl`** как фасад DE над `octant-spk`: `Body`
  (Mercury…Pluto, Earth, Moon, Sun, Emb, `*Barycenter`), `state*` в
  а. е./а. е.-сутки и `*_km*` в км/км-с, `state_helio*`, `state_geo*`,
  `state_batch`, `states_into`, `state_helio_batch`, `state_geo_batch`,
  `states_many*`, `coverage(body)`, `validity`, `segments`, `container`,
  `File` с `OCTANT_JPL_FILE` (`OCTANT_SPK_FILE` также принимается) и
  численным `DataRoot::new_numeric` на 16 ГиБ. Варианты планет используют
  сегменты планет при их наличии и откатываются к барицентрам; ядра DE обычно
  хранят только барицентры для Jupiter…Pluto (разница planet-centre до
  ~1754 км для Pluto). Состояния — геометрические экваториальные ICRF/J2000 в
  TDB.
- Фасад `octant`: фичи `spk` и `jpl` (обе по умолчанию выключены),
  реэкспортируют `octant_spk` как `octant::spk` и `octant_jpl` как
  `octant::jpl`; `parallel` пробрасывается.
- `octant-data`: `DataRoot::new_numeric` /
  `DEFAULT_MAX_FILE_SIZE_NUMERIC = 16 GiB`, переопределение env
  `OCTANT_MAX_FILE_SIZE`, новые варианты `DataError`
  (`UnsupportedNumericEncoding`, `UnsupportedBankKind`, `CorruptIndex`,
  `CorruptSection`, ...), параллельная валидация расширена на численные банки
  для контейнеров ≥ 2 МиБ с ≥ 2 секциями; магия/версия `OCTBANK4` и валидация
  `OCTNUM4`, включая границы дескриптора/временных меток/блочного индекса,
  конечные плоскости, отсортированные/возрастающие последовательности, шаги
  и нулевое дополнение.
- Группа команд `xtask spk` (`jpl` сохранён как псевдоним):
  - `spk convert --raw <spk|dir>... --out <file.octant> [--fixed-frame
    ID:transform:ARCSEC]... [--skip-unsupported-frames]`: потоковый,
    mmap-входы, планирование DAF в первом проходе, приоритет более позднего
    входа, слияние равномерных сегментов (`BTreeMap`, O(n log n)),
    полуоткрытые интервалы, раскрытие type 19, инкрементальный SHA-256,
    атомарное переименование; RAM не зависит от многогигабайтного входа
    (DE441 3 130 220 992 Б компактный контейнер, 16 секций; 3 374 421 632 Б
    в прежней 64-байтово-дополненной раскладке; изначально ~40,3 с на тихом
    хосте, затем конвейер O2 71,1 → 51,3 с и компактный парно
    137,72 → 122,45 с на загруженном хосте). SPK types
    1/2/3/5/8/9/12/13/14/15/17/18/19/20/21; types 4/6/7/10/16/неизвестный →
    `UnsupportedSpkType`.
  - Системы координат: NAIF 1 тождественная, 17 ECLIPJ2000 (`84 381.448″`),
    1 900 017 ECLIPJ2000_DE405 (`84 381.412″`), пользовательские фиксированные
    системы; повороты применяются к коэффициентам/состояниям (type 17
    полюсные RA/Dec для элементов); нетождественный поворот MDA →
    `UnsupportedFrameRotation`; динамические/связанные с телом системы →
    `UnsupportedDynamicFrame` или пропускаются с записью.
  - `spk inspect`, `spk dump`.
- Скрипты: `scripts/fetch-jpl-ephemeris.sh` (проверка Content-Length,
  возобновление `.part`, SHA-256 sidecar'ы и `SHA256SUMS.jpl`, категории
  `--planets`/`--satellites`/`--asteroids`/`--comets`/`--spacecraft`/`--all`/
  `--kernel`); новый `scripts/convert-jpl-ephemeris.sh` (полная загрузка +
  конвертация); `scripts/package-data.sh`/`verify-data.sh`/
  `check-crate-contents.sh` переведены на v4 и знают про `octant-spk`.
- `fuzz`: цель `container_v4` заменила `container_v3`; генератор корпуса
  создаёт 1 065 сидов (~13 МБ) с семью численными кодировками, вариантами
  индекса и синтетическими аналитическими раскладками; `fuzz_like`
  200 мутаций/сид проходят. Артефакт CI — `octant-data-v4`; `unsafe-audit`
  дополнительно закрепляет единственное разрешение `xtask/src/spk/mmap.rs`.

#### Производительность (O1/O2, базовая линия `a8f1cbf`)

Измерено на шумном хосте (loadavg 12–20; release, taskset, 9 чередующихся
раундов); сигнал дают отношения, абсолютные значения ориентировочны. Полные
таблицы в `docs/benchmarks.md`.

- Численные вычисления/SIMD (O1): предвычисленные пути графа (все пары для
  ≤ 64 узлов + прямой откат, `FastPathCache`), zero-copy-представление
  `ChebFast` с равномерным индексом O(1), кэши `Workspace` (план
  Эрмита/коэффициенты Ньютона, табличные/MDA-брекеты, разобранные записи
  MDA), const-generic AVX2+FMA-ядра Кленшоу `K = 1..16` для трёх компонент
  (`chebyshev_eval_3comp_*`, 4 даты/4 запроса, диспетчеризация один раз через
  `ChebKernel`), быстрые пути `states_many`/батчей без BFS/повторной
  валидации, `EquinoctialFast`, таблицы обратных знаменателей и чтение
  плоскостей через `as_slice`; новых `unsafe`/allow нет. `de440s` одно
  состояние 1621/2127 → 191/223 нс (8,5×/9,5×), с `Workspace`
  777/899 → 162/192 нс (4,8×/4,7×); `de440` одиночное 8,5×/4,9×; батчи
  2,7–3,3×; `states_many` 4×1 7,3–9,5×; Tabular `codes_300ast` 8,2–8,5× с
  Workspace; AVX2 против candidate scalar ~4,1× одиночное, 2,0–3,1× батч.
  Точность на 2675 состояниях по всем реальным контейнерам: worst_abs
  9,54e-7 км (`de440s`/`de440`), относительная ≤ 1,75e-13 (Tabular);
  тесты/Horizons проходят; счётчики инструкций аналитики не изменились.
  Компромиссы: холодный одиночный Tabular без `Workspace` ~1,45× (с
  `Workspace` ~8×), `Workspace` +3–4 КБ, больше кода/времени компиляции.
- Загрузка/конвертация (O2): параллельная чанковая валидация численных банков
  (`ChebUniformFixed`/`ChebVelocity`/`MDA`/SoA `Tabular`, ≥ 1 МиБ, > 1
  рабочий поток, только внутри уже параллельного пути контейнера;
  детерминированный `CorruptSection` с наименьшим смещением;
  малые/последовательные/`no_std`/фаззинг-входы сохраняют цикл без выделений
  памяти), `all_finite_slice` оставлен как авто-векторизованное сканирование
  по 8 элементов, однопроходный `File::ephemeris()` (`from_container`,
  `OnceLock` `Ok` (и `Err` только через `verify_payload()`), без двойного
  разбора в режиме `Payload`), SHA-256 входа `xtask spk convert` в
  ограниченных фоновых потоках и 4-MiB staging-конвейер producer/consumer
  для выходного писателя/хешера (побайтово идентичный выход, нового `unsafe`
  нет). `File::open+ephemeris` DE440s 43,5 → 35,1 мс (1,29×), DE440
  232 → 175 мс (1,47×), DE441 `parse Payload` 4245 → 3804 мс (~1,11×);
  `c2013a1` 30,4 → 13,6 мс (2,2×), `sat480` 36,1 → 15,2 мс (2,4×);
  конвертер `de440s` 0,50 → 0,33 с, `de440` 1,66 → 0,82 с, `de441`
  71,1 → 51,3 с (1,39×), RSS ~3,25 ГБ не изменился. Workspace + `xtask`
  94 + `fuzz_like` 100 + `no_std` + тесты rustdoc зелёные; размеры
  закоммиченных данных/архива не изменились.
- Историческое сравнение с прежней раскладкой Чебышёва schema-7 остаётся в
  `docs/benchmarks.md` (одиночный 3,7×, батч 8,8–10,7×) и не является
  текущей базовой линией.

#### X1–X3 (компактные численные записи, однопроходная загрузка аналитики, однодатные SIMD-суммы планетарных теорий)

- **X1 — компактные фиксированные записи `OCTNUM4` с точной полезной
  нагрузкой:** кодировки 1 `ChebUniformFixed`, 3 `ChebVelocity` и 5 `MDA`
  теперь пишут `record_stride == payload` (кратно 8, без 64-байтового
  заполнения на запись), тогда как заголовки/дескрипторы/плоскости/`data_off`/
  `time_tags`/`aux` и `bank_len`/`total_len` остаются выровненными по
  64 байтам. Валидатор требует `record_stride >= payload`, `% 8 == 0`,
  ненулевой и по-прежнему принимает устаревшие шаги с 64-байтовым
  заполнением, когда каждый байт хвоста в `[payload..record_stride)` равен
  нулю. Раскладки `ChebTable`/`Tabular`/`Elements` не изменились (MDA
  `time_tags_off` компактен, но выровнен по 64). Zero-copy/SIMD никогда не
  требовали выравнивания записей по 64 байтам. Все 15 преобразованных ядер
  переконвертированы в `~/.cache/jpl-converted-compact/`: 6 278 667 328 →
  5 912 367 104 Б (−366 300 224 Б, −5,834%), например `de440s`
  33 328 640 → 30 917 760 Б, `de440` 122 155 008 → 113 315 648 Б, `de441`
  3 374 421 632 → 3 130 220 992 Б. Коэффициенты, временные метки и
  `state_km_et` на 7 датах на сегмент побитово идентичны дополненным выходам.
  Парные проверки на шумном хосте: конвертер не медленнее (`de441`
  137,72 → 122,45 с, RSS ~3,26 ГБ; `de440` 4,58–4,83 → 3,93–4,13 с),
  загрузка улучшилась (`de440s` разбор `Payload` min 37,67 → 32,09 мс,
  `File::open+ephemeris` min 39,5 → 34,9 мс; `de441` `parse Payload`
  медиана 4311 → 3086 мс, `File::open+ephemeris` min 4114 → 3013 мс),
  вычисления в пределах шума. Выравнивание записей 16/32 байта отклонено
  (вернуло бы 55–100+ МБ без доказанной необходимости). `verify-data.sh` не
  затронут.
- **X2 — однопроходная загрузка аналитики и проверка архива:** в
  `octant-vsop87`, `octant-elp2000` и `octant-planetary` `File::dataset()` в
  режиме `Verify::Payload` разбирает/валидирует `Container` один раз и строит
  набор данных из того же контейнера (`from_container`), кэшируя `Ok`/`Err` в
  `OnceLock`; повторные вызовы переиспользуют дайджест (структурный повторный
  разбор при `Ok`, кэшированная ошибка при `Err`). `HeaderOnly` выполняет
  один разбор `HeaderOnly`; автономные `verify_payload()` и разбор
  `from_bytes`/`from_store` не изменились. Конкурентные первые вызовы могут
  разбираться параллельно до установки `OnceLock`. Отношения парных медиан
  (release, шумный хост): VSOP2013 `Payload` 0,669 (min 134,598 → 88,993 мс),
  TOP2013 0,700 (17,462 → 11,848 мс), VSOP2010 0,725 (77,999 → 55,560 мс),
  VSOP87A 0,746 (2,492 → 2,086 мс), ELP82B 0,907 (1,805 → 1,600 мс), TOP2010
  0,737; `HeaderOnly` в пределах шума; `dataset()` дважды VSOP2013 0,778
  (159,355 → 130,010 мс). Релизный архив остаётся 2 975 571 Б / SHA-256
  `31be48aa7ba380491eefcef1c376101141c5c0110cbf08a509eaa7871d1bea14`
  (13 файлов; исторический артефакт v4 заменён v5); `zstd -19 -T1` подтверждён
  оптимальным (`-22` без выигрыша, `--ultra -22 --long=27` только −803 Б /
  −0,027% за ~38 с и окно 128 МиБ, переупорядочивание файлов хуже).
  `verify-data.sh`, `cargo xtask check` и `cargo xtask elp82b check` проходят
  побайтово.
- **X3 — SIMD-суммы членов однодатных планетарных теорий:** новые безопасные
  методы `KernelSet` `sum_terms_1date_u16`, `sum_terms_1date_pairs`,
  `sum_terms_1date_sine` (`ZERO_C`) и `sum_terms_1date_cosine` (`ZERO_S`) с
  точной scalar-группировкой четырёх аккумуляторов `i % 4` и свёрткой
  `(a0+a1)+(a2+a3)`, mul+add без FMA; AVX2 (`hadd_pd`+перестановка для пар,
  4 члена/вектор, векторная валидация индексов `max_epu16`), SSE4.1,
  portable/Scalar/Reference/no_std/libm/force-scalar побитово идентичны;
  `_mm256_i32gather_pd` (~2× медленнее на Zen+) и prefetch (~20% медленнее)
  отклонены; индекс вне границ вызывает панику. Подключено к нативным
  slice-путям `octant-planetary/src/series.rs`, `elements_shared`/`elements_at`
  и native-LE `fill_trig_planes`; байтовые запасные пути и
  Dense/4-date/parallel пути не изменены. Профиль одного Jupiter:
  `elements_shared` 74,8% → `sum_terms_1date_avx2_pairs` 66%; инструкции на
  состояние Jupiter 10,476B → 5,469B (−47,8%). Медиана однодатного Mercury
  1254 → 795 мкс (1,58×), Jupiter 1450 → 1004 мкс (1,44×), Mars 1183 → 906 мкс
  (1,31×), EMB 1159 → 934 мкс (1,24×), min 1,04–1,22× (EMB min 0,95 шум);
  Jupiter `elements_with` 1,34×, `state_batch[1]` 1,36×; batch4/64 и длинные
  серии VSOP87/ELP/System в пределах шума (±5% min, без регрессии); хеши
  побитово идентичны для всех тел в VSOP2013/TOP2013/VSOP87A/ELP/System;
  `.ctl` худшее 5,106e-11 и дальний диапазон 4,814e-9 не изменились.
- `docs/benchmarks.md`, `docs/jpl.md`, `docs/container.md`,
  `docs/developers.md`, `docs/architecture.md`, `docs/data.md`, `README.md`,
  `THREAT_MODEL.md`, `SECURITY.md` и `fuzz/README.md` обновлены под X1–X3.

#### Изменено (ломающие изменения)

- **Ломающее изменение:** принимается только контейнер `format_version = 4` с
  `term_schema = 8`. Устаревшие контейнеры v1..v3, старые схемы членов и банки
  `OCTBANK3`/`OCTCHEB1` отклоняются с
  `DataError::UnsupportedVersion { found, supported: 4 }`,
  `UnsupportedTermSchema` или `UnsupportedBankVersion`. Удалены старый
  Chebyshev API schema-7 (`ChebyshevBank`, `ChebyshevRecord`, `ChebyshevIter`,
  `TermView::Chebyshev`, `Section::chebyshev_bank`) и старый читатель
  контейнера v3.
- **Ломающее изменение:** запись секции имеет размер 128 байт с новым ключом;
  `term_size` удалён; `Section` предоставляет `target`, `center`,
  `frame_scheme`, `frame_id`, `series_id: u32`, `flags` и `key()`;
  добавлен `Container::find_key`.
- **Ломающее изменение:** коммит аналитических данных контейнера
  перегенерирован под v4 (полезная нагрузка банков не изменилась; таблица
  секций больше на 16 Б/секцию): VSOP87 всего 5 307 712 Б (A 1 083 712,
  B 897 536, C 1 202 688, D 815 616, E 1 308 160), ELP82B 1 135 552 Б
  (исторические размеры v4; v5 = +64 Б/файл). Релизный архив был
  `dist/octant-data-v4.tar.zst`: **2 975 571 Б**, SHA-256
  `31be48aa7ba380491eefcef1c376101141c5c0110cbf08a509eaa7871d1bea14`
  (13 файлов, v4/OCTBANK4; исторический — заменён и удалён в v5). Архив v3
  удалён.
- Планетные контейнеры v4 только через загрузку: VSOP2013 52 411 520 Б,
  VSOP2010 50 777 280 Б, TOP2013 6 752 320 Б, TOP2010 5 461 440 Б (всего
  115 402 560 Б, +31 104 Б).
- Регрессия аналитики v4 относительно master `6b6d58b` (двойной harness,
  минимум из 9 серий): существующие теории/System/время загрузки в пределах
  шума (0,90–1,06); разбор заголовка VSOP +2–5 % из-за 128-байтовых секций;
  размеры +0,03–0,22 %. Закоммиченные байты контейнеров остаются
  воспроизводимыми.
- Примечание к документации `octant-planetary/tests/reference.rs` обновлено
  до v4; эталонные проверки не изменились: `.ctl` худшее 5,106e-11
  (допуск 5,198e-11), дальний диапазон 4,814e-9 а. е. (допуск 1e-8 а. е.);
  оракул `vsop87.chk` 420/420; ELP Table H 5,241e-6 км.
- Производительность численных/JPL: `de440s` одно состояние в 3,7× быстрее
  прежнего контейнера Чебышёва schema-7; батч 4/64/1024 дат в 8,8–10,7×
  быстрее; AVX2 против scalar ~1,6–1,7× на батчах. Преобразованный DE440s
  компактно занимает 30 917 760 Б (SPK 32 726 016; 33 328 640 Б в начальной
  64-байтово-дополненной раскладке v4; старый schema-7 был ~40,3 МБ). Точность
  против Horizons: Earth J2000 3,73e-14 а. е. (0,0056 м), Mars 2025 0,158 м,
  Moon 2025 2,003 м (различие DE440s/DE441).
- Документация переписана/обновлена под v4: `docs/container.md`,
  `docs/jpl.md`, `docs/data.md`, `docs/architecture.md`, `docs/benchmarks.md`,
  `docs/developers.md`, `docs/planetary.md`, `docs/elp2000.md`,
  `THREAT_MODEL.md`, `SECURITY.md`, `NOTICE`, `docs/licenses.md`, `README.md`.

### Более ранняя разработка (вехи до v4)

- **VSOP87 A–E** (`octant-vsop87`) с положениями, аналитическими скоростями,
  гелиоцентрическими/барицентрическими вариантами, валидностью по телам,
  представлением `extrapolate()`, батч-API, оракулом `vsop87.chk` 420/420 и
  воспроизводимым конвертером.
- **ELP2000-82B** (`octant-elp2000`): 36 официальных файлов, 37 872 члена,
  калибровка Table G/H, верификация Table H/`ELP82B_2`, геоцентрические
  состояния в угл. сек/км и км/сутки, батч- и аудит-представления.
- **VSOP2013/VSOP2010 и TOP2013/TOP2010** (`octant-planetary`, только
  загрузка): линейно-общая таблица аргументов, индексы `u16`,
  чередующиеся/нулевые плоскости, гелиоцентрические состояния J2000, поворот
  ICRF, стратегии `Shared`/`Dense`, блокировка по нескольким датам и
  запланированный официальный эталонный workflow `.ctl`.
- **Общий `octant-series`**: собственные 1-ULP Remez `sin`/`cos`, основное
  AVX2+FMA и запасные SSE4.1/scalar/reference, диспетчеризация во время
  выполнения, `force-scalar`; все теоретические крейты используют
  `forbid(unsafe_code)`.
- **`octant-data`**: mmap/copy-загрузчики, ограничение путей, TOCTOU-снимки,
  SHA-256 полезной нагрузки, параллельная валидация больших контейнеров с
  перекрытием SHA, структурированные `DataError`/`LoadError`,
  детерминированный релизный архив и скрипты проверки.
- **`octant::system`**: смешанные батчи целей планетарных и лунной теорий с
  выводом по датам, нормализацией единиц и режимами `Parallelism`.
- Корневая документация, файлы лицензий, `NOTICE`/происхождение и CI (fmt,
  clippy, тесты, документация, проверки данных, матрица фич, сборки `no_std`,
  содержимое пакета, `unsafe-audit`).
