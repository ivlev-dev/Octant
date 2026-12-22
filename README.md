# Octant

Аналитические и численные эфемериды на Rust, построенные вокруг единого
самоописывающего контейнерного формата `.octant` v6 (универсальная схема,
128-байтовые заголовок и секции, чанковая целостность SHA-256, расширяемые
заголовки банков). В workspace входят:

- **VSOP87 A–E** (`octant-vsop87`, v0.1): гелиоцентрические и барицентрические
  положения плюс аналитические скорости в а. е. и радианах;
- **ELP2000-82B** (`octant-elp2000`, v0.2): геоцентрическая лунная теория в
  угловых секундах/километрах, эклиптика J2000;
- **ELP/MPP02** (`octant-elpmpp02`, v0.1, данные только через загрузку):
  пересмотренная лунная теория с вариантами калибровки LLR и DE405, те же
  единицы/система координат, что у ELP2000, фича фасада `elpmpp02`
  (опциональная, по умолчанию выключена);
- **VSOP2013/VSOP2010 и TOP2013/TOP2010** (`octant-planetary`, v0.3):
  планетные теории IMCCE, доступные только через загрузку;
- **общие ядра `sin`/`cos`** (`octant-series`, v0.4);
- **время и системы отсчёта** (`octant-time`, `octant-frames`, v0.1):
  двухчастные эпохи `Epoch<S>`, шкалы Tai/Tt/Tdb/Tcg/Tcb/Utc/Ut1, календарь
  Julian/Gregorian и ISO 8601, leap seconds и EOP-таблица/интерполяция
  UT1−TAI, полная ERFA-модель TDB−TT (787 членов), IAU 2006 P03 + IAU 2000B
  и IAU 2006/2000A (под фичей `iau2000a`), ERA/GMST06/GAST06, CIO `s06`,
  GCRS↔CIRS↔ITRS, полярное движение, WGS84 и `observer_gcrs`; фичи фасада
  `time`, `frames`, `frames-iau2000a` (опциональные, по умолчанию
  выключены); см. [`docs/astronomy.md`](docs/astronomy.md). Оба крейта
  безусловно `no_std`, без `alloc`/`libm`/внешних зависимостей и
  `forbid(unsafe_code)`;
- **звёздный каталог, видимые места и наблюдатель** (`octant-stars`,
  `octant-apparent`, `octant-observer`, v0.1): звёздный каталог `OCTSTR1`
  (`OCTAUX1`, `aux_kind = 4`, `aux_schema = 1`) с zero-copy
  `StarCatalog`/`StarEntry`/`File` (`stars.octant`, `OCTANT_STARS_FILE`,
  алиас `OCTANT_STAR_CATALOG_FILE`), `Star`/`CatalogEpoch`, конвертер
  `cargo xtask stars inspect|convert|check` (Hipparcos-2 `hip2.dat` и
  Gaia CSV/TSV/ECSV-подвыборки) и fetch-only скрипт
  `scripts/fetch-star-catalog.sh`; состояния тел, `ObserverState`, световое
  время, аберрация, солнечное отклонение, видимые места звёзд и тел (ERFA
  `Ab`/`Ld`/`Ldsun`/`Pmpx`/`Pmsafe`/`Starpm`/`Starpv`/`Pvstar`,
  golden `Atco13`), no_std-парсеры `finals2000A`/C04 (0h)/leap seconds,
  `Weather`/`Refraction`/`refco`, горизонтные координаты `observe` и
  восходы/заходы/транзиты; фичи фасада `apparent` и `observer`
  (опциональные, по умолчанию выключены; `std` фасада добавляет
  `EopFile`/`LeapFile` и загрузчик `stars::File` вместе с
  `mmap`/`copy-fallback`); EOP/leap-данные и Hipparcos/Gaia — только
  fetch-only скриптами `scripts/fetch-iers-eop.sh` и
  `scripts/fetch-star-catalog.sh`; см. [`docs/stars.md`](docs/stars.md) и
  [`docs/observer.md`](docs/observer.md);
- **астрономические события** (`octant-events`, v0.1): безусловно `no_std`
  поиск фаз Луны, соединений/противостояний по долготе или RA даты,
  минимальных угловых расстояний, наибольших элонгаций, угловых пересечений
  и геометрической освещённости по замыканиям вызывающего; фича фасада
  `events` (опциональная, по умолчанию выключена, подразумевает `apparent`,
  реэкспортирует `octant::events`; `frames-iau2000a` пробрасывает
  `iau2000a`); видимая величина (S3) и затмения/покрытия (S4) отложены; см.
  [`docs/events.md`](docs/events.md);
- **численные эфемериды SPK/JPL DE**: универсальный `octant-spk` (семь
  численных кодировок, включая MDA/SPK type 21, произвольный граф
  target/center, SIMD-ядра Чебышёва) и фасад DE `octant-jpl`
  (DE440s/DE440/DE441/…, ядра спутников/астероидов/комет/космических
  аппаратов, преобразованные из NAIF SPK). Тот же SPK-конвейер локально
  преобразует доступные только через загрузку ядра **INPOP21a** (IMCCE) и
  **EPM2021 / EPM2021H** (ИПА РАН), а `scripts/fetch-horizons-spk.sh`
  загружает SPK малых тел из JPL Horizons. Оба крейта используют
  `#![forbid(unsafe_code)]`, поддерживают `no_std` (с фичами
  `std`/`mmap`/`copy-fallback`/`libm`/`parallel`) и не выделяют память на
  пути вычисления;
- **каталог малых тел** (`octant-catalog`, v0.1): allocation-free резолвер
  имён/алиасов/NAIF/MPC-идентификаторов из `OCTCAT1`-банков отдельного
  fetch-only контейнера `small-bodies.octant`; фича фасада `small-bodies`
  (опциональная, по умолчанию выключена); см.
  [`docs/small-bodies.md`](docs/small-bodies.md).
- **лунная PCK-ориентация** (`octant-pck`, v0.1, данные только через
  загрузку): чтение и вычисление либрационной ориентации Луны из банка
  `OCTAUX1` (`aux_kind = 3`, `aux_schema = 1`, payload `OCTPCK1`) —
  Чебышёвы полиномы углов Эйлера `(phi, theta, psi)` в радианах на TDB-сетке,
  `R = Rz(psi)·Rx(theta)·Rz(phi)`, frame bias ICRS↔J2000, без экстраполяции;
  фича фасада `pck` (опциональная, по умолчанию выключена, подразумевает
  `frames`/`time`); конвертер `cargo xtask pck` (DAF/PCK type 2/20, `.tf`,
  провенанс) и fetch-only скрипт `scripts/fetch-lunar-pck.sh`; см.
  [`docs/pck.md`](docs/pck.md).

Библиотека не поставляет данные внутри Rust-крейтов. Данные устанавливаются
отдельно (релизный архив `octant-data-v6.tar.zst` или вендоренное дерево в
процессе разработки) и отображаются в память только для чтения, проходят
проверку контрольных сумм и ограничены по путям.

## Статус

- Универсальный контейнер v6 (`format_version = 6`, `term_schema = 9`):
  128-байтовый заголовок, 128-байтовые записи секций, отсортированные по
  `(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`,
  опциональные метаданные JSON и опциональный графовый индекс `OCTIDX1`.
  Флаг заголовка, бит 2 `CHUNKED_SHA256`, обязателен; байты `120..128` содержат
  `chunk_table_offset`; `required_features` (`u32` по 52) должен быть нулевым
  (`SUPPORTED_FEATURES_V6 = 0`). Содержимое `bytes[128..chunk_table_offset)`
  хешируется чанками по 4 MiB, их 32-байтовые дайджесты SHA-256 образуют
  таблицу чанков в конце содержимого (затем нулевое дополнение до 64 байт), а
  `payload_sha256` — корень с разделением домена
  (`b"OCTANT-V6-CHUNKED-SHA256"` ‖ `u64 LE CHUNK_SIZE` ‖ `u64 LE hashed_len` ‖
  `u64 LE chunk_count` ‖ дайджесты). `Verify::Payload` проверяет каждый чанк и
  корень; при `std` + `parallel` многочанковое хеширование выполняется на rayon
  с детерминированным приоритетом порядка чанков/структурных ошибок,
  одночанковый/`no_std`-путь остаётся без выделений памяти. `sha2 = "=0.10.9"`
  обеспечивает SHA-NI во время выполнения (~1 409 МБ/с). Аналитический
  `OCTBANK5` (`bank_version = 5`) сохраняет раскладку/флаги/плоскости банка
  schema-6 revision-3 и добавляет поля расширения (`ext_off`/`ext_len`,
  `required_features`); численный `OCTNUM5` (`bank_version = 5`) хранит
  SPK-подобные банки Чебышёва, табличные, MDA (включая type 21), Кеплера и
  элементов; каталог малых тел — `OCTCAT1` (`bank_kind = 3`); служебный
  `OCTAUX1` (`bank_kind = 4`) реализован для PCK-ориентации (`aux_kind = 3`,
  `aux_schema = 1`, payload `OCTPCK1`) и звёздного каталога (`aux_kind = 4`,
  `aux_schema = 1`, payload `OCTSTR1`); известные EOP/leap и иные схемы
  отклоняются `UnsupportedAuxSchema`, неизвестный `aux_kind` —
  `UnsupportedAuxKind`. Необязательное TLV-расширение `OCTEXT1` (версия 1;
  неизвестный критический тег → `UnsupportedExtensionTag`). Старые контейнеры
  v1..v5 и банки `OCTBANK4`/`OCTNUM4` отклоняются типизированными ошибками
  (`UnsupportedVersion { found, supported: 6 }`); двойного ридера нет,
  v5-ридера и `rewrap-v5` нет (`rewrap-v6` не реализован).
- Звёздный каталог `OCTAUX1`/`OCTSTR1` (`aux_kind = 4`, `aux_schema = 1`,
  `service_id = 5`) реализован в `octant-data`/`octant-stars`: zero-copy
  `StarCatalog` с бинарным поиском по `source_id`, `File` (`stars.octant`,
  `OCTANT_STARS_FILE`/`OCTANT_STAR_CATALOG_FILE`), конвертер
  `cargo xtask stars inspect|convert|check` и fetch-only скрипт
  `scripts/fetch-star-catalog.sh` (Hipparcos-2 и Gaia-подвыборки; данные не
  входят в git/`data/`/`.crate`/архив). События `octant-events` (фазы Луны,
  соединения/противостояния, минимальные расстояния, наибольшие элонгации,
  освещённость) доступны через крейт и фичу фасада `events`; видимая
  величина и затмения/покрытия отложены (S3/S4). Подробности —
  [`docs/stars.md`](docs/stars.md) и [`docs/events.md`](docs/events.md).
- Данные VSOP87/ELP2000-82B имеют формат v6: размеры не изменились относительно
  v5 — VSOP87 **5 308 032 Б** (A 1 083 776, B 897 600, C 1 202 752, D 815 680,
  E 1 308 224) и ELP82B **1 135 616 Б**; изменились версия/магия/схема/домен
  корня и SHA-256 файлов (`data/vsop87/octant/SHA256SUMS`,
  `data/elp82b/octant/SHA256SUMS`). Планетарные контейнеры, доступные только
  через загрузку, переконвертируются в v6 (`cargo xtask planetary convert`;
  измеренные ранее размеры — VSOP2013 52 411 520 Б, VSOP2010 50 777 280 Б,
  TOP2013 6 752 320 Б, TOP2010 5 461 440 Б, в v6 добавляется таблица чанков и
  версия). Контейнеры JPL DE преобразуются локально из NAIF SPK; ни один не
  закоммичен и не входит в поставку. Фиксированные численные записи (кодировки
  `OCTNUM5` 1/3/5) используют компактные шаги с точной полезной нагрузкой
  (выравнивание 8 байт, без заполнения на запись; устаревшие шаги с
  64-байтовым заполнением нулевого хвоста по-прежнему принимаются), уменьшая
  преобразованное содержимое с 6 278 667 328 Б до 5 912 367 104 Б
  (−366 300 224 Б, −5,834%; содержимое `de441` 3 130 220 992 Б, v6 с 747
  чанками **3 130 244 928 Б** (+23 936 Б); `de440` 113 315 648 Б, `de440s`
  30 917 760 Б содержимого) с побитово идентичными коэффициентами и
  состояниями; v6, как и v5, добавляет 32 Б на каждый 4-MiB чанк плюс
  дополнение. Аналитический `File::dataset()` разбирает контейнер один раз в
  режиме `Payload` (`from_container`), кэшируя результат `Ok`/`Err` в
  `OnceLock`; `File::ephemeris()` делает то же для численных контейнеров.
- SPK type 21 и малые тела: конвертер и `octant-data` исправленно разбирают
  трейлер type 21 (`MAXDIM` 15..=25, `DLSIZE = 4*MAXDIM + 11`, `N`, каталог,
  `KQ`/`G`, эпохи), хранят MDA в `OCTNUM5` encoding 5 компактным шагом
  `DLSIZE*8` (`MdaLayout`), валидируют записи и вычисляют состояния без
  аллокаций (кэш bracket/record в `Workspace`, бинарный поиск, стек
  `MAXDIM ≤ 25`; нового SIMD нет). `scripts/fetch-horizons-spk.sh` загружает
  SPK малых тел из Horizons чанками не более 200 лет с манифестом и SHA-256;
  `cargo xtask spk convert --source-manifest` переносит provenance. Каталог
  малых тел (`OCTCAT1`, `octant-catalog`, фича фасада `small-bodies`)
  собирается `xtask catalog build` из MPCORB/SBDB и читается/резолвится без
  аллокаций; данные — fetch-only, не в git и не в архиве. Подробности —
  [`docs/small-bodies.md`](docs/small-bodies.md).
- Y3 предвалидированные индексы: `octant-series` предоставляет
  `ValidatedTermIndices` (создаётся только через
  `KernelSet::validate_term_indices`, предел 65 536) и четыре безопасных ядра
  `sum_terms_1date_*_prevalidated`; `octant-planetary` валидирует плоскость
  индексов каждой секции один раз при загрузке и пропускает скан на каждом
  вызове. Парные медианы однодатных планетных вызовов +1,98% (15/16
  положительных; Mercury `state_with` +3,43%), System 1-date Seq +3,56% / Auto
  +3,87%, инструкции −1,27–1,45%, выходы побитово идентичны; нового `unsafe`
  нет.
- Производительность (историческая база Y2 загрузки/конвертера v5, парные
  отношения на шумном хосте, release; текущие загрузка/аллокации аналитики и
  вычисления — OPT-A/B/C ниже; эпоха Y2 относилась к v5): DE441
  `Container::parse Payload` 2254,6 → 832,1 мс
  (**2,71×**); изолированно один поток 2520 мс → 8 потоков 557 мс
  (**4,53×**, 4 потока 754 мс); DE441 `Ephemeris::from_bytes` 2200,4 →
  788,6 мс, `File::open_path+ephemeris` 2305,3 → 852,0 мс, отложенная
  `verify_payload` 2195,5 → 880,1 мс; `HeaderOnly` 245,7 → 254,4 мс
  (~1,04×, шум). DE440 `Payload` 81,6 → 28,4 мс (2,88×), DE440s `Payload`
  24,5 → 11,9 мс (2,05×), `open+ephemeris` 24,5 → 10,2 мс (2,39×); набор
  данных VSOP2013 42,47 → 26,19 мс (1,62×, 13 чанков), TOP2010 4,70 → 3,66 мс
  (1,28×); VSOP87A/ELP ~1,0× (один чанк, +32–64 Б).
  `cargo xtask spk convert` с SHA-NI + чанковым хешированием: DE440s 0,691 →
  0,129 с (**5,35×**), DE440 1,832 → 0,290 с (6,32×), DE441 44,414 → 6,318 с
  (**7,03×**), RSS ~3,26 ГБ (отображённый ввод); исторический `rewrap-v5`
  DE441 9,04 с (в v6 не реализован).
  Историческая базовая линия ниже (измерения эпохи v4 на том же шумном
  хосте).
- Производительность (историческая база JPL: относительно базовой линии до
  оптимизации `a8f1cbf` (O1) и инкрементальных X1–X3; шумный хост,
  loadavg 12–20; отношения, а не чистые абсолютные значения; текущие
  вычисления SPK/JPL — OPT-B ниже):
  одиночное состояние `de440s` улучшилось в 8,5×/9,5× (min/медиана,
  1621/2127 → 191/223 нс), или 4,8×/4,7× с `Workspace` (777/899 → 162/192 нс);
  батчи 2,7–3,3×; `states_many` 4×1 7,3–9,5×; Tabular `codes_300ast`
  8,2–8,5× с Workspace; AVX2 против scalar ~4,1× одиночный и 2,0–3,1× батч.
  Загрузка/конвертация: DE440s `File::open+ephemeris` 1,29×, DE440 1,47×,
  чанковая валидация 2,2–2,4× на c2013a1/sat480, `spk convert` 1,5–2×
  (DE440s/DE440) и 1,39× (DE441). Инкрементальные изменения X1–X3 (тот же
  шумный хост, отношения): компактные записи сократили набор JPL на 5,834%
  при побитово идентичных выходах и без замедления конвертации (`de441`
  парно 137,72 → 122,45 с; `File::open+ephemeris` min 4114 → 3013 мс);
  однопроходная загрузка аналитики сократила VSOP2013 `Payload` 0,669×
  (134,598 → 88,993 мс), TOP2013 0,700×, VSOP2010 0,725×, VSOP87A 0,746×,
  ELP82B 0,907×; однодатные SIMD-суммы членов планетарных теорий
  (`KernelSet::sum_terms_1date_*`, побитово идентичны scalar) сократили
  инструкции состояния Jupiter 10,476B → 5,469B (−47,8%) и медиану
  однодатного Mercury 1254 → 795 мкс (1,58×), Jupiter 1450 → 1004 мкс (1,44×),
  Mars 1,31×, EMB 1,24× (min 1,04–1,22×; батчи и другие теории в пределах
  шума). Исторически относительно прежней раскладки Чебышёва schema-7:
  одиночный 3,7×, батч 4/64/1024 8,8–10,7×. Регрессия аналитических теорий
  относительно базовой линии master находится в пределах шума (см.
  [`docs/benchmarks.md`](docs/benchmarks.md)).
- ELP/MPP02 (только загрузка; OPT-A, release AVX2, шумный хост): фазы
  секций раскладываются один раз при загрузке в пять полиномиальных
  плоскостей (`PolyPhaseBank`/`KernelSet::poly_phase`: AVX2 8 термов/итерацию,
  SSE4.1 2, portable/Scalar/Reference), коэффициенты хранятся в `Cow`, `File`
  кэширует блок и `ArgumentBound` в `OnceLock`. Парные замеры (`taskset`, min
  из 3–5): `state_cartesian` 633 945 → 314 994 нс (**2,01×**),
  `state_batch[1/4/64/256/1024]` 1,83–2,17×; инструкций на `state`
  ~1,43M → ~0,67M (**≈2,15× меньше**, ~18,6 на терм). На тихом хосте при
  прежней базе ~281 мкс ожидается ~140–150 мкс/состояние (ранее 281 мкс и
  «2,2× медленнее ELP82B» — база до OPT-A; ELP82B ~130 мкс). Загрузка и
  аллокации: `from_bytes` `HeaderOnly` 4,19 → 2,55 мс (1,64×), `Payload`
  5,58 → 4,02 мс (1,39×), аллокации 3 → 1 (блок 1 436 040 Б); `File::dataset`
  первый — 1, повторный — 0 аллокаций (~0,08–0,27 мс); `state`/`state_batch`
  — 0 аллокаций, `state_batch` бит-идентичен `state`. Точность прежняя:
  Table 8 LLR 4,35e-6 км / 1,72e-4 км/сутки, DE405 1,94e-5 км / 1,75e-4
  км/сутки (допуск 1e-3); реплика Fortran `READFILE`/`EVALUATE` на 41 + 16
  датах в допусках 1e-4 км / 1e-3 км/сутки (официальная сетка в этом раунде
  не запускалась, `ELPMPP02_REFERENCE_DIR` не задан). Против DE440s/DE441
  (1950–2060, 2 679 дат после поворота Table 7), MPP02 LLR среднее/максимум
  \|Δλ\| 0,0430″/0,0542″ и \|Δr\| 0,0009/0,0039 км против ELP82B
  0,1926″/0,7521″ и 0,0225/0,1088 км (~4,5× по среднему и ~14× по максимуму
  в долготе, ~25–28× по расстоянию); MPP02 DE405 ещё ближе по долготе
  (0,0091″/0,0202″). Дальний диапазон (±3000 лет): отличия от DE441
  превышают границы DE405/DE406 из PDF и являются задокументированным
  ограничением. См. [`docs/elpmpp02.md`](docs/elpmpp02.md).
- OPT-B (SPK/JPL/INPOP/EPM): кодировка 3 `ChebVelocity` (SPK type 20,
  EPM2021/EPM2021H) получила zero-copy `ChebVelocityFast` (O(1) индекс) и
  `chbigr3` (3 компоненты за проход, бит-в-бит); `Tabular` — трёхкомпонентные
  ядра `lgresp3`/`lgrint3`/`hrmesp3`/`hrmint3`/`*_planned3`, const-generic
  стековые буферы (окно ≤ 8) и contiguous-срезы; plan-путь type 18 использует
  кэшированный `1/denom` (последние биты отличаются, тесты допусков
  проходят); MDA пишет прямо в `Workspace`; `ChebTable` — `ChebTableCache` и
  3-компонентный Кленшоу value+derivative за проход; `states_many` группирует
  запросы по `(target, center)` (до 8 групп×4 даты, без heap); `octant-jpl`
  строит битовую маску planet-centered банков при создании (`has_segment`
  больше не сканируется). `Kepler`/`Elements` не менялись; остальные выходы
  бит-идентичны (кроме последних битов type 18). `Workspace` 2856 → **2880 Б**;
  `Ephemeris::from_bytes` — 43/43/60 → 5–6 аллокаций (DE440s/INPOP/EPM; `File`
  46 → 9). Парные min CPU time: EPM2021 Луна `single_ws` 274,7 → 110,5 нс
  (**2,49×**), `single_nows` 318,6 → 147,5 нс (2,16×), `batch4/64/1024`
  2,38–2,57×, `states_many` 4 тела/grouped 2,19×/2,41×; DE440s/INPOP `single`
  ~1,0×/0,95× (шум), `batch` 0,90–0,98, `states_many` 1,45×/1,39×;
  `octant-jpl` DE440s Mars/Jupiter `single` 1 209 → 89,7 нс (**13,5×**) /
  1 167 → 81,9 нс (**14,25×**), Mars `batch64` 1,43×. Синтетика: enc3
  2,1–2,7×, tab8 2,3–2,4×, tab13 ~2×/1,3×, tab18 2,2–2,8×, MDA 1,3–1,6×,
  ChebTable 1,6–2,2×. Время загрузки в шуме (доминирует SHA/валидация).
- OPT-C (аналитика/System/аллокации): VSOP87 — слияние валидации и кэша в один
  проход `build_checked`, нативные срезы `max_argument`/sine-плоскости (fallback
  unaligned/BE), `states_for_bodies_into` одного тела без rayon; ELP2000 —
  предвыделение `Vec`; планетарные — предвыделение `bodies`/`sections`,
  нативный fast-path `fill_trig_4dates`, `Dense` батчит 32 члена через
  `KernelSet::sin_cos_batch` (бит-идентично); System — `InlineList` до 16
  целей inline (spill в heap для длинных), 1-датный план `Sequential`/`Dates`
  без аллокаций. Замеры: VSOP2013 EMB `Dense state_with` 5,071 → 3,252 мс
  (0,64×, −8,7% инструкций), `Dense batch64` 551,1 → 415,8 мс (0,75×),
  TOP2013 Jupiter `Dense state_with` 0,715 → 0,389 мс (0,54×); `Shared`/
  VSOP/ELP/System 64/1000 — паритет в шуме, биты совпали. Загрузка: VSOP87A
  `from_bytes` 2,24 → 1,36 мс (0,65×), `File::dataset` warm 0,85 → 0,38 мс
  (0,45×), `File` open+dataset `Payload` 2,08 → 1,75 мс, `HeaderOnly`
  1,29 → 0,97 мс; аллокации ELP82B 9/38 408 → 5/26 416 Б (`File` 12 → 8),
  VSOP2013 54/333 376 → 12/148 456 Б, TOP2013 34/250 736 → 8/94 552 Б, System
  1 дата Seq/Dates 6/336 → **0/0**, 64/1000 steady 0/0. Остаточные: `File::open`
  3/376 Б, планетарный parallel-batch 4–5 вызовов/6–7,6 КБ (rayon),
  `Planetary::bodies()` `Vec`. Бит-идентичность: 14/14 хешей base/current
  совпали, оракул 420/420, `.ctl`/дальний диапазон, ELP Table H — passed;
  `cargo test --workspace --all-features --locked` 812 passed / 0 failed /
  2 ignored, `xtask` 103, `fuzz_like` 1264 seeds, fmt/clippy/rustdoc/`no_std`
  зелёные.
- Внешние численные источники через тот же конвейер SPK/v6 (только загрузка):
  геоцентрическая Луна INPOP21a ~1,9–2,3 м от DE440s в J2000/2025 (конвертация
  0,102 с / 0,658 с для диапазонов ±100/±1000 лет, контейнеры 26,5/265,5 МБ);
  Луна EPM2021 0,7–2,0 м (контейнер 153,8 МБ, конвертация 0,294 с); прежние
  оценки времени `state` ~183–194 нс (INPOP21a) / ~143 нс (DE440s) / ~848 нс
  (EPM2021 type 20) — база до OPT-B, текущие отношения — в пункте OPT-B.
  Гелиоцентрические различия планет и общий
  сдвиг SSB сведены в таблицы в
  [`docs/numerical-sources.md`](docs/numerical-sources.md); EPM2021H
  (входной SPK 10 977 106 944 Б, SHA-256 `ad4d841a…`) полностью скачан и
  потоково преобразован в контейнер 10 941 680 064 Б (в v6 SHA-256
  пересчитывается; исторический v5-хеш `9ec36ddd…`; 22 секции, JD −3 100 000 … 8 000 000, конвертация 81,626 с; MaxRSS
  10 728 292 КБ включает mmap-страницы 11 ГиБ входа); сквозная проверка
  parse/state в release выполнена интегратором — `real_numerical_sources` с
  `OCTANT_EPM_SPK=…/epm2021h.octant` прошёл, 2 passed (геоцентрическая Луна
  против DE440s в допуске 10 м, parse/verify Payload, покрытие; время `state`
  EPM2021H отдельно не измерялось — тот же type 20 / `ChebVelocityFast`),
  `epm2021h.bpc` не проверялся и не входит в SPK-конвейер (для PCK см.
  [`docs/pck.md`](docs/pck.md)).
- Лунная PCK-ориентация (только загрузка данных): `octant-data` валидирует
  `OCTAUX1` (`aux_kind = 3`, `aux_schema = 1`, payload `OCTPCK1`); `xtask pck
  inspect/convert/check` читает DAF/PCK type 2/20 (LE/BE), проверяет `.tf` и
  пишет v6-контейнер атомарно; `octant-pck` (`no_std`-ядро, фичи
  `std`/`mmap`/`copy-fallback`, фича фасада `pck`) вычисляет ориентацию
  Clenshaw + `Rot3`, `rotation_from_icrs` (frame bias ~20 mas), без
  экстраполяции. Проверены EPM2021 (`type 20`, 11 985 920 Б, 31 200×5 суток,
  степень 14→15, JD 2374000.5..2530000.5), INPOP21a m100 (`type 2`,
  2 400 256 Б, 9 360×8 суток, степень 9, JD 2414105..2488985) и NAIF DE421
  (`type 2`, 1 770 496 Б, class 31006); EPM2021H/m1000 `.bpc` не проверялись.
  `scripts/fetch-lunar-pck.sh --accept-license` пишет только в кэш вне git;
  `.bpc/.tf` и сконвертированные `.octant` не входят в git/архив/крейты.
  Подробности — [`docs/pck.md`](docs/pck.md).
- Точность существующих теорий не изменилась: оракул `vsop87.chk` 420/420;
  планетарный эталон `.ctl` худшее 5,106e-11 (допуск 5,198e-11), дальний
  диапазон 4,814e-9 а. е. (допуск 1e-8 а. е.); ELP2000-82B Table H худшее
  5,241e-6 км. ELP/MPP02 добавлен как опциональный крейт/фича без изменения
  существующих оракулов ELP2000/VSOP/планетарных теорий.

## Рабочая область

| Крейт | Назначение |
|---|---|
| `octant-core` | Время (`JulianDate<Tdb>`), координаты, системы отсчёта, базовые ошибки. `no_std`, без зависимостей. |
| `octant-data` | Контейнер `.octant` v6 (`OCTBANK5`/`OCTNUM5`/`OCTCAT1`/`OCTAUX1` + `OCTPCK1`/`OCTSTR1`, `OCTEXT1`, `required_features`), `DataStore`/`DataRoot`/`MmapStore`, чанковый SHA-256 `OCTANT-V6-CHUNKED-SHA256` (таблица чанков + корень, SHA-NI через `sha2`), безопасность путей, опциональная `parallel`-валидация/хеширование чанков для больших контейнеров. |
| `octant-series` | Общие ядра `sin`/`cos` и Чебышёва: основное AVX2 256-бит, запасной SSE4.1/scalar, диспетчеризация во время выполнения; `chebyshev_eval_4dates`/`chebyshev_eval_4queries`; `PolyPhaseBank` + `KernelSet::poly_phase` (полиномиальные фазы `t^0..t^4`, AVX2 8 термов/итерацию, SSE4.1 2); однодатные суммы членов `KernelSet::sum_terms_1date_*`; `ValidatedTermIndices` и варианты `*_prevalidated`. |
| `octant-vsop87` | Семантика и вычислитель VSOP87 A–E, фичи по вариантам. |
| `octant-elp2000` | Вычислитель лунной теории ELP2000-82B (геоцентрическая J2000). |
| `octant-elpmpp02` | Вычислитель лунной теории ELP/MPP02 (данные только через загрузку; варианты LLR/DE405; геоцентрическая J2000, те же единицы, что у ELP2000); фазы секций раскладываются в полиномиальные плоскости при загрузке, коэффициенты в `Cow`/`OnceLock`-кэше `File`; `no_std`+`libm`, `forbid(unsafe_code)`. |
| `octant-planetary` | Планетные теории VSOP2013/2010 и TOP2013/2010 (гелиоцентрическая J2000). |
| `octant-spk` | Универсальный читатель/вычислитель численного v6 `OCTNUM5`: 7 кодировок (MDA/type 1/21, `MdaLayout`, рантайм-валидация трейлера и записей), предвычисленные/кэшированные пути графа, батчи и кэши `Workspace` (путь, табличные/MDA-брекеты, план Эрмита, записи MDA, `ChebTableCache`), `ChebFast`/`ChebVelocityFast`/`FastCheb`, трёхкомпонентные Tabular-ядра, const-generic SIMD, `no_std`/`libm`; `forbid(unsafe_code)`. Также читает преобразованные ядра INPOP21a, EPM2021/EPM2021H и Horizons. |
| `octant-jpl` | Фасад JPL DE над `octant-spk`: `Body`, состояния в а. е./а. е.-сутки и км/км-с, покрытие/сегменты, `File`; фича `jpl` в фасаде (опциональная). |
| `octant-time` | Двухчастные эпохи `Epoch<S>`, шкалы Tai/Tt/Tdb/Tcg/Tcb/Utc/Ut1, `TimeDelta`, календарь Julian/Gregorian и ISO 8601, `LeapTable`/`EopTable` (валидация дат, монотонности и физических пределов; `UT1−TAI`-интерполяция; `Eop::new`/геттеры), полная геоцентрическая модель TDB−TT (ERFA `eraDtdb`, 787 членов), мост `Epoch<Tdb>↔JulianDate<Tdb>`; точный `fmod` и Payne–Hanek для больших `sin_cos`. `no_std`, без `alloc`/`libm`/зависимостей кроме `octant-core`, `forbid(unsafe_code)`. |
| `octant-frames` | `Mat3`/`Rot3`/`Transform` с производными по TT-суткам, IAU 2006 P03 + IAU 2000B, IAU 2006/2000A (`nut00a`/`nut06a`, `PnModel::Iau2006_2000A` под фичей `iau2000a`), ERA/GMST06/GAST06/`eors`, CIO `s06`, GCRS↔CIRS↔ITRS через `W·Rz(ERA)·Q`, полярное движение, WGS84 geodetic↔ITRS (`c2ixys`/`eors` и геодезия возвращают `Result` с проверкой домена), `observer_gcrs`; `no_std`, без `alloc`/`libm`, `forbid(unsafe_code)`. |
| `octant-stars` | Звёздный каталог: `Star`, `CatalogEpoch`, `StarError`, zero-copy `StarCatalog`/`StarEntry`/`StarEntries` над `OCTSTR1` (`OCTAUX1`, `aux_kind = 4`), `File` (`stars.octant`, `OCTANT_STARS_FILE`/`OCTANT_STAR_CATALOG_FILE`); `default = []` (`no_std`-ядро, без `alloc`/`libm`, `forbid(unsafe_code)`), опциональные `std`/`mmap`/`copy-fallback`; данных не содержит. |
| `octant-apparent` | Состояния `BarycentricState`/`GeometricState`/`EarthSunState`, `Site`/`ObserverState`, порты ERFA `Ab`/`Ld`/`Ldsun`/`Pmpx`/`Pmsafe`/`Starpm`/`Starpv`/`Pvstar`, `StarExt`, `apparent_star`/`apparent_body`, стадии `GeometricPlace`/`AstrometricPlace`/`ApparentPlace`; безусловно `no_std`, `forbid(unsafe_code)`, `LICENSE-ERFA`. |
| `octant-observer` | EOP/leap-парсеры (`finals2000A`, EOP 20 C04 0h, `leap-seconds.list`, `tai-utc.dat`; zero-alloc `parse_*_into` + `EopFile`/`LeapFile` под `std`), `Weather`/`Refraction`/`refco`, `observe`/`ObservedPlace`, `find_rise_set`/`find_meridional_transits`; `no_std`-ядро + `std`, `forbid(unsafe_code)`, `LICENSE-ERFA`. |
| `octant-catalog` | Allocation-free резолвер малых тел над `OCTCAT1` (`Catalog`/`File`, `TargetId`, `BodyName`, `Lookup`, `ResolveError`, `SmallBody`, `Elements`); `no_std`, `forbid(unsafe_code)`, фича фасада `small-bodies` (по умолчанию выключена). |
| `octant-pck` | Allocation-free читатель/вычислитель лунной PCK-ориентации над `OCTAUX1`/`OCTPCK1`: `Pck`, `LunarOrientation`, `Orientation`, `FrameInfo`, `Workspace`, `PckError`, `File` (`std`); Clenshaw значения+производной, `R = Rz(psi)·Rx(theta)·Rz(phi)`, `rotation_from_icrs` (frame bias ~20 mas), стык/зазор/`OutOfRange`; `no_std`-ядро, `std`/`mmap`/`copy-fallback`, `forbid(unsafe_code)`, фича фасада `pck` (по умолчанию выключена; влечёт `frames`/`time`). |
| `octant-events` | Безусловно `no_std`, allocation-free поиск событий: фазы Луны (`find_lunar_phases`), соединения/противостояния (`find_longitude_aspects`), минимальные расстояния, наибольшие элонгации, угловые пересечения, `Illumination`, координатные помощники из `ApparentPlace`; `forbid(unsafe_code)`, фича `iau2000a`; фича фасада `events`. |
| `octant` | Фасад, реэкспортирующий стабильный API (фичи `spk`, `jpl`, `elpmpp02`, `time`, `frames`, `frames-iau2000a`, `apparent`, `observer`, `events`, `small-bodies`, `pck` по умолчанию выключены; `elpmpp02` требует явного включения; `apparent`/`events` реэкспортируют `octant::stars`; `events` подразумевает `apparent`; `pck` подразумевает `frames`/`time`; `std`/`mmap`/`copy-fallback` пробрасывают `octant-stars?`; `std` пробрасывает `octant-observer?/std`; `frames-iau2000a` пробрасывает `iau2000a` в `octant-events?`). |
| `octant-tests` | Межкрейтовые интеграционные тесты и бенчмарки. |
| `xtask` | Автономный конвертер/проверяльщик данных (`convert`, `elp82b`, `planetary`, `elpmpp02` с `convert`/`check`, `spk` с `convert --source-manifest`/`inspect`/`dump`, `jpl` — псевдоним для `spk`, `catalog` с `build`/`verify`/`inspect`, `pck` с `inspect`/`convert`/`check`, `stars` с `inspect`/`convert`/`check`, `erfa` с `gen`/`check`), закреплённый `sha2`/SHA-NI, не публикуется. |

## Сборка

Тулчейн: стабильный Rust (проверено на 1.100.1), edition 2024 (MSRV 1.85; см.
`rust-toolchain.toml`).

```bash
cargo build --workspace --all-features
cargo test --workspace --all-features
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

## Данные

В рабочей копии сгенерированные аналитические контейнеры уже присутствуют:

```bash
cargo xtask check            # VSOP87 v6 containers
cargo xtask elp82b check     # ELP2000-82B v6 container

# VSOP87 in this checkout
export OCTANT_DATA_DIR="$PWD/data/vsop87/octant"

# Moon: switch the root in this checkout (an explicit path must stay inside it).
export OCTANT_DATA_DIR="$PWD/data/elp82b/octant"
export OCTANT_ELP82B_FILE="$PWD/data/elp82b/octant/elp82b.octant"
```

Файлы VSOP87 — `data/vsop87/octant/vsop87a.octant` … `vsop87e.octant`
(v6, линейные по-членные банки `OCTBANK5` с `ZERO_S`; всего 5 308 032 Б);
Луна — `data/elp82b/octant/elp82b.octant` (v6, `OCTBANK5`: 3 секции с
несколькими аргументами + 33 линейные секции, 37 872 члена, 1 135 616 Б).

Лунные данные ELP/MPP02 тоже **доступны только через загрузку** (явной
открытой лицензии на коэффициенты нет; IMCCE/SYRTE/Observatoire de Paris).
Загрузите и преобразуйте их в кэш вне репозитория:

```bash
scripts/fetch-elpmpp02.sh --dest "$HOME/.cache/elpmpp02"
cargo xtask elpmpp02 convert \
    --raw "$HOME/.cache/elpmpp02" \
    --out "$HOME/.cache/elpmpp02-converted" --variant all
cargo xtask elpmpp02 check \
    --raw "$HOME/.cache/elpmpp02" \
    --out "$HOME/.cache/elpmpp02-converted"
export OCTANT_DATA_DIR="$HOME/.cache/elpmpp02-converted"
export OCTANT_ELPMPP02_FILE="$HOME/.cache/elpmpp02-converted/elpmpp02-llr.octant"
```

Конвертер отказывается писать внутрь git-репозитория; ни исходные файлы, ни
два контейнера размером 1 444 928 Б (`elpmpp02-llr.octant`,
`elpmpp02-de405.octant`; 14 секций, 35 901 член) никогда не коммитятся и не
архивируются. Фича фасада `elpmpp02` (по умолчанию выключена) реэкспортирует
`octant::elpmpp02`. См. [`docs/elpmpp02.md`](docs/elpmpp02.md).

Планетные данные **не вендорены** (условия использования IMCCE). Загрузите и
преобразуйте их во временный каталог:

```bash
scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
cargo xtask planetary check   --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
export OCTANT_DATA_DIR=/tmp/octant-planetary-out
# Optional explicit path, confined to OCTANT_DATA_DIR:
export OCTANT_PLANETARY_FILE=/tmp/octant-planetary-out/vsop2013.octant
```

Ядра JPL DE / SPK **доступны только через загрузку** (никогда не коммитятся,
не архивируются и не поставляются в комплекте). Загрузите их с NAIF и
преобразуйте в численный контейнер v6:

```bash
./scripts/fetch-jpl-ephemeris.sh --dest /tmp/jpl-kernels --de440s
cargo xtask spk convert --raw /tmp/jpl-kernels/de440s.bsp --out /tmp/jpl-out/de440s.octant
# or: cargo xtask jpl convert ... (alias)
export OCTANT_DATA_DIR=/tmp/jpl-out
export OCTANT_SPK_FILE=/tmp/jpl-out/de440s.octant   # or OCTANT_JPL_FILE
```

Для DE441 передайте обе части в одну конвертацию (при перекрытиях побеждает
более поздний вход):
`cargo xtask spk convert --raw /tmp/jpl-kernels/de441_part-1.bsp /tmp/jpl-kernels/de441_part-2.bsp --out /tmp/jpl-out/de441.octant`.
`scripts/convert-jpl-ephemeris.sh` объединяет полную загрузку и конвертацию
(по умолчанию `~/.cache/jpl-kernels` и `~/.cache/jpl-converted`;
DE440s/DE440/DE441 и т. д.).
Опциональная фича фасада `jpl` реэкспортирует `octant::jpl` (`Body`,
`Ephemeris`, `File`, `EvalError`); `spk` реэкспортирует универсальный
`octant::spk`:

```rust
use octant::JulianDate;
// Cargo features: ["jpl"]
let file = octant::jpl::File::open_from_env()?;
let ephem = file.ephemeris()?;
let moon_geo = ephem.state_geo(octant::jpl::Body::Moon, JulianDate::J2000)?;
println!("Moon x = {:.9} AU", moon_geo.position.x);
```

Состояния геометрические, **экваториальные ICRF/J2000** в TDB (не
эклиптические, как у аналитических теорий), в а. е. и а. е./сутки (варианты
`*_km` — км и км/с). Гигантские планеты и Pluto разрешаются в сегменты
барицентра DE, когда сегмента планеты нет; планеты используют
`199/299/399/499/…`, когда он присутствует, с откатом к барицентру. См.
[`docs/jpl.md`](docs/jpl.md) для поддерживаемых ядер, правил поворота систем
координат, вывода тел и верификации.

Тот же SPK-конвейер преобразует **INPOP21a** (IMCCE, только загрузка,
SPICE-архивы ±100/±1000 лет) и **EPM2021 / EPM2021H** (ИПА РАН, только
загрузка, SPK type 20 velocity Chebyshev плюс малые тела) в контейнеры v6,
читаемые `octant-spk`/`octant-jpl`. Скрипты:
`scripts/fetch-numerical-sources.sh` (`--inpop21a --span 100|1000|both`,
`--epm2021 [--spk-only]`, `--epm2021h [--spk-only]`, возобновляемый `.part`,
`SHA256SUMS.<source>`) и `scripts/convert-numerical-sources.sh`
(`--inpop21a --span`, `--epm2021`, `--epm2021h --no-fetch`, `--out`,
`--no-fetch`, `--no-convert`); результаты размещаются в
`~/.cache/inpop21a-converted` и `~/.cache/epm-converted`. SPK-конвертер не
читает лунную либрационную PCK (`.bpc`); она обрабатывается отдельно
`scripts/fetch-lunar-pck.sh` + `cargo xtask pck convert` (см. ниже и
[`docs/pck.md`](docs/pck.md)). EPM2021H (~10,9 ГиБ SPK) полностью скачан и
преобразован в 22-секционный контейнер 10 941 680 064 Б (покрытие JD
−3 100 000 … 8 000 000; `epm2021h.bpc` не скачивался и не проверялся). Для EPM-
хостов `ftp.iaaras.ru` скрипт загрузки при ошибке TLS автоматически повторяет
запрос с `-k` и предупреждением в stderr (размер и SHA-256 проверяются;
`OCTANT_FETCH_INSECURE_TLS=1` — принудительно только для EPM-хостов). См.
[`docs/numerical-sources.md`](docs/numerical-sources.md).

Лунные либрационные PCK **EPM2021**, **INPOP21a m100** и эталонный **NAIF
DE421** — только fetch-only, вне git/`data/`/`.crate`/архива и под условиями
ИПА РАН / IMCCE / NASA/JPL; загрузка в кэш вне репозитория и конвертация в
`OCTAUX1`/`OCTPCK1`:

```bash
scripts/fetch-lunar-pck.sh --dest "$HOME/.cache/octant-pck" \
    --source epm2021 --accept-license
cargo xtask pck convert \
    --in "$HOME/.cache/octant-pck/moonlibr_epm2021.bpc" \
    --tf "$HOME/.cache/octant-pck/moonlibr_epm2021.tf" \
    --source-manifest "$HOME/.cache/octant-pck/manifest.json" \
    --body 301 --out "$HOME/.cache/octant-pck/lunar.octant"
cargo xtask pck check --in "$HOME/.cache/octant-pck/lunar.octant" --inspect
export OCTANT_DATA_DIR="$HOME/.cache/octant-pck"
export OCTANT_PCK_FILE="$HOME/.cache/octant-pck/lunar.octant"
```

`--source` также принимает `inpop`/`inpop21a-m100`, `naif`/`naif-de421` и
`all`; `--dry-run` печатает план без сети. EPM2021H и INPOP21a m1000 `.bpc`
скрипт не качает. Детали формата, типов 2/20, `.tf`, API и ограничений —
[`docs/pck.md`](docs/pck.md).

Чтобы установить релизный архив:

```bash
mkdir -p "$HOME/.local/share/octant"
tar --zstd -xf octant-data-v6.tar.zst -C "$HOME/.local/share/octant"
(cd "$HOME/.local/share/octant" && sha256sum -c SHA256SUMS)
export OCTANT_DATA_DIR="$HOME/.local/share/octant"
```

Текущий архив занимает **2 980 858 байт** с SHA-256
`df6345b4ad9e1f795312296adebb8b224a35e010986245592a157d32b3356069`; суффикс
`v6` соответствует `format_version` контейнера. Его 13 файлов содержат шесть
контейнеров (`vsop87a.octant` … `vsop87e.octant`, размеры 1 083 776 / 897 600 /
1 202 752 / 815 680 / 1 308 224 Б, и `elp82b.octant` 1 135 616 Б; все
v6/OCTBANK5), два манифеста теорий (`format_version = 6`,
`container = "v6"`), объединённый индекс `manifest.toml`, `NOTICE`, оба файла
`PROVENANCE` и `SHA256SUMS`. Он никогда не содержит VSOP2013/VSOP2010/
TOP2013/TOP2010, ELP/MPP02, INPOP21a, EPM2021/EPM2021H, данные JPL DE или
каталог малых тел; архив v5 заменён и удалён.

`OCTANT_DATA_DIR` должен содержать `vsop87a.octant` … `vsop87e.octant`;
добавьте туда `elp82b.octant` и, если они преобразованы, планетные/численные
контейнеры (`elpmpp02.octant`, `elpmpp02-llr.octant`, `elpmpp02-de405.octant`
входят в белый список путей). Каталог малых тел (`small-bodies.octant`,
имя также в белом списке) доступен через `OCTANT_CATALOG_FILE`/
`OCTANT_SMALL_BODIES_FILE` или `OCTANT_DATA_DIR/small-bodies.octant` — см.
[`docs/small-bodies.md`](docs/small-bodies.md). Явные пути для отдельных
вариантов (`OCTANT_VSOP87A_FILE` … `E`, `OCTANT_ELP82B_FILE`,
`OCTANT_ELPMPP02_FILE`, `OCTANT_PLANETARY_FILE`, `OCTANT_SPK_FILE`,
`OCTANT_JPL_FILE`) принимаются только внутри канонического корня
`OCTANT_DATA_DIR`; `OCTANT_DATA_DIR` обязателен всегда, когда задан явный путь
(иначе `LoadError::DataDirRequiredForExplicitPath`), а выходы за
пределы/симлинки отклоняются с `PathNotAllowed`/`SymlinkNotAllowed`.
Аналитические загрузчики ограничивают файлы 128 МиБ; численные и каталожные
загрузчики по умолчанию ограничены 16 ГиБ (`DataRoot::new_numeric`);
`OCTANT_MAX_FILE_SIZE` переопределяет предел.

Перегенерировать и проверить данные (требуются вендоренные исходные файлы):

```bash
cargo xtask convert          # writes v6 data/vsop87/octant/
cargo xtask elp82b convert   # writes v6 data/elp82b/octant/
cargo xtask check            # VSOP87 hashes + byte-for-byte reproducibility
cargo xtask elp82b check     # ELP2000-82B hashes + reproducibility
./scripts/package-data.sh    # builds and verifies dist/octant-data-v6.tar.zst
./scripts/verify-data.sh     # independent archive audit (chunk table/root, sizes, manifests)
```

## Использование

```rust
use octant::{
    DataRoot, JulianDate, Tdb,
    vsop87::a::{Body, File},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Or use File::open_from_env() with OCTANT_DATA_DIR.
    let root = DataRoot::new("data/vsop87/octant")?;
    let file = File::open(&root)?;
    let dataset = file.dataset()?;

    let state = dataset.state(Body::Earth, JulianDate::<Tdb>::J2000)?;
    println!(
        "x = {:.9} AU, vx = {:.12} AU/day",
        state.position.x, state.velocity.x
    );
    Ok(())
}
```

Вычисление вне окна валидности тела возвращает `EvalError::OutOfRange`.
Экстраполяция явная и опциональная: все аналитические теоретические крейты
(VSOP87, ELP2000-82B, ELP/MPP02 и планетарные) предоставляют
`validity(...) -> Option<(f64, f64)>` (JD, TDB; для планетарных принимает
тело) и `extrapolate() -> Extrapolating<'_>`, заимствованное представление,
пропускающее проверку диапазона. Численные эфемериды SPK/DE (включая
преобразованные INPOP21a/EPM) **не** экстраполируют.

Пакетное вычисление заполняет переданные вызывающим срезы и ничего не
выделяет:

```rust
let times: Vec<JulianDate<Tdb>> = /* ... */;
let mut states = vec![dataset.state(Body::Earth, times[0])?; times.len()];
dataset.states_into(Body::Earth, &times, &mut states)?;
```

Луна использует тот же загрузчик и формат контейнера:

```rust
use octant::elp2000::File;

let file = File::open_from_env()?; // OCTANT_ELP82B_FILE or OCTANT_DATA_DIR/elp82b.octant
let moon = file.dataset()?;
let lunar = moon.state(JulianDate::<Tdb>::J2000)?;
println!("longitude = {:.6} arcsec, distance = {:.6} km", lunar.longitude_arcsec, lunar.distance_km);
```

Опциональное обновление ELP/MPP02 использует те же единицы/систему координат
с вариантами LLR/DE405 (`octant::elpmpp02`, фича фасада `elpmpp02`):

```rust
use octant::elpmpp02::{File, Variant};

let file = File::open_from_env_variant(Variant::Llr)?; // OCTANT_ELPMPP02_FILE or variant file
let moon = file.dataset()?;
let cart = moon.state_cartesian(JulianDate::<Tdb>::J2000)?;
println!("X = {:.3} km, X' = {:.3} km/day", cart.x_km, cart.vx_km_per_day);
```

Лунная PCK-ориентация использует опциональную фичу фасада `pck`
(подразумевает `frames`/`time`; данные — сконвертированный `lunar.octant`):

```rust
use octant::pck::{LunarOrientation, Pck, Workspace};
use octant::time::{Epoch, Tdb};

// Cargo: features = ["pck"]; OCTANT_DATA_DIR + OCTANT_PCK_FILE (или
// OCTANT_LUNAR_PCK_FILE, или OCTANT_DATA_DIR/lunar.octant).
let bytes = std::fs::read("/path/to/lunar.octant")?;
let lunar = LunarOrientation::from_bytes(&bytes)?;
let epoch = Epoch::<Tdb>::J2000;
let orientation = lunar.orientation(epoch)?;
println!(
    "class={} phi={:.9} theta={:.9} psi={:.9} rad",
    lunar.frame().frame_class_id,
    orientation.angles[0],
    orientation.angles[1],
    orientation.angles[2]
);
let rot_icrs = lunar.rotation_from_icrs(epoch)?; // frame bias ~20 mas
let _ = (rot_icrs, Pck::from_bytes(&bytes)?, Workspace::default());
```

Полный API, синтетический/реальный примеры, CLI и лицензии —
[`docs/pck.md`](docs/pck.md).

Планетарные теории используют `octant-planetary` с `OCTANT_PLANETARY_FILE`
внутри `OCTANT_DATA_DIR` (только загрузка) или через `OCTANT_DATA_DIR`:

```rust
use octant::planetary::{Body, File, Theory};

let file = File::open_from_env(Theory::Vsop2013)?;
let dataset = file.dataset()?;
let state = dataset.state(Body::Mars, JulianDate::<Tdb>::J2000)?;
```

Смешанные планетарные и лунные системы используют `octant::system` (фича
`system`, включена по умолчанию): один вызов вычисляет список целей по
нескольким теориям в матрицу с приоритетом даты.
`System::with_planetary` регистрирует набор данных под его собственным
`Planetary::theory()`; `SystemBatch` индексируется через
`get(date, target)`; `SystemState::to_cartesian_au()` нормализует слоты
планет и Луны к а. е./а. е.-сутки.
`Parallelism::{Auto, Sequential, Dates, Targets, Both}` управляет
использованием rayon. См. [`docs/system.md`](docs/system.md) для правил
раскладки, единиц, ошибок и атомарности.

## Малые тела и каталог

`scripts/fetch-horizons-spk.sh` загружает SPK малых тел из JPL Horizons
(`--command 2060`, `95P` или `--des 20002060`) чанками не более 200 лет с
манифестом и SHA-256; `cargo xtask spk convert --source-manifest` переносит
provenance. `scripts/fetch-small-body-catalog.sh` (MPCORB и/или SBDB,
`--accept-license`, `--no-build`, `--force`) наполняет кэш вне репозитория;
`cargo xtask catalog build/verify/inspect` собирает, проверяет и смотрит
контейнер. Каталог доступен через `octant-catalog` и фичу фасада
`small-bodies`:

```rust
use octant::catalog::{BodyName, Catalog, Lookup};

let file = octant::catalog::File::open_from_env()?; // env или small-bodies.octant
let catalog: Catalog<'_> = file.catalog()?;
let chiron = catalog.resolve(Lookup::Name(BodyName("Chiron")))?;
println!("{}: SPK id {}", chiron.name, chiron.spk_id);
```

См. [`docs/small-bodies.md`](docs/small-bodies.md) для формата `OCTCAT1`,
MPCORB/SBDB-адаптеров, API и ограничений.

## Наблюдатель, видимые места и звёзды

Опциональные фичи фасада `apparent` (видимые места звёзд и тел,
`octant::apparent`/`octant::stars`) и `observer` (EOP/leap-парсеры,
рефракция, горизонт, восходы/заходы и транзиты, `octant::observer`) по
умолчанию выключены. `frames-iau2000a` включает IAU 2006/2000A в
`frames`/`apparent`/`observer`; `std` добавляет владеющие
`EopFile`/`LeapFile` и чтение файлов. EOP/leap-данные IERS в репозиторий,
`data/`, `.crate` и архив не входят — их загружает только локальный скрипт:

```bash
scripts/fetch-iers-eop.sh --dest "$HOME/.cache/octant-iers" \
    --kind all --accept-license     # --dry-run — план без сети
```

Минимальный пример (синтетические EOP и состояния Земли/Солнца):

```rust
use octant::apparent::{
    BarycentricState, EarthSunState, ObserverState, Site, Star, StarExt,
};
use octant::frames::PnModel;
use octant::observer::{Refraction, Weather, observe};
use octant::time::{EopSample, EopTable, Epoch, LeapTable, Tai};

// Cargo: octant = { default-features = false, features = ["observer"] }
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let leap = LeapTable::iers();
    let samples = [
        EopSample { mjd_utc: 51_544, ut1_minus_utc: 0.0, xp: 0.0, yp: 0.0, dx: 0.0, dy: 0.0 },
        EopSample { mjd_utc: 51_545, ut1_minus_utc: 0.0, xp: 0.0, yp: 0.0, dx: 0.0, dy: 0.0 },
    ];
    let eop = EopTable::new(&samples, "synthetic")?;
    let deg = core::f64::consts::PI / 180.0;
    let site = Site::new(37.6173 * deg, 55.7558 * deg, 150.0)?;
    let earth = BarycentricState::from_au_per_day([1.0, 0.0, 0.0], [0.0; 3])?;
    let sun = BarycentricState::from_au_per_day([0.0; 3], [0.0; 3])?;
    let earth_sun = EarthSunState::new(earth, sun)?;
    let tai = Epoch::<Tai>::from_jd_parts(2_451_545.0, 0.0)?;
    let observer = ObserverState::from_tai(
        site, tai, &leap, &eop, PnModel::Iau2006_2000B, |_tdb| Ok(earth_sun),
    )?;
    let star = Star::from_julian_year_tdb(
        1.234, 0.4, 0.0, 0.0, 0.0, 0.0, 2000.0,
    )?;
    let apparent = star.apparent(&observer, PnModel::Iau2006_2000B)?;
    let observed = observe(
        &apparent, &observer, Refraction::Standard(Weather::standard_optical()),
    )?;
    println!(
        "az = {:.6} rad, alt = {:.6} rad",
        observed.azimuth_rad, observed.altitude_rad
    );
    Ok(())
}
```

Подробности (парсеры EOP/leap и `EopFile`/`LeapFile`, `apparent_body` с
адаптером состояния, `find_rise_set`/`find_meridional_transits`, ограничения
и лицензии) — [`docs/observer.md`](docs/observer.md); IAU 2006/2000A и
системы отсчёта — [`docs/astronomy.md`](docs/astronomy.md).

## Звёздный каталог и астрономические события

Звёздный каталог `stars.octant` (`OCTAUX1`/`OCTSTR1`) строится локально из
Hipparcos-2 `hip2.dat` и/или Gaia CSV/TSV/ECSV-подвыборки: скрипт
`scripts/fetch-star-catalog.sh` (fetch-only, `--accept-license`, кэш вне
репозитория) загружает закреплённый Hipparcos-2 с CfA-зеркала VizieR или
регистрирует локальный Gaia-файл/одну ADQL-выборку с `TOP N`; конвертер
`cargo xtask stars convert` объединяет входы в v6-контейнер, `inspect`/
`check` проверяют результат. Данные Hipparcos-2 (статус лицензии неясен) и
Gaia (CC BY-NC 3.0 IGO) — только локальные, не входят в git/`data/`/`.crate`/
архив; полный Gaia не поддерживается. Крейт `octant-stars` даёт `StarCatalog`,
`StarEntry`, `File` (фичи `std`/`mmap`/`copy-fallback`; ядро `default = []`
остаётся `no_std`); см. [`docs/stars.md`](docs/stars.md).

Астрономические события вынесены в `octant-events` (безусловно `no_std`,
без эфемеридных зависимостей) и доступны через фичу фасада `events`
(подразумевает `apparent`, реэкспортирует `octant::events`; `events` не
входит в `default`; `frames-iau2000a` добавляет IAU 2006/2000A и в события):

```rust
use octant::events::{Direction, Illumination};
use octant::stars::StarCatalog;
use octant::time::{Epoch, Tdb};

// Cargo: octant = { default-features = false, features = ["events", "std", "mmap"] }
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = Epoch::<Tdb>::from_mjd(51_544.0)?;
    let body = Direction::new([1.0, 0.0, 0.0])?;
    let sun = Direction::new([-1.0, 0.0, 0.0])?;
    let full = Illumination::from_apparent_directions(body, sun)?;
    println!("illuminated fraction = {:.3}", full.fraction);

    let bytes = std::fs::read("/path/to/stars.octant")?;
    let catalog = StarCatalog::from_bytes(&bytes)?;
    if let Some(entry) = catalog.find_by_id(32_349) {
        println!("{}: RA = {:.10} rad", entry.name(), entry.star().ra_rad());
    }
    Ok(())
}
```

События (фазы Луны, соединения/противостояния, минимальные расстояния,
наибольшие элонгации, угловые пересечения, освещённость) — в
[`docs/events.md`](docs/events.md). Видимая величина (S3), затмения, покрытия,
транзиты и внешние эфемеридные golden-даты (план интеграционных тестов) в
MVP не входят.

## Производительность

Аналитический вычислитель выбирает ядро один раз на набор данных. **AVX2
256-бит (4×`f64`) — основной SIMD-путь**, и `Strategy::Avx2` выбирается первым,
когда CPU поддерживает AVX2+FMA. SSE4.1 (2 полосы) и переносимое scalar-ядро
служат запасными вариантами для CPU без AVX2, для сборок `force-scalar` и для
аргументов за пределами линейного сокращения полинома (они идут по эталонному
пути). Численный читатель использует равномерную сетку с индексацией O(1)
через zero-copy-представление `ChebFast`, предвычисленные пути графа (все
пары для ≤ 64 узлов, откат к прямому ребру), кэши `Workspace` (`FastPathCache`,
табличные/MDA-брекеты, план Эрмита/коэффициенты Ньютона, разобранные записи
MDA, `ChebTableCache`), `ChebVelocityFast` для кодировки 3 (SPK type 20:
O(1) индекс, contiguous-срез, `chbigr3` на 3 компоненты бит-в-бит),
трёхкомпонентные Tabular-ядра (`lgresp3`/`lgrint3`/`hrmesp3`/`hrmint3`/
`lgrint_planned3`/`hrmint_planned3`) с const-generic стековыми буферами
(окно ≤ 8) и contiguous-срезами (plan-путь type 18 применяет кэшированный
`1/denom` — последние биты отличаются, тесты допусков проходят), `FastCheb`,
компактные фиксированные записи с точной полезной нагрузкой
(выравнивание 8 байт; устаревшие дополненные записи всё ещё принимаются) и
const-generic AVX2+FMA-ядра Кленшоу `K = 1..16` для трёх компонент в
`octant-series` (`chebyshev_eval_3comp_*`, 4 даты/4 запроса, диспетчеризация
один раз через `ChebKernel`), с теми же откатами
`force-scalar`/SSE4.1/scalar. Однодатные суммы `Strategy::Shared` планетарных
теорий используют безопасные ядра `KernelSet::sum_terms_1date_*`
(AVX2/SSE4.1/переносимое, побитово идентично scalar). Передавайте
переиспользуемый `Workspace` в методы `*_with` в горячих циклах; он `Copy`,
не выделяет память и занимает **2880 Б** после OPT-B (ранее 2856 Б). Холодный
одиночный вызов Tabular без `Workspace` примерно в 1,45× быстрее, с
`Workspace` — ~8× (кэш окон).

Текущие раунды оптимизаций (подробные таблицы и методика — в
[`docs/benchmarks.md`](docs/benchmarks.md)):

- **OPT-A — ELP/MPP02 и SIMD полиномиальных фаз:** `octant-series`
  предоставляет `PolyPhaseBank` + `KernelSet::poly_phase` (AVX2+FMA 8
  термов/итерацию, SSE4.1 2, portable/Scalar/Reference, `no_std`/`libm`;
  существующие ядра не менялись). `octant-elpmpp02` раскладывает фазы секций
  в 5 плоскостей один раз при загрузке (порядок Fortran `READFILE`),
  `state_cartesian` в парном замере 633 945 → 314 994 нс (**2,01×**),
  `state_batch` 1,83–2,17×, инструкций ≈2,15× меньше (~18,6 на терм);
  `state`/`state_batch` без аллокаций, `state_batch` бит-идентичен `state`;
  загрузка `from_bytes` `HeaderOnly` 4,19 → 2,55 мс (1,64×), `Payload`
  5,58 → 4,02 мс (1,39×), аллокации 3 → 1 (блок 1 436 040 Б), повторный
  `File::dataset` — 0 аллокаций.
- **OPT-B — SPK/JPL/INPOP/EPM:** EPM2021 (SPK type 20) Луна `single_ws`
  274,7 → 110,5 нс (**2,49×**), `single_nows` 2,16×, `batch4/64/1024`
  2,38–2,57×, `states_many` 2,19–2,41×; DE440s/INPOP `single` в шуме (~1,0×/
  0,95×), `batch` 0,90–0,98, `states_many` 1,45×/1,39×; `octant-jpl` DE440s
  Mars/Jupiter `single` 13,5×/14,25× (битовая маска planet-centered банков
  при создании), Mars `batch64` 1,43×; синтетика enc3 2,1–2,7×, tab8
  2,3–2,4×, tab13 ~2×/1,3×, tab18 2,2–2,8×, MDA 1,3–1,6×, ChebTable 1,6–2,2×;
  `Kepler`/`Elements` не менялись. `Ephemeris::from_bytes` — 43/43/60 → 5–6
  аллокаций (DE440s/INPOP/EPM; `File` 46 → 9), время загрузки в шуме.
- **OPT-C — аналитика/System/аллокации:** VSOP87 `build_checked` (один проход
  валидации+кэша, нативные срезы, fallback unaligned/BE), `states_for_bodies_into`
  одного тела без rayon; ELP2000 предвыделение `Vec`; планетарные —
  предвыделение, нативный fast-path `fill_trig_4dates`, `Dense` батчит 32
  члена через `KernelSet::sin_cos_batch` (бит-идентично): VSOP2013 EMB `Dense
  state_with` 5,071 → 3,252 мс (0,64×, −8,7 % инструкций), `batch64` 551,1 →
  415,8 мс (0,75×), TOP2013 Jupiter `Dense state_with` 0,715 → 0,389 мс
  (0,54×); `Shared`/VSOP/ELP/System 64/1000 — паритет в шуме, биты совпали.
  System `InlineList` до 16 целей inline (spill в heap для длинных), 1-датный
  план `Sequential`/`Dates` — 0 аллокаций (было 6/336 Б), 64/1000 steady 0/0.
  Загрузка: VSOP87A `from_bytes` 2,24 → 1,36 мс (0,65×), `File::dataset` warm
  0,85 → 0,38 мс (0,45×), `File` open+dataset `Payload` 2,08 → 1,75 мс,
  `HeaderOnly` 1,29 → 0,97 мс; аллокации ELP82B 9/38 408 → 5/26 416 Б (`File`
  12 → 8), VSOP2013 54/333 376 → 12/148 456 Б, TOP2013 34/250 736 → 8/94 552 Б.
  Остаточные: `File::open` 3/376 Б, планетарный parallel-batch 4–5
  вызовов/6–7,6 КБ (rayon), `Planetary::bodies()` `Vec`. Проверки: 14/14
  хешей base/current совпали, `cargo test --workspace --all-features --locked`
  812 passed / 0 failed / 2 ignored, `xtask` 103, `fuzz_like` 1264 seeds.

Историческая база Y3 (предвалидированные индексы): `ValidatedTermIndices`
пропускает скан индексов на каждом вызове после одной валидации при загрузке;
парные медианы 15/16 положительных, медиана **+1,98%** (геом. среднее +2,18%;
Mercury `state_with` 1219,1 → 1178,7 мкс +3,43%, Jupiter 1393,3 → 1380,4 мкс
+0,93%, EMB 1249,6 → 1184,9 мкс +5,46%; System 1-date `Sequential`
5,170 → 4,992 мс +3,56%, `Auto` 5,141 → 4,950 мс +3,87%), инструкции
−1,27–1,45%, батч 4/64/512 и другие теории в пределах шума, все хеши выходов
побитово идентичны. `Dense` в Y3 оставался скалярным; в OPT-C он получил
батч по 32 члена через `sin_cos_batch` (бит-идентично).

Историческая регрессия аналитики v4 относительно базовой линии master
`6b6d58b` (двойной harness, тихий прогон, минимум из 9 серий; отношения на
той же машине) остаётся в пределах шума для существующих теорий и
`System`/времени загрузки (0,90–1,06); разбор заголовка VSOP растёт на +2–5 %
из-за 128-байтовых секций. Размеры закоммиченных файлов выросли на
+0,03–0,22 %.

JPL вычисления/SIMD (историческая базовая линия O1 до X1–X3, Y2 и OPT-B:
`a8f1cbf`, release, taskset, 9 чередующихся раундов на шумном хосте с
loadavg 12–20 — отношения/порядок, а не чистые абсолютные значения):
`de440s` одно состояние 1621/2127 → 191/223 нс (8,5×/9,5×), с Workspace
777/899 → 162/192 нс (4,8×/4,7×); `de440` одиночное 8,5×/4,9×; Moon с
Workspace ~4,3–5,4×, Mars ~2,6–4,5×; батчи `de440s` 2,7–3,3×; `states_many`
4×1 7,3–9,5×, 4×4 3,4–3,6×/6,4–6,5×; `mar099s` 2,5–4,1×, `jup349` 2,5–4,6×;
Tabular `codes_300ast` 8,2–8,5× (Workspace) / 6,5–6,9× (батч 64); `sat393`
Elements 2,1×/1,35×; `ison` MDA 2,2×/1,8×; `siding` MDA ~1,8×; `c2013a1`
3,1–3,7× одиночное / ~1,9× батч 1024; AVX2 против candidate scalar ~4,1×
одиночное, 2,0–3,1× батч. Точность базовая линия против candidate на 2675
состояниях по всем реальным контейнерам: худшая абсолютная разница
9,54e-7 км (`de440s`/`de440`), относительная ≤ 1,75e-13 (Tabular),
`sat393`/`ison` точно, `juno` 1,78e-15; счётчики инструкций аналитики не
изменились.

Загрузка/конвертация (историческая эпоха v4 O2, базовая линия до X1–X3, та же
оговорка о загруженном хосте; текущие вычисления/аллокации — OPT-A/B/C в
разделе «Статус» выше, а Y2 — историческая база загрузки/конвертера в
`docs/benchmarks.md`): параллельная чанковая валидация численных банков
(≥ 1 МиБ банки, > 1 рабочий поток, только внутри уже параллельного пути
контейнера) сократила `c2013a1` 30,4 → 13,6 мс и `sat480` 36,1 → 15,2 мс;
однопроходный `File::ephemeris` сократил DE440s 43,5 → 35,1 мс (1,29×) и
DE440 232 → 175 мс (1,47×); DE441 `parse Payload` 4245 → 3804 мс (~1,11×);
конвейер конвертера сократил DE440s 0,50 → 0,33 с, DE440 1,66 → 0,82 с,
DE441 71,1 → 51,3 с (1,39×) при неизменном RSS (~3,25 ГБ) и побитово
идентичном выходе. Инкрементальные X1–X3 (та же оговорка о шумном хосте;
отношения и детерминированные подсчёты): компактные записи сократили
преобразованный набор JPL 6 278 667 328 → 5 912 367 104 Б (−5,834%) при
побитово идентичных выходах и без замедления конвертации (`de441` парно
137,72 → 122,45 с; `File::open+ephemeris` min 4114 → 3013 мс);
однопроходная загрузка аналитики сократила VSOP2013 `Payload` 0,669×
(min 134,598 → 88,993 мс), TOP2013 0,700×, VSOP2010 0,725×, VSOP87A 0,746×,
ELP82B 0,907×; однодатные SIMD-суммы членов планетарных теорий сократили
инструкции состояния Jupiter 10,476B → 5,469B (−47,8%) и медиану
однодатного Mercury 1254 → 795 мкс (1,58×), Jupiter 1450 → 1004 мкс (1,44×),
Mars 1183 → 906 мкс (1,31×), EMB 1159 → 934 мкс (1,24×), min 1,04–1,22×,
при побитово идентичных хешах по всем телам. Исторически относительно прежней
раскладки контейнера Чебышёва: одиночное состояние 3,7×, батч 4/64/1024
8,8–10,7×, AVX2 против scalar ~1,6–1,7× на батчах. Полные таблицы, условия и
исторические измерения находятся в [`docs/benchmarks.md`](docs/benchmarks.md).

Точность текущей сборки: официальный оракул `vsop87.chk` проходит все 420
записей A–E, эталонная сетка `.ctl` планетарных теорий имеет худшую разницу
5,106×10⁻¹¹ при допуске 5,198×10⁻¹¹ (дальнодиапазонные векторы Чебышёва
4,814×10⁻⁹ а. е. при 10⁻⁸ а. е.), ELP2000-82B совпадает с Table H notice в
пределах 5,241×10⁻⁶ км (допуск 10⁻⁵ км), ELP/MPP02 LLR/DE405 совпадают с
Table 8 PDF в пределах 1e-3 км (официальные максимумы 4,35e-6/1,94e-5 км); в
OPT-A реплика Fortran `READFILE`/`EVALUATE` на 41 + 16 датах уложилась в
допуски 1e-4 км / 1e-3 км/сутки (официальная сетка в этом раунде не
запускалась; ранее полная сетка 2 407 дат дала 3,108e-5/2,357e-5 км), и
`de440s`/`de440` совпадают с Horizons до 0,0056 м (Earth J2000), 0,158 м
(Mars 2025) и 2,003 м (Moon 2025; различие подгонки DE440s против DE441).
Преобразованные геоцентрические состояния Луны INPOP21a/EPM2021 находятся в
пределах 1,9–2,3 м / 0,7–2,0 м от DE440s в J2000/2025 (гелиоцентрическая
планетарная диагностика в `docs/numerical-sources.md`). Сравнение базовой
линии O1 с candidate на 2675 состояниях по всем реальным контейнерам даёт
худшую абсолютную разницу 9,54e-7 км (`de440s`/`de440`) и относительную
≤ 1,75e-13 (Tabular); тесты и проверки Horizons проходят. OPT-C: 14/14 хешей
base/current совпали, `cargo test --workspace --all-features --locked` — 812
passed / 0 failed / 2 ignored, `xtask` 103, `fuzz_like` 1264 seeds.

## `unsafe` и безопасность

В workspace `unsafe` ограничен тремя файлами крейтов (пять атрибутов
`#[allow(unsafe_code)]`): `octant-data/src/mmap.rs` (отображение памяти только
для чтения, одно разрешение), `octant-data/src/container.rs` (проверенные
zero-copy-хелперы `F64Array`/`I16Array`/`U16Array::as_slice`, три разрешения)
и `octant-series/src/sincos/x86.rs` (основное AVX2-ядро и запасное SSE4.1,
одно разрешение). `octant-data` и `octant-series` используют
`#![deny(unsafe_code)]` только с этими исключениями; все остальные крейты,
включая `octant-spk`, `octant-jpl`, `octant-catalog`, `octant-pck`,
`octant-time`, `octant-frames`, `octant-stars`, `octant-events`,
`octant-apparent` и `octant-observer`, используют `#![forbid(unsafe_code)]`.
В `xtask` есть одно отдельно проверенное разрешение в
`xtask/src/spk/mmap.rs` для отображения входов SPK; CI-задача `unsafe-audit`
обеспечивает соблюдение обоих списков разрешений. Парсер никогда не паникует
на произвольных байтах и проверяет границы, выравнивание, конечность, enum'ы,
нулевое дополнение и контрольные суммы; см. [`THREAT_MODEL.md`](THREAT_MODEL.md)
и [`SECURITY.md`](SECURITY.md).

## Атрибуция данных и лицензирование

Исходный код распространяется по `MIT OR Apache-2.0`. Данные VSOP87 и
ELP2000-82B считаются общественным достоянием, с атрибуцией Bretagnon &
Francou (1988) и Chapront-Touzé & Chapront (1983, 1988) соответственно,
распространяются IMCCE; они **не** перелицензируются под лицензии кода.
MPCORB (Minor Planet Center), SBDB (JPL SSD) и Horizons SPK — внешние
источники, доступные **только через загрузку** (`--accept-license`, Fair Use,
NASA/JPL SSD); их данные не входят в git, архив или крейты.
VSOP2013/VSOP2010/TOP2013/TOP2010 доступны только через загрузку и не
перераспространяются. ELP/MPP02 (IMCCE/SYRTE, явной открытой лицензии нет),
INPOP21a (IMCCE Legal Notice), EPM2021/EPM2021H (IAA RAS Terms of Use),
лунные либрационные PCK `.bpc`/`.tf` INPOP21a/EPM2021 и эталонный NAIF
DE421 (условия ИПА РАН / IMCCE / NASA/JPL; только локальная конвертация
`cargo xtask pck convert`), ядра JPL/NAIF SPK и EOP/leap-данные IERS
(`finals2000A`, EOP 20 C04, `leap-seconds.list`; скрипт
`scripts/fetch-iers-eop.sh`) доступны только через загрузку и
преобразуются/хранятся локально; проект их не поставляет и не
перелицензирует. Hipparcos-2 (CDS I/311, van Leeuwen 2007; лицензия неясна)
и Gaia (CC BY-NC 3.0 IGO, ESA/Gaia/DPAC) тоже доступны **только через
загрузку** (`scripts/fetch-star-catalog.sh`, `--accept-license`, атрибуция;
никакого кросс-матчинга и перелицензирования), как и производные
`stars.octant`/`hipparcos2.octant`/`gaia-subset.octant`. Формулы, портированные в `octant-time`,
`octant-frames`, `octant-apparent` и `octant-observer`, и сгенерированные
таблицы (включая IAU 2006/2000A `tables_2000a.rs` из `nut00a.c`) происходят
из ERFA v2.0.1 (BSD-3-Clause; `data/erfa/`, `LICENSE-ERFA` в крейтах
`octant-time`/`octant-frames`/`octant-apparent`/`octant-observer`, см.
[`data/erfa/PROVENANCE.md`](data/erfa/PROVENANCE.md),
[`docs/astronomy.md`](docs/astronomy.md) и [`docs/observer.md`](docs/observer.md)).
`octant-stars` и `octant-events` содержат только собственный код;
`octant-pck` не содержит собственных ERFA-производных файлов/таблиц и
`LICENSE-ERFA` не требует (использует frame bias из `octant-frames`).
Прочитайте [`NOTICE`](NOTICE),
[`docs/licenses.md`](docs/licenses.md) и оба файла
[`data/vsop87/PROVENANCE.md`](data/vsop87/PROVENANCE.md) и
[`data/elp82b/PROVENANCE.md`](data/elp82b/PROVENANCE.md) перед
перераспространением данных.
