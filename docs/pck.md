# Лунная PCK-ориентация: `OCTAUX1`, `octant-pck` и `xtask pck`

Этот документ описывает чтение лунной либрационной PCK (ориентации Луны) в
Octant: формат служебного банка `OCTAUX1` + полезной нагрузки `OCTPCK1`,
проверенные свойства реальных файлов EPM2021 / INPOP21a / NAIF DE421,
конвертер `cargo xtask pck`, fetch-only скрипт загрузки, рантайм-крейт
`octant-pck` и ограничения. Формат контейнера в целом —
[`container.md`](container.md); архитектурный проект и обоснование —
[`design/pck-aux.md`](design/pck-aux.md). Второй поддерживаемый вид
`OCTAUX1` — звёздный каталог (`aux_kind = 4`, `OCTSTR1`) — описан в
[`stars.md`](stars.md).

Важно: **PCK-файлы `.bpc` не входят в git, `data/`, `.crate` или релизный
архив Octant**. Они доступны только через локальную загрузку вне
репозитория, а сконвертированные `.octant`-файлы остаются локальными
артефактами пользователя. Библиотека никогда не ходит в сеть.

## 1. Что реализовано

- **`octant-data`:** разбор и валидация `OCTAUX1` (`bank_kind = 4`) с
  `aux_kind = 3` (PCK orientation) и `aux_schema = 1`; payload `OCTPCK1`
  хранит три полинома Чебышёва углов Эйлера `(phi, theta, psi)` на
  равномерной сетке записей в TDB-секундах после J2000. (Тот же общий
  `OCTAUX1` поддерживает и звёздный каталог `aux_kind = 4`/`OCTSTR1`; см.
  [`stars.md`](stars.md).) Доступны
  `AuxKind`, `AuxBank`, `PckBank`, `PckSegment`, `PckSegments`,
  `Section::aux_bank()`, `Section::pck_bank()`, `Container::aux_bank()`,
  `Container::pck_bank()` и `TermView::Aux`.
- **`xtask pck`:** `inspect`, `convert` и `check` — DAF/PCK reader
  (little-/big-endian, `ND = 2, NI = 5`), поддержка PCK type 2 и type 20,
  проверка `.tf`, запись v6-контейнера с метаданными/провенансом и
  атомарная запись; `check` — специализированный верификатор как сырых
  `.bpc`, так и сконвертированных `.octant`.
- **`octant-pck`:** `#![no_std]`-совместимый (при выключенном `std`), без
  `unsafe` (`#![forbid(unsafe_code)]`), без аллокаций вычислитель
  ориентации: `Pck`, `LunarOrientation`, `Orientation`, `FrameInfo`,
  `Workspace`, `PckError` и `std`-загрузчик `File`.
- **Фасад `octant`:** фича `pck` (не входит в `default`) реэкспортирует
  `octant_pck` как `octant::pck`; она подразумевает `frames` и `time`.
- **Скрипт `scripts/fetch-lunar-pck.sh`:** fetch-only загрузка ограниченного
  allowlist источников в кэш вне репозитория с проверкой размера/SHA-256.

## 2. Проверенные реальные файлы

Все `.bpc` — DAF/PCK с `DAF/PCK `, `ND = 2`, `NI = 5`, little-endian, один
сегмент и один кадр; размеры и SHA-256 проверены локально разбором
скачанных файлов (не коммитятся).

| Источник | Файл | Размер, Б | SHA-256 | PCK type | `frame_class_id` | Покрытие JD TDB | Сетка | Степень |
|---|---|---:|---|---:|---:|---|---|---:|
| EPM2021 (ИПА РАН) | `moonlibr_epm2021.bpc` | 11 985 920 | `20c5408c6dba6dda56d320b3b70cfa3bdda7a9cbd01498a9672477b0d4efd56b` | 20 | 1 800 304 | 2 374 000.5 … 2 530 000.5 | 31 200 × 5 суток | 14 → 15 |
| EPM2021 | `moonlibr_epm2021.tf` | 2 290 | `11c1c3567bd546a44752ab89b1186b0dc2dcef37570ff84d866913d2655edb6a` | — | — | — | — | — |
| INPOP21a m100 (IMCCE) | `inpop21a_TDB_m100_p100_spice.bpc` (из архива) | 2 400 256 | `b672da760cb286306f997052e88c189cc0244df703cd500d3be5eb79b1eebd15` | 2 | 1 900 301 | 2 414 105.0 … 2 488 985.0 | 9 360 × 8 суток | 9 |
| INPOP21a m100 | `inpop21a_TDB_m100_p100_spice.tf` | 541 | `6d99a05b62d9a8d7290c92cfcf541ebd4e295f1494e8b455a91dedd44ffed354` | — | — | — | — | — |
| INPOP21a m100 | `inpop21a_TDB_m100_p100_spice.tar.gz` | 24 194 181 | `63502ef870a173e6573ad41a85d946d2d9e23a73fb66ca51bab1410aac9e7673` | — | — | — | — | — |
| NAIF DE421 | `moon_pa_de421_1900-2050.bpc` | 1 770 496 | `656f90616403d75a75f0cd6c8830fc5b44f8cb4facb5ccb8915e752b397520cf` | 2 | 31 006 | summary: 2 415 020.5 … 2 470 172.5 (midpoint); каноническая сетка: 2 415 016.5 … 2 470 176.5 | 6 895 × 8 суток | 9 |

Пояснения:

- **EPM2021** (`type 20`) хранит коэффициенты Чебышёва **скоростей углов**
  и значение угла в середине записи; конвертер интегрирует полином и получает
  степень `D + 1` (14 → 15). Трейлер: `ASCALE=1, TSCALE=86400, INITJD=2374000,
  INITFR=0.5, INTLEN=5 суток, RSIZE=48, N=31200`. Покрытие ET:
  −6 699 844 800 … +6 778 555 200 с.
- **INPOP21a m100** (`type 2`) уже хранит коэффициенты углов; конвертация
  переносит их без изменения степени (9). Покрытие ET:
  −3 234 816 000 … +3 234 816 000 с.
- **NAIF DE421** (`type 2`) — эталонный файл для проверки конвенции. Его
  summary покрывает первые/последние **середины** записей
  (`INIT + INTLEN/2 … INIT + (N−0.5)·INTLEN`), а не полную сетку
  `[INIT, INIT + N·INTLEN]`; конвертер принимает обе конвенции summary и
  всегда пишет в схему 1 полную сетку записей.
- **EPM2021H** (`epm2021h.bpc`, 852 485 120 Б) и **INPOP21a m1000**
  (`inpop21a_TDB_m1000_p1000_spice.bpc`, 24 000 512 Б) в этой работе не
  скачивались и не проверялись; скрипт загрузки их не качает. Ожидается
  type 20 для EPM2021H, но конвертер не угадывает: иной тип даёт
  `PckConvertError::UnsupportedPckType`.
- **`.tf`** проверяется конвертером как текст KPL: поддерживаются
  `FRAME_<id>_NAME/CENTER/CLASS/CLASS_ID`, `TKFRAME_<id>_SPEC/RELATIVE/MATRIX`;
  цепочка алиасов должна состоять из `SPEC='MATRIX'` с единичной матрицей и
  разрешаться в class id PCK или базовый кадр 1. Для EPM2021 `1800300` —
  алиас `MOON_PA_EPM2021` (единичная матрица) к кадру `1800304`
  (`FRAME_MOON_PA_EPM2021`); для INPOP21a `1900301` — `MOON_PA_INPOP`.
  Имена/алиасы хранятся только в метаданных, не в бинарном банке.

Локальные сконвертированные файлы (например, в `/tmp/opencode/pck`) — не
релизные артефакты и не должны коммититься; их размеры/SHA-256 зависят от
метаданных/провенанса и не являются стабильным контрактом.

## 3. Конвенция углов и матрица

PCK задаёт **пассивную** ориентацию: матрица `R` переводит вектор **из
базового инерциального кадра в body-fixed кадр PCK**:

```text
R = Rz(psi) · Rx(theta) · Rz(phi)
phi   = RA + π/2
theta = π/2 − DEC
psi   = W
v_body = R · v_base
```

- Все углы — радианы, **без приведения** к `[0, 2π)`; `psi` может быть
  большим (в EPM2021 в J2000 `psi ≈ 2564.2582728` рад).
- Базовый кадр — только `base_frame_id = 1` (NAIF J2000 / mean equator &
  equinox J2000). Другие базовые кадры (включая `17` ECLIPJ2000) отклоняются
  конвертером и рантаймом: `PckConvertError::UnsupportedBaseFrame` /
  `PckError::UnsupportedBaseFrame`. Структурный парсер `octant-data`
  принимает любой ненулевой `base_frame_id` в дескрипторе, но рантайм
  работает только с `1`.
- В терминах `octant-frames`:

  ```rust
  let rot = octant_frames::Rot3::rz(phi, dphi_per_day)
      .then(octant_frames::Rot3::rx(theta, dtheta_per_day))
      .then(octant_frames::Rot3::rz(psi, dpsi_per_day));
  // matrix == Rz(psi) · Rx(theta) · Rz(phi)
  ```

- `Pck::rotation` возвращает `R: EquatorJ2000 → body-fixed`;
  `Pck::rotation_from_icrs` возвращает `R_icrs = R · B`, где
  `B = octant_frames::icrs_to_equator_j2000().matrix()` — frame bias
  ICRS↔J2000 порядка ~20 mas. Угол между `rotation` и `rotation_from_icrs`
  составляет ~20 mas.
- Эпохи и производные углов заданы в **TDB**; `Orientation.angle_rates_per_day`
  — радианы в сутки TDB. `Rot3` документирует скорость как производную по
  суткам TT; отличие `d(TDB)/d(TT) − 1` порядка `3e-10` (на поверхности Луны
  это меньше `1e-3` мм/с), поэтому скорости не пересчитываются. Для радиан в
  секунду делите на `86_400.0`.

## 4. Формат `OCTAUX1` + `OCTPCK1`

### 4.1. Оболочка `OCTAUX1`

Служебная секция: `term_schema = 9`, `bank_kind = 4`, все служебные поля
секции нулевые, `section.bank_mode == aux_kind`, `series_id` равен
каноническому `service_id(aux_kind)`. Реестр ID:

| `aux_kind` | `AuxKind` | `service_id` (`series_id`) | Статус схемы в этой ветке |
|---:|---|---:|---|
| 1 | EOP | 2 | известен, но `UnsupportedAuxSchema` |
| 2 | LeapSeconds | 3 | известен, но `UnsupportedAuxSchema` |
| 3 | PckOrientation | 4 | **поддерживается `aux_schema = 1`** |
| 4 | StarCatalog | 5 | **поддерживается `aux_schema = 1`** (`OCTSTR1`; см. [`stars.md`](stars.md)) |

Неизвестный `aux_kind` даёт `DataError::UnsupportedAuxKind { found }`.
Заголовок `OCTAUX1` — 128 байт, little-endian: magic `OCTAUX1\0` (0..8),
`bank_version = 1` (8), `header_len = 128` (10), `bank_kind = 4` (12),
`aux_kind` (14), `aux_schema` (16), `flags = 0` (18), `row_count` (20, `u32`),
`bank_len` (24, `u64`), `data_off`/`data_len` (32/40), `aux_index_off/len`
(48/56), `ext_off/ext_len` (64/72), `required_features` (80), `reserved`
(88..128, нули). Для PCK `aux_index` должен отсутствовать (`0/0`);
необязательный TLV `OCTEXT1` допустим и проверяется общим парсером;
неизвестный критический тег — `UnsupportedExtensionTag`.

`row_count == section.term_count`; `bank_len == section.term_len ==
bank.len()` и кратен 64; области не пересекаются, выровнены (данные — по 8,
писатель выравнивает по 64) и разделены только нулевыми байтами;
`required_features & !SUPPORTED_BANK_FEATURES_V6 == 0`, иначе
`UnsupportedFeature`; ненулевые неизвестные `flags` — `BadBankFlags`;
`data_len` должно быть точно `records_off + records_len`. Секция
`validity_start/end` (JD TDB) должны совпадать с покрытием payload в
пределах `1e-8` суток.

Лимиты: `MAX_PCK_SEGMENTS = 65 536`, `MAX_RECORDS_PER_BANK = 10 000 000`,
`MAX_PCK_DEGREE = 32`, `MAX_ABS_EPOCH_ET = 1e14` с (~3 млн лет).

### 4.2. Payload `OCTPCK1`

Заголовок 128 байт: magic `OCTPCK1\0`, `payload_version = 1` (8),
`header_len = 128` (10), `flags = 0` (12, `u32`), `representation = 1`
(16, Chebyshev Euler), `angle_convention = 1` (18, SPICE 3-1-3),
`time_scale = 1` (20, TDB), `angle_unit = 1` (22, радианы),
`segment_count` (24), `total_records` (28), `coverage_start_et` (32),
`coverage_end_et` (40), `descriptors_off/len` (48/56), `records_off/len`
(64/72), `reserved` 80..128 (нули).

Дескриптор сегмента — 64 байта: `body_id i32` (0, `!= 0`),
`frame_class_id i32` (4, `!= 0`), `base_frame_id i32` (8, `!= 0`),
`base_frame_scheme = 1` (12, NAIF), `flags = 0` (13), `reserved u16` (14),
`start_et f64` (16), `end_et f64` (24), `interval_et f64` (32, `> 0`),
`records_off u64` (40), `record_count u32` (48, `> 0`), `degree u16` (52,
`<= 32`), `reserved u16` (54), `reserved u64` (56). Сегменты упорядочены по
`(frame_class_id, start_et)`: для одного кадра `body_id`, `base_frame_id`,
`base_frame_scheme` совпадают, а `prev.end_et <= next.start_et` (стык
разрешён, перекрытие запрещено; зазор допустим и даёт `OutOfRange` при
запросе). Записи выровнены по 64 байтам, идут в порядке дескрипторов, все
промежутки нулевые; последняя запись заканчивается ровно на `data_len`.

Запись — `3·(degree + 1)` значений `f64`:
`[phi[0..=D], theta[0..=D], psi[0..=D]]`. Для `u ∈ [-1, 1]`:

```text
mid_i = start_et + (i + 0.5) · interval_et
u     = (ET − mid_i) / (interval_et / 2)
angle_k(u) = Σ_{j=0}^{D} c_{k,j} T_j(u)       [рад]
d(angle_k)/dET = (2 / interval_et) Σ_{j=1}^{D} c_{k,j} T_j'(u)  [рад/с]
```

`i = floor((ET − start_et) / interval_et)`, ограниченный
`[0, record_count − 1]`; при `ET == end_et` берётся последняя запись, на
стыке сегментов — правый сегмент. Значения и производные вычисляются
одновременным Clenshaw.

Все `f64` проверяются на конечность при разборе и вычислении: конечные, но
недопустимые значения дают `CorruptAuxBank`, `NaN`/`±Inf` — 
`NonFiniteAuxValue { aux_kind, row, field }` (коды `field`: 0 — начало
покрытия, 1 — конец покрытия, 2 — `start_et`, 3 — `end_et`, 4 — `interval_et`,
5/6/7 — коэффициенты `phi`/`theta`/`psi`). `PckBank::parse` проверяет
заголовок, дескрипторы, порядок, покрытие, сумму записей, `end_et` с
ULP-допуском и все коэффициенты; ошибки структуры — `CorruptAuxBank`.

### 4.3. Проверка в `octant-data`

`Container::parse` валидирует каждый `OCTAUX1` нетерпеливо (как `OCTCAT1`) и
возвращает типизированную `DataError`; `OCTCAT1` не затронут. Новые варианты:
`UnsupportedAuxKind`, `UnsupportedAuxSchema`, `CorruptAuxBank`,
`NonFiniteAuxValue`. Помимо PCK (`aux_kind = 3`) `Container::parse`
валидирует звёздный каталог (`aux_kind = 4`, `OCTSTR1`; см.
[`stars.md`](stars.md)); `AuxBank::pck_orientation` применим только к
`aux_kind = 3`. Низкоуровневые `AuxBank::from_section`,
`AuxBank::pck_orientation`, `AuxBank::star_catalog` и `PckBank::parse` /
`StarCatalogBank::parse` доступны для zero-copy инспекции. Ошибка
структурного уровня приоритетнее `ChecksumMismatch` — как у всех банков v6.

## 5. `cargo xtask pck`

CLI:

```text
cargo xtask pck --help

cargo xtask pck inspect <file.bpc> [--in FILE] [--raw FILE]
    [--tf FILE] [--body ID] [--json]
cargo xtask pck convert --in FILE.bpc [--raw FILE.bpc] --out FILE.octant
    [--body ID] [--tf FILE] [--source-manifest FILE]
cargo xtask pck check --in FILE [--raw FILE] [--inspect]
```

- **`inspect`** печатает DAF-заголовок (endian, `ND/NI`, `fward/bward/free`,
  `LOCIFN/LOCFMT`), санитизированные комментарии (данные, не инструкции),
  summary, имя сегмента, тип, трейлер, степень/число записей, покрытие,
  примеры углов/скоростей/матрицы и, при `--tf`, проверенные имена/алиасы.
  `--json` выдаёт ту же сводку в JSON.
- **`convert`** читает DAF/PCK little-/big-endian (`ND = 2, NI = 5`),
  принимает PCK type 2 (коэффициенты углов) и type 20 (интегрирование
  скоростей; входная степень ≤ 31, выходная ≤ 32), проверяет равномерность
  сетки, конечность, границы и согласованность summary/трейлера; принимает
  полное и midpoint-покрытие summary. `--tf` проверяет KPL и цепочки
  алиасов; без `--tf` обязателен `--body` (иначе `BodyRequired`), с `--tf`
  центр кадра берётся из `.tf`, а переданный `--body` сверяется с ним.
  `--source-manifest` (строгий JSON ≤ 1 МиБ) переносится в метаданные как
  провенанс и проверяет заявленные размеры/SHA-256 входов. Конвертер
  отклоняет `base_frame_id != 1`, перекрытия сегментов одного кадра,
  type 3/неизвестные типы, неоднородную сетку, нефинитные значения и
  несовпадение эпох. Запись — атомарная: временный файл в каталоге
  назначения, `fsync`, повторный `Container::parse(..., Verify::Payload)`,
  `rename`; при ошибке временный файл удаляется. Временные/выходные файлы
  нельзя писать внутрь репозитория как данные — используйте кэш вне git.
- **`check`** автоматически определяет вход: `DAF/PCK ` — проверяет сырой
  `.bpc` (структура/тип/степень/покрытие), `OCTANT\0\0` — проверяет
  v6-контейнер и `OCTAUX1`/`OCTPCK1` (заголовки, раскладку, покрытие,
  конечность, порядок, section validity, chunked SHA-256). Это
  специализированный PCK-верификатор, а не общий `xtask check`.

Метаданные конвертера (JSON в контейнере) включают `format`/`generator`,
`format_version`, `term_schema`, `bank_kind = 4`, `aux_kind = 3`,
`aux_schema = 1`, `representation`, `angle_convention`, `time_scale`,
`angle_unit`, `source`, `source_url`, `source_file`, `source_bytes`,
`upstream_sha256`, `tf_file`/`tf_bytes`/`tf_sha256`, `license`,
`fetched_at`, `solution`, `tls_mode`, `body_id`/`bodies`, `frames`
(имена/алиасы), `coverage`, `pck_type`/`pck_types`, `segments` и
`provenance`. Числа от метаданных не зависят.

## 6. Загрузка данных: `scripts/fetch-lunar-pck.sh`

Скрипт скачивает только файлы из жёсткого HTTPS allowlist в кэш **вне
репозитория** и никогда не пишет в `data/`, `.crate` или архив:

```bash
scripts/fetch-lunar-pck.sh --dest "$HOME/.cache/octant-pck" \
    --source all --accept-license
scripts/fetch-lunar-pck.sh --dest "$HOME/.cache/octant-pck" \
    --source epm --accept-license --force
scripts/fetch-lunar-pck.sh --dry-run --source inpop
```

- `--dest DIR` по умолчанию `$OCTANT_PCK_CACHE`, иначе
  `~/.cache/octant-pck` (или `/tmp/octant-pck`, если `HOME` не задан).
  Скрипт отказывается писать внутрь git-репозитория и в `.git`.
- `--source` принимает `epm|epm2021`, `inpop|inpop21a|inpop21a-m100`,
  `naif|naif-de421`, `all`; можно повторять. По умолчанию — `all`.
- `--accept-license` обязателен для реальной загрузки (иначе код 2);
  `--dry-run` показывает план/URL/условия без сети, `--force` перекачивает
  даже совпавший кэш, `--help` печатает справку.
- Allowlist и закреплённые значения:
  - `epm2021`: `moonlibr_epm2021.bpc` (11 985 920 Б) и `.tf` (2 290 Б) с
    `https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE/`;
  - `inpop21a`: архив `inpop21a_TDB_m100_p100_spice.tar.gz` (24 194 181 Б)
    с `https://ftp.imcce.fr/pub/ephem/planets/inpop21a/`; из архива
    извлекаются только `inpop21a_TDB_m100_p100_spice.bpc` (2 400 256 Б) и
    `.tf` (541 Б); архив остаётся для проверки;
  - `naif-de421`: `moon_pa_de421_1900-2050.bpc` (1 770 496 Б) с
    `https://naif.jpl.nasa.gov/pub/naif/generic_kernels/pck/`.
- Скачивание идёт через `curl --fail --location`, с таймаутом
  (`OCTANT_FETCH_MAX_TIME`, по умолчанию 3600 с), попытками
  (`OCTANT_LUNAR_PCK_ATTEMPTS`, по умолчанию 3) и backoff
  (`OCTANT_LUNAR_PCK_BACKOFF`, по умолчанию 2 с). Промежуточный файл —
  `<file>.part` с возобновлением `-C -` и атомарным `mv`; размер и
  закреплённый SHA-256 проверяются до замены. Для INPOP проверяются
  размеры/SHA-256 обоих извлечённых членов и безопасные пути tar.
- TLS: для `ftp.imcce.fr` и `naif.jpl.nasa.gov` — только проверенный TLS
  (`--proto '=https' --proto-redir '=https'`). Для `ftp.iaaras.ru` сначала
  используется проверенный TLS; при TLS-ошибке (коды 51/56/58/59/60 и др.)
  или при `OCTANT_FETCH_INSECURE_TLS=1` выполняется повтор с `curl -k` и
  предупреждением в stderr; размер и SHA-256 всё равно проверяются. Режим
  записывается в `manifest.json` как `tls_mode: "verified" |
  "insecure-fallback"`.
- В кэше появляются `SHA256SUMS`, `SHA256SUMS.pck` и `manifest.json`
  (`schema = 1`), совместимый с `--source-manifest` для `xtask pck convert`.
  В манифесте есть `sources` по источникам, `files` (файл/URL/размер/SHA/
  `tls_mode`/`license`), `upstream_sha256`, `license`, `fetched_at` и поля
  одиночного источника (`source_url`, `sha256`, `bytes`, `pck_type`,
  `class_id`, `body_id`, `coverage`, `tf_sha256`). `SOURCE_DATE_EPOCH`
  фиксирует `fetched_at` для воспроизводимости.
- **EPM2021H и INPOP21a m1000 этим скриптом не загружаются**; их `.bpc` не
  проверены. Скрипт не заменяет `scripts/fetch-numerical-sources.sh`
  (тот качает SPK `.bsp`).

### 6.1. Пример полного локального цикла

```bash
scripts/fetch-lunar-pck.sh --dest "$HOME/.cache/octant-pck" \
    --source epm --accept-license
cargo xtask pck inspect \
    "$HOME/.cache/octant-pck/moonlibr_epm2021.bpc" \
    --tf "$HOME/.cache/octant-pck/moonlibr_epm2021.tf" --body 301
cargo xtask pck convert \
    --in "$HOME/.cache/octant-pck/moonlibr_epm2021.bpc" \
    --tf "$HOME/.cache/octant-pck/moonlibr_epm2021.tf" \
    --source-manifest "$HOME/.cache/octant-pck/manifest.json" \
    --body 301 \
    --out "$HOME/.cache/octant-pck/lunar.octant"
cargo xtask pck check --in "$HOME/.cache/octant-pck/lunar.octant" --inspect

export OCTANT_DATA_DIR="$HOME/.cache/octant-pck"
export OCTANT_PCK_FILE="$HOME/.cache/octant-pck/lunar.octant"
# или: export OCTANT_LUNAR_PCK_FILE=...
```

Для INPOP21a m100 используется `--in .../inpop21a_TDB_m100_p100_spice.bpc`
и `--tf .../inpop21a_TDB_m100_p100_spice.tf`; для NAIF DE421 `.tf` в allowlist
нет — передайте `--body 301` (или проверьте конвертацию без `.tf`).

## 7. Рантайм `octant-pck`

Крейт `crates/octant-pck`:

- `#![cfg_attr(not(feature = "std"), no_std)]`, `#![forbid(unsafe_code)]`,
  `#![deny(missing_docs)]`, без `alloc` в `no_std`-ядре и без `libm`.
- Фичи: `default = ["std", "mmap"]`; `std` включает `octant-data/std`;
  `mmap` — `std` + `octant-data/mmap`; `copy-fallback` — `std` +
  `octant-data/copy-fallback`. `File` и `Pck::from_file` доступны только
  при `std` и хотя бы одной из `mmap`/`copy-fallback`.
- `File` (только `std`): имя по умолчанию `lunar.octant`; `ENV =
  "OCTANT_PCK_FILE"`, алиас `OCTANT_LUNAR_PCK_FILE`; `open*`,
  `open_path*`, `open_copy*` (под `copy-fallback`), `open_from_env*`;
  `bytes()`, `root()`, `verify_mode()`, `payload_verified()`,
  `verify_payload()`, `pck()`. По умолчанию используется
  `Verify::Payload`; результат проверки payload кэшируется в `OnceLock` на
  handle. Явный путь разрешён только внутри канонического `OCTANT_DATA_DIR`;
  `lunar.octant` входит в `ALLOWED_FILE_NAMES`. `DataRoot::new_numeric`
  даёт лимит 16 ГиБ (переопределяется `OCTANT_MAX_FILE_SIZE`).
- `Pck<'a>`: `from_bytes`, `from_bytes_with_verify`, `from_store`,
  `from_store_with_verify`, `from_file` (при `std`+загрузчике), `bytes`,
  `container`, `aux_bank`, `pck`, `pck_bank`, `verify_payload`, `frames`,
  `frame`, `coverage`, `orientation`, `orientation_et`, `rotation`,
  `rotation_from_icrs`, `orientation_batch`.
- `LunarOrientation<'a>`: `from_bytes*`, `frame`, `orientation`, `rotation`,
  `rotation_from_icrs`; выбирает единственный кадр `body_id = 301` (иначе
  `MissingFrame`/`AmbiguousBodyFrame`).
- `Orientation`: `body_id`, `frame_class_id`, `base_frame_id`, `et`, `angles`,
  `angle_rates_per_day`, `rotation: octant_frames::Rot3`.
- `FrameInfo`: `body_id`, `frame_class_id`, `base_frame_id`,
  `coverage_jd_tdb`, `segments`, `records`.
- `Workspace`: `Copy + Default`, кэш последней группы/сегмента/записи;
  необязателен и не меняет результаты. `orientation_batch` требует равных
  длин `epochs`/`out` (`LengthMismatch`), не выделяет память и возвращает
  первую ошибку.
- `PckError` (`#[non_exhaustive]`): `Container(DataError)`, `MissingPck`,
  `MultiplePck`, `MissingFrame { body_id, frame_class_id }`, `MissingBody`,
  `AmbiguousBodyFrame { body_id, count }`, `UnsupportedBaseFrame { found }`,
  `UnsupportedFrameScheme { found }`, `OutOfRange { body_id,
  frame_class_id, coverage_start_jd, coverage_end_jd, jd }`, `NonFiniteTime`,
  `NonFiniteEvaluation`, `LengthMismatch { expected, found }`, `InvalidMatrix`.

### 7.1. Поведение поиска и вычисления

Запрос ищет группу `(body_id, frame_class_id)` бинарным поиском по
`frame_class_id`, затем сегмент с последним `start_et <= ET` и проверяет
`ET <= end_et`. Вне покрытия или в зазоре — `PckError::OutOfRange` с
покрытием кадра и запрошенной JD; экстраполяции нет. Стык
`prev.end_et == next.start_et` выбирает правый сегмент. На `ET == end_et`
используется последняя запись. `u` ограничивается `[-1, 1]` в пределах
допуска округления; результат проверяется на конечность и
ортонормальность матрицы (`det ≈ +1`), иначе `NonFiniteEvaluation`/
`InvalidMatrix`. `Epoch<Tdb>::J2000` даёт `et = 0`; для `orientation_et`
эпоха передаётся как TDB-секунды после J2000.

### 7.2. Пример (реальный `.octant`)

```rust
use octant_pck::{LunarOrientation, Pck, PckError, Workspace};
use octant_time::{Epoch, Tdb};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Cargo: octant-pck = { path = "crates/octant-pck" }
    // или octant = { path = "crates/octant", features = ["pck"] }
    // Например, сконвертированный локально /tmp/opencode/pck/epm.octant.
    let bytes = std::fs::read("/path/to/lunar.octant")?;

    let lunar = LunarOrientation::from_bytes(&bytes)?;
    let frame = lunar.frame();
    println!(
        "class={} base={} segments={} records={} JD {:.6}..{:.6}",
        frame.frame_class_id,
        frame.base_frame_id,
        frame.segments,
        frame.records,
        frame.coverage_jd_tdb.0,
        frame.coverage_jd_tdb.1
    );

    let epoch = Epoch::<Tdb>::J2000;
    let orientation = lunar.orientation(epoch)?;
    println!(
        "ET={} phi={:.9} theta={:.9} psi={:.9} rad",
        orientation.et,
        orientation.angles[0],
        orientation.angles[1],
        orientation.angles[2]
    );
    println!("dphi/day={:.12e}", orientation.angle_rates_per_day[0]);
    println!("R[0]={:?}", orientation.rotation.matrix.rows()[0]);

    let icrs = lunar.rotation_from_icrs(epoch)?;
    println!("ICRS R[0]={:?}", icrs.matrix.rows()[0]);

    // Низкоуровневый доступ и явный frame_class_id:
    let pck = Pck::from_bytes(&bytes)?;
    let frames: Vec<_> = pck.frames().collect();
    println!("frames={}", frames.len());
    let coverage = pck.coverage(301, frame.frame_class_id);
    println!("coverage={coverage:?}");

    let mut workspace = Workspace::default();
    let epochs = [epoch, Epoch::<Tdb>::from_j2000_seconds(86_400.0)?];
    let mut out = [orientation; 2];
    pck.orientation_batch(301, frame.frame_class_id, &epochs, &mut workspace, &mut out)?;
    println!("batch ET: {:?}", out.map(|item| item.et));

    let beyond = pck.orientation_et(301, frame.frame_class_id, 1.0e15);
    assert!(matches!(beyond, Err(PckError::OutOfRange { .. })));
    Ok(())
}
```

### 7.3. Пример (синтетический контейнер)

Синтетические тестовые контейнеры строятся в
`crates/octant-pck/tests/support` и `crates/octant-data/tests/aux.rs`; в
обычном коде можно передать любые байты проверенного v6-контейнера в
`Pck::from_bytes`. Функция ниже работает и с синтетическим, и с реальным
буфером:

```rust
use octant_pck::{LunarOrientation, Orientation, PckError};
use octant_time::{Epoch, Tdb};

fn lunar_orientation_at_j2000(
    bytes: &[u8],
) -> Result<Option<Orientation>, PckError> {
    match LunarOrientation::from_bytes(bytes) {
        Ok(lunar) => lunar.orientation(Epoch::<Tdb>::J2000).map(Some),
        Err(PckError::MissingFrame { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}
```

Для синтетического банка с `body_id = 301`, `frame_class_id = 1800304`,
`base_frame_id = 1` и `degree = 0` (постоянные углы) эта функция вернёт
`Orientation` с заданными углами и нулевыми скоростями; для пустого среза —
`PckError::Container(_)` (типизированная ошибка контейнера, без паники).

### 7.4. Пример через `File` и фичу фасада `pck`

```rust
use octant::pck::{File, LunarOrientation};
use octant::time::{Epoch, Tdb};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Cargo: octant = { path = "crates/octant", features = ["pck"] }
    // OCTANT_DATA_DIR=/tmp/opencode/pck
    // OCTANT_PCK_FILE=/tmp/opencode/pck/epm.octant
    let file = File::open_from_env()?;
    let lunar = LunarOrientation::from_bytes(file.bytes())?;
    let orientation = lunar.orientation(Epoch::<Tdb>::J2000)?;
    println!("et={} angles={:?}", orientation.et, orientation.angles);
    Ok(())
}
```

(если используется фасадный путь, `File::open_from_env` открывает
`OCTANT_PCK_FILE`, затем `OCTANT_LUNAR_PCK_FILE`, затем
`OCTANT_DATA_DIR/lunar.octant`; повторная проверка payload кэшируется на
`File`).

## 8. Ограничения

- Только `base_frame_id = 1` (J2000); другие базовые кадры не
  поддерживаются (`UnsupportedBaseFrame`).
- `octant-pck` работает только с `aux_kind = 3`, `aux_schema = 1`; звёздный
  каталог (`aux_kind = 4`, `OCTSTR1`) обрабатывается `octant-data`/
  `octant-stars`, а EOP/leap и любые другие схемы возвращают
  `UnsupportedAuxSchema`; неизвестный `aux_kind` — `UnsupportedAuxKind`.
- PCK type 3 и иные типы не поддерживаются (`UnsupportedPckType`); type 20
  интегрируется в углы, поэтому входная степень ограничена 31 (выходная ≤
  32).
- Нет экстраполяции: вне покрытия и в зазорах — `OutOfRange`.
- Сегменты одного `frame_class_id` не должны перекрываться; конвертер
  отклоняет перекрытия (`OverlappingPckSegments`), схема допускает зазоры
  и несколько кадров/тел (рантайм выбирает по `(body_id, frame_class_id)`).
- `.bpc` не читается в рантайме и не входит в библиотеку: нужна локальная
  конвертация в `.octant`.
- EPM2021H и INPOP21a m1000 PCK не проверены и не загружаются скриптом;
  EPM2021H `.bpc` в этой работе не конвертировался.
- `OCTAUX1` с неизвестными `required_features` или критическими TLV-тегами
  отклоняется типизированно; `aux_index` в schema 1 запрещён.

## 9. Тесты и проверка

Синтетические/контрактные тесты (без данных):

```bash
cargo test -p octant-data --all-features
cargo test -p octant-pck --all-features
cargo test --manifest-path xtask/Cargo.toml pck
cargo check -p octant-pck --no-default-features
cargo check -p octant-pck --features copy-fallback
cargo test -p octant --no-default-features --features pck
```

Опциональные тесты с реальными файлами (без переменных печатают `skip` и
не ходят в сеть):

| Переменная | Где | Что читает |
|---|---|---|
| `OCTANT_EPM_BPC` | `xtask` тесты `pck` | сырой `moonlibr_epm2021.bpc` |
| `OCTANT_INPOP_BPC` | `xtask` тесты `pck` | сырой `inpop21a_TDB_m100_p100_spice.bpc` |
| `OCTANT_NAIF_BPC` | `xtask` тесты `pck` | сырой `moon_pa_de421_1900-2050.bpc` |
| `OCTANT_LUNAR_PCK` | `octant-pck/tests/reference.rs` | сконвертированный `.octant` (например, `epm.octant`) |

Эталонные значения J2000 (EPM2021/INPOP21a/DE421, см. `design/pck-aux.md`
§1.5) проверяются в тестах с точностью до долей угловой секунды; EPM и
INPOP матрицы расходятся не более чем на `4.8e-8`, углы `phi/theta` —
около `0.001″`, `psi mod 2π` — около `0.011″`; DE421 отличается от них
менее чем на ~`0.3″` из-за различия решений. Для `rotation_from_icrs` тест
проверяет отличие от `rotation` на ~20 mas (frame bias).

## 10. Лицензии

- Код `octant-pck`, `xtask pck`, `scripts/fetch-lunar-pck.sh` и изменения
  `octant-data` распространяются под `MIT OR Apache-2.0`.
- Данные **EPM2021** (ИПА РАН, <https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE/>):
  IAA RAS Terms of Use — научное использование с атрибуцией и признанием
  проекта EPM; не распространять ядра в составе Octant.
- Данные **INPOP21a** (IMCCE / Observatoire de Paris,
  <https://ftp.imcce.fr/pub/ephem/planets/inpop21a/>): IMCCE Legal Notice —
  воспроизведение и коммерческое/профессиональное использование требуют
  предварительного разрешения.
- **NAIF DE421** (<https://naif.jpl.nasa.gov/pub/naif/generic_kernels/pck/>):
  NASA/JPL public data; используется локально как эталон типа 2 и не входит
  в релизные архивы/крейты.
- Ни `.bpc`/`.tf`, ни сконвертированные `.octant` не коммитятся, не
  вендорятся, не попадают в `.crate`/архив и не распространяются Octant;
  см. [`licenses.md`](licenses.md) и `NOTICE`.
- `octant-pck` не содержит собственных ERFA-производных файлов или таблиц и
  не требует `LICENSE-ERFA` в `.crate`; frame bias берётся из
  `octant-frames::icrs_to_equator_j2000()`, а зависимость `octant-frames`
  несёт `LICENSE-ERFA` и атрибуцию ERFA v2.0.1 (BSD-3-Clause).
