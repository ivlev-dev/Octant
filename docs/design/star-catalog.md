# Звёздный каталог `OCTAUX1` (`aux_kind = 4`, `aux_schema = 1`)

Статус: **проектная спецификация MVP (реализовано)**. Ветка `feat-astronomy`,
база `46e3bfc`; реализация — `octant-data/src/star.rs`, `crates/octant-stars/**`,
`xtask/src/stars/**`, `scripts/fetch-star-catalog.sh`, тесты
`octant-data/tests/stars.rs` и `octant-stars/tests/**`. Фактическое
состояние, реальные размеры/эталоны и ограничения —
[`../stars.md`](../stars.md). Синтетическое fuzz-семя
`synthetic/star-catalog.octant` и обход `StarCatalogBank` добавлены в
генератор/`common.rs`/`fuzz_like` (см. `fuzz/README.md`); реальные
Hipparcos/Gaia в репозиторий не входят.

Область: формат банка `OCTAUX1` для звёздного каталога, парсер/API
`octant-data`, загрузчик/каталог `octant-stars`, конвертер `xtask stars`,
fetch-only скрипт `scripts/fetch-star-catalog.sh`, тесты и этапность.
EOP (`aux_kind = 1`), leap (`aux_kind = 2`) и PCK (`aux_kind = 3`) этим
документом не меняются. `OCTCAT1` (каталог малых тел) — другой формат и крейт
`octant-catalog`.

Обозначения:

- **MVP** — объём первой реализации звёздного каталога.
- **fetch-only** — файл скачивается/создаётся локально пользователем и
  никогда не коммитится, не вендорится, не попадает в `.crate`, `data/` и
  релизный архив.
- **проверено** — факт подтверждён скачиванием/разбором реального
  каталога в `/tmp/opencode/stars` (вне worktree) 2026-12-22;
- **не проверено** — взято из постановки/документации без реальной выгрузки;
- Все многобайтовые числа в бинарном формате — little-endian; `f64` —
  IEEE-754 binary64; смещения в payload — байты от начала payload
  (`bank[data_off .. data_off + data_len]`), если не сказано иное.
- `mask`/`flags` проверяются на закрытость: неизвестный установленный бит —
  ошибка, а не «игнорировать».

---

## 0. Итоговые решения

| Вопрос | Решение | Обоснование |
|---|---|---|
| Оболочка | Существующий `OCTAUX1` (`bank_kind = 4`, `aux_kind = 4`, `aux_schema = 1`, `service_id = 5`, `bank_mode = 4`) + payload `OCTSTR1\0` (128-байтовый заголовок) | Регистрация `aux_kind = 4`/`service_id = 5` уже есть в `octant-data`; новый формат не требует v7 |
| Схема | Только `(aux_kind = 4, aux_schema = 1)`; иные схемы → `UnsupportedAuxSchema { aux_kind: 4, found }` | Закрытая версия раскладки; будущие изменения — `aux_schema = 2` |
| Раскладка данных | Фиксированная SoA-раскладка: 13 колонок в фиксированном порядке, каждая колонка непрерывна, начало колонки выровнено на 8 Б, блок астро­метрии — на 64 Б, все промежутки/хвосты нулевые | Компактно, детерминированно, zero-copy, без `unsafe`; парсер читает `from_le_bytes` по проверенным смещениям |
| `ref_epoch` | `i32` день + `f64` секунды суток `[0, 86_400)` (split Julian day TDB; `day = Epoch<Tdb>::day()`, `day 0` = 2000-01-01 00:00) | Не теряет точность `Epoch<Tdb>` (JD в одном `f64` имеет ULP ~40 мкс на 2.45e6 сут); 4 Б на звезду вместо 8; диапазон `octant-time` `[-2_483_283, 2_921_939]` помещается в `i32` |
| RV | Флаг бит 0 `HAS_RV`; при сброшенном флаге поле `radial_velocity_km_per_s` обязано быть `0.0` (допускается `-0.0`), при установленном — finite `|rv| <= 1e5` км/с | Hipparcos-2 не содержит RV; Gaia RV часто NULL; не выдаём отсутствие за ноль |
| Имена | Опционально в MVP: SoA-колонки `name_off: u32` (от начала пула), `name_len: u16`, `reserved: u16`; пул UTF-8 в конце payload; имена упакованы подряд в порядке `source_id` | Полезно для отображения/отладки (`HIP 32349`); стоимость Hipparcos ~1.2 МБ; пул без имён отсутствует (off=len=0) |
| Фотометрия/качество | **Вне MVP**: `Hpmag`, `phot_g_mean_mag`, `ruwe`, ошибки, `Sn`/`So`, `parallax_error` и т.п. не хранятся в `schema = 1` | Не влияет на астрометрию; не раздуваем формат; при необходимости — `aux_schema = 2` |
| `source_id` | `u64`, `> 0`, строго возрастает по всей таблице; дубликаты (в т.ч. между Hipparcos и Gaia) запрещены | Бинарный поиск прямо по непрерывной колонке `source_id: u64[N]`; отдельный id-индекс не нужен и не может рассинхронизироваться |
| `aux_index` | В `schema = 1` отсутствует строго (`aux_index_off = aux_index_len = 0`); угловой индекс (HEALPix/RA-дерево) — не в MVP | Будущая `aux_schema = 2` сможет занять регион `aux_index`; в MVP поиск только по `source_id` и индексу |
| TLV/features | `OCTAUX1.required_features = 0`, `flags = 0`; optional `OCTEXT1` валидируется общим парсером; payload `flags = 0`, `reserved` 88..128 = 0 | Никаких новых обязательных фич; неизвестный критический тег `OCTEXT1` отклоняется |
| Лимиты | `entry_count <= 10_000_000` (`MAX_RECORDS_PER_BANK`), `name_len <= 256`, `name_pool <= 64 МиБ`, `entry_count > 0`; вход конвертера — текстовые лимиты (см. §5) | Защита от раздувания/переполнений; полный Gaia (≈1.8 млрд) сознательно не поддержан в MVP |
| Ошибки | Новых вариантов `DataError` не вводим: `UnsupportedAuxKind`, `UnsupportedAuxSchema`, `UnsupportedBankVersion`, `BadBankFlags`, `UnsupportedFeature`, `CorruptExtension`, `UnsupportedExtensionTag`, `CorruptAuxBank`, `NonFiniteAuxValue { aux_kind: 4, row, field }`, `InvalidSection` | Минимальная дельта публичного enum; детали `NonFiniteAuxValue` — коды полей ниже; структурные/доменные нарушения — `CorruptAuxBank` |
| `octant-data` | Новый модуль `src/star.rs`: `StarCatalogBank`, `StarRecord`, `StarEpoch`, `Stars`; методы `AuxBank::star_catalog`, `Section::star_catalog`, `Container::star_catalog`; `Container::parse` валидирует `(4, 1)` нетерпеливо | Как `OCTPCK1`; zero-copy, zero-alloc, no_std, `#![deny(unsafe_code)]` |
| `octant-stars` | Добавить зависимость `octant-data` (`default-features = false`) и фичи `std`, `mmap`, `copy-fallback`; **`default = []` сохраняется**; `StarCatalog`/`StarEntry`/`File`; `File` только под `std` + (`mmap`/`copy-fallback`) | Не ломает `Star`/`CatalogEpoch`; `octant-apparent` остаётся no_std; `File` — по образцу `octant-catalog` |
| Имя/файл загрузчика | `stars.octant` (allowlist в `octant-data/src/path.rs`), `OCTANT_STARS_FILE`, алиас `OCTANT_STAR_CATALOG_FILE`; явный env-путь внутри `OCTANT_DATA_DIR` | Один канонический bundled-имя; `hipparcos2.octant`/`gaia-subset.octant` подключаются явным `OCTANT_STARS_FILE` |
| `xtask stars` | `inspect`, `convert --hipparcos FILE --gaia FILE --provenance FILE --out FILE`, `check`; самостоятельный writer/verifier без зависимости от библиотечных крейтов (как `xtask pck`) | `xtask` — отдельный workspace; независимая проверка формата |
| Вход Hipparcos | Только сырой CDS `hip2.dat` (276 Б/строка, `RArad`/`DErad` в радианах); VizieR TSV/CSV с колонкой `RArad` в `deg` не подавать без явной конвертации | Разные единицы в raw и VizieR-выгрузке — главный источник ошибок |
| Вход Gaia | CSV/TSV/ECSV с заголовком; колонки `source_id,ra,dec,parallax,pmra,pmdec`; опционально `radial_velocity`, `ref_epoch`; эпоха из колонки или `--gaia-epoch`, не хардкодить | DR3 — 2016.0, DR4 ожидается 2017.5; поддерживаем подвыборку и локальные экспорты |
| Слияние источников | Hipparcos и Gaia — разные `source_id` (HIP малые, Gaia 64-битные), не сливаем по имени/координатам; объединяем записи и сортируем по `source_id`; дубликат `source_id` — ошибка | Нет неявного кросс-матчинга; предсказуемость |
| Скрипт загрузки | `scripts/fetch-star-catalog.sh`: Hipparcos-2 (fetch-only, pinned URL/размер/SHA, `--accept-license`), Gaia только `--gaia-file` и опционально `--gaia-query` с `TOP`/лимитами, `--accept-license`; вне git; атомарный манифест | Gaia CC BY-NC 3.0 IGO; Hipparcos — неясный/ограниченный статус; нельзя качать 757 ГБ и нельзя коммитить |
| Данные в репозитории | Никаких реальных Hipparcos/Gaia данных в git, `data/`, `.crate`, fuzz-корпусе или архиве; только синтетические тесты; реальные файлы — env-gated `#[ignore]`/skip | `security-astronomy.md` §1.3 п. 8, `licenses.md` |

---

## 1. Проверенные факты о реальных каталогах

Все скачивания при подготовке спецификации выполнялись только в
`/tmp/opencode/stars` (вне worktree); ничего из этого не добавляется в git.

### 1.1. Hipparcos-2 (CDS I/311, van Leeuwen 2007)

**Источники и доступность.** Канонический CDS-каталог —
<https://cdsarc.cds.unistra.fr/viz-bin/cat/I/311> (I/311, Hipparcos, the New
Reduction). В проверочной сессии 2026-12-22 основной CDS-хост на пути
`/ftp/I/311/...` отдавал HTML 404 «Page unavailable»; рабочим оказалось
зеркало VizieR CfA:

- <https://vizier.cfa.harvard.edu/ftp/cats/I/311/ReadMe>
- <https://vizier.cfa.harvard.edu/ftp/cats/I/311/hip2.dat.gz>

Также работал ASU-запрос VizieR:
`https://vizier.idia.ac.za/viz-bin/asu-tsv?-source=I/311/hip2&HIP=32349&-out.all=1`.
**Важно:** VizieR ASU/TSV/CSV отдаёт `RArad`/`DErad` уже в `deg`, а не в
радианах; сырой `hip2.dat` — в радианах. Это проверено сравнением: для
HIP 32349 в `hip2.dat` `RArad = 1.7678185359`, в ASU — `101.28854105 deg`.
Конвертер (`xtask stars convert --hipparcos`) принимает **только сырой
`hip2.dat`** (276 Б/строка), не ASU-выгрузку.

**Проверенные значения (2026-12-22, зеркало CfA):**

| Файл | Размер, Б | SHA-256 | Статус |
|---|---:|---|---|
| `ReadMe` | 10 375 | `6c017925d658447d40983da3b459ba16bf9789c8f7573e263952c75692622499` | проверено |
| `hip2.dat.gz` | 8 977 907 | `8e624f843d4254a9b7c2e8dda8e3158dbe825bf98f6bf3dbbae7f0d0b73d6858` | проверено |
| `hip2.dat` (gunzip) | 32 673 535 | `c45d6325bd59dd691764af173a9702e543804a2b6c1d9fea59210e8332e50a4a` | проверено |

Свойства `hip2.dat` (проверено разбором всех 117 955 строк):

- ровно **117 955** строк, каждая ровно **276 байт**, окончания строк LF (CRLF
  отсутствует), хвостовых пустых строк нет;
- обязательные поля `HIP`, `RArad`, `DErad`, `Plx`, `pmRA`, `pmDE` непусты во
  всех строках; `HIP` уникальны и строго возрастают (значения от 1 до 120 404,
  есть пропуски номеров);
- `RArad ∈ [1.59148e-5, 6.2828151515]` рад (⊂ `[0, 2π)`),
  `DErad ∈ [-1.5669994297, 1.5632810897]` рад (⊂ `[-π/2, π/2]`);
- `Plx ∈ [-258.45, 796.92]` mas (3974 отрицательных и 39 нулевых значений —
  отрицательный параллакс допустим, как и в `Star`);
- `pmRA ∈ [-4410.43, 6768.20]` mas/год, `pmDE ∈ [-5813.62, 10328.12]` mas/год;
  максимум `|pm|` после перевода в рад/год — `5.0072138761410204e-5`
  (меньше консервативной границы `Star`: `1e-3` рад/год);
- **радиальной скорости в `hip2.dat` нет**: последние колонки — `V-I` и
  верхнетреугольная матрица `UW`; RV-колонка отсутствует. Значит для всех
  записей Hipparcos `HAS_RV = 0`, `radial_velocity = 0.0`.

**Формат строки `hip2.dat` (Byte-by-byte Description of file: hip2.dat):**

| Байты (1-based) | Формат | Единицы | Поле | Назначение в MVP |
|---:|---|---|---|---|
| 1–6 | `I6` | — | `HIP` | `source_id = HIP`, `> 0` |
| 8–10 | `I3` | — | `Sn` | не хранится (тип решения); проверяется формат строки |
| 12 | `I1` | — | `So` | не хранится |
| 14 | `I1` | — | `Nc` | не хранится |
| 16–28 | `F13.10` | **rad** | `RArad` | `ra_rad` (уже ICRS, эпоха J1991.25) |
| 30–42 | `F13.10` | **rad** | `DErad` | `dec_rad` |
| 44–50 | `F7.2` | mas | `Plx` | `parallax_arcsec = Plx / 1000` |
| 52–59 | `F8.2` | mas/год | `pmRA` | `pm_ra_cosdec_rad_per_year = pmRA · MAS_TO_RAD` |
| 61–68 | `F8.2` | mas/год | `pmDE` | `pm_dec_rad_per_year = pmDE · MAS_TO_RAD` |
| 70–75 | `F6.2` | mas | `e_RArad` | не хранится |
| 77–82 | `F6.2` | mas | `e_DErad` | не хранится |
| 84–89 | `F6.2` | mas | `e_Plx` | не хранится |
| 91–96 | `F6.2` | mas/год | `e_pmRA` | не хранится |
| 98–103 | `F6.2` | mas/год | `e_pmDE` | не хранится |
| 105–107 | `I3` | — | `Ntr` | не хранится |
| 109–113 | `F5.2` | — | `F2` | не хранится |
| 115–116 | `I2` | % | `F1` | не хранится |
| 118–123 | `F6.1` | — | `var` | не хранится |
| 125–128 | `I4` | — | `ic` | не хранится |
| 130–136 | `F7.4` | mag | `Hpmag` | не хранится (фотометрия вне MVP) |
| 138–143 | `F6.4` | mag | `e_Hpmag` | не хранится |
| 145–149 | `F5.3` | mag | `sHp` | не хранится |
| 151 | `I1` | — | `VA` | не хранится |
| 153–158 | `F6.3` | mag | `B-V` | не хранится |
| 160–164 | `F5.3` | mag | `e_B-V` | не хранится |
| 166–171 | `F6.3` | mag | `V-I` | не хранится |
| 172–276 | `15F7.2` | — | `UW` | не хранится (матрица ковариаций) |

Нулевые срезы для парсера (0-based, Rust): `HIP = line[0..6]`,
`RArad = line[15..28]`, `DErad = line[29..42]`, `Plx = line[43..50]`,
`pmRA = line[51..59]`, `pmDE = line[60..68]`. Все поля имеют ведущие
пробелы/знак и десятичную точку; разбирать фиксированные срезы через
`get(range)` и `str::parse`, предварительно проверив длину строки ровно 276 и
печатный ASCII.

**Определение `pmRA`.** ReadMe подписывает колонку просто как
«Proper motion in Right Ascension» (mas/год) и явно не пишет `cos(DE)` в
строке описания. По определению Hipparcos (ESA 1997; van Leeuwen 2007;
подтверждается HEASARC Hipparcos: `mu_RA* = mu_RA × cos(DE)`) `pmRA` — это
**`μ_α* = cos(δ) · dα/dt`**, уже содержащее `cos δ`; `pmDE` — `μ_δ`.
Поэтому converter **не** умножает и не делит `pmRA` на `cos(Dec)`. При
реализации сверить с van Leeuwen (2007), A&A 474, 653 / ReadMe ещё раз.

**Эпоха.** Hipparcos-2: `J1991.25` (ICRS). В представлении `Star` это
номинальная эпоха TDB (`CatalogEpoch::J1991_25`), split-пара:
`day = -3196`, `sec = 48_600.0` (проверено формулой:
`JD = 2451545.0 + (1991.25 − 2000.0)·365.25 = 2448349.0625`,
`JD − 2451544.5 = −3195.4375 = −3196 + 48600/86400`).

**Примеры (проверено):**

| HIP | Сырые поля `hip2.dat` | После конвертации |
|---:|---|---|
| 32349 (Сириус) | `RArad=1.7678185359`, `DErad=-0.2916993748`, `Plx=379.21`, `pmRA=-546.01`, `pmDE=-1223.07`, `Hpmag=-1.0876` | `ra_rad=1.7678185359`, `dec_rad=-0.2916993748`, `parallax_arcsec=0.37921`, `pm_ra_cosdec=-2.6471311802261773e-6` рад/год, `pm_dec=-5.929610689546401e-6` рад/год; `HAS_RV=0`; имя `HIP 32349` |
| 91262 (Вега) | `RArad=4.8735545728`, `DErad=0.6768909262`, `Plx=130.23`, `pmRA=200.94`, `pmDE=286.23` | `ra_rad=4.8735545728`, `dec_rad=0.6768909262`, `parallax_arcsec=0.13023`, `pm_ra_cosdec=9.741846108215017e-7`, `pm_dec=1.387682199439825e-6`; `HAS_RV=0`; имя `HIP 91262` |

`MAS_TO_RAD = π / (180·3600·1000) = π / 648 000 000` рад на mas;
`1 mas = 1e-3 угл. сек`; собственные движения Hipparcos — mas за
юлианский год, поэтому дополнительный множитель `365.25` не нужен.

**Лицензия Hipparcos-2.** В `ReadMe` нет явного текста открытой лицензии;
на странице VizieR указана общая `licences_vizier.html`, данные происходят из
миссии ESA Hipparcos (van Leeuwen 2007). Статус требует юридической проверки:
в MVP — только fetch-only с явным `--accept-license`, атрибуцией (van Leeuwen
2007, A&A 474, 653; CDS I/311) и без распространения в git/архивах/крейтах.

### 1.2. Gaia DR3 (и DR2/EDR3/DR4)

**Проверенные данные через Gaia Archive TAP** (2026-12-22):

- Endpoint: `https://gea.esac.esa.int/tap-server/tap/sync`
  (синхронный ADQL, `FORMAT=csv` / `tsv` / `votable`).
- Таблица `gaiadr3.gaia_source`. Проверенные колонки и единицы через
  `tap_schema.columns`:

| Колонка | Тип/единица (unit) | Смысл | В MVP |
|---|---|---|---|
| `source_id` | целое `i64`/`u64`, без unit | уникальный идентификатор источника в релизе | `source_id: u64`, `> 0`, бит каталога Gaia |
| `ra` | `deg` | прямое восхождение ICRS | `ra_rad = (ra mod 360) · π/180`, в `[0, 2π)` |
| `dec` | `deg` | склонение ICRS | `dec_rad = dec · π/180`, `[-π/2, π/2]` |
| `parallax` | `mas` | параллакс | `parallax_arcsec = parallax / 1000` |
| `pmra` | `mas.yr**-1` | собственное движение в направлении RA | `μ_α*` (уже `cos δ`), `pm_ra_cosdec_rad_per_year = pmra · MAS_TO_RAD` |
| `pmdec` | `mas.yr**-1` | собственное движение по Dec | `pm_dec_rad_per_year = pmdec · MAS_TO_RAD` |
| `radial_velocity` | `km.s**-1` | лучевая скорость, + удаление | при наличии: `HAS_RV=1`, значение как есть; NULL → `HAS_RV=0`, `0.0` |
| `ref_epoch` | `yr` | эпоха астрометрии | split-эпоха; DR3 — `2016.0`; `2017.5` для DR4 по условиям релиза (**не проверялось на реальной выгрузке DR4**) |
| `phot_g_mean_mag` | `mag` | фотометрия G | не хранится (вне MVP) |
| `ruwe` | без unit | качество астрометрии | не хранится и не фильтруется в MVP |
| `astrometric_params_solved` | целое | число решённых параметров | используется только для диагностики/политики пропуска неполных строк |

- **Проверенная строка Gaia DR3 для Сириуса** (ADQL-запрос с `TOP 5` по
  малому кругу вокруг координат Сириуса, `gaiadr3.gaia_source`):

```csv
source_id,ra,dec,parallax,pmra,pmdec,radial_velocity,ref_epoch,phot_g_mean_mag,ruwe,astrometric_params_solved
2947050466531873024,101.28662552099249,-16.720932526023173,374.48958852876103,-461.570505530133,-914.5196209016666,,2016.0,8.524133,2.4190555,31
```

  После конвертации: `ra_rad = 1.7677851035758358`,
  `dec_rad = -0.2918353265829168`, `parallax_arcsec = 0.37448958852876103`,
  `pm_ra_cosdec = -2.237756958776532e-6` рад/год,
  `pm_dec = -4.433716238562344e-6` рад/год, `radial_velocity` пуст →
  `HAS_RV=0`, `rv=0.0`; `ref_epoch=2016.0` → `day=5844, sec=43200.0`;
  `astrometric_params_solved = 31` (5-параметрическое решение), `ruwe=2.419...`
  (не фильтруется и не хранится в schema 1). В той же выборке встретились
  строки с `astrometric_params_solved = 3` (3-параметрические), у которых
  `parallax`/`pmra`/`pmdec` пусты — политика для них описана в §5.2.
- Для Веги (`HIP 91262` данные Hipparcos проверены выше); в Gaia DR3 запрос по
  малым кругам вокруг координат Веги **не дал** строки Веги в проверочной
  выборке — конкретный `source_id` Веги в Gaia в этой сессии не подтверждён и
  в эталоны не заносится.
- Полный `gaia_source` DR3 не скачивался: по внешним данным в нём порядка
  `~1.81·10^9` источников (число из внешней документации, полной выгрузкой не
  проверялось), а CSV-выгрузка — сотни ГБ (в постановке ориентир ~757 ГБ;
  точный размер не проверялся). **Полный Gaia в MVP не поддерживается и не
  качается**: только подвыборки/локальные CSV/ECSV/TSV до 10 000 000 строк
  (лимит формата) и практического объёма.
- `pmra` в Gaia — это `μ_α*` (proper motion in right ascension direction,
  с `cos δ`), как и в Hipparcos; не применять `cos δ` повторно. При
  реализации сверить формулировку Gaia Data Model для нужного релиза
  (в TAP-описании колонки указано «Proper motion in right ascension
  direction», единицы `mas.yr**-1`).
- **Эпоха**: `ref_epoch` в Gaia — `2016.0` для DR2/DR3/EDR3 (проверено в
  реальной строке DR3) и, по постановке, `2017.5` для DR4. Конвертер берёт
  эпоху из колонки `ref_epoch` (если она есть) или из явного `--gaia-epoch`;
  жёстко `2016.0` не зашивается. Формат хранит эпоху как номинальную TDB
  split-пару, как и `Star`/`CatalogEpoch`; различие TCB/TDB накапливается
  примерно как `1.55e-8 · Δt` (за 16 лет от J2000 — порядка 8 секунд), что
  соответствует `~2.5e-7` года и для собственных движений пренебрежимо
  (порядка единиц µas для типичных PM); точный перевод TCB→TDB в MVP не
  делается и отмечается как ограничение.

**Лицензия Gaia (проверено на странице ESA 2026-12-22):**
<https://www.cosmos.esa.int/web/gaia-users/license> — «Gaia data are
distributed under the CC BY-NC 3.0 IGO license», с отсылкой к ESA Space
Science Archives Terms and Conditions. Следствия:

- только локальный fetch-only; **никогда** не коммитить, не вендорить, не
  класть в `data/`, `.crate`, fuzz-корпус или релизный архив;
- NC-ограничение (некоммерческое использование) — ответственность
  пользователя; библиотека не перелицензирует данные;
- атрибуция: ESA/Gaia/DPAC; сохранять источник/URL/запрос/лицензию в
  манифесте и метаданных контейнера;
- скрипт требует явный `--accept-license` до любого скачивания/регистрации
  Gaia-файла; полный `gaia_source` не скачивается.

### 1.3. Что ещё проверено/не проверено

**Проверено:** формат `hip2.dat` и его размеры/строки/поля/единицы на полном
файле; ReadMe I/311; доступность и формат ответа Gaia TAP; единицы Gaia
колонок через `tap_schema.columns`; строка Сириуса Gaia DR3; текст лицензии
Gaia; наличие `aux_kind = 4`/`service_id = 5` и существующая реализация
`OCTAUX1`/`OCTPCK1` в коде.

**Не проверено:** юридическая чистота Hipparcos-2 (нет явной лицензии в
ReadMe; требуется отдельная проверка); реальная выгрузка Gaia DR4/EDR3 и
`ref_epoch = 2017.5`; точный объём полной CSV-выгрузки Gaia; наличие/формат
`hip2.dat` на основном CDS-хосте в момент реализации (в сессии был 404;
зеркало CfA работало); Windows-совместимость существующего файла
`crates/octant-data/src/aux.rs` (имя `aux` зарезервировано Windows; в MVP
новый модуль называется `star.rs`, существующий `aux.rs` не переименовываем,
чтобы не ломать путь).

---

## 2. Формат `OCTAUX1` star catalog (`aux_kind = 4`, `aux_schema = 1`)

### 2.1. Оболочка `OCTAUX1` и секция контейнера

Используется существующий 128-байтовый заголовок `OCTAUX1` без изменений его
раскладки (см. `docs/container.md` §4.3 и `crates/octant-data/src/aux.rs`):

| Поле `OCTAUX1` | Значение для star catalog |
|---|---|
| `magic` (0..8) | `b"OCTAUX1\0"` |
| `bank_version` (8..10) | `1` (иное → `UnsupportedBankVersion { found }`) |
| `header_len` (10..12) | `128` |
| `bank_kind` (12..14) | `4` (`AUX_TABLE`) |
| `aux_kind` (14..16) | `4` (`AUX_KIND_STAR_CATALOG`) |
| `aux_schema` (16..18) | `1` (`AUX_SCHEMA_STAR_CATALOG_V1`) |
| `flags` (18..20) | `0` (`AUX_FLAGS_KNOWN = 0`; иначе `BadBankFlags`) |
| `row_count` (20..24) | `entry_count`, `> 0`, `<= 10_000_000`, `== section.term_count` |
| `bank_len` (24..32) | `bank.len()`, `% 64 == 0`, `== section.term_len` |
| `data_off` (32..40) | `128` у писателя; парсер: `>= 128`, `% 8 == 0` |
| `data_len` (40..48) | точная длина payload (§2.2), `> 0`, `data_off + data_len <= bank_len` |
| `aux_index_off` (48..56) | `0` (обязательно; иначе `CorruptAuxBank`) |
| `aux_index_len` (56..64) | `0` |
| `ext_off` (64..72), `ext_len` (72..80) | `0/0` или опциональный `OCTEXT1` (валидируется общим `extension::validate_extension`) |
| `required_features` (80..88) | `0` (неизвестный бит → `UnsupportedFeature`) |
| `reserved` (88..128) | нули |

Секция контейнера v6:

- `term_schema = 9` (`UniversalV6`), `bank_kind = 4`;
  `bank_mode = 4 == aux_kind`; `series_id = 5 == service_id(StarCatalog)`
  (несовпадение/0 → `InvalidSection`/`BadBankMode`/`CorruptAuxBank` в
  существующем порядке `aux.rs`);
- все служебные поля секции (кроме `term_*`, `series_id`, `bank_mode`,
  `validity_start/end`) — строго нули: `body_id=0`, `target=0`, `center=0`,
  `frame_scheme=0`, `frame_id=0`, `coordinate_system=0`, `coordinate=0`,
  `units=0`, `time_scale=0`, `kind=0`, `alpha=0`, `time_unit=0`, `flags=0`,
  аналитическое расширение/`arg_*`/`cal_*` — нули;
- `term_count == entry_count`, `term_len == bank_len` (кратно 64);
- `validity_start/validity_end` — **диапазон эпох каталога в JD TDB**:
  `validity_start = jd(epoch_min)`, `validity_end = jd(epoch_max)`, где
  `epoch_min/epoch_max` — минимальная/максимальная `ref_epoch` записей,
  вычисленные по split-паре:
  `jd(day, sec) = 2_451_544.5 + day + sec / 86_400.0`.
  Обе величины конечны, `validity_start <= validity_end` (равенство
  разрешено: все звёзды на одной эпохе). Парсер `octant-data` сверяет
  `validity_start/end` с вычисленными из записей (допуск `1e-8` суток, как в
  PCK), иначе `CorruptAuxBank`.
- `aux_index` для `schema = 1` отсутствует: `Section::aux_bank`/`AuxBank`
  отклоняет ненулевые `aux_index_off/len` (`CorruptAuxBank`) до разбора
  payload.

Приоритет ошибок при разборе (детерминированный, как в PCK):

1. проверки секции (`term_schema`, `bank_kind`, служебные поля, `series_id`,
   `term_count`, `term_len`, `validity`);
2. `OCTAUX1`: magic/`bank_version`/`header_len`/`bank_kind`/reserved;
   `aux_kind` (неизвестный → `UnsupportedAuxKind`); `aux_kind == bank_mode`;
   известный `aux_kind` с неподдержанной схемой → `UnsupportedAuxSchema`;
   `flags`/`required_features`; `series_id`; `bank_len`/`row_count`;
   смещения/выравнивание/перекрытия/нулевые промежутки; `OCTEXT1`;
3. `aux_index` и схема payload (`OCTPCK1` или `OCTSTR1` по `aux_kind`);
4. ошибки полей payload (`NonFiniteAuxValue` — по первому нефинитному полю в
   порядке строк и полей; доменные/структурные — `CorruptAuxBank`).

### 2.2. Payload `OCTSTR1\0`

Payload — непрерывная область `bank[data_off .. data_off + data_len]`.
Заголовок payload — ровно 128 байт, little-endian:

| Смещение | Размер | Поле | Тип | Значение / инвариант |
|---:|---:|---|---|---|
| 0 | 8 | `magic` | `[u8;8]` | `b"OCTSTR1\0"` (`4f 43 54 53 54 52 31 00`) |
| 8 | 2 | `payload_version` | `u16` | `1` (иное → `CorruptAuxBank`, как в `OCTPCK1`) |
| 10 | 2 | `header_len` | `u16` | `128` |
| 12 | 4 | `flags` | `u32` | `0` (известных битов нет; иначе `CorruptAuxBank`) |
| 16 | 2 | `representation` | `u16` | `1` = ICRS astrometry SoA schema 1 |
| 18 | 2 | `frame` | `u16` | `1` = ICRS/BCRS axes |
| 20 | 2 | `time_scale` | `u16` | `1` = TDB (номинальная эпоха каталога) |
| 22 | 2 | `epoch_encoding` | `u16` | `1` = split JD TDB: `(i32 day, f64 sec)` |
| 24 | 4 | `entry_count` | `u32` | `1..=MAX_STAR_ENTRIES` (`10_000_000`), `== OCTAUX1.row_count` |
| 28 | 4 | `reserved0` | `u32` | `0` |
| 32 | 8 | `astrometry_off` | `u64` | ровно `128` |
| 40 | 8 | `astrometry_len` | `u64` | точная длина SoA-блока (§2.3), `% 64 == 0` |
| 48 | 8 | `name_pool_off` | `u64` | `0`, если имён нет; иначе `== astrometry_off + astrometry_len` |
| 56 | 8 | `name_pool_len` | `u64` | `0`, если имён нет; иначе точная длина пула байт, `1..=64 МиБ` |
| 64 | 4 | `epoch_min_day` | `i32` | день минимальной эпохи (`Epoch<Tdb>::day()`) |
| 68 | 4 | `epoch_max_day` | `i32` | день максимальной эпохи |
| 72 | 8 | `epoch_min_sec` | `f64` | секунды суток минимальной эпохи, `[0, 86400)` |
| 80 | 8 | `epoch_max_sec` | `f64` | секунды суток максимальной эпохи, `[0, 86400)` |
| 88 | 40 | `reserved` | `[u8;40]` | нули |

Инварианты заголовка и раскладки:

- `representation = frame = time_scale = epoch_encoding = 1`; любое иное
  значение → `CorruptAuxBank` (закрытая схема 1);
- `entry_count > 0`, `entry_count <= MAX_STAR_ENTRIES = 10_000_000`; проверка
  **до** вычисления размеров/смещений; `entry_count` приводится к `usize`
  через `try_from`;
- `epoch_min/max` секунды проверяются на конечность (иначе
  `NonFiniteAuxValue { aux_kind: 4, row: 0, field: 7/8 }`), затем на
  `[0, 86_400)`, дни — в `MIN_STAR_EPOCH_DAY..=MAX_STAR_EPOCH_DAY`
  (`-2_483_283..=2_921_939`, совпадает с `octant_time::{MIN_DAY, MAX_DAY}`);
  `epoch_min <= epoch_max` лексикографически по `(day, sec)`;
- `astrometry_off == 128`; `astrometry_len` обязана точно совпасть с
  вычисленной по §2.3 формулой (никаких «свободных» смещений/хвостов);
- имена: либо `name_pool_off == 0 && name_pool_len == 0`, либо оба ненулевые,
  `name_pool_off == 128 + astrometry_len`,
  `name_pool_len <= MAX_STAR_NAME_POOL_BYTES = 64 * 1024 * 1024` и
  `name_pool_len <= u32::MAX` (смещения имён — `u32`);
- **`data_len` — точная длина payload без внешнего padding**:
  - без имён: `data_len == 128 + astrometry_len`;
  - с именами: `data_len == name_pool_off + name_pool_len`;
  - `StarCatalogBank::parse(data)` требует `data.len()` строго равным
    вычисленной длине payload (ни больше, ни меньше);
  - байты банка после `data_off + data_len` до `bank_len` — нулевые
    (контролируется общим `OCTAUX1`-валидатором).

### 2.3. SoA-колонки астрометрии

Блок астрометрии начинается в payload по смещению `astrometry_off = 128`.
Колонки идут в фиксированном порядке; каждая колонка — непрерывный массив из
`N = entry_count` элементов, little-endian. Начало каждой колонки выравнивается
на **8 байт** относительно начала payload; промежутки между колонками — нули.
После последней колонки блок дополняется нулями до кратного **64 байт**.

Формула смещений (все операции — checked):

```text
start_0 = 128
start_{i+1} = align8(start_i + size_i * N)          (i = 0..=11)
end         = start_12 + size_12 * N
astrometry_len = align64(end) - 128                  // кратно 64
```

где `align8(x) = (x + 7) & !7`, `align64(x) = (x + 63) & !63`.
Байты `[start_i + size_i*N, start_{i+1})` и
`[end, 128 + astrometry_len)` должны быть строго нулевыми (иначе
`CorruptAuxBank`).

| # | Колонка | Тип элемента | Размер, Б | Смысл / единицы | Инвариант |
|---:|---|---|---:|---|---|
| 0 | `source_id` | `u64` | 8 | Hipparcos HIP или Gaia `source_id` | `> 0`; строго возрастает: `source_id[i-1] < source_id[i]` |
| 1 | `ra_rad` | `f64` | 8 | прямое восхождение ICRS | finite, `0 <= ra < 2π` |
| 2 | `dec_rad` | `f64` | 8 | склонение ICRS | finite, `|dec| <= π/2` |
| 3 | `pm_ra_cosdec_rad_per_year` | `f64` | 8 | `μ_α* = cosδ·dα/dt`, рад/юлианский год | finite, `|pm| <= 1e-3` |
| 4 | `pm_dec_rad_per_year` | `f64` | 8 | `μ_δ`, рад/юлианский год | finite, `|pm| <= 1e-3` |
| 5 | `parallax_arcsec` | `f64` | 8 | параллакс, угл. сек | finite, `|px| <= 1e4` (отрицательный/нулевой допустим) |
| 6 | `radial_velocity_km_per_s` | `f64` | 8 | лучевая скорость, км/с, + удаление | finite, `|rv| <= 1e5`; если `HAS_RV=0`, то `rv == 0.0` |
| 7 | `ref_epoch_day_tdb` | `i32` | 4 | день эпохи (`Epoch<Tdb>::day()`) | `MIN_STAR_EPOCH_DAY..=MAX_STAR_EPOCH_DAY` |
| 8 | `ref_epoch_sec_tdb` | `f64` | 8 | секунды суток эпохи | finite, `0 <= sec < 86_400` |
| 9 | `flags` | `u8` | 1 | флаги записи (§2.4) | только известные биты; комбинация «каталог=3» запрещена |
| 10 | `name_off` | `u32` | 4 | смещение имени от начала пула | при `HAS_NAME=0` ровно `0` |
| 11 | `name_len` | `u16` | 2 | длина имени в байтах | при `HAS_NAME=0` ровно `0`; иначе `1..=256` |
| 12 | `reserved_u16` | `u16` | 2 | резерв | ровно `0` |

Всего `77·N` байт «полезных» данных плюс не более ~100 Б выравнивания
колонок (выравнивание делается между колонками, а не внутри каждой записи).
Для Hipparcos `N = 117 955` блок астрометрии ≈ 9,08 МБ.

**Почему не JD одним `f64`.** `f64` с JD около 2,45e6 имеет ULP около
`4,66e-10` суток ≈ 40 мкс; это уже порядка/больше требуемой точности
суб-секундной эпохи и не совпадает с внутренним представлением
`Epoch<Tdb>` (`i64 day + f64 sec`). Split-пара `i32` день + `f64` секунды
сохраняет эпоху без потерь и преобразуется в `Epoch::<Tdb>::from_parts`
без округлений. `i32` достаточен: диапазон `octant-time` ±2,9 млн дней
помещается с большим запасом; формат дополнительно ограничивает день
диапазоном `MIN_STAR_EPOCH_DAY..=MAX_STAR_EPOCH_DAY`.

Проверенные split-значения (для тестов):

| Эпоха | JD TDB | `day` | `sec` |
|---|---:|---:|---:|
| J2000.0 | 2 451 545.0 | `0` | `43200.0` |
| J1991.25 (Hipparcos) | 2 448 349.0625 | `-3196` | `48600.0` |
| J2016.0 (Gaia DR2/DR3/EDR3) | 2 457 389.0 | `5844` | `43200.0` |
| J2017.5 (ожидается DR4) | 2 457 936.875 | `6392` | `32400.0` |

### 2.4. Флаги записи

`flags: u8`, известные биты:

| Бит(ы) | Маска | Имя | Смысл |
|---:|---:|---|---|
| 0 | `0x01` | `STAR_FLAG_HAS_RV` | `radial_velocity_km_per_s` действительно измерена; иначе поле обязано быть `0.0` |
| 1 | `0x02` | `STAR_FLAG_HAS_NAME` | `name_len > 0`, имя лежит в пуле; иначе `name_off = 0`, `name_len = 0` |
| 2–3 | `0x0C` | `STAR_CATALOG_KIND` (2 бита) | `0` — other/unspecified, `1` (`0x04`) — Hipparcos (`HIP`), `2` (`0x08`) — Gaia `source_id`, `3` (`0x0C`) — зарезервировано и запрещено |
| 4–7 | `0xF0` | reserved | обязаны быть нулями |

Константы:

```rust
pub const STAR_FLAG_HAS_RV: u8 = 1 << 0;
pub const STAR_FLAG_HAS_NAME: u8 = 1 << 1;
pub const STAR_CATALOG_SHIFT: u8 = 2;
pub const STAR_CATALOG_MASK: u8 = 0b11 << 2;
pub const STAR_CATALOG_OTHER: u8 = 0;
pub const STAR_CATALOG_HIPPARCOS: u8 = 1 << 2;
pub const STAR_CATALOG_GAIA: u8 = 2 << 2;
pub const STAR_FLAGS_KNOWN: u8 = 0x0F;
```

Проверка: `flags & !STAR_FLAGS_KNOWN == 0` и
`(flags & STAR_CATALOG_MASK) != (3 << 2)`; иначе `CorruptAuxBank`.
`source_id` остаётся единым `u64`-пространством (без композитного ключа);
дубликат `source_id` запрещён независимо от `catalog_kind`.

### 2.5. Имена и строковый пул

- В MVP имена опциональны. Если ни у одной записи нет `HAS_NAME`, то
  `name_pool_off = name_pool_len = 0`, у всех записей `name_off = name_len = 0`.
- Если есть хотя бы одно имя, пул непустой:
  - `name_pool_off = 128 + astrometry_len` (кратно 64, так как
    `astrometry_len % 64 == 0`);
  - `name_pool_len = sum(name_len)` по записям с `HAS_NAME`, `1..=64 МиБ`;
  - имена упакованы **подряд в порядке возрастания `source_id`** (порядке
    записей): для первой именованной записи `name_off = 0`; для каждой
    следующей `name_off` равен сумме длин предыдущих имён; после последней
    сумма длин равна `name_pool_len`. Перекрытия, пропуски, неиспользуемые
    байты и дублирование имён запрещены (каноническая упаковка);
  - каждое имя — непустой UTF-8 срез длины `1..=MAX_STAR_NAME_LEN`
    (`256` байт), без управляющих символов (`char::is_control()`; это
    покрывает U+0000..U+001F, U+007F..U+009F); пустой/слишком длинный/
    невалидный UTF-8/с управляющими — `CorruptAuxBank`;
  - запись без `HAS_NAME` обязана иметь `name_off = 0`, `name_len = 0`;
  - имена не участвуют в поиске по `source_id` и не являются путями/командами.

Имя для Hipparcos-записей по умолчанию: `HIP <HIP>` (например
`HIP 32349`, `HIP 91262`), длина ≤ 10 Б; для Gaia-записей имя отсутствует
(в CSV Gaia имени нет). Опция конвертера `--no-hipparcos-names` может
отключить пул целиком (тогда контейнер без имён).

### 2.6. Индексы и поиск

- Записи **отсортированы строго по `source_id`**; колонка `source_id`
  непрерывна, поэтому `find_by_source_id` — обычный бинарный поиск по
  `u64`-колонке: O(log N) чтений без дополнительной памяти и без отдельного
  индекса. Дубликаты и убывание отклоняются при разборе (`CorruptAuxBank`);
  поиск по невалидному банку невозможен, так как `StarCatalogBank::parse`
  всегда проверяет сортировку.
- Отдельный `id_index` не вводится: он дублировал бы данные и создавал бы
  риск рассинхронизации.
- `aux_index` в `schema = 1` должен отсутствовать (`0/0`). Угловой индекс
  (HEALPix/RA-дерево) — **вне MVP**. Если он понадобится, это будет
  `aux_schema = 2` с явной раскладкой в `aux_index` и отдельной валидацией
  покрытия/бинарного поиска; в `schema = 1` регион зарезервирован и
  запрещён.

### 2.7. Валидация записей

Парсер (`StarCatalogBank::parse`) после проверки заголовка/смещений/пула
сканирует записи `i = 0..N` в порядке индекса и проверяет:

1. `source_id`: `!= 0`; при `i > 0` строго `> previous_source_id`
   (дубликат/непорядок → `CorruptAuxBank`);
2. каждое `f64`-поле: `is_finite()` (иначе `NonFiniteAuxValue { aux_kind: 4,
   row: i as u32, field }` с кодами §2.8), затем диапазоны:
   `ra ∈ [0, 2π)`, `|dec| <= π/2`, `|pm_ra|, |pm_dec| <= 1e-3`,
   `|parallax| <= 1e4`, `|rv| <= 1e5`;
3. `ref_epoch_day_tdb` в `-2_483_283..=2_921_939`;
   `ref_epoch_sec_tdb` finite, `0 <= sec < 86_400`; нормализация не
   выполняется — значение уже должно быть каноническим (`sec == 86_400`
   запрещено);
4. `flags`: только известные биты, `catalog_kind != 3`; если `HAS_RV=0`,
   `rv == 0.0` (принимается и `-0.0`, численно равный нулю);
5. `reserved_u16 == 0`;
6. имя (если `HAS_NAME`): `name_len` в `1..=256`, `name_off` совпадает с
   ожидаемым последовательным смещением, `name_off + name_len <= pool_len`,
   срез — валидный UTF-8 без `is_control()`, пул/имена согласованы с
   `name_pool_off/len`; если `HAS_NAME=0`: `name_off=0`, `name_len=0`;
7. по завершении: `name_pool_len` согласован с наличием имён и суммой длин;
   глобальный минимум/максимум `(day, sec)` побитово/численно совпадает с
   `epoch_min/max` заголовка (сравнение численное, с учётом допустимого
   `-0.0` в секундах; писатель всегда пишет `+0.0`).

В `AuxBank::parse_aux_bank` после разбора payload проверяется
`star.len() == OCTAUX1.row_count == section.term_count` и
`section.validity_start/end` против `jd(epoch_min/max)` с допуском `1e-8`
суток.

### 2.8. Ошибки и коды полей

Новых вариантов `DataError` для MVP не требуется. Используются:

| Ситуация | `DataError` |
|---|---|
| неизвестный `aux_kind` | `UnsupportedAuxKind { found }` |
| `aux_kind ∈ {1,2,3,4}`, но схема не поддержана (для star — `aux_schema != 1`) | `UnsupportedAuxSchema { aux_kind, found }` |
| `OCTAUX1.bank_version != 1` | `UnsupportedBankVersion { found }` |
| `OCTAUX1.flags` неизвестный бит | `BadBankFlags { found }` |
| `required_features` неизвестный бит | `UnsupportedFeature { feature }` |
| битый `OCTEXT1` / критический тег | `CorruptExtension` / `UnsupportedExtensionTag { tag }` |
| отсутствующая/неверная секция, `term_count`/`term_len`/service-поля | `InvalidSection`, `UnsupportedTermSchema`, `UnsupportedBankKind`, `BadBankMode`, `CorruptSection` (как в текущем `aux.rs`) |
| `NaN`/`±Inf` в `f64`-поле payload | `NonFiniteAuxValue { aux_kind: 4, row, field }` |
| magic/версия payload, флаги, reserved, смещения, padding, сортировка/дубликат `source_id`, диапазоны, флаги записей, имена/UTF-8, epoch bounds/validity, `aux_index` в schema 1, переполнения | `CorruptAuxBank` |

Коды `field` для `NonFiniteAuxValue` при `aux_kind = 4` (`row` — индекс
записи; `0` для полей заголовка):

| Код | Поле | Константа |
|---:|---|---|
| 0 | `ra_rad` | `AUX_FIELD_STAR_RA` |
| 1 | `dec_rad` | `AUX_FIELD_STAR_DEC` |
| 2 | `pm_ra_cosdec_rad_per_year` | `AUX_FIELD_STAR_PM_RA` |
| 3 | `pm_dec_rad_per_year` | `AUX_FIELD_STAR_PM_DEC` |
| 4 | `parallax_arcsec` | `AUX_FIELD_STAR_PARALLAX` |
| 5 | `radial_velocity_km_per_s` | `AUX_FIELD_STAR_RV` |
| 6 | `ref_epoch_sec_tdb` | `AUX_FIELD_STAR_EPOCH_SEC` |
| 7 | `epoch_min_sec` (заголовок) | `AUX_FIELD_STAR_EPOCH_MIN_SEC` |
| 8 | `epoch_max_sec` (заголовок) | `AUX_FIELD_STAR_EPOCH_MAX_SEC` |

Коды полей `aux_kind = 3` (PCK) остаются `0..=7`; пространство кодов
интерпретируется вместе с `aux_kind`, конфликта нет. В документации
`aux.rs`/`DataError::NonFiniteAuxValue` нужно явно указать обе таблицы.

### 2.9. Лимиты и безопасность

| Величина | Предел | Проверка |
|---|---:|---|
| `entry_count` | `1..=10_000_000` (`MAX_STAR_ENTRIES = MAX_RECORDS_PER_BANK`) | до расчёта `astrometry_len`/циклов; `try_from` в `usize` |
| `name_len` | `<= 256` Б | до среза пула |
| `name_pool_len` | `<= 64 МиБ` и `<= u32::MAX` | до доступа к пулу |
| `name_pool_off` | ровно `128 + astrometry_len` | checked add/mul; `astrometry_off == 128` |
| `astrometry_len` | точная формула от `N`; checked `*`/`+`; `usize::try_from` | до чтения колонок |
| `data_len` / `bank_len` | точное совпадение с `OCTAUX1`/payload; `bank_len % 64 == 0` | общий `OCTAUX1`-валидатор |
| `OCTEXT1` | общий лимит банка; `entry_count` TLV `u16`; значения в границах блока | `extension::validate_extension` |
| `f64` | все поля конечны; диапазоны из §2.7 | до возврата `Ok` |
| аллокации | парсер не аллоцирует; никаких `Vec::with_capacity`/`vec!` по счётчикам из файла; индексация — только после `get`/checked | code review + fuzz/property |

Парсер — `#![deny(unsafe_code)]`, без `unwrap/expect/panic!`, без `as` из
данных; все `u64→usize` через `try_from`, смещения через `checked_*`.
Безопасность соответствует `docs/design/security-astronomy.md` §2.1, §2.2,
§2.6, §3.2.

---

## 3. `octant-data`: API, интеграция и тесты

### 3.1. Новый модуль `src/star.rs`

Константы (реэкспортировать из `octant-data`):

```rust
pub const AUX_SCHEMA_STAR_CATALOG_V1: u16 = 1;
pub const STAR_PAYLOAD_MAGIC: [u8; 8] = *b"OCTSTR1\0";
pub const STAR_PAYLOAD_VERSION: u16 = 1;
pub const STAR_PAYLOAD_HEADER_LEN: usize = 128;

pub const MAX_STAR_ENTRIES: u32 = 10_000_000; // == MAX_RECORDS_PER_BANK
pub const MAX_STAR_NAME_LEN: usize = 256;
pub const MAX_STAR_NAME_POOL_BYTES: usize = 64 * 1024 * 1024;
pub const MIN_STAR_EPOCH_DAY: i32 = -2_483_283; // == octant_time::MIN_DAY
pub const MAX_STAR_EPOCH_DAY: i32 = 2_921_939;  // == octant_time::MAX_DAY

pub const MAX_ABS_PM_RAD_PER_YEAR: f64 = 1.0e-3;
pub const MAX_ABS_PARALLAX_ARCSEC: f64 = 1.0e4;
pub const MAX_ABS_RV_KM_PER_S: f64 = 1.0e5;

pub const STAR_FLAG_HAS_RV: u8 = 1 << 0;
pub const STAR_FLAG_HAS_NAME: u8 = 1 << 1;
pub const STAR_CATALOG_SHIFT: u8 = 2;
pub const STAR_CATALOG_MASK: u8 = 0b11 << 2;
pub const STAR_CATALOG_OTHER: u8 = 0;
pub const STAR_CATALOG_HIPPARCOS: u8 = 1 << 2;
pub const STAR_CATALOG_GAIA: u8 = 2 << 2;
pub const STAR_FLAGS_KNOWN: u8 = 0x0F;

pub const AUX_FIELD_STAR_RA: u8 = 0;
pub const AUX_FIELD_STAR_DEC: u8 = 1;
pub const AUX_FIELD_STAR_PM_RA: u8 = 2;
pub const AUX_FIELD_STAR_PM_DEC: u8 = 3;
pub const AUX_FIELD_STAR_PARALLAX: u8 = 4;
pub const AUX_FIELD_STAR_RV: u8 = 5;
pub const AUX_FIELD_STAR_EPOCH_SEC: u8 = 6;
pub const AUX_FIELD_STAR_EPOCH_MIN_SEC: u8 = 7;
pub const AUX_FIELD_STAR_EPOCH_MAX_SEC: u8 = 8;
```

Типы:

```rust
/// Эпоха TDB в split-представлении `Epoch<Tdb>`: день от MJD 51544
/// (2000-01-01 00:00) и секунды суток [0, 86400).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarEpoch {
    pub day: i32,
    pub sec: f64,
}

impl StarEpoch {
    /// JD TDB: 2_451_544.5 + day + sec/86_400.0 (для section.validity).
    pub fn jd_tdb(self) -> f64;
}

/// Декодированная запись каталога (zero-copy имя).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarRecord<'a> {
    pub index: u32,
    pub source_id: u64,
    pub ra_rad: f64,
    pub dec_rad: f64,
    pub pm_ra_cosdec_rad_per_year: f64,
    pub pm_dec_rad_per_year: f64,
    pub parallax_arcsec: f64,
    pub radial_velocity_km_per_s: f64,
    pub ref_epoch: StarEpoch,
    pub flags: u8,
    /// Имя из пула или `""`, если `HAS_NAME = 0`.
    pub name: &'a str,
}

impl StarRecord<'_> {
    pub fn has_rv(&self) -> bool;
    pub fn has_name(&self) -> bool;
    /// Значение `STAR_CATALOG_*` (0, 1, 2) — `(flags & STAR_CATALOG_MASK) >> 2`.
    pub fn catalog_kind(&self) -> u8;
}

/// Валидированный zero-copy view над payload `OCTSTR1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarCatalogBank<'a> { /* payload, count, offsets, name pool, epoch bounds */ }

impl<'a> StarCatalogBank<'a> {
    /// Полная валидация payload (заголовок, SoA, имена, сортировка,
    /// конечность/диапазоны, epoch bounds). Не аллоцирует, не паникует.
    pub fn parse(data: &'a [u8]) -> Result<Self, DataError>;

    pub fn len(&self) -> usize;             // == entry_count
    pub fn is_empty(&self) -> bool;         // всегда false
    pub fn entry_count(&self) -> usize;
    pub fn get(&self, index: usize) -> Option<StarRecord<'a>>;
    pub fn iter(&self) -> Stars<'a>;
    pub fn source_id(&self, index: usize) -> Option<u64>;
    /// Бинарный поиск по отсортированной колонке `source_id`.
    pub fn find_by_source_id(&self, source_id: u64) -> Option<StarRecord<'a>>;
    pub fn find_index(&self, source_id: u64) -> Option<usize>;
    pub fn epoch_bounds(&self) -> (StarEpoch, StarEpoch);
    pub fn raw_bytes(&self) -> &'a [u8];     // payload
    pub fn name_pool(&self) -> &'a [u8];     // &[] если имён нет
}
```

`Stars<'a>` — итератор `Iterator<Item = StarRecord<'a>>` с
`ExactSizeIterator` и `FusedIterator` (аналогично `PckSegments`). Методы
`get`/`iter`/`find_by_source_id` не аллоцируют и не паникуют: все чтения —
через `get`/`checked_add`/`try_from`; после успешного `parse` ошибки чтения
невозможны, поэтому `Option` используется только для выхода за границы/
защитной проверки.

### 3.2. Интеграция с `AuxBank`, `Section`, `Container`

В `crates/octant-data/src/aux.rs`:

```rust
impl<'a> AuxBank<'a> {
    /// Только (aux_kind = 4, aux_schema = 1); иначе UnsupportedAuxSchema.
    pub fn star_catalog(&self) -> Result<StarCatalogBank<'a>, DataError>;
}

impl<'a> Section<'a> {
    /// aux_bank()?.star_catalog()
    pub fn star_catalog(&self) -> Result<StarCatalogBank<'a>, DataError>;
}

impl<'a> Container<'a> {
    /// Находит уникальную служебную секцию series_id = 5 (service_id
    /// STAR_CATALOG), проверяет bank_kind=4 и возвращает star_catalog().
    /// Нет секции → InvalidSection; ошибки секции/схемы — типизированные.
    pub fn star_catalog(&self) -> Result<StarCatalogBank<'a>, DataError>;
}
```

Изменения `parse_aux_bank`:

1. После чтения `aux_kind`/`aux_schema` и проверки `kind == bank_mode`
   выбирать схему по виду:
   - `PckOrientation` → поддержан `schema = 1` (как сейчас);
   - `StarCatalog` → поддержан `schema = 1`;
   - `Eop`/`LeapSeconds` и любые иные схемы → `UnsupportedAuxSchema
     { aux_kind, found: schema }` (поведение для EOP/leap сохраняется).
2. `aux_index` в schema 1 запрещён для обоих видов (`0/0`).
3. После валидации регионов и `OCTEXT1`, `data_slice`:
   - для `PckOrientation` — текущая ветка `PckBank::parse` + проверка
     `total_records == row_count` + validity;
   - для `StarCatalog` — `StarCatalogBank::parse(data_bytes)`, затем
     `stars.len() == row_count`, `stars.len() == section.term_count`
     (последнее уже проверено в `validate_aux_section`), сверка
     `section.validity_start/end` с `stars.epoch_bounds()` по формуле JD
     (допуск `1e-8` суток) → иначе `CorruptAuxBank`.
4. `Container::parse` валидирует `OCTAUX1` с `(4,1)` нетерпеливо (через
   `validate_section` → `AuxBank::from_section`), как PCK/`OCTCAT1`;
   никаких аллокаций не добавляется.
5. `TermView::Aux` и существующие API не меняются; `Container::aux_bank(i)`
   работает для star-секции; `Container::star_catalog()` — удобный доступ без
   индекса секции.

### 3.3. Тесты `octant-data`

Новый файл `crates/octant-data/tests/stars.rs` с собственным синтетическим
builder (аналогично `tests/aux.rs`; без реальных данных):

- **валидные:** 1 звезда; несколько звёзд (Hipparcos/Gaia/other), с RV и без;
  с именами (включая Unicode, пробелы) и без имён; `name_pool` отсутствует;
  граничные значения (`ra = 0`, `ra = nextafter(2π, 0)`, `dec = ±π/2`,
  `pm = ±1e-3`, `parallax = ±1e4`, `rv = ±1e5`, `rv = -0.0` при `HAS_RV=0`,
  эпохи `MIN/MAX_DAY`, `sec = 0/86399.999...`, `J1991.25`, `J2016.0`);
  `entry_count = 1`; `OCTEXT1` необязательный/критический; `Verify::Payload`
  и `HeaderOnly`; `Container::star_catalog()`, `Section::star_catalog()`,
  `AuxBank::star_catalog()`; `find_by_source_id` (первый/последний/
  отсутствующий), `iter().len()`, `get` за границами, `StarEpoch::jd_tdb`;
  `epoch_bounds` и section validity;
- **мутации/отказы (каждая — отдельный тест):**
  magic/match-length/version/header_len/flags/representation/frame/
  time_scale/epoch_encoding/reserved0/reserved tail; `entry_count = 0`,
  `> MAX_STAR_ENTRIES`, несовпадение `OCTAUX1.row_count`/`section.term_count`;
  `astrometry_off != 128`, `astrometry_len` неверная/не кратна 64/переполнение;
  ненулевой padding между колонками и в хвосте блока; `name_pool_off/len`
  несогласованы, пул >64 МиБ, `name_pool_off != 128+astrometry_len`,
  `data_len` не совпадает, лишние/нулевые байты после payload; `aux_index`
  ненулевой; `aux_kind` неизвестный, `aux_kind != bank_mode`, `aux_schema = 2`,
  `aux_kind = 1/2` с schema 1; `bank_kind`/service-поля/`series_id`/`bank_mode`
  неверные; TLV критический/битый/перекрывающий; `required_features`;
  `source_id = 0`, дубликат/непорядок; `ra < 0`, `ra >= TAU`, `|dec| > π/2`;
  `|pm| > 1e-3`, `|parallax| > 1e4`, `|rv| > 1e5`; `NaN`/`+Inf`/`-Inf` в
  каждом `f64`-поле (проверять `NonFiniteAuxValue { aux_kind: 4, row, field }`,
  включая `row = 0` для `epoch_min/max_sec`); `ref_epoch_sec < 0`/`>=86400`/
  `epoch_day` вне диапазона; `flags` неизвестные биты, `catalog_kind = 3`,
  `HAS_RV=0` с ненулевым `rv`, `HAS_NAME=0` с ненулевой длиной; `name_len=0`
  при `HAS_NAME`, `name_len=257`, неверный UTF-8, управляющие символы,
  неверный/непоследовательный `name_off`, пропуск/перекрытие/лишний байт пула,
  `reserved_u16 != 0`; несовпадение `epoch_min/max` с записями; несовпадение
  section validity; усечения на всех границах;
- **лимиты/устойчивость:** `entry_count = MAX_STAR_ENTRIES + 1` при коротком
  банке отклоняется до аллокаций; `usize` overflow-сценарии на 32/64-бит;
  `catch_unwind` на случайных байтах и xorshift-мутациях; доступ ко всем
  аксессорам после каждого `Ok` не паникует; `StarCatalogBank::parse` не
  выделяет память (проверяется отсутствием `alloc` в no_std-сборке и code
  review; отдельный тест счётчика аллокаций не обязателен).

**Обновление существующих тестов/инфраструктуры:**

- `crates/octant-data/tests/aux.rs`: тесты, ожидавшие
  `UnsupportedAuxSchema` для `(AUX_KIND_STAR_CATALOG, 1)`, заменить на
  валидный star-банк/`BadBankMode`-негативы; для `(4, 2)` и `(4, 3)`
  сохранить `UnsupportedAuxSchema`; добавить проверки
  `AuxBank::star_catalog` на PCK-банке → `UnsupportedAuxSchema`.
- `crates/octant-data/tests/v6_contract.rs`: проверить приём контейнера с
  `OCTAUX1` star schema 1, отказ битой секции/схемы; обновить комментарии о
  «только PCK поддерживается».
- `crates/octant-data/tests/parser_properties.rs`: добавить star-семя и
  мутации/усечения/случайные байты с `catch_unwind`; обход `aux_bank`/
  `star_catalog`/`iter`/`find_by_source_id`.
- `fuzz/octant.dict`: добавить `"OCTSTR1\x00"`, байты `STAR_FLAG_HAS_RV`
  (`\x01`), `HAS_NAME` (`\x02`), catalog kinds (`\x04`, `\x08`), known flags
  mask `\x0f`, `entry_count`/epoch-day probes; `OCTAUX1` уже есть.
- `fuzz/scripts/make-corpus.py`: добавить синтетические
  `synthetic/star-catalog.octant` (3–4 записи: Hipparcos с именем и без RV,
  Gaia с RV, граничные значения, отсортированные `source_id`), при
  возможности `star-catalog-nonames.octant`; префиксы генерируются
  автоматически; `fuzz/fuzz_targets/common.rs`/`fuzz_like/src/main.rs` —
  `walk_aux_bank` вызывает `bank.star_catalog()` и обходит `iter`/`get`/
  `find_by_source_id`/`name_pool`/`epoch_bounds`; новая цель
  `fuzz/fuzz_targets/stars.rs` по образцу `container_v6` (edit script над
  синтетическим seed) либо расширение `container_v6`; `fuzz/README.md`
  обновить (лимиты/seed/цели). Реальные данные в корпус не добавлять.

---

## 4. `octant-stars`: загрузчик, каталог, фичи и фасад

### 4.1. Cargo и обратная совместимость

`crates/octant-stars/Cargo.toml`:

```toml
[dependencies]
octant-data = { path = "../octant-data", version = "0.1.0", default-features = false }
octant-time = { path = "../octant-time", version = "0.1.0", default-features = false }

[features]
default = []
std = ["octant-data/std"]
mmap = ["std", "octant-data/mmap"]
copy-fallback = ["std", "octant-data/copy-fallback"]
```

- `default = []` **не меняется**: `octant-apparent` (зависит с
  `default-features = false`) и `thumbv7em-none-eabihf` остаются no_std, без
  `std`/`alloc`/`libm`; `StarCatalog`/`StarEntry`/`StarEntry::star` работают
  в no_std и не аллоцируют. `octant-data` в no_std-сборке уже
  `no_std`-совместим (дополнительных внешних зависимостей нет; `sha2` уже
  тянется `octant-data`, `libc` — только `cfg(unix)`).
- `File` (файловый загрузчик) компилируется только под
  `#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]`
  — так же, как `File` в `octant-catalog`/`octant-pck`. `std` без `mmap`/
  `copy-fallback` даёт только `DataRoot`/типы `octant-data`, без `File`.
- `Star`, `CatalogEpoch`, `StarError`, `epoch_from_julian_year` не меняют
  сигнатуры/семантику; существующие тесты (`tests/star.rs`) продолжают
  работать.
- `#![cfg_attr(not(feature = "std"), no_std)]`, `#![forbid(unsafe_code)]`,
  `#![deny(missing_docs)]`; для новых модулей также запрещены
  `unwrap/expect/panic/indexing_slicing` (как в `octant-pck`).

### 4.2. API `octant-stars`

Новый модуль `src/catalog.rs` (без `std`/`alloc`; зависит от
`octant-data::{DataError, DataStore, StarCatalogBank, StarRecord, StarEpoch,
Verify, Container}` и `octant_time::{Epoch, Tdb}`):

```rust
/// Владелец/копия `Star` плюс метаданные каталога.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarEntry<'a> {
    index: u32,
    source_id: u64,
    star: Star,
    flags: u8,
    name: &'a str,
}

impl<'a> StarEntry<'a> {
    pub const fn index(&self) -> u32;
    pub const fn source_id(&self) -> u64;
    pub const fn star(&self) -> Star;
    pub const fn flags(&self) -> u8;
    pub const fn name(&self) -> &'a str;
    pub fn has_rv(&self) -> bool;
    pub fn has_name(&self) -> bool;
    /// `0` — other, `1` — Hipparcos, `2` — Gaia.
    pub fn catalog_kind(&self) -> u8;
}

/// Валидированный zero-copy каталог из контейнера v6.
#[derive(Clone, Copy, Debug)]
pub struct StarCatalog<'a> {
    bytes: &'a [u8],
    bank: StarCatalogBank<'a>,
}

impl<'a> StarCatalog<'a> {
    /// Container::parse(bytes, Verify::Payload) + поиск star-секции.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DataError>;
    pub fn from_bytes_with_verify(bytes: &'a [u8], verify: Verify)
        -> Result<Self, DataError>;
    pub fn from_store<S: DataStore + ?Sized>(store: &'a S)
        -> Result<Self, DataError>;
    pub fn from_store_with_verify<S: DataStore + ?Sized>(
        store: &'a S, verify: Verify) -> Result<Self, DataError>;

    pub const fn bytes(&self) -> &'a [u8];
    pub const fn bank(&self) -> &StarCatalogBank<'a>;
    pub const fn raw_bank(&self) -> StarCatalogBank<'a>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    /// Конвертирует запись в `Star` (валидация `Star::new`; парсер уже
    /// гарантирует домен). None — только выход за границы/защитная проверка.
    pub fn entry(&self, index: usize) -> Option<StarEntry<'a>>;
    pub fn get(&self, index: usize) -> Option<Star>;
    pub fn iter(&self) -> StarEntries<'a>;
    pub fn find_by_id(&self, source_id: u64) -> Option<StarEntry<'a>>;
    /// То же, что find_by_id, но сразу возвращает `Star`.
    pub fn resolve_id(&self, source_id: u64) -> Option<Star>;
    /// (min, max) эпох каталога как `Epoch<Tdb>`.
    pub fn epoch_bounds(&self) -> Option<(Epoch<Tdb>, Epoch<Tdb>)>;
}
```

`StarEntries<'a>` — `Iterator<Item = StarEntry<'a>>` +
`ExactSizeIterator` + `FusedIterator`. `entry(index)`:

1. `bank.get(index)` → `StarRecord`;
2. `Epoch::<Tdb>::from_parts(i64::from(rec.ref_epoch.day), rec.ref_epoch.sec)`
   → `Epoch<Tdb>` (ошибка невозможна после валидации; `.ok()?`);
3. `Star::new(rec.ra_rad, rec.dec_rad, rec.pm_ra_cosdec_rad_per_year,
   rec.pm_dec_rad_per_year, rec.parallax_arcsec, rec.radial_velocity_km_per_s,
   epoch)` → `Star` (`.ok()?`, defensive);
4. имя — `rec.name` (`""` при отсутствии).

`StarCatalog::from_bytes*` используют `Container::parse` и `container.
star_catalog()` (или поиск единственной секции `aux_kind = 4`; отсутствие/
неподдерживаемая схема — типизированный `DataError`). `StarCatalog::from_file`
(под `std` + `mmap`/`copy-fallback`) аналогичен `Catalog::from_file`:
`file.catalog()`.

### 4.3. `File` и окружение

Новый `src/file.rs` (только
`#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]`),
по образцу `crates/octant-catalog/src/file.rs`/`octant-pck/src/file.rs`:

```rust
pub const FILE_NAME: &str = "stars.octant";
pub const FILE_ENV: &str = "OCTANT_STARS_FILE";
pub const STAR_CATALOG_FILE_ENV: &str = "OCTANT_STAR_CATALOG_FILE";

pub struct File { /* root: DataRoot, store: Store, verify: Verify,
                     payload: OnceLock<Result<(), DataError>> */ }

impl File {
    pub const ENV: &'static str = FILE_ENV;
    pub const ALIAS_ENV: &'static str = STAR_CATALOG_FILE_ENV;
    pub const NAME: &'static str = FILE_NAME;

    #[cfg(feature = "mmap")] pub fn open(root: &DataRoot) -> Result<Self, LoadError>;
    #[cfg(feature = "mmap")] pub fn open_with_verify(root: &DataRoot, verify: Verify)
        -> Result<Self, LoadError>;
    #[cfg(feature = "mmap")] pub fn open_path(root: &DataRoot, path: impl AsRef<Path>)
        -> Result<Self, LoadError>;
    #[cfg(feature = "mmap")] pub fn open_path_with_verify(...);

    #[cfg(feature = "copy-fallback")] pub fn open_copy(root: &DataRoot) -> Result<Self, LoadError>;
    #[cfg(feature = "copy-fallback")] pub fn open_copy_with_verify(...);
    #[cfg(feature = "copy-fallback")] pub fn open_path_copy(...);
    #[cfg(feature = "copy-fallback")] pub fn open_path_copy_with_verify(...);

    pub fn open_from_env() -> Result<Self, LoadError>;
    pub fn open_from_env_with_verify(verify: Verify) -> Result<Self, LoadError>;

    pub fn bytes(&self) -> &[u8];
    pub fn root(&self) -> &Path;
    pub const fn verify_mode(&self) -> Verify;
    pub fn payload_verified(&self) -> bool;
    pub fn verify_payload(&self) -> Result<(), DataError>;
    pub fn catalog(&self) -> Result<StarCatalog<'_>, DataError>;
}

impl<'a> StarCatalog<'a> {
    #[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
    pub fn from_file(file: &'a File) -> Result<Self, DataError> { file.catalog() }
}
```

Поведение:

- Корень: как в `octant-catalog` — `DataRoot::new_numeric` (лимит 16 ГиБ,
  переопределяется `OCTANT_MAX_FILE_SIZE` уже в `DataRoot::from_env`);
  звёздный каталог может быть сотнями МБ, поэтому 128 МиБ аналитического
  лимита недостаточно. Проверки пути/симлинков/TOCTOU/`O_NOFOLLOW`/размера —
  полностью делегируются `octant-data::DataRoot`.
- `open_from_env`: приоритет `OCTANT_STARS_FILE`, затем
  `OCTANT_STAR_CATALOG_FILE`, затем `<root>/stars.octant`. Явный путь обязан
  находиться внутри канонического `OCTANT_DATA_DIR`; при отсутствии
  `OCTANT_DATA_DIR` и заданном explicit env — `LoadError::
  DataDirRequiredForExplicitPath { path }`, как в catalog/pck.
- `verify_payload` кэширует результат в `OnceLock`; `catalog()` при
  `Verify::Payload` проверяет payload один раз (через `Container::parse(..,
  Verify::Payload)`) и затем переиспользует `HeaderOnly`-разбор при повторных
  вызовах; при `Verify::HeaderOnly` — только структурная валидация, без
  хеширования. Ошибки типизированы (`DataError`), паники/`unwrap` нет.
- `stars.octant` добавляется в `ALLOWED_FILE_NAMES` в
  `crates/octant-data/src/path.rs` (+ тест на allowlist и на отказ
  похожих имён, например `Stars.octant`, `stars.octant.bak`). Явные
  `hipparcos2.octant`/`gaia-subset.octant` открываются через
  `File::open_path`/`OCTANT_STARS_FILE` внутри корня, не требуя новых
  элементов allowlist (но требуют расширения `.octant` и политики пути).

### 4.4. Фасад `octant` и CI

В `crates/octant/Cargo.toml` (существующие default-фичи не меняются):

```toml
std = [..., "octant-stars?/std", ...]            # добавить в существующий список
mmap = [..., "octant-stars?/mmap", ...]
copy-fallback = [..., "octant-stars?/copy-fallback", ...]
```

- `apparent = ["frames", "dep:octant-apparent", "dep:octant-stars"]` уже
  есть; `#[cfg(feature = "apparent")] pub use octant_stars as stars;` уже
  есть — **не ломать**. Отдельную фичу `stars` не вводим (можно позже, если
  понадобится доступ без `apparent`).
- `octant::stars::{StarCatalog, StarEntry, File}` становятся доступны при
  `apparent` + `std` + (`mmap` или `copy-fallback`) (default-набор фасада
  включает `std`/`mmap`, так что `apparent` + default даст `File`;
  `--no-default-features --features apparent` остаётся no_std без `File`).
- `octant-apparent` продолжает зависеть от `octant-stars` с
  `default-features = false`; ни `std`, ни `mmap` в него не пробрасываются.
- CI (`.github/workflows/ci.yml`, feature-matrix) добавить:
  `octant-stars --no-default-features`, `--no-default-features --features std`,
  `--no-default-features --features std,mmap`,
  `--no-default-features --features std,copy-fallback`;
  `thumbv7em-none-eabihf` сборка `octant-stars --no-default-features`;
  фасад `apparent`, `apparent,std`, `apparent,mmap`, `apparent,copy-fallback`;
  сохранить проверку `forbid(unsafe_code)` и `check-crate-contents.sh`
  (там `octant-stars` уже есть; `scripts/check-crate-contents.sh` не должен
  находить `.octant`/данные в `.crate`).

### 4.5. Тесты `octant-stars`

- `tests/catalog.rs`: синтетический контейнер (собирается в тесте через
  `octant-data`-layout/хелпер, без реальных данных): `StarCatalog::from_bytes`,
  `from_store`, `Verify::HeaderOnly`/`Payload`, `len`, `get`, `entry`,
  `iter`, `find_by_id`/`resolve_id`, имена, флаги RV/name/catalog, `Star`
  значения, эпоха `J1991.25`/`J2016.0`/`J2000` (сравнение с
  `CatalogEpoch`/`Epoch<Tdb>`), границы/отсутствие записей, отсутствие
  паник на мутациях/случайных байтах; проверка, что каждая запись
  конвертируется в `Star` без ошибки.
- `tests/file.rs` (под `cfg(all(feature="std", any(feature="mmap", feature="copy-fallback")))`):
  временный `DataRoot` с `stars.octant`; `File::open`/`open_path`/
  `open_copy`/`open_from_env`; env-переменные в дочернем процессе (как в
  `octant-catalog/tests/catalog.rs`, чтобы не было гонок env); приоритет
  `OCTANT_STARS_FILE` → `OCTANT_STAR_CATALOG_FILE` → `stars.octant`;
  `DataDirRequiredForExplicitPath`; отказ симлинка/слишком большого файла
  (через `DataRoot::with_max_file_size`); `Verify::HeaderOnly` +
  `verify_payload` + `payload_verified`; битый контейнер → `DataError`;
  `StarCatalog::from_file`.
- `tests/reference.rs`: env-gated реальные проверки (пропуск/`#[ignore]`,
  если env не задан): `OCTANT_STARS_OCTANT` — сконвертированный контейнер;
  проверить `len == 117_955` для Hipparcos-only, значения HIP 32349/91262
  (см. §1.1/§6), отсутствие RV, имя `HIP 32349`, корректность эпохи;
  `OCTANT_GAIA_CSV` — реальная Gaia-подвыборка (если задана) и проверка
  известной строки Gaia DR3 Сириуса (source_id 2947050466531873024); при
  отсутствии env тест не падает и не требует сети. Реальные файлы не
  коммитить.

---

## 5. Конвертер `xtask stars` и скрипт загрузки

### 5.1. CLI `cargo xtask stars`

`xtask` — самостоятельный workspace (не зависит от библиотечных крейтов;
`#![deny(unsafe_code)]` в `xtask/src/main.rs`; новый код не добавляет
`unsafe`/`allow(unsafe_code)`). Модуль `xtask/src/stars/`:

```text
xtask/src/stars/
  mod.rs        CLI и общие константы формата
  error.rs      типизированные ошибки конвертера/проверки
  hipparcos.rs  парсер сырого hip2.dat
  gaia.rs       парсер CSV/TSV/ECSV Gaia
  writer.rs     кодирование OCTSTR1 + OCTAUX1 + v6-контейнера, атомарная запись
  check.rs      независимый verifier v6/OCTAUX1/OCTSTR1 (chunked SHA)
  metadata.rs   metadata JSON, provenance, SOURCE_DATE_EPOCH
  tests.rs      синтетические и env-gated тесты
```

Команды (help обязателен; ошибки — в stderr, exit code ≠ 0):

```text
cargo xtask stars inspect --in FILE [--id SOURCE_ID] [--json]
cargo xtask stars convert [--hipparcos FILE] [--gaia FILE]
                           [--provenance FILE] --out FILE
                           [--gaia-epoch YEAR] [--strict]
                           [--no-hipparcos-names]
                           [--gaia-delimiter auto|csv|tsv|ecsv]
cargo xtask stars check --in FILE
```

- `convert`: нужен хотя бы один из `--hipparcos`/`--gaia`; `--out`
  обязателен; `--provenance` опционален (если задан — читается строгим JSON
  парсером `xtask::catalog::json` ≤ 1 МиБ, без дубликатов ключей; проверяется
  до записи). При наличии обоих источников записи объединяются и сортируются
  по `source_id`; дубликат `source_id` (внутри источника или между
  Hipparcos/Gaia) → ошибка `DuplicateSourceId` (номер источника/строки).
- `inspect`: печатает версию/схему, `source_id` range, `entry_count`,
  количество Hipparcos/Gaia/RV/именованных записей, `epoch_bounds` в split и
  JD, размеры/смещения блока астрометрии/пула, при `--id` — найденную запись
  (все поля) или «не найдено»; `--json` — машиночитаемый вывод. Ничего не
  пишет.
- `check`: независимо перечитывает файл с диска и автоопределяет v6-контейнер
  (`OCTANT\0\0`), сырой payload `OCTSTR1\0` или сырой банк `OCTAUX1\0`
  (`aux_kind = 4`, `aux_schema = 1`); для контейнера проверяет v6
  magic/version/endianness/flags/`total_len`/section table/metadata
  JSON/chunk table и chunked SHA-256 (домен `OCTANT-V6-CHUNKED-SHA256`,
  `CHUNK_SIZE = 4 MiB`), `OCTAUX1` заголовок/регионы/`OCTEXT1`/padding,
  `OCTSTR1` заголовок/SoA/все инварианты §2/имена/эпохи/section validity;
  печатает сводку и SHA-256 файла; возвращает ошибку при любом нарушении.

Общие ограничения и защита:

- все входные файлы — только regular files (не симлинки; `fs::metadata`),
  проверка размера до чтения; лимиты конвертера:
  `MAX_HIPPARCOS_INPUT_BYTES = 64 МиБ` (реальный файл ~32,7 МБ),
  `MAX_GAIA_INPUT_BYTES = 4 ГиБ` (настраиваемо константой; полный Gaia
  заведомо больше и не предназначен), `MAX_STAR_ENTRIES = 10_000_000`,
  `MAX_TEXT_LINE_BYTES = 64 КиБ`, `MAX_CSV_COLUMNS = 4096`,
  `MAX_FIELD_BYTES = 1024`, `MAX_PROVENANCE_BYTES = 1 МиБ`,
  `MAX_METADATA_BYTES = 1 МиБ`; `Vec` растёт с проверкой лимита (без
  предвыделения по непроверенному счётчику; `try_reserve` для ошибки
  аллокации);
- **guard выходного пути**: отказ, если `--out` находится внутри git-репозитория
  (проверка `.git` в предках и `git rev-parse --show-toplevel`), внутри
  корня Octant (`CARGO_MANIFEST_DIR/..`), или в каталоге с компонентом `data`,
  `dist` или `.crate`;
- атомарная запись: уникальный временный файл в целевом каталоге
  (`.tmp<pid>-<n>`), `write_all` + `flush` + `sync_all`, закрытие, чтение
  обратно, полный `check`-разбор, сравнение SHA-256 с ожидаемым, `rename`
  на `--out`, `fsync` каталога (best effort); при ошибке временный файл
  удаляется, исходные входы не изменяются; повторяемость: одинаковые входы +
  одинаковый `SOURCE_DATE_EPOCH`/`--provenance` → побайтово одинаковый
  контейнер (детерминированный порядок JSON-ключей и записей);
- **без паник**: никаких `unwrap/expect/panic!`/`assert!` на разборе
  недоверенных входов; ошибки с номером строки/поля; `catch_unwind` в
  тестах.

### 5.2. Вход `--hipparcos`: сырой `hip2.dat`

- Только фиксированный формат 276 Б/строка (ReadMe I/311). Парсер читает
  построчно (потоково через `BufRead`), отбрасывает только `\n`/`\r\n`
  (CRLF допускается, длина строки без окончания ровно 276), отклоняет
  пустые/короткие/длинные строки, не-ASCII/управляющие символы; проверяет
  `строка 1` как данные (заголовка нет; если файл начинается не с данных —
  ошибка формата, а не попытка угадать VizieR-заголовок).
- Срезы: `HIP = [0..6]` (`I6`), `RArad = [15..28]`, `DErad = [29..42]`,
  `Plx = [43..50]`, `pmRA = [51..59]`, `pmDE = [60..68]`. Поля обязательны;
  пустое/нечисловое поле → ошибка с номером строки и именем поля.
- Разбор `HIP` — десятичное целое без знака/пробелов внутри, `> 0`,
  `u64::try_from(i64)`; `RArad`/`DErad` — радианы; `Plx` — mas
  (`parallax_arcsec = Plx * 1e-3`, отрицательные допустимы); `pmRA`/`pmDE`
  — mas/год (`* MAS_TO_RAD`, `pmRA` уже `μ_α*`).
- `ref_epoch = J1991.25` → `day = -3196`, `sec = 48600.0` (константа
  `CatalogEpoch::J1991_25`; не вычислять через `f64` JD с потерей).
- `flags`: `STAR_CATALOG_HIPPARCOS`; `HAS_RV = 0`, `rv = 0.0`; `HAS_NAME = 1`,
  имя `format!("HIP {hip}")` (если не `--no-hipparcos-names`).
- `source_id = HIP`; после конвертации проверить домен §2.7 (ошибка
  `OutOfDomain` с HIP/значением); все строки файла включаются (фильтрации
  по `Sn`/ошибкам нет; `Sn` не хранится). `hip2.dat` не разжимать внутри
  xtask (ожидается распакованный файл; скрипт распаковывает).

### 5.3. Вход `--gaia`: CSV/TSV/ECSV

**Форматы и разбор:**

- UTF-8 (строгая проверка; опциональный BOM в начале файла допускается и
  снимается); окончания LF/CRLF; пустые строки вне заголовка допускаются и
  пропускаются; строки, начинающиеся с `#`, допускаются только до строки
  заголовка (ECSV/YAML-комментарии); после заголовка `#` — ошибка (или
  пропуск комментариев? фиксируем: только до заголовка).
- Разделитель: `auto` (по числу `,`/`\t` в строке заголовка вне кавычек;
  `,` при равенстве/для ECSV), явно `csv` (`,`) или `tsv` (`\t`); ECSV —
  это `#`-заголовок + строка имён колонок + CSV-данные (запятая).
- Заголовок: строка с именами колонок; обрезать пробелы/кавычки, приводить
  к нижнему регистру ASCII; дубликаты обязательных/используемых колонок —
  ошибка; неизвестные колонки допускаются и игнорируются (но их число
  ограничено); требуется набор `source_id`, `ra`, `dec`, `parallax`, `pmra`,
  `pmdec`; опциональные `radial_velocity`, `ref_epoch`. Если обязательной
  колонки нет — ошибка с перечнем недостающих. `ecsv`/`auto` не должен
  путать YAML-строки `#` с заголовком.
- CSV-кавычки по RFC 4180: поле в `"..."`, внутри `""` → `"`; переводы
  строк внутри поля не поддерживаются (ошибка); лишние/недостающие поля
  строки — ошибка с номером строки; длина строки ≤ 64 КиБ; поля ≤ 1024 Б.
- Числа: `source_id` — десятичное беззнаковое целое `u64`, `> 0`;
  `ra`/`dec` — градусы (`f64`), конечны, после `* π/180` привести `ra` в
  `[0, 2π)` (`rem_euclid(TAU)`), `dec` проверить `|dec| <= π/2`;
  `parallax` — mas → `/1000`; `pmra`/`pmdec` — mas/год → `* MAS_TO_RAD`;
  `radial_velocity` — км/с; `ref_epoch` — год (`f64`). Локаленезависимый
  `str::parse::<f64>()`; `NaN`/`Inf` в обязательных полях — ошибка (или
  пропуск строки для неполных, см. ниже).
- **Политика отсутствующих значений Gaia:**
  - для обязательных астрометрических полей (`parallax`, `pmra`, `pmdec`)
    пустое поле, `NULL`/`null` (без учёта регистра) или `NaN` означают
    «параметры не решены» (например, `astrometric_params_solved = 3`):
    по умолчанию строка **пропускается** и учитывается в
    `skipped_incomplete` (сводка печатается в `convert`/`inspect`); при
    `--strict` — ошибка `MissingAstrometry { line, field }`;
  - `source_id`, `ra`, `dec` не могут быть пустыми/NULL/NaN — всегда ошибка;
  - `radial_velocity`: пустое/`NULL`/`null`/`NaN` → отсутствует
    (`HAS_RV=0`, `rv=0.0`); `Inf`/нечисловое — ошибка; иное конечное число
    → `HAS_RV=1`, значение как есть; `|rv| > 1e5` → ошибка домена;
  - `ref_epoch`: если колонка присутствует, каждый непустой срез должен
    парситься в конечный год; пустое значение использует `--gaia-epoch`,
    если он задан, иначе ошибка; если колонка отсутствует — `--gaia-epoch`
    обязателен; если заданы оба и значения различаются больше `1e-9` года —
    ошибка; приведение года к split-эпохе — формулой
    `JD = 2451545.0 + (year − 2000.0)·365.25`, затем `day = floor(JD −
    2451544.5)`, `sec = (JD − 2451544.5 − day)·86400`, нормализация
    (эпоха вне диапазона — ошибка). Допустимы разные `ref_epoch` у разных
    строк (формат это поддерживает); для Gaia обычно одна.
- `ruwe`, `phot_g_mean_mag`, `astrometric_params_solved` и прочие колонки
  **не фильтруются и не хранятся** в MVP; если нужно отфильтровать —
  пользователь делает это в ADQL/локально до конвертации. Не выдумываем
  `--min-parallax`/`--max-ruwe` в MVP (возможные будущие опции, но не
  скрытые дефолты).
- `flags` Gaia-записи: `STAR_CATALOG_GAIA | (HAS_RV ? STAR_FLAG_HAS_RV : 0)`;
  имя отсутствует (`HAS_NAME=0`). `source_id` — из Gaia (u64).
- После пропуска неполных строк: если записей 0 — ошибка `NoEntries`;
  дубликаты `source_id` (включая между Gaia и Hipparcos) — ошибка.

**Пример Gaia ADQL для маленькой подвыборки** (не запускать массово; это
иллюстрация для пользователя/скрипта):

```sql
SELECT TOP 200000 source_id, ra, dec, parallax, pmra, pmdec,
       radial_velocity, ref_epoch
FROM gaiadr3.gaia_source
WHERE parallax IS NOT NULL
  AND pmra IS NOT NULL
  AND pmdec IS NOT NULL
  AND 1 = CONTAINS(POINT('ICRS', ra, dec), CIRCLE('ICRS', 101.287, -16.716, 5.0))
```

(круг 5° вокруг Сириуса — только пример условия; пользователь задаёт своё
условие/подвыборку и осознаёт Fair Use/CC BY-NC; полный `gaia_source` не
выгружается).

### 5.4. Слияние, метаданные и проверка результата

- Записи обоих источников — `Vec<StarInput>`; сортировка по `source_id`
  (если одинаковый — ошибка с указанием обоих источников/строк); затем
  упаковка имён в порядке записей, расчёт смещений/длин, сериализация.
- Метаданные контейнера — UTF-8 JSON объекта ≤ 1 МиБ (как
  `xtask catalog`/`pck`), например:

```json
{
  "format_version": 6,
  "term_schema": 9,
  "generator": "xtask stars convert",
  "source": "Hipparcos-2 (CDS I/311) + Gaia DR3 subset",
  "license": "Hipparcos-2: ...; Gaia: CC BY-NC 3.0 IGO",
  "fetched_at": "2026-12-22T00:00:00Z",
  "upstream_sha256": ["c45d6325...", "..."],
  "star_catalog": {
    "format": "octant-v6/stars",
    "bank": "OCTSTR1",
    "schema": 1,
    "entries": 117955,
    "hipparcos_entries": 117955,
    "gaia_entries": 0,
    "named_entries": 117955,
    "rv_entries": 0,
    "skipped_incomplete": 0,
    "columns": [
      "source_id", "ra_rad", "dec_rad", "pm_ra_cosdec_rad_per_year",
      "pm_dec_rad_per_year", "parallax_arcsec", "radial_velocity_km_per_s",
      "ref_epoch_day_tdb", "ref_epoch_sec_tdb", "flags", "name_off",
      "name_len"
    ],
    "epoch_jd_tdb": [2448349.0625, 2448349.0625]
  },
  "provenance": { }
}
```

- `upstream_sha256` — SHA-256 фактически прочитанных входных файлов
  (Hipparcos и/или Gaia), вычисленные конвертером; если `--provenance`
  содержит хеши входов, они сверяются с фактическими (несовпадение —
  ошибка `ProvenanceMismatch`), чтобы метаданные не разошлись с данными.
- `fetched_at`: берётся из `--provenance` (`fetched_at`), иначе из
  `SOURCE_DATE_EPOCH` (целое неотрицательное число секунд Unix → RFC3339 UTC
  `YYYY-MM-DDTHH:MM:SSZ`), иначе поле опускается (детерминизм без env).
  Некорректный `SOURCE_DATE_EPOCH` — ошибка. `provenance` (если задан)
  вкладывается в метаданные целиком (в пределах 1 МиБ) и не влияет на
  бинарные поля/расчёт.
- После сборки: `writer` считает chunked SHA-256 v6 (как `container4::
  seal_container_v6`), записывает атомарно и повторно валидирует readback
  через независимый `check`; сравнение SHA-256 файла; только затем `rename`.

### 5.5. Скрипт `scripts/fetch-star-catalog.sh`

Fetch-only bash+python3 (по образцу `fetch-lunar-pck.sh` /
`fetch-small-body-catalog.sh`); сеть только здесь; в библиотеке/xtask сети
нет. Требует `--accept-license` для любого реального скачивания/регистрации
(кроме `--dry-run`).

```text
scripts/fetch-star-catalog.sh [--dest DIR] --accept-license
    [--hipparcos] [--gaia] [--gaia-file FILE] [--gaia-query FILE]
    [--all] [--force] [--dry-run] [--help]
```

- `--dest`: `$OCTANT_STARS_CACHE`, иначе `~/.cache/octant-stars`, иначе
  `/tmp/octant-stars`; отказ писать внутри git-репозитория, корня Octant,
  `.git`, симлинков; создание каталога после проверок; атомарная запись
  `.part` + fsync + rename; `--dry-run` печатает план/лицензии без сети и
  без записи; `--force` перекачивает/перезаписывает.
- `--hipparcos`: allowlist URL (HTTPS с проверкой TLS, без `-k`; `curl
  --proto '=https' --proto-redir '=https' --max-redirs 0 --max-time ...
  --max-filesize ...`, User-Agent `octant/... (fetch-star-catalog;
  +https://github.com/ivlev-dev/Octant)`; `OCTANT_FETCH_CONTACT`/
  `OCTANT_FETCH_MAX_TIME`). Скачивает архив `hip2.dat.gz`
  (проверенный URL зеркала CfA:
  `https://vizier.cfa.harvard.edu/ftp/cats/I/311/hip2.dat.gz`,
  размер 8 977 907 Б, SHA-256 `8e624f...`; канонический CDS URL
  `https://cdsarc.cds.unistra.fr/ftp/I/311/hip2.dat` — в проверочной сессии
  был недоступен, при реализации проверить и при необходимости добавить
  вторым allowlist-URL с той же pinned SHA; fallback только на другой
  официальный HTTPS-хост) и `ReadMe` (10 375 Б, SHA-256 `6c0179...`) для
  атрибуции; безопасно распаковывает gzip с лимитом распакованного размера
  (32 673 535 Б + запас; streaming с проверкой счётчика, защита от gzip-
  bomb), проверяет размер и SHA-256 `hip2.dat`
  (`c45d6325...`). При несовпадении размера/SHA — ошибка без перезаписи;
  манифест фиксирует URL/байты/SHA/`fetched_at`/лицензию/атрибуцию.
  Файлы кладутся в `DEST/hipparcos2/hip2.dat`, `hip2.dat.gz`, `ReadMe`.
  Данные не коммитятся, не вендорятся, не перераспределяются.
- `--gaia-file FILE`: локальный экспорт Gaia (CSV/TSV/ECSV), regular file
  (не симлинк), проверка размера ≤ `OCTANT_GAIA_MAX_BYTES` (по умолчанию
  256 МиБ, настраиваемо), копирование в `DEST/gaia/gaia-subset.<ext>`
  (безопасное фиксированное/нормализованное имя), SHA-256/размер, запись в
  манифест (`mode: "local-file"`, исходный абсолютный путь не обязателен,
  имя/URL/`ref_epoch` если известен). Требует `--accept-license`.
- `--gaia-query FILE`: ADQL из файла (не из shell-аргумента без кавычек);
  скрипт проверяет, что запрос содержит `SELECT` и `TOP N` (регистр не
  важен), `1 <= N <= OCTANT_GAIA_MAX_ROWS` (по умолчанию 200 000 или иной
  явно заданный предел; можно увеличить, но не выше лимита формата),
  отказывается от запросов без `TOP`; отправляет один HTTPS GET на
  `https://gea.esac.esa.int/tap-server/tap/sync` с `REQUEST=doQuery`,
  `LANG=ADQL`, `FORMAT=csv`, `QUERY=<urlencoded>`; проверяет HTTP-статус,
  content-type/первую строку (заголовок CSV с обязательными колонками, не
  HTML/XML-ошибка), размер ответа ≤ `OCTANT_GAIA_MAX_BYTES`, сохраняет
  `DEST/gaia/gaia-subset.csv` атомарно, SHA-256/размер, URL/запрос в
  манифест. Никаких автоматических пагинаций/массовых выгрузок; Fair Use и
  CC BY-NC 3.0 IGO — на пользователе; `--accept-license` обязателен.
- `--hipparcos` и `--gaia-file`/`--gaia-query` можно комбинировать в одном
  запуске; без источников — ошибка; `--gaia-file` и `--gaia-query` вместе
  запрещены (или явно выбирается один).
- Манифест `DEST/manifest.json` (schema 1, UTF-8 JSON ≤ 1 МиБ, `SOURCE_DATE_
  EPOCH` фиксирует `fetched_at`; атомарная запись) и `DEST/SHA256SUMS`:

```json
{
  "schema": 1,
  "format": "octant-v6/stars-fetch",
  "generator": "scripts/fetch-star-catalog.sh",
  "fetched_at": "2026-12-22T00:00:00Z",
  "license": "Hipparcos-2: ...; Gaia: CC BY-NC 3.0 IGO ...",
  "sources": {
    "hipparcos2": {
      "catalog": "I/311",
      "name": "Hipparcos, the New Reduction (van Leeuwen, 2007)",
      "epoch": "J1991.25",
      "url": "https://vizier.cfa.harvard.edu/ftp/cats/I/311/hip2.dat.gz",
      "file": "hipparcos2/hip2.dat",
      "bytes": 32673535,
      "sha256": "c45d6325bd59dd691764af173a9702e543804a2b6c1d9fea59210e8332e50a4a",
      "compressed_file": "hipparcos2/hip2.dat.gz",
      "compressed_bytes": 8977907,
      "compressed_sha256": "8e624f843d4254a9b7c2e8dda8e3158dbe825bf98f6bf3dbbae7f0d0b73d6858",
      "readme_sha256": "6c017925d658447d40983da3b459ba16bf9789c8f7573e263952c75692622499",
      "license": "van Leeuwen 2007 / CDS I/311; license unclear; fetch-only",
      "attribution": "van Leeuwen F., 2007, A&A 474, 653; CDS I/311"
    },
    "gaia": {
      "mode": "local-file",
      "release": "unknown/DR3",
      "file": "gaia/gaia-subset.csv",
      "bytes": 12345,
      "sha256": "...",
      "license": "CC BY-NC 3.0 IGO (ESA/Gaia/DPAC)",
      "attribution": "ESA/Gaia/DPAC"
    }
  },
  "files": [
    {"path": "hipparcos2/hip2.dat", "bytes": 32673535, "sha256": "c45d..."}
  ]
}
```

(поля `gaia.query`, `gaia.url`, `gaia.ref_epoch` добавляются для
`tap-query`/когда известны; `files` включает все сохранённые файлы).
`--provenance DEST/manifest.json` передаётся в `xtask stars convert`.

### 5.6. Тесты `xtask stars` и скрипта

- Синтетические тесты парсеров (без реальных данных): строки `hip2.dat`
  ровно 276 Б (собираются форматированием фиксированной ширины), включая
  ведущие пробелы, отрицательные `Plx`/`pm`, пустые/битые поля, неверную
  длину, CRLF, не-ASCII; Gaia CSV/TSV/ECSV: кавычки/`""`, BOM, `#`-заголовок
  ECSV, CRLF, пустые строки, неизвестные колонки, пустой/NULL/NaN RV,
  неполные астрометрические строки и `--strict`, `ref_epoch` в колонке/
  `--gaia-epoch`/конфликт, дубликаты заголовков, лишние/недостающие поля,
  превышение лимитов строк/поля/размера, `source_id=0`, нечисловые/Inf/NaN
  в обязательных полях.
- Roundtrip: `convert` синтетических Hipparcos+Gaia → `check` → `inspect`;
  проверить заголовки/payload/имена/флаги/эпохи/метаданные; `SOURCE_DATE_
  EPOCH` и повторная сборка дают те же байты; `--provenance` с хешем и
  подмена хеша → ошибка; guard `--out` внутри репозитория/`data/`/`.git`
  (временный git-репозиторий в tempdir) → отказ и отсутствие записи;
  атомарность при подмене/ошибке проверки; `check` на мутантах всех полей
  (магия, версии, schema, flags, смещения, padding, сортировка, NaN,
  имена, epoch bounds, chunked SHA, metadata JSON >1 МиБ/невалидный).
- Env-gated реальные тесты (по умолчанию skip/`#[ignore]`): `OCTANT_
  HIPPARCOS_DAT` (алиас `OCTANT_HIPPARCOS_FILE`) — распарсить полный
  `hip2.dat` (если задан), проверить
  `117 955` записей, HIP 32349/91262 значения, `sha256`; `OCTANT_GAIA_CSV`
  — распарсить реальную подвыборку и проверить известную строку Сириуса.
  В CI реальные файлы не нужны; сеть в тестах не используется.

---

## 6. Верификация, эталоны и тестирование

### 6.1. Эталонные значения для тестов (из проверенных данных §1)

| Проверка | Вход | Ожидание |
|---|---|---|
| Hipparcos HIP 32349 | сырая строка `hip2.dat` | `source_id=32349`, `ra_rad=1.7678185359`, `dec_rad=-0.2916993748`, `parallax_arcsec=0.37921`, `pm_ra= -2.6471311802261773e-6`, `pm_dec=-5.929610689546401e-6`, `ref_epoch=(day=-3196, sec=48600)`, `flags`: Hipparcos + HAS_NAME, без RV; имя `HIP 32349` |
| Hipparcos HIP 91262 | сырая строка `hip2.dat` | `ra_rad=4.8735545728`, `dec_rad=0.6768909262`, `parallax=0.13023`, `pm_ra=9.741846108215017e-7`, `pm_dec=1.387682199439825e-6`, та же эпоха, имя `HIP 91262` |
| Gaia DR3 Сириус | CSV-строка §1.2 | `source_id=2947050466531873024`, `ra_rad=1.7677851035758358`, `dec_rad=-0.2918353265829168`, `parallax=0.37448958852876103`, `pm_ra=-2.237756958776532e-6`, `pm_dec=-4.433716238562344e-6`, RV отсутствует (`HAS_RV=0`, `rv=0.0`), `ref_epoch=(day=5844, sec=43200)`, `flags`: Gaia, без имени |
| Эпохи | `J2000/J1991.25/J2016.0/J2017.5` | split-таблица §2.3; `CatalogEpoch::{J2000,J1991_25,J2016}.to_epoch_tdb()` совпадает с `Epoch::<Tdb>::from_parts` |
| `Star`-конверсия | любая валидная запись | `Star::new` возвращает `Ok`; значения полей совпадают с `StarRecord` (RA уже нормализована в `[0,2π)`) |
| `StarEpoch::jd_tdb` | `(-3196, 48600)` / `(5844,43200)` | `2448349.0625` / `2457389.0` |
| Полный Hipparcos | `hip2.dat` | 117 955 записей; все `Star::new` успешны; размер payload/контейнера ≈ суммарно ~10,2 МБ (проверить точно в тесте/скрипте, не хардкодить без нужды); все `source_id` строго возрастают |

### 6.2. Уровни тестов

1. **`octant-data/tests/stars.rs`**: синтетика, границы, мутации, лимиты,
   TLV, случайные байты/`catch_unwind`, без аллокаций; §3.3.
2. **`octant-stars/tests/catalog.rs` + `file.rs` + `reference.rs`**:
   zero-copy/no_std, конверсия `Star`/`Epoch`, сортировка/поиск, имена/RV,
   загрузчик `File` и окружение; env-gated реальные данные; §4.5.
3. **`xtask/src/stars/tests.rs`**: парсеры/писатель/`check`/`inspect`,
   roundtrip, guard, атомарность, метаданные; env-gated реальные файлы;
   §5.6.
4. **Property/fuzz**:
   - `octant-data/tests/parser_properties.rs` + `tests/stars.rs`:
     детерминированный xorshift на префиксах/мутациях/случайных байтах;
     `StarCatalogBank::parse` и все аксессоры не паникуют; `Container::
     parse` на star-сидах даёт `Ok` или типизированную ошибку; ошибки
     детерминированы;
   - `fuzz/fuzz_targets/stars.rs` (или расширение `container_v6`) +
     словарь/семена/`fuzz_like` (§3.3); реальные Hipparcos/Gaia в корпус не
     коммитить;
   - `xtask` тесты парсинга с `catch_unwind`/без паник на произвольных
     байтах (особенно CSV-кавычки/ECSV/фиксированные срезы).
5. **Кросс-проверка xtask ↔ библиотека**: синтетический скрипт/тест
   (в CI — без сети) генерирует синтетические `hip2.dat`-подобные строки и
   Gaia CSV, запускает `cargo xtask stars convert/check`, затем
   `octant-stars`-тест/утилита открывает результат через `File`/
   `StarCatalog` и сверяет записи; опционально `#[ignore]`-тест с
   `OCTANT_HIPPARCOS_FILE`/`OCTANT_STARS_OCTANT` для полного реального цикла.
6. **no_std/фасад/CI**: `octant-stars --no-default-features` (и
   `thumbv7em-none-eabihf`), `octant-apparent --no-default-features`,
   `octant --no-default-features --features apparent`,
   `--features apparent,std`/`apparent,mmap`/`apparent,copy-fallback`,
   `octant-data --no-default-features`; `forbid(unsafe_code)`;
   `scripts/check-crate-contents.sh` (нет данных в `.crate`).
7. **Производительность/оптимизации**: поиск `find_by_source_id` —
   бинарный поиск по `u64`-колонке: для 118k ~17 чтений, для 10M ~24
   чтения; итерация — последовательное чтение колонок; парсер O(N) без
   выделений; `StarCatalog`/`StarRecord` без аллокаций; `File` — mmap/
   copy-fallback. SIMD в MVP не вводится (один и тот же layout/поиск;
   будущие оптимизации — кэш смещений, пакетное чтение колонок, при
   необходимости отдельный `aux_schema = 2` с индексом). Бенчмарк не
   является блокером; достаточно теста/замера на синтетике 1M записей
   (если время позволяет).

---

## 7. Этапы, владение, риски и границы MVP

### 7.1. Этапы и владение файлами

| Этап | Задача | Файлы (владелец) | Зависимости/параллелизм |
|---|---|---|---|
| A | `octant-data`: `StarCatalogBank`, `StarRecord`, `Stars`, константы/коды, интеграция `AuxBank`/`Section`/`Container`, allowlist `stars.octant`, тесты/фуззинг | `crates/octant-data/src/star.rs` (новый), `aux.rs`, `lib.rs`, `path.rs`; `tests/stars.rs` (новый), `aux.rs`, `v6_contract.rs`, `parser_properties.rs`; `fuzz/octant.dict`, `fuzz/scripts/make-corpus.py`, `fuzz/fuzz_targets/{common,stars}.rs`, `fuzz/fuzz_like/src/main.rs`, `fuzz/README.md` | Не зависит от B/C; стартует сразу |
| B | `xtask stars` + скрипт загрузки + метаданные/guard/атомарная запись | `xtask/src/stars/**` (новый), `xtask/src/main.rs` (диспетчер/usage), `scripts/fetch-star-catalog.sh` (новый) | Параллельно с A; зависит только от зафиксированного формата §2; не трогает `crates/` |
| C | `octant-stars`: `StarCatalog`/`StarEntry`/`File`, фичи/зависимость, тесты; фасад/CI | `crates/octant-stars/{Cargo.toml,src/lib.rs,src/catalog.rs,src/file.rs}`, `crates/octant-stars/tests/{catalog.rs,file.rs,reference.rs}`; `crates/octant/Cargo.toml`, `crates/octant/src/lib.rs`; `.github/workflows/ci.yml` | Зависит от A (интерфейсы `StarCatalogBank`/`StarRecord`); после A или после согласования стабов; фасад/CI — после C |
| D | Документация и факт-чекинг: `docs/container.md` (OCTSTR1/aux kind 4), `docs/astronomy.md`, `docs/licenses.md`, `docs/data.md`, `NOTICE`, `THREAT_MODEL.md`/`SECURITY.md`/`docs/benchmarks.md` (актуализация), `README.md`, `docs/design/star-catalog.md` (этот файл) | `docs/**`, `NOTICE`, `README.md` (владелец D, после A/B/C; факт-чекинг — отдельный проверяющий) | После A/B/C; не менять API без согласования |
| V | Независимая верификация: fuzz/мутации, no_std/CI, реальный Hipparcos/Gaia roundtrip, сверка единиц/лицензий, security-чек-лист | только проверка/отчёт; правки — через владельцев файлов | После A–C; триангуляция для парсера/формата (тесты A + независимый `check` B + загрузчик/реальные тесты C) |

Правила параллелизма: A и B можно вести одновременно (B пишет собственный
код по §2, не импортирует `octant-data`); C начинается после появления
публичного API A (или с согласованных сигнатур §3.1), иначе конфликт по
`octant-data`; `crates/octant/Cargo.toml` и `.github/workflows/ci.yml` —
один владелец (C). Не более 3–5 одновременных задач; `std`/`mmap` фичи
фасада и CI — отдельным шагом после стабилизации `File`.

### 7.2. Риски и меры

| Риск | Мера |
|---|---|
| Перепутаны радианы и градусы Hipparcos (raw `hip2.dat` vs VizieR TSV) | Конвертер принимает только raw 276-Б `hip2.dat`; строгая проверка `RArad ∈ [0,2π)`, `DErad ∈ [-π/2,π/2]`; тест на Sirius/Vega; в справке предупреждение |
| Ошибочный `cos(dec)` для `pmRA` | `pmRA` Hipparcos и `pmra` Gaia — уже `μ_α*`; тесты на Sirius/Vega; сверить van Leeuwen/Gaia Data Model при реализации |
| Нет RV в Hipparcos / NULL RV в Gaia | Флаг `HAS_RV`; при сброшенном флаге `rv == 0.0`; пустые/NULL/NaN RV Gaia трактуются как отсутствие; парсер отвергает ненулевое `rv` без флага |
| Неполные строки Gaia (3-параметрические, NULL `parallax/pm`) | По умолчанию пропуск с подсчётом `skipped_incomplete`, `--strict` → ошибка; никогда не подставлять нули вместо отсутствующих параметров |
| Потеря точности эпохи | Split `i32 day + f64 sec`; тесты J1991.25/J2016.0/J2000/J2017.5; никакого `f64 JD` в бинарном формате |
| Дубликаты/несортированные `source_id` | Строгая сортировка при разборе; ошибка дубликата при конвертации (включая смешение Hipparcos/Gaia); бинарный поиск только по валидным данным |
| Огромный Gaia/память/DoS | `MAX_STAR_ENTRIES = 10M`, `MAX_STAR_NAME_POOL = 64 МиБ`, лимиты строк/полей/файлов; скрипт требует `TOP`/лимиты и не качает полный `gaia_source`; `try_reserve`; нет аллокаций в парсере |
| Лицензионное загрязнение Gaia/Hipparcos | fetch-only, `--accept-license`, вне git/`data/`/`.crate`/архива/корпуса; данные не в тестах (только env-gated/синтетика); `check-crate-contents.sh`; явные notices в скрипте/манифесте/документации |
| Юридическая неопределённость Hipparcos-2 | Явно зафиксировать в `licenses.md`/`NOTICE`; не распространять; при необходимости — юридическая оценка до публикации |
| Несовместимость с существующими тестами `aux_kind=4` | Осознанно обновить `tests/aux.rs`/`v6_contract`: `(4,1)` теперь валиден, `(4,2+)`/EOP/leap по-прежнему `UnsupportedAuxSchema` |
| Windows-зарезервированное имя `aux.rs` (уже в репо) | Новый модуль называется `star.rs`; существующий `aux.rs` не переименовывать в этом MVP (отдельная задача при необходимости, чтобы не ломать пути) |
| Расхождение `octant-data` и `octant-stars`/xtask в константах/единицах | Один документ-спецификация; тесты на границы/эталоны; независимый `xtask check` + roundtrip; `Star::new` в `StarCatalog` как защитная проверка |
| Недоступность CDS/зеркал, изменение файла | Allowlist URL + pinned size/SHA в скрипте; при изменении upstream скрипт падает с явной ошибкой; манифест фиксирует фактические SHA/URL/дату; в библиотеке сети нет |
| Паника/OOB на недоверенных байтах | `forbid(unsafe_code)`, checked-арифметика, `get`/`try_from`, fuzz/property/`catch_unwind`, лимиты до циклов; ревью безопасности |

### 7.3. Что явно не входит в MVP

- угловой индекс (HEALPix/RA-дерево) и любой `aux_index` в schema 1;
- отдельный id-индекс (используется сортировка + бинарный поиск по SoA);
- фотометрия (`Hpmag`, `phot_g_mean_mag`), `ruwe`, ошибки астрометрии,
  `astrometric_params_solved`, `Sn`/`So`/`Nc`, ковариационная матрица;
- полный Gaia (`gaia_source` ~1.8 млрд строк / сотни ГБ) и его загрузка;
- кросс-матчинг Hipparcos↔Gaia, слияние дубликатов по координатам/именам,
  присвоение Gaia-записям имён;
- точный перевод TCB→TDB для эпох Gaia (используется номинальная эпоха
  TDB в `Star`/`CatalogEpoch`; оговорка задокументирована);
- Gaia DR4-специфичные поля/форматы сверх `ref_epoch` из колонки/флага;
- 3D-собственное движение/радиальная скорость в астрометрической модели
  (только хранение RV и `Star`-поля);
- изменения `Star`/`CatalogEpoch` API, `octant-apparent`, `octant-observer`,
  `OCTCAT1`, EOP/leap/PCK, v6-контейнера/`OCTIDX1`;
- сеть/HTTP в библиотеке или `xtask`; автоматическая загрузка данных;
- реальные данные в git/`data/`/`.crate`/fuzz-корпусе/релизном архиве.

### 7.4. Открытые вопросы (проверить при реализации)

1. Юридический статус Hipparcos-2 (CDS/ESA/van Leeuwen 2007) — нужна ли
   явная атрибуция/разрешение для публикации производного конвертера;
   зафиксировать в `docs/licenses.md`/`NOTICE`.
2. Актуальный canonical CDS URL `hip2.dat` (в проверочной сессии был 404);
   при реализации проверить и добавить в allowlist скрипта с той же pinned
   SHA (не ослабляя TLS).
3. Подтвердить по Gaia Data Model формулировку `pmra = μ_α*` и поведение
   `NULL` (пустая строка/`NaN`) для выбранного релиза DR4; `ref_epoch`
   DR4 (`2017.5`) проверить на реальной небольшой подвыборке.
4. Нужен ли `--no-hipparcos-names`/`--gaia-query` сразу в MVP скрипта или
   достаточно `--gaia-file` (в документе оба предусмотрены; минимум —
   `--hipparcos` + `--gaia-file`, `--gaia-query` — опционально).
5. Нужны ли в будущем фотометрия/`ruwe`/угловой индекс — только через
   новую `aux_schema = 2` с отдельным проектированием, не расширяя
   `schema = 1` молча.

---

## 8. Ссылки

- `docs/container.md` §4.3 (`OCTAUX1`), `docs/design/pck-aux.md`,
  `docs/design/apparent-observer.md` §6, `docs/design/security-astronomy.md`
  §2.1–2.7, §3.2.
- `crates/octant-data/src/aux.rs`, `catalog.rs`, `container.rs`, `path.rs`;
  `crates/octant-catalog/src/{file.rs,catalog.rs}`;
  `crates/octant-pck/src/{file.rs,pck.rs}`;
  `crates/octant-stars/src/{lib.rs,star.rs}`;
  `xtask/src/pck/{writer.rs,check.rs,convert.rs}`;
  `scripts/fetch-lunar-pck.sh`, `scripts/fetch-small-body-catalog.sh`.
- CDS I/311 ReadMe и `hip2.dat` (зеркало VizieR CfA:
  `https://vizier.cfa.harvard.edu/ftp/cats/I/311/ReadMe`,
  `.../hip2.dat.gz`); CDS landing `https://cdsarc.cds.unistra.fr/viz-bin/cat/I/311`.
- Gaia Archive `https://gea.esac.esa.int/tap-server/tap/sync`; Gaia Data
  License `https://www.cosmos.esa.int/web/gaia-users/license` (CC BY-NC 3.0
  IGO); ESA Space Science Archives Terms and Conditions.
- HEASARC Hipparcos (`mu_RA* = mu_RA × cos(DE)`):
  `https://heasarc.gsfc.nasa.gov/w3browse/all/hipparcos.html` (проверено
  поиском/цитатой; первоисточник — van Leeuwen 2007, A&A 474, 653).
