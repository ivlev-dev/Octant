# Звёздный каталог: `OCTSTR1`, `octant-stars`, `xtask stars` и fetch-only данные

Этот документ описывает звёздный каталог Octant: служебный банк `OCTAUX1`
(`aux_kind = 4`, `aux_schema = 1`) с полезной нагрузкой `OCTSTR1`, парсер и
zero-copy представление в `octant-data`, крейт `octant-stars`, конвертер
`cargo xtask stars` и скрипт загрузки `scripts/fetch-star-catalog.sh`.
Формат контейнера в целом — [`container.md`](container.md); проектная
спецификация — [`design/star-catalog.md`](design/star-catalog.md).

> **Важно:** реальные данные Hipparcos-2 и Gaia **не входят** в git,
> `data/`, `.crate`, fuzz-корпус или релизный архив. Они доступны только
> через локальную загрузку/регистрацию вне репозитория и локальную
> конвертацию. Библиотека и `xtask` не ходят в сеть.

## 1. Что реализовано

- **`octant-data`:** валидация и zero-copy просмотр `OCTAUX1` с
  `aux_kind = 4` (`StarCatalog`), `aux_schema = 1`, `service_id = 5`,
  `section.bank_mode = 4`, payload `OCTSTR1` (128-байтовый заголовок и
  13 SoA-колонок). Типы: `StarCatalogBank`, `StarRecord`, `StarEpoch`,
  `Stars`; доступ через `StarCatalogBank::parse`,
  `AuxBank::star_catalog`, `Section::star_catalog`,
  `Container::star_catalog`. Неизвестные версии/схемы дают типизированные
  `DataError` (`UnsupportedAuxKind`, `UnsupportedAuxSchema`,
  `CorruptAuxBank`, `NonFiniteAuxValue { aux_kind: 4, row, field }`,
  `UnsupportedFeature`, `BadBankFlags` и т. д.).
- **`octant-stars`:** типы `Star`, `CatalogEpoch`, `StarError` и загрузчик
  каталога `StarCatalog`/`StarEntry`/`StarEntries`/`File` (`stars.octant`).
  Ядро безусловно `no_std`, `#![forbid(unsafe_code)]`, без `alloc`/`libm`;
  фичи `default = []`, `std`, `mmap`, `copy-fallback`.
- **`xtask stars`:** `inspect`, `convert`, `check` — независимый от
  библиотечных крейтов writer/verifier `OCTSTR1`/`OCTAUX1`/v6; входы —
  сырой CDS I/311 `hip2.dat` и Gaia CSV/TSV/ECSV-подвыборка; проверка
  провенанса и метаданных; атомарная запись с повторной проверкой.
- **`scripts/fetch-star-catalog.sh`:** fetch-only загрузка закреплённого
  Hipparcos-2 (CfA-зеркало VizieR) и регистрация локального Gaia-экспорта
  или одной ADQL-выборки с `TOP N`; кэш вне репозитория, `SHA256SUMS`/
  `SHA256SUMS.stars`/`manifest.json`.
- **Фасад `octant`:** `octant::stars` доступен при фиче `apparent`
  (и при `events`, которая её подразумевает); `std`/`mmap`/`copy-fallback`
  фасада пробрасываются в `octant-stars?`, поэтому `octant::stars::File`
  доступен, например, с `apparent` + `std,mmap` (в `default` фасада `std`
  и `mmap` уже включены).
- **PCK не затронут:** `OCTAUX1` для PCK (`aux_kind = 3`, `OCTPCK1`)
  работает как раньше ([`pck.md`](pck.md)); EOP/leap (`aux_kind = 1/2`)
  по-прежнему отклоняются `UnsupportedAuxSchema`.

## 2. Формат `OCTAUX1` + `OCTSTR1`

### 2.1. Оболочка `OCTAUX1`

Используется существующий 128-байтовый заголовок `OCTAUX1` без изменения
раскладки:

| Поле | Значение для звёздного каталога |
|---|---|
| `bank_kind` | `4` (вспомогательная таблица) |
| `bank_version` | `1` |
| `aux_kind` | `4` (`StarCatalog`) |
| `aux_schema` | `1` (единственная поддерживаемая схема; иное → `UnsupportedAuxSchema { aux_kind: 4, found }`) |
| `service_id` (`section.series_id`) | `5` |
| `section.bank_mode` | `4` (`== aux_kind`) |
| `flags` | `0` (`AUX_FLAGS_KNOWN = 0`) |
| `required_features` | `0` |
| `aux_index_off`/`aux_index_len` | `0`/`0` (обязательно; иначе `CorruptAuxBank`) |
| `row_count` | `entry_count`, `1..=10 000 000`, `== section.term_count` |
| `bank_len` | `== section.term_len == bank.len()`, кратно 64 |
| `data_off`/`data_len` | у писателя `128`; точная длина payload `OCTSTR1` без внешнего padding |

Секция контейнера v6: `term_schema = 9`, `bank_kind = 4`; все служебные
поля (`body_id`, `target`, `center`, `frame_scheme`, `frame_id`,
`coordinate_system`, `coordinate`, `units`, `time_scale`, `time_unit`,
`kind`, `alpha`, `flags` и аналитическое расширение) нулевые.
`validity_start/end` — диапазон эпох каталога в JD TDB, вычисленный из
`ref_epoch` записей: `jd(day, sec) = 2 451 544.5 + day + sec / 86 400`;
парсер сверяет его с записями в пределах `1e-8` суток. Необязательный TLV
`OCTEXT1` валидируется общим парсером (`UnsupportedExtensionTag` для
неизвестного критического тега, `CorruptExtension` для битого TLV).

### 2.2. Заголовок `OCTSTR1` (128 байт, little-endian)

| Смещение | Размер | Поле | Значение / инвариант |
|---:|---:|---|---|
| 0 | 8 | `magic` | `b"OCTSTR1\0"` |
| 8 | 2 | `payload_version` | `1` |
| 10 | 2 | `header_len` | `128` |
| 12 | 4 | `flags` | `0` |
| 16 | 2 | `representation` | `1` (ICRS astrometry SoA schema 1) |
| 18 | 2 | `frame` | `1` (ICRS/BCRS axes) |
| 20 | 2 | `time_scale` | `1` (TDB) |
| 22 | 2 | `epoch_encoding` | `1` (split JD TDB: `i32 day` + `f64 sec`) |
| 24 | 4 | `entry_count` | `1..=10 000 000` (`MAX_STAR_ENTRIES`) |
| 28 | 4 | `reserved0` | `0` |
| 32 | 8 | `astrometry_off` | `128` |
| 40 | 8 | `astrometry_len` | точная длина SoA-блока, кратна 64 |
| 48 | 8 | `name_pool_off` | `0` без имён, иначе `128 + astrometry_len` |
| 56 | 8 | `name_pool_len` | `0` без имён, иначе `1..=64 МиБ` и `<= u32::MAX` |
| 64 | 4 | `epoch_min_day` | `i32`, `-2 483 283..=2 921 939` |
| 68 | 4 | `epoch_max_day` | `i32`, тот же диапазон |
| 72 | 8 | `epoch_min_sec` | `f64`, `[0, 86 400)` |
| 80 | 8 | `epoch_max_sec` | `f64`, `[0, 86 400)` |
| 88 | 40 | `reserved` | нули |

Любое иное значение закрытых полей (`payload_version`, `flags`,
`representation`, `frame`, `time_scale`, `epoch_encoding`) —
`CorruptAuxBank`. Эпохи хранятся как split-пара `(day, sec)`, где `day = 0`
соответствует 2000-01-01 00:00 (JD 2 451 544.5), а `sec ∈ [0, 86 400)`:
так сохраняется точность `Epoch<Tdb>` без ULP одного `f64` JD (~40 мкс).
`epoch_min/max` обязаны совпадать с фактическими минимумом/максимумом
записей.

### 2.3. SoA-колонки и флаги

Колонки идут в фиксированном порядке, каждая непрерывна, начало каждой
выровнено на 8 байт от начала payload, промежутки и хвост до кратности 64
нулевые:

| # | Колонка | Тип | Размер, Б | Единицы / инвариант |
|---:|---|---|---:|---|
| 0 | `source_id` | `u64` | 8 | HIP или Gaia `source_id`; `> 0`, строго возрастает (бинарный поиск) |
| 1 | `ra_rad` | `f64` | 8 | ICRS, радианы, `[0, 2π)` |
| 2 | `dec_rad` | `f64` | 8 | ICRS, радианы, `[-π/2, π/2]` |
| 3 | `pm_ra_cosdec_rad_per_year` | `f64` | 8 | `μ_α* = cosδ·dα/dt`, рад/юлианский год; `|pm| <= 1e-3` |
| 4 | `pm_dec_rad_per_year` | `f64` | 8 | `μ_δ`, рад/юлианский год; `|pm| <= 1e-3` |
| 5 | `parallax_arcsec` | `f64` | 8 | угл. сек; `|px| <= 1e4`; отрицательный/нулевой допустим |
| 6 | `radial_velocity_km_per_s` | `f64` | 8 | км/с, `+` удаление; `|rv| <= 1e5`; при `HAS_RV = 0` ровно `0.0` |
| 7 | `ref_epoch_day_tdb` | `i32` | 4 | день эпохи (`-2 483 283..=2 921 939`) |
| 8 | `ref_epoch_sec_tdb` | `f64` | 8 | `[0, 86 400)` |
| 9 | `flags` | `u8` | 1 | только известные биты; `catalog_kind = 3` запрещён |
| 10 | `name_off` | `u32` | 4 | смещение от начала пула; `0` при `HAS_NAME = 0` |
| 11 | `name_len` | `u16` | 2 | длина в байтах; `0` или `1..=256` |
| 12 | `reserved_u16` | `u16` | 2 | `0` |

`astrometry_len = align64(end) - 128`, где `end` — конец последней
колонки; `align8(x) = (x + 7) & !7`, `align64(x) = (x + 63) & !63`.
Лимиты: `MAX_STAR_ENTRIES = 10_000_000`,
`MAX_STAR_NAME_LEN = 256`, `MAX_STAR_NAME_POOL_BYTES = 64 МиБ`,
`MAX_ABS_PM_RAD_PER_YEAR = 1e-3`, `MAX_ABS_PARALLAX_ARCSEC = 1e4`,
`MAX_ABS_RV_KM_PER_S = 1e5`.

Флаги записи (`u8`):

| Бит(ы) | Маска | Смысл |
|---:|---:|---|
| 0 | `0x01` `STAR_FLAG_HAS_RV` | радиальная скорость измерена; иначе поле обязано быть `0.0` (`-0.0` принимается как ноль) |
| 1 | `0x02` `STAR_FLAG_HAS_NAME` | имя лежит в пуле (`name_len > 0`) |
| 2–3 | `0x0C` `STAR_CATALOG_MASK` | `0` other, `1` (`1 << 2`) Hipparcos, `2` (`2 << 2`) Gaia, `3` запрещено |

Имена опциональны. Если имён нет, `name_pool_off = name_pool_len = 0`.
Если есть хотя бы одно имя, пул лежит сразу после SoA-блока, имена упакованы
подряд в порядке возрастания `source_id` без пропусков и перекрытий; каждое
имя — непустой UTF-8 длины `1..=256` байт без управляющих символов.
Имя Hipparcos-записи по умолчанию — `HIP <HIP>` (`HIP 32349`, `HIP 91262`);
для Gaia имя не создаётся. `--no-hipparcos-names` отключает пул целиком.

### 2.4. Ошибки и валидация

`Container::parse` валидирует `OCTAUX1` нетерпеливо (как `OCTCAT1` и
`OCTPCK1`). Основные ошибки:

- неизвестный `aux_kind` → `UnsupportedAuxKind { found }`;
- известный `aux_kind`, но неподдержанная схема (включая `aux_kind = 4`,
  `aux_schema != 1`) → `UnsupportedAuxSchema { aux_kind, found }`;
- структурные нарушения: magic/версии, флаги, смещения, padding,
  `aux_index != 0`, сортировка/дубликат `source_id`, диапазоны полей, флаги
  записей, имена/UTF-8, несовпадение `epoch_min/max` и `validity` →
  `CorruptAuxBank`;
- `NaN`/`±Inf` в `f64`-полях payload → `NonFiniteAuxValue { aux_kind: 4,
  row, field }`, коды `field`: `0` RA, `1` Dec, `2` `pm_ra`, `3` `pm_dec`,
  `4` parallax, `5` RV, `6` `ref_epoch_sec`, `7/8` `epoch_min/max_sec`
  заголовка (у PCK `aux_kind = 3` своя таблица кодов `0..=7`);
- неизвестный бит `OCTAUX1.flags` → `BadBankFlags`; неизвестный бит
  `required_features` → `UnsupportedFeature`.

Публичный парсер `#![deny(unsafe_code)]`, без `alloc` и без паник: все
смещения/размеры считаются checked-арифметикой, чтения — через `get(..)` и
`from_le_bytes`, размеры из файла не используются для `Vec::with_capacity`.

## 3. `octant-data`: API

```rust
use octant_data::{Container, StarCatalogBank, StarRecord, Verify};

let container = Container::parse(bytes, Verify::Payload)?;
let bank: StarCatalogBank<'_> = container.star_catalog()?;
let record: Option<StarRecord<'_>> = bank.find_by_source_id(32_349);
```

- `StarCatalogBank::parse(data)` — разбор и валидация payload `OCTSTR1`
  (длина `data` должна быть точной, без внешнего padding).
- `AuxBank::star_catalog()`, `Section::star_catalog()`,
  `Container::star_catalog()` — получение валидированного представления из
  `OCTAUX1`/секции/контейнера.
- `StarCatalogBank`: `len`/`entry_count`/`is_empty`, `get(index) ->
  Option<StarRecord>`, `iter() -> Stars`, `source_id(index)`,
  `find_index(id)`, `find_by_source_id(id)`, `epoch_bounds() ->
  (StarEpoch, StarEpoch)`, `raw_bytes()`, `name_pool()`.
- `StarRecord`: `index`, `source_id`, `ra_rad`, `dec_rad`,
  `pm_ra_cosdec_rad_per_year`, `pm_dec_rad_per_year`, `parallax_arcsec`,
  `radial_velocity_km_per_s`, `ref_epoch: StarEpoch`, `flags`, `name: &str`,
  а также `has_rv()`, `has_name()`, `catalog_kind()`.
- `StarEpoch { day: i32, sec: f64 }` с `jd_tdb()`.
- `Stars` — `ExactSizeIterator + FusedIterator` по записям.

Поиск — обычный бинарный поиск по непрерывной отсортированной колонке
`source_id` (O(log N), без отдельного индекса). Угловой индекс
(HEALPix/RA-дерево) в схеме 1 отсутствует (`aux_index = 0/0`); при
необходимости он займёт `aux_schema = 2`.

## 4. `octant-stars`: API, `File` и фичи

### 4.1. Типы

- `Star` — валидированная запись ICRS: RA/Dec (рад), `μ_α*`/`μ_δ`
  (рад/юлианский год), параллакс (угл. сек), лучевая скорость (км/с),
  `reference_epoch() -> Epoch<Tdb>` и `reference_julian_year()`. Конструкторы
  `Star::new(...)`, `Star::from_julian_year_tdb(...)`; RA нормализуется в
  `[0, 2π)`; конечность, `|dec| <= π/2`, пределы PM/px/rv.
- `CatalogEpoch` — `J1991_25`, `J2000`, `J2016`, `from_julian_year`,
  `julian_year`, `to_epoch_tdb`, `from_epoch_tdb`; функция
  `epoch_from_julian_year`.
- `StarError` — `InvalidField`, `NonFinite`, `OutOfRange`,
  `Container(DataError)` (реализует `From<DataError>`).
- `StarCatalog<'a>` — zero-copy представление всего контейнера v6:
  - `from_bytes(bytes)` / `from_bytes_with_verify(bytes, verify)`
    (по умолчанию `Verify::Payload`);
  - `from_store(store)` / `from_store_with_verify(store, verify)`;
  - `from_file(&file)` (при `std` + `mmap`/`copy-fallback`);
  - `bytes()`, `bank()`, `raw_bank()`, `len()`, `is_empty()`,
    `entry(index) -> Option<StarEntry>`, `get(index) -> Option<Star>`,
    `iter() -> StarEntries`, `find_by_id(source_id) -> Option<StarEntry>`,
    `resolve_id(source_id) -> Option<Star>`,
    `epoch_bounds() -> Option<(Epoch<Tdb>, Epoch<Tdb>)>`.
- `StarEntry<'a>` — `index()`, `source_id()`, `star()`, `flags()`,
  `name() -> &str` (`""` без имени), `has_rv()`, `has_name()`,
  `catalog_kind() -> u8` (`0` other, `1` Hipparcos, `2` Gaia).
- `StarEntries<'a>` — `ExactSizeIterator + FusedIterator`.
- `File` (`std` + хотя бы одна из `mmap`/`copy-fallback`):
  - константы `FILE_NAME = "stars.octant"`, `FILE_ENV = "OCTANT_STARS_FILE"`,
    `STAR_CATALOG_FILE_ENV = "OCTANT_STAR_CATALOG_FILE"` и
    `File::ENV`/`ALIAS_ENV`/`NAME`;
  - `open(&root)`/`open_with_verify(&root, verify)`,
    `open_path(&root, path)`/`open_path_with_verify(...)`;
    под `copy-fallback` — `open_copy`/`open_path_copy` и `*_with_verify`;
  - `open_from_env()`/`open_from_env_with_verify(verify)`:
    `OCTANT_STARS_FILE`, затем алиас `OCTANT_STAR_CATALOG_FILE`, затем
    `OCTANT_DATA_DIR/stars.octant`. Явный путь обязан лежать внутри
    `OCTANT_DATA_DIR`; без `OCTANT_DATA_DIR` — `DataDirRequiredForExplicitPath`.
    Лимит размера — как у численных загрузчиков (`DataRoot::new_numeric`,
    16 ГиБ по умолчанию), если `OCTANT_MAX_FILE_SIZE` не задан;
  - `bytes()`, `root()`, `verify_mode()`, `payload_verified()`,
    `verify_payload()` (кэширует результат в `OnceLock`),
    `catalog() -> Result<StarCatalog<'_>, DataError>` (при `Verify::Payload`
    проверяет SHA-256 один раз и кэширует; при `HeaderOnly` — только
    структура, с отложенным `verify_payload()`).

`stars.octant` входит в `ALLOWED_FILE_NAMES` (`octant-data/src/path.rs`),
поэтому открывается через `DataRoot::open("stars.octant")` наравне с
другими контейнерами; явный путь внутри `OCTANT_DATA_DIR` позволяет
использовать `hipparcos2.octant`, `gaia-subset.octant` и т. п.

### 4.2. Фичи

| Фича | По умолчанию | Действие |
|---|---|---|
| `default` | `[]` | ядро `no_std`, без `alloc`/`libm`; `StarCatalog::from_bytes`/`from_store`, `Star`, `CatalogEpoch` |
| `std` | нет | `octant-data/std`; типы `DataRoot`/`LoadError` без файлового загрузчика |
| `mmap` | нет | `std` + read-only mmap через `octant-data`; свойств `File` с mmap |
| `copy-fallback` | нет | `std` + копирующий загрузчик; `File` без mmap |

Фасад `octant` пробрасывает `std`/`mmap`/`copy-fallback` в `octant-stars?`
(фича `apparent`, а также `events`, которая подразумевает `apparent`).
`octant-apparent` зависит от `octant-stars` с `default-features = false`,
поэтому астрометрический слой остаётся `no_std`.

### 4.3. Пример

```rust
use octant_stars::StarCatalog;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Cargo: octant-stars = { path = "...", features = ["std", "mmap"] }
    let bytes = std::fs::read("/path/to/stars.octant")?;
    let catalog = StarCatalog::from_bytes(&bytes)?;
    println!("entries = {}", catalog.len());
    let sirius = catalog.find_by_id(32_349).ok_or("HIP 32349 отсутствует")?;
    let star = sirius.star();
    println!(
        "{}: ra={:.10} dec={:.10} plx={:.5}\" has_rv={} epoch={}",
        sirius.name(),
        star.ra_rad(),
        star.dec_rad(),
        star.parallax_arcsec(),
        sirius.has_rv(),
        sirius.star().reference_julian_year(),
    );
    Ok(())
}
```

Чтение через окружение (фичи `std,mmap`, `OCTANT_DATA_DIR` указывает на
каталог с `stars.octant`; альтернативно `OCTANT_STARS_FILE` — путь внутри
того же корня):

```rust
use octant_stars::File;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = File::open_from_env()?;
    let catalog = file.catalog()?;
    assert!(file.payload_verified());
    if let Some(entry) = catalog.find_by_id(32_349) {
        println!("{}", entry.name());
    }
    Ok(())
}
```

## 5. `cargo xtask stars`

`xtask` — отдельный workspace; команда запускается как
`cargo xtask stars ...` (алиас из `.cargo/config.toml`).

```text
cargo xtask stars inspect --in FILE [--id SOURCE_ID] [--json]
cargo xtask stars convert [--hipparcos FILE] [--gaia FILE]
    [--provenance FILE] --out FILE [--gaia-epoch YEAR] [--strict]
    [--no-hipparcos-names] [--gaia-delimiter auto|csv|tsv|ecsv]
cargo xtask stars check --in FILE
```

- **`inspect --in FILE [--id ID] [--json]`** — проверяет v6-контейнер
  (`StarCatalog`/`Verify::Payload`-эквивалент) и печатает размеры файла/
  банка/payload/метаданных, SHA-256 файла, число записей, диапазон
  `source_id`, распределение по каталогам, `rv`/`named`, эпохи, смещения
  колонок, метаданные/провенанс и (с `--id`) запись с конвертированными
  величинами. `--json` даёт машиночитаемый вывод.
- **`convert`** — объединяет Hipparcos и/или Gaia в один v6-контейнер с
  `OCTAUX1`/`OCTSTR1`; нужен хотя бы один из `--hipparcos`/`--gaia` и
  `--out`. Записи сортируются строго по `source_id`; дубликат (в том числе
  между каталогами) — ошибка. `--provenance FILE` — опциональный JSON
  (`manifest.json` скрипта); если задан, проверяются SHA-256 входов
  (`sources.<key>.sha256`, `upstream_sha256`, для одного источника —
  `sha256`) и `fetched_at`; иначе `fetched_at` берётся из
  `SOURCE_DATE_EPOCH`. Метаданные контейнера (≤ 1 МиБ) содержат формат,
  источник/лицензию, SHA-256 входов, счётчики и провенанс. Запись
  атомарна: уникальный временный файл `<out>.tmp<pid>-<n>`, `fsync`,
  повторное чтение и независимая проверка контейнера + SHA-256, затем
  `rename` и синхронизация каталога.
- **`check --in FILE`** — автоопределяет формат: v6-контейнер
  (`OCTANT\0\0`), сырой payload `OCTSTR1\0` или сырой банк `OCTAUX1\0`
  (звёздный `aux_kind = 4`, `aux_schema = 1`) и печатает сводку/SHA-256;
  ошибки — типизированные.

Защита вывода: `guard_output_path` отказывается писать `--out` внутри
git-репозитория (включая рабочее дерево Octant), а также в каталоги
`data/`, `dist/`, `.crate`. Входы читаются как недоверенные регулярные
файлы (симлинки/каталоги отклоняются) с лимитами: Hipparcos 64 МиБ,
Gaia 4 ГиБ, строка 64 КиБ, до 4096 колонок CSV, поле до 1024 Б,
провенанс/метаданные до 1 МиБ, записей до 10 000 000. Сеть `xtask` не
использует.

### 5.1. Hipparcos-2 (CDS I/311, van Leeuwen 2007)

Вход — **только сырой `hip2.dat`** (276 Б/строка, 117 955 строк, `RArad`/
`DErad` в радианах). VizieR ASU/TSV/CSV-выгрузка отдаёт `RArad`/`DErad` в
градусах и не принимается без явной конвертации. `Plx` — mas → угл. сек
(`/1000`); `pmRA` — уже `μ_α* = cosδ·dα/dt` (mas/год), поэтому `cos δ`
повторно не применяется; перевод в рад/год: `mas * π / 648_000_000`
(`MAS_TO_RAD = π / 648 000 000`; для десятичных литералов допустимо
расхождение 1–2 ulp с независимо записанным литералом — это не ошибка).
Радиальной скорости в `hip2.dat` нет: у всех записей Hipparcos
`HAS_RV = 0`, `rv = 0.0`. Эпоха — J1991.25: split TDB
`day = -3196`, `sec = 48 600.0`, JD TDB `2 448 349.0625`. Имя по
умолчанию — `HIP <HIP>`; `--no-hipparcos-names` отключает пул.

Проверенные локально файлы (2026-12-22, CfA-зеркало VizieR; не входят в
репозиторий):

| Файл | Размер, Б | SHA-256 |
|---|---:|---|
| `ReadMe` | 10 375 | `6c017925d658447d40983da3b459ba16bf9789c8f7573e263952c75692622499` |
| `hip2.dat.gz` | 8 977 907 | `8e624f843d4254a9b7c2e8dda8e3158dbe825bf98f6bf3dbbae7f0d0b73d6858` |
| `hip2.dat` (gunzip) | 32 673 535 | `c45d6325bd59dd691764af173a9702e543804a2b6c1d9fea59210e8332e50a4a` |

Канонический CDS URL `https://cdsarc.cds.unistra.fr/ftp/I/311/` в
проверочной сессии отдавал HTTP 404; скрипт закрепляет зеркало
`https://vizier.cfa.harvard.edu/ftp/cats/I/311/{ReadMe,hip2.dat.gz}`.

Пример эталонных записей после конвертации:

| HIP | Имя | `ra_rad` | `dec_rad` | `parallax_arcsec` | `pm_ra_cosdec` (рад/год) | `pm_dec` (рад/год) |
|---:|---|---:|---:|---:|---:|---:|
| 32349 | `HIP 32349` (Сириус) | `1.7678185359` | `-0.2916993748` | `0.37921` | `-2.6471311802261773e-6` | `-5.929610689546401e-6` |
| 91262 | `HIP 91262` (Вега) | `4.8735545728` | `0.6768909262` | `0.13023` | `9.741846108215017e-7` | `1.387682199439825e-6` |

Реальный локальный контейнер Hipparcos-2 (`xtask stars convert
--hipparcos hip2.dat` в `/tmp/opencode/stars-out`, **не релизный
артефакт**): 117 955 записей, банк 10 151 680 Б, файл 10 152 896 Б
(payload 10 151 499 Б, metadata 770 Б, `astrometry_len = 9 082 560`,
`name_pool_len = 1 068 811`), SHA-256 файла
`5adec2455f4c8154e31a23ab33f53e0b3196d58f6806fb1ce5c334a1d66ddc59`.
Размеры/хеши локальных контейнеров зависят от метаданных/провенанса и не
являются стабильным контрактом.

### 5.2. Gaia (CSV/TSV/ECSV-подвыборка)

Gaia принимается как локальный экспорт с заголовком (`csv`, `tsv`, `ecsv`;
`--gaia-delimiter auto|csv|tsv|ecsv`). Обязательные колонки:
`source_id, ra, dec, parallax, pmra, pmdec`; опционально
`radial_velocity` (км/с; пусто/`NULL`/`NaN` → `HAS_RV = 0`, `0.0`) и
`ref_epoch` (юлианский год). Единицы: `ra`/`dec` — **градусы**
(`ra_rad = (ra mod 360)·π/180`, `dec_rad = dec·π/180`), `parallax` — mas
(`parallax_arcsec = parallax / 1000`), `pmra` — `μ_α*` в mas/год (как и в
Hipparcos, `cos δ` уже учтён), `pmdec` — `μ_δ` в mas/год; перевод PM в
рад/год — `mas * π / 648_000_000`.

Эпоха берётся из колонки `ref_epoch`, если она есть, иначе обязателен
`--gaia-epoch YEAR`; если заданы оба и значения расходятся — ошибка.
Значения DR3 (`2016.0`) и ожидаемого DR4 (`2017.5`) **не зашиты** в код:
`2016.0` → split TDB `day = 5844`, `sec = 43 200.0`; `2017.5` →
`day = 6392`, `sec = 32 400.0` (последнее — по условиям релиза DR4, на
реальной выгрузке DR4 не проверялось). Конвертация TCB→TDB не делается:
эпоха хранится как номинальная TDB-пара.

Неполные астрометрические строки (пустые/`NULL`/`NaN` `parallax`, `pmra`
или `pmdec`, например 3-параметрические решения с
`astrometric_params_solved = 3`) по умолчанию **пропускаются и считаются**
(`skipped_incomplete` в отчёте и метаданных); `--strict` превращает первую
такую строку в ошибку `MissingAstrometry`. Отсутствие обязательной колонки,
дубликат колонки, неверный заголовок, не-UTF-8/HTML/VOTable и значения вне
домена — типизированные ошибки. `phot_g_mean_mag`, `ruwe` и прочие
фотометрические колонки не хранятся и не фильтруются.

Проверенная строка Gaia DR3 для Сириуса (реальная выборка TAP с `TOP` по
малому кругу; `radial_velocity` пуст):

```csv
source_id,ra,dec,parallax,pmra,pmdec,radial_velocity,ref_epoch,phot_g_mean_mag,ruwe,astrometric_params_solved
2947050466531873024,101.28662552099249,-16.720932526023173,374.48958852876103,-461.570505530133,-914.5196209016666,,2016.0,8.524133,2.4190555,31
```

После конвертации: `ra_rad = 1.7677851035758358`,
`dec_rad = -0.2918353265829168`, `parallax_arcsec = 0.37448958852876103`,
`pm_ra_cosdec = -2.237756958776532e-6` рад/год,
`pm_dec = -4.433716238562344e-6` рад/год, `HAS_RV = 0`,
`ref_epoch = (5844, 43 200.0)`.

Локальный пример объединения Hipparcos + Gaia (файл
`/tmp/opencode/stars/gaia_sirius.csv` содержит одну валидную строку и две
неполные): 117 956 записей, `skipped_incomplete = 2`, банк 10 151 744 Б,
файл 10 155 264 Б (payload 10 151 563 Б, metadata 3 079 Б), SHA-256 файла
`ee804afd2579624fff28fed130622f60c8a9002516a01b5169b72a54bb800ed8`
(тоже локальный артефакт, не релиз). Gaia-записи имеют отдельное
пространство `source_id` (64-битные); кросс-матчинг с Hipparcos по
имени/координатам не выполняется, записи объединяются и сортируются по
`source_id`.

**Полный Gaia не поддерживается:** конвертер ограничен 10 000 000 записей
(`MAX_STAR_ENTRIES`), а скрипт — локальным файлом ≤ 256 МиБ или одной
TAP-выборкой с `TOP N` (по умолчанию до 200 000, жёсткий потолок
10 000 000). Полная таблица `gaia_source` (~1,8 млрд источников, сотни ГБ)
не скачивается и не конвертируется.

### 5.3. Проверка результата

```bash
# Проверить локальный контейнер, сырой payload или сырой OCTAUX1-банк:
cargo xtask stars check --in "$HOME/.cache/octant-stars/hip2.octant"
cargo xtask stars inspect --in "$HOME/.cache/octant-stars/hip2.octant" --id 32349 --json
```

## 6. Fetch-only скрипт `scripts/fetch-star-catalog.sh`

```text
scripts/fetch-star-catalog.sh [--dest DIR] --accept-license \
    [--hipparcos] [--gaia-file FILE | --gaia-query FILE | --all] \
    [--force] [--dry-run]
scripts/fetch-star-catalog.sh --dry-run [--dest DIR] [--hipparcos] \
    [--gaia-file FILE | --gaia-query FILE] [--all]
scripts/fetch-star-catalog.sh --help
```

- `--dest DIR` — кэш; по умолчанию `$OCTANT_STARS_CACHE`, иначе
  `$HOME/.cache/octant-stars` (или `/tmp/octant-stars` без `HOME`).
  Запись запрещена в git-репозиторий/дерево Octant, в компоненты `data/`,
  `dist/`, `.crate`, `.git` и по симлинкам (включая родительские каталоги и
  временные `.part`-файлы). `--force`/`--overwrite` игнорирует валидный
  кэш, `--dry-run` печатает план и лицензионные уведомления без сети и
  записи.
- **Hipparcos (`--hipparcos`)** — только закреплённые URL/размер/SHA-256:
  `https://vizier.cfa.harvard.edu/ftp/cats/I/311/ReadMe` (10 375 Б) и
  `hip2.dat.gz` (8 977 907 Б), затем ограниченный gunzip до
  `hip2.dat` (32 673 535 Б) с проверкой SHA-256; лимит распаковки
  `OCTANT_STARS_MAX_HIP_DECOMP_BYTES` (по умолчанию 64 МиБ, не меньше
  закреплённого размера). `curl` — только HTTPS с проверкой сертификата
  (`--proto '=https'`, `--proto-redir '=https'`, без `-k`), время/повторы
  ограничены (`OCTANT_FETCH_MAX_TIME`, `OCTANT_STARS_ATTEMPTS`,
  `OCTANT_STARS_BACKOFF`).
- **Gaia (`--gaia-file FILE`)** — регистрирует/копирует локальный
  CSV/TSV/ECSV (регулярный файл, не симлинк, ≤ `OCTANT_GAIA_MAX_BYTES` по
  умолчанию 256 МиБ) атомарно, проверяя заголовок и SHA-256.
- **Gaia TAP (`--gaia-query FILE`)** — валидирует ADQL-файл (≤ 64 КиБ,
  UTF-8, один `SELECT`, ровно один `TOP N`, `1 <= N <= min(max_rows,
  10 000 000)`, без встроенных `;`) и выполняет **один** HTTPS GET к
  `https://gea.esac.esa.int/tap-server/tap/sync` (`REQUEST=doQuery`,
  `LANG=ADQL`, `FORMAT=csv`); пагинации нет. Проверяет, что ответ — не
  HTML/XML/VOTable, а CSV с обязательными колонками, и сохраняет
  `gaia/gaia-subset.csv` (или исходное расширение для `--gaia-file`).
- `--gaia`/`--all` требуют `--gaia-file` или `--gaia-query`;
  `--gaia-file` и `--gaia-query` взаимоисключающие. Любой реальный запуск
  (включая регистрацию локального Gaia-файла) требует `--accept-license`;
  `--dry-run` — нет.
- Кэш: `DEST/hipparcos2/{hip2.dat,hip2.dat.gz,ReadMe}`,
  `DEST/gaia/gaia-subset.<ext>`, `DEST/SHA256SUMS`,
  `DEST/SHA256SUMS.stars`, `DEST/manifest.json` (schema 1,
  `format = "octant-v6/stars-fetch"`, совместим с `xtask stars convert
  --provenance`). Все записи атомарны: `.part`/временный файл → `fsync` →
  `rename`; манифест хранит источник, URL/режим, лицензию/атрибуцию,
  `fetched_at` (фиксируется `SOURCE_DATE_EPOCH`), размеры и SHA-256.

Пример:

```bash
# Hipparcos-2 в локальный кэш (вне репозитория):
scripts/fetch-star-catalog.sh --dest "$HOME/.cache/octant-stars" \
    --hipparcos --accept-license
# Зарегистрировать локальную Gaia-подвыборку:
scripts/fetch-star-catalog.sh --dest "$HOME/.cache/octant-stars" \
    --gaia-file /tmp/opencode/stars/gaia_sirius.csv --accept-license
# Сконвертировать (xtask откажется писать в git/data/dist/.crate):
cargo xtask stars convert \
    --hipparcos "$HOME/.cache/octant-stars/hipparcos2/hip2.dat" \
    --gaia "$HOME/.cache/octant-stars/gaia/gaia-subset.csv" \
    --provenance "$HOME/.cache/octant-stars/manifest.json" \
    --out "$HOME/.cache/octant-stars/stars.octant"
cargo xtask stars check --in "$HOME/.cache/octant-stars/stars.octant"
```

## 7. Лицензии и fetch-only

- **Hipparcos-2** (van Leeuwen 2007, A&A 474, 653; CDS I/311): в `ReadMe`
  нет явного текста открытой лицензии; статус неясен. Только fetch-only с
  атрибуцией; не коммитить, не вендорить, не включать в `.crate`, `data/`,
  fuzz-корпус или релизный архив.
- **Gaia** (ESA/Gaia/DPAC): **CC BY-NC 3.0 IGO**; некоммерческое
  использование — ответственность пользователя; сохраняйте атрибуцию
  ESA/Gaia/DPAC, URL, запрос и лицензию в манифесте/метаданных. Только
  fetch-only; библиотека не перелицензирует данные и не ходит в сеть.
- `octant-stars`, `xtask stars`, скрипт и изменения `octant-data`
  распространяются как `MIT OR Apache-2.0`; это не перелицензирует данные
  и производные контейнеры. `octant-stars` не содержит ERFA-кода/таблиц и
  `LICENSE-ERFA` не требует. Подробности — [`licenses.md`](licenses.md),
  [`../NOTICE`](../NOTICE).

## 8. Тесты и переменные окружения

- `octant-data/tests/stars.rs` — контракт `OCTSTR1`/`OCTAUX1` schema 1:
  синтетические валидные банки, мутации, TLV, ошибки/коды полей, лимиты,
  сортировка/дубликаты, NaN/Inf, отсутствие паник.
- `octant-stars/tests/` — `catalog.rs` (парсинг, итерация, бинарный поиск,
  флаги, эпохи, проверка SHA-256, ошибки), `file.rs` (`File` mmap/copy,
  `HeaderOnly`/отложенная проверка, env, allowlist/ошибки),
  `property.rs` (усечения/случайные байты/мутации без паник),
  `reference.rs` (env-gated реальный контейнер).
- `xtask/src/stars/tests.rs` — `hip2.dat`-парсер (синтетика + env-gated
  реальный файл), Gaia CSV/TSV/ECSV/ECSV-заголовок, `--strict`,
  слияние/дубликаты/порядок, провенанс/метаданные, `check` для контейнера/
  сырого `OCTSTR1`/сырого `OCTAUX1`, guard путей вывода, атомарная
  запись/повторная проверка.
- Env-gated (при отсутствии переменной тест пропускается):
  - `OCTANT_STARS_OCTANT` — путь к локальному сконвертированному
    контейнеру для `octant-stars/tests/reference.rs` (ожидает HIP 32349/
    91262, 117 955 записей для Hipparcos-only контейнера);
  - `OCTANT_HIPPARCOS_DAT` (и алиас `OCTANT_HIPPARCOS_FILE`) — путь к
    реальному `hip2.dat` для `xtask`-теста (117 955 записей, SHA-256
    `c45d6325…`); реальный `hip2.dat.gz` при необходимости распакуйте вне
    репозитория;
  - `OCTANT_GAIA_CSV` — путь к реальному Gaia CSV (строка Сириуса, пропуск
    неполных, `--strict` → `MissingAstrometry`).
- Команды:

```bash
cargo test -p octant-data -p octant-stars --all-features --locked
cargo test -p octant-stars --no-default-features --locked
cargo test --manifest-path xtask/Cargo.toml stars
scripts/fetch-star-catalog.sh --dry-run --hipparcos
```

## 9. Ограничения MVP

- **Лицензии:** Hipparcos-2 — неясный статус; Gaia — CC BY-NC 3.0 IGO
  (некоммерческое использование, атрибуция). Данные никогда не входят в
  git/`data/`/`.crate`/fuzz/архив; это ответственность пользователя.
- **Полный Gaia не поддерживается:** только подвыборки/локальные
  CSV/TSV/ECSV до 10 000 000 записей и одна TAP-выборка с `TOP N` без
  пагинации. Полная `gaia_source` не скачивается.
- **Только закрытая схема 1:** поля `representation/frame/time_scale/
  epoch_encoding = 1`; фотометрия (`Hpmag`, `phot_g_mean_mag`, `ruwe`,
  ошибки, `astrometric_params_solved` и т. п.) не хранится. Расширение
  возможно только через `aux_schema = 2`.
- **Эпоха:** `ref_epoch` хранится как номинальная split TDB-пара; для DR4
  (`2017.5`) — по условиям релиза, на реальной выгрузке не проверялось;
  перевод TCB→TDB не выполняется (ошибка пренебрежимо мала для собственных
  движений, но зафиксирована).
- **Угловой индекс отсутствует:** поиск только по `source_id` (бинарный
  поиск) и по индексу; `aux_index = 0/0` в схеме 1. HEALPix/RA-дерево —
  вне MVP.
- **Нет кросс-матчинга:** Hipparcos и Gaia — раздельные `source_id`,
  дубликаты запрещены; объединение только сортировкой.
- **Реальные данные не проверяются в CI:** тесты синтетические; реальные
  файлы — env-gated и запускаются локально. Абсолютные размеры/хеши
  локальных `.octant` зависят от метаданных и не являются контрактом.
- **EOP/leap:** `OCTAUX1` `aux_kind = 1/2` не реализован (отклоняется
  `UnsupportedAuxSchema`); PCK (`aux_kind = 3`) не затронут.

## 10. См. также

- [`container.md`](container.md) — формат контейнера v6 и `OCTAUX1`.
- [`observer.md`](observer.md) — `octant-stars`/`octant-apparent`/
  `octant-observer`, видимые места и наблюдатель.
- [`licenses.md`](licenses.md) и [`../NOTICE`](../NOTICE) — лицензии и
  fetch-only правила.
- [`events.md`](events.md) — астрономические события поверх видимых мест.
- [`design/star-catalog.md`](design/star-catalog.md) — проектная
  спецификация звёздного каталога.
