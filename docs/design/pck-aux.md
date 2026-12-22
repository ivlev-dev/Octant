# `OCTAUX1` и PCK-ориентации Луны: формат, конвертер и рантайм

Статус: **архитектурный проект и проверенные факты; реализация выполнена** в
`octant-data` (`OCTAUX1`/`OCTPCK1`), `octant-pck`, `xtask pck` и
`scripts/fetch-lunar-pck.sh` (см. [`../pck.md`](../pck.md)). Документ
фиксирует проверенные факты о реальных файлах EPM2021/INPOP21a/NAIF DE421,
раскладку `OCTAUX1` + PCK `aux_schema = 1`, API `octant-data`/`octant-pck`,
конвертер `xtask pck`, скрипт загрузки, тесты и этапность; при расхождении
деталей реализации с текстом ниже приоритет у [`../pck.md`](../pck.md) и
`docs/container.md`.

Область: только `OCTAUX1` и PCK-ориентация (`aux_kind = 3`,
`aux_schema = 1`). EOP/leap/звёздный каталог остаются зарезервированными ID;
их схемы этим документом не фиксируются.

Обозначения:

- **проверено** — подтверждено скачиванием/разбором реального файла или
  запуском кода в этой сессии (файлы лежали только в `/tmp/opencode/pck`, в
  репозиторий не добавлялись);
- **не проверено** — взято из существующей документации/размера файла без
  скачивания;
- все смещения — байты от начала соответствующего объекта, все многобайтовые
  числа — little-endian; `f64` — IEEE-754 binary64;
- «JD» без уточнения — юлианская дата; «ET» — TDB-секунды после J2000.0
  (JD 2451545.0 = 2000-01-01 12:00 TDB).

---

## 0. Итоговые решения

| Вопрос | Решение | Причина |
|---|---|---|
| Оболочка `OCTAUX1` | 128-байтовый заголовок ровно по `docs/design/v6-small-bodies.md` §1.4; `bank_kind = 4`, `bank_version = 1`; `data_off/data_len`, опциональный `aux_index_*`, `ext_off/ext_len`, `required_features` | Уже зарезервировано v6; новые aux-виды не требуют v7 |
| `aux_kind` / `service_id` | Единый реестр: EOP `(aux_kind=1, service_id=2)`, leap `(2,3)`, PCK orientation `(3,4)`, star catalog `(4,5)`; каталог `(bank_kind=3, service_id=1)`; `section.bank_mode == aux_kind` | Устраняет путаницу между `aux_kind` и `service_id`; согласовано с `docs/container.md`, `apparent-observer.md`, `astronomy.md` |
| Поля кадра в секции | В служебной секции `OCTAUX1` все служебные поля секции остаются нулевыми (`body_id`, `frame_scheme`, `frame_id`, `time_scale`, … = 0). `body_id`, `frame_class_id`, `base_frame_id` живут в PCK-заголовке | Сохраняет инвариант v6 §1.2 и существующий валидатор; исправляет противоречивую фразу §1.4 |
| Представление PCK (`aux_schema=1`) | Одно каноническое представление: **Chebyshev-полиномы трёх углов Эйлера** (`phi=RA+π/2`, `theta=π/2−DEC`, `psi=W`) в радианах, равномерная сетка записей внутри сегмента. Константа — это `degree=0`. Кватернионы/произвольные матрицы — не в schema 1 | Объединяет реально встречающиеся PCK type 2 и type 20; один вычислитель, простая валидация, без потери точности |
| Реальные типы | **EPM2021 `moonlibr_epm2021.bpc` — PCK type 20**; **INPOP21a `*_spice.bpc` — PCK type 2**; эталонный NAIF DE421 — type 2. Конвертер обязан поддерживать оба типа 2 и 20; type 3 и прочие отклоняются типизированно | Факт, проверенный по реальным файлам; type 20 — не type 2 |
| Конвенция углов | `R = Rz(psi) · Rx(theta) · Rz(phi)`, где `phi = RA + π/2`, `theta = π/2 − DEC`, `psi = W`; `R` переводит вектор из базового инерциального кадра в body-fixed кадр PCK; в `octant-frames` это `Rot3::rz(phi).then(Rot3::rx(theta)).then(Rot3::rz(psi))` | Подтверждено совпадением EPM type 20, INPOP type 2 и NAIF DE421 type 2 в J2000 до ~0,3″ (разные решения) и согласием матриц EPM/INPOP до `4.8e-8` |
| Базовый кадр MVP | Поддерживается `base_frame_id = 1` (J2000 / mean equator & equinox J2000); `frame_class_id` — произвольный `i32` (PA/ME/любой body-fixed PCK-кадр Луны), `body_id` хранится в дескрипторе (для Луны 301). Остальные `base_frame_id` (включая 17) → `PckError::UnsupportedBaseFrame` | Все реальные `.bpc` имеют `frame_id = 1`; для 17 есть расхождение IAU 1976/2006 на 0,042″ (см. §8.4) |
| Рантайм | Новый крейт **`octant-pck`**: `#![no_std]` по умолчанию, `#![forbid(unsafe_code)]`, зависимости только `octant-core`/`octant-time`/`octant-data`/`octant-frames`; без `libm`/`std` в ядре | Изоляция от `octant-frames`, повторяет устройство `octant-spk`/`octant-catalog` |
| Вне покрытия | Ошибка `PckError::OutOfRange`, без экстраполяции по умолчанию; отдельного экстраполирующего API в MVP нет | Контракт `octant-spk`/`octant-time`/`security-astronomy.md` §2.2 |
| Перекрытия сегментов | В `aux_schema=1` сегменты одного `(frame_class_id)` строго упорядочены и не перекрываются (полуоткрытые интервалы, стык `end == next.start` разрешён); перекрытия в исходном `.bpc` конвертер отклоняет | Реальные файлы односегментные; детерминированный бинарный поиск; приоритеты/перекрытия — будущая schema |
| Происхождение/имена | Бинарный PCK-банк содержит только числа и числовые ID; имена кадров, алиасы `.tf`, комментарии `.bpc`, SHA и лицензия — в JSON-метаданных контейнера (и опционально в отчёте/манифесте) | Провенанс не влияет на вычисления; `octant-data` не парсит JSON |
| Данные | Только fetch-only; ничего из `.bpc/.tf` не коммитится, не вендорится, не попадает в `.crate`/архив. Скрипт `scripts/fetch-lunar-pck.sh` с `--accept-license`, allowlist URL, кэшем вне репозитория, манифестом; реальные файлы — только env-gated тесты | Лицензии ИПА РАН/IMCCE и `security-astronomy.md` §1.3 п. 8 |
| `unsafe`/SIMD | Новый `unsafe` не добавляется; SIMD в MVP не вводится (скалярный Clenshaw + `sin_cos` через `octant-frames::Rot3`/`octant_time::__math`); оптимизации — Workspace и батч-цикл | Chebyshev/матрицы дешёвые, доминируют три `sin_cos` и умножения 3×3 |

---

## 1. Проверенные факты о реальных PCK

### 1.1. Что скачано и проверено

Все файлы скачаны в `/tmp/opencode/pck` (вне worktree), SHA-256 посчитаны
локально `sha256sum`.

| Файл | Размер, Б | SHA-256 | Статус |
|---|---:|---|---|
| `moonlibr_epm2021.bpc` (EPM2021, `https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE/moonlibr_epm2021.bpc`) | 11 985 920 | `20c5408c6dba6dda56d320b3b70cfa3bdda7a9cbd01498a9672477b0d4efd56b` | **проверено** |
| `moonlibr_epm2021.tf` (тот же каталог) | 2 290 | `11c1c3567bd546a44752ab89b1186b0dc2dcef37570ff84d866913d2655edb6a` | **проверено** |
| `inpop21a_TDB_m100_p100_spice.tar.gz` (`https://ftp.imcce.fr/pub/ephem/planets/inpop21a/…`) | 24 194 181 | `63502ef870a173e6573ad41a85d946d2d9e23a73fb66ca51bab1410aac9e7673` | **проверено** (совпало с `docs/numerical-sources.md`) |
| `inpop21a_TDB_m100_p100_spice.bpc` (из архива) | 2 400 256 | `b672da760cb286306f997052e88c189cc0244df703cd500d3be5eb79b1eebd15` | **проверено** |
| `inpop21a_TDB_m100_p100_spice.tf` (из архива) | 541 | `6d99a05b62d9a8d7290c92cfcf541ebd4e295f1494e8b455a91dedd44ffed354` | **проверено** |
| `moon_pa_de421_1900-2050.bpc` (NAIF, `https://naif.jpl.nasa.gov/pub/naif/generic_kernels/pck/moon_pa_de421_1900-2050.bpc`) | 1 770 496 | `656f90616403d75a75f0cd6c8830fc5b44f8cb4facb5ccb8915e752b397520cf` | **проверено** (эталон типа 2) |
| INPOP21a m1000 `*_spice.bpc` | 24 000 512 (по `docs/numerical-sources.md`) | не посчитан | **не проверено** |
| EPM2021H `epm2021h.bpc` | 852 485 120 (по `docs/numerical-sources.md`) | не посчитан | **не проверено**; ожидается type 20, но не подтверждено |

Сеть: оба хоста доступны по обычному HTTPS с проверкой сертификата
(`curl -sI` дал `200 OK` без `-k`). Существующий
`scripts/fetch-numerical-sources.sh` всё равно содержит автоматический
TLS-fallback (`curl -k`) только для `ftp.iaaras.ru`; новый скрипт должен
следовать этому уже существующему компромиссу (см. §5.3) и фиксировать
`tls_mode` в манифесте.

### 1.2. DAF/PCK: фактическая структура (проверено)

Общее для всех трёх `.bpc`:

- файл кратен 1024 Б; запись 1 — DAF file record:
  `0..8 = "DAF/PCK "`, `8..12 ND = 2` (i32), `12..16 NI = 5` (i32),
  `16..76 LOCIFN`, `76..80 FWARD`, `80..84 BWARD`, `84..88 FREE`,
  `88..96 LOCFMT` (`LTL-IEEE`/`BIG-IEEE`), `699..727 FTPSTR`;
- **ND=2, NI=5**, а не ND=2, NI=6 как у SPK. Размер summary
  `SS = 8 * (ND + (NI+1)/2) = 40` байт (тот же, что у SPK, но поля другие);
- summary record (1024 Б): первые 3 double — `NEXT`, `PREV`, `NSUM`
  (числа double, целые); далее `NSUM` записей по 40 Б:
  - `+0..8 start_et: f64` (TDB-секунды после J2000),
  - `+8..16 end_et: f64`,
  - `+16..20 frame_class_id: i32`,
  - `+20..24 base_frame_id: i32`,
  - `+24..28 type: i32`,
  - `+28..32 start_word: i32` (1-based номер double-слова в файле),
  - `+32..36 end_word: i32`,
  - `+36..40 неиспользуемый хвост` (в EPM2021 — пробелы `0x20`; не
    требовать нулей во входном DAF);
- name record сразу после summary record: первые `SS` байт — имя сегмента
  (EPM: `"libration"`, дополнено пробелами);
- область комментариев — записи `2 .. FWARD-1` (у EPM2021 `FWARD=3`, запись 2 —
  ASCII-комментарий; у INPOP21a `FWARD=2`, комментариев нет). Хвост последней
  записи файла может быть заполнен пробелами;
- адреса сегмента — в 1-based **double-словах** (8 Б): байт =
  `(word - 1) * 8`; `end_word` включительно;
- полезные данные сегмента начинаются с `start_word`; в конце сегмента
  (последние `4` или `7` double-слов) лежит trailer; после `end_word` до конца
  1024-байтовой записи — произвольное заполнение (в EPM — пробелы).
  Нулевой хвост проверять нельзя; проверять точные границы trailer/записей.

Фактические сегменты:

| Файл | class_id | base frame_id | PCK type | coverage (ET, s) | JD TDB | trailer |
|---|---:|---:|---:|---|---|---|
| EPM2021 `moonlibr_epm2021.bpc` | 1 800 304 (`MOON_PA_EPM2021`) | 1 (J2000) | **20** | −6 699 844 800 … +6 778 555 200 | 2 374 000.5 … 2 530 000.5 (1787-09-10 … 2214-10-22) | `ASCALE=1.0, TSCALE=86400.0, INITJD=2374000.0, INITFR=0.5, INTLEN=5.0 d, RSIZE=48, N=31200` |
| INPOP21a m100 `inpop21a_TDB_m100_p100_spice.bpc` | 1 900 301 (`MOON_PA_INPOP`) | 1 (J2000) | **2** | −3 234 816 000 … +3 234 816 000 | 2 414 105.0 … 2 488 985.0 | `INIT=-3234816000.0 s, INTLEN=691200.0 s (8 d), RSIZE=32, N=9360` |
| NAIF DE421 `moon_pa_de421_1900-2050.bpc` | 31 006 (`MOON_PA`) | 1 (J2000) | 2 | −3 155 716 800 … +1 609 416 000 | — | `INIT=-3156062400.0 s, INTLEN=691200.0 s, RSIZE=32, N=6895` |

Все три файла — little-endian, один сегмент, один кадр. Для NAIF DE421
summary хранит покрытие по **первой и последней серединам записей**
(`INIT + INTLEN/2 = −3 155 716 800 … INIT + (N−0.5)·INTLEN = +1 609 416 000`
ET, JD 2 415 020.5 … 2 470 172.5), тогда как полная сетка записей — от
`INIT = −3 156 062 400` до `INIT + N·INTLEN = +1 609 761 600` ET
(JD 2 415 016.5 … 2 470 176.5). INPOP21a и EPM2021 используют summary по
полной сетке `[INIT, INIT + N·INTLEN]`. Конвертер принимает обе конвенции
summary (с ULP-допуском) и всегда пишет в `aux_schema = 1` полную сетку.
EPM2021H по документации имеет один `.bpc` на 852 485 120 Б; **фактический
тип не проверен** (по
аналогии с EPM2021 ожидается type 20, но конвертер обязан прочитать trailer и
либо поддержать тип, либо вернуть `UnsupportedPckType`).

EPM2021 `.tf` (проверено): текст 2290 Б, определяет
`FRAME_MOON_PA = 1800300` (класс 4, центр 301) как алиас с
`TKFRAME_1800300_SPEC='MATRIX'`, `RELATIVE='MOON_PA_EPM2021'`, единичной
матрицей, и `FRAME_MOON_PA_EPM2021 = 1800304` (класс 2, центр 301). То есть PCK
задаёт кадр **1800304**, а `1800300` — алиас `MOON_PA` с единичной матрицей.
INPOP21a `.tf` (проверено): 541 Б, `FRAME_MOON_PA_INPOP = 1900301` (класс 2,
центр 301), без цепочки алиасов. `OBJECT_MOON_FRAME = 'MOON_PA_INPOP'`. Для DE421
`.tf` не скачивался; класс 31006 — `MOON_PA` (не проверено по `.tf`, класс
подтверждён только двоичным summary).

### 1.3. Формат PCK type 2 (углы, проверено на INPOP/DE421)

Структура сегмента (double-слова):

```
[Record 0][Record 1] … [Record N-1][INIT][INTLEN][RSIZE][N]
```

Trailer: 4 double. `INIT` — ET начала первого record; `INTLEN` — длина
интервала в TDB-секундах; `RSIZE` — размер record в double;
`N` — число record. Степень `D = (RSIZE - 2) / 3 - 1`; должно быть
`RSIZE == 2 + 3*(D+1)`, `D >= 0`.

Record: `[MID, RADIUS, c1[0..=D], c2[0..=D], c3[0..=D]]` (double):
`MID`/`RADIUS` — центр/полуширина интервала в TDB-секундах; `u = (ET-MID)/RADIUS`.
Коэффициенты `c_i` — уже **углы Эйлера** `(phi, theta, psi)` в радианах
(`phi = RA + π/2`, `theta = π/2 − DEC`, `psi = W`), а не «сырые» RA/DEC:
в INPOP/DE421 при J2000 `c1 ≈ −3.1024°`, `c2 ≈ 24.3424°`,
`c3 mod 360° ≈ 41.1766°` — именно это даёт матрицу Луны. Формулировка
NAIF-документации «coefficients for RA, DEC, W» означает эти три аргумента
поворотов в формуле `[W]_3 [π/2−DEC]_1 [π/2+RA]_3`; проверено сравнением с
EPM type 20.

Для реальных файлов `MID_i = INIT + (i+0.5)*INTLEN`, `RADIUS = INTLEN/2`; это
равномерная сетка, которую и хранит `aux_schema=1`.

`angle_k(u) = Σ_{j=0}^{D} c_{k,j} T_j(u)`, рад; производная
`dangle_k/dt = (1/RADIUS_sec) Σ_{j=1}^{D} c_{k,j} T_j'(u)`.

### 1.4. Формат PCK type 20 (только производные углов, проверено на EPM2021)

Структура сегмента:

```
[Record 0] … [Record N-1][ASCALE][TSCALE][INITJD][INITFR][INTLEN][RSIZE][N]
```

Trailer: 7 double. `ASCALE` (рад/ед. угла), `TSCALE` (сек/ед. времени),
`INITJD` (целая часть JD TDB первого record), `INITFR` (дробная часть,
`|INITFR|<1`), `INTLEN` (длина интервала в TDB-сутках), `RSIZE`, `N`.
Степень `D = RSIZE/3 - 2`; `RSIZE == 3*(D+2)`. В EPM2021: `RSIZE=48`, `D=14`,
`INTLEN=5 суток`, `N=31200`, `TSCALE=86400`, `ASCALE=1`.

Record (double):
`[rateCoeffs_1(D+1), midValue_1, rateCoeffs_2(D+1), midValue_2,
  rateCoeffs_3(D+1), midValue_3]` — всего `3*(D+2)`.

- `u = (ET - MID)/RADIUS`, `MID`/`RADIUS` вычисляются из
  `ET_start = (INITJD + INITFR − 2451545.0)*86400`,
  `MID_i = ET_start + (i+0.5)*INTLEN*86400`,
  `RADIUS = INTLEN*86400/2`;
- угловая скорость (рад/с):
  `omega_k(u) = (ASCALE/TSCALE) * Σ_{j=0}^{D} r_{k,j} T_j(u)`;
- угол (рад):
  `angle_k(u) = ASCALE * (midValue_k + (RADIUS_sec/TSCALE) * ∫_0^u Σ r_{k,j} T_j(v) dv)`.

Углы — те же `(phi, theta, psi)`; проверяемо: интегрирование по этой формуле
даёт непрерывность углов на границах всех записей EPM2021 с разрывом
~`1e-14` рад и совпадение с INPOP type 2 в J2000 до `~0.012″` по углам
(`phi`/`theta` — `~0.001″`, `psi mod 2π` — `~0.011″`) и `4.8e-8` по
элементам матрицы (разные эфемеридные решения).

### 1.5. Конвенция поворотов и эталонные значения (проверено)

NAIF PCK: `R = [ψ]_3 · [θ]_1 · [φ]_3`, где `[x]_i` — матрица пассивного
поворота системы координат на `x` вокруг оси `i` (вектор поворачивается на
`−x`). В терминах `octant-frames` (`Mat3::rx/rz`, `Rot3::rx/rz`):

```
R = Rz(ψ) · Rx(θ) · Rz(φ)
  = [[cψ, sψ, 0], [-sψ, cψ, 0], [0,0,1]]
    · [[1, 0, 0], [0, cθ, sθ], [0, -sθ, cθ]]
    · [[cφ, sφ, 0], [-sφ, cφ, 0], [0,0,1]]
```

`R` переводит координаты вектора **из базового инерциального кадра
(`base_frame_id`) в body-fixed кадр PCK**: `v_body = R · v_base`. Третья строка
`R` — направление полюса тела в базовом кадре:
`(cos DEC cos RA, cos DEC sin RA, sin DEC)` при `φ = RA+π/2`,
`θ = π/2−DEC`.

В `octant-frames` `Rot3::then(self, next)` даёт `next.matrix * self.matrix`,
поэтому правильная запись:

```rust
let rot = Rot3::rz(phi, dphi_per_day)
    .then(Rot3::rx(theta, dtheta_per_day))
    .then(Rot3::rz(psi, dpsi_per_day));
// rot.matrix == Rz(psi) * Rx(theta) * Rz(phi)
```

(порядок вызовов — `phi → theta → psi`; `rot.rate` — производная по дню,
формула произведения дифференцируется автоматически в `Rot3::then`).

Эталон J2000 TDB (ET = 0, JD 2451545.0), из независимого Python-разбора
реальных файлов (не коммитить `.bpc`; числа можно использовать как тестовые
константы с указанной точностью):

| Величина | EPM2021 (type 20) | INPOP21a m100 (type 2) |
|---|---|---|
| `phi = RA+π/2`, рад | `-0.05414773185399277` | `-0.05414773792063445` |
| `theta = π/2−DEC`, рад | `0.4248557714862253` | `0.42485576628776955` |
| `psi = W`, рад (без приведения) | `2564.2582728483026` | `0.7186674640689558` |
| `psi mod 2π`, рад | `0.7186675190313849` | `0.7186674640689558` |
| `dphi/dt`, рад/сутки | `-1.1683960920994254e-4` | `-1.168436561688344e-4` |
| `dtheta/dt`, рад/сутки | `4.519265892250815e-5` | `4.518951357329388e-5` |
| `dpsi/dt`, рад/сутки | `0.23009987062586745` | `0.23009987407557086` |

Матрица `R` в J2000 (строки):

```
EPM2021:
  [ 0.7840452212061211,  0.5582355807438295,  0.2713782001109228 ]
  [-0.6203026959830258,  0.7203961466582148,  0.31024821874780484]
  [-0.022308215079531176,-0.4115852624567541, 0.9110981918917248 ]

INPOP21a:
  [ 0.7840452587623673,  0.5582355378013368,  0.27137817994065927]
  [-0.6203026484324003,  0.7203961827137432,  0.3102482300984437 ]
  [-0.022308217320136662,-0.4115852575920562, 0.911098194034473  ]
```

Дополнительные точки EPM2021 (углы, градусы; `psi` без приведения к 360°):

| JD TDB | `phi` | `theta` | `psi` | `psi mod 360` |
|---:|---:|---:|---:|---:|
| 2374000.5 (начало) | 3.888216451 | 23.430804097 | −874839.377813629 | 320.622186371 |
| 2374003.0 (mid record 0) | 3.931906221 | 23.422888649 | −874806.478280798 | 353.521719202 |
| 2451545.0 (J2000) | −3.102436505 | 24.342442608 | 146921.176615714 | 41.176615714 |
| 2530000.5 (конец) | 3.779143962 | 22.973195907 | 1180672.604335102 | 232.604335102 |

NAIF DE421 type 2 в J2000: `phi=-3.102471°, theta=24.342455°,
psi mod 360=41.176692°` (отличие от EPM/INPOP — разница решений, <0.3″).

---

## 2. Оболочка `OCTAUX1` в `octant-data`

### 2.1. Единый реестр `bank_kind`, `aux_kind`, `service_id`

Зафиксировать один согласованный список (и исправить документацию, см. §2.8):

| Банк | `bank_kind` | `aux_kind` | `section.series_id` (`service_id`) | `section.bank_mode` | `magic` / версия / заголовок |
|---|---:|---:|---:|---:|---|
| Каталог малых тел | 3 | — | 1 | `schema = 1` | `OCTCAT1\0` / 1 / 256 Б |
| EOP-таблица | 4 | 1 | 2 | `aux_kind = 1` | `OCTAUX1\0` / 1 / 128 Б |
| Leap seconds | 4 | 2 | 3 | `aux_kind = 2` | `OCTAUX1\0` / 1 / 128 Б |
| PCK orientation | 4 | 3 | 4 | `aux_kind = 3` | `OCTAUX1\0` / 1 / 128 Б |
| Звёздный каталог | 4 | 4 | 5 | `aux_kind = 4` | `OCTAUX1\0` / 1 / 128 Б |

Правила:

- `section.bank_kind = 4`, `section.term_schema = 9`, `section.bank_mode =
  aux_kind` (сравнение как `u16`), `section.series_id = canonical_service_id(aux_kind)`.
- Служебные поля секции (как в v6 §1.2/`docs/container.md` §2) — строго нули:
  `body_id=0, target=0, center=0, frame_scheme=0, frame_id=0,
  coordinate_system=0, coordinate=0, units=0, time_scale=0, time_unit=0,
  kind=0, alpha=0, flags=0`; аналитическое расширение и reserved-хвосты — нули.
- В `validate_service_section` для `AuxTable` проверять только `bank_mode != 0`
  (не `1..=4`), чтобы будущий `aux_kind > 4` давал типизированный
  `UnsupportedAuxKind`, а не `BadBankMode`. Для `Catalog` оставить
  `bank_mode == 1`.
- `aux_kind` и `aux_schema` — закрытые значения: неизвестный `aux_kind` →
  `DataError::UnsupportedAuxKind { found: u16 }`; известный `aux_kind` с
  неподдерживаемой схемой → `DataError::UnsupportedAuxSchema { aux_kind, found }`.
  В этой итерации поддержана только пара `(aux_kind=3, aux_schema=1)`.

### 2.2. Заголовок `OCTAUX1` (128 байт, little-endian)

Совпадает с `docs/design/v6-small-bodies.md` §1.4; уточнения — обязательные
смыслы и инварианты.

| Смещение | Размер | Поле | Тип | Инвариант |
|---:|---:|---|---|---|
| 0 | 8 | `magic` | `[u8;8]` | `b"OCTAUX1\0"` |
| 8 | 2 | `bank_version` | `u16` | `1`; иначе `UnsupportedBankVersion { found }` |
| 10 | 2 | `header_len` | `u16` | `128`; иначе `CorruptAuxBank` |
| 12 | 2 | `bank_kind` | `u16` | `4`; иначе `CorruptAuxBank` |
| 14 | 2 | `aux_kind` | `u16` | равен `section.bank_mode`; иначе `CorruptAuxBank` |
| 16 | 2 | `aux_schema` | `u16` | версия раскладки данного `aux_kind`; для PCK `1` |
| 18 | 2 | `flags` | `u16` | `0` (`AUX_FLAGS_KNOWN = 0`); неизвестный бит → `BadBankFlags { found }` |
| 20 | 4 | `row_count` | `u32` | `> 0`, `<= MAX_RECORDS_PER_BANK`, `== section.term_count` |
| 24 | 8 | `bank_len` | `u64` | `== section.term_len == bank.len()`, `% 64 == 0` |
| 32 | 8 | `data_off` | `u64` | от начала банка; `>= 128`, `% 8 == 0` (писатель ставит `128`, `% 64 == 0`) |
| 40 | 8 | `data_len` | `u64` | `> 0`; `data_off + data_len <= bank_len`, checked |
| 48 | 8 | `aux_index_off` | `u64` | `0`, если индекса нет; иначе `>= 128`, `% 8 == 0`, внутри банка |
| 56 | 8 | `aux_index_len` | `u64` | `(off == 0) == (len == 0)`; для PCK `0` |
| 64 | 8 | `ext_off` | `u64` | `0` или `>= 128`, `% 8 == 0` |
| 72 | 8 | `ext_len` | `u64` | `(ext_off == 0) == (ext_len == 0)`, `% 8 == 0`, `>= 16` если есть |
| 80 | 8 | `required_features` | `u64` | `required_features & !SUPPORTED_BANK_FEATURES_V6 == 0`, иначе `UnsupportedFeature { feature }` |
| 88 | 40 | `reserved` | `[u8;40]` | все нули; иначе `CorruptAuxBank` |

Размещение областей:

- области `[0,128)`, `[data_off, data_off+data_len)`,
  `[aux_index_off, aux_index_off+aux_index_len)` (если есть),
  `[ext_off, ext_off+ext_len)` (если есть) не пересекаются, все внутри
  `[0, bank_len)`, концы считаются через `checked_add`;
- все промежутки между областями и хвост до `bank_len` — строго нулевые;
  `bank_len % 64 == 0` (как у всех банков v6);
- `ext` валидируется общим `extension::validate_extension(bank, ext_off,
  ext_len, 128)`: `OCTEXT1`, версия 1, строгий порядок тегов, флаги только
  бит 0, нулевой padding; неизвестный критический тег →
  `UnsupportedExtensionTag`; для `aux_schema=1` обязательных TLV-тегов нет,
  все неизвестные необязательные пропускаются; `CRITICAL` в schema 1 не
  используется;
- **порядок ошибок** (детерминированный): (1) проверки секции; (2) magic /
  `bank_version` / `header_len` / `bank_kind` / reserved; (3) `aux_kind`,
  `aux_schema`, `flags`, `required_features`; (4) длины/смещения/выравнивание/
  перекрытия/нулевые промежутки; (5) TLV `ext`; (6) схема payload. Ошибка
  структурного уровня приоритетнее `ChecksumMismatch` — как в v6.

### 2.3. API `octant-data`

Новый модуль `crates/octant-data/src/aux.rs` (плюс `pck` view в том же модуле
или `pck_bank.rs`; без новых зависимостей).

```rust
// ids / константы
pub const AUX_KIND_EOP: u16 = 1;
pub const AUX_KIND_LEAP: u16 = 2;
pub const AUX_KIND_PCK_ORIENTATION: u16 = 3;
pub const AUX_KIND_STAR_CATALOG: u16 = 4;
pub const AUX_FLAGS_KNOWN: u16 = 0;
pub const AUX_SCHEMA_PCK_ORIENTATION_V1: u16 = 1;

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AuxKind {
    Eop = 1,
    LeapSeconds = 2,
    PckOrientation = 3,
    StarCatalog = 4,
}
impl AuxKind {
    pub const fn id(self) -> u16;
    pub const fn from_id(id: u16) -> Option<Self>;
    pub const fn service_id(self) -> u32; // 2,3,4,5
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuxBank<'a> {
    // приватные поля: bytes, kind, schema, flags, row_count, data, aux_index, extension
}
impl<'a> AuxBank<'a> {
    pub fn from_section(section: &Section<'a>) -> Result<Self, DataError>;
    pub fn kind(&self) -> u16;
    pub fn aux_kind(&self) -> Option<AuxKind>;
    pub fn schema(&self) -> u16;
    pub fn flags(&self) -> u16;
    pub fn row_count(&self) -> u32;
    pub fn bank_len(&self) -> u64;
    pub fn data(&self) -> &'a [u8];
    pub fn aux_index(&self) -> Option<&'a [u8]>;
    pub fn extension(&self) -> Option<&'a [u8]>;
    pub fn raw_bytes(&self) -> &'a [u8];
    /// Только для (aux_kind=3, aux_schema=1); иначе UnsupportedAuxSchema.
    pub fn pck_orientation(&self) -> Result<PckBank<'a>, DataError>;
}

impl<'a> Section<'a> {
    /// Проверяет и возвращает zero-copy представление OCTAUX1-секции.
    pub fn aux_bank(&self) -> Result<AuxBank<'a>, DataError>;
}
impl<'a> Container<'a> {
    /// Удобный доступ по индексу секции (ошибка InvalidSection вне границ).
    pub fn aux_bank(&self, section_index: usize) -> Result<AuxBank<'a>, DataError>;
    /// Поиск служебной секции по service_id (O(log n)).
    pub fn service(&self, service_id: u32) -> Option<Section<'a>>;
    pub fn services(&self) -> impl Iterator<Item = Section<'a>> + 'a;
}
```

Изменения существующего API:

- `TermView` (`#[non_exhaustive]`) получает вариант `Aux(AuxBank<'a>)`;
  `Section::terms_view()` для `BankKind::AuxTable` возвращает
  `Ok(TermView::Aux(self.aux_bank()?))` вместо `UnsupportedBankKind`;
- `Container::parse` валидирует каждый `OCTAUX1`-банк нетерпеливо (как
  `OCTCAT1`), без аллокаций; `Section::aux_bank()` после этого — быстрый
  повторный decode/валидация;
- `Container::parse` по-прежнему принимает контейнеры с несколькими
  служебными секциями, если их `series_id` различны; для `OCTAUX1`
  `series_id` должен совпадать с каноническим `service_id(aux_kind)`;
- `Schema6Bank`/`NumericBank`/`CatalogBank` не меняются; `OCTCAT1` не
  затрагивается.

### 2.4. Новые варианты `DataError`

`DataError` остаётся `#[non_exhaustive]`, `Copy`, `PartialEq`, `Eq`:

| Вариант | Смысл |
|---|---|
| `UnsupportedAuxKind { found: u16 }` | `aux_kind` не из реестра `{1,2,3,4}` |
| `UnsupportedAuxSchema { aux_kind: u16, found: u16 }` | вид известен, но `(kind, schema)` не поддержан (например, EOP/leap/star или PCK schema≠1) |
| `CorruptAuxBank` | битый заголовок/раскладка/смещения/перекрытия/padding/флаги схемы/порядок/перекрытие сегментов PCK и т.п. |
| `NonFiniteAuxValue { aux_kind: u16, row: u32, field: u8 }` | `NaN`/`±Inf` в payload-поле; `row` — номер записи/дескриптора (0 для заголовка), `field` — код поля (документируется в `aux.rs`) |

Переиспользуются существующие: `UnsupportedBankKind`, `UnsupportedTermSchema`,
`InvalidSection`, `BadBankMode`, `BadBankFlags`, `UnsupportedBankVersion`,
`UnsupportedFeature`, `UnsupportedExtensionTag`, `CorruptExtension`,
`Unaligned`, `SectionOverlap`.

### 2.5. Лимиты и безопасность (стартовые, обновить `THREAT_MODEL.md`)

| Величина | Предел | Проверка |
|---|---:|---|
| секций/банков в контейнере | существующие `MAX_SECTIONS = 65 536` | как в v6 |
| `row_count` | `MAX_RECORDS_PER_BANK = 10_000_000` | `> 0`, `<=`, `== section.term_count` |
| сегментов PCK | `MAX_PCK_SEGMENTS = 65_536` | `segment_count > 0`, `<=`; `segment_count * 64` checked |
| суммарных записей PCK | `MAX_RECORDS_PER_BANK` | сумма по сегментам checked, `== row_count` |
| степень PCK | `MAX_PCK_DEGREE = 32` (коэффициентов на запись `3*(D+1) <= 99 <= 128`) | `D <= 32` |
| |ET| в PCK | `MAX_ABS_EPOCH_ET = 1.0e14` с (~3 млн лет) | `start/end/interval` конечны, `|ET| <=` |
| длина имени/строк | не применимо (имён в PCK нет) | — |
| TLV | `validate_extension`, `ext_len <= bank_len` | общий парсер |
| коэффициенты | все `f64` конечны; `|c|` не ограничивается, но вычисление проверяет конечность результата | проверка при разборе (`NonFiniteAuxValue`) и в рантайме |

Никаких `unwrap/expect/panic!`, индексации без проверки, `as` из файла,
аллокаций по счётчику; все размеры — `usize::try_from`, `checked_add/mul`,
`div_ceil`. `validate_extension` вызывается до/после проверки известных
областей так, чтобы TLV не мог перекрыть data/index.

### 2.6. Миграция `OCTAUX1` из «отклоняется» в «поддерживается»

1. В `container.rs::validate_section` ветка `BankKind::AuxTable` вызывает
   `AuxBank::from_section(section)` и возвращает `section_term_end`; ошибки
   `UnsupportedAuxKind`/`UnsupportedAuxSchema` для неподдержанных видов
   сохраняют типизированный отказ.
2. `validate_service_section`: для `AuxTable` `bank_mode != 0` (см. §2.1);
   `series_id != 0` остаётся; соответствие `series_id == service_id(aux_kind)`
   проверяет `AuxBank::from_section`.
3. `Section::terms_view`: добавить `TermView::Aux`.
4. Тесты, ожидающие `UnsupportedBankKind { found: 4 }` или `BadBankMode` для
   `AuxTable` (в `crates/octant-data/tests/v6_contract.rs`, `catalog.rs`,
   `tests`/`fuzz/README.md`, `fuzz/fuzz_like`), обновить осознанно: теперь
   валидный `OCTAUX1` принимается, а битый/неизвестный даёт новые ошибки.
5. Версия контейнера остаётся `6`; старые v6-контейнеры с `bank_kind=4`
   (если где-то были) без валидного `OCTAUX1` теперь отклоняются
   `CorruptAuxBank`/`UnsupportedAuxKind`; `format_version`, `term_schema`,
   chunked SHA-256 не меняются.

### 2.7. Тесты `octant-data` (обязательные)

Синтетический builder `OCTAUX1` в тестах (без реальных данных):

- валидные: минимальный PCK (1 сегмент, `degree=0`), `degree=1/9/14/32`,
  несколько сегментов одного кадра, несколько кадров/body, TLV
  необязательный/критический, extension + padding, `Verify::Payload` и
  `HeaderOnly`;
- roundtrip `AuxBank`/`PckBank`: заголовки, дескрипторы, коэффициенты,
  покрытие, `section.validity_start/end`, `row_count == term_count`;
- мутации/отказы (каждый — отдельный тест): magic, `bank_version`,
  `header_len`, `bank_kind`, `aux_kind` unknown, `aux_kind != section.bank_mode`,
  `aux_schema` unknown, flags nonzero, reserved nonzero, `row_count` mismatch,
  `bank_len` mismatch, unaligned/out-of-bounds/data overlap, aux_index у PCK,
  TLV битый/критический тег/перекрытие, `required_features != 0`,
  `series_id` не канонический, section service fields ненулевые, non-finite
  коэффициенты/ET/интервал, `degree=33`, `record_count=0`, сумма записей
  overflow, неверный порядок сегментов, перекрытие/зазор (для gap внутри
  одного кадра допустим только если сегменты не перекрываются — зазор
  разрешён как отсутствие покрытия; перекрытие запрещено), `end != start +
  interval*count`, `base_frame_scheme != 1`, `representation != 1`,
  `angle_convention != 1`, `time_scale != 1`, `angle_unit != 1`, padding
  ненулевой, section validity не совпадает с покрытием;
- property/fuzz: детерминированный xorshift по префиксам/мутациям синтетики;
  обход всех аксессоров `AuxBank`/`PckBank`/`PckSegment` не паникует;
  добавить `OCTAUX1\0`/`OCTPCK1\0` в `fuzz/octant.dict`, цель/семена в
  `fuzz/fuzz_targets/` и `fuzz/fuzz_like/src/main.rs` (обновить `walk_terms`
  для нового `TermView::Aux`).

---

## 3. PCK orientation: `aux_kind = 3`, `aux_schema = 1`

### 3.1. Выбор представления

`aux_schema = 1` хранит **только Chebyshev-коэффициенты трёх углов Эйлера**
(радианы, без масштаба) на равномерной сетке записей внутри сегмента:

- `phi` (`RA + π/2`), `theta` (`π/2 − DEC`), `psi` (`W`) — без приведения к
  `[0,2π)` (как в исходниках; `psi` может быть большим, но конечным);
- время — TDB-секунды после J2000 (ET); единицы коэффициентов — радианы;
- производные не хранятся: вычисляются аналитически из коэффициентов
  Chebyshev в рантайме (нет дублирования и расхождений);
- константа — `degree = 0`; линейный угол — `degree = 1`;
- type 2 конвертируется один-в-один (те же коэффициенты); type 20
  интегрируется в коэффициенты угла (§3.5), степень увеличивается на 1;
- кватернионы/матрицы/type 3 — не в schema 1; при необходимости — новая
  `aux_schema` (2) с типизированным отказом старых читателей.

Почему нормализация type 20 в углы, а не хранение производных:
- один рантайм-вычислитель (значение + производная из одного polynomial);
- меньше коэффициентная обусловленность? Нет — та же точность: интегрирование
  полинома степени 14 даёт степень 15, линейная комбинация коэффициентов
  точна до округления `f64`; проверено на EPM2021 (непрерывность/сравнение с
  INPOP);
- формат не зависит от различий type 2/type 20 и не требует хранить
  `ASCALE/TSCALE`/`INITJD/INITFR`.

### 3.2. Заголовок PCK payload (128 байт от `data_off`)

`payload = bank[data_off .. data_off+data_len)`. Все внутренние смещения —
относительно `payload[0]`.

| Смещение | Размер | Поле | Тип | Значение/инвариант |
|---:|---:|---|---|---|
| 0 | 8 | `magic` | `[u8;8]` | `b"OCTPCK1\0"` |
| 8 | 2 | `payload_version` | `u16` | `1` |
| 10 | 2 | `header_len` | `u16` | `128` |
| 12 | 4 | `flags` | `u32` | `0` |
| 16 | 2 | `representation` | `u16` | `1` = Chebyshev Euler angles |
| 18 | 2 | `angle_convention` | `u16` | `1` = SPICE 3-1-3: `R=Rz(ψ)Rx(θ)Rz(φ)`, `φ=RA+π/2`, `θ=π/2−DEC`, `ψ=W` |
| 20 | 2 | `time_scale` | `u16` | `1` = TDB; epochs — секунды после J2000 |
| 22 | 2 | `angle_unit` | `u16` | `1` = радианы |
| 24 | 4 | `segment_count` | `u32` | `> 0`, `<= 65 536` |
| 28 | 4 | `total_records` | `u32` | `> 0`, `== OCTAUX1.row_count == sum(record_count)`, `<= 10_000_000` |
| 32 | 8 | `coverage_start_et` | `f64` | `min(segment.start_et)`, конечно, `|ET| <= 1e14` |
| 40 | 8 | `coverage_end_et` | `f64` | `max(segment.end_et)`, конечно, `>= start` |
| 48 | 8 | `descriptors_off` | `u64` | от payload; `% 64 == 0`, `>= 128`; писатель: `128` |
| 56 | 8 | `descriptors_len` | `u64` | `== segment_count * 64` |
| 64 | 8 | `records_off` | `u64` | от payload; `% 64 == 0`; писатель: `descriptors_off + descriptors_len` (уже кратно 64) |
| 72 | 8 | `records_len` | `u64` | точная длина блока записей с межсегментными выравниваниями |
| 80 | 48 | `reserved` | `[u8;48]` | нули |

`data_len` (в `OCTAUX1`) должен быть **точно** равен `records_off + records_len`
(без хвостового padding внутри data; padding до 64 Б банка — вне `data_len`).

### 3.3. Дескриптор сегмента (64 байта)

Массив из `segment_count` дескрипторов по `descriptors_off`; все поля
little-endian:

| Смещение | Размер | Поле | Тип | Инвариант |
|---:|---:|---|---|---|
| 0 | 4 | `body_id` | `i32` | NAIF ID тела, `!= 0` (Луна — `301`) |
| 4 | 4 | `frame_class_id` | `i32` | NAIF frame class ID PCK-кадра (например 1800304/1900301/31006), `!= 0` |
| 8 | 4 | `base_frame_id` | `i32` | NAIF ID инерциального базового кадра; `!= 0`; MVP поддерживает `1` (J2000) |
| 12 | 1 | `base_frame_scheme` | `u8` | `1` (NAIF); иначе `CorruptAuxBank` |
| 13 | 1 | `flags` | `u8` | `0` в schema 1 |
| 14 | 2 | `reserved` | `u16` | `0` |
| 16 | 8 | `start_et` | `f64` | ET начала сегмента; конечно, `|ET| <= 1e14` |
| 24 | 8 | `end_et` | `f64` | ET конца; `start_et < end_et`, `|end - (start + interval*count)| <= 16*ε*max(|start|,|end|,|interval*count|,1)` |
| 32 | 8 | `interval_et` | `f64` | длина записи в TDB-секундах; конечно, `> 0`, `|interval| <= 1e14` |
| 40 | 8 | `records_off` | `u64` | от payload; `% 64 == 0`; `>= header.records_off`; внутри `data_len` |
| 48 | 4 | `record_count` | `u32` | `> 0`; сумма `<= 10_000_000` |
| 52 | 2 | `degree` | `u16` | `0..=32`; `coeffs_per_record = 3*(degree+1)` |
| 54 | 2 | `reserved` | `u16` | `0` |
| 56 | 8 | `reserved` | `u64` | `0` |

Порядок и неперекрытие:

- дескрипторы строго упорядочены по `(frame_class_id, start_et)`:
  для одинакового `frame_class_id` — `body_id`, `base_frame_id`,
  `base_frame_scheme` совпадают, а `prev.end_et <= next.start_et` (стык
  разрешён; перекрытие запрещено); при смене `frame_class_id` требуется
  `frame_class_id > prev.frame_class_id` (глобальная уникальность class id);
- зазоры по времени внутри одного кадра разрешены (это не покрытие; запрос в
  зазоре → `OutOfRange`); кадры разных тел/классов могут перекрываться по
  времени;
- `record_count` записей сегмента занимают
  `stride = 24 * (degree + 1)` байт каждая; размер сегмента
  `seg_len = record_count * stride` (checked); `records_off + seg_len <=
  data_len`;
- блоки записей идут в порядке дескрипторов: первый начинается ровно с
  `header.records_off`; каждый следующий — с `align64(previous_end)` (или
  `records_off` явно задан; проверяется `% 64 == 0`, `>= align64(prev_end)`,
  все байты между `prev_end` и `next.records_off` — нули); последний
  `end == data_len`; иначе `CorruptAuxBank`;
- `data_len` и `records_off` проверяются `checked_add/mul`, все `f64` —
  конечны.

### 3.4. Запись (record)

Запись `i` сегмента — непрерывный массив `3*(degree+1)` `f64`:

```
[c_phi[0], …, c_phi[D], c_theta[0], …, c_theta[D], c_psi[0], …, c_psi[D]]
```

Для `u ∈ [-1, 1]`:

```
mid_i = start_et + (i + 0.5) * interval_et
u      = (ET - mid_i) / (interval_et / 2)
angle_k(u) = Σ_{j=0}^{D} c_{k,j} T_j(u)       [радианы]
d(angle_k)/dET = (2/interval_et) Σ_{j=1}^{D} c_{k,j} T_j'(u)  [рад/с]
```

`i` для запроса: `i = floor((ET - start_et)/interval_et)`, с ограничением
`[0, record_count-1]` (при `ET == end_et` берётся последняя запись;
полуоткрытые интервалы, стык — правая запись; см. §4.4).

Начало сегмента: `phi/theta/psi` — это три аргумента поворота, не
нормированные; `R = Rz(psi) Rx(theta) Rz(phi)`.

### 3.5. Конвертация PCK type 2 / type 20 в schema 1

**Type 2** (один record = `MID,RADIUS, c1[D+1], c2[D+1], c3[D+1]`):

- проверить `RSIZE == 2 + 3*(D+1)`, `D <= 32`, `N > 0`;
- `INIT`, `INTLEN`, `N` → `start_et = INIT`, `interval_et = INTLEN`,
  `end_et = INIT + INTLEN*N`; проверить `INIT`/`INTLEN` конечны, `INTLEN>0`,
  `start/end` совпадают с summary (допуск ULP, см. §5.1);
- проверить равномерность: `|MID_i - (start + (i+0.5)*INTLEN)| <= tol`,
  `|RADIUS_i - INTLEN/2| <= tol` (реальные файлы точны; иначе
  `NonUniformPckSegment` — неподдерживаемый источник, не выдумывать
  per-record сетку в schema 1);
- коэффициенты копируются в запись schema 1 без изменений (рад);
  все `f64` конечны.

**Type 20** (`rateCoeffs_k[D+1], midValue_k` каждый):

- `ET_start = (INITJD + INITFR - 2451545.0) * 86400.0` (считать как
  `(INITJD - 2451545.0 + INITFR)*86400.0`, чтобы не терять точность),
  `interval_et = INTLEN * 86400.0`;
- проверить `ASCALE>0`, `TSCALE>0`, `ASCALE/TSCALE` конечны, `RSIZE ==
  3*(D+2)`, `D <= 31` (после интегрирования степень `D+1 <= 32`), `N>0`;
- `midValue_k` — в единицах `ASCALE` рад; угловой коэффициент при `u=0`:
  `a_mid = ASCALE * midValue_k` рад;
- `radius_sec = INTLEN * 86400.0 / 2.0`, `S = ASCALE * radius_sec / TSCALE`;
- разложить интеграл `B(u) = ∫_0^u Σ_{j=0}^{D} r_j T_j(v) dv = Σ_{n=0}^{D+1} b_n T_n(u)`:

  ```
  b'_n = 0
  b'_1 += r_0
  b'_0 += r_1 / 4;  b'_2 += r_1 / 4          (если D >= 1)
  для j = 2..=D:
      b'_{j+1} += r_j / (2*(j+1))
      b'_{j-1} -= r_j / (2*(j-1))
  P0 = Σ_{n=0, n чётное}^{D+1} (-1)^(n/2) * b'_n
  b_0 = b'_0 - P0;  b_n = b'_n (n >= 1)
  a_0 = a_mid + S * b_0
  a_n = S * b_n (n = 1..=D+1)
  ```

  Здесь `T_j'(u)` и интеграл — стандартные тождества Чебышёва
  (`∫T_0=T_1`, `∫T_1=(T_2+T_0)/4`, `∫T_j=(T_{j+1}/(j+1)-T_{j-1}/(j-1))/2`
  для `j>=2`, с вычитанием значения при `u=0`). Степень записи становится
  `D+1`, `coeffs_per_record = 3*(D+2)`;
- self-check конвертера: в `u=0` значение `a_0` равно `ASCALE*midValue` с
  точностью `<= 1e-12 * max(1,|a_0|)`; производная интегрированного
  полинома в `u=0` совпадает с `(ASCALE/TSCALE)·Σ_{чётные j} (−1)^{j/2} r_j`
  (это значение исходного полинома скорости в `u=0`: `T_even(0) = ±1`,
  поэтому учитываются все чётные коэффициенты, а не только `r_0`) с
  относительной точностью `1e-10`; в `u=±1` — непрерывность с соседним
  record;
- все `f64` (trailer, коэффициенты, midValue) конечны; `N*RSIZE` и границы
  сегмента проверяются checked и сверяются с summary; `end` совпадает с
  summary (допуск ULP);
- **type 3 и прочие** → `UnsupportedPckType { found: i32 }` (типизированная
  ошибка конвертера; не пытаться угадать).

**Несколько сегментов/кадров/перекрытия**: читать все summary в файле;
разрешить разные `(body, frame_class_id, base_frame_id)`; для одного кадра
требовать неперекрывающиеся интервалы (сортировать по `start_et`; стык
разрешить); перекрытие → ошибка конвертера `OverlappingPckSegments` (в MVP;
будущая schema может добавить priority). Сегмент с `base_frame_id != 1`
отклоняется конвертером (`PckConvertError::UnsupportedBaseFrame`); структурный
парсер `octant-data` допускает любой ненулевой `base_frame_id`, но рантайм
`octant-pck` также возвращает `PckError::UnsupportedBaseFrame`.

**`.tf`/имена/центр**: `body_id` в `.bpc` отсутствует. Для лунных файлов
конвертер требует `--body 301` (или берёт центр из `--tf`, если задан);
`--tf FILE` (опционально) — строгий минимальный разбор KPL/FK: проверить
`FRAME_<class>_CENTER == body`, `FRAME_<class>_NAME`, цепочку
`TKFRAME_*_SPEC='MATRIX'`, `RELATIVE` → либо identity-алиас к `class`
(EPM: 1800300→1800304), либо базовый кадр 1; не-identity/неподдерживаемая
цепочка → ошибка `UnsupportedTfChain`; имена/алиасы и SHA `.tf` пишутся
только в JSON-метаданные/манифест, не в бинарный банк. Библиотека `.tf` не
читает (нет kernel pool).

### 3.6. Валидация PCK schema 1 в `octant-data`

`PckBank::parse(data: &'a [u8])` (вызывается из `AuxBank::pck_orientation` /
`AuxBank::from_section`):

- `data.len() >= 128`; проверить magic/version/`header_len==128`/flags=0/
  representation=1/angle_convention=1/time_scale=1/angle_unit=1/reserved;
- `segment_count ∈ 1..=65 536`; `total_records ∈ 1..=10 000_000`;
  `descriptors_off==128` (или `%64==0, >=128`, промежуток нулевой),
  `descriptors_len == segment_count*64`, `records_off %64==0`,
  `data_len == records_off + records_len`;
- `coverage_start_et`/`coverage_end_et` конечны, `start < end`,
  `|ET| <= 1e14`; равны `min(start_et)`/`max(end_et)` по дескрипторам
  (побитово);
- дескрипторы: все поля/резервы/флаги; `body_id != 0`, `frame_class_id != 0`,
  `base_frame_id != 0`, `base_frame_scheme == 1`; `start_et < end_et`,
  `interval_et > 0`, конечность; `end_et` согласован с
  `start_et + interval_et*record_count` (ULP-допуск);
  `degree <= 32`, `record_count > 0`, `stride`/`seg_len` checked;
- порядок/уникальность/неперекрытие как в §3.3; сумма `record_count ==
  total_records == OCTAUX1.row_count == section.term_count`;
- все `records_off` выровнены 64, внутри `data_len`, без перекрытий, все
  зазоры нулевые, последний конец == `data_len`;
- все коэффициенты в записях конечны (проход по всем `f64`, без аллокаций);
  ошибка → `NonFiniteAuxValue { aux_kind: 3, row: record_index, field: ... }`;
- `section.validity_start/end` (JD TDB) должны совпадать с
  `2451545.0 + coverage/86400.0` в пределах `1e-8` суток (~0.86 мс;
  писатель использует ту же формулу; это только метаданные покрытия,
  вычисления идут по ET);
- `aux_index_off/len` у `OCTAUX1` для PCK обязаны быть 0; TLV допустим
  (необязательные теги; critical → `UnsupportedExtensionTag`).

### 3.7. `PckBank` view в `octant-data`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PckBank<'a> { /* payload, counts, coverage */ }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PckSegment<'a> {
    // getters:
}
impl<'a> PckBank<'a> {
    pub fn segment_count(&self) -> usize;
    pub fn total_records(&self) -> u32;
    pub fn coverage_et(&self) -> (f64, f64);
    pub fn segment(&self, index: usize) -> Option<PckSegment<'a>>;
    pub fn segments(&self) -> PckSegments<'a>; // ExactSizeIterator
    pub fn raw_bytes(&self) -> &'a [u8];
}
impl<'a> PckSegment<'a> {
    pub fn body_id(&self) -> i32;
    pub fn frame_class_id(&self) -> i32;
    pub fn base_frame_id(&self) -> i32;
    pub fn base_frame_scheme(&self) -> u8;
    pub fn start_et(&self) -> f64;
    pub fn end_et(&self) -> f64;
    pub fn interval_et(&self) -> f64;
    pub fn record_count(&self) -> u32;
    pub fn degree(&self) -> u16;
    /// Коэффициенты одной угловой компоненты записи (`angle` 0..3).
    pub fn coefficients(&self, record: u32, angle: usize) -> Option<&'a [u8]>;
    /// Один коэффициент; `None` при выходе за границы.
    pub fn coefficient(&self, record: u32, angle: usize, k: usize) -> Option<f64>;
}
```

`PckBank` не содержит вычислителя `sin/cos`/матриц (это задача `octant-pck`);
он лишь даёт проверенный zero-copy доступ. `PckSegment::coefficients`
возвращает ровно `degree+1` `f64` (little-endian), без выравнивания;
рантайм читает `from_le_bytes`.

---

## 4. Рантайм-крейт `octant-pck`

### 4.1. Крейт, зависимости, фичи

`crates/octant-pck`:

```toml
[package]
name = "octant-pck"
edition = "2024"
rust-version = "1.85"
license = "MIT OR Apache-2.0"
categories = ["science", "no-std"]

[dependencies]
octant-core = { path = "../octant-core", version = "0.1.0", default-features = false }
octant-data = { path = "../octant-data", version = "0.1.0", default-features = false }
octant-time = { path = "../octant-time", version = "0.1.0", default-features = false }
octant-frames = { path = "../octant-frames", version = "0.1.0", default-features = false }

[features]
default = ["std", "mmap"]
std = ["octant-data/std"]
mmap = ["std", "octant-data/mmap"]
copy-fallback = ["std", "octant-data/copy-fallback"]
```

- `#![cfg_attr(not(feature = "std"), no_std)]`, `#![forbid(unsafe_code)]`,
  `#![deny(missing_docs)]`; без `alloc` в `no_std`; без `libm` и новых
  внешних зависимостей;
- математика: `sin_cos` только через `Rot3::rx/rz` (внутри
  `octant_time::__math::sin_cos`), Chebyshev — чистый `f64` без `libm`;
- `std`-загрузчик `File` повторяет `octant-spk::File`/`octant-catalog::File`:
  `DataRoot::new_numeric`/`DataRoot::from_env`, `Store::Mmap`/`Copy`,
  `OCTANT_PCK_FILE` (и, при желании, алиас `OCTANT_LUNAR_PCK_FILE`),
  `OCTANT_DATA_DIR/lunar.octant` по умолчанию (имя `lunar.octant` или
  `pck.octant` — зафиксировать `lunar.octant`), `Verify::Payload` по
  умолчанию, кэш `OnceLock<Result<(), DataError>>`, `verify_payload()`;
  загрузчик не ходит в сеть и не читает `.bpc`.

### 4.2. Публичные типы/API

```rust
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameInfo {
    pub body_id: i32,
    pub frame_class_id: i32,
    pub base_frame_id: i32,
    pub coverage_jd_tdb: (f64, f64),
    pub segments: usize,
    pub records: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orientation {
    pub body_id: i32,
    pub frame_class_id: i32,
    pub base_frame_id: i32,
    /// ET (TDB секунды после J2000) запроса.
    pub et: f64,
    /// Углы Эйлера (phi, theta, psi) в радианах, без приведения.
    pub angles: [f64; 3],
    /// Производные углов, рад/сутки TDB.
    pub angle_rates_per_day: [f64; 3],
    /// R: base_frame_id -> body-fixed; rate — dR/d(сутки TDB).
    pub rotation: octant_frames::Rot3,
}

pub struct Pck<'a> { /* Container, AuxBank, PckBank */ }
impl<'a> Pck<'a> {
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, PckError>;
    pub fn from_bytes_with_verify(bytes: &'a [u8], verify: Verify) -> Result<Self, PckError>;
    pub fn from_store<S: DataStore + ?Sized>(store: &'a S) -> Result<Self, PckError>;
    pub fn from_store_with_verify<S: DataStore + ?Sized>(store: &'a S, verify: Verify)
        -> Result<Self, PckError>;

    pub fn frames(&self) -> impl Iterator<Item = FrameInfo> + '_;
    pub fn frame(&self, body_id: i32, frame_class_id: i32) -> Option<FrameInfo>;
    pub fn coverage(&self, body_id: i32, frame_class_id: i32) -> Option<(f64, f64)>; // JD TDB

    pub fn orientation(&self, body_id: i32, frame_class_id: i32,
                       epoch: Epoch<Tdb>) -> Result<Orientation, PckError>;
    pub fn orientation_et(&self, body_id: i32, frame_class_id: i32,
                          et: f64) -> Result<Orientation, PckError>;
    /// R: EquatorJ2000 (NAIF J2000) -> body-fixed.
    pub fn rotation(&self, body_id: i32, frame_class_id: i32,
                    epoch: Epoch<Tdb>) -> Result<Rot3, PckError>;
    /// R: ICRS/GCRS -> body-fixed (= R_base * frame_bias).
    pub fn rotation_from_icrs(&self, body_id: i32, frame_class_id: i32,
                              epoch: Epoch<Tdb>) -> Result<Rot3, PckError>;
    pub fn orientation_batch(&self, body_id: i32, frame_class_id: i32,
                             epochs: &[Epoch<Tdb>], workspace: &mut Workspace,
                             out: &mut [Orientation]) -> Result<(), PckError>;
    pub fn verify_payload(&self) -> Result<(), DataError>;
}

pub struct LunarOrientation<'a> { /* Pck + выбранный FrameInfo */ }
impl<'a> LunarOrientation<'a> {
    /// Требует ровно один кадр с body_id == 301 (иначе MissingFrame/AmbiguousBodyFrame).
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, PckError>;
    pub fn from_bytes_with_verify(bytes: &'a [u8], verify: Verify) -> Result<Self, PckError>;
    pub fn frame(&self) -> FrameInfo;
    pub fn orientation(&self, epoch: Epoch<Tdb>) -> Result<Orientation, PckError>;
    pub fn rotation(&self, epoch: Epoch<Tdb>) -> Result<Rot3, PckError>;
    pub fn rotation_from_icrs(&self, epoch: Epoch<Tdb>) -> Result<Rot3, PckError>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Workspace { /* последняя группа кадра, сегмент, запись */ }
```

`Pck::from_bytes*` ищет в контейнере ровно одну PCK-секцию (`bank_kind = 4`,
`AuxBank.kind() == 3`, `schema == 1`); отсутствие → `PckError::MissingPck`,
несколько → `PckError::MultiplePck` (или `InvalidSection`); остальные секции
(аналитические/числовые/другие service) игнорируются после того, как
`Container::parse` их провалидировал. `LunarOrientation::from_bytes` — тонкая
обёртка: находит уникальные группы кадров (`frame_class_id`) с
`body_id == 301` (сегменты одного кадра считаются одним кадром); если групп
0 → `MissingFrame`, >1 → `AmbiguousBodyFrame { body_id: 301, count }` (нужен
явный `frame_class_id` через `Pck`). Если выбранный кадр имеет
неподдерживаемый `base_frame_id`, `from_bytes`/`orientation` возвращает
`UnsupportedBaseFrame`.

### 4.3. `PckError`

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PckError {
    Container(DataError),
    MissingPck,
    MultiplePck,
    MissingFrame { body_id: i32, frame_class_id: i32 },
    MissingBody { body_id: i32 },
    AmbiguousBodyFrame { body_id: i32, count: usize },
    UnsupportedBaseFrame { found: i32 },
    UnsupportedFrameScheme { found: u8 },
    OutOfRange {
        body_id: i32,
        frame_class_id: i32,
        coverage_start_jd: f64,
        coverage_end_jd: f64,
        jd: f64,
    },
    NonFiniteTime,
    NonFiniteEvaluation,
    LengthMismatch { expected: usize, found: usize },
    InvalidMatrix, // результат не ортонормален/det != +1 в допуске
}
impl From<DataError> for PckError { ... }
```

`Display` — стабильные диагностики; `Error` — в `no_std` через
`core::error::Error`.

### 4.4. Поиск сегмента/записи и вычисление

1. `epoch: Epoch<Tdb>` → `et = epoch.day() as f64 * 86_400.0 +
   epoch.seconds_of_day() - 43_200.0`. **Важно:** `Epoch::J2000` имеет
   `day=0, sec=43200`; `Epoch::from_j2000_seconds(s)` уже прибавляет 43200
   внутри. Формула выше даёт `et=0` для `Epoch::<Tdb>::J2000`. Проверить
   конечность и `|et| <= 1e14`; иначе `NonFiniteTime`/`OutOfRange`.
2. Найти группу `(body_id, frame_class_id)` по дескрипторам (бинарный поиск
   по `frame_class_id`; проверить `body_id`); нет — `MissingFrame`.
3. Проверить `base_frame_id == 1`, иначе `UnsupportedBaseFrame { found }`.
4. В группе найти сегмент: бинарный поиск по `start_et` (последний сегмент с
   `start_et <= et`); проверить `et <= seg.end_et`; иначе (в зазоре или вне
   общего покрытия) — `OutOfRange` с `coverage_jd_tdb` кадра и `jd =
   2451545.0 + et/86400.0`. Никакой экстраполяции.
5. `rel = (et - start_et) / interval_et`; `i = floor(rel)`; clamp
   `i ∈ [0, record_count-1]` (на `et == end_et` — последняя запись; на стыке
   сегментов выбирается правый сегмент, т.к. поиск по `start <= et` совпадает
   с его началом). `mid = start + (i + 0.5)*interval`; `u = 2*(et - mid)/
   interval`; если `|u| > 1 + 1e-12` — внутренняя ошибка/`OutOfRange`;
   при малом выходе за границу из-за округления clamp к `[-1,1]`.
6. Для каждой компоненты `k=0..3` вычислить значение `f` и `df/du`
   одновременным Clenshaw (проверенная формула):

   ```
   b1=0; b2=0; d1=0; d2=0
   for j = D down to 1:
       b  = c[j] + 2*u*b1 - b2
       db = 2*b1 + 2*u*d1 - d2
       b2 = b1; b1 = b; d2 = d1; d1 = db
   f      = c[0] + u*b1 - b2
   df_du  = b1 + u*d1 - d2
   ```

   (проверка: `D=1 → f=c0+u*c1, df=c1`; `D=2 → f=c0+u*c1+(2u²−1)c2,
   df=c1+4u c2`). `dangle/dt = df_du * (2/interval_et)` рад/с;
   `dangle_per_day = dangle/dt * 86400.0`.
7. Проверить конечность `f` и `dangle/day`; иначе
   `PckError::NonFiniteEvaluation` (никаких молчаливых NaN/Inf).
8. Собрать `Rot3`:
   ```rust
   let phi   = angles[0]; let theta = angles[1]; let psi = angles[2];
   let rot = Rot3::rz(phi, rates[0])
       .then(Rot3::rx(theta, rates[1]))
       .then(Rot3::rz(psi, rates[2]));
   ```
   Проверить конечность элементов `rot.matrix`/`rot.rate`; проверить
   ортонормальность `matrix` (например `is_orthonormal(1e-12)`) и
   `det ≈ +1`; иначе `InvalidMatrix`.
9. `rotation_from_icrs`: `R_icrs = R_equator * B`, где
   `B = icrs_to_equator_j2000().matrix()` (frame bias), через
   `Rot3::from_matrix(B).then(rot)` (порядок `B` затем `rot` даёт `rot*B`).
   `B` — константа с нулевым rate.
10. `Orientation.angles` возвращает **сырые** `phi/theta/psi` (рад, без
    приведения к 2π); `rotation` — матрицу R. В `Rot3::rz/rx` большие
    аргументы (`psi ~ 10^4` рад) допустимы: `octant_time::__math::sin_cos`
    имеет точное сокращение (Payne–Hanek); не заменять его
    приближённым `fmod` перед `sin_cos`.

**Rate per TDB day vs TT day.** `Rot3` документирован как производная по
TT-суткам. PCK задаёт эпоху и производные в TDB. Мы формируем `rate` как
`dangle/d(сутки TDB)`. Отличие `dTDB/dTT` от 1 — порядка `3e-10`
(`TDB−TT` — периодическая величина ~1.7 мс с годичным периодом), что даёт
относительную ошибку скорости <`4e-10` и ошибку скорости точки на
поверхности Луны <`1e-3` мм/с. Зафиксировать это в документации `Orientation`
и тестом; при желании в будущем можно умножать на `dTDB/dTT` из
`octant-time`.

**Единицы.** Углы — радианы; производные — радианы/сутки (как у `Rot3`);
`apply_state_per_second` сам делит rate на 86400. Для пользователя, которому
нужны рад/с, `angle_rates_per_day[k] / 86400.0`.

### 4.5. Батчи/Workspace/zero-alloc

- `orientation_et`/`orientation` не выделяют память; используют только
  стек и `&'a`-представления;
- `Workspace` (Copy, Default) кэширует последнюю `(body_id, frame_class_id)`
  группу, индекс сегмента и записи; при повторных запросах подряд (например,
  серия эпох) бинарный поиск сегмента можно пропустить, если `et` попал в
  тот же сегмент; при смене кадра/сегмента — обычный поиск;
- `orientation_batch` проверяет `epochs.len() == out.len()` (иначе
  `LengthMismatch`), проходит цикл без аллокаций и возвращает первую ошибку;
  семантика — как у одиночного вызова;
- SIMD/AVX2 не требуется; см. §7.

### 4.6. Интеграция с `octant-frames` и состояние Луны

Новых `unsafe`/обязательных изменений `octant-frames` нет. Рекомендуемый
MVP-контракт:

- `Orientation.rotation` — `Rot3` из базового `EquatorJ2000` в body-fixed;
- `rotation_from_icrs` — из `Icrs`/`Gcrs` в body-fixed (с `frame_bias`);
- типовые маркеры `MoonPa`/`MoonMe` и `Transform<EquatorJ2000, MoonPa>`
  можно добавить **позже, аддитивно** (sealed trait в `octant-frames`), не
  ломая API; маркер не кодирует конкретный class id/решение (1800304 vs
  1900301), поэтому в MVP достаточно `Rot3` + `FrameInfo`.

Как пользователь получает состояние Луны (SPK/ELP) + ориентацию (PCK):

```rust
use octant_core::{Cartesian, State, Tdb};
use octant_core::JulianDate;
use octant_frames::Rot3;
use octant_pck::{LunarOrientation, Pck};
use octant_spk::{Center, Ephemeris, Target};

let ephem = Ephemeris::from_bytes(ephem_bytes)?;          // v6 OCTNUM5, ICRF/J2000, km, km/s, TDB
let pck   = Pck::from_bytes(pck_bytes)?;                  // v6 OCTAUX1 aux_kind=3 schema=1
let epoch = JulianDate::<Tdb>::J2000;                     // или Epoch::<Tdb>::from_j2000_seconds(et)

// Геоцентрическое состояние Луны (ICRF/J2000) из SPK:
let moon_geo: State<Cartesian> = ephem.state_km(Target(301), Center(399), epoch)?;

// Ориентация: R из EquatorJ2000->Moon PA (выбрать конкретный class id из pck.frames()):
let frame = pck.frames().find(|f| f.body_id == 301).ok_or("no lunar frame")?;
let orient = pck.orientation(301, frame.frame_class_id, epoch)?;
// либо LunarOrientation::from_bytes(pck_bytes)?.orientation(epoch)?, если кадр один.

// Повернуть геоцентрический вектор/скорость в лунную body-fixed систему:
let (r_body, v_body) = orient.rotation.apply_state_per_second(
    moon_geo.position_array(),   // км
    moon_geo.velocity_array(),   // км/с
);
// Если нужна позиция относительно центра Луны, сначала взять состояние
// относительно Луны (например, Target(0) - Center(301) или вычесть
// положение Луны), затем применить ту же ориентацию; rotation не меняет
// начало координат.
```

Для ICRS-векторов использовать `rotation_from_icrs` (или
`orient.rotation` после перевода ICRS→EquatorJ2000 через
`frame_bias`). ELP/другой источник состояния даёт ICRF/J2000-вектор в км/км/с
аналогично.

---

## 5. Конвертер `xtask pck`, провенанс и скрипты

### 5.1. CLI

Новый модуль `xtask/src/pck/` (`mod.rs`, `daf.rs`, `tf.rs`, `convert.rs`,
`writer.rs`, `tests.rs`) и команда в `main.rs`:

```
cargo xtask pck inspect <file.bpc> [--in FILE] [--raw FILE] [--tf FILE]
                         [--body ID] [--json]
    Печатает DAF header (endian, ND/NI, fward/bward/free, LOCIFN),
    комментарии/имя сегмента, все summary, тип, class/frame, покрытие,
    trailer, degree/records/interval, первые/средние/последние углы и
    матрицу; при --tf — проверенную цепочку имён/алиасов.

cargo xtask pck convert --in FILE.bpc [--raw FILE.bpc] --out FILE.octant
                         [--body ID] [--tf FILE] [--source-manifest FILE]
    Читает DAF/PCK (type 2/20), конвертирует в OCTAUX1 aux_kind=3 schema=1,
    пишет v6-контейнер атомарно (tmp + fsync + rename), валидирует
    записанный контейнер (Container::parse Verify::Payload), печатает
    размер/SHA/покрытие/степень/число записей. --body обязателен без --tf
    и сверяется с центром из .tf, если заданы оба.

cargo xtask pck check --in FILE [--raw FILE] [--inspect]
    Проверяет v6-контейнер (автоопределение по OCTANT\0\0) и PCK-банк:
    заголовки, раскладку, покрытие, конечность, порядок сегментов,
    section validity, chunked SHA; либо сырой DAF/PCK (по DAF/PCK ):
    структуру, тип, степень, покрытие. Печатает сводку (или детали
    сегментов с --inspect).
```

Daf reader (`xtask/src/pck/daf.rs`) — отдельный от SPK-парсера, потому что
ND/NI и summary-поля другие; общими можно оставить только `Endian` и
`integral_u64` (вынести в общий модуль или дублировать минимально):

- проверки: размер ≥1024 и кратен 1024; `DAF/PCK `; `ND=2, NI=5`; определение
  endian по ND/NI и `LOCFMT` (`LTL-IEEE`/`BIG-IEEE`; при неоднозначности —
  ошибка); `FWARD/BWARD/FREE` валидны; обход linked list summary с контролем
  циклов/границ/`NSUM <= 25`; комментарии только из `records 2..FWARD-1`
  (обрезать до 1 МиБ, заменить NUL/управляющие на пробелы/отбросить;
  не интерпретировать как инструкции); имя сегмента — из name record после
  summary (до 40 символов, trim, без не-UTF-8 — lossy только для отчёта,
  не для логики); summary: `start/end` конечны/упорядочены, class/frame != 0,
  type ∈ {2,20} (3 и прочие → `UnsupportedPckType`), адреса 1-based слова в
  пределах файла, `end >= start`; сегменты не перекрываются по словам;
- для type 2/20: точная длина сегмента `N*RSIZE + 4/7` совпадает с
  `end_word-start_word+1`; trailer целый/конечный; `N>0 <= 10_000_000`,
  `RSIZE` согласован со степенью; все коэффициенты/midValue/MID/RADIUS/
  начальные эпохи конечны; эпохи записей строго возрастают и соответствуют
  равномерной сетке; summary `start/end` совпадают с trailer/сеткой
  (ULP-допуск); все арифметические операции checked; ошибки — типизированный
  `PckConvertError` (не String в библиотеке; в xtask допустим `String`, но
  лучше enum + Display для тестируемости). Минимальные варианты:
  `BadMagic`, `UnsupportedSummaryFormat { nd, ni }`, `BadEndianness`,
  `SummaryCycle`, `SummaryOutOfRange`, `UnsupportedPckType { found }`,
  `TrailerInvalid`, `NonFiniteValue { where_ }`, `NonUniformPckSegment`,
  `SegmentBoundsMismatch`, `EpochsMismatch`, `OverlappingPckSegments`,
  `UnsupportedTfChain`, `TfMismatch`, `BodyRequired`;
- поддержка BE: чтение f64/i32 по endian; тесты на синтетическом BE-файле;
- запись: `meta` (см. §5.2) + `OCTAUX1`+PCK payload; все смещения checked,
  выравнивания 64, нулевые gap/tail, `bank_len % 64 == 0`; `data_off=128`,
  `descriptors_off=128` внутри payload, `records_off` сегмента = align64;
  `section.validity_start/end = 2451545.0 + coverage/86400.0`;
  `term_count = row_count = total_records`, `term_len = bank_len`,
  `bank_kind=4`, `series_id=4`, `bank_mode=3`, `term_schema=9`, служебные
  поля 0; контейнер v6 (`format_version=6`, chunked SHA-256, metadata blob).
- атомарная запись: `<out>.tmp<pid>-<n>` в том же каталоге, `write_all`,
  `flush`, `sync_all`, повторный `Container::parse(..., Verify::Payload)` по
  временному файлу, `rename`, удаление temp при ошибке; никаких данных в
  repo/data; `check`-режим не пишет.

### 5.2. `.tf` и провенанс

- `--tf` — опциональная проверка KPL/FK (строгий минимальный парсер в
  `xtask/src/pck/tf.rs`): только присваивания `KEY = integer / 'string' /
  (числа)` в блоках `\begindata`; лимит файла 1 МиБ, только ASCII/UTF-8;
  извлечь `FRAME_<id>_NAME`, `FRAME_<id>_CENTER`, `FRAME_<id>_CLASS`,
  `TKFRAME_<id>_SPEC/RELATIVE/MATRIX`; проверить, что class из PCK есть,
  `CENTER == --body`, цепочка алиасов ведёт к class или базовому кадру 1 с
  единичной матрицей (EPM: 1800300→1800304); иначе
  `UnsupportedTfChain`/`TfMismatch`. Имена/алиасы — только в metadata.
- `--source-manifest` — использовать существующий строгий JSON-парсер
  `xtask/src/spk/source_manifest.rs` (вынести в общий
  `xtask/src/source_manifest.rs` без изменения поведения `spk`): лимит 1 МиБ,
  глубина 32, без дубликатов ключей/NaN, фиксированные поля
  `source/upstream_sha256/bytes/license/fetched_at/solution/coverage/frame_names/body`.
  Канонический JSON копируется в metadata контейнера; поля provenance не
  влияют на числа. `SOURCE_DATE_EPOCH` фиксирует `fetched_at`, если его нет
  в манифесте (детерминизм, как в `xtask catalog`).
- metadata контейнера (JSON ≤1 МиБ): `format_version`, `term_schema`,
  `generator`, `source`, `source_url`, `upstream_sha256` (bpc), `tf_sha256`,
  `license`, `fetched_at`, `body_id`, `frames` (class/frame/base/name/alias),
  `coverage` (ET/JD), `pck_type` (2/20), `comments` (очищенный короткий
  комментарий, опционально). Комментарии/имена — данные, не инструкции.

### 5.3. Скрипт `scripts/fetch-lunar-pck.sh`

Новый отдельный скрипт (не ломает существующие), по образцу
`scripts/fetch-iers-eop.sh` + TLS-политики
`scripts/fetch-numerical-sources.sh`:

```
scripts/fetch-lunar-pck.sh --dest DIR --accept-license \
    [--source epm|epm2021|inpop|inpop21a|inpop21a-m100|naif|naif-de421|all] \
    [--force] [--dry-run] [--help]

# кэш по умолчанию: $OCTANT_PCK_CACHE или ~/.cache/octant-pck
# URL — только hardcoded allowlist; --dest обязан быть вне git-репозитория
# (проверка через git rev-parse --show-toplevel / realpath; отказ для data/)
```

Allowlist:

| Источник | Файл | URL | Размер | SHA-256 | Лицензия/условия |
|---|---|---|---:|---|---|
| EPM2021 | `moonlibr_epm2021.bpc` | `https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE/moonlibr_epm2021.bpc` | 11 985 920 | `20c5408c6dba6dda56d320b3b70cfa3bdda7a9cbd01498a9672477b0d4efd56b` (проверено) | IAA RAS Terms of Use: научное использование с атрибуцией/признанием EPM; не распространять |
| EPM2021 | `moonlibr_epm2021.tf` | `…/moonlibr_epm2021.tf` | 2 290 | `11c1c3567bd546a44752ab89b1186b0dc2dcef37570ff84d866913d2655edb6a` (проверено) | то же |
| INPOP21a m100 | `inpop21a_TDB_m100_p100_spice.bpc` + `.tf` (или архив целиком `inpop21a_TDB_m100_p100_spice.tar.gz` 24 194 181, SHA `63502ef8…e7673`) | `https://ftp.imcce.fr/pub/ephem/planets/inpop21a/inpop21a_TDB_m100_p100_spice.tar.gz` | bpc 2 400 256; tf 541 | bpc `b672da760cb286306f997052e88c189cc0244df703cd500d3be5eb79b1eebd15`; tf `6d99a05b62d9a8d7290c92cfcf541ebd4e295f1494e8b455a91dedd44ffed354` (проверено) | IMCCE Legal Notice: воспроизведение и коммерческое/профессиональное использование требуют разрешения; только локально |
| NAIF DE421 (опционально, эталон для тестов) | `moon_pa_de421_1900-2050.bpc` | `https://naif.jpl.nasa.gov/pub/naif/generic_kernels/pck/moon_pa_de421_1900-2050.bpc` | 1 770 496 | `656f90616403d75a75f0cd6c8830fc5b44f8cb4facb5ccb8915e752b397520cf` (проверено) | NASA/NAIF публичные данные; для локальных тестов, не в архив Octant |
| INPOP21a m1000 / EPM2021H | соответствующие `.bpc` | существующие URL | 24 000 512 / 852 485 120 (не проверено) | вычисляется при загрузке | те же условия; НЕ включать в CI/дефолт |

Поведение:

- `--accept-license` обязателен для реальной загрузки (иначе код 2 и
  подсказка `--dry-run`); печатает полные уведомления об условиях ИПА/IMCCE
  и сохранении только локально.
- TLS: для `ftp.imcce.fr` и `naif.jpl.nasa.gov` — только проверенный TLS
  (`--proto '=https' --proto-redir '=https' --max-redirs 0`/или разрешённые
  редиректы в пределах allowlist, без `-k`); для `ftp.iaaras.ru` — как в
  существующем `fetch-numerical-sources.sh`: сначала проверенный TLS; при
  ошибке TLS (код 60/56 и т.п.) или `OCTANT_FETCH_INSECURE_TLS=1` — повтор с
  `curl -k` и предупреждение в stderr; в `manifest.json` писать
  `tls_mode: "verified"|"insecure-fallback"`. Это документированный
  остаточный риск существующего EPM-хоста (security §1.4), не расширять его
  на INPOP/NAIF.
- Загрузка: `curl --fail --location --max-time`, `--retry`, ограничение
  размера (`--max-filesize` + локальная проверка), `<file>.part` с
  возобновлением `-C -` и атомарным `mv`; проверять ожидаемый размер и, если
  известен/закреплён SHA-256, сверять его (расхождение → ошибка, файл не
  перезаписывать); `SHA256SUMS.pck`; `manifest.json` с
  `source_url/sha256/bytes/fetched_at/license/tls_mode/tf_sha256`.
  `--force` — перезапись кэша; `--dry-run` — только план/условия/URL, без
  сети.
- Кэш — вне репозитория; отказ, если `--dest` внутри git-worktree или `data/`;
  никаких данных в `dist/`/`crate`/git; `scripts/check-crate-contents.sh`
  можно дополнить проверкой отсутствия `*.bpc`/`*.tf` в `git ls-files`/
  пакете (отдельная задача D).
- Интеграция: `scripts/fetch-numerical-sources.sh` и
  `scripts/convert-numerical-sources.sh` не ломать; опционально добавить в
  `convert-numerical-sources.sh` флаг `--lunar-pck` (или отдельный
  `scripts/convert-lunar-pck.sh`), который кэширует/находит `.bpc` и вызывает
  `cargo xtask pck convert --body 301 --tf … --out <cache>/lunar_pck.octant`.
  По умолчанию существующее поведение (только `.bsp`) сохраняется; тексты
  «PCK не поддерживается» в шапках/уведомлениях обновлены (см.
  [`../pck.md`](../pck.md)).
- Не коммитить, не вендорить, не упаковывать; реальные файлы — только
  `OCTANT_EPM_BPC`/`OCTANT_INPOP_BPC`/`OCTANT_LUNAR_PCK` env-gated тесты.

---

## 6. Тесты и верификация

### 6.1. Уровни

| Уровень | Где | Что проверяет |
|---|---|---|
| Парсер `OCTAUX1`/PCK | `crates/octant-data/tests/aux.rs` (+ расширить `parser_properties.rs`, `v6_contract.rs`) | валидные/мутации/границы/ошибки/TLV/feature/NaN/порядок; см. §2.7, §3.6 |
| Конвертер DAF/PCK | `xtask/src/pck/tests.rs` (+ общие тесты `xtask`) | синтетика type 2/20 LE/BE, degree 0/1/9/14/32, `MAX`-границы, roundtrip writer→parser→evaluate, мутации/усечения/NaN/порядок/эпохи/переполнения/несколько сегментов |
| Рантайм | `crates/octant-pck/tests/{synthetic,reference}.rs` | lookup, края интервалов/стыки/зазоры, `OutOfRange`, ортонормальность, детерминизм, батч/Workspace, no_std build, `cargo clippy`, `cargo deny` |
| Реальные файлы | env-gated (ниже) | конвертация/проверка EPM/INPOP/NAIF, эталонные ориентации, сверка с независимым Python-парсером/SPICE при наличии |
| Fuzz | `fuzz/fuzz_targets/`, `fuzz/fuzz_like`, `fuzz/scripts/make-corpus.py`, `fuzz/octant.dict` | никаких panic/OOB/зависаний; `TermView::Aux` обходятся все аксессоры; синтетические seed-ы в корпус, реальные данные не коммитятся |

### 6.2. Синтетика DAF/PCK (обязательна, без реальных файлов)

Builder в тестах создаёт 1024-байтовые записи, DAF/PCK с ND=2, NI=5,
summary/name/comment/data, little/big endian:

- type 2: 1 сегмент, `D=0,1,9`; 2+ сегмента одного кадра (стык/зазор),
  несколько кадров/body; тест границ `u=±1`, центр, середина записи;
- type 20: `ASCALE/TSCALE` разные (например degrees/деgrees→rad, days→sec),
  `D=0,1,14`, проверка интеграции против независимого прямого интегрирования
  в тесте; continuity на стыках; несколько записей;
- ожидаемые ошибки: не DAF/PCK, ND/NI неверны, длина не кратна 1024,
  цикл/битый linked list, type 3/99, несовпадение RSIZE/степени, `N=0`/`N`
  сверх лимита, усечённый сегмент, неверные адреса/перекрытие сегментов,
  нефинитные коэффициенты/эпохи, нелинейная сетка MID/RADIUS, перекрытие
  сегментов, `ASCALE<=0`, `TSCALE<=0`, overflow `N*RSIZE`;
- мутационный тест: все префиксы/мутации синтетического файла → `Ok` или
  типизированная ошибка, без panic (`catch_unwind`);
- roundtrip: convert → `Container::parse(Verify::Payload)` → `AuxBank`/
  `PckBank`/`octant-pck::Pck` → значения совпадают с математическим эталоном
  в пределах `1e-12` (или заявленного допуска) для случайных `u`.

### 6.3. Реальные env-gated тесты

Без переменных печатают «skip» и проходят; никогда не загружают данные:

| Переменная | Что читает | Проверка |
|---|---|---|
| `OCTANT_EPM_BPC` | путь к `moonlibr_epm2021.bpc` | `xtask pck inspect`/`convert` → size/SHA/type 20/class 1800304/frame 1/coverage 2 374 000.5..2 530 000.5/31200×5d degree14; эталонные углы/матрица J2000 из §1.5 (допуск, например `1e-9` по углам/матрице для собственного конвертера); проверка 3–5 случайных JD против независимого Python-интегратора |
| `OCTANT_INPOP_BPC` | путь к `inpop21a_TDB_m100_p100_spice.bpc` | type 2, class 1900301, frame 1, coverage 2 414 105..2 488 985, degree 9, 9360×8d; эталон J2000; матрица EPM vs INPOP diff `<= 2e-7` |
| `OCTANT_LUNAR_PCK` | путь к **сконвертированному** `.octant` (например, `epm.octant`; `octant-pck` читает только `.octant`; сырой `.bpc` проверяется через `xtask pck check`/`inspect`) | `octant-pck` читает, `LunarOrientation` находит кадр 301, `orientation(J2000)` совпадает с эталоном, `from_icrs` отличается на frame bias (`~20 mas`), вне покрытия → `OutOfRange` |
| `OCTANT_NAIF_BPC` (опционально) | `moon_pa_de421_1900-2050.bpc` | type 2, class 31006, J2000 эталон DE421; независимая сверка с CSPICE, если `spice`/Python `spiceypy` доступны в окружении (не обязательны для CI) |

Эталонные числа §1.5 — производные факты (не данные), допустимы в тестах;
никакие `.bpc/.tf` в репозиторий не добавляются. Для независимой сверки в
тесте можно вызывать Python-скрипт только если он есть/по env (не сеть).

### 6.4. Fuzz/CI/линт

- `cargo test -p octant-data -p octant-pck`, `cargo test --manifest-path
  xtask/Cargo.toml`, `cargo clippy -- -D warnings`, `cargo fmt --check`,
  `cargo deny check`, `cargo check --no-default-features` для `octant-pck`
  (no_std), `cargo check -p octant-pck --features copy-fallback`,
  `cargo test -p octant-data` с `parallel`;
- `fuzz_like`: добавить синтетические seed-ы PCK `OCTAUX1` (1/2 сегмента,
  type2/type20-преобразованный), префиксы, мутации; `common.rs` — `TermView::Aux`
  обход; словарь: `OCTAUX1\0`, `OCTPCK1\0`, `DAF/PCK `;
- `scripts/check-crate-contents.sh`/CI: никаких `*.bpc`/`*.tf` в git/пакете.

---

## 7. Производительность и SIMD (оценка)

- Одна оценка ориентации: 3× Clenshaw (значение+производная) при `D=15`
  ≈ 3 × 2 × 15 итераций ≈ 180–250 скалярных операций; `sin_cos` вызывается
  3 раза через `Rot3::rx/rz` (детерминированный `no_std` `__math`, не
  `libm`); композиция `Rot3::then` — 4 умножения 3×3 (матрица+производная) ≈
  108–162 умножений/сложений; итого ориентировочно **0.5–2 мкс** на эпоху
  (порядок величины, подлежит замеру в фазе C; не путать с `octant-spk`
  state ~150–850 нс, где нет тригонометрии/матриц). Основные затраты — три
  `sin_cos` и 3×3-матрицы, а не Chebyshev.
- SIMD (4 эпохи AVX2) мог бы ускорить Clenshaw/матрицы, но `sin_cos`
  остаётся скалярным и требует нового SIMD-ядра/`unsafe`; по правилам
  `security-astronomy.md` §2.2/§5 и `docs/design/v6-small-bodies.md` §0 новые
  `unsafe`/SIMD не вводятся. Сначала — Workspace/батч-цикл, замер, затем при
  доказанной выгоде отдельное решение (возможно, скалярно-векторизуемый
  Clenshaw без `unsafe` через автовекторизацию).
- `no_std`: Chebyshev-полиномы не требуют `libm`; `Rot3` использует
  `octant_time::__math` (уже `no_std`); никаких `exp/log/sqrt` в PCK не
  нужно. `std` нужен только загрузчику `File` (`mmap`/copy) и `sha2` через
  `octant-data`.

---

## 8. Этапы, владение, зависимости, риски

### 8.1. Задачи

| ID | Задача | Файлы (владелец) | Зависит от |
|---|---|---|---|
| A | `OCTAUX1` envelope + PCK schema1 parser в `octant-data`: `aux.rs` (AuxKind/AuxBank/PckBank/PckSegment), новые ошибки, `Container`/`Section`/`TermView` интеграция, реестр/IDs, лимиты, тесты §2.7/§3.6 | `crates/octant-data/src/{aux.rs,error.rs,container.rs,ids.rs,lib.rs}`, `crates/octant-data/tests/{aux.rs,v6_contract.rs,...}`, `docs/container.md`/`v6-small-bodies.md` правки (отдельно или в A) — Владелец A | — |
| B | `xtask pck`: DAF/PCK reader (type 2/20, LE/BE), `.tf` validator, converter/writer/metadata/atomic, `inspect/convert/check`, синтетика/мутации/roundtrip, env-gated реальные тесты | `xtask/src/pck/*`, `xtask/src/main.rs`, общий `source_manifest.rs`, `scripts/…` — Владелец B | A (финальная валидация; формат зафиксирован этим документом) |
| C | `octant-pck`: `Pck`, `LunarOrientation`, `Orientation`, `Workspace`, `File`, `PckError`; вычисление Clenshaw + `Rot3`, frame bias, тесты/эталоны; workspace members/Cargo | `crates/octant-pck/**`, `Cargo.toml`, `crates/octant-tests` (если нужно) — Владелец C | A (и B для реального `.octant`-теста) |
| D | Скрипты/CI/fuzz/docs: `scripts/fetch-lunar-pck.sh`, опциональный `--lunar-pck` в convert-скрипте, `fuzz` targets/corpus/dict, env-gated CI-инструкции, обновление `docs/numerical-sources.md`/`jpl.md`/`container.md`/`THREAT_MODEL.md` | `scripts/**`, `fuzz/**`, `docs/**`, CI — Владелец D | A/B/C (интерфейсы); скрипт можно начинать параллельно с B |

Порядок: A → (B ∥ C после фиксации schema1) → D; B и C не пишут в одни
файлы; `Cargo.toml`/workspace и `docs/container.md` — отдельные владельцы,
сериализовать.

### 8.2. Реально ли за одну итерацию?

Да, для **A + B + C + скрипт** при жёсткой области (только PCK, без EOP/leap/
star и без SIMD/fuzz-харденинга): объём ~A 500–800 строк + тесты, B
800–1200 строк + тесты, C 500–800 строк + тесты. Рекомендуемая нарезка на две
итерации/волны:

1. **Волна 1**: A (envelope+PCK parser+тесты) ∥ B (DAF/PCK reader+конвертер
   на синтетике, реальная конвертация EPM/INPOP локально) ∥ C (рантайм на
   синтетическом `.octant`).
2. **Волна 2**: D (скрипт, fuzz/CI, env-gated реальные тесты, документация)
   + исправления по реальным эталонам/мутациям; при необходимости — только
   тогда SIMD/оптимизации по профилю.

Критерий завершения (DoD): линт/типы/тесты/`no_std`/`cargo deny`, все
синтетические и env-gated тесты с выводами раннера, реальные файлы не в
git/пакете (проверка `git status`/`check-crate-contents.sh`), документация
согласована.

### 8.3. Риски и меры

| Риск | Мера |
|---|---|
| Неверная конвенция углов/знаков/порядка (тип 2/20/`Rot3::then`) | Зафиксированы точные формулы; проверено на EPM(type20)/INPOP(type2)/DE421(type2) до <0.3″, EPM/INPOP матрицы до `4.8e-8`, непрерывность `1e-14`; эталонные §1.5 в тестах; отдельный тест порядка `Rot3::then` |
| Реальный тип неожиданный (EPM type 20, EPM2021H не проверен) | Конвертер читает trailer и поддерживает 2+20; type 3/иное → типизированная ошибка; EPM2021H проверить локально после загрузки, не предполагать |
| DAF/PCK отличается от SPK: ND=2, NI=5, summary 40 Б, комментарии/name, адреса слов, padding пробелами | Отдельный PCK DAF-reader, проверки по §1.2; тесты на пробелы/хвосты; не переиспользовать SPK-парсер ND=2/NI=6 вслепую |
| Big-endian | Поддержка обоих порядков в конвертере + синтетический BE-тест; реальные файлы LE |
| Огромный EPM2021H `.bpc` 852 МБ (и `epm2021h.bsp` 10.9 GiB) | Не качать в CI; скрипт resumable, `--max-time`, лимиты; проверка конечности коэффициентов линейна по банку, без аллокаций; `MAX_RECORDS_PER_BANK` достаточно (оценить число записей при локальном тесте) |
| Лицензии ИПА/IMCCE / утечка данных в git/крейт/архив | Fetch-only, `--accept-license`, `--dest` вне репо, allowlist URL, тесты без данных, CI-проверка отсутствия `*.bpc/*.tf` |
| `OCTAUX1` layout/ID конфликты (`aux_kind` vs `service_id`; §1.4 vs §1.2 про frame fields; `bank_mode`) | Единый реестр §2.1; исправить `docs/container.md`/`v6-small-bodies.md` (внести в A/D); обновить тесты `UnsupportedBankKind`/`BadBankMode` осознанно |
| Frame chain J2000/ICRF/ECLIPJ2000/MOON_PA/ME | MVP: base frame 1 + `EquatorJ2000`/`from_icrs` (frame bias ~20 mas), arbitrary class id/body 301; base 17 отклонять (расхождение IAU1976 84381.448″ vs IAU2006 84381.406″), не смешивать; `.tf`-алиасы только в metadata/конвертере |
| Перекрытия/множественные сегменты в исходнике | MVP отклоняет перекрытия для одного кадра; стык/зазор поддержаны; несколько кадров/body в банке; документация |
| TDB/TT rate, `Epoch::J2000` сдвиг 43200 с | Явная формула `et = day*86400 + sec - 43200`; тест `Epoch::<Tdb>::J2000 → et=0`; документированное отличие rate per TDB day |
| NaN/Inf/переполнение в конвертере/рантайме | Проверка всех f64 при разборе и после вычисления; checked-арифметика; `NonFiniteAuxValue`/`NonFiniteEvaluation`/`InvalidMatrix`; property/fuzz |
| Провенанс/метаданные как источник инструкций | JSON-парсер strict, только данные; комментарии очищаются/ограничиваются; числа не зависят от metadata |

### 8.4. Открытые вопросы (рекомендации)

1. **`LunarOrientation` при нескольких кадрах Луны в одном банке**: рекомендую
   требовать `Pck` с явным `frame_class_id`, а `LunarOrientation` разрешать
   только при единственном кадре `body_id=301` (иначе `AmbiguousBodyFrame`).
2. **Типовые маркеры `MoonPa`/`MoonMe` в `octant-frames`**: рекомендую не
   добавлять в первой волне (достаточно `Rot3` + `FrameInfo`); добавить
   аддитивно позже, если нужна типовая проверка `Transform`.
3. **Имена/алиасы кадров**: рекомендую хранить только в metadata/манифесте, не
   в бинарном банке; для запросов использовать `(body_id, frame_class_id)`.
4. **`base_frame_id=17` (ECLIPJ2000)**: отложить; при реализации выбрать
   совместимость с SPICE (84381.448″, как в `xtask/src/spk/convert.rs`) или
   документировать отличие от `octant-frames::EPS0_J2000` (84381.406″).
5. **Поддержка type 3**: не в MVP; при необходимости — новая `aux_schema`
   (или представление производных), не расширять schema 1 несовместимо.
6. **Политика при обновлении upstream-файла**: закреплённые SHA в скрипте
   должны давать ошибку при изменении; добавить явный флаг
   `--allow-upstream-change` (или ручное обновление константы) — решить при
   реализации D.

### 8.5. Необходимые правки документации (выполнены)

- `docs/container.md`: таблица `aux_kind`/`service_id` из §2.1 добавлена;
  «`OCTAUX1` отклоняется `UnsupportedBankKind`» заменено описанием
  поддержки `(3,1)`; `section.bank_mode = aux_kind` для `OCTAUX1` и нулевые
  служебные поля зафиксированы; `OCTAUX1`/`OCTPCK1` и новые `DataError`
  описаны в §4.3.
- `docs/design/v6-small-bodies.md` §1.4 остаётся историческим проектным
  документом; рабочие факты (`frame_scheme=NAIF`/`frame_id` в PCK payload,
  `aux_kind/service_id`, поддержка `(3,1)`) зафиксированы в
  [`../container.md`](../container.md) и [`../pck.md`](../pck.md).
- `docs/numerical-sources.md`, `docs/jpl.md`, `docs/astronomy.md`,
  `docs/developers.md`: обновлены на «поддерживается `xtask pck`/
  `octant-pck`, данные fetch-only», добавлены размеры/SHA/URL проверенных
  файлов и env-переменные тестов.
- `THREAT_MODEL.md`/`SECURITY.md`: внесены лимиты PCK
  (`MAX_PCK_DEGREE=32`, `MAX_ABS_EPOCH_ET=1e14`, `MAX_PCK_SEGMENTS`), новые
  ошибки/проверки и fuzz-цели; запрет новых `unsafe` сохранён.

---

## Приложение A. Проверенная сводка команд/результатов

- `sizes/SHA`: EPM2021 `.bpc` 11 985 920 Б / `20c5408c…f56b`, `.tf` 2 290 Б /
  `11c1c356…edb6a`; INPOP21a m100 `.bpc` 2 400 256 Б / `b672da76…1eebd15`,
  `.tf` 541 Б / `6d99a05b…ed354`; NAIF DE421 `.bpc` 1 770 496 Б /
  `656f9061…520cf`.
- Разбор DAF: EPM `ND=2,NI=5,LTL-IEEE,fward=bward=3,free=1498120`, один
  summary, type 20, data words 513..1498119, trailer в начале записи 11705,
  `N*RSIZE+7 = 1497607` совпало точно; INPOP `fward=bward=2`, type 2,
  `N*RSIZE+4 = 299524` совпало точно; DE421 type 2, 6895 записей.
- Сравнение EPM2021 type 20 vs INPOP21a type 2 в J2000:
  углы `phi/theta` различаются на `~0.0011″`, `psi mod 2π` — `~0.0113″`
  (решения разные); матрицы — max |Δ| `4.76e-8`; NAIF DE421 type 2 совпадает
  с обоими по порядку/знаку и отличается на <0.3″ (DE421 vs EPM/INPOP).
- Непрерывность интегрирования type 20 EPM2021 на границах записей:
  max |Δangle| `~5e-14` рад (для phi/theta; psi — точное совпадение в пределах
  представления).
- Реализация завершена: `OCTAUX1`/`OCTPCK1` в `octant-data`, `xtask pck`,
  `octant-pck` и `scripts/fetch-lunar-pck.sh`; синтетические, контрактные и
  env-gated тесты добавлены (`crates/octant-data/tests/aux.rs`,
  `crates/octant-pck/tests/*`, `xtask/src/pck/tests.rs`), проверочные факты
  этого документа используются как эталоны. Данные лежат только в локальном
  кэше (`/tmp/opencode/pck` в сессии) и не коммитятся. См.
  [`../pck.md`](../pck.md).

## Приложение B. Формулы для реализации (кратко)

- ET из `Epoch<Tdb>`: `et = day as f64 * 86400.0 + seconds_of_day() - 43200.0`.
- ET↔JD: `jd = 2451545.0 + et / 86400.0`.
- Type 2: `D=(RSIZE-2)/3-1`, `u=(ET-MID)/RADIUS`,
  `angle_k=Σ c_{k,j} T_j(u)`, `dangle/dt=(1/RADIUS)Σ_{j≥1} c_{k,j}T_j'(u)`.
- Type 20: `D=RSIZE/3-2`, `MID_i=ET_start+(i+0.5)*INTLEN*86400`,
  `RADIUS=INTLEN*43200`, `rate(u)=(ASCALE/TSCALE)Σ r_j T_j(u)`,
  `angle(u)=ASCALE*midValue + (ASCALE*RADIUS/TSCALE)*∫_0^u Σ r_j T_j(v)dv`;
  интеграл в коэффициенты Чебышёва — см. §3.5.
- Вращение: `phi=RA+π/2`, `theta=π/2−DEC`, `psi=W`;
  `R=Rz(ψ)·Rx(θ)·Rz(φ)` (пассивные матрицы `octant-frames`),
  `v_body = R v_base`; в коде
  `Rot3::rz(phi).then(Rot3::rx(theta)).then(Rot3::rz(psi))`.
- `ICRS → body`: `R_icrs = R · frame_bias` (`frame_bias` — матрица
  `icrs_to_equator_j2000()`); `EquatorJ2000 → body`: `R`.
- Clenshaw значения+производной — §4.4 п. 6; `dangle/day = dangle/dt * 86400`.
