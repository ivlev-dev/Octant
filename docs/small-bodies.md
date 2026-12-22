# Малые тела: Horizons SPK и каталог `OCTCAT1` (только загрузка)

Статус: MVP малых тел ветки `feat-astronomy`. В универсальный `.octant` v6
добавлены:

- корректная поддержка SPK type 21 (Extended Modified Divided Differences,
  MDA) в существующей численной кодировке `OCTNUM5` encoding 5;
- `OCTCAT1` (`bank_kind = 3`) — банк каталога малых тел в отдельном
  fetch-only контейнере `small-bodies.octant` и новый крейт
  `octant-catalog` с фичей фасада `small-bodies` (по умолчанию выключена);
- скрипт `scripts/fetch-horizons-spk.sh` для загрузки SPK малых тел из JPL
  Horizons и `scripts/fetch-small-body-catalog.sh` для MPCORB/SBDB;
- команды `cargo xtask spk convert --source-manifest` и
  `cargo xtask catalog build|verify|inspect`.

Все данные малых тел **fetch-only**: они не коммитятся, не входят в `.crate`
и не попадают в релизный архив `dist/octant-data-v6.tar.zst`. Формат
контейнера и базовые банки описаны в [`container.md`](container.md),
происхождение и лицензии — в [`licenses.md`](licenses.md), `NOTICE` и
[`../THREAT_MODEL.md`](../THREAT_MODEL.md).

## 1. SPK type 21 и MDA

SPK type 21 — то же MDA (модифицированные разделённые разности), что и type 1,
но с переменным `MAXDIM` и `DLSIZE`:

```text
DLSIZE = 4 * MAXDIM + 11
MAXDIM ∈ 15..=25   ⇒ DLSIZE ∈ {71, 75, ..., 111}
```

Сегмент DAF/SPK type 21 в порядке слов данных:

- `N` difference lines по `DLSIZE` `f64` каждая (`TL`, `G[1..=MAXDIM]`,
  `refpos/refvel` трёх компонент, шесть таблиц `DT`, `KQMAX1`, `KQ[3]`);
- `N` конечных эпох;
- каталог из `floor(N / 100)` значений (каждая 100-я эпоха);
- последние два слова трейлера — `MAXDIM` и `N`.

Конвертер `cargo xtask spk convert` и валидатор `octant-data`:

- читают `MAXDIM` и `N` из трейлера (а не считают первое слово `DLSIZE`,
  как ошибочно делал прежний разбор type 21), проверяют
  `MAXDIM ∈ 15..=25`, `DLSIZE = 4*MAXDIM + 11`, `N > 0` и точное число слов
  `N*DLSIZE + N + floor(N/100) + 2 == words`;
- проверяют конечность всех слов difference lines/эпох/каталога, строго
  возрастающие эпохи в пределах сводки сегмента, совпадение каталога с
  эпохами, `G[j] != 0`, целые `KQMAX1 ∈ 2..=MAXDIM+1`, `KQ[c] ∈ 1..=MAXDIM`;
- пишут MDA в `OCTNUM5` (`bank_version = 5`), encoding 5 (`Mda`), с
  `degree_or_window = DLSIZE`, компактным шагом записи
  `record_stride = DLSIZE * 8` (без дублирования `MAXDIM`, он выводится как
  `(DLSIZE - 11) / 4`) и таблицей конечных эпох; устаревшие 64-байтово
  дополненные записи с нулевым хвостом по-прежнему принимаются;
- в рантайме `octant-data`/`octant-spk` перепроверяют
  `MdaLayout`/`mda_record`, те же поля `G`, `KQMAX1`, `KQ`, `TL`, эпохи и
  вычисляют состояние по `SPKE01/SPKE21` без аллокаций: бинарный поиск
  bracket по эпохам, кэш разобранной записи в `Workspace`, буферы
  `MAXDIM ≤ 25` на стеке. Нового SIMD для MDA нет: короткие циклы
  `MAXDIM ≤ 25` не окупают AVX2-обвязку; оптимизации — кэш bracket/record и
  бинарный поиск.

Синтетические тесты проверяют `MAXDIM = 15/25`, roundtrip записи, сравнение с
независимой эталонной реализацией, батчи/`Workspace` и отклонение мутаций:
`crates/octant-spk/tests/type21.rs`, `crates/octant-data/tests/numeric.rs`,
`xtask/src/spk/tests.rs`. Опциональный интеграционный тест Chiron:
`OCTANT_CHIRON_SPK` (по умолчанию ignored).

## 2. Загрузка Horizons SPK

`scripts/fetch-horizons-spk.sh` скачивает SPK малых тел из JPL Horizons API
(`https://ssd.jpl.nasa.gov/api/horizons.api`, `EPHEM_TYPE='SPK'`,
`CENTER='500@10'` по умолчанию, `frame=1`, `format=json`) в кэш **вне**
репозитория (внутри репозитория скрипт писать отказывается):

```bash
scripts/fetch-horizons-spk.sh --command 2060 \
    --start 2026-01-01 --stop 2026-03-01 --dest /tmp/octant-horizons

scripts/fetch-horizons-spk.sh --des 20002060 --name chiron \
    --start 1900-01-01 --stop 2100-01-01

scripts/fetch-horizons-spk.sh --command 95P --start-jd 2461041.5 \
    --stop-jd 2461100.5 --dest ~/.cache/octant-horizons
```

Формы команд: `2060` (номер ≤ 6 цифр → `COMMAND='2060;'`), `95P` (обозначение
кометы → `COMMAND='95P;'`), `20002060` (7+ цифр → `COMMAND='DES=20002060;'`),
явная форма `DES=20002060;`.

Параметры и гарантии:

- длинные интервалы режутся на последовательные запросы не более
  **200 лет** (`--chunk-years`, по умолчанию 100; `--max-span-years` ≤ 200),
  соседние чанки перекрываются на `--overlap-days` (по умолчанию 1 день);
- только HTTPS с проверкой TLS, последовательные запросы, пауза
  `OCTANT_HORIZONS_PAUSE` (2 с), `retry/backoff` на 429/5xx/сетевых ошибках с
  учётом `Retry-After`, ограничение размера ответа и декодированного SPK,
  собственный `User-Agent` (`octant/<version> (fetch-horizons-spk; ...)`,
  `OCTANT_FETCH_CONTACT` добавляет контакт);
- строгий разбор JSON/base64, проверка DAF/SPK (target/center/frame/type,
  покрытие, один target на чанк), SHA-256 каждого `.bsp` и атомарная запись
  `.part` → rename;
- кэш: `DEST/<target-hint>[-<name>]/chunk-0001.bsp`, `chunk-0001.json`,
  `chunk-0001.bsp.sha256`, `manifest.json`; по умолчанию
  `$OCTANT_HORIZONS_CACHE`, иначе `~/.cache/octant-horizons`, иначе
  `/tmp/octant-horizons`;
- `manifest.json` (schema 1) фиксирует `source = "JPL Horizons"`, команду и
  параметры запроса, `spk_file_id`, `target`, `center`, `frame_id`,
  `spk_type`, `coverage`, `solution`, `orbit_id`, `model_pars`, лицензию/Fair
  Use, `provenance` (включая `fetched_at`, `user_agent`, `tls_verified`,
  `api_signature`) и список `chunks` с размерами, SHA-256 и URL/запросами;
  `SOURCE_DATE_EPOCH` фиксирует `fetched_at` для воспроизводимости;
- проверка на реальном Horizons (Chiron, `--des 20002060`): получен
  `chunk-0001.bsp` размером **71 680 Б**, `target = 20002060`,
  `center = 10`, `frame = 1`, `type = 21`, `solution = "JPL#171"`,
  `model_pars` содержит `small_body_perturbers = "SB441-N16"`.
  Это справочная проверка разбора/манифеста, а не точность положений:
  сравнительных эталонных чисел для Chiron в документации нет.

Ограничения Fair Use: скрипт делает строго последовательные короткие
запросы, уважает условия использования JPL Horizons и не перераспределяет
ядра; `--allow-other-spk-types` допустим только для явного обхода ожидания
type 21; `--dry-run` печатает план без сети.

### Конвертация Chiron в `.octant`

`cargo xtask spk convert` принимает `--source-manifest manifest.json`:
проверенный JSON (≤ 1 MiB, глубина ≤ 32, без дублирующихся ключей и
нефинитных чисел) переносится в метаданные контейнера. Канонические поля
происхождения (`source`, `source_url`, `upstream_sha256` — включая массив
SHA-256 чанков, `solution`, `model_pars`, `license`, `fetched_at`, `target`,
`center`) попадают на верхний уровень `metadata`, а полный набор полей
(включая `coverage`, `chunk_count` и `manifest_sha256`) сохраняется во
вложенном `provenance`. При несовпадении заявленных в манифесте
`target`/`center`/`frame`/`spk_type` с реальными сегментами конвертер
возвращает типизированную ошибку.

```bash
cargo xtask spk convert \
    --raw "$DEST/20002060-chiron"/chunk-*.bsp \
    --source-manifest "$DEST/20002060-chiron/manifest.json" \
    --out "$DEST/20002060-chiron/chiron.octant"

export OCTANT_DATA_DIR="$DEST/20002060-chiron"
export OCTANT_SPK_FILE="$DEST/20002060-chiron/chiron.octant"
cargo xtask spk dump "$DEST/20002060-chiron/chiron.octant"
```

Выход — контейнер v6 с `OCTNUM5` encoding 5 (MDA), `target = 20002060`,
`center = 10`, каноническая система ICRF/J2000, км/км-с, секунды TDB после
J2000. Несколько чанков остаются отдельными банками/секциями; конвертер
выбирает приоритет по более позднему входу при перекрытии эпох. Световое
время, аберрация и экстраполяция не применяются.

## 3. Каталог малых тел `OCTCAT1`

Каталог — отдельный fetch-only контейнер `small-bodies.octant` с одной
служебной секцией (`bank_kind = 3`, `series_id = 1`, `bank_mode = 1`,
`term_schema = 9`, `term_count` = число записей) и банком `OCTCAT1`
(`bank_version = 1`, `schema = 1`, 256-байтовый заголовок). Библиотека не
ходит в сеть; контейнер собирается локально командой `xtask`.

### Сборка: MPCORB и/или SBDB

```bash
# Полный цикл: скачать в кэш, собрать manifest.json и small-bodies.octant
scripts/fetch-small-body-catalog.sh --sbdb --accept-license
# (по умолчанию --sbdb-object 2060 — Chiron; можно повторять --sbdb-object)

# MPCORB и SBDB вместе, затем только сборка без сети:
scripts/fetch-small-body-catalog.sh --all --accept-license --no-build
cargo xtask catalog build \
    --mpcorb "$HOME/.cache/octant-small-bodies/mpcorb/MPCORB.DAT" \
    --sbdb "$HOME/.cache/octant-small-bodies/sbdb.json" \
    --provenance "$HOME/.cache/octant-small-bodies/manifest.json" \
    --out "$HOME/.cache/octant-small-bodies/small-bodies.octant"
```

Параметры скрипта: `--mpcorb`, `--sbdb`, `--all`, `--sbdb-object OBJECT`
(повторяемый; по умолчанию `2060`), `--sbdb-objects LIST`, `--sbdb-file FILE`
(локальный экспорт без сети), `--dest DIR` (по умолчанию
`$OCTANT_SMALL_BODY_CATALOG_CACHE` или `~/.cache/octant-small-bodies`),
`--force`, `--accept-license`, `--no-build`, `--dry-run`.

- Сетевые запросы требуют `--accept-license` (условия MPC и JPL SSD);
  скрипт пишет только в кэш вне репозитория, проверяет TLS, ограничивает
  размер сжатого/распакованного MPCORB и ответов SBDB, повторяет запросы с
  backoff/`Retry-After`; `OCTANT_CATALOG_ATTEMPTS`,
  `OCTANT_CATALOG_BACKOFF`, `OCTANT_CATALOG_PAUSE`,
  `OCTANT_CATALOG_MAX_MPCORB_GZ_BYTES`,
  `OCTANT_CATALOG_MAX_MPCORB_BYTES`, `OCTANT_CATALOG_MAX_SBDB_BYTES`,
  `OCTANT_FETCH_MAX_TIME`, `OCTANT_FETCH_CONTACT`, `SOURCE_DATE_EPOCH`.
- Кэш: `DEST/mpcorb/MPCORB.DAT(.gz)`, `DEST/sbdb/<NNN>-<object>.json`,
  `DEST/sbdb.json` (массив ответов SBDB), `DEST/provenance/*.json`,
  `DEST/manifest.json`. Данные MPC/SBDB и контейнер не коммитятся, не
  вендорятся и не входят в архив.

`cargo xtask catalog build --mpcorb FILE --sbdb FILE --provenance FILE --out
FILE` (нужен хотя бы `--mpcorb` или `--sbdb`; `--provenance` необязателен)
детерминированно строит контейнер, пишет атомарно `.part` → rename и
печатает счётчики/размеры/SHA-256. Правила адаптеров:

- **MPCORB** (`MPCORB.DAT`, фиксированные колонки): берутся только
  **нумерованные** объекты; ненумерованные/предварительные считаются и
  пропускаются. Первичный NAIF id — `20 000 000 + number`, устаревший
  семизначный — `2 000 000 + number`; MPC-номер — `number`. Элементы
  `MPCORB`: эпоха в упакованном 5-символьном формате (`K2669` и т. п.)
  переводится в JD TT, углы/суточное движение — из градусов в радианы,
  `a` в а. е. Ось/эпоха элементов — гелиоцентрическая эклиптика J2000,
  элементы через `Elements` (`epoch_jd_tt`, `semi_major_axis_au`,
  `eccentricity`, `inclination_rad`, `ascending_node_rad`,
  `arg_periapsis_rad`, `mean_anomaly_rad`, `mean_motion_rad_day`), код
  условия (`0..=9` или `255`), имя из читаемого обозначения
  (`(<number>) <name>`) при наличии.
- **SBDB** (`--sbdb`, JSON или CSV): принимаются реальные ответы
  `sbdb.api` (`{"object": {...}, "orbit": {...}}`), их массивы/обёртки
  (`responses`, `data`, `objects`), `sbdb_query.api` (`{"fields", "data"}`),
  плоские JSON-объекты с полями `spkid`/`pdes`/`des`/`full_name`/`name`/
  `orbit_class`/`epoch`/`e`/`a`/`i`/`om`/`w`/`ma`/`n`/`condition_code`/
  `aliases`/`alt_des`/`legacy_id` и CSV с заголовком. Элементы берутся из
  `orbit.elements` (или плоских полей), углы — из градусов в радианы,
  `n` — из град/сутки в рад/сутки.
- **Алиасы и ключи** берутся только из полей источника (`aliases`, `alias`,
  `alt-des`, `alt_des`, `des_alt`, `alternate_designations`, `alt_names`,
  компоненты `full_name`/`short_name` в скобках и т. п.); ничего не
  придумывается. Реальный ответ SBDB для Chiron обычно даёт имя
  `2060 Chiron`, обозначение `2060` и `1977 UB`, но **не** даёт автоматически
  `95P` или `95P/Chiron`: эти алиасы появятся только если их явно передать
  в поле `aliases` источника (в синтетических тестах они заданы явно).
- Записи объединяются по первичному `spk_id`, выходные записи
  отсортированы по возрастанию `spk_id`, ключи и id-индексы — строго по
  своим ключам, поэтому результат детерминирован независимо от порядка
  входа.
- Ограничения: полный `MPCORB.DAT` (~сотни МБ, порядка 10^6 записей) в
  этом раунде **не прогонялся** на реальном файле — проверены синтетические
  MPCORB/SBDB-наборы и выборочный SBDB; адаптер MPCORB рассчитан на
  нумерованные объекты и не создаёт записи для предварительных обозначений
  без номера (такие тела можно добавить через SBDB с явным `spkid`).

### Проверка и инспекция

```bash
cargo xtask catalog verify --in small-bodies.octant
cargo xtask catalog inspect --in small-bodies.octant
cargo xtask catalog inspect --in small-bodies.octant --resolve Chiron --resolve 95P/Chiron
```

`verify` перечитывает v6-контейнер независимо от библиотеки (заголовок,
чанковую таблицу/корень, секцию/`OCTCAT1`, выравнивание/нули, конечность,
отсортированность индексов, метаданные ≤ 1 MiB) и печатает размеры/счётчики.
`inspect` печатает число записей/ключей/id, наличие элементов, диапазон эпох,
размеры, SHA-256 и результаты `--resolve` (по умолчанию — примеры Chiron:
имя/обозначение/алиасы из каталога).

### Формат `OCTCAT1`

Заголовок 256 байт (little-endian): `magic = "OCTCAT1\0"`, `bank_version =
1` (8), `header_len = 256` (10), `bank_kind = 3` (12), `schema = 1` (14),
`flags` (16; бит 0 `HAS_ELEMENTS`), `entry_count` (20 u32), `key_count` (24
u32), `id_count` (28 u32), `bank_len` (32 u64), `entry_off` (40), `entry_len`
(48), `key_index_off` (56), `key_index_len` (64), `id_index_off` (72),
`id_index_len` (80), `string_off` (88), `string_len` (96), `elements_frame_scheme
= 1` (104, NAIF), `elements_time_scale = 2` (105, TT), reserved u16 = 0 (106),
`elements_frame_id = 17` (108, ECLIPJ2000), reserved u32 = 0 (112), reserved
u32 = 0 (116), `ext_off` (120 u64), `ext_len` (128 u64), `required_features`
(136 u64; ненулевой → `UnsupportedFeature`), нули 144..256.

Блоки выровнены (entry 64 байта, индексы/строки 8 байт), не пересекаются,
разрывы и хвост — нулевые:

- **SoA записей**: сначала `20 * N` байт колонок `spk_id: i32`, `legacy_id:
  i32`, `orbit_class: u8` (`0` неизвестен, `1` астероид, `2` комета, `3`
  TNO, `4` кентавр, `5` прочее), `condition_code: u8` (`0..=9` или `255`),
  `flags: u8` (бит 0 — элементы валидны, бит 1 — есть имя), `reserved: u8`,
  `name_off: u32`, `name_len: u16`, `reserved: u16`; с выравниванием до 8
  байт; при `HAS_ELEMENTS` далее восемь колонок `f64[N]`: `epoch_jd_tt`,
  `semi_major_axis_au`, `eccentricity`, `inclination_rad`,
  `ascending_node_rad`, `arg_periapsis_rad`, `mean_anomaly_rad`,
  `mean_motion_rad_day` (все конечны, `eccentricity >= 0`, допускаются
  гиперболические орбиты с отрицательной `a`).
- **key index**: `key_count` × 16 Б (`key_off u32`, `key_len u16`, `key_kind
  u8` (`0` имя, `1` обозначение, `2` packed MPC, `3` алиас), `priority u8`,
  `body_index u32`, `reserved u32`), строго отсортирован по `(нормализованный
  ключ, body_index, key_kind)`.
- **id index**: `id_count` × 16 Б (`id: i32`, `body_index: u32`, `id_kind: u8`
  (`0` первичный SPK, `1` устаревший SPK, `2` MPC, `3` прочее), `priority
  u8`, `reserved: u16`), строго отсортирован по `(id, body_index, id_kind)`.
- **string pool**: валидный UTF-8 без управляющих символов `< 0x20` и
  `0x7f`; имена отображаются и ключи нормализуются (ASCII/lowercase, обрезка
  ведущих/хвостовых пробелов, схлопывание внутренних серий пробелов;
  не-ASCII сохраняются дословно). Длина строки ≤ 4096 Б, записей ≤
  10 000 000, записей индекса ≤ 50 000 000.
- Необязательное расширение `OCTEXT1` (TLV) — как у остальных банков v6;
  неизвестный критический тег отклоняется `UnsupportedExtensionTag`.

### API `octant-catalog` и фасад `small-bodies`

`octant-catalog` (v0.1) не использует `alloc`, `unsafe`, сети и скрытого I/O;
единственная зависимость — `octant-data`. Фичи: `std` (по умолчанию),
`mmap` (по умолчанию), `copy-fallback` (выкл.); без default-фич крейт
`no_std`.

```rust
use octant_catalog::{BodyName, Catalog, File, Lookup, TargetId};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // std: OCTANT_CATALOG_FILE / OCTANT_SMALL_BODIES_FILE (явный путь внутри
    // OCTANT_DATA_DIR) или BUNDLED OCTANT_DATA_DIR/small-bodies.octant.
    let file = File::open_from_env()?;
    let catalog: Catalog<'_> = file.catalog()?; // проверяет payload SHA-256 один раз на файл

    let chiron = catalog.resolve(Lookup::Name(BodyName("Chiron")))?;
    println!("{}: spk_id={}", chiron.name, chiron.spk_id);
    let by_id = catalog.resolve(Lookup::Id(TargetId::Naif(20_002_060)))?;
    let by_mpc = catalog.resolve(Lookup::Id(TargetId::Mpc(2_060)))?;
    let by_legacy = catalog.resolve(Lookup::Id(TargetId::Legacy(2_002_060)))?;
    let by_packed = catalog.resolve(Lookup::Packed("J77U00B"))?;
    assert_eq!(by_id.spk_id, by_mpc.spk_id);
    assert_eq!(by_packed.spk_id, by_legacy.spk_id);
    if let Some(elements) = chiron.elements {
        println!("a = {} au, e = {}", elements.semi_major_axis_au, elements.eccentricity);
    }
    Ok(())
}
```

Основные элементы:

| элемент | значение |
|---|---|
| `Catalog::from_bytes`, `from_bytes_with_verify`, `from_store`, `from_store_with_verify`, `from_file` | разбор/валидация контейнера и единственной секции `OCTCAT1`; по умолчанию `Verify::Payload` |
| `Catalog::get(index)`, `len()`, `is_empty()`, `bank()`, `raw_bank()`, `bytes()` | запись по индексу SoA и доступ к `octant_data::CatalogBank` |
| `Catalog::resolve(Lookup)`, `resolve_id(TargetId)`, `resolve_name(BodyName)`, `resolve_packed(&str)` | типизированный поиск |
| `TargetId::{Naif, Legacy, Mpc}`, `BodyName(&str)`, `Lookup::{Id, Name, Packed}` | запросы; `Naif` ищет по любому `id_kind`, `Legacy`/`Mpc` — только по своему |
| `SmallBody { index, spk_id, legacy_id, name, packed_designation, orbit_class, condition_code, elements }` | декодированная запись; строки заимствованы из контейнера |
| `Elements` (`epoch_jd_tt`, `semi_major_axis_au`, `eccentricity`, `inclination_rad`, `ascending_node_rad`, `arg_periapsis_rad`, `mean_anomaly_rad`, `mean_motion_rad_day`) | элементы в ECLIPJ2000, эпоха JD TT |
| `ResolveError::{NotFound, Ambiguous { candidates }, AmbiguousName { candidates }}` | нет совпадения или несколько разных тел с равным максимальным приоритетом; большее `priority` выигрывает |
| `File::{open, open_path, open_copy, open_path_copy, open_from_env}` + `*_with_verify`, `verify_mode`, `payload_verified`, `verify_payload`, `catalog`, `bytes`, `root` | `std`-загрузчик; константы `FILE_NAME = "small-bodies.octant"`, `FILE_ENV = "OCTANT_CATALOG_FILE"`, `SMALL_BODIES_FILE_ENV = "OCTANT_SMALL_BODIES_FILE"` |

Особенности и ограничения:

- Поиск по имени/алиасу нормализует запрос так же, как ключи при сборке;
  `Lookup::Packed` ищет только ключи вида `PackedMpc`.
- `SmallBody::packed_designation` при `get`/`resolve` линейно просматривает
  записи key-индекса этого тела (O(K) на вызов; в текущем MVP это известное
  ограничение, отдельного индекса по `body_index` нет).
- `File::open_from_env()` проверяет `OCTANT_CATALOG_FILE`, затем
  `OCTANT_SMALL_BODIES_FILE`, затем открывает
  `OCTANT_DATA_DIR/small-bodies.octant` (имя входит в
  `octant_data::path::ALLOWED_FILE_NAMES`). Явный путь требует
  `OCTANT_DATA_DIR` и не может выходить за его канонический корень; симлинки
  отклоняются. Предел размера по умолчанию — 16 ГиБ (`DataRoot::new_numeric`).
- Предел размера каталожного файла по умолчанию — 16 ГиБ
  (`DataRoot::new_numeric`), переопределяется `OCTANT_MAX_FILE_SIZE`.
- Каталог не содержит эфемерид и не вычисляет орбитальную динамику: это
  идентификация/алиасы/элементы. Для положений используйте SPK (Horizons,
  JPL DE/EPM/INPOP) или будущие слои.

## 4. Лицензии и распространение

- **MPCORB** — Minor Planet Center (<https://minorplanetcenter.net/>);
  выгрузка и использование регулируются условиями MPC (copyright/атрибуция
  источника). Данные не входят в Octant; при использовании указывайте
  источник.
- **SBDB** — JPL Solar System Dynamics (<https://ssd.jpl.nasa.gov/>);
  условия использования NASA/JPL/Caltech и JPL SSD Fair Use; атрибуция NASA/
  JPL.
- **Horizons** — JPL Horizons (<https://ssd.jpl.nasa.gov/horizons/>);
  запросы ограничены Fair Use (скрипт: последовательные запросы, ≤ 200 лет
  на запрос), ядра не перераспространяются.
- Скрипты и `octant-catalog` распространяются под `MIT OR Apache-2.0`; это не
  перелицензирует MPC/SBDB/Horizons-данные и производные контейнеры. Ничего
  из скачанного не коммитьте, не вендорьте и не включайте в релизный архив.
- Для EPM/INPOP/ELP-MPP02/VSOP-TOP остаются их собственные условия; см.
  [`licenses.md`](licenses.md), [`numerical-sources.md`](numerical-sources.md)
  и `NOTICE`.
