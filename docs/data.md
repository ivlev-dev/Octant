# Конвейер данных (универсальные контейнеры v6)

Octant поставляет две аналитические теории в отдельном детерминированном
архиве данных:

- **VSOP87** (Меркурий…Нептун, EMB/Солнце) в универсальных контейнерах v6
  (`format_version = 6`, `term_schema = 9`, аналитический `OCTBANK5`,
  `bank_version = 5`, чанковый SHA-256), пять файлов;
- **ELP2000-82B** (Луна) в контейнере v6 с тем же банком `OCTBANK5`, один
  файл.

Каталог малых тел (`OCTCAT1`, `small-bodies.octant`), SPK малых тел из JPL
Horizons и лунная PCK-ориентация (`OCTAUX1`/`OCTPCK1`, `lunar.octant`) —
отдельные fetch-only данные; см. §8,
[`small-bodies.md`](small-bodies.md) и [`pck.md`](pck.md).

Все семейства контейнеров (VSOP87, ELP2000-82B, ELP/MPP02 только через
загрузку, планетарные теории только через загрузку, JPL DE/SPK только через
загрузку, INPOP21a и EPM2021/EPM2021H только через загрузку) используют
**один и тот же формат контейнера v6**; различается вид банка: аналитический
`OCTBANK5` для серий, численный `OCTNUM5` для эфемерид SPK и `OCTCAT1` для
каталога малых тел. v6 сохраняет чанковое дерево целостности (дайджесты
чанков 4 MiB + корень с разделением домена в `payload_sha256`, бит 2 флага
заголовка, `chunk_table_offset` в байтах заголовка `120..128`, таблица
чанков и дополнение после содержимого), меняет `format_version = 6`,
`term_schema = 9`, домен корня `OCTANT-V6-CHUNKED-SHA256`, magic/версии
банков и добавляет `required_features`/`ext_off`/`ext_len`/`OCTEXT1`; записи
секций и раскладки полезной нагрузки не изменились, а устаревшие контейнеры
v1..v5 отклоняются (`UnsupportedVersion { found, supported: 6 }`).
Планетарные теории **VSOP2013/VSOP2010/TOP2013/TOP2010**, лунная теория
**ELP/MPP02**, численные ядра **INPOP21a / EPM2021 / EPM2021H** и **JPL DE**,
лунные либрационные **PCK `.bpc`** (EPM2021/INPOP21a m100/NAIF DE421),
а также **Horizons SPK** и каталог малых тел доступны только через загрузку: никогда не коммитятся, не упаковываются и не
перераспространяются; они преобразуются локально; см. §8,
[`elpmpp02.md`](elpmpp02.md), [`numerical-sources.md`](numerical-sources.md),
[`jpl.md`](jpl.md) и [`pck.md`](pck.md).

Всё здесь офлайново и воспроизводимо. Исходные файлы вендорены побайтово;
конвертеры никогда их не редактируют. Формат на уровне байтов описан в
[`container.md`](container.md); лицензирование — в
[`licenses.md`](licenses.md); безопасность — в
[`../THREAT_MODEL.md`](../THREAT_MODEL.md).

## 1. Раскладка

```text
data/vsop87/
├── README, vsop87.doc, vsop87.chk    # upstream documentation, byte-exact
├── PROVENANCE.md                     # source, date, citation, hashes
├── SHA256SUMS                        # raw files (45 entries)
├── VSOP87A.ear … VSOP87E.sun         # 42 raw series files
└── octant/                           # generated, committed
    ├── vsop87a.octant … vsop87e.octant   # v6, OCTBANK5 linear per-term
    ├── manifest.toml
    └── SHA256SUMS                    # containers + manifest

data/elp82b/
├── ELP1 … ELP36                      # raw series, byte-exact
├── README, elp82b.ps                 # upstream documentation
├── PROVENANCE.md
├── SHA256SUMS                        # raw files (38 entries)
└── octant/                           # generated, committed
    ├── elp82b.octant                 # v6, 36 sections
    ├── manifest.toml
    └── SHA256SUMS
```

Сгенерированные каталоги закоммичены, чтобы `check` мог сравнивать их
побайтово; они же являются полезной нагрузкой релизного архива.

## 2. Воспроизведение

```bash
cargo xtask convert                 # VSOP87 raw -> data/vsop87/octant + manifest + checksums
cargo xtask check                   # raw hashes + deterministic rebuild + validation

cargo xtask elp82b convert           # ELP2000-82B raw -> data/elp82b/octant
cargo xtask elp82b check

# The same VSOP87 pipeline, spelled explicitly:
cargo xtask vsop87 convert6
cargo xtask vsop87 check6
```

`cargo xtask check` выполняет по порядку:

1. проверяет, что `data/vsop87/` содержит ровно 45 ожидаемых файлов
   (42 серии + `README` + `vsop87.doc` + `vsop87.chk`) плюс метаданные;
2. проверяет каждый SHA-256 в `data/vsop87/SHA256SUMS`;
3. заново разбирает и валидирует каждую исходную строку;
4. пересобирает все пять контейнеров v6 в памяти;
5. сравнивает их побайтово с закоммиченными файлами;
6. перегенерирует `manifest.toml` и сравнивает его текстуально;
7. независимо валидирует каждый контейнер (заголовок, таблицу, границы,
   выравнивание, порядок, банк `OCTBANK5`, таблицу чанков и корневую
   контрольную сумму);
8. проверяет `data/vsop87/octant/SHA256SUMS`.

`cargo xtask elp82b check` — аналогичный проход для ELP2000-82B: 36 исходных
файлов, раскладки записей A/B/C, 37 872 члена, один контейнер v6 с 36
секциями. `convert` пишет атомарно (временный файл + переименование).

`cargo xtask convert`/`check` — псевдонимы `cargo xtask vsop87
convert6`/`check6`; они записывают и проверяют закоммиченные контейнеры
`OCTBANK5` и проверяют хеши исходников, побайтовую воспроизводимость,
структуру контейнера и побитовое совпадение членов (`S=0` через `ZERO_S`,
`C=A`, `phi0=B`, `phi1=C`, `alpha`).

## 3. Исходные форматы

### VSOP87

Записи Fortran фиксированной ширины, 132 печатных ASCII-столбца на строку:

```text
header: 17x,i1,4x,a7,12x,i1,17x,i1,i7
term:   1x,4i1,i5,12i3,f15.11,2f18.11,f14.11,f20.11
```

Парсер требует 132 столбца после `\n`/`\r\n`, отсутствие табуляций, BOM и
не-ASCII; букву/версию заголовка против варианта файла, имя тела, тег
координаты (`XYZ`/`LBR`), текст системы координат; `coord` 1..=3, `alpha`
0..=5, последовательные номера членов, уникальные `(coord, alpha)`; коды
членов равны заголовку; конечные коэффициенты; `A = sqrt(S² + K²)`
(математически `hypot(S, K)`; писатель использует `sqrt` для побайтовой
воспроизводимости) и `C = |Σ aᵢ λᵢ′|` в пределах допуска; члены
отсортированы по невозрастающему `|S| + |K|`. Агрегированные счётчики:
A 42 520, B 35 080, C 47 766, D 31 577, E 51 880 членов; 726 секций;
208 823 члена.

### ELP2000-82B

Три фиксированных по столбцам раскладки (первая запись каждого файла —
заголовок и пропускается):

- `ELP1`–`ELP3` (раскладка A, 99 столбцов): `4I3, 2X, F13.5, 6(2X, F10.2)` —
  множители, амплитуда, шесть частных производных;
- `ELP4`–`ELP9`, `ELP22`–`ELP36` (раскладка B, 45 столбцов):
  `5I3, 1X, F9.5, 1X, F9.5, 1X, F9.3` — ζ, D, l′, l, F, фаза, амплитуда,
  период;
- `ELP10`–`ELP21` (раскладка C, 63 столбца): одиннадцать целых множителей,
  фаза, амплитуда, период.

Разбор должен быть по столбцам: отрицательные целые печатаются вплотную к
соседям. `ELP34`–`ELP36` умножаются на `t²`, хотя их заголовки опускают
суффикс; notice важнее заголовка. См. [`elp2000.md`](elp2000.md) для полного
списка аномалий и отчёта о верификации.

## 4. Решения по конвертации

- Контейнеры VSOP87 используют `format_version = 6`, `term_schema = 9`,
  `time_unit = 1`, `bank_mode = 2` и 192-байтовый банк `OCTBANK5`
  (`bank_version = 5`) с флагами `LINEAR | PER_TERM_PHI | ZERO_S`: плоскость
  синуса логически нулевая и опущена, остаются плоскости `C`, `phi0`, `phi1`
  и общая таблица отсутствует. Пять файлов хранят 208 823 члена в 726 секциях
  и занимают всего **5 308 032 Б** (A 1 083 776, B 897 600, C 1 202 752,
  D 815 680, E 1 308 224; размеры не изменились относительно v5, где каждый
  файл получил +64 Б: поле целостности заголовка + один 32-байтовый дайджест
  чанка + 32-байтовое нулевое дополнение). Раскладка полезной нагрузки банка
  та же, что в schema-6 revision 3 / `OCTBANK4`.
  Конвертеры VSOP87, планетарных и лунных данных используют общий
  `xtask/src/container4.rs`.
- `elp82b.octant` использует `format_version = 6` (`theory_id = 10`,
  геоцентрическая эклиптика J2000, LBR, угл. сек + км). Секции основной
  задачи несут калибровку (`cal_kind = 1`, пять частных производных); секции
  возмущений несут 4..11 аргументов и не содержат периода в поставляемом
  контейнере. `series_id` — номер файла ELP 1..36. Это **1 135 616 Б**
  (размер v5 сохранён), 36 секций, 37 872 члена; SHA-256 файла
  `c43c93537b06da61a36508a103d87068dfe3404ddf8315e13959e717200ba4a3`;
  корневой SHA-256 полезной нагрузки
  `f1fd0e5e179cdbf70ed02af36a692b490ba47bfa3dc3791d9fbf07fc5f6b228d`.
- Закоммиченный контейнер ELP имеет `term_schema = 9`, `bank_version = 5` с
  `time_unit = 2` (юлианский век): банки с несколькими аргументами для
  ELP1–3 (`bank_mode = 3`; флаги
  `MULTI_ARG | HAS_COEFS | HAS_CAL | ZERO_B | ZERO_CAL_B`, хранимые `A`, `m`,
  шесть коэффициентов `B1..B6` и пять частных производных; плоскости фазы и
  `cal.b` — логические нули, поэтому `cal.b = 0`, но частные производные всё
  ещё применяются) и линейные по-членные банки для ELP4–36 (`bank_mode = 2`;
  флаги `LINEAR | PER_TERM_PHI | ZERO_C`, `S = A`, `C = 0` логический нуль,
  `phi0 = B + Σ m_j·c_j0`, `phi1 = Σ m_j·c_j1`). Исходный столбец периода —
  только для аудита, в линейном банке не хранится и перекрёстно проверяется
  конвертером.
- Закоммиченные контейнеры занимают всего **6 443 648 Б** (VSOP87 + ELP82B;
  +384 Б к v4: 6 файлов × 64 Б; в v6 размер тот же, что в v5).
- `A` для VSOP87 записывается как `sqrt(S² + K²)` для побитового
  детерминизма; амплитуды ELP хранятся сырыми и калибруются вычислителем.
- Пустые серии отсутствуют; вычислитель даёт ноль. Окна валидности
  консервативны и заданы по телам: VSOP87 Mercury/Venus/Earth/Mars ±4000 лет,
  Jupiter/Saturn ±2000, Uranus/Neptune ±6000, EMB/Sun ±4000; ELP2000-82B
  ±4000 лет вокруг J2000.
- Ни один аналитический контейнер в текущих писателях не имеет blob
  метаданных; `manifest.toml` — читаемый человеком источник метаданных.
  Численные контейнеры (`xtask spk convert`) пишут JSON blob происхождения.
- Валидация уровня набора данных проверяет окна валидности во время
  выполнения. Парсер контейнера отклоняет нефинитные/перевёрнутые границы как
  `DataError::InvalidSection`; `octant-planetary` дополнительно возвращает
  `DataError::InvalidValidity { body_id }` для нефинитного/перевёрнутого
  сохранённого окна и `DataError::TheoryWindowMismatch { body_id }`, когда
  сохранённая граница отстоит более чем на **400 дней** от документированного
  окна теории.

## 5. Манифесты

У каждого сгенерированного каталога свой `manifest.toml`:

- VSOP87: `format_version = 6`, `container = "v6"`, `term_schema = 9`,
  `term_layout = "octant-v6-linear-per-term"`, `bank_version = 5`, пять
  блоков `[[dataset]]` (по одному на вариант), каждый с `term_schema = 9`,
  `time_unit = "millennium"`, `bank_mode = 2`, секциями, счётчиками,
  SHA-256 всего файла и корня полезной нагрузки, и отсортированным списком
  исходных файлов;
- ELP2000-82B: `format_version = 6`, `container = "v6"`, `term_schema = 9`,
  `bank_version = 5`, `term_layout = "octant-v6-analytical"`, один dataset,
  36 записей `[[source]]` и блок калибровки, плюс правило редукции фаз.

ELP/MPP02 (кэш только через загрузку, `cargo xtask elpmpp02 convert`) имеет
свой `manifest.toml` с `format_version = 6`, `container = "v6"`,
`term_schema = 9`, `bank_version = 5`,
`term_layout = "octant-v6-multi-argument"`, `theory_id = 11`,
`arg_set_id = 2`, калибровкой и таблицами секций по вариантам, записями
`[[variant]]` (`llr` `param_set = 2`, `de405` `param_set = 3`), хешами
исходных файлов и примечанием о валидности; `cargo xtask elpmpp02 check`
перегенерирует и сравнивает его.

Эти манифесты сгенерированы; никогда не редактируйте их вручную.
`cargo xtask check` и `cargo xtask elp82b check` перегенерируют и сравнивают
закоммиченные.

Они имеют одинаковое имя в репозитории, поэтому релизный архив переименовывает
их в `manifest-vsop87.toml` и `manifest-elp82b.toml`. Архив также поставляет
объединённый индекс `manifest.toml` для потребителей, ожидающих один файл: он
перечисляет шесть наборов данных с id теории, форматом контейнера, размером в
байтах и SHA-256 и указывает на тематический манифест для подробностей. Он
генерируется `scripts/package-data.sh` из подготовленных байтов, а не `xtask`,
и не содержит временной метки. Библиотека не читает манифесты во время
выполнения; они служат для происхождения и инспекции.

## 6. Релизный архив v6

```bash
./scripts/package-data.sh             # reproducibility checks + archive
./scripts/package-data.sh --no-check  # skip cargo xtask checks only
```

создаёт:

```text
dist/octant-data-v6.tar.zst
dist/SHA256SUMS
```

Содержимое (фиксированный ASCII-порядок, плоско, без каталогов):

| Файл | Назначение |
|---|---|
| `NOTICE` | атрибуция кода и данных, принятие риска |
| `PROVENANCE-vsop87.md` | источник VSOP87, хеши, верификация |
| `PROVENANCE-elp82b.md` | источник ELP2000-82B, хеши, верификация |
| `SHA256SUMS` | дайджесты шести контейнеров и трёх манифестов |
| `manifest.toml` | объединённый индекс шести наборов данных |
| `manifest-vsop87.toml` | сгенерированные метаданные VSOP87 |
| `manifest-elp82b.toml` | сгенерированные метаданные ELP2000-82B |
| `vsop87a.octant` … `vsop87e.octant` | v6, `OCTBANK5` линейный по-членный |
| `elp82b.octant` | v6, `OCTBANK5` (несколько аргументов + линейный) |

Это 13 файлов. `SHA256SUMS` покрывает девять файлов полезной нагрузки (шесть
контейнеров, три манифеста); `NOTICE`, два файла `PROVENANCE` и сам
`SHA256SUMS` не перечислены, что соответствует соглашению архива.

Детерминизм: элементы пишутся в фиксированном порядке с режимом 0644,
uid/gid 0, mtime 0 и пустыми именами владельцев (ustar), затем сжимаются
однопоточным `zstd -19`. Объединённый индекс строится из подготовленных
байтов, поэтому тоже воспроизводим. Скрипт собирает архив **дважды** и
прерывается, если байты различаются. `--no-check` пропускает только проверки
пересборки `cargo xtask`; контрольные суммы исходников проверяются всегда.
Сетевой доступ не используется.

После сборки скрипт проверяет `dist/SHA256SUMS`, затем запускает
`scripts/verify-data.sh --quiet`, который независимо проверяет белый список
элементов, детерминированные метаданные, внутренние контрольные суммы, каждый
заголовок контейнера (`format_version = 6`, обязательный флаг
`CHUNKED_SHA256`, `term_schema = 9`, 128-байтовые секции, `OCTBANK5` с
`bank_version = 5`, известные флаги `0x1FFF`, правила нулевых/чередующихся
плоскостей и индексы `u16`, `chunk_table_offset`, таблицу чанков и корень),
точные размеры контейнеров и оба манифеста — объединённый и тематические
(`container = "v6"`, `term_layout` v6).
Текущий релизный архив — **`octant-data-v6.tar.zst` — 2 980 858 байта**,
SHA-256
`df6345b4ad9e1f795312296adebb8b224a35e010986245592a157d32b3356069`;
`dist/SHA256SUMS` покрывает только этот архив. Суффикс `v6` — это
`format_version` контейнера (= `term_schema = 9`); архив v5 заменён и удалён.
Архив собирается однопоточным `zstd -19` (детерминированно, две сборки
сравниваются побайтово); `verify-data.sh`, `cargo xtask check` и
`cargo xtask elp82b check` проходят побайтово.

### Проверка

```bash
./scripts/verify-data.sh                       # default dist/octant-data-v6.tar.zst
./scripts/verify-data.sh path/to/archive.tar.zst
```

Проверяльщик отклоняет любой лишний или отсутствующий элемент, разделитель
пути, симлинк, необычный файл, неверные режим/владельца/mtime, имя,
содержащее `vsop2013`, `vsop2010`, `top2013` или `top2010`, несовпадение
контрольной суммы, неверный маркер magic/версии/порядка байтов,
невыровненный или выходящий за границы контейнер, неверный
`term_schema`/ревизию банка и хеш полезной нагрузки, не совпадающий с
заголовком. Он не распаковывает на диск.

### Установка

```bash
mkdir -p "$HOME/.local/share/octant"
tar --zstd -xf octant-data-v6.tar.zst -C "$HOME/.local/share/octant"
cd "$HOME/.local/share/octant" && sha256sum -c SHA256SUMS
export OCTANT_DATA_DIR="$HOME/.local/share/octant"
```

Архив плоский, поэтому один и тот же `OCTANT_DATA_DIR` обслуживает VSOP87 и
Луну; манифесты и файлы происхождения лежат рядом с контейнерами, но загрузчик
их не читает.

Архив **не** встроен ни в один `.crate`; `scripts/check-crate-contents.sh`
падает, если в списке пакета появляются пути данных, `*.octant` или
`*.tar.zst`.

## 7. Поиск во время выполнения и безопасность

- `OCTANT_DATA_DIR` выбирает корень данных. Загрузчик открывает внутри него
  по точному имени `vsop87a.octant` … `vsop87e.octant`, `elp82b.octant`,
  `elpmpp02.octant`, `elpmpp02-llr.octant`, `elpmpp02-de405.octant`, четыре
  планетарных контейнера (`vsop2013/vsop2010/top2013/top2010.octant`) и
  численный контейнер только через загрузку `jpl_de.octant` (или любой
  преобразованный численный контейнер через `OCTANT_SPK_FILE`/`OCTANT_JPL_FILE`),
  каталог малых тел `small-bodies.octant`, лунный PCK `lunar.octant` и
  звёздный каталог `stars.octant`.
- Явные пути: `OCTANT_VSOP87A_FILE` … `OCTANT_VSOP87E_FILE`,
  `OCTANT_ELP82B_FILE`, `OCTANT_ELPMPP02_FILE`, `OCTANT_PLANETARY_FILE`,
  `OCTANT_SPK_FILE`, `OCTANT_JPL_FILE` (`OCTANT_SPK_FILE` имеет приоритет над
  `OCTANT_JPL_FILE` для численных загрузчиков), `OCTANT_CATALOG_FILE`/
  `OCTANT_SMALL_BODIES_FILE` (каталог), `OCTANT_STARS_FILE`/`OCTANT_STAR_CATALOG_FILE`
  (звёздный каталог; по умолчанию `stars.octant`), или API `open_path`.
  Явные переменные окружения разрешаются через `DataRoot::from_env()`,
  поэтому `OCTANT_DATA_DIR` обязателен всегда, когда одна из них задана (иначе
  `LoadError::DataDirRequiredForExplicitPath`). Путь должен оставаться внутри
  канонического корня: абсолютные выходы/`..` возвращают
  `LoadError::PathNotAllowed`; симлинки/точки повторного разбора возвращают
  `LoadError::SymlinkNotAllowed`.
- Файлы открываются только для чтения и отображаются только для чтения.
  Device/inode/size/mtime сравниваются до открытия, после открытия и после
  отображения. Дерево чанков полезной нагрузки (каждый дайджест 4-MiB чанка
  + корень с разделением домена) проверяется
  `Container::parse(Verify::Payload)`. На x86/x86-64 закреплённый крейт `sha2`
  (=0.10.9) выбирает SHA-NI во время выполнения, когда доступно (~1 409 МБ/с
  на хосте разработки), и иначе откатывается к программной реализации; фича
  `asm` не включена. Сбой отображения сохраняет причину ОС в
  `LoadError::MmapFailed { path, source }`, открываемую через
  `std::error::Error::source()`.
- Валидация **не выделяет память на последовательном пути** в каждой сборке
  `no_std`, в сборке `std` по умолчанию без `parallel` и для малых
  контейнеров даже при включённом `parallel`. У `octant-data` есть
  опциональная фича `parallel` (`parallel = ["std", "dep:rayon"]`,
  закреплённый `rayon = "=1.12.0"`), пробрасываемая фичей `parallel` в
  `octant`, `octant-vsop87`, `octant-elp2000`, `octant-elpmpp02`,
  `octant-planetary`, `octant-spk` и `octant-jpl` (по умолчанию включена
  только в фасаде `octant`). При `std` + `parallel` контейнеры размером не
  менее **2 МиБ** с как минимум **2 секциями** валидируют независимые
  проверки по секциям (аналитические и численные банки) в пуле rayon,
  собирают результаты в порядке таблицы и выполняют межсекционные проверки
  (перекрытие диапазонов членов, владение/равенство общей таблицы, порядок
  ключей, метаданные по телам) последовательно, поэтому сообщённая ошибка —
  первая в порядке таблицы, идентичная последовательному пути.
  `Verify::Payload` на этом пути перекрывает хеширование чанков со структурной
  валидацией; структурная ошибка всё равно имеет приоритет над
  `ChecksumMismatch`, а многочанковые полезные нагрузки хешируют свои 4-MiB
  чанки конкурентно с проверкой/свёрткой дайджестов и корня в порядке чанков.
  Параллельный путь выделяет небольшой вектор результатов (~42 КиБ для
  592 секций VSOP2013), дайджесты по чанкам для многочанковой верификации и
  при первом использовании в процессе — рабочие потоки пула rayon; сам
  возвращаемый `Container` не владеет динамической памятью. В поставляемых
  данных большие планетарные контейнеры и численные банки DE (многие МБ)
  используют параллельный путь, тогда как VSOP87 (0,82–1,31 МБ) и ELP2000-82B
  (1,14 МБ) остаются ниже 2 МиБ на последовательном пути и являются
  одночанковыми контейнерами. См. [`container.md`](container.md#8-валидация)
  и [`benchmarks.md`](benchmarks.md).
- Все теоретические загрузчики (`octant-vsop87`, `octant-elp2000`,
  `octant-elpmpp02`, `octant-planetary`, `octant-spk`, `octant-jpl`) по
  умолчанию используют `Verify::Payload`: `File::open*` /
  `File::open_from_env` проверяют чанковый SHA-256 полезной нагрузки (таблица
  чанков + корень) один раз на дескриптор (кэшируется в `OnceLock`) до
  возврата `File::dataset()`/`File::ephemeris()`. Первый аналитический вызов
  `dataset()` разбирает и валидирует `Container` один раз и строит набор
  данных из того же контейнера (`from_container`), кэшируя `Ok`/`Err`;
  повторные вызовы при `Ok` переиспользуют дайджест, но заново выполняют
  структурную валидацию, а кэшированная `Err` возвращается сразу
  (конкурентные первые вызовы могут разбираться параллельно до установки
  `OnceLock`). `HeaderOnly` выполняет один разбор `HeaderOnly`; повторный
  `dataset()` на таком дескрипторе всё ещё делает структурный разбор
  (кэшируется только SHA), а `verify_payload()` не изменён. Храните
  возвращённый `Dataset`/`Elp82b`/`Planetary`/`Ephemeris`, а не вызывайте
  аксессор в горячем цикле. Конструкторы
  `File::*_with_verify(..., Verify::HeaderOnly)` — явный опциональный быстрый
  запуск для доверенного неизменяемого каталога данных: они пропускают
  **только** контрольную сумму полезной нагрузки (структурный парсер, включая
  проверки заголовка/таблицы чанков/дополнения v6, ограничение путей и
  проверки mmap/`stat`, всё ещё выполняются). В режиме `HeaderOnly`
  `payload_verified()` остаётся `false`; вызовите `File::verify_payload()`
  позже, чтобы проверить и закэшировать дайджест. `File::verify_mode()`
  сообщает запрошенный режим. Для ручного разбора используйте
  `Container::parse(bytes, Verify::Payload)`. Контейнер v5 отклоняется с
  `UnsupportedVersion { found: 5, supported: 6 }`; v5-ридера, `rewrap-v5` и
  `rewrap-v6` нет — старые контейнеры пересобираются конвертерами из исходных
  данных.
- Предел на файл — **128 МиБ** для аналитических загрузчиков
  (`DEFAULT_MAX_FILE_SIZE`). Численные загрузчики (`octant-spk`/`octant-jpl`)
  и звёздный каталог (`octant-stars::File`) используют `DataRoot::new_numeric`,
  чей предел по умолчанию — **16 ГиБ**
  (`DEFAULT_MAX_FILE_SIZE_NUMERIC`) для многогигабайтных контейнеров DE и
  крупных звёздных каталогов.
  `OCTANT_MAX_FILE_SIZE` (байты) переопределяет предел для обоих. Предел —
  ресурсное ограничение, а не граница безопасности: он ограничивает адресное
  пространство `mmap` и работу парсера, тогда как граница доверия — белый
  список путей плюс контрольная сумма. Специальные файлы, пустые файлы и
  симлинки отклоняются.
- Каждый поставляемый контейнер архива — `format_version = 6`,
  `term_schema = 9`, аналитический `OCTBANK5` (`bank_version = 5`) с
  обязательным флагом `CHUNKED_SHA256`; банк каталога — `OCTCAT1`
  (`bank_kind = 3`), служебный `OCTAUX1` (`bank_kind = 4`) реализован для
  PCK-ориентации (`aux_kind = 3`, `aux_schema = 1`, payload `OCTPCK1`) и
  звёздного каталога (`aux_kind = 4`, `aux_schema = 1`, payload `OCTSTR1`);
  EOP/leap и иные схемы отклоняются типизированно. Численные контейнеры v6 используют
  `OCTNUM5` (`bank_version = 5`, кодировка 1..7) с тем же форматом
  заголовка/секций. Любая другая версия формата (v1..v5), схема членов,
  отсутствующий чанковый флаг, вид/версия банка или численная кодировка
  отклоняются с `UnsupportedVersion { found, supported: 6 }`,
  `UnsupportedTermSchema`, `InvalidHeader`, `UnsupportedBankKind`,
  `UnsupportedBankVersion` или `UnsupportedNumericEncoding`; общая таблица
  аргументов более 65 536 записей отклоняется с
  `DataError::BadSharedArgumentCount { found }`.
- Считайте каталог данных неизменяемым. Усечение файла после `mmap` может
  вызвать `SIGBUS`; это задокументированный остаточный риск. Используйте
  фичу `copy-fallback` или монтирование только для чтения, если это важно.
- В Unix последний компонент открывается с `O_NOFOLLOW` плюс проверки
  симлинков. В Windows точки повторного разбора проверяются до открытия, но
  подмена последнего компонента между этой проверкой и `open` остаётся
  задокументированным остаточным риском (`THREAT_MODEL.md` T-02); Windows вне
  релизной матрицы.
- Сетевого доступа во время сборки или выполнения нет.

Полная модель, включая то, что может сделать локальный атакующий вне границы
доверия, находится в [`../THREAT_MODEL.md`](../THREAT_MODEL.md).

## 8. Планетарные данные только через загрузку

VSOP2013, VSOP2010, TOP2013 и TOP2010 **не** вендорены, не входят в архив,
ни в один крейт и ни в корпус фаззинга:

```bash
./scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
# v6 is the only layout `convert` writes
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
export OCTANT_DATA_DIR=/tmp/octant-planetary-out
# optional explicit path inside OCTANT_DATA_DIR:
# export OCTANT_PLANETARY_FILE=/tmp/octant-planetary-out/vsop2013.octant
```

### Лунные данные ELP/MPP02 только через загрузку

Серии коэффициентов ELP/MPP02 (Chapront & Francou 2003, A&A 404, 735;
IMCCE/SYRTE, декабрь 2002) **доступны только через загрузку**: явная открытая
лицензия не опубликована, и они не коммитятся, не упаковываются и не
перераспространяются.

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

Скрипт загрузки закрепляет 9 файлов (3 674 705 Б: `README.TXT`, `ELPMPP02.for`,
`elpmpp02.pdf`, `ELP_MAIN.S1..S3`, `ELP_PERT.S1..S3`), проверяет
`Content-Length` и SHA-256, пишет `<file>.sha256` и
`SHA256SUMS.elpmpp02`; кэш по умолчанию — `$OCTANT_ELPMPP02_CACHE`, иначе
`~/.cache/elpmpp02`, иначе `/tmp/elpmpp02`. `xtask elpmpp02 convert` пишет
`elpmpp02-llr.octant` / `elpmpp02-de405.octant` (по 1 444 928 Б, 14 секций,
35 901 член; универсальный v6 `OCTBANK5`, `theory_id = 11`, `arg_set = 2`,
`param_set = 2/3`, frame 4, units 4, TDB, век) плюс `manifest.toml` и
`SHA256SUMS`, и отказывается писать внутри git-репозитория. `check` проверяет
хеши исходников, детерминированную побайтовую пересборку, разбор/метаданные
контейнера, совпадение членов, manifest/SHA256SUMS и контроли Table 8. См.
[`elpmpp02.md`](elpmpp02.md).

### Численные данные INPOP21a, EPM2021 и EPM2021H только через загрузку

INPOP21a (IMCCE Legal Notice) и EPM2021/EPM2021H (IAA RAS Terms of Use) —
большие ядра SPICE SPK, преобразуемые существующим потоковым конвейером
`xtask spk convert` в контейнеры v6 `OCTNUM5`. Они доступны только через
загрузку и никогда не коммитятся, не архивируются и не поставляются в
комплекте.

```bash
scripts/fetch-numerical-sources.sh --inpop21a --span 100|1000|both
scripts/fetch-numerical-sources.sh --epm2021 [--spk-only]
scripts/fetch-numerical-sources.sh --epm2021h --spk-only
scripts/convert-numerical-sources.sh --inpop21a --span 100
scripts/convert-numerical-sources.sh --epm2021
scripts/convert-numerical-sources.sh --epm2021h --no-fetch
# options: --dest DIR, --out DIR, --no-fetch, --no-convert;
# env caches: OCTANT_INPOP_CACHE, OCTANT_EPM_CACHE, OCTANT_EPM2021H_CACHE,
# OCTANT_FETCH_MAX_TIME (curl --max-time; partial .part is resumed),
# OCTANT_FETCH_INSECURE_TLS=1 (disable TLS verification for EPM hosts only)
```

Скрипт загрузки проверяет `Content-Length`, возобновляет `.part`, вычисляет
SHA-256 локально (вышестоящие источники не публикуют таблицу дайджестов),
пишет `<file>.sha256` и `SHA256SUMS.<source>`, отклоняет небезопасные пути
элементов tar INPOP и печатает уведомления о лицензиях. Для хостов
`ftp.iaaras.ru` при ошибке TLS (истёкший сертификат/`Unexpected TLS EOF`)
скрипт повторяет запрос с `curl -k` и предупреждением в stderr, всё равно
проверяя размер и SHA-256; `OCTANT_FETCH_INSECURE_TLS=1` отключает проверку
сертификата сразу только для EPM-хостов (INPOP/NAIF без изменений). Выходы по
умолчанию — `~/.cache/inpop21a-converted` (`inpop21a_m100_p100.octant`
26 517 440 Б, `inpop21a_m1000_p1000.octant` 265 472 320 Б, по 13 секций,
включая TT−TDB) и `~/.cache/epm-converted` (`epm2021.octant` 153 790 400 Б,
22 секции, SPK type 20 + TT−TDB + 9 малых тел, покрытие JD
2374000.5..2530000.5; `epm2021h.octant` 10 941 680 064 Б, в v6 SHA-256 пересчитывается
(исторический v5-хеш `9ec36ddd…fa1d`), 22 секции, тот же набор целей, покрытие JD
−3 100 000…8 000 000, 81,626 с). Входной `epm2021h.bsp` — 10 977 106 944 Б,
SHA-256 `ad4d841a…96e9`, type 20/2, frame 1, 22 сегмента; конвертация
потоковая, MaxRSS 10 728 292 КБ включает mmap-страницы 11 ГиБ входа.
Сквозная проверка parse/state контейнера EPM2021H в release выполнена
интегратором (`cargo test --release -p octant-spk --test
real_numerical_sources` с `OCTANT_EPM_SPK=…/epm2021h.octant` — 2 passed;
геоцентрическая Луна против DE440s в допуске 10 м, parse/verify Payload,
покрытие). SPK-конвейер не читает лунную либрационную PCK `.bpc`; она
обрабатывается отдельным конвейером `scripts/fetch-lunar-pck.sh` +
`cargo xtask pck` (`octant-pck`), см. ниже и [`pck.md`](pck.md).
`epm2021h.bpc` в этой работе не скачивался и не проверялся. Опциональные
тесты: `crates/octant-spk/tests/real_numerical_sources.rs`
(`OCTANT_INPOP_SPK`, `OCTANT_EPM_SPK`; отдельной переменной для EPM2021H пока
нет). См. [`numerical-sources.md`](numerical-sources.md).

### Лунные либрационные PCK только через загрузку

Лунная PCK-ориентация (`moonlibr_epm2021.bpc/.tf` EPM2021, `.bpc/.tf` из
архива INPOP21a m100, `moon_pa_de421_1900-2050.bpc` NAIF DE421) **не**
входит в репозиторий, `data/`, `.crate` или релизный архив. Загрузка — только
fetch-only скриптом в кэш вне репозитория:

```bash
scripts/fetch-lunar-pck.sh --dest "$HOME/.cache/octant-pck" \
    --source epm|epm2021|inpop|inpop21a-m100|naif|naif-de421|all \
    --accept-license [--force] [--dry-run]
cargo xtask pck inspect "$HOME/.cache/octant-pck/moonlibr_epm2021.bpc" \
    --tf "$HOME/.cache/octant-pck/moonlibr_epm2021.tf" --body 301
cargo xtask pck convert \
    --in "$HOME/.cache/octant-pck/moonlibr_epm2021.bpc" \
    --tf "$HOME/.cache/octant-pck/moonlibr_epm2021.tf" \
    --source-manifest "$HOME/.cache/octant-pck/manifest.json" \
    --body 301 --out "$HOME/.cache/octant-pck/lunar.octant"
cargo xtask pck check --in "$HOME/.cache/octant-pck/lunar.octant" --inspect
export OCTANT_DATA_DIR="$HOME/.cache/octant-pck"
export OCTANT_PCK_FILE="$HOME/.cache/octant-pck/lunar.octant"
```

Скрипт пишет только в `$OCTANT_PCK_CACHE`/`~/.cache/octant-pck` (или
`--dest`), отказывается писать в git-репозиторий, требует `--accept-license`,
проверяет закреплённые размер и SHA-256, кладёт `.part` + атомарное
переименование, `SHA256SUMS`/`SHA256SUMS.pck` и `manifest.json` (совместим с
`--source-manifest`). Для `ftp.imcce.fr`/`naif.jpl.nasa.gov` — только
проверенный TLS; для `ftp.iaaras.ru` при ошибке TLS (или
`OCTANT_FETCH_INSECURE_TLS=1`) — повтор с `curl -k` и предупреждением в stderr
с проверкой размера/SHA-256. EPM2021H (`epm2021h.bpc`) и INPOP21a m1000 PCK
скрипт не качает и они не проверены. Формат `OCTAUX1`/`OCTPCK1`, API
`octant-pck`, ограничения и лицензии — [`pck.md`](pck.md). Опциональные тесты:
`OCTANT_EPM_BPC`/`OCTANT_INPOP_BPC`/`OCTANT_NAIF_BPC` (сырые `.bpc` в
`xtask`) и `OCTANT_LUNAR_PCK` (сконвертированный `.octant` в `octant-pck`).

### Данные JPL/SPK только через загрузку

Ядра JPL DE (`de440s`, `de440`, `de441_part-1/2`, `de442s`, `de442`, более
старые `de4xx`, плюс спутники/астероиды/кометы/космические аппараты)
**не** вендорятся, не упаковываются и не перераспространяются. Загрузите их
во временный каталог и преобразуйте потоковым конвертером:

```bash
./scripts/fetch-jpl-ephemeris.sh --dest /tmp/jpl-kernels --de440s
cargo xtask spk convert --raw /tmp/jpl-kernels/de440s.bsp --out /tmp/jpl-out/de440s.octant
# DE441: both parts into one container (later input wins on overlaps)
cargo xtask spk convert \
  --raw /tmp/jpl-kernels/de441_part-1.bsp /tmp/jpl-kernels/de441_part-2.bsp \
  --out /tmp/jpl-out/de441.octant
# or the full helper (fetch + convert, defaults ~/.cache/jpl-kernels ~/.cache/jpl-converted):
./scripts/convert-jpl-ephemeris.sh --de440s --de440 --de441
export OCTANT_DATA_DIR=/tmp/jpl-out
# optional explicit family inside OCTANT_DATA_DIR:
# export OCTANT_SPK_FILE=/tmp/jpl-out/de440s.octant
# export OCTANT_JPL_FILE=/tmp/jpl-out/de440s.octant
```

Скрипт загрузки проверяет `Content-Length`, возобновляет загрузки `.part`,
вычисляет SHA-256 локально, пишет `<file>.sha256` и `SHA256SUMS.jpl`,
поддерживает
`--planets`/`--satellites`/`--asteroids`/`--comets`/`--spacecraft`/`--all`/
`--kernel NAME` и переиспользует кэшированные файлы только при совпадении
размера и дайджеста. `xtask spk convert` / псевдоним `jpl convert` читает
DAF/SPK little- или big-endian types
1/2/3/5/8/9/12/13/14/15/17/18/19/20/21, отбрасывает динамические системы
координат или поворачивает фиксированные системы к канонической ICRF/J2000,
объединяет входы по `(target, center)` с приоритетом более позднего входа,
раскрывает type 19 и пишет банки `OCTNUM5` с JSON-метаданными происхождения
(имена источников, размеры, SHA-256, исходная система/тип, счётчики). Он
отклоняет/записывает неподдерживаемые системы и типы SPK типизированными
ошибками. Выход — v6 (`format_version = 6`, `term_schema = 9`,
`OCTBANK5`/`OCTNUM5`, домен `OCTANT-V6-CHUNKED-SHA256`; чанковый SHA-256,
SHA-NI через закреплённый `sha2 = "=0.10.9"`; хеширует каждый 4-MiB чанк за
один потоковый проход, дописывает таблицу чанков + корень; SHA-256 входа в
фоновых ограниченных потоках). Type 21 разбирает `MAXDIM`/`DLSIZE`/`N` и
пишет MDA encoding 5 компактным шагом `DLSIZE*8`; `--source-manifest` переносит
provenance Horizons. Фиксированные численные записи (кодировки 1/3/5) пишутся
с компактными шагами с точной полезной нагрузкой (выравнивание 8 байт;
устаревшие 64-байтово-дополненные шаги с нулевым хвостом остаются
читаемыми), сокращая содержимое преобразованного набора из 15 ядер с
6 278 667 328 Б до 5 912 367 104 Б (−366 300 224 Б, −5,834%) при побитово
идентичных коэффициентах и состояниях; v6 добавляет один 32-байтовый
дайджест на каждый 4-MiB чанк плюс выравнивающее дополнение к каждому
файлу. `rewrap-v5` удалён; локальные кэши эпохи v5 (`~/.cache/jpl-converted-v5/`,
`~/.cache/v5-planetary`) не читаются и переконвертируются в v6. См.
[`jpl.md`](jpl.md)
для единиц, правил систем координат, точности, ограничений и размеров
преобразованных файлов.

`convert` пишет универсальную раскладку v6 (`format_version = 6`,
`term_schema = 9`, `OCTBANK5` `bank_version = 5`, чанковый SHA-256):
192-байтовый заголовок, `time_unit = 1` (юлианское тысячелетие),
`bank_mode = 1` (linear-shared), дедуплицированную таблицу `(φ0, φ1)` один раз
на тело (ограничена `1..=65 536` записями), индекс `u16` на член и члены,
стабильно отсортированные по индексу аргумента. 27 полностью нулевых по
синусу секций устанавливают `ZERO_S` (плоскость косинуса + индекс,
10 Б/член); остальные 1 910 секций используют `INTERLEAVED_SC` с парами
`[S_i, C_i]` плюс индекс `u16` (18 Б/член). Измеренные размеры контейнеров
v4/v5/v6: VSOP2013 52 411 520 Б, VSOP2010 50 777 280 Б, TOP2013 6 752 320 Б,
TOP2010 5 461 440 Б (всего 115 402 560 Б; размеры не меняются, меняются
версия/магия/схема/домен корня и SHA-256; переконвертируйте, планетарные
данные доступны только через загрузку и не архивируются). `cargo xtask
planetary check` проверяет раскладку v6 и отклоняет любую другую. `dump <file>` печатает `term_schema` и с `--terms` подробности общей
таблицы секции.

Каждый загрузчик наборов данных принимает только `format_version = 6`,
`term_schema = 9`; более старые раскладки (включая v4) отклоняются при
загрузке. Тесты и бенчмарки используют `OCTANT_PLANETARY_DIR` и по умолчанию
`/tmp/octant-planetary-out` (сырые эталонные файлы: `OCTANT_PLANETARY_DATA`,
по умолчанию `/tmp/octant-planetary-data`); запланированный workflow тоже
преобразует в v6 в `/tmp`. Локальный кэш эпохи v5 нужно переконвертировать в
v6.

Скрипт загрузки закрепляет SHA-256-дайджесты всех вышестоящих файлов и пишет
только в запрошенный временный каталог. Конвертер отказывается писать свой
вывод внутрь репозитория. IMCCE требует разрешения на воспроизведение этих
данных и ограничивает коммерческое/профессиональное использование; см.
[`licenses.md`](licenses.md) §4. То же относится к ELP/MPP02 только через
загрузку (явной открытой лицензии нет), INPOP21a (IMCCE Legal Notice) и
EPM2021/EPM2021H (IAA RAS Terms of Use). Закоммиченные данные и релизный
архив — v6: `dist/octant-data-v6.tar.zst` **2 980 858 Б**, SHA-256
`df6345b4ad9e1f795312296adebb8b224a35e010986245592a157d32b3356069`.

### CI: синтетическое в запросах на слияние, официальное в запланированном запуске

Официальные серии велики (~700 МБ исходных файлов) и лицензионно ограничены,
поэтому они не являются зависимостью pull request. Численное покрытие
разделено:

| набор | данные | запускается |
|---|---|---|
| `crates/octant-planetary/tests/structural.rs` | генерируется в памяти | каждый push/PR (`ci.yml`) |
| `crates/octant-planetary/tests/reference_synthetic.rs` | генерируется в памяти | каждый push/PR (`ci.yml`) |
| `crates/octant-planetary/tests/schema6.rs` | генерируется в памяти; реальные контейнеры при наличии | каждый push/PR (`ci.yml`) |
| `crates/octant-planetary/tests/reference.rs` | официальный `.ctl` + преобразованные контейнеры v6 | `.github/workflows/planetary-reference.yml` (еженедельно + `workflow_dispatch`) |

`reference_synthetic.rs` строит текущий аналитический контейнер v6 из
фиксированных коэффициентов: один постоянный аргумент и три периодических,
общие для 18 членов по всем шести элементам (`a, l, k, h, q, p`) и обеим
степеням времени. Он проверяет элементы против ручной суммы по общей таблице
аргументов, а состояние — против независимого классического решения Кеплера;
опубликованный вектор Pluto `.ctl` закрепляет соглашение об элементах.
Структурный тест сохраняет покрытие парсера контейнера, схемы и ошибок
валидации.

Запланированный/ручной workflow существует потому, что официальные сетки
`.ctl` и дальнодиапазонные векторы Чебышёва — единственный внешний численный
оракул. Он скачивает исходные серии в `/tmp`, преобразует их в `/tmp`,
запускает `tests/reference.rs` и ничего не загружает. `tests/reference.rs` —
no-op при отсутствии данных, поэтому workflow также проверяет, что все четыре
контейнера существуют.

Локальный эквивалент (всё вне репозитория):

```bash
scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out

# official .ctl grid + long-range vectors (the scheduled workflow)
OCTANT_PLANETARY_DIR=/tmp/octant-planetary-out \
OCTANT_PLANETARY_DATA=/tmp/octant-planetary-data \
  cargo test -p octant-planetary --release --test reference -- --nocapture

# data-free suites used by pull-request CI
cargo test -p octant-planetary --test structural --test reference_synthetic --test schema6
```

Без `OCTANT_PLANETARY_DIR` планетарные тесты и бенчмарки ищут в
`/tmp/octant-planetary-out`; используйте переменную, если контейнеры лежат в
другом месте. Файлы `.ctl` читаются из `OCTANT_PLANETARY_DATA` (по умолчанию
`/tmp/octant-planetary-data`). Тест/бенчмарк `System` для `octant` по
умолчанию использует `/tmp/opencode/planetary-out`.

### Звёздный каталог Hipparcos-2 и Gaia только через загрузку

Реальные данные Hipparcos-2 (CDS I/311, van Leeuwen 2007; статус лицензии
неясен) и Gaia (CC BY-NC 3.0 IGO, ESA/Gaia/DPAC), как и производные
контейнеры `stars.octant`/`hipparcos2.octant`/`gaia-subset.octant`
(`OCTAUX1`, `aux_kind = 4`, `aux_schema = 1`, payload `OCTSTR1`), не входят
в git, `data/`, `.crate`, fuzz-корпус или релизный архив. Только локальная
загрузка/регистрация в кэш вне репозитория и локальная конвертация:

```bash
# План без сети и без записи:
scripts/fetch-star-catalog.sh --dry-run --hipparcos

# Hipparcos-2 (pinned CfA-зеркало VizieR: ReadMe, hip2.dat.gz -> hip2.dat):
scripts/fetch-star-catalog.sh --dest "$HOME/.cache/octant-stars" \
    --hipparcos --accept-license

# Опционально локальный Gaia CSV/TSV/ECSV (<= 256 MiB) или одна ADQL-выборка:
scripts/fetch-star-catalog.sh --dest "$HOME/.cache/octant-stars" \
    --gaia-file /tmp/opencode/stars/gaia_sirius.csv --accept-license
# scripts/fetch-star-catalog.sh --dest "$HOME/.cache/octant-stars" \
#     --gaia-query /path/to/small-query.sql --accept-license

# Сборка и проверка v6-контейнера (xtask откажется писать в git/data/dist/.crate):
cargo xtask stars convert \
    --hipparcos "$HOME/.cache/octant-stars/hipparcos2/hip2.dat" \
    --gaia "$HOME/.cache/octant-stars/gaia/gaia-subset.csv" \
    --provenance "$HOME/.cache/octant-stars/manifest.json" \
    --out "$HOME/.cache/octant-stars/stars.octant"
cargo xtask stars inspect --in "$HOME/.cache/octant-stars/stars.octant" --id 32349 --json
cargo xtask stars check --in "$HOME/.cache/octant-stars/stars.octant"
```

Скрипт требует `--accept-license` для любого реального запуска, отказывается
писать в git-репозиторий, `data/`, `dist/`, `.crate`, `.git` и по симлинкам,
использует `.part`/временный файл + `rename`, проверяет SHA-256/размер и
пишет `SHA256SUMS`, `SHA256SUMS.stars`, `manifest.json` (совместим с
`--provenance`). TAP-запрос (`--gaia-query`) обязан содержать ровно один
`TOP N` (по умолчанию до 200 000, потолок 10 000 000), выполняется одним
HTTPS GET без пагинации; полная таблица `gaia_source` не поддерживается.
Hipparcos-2: `ReadMe` 10 375 Б, `hip2.dat.gz` 8 977 907 Б, `hip2.dat`
32 673 535 Б (117 955 строк × 276 Б), SHA-256 закреплены в скрипте
(`c45d6325…` для `hip2.dat`); канонический CDS FTP-путь в проверочной сессии
отдавал HTTP 404 — закреплён CfA-зеркало VizieR. Реальный локальный
Hipparcos-контейнер — 117 955 записей, банк 10 151 680 Б, файл 10 152 896 Б
(SHA-256 `5adec245…ddc59`); Hipparcos + Gaia (локальный пример с одной
валидной строкой Сириуса) — 117 956 записей, `skipped_incomplete = 2`, файл
10 155 264 Б (SHA-256 `ee804afd…00ed8`). Это не релизные артефакты.

## 9. Фаззинг и проверки целостности

```bash
./fuzz/run-fuzz-like.sh           # deterministic parser harness (200 mutations/seed)
./scripts/check-crate-contents.sh # no data in published crates
```

Корпус фаззинга генерируется из закоммиченных контейнеров v6 (пять файлов
VSOP87 и `elp82b.octant`) плюс синтетические аналитические, численные,
каталожные и PCK-контейнеры v6 (с таблицами чанков и корнями) и негативные
v5-семена; он никогда не использует данные только через загрузку. `python3
fuzz/scripts/make-corpus.py` пишет корпус с покрытием семи численных
кодировок (включая MDA/type 21), нулевых/чередующихся аналитических
плоскостей, опционального индекса `OCTIDX1`, общих таблиц, границ таблиц
чанков, синтетического сида ELP/MPP02 (`elpmpp02-synthetic.octant`;
реальные коэффициенты MPP02 доступны только через загрузку и никогда не
используются как сиды), каталога (`catalog-chiron.octant`) и синтетических
PCK-семян (`pck-orientation.octant`, `pck-orientation-multi.octant`;
`OCTAUX1`/`OCTPCK1`). `make-corpus.py` дополнительно генерирует
синтетическое звёздное семя `synthetic/star-catalog.octant` (`OCTAUX1`
`aux_kind = 4` + `OCTSTR1`), а `fuzz/fuzz_targets/common.rs` и
`fuzz_like/src/main.rs` обходят `StarCatalogBank` (`walk_star_catalog`);
словарь включает `OCTSTR1\0` и пробы звёздных флагов/полей. Цели cargo-fuzz
— `container`, `container_v6` и
`theories`; `container_v4` удалена; см.
[`../fuzz/README.md`](../fuzz/README.md). Запасной `fuzz_like` проверяет
валидные/негативные/префиксные/мутированные семена. CI загружает архивный
артефакт как `octant-data-v6`; `check-crate-contents.sh` продолжает падать, если в крейте
появляются путь данных или `.octant`/`.tar.zst`. Входы фаззинга и крошечные
синтетические контейнеры ниже порога параллельной валидации 2 МиБ, поэтому
они проверяют последовательный путь парсера без выделений памяти даже при
включённом `parallel`.

## 10. Лицензирование

Код: `MIT OR Apache-2.0`. Данные: VSOP87 и ELP2000-82B считаются
общественным достоянием по принятию риска, перераспространяются без
изменений с атрибуцией и **не** перелицензируются. Планетарные VSOP/TOP,
ELP/MPP02 (IMCCE/SYRTE, явной открытой лицензии нет), INPOP21a (IMCCE Legal
Notice), EPM2021/EPM2021H (IAA RAS Terms of Use), лунные PCK
`.bpc/.tf` EPM2021/INPOP21a m100 и NAIF DE421 (ИПА РАН / IMCCE / NASA/JPL),
ядра NAIF/JPL SPK и их
преобразованные контейнеры, а также Horizons SPK, каталог MPC/SBDB,
Hipparcos-2 (CDS I/311, статус лицензии неясен) и Gaia-подвыборки
(CC BY-NC 3.0 IGO, ESA/Gaia/DPAC) доступны
только через загрузку и не перераспространяются проектом; MPCORB требует
указания источника Minor Planet Center, SBDB/Horizons — NASA/JPL SSD Fair
Use. Прочитайте [`licenses.md`](licenses.md), [`pck.md`](pck.md),
[`stars.md`](stars.md) и `NOTICE` перед распространением чего-либо.
Изменение `NOTICE` требует пересборки `octant-data-v6.tar.zst` и
синхронизации его размера/SHA-256 в `dist/SHA256SUMS`.
