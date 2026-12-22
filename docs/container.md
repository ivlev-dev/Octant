# Формат контейнера `.octant` (v6, универсальный)

Статус: поставляемый формат — `format_version = 6` с `term_schema = 9`
(`UniversalV6`). Формат v6 сохраняет 128-байтовый заголовок, 128-байтовые
записи секций, чанковое дерево целостности SHA-256 (`CHUNK_SIZE = 4 MiB`,
32-байтовые дайджесты чанков и корень с разделением домена в
`payload_sha256`) и раскладки полезной нагрузки банков; меняются версия
формата/схема/домен корня, magic/версии банков и добавляются поля расширения
(`ext_off`/`ext_len`, `required_features`) в заголовки банков. Устаревшие
версии v1..v5 отклоняются (`UnsupportedVersion { found, supported: 6 }`).
Контейнер имеет 128-байтовый заголовок, 128-байтовые записи секций и ровно
один вид банка на секцию:

- `bank_kind = 1` (**аналитический**): 192-байтовый банк `OCTBANK5`
  (`bank_version = 5`) для тригонометрических серий (VSOP87, ELP2000-82B,
  ELP/MPP02, VSOP2013/VSOP2010, TOP2013/TOP2010). Его флаги, плоскости и
  раскладка полезной нагрузки совпадают с `OCTBANK4`; изменились magic,
  версия банка (`5`), `term_schema` и поля расширения в зарезервированном
  хвосте заголовка.
- `bank_kind = 2` (**численный**): 256-байтовый банк `OCTNUM5`
  (`bank_version = 5`) для SPK-подобных численных эфемерид: сегменты
  Чебышёва (SPK types 2/3/14/20), табличные истории Лагранжа/Эрмита
  (8/9/12/13/18/19-раскрытый), MDA (1/21), Кеплер (5) и элементы (15/17).
  Преобразованные ядра JPL DE, INPOP21a, EPM2021/EPM2021H и Horizons SPK
  используют этот вид банка.
- `bank_kind = 3` (**каталог малых тел**): 256-байтовый банк `OCTCAT1`
  (`bank_version = 1`, `schema = 1`); служебная секция с `series_id = 1`,
  `bank_mode = 1`. Описан в §4.2.
- `bank_kind = 4` (**вспомогательная таблица**): 128-байтовый заголовок
  `OCTAUX1` (`bank_version = 1`) + обязательная область данных
  (`data_off`/`data_len`), опциональный TLV `OCTEXT1` и (в схеме 1 не
  используется) `aux_index`. Реализованы схемы `(aux_kind = 3, aux_schema =
  1)` — PCK-ориентация (`OCTPCK1`, углы Эйлера-Чебышёва) и `(aux_kind = 4,
  aux_schema = 1)` — звёздный каталог (`OCTSTR1`, 13 SoA-колонок и пул имён).
  Известные, но не поддержанные виды/схемы (EOP, leap seconds, иные
  `aux_schema`) отклоняются типизированно `UnsupportedAuxSchema`; неизвестный
  `aux_kind` — `UnsupportedAuxKind`. Подробно — §4.3, [`pck.md`](pck.md) и
  [`stars.md`](stars.md).

Старые контейнеры отклоняются: v1..v5, старые схемы членов и
`OCTBANK4`/`OCTNUM4` завершаются ошибкой
`DataError::UnsupportedVersion { found, supported: 6 }`,
`DataError::UnsupportedTermSchema`, `DataError::UnsupportedBankVersion` или
`DataError::UnsupportedNumericEncoding`. Запасного читателя v5 и двойного
читателя нет; `rewrap-v5` удалён, `rewrap-v6` не реализован — старые
контейнеры пересобираются конвертерами из исходных данных.

Контейнер — самоописывающий, little-endian, удобный для отображения в
память бинарный файл. Один файл представляет одну теорию или семейство
эфемерид и содержит множество секций. Секция идентифицирует одну
серию/банк ключом
`(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`.
Все многобайтовые значения little-endian. Scalar-декодеры используют
`from_le_bytes` по байтовым срезам; единственные приведения указателей — три
проверенных zero-copy-хелпера `F64Array::as_slice`, `I16Array::as_slice` и
`U16Array::as_slice` в `octant-data/src/container.rs`, которые требуют
нативный little-endian, целые элементы и выравнивание, а иначе возвращают
`None` (вызывающий откатывается к `from_le_bytes`). Эти три хелпера плюс
`octant-data/src/mmap.rs` и `octant-series/src/sincos/x86.rs` составляют
полный инвентарь `unsafe` крейтов (три файла, пять атрибутов
`#[allow(unsafe_code)]`). У инструмента сборки `xtask` есть отдельное
проверенное `#[allow(unsafe_code)]` в `xtask/src/spk/mmap.rs`.

## 1. Заголовок (128 байт)

| Смещение | Размер | Поле | Значение / смысл |
|---:|---:|---|---|
| 0 | 8 | `magic` | `OCTANT\0\0` |
| 8 | 2 | `format_version` | `6` |
| 10 | 2 | `header_len` | `128` |
| 12 | 4 | `endianness` | `0x01020304` |
| 16 | 4 | `flags` | бит 0 — есть метаданные, бит 1 — есть индекс, бит 2 — `CHUNKED_SHA256` (обязателен); остальные биты нулевые |
| 20 | 2 | `theory_id` | информационно (не проверяется универсальным парсером) |
| 22 | 2 | reserved | ноль |
| 24 | 8 | `total_len` | полная длина файла, кратная 64 |
| 32 | 8 | `section_table_offset` | `128` |
| 40 | 8 | `section_table_len` | `128 * section_count` |
| 48 | 4 | `section_count` | `> 0` |
| 52 | 4 | `required_features` | `0` в v6 (`SUPPORTED_FEATURES_V6 = 0`); ненулевое значение → `UnsupportedFeature { feature }` |
| 56 | 32 | `payload_sha256` | корневой SHA-256 по таблице дайджестов чанков (§1.1) |
| 88 | 8 | `metadata_offset` | абсолютный; `0`, если отсутствует |
| 96 | 8 | `metadata_len` | `0`, если отсутствует |
| 104 | 8 | `index_offset` | абсолютный; `0`, если отсутствует (`OCTIDX1`) |
| 112 | 8 | `index_len` | `0`, если отсутствует |
| 120 | 8 | `chunk_table_offset` | абсолютное начало таблицы дайджестов чанков (§1.1) |

Инварианты:

- `header_len == 128`, `section_table_offset == 128`,
  `section_table_len == 128 * section_count`, `section_count > 0`;
- `total_len == bytes.len()`, `total_len % 64 == 0`; любая другая
  `format_version` отклоняется с `UnsupportedVersion { found, supported: 6 }`;
- у `flags` установлен бит 2 (`CHUNKED_SHA256`) и нет неизвестных битов;
  биты 0/1 согласуются с длинами метаданных/индекса;
- `chunk_table_offset % 64 == 0`, `128 < chunk_table_offset <= total_len`;
  `hashed_len = chunk_table_offset - 128`, `chunk_count = ceil(hashed_len /
  CHUNK_SIZE) > 0`, и `total_len == align64(chunk_table_offset +
  32 * chunk_count)`; хвостовое выравнивание — нулевое и `< 64` байт;
- `required_features & !SUPPORTED_FEATURES_V6 == 0`
  (`SUPPORTED_FEATURES_V6 = 0`), иначе `DataError::UnsupportedFeature`;
- `(metadata_offset == 0) == (metadata_len == 0)`, то же правило для индекса,
  и оба флага в `flags` согласуются с длинами;
- области метаданных и индекса выровнены по 8 байтам, начинаются после
  таблицы секций и заканчиваются не позже `chunk_table_offset` (они внутри
  хешируемого содержимого); они не должны перекрываться;
- каждый банк секции выровнен по 64 байтам и лежит внутри содержимого
  `bytes[128..chunk_table_offset)`; после таблицы чанков следует только
  нулевое дополнение до границы 64 байта;
- `payload_sha256` — корень по дайджестам чанков содержимого (таблица секций,
  банки, метаданные и индекс), а не обычный SHA-256 от `bytes[128..]`.
  Внешний `SHA256SUMS` покрывает весь файл.

### 1.1 Чанковая целостность SHA-256 (`CHUNKED_SHA256`)

`CHUNK_SIZE = 4 MiB` (`4 194 304` байта), `CHUNK_DIGEST_LEN = 32` байта.

- **Содержимое:** `bytes[128..chunk_table_offset)`, длина `hashed_len > 0`.
- **Чанки:** содержимое разбивается на
  `chunk_count = ceil(hashed_len / CHUNK_SIZE)` последовательных чанков;
  каждый чанк, кроме последнего, ровно `CHUNK_SIZE` байт.
- **Таблица чанков:** по `chunk_table_offset` сразу после содержимого,
  `chunk_count × 32` байт: стандартный дайджест SHA-256 каждого чанка по
  порядку. За ней следует нулевое дополнение до
  `total_len = align64(chunk_table_offset + 32 * chunk_count)`.
- **Корневой дайджест (`payload_sha256`):** стандартный SHA-256 байтовой
  строки `b"OCTANT-V6-CHUNKED-SHA256"` (24 байта, без NUL) ‖
  `u64 LE CHUNK_SIZE` ‖ `u64 LE hashed_len` ‖ `u64 LE chunk_count` ‖ каждый
  32-байтовый дайджест чанка по порядку.
- **Валидация:** `Container::parse` всегда проверяет заголовок, размещение/
  размер таблицы чанков, нулевое хвостовое дополнение, структурную раскладку и
  смещения внутри содержимого (метаданные/индекс и каждый банк должны
  заканчиваться не позже `chunk_table_offset`). С `Verify::Payload` он
  пересчитывает каждый дайджест чанка (чанки хешируются параллельно на rayon
  при `std` + `parallel` и `chunk_count > 1`), сравнивает каждый с таблицей в
  порядке чанков и затем проверяет корень; любое несовпадение чанка или
  корня — `DataError::ChecksumMismatch { expected, actual }`. При
  `std` + `parallel` `Verify::Payload` также перекрывает хеширование со
  структурной валидацией в том же пуле, и структурная ошибка всё равно
  побеждает `ChecksumMismatch`; выбор ошибки остаётся детерминированным.
  Проверка чанков выделяет память только на многочанковом параллельном пути
  (`Vec` дайджестов по чанкам); последовательный путь (все `no_std`,
  `std` по умолчанию, одночанковые и фаззинг-входы) не выделяет память.
  `Verify::HeaderOnly` никогда не хеширует; `Container::verify_payload()`
  выполняет ту же проверку позже.
- **Зачем v6:** новая версия отделяет банки v6 (`OCTBANK5`/`OCTNUM5`,
  `OCTCAT1`) от v5, вводит домен корня `OCTANT-V6-CHUNKED-SHA256` (корни v5 и
  v6 не взаимозаменяемы) и поля расширения `ext_off`/`ext_len`/
  `required_features` в зарезервированных хвостах заголовков банков.
  Содержимое полезной нагрузки существующих аналитических/численных банков
  и раскладка секций не меняются; меняются magic/версии/схема и root-домен.
  Контейнеры v1..v5 не принимаются; v5-ридера и `rewrap-v5` нет,
  `rewrap-v6` не реализован — данные пересобираются конвертерами.

## 2. Таблица секций (128 байт на секцию)

| Смещение | Размер | Поле |
|---:|---:|---|
| 0 | 2 | `body_id` (`0..=12`; `0` только для универсальной численной цели NAIF) |
| 2 | 1 | `frame_scheme` (`0` устаревший id системы Octant, `1` id системы NAIF) |
| 3 | 1 | `coordinate_system` (`1` XYZ, `2` LBR, `3` элементы) |
| 4 | 2 | `units` (`1` а. е.+рад, `2` а. е.+рад+безразмерные, `3` км+рад, `4` угл. сек+км) |
| 6 | 1 | `time_scale` (`1` TDB, `2` TT, `3` UTC) |
| 7 | 1 | `kind` (`1..=3` аналитический; `4` Чебышёв, `5` Tabular, `6` MDA, `7` Кеплер, `8` Elements) |
| 8 | 2 | `term_schema` (`9` UniversalV6) |
| 10 | 1 | `bank_kind` (`1` аналитический `OCTBANK5`, `2` численный `OCTNUM5`, `3` каталог `OCTCAT1`, `4` служебный `OCTAUX1`) |
| 11 | 1 | `coordinate` (индекс компоненты в `coordinate_system`, с 1) |
| 12 | 4 | `frame_id: i32` (id Octant для схемы 0, id NAIF для схемы 1) |
| 16 | 8 | `validity_start: f64` (JD в `time_scale`) |
| 24 | 8 | `validity_end: f64` |
| 32 | 8 | `term_offset: u64` (абсолютный, выровнен по 64 байтам) |
| 40 | 8 | `term_len: u64` (длина банка, кратная 64) |
| 48 | 8 | `term_count: u64` (члены для аналитики, записи для численных) |
| 56 | 4 | `target: i32` (цель NAIF; `0` для аналитики) |
| 60 | 4 | `center: i32` (центр NAIF; `0` для аналитики) |
| 64 | 4 | `series_id: u32` (индекс серии внутри одного тела/пары) |
| 68 | 2 | `bank_mode: u16` (аналитический `1..=3`; численный = кодировка `1..=7`) |
| 70 | 1 | `alpha` (`t_power` `0..=20`; `0` для численных) |
| 71 | 1 | `time_unit` (`1` юлианское тысячелетие, `2` юлианский век, `3` секунды TDB после J2000) |
| 72 | 4 | `flags` (бит 0 — канонический алиас `body_id` для `target`; бит 1 — `preferred`; остальное нуль) |
| 76 | 4 | reserved (ноль) |
| 80 | 1 | `arg_count` (`0..=17`) |
| 81 | 1 | `coef_count` (`0..=6`) |
| 82 | 1 | `arg_set` (`0` пользовательский, `1..=6` каталоги) |
| 83 | 1 | `param_set` (`0..=6`) |
| 84 | 17 | `arg_ids: [u8; 17]` |
| 101 | 1 | `arg_max_power` (`0..=4`) |
| 102 | 1 | `cal_kind` (`0` нет, `1` ELP82B main) |
| 103 | 1 | `cal_count` (`0..=8`) |
| 104 | 1 | `has_period` (`0`/`1`) |
| 105 | 8 | `cal_param_ids: [u8; 8]` |
| 113 | 15 | reserved (ноль) |

Правила:

- `body_id <= 12`; `frame_scheme` равен `0` или `1` (для схемы `0` устаревший
  `frame_id` должен быть одной из известных систем Octant `1..=5`; для схемы
  `1` он должен быть ненулевым). Перечислимые идентификаторы должны быть
  известными значениями.
- `term_size` больше не существует: `term_offset`/`term_len` обязательны и
  выровнены по 64 байтам; `term_count > 0`; `term_offset + term_len` лежит
  внутри полезной нагрузки, а диапазоны секций не пересекаются и не убывают.
- `validity_start`/`validity_end` конечны и `start <= end`; `alpha <= 20`.
- Секции отсортированы по строго возрастающему ключу
  `(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`;
  полный ключ доступен как `Section::key()` и `Container::find_key`.
- **Аналитические** секции должны иметь `body_id != 0`, `target = center = 0`,
  `frame_scheme = 0`, `time_unit` 1 или 2, `kind` 2 (синус/линейный) или 3
  (косинус с несколькими аргументами), `bank_mode` 1..=3 и
  `arg_count`/`coef_count`/... согласно описанию ниже. Аналитические секции
  одного тела должны совпадать по схеме системы координат, id системы,
  системе координат, единицам, шкале времени и окну валидности (они могут
  смешивать серии, режимы банка, счётчики и виды).
- **Служебные** секции `bank_kind = 3` (каталог) и `4` (`OCTAUX1`)
  должны иметь нулевые `body_id`, `target`, `center`, `frame_scheme`,
  `frame_id`, `coordinate_system`, `coordinate`, `units`, `time_scale`,
  `time_unit`, `kind`, `alpha`, `flags` и всё аналитическое расширение
  (`arg_count`..`cal_param_ids`), `series_id != 0` (service_id: `1` —
  каталог, `2` — EOP, `3` — leap seconds, `4` — PCK orientation, `5` —
  звёздный каталог; для `OCTCAT1` допустим только `series_id = 1`,
  `bank_mode = 1`; для `OCTAUX1` — `series_id == service_id(aux_kind)` и
  `bank_mode == aux_kind`), `term_count > 0`, `term_len` кратен 64;
  `validity_start/end` конечны и упорядочены (для каталога — диапазон эпох
  элементов или `0..0`, если элементов нет; для `OCTAUX1` PCK — совпадают с
  покрытием payload в JD TDB в пределах `1e-8` суток; для `OCTAUX1` star —
  диапазон эпох `ref_epoch` записей в JD TDB в пределах `1e-8` суток). `OCTCAT1` требует
  также `bank_kind = 3`, `bank_mode = 1`, `term_schema = 9`; `OCTAUX1`
  требует `bank_kind = 4`, `term_schema = 9`.
- **Численные** секции должны иметь `coordinate_system = 1` (XYZ),
  `coordinate = 1` (банк хранит полный вектор XYZ/состояния),
  `alpha = 0`, `time_unit = 3` (секунды TDB после J2000), `bank_mode = encoding`
  (`1..=7`), численный `kind`, соответствующий кодировке, и каждое
  аналитическое поле расширения (`arg_*`, `coef_*`, `cal_*`, `param_set`,
  `arg_ids`, `cal_param_ids`, `has_period`) нулевое/пустое. `target != center`,
  и оба — произвольные `i32` (отрицательные id космических аппаратов
  разрешены). Допускается несколько банков на `(target, center)`; окна
  валидности могут различаться или перекрываться.
- `series_id` идентифицирует независимые серии. Численные контейнеры
  назначают `series_id = 0, 1, …` на `(body_id, target, center)` (например,
  комета, раскрытая в несколько банков). `preferred` (бит 1) выигрывает выбор
  банка, затем более высокий `priority` (заголовок численного банка), затем
  более высокий `series_id`.

Идентификаторы аргументов и калибровки (используются первые
`arg_count`/`cal_count` записей, остальные нулевые, дубликатов нет):

| ID | Аргумент | ID | Аргумент |
|---:|---|---:|---|
| 0 | `D` | 10 | средняя долгота Урана |
| 1 | `l'` (`lp`) | 11 | средняя долгота Нептуна |
| 2 | `l` | 12 | `ζ` (`zeta`) |
| 3 | `F` | 13 | средняя долгота Весты |
| 4 | Меркурий | 14 | средняя долгота Ириды |
| 5 | Венера | 15 | средняя долгота Бамберги |
| 6 | барицентр Земля–Луна | 16 | средняя долгота Цереры |
| 7 | Марс | 17 | средняя долгота Паллады |
| 8 | Юпитер | 18 | частота биений Юпитер–Сатурн `μ` |
| 9 | Сатурн | | |

Частные производные калибровки: `0 DELNU, 1 DELNP, 2 DELG, 3 DELE, 4 DELEP`.
`cal_count > 0` требует `cal_kind != 0`; `cal_count == 0` требует
`cal_kind == 0`.

Идентификаторы:

| Поле | Значения |
|---|---|
| `kind` | аналитический 1 косинус, 2 синус/линейный, 3 косинус с несколькими аргументами; численный 4 Чебышёв, 5 Tabular, 6 MDA, 7 Кеплер, 8 Elements |
| `bank_kind` | 1 аналитический, 2 численный, 3 каталог `OCTCAT1`, 4 служебный `OCTAUX1` |
| `time_unit` | 1 тысячелетие, 2 век, 3 секунды TDB после J2000 |
| `bank_mode` | аналитический 1 linear-shared, 2 linear-per-term, 3 multi-argument; численный 1..=7 кодировка |
| `arg_set` | 0 пользовательский, 1 ELP82B, 2 ELP/MPP02, 3 VSOP2013, 4 VSOP2010, 5 TOP2013, 6 TOP2010 |
| `param_set` | 0 по умолчанию, 1 ELP82B DE200, 2..4 ELP/MPP02 (2 LLR, 3 DE405), 5 INPOP10a, 6 массы DE405 |
| устаревший `frame_id` (схема 0) | 1 гелиоцентрическая эклиптика J2000, 2 гелиоцентрическая эклиптика даты, 3 барицентрическая эклиптика J2000, 4 геоцентрическая эклиптика J2000, 5 экваториальная ICRF/J2000 |

Система координат численного вычисления: `frame_scheme = 0`, `frame_id = 5`
(экваториальная ICRF/J2000), `units = 3` (км + рад), `time_scale = 1` (TDB).
`octant-spk` отклоняет любую другую численную систему

координат/единицы/координату/шкалу времени при построении с
`EvalError::UnsupportedFrame` или соответствующей типизированной `DataError`.

## 3. Аналитический банк `OCTBANK5` (`bank_kind = 1`)

`term_len` байт по `term_offset`; заголовок 192 байта. Раскладка, флаги,
плоскости и выравнивание идентичны `OCTBANK4`; отличаются magic, версия
(`OCTBANK5`, `bank_version = 5` по смещению 144) и использование
зарезервированного хвоста под поля расширения (`ext_off = 152`, `ext_len =
160`, `required_features = 168`; нули 146..152 и 176..192; `bank_len % 64 ==
0`). `required_features & !SUPPORTED_BANK_FEATURES_V6` должен быть нулевым
(`SUPPORTED_BANK_FEATURES_V6 = 0`), иначе `UnsupportedFeature`.

| Смещение | Размер | Поле |
|---:|---:|---|
| 0 | 8 | magic `OCTBANK5` |
| 8 | 8 | flags (`BANK_FLAGS_KNOWN = 0x1FFF`) |
| 16 | 8 | `count == term_count` |
| 24 | 8 | `args_off` (абсолютный; `0` = нет общей таблицы) |
| 32 | 8 | `args_count` (`0` = нет общей таблицы; иначе `1..=65 536`) |
| 40 | 8 | `s_off` |
| 48 | 8 | `c_off` |
| 56 | 8 | `idx_off` (`u16 × count`; `0` = нет индекса) |
| 64 | 8 | `phi0_off` (по-членный; `0` = общая таблица) |
| 72 | 8 | `phi1_off` (по-членный) |
| 80 | 8 | `a_off` (несколько аргументов: `A`) |
| 88 | 8 | `b_off` (несколько аргументов: `B`/фаза) |
| 96 | 8 | `m_off` (`i16 × arg_count × count`) |
| 104 | 8 | `coef_off` (`f64 × coef_count × count`) |
| 112 | 8 | `cal_b_off` |
| 120 | 8 | `cal_partials_off` (`f64 × cal_count × count`) |
| 128 | 8 | `period_off` |
| 136 | 8 | `bank_len == term_len` |
| 144 | 2 | `bank_version = 5` |
| 146 | 6 | reserved (ноль) |
| 152 | 8 | `ext_off` (относительно банка; `0` = нет расширения) |
| 160 | 8 | `ext_len` (кратно 8; `0` = нет расширения) |
| 168 | 8 | `required_features` (`0` в v6) |
| 176 | 16 | reserved (ноль) |

Флаги: бит 0 `LINEAR`, бит 1 `MULTI_ARG`, бит 2 `SHARED_TABLE`, бит 3
`PER_TERM_PHI`, бит 4 `HAS_COEFS`, бит 5 `HAS_CAL`, бит 6 `HAS_PERIOD`, бит 7
`ZERO_S`, бит 8 `ZERO_C`, бит 9 `ZERO_A`, бит 10 `ZERO_B`, бит 11 `ZERO_CAL_B`,
бит 12 `INTERLEAVED_SC`; биты 13..63 нулевые. Устанавливается ровно один из
`LINEAR`/`MULTI_ARG`. `bank_mode`: `1` = `LINEAR|SHARED_TABLE`,
`2` = `LINEAR|PER_TERM_PHI`, `3` = `MULTI_ARG`.

Вклад **линейного** члена `i` (умножается на `T^alpha`):

```text
F_i = phi0_k + phi1_k * T        (shared table, k = index_i)
F_i = phi0_i + phi1_i * T        (per-term phases)
value_i = S_i * sin(F_i) + C_i * cos(F_i)
```

Вклад члена **с несколькими аргументами** `i`:

```text
F_i = B_i + Σ_j m_ij * arg_j(T)
A_eff = A_i + cal.b_i + Σ_k partials_ik * Δ_k
value_i = T^alpha * A_eff * sin_or_cos(F_i)
```

`kind = 2` — синус/линейный, `kind = 3` — косинус с несколькими аргументами.

- **Линейный:** `kind = 2`. Либо `S`/`C` присутствуют, либо их флаг `ZERO_*`
  задаёт смещение `0` и убирает байты. Оба могут быть нулевыми (полностью
  нулевая секция структурно валидна). Когда оба присутствуют, они обычно
  занимают две отдельные плоскости SoA; общий линейный банк может вместо
  этого установить `INTERLEAVED_SC` (`LINEAR|SHARED_TABLE`, оба нулевых
  флага сброшены), храня одну непрерывную плоскость пар
  `[S_0, C_0, S_1, C_1, ...]` (`2 * count` `f64`, 16 Б/член) по `s_off` с
  `c_off = 0`. Флаги и плоскости нескольких аргументов отсутствуют/нулевые.
- **С несколькими аргументами:** `kind` 2 или 3, присутствует `m_off`,
  `arg_count >= 1`; флаги общих/по-членных/чередующихся/линейно-нулевых
  сброшены. `HAS_COEFS` тогда и только тогда, когда `coef_count > 0`,
  `HAS_CAL` — когда `cal_count > 0`, `HAS_PERIOD` — когда `has_period`. `A` и
  `B` обнуляются через `ZERO_A`/`ZERO_B`; при `HAS_CAL` флаг `ZERO_CAL_B`
  делает плоскость смещения логическим нулём, тогда как `cal_partials_off`
  остаётся и частные производные всё ещё применяются.

**Нулевые плоскости.** Полностью нулевая плоскость устанавливает флаг
`ZERO_*`, хранит смещение `0` и не занимает байт; она не сканируется и не
входит в проверки перекрытия, тогда как представление сообщает логическую
длину и возвращает `0.0`. Парсер требует согласованности флага/смещения
(флаг установлен ⇒ смещение `0`; флаг сброшен ⇒ ненулевое смещение с
плоскостью внутри банка). Полностью нулевые секции структурно валидны. Все
присутствующие плоскости `f64` должны быть конечными.

**Общая таблица аргументов.** `args_off` — абсолютное выровненное по 8 байтам
смещение внутри банка после 192-байтового заголовка, указывающее на
`phi0[0..n]`, затем `phi1[0..n]` (`16 * n` байт). `args_count` в
`1..=65_536` (`0` — повреждение, большее —
`DataError::BadSharedArgumentCount { found }`). Плоскость индексов по
`idx_off` хранит `count` little-endian значений `u16`, каждое `< args_count`.
Таблица **на тело**, принадлежит первой линейно-общей секции этого тела в
порядке таблицы; каждая другая линейно-общая секция того же тела должна
ссылаться на ровно ту же `(args_off, args_count)`.

**Плоскости и выравнивание.** Смещения плоскостей относительны банка,
выровнены по 8 байтам и `>= 192`; писатель выравнивает их по 64 байтам.
Плоскости не должны перекрываться; размер каждой плоскости следует из
счётчиков (`m` — `i16`, `coefs`/`partials` — `f64`, раскладка
`m[j*count + i]` / `coefs[j*count + i]`). Банк дополняется до границы
64 байта менее чем 64 нулевыми байтами; ненулевое дополнение отклоняется.
По-банковой контрольной суммы нет: внешнее дерево чанков v6 (корень
`payload_sha256` по всем дайджестам 4-MiB чанков) покрывает всю полезную
нагрузку.

Типизированные представления: `Section::schema6_bank()` → `Schema6Bank` →
`Schema6View::{Linear(LinearView), MultiArg(MultiArgView)}`,
`Section::terms_view()`. `F64Array` поддерживает непрерывную, нулевую
(`is_zero()`, логические `len`/`get`/`iter`, `as_slice() == None`, пустые
байты) и разреженную (компонента чередующейся плоскости пар,
`as_slice() == None`, `as_bytes()` — базовая плоскость пар) раскладки.
`U16Array`/`U16Iter` — zero-copy-индексы `u16` (`U32Array`/`U32Iter`
больше не существуют).

## 4. Численный банк `OCTNUM5` (`bank_kind = 2`)

`term_len` байт по `term_offset`; фиксированный 256-байтовый заголовок и
области после него. Все смещения внутри банка **относительны банка**, кроме
самого размещения областей (занятые области должны лежать после
256-байтового заголовка; все разрывы/дополнение и хвостовое дополнение банка
нулевые, а банк заканчивается на границе 64 байта, так что хвостовое
дополнение короче 64 байт). Начала областей `data_off`, `descriptor_off`,
`time_tags_off` и `aux_off` остаются выровненными по 64 байтам; `data_off` —
начало области коэффициентов/состояний (плоскости SoA остаются выровненными
по 64). Записи коэффициентов с фиксированным шагом (кодировки 1, 3 и 5)
начинаются с `data_off` (выровнено по 64), отстоят на `record_stride` байт и
требуют только 8-байтового выравнивания на запись: компактный писатель
хранит точную полезную нагрузку (`record_stride == required_bytes`, кратно 8)
без заполнения на запись. Устаревшие 64-байтово-дополненные банки
(`record_stride > required_bytes`, по-прежнему кратно 8) остаются
принимаемыми; каждый байт хвоста каждой записи
`[required_bytes..record_stride)` должен быть нулевым. Сам `record_stride`
должен быть ненулевым, кратным 8 и не меньше требуемого размера полезной
нагрузки.

| Смещение | Размер | Поле | Описание |
|---:|---:|---|---|
| 0 | 8 | magic `OCTNUM5\0` | |
| 8 | 2 | `bank_version = 5` | |
| 10 | 2 | `header_len = 256` | |
| 12 | 2 | `bank_kind = 2` | |
| 14 | 2 | `encoding` (`1..=7`) | |
| 16 | 4 | `flags` | |
| 20 | 4 | `target: i32` | |
| 24 | 4 | `center: i32` | |
| 28 | 4 | `priority: u32` | |
| 32 | 8 | `bank_len` (кратно 64, равно `term_len`) | |
| 40 | 8 | `record_count` (равно `term_count` секции, `> 0`) | |
| 48 | 8 | `data_off` (выровнено по 64, `0` если не используется) | |
| 56 | 8 | `data_len` | |
| 64 | 8 | `grid_init_sec: f64` | |
| 72 | 8 | `grid_step_sec: f64` | |
| 80 | 8 | `grid_inv_step_sec: f64` | |
| 88 | 2 | `pos_coeffs` | |
| 90 | 2 | `vel_coeffs` | |
| 92 | 2 | `component_count` | |
| 94 | 2 | `degree_or_window` | |
| 96 | 4 | `record_stride` (байты) | |
| 100 | 4 | `descriptor_stride` (`0` или `32`) | |
| 104 | 8 | `descriptor_off` (выровнено по 64) | |
| 112 | 8 | `time_tags_off` (выровнено по 64) | |
| 120 | 8 | `index_off` (выровнено по 8; опциональный блочный индекс) | |
| 128 | 8 | `index_len` | |
| 136 | 8 | `aux_off` (выровнено по 8; параметры элементов) | |
| 144 | 8 | `gm_km3_s2: f64` | |
| 152 | 8 | `dscale: f64` | |
| 160 | 8 | `tscale: f64` | |
| 168 | 8 | `ext_off` (относительно банка; `0` = нет расширения) | |
| 176 | 8 | `ext_len` (кратно 8; `0` = нет расширения) | |
| 184 | 8 | `required_features` (`0` в v6) | |
| 192 | 64 | reserved (ноль) | |

Инварианты заголовка: `target != center`; `required_features & !SUPPORTED_BANK_FEATURES_V6 == 0` (иначе `UnsupportedFeature`); `target`/`center` равны полям
секции; `section.bank_mode == encoding` и `section.kind` соответствует
`SeriesKind` кодировки; `record_count == section.term_count`; конечные `f64`
заголовка; `target != center`. Флаги (`NUMERIC_FLAGS_KNOWN = 0x1FF`):

| бит | имя | смысл |
|---:|---|---|
| 0 | `UNIFORM_GRID` | равномерная сетка `grid_init_sec`/`grid_step_sec` |
| 1 | `STORED_VELOCITY` | явные коэффициенты скорости |
| 2 | `DERIVED_VELOCITY` | скорость — производная положения |
| 3 | `LAGRANGE` | табличная интерполяция Лагранжа |
| 4 | `SPLIT_HERMITE` | разделённый 12-компонентный табличный банк Эрмита |
| 5 | `VELOCITY_ONLY` | кодировка 3 хранит только Чебышёва скорости |
| 6 | `HAS_BLOCK_INDEX` | присутствует опциональный индекс блочных максимумов |
| 7 | `NORMALIZED_KM` | масштабы кодировки 3 уже нормализованы в км |
| 8 | `LAGRANGE18` | семантика окна с усечением на границе SPKR18/SPKR19 |

Карта кодировок и валидация:

1. **`ChebUniformFixed`** (SPK type 2/3, кодировка 1) — `UNIFORM_GRID` плюс
   ровно один из `STORED_VELOCITY`/`DERIVED_VELOCITY`; `component_count = 3`;
   `pos_coeffs = k` в `1..=64`; `vel_coeffs = 0` (производная) или `k`
   (сохранённая); `record_stride = 3*k*8 + (stored?3*k*8:0)` (компактная
   точная полезная нагрузка; устаревшее `align64` с нулевым хвостом
   принимается); `data_off` указывает на `record_count` фиксированных записей
   `[x[0..k], y[0..k], z[0..k]]` (+ `[vx,vy,vz]` при сохранённой скорости),
   нулевой хвост до шага (у компактных банков отсутствует). Запись `i`
   покрывает `[grid_init + i*step, grid_init + (i+1)*step)`. Вычисление
   использует `x = (et - mid)/radius`, `mid = init + (i+0.5)*step`,
   `radius = step/2`; производная скорость — производная Чебышёва, делённая
   на `radius`. Поиск записи за O(1). Нет дескрипторов/меток/индекса/aux.
2. **`ChebTable`** (SPK type 14, кодировка 2) — из флагов только
   опциональный `HAS_BLOCK_INDEX`; `descriptor_stride = 32`, `descriptor_off`
   указывает на `record_count` отсортированных неперекрывающихся 32-байтовых
   дескрипторов: `midpoint_sec f64`, `radius_sec f64 > 0`,
   `coeff_off u64` (относителен банка, выровнен по 64), `pos_count u16`,
   `vel_count u16`, `flags u8` (бит 0 — сохранённая скорость), reserved[3]
   ноль. Записи коэффициентов — `[x][y][z]` (+ `[vx][vy][vz]` при
   сохранённой скорости), каждая выровнена по 64 байтам с нулевым хвостом.
   Опциональный блочный индекс (`index_len = ceil(record_count/64)*8`,
   выровнен по 8) хранит максимальную конечную эпоху каждого блока из
   64 записей. `data_off/data_len/time_tags_off/aux_off` нулевые.
3. **`ChebVelocity`** (SPK type 20, кодировка 3) — `UNIFORM_GRID |
   VELOCITY_ONLY` (+ опциональный `NORMALIZED_KM`); `pos_coeffs = k`
   (коэффициенты скорости, `1..=64`), `vel_coeffs = 0`, `component_count = 3`,
   `record_stride = 3*(k+1)*8` (компактная точная полезная нагрузка;
   устаревшее `align64` с нулевым хвостом принимается). Запись на компоненту
   — `[v[0..k], pos_mid]`; `dscale`/`tscale` положительны, если не задан
   `NORMALIZED_KM`. Положение — `pos_mid + integral(velocity)`, скорость —
   `Cheb(v) * scales`.
4. **`Tabular`** (SPK types 8/9/12/13/18 и раскрытый type 19, кодировка 4) —
   подмножество флагов `LAGRANGE | LAGRANGE18 | SPLIT_HERMITE |
   STORED_VELOCITY | UNIFORM_GRID | HAS_BLOCK_INDEX`. `component_count` равен
   6 (положения и скорости, либо производные положений для Эрмита) или 12
   (type 18/19 subtype 0 разделённый Эрмит: `pos[3], pos_vel[3], vel[3],
   vel_deriv[3]`; `SPLIT_HERMITE` требует 12; `LAGRANGE` и `SPLIT_HERMITE`
   взаимно исключают друг друга; `LAGRANGE18` требует неравномерной сетки и
   отсутствия разделённого Эрмита и 6 компонент). `degree_or_window`: степень
   Лагранжа `d` (`1..=64`, окно `d+1`) или окно Эрмита (`2..=128`);
   `record_count >= window`. База времени — либо равномерная сетка, либо
   `time_tags_off` с `record_count` строго возрастающими конечными метками.
   Опциональный блочный индекс хранит максимальную эпоху/метку каждого блока
   из 64 записей. Плоскости состояний — SoA с `plane_size =
   align64(record_count*8)`: плоскость `c` находится по
   `data_off + c*plane_size` и хранит компоненту `c` по всем записям (порядок
   x,y,z,vx,vy,vz; порядок из 12 компонент для разделённого Эрмита).
   Вычисление следует семантике окна/усечения SPICE
   `SPKE08/09/12/13/18/19` и `SPKR08/09/12/13/18/19`; `LAGRANGE18` выбирает
   размещение окна с усечением на границе SPKR18/19 (устанавливается для
   type 18/19 subtype 1; также используется для type 19 subtype 2 обычного
   Эрмита). Type 19 раскрывается конвертером в отдельные банки.
5. **`MDA`** (SPK types 1/21, кодировка 5) — флаги должны быть нулевыми;
   `DLSIZE = 4*MAXDIM + 11`, `MAXDIM ∈ 15..=25` (то есть `DLSIZE ∈ {71, 75,
   …, 111}`), `degree_or_window = DLSIZE`; `record_stride >= DLSIZE*8`
   (компактная точная полезная нагрузка `DLSIZE*8`; устаревшее `align64` с
   нулевым хвостом принимается); `data_off` указывает на `record_count`
   записей из `DLSIZE` сырых конечных значений `f64`; `time_tags_off`
   (выровнено по 64, нулевой разрыв после записей) хранит `record_count`
   строго возрастающих конечных эпох; дескрипторов/aux/индекса нет.
   Парсер валидирует `MdaLayout`/`mda_record`: конечность, `G[j] != 0`,
   целые `KQMAX1 ∈ 2..=MAXDIM+1`, `KQ[c] ∈ 1..=MAXDIM`, `TL`; type 21
   (`MAXDIM` 15..=25) и type 1 (`MAXDIM = 15`, `DLSIZE = 71`) разделяют один
   encoding 5; `MAXDIM` в записи не дублируется и выводится из `DLSIZE`.
   Вычислитель портирует SPICE `SPKE01/SPKE21`.
6. **`Kepler`** (SPK type 5, кодировка 6) — только флаги `UNIFORM_GRID` и/или
   `HAS_BLOCK_INDEX`; `component_count = 6` (положения+скорости, плоскости SoA
   как в tabular); `gm_km3_s2 > 0`; равномерная сетка или возрастающие
   временные метки; опциональный блочный индекс. Вычислитель портирует
   SPICE `SPKE05` — распространение двух тел двух состояний с косинусным
   весом.
7. **`Elements`** (SPK types 15/17, кодировка 7) — флаги должны быть
   нулевыми; `component_count = 17` (type 15 прецессирующая коника) или `12`
   (type 17 эквинокциальные); `record_count = 1`; `aux_off` указывает на
   `component_count` конечных параметров `f64`; все остальные области
   отсутствуют. Нужны `sin`/`cos`/`sqrt`/`cbrt`: доступны с `std` (или фичей
   `libm`); без любого из них вычислитель возвращает
   `EvalError::UnsupportedEncoding { encoding: 7 }`. Вычислитель портирует
   SPICE `SPKE15/SPKE17`.

Неподдерживаемые типы SPK отклоняются конвертером типизированным сообщением
`UnsupportedSpkType`: 4, 6, 7, 10 (TLE/SGP4), 16 и неизвестные типы.
Кодировки 1..=6 вычисляются без `libm`.

## 4.1. TLV-расширение `OCTEXT1`

Каждый заголовок банка v6 (`OCTBANK5`, `OCTNUM5`, `OCTCAT1`, `OCTAUX1`)
содержит
`(ext_off, ext_len)` — банк-относительные смещение и длину необязательного
блока расширения. Если оба равны нулю, расширения нет; иначе `ext_off` и
`ext_len` кратны 8, `ext_len >= 16`, область лежит внутри банка после
заголовка и не пересекает плоскости/таблицы/данные/индекс/aux/хвост; все
разрывы и хвост банка должны быть нулевыми. Расширение входит в реестр
диапазонов банка (перекрытия и ненулевые промежутки отклоняются
`CorruptSection`/`CorruptExtension`).

```text
magic = "OCTEXT1\0" (8)
version = 1 (u16)
entry_count (u16)
reserved = 0 (u32)
затем entry_count записей:
  tag: u16, flags: u16 (бит 0 = CRITICAL; остальные нулевые),
  len: u32, value: [u8; len], нулевой padding до 8 байт
```

Теги строго возрастают; неизвестный необязательный тег пропускается;
неизвестный тег с `CRITICAL` отклоняется `DataError::UnsupportedExtensionTag
{ tag }`; неподдерживаемая версия блока (`version != 1`) —
`UnsupportedBankVersion`; битые флаги/длины/порядок/невыровненное или
ненулевое дополнение — `CorruptExtension`. Парсер не выделяет память и не
паникует на произвольных байтах. Сейчас ни один писатель не обязан создавать
`OCTEXT1`; провенанс дублируется в метаданных/манифестах.

## 4.2. Каталог малых тел `OCTCAT1` (`bank_kind = 3`)

Каталог хранится в отдельном fetch-only контейнере `small-bodies.octant`
(`format_version = 6`, `term_schema = 9`) как одна служебная секция
`bank_kind = 3`, `series_id = 1`, `bank_mode = 1`; банк — 256-байтовый
`OCTCAT1\0` (`bank_version = 1`, `schema = 1`, смещение 14). Заголовок:
`flags` (16; бит 0 `HAS_ELEMENTS`), `entry_count` (20 u32), `key_count`
(24), `id_count` (28), `bank_len` (32 u64), `entry_off/len` (40/48),
`key_index_off/len` (56/64), `id_index_off/len` (72/80), `string_off/len`
(88/96), `elements_frame_scheme = 1` (104, NAIF),
`elements_time_scale = 2` (105, TT), reserved u16 = 0 (106),
`elements_frame_id = 17` (108, ECLIPJ2000), reserved u32 = 0 (112/116),
`ext_off` (120), `ext_len` (128), `required_features` (136; нулевой),
нули 144..256. `entry_count` в `1..=10 000 000`, `key_count`/`id_count` в
`0..=50 000 000`, строки ≤ 4096 Б.

- SoA-блок записей выровнен по 64 байтам: `20*N` байт колонок `spk_id i32`,
  `legacy_id i32`, `orbit_class u8` (`0..=5`), `condition_code u8` (`0..=9`
  или `255`), `flags u8` (бит 0 — элементы валидны, бит 1 — есть имя),
  `reserved u8`, `name_off u32`, `name_len u16`, `reserved u16`, затем
  выравнивание до 8; при `HAS_ELEMENTS` далее восемь колонок `f64[N]`
  (`epoch_jd_tt`, `semi_major_axis_au`, `eccentricity`, `inclination_rad`,
  `ascending_node_rad`, `arg_periapsis_rad`, `mean_anomaly_rad`,
  `mean_motion_rad_day`), все конечны, `eccentricity >= 0`.
- key-index (16 Б: `key_off u32`, `key_len u16`, `key_kind u8` (`0` имя, `1`
  обозначение, `2` packed MPC, `3` алиас), `priority u8`, `body_index u32`,
  `reserved u32`) строго отсортирован по `(нормализованный ключ, body_index,
  key_kind)`; id-index (16 Б: `id i32`, `body_index u32`, `id_kind u8` (`0`
  первичный SPK, `1` устаревший SPK, `2` MPC, `3` прочее), `priority u8`,
  `reserved u16`) — по `(id, body_index, id_kind)`.
- Строковый пул — UTF-8 без управляющих символов (`< 0x20`, `0x7f`);
  ключи нормализованы (ASCII lowercase, обрезка/схлопывание ASCII-пробелов,
  не-ASCII сохраняется). Все блоки не пересекаются, выровнены и разделены
  нулевыми промежутками/хвостом; расширение `OCTEXT1` допустимо.

Типизированные представления: `octant_data::CatalogBank::parse/from_section`
(нулевое копирование, без аллокаций/`unsafe`) и крейт `octant-catalog`
(`Catalog`, `SmallBody`, `Elements`, `Lookup`, `TargetId`, `BodyName`,
`ResolveError`). Подробное описание API, сборки и ограничений —
[`small-bodies.md`](small-bodies.md).

## 4.3. Вспомогательный банк `OCTAUX1` (`bank_kind = 4`)

Реализованы две схемы: **PCK orientation** (`aux_kind = 3`,
`aux_schema = 1`, payload `OCTPCK1`) и **звёздный каталог** (`aux_kind = 4`,
`aux_schema = 1`, payload `OCTSTR1`):

| Поле | Значение |
|---|---|
| `bank_kind` | `4` |
| `bank_version` | `1` |
| `aux_kind` (`AuxKind`) | `1` EOP, `2` LeapSeconds, `3` PckOrientation, `4` StarCatalog; поддерживаются `3` и `4` |
| `service_id` (`section.series_id`) | `2` EOP, `3` LeapSeconds, `4` PCK orientation, `5` StarCatalog (каталог — `1`) |
| `section.bank_mode` | равен `aux_kind` (`3` для PCK, `4` для звёздного каталога) |
| `aux_schema` | `1` — Chebyshev Euler angles (`OCTPCK1`) для `aux_kind = 3`; `1` — ICRS astrometry SoA (`OCTSTR1`) для `aux_kind = 4`; иное значение и любые схемы EOP/leap → `UnsupportedAuxSchema` |

Заголовок `OCTAUX1` — 128 байт, little-endian: magic `OCTAUX1\0` (0..8),
`bank_version = 1` (8), `header_len = 128` (10), `bank_kind = 4` (12),
`aux_kind` (14), `aux_schema` (16), `flags = 0` (18), `row_count` (`u32`,
20), `bank_len` (`u64`, 24), `data_off`/`data_len` (`u64`, 32/40),
`aux_index_off`/`aux_index_len` (48/56), `ext_off`/`ext_len` (64/72),
`required_features` (`u64`, 80), `reserved` 40 Б (88..128, нули).

Инварианты: `row_count == section.term_count > 0`; `bank_len ==
section.term_len == bank.len()`, кратно 64; `data_off >= 128` выровнен по 8
(писатель — по 64), `data_len > 0`; области данных/индекса/расширения не
пересекаются, лежат внутри банка, промежутки и хвост нулевые; `aux_index` в
схеме 1 должен отсутствовать (`0/0`); `required_features &
!SUPPORTED_BANK_FEATURES_V6 == 0` (иначе `UnsupportedFeature`); `flags &
!AUX_FLAGS_KNOWN == 0` (`AUX_FLAGS_KNOWN = 0`, иначе `BadBankFlags`);
`ext` валидируется как `OCTEXT1` (неизвестный критический тег →
`UnsupportedExtensionTag`). Неизвестный `aux_kind` → `UnsupportedAuxKind`;
известный, но с иной схемой → `UnsupportedAuxSchema`; структурные ошибки —
`CorruptAuxBank`; `NaN`/`±Inf` в payload-полях — `NonFiniteAuxValue { aux_kind,
row, field }`. Коды `field` зависят от `aux_kind`: для PCK (`3`) — `0/1` —
`coverage_start_et`/`coverage_end_et`, `2–4` — `start_et`/`end_et`/
`interval_et`, `5–7` — коэффициенты `phi`/`theta`/`psi`; для звёздного
каталога (`4`) — `0` RA, `1` Dec, `2` `pm_ra_cosdec`, `3` `pm_dec`, `4`
parallax, `5` RV, `6` `ref_epoch_sec`, `7/8` `epoch_min/max_sec` заголовка
(`row = 0` для полей заголовка).

Для `(aux_kind = 3, aux_schema = 1)` область данных — payload `OCTPCK1`:

- заголовок 128 байт: `OCTPCK1\0`, `payload_version = 1` (8),
  `header_len = 128` (10), `flags = 0` (`u32`, 12), `representation = 1`
  (16), `angle_convention = 1` (18), `time_scale = 1` (20), `angle_unit = 1`
  (22), `segment_count` (`u32`, 24), `total_records` (`u32`, 28),
  `coverage_start_et`/`coverage_end_et` (`f64`, 32/40),
  `descriptors_off/len` (48/56), `records_off/len` (64/72), `reserved`
  80..128 (нули);
- `segment_count ∈ 1..=MAX_PCK_SEGMENTS (65 536)`, `total_records ∈
  1..=MAX_RECORDS_PER_BANK (10 000 000)`, покрытие равно `min(start_et)`/
  `max(end_et)` дескрипторов побитово, `data_len == records_off +
  records_len`;
- дескриптор 64 Б: `body_id i32` (0), `frame_class_id i32` (4),
  `base_frame_id i32` (8), `base_frame_scheme u8 = 1` (12), `flags u8 = 0`
  (13), `reserved u16` (14), `start_et f64` (16), `end_et f64` (24),
  `interval_et f64 > 0` (32), `records_off u64` (40), `record_count u32 > 0`
  (48), `degree u16 <= MAX_PCK_DEGREE (32)` (52), `reserved u16` (54),
  `reserved u64` (56); все `body_id`/`frame_class_id`/`base_frame_id != 0`;
- сегменты упорядочены по `(frame_class_id, start_et)`: при равном классе
  совпадают `body_id`, `base_frame_id`, `base_frame_scheme`, а
  `prev.end_et <= next.start_et` (стык разрешён, перекрытие запрещено;
  зазоры допустимы). Записи хранятся в порядке дескрипторов, каждая запись
  начинается с выравнивания по 64 Б, промежутки нулевые, последняя
  заканчивается ровно на границе `data_len`; все `|ET| <= MAX_ABS_EPOCH_ET
  (1e14)` с и конечны;
- запись: `3·(degree + 1)` `f64` — `[phi[0..=D], theta[0..=D],
  psi[0..=D]]`, радианы; `u = (ET − mid_i)/(interval_et/2)`,
  `mid_i = start_et + (i + 0.5)·interval_et`; конвенция `R = Rz(psi) · Rx(theta)
  · Rz(phi)`, `phi = RA + π/2`, `theta = π/2 − DEC`, `psi = W`; рантайм
  поддерживает только `base_frame_id = 1` (иное — `UnsupportedBaseFrame`).

API: `AuxKind::{Eop, LeapSeconds, PckOrientation, StarCatalog}` (`id`,
`from_id`, `service_id`), константы `AUX_KIND_*`, `AUX_SCHEMA_*`,
`PCK_*`, лимиты `MAX_PCK_SEGMENTS`, `MAX_PCK_DEGREE`, `MAX_ABS_EPOCH_ET`,
`MAX_RECORDS_PER_BANK`; `AuxBank::{from_section, kind, aux_kind, schema,
flags, row_count, bank_len, data, aux_index, extension, raw_bytes,
pck_orientation}`; `PckBank::{parse, segment_count, total_records,
coverage_et, segment, segments, raw_bytes}`; `PckSegment` — геттеры
дескриптора, `coefficients(record, angle)`, `coefficient(record, angle, k)`.
Секция и контейнер дают `Section::aux_bank`, `Section::pck_bank`,
`Container::aux_bank(index)`, `Container::pck_bank(index)`, `TermView::Aux`.
`Container::parse` валидирует `OCTAUX1` нетерпеливо (как `OCTCAT1`);
`OCTCAT1` не изменён. Формат/конвертер/рантайм и ограничения PCK —
[`pck.md`](pck.md) и [`design/pck-aux.md`](design/pck-aux.md).

### 4.3.1. Payload `OCTSTR1` (`aux_kind = 4`, `aux_schema = 1`)

Звёздный каталог использует ту же оболочку `OCTAUX1` (`aux_kind = 4`,
`aux_schema = 1`, `service_id = 5`, `bank_mode = 4`, `aux_index = 0/0`,
`flags = 0`, `required_features = 0`). Payload — 128-байтовый заголовок
`OCTSTR1\0` (`payload_version = 1`, `header_len = 128`, `flags = 0`,
`representation = frame = time_scale = epoch_encoding = 1`,
`entry_count ∈ 1..=10 000 000`, `astrometry_off = 128`, `astrometry_len`,
`name_pool_off/len`, `epoch_min/max` split-TDB day i32 + sec f64, `reserved`
88..128 = 0). За ним идут 13 SoA-колонок, каждая выровнена на 8 Б, блок
дополнен нулями до кратности 64 Б, затем опциональный канонический UTF-8 пул
имён:

| # | Колонка | Тип | Единицы/флаги |
|---:|---|---|---|
| 0 | `source_id` | `u64` | HIP или Gaia id, `> 0`, строго возрастает (бинарный поиск) |
| 1 | `ra_rad` | `f64` | ICRS, `[0, 2π)` |
| 2 | `dec_rad` | `f64` | `[-π/2, π/2]` |
| 3 | `pm_ra_cosdec_rad_per_year` | `f64` | `μ_α* = cosδ·dα/dt`, рад/год |
| 4 | `pm_dec_rad_per_year` | `f64` | `μ_δ`, рад/год |
| 5 | `parallax_arcsec` | `f64` | угл. сек; отрицательный/нулевой допустим |
| 6 | `radial_velocity_km_per_s` | `f64` | км/с; при `HAS_RV = 0` ровно `0.0` |
| 7 | `ref_epoch_day_tdb` | `i32` | день от 2000-01-01 (MJD 51544) |
| 8 | `ref_epoch_sec_tdb` | `f64` | `[0, 86 400)` |
| 9 | `flags` | `u8` | `0x01` `HAS_RV`, `0x02` `HAS_NAME`, `0x0C` catalog kind (`0` other, `1` Hipparcos, `2` Gaia, `3` запрещено) |
| 10 | `name_off` | `u32` | смещение в пуле (`0` без имени) |
| 11 | `name_len` | `u16` | `0` или `1..=256` UTF-8 без управляющих символов |
| 12 | `reserved_u16` | `u16` | `0` |

Лимиты: `MAX_STAR_ENTRIES = 10_000_000`, `MAX_STAR_NAME_LEN = 256`,
`MAX_STAR_NAME_POOL_BYTES = 64 МиБ`, `|pm| <= 1e-3` рад/год,
`|parallax| <= 1e4` угл. сек, `|rv| <= 1e5` км/с. Секция хранит
`validity_start/end` как диапазон `ref_epoch` записей в JD TDB (сверка в
пределах `1e-8` суток). API: `StarCatalogBank::{parse, len, is_empty,
entry_count, get, iter, source_id, find_index, find_by_source_id,
epoch_bounds, raw_bytes, name_pool}`, `StarRecord`, `StarEpoch`, `Stars`;
`AuxBank::star_catalog`, `Section::star_catalog`, `Container::star_catalog`.
Контейнер с этим банком (обычно `stars.octant`, имя в
`ALLOWED_FILE_NAMES`) читается `octant-stars` (`StarCatalog`, `File`);
полный формат, ошибки и ограничения — [`stars.md`](stars.md) и
[`design/star-catalog.md`](design/star-catalog.md).

## 5. Опциональный индекс контейнера `OCTIDX1`

Blob индекса ссылается из заголовка через `index_offset`/`index_len` и бит 1
флага заголовка; он лежит внутри хешируемого содержимого и покрыт деревом
чанков v6. Раскладка:

- 64-байтовый заголовок: magic `OCTIDX1\0` (8), версия `1` (u16 по 8), длина
  заголовка `64` (u16 по 10), reserved 0 (u32 по 12), `pair_count` (u32 по
  16), `edge_count` (u32 по 20), `pairs_offset u64` (24), `pairs_len u64`
  (32), `edges_offset u64` (40), `edges_len u64` (48), reserved ноль
  (u64 по 56).
- `pair_count` × 32-байтовых записей пар: `target i32`, `center i32`,
  `section_start u32`, `section_count u32`, `edge_start u32`, `edge_count u32`,
  `reserved u64 = 0`. Пары отсортированы строго по возрастанию
  `(target, center)` и ссылаются на непрерывный непустой участок секций с
  соответствующими target/center.
- `edge_count` × 16-байтовых записей рёбер: `target i32`, `center i32`,
  `pair_index u32`, `reserved u32 = 0`. Рёбра ссылаются на валидную запись
  пары с соответствующими target/center.

Все смещения внутри индекса относительны начала индекса и выровнены по 8
байтам, когда непусты; таблицы вне диапазона/перекрывающиеся, ненулевое
дополнение или некорректные ссылки отклоняются как
`DataError::CorruptIndex`/`InvalidIndex`. Индекс даёт поиск интервала за
O(log pairs) для контейнеров с множеством банков на пару (например, десятки
тысяч историй космических аппаратов с небольшими банками). `Container::index()`
возвращает `Option<ContainerIndex>`, `Section::find_key`/`sections_for_pair`
остаются доступными.

## 6. Метаданные и происхождение конвертера

Опциональный blob метаданных для `octant-data` — непрозрачные байты
(`Container::metadata()` возвращает `Option<&[u8]>`). `xtask spk convert`
пишет компактный UTF-8 JSON blob, содержащий:
format/generator/container/format_version/term_schema/theory_id/bank_magic/bank_version,
каноническую систему координат (`frame_scheme`, `frame_id`), единицы/шкалу
времени, `input_segments`, `skipped_segments`, `sources` (имя, байты, SHA-256
каждого входного SPK), пропущенные сегменты (`skipped`: target, center,
frame_id), и по банку `body_id`, `series_id`, `target`, `center`, `encoding`,
`kind`, `priority`, `records`, `spk_type`/`spk_types` и
`original_frame`/`original_frames`, `validity_start_jd`/`validity_end_jd`,
`term_offset`/`term_len`. Метаданные — только происхождение; вычислителю они не
нужны. Аналитические контейнеры сейчас не пишут метаданные; их
`manifest.toml` — источник происхождения и вспомогательное средство инспекции.

## 7. Конвертация SPK, системы координат и происхождение данных

`cargo xtask spk convert --raw <spk|dir>... --out <file.octant>` (псевдоним
`cargo xtask jpl convert`) потоково преобразует один или несколько файлов
DAF/SPK в численный контейнер v6 с опциональным `--source-manifest FILE`
(JSON-манифест Horizons, поля `target/center/frame_id/spk_type/solution/
model_pars/coverage/SHA-256` переносятся в метаданные; несовпадение
заявленных target/center/frame/type отклоняется):

- Читатель DAF/SPK поддерживает little- и big-endian файлы (`ND=2, NI=6`),
  SPK types 1, 2, 3, 5, 8, 9, 12, 13, 14, 15, 17, 18, 19, 20, 21; смешанные
  типы в одном ядре поддерживаются; type 19 раскрывается в отдельные банки;
  types 4/6/7/10/16/неизвестный возвращают `UnsupportedSpkType`. Type 21
  разбирает трейлер (`MAXDIM` 15..=25, `DLSIZE = 4*MAXDIM + 11`, `N`,
  `floor(N/100)` каталог) и пишет encoding 5 компактным шагом `DLSIZE*8`;
  `xtask spk inspect` печатает `MAXDIM`/`DLSIZE`/`N`/покрытие.
- Проход 1 читает каталог сводок DAF и планирует банки без загрузки всего
  файла; проход 2 потоково записывает принудительно преобразованные
  коэффициенты/записи в вывод. Входы отображаются в память только для чтения.
  Записи/банки объединяются по `(target, center)` для совместимых
  раскладок/равномерных сеток (`BTreeMap`, O(n log n)), более поздние входы
  имеют более высокий приоритет; разрешение перекрытий следует приоритету
  ядер SPICE и полуоткрытым интервалам записей (равные смежные конечные
  точки допустимы). Вывод пишется во временный файл с инкрементальным
  чанковым SHA-256 (на каждый 4-MiB чанк, SHA-NI через закреплённый
  `sha2 = "=0.10.9"`) и атомарно переименовывается; потоковый `PayloadWriter`
  хеширует каждый 4-MiB чанк за один проход во время записи (без
  дополнительного прохода), затем дописывает таблицу чанков, нулевое
  дополнение и корневой дайджест. SHA-256 входа вычисляется в фоновых
  ограниченных потоках. RAM — O(banks + небольшие буферы), независимо от
  многогигабайтного размера входа. DE441 (в исторической базе v5 — с теми же
  3 130 220 992 Б содержимого, что компактная раскладка v4, плюс 747 чанков
  × 32 Б + дополнение = +23 936 Б, 16 секций; 3 374 421 632 Б в прежней
  64-байтово-дополненной раскладке) преобразуется с MaxRSS ~3,26 ГБ (включая
  отображённые страницы входа). С SHA-NI и чанковым хешированием команда
  `spk convert` теперь занимает 6,318 с для DE441 (было 44,414 с, 7,03×),
  0,290 с для DE440 (1,832 → 0,290 с, 6,32×) и 0,129 с для DE440s
  (0,691 → 0,129 с, 5,35×); исторический `rewrap-v5` занимал 9,04 с для DE441
  и меньше для меньших ядер (см. `benchmarks.md`); в v6 `rewrap` не
  реализован, конвертер пишет v6.
- Принимаются системы координат: NAIF `1` (тождественная), `17` ECLIPJ2000
  (поворот X `84 381.448″`), `1 900 017` ECLIPJ2000_DE405 (поворот X
  `84 381.412″`) и пользовательская
  `--fixed-frame ID:identity|rotx|roty|rotz:ARCSEC`; повороты применяются к
  коэффициентам/состояниям (для type 17 поворачивается полюсная RA/Dec); MDA
  с нетождественным поворотом отклоняется с `UnsupportedFrameRotation`.
  Динамические или связанные с телом системы (например, `10014`, `10081`,
  `-76000`) отклоняются типизированной `UnsupportedDynamicFrame`, если не
  передан `--skip-unsupported-frames` (пропущенные сегменты записываются в
  метаданные).
- Выходные секции используют каноническую систему `frame_scheme = 0`,
  `frame_id = 5` (экваториальная ICRF/J2000), XYZ, км/км/с, секунды TDB после
  J2000, и `body_id = 0` для универсальных целей без канонического id тела
  Octant.
- `scripts/fetch-horizons-spk.sh` — отдельный скрипт для SPK малых тел из JPL
  Horizons (последовательные запросы ≤ 200 лет, кэш/retry/`manifest.json`);
  он не смешивается с `fetch-jpl-ephemeris.sh`. Подробности, формат манифеста,
  команда Chiron и ограничения Fair Use — [`small-bodies.md`](small-bodies.md).
  Каталог малых тел собирается отдельно: `cargo xtask catalog build --mpcorb
  FILE --sbdb FILE --provenance FILE --out FILE`, проверяется
  `catalog verify --in FILE`, инспектируется `catalog inspect --in FILE
  [--resolve QUERY]`.

## 8. Валидация

`Container::parse(bytes, verify)` проверяет по порядку:

1. минимальную длину 128, magic, `format_version = 6`, маркер порядка байтов,
   `header_len = 128`, флаги заголовка (бит 2 `CHUNKED_SHA256` обязателен,
   неизвестные биты нулевые), `required_features = 0` и зарезервированные
   поля, `total_len % 64 == 0`,
   выравнивание/границы `chunk_table_offset`, связь
   `chunk_count`/`total_len` и нулевое хвостовое дополнение, границы/смещения
   `section_table`, `section_count > 0`, наличие/выравнивание/перекрытие/
   вхождение метаданных/индекса внутри содержимого (`< chunk_table_offset`);
2. каждую секцию: enum'ы, `body_id`, схему/id системы координат, границу
   координаты, alpha, конечную упорядоченную валидность, `term_count > 0`,
   выровненный по 64 `term_offset` и кратный 64 `term_len`, границы/перекрытие
   полезной нагрузки; аналитические поля расширения и режим/вид банка;
   численные поля расширения все нулевые и `target != center`,
   `bank_mode == encoding`, `kind` соответствует кодировке; служебные секции
   `bank_kind = 3/4` — все служебные поля/расширение нулевые, `series_id != 0`
   (каталог — `series_id = 1`, `bank_mode = 1`; `OCTAUX1` —
   `bank_mode == aux_kind`, `series_id == service_id(aux_kind)`); полная
   валидация `CatalogBank`/`AuxBank` (включая `OCTPCK1` для `aux_kind = 3`
   и `OCTSTR1` для `aux_kind = 4`, `aux_schema = 1`) выполняется здесь же;
3. байты банков: заголовок/флаги/плоскости/инварианты нулевой плоскости
   `OCTBANK5`, правила чередующегося `SC`, владение/равенство общей таблицы,
   `args_count` 1..=65 536, индексы `u16`, конечные `f64`, нулевое хвостовое
   дополнение; или заголовок/флаги/шаги записей/таблицу дескрипторов/
   временные метки/блочный индекс/aux параметры/конечные плоскости/инварианты
   кодировок `OCTNUM5` (`MdaLayout`, `MAXDIM` 15..=25, `KQ`/`G`),
   `OCTCAT1` (заголовок/SoA/строки/отсортированные индексы), `OCTAUX1`
   (`OCTAUX1`/`OCTPCK1`: заголовки, ID службы, раскладка, дескрипторы,
   покрытие, конечность коэффициентов, порядок/неперекрытие сегментов,
   `section.validity` против покрытия; `OCTAUX1`/`OCTSTR1`: заголовок,
   13 SoA-колонок, выравнивание/нулевые промежутки, сортировка и диапазоны
   `source_id`, флаги, имена/UTF-8/пул, `epoch_min/max` и `section.validity`),
   строго возрастающие неперекрывающиеся дескрипторы или временные метки,
   нулевые разрывы/дополнение; проверка `OCTEXT1` (`required_features = 0`,
   неизвестный критический тег → `UnsupportedExtensionTag`);
4. отсортированные строго возрастающие ключи секций, согласованность
   аналитики по телам (система/координата/единицы/шкала времени/валидность),
   непересечение диапазонов членов в порядке таблицы, валидацию blob индекса;
5. дерево чанков при `Verify::Payload`: каждый дайджест 4-MiB чанка против
   таблицы чанков и корень с разделением домена против `payload_sha256`
   (несовпадение → `DataError::ChecksumMismatch { expected, actual }`). При
   `std` + `parallel` с более чем одним чанком чанки хешируются конкурентно на
   rayon, затем дайджесты и корень проверяются/свёртываются в порядке чанков,
   а структурная валидация выполняется параллельно через `rayon::join`;
   структурные ошибки побеждают ошибки контрольной суммы, совпадая с
   последовательным порядком.

Вся арифметика проверяемая (`checked_add`, `checked_mul`, `try_from`), к
срезам обращаются через `get(..)`, а некорректный вход даёт типизированную
`DataError`, никогда панику. Варианты `DataError` включают `InvalidMagic`,
`UnsupportedVersion`, `UnsupportedEndianness`, `InvalidHeader`,
`InvalidSection`, `CorruptSection`, `UnsupportedTermSchema`,
`UnsupportedBankVersion`, `UnsupportedBankKind`, `UnsupportedNumericEncoding`,
`UnsupportedFrameScheme`, `UnsupportedFrame`, `UnsupportedCoordinateSystem`,
`UnsupportedUnits`, `UnsupportedTimeScale`, `UnsupportedSeriesKind`,
`BadBankFlags`, `BadBankMode`, `BadTimeUnit`, `BadCoordinate`,
`BadArgumentCount`, `BadSharedArgumentCount`, `BadArgumentId`,
`BadArgumentPower`, `DuplicateArgument`, `BadCoefficientCount`,
`BadCalibrationCount`, `BadCalibrationParameter`, `UnsupportedCalibrationKind`,
`UnsupportedArgSet`, `UnsupportedParamSet`, `InvalidIndex`, `CorruptIndex`,
`SectionOverlap`, `Unaligned`, `ChecksumMismatch`, `MissingTheory`,
`MissingBody`, `InconsistentValidity`, `InvalidValidity`,
`TheoryWindowMismatch`, `NonFiniteTerm`, `UnsupportedAuxKind`,
`UnsupportedAuxSchema`, `CorruptAuxBank`, `NonFiniteAuxValue`.

**Последовательный и параллельный пути.** Валидация не выделяет память и
последовательна во всех сборках `no_std`, в `std` по умолчанию без
`parallel`, и для контейнеров ниже порога. При `std` + `parallel` контейнеры
с `bytes.len() >= 2 MiB` **и** `section_count >= 2` выполняют независимые
проверки по секциям в пуле rayon (покрывая аналитические и численные банки);
результаты собираются в порядке таблицы, а межсекционные проверки (перекрытие
диапазонов членов, владение/равенство общей таблицы, порядок ключей,
метаданные по телам) остаются последовательными, поэтому сообщённая ошибка —
первая, которую бы встретил последовательный цикл. Когда у контейнера меньше
секций, чем вдвое больше рабочих потоков (несколько очень больших секций),
большие банки численных записей `ChebUniformFixed`, `ChebVelocity`, `MDA` и
SoA `Tabular` размером не менее 1 МиБ дополнительно разбиваются на чанки по
пулу (`validate_record_payloads_parallel` /
`validate_finite_region_parallel`, только при более чем одном рабочем
потоке); сбой детерминированно сообщает наименьшее смещение сбойного байта
как `CorruptSection`, совпадая с последовательным приоритетом. Малые,
последовательные, `no_std` и фаззинг-входы сохраняют последовательный цикл
без выделений памяти; `all_finite_slice` остаётся авто-векторизуемой
проверкой по 8 элементов. `Verify::Payload` перекрывает хеширование чанков
со структурной валидацией через `rayon::join`; структурная ошибка всё равно
побеждает `ChecksumMismatch`. Сама проверка чанков хеширует многочанковые
полезные нагрузки конкурентно (результаты сводятся в порядке чанков,
детерминированно); одночанковые и последовательные сборки хешируют по
порядку без выделений памяти. На этом пути хешер полезной нагрузки — крейт
`sha2` с закреплённой версией (`=0.10.9`, SHA-NI во время выполнения на
x86/x86-64, переносимый запасной вариант; без фичи `asm`). Параллельный путь
выделяет небольшой вектор результатов по секциям (~42 КиБ для VSOP2013),
ограниченный результат по чанкам (`≤ 4 × потоков`), дайджесты по чанкам для
многочанковой верификации и инициализирует глобальный пул rayon при первом
использовании (физические ядра, если нет
`RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS` или пула приложения); сам
`Container` не владеет динамической памятью. Небольшие контейнеры
VSOP87/ELP82B остаются ниже 2 МиБ и на последовательном пути (один 4-MiB
чанк каждый, +32 Б таблица чанков +32 Б дополнение = +64 Б на файл).

## 9. Поставляемые аналитические экземпляры

### VSOP87

- `format_version = 6`, `term_schema = 9`, `OCTBANK5` (`bank_version = 5`),
  `bank_kind = 1`, `time_unit = 1`, `bank_mode = 2`
  (`LINEAR|PER_TERM_PHI|ZERO_S`): три сохранённые плоскости `f64` (`C`,
  `phi0`, `phi1`); `S` — логическая нулевая плоскость без байтов. Секция
  `kind = 2`, `alpha = 0..=5`, `series_id = 0`.
- Отображение членов: `S = 0` (опущен через `ZERO_S`), `C = A` (пересчитанное
  `sqrt(S² + K²)`), `phi0 = B`, `phi1 = C`.
- 726 секций, 208 823 члена, всего **5 308 032 байта** (размер не изменился
  относительно v5: v5 добавлял к v4 +64 Б на файл за счёт 32-байтового
  дайджеста чанка, 32-байтового нулевого дополнения и полей заголовка; в v6
  размер тот же, изменились версия/магия/схема/домен корня и SHA-256).
  Байты раскладки полезной нагрузки `OCTBANK5` совпадают с `OCTBANK4`.

| файл | секций | членов | байт (v6) | SHA-256 |
|---|---:|---:|---:|---|
| `vsop87a.octant` | 154 | 42 520 | 1 083 776 | `dd619432a03b1dad5d79841e8b451ccba6fb5b0c405603053267acba6714451e` |
| `vsop87b.octant` | 135 | 35 080 | 897 600 | `115cf8fa7549237d2e92d8cae65847b38d2bd0e943cf647e8811ea51b95f6557` |
| `vsop87c.octant` | 143 | 47 766 | 1 202 752 | `0f941a41c7f88bff757eb820263b779131c1a5ffc2bb83ecbd87840ec816ea4a` |
| `vsop87d.octant` | 140 | 31 577 | 815 680 | `8f18b6f5d11b144fcdecbd4d62f1dada9187fdada56d342d0fd4a6daa34a2e99` |
| `vsop87e.octant` | 154 | 51 880 | 1 308 224 | `358574c16b60cbd5fd7d20b5228ce5555aa062abb4885690776269e354a68b06` |
| **всего** | **726** | **208 823** | **5 308 032** | |

### ELP2000-82B

- `theory_id = 10`, `body_id = 12` (Луна), устаревшая система `4`
  (геоцентрическая эклиптика J2000), `coordinate_system = 2` (LBR),
  `units = 4` (угл. сек + км), `time_scale = 1` (TDB), `arg_set = 1`,
  `param_set = 1` (DE200/LE200), `time_unit = 2` (юлианский век).
- 36 секций, `series_id` = номер файла ELP `1..=36`; основная задача ELP1–3 —
  с несколькими аргументами (`bank_mode = 3`,
  `MULTI_ARG|HAS_COEFS|HAS_CAL|ZERO_B|ZERO_CAL_B`,
  `arg_ids = [D, lp, l, F]`, `arg_count = 4`, `coef_count = 6`,
  `arg_max_power = 4`, `cal_kind = 1`, `cal_count = 5`; `kind = 2` для
  долготы/широты, `kind = 3` для радиуса); возмущения ELP4–36 линейны
  по-членно (`bank_mode = 2`, `LINEAR|PER_TERM_PHI|ZERO_C`; `S = A`,
  `C = 0`, `phi0 = B + Σ m_j*c_j0`, `phi1 = Σ m_j*c_j1`; `arg_count` 4–11,
  `coef_count = 0`, `arg_max_power = 1`, калибровки/периода нет).
- 36 секций, 37 872 члена (2 645 с несколькими аргументами, 35 227 линейных),
  **1 135 616 байт** (размер v5 сохранён); SHA-256 файла
  `c43c93537b06da61a36508a103d87068dfe3404ddf8315e13959e717200ba4a3`;
  корневой SHA-256 полезной нагрузки
  `f1fd0e5e179cdbf70ed02af36a692b490ba47bfa3dc3791d9fbf07fc5f6b228d`.

### ELP/MPP02 (только загрузка)

- `theory_id = 11` (`ELP_MPP02`), `body_id = 12` (Луна), устаревшая система
  `4` (геоцентрическая эклиптика J2000), `coordinate_system = 2` (LBR),
  `units = 4` (угл. сек + км), `time_scale = 1` (TDB), `time_unit = 2`
  (юлианский век), `arg_set = 2`, `param_set = 2` (LLR) или `3` (DE405),
  `bank_mode = 3` (несколько аргументов), `arg_max_power = 4`, `kind = 2`
  (синус), кроме основной секции расстояния `kind = 3` (косинус),
  `coef_count = cal_kind = cal_count = has_period = 0`, валидность
  `990 545` … `3 912 545` JD.
- `series_id = 1`, `alpha = 0`: три банка основной задачи с 4 аргументами
  (`arg_ids = [D, lp, l, F]`, `ZERO_B`, калиброванное `A_eff`,
  материализованное конвертером, множители `i16`); члены
  1 023 + 918 + 704 = 2 645.
- `series_id = 2..=5`, `alpha = 0..=3`: банки синуса возмущений с
  13 аргументами (`arg_ids = [D, lp, l, F, Me, Ve, EM, Ma, Ju, Sa, Ur, Ne, zeta]`,
  `A = sqrt(S² + C²)`, `B = atan2(C, S)`); долгота 11 314 + 1 199 + 219 + 2,
  широта 6 462 + 516 + 52 (секции с `alpha = 3` нет), расстояние
  12 115 + 1 165 + 210 + 2 = 33 256 членов. Всего **14 секций, 35 901 член**;
  `manifest.toml` имеет 7 295 Б и
  `term_layout = "octant-v6-multi-argument"`.
- Преобразованные файлы доступны только через загрузку
  (`elpmpp02-llr.octant` и `elpmpp02-de405.octant`, по 1 444 928 Б в v6, как и
  в v5, только локальный кэш; конвертер пишет v6, прежние v5-кэши требуют
  повторной конвертации), не закоммичены и не архивированы. `OCTANT_ELPMPP02_FILE`,
  `elpmpp02.octant` и два имени вариантов входят в белый список `DataRoot`.
  См. [`elpmpp02.md`](elpmpp02.md).

### Планетарные теории (только загрузка)

Преобразуются `cargo xtask planetary convert` в v6 с той же 128-байтовой
таблицей секций и банком `OCTBANK5` (`time_unit = 1`, `bank_mode = 1`
`LINEAR|SHARED_TABLE`): одна дедуплицированная таблица `(φ0, φ1)` на тело,
члены стабильно отсортированы по индексу аргумента, индексы `u16`.
27 полностью нулевых по синусу секций используют `ZERO_S` (плоскость косинуса
+ индекс, 10 Б/член); остальные 1 910 используют `INTERLEAVED_SC` (пары
`[S_i, C_i]` + индекс, 18 Б/член). Размеры контейнеров не меняются между
v4/v5/v6 (одинаковая раскладка полезной нагрузки, записей секций и таблицы
чанков; меняются версия/магия/схема/домен корня и SHA-256). Конвертер пишет
v6:

| файл | членов | уникальных аргументов | секций | байт |
|---|---:|---:|---:|---:|
| `vsop2013` | 2 607 947 | 327 677 | 592 | 52 411 520 (52,41 МБ) |
| `vsop2010` | 2 525 121 | 318 609 | 595 | 50 777 280 (50,78 МБ) |
| `top2013` | 336 428 | 34 538 | 378 | 6 752 320 (6,75 МБ) |
| `top2010` | 275 738 | 22 303 | 372 | 5 461 440 (5,46 МБ) |
| **всего** | 5 745 234 | | 1 937 | 115 402 560 (115,40 МБ) |

27 секций `ZERO_S` распределены так: 8 (VSOP2013), 7 (VSOP2010), 6 (TOP2013)
и 6 (TOP2010). Все четыре используют `theory_id` 6–9, `time_unit = 1`,
`bank_mode = 1`.

### Численные контейнеры JPL DE (только загрузка)

`cargo xtask spk convert` пишет контейнеры v6 с одним банком `OCTNUM5` на
каждую объединённую пару `(target, center)`, обычно кодировка 1
(`ChebUniformFixed`, SPK types 2/3), с каноническим `body_id` или `0`,
`target`/`center` — id NAIF, XYZ км/км/с в экваториальной ICRF/J2000, секунды
TDB после J2000. Данные не закоммичены и не архивированы; см. [`jpl.md`](jpl.md)
для поддерживаемых ядер, обработки систем координат, точности и размеров
преобразованных файлов.

Та же раскладка используется для преобразованных **INPOP21a** (13 секций,
SPK type 2/кодировка 1, планетарные пары `1..10,399→0`, `301→399`,
TT−TDB `1000000001→1000000000`), **EPM2021** (22 секции, SPK type
20/кодировка 3 плюс сегменты малых тел и TT−TDB) и **EPM2021H** (22 секции,
v6, 10 941 680 064 Б, JD −3 100 000…8 000 000, SPK type 20/2, те же цели, что
у EPM2021), локально в `~/.cache/{inpop21a,epm}-converted`, и никогда не
коммитится и не архивируется (локальные кэши эпохи v5 требуют повторной
конвертации в v6). Лунные либрационные PCK-файлы `.bpc` преобразуются
отдельным конвертером `cargo xtask pck convert` в контейнер с банком
`OCTAUX1` (`aux_kind = 3`, `aux_schema = 1`) и не входят в релизный архив;
`epm2021h.bpc` в этой работе не скачивался/не проверялся. См.
[`numerical-sources.md`](numerical-sources.md) и [`pck.md`](pck.md).

## 10. Заметки о совместимости

- Существует один формат контейнера (`format_version = 6`,
  `term_schema = 9`); контейнеры v1..v5 и старые банки
  `OCTBANK4`/`OCTNUM4` отклоняются типизированными ошибками
  (`UnsupportedVersion { found, supported: 6 }` для v1..v5,
  `UnsupportedBankVersion` для старых ревизий банков). Устаревшего
  запасного читателя и двойного читателя нет; v5-ридер удалён, `rewrap-v5`
  удалён, `rewrap-v6` не реализован.
- v6 сохраняет 128-байтовый заголовок и записи секций, раскладку
  аналитического/численного банков и таблицу чанков; меняются
  `format_version = 6`, `term_schema = 9`, magic/версии банков
  (`OCTBANK5`/`OCTNUM5`/`OCTCAT1`), домен корня
  `b"OCTANT-V6-CHUNKED-SHA256"`, `required_features` (u32 в заголовке
  контейнера, u64 в банках; `0` в v6 core), `ext_off`/`ext_len` и TLV
  `OCTEXT1` в заголовках банков. Размеры существующих шести аналитических
  контейнеров не изменились; SHA-256 файлов изменились.
- Раскладка полезной нагрузки аналитического банка, флаги и плоскости
  идентичны `OCTBANK4`; заголовки/записи секций остались 128-байтовыми.
  `OCTCAT1` — новый служебный банк (`bank_kind = 3`); `OCTAUX1`
  (`bank_kind = 4`) реализован для PCK-ориентации (`aux_kind = 3`,
  `aux_schema = 1`) и звёздного каталога (`aux_kind = 4`, `aux_schema = 1`);
  EOP/leap и иные схемы отклоняются `UnsupportedAuxSchema`, неизвестные —
  `UnsupportedAuxKind`. Старые
  v6-контейнеры с `bank_kind = 4`, не являющиеся валидным `OCTAUX1`,
  отклоняются `CorruptAuxBank`/`UnsupportedAuxKind`/`UnsupportedAuxSchema`.
- Ключ сортировки секций —
  `(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`.
  Одноерийные аналитические вызывающие, использовавшие
  `find(body, coordinate, alpha)`, продолжают работать (`series_id = 0`);
  используйте `find_series`/`find_key` для явных серий/target/center.
  Служебные секции имеют ключ `(0,0,0,0,0,0,series_id,0)` (для каталога
  `series_id = 1`).
- Имя архива `octant-data-v6.tar.zst` относится к `format_version = 6`,
  `term_schema = 9` контейнера и содержит только контейнеры VSOP87 и
  ELP2000-82B; архив v5 заменён и удалён. Каталог малых тел, звёздный
  каталог (`stars.octant`, Hipparcos-2/Gaia) и внешние численные источники
  в архив не входят и являются fetch-only локальными артефактами.
