# Проект v6: универсальный контейнер, SPK type 21, каталог малых тел и Horizons

Статус: **архитектурный проект, не реализация**. Документ описывает один
согласованный слой формата и этапность работ; код, данные, архивы и тесты в
рамках подготовки этого документа не менялись.

Обозначения:

- **v6-only** — библиотека и `xtask` понимают только `format_version = 6`;
  v1..v5 отклоняются типизированной ошибкой, двойного читателя нет.
- **fetch-only** — данные скачиваются локально, не коммитятся, не попадают в
  `.crate` и не упаковываются в `dist/octant-data-v6.tar.zst`.
- **MVP малых тел** — Horizons SPK по требованию + каталог/резолвер
  (MPCORB/SBDB); Chiron (`20002060`, комета 95P/Chiron) — эталонный пример.
  Полной аналитической теории малых тел нет и в этом проекте не появляется.

## 0. Итоговые решения

| Вопрос | Решение | Почему |
|---|---|---|
| Версия контейнера | `format_version = 6`, `term_schema = 9`; v5 отклоняется `UnsupportedVersion { found: 5, supported: 6 }` | Одна универсальная схема; исключаем случайный разбор v5-файлов новым кодом и смешение раскладок в одном архиве |
| Заголовок/секции | 128-байтовый заголовок, 128-байтовые записи секций; `CHUNK_SIZE = 4 MiB` и таблица дайджестов сохраняются | Минимальная дельта к проверенному v5, размеры существующих 6 контейнеров не меняются |
| Домен целостности | `b"OCTANT-V6-CHUNKED-SHA256"` | Корни v5 и v6 не взаимозаменяемы; одна и та же полезная нагрузка даёт разные корни |
| Банки аналитики/численные | `OCTBANK5` (`bank_version = 5`), `OCTNUM5` (`bank_version = 5`); раскладка полезной нагрузки повторяет `OCTBANK4`/`OCTNUM4` | Новые magic/версии делают v6 самопроверяемым; переписывать математику банков не нужно |
| SPK type 21 | **Не вводить encoding 8**. Использовать существующий `NumericEncoding::Mda = 5` для типов 1 и 21; исправить разбор трейлера type 21 (`MAXDIM`, а не `DLSIZE`) | Type 21 — то же MDA с переменным `DLSIZE = 4*MAXDIM + 11`; отдельная кодировка создала бы дублирование вычислителя и риск расхождения |
| Новые виды банков | `bank_kind = 3` — каталог (`OCTCAT1`, v1); `bank_kind = 4` — таблица/вспомогательный банк (`OCTAUX1`, v1), пока только зарезервированная оболочка | Каталог нужен в фазе C; EOP/leap/PCK/звёздные каталоги не реализуем сейчас, но их ID и оболочка не потребуют v7 |
| Расширяемость банков | `required_features: u64`, `ext_off/ext_len` и TLV-блок `OCTEXT1` в зарезервированных полях заголовков банков; `required_features: u32` в заголовке контейнера | Новые необязательные сведения (происхождение, source SPK type) и будущие критические расширения не ломают v6; неизвестные обязательные биты/теги отклоняются типизированно |
| Новые перечисления координат/времени | Сейчас **не добавляются**. Для `bank_kind = 3/4` служебные поля секции равны нулю, а семантика (кадр элементов, шкала времени) хранится в заголовке банка | Не раздуваем `CoordinateSystem`/`FrameScheme`/`TimeScale`/`TimeUnit`; существующие ID `1..=3`/`1..=5` остаются стабильными |
| Происхождение | Существующий JSON-blob метаданных + канонический набор полей `source/upstream_sha256/solution/model_pars/license/coverage/fetched_at`; TLV — для машиночитаемых опциональных расширений, не для обязательного provenance | `octant-data` не обязан парсить JSON; скрипты и тесты проверяют метаданные по контракту |
| Старые v5-файлы | Перегенерировать конвертерами; v5-ридер в библиотеке не оставляем. Опционально — один потоковый `xtask`-инструмент `rewrap-v6` для локальных кэшей | В библиотеке нет двойного пути; для многогигабайтных локальных SPK нет необходимости заново скачивать исходники |
| Каталог | Отдельный fetch-only контейнер `small-bodies.octant` с `bank_kind = 3`; новый крейт `octant-catalog` (API/резолвер) + парсер/валидатор `OCTCAT1` в `octant-data` | Каталог обновляется независимо от эфемерид; библиотека не ходит в сеть; no_std/zero-copy |
| Малые тела Horizons | Новый скрипт `scripts/fetch-horizons-spk.sh` (не смешивать с планетарными ядрами), нарезка ≤ 200 лет на запрос, кэш/retry/User-Agent, манифест; конвертация — `xtask spk convert` | Fair Use, воспроизводимость и явное происхождение; существующий `fetch-jpl-ephemeris.sh` остаётся для DE/NAIF-ядер |
| `sb441-n16` / `sb441-n373s` | Fetch-only, не в архиве/крейте; опциональная группа в `fetch-jpl-ephemeris.sh` и конвертация в фазе D | Это пертурбаторы/справочные ядра, а не обязательный MVP малых тел; нужны только будущей модели движения |
| Где живёт SIMD | Только в существующем allowlist (`octant-series/src/sincos/x86.rs` и разрешённые файлы `octant-data`); новые крейты — `forbid(unsafe_code)` | Сохраняем аудит `unsafe` из 3 файлов + 1 `xtask/src/spk/mmap.rs` |

### 0.1. Что реализуется сейчас, а что только резервируется

| Компонент | v6, фаза A | Фаза B | Фаза C | Фаза D | Фаза E |
|---|---|---|---|---|---|
| Заголовок/секции/целостность v6 | да | — | — | — | — |
| `OCTBANK5` / `OCTNUM5`, кодировки 1..7 | да | уточнения MDA | — | — | — |
| `OCTCAT1` (парсер/валидатор/резолвер) | ID и отказ `UnsupportedBankKind` | — | да | — | — |
| `OCTAUX1` (оболочка и реестр `aux_kind`) | зарезервировать ID/структуру; можно отдавать `UnsupportedBankKind` | — | — | — | да, по одному `aux_kind` |
| SPK type 21 + Chiron/Horizons | исправить конвертер и тесты | да | — | — | — |
| Каталог MPCORB/SBDB | — | — | да | — | — |
| `sb441-*` | — | — | — | да | — |
| EOP/leap/PCK/звёздные каталоги | — | — | — | — | да |

---

## 1. Формат v6

### 1.1. Заголовок контейнера (128 байт)

Раскладка намеренно близка к v5. Меняются версия, домен целостности и
использование зарезервированного поля `52..56` под `required_features`.
Новых обязательных полей нет.

| Смещение | Размер | Поле | Значение v6 |
|---:|---:|---|---|
| 0 | 8 | `magic` | `OCTANT\0\0` |
| 8 | 2 | `format_version` | `6` |
| 10 | 2 | `header_len` | `128` |
| 12 | 4 | `endianness` | `0x01020304` (little-endian) |
| 16 | 4 | `flags` | бит 0 — метаданные, бит 1 — индекс, бит 2 — `CHUNKED_SHA256` (обязателен); биты 3..31 нулевые |
| 20 | 2 | `theory_id` | информационно (не проверяется универсальным парсером) |
| 22 | 2 | `reserved` | `0` |
| 24 | 8 | `total_len` | полная длина файла, кратна 64 |
| 32 | 8 | `section_table_offset` | `128` |
| 40 | 8 | `section_table_len` | `128 * section_count` |
| 48 | 4 | `section_count` | `> 0` |
| 52 | 4 | `required_features` | `0` в v6 core; неизвестный установленный бит → `UnsupportedFeature` |
| 56 | 32 | `payload_sha256` | корневой SHA-256 чанкового дерева v6 |
| 88 | 8 | `metadata_offset` | абсолютный; `0`, если нет |
| 96 | 8 | `metadata_len` | `0`, если нет |
| 104 | 8 | `index_offset` | абсолютный; `0`, если нет `OCTIDX1` |
| 112 | 8 | `index_len` | `0`, если нет |
| 120 | 8 | `chunk_table_offset` | абсолютное начало таблицы дайджестов чанков |

Инварианты:

- `format_version == 6`, иначе `DataError::UnsupportedVersion { found, supported: 6 }`;
- `header_len == 128`, `section_table_offset == 128`,
  `section_table_len == 128 * section_count`, `section_count > 0`;
- `total_len == bytes.len()`, `total_len % 64 == 0`;
- `flags` имеет только биты `0..=2`, бит 2 обязателен; биты 0/1 согласованы
  с длинами metadata/index; `required_features` проверяется по
  `SUPPORTED_FEATURES_V6 = 0`;
- `(metadata_offset == 0) == (metadata_len == 0)`, то же для индекса; области
  metadata/index лежат после таблицы секций, выровнены по 8 и заканчиваются не
  позже `chunk_table_offset`, не перекрываются;
- чанковое дерево — как в v5: `CHUNK_SIZE = 4 MiB`,
  `chunk_count = ceil(hashed_len / CHUNK_SIZE) > 0`,
  `hashed_len = chunk_table_offset - 128`,
  `total_len == align64(chunk_table_offset + 32 * chunk_count)`, хвост нулевой;
- `payload_sha256 = SHA-256(b"OCTANT-V6-CHUNKED-SHA256" || u64 LE CHUNK_SIZE ||
  u64 LE hashed_len || u64 LE chunk_count || digest[0] || ... || digest[n-1])`;
- каждый банк выровнен по 64, лежит в `bytes[128..chunk_table_offset)`,
  `term_len % 64 == 0`; перекрытия секций/банков запрещены;
- все reserved-поля заголовка и банков нулевые; все многобайтовые значения
  little-endian; арифметика проверяемая (`checked_add`/`checked_mul`).

Константа домена меняется намеренно: v5-корень не должен приниматься v6 даже
если заголовок подменён. `Verify::HeaderOnly` и `Verify::Payload` сохраняют
семантику v5: structural-ошибки приоритетнее `ChecksumMismatch`,
`no_std`/последовательный путь не выделяют память; параллельная валидация
секций и чанков сохраняется.

### 1.2. Запись секции (128 байт)

Раскладка полей та же, что в v5, но меняется семантика версии/`term_schema`
и добавляются виды банков. Поля `kind`, `coordinate`, `units`, `time_scale`,
`time_unit`, `frame_*`, аналитическое расширение для служебных банков
обнуляются; это позволяет не добавлять новые перечисления сейчас.

| Смещение | Размер | Поле | v6 |
|---:|---:|---|---|
| 0 | 2 | `body_id` | аналитика/численные: `0..=12`; служебные `3/4`: `0` |
| 2 | 1 | `frame_scheme` | `0` Octant / `1` NAIF; служебные: `0` (семантика в банке) |
| 3 | 1 | `coordinate_system` | `1..=3`; служебные: `0` |
| 4 | 2 | `units` | `1..=4`; служебные: `0` |
| 6 | 1 | `time_scale` | `1..=3`; служебные: `0` |
| 7 | 1 | `kind` | аналитика `1..=3`, численные `4..=8`; служебные: `0` |
| 8 | 2 | `term_schema` | **`9`** (`UniversalV6`) |
| 10 | 1 | `bank_kind` | `1` analytical, `2` numerical, `3` catalog, `4` aux table; остальные → `UnsupportedBankKind` |
| 11 | 1 | `coordinate` | аналитика/численные `1..=3`; служебные: `0` |
| 12 | 4 | `frame_id: i32` | аналитика/численные как в v5; служебные: `0` |
| 16 | 8 | `validity_start: f64` | JD в `time_scale` (для служебных — покрытие данных; для каталога допустимо `0..0`) |
| 24 | 8 | `validity_end: f64` | то же |
| 32 | 8 | `term_offset: u64` | абсолютный, выровнен по 64 |
| 40 | 8 | `term_len: u64` | длина банка, кратна 64 |
| 48 | 8 | `term_count: u64` | члены/записи/число тел/строк |
| 56 | 4 | `target: i32` | эфемериды — NAIF target; служебные: `0` |
| 60 | 4 | `center: i32` | эфемериды — NAIF center; служебные: `0` |
| 64 | 4 | `series_id: u32` | эфемериды — серия; служебные — **service_id** (см. ниже) |
| 68 | 2 | `bank_mode: u16` | аналитика `1..=3`; численные — `encoding`; каталог — `schema = 1`; `OCTAUX1` — `aux_kind` |
| 70 | 1 | `alpha` | аналитика `0..=20`; численные/служебные: `0` |
| 71 | 1 | `time_unit` | `1..=3` для аналитики/численных; служебные: `0` |
| 72 | 4 | `flags` | бит 0 — алиас `body_id`, бит 1 — `preferred`; биты 2..31 нулевые; служебные: `0` |
| 76 | 4 | `reserved` | `0` |
| 80..112 | 32 | аналитическое расширение (`arg_count`..`has_period`) | по правилам v5; для численных и служебных — всё нулевое/пустое |
| 112..128 | 16 | `arg_ids`/`cal_param_ids`/reserved | нули для численных и служебных |

Правила:

- ключ сортировки не меняется:
  `(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`;
  секции строго возрастают по ключу;
- аналитические секции — правила v5 (включая согласование системы/единиц/шкалы/
  окна внутри `body_id`);
- численные секции — правила v5: `coordinate_system = 1` (XYZ),
  `coordinate = 1`, `alpha = 0`, `time_unit = 3`, `target != center`,
  произвольные `i32` (включая отрицательные), `bank_mode == encoding`,
  `kind` соответствует кодировке; `preferred` → `priority` → `series_id`
  остаются порядком выбора банка;
- **служебные секции** (`bank_kind = 3 | 4`):
  - `body_id = 0`, `target = 0`, `center = 0`, `frame_scheme = 0`,
    `frame_id = 0`, `coordinate_system = 0`, `coordinate = 0`, `units = 0`,
    `time_scale = 0`, `time_unit = 0`, `kind = 0`, `alpha = 0`, `flags = 0`;
  - аналитическое расширение полностью нулевое; `reserved`/хвост нулевые;
  - `series_id` — уникальный **service_id** в контейнере (0 запрещён):
    `1` — каталог малых тел, `2` — EOP, `3` — таблица leap seconds,
    `4` — ориентация PCK, `5` — звёздный каталог; остальные значения
    зарезервированы под будущие сервисы;
  - `term_count > 0`, `term_len % 64 == 0`;
  - `validity_start/end` конечны и упорядочены; для каталога это диапазон
    эпох элементов (или `0/0`, если элементов нет), для таблиц — реальное
    покрытие таблицы;
  - `bank_mode` согласован с заголовком банка: для `OCTCAT1` — `schema = 1`,
    для `OCTAUX1` — `aux_kind`;
  - несколько служебных секций в одном контейнере допустимы, если их
    `series_id` различны; для каталога рекомендуется один банк на контейнер.

Служебная секция занимает ключ
`(0, 0, 0, 0, 0, 0, series_id, 0)`, поэтому `OCTIDX1` продолжает работать без
изменения формата: пара `(0, 0)` даёт непрерывный диапазон служебных секций,
а `Container::sections_for_pair(0, 0)` возвращает их все. Для удобства
планируется API `Container::service(service_id)` / `Container::services()`.
`OCTIDX1` остаётся версии 1; при появлении большого числа служебных секций
можно добавить отдельный индекс, не меняя этот blob.

### 1.3. Общие версионные поля банков и TLV-расширение

Каждый банк v6 начинается с проверяемого заголовка:

```rust
pub const BANK_KIND_ANALYTICAL: u16 = 1;
pub const BANK_KIND_NUMERICAL:  u16 = 2;
pub const BANK_KIND_CATALOG:    u16 = 3;
pub const BANK_KIND_AUX_TABLE:  u16 = 4;

// Банковый заголовок в терминах разобранных значений; конкретные смещения
// задаются для каждого magic/version ниже.
pub struct BankEnvelope {
    pub magic: [u8; 8],
    pub bank_version: u16,
    pub header_len: u16,
    pub bank_kind: u16,
    pub bank_len: u64,             // == section.term_len, % 64 == 0
    pub ext_off: u64,              // 0 => расширения нет, относительно банка
    pub ext_len: u64,              // 0 => расширения нет, кратно 8
    pub required_features: u64,    // v6 core: 0
}
```

Версии и magic:

| Банк | `bank_kind` | magic | `bank_version` | Размер заголовка | Раскладка |
|---|---:|---|---:|---:|---|
| Аналитический | 1 | `OCTBANK5` | 5 | 192 Б | Идентична `OCTBANK4`, кроме версии/magic и полей расширения в reserved-хвосте |
| Численный | 2 | `OCTNUM5\0` | 5 | 256 Б | Идентична `OCTNUM4`, включая `encoding 1..=7`; в reserved-хвосте поля расширения |
| Каталог | 3 | `OCTCAT1\0` | 1 | 256 Б | §§ 3.3; один schema `1` |
| Aux-таблица | 4 | `OCTAUX1\0` | 1 | 128 Б | Оболочка §§ 1.4; конкретные `aux_kind/aux_schema` подключаются в фазе E |

Зарезервированные поля заголовков `OCTBANK5`/`OCTNUM5`, переиспользуемые под
расширение (в v5 они обязаны были быть нулевыми; v6 — новая версия, поэтому
переиспользование легально):

| Банк | `ext_off` | `ext_len` | `required_features` | Остаток reserved |
|---|---:|---:|---:|---|
| `OCTBANK5` | 152 (u64) | 160 (u64) | 168 (u64) | 146..152 и 176..192 — нули |
| `OCTNUM5` | 168 (u64) | 176 (u64) | 184 (u64) | 192..256 — нули |
| `OCTCAT1` | 120 (u64) | 128 (u64) | 136 (u64) | 144..256 — нули |
| `OCTAUX1` | 64 (u64) | 72 (u64) | 80 (u64) | 88..128 — нули |

Правила расширения:

- `ext_off == 0 ⇔ ext_len == 0`; если непусто, `ext_off % 8 == 0`,
  `ext_len % 8 == 0`, область внутри банка, не пересекает заголовок,
  полезные области, дескрипторы, time tags, блок-индекс, aux и хвост банка;
  все промежутки/хвост — нулевые;
- начало TLV-блока:

```rust
#[repr(C)]
pub struct TlvHeader {
    pub magic: [u8; 8],      // b"OCTEXT1\0"
    pub version: u16,        // 1
    pub entry_count: u16,
    pub reserved: u32,       // 0
} // 16 байт

#[repr(C)]
pub struct TlvEntryHeader {
    pub tag: u16,
    pub flags: u16,          // бит 0 = CRITICAL; остальные нулевые
    pub len: u32,            // длина value в байтах
} // 8 байт, далее len байт value + нулевой padding до 8
```

- `ext_len >= 16`, `ext_len` точно покрывает заголовок, все записи и padding;
  `entry_count` ограничен длиной; арифметика проверяемая;
- теги отсортированы строго по возрастанию (или как минимум без дублей;
  рекомендуется строгий порядок для детерминизма);
- неизвестный тег с `CRITICAL` → `DataError::UnsupportedExtensionTag { tag }`;
  неизвестный необязательный тег пропускается; битые флаги/длина/границы →
  `CorruptSection`/новый `CorruptExtension`;
- TLV не заменяет поля, влияющие на вычисление; для этого есть
  `required_features` (обязательные биты) и версия банка. В v6 core
  `SUPPORTED_FEATURES = 0`; ненулевой неизвестный бит (`u32` в контейнере или
  `u64` в банке) → `UnsupportedFeature { feature }`;
- сейчас ни один писатель не обязан генерировать TLV; тег `1` можно
  зарезервировать под `Source` (например, `source_spk_type = 21`), но
  происхождение всё равно дублируется в метаданных (§ 1.6).

### 1.4. Будущие таблицы `OCTAUX1` (резерв, фаза E)

Сейчас `bank_kind = 4` не обязан реализовываться: парсер может возвращать
`UnsupportedBankKind`/`UnsupportedAuxKind`, сохраняя `format_version = 6`.
После реализации оболочки конкретные виды не потребуют v7.

Заголовок `OCTAUX1` (`bank_version = 1`, 128 байт):

| Смещение | Размер | Поле | Смысл |
|---:|---:|---|---|
| 0 | 8 | `magic` | `OCTAUX1\0` |
| 8 | 2 | `bank_version` | `1` |
| 10 | 2 | `header_len` | `128` |
| 12 | 2 | `bank_kind` | `4` |
| 14 | 2 | `aux_kind` | `1` EOP, `2` leap, `3` PCK orientation, `4` star catalog; остальные зарезервированы |
| 16 | 2 | `aux_schema` | Версия раскладки конкретного `aux_kind`; в v6 известны только будущие значения |
| 18 | 2 | `flags` | `0` сейчас; биты — по `aux_kind` |
| 20 | 4 | `row_count` | Должно совпадать с `section.term_count` |
| 24 | 8 | `bank_len` | `== section.term_len`, `% 64 == 0` |
| 32 | 8 | `data_off` | Относительно банка, выровнено по 8 (писатель — 64) |
| 40 | 8 | `data_len` | Точная длина полезной нагрузки |
| 48 | 8 | `aux_index_off` | Опциональный индекс (например, MJD→строка), `0` если нет |
| 56 | 8 | `aux_index_len` | `0` если нет |
| 64 | 8 | `ext_off` | TLV |
| 72 | 8 | `ext_len` | TLV |
| 80 | 8 | `required_features` | `0` сейчас |
| 88 | 40 | reserved | Нули |

Будущие раскладки (не фиксируются побайтно до фазы E, чтобы не заморозить
неверные детали):

- **EOP**: строки `(mjd_utc, xp, yp, ut1_utc, dpsi, deps, ...)` с
  интерполяцией, определённой `aux_schema`; проверка монотонности MJD,
  конечности, покрытия; шкала UTC в секции/заголовке;
- **leap seconds**: монотонные `(jd_utc_start, tai_utc_s)`; поиск O(log N);
- **PCK orientation**: `(body/frame id, start/end, representation)` —
  постоянный кватернион, углы/Чебышёв, эйлеры; `frame_scheme = NAIF` и
  произвольный `frame_id: i32` уже поддерживаются секцией/заголовком;
- **star catalog**: фиксированные строки `(ra, dec, pm, parallax, magnitude,
  id, name)` с собственными индексами.

Для всех них сохраняется правило: `OCTAUX1` не содержит исполняемого кода,
все длины/индексы/`f64` валидируются, неизвестный `(aux_kind, aux_schema)` →
типизированная ошибка.

### 1.5. `OCTCAT1`: каталог малых тел

Каталог — **отдельный контейнер** `small-bodies.octant` (fetch-only), внутри
которого одна служебная секция `bank_kind = 3`, `series_id = 1`,
`bank_mode = 1`, `term_count = entry_count`. Это позволяет обновлять каталог
без пересборки эфемерид и загружать в память только нужный файл. Формат
каталога — SoA + два отсортированных индекса + пул строк.

#### Заголовок `OCTCAT1` (256 байт)

| Смещение | Размер | Поле | Смысл |
|---:|---:|---|---|
| 0 | 8 | `magic` | `OCTCAT1\0` |
| 8 | 2 | `bank_version` | `1` |
| 10 | 2 | `header_len` | `256` |
| 12 | 2 | `bank_kind` | `3` |
| 14 | 2 | `schema` | `1` (совпадает с `section.bank_mode`) |
| 16 | 4 | `flags` | бит 0 — `HAS_ELEMENTS`; остальные нулевые |
| 20 | 4 | `entry_count` | Число тел, `> 0`, `== section.term_count` |
| 24 | 4 | `key_count` | Число записей ключевого индекса |
| 28 | 4 | `id_count` | Число записей ID-индекса |
| 32 | 8 | `bank_len` | `== section.term_len`, `% 64 == 0` |
| 40 | 8 | `entry_off` | Относительно банка, 64-выровнено |
| 48 | 8 | `entry_len` | Точная длина блока SoA-колонок |
| 56 | 8 | `key_index_off` | 8-выровнено |
| 64 | 8 | `key_index_len` | `key_count * 16` |
| 72 | 8 | `id_index_off` | 8-выровнено |
| 80 | 8 | `id_index_len` | `id_count * 16` |
| 88 | 8 | `string_off` | 8-выровнено |
| 96 | 8 | `string_len` | Длина пула UTF-8 |
| 104 | 1 | `elements_frame_scheme` | `1` NAIF (сейчас всегда) |
| 105 | 1 | `elements_time_scale` | `2` TT (для элементов каталога) |
| 106 | 2 | `reserved` | `0` |
| 108 | 4 | `elements_frame_id: i32` | `17` (ECLIPJ2000) |
| 112 | 4 | `reserved` | `0` |
| 116 | 4 | `reserved` | `0` |
| 120 | 8 | `ext_off` | TLV |
| 128 | 8 | `ext_len` | TLV |
| 136 | 8 | `required_features` | `0` |
| 144 | 112 | reserved | Нули |

`entry_off..entry_off+entry_len` — SoA-колонки в фиксированном порядке; каждая
колонка начинается с 8-кратной границы (относительно банка), хвост до
следующей границы нулевой. Для `N = entry_count`:

| # | Колонка | Тип | Размер | Смысл |
|---:|---|---|---:|---|
| 0 | `spk_id` | `i32[N]` | `4N` | Первичный NAIF ID (например, `20002060`); `> 0` |
| 1 | `legacy_id` | `i32[N]` | `4N` | Устаревший 7-значный ID (например, `2002060`) или `0` |
| 2 | `orbit_class` | `u8[N]` | `N` | `0` unknown, `1` asteroid, `2` comet, `3` TNO, `4` Centaur, `5` other |
| 3 | `condition_code` | `u8[N]` | `N` | Код условия MPC/`255` неизвестно |
| 4 | `flags` | `u8[N]` | `N` | бит 0 — элементы валидны; бит 1 — есть имя; биты 2..7 нулевые |
| 5 | `reserved` | `u8[N]` | `N` | `0` |
| 6 | `name_off` | `u32[N]` | `4N` | Смещение отображаемого имени в `string_off` |
| 7 | `name_len` | `u16[N]` | `2N` | Длина имени в байтах |
| 8 | `reserved` | `u16[N]` | `2N` | `0` |
| 9 | `epoch_jd_tt` | `f64[N]` | `8N` | Только при `HAS_ELEMENTS` |
| 10 | `semi_major_axis_au` | `f64[N]` | `8N` | Только при `HAS_ELEMENTS`; конечно |
| 11 | `eccentricity` | `f64[N]` | `8N` | Только при `HAS_ELEMENTS`; `>= 0` |
| 12 | `inclination_rad` | `f64[N]` | `8N` | Только при `HAS_ELEMENTS` |
| 13 | `ascending_node_rad` | `f64[N]` | `8N` | Только при `HAS_ELEMENTS` |
| 14 | `arg_periapsis_rad` | `f64[N]` | `8N` | Только при `HAS_ELEMENTS` |
| 15 | `mean_anomaly_rad` | `f64[N]` | `8N` | Только при `HAS_ELEMENTS` |
| 16 | `mean_motion_rad_day` | `f64[N]` | `8N` | Только при `HAS_ELEMENTS` |

`entry_len = align8(20 * N) + (HAS_ELEMENTS ? 64 * N : 0)`; все `f64` должны
быть конечными (при `HAS_ELEMENTS`).

**Ключевой индекс** (`key_index_len = key_count * 16`), записи идут по
возрастанию нормализованного ключа:

```rust
#[repr(C)]
pub struct CatalogKeyEntry {
    pub key_off: u32,     // относительно string_off
    pub key_len: u16,     // байт
    pub key_kind: u8,     // 0 name, 1 designation, 2 packed MPC, 3 alias
    pub priority: u8,     // больше — приоритетнее при разрешении
    pub body_index: u32,
    pub reserved: u32,    // 0
} // 16 байт
```

**ID-индекс** (`id_index_len = id_count * 16`), отсортирован по
`(id, body_index, id_kind)`:

```rust
#[repr(C)]
pub struct CatalogIdEntry {
    pub id: i32,          // > 0 (8-значный SPK, 7-значный legacy, номер MPC)
    pub body_index: u32,
    pub id_kind: u8,      // 0 primary SPK, 1 legacy SPK, 2 MPC, 3 other
    pub priority: u8,
    pub reserved: u16,    // 0
} // 16 байт
```

`string_off` — сырой пул UTF-8. Отображаемые имена хранятся как есть;
нормализованные ключи для поиска также лежат в пуле (ASCII-lowercase,
обрезка внешних пробелов, сжатие внутренних пробелов до одного; не-ASCII
байты сравниваются как есть). Валидатор проверяет границы и UTF-8 всех
строк, на которые ссылаются `name_*` и `key_index`, сортировку индексов,
уникальность/непротиворечивость `body_index`, `spk_id > 0`, `id != 0`,
конечность элементов, отсутствие перекрытий и нулевой padding.

#### API-эскиз (`octant-catalog`)

```rust
#![forbid(unsafe_code)]

pub struct Catalog<'a> {
    bytes: &'a [u8],
    bank: octant_data::CatalogBank<'a>,
}

pub enum TargetId {
    Naif(i32),     // 8-значный SPK, ищется во всём ID-индексе
    Legacy(i32),   // 7-значный legacy (также лежит в ID-индексе)
    Mpc(u32),
}

pub struct BodyName<'a>(pub &'a str);

pub enum Lookup<'a> {
    Id(TargetId),
    Name(BodyName<'a>),
    Packed(&'a str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolveError {
    NotFound,
    Ambiguous { candidates: usize },
    AmbiguousName { candidates: usize },
}

#[derive(Clone, Copy, Debug)]
pub struct Elements {
    pub epoch_jd_tt: f64,
    pub semi_major_axis_au: f64,
    pub eccentricity: f64,
    pub inclination_rad: f64,
    pub ascending_node_rad: f64,
    pub arg_periapsis_rad: f64,
    pub mean_anomaly_rad: f64,
    pub mean_motion_rad_day: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct SmallBody<'a> {
    pub index: u32,
    pub spk_id: i32,
    pub legacy_id: Option<i32>,
    pub name: &'a str,
    pub packed_designation: Option<&'a str>,
    pub orbit_class: u8,
    pub condition_code: u8,
    pub elements: Option<Elements>,
}

impl<'a> Catalog<'a> {
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, octant_data::DataError>;
    pub fn from_store<S: octant_data::DataStore>(store: S) -> Result<Catalog<'a>, octant_data::DataError>;
    pub fn resolve(&self, lookup: Lookup<'_>) -> Result<SmallBody<'a>, ResolveError>;
    pub fn resolve_name(&self, name: BodyName<'_>) -> Result<SmallBody<'a>, ResolveError>;
    pub fn resolve_id(&self, id: TargetId) -> Result<SmallBody<'a>, ResolveError>;
    pub fn get(&self, index: u32) -> Option<SmallBody<'a>>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}
```

Правила разрешения:

- `Lookup::Id` — бинарный поиск по `id_index`; если найдено несколько
  различных `body_index` с одинаковым `id`, выбирается только однозначный
  максимум `priority`; при равенстве — `Ambiguous`;
- `Lookup::Name`/`Packed` — нормализация запроса, бинарный поиск по
  `key_index`; диапазон равных ключей сужается по `priority`; если остаётся
  несколько разных тел — `AmbiguousName`;
- `SmallBody::name` и строки заимствованы из входного среза; никаких
  аллокаций, сети, глобальных блокировок и скрытого I/O;
- `no_std`: `Catalog::from_bytes` и резолвер работают в `no_std`; `std`-фича
  добавляет загрузчик файла/`mmap` (через `octant-data`), как у остальных
  крейтов;
- связка с эфемеридами остаётся явной:
  ```rust
  let catalog = octant_catalog::Catalog::from_bytes(&catalog_bytes)?;
  let body = catalog.resolve(octant_catalog::Lookup::Name(
      octant_catalog::BodyName("Chiron")))?;
  let state = ephem.state_km(octant_spk::Target(body.spk_id),
                             octant_spk::Center(10), jd)?;
  ```
  `octant-catalog` не зависит от `octant-spk`; крейт `octant` может
  реэкспортировать его за фичей `small-bodies`.

#### Сборка каталога

- Источники: `MPCORB.DAT` (массовые элементы астероидов, номер/имя/элементы/
  `U`-код/эпоха) и JPL SBDB (идентификаторы, имена, кометные обозначения,
  алиасы вроде `95P`, `95P/Chiron`, `2060 Chiron`, `20002060`, `2002060`).
  Конкретный набор алиасов берётся из источника, а не сочиняется в коде.
- Нормализация: элементы приводятся к гелиоцентрической эклиптике J2000
  (`NAIF frame 17`), углы — в радианы, большая полуось — в AU, эпоха — JD TT;
  для гиперболических комет `e >= 1` и отрицательная/большая полуось
  сохраняются как есть (проверяется только конечность и `e >= 0`).
- Один проход строит SoA, пул строк, сортирует `key_index`/`id_index`,
  проверяет отсутствие дублей, пишет `OCTCAT1` в v6-контейнер. Сборка
  детерминирована: фиксированный порядок строк, сортировка по нормализованному
  ключу, нулевой padding; `fetched_at` берётся из манифеста/`SOURCE_DATE_EPOCH`.
- Каталог по умолчанию **fetch-only**: лицензионные условия MPCORB/SBDB и
  размер (до сотен МБ на полный MPCORB) не позволяют класть его в git/crate/
  архив без отдельного решения.

### 1.6. Метаданные и provenance

Blob метаданных остаётся непрозрачным для `octant-data` (UTF-8 JSON у
конвертеров). Для fetch-only источников фиксируется канонический набор полей
(ключи JSON, порядок не важен; внешний `SHA256SUMS` покрывает файл):

```json
{
  "format_version": 6,
  "term_schema": 9,
  "generator": "xtask spk convert",
  "source": "JPL Horizons",
  "source_url": "https://ssd.jpl.nasa.gov/api/horizons.api?...",
  "upstream_sha256": ["<sha256 каждого .bsp>"],
  "solution": "JPL#171",
  "model_pars": {"...": "..."},
  "license": "NASA/JPL ...",
  "coverage": {"start_jd": 2415020.5, "end_jd": 2488070.5},
  "fetched_at": "2026-12-22T00:00:00Z",
  "target": 20002060,
  "center": 10,
  "frame_id": 1,
  "spk_type": 21
}
```

Требования:

- `upstream_sha256` — SHA-256 исходных SPK-файлов/архивов, не только
  преобразованного контейнера; для нескольких чанков — массив;
- `solution`/`model_pars` — из манифеста Horizons/источника, если применимо;
- `coverage` — фактическое покрытие сохранённых секций, а не только
  запрошенный диапазон;
- `fetched_at` — RFC3339 UTC; для воспроизводимых тестов допускается
  фиксировать его через `SOURCE_DATE_EPOCH` или опускать в эталонных
  контейнерах, чтобы байты не зависели от времени запуска;
- метаданные входят в хешируемое содержимое и покрываются чанковым SHA-256;
  библиотека их не интерпретирует.

### 1.7. Политика версий и миграция

**Решение: v6-only, без двойного читателя.**

- `Container::parse` для любого файла с `format_version = 5` возвращает
  `UnsupportedVersion { found: 5, supported: 6 }`; v1..v4 — так же с
  фактическим `found`.
- В библиотечных крейтах нет ни v5-ридера, ни fallback по magic банка.
  Старые `OCTBANK4`/`OCTNUM4` внутри v6-файла отклоняются
  `UnsupportedBankVersion`/`CorruptSection`.
- Все закоммиченные контейнеры `data/vsop87/octant/*.octant` и
  `data/elp82b/octant/elp82b.octant` перегенерируются существующими
  воспроизводимыми конвертерами (с обновлёнными константами v6), манифесты и
  `SHA256SUMS` пересчитываются; `scripts/package-data.sh` собирает
  `dist/octant-data-v6.tar.zst`; `scripts/verify-data.sh` проверяет v6.
  Поскольку размеры заголовка/секций/банков и полезная нагрузка аналитических
  банков не меняются, размеры шести контейнеров остаются прежними
  (5 308 032 Б суммарно для VSOP87 и 1 135 616 Б для ELP82B); меняются только
  magic/версии/`term_schema`/хеши.
- Fetch-only контейнеры пользователей (DE, INPOP, EPM и др.) пересобираются
  из исходных SPK. Опционально после основной фазы A можно добавить
  `cargo xtask spk rewrap-v6 --in <v5.octant> --out <v6.octant>` — потоковый
  инструмент, который проверяет v5-корень, переписывает заголовок/секции/
  magic банков/домен и не попадает в библиотеку. Это не обязательный путь для
  CI и не двойной читатель; если он не нужен — просто перезапускаем
  конвертеры.
- Версии в `README.md`, `CHANGELOG.md`, `docs/*`, комментариях и сообщениях
  об ошибках обновляются на v6/`term_schema = 9`; в `CHANGELOG` явно
  указывается breaking change и отсутствие v5-ридера.

Затрагиваемые файлы (ориентировочно; проверять `grep -R "v5\|format_version\|TermSchema::Universal\|OCTBANK4\|OCTNUM4"`):

| Слой | Файлы/модули |
|---|---|
| Контейнер | `crates/octant-data/src/{container.rs,numeric.rs,ids.rs,error.rs,checksum.rs,index.rs,lib.rs}`, новый `catalog.rs` (фаза C), при необходимости `aux.rs` |
| Теории/читатели | `crates/octant-{vsop87,elp2000,elpmpp02,planetary,spk,jpl}/src/**`, `crates/octant/src/lib.rs` |
| Тесты | `crates/octant-data/tests/{numeric.rs,parser_properties.rs,schema6_rev3.rs,v2_container.rs}`, `crates/octant-*/tests/**`, `crates/octant-tests/tests/**`, `crates/octant/tests/**` |
| `xtask` | `xtask/src/{container4.rs,spec.rs,parse.rs,validate.rs,dump.rs,sums.rs,inputs.rs,main.rs}`, `xtask/src/spk/{convert.rs,daf.rs,mod.rs,tests.rs}`; новые `xtask/src/catalog/**` (C) |
| Данные/архив | `data/vsop87/octant/*`, `data/elp82b/octant/*` (`.octant`, `manifest.toml`, `SHA256SUMS`), `dist/octant-data-v6.tar.zst` (генерируется, не коммитить бинарник), `scripts/package-data.sh`, `scripts/verify-data.sh` |
| Скрипты | `scripts/check-crate-contents.sh`, `fetch-jpl-ephemeris.sh`, `convert-jpl-ephemeris.sh`, `fetch-numerical-sources.sh`, `convert-numerical-sources.sh`, `fetch-planetary-data.sh`/`convert-numerical-sources.sh` (проверить все упоминания v5); новые `fetch-horizons-spk.sh`, `fetch-small-body-catalog.sh` |
| Fuzz/CI | `fuzz/README.md`, `fuzz/octant.dict`, `fuzz/scripts/make-corpus.py`, `fuzz/fuzz_targets/*`, `fuzz/fuzz_like/**`, `.github/workflows/ci.yml`, `.github/workflows/planetary-reference.yml` |
| Документация | `docs/container.md`, `architecture.md`, `data.md`, `jpl.md`, `numerical-sources.md`, `planetary.md`, `elpmpp02.md`, `elp2000.md`, `benchmarks.md`, `developers.md`, `licenses.md`, `README.md`, `CHANGELOG.md`, `THREAT_MODEL.md`, `SECURITY.md`, `NOTICE` при необходимости |

### 1.8. Риски формата

| Риск | Меры |
|---|---|
| Строгий парсер сломает старые файлы/тесты/скрипты | Явный breaking change; типизированный `UnsupportedVersion`; массовая замена констант; CI `check-crate-contents` и `verify-data`; отдельный тест на отказ v5 |
| Ошибка в новых разветвлениях парсера/panic на повреждённом вводе | Все длины через `checked_*`, `get(..)`, нулевой padding, запрет перекрытий; новые цели/семена fuzz для v6, catalog, aux, TLV; property-тесты «никогда не паника» |
| Случайное принятие v5 как v6 | Magic/версия/`term_schema`/домен/версии банков меняются вместе; v5-семена становятся отрицательными тестами |
| Раздувание `OCTNUM`/`OCTBANK` и сложность TLV | TLV опционален, в v6 core нет ни одного обязательного тега; поля расширения только в reserved-хвостах; каталог/aux — отдельные magic и модули |
| Большие каталоги (память/время) | SoA, zero-copy, бинарный поиск, отсутствие аллокаций в парсере/резолвере; fetch-only; бенчмарки и лимиты на размер индексов |
| Утечка/подмена provenance | Хеши upstream и контейнера, `SHA256SUMS`, метаданные внутри хешируемого содержимого; никаких сетевых обращений из библиотеки |
| Несовместимость с `no_std`/MSRV 1.85 | Новые модули только на `core`/`alloc`-free; `libm` не требуется для MDA/каталога; проверка `thumbv7em-none-eabihf` и MSRV в CI |

---

## 2. SPK type 21 (Difference Lines / Extended MDA)

### 2.1. Что такое type 21 и важная находка в текущем v5

SPK type 21 — расширенные модифицированные разделённые разности (Extended
Modified Difference Arrays, Difference Lines). Математика та же, что у type 1,
но размер difference line переменный:

```text
DLSIZE = 4 * MAXDIM + 11
MAXDIM ∈ [15, 25]  (DLSIZE ∈ {71, 75, 79, ..., 111})
```

Структура сегмента DAF/SPK type 21 (в порядке слов данных):

```text
N difference lines, каждая DLSIZE × f64
N эпох (последняя эпоха каждой difference line), строго возрастающие
floor(N / 100) элементов каталога (эпохи 100, 200, ...)
MAXDIM (f64, целое)
N (f64, целое)
```

Внутри difference line (1-based в SPICE; в Octant хранится без неявного
`MAXDIM`, который выводится из `DLSIZE`):

```text
[0]                 TL (референсная эпоха)
[1 .. 1+MAXDIM)     G[1..=MAXDIM] (вектор шагов)
[1+MAXDIM .. +6]    refpos.x, refvel.x, refpos.y, refvel.y, refpos.z, refvel.z
[+6 .. +3*MAXDIM]   DT[component 0..3][1..=MAXDIM]
[4*MAXDIM+7]        KQMAX1 (максимальный порядок интегрирования + 1)
[4*MAXDIM+8 .. +3]  KQ[3] (порядки интегрирования по компонентам)
```

**Находка:** в текущем `xtask/src/spk/convert.rs` (ветка v5) предпоследнее
слово сегмента type 21 читается как `DLSIZE` и допускается диапазон
`71..=4096`. По документации NAIF `SPKW21`/`SPKR21` это **`MAXDIM`**, а
`DLSIZE` вычисляется как `4*MAXDIM + 11`. Валидный Horizons-сегмент с
`MAXDIM = 15` (наиболее вероятный случай) будет отклонён или неверно
разобран. В v6 это исправляется обязательно и покрывается тестами:

- читать `MAXDIM` и `N` из двух последних слов; проверять, что оба —
  конечные целые в допустимых пределах;
- `MAXDIM` в `15..=25`, `DLSIZE = 4*MAXDIM + 11`, `N > 0`;
- проверять точное число слов:
  `N*DLSIZE + N + floor(N/100) + 2 == words` (для type 21; для type 1
  сохранить отдельную проверку по его фиксированной раскладке);
- для `N < 100` каталог пуст; для `N = 100, 101, 250` — границы каталога;
- все `f64` конечны; `G[1..=KQMAX1-2] != 0`; `KQMAX1` — целое в
  `2..=MAXDIM+1`; `KQ[c]` — целое в `1..=MAXDIM`; `TL` конечно; эпохи строго
  возрастают, последняя `>= segment_end`, первая `>= segment_start`.

Математика вычисления уже реализована в `octant-spk/src/evaluate.rs`
(`eval_mda`) и применима к обоим типам 1 и 21: разложение по шагам `G`,
рекуррентное вычисление весов `w`, суммирование `DT`, затем
`pos = refpos + delta * (refvel + delta * Σ ...)`,
`vel = refvel + delta * Σ ...`. Для type 21 нужен только корректный
`DLSIZE/MAXDIM` и строгая валидация; отдельный вычислитель не нужен.

### 2.2. Хранение в v6: `OCTNUM5`, encoding 5

**Encoding 8 не вводится.** Type 1 и 21 используют одну кодировку
`NumericEncoding::Mda = 5`:

- `section.bank_mode = 5`, `section.kind = 6` (`Mda`), `time_unit = 3`
  (секунды TDB от J2000), `coordinate_system = 1` (XYZ), `coordinate = 1`,
  `alpha = 0`;
- `header.degree_or_window = DLSIZE` (`u16`), `record_count = N`;
- `header.record_stride = DLSIZE * 8` — компактная точная запись; writer
  всегда пишет компактно; парсер, как и в v5, допускает только кратный 8
  stride не меньше payload с нулевым хвостом (для v6 можно ужесточить до
  точного `DLSIZE*8` — это не влияет на существующие v6-писатели);
- `data_off` — массив `N` записей по `DLSIZE` сырых `f64` без потерь
  (включая `G`, `DT`, `KQMAX1`, `KQ`, `TL`; `MAXDIM` не дублируется, выводится
  из `DLSIZE`); `time_tags_off` — `N` эпох окончания difference lines;
- `descriptor_* = 0`, `aux_off = 0`, `index_off = 0`; `flags = 0`;
- bank `target`/`center` совпадают с секцией; `target != center`; допустимы
  отрицательные ID; сохраняются `priority` и `series_id` для нескольких
  банков/чанков;
- `DLSIZE` в `u16` помещается (≤111); `MAXDIM = (DLSIZE-11)/4`; все записи
  lossless, полная точность f64, никакого масштабирования/квантизации.

Дополнительно валидатор `octant-data` проверяет `DLSIZE` при разборе
`OCTNUM5`:

```rust
// encoding 5 (Mda) для типов 1/21
fn validate_mda_shape(dlsize: u16, stride: u32) -> Result<(), DataError> {
    if !(71..=111).contains(&dlsize) || (dlsize - 11) % 4 != 0 {
        return Err(DataError::CorruptSection);
    }
    let stride = usize::from(dlsize) * 8;
    if stride as u32 != stride { return Err(DataError::CorruptSection); }
    // writer: record_stride == stride; parser: кратно 8, >= stride, хвост нулевой
    Ok(())
}
```

Если позже понадобится оптимизированное представление именно difference lines
(например, сгруппированные окна/индекс по эпохам или сжатие), это должен быть
**отдельный будущий encoding**, вводимый как новая версия/расширение v6, а не
подмена semantics encoding 5.

### 2.3. Где реализовывать

| Слой | Что делать |
|---|---|
| `xtask/src/spk/daf.rs` | Читать/проверять трейлер type 21: `MAXDIM`, `N`, `DLSIZE`, каталог; отделить type 1; отдавать в план `dlsize: u16`, `maxdim`, `record_count` |
| `xtask/src/spk/convert.rs` | Исправить `MAXDIM`, диапазон `MAXDIM 15..=25`, точный подсчёт слов/каталога, проверить `G/KQ`; сохранять `dlsize` в `degree_or_window`; обновить metadata (`spk_type: 21`, `dlsize`, `maxdim`, coverage) |
| `xtask/src/spk/tests.rs`, `mod.rs` | Синтетический DAF/SPK type 21 (MAXDIM=15/25, N=1/100/101/250), roundtrip, ошибки трейлера/каталога/эпох; `xtask spk inspect` печатает тип/MAXDIM/N/coverage |
| `crates/octant-data/src/numeric.rs` | `validate_mda`: диапазон DLSIZE/MAXDIM, компактный stride, конечность, строгие эпохи, валидация KQ/G/TL на разборе; доступ `mda_record` |
| `crates/octant-spk/src/evaluate.rs` | `eval_mda` для maxdim ≤25 (стеки 26/32 достаточно), поиск по `time_tags`, workspace-кэш; явная ошибка `InvalidRecord` для нарушений |
| `crates/octant-spk/src/workspace.rs` | Кэш последнего bracket и разобранной записи (как сейчас); для batch — переиспользование пути и bracket |
| `crates/octant-spk/src/ephemeris.rs` | Без изменений API: произвольные `Target`/`Center`, цепочки, `coverage`, `segments`, `preferred`/priority/series |
| `crates/octant-jpl` | Только обновление v6; фасад не должен знать про Horizons/каталог |

### 2.4. Вычисление, производные, батчи, `no_std`

- **Сложность:** разбор/валидация банка — O(N · MAXDIM); поиск эпохи —
  O(log N) по `time_tags` (для малых N — линейный/бинарный, как в текущем
  `eval_mda`), вычисление состояния — O(MAXDIM²) на запись (рекуррентное
  заполнение `w` и суммирование `DT`), без аллокаций; `MAXDIM ≤ 25` — стек
  фиксированного размера.
- **Производные:** SPK state возвращает положение и скорость; скорость уже
  получается в том же проходе (производная полиномиального разложения по
  времени). Ускорение/следующие производные не входят в контракт SPK и не
  добавляются в MVP.
- **`no_std`/`libm`:** `eval_mda` использует только `+ - * /` и приведение
  `f64→i64/usize`; `sin/cos/sqrt` не требуются, поэтому encoding 5 работает
  без `std` и без `libm`, как кодировки 1..6 в v5.
- **Батчи/Workspace:** `Workspace` хранит последний `low`-индекс, `epoch`,
  `low_epoch` и разобранные поля записи; при серии дат в одном интервале
  разбор записи не повторяется. Для батчей с разными датами в разных
  записях выигрыш даёт общий разрешённый путь и кэш; отдельный SIMD для
  коротких рекуррентных циклов `MAXDIM ≤ 25` в MVP не обязателен.
- **Цепочки/покрытие:** каждая Horizons-чанка/секция остаётся отдельным
  банком с собственным `(target, center, validity_start/end)`; `octant-spk`
  строит граф (например, `20002060 → 10` (Солнце) и `10 → 0` из DE-ядра, если
  нужно SSB). `coverage(target, center)` сообщает только непосредственно
  хранимые банки; цепочечное покрытие проверяется при вычислении. При
  перекрытии чанков действует `preferred → priority → series_id`; чтобы не
  было недетерминизма, скрипт/конвертер задаёт приоритет в порядке
  хронологических входов.

### 2.5. Метрики и тесты type 21

1. **Синтетические DAF/SPK type 21** (полностью в тестах, без внешних
   данных):
   - `MAXDIM = 15` (`DLSIZE = 71`) и `MAXDIM = 25` (`DLSIZE = 111`);
   - `N = 1`, `N = 100`, `N = 101`, `N = 250` (проверка каталога
     `floor(N/100)` и перехода «до/после 100»);
   - известные difference lines, для которых независимо посчитаны состояние и
     скорость (эталонная реализация формулы в тесте);
   - roundtrip `SPK → v6 → NumericBank.mda_record`: побитовое равенство всех
     `f64` записей и эпох (с учётом отсутствия дублирующего `MAXDIM`);
   - мутации: неверный `MAXDIM`/`N`, лишние/недостающие слова, неверный
     каталог, нецелые значения, `MAXDIM = 14/26`, `DLSIZE` не из ряда,
     `G[j] == 0` в используемом диапазоне, `KQMAX1`/`KQ` вне диапазона,
     неубывающие/неупорядоченные эпохи, `NaN/Inf`, ненулевой padding,
     `target == center`, секция вне окна; все ошибки — типизированные, без
     паники.
2. **Сравнение с Horizons (Chiron):**
   - offline-эталон: `scripts/fetch-horizons-spk.sh` для `20002060`,
     центр `10` (Солнце), кадр `1`, покрытие 1900–2100 (два 100-летних
     запроса); конвертация в v6;
   - запросить у Horizons независимые state-векторы (гелиоцентрические,
     ICRF, TDB) в ~20 датах по всему диапазону (включая границы чанков);
   - критерий: положение/скорость совпадают с независимыми значениями в
     пределах, установленных по базовому прогону (зафиксировать max/RMS в
     отчёте; для одного и того же решения Horizons ожидается
     субметровая/сантиметровая точность, порог не зашивать до измерения);
     проверить непрерывность на стыке чанков и покрытие;
   - нативный тест `OCTANT_CHIRON_SPK=<path>` — `#[ignore]`/env-gated, не
     блокирует data-free CI; маленькие эталонные числа (без ядер) можно
     закоммитить как JSON с координатами/датами/запросом/провенансом.
3. **Производительность:** бенчмарк `state`/`state_batch` на синтетическом
   MDA (N=1000, MAXDIM=15/25) и Chiron; замерить долю поиска эпохи,
   разбора записи и арифметики; gate — отсутствие регрессии >10% к базовой
   ветке; SIMD-оптимизации вводить только если профиль показывает выигрыш и
   они остаются в разрешённом `octant-series`/`octant-data` allowlist.

---

## 3. Horizons, каталог и резолвер малых тел

### 3.1. Загрузка Horizons SPK: новый скрипт

Не расширять `fetch-jpl-ephemeris.sh` логикой Horizons API: у него другой
источник (NAIF generic kernels), другой формат ответа (JSON с base64 `spk`) и
другая политика Fair Use. Предлагается новый скрипт
`scripts/fetch-horizons-spk.sh` (при желании — тонкая обёртка
`convert-horizons-spk.sh`, но не дублировать логику загрузки).

#### Интерфейс

```text
scripts/fetch-horizons-spk.sh \
  (--des 20002060 | --command '2060;' | --target 2060) \
  [--name chiron] [--center 10] [--frame 1] \
  [--start 1900-01-01 | --start-jd 2415020.5] \
  [--stop  2100-01-01 | --stop-jd  2488070.5] \
  [--chunk-years 100] [--max-span-years 200] \
  [--dest DIR] [--force] [--dry-run] [--no-convert?]
```

Рекомендуемые соглашения:

- `--des 20002060` — предпочтительный стабильный запрос по `DES=`; `--command
  '2060;'` — альтернатива для комет/объектов, где нужен номер; `--target`
  — удобный алиас для `--des`, если 8-значный ID уже известен. В манифесте
  сохранять точный `COMMAND`, который был отправлен;
- `--center 10` (Солнце; для Horizons API это центр `500@10`), кадр `1`
  (ICRF/J2000) по умолчанию; для других центров/кадров явно указывать;
- `--start/--stop` — календарные даты или JD TDB; проверять `start < stop`;
- `--chunk-years` по умолчанию `100`; жёсткий `--max-span-years 200`
  (≤ 200 лет на один запрос к Horizons API). Диапазон режется на последовательные
  чанки не длиннее `chunk_years`; стыки — с перекрытием 1 сутки (или
  настраиваемым `--overlap-days`, по умолчанию 1), чтобы не было щели из-за
  округления дат; конвертер разрулит перекрытие приоритетом более позднего
  чанка;
- `--dest` по умолчанию `OCTANT_HORIZONS_CACHE` или
  `~/.cache/octant-horizons`; структура:
  `DEST/<target>-<name>/manifest.json`,
  `chunk-0001.bsp`, `chunk-0001.json`, `chunk-0001.bsp.sha256`, `...`;
- `--dry-run` печатает URL/параметры и не обращается к сети; `--force`
  игнорирует кэш; `--no-convert` (если добавить конвертацию) — только
  скачать.

#### HTTP/JSON

- `GET https://ssd.jpl.nasa.gov/api/horizons.api?format=json&...`
  с параметрами:
  `COMMAND='<...>'` (или `DES=20002060;`), `EPHEM_TYPE='SPK'`,
  `CENTER='500@10'` (соответствует NAIF center 10), `START_TIME`,
  `STOP_TIME`, `OBJ_DATA='NO'`, `MAKE_EPHEM='YES'` (точный набор
  валидируется на реальном ответе Horizons; в манифест пишется фактический
  query string);
- `User-Agent: octant/<version> (fetch-horizons-spk; contact optional)`;
  без токенов/персональных данных;
- ответ JSON: проверить отсутствие поля ошибки/сообщения об ошибке, наличие
  непустой base64-строки `spk`; декодировать в `.bsp` строго после проверки
  размера/заголовка; допустимые символы/длину base64 проверить до записи;
- DAF/SPK проверка на месте: magic `DAF/SPK `, `ND=2`, `NI=6`, little/big
  endian по DAF, наличие сегмента с ожидаемыми `target`/`center` и типом 21
  (если тип иной — предупредить/отклонить, если не передан
  `--allow-other-spk-types`); coverage взять из дескрипторов сегмента, а не
  только из запроса;
- таймауты/retry: `curl --connect-timeout 30 --max-time 3600`, `--retry` с
  экспоненциальной задержкой и jitter, уважать `Retry-After` (429/503);
  не делать параллельных запросов; между запросами выдерживать паузу
  (по умолчанию 1–2 с, настраиваемо); повторять только идемпотентные GET;
- кэш: скачанный `.bsp` и исходный `.json` хранить в `dest`; при повторном
  запуске проверять размер + сохранённый SHA-256; `.part` с `curl -C -`
  для докачки; в git/`~/.cargo` ничего не писать;
- Fair Use: не запускать автоматически в тестах/CI по умолчанию; только
  явный вызов пользователя; лимит 200 лет на запрос; разумная частота;
  уважать условия JPL Horizons и не перераспределять чужие ядра.

#### Манифест

`manifest.json` (рядом с чанками, не в git) содержит:

```json
{
  "schema": 1,
  "source": "JPL Horizons",
  "api_url": "https://ssd.jpl.nasa.gov/api/horizons.api",
  "request": {"command": "2060;", "center": "500@10", "frame": 1,
               "ephem_type": "SPK"},
  "target": 20002060,
  "name": "Chiron",
  "center": 10,
  "frame_id": 1,
  "spk_type": 21,
  "coverage": {"start_jd": 2415020.5, "end_jd": 2488070.5},
  "solution": "JPL#...", "model_pars": "...",
  "license": "NASA/JPL ...",
  "fetched_at": "2026-12-22T00:00:00Z",
  "chunks": [
    {"start_jd": 2415020.5, "stop_jd": 2451545.0,
     "file": "chunk-0001.bsp", "bytes": 123456,
     "sha256": "...", "response_sha256": "...", "query": "..."}
  ]
}
```

`solution`/`model_pars` — из текста/заголовка ответа Horizons (например,
`JPL#171`), если присутствуют; если поле отсутствует — писать `null`, не
выдумывать. Конвертация:

```bash
cargo xtask spk convert \
  --raw DEST/20002060-chiron/chunk-0001.bsp DEST/20002060-chiron/chunk-0002.bsp \
  --source-manifest DEST/20002060-chiron/manifest.json \
  --out DEST/20002060-chiron/chiron.octant
```

`--source-manifest` — новое опциональное расширение `xtask spk convert`:
объединяет provenance манифеста с автоматически собранными `sources`
(имена/размеры/SHA-256 входов) в JSON-метаданные v6; без флага работает
как раньше. Для Chiron команда выше даёт v6-контейнер с `target=20002060`,
`center=10`, `frame_id=1`, `encoding=5 (Mda)`, `validity` по фактическому
покрытию; дальше:

```rust
let ephem = Ephemeris::from_bytes(&bytes)?;
let state = ephem.state_km(Target(20002060), Center(10), jd)?;
```

### 3.2. `sb441-*` (фаза D, fetch-only)

`sb441-n16` (~615.8 MiB) и `sb441-n373s` (~936.6 MiB) — большие
вспомогательные/пертурбационные ядра NAIF, не являются данными MVP и не
входят в архив/крейт. Для них достаточно:

- добавить в `fetch-jpl-ephemeris.sh` опциональную группу
  `--small-body-perturbers` (и `--kernel sb441-n16|sb441-n373s`), с
  существующей логикой `Content-Length`/`.part`/SHA-256/`SHA256SUMS.jpl`;
  URL — соответствующий каталог NAIF `generic_kernels/spk/asteroids/`
  (проверить имя файла на сервере перед фиксацией);
- конвертировать через `xtask spk convert` в локальный v6-кэш, если тип
  сегментов поддерживается; проверить `xtask spk inspect`, добавить
  synthetic/gated тест на покрытие и размеры, но не требовать в CI;
- не использовать в рантайме до появления модели возмущений/интегратора;
  в документации прямо указать fetch-only статус и лицензию.

### 3.3. Загрузка/сборка каталога

Новый скрипт `scripts/fetch-small-body-catalog.sh`:

```text
scripts/fetch-small-body-catalog.sh \
  [--mpcorb] [--sbdb] [--all] [--dest DIR] [--force] [--no-build]
```

- `--mpcorb`: скачать актуальный `MPCORB.DAT.gz` (источник MPC), сохранить
  etag/Last-Modified/URL/SHA-256/дату в манифесте; распаковать локально;
- `--sbdb`: скачать JSON/CSV выгрузку SBDB (или выполнить query API по
  заданному списку/всему каталогу) для идентификаторов, имён, кометных
  обозначений и алиасов; сохранить сырой ответ и SHA;
- `--all` — оба источника; `--dest` по умолчанию
  `OCTANT_SMALL_BODY_CATALOG_CACHE` / `~/.cache/octant-small-bodies`;
- ничего не коммитить; проверить лицензию/атрибуцию в манифесте, при
  необходимости — подтверждение пользователя (`--accept-license`) до
  скачивания; не запускать в data-free CI;
- сборка выполняется отдельно:
  ```bash
  cargo xtask catalog build \
    --mpcorb DEST/MPCORB.DAT \
    --sbdb DEST/sbdb.json \
    --provenance DEST/manifest.json \
    --out DEST/small-bodies.octant
  ```
  `xtask catalog inspect` печатает число тел/алиасов, диапазон эпох,
  примеры разрешения Chiron; `xtask catalog verify` перечитывает контейнер
  v6 и проверяет сортировки/индексы. В фазе C это новые файлы
  `xtask/src/catalog/{mod.rs,fetch? нет — build.rs,inspect.rs}`; сеть только
  в shell-скрипте.

### 3.4. Резолвер и отсутствие сети в библиотеке

- `octant-catalog` (новый крейт) не содержит HTTP/TLS/`reqwest`/`curl`;
  вход — только байты/`DataStore`/`mmap`, как у `octant-spk`.
- Резолвер работает по предварительно отсортированным индексам
  (`key_index`, `id_index`) бинарным поиском; никаких `HashMap`, аллокаций и
  случайного порядка.
- Для `no_std` срезы строк возвращаются как `&str` после проверки UTF-8;
  ошибки — типизированные; `Catalog` не владеет памятью.
- Chiron в тестах: синтетический маленький каталог с записями Chiron
  (алиасы из источника), проверки `TargetId::Naif(20002060)`,
  `TargetId::Legacy(2002060)`, `BodyName("Chiron")`,
  `BodyName("95P/Chiron")` (если алиас присутствует), `BodyName("2060")`,
  неоднозначность, отсутствие, некорректный UTF-8/сортировка/границы.
- Полный MPCORB (миллионы тел) проверяется бенчмарком/интеграционным
  скриптом на локальной машине; в CI — только синтетический каталог и
  маленький реальный фрагмент, если лицензия позволит его коммитить (иначе
  только синтетика).

---

## 4. Оптимизации и производительность

| Область | Что реально ускоряет | Что не делать |
|---|---|---|
| SPK type 21 / MDA | Кэш последнего bracket/записи в `Workspace`; бинарный поиск по `time_tags`; общий разрешённый путь для батча; отсутствие аллокаций | Не писать новый SIMD-вычислитель в `octant-spk` (там `forbid(unsafe_code)`); короткие циклы `MAXDIM ≤ 25` не окупают AVX2-обвязку |
| Батч type 21 | Если несколько дат попадают в одну difference line — переиспользовать разобранную запись/`fc`/`wc`; при разных записях — только общий путь | Не обещать SIMD по 4 датам без бенчмарка: падение в разные записи ломает вектор |
| Каталог/резолвер | Сортированные `id_index`/`key_index`, бинарный поиск; предварительное разрешение ID в батче (`resolve_ids(&[i32])`); компактный SoA | Не строить `HashMap` и не парсить строки заново на каждый запрос; SIMD для поиска строк не нужен |
| Парсер каталога | Один линейный проход по индексам/строкам, `from_utf8` без копирования; при желании — параллельная проверка независимых колонок в `std+parallel` | Не добавлять `unsafe`/сырые указатели в новый крейт |
| Чебышёв/аналитика | Существующие AVX2/SSE4.1 ядра `octant-series` не трогать | Не расширять allowlist `unsafe` |

Бенчмарки и gates:

- существующие `crates/octant-spk/examples/bench.rs`,
  `crates/octant-tests/benches/eval.rs`, `crates/octant-tests/tests/perf.rs`
  дополняются сценариями MDA/type 21;
- новый `crates/octant-catalog/benches/resolve.rs` (критерий/`criterion` по
  правилам репозитория) — время `resolve` на синтетическом каталоге
  100k/1M записей и на фрагменте MPCORB (если доступен локально);
- перф-гейт: относительный (как существующий `MINIMUM_SPEEDUP`) и
  неблокирующий/`--ignored` для шумных CI; фиксировать baseline в
  `docs/benchmarks.md`; регрессия >10% на горячем пути `resolve`/`state` —
  повод вернуть задачу на доработку;
- `unsafe`-аудит: новые крейты `#![forbid(unsafe_code)]`; любые SIMD-идеи
  допускаются только в `crates/octant-series/src/sincos/x86.rs` (или
  существующих разрешённых файлах `octant-data`) и только после профиля.

---

## 5. Этапность и владение файлами

### Фаза A. Формат v6 и миграция существующих данных

Цель: один универсальный v6-контейнер; v5 отклоняется; существующие 6
аналитических контейнеров и архив пересобраны; инфраструктура зелёная.

| Задача | Содержимое | Владение файлами (один владелец на файл) |
|---|---|---|
| A1. Контракт `octant-data` | Заголовок v6, домен, `term_schema=9`, `BankKind`, `OCTBANK5`/`OCTNUM5`, reserved/TLV/feature-поля, отказ v5, ошибки, тесты парсера; каталог/aux пока только ID/отказ | `crates/octant-data/**` — Владелец 1 |
| A2. `xtask` и данные | Обновить `container4`, писатели, чтение v6, дамп/валидацию; перегенерировать `data/vsop87/octant`, `data/elp82b/octant`; обновить манифесты/`SHA256SUMS`; `package-data.sh` → v6 | `xtask/src/**` (кроме `spk` в фазе B), `data/**`, `scripts/package-data.sh` — Владелец 2 |
| A3. Читатели/теории | Обновить константы/контракты в `octant-vsop87`, `octant-elp2000`, `octant-elpmpp02`, `octant-planetary`, `octant-spk`, `octant-jpl`, `octant`; поправить тесты, ожидающие v5 | `crates/octant-vsop87/**`, `octant-elp2000/**`, `octant-elpmpp02/**`, `octant-planetary/**`, `octant-spk/**` (кроме MDA-правок B), `octant-jpl/**`, `octant/**` — Владелец 3 |
| A4. Fuzz/CI/доки/скрипты | Обновить corpus generator и цели под v6 (v5 — негативные семена), `verify-data.sh`, `check-crate-contents.sh` (имя архива v6), CI, все документы/README/CHANGELOG | `fuzz/**`, `scripts/verify-data.sh`, `scripts/check-crate-contents.sh`, `.github/**`, `docs/**`, `README.md`, `CHANGELOG.md` — Владелец 4 (после A1/A2; `docs/` можно начинать после заморозки контракта) |

Параллелизм: A1 и A2 нельзя писать одновременно в `crates/octant-data`/`xtask`
без согласования контракта; A3 стартует после фиксации A1 (можно параллельно
с A2, если контракт заморожен). A4 — после A1/A2/A3 по факту. Опциональный
`xtask spk rewrap-v6` — отдельная задача после A2, не блокирует.

### Фаза B. SPK type 21 и Horizons/Chiron

| Задача | Содержимое | Владение |
|---|---|---|
| B1. Разбор/запись SPK type 21 | Исправить `MAXDIM`/`DLSIZE`/каталог/`N` в `xtask/src/spk/{daf.rs,convert.rs,mod.rs,tests.rs}`, `xtask spk inspect`, `--source-manifest`, тесты синтетического DAF/SPK | `xtask/src/spk/**` — Владелец 5 |
| B2. Валидация/вычисление MDA | Строгие инварианты `OCTNUM5` encoding 5 в `octant-data/src/numeric.rs`, `octant-spk/src/{evaluate.rs,workspace.rs}`, тесты/бенчмарки MDA | `crates/octant-data/src/numeric.rs` (после A1), `crates/octant-spk/src/evaluate.rs`, `workspace.rs`, `tests/**` — Владелец 6 |
| B3. Horizons fetch/provenance | Новый `scripts/fetch-horizons-spk.sh`, манифест, retry/backoff/chunking/Chiron, документация Fair Use; проверка на реальном Chiron вручную | `scripts/fetch-horizons-spk.sh`, `scripts/convert-horizons-spk.sh` (если нужен), `docs/jpl.md`/новый doc — Владелец 7 (после B1) |
| B4. Эталоны/CI | Golden vectors Chiron (числа/запросы), env-gated тест `OCTANT_CHIRON_SPK`, бенчмарки, обновление `docs/benchmarks.md` | `crates/octant-spk/tests/**`, `crates/octant-tests/**`, `docs/benchmarks.md` — Владелец 8 (после B1/B2) |

Риски фазы B: реальный Horizons-ответ может иметь отличия в трейлере/каталоге
(проверить на настоящем Chiron перед фиксацией); Fair Use/недоступность сети;
смена решения (`JPL#171` и др.) меняет эталон; чанки на стыках; `center=10`
против `center=0` при цепочках.

### Фаза C. Каталог и резолвер

| Задача | Содержимое | Владение |
|---|---|---|
| C1. `OCTCAT1` в `octant-data` | Новый `catalog.rs`: разбор/валидация заголовка/SoA/индексов/строк, `CatalogBank`, ошибки, property/fuzz-семена; подключение в `Container::parse` для `bank_kind=3` | `crates/octant-data/src/{catalog.rs,error.rs,ids.rs,container.rs,lib.rs}`, `crates/octant-data/tests/catalog.rs` — Владелец 9 (после A1) |
| C2. Крейт `octant-catalog` | Новый крейт: `Catalog`, `SmallBody`, `TargetId`, `BodyName`, `ResolveError`, `from_bytes`/`from_store`, резолвер, `no_std`, `forbid(unsafe_code)`, unit/property-тесты, бенчмарк; регистрация в workspace | `crates/octant-catalog/**`, корневой `Cargo.toml`/`Cargo.lock` — Владелец 10 (после C1, но можно параллельно по согласованному API) |
| C3. Fetch/build каталога | `scripts/fetch-small-body-catalog.sh`; `xtask/src/catalog/{mod.rs,build.rs,inspect.rs}`, `xtask/src/main.rs` (сериализовать правку `main.rs`!), тесты сборки Chiron/синтетики | `scripts/fetch-small-body-catalog.sh`, `xtask/src/catalog/**`, `xtask/src/main.rs` — Владелец 11 (после C1/C2) |
| C4. Интеграция/доки | Фасад `octant` фича `small-bodies` (если нужно), примеры, `docs/small-bodies.md`, обновление README/licenses/THREAT_MODEL | `crates/octant/**`, `docs/**`, `README.md` — Владелец 12 (после C2) |

Риски: лицензии/объём MPCORB/SBDB; качество алиасов и дубликаты; нормализация
имён; кодировки/не-ASCII; сортировка индексов; производительность вставки
строк; отсутствие сети в тестах; случайное попадание каталога в `.crate`
(проверять `check-crate-contents.sh`).

### Фаза D. `sb441` и пертурбаторы

| Задача | Содержимое | Владение |
|---|---|---|
| D1. Fetch | Группа `--small-body-perturbers` в `scripts/fetch-jpl-ephemeris.sh`, URL/имена NAIF, манифест/`SHA256SUMS.jpl`, проверка размеров | `scripts/fetch-jpl-ephemeris.sh` — Владелец 13 (после A4) |
| D2. Конвертация/проверка | Синтетический/реальный gated тест конвертации `sb441-n16`/`sb441-n373s` в локальный v6; `xtask spk inspect`; никаких изменений библиотеки, если типы уже поддержаны | `xtask/src/spk/tests.rs`/`docs/jpl.md` — Владелец 14 (после B1/D1) |

Риски: большой объём (сотни МиБ), лицензия/хранение, бесполезность до
появления интегратора/модели возмущений; не включать в архив и не требовать в
CI.

### Фаза E. EOP/leap/PCK/звёздные каталоги

| Задача | Содержимое | Владение |
|---|---|---|
| E1. Оболочка `OCTAUX1` | Реализовать envelope в `octant-data/src/aux.rs`, регистрация `(aux_kind, aux_schema)`, TLV/feature-валидация, отказ неизвестных | `crates/octant-data/src/{aux.rs,error.rs,container.rs}` — Владелец 15 |
| E2. Первые таблицы | EOP + leap seconds (самые простые/востребованные), затем PCK orientation и звёздный каталог; отдельные крейты/модули и API, без изменения v6 | новые модули/крейты, `docs/**` — профильные владельцы |
| E3. Интеграция | Время UTC/TAI, повороты кадров, звёздные ориентиры — только после утверждения контрактов; SIMD/`unsafe` не расширять | по решению архитектора |

---

## 6. Открытые вопросы и рекомендации

1. **`OCTBANK5`/`OCTNUM5` против повторного использования magic v4.**
   Рекомендация: новые magic/версии 5 (как в таблице § 1.3). Это исключает
   случайное чтение v6-банка старым/неполным парсером и упрощает диагностику;
   размеры и раскладка не меняются.
2. **Нужен ли `xtask spk rewrap-v6`.** Рекомендация: да, но как опциональный
   инструмент после фазы A; в библиотеке — только v6-читатель. Если объём
   локальных кэшей не важен, можно обойтись перезапуском конвертеров.
3. **Лицензия/статус каталога.** Нужно юридическое решение: оставлять
   MPCORB/SBDB fetch-only или разрешить коммитить компактный подмножество
   (например, только имен/ID/алиасов без элементов). До решения — fetch-only и
   явное поле `license` в манифесте.
4. **`--source-manifest` и `fetched_at`.** Рекомендация: хранить `fetched_at`
   в sidecar-манифесте и дублировать в метаданных только при явной передаче;
   для воспроизводимых контейнеров фиксировать `SOURCE_DATE_EPOCH`, иначе
   байты будут зависеть от времени загрузки.
5. **Окно/точность Chiron.** Нужно выбрать эталонный диапазон (предложение:
   1900–2100, два 100-летних чанка) и пороги сравнения после первого прогона
   на Horizons; фиксировать `solution`/`model_pars` в манифесте, чтобы
   понимать причину изменения эталонов.
6. **EOP/leap/PCK — сейчас или позже.** Рекомендация: только зарезервировать
   `bank_kind = 4`/`OCTAUX1` и ID `service_id`; реализации не добавлять в
   фазу A. Иначе объём MVP разрастётся, а формат v6 уже позволит добавить их
   без v7.
7. **Нужны ли новые `coordinate_system`/`frame_scheme`/`time_scale`.** Сейчас
   нет: каталог хранит кадр/шкалу элементов в своём заголовке, PCK-ориентации
   в будущем используют `frame_scheme = NAIF` и произвольный `frame_id: i32`,
   EOP/leap — собственные `aux_kind`. Новые значения можно добавить позже как
   новые ID с типизированным отказом старых читателей, не меняя базовую
   раскладку v6.
8. **Судьба v5-файлов у пользователей.** Явно объявить breaking change в
   `CHANGELOG`/README; дать команду пересборки/`rewrap-v6`; не оставлять
   «тихий» fallback.

Критерий готовности архитектурной фазы: этот документ согласован, вопросы
1–8 закрыты, после чего задачи A/B/C/D/E можно дробить по владельцам из § 5
без конфликтов по файлам и без изменения контракта формата.
