# Лунная теория ELP/MPP02 (`octant-elpmpp02`)

Статус: лунная теория только через загрузку, крейт v0.1; фича фасада
`elpmpp02` (по умолчанию выключена). Сопутствующие документы:
[`architecture.md`](architecture.md) (§4.2), [`container.md`](container.md)
(§3, §9), [`data.md`](data.md) (§8), [`benchmarks.md`](benchmarks.md),
[`licenses.md`](licenses.md) и более старый [`elp2000.md`](elp2000.md)
(ELP2000-82B).

Крейт вычисляет официальную полуаналитическую лунную теорию **ELP/MPP02**
Chapront & Francou (2003, A&A 404, 735; файлы IMCCE/SYRTE, декабрь 2002) из
универсального контейнера `.octant` v5 с неизменной раскладкой банка
`OCTBANK4` с несколькими аргументами. Он возвращает геоцентрическое положение
и аналитическую скорость Луны в тех же единицах и системе координат, что
`octant-elp2000`, добавляет варианты калибровки LLR и DE405 и поддерживает
`no_std` + `libm` с `#![forbid(unsafe_code)]`.

Файлы коэффициентов **доступны только через загрузку**: у них нет явной
открытой лицензии, они не коммитятся, не вендорятся и не поставляются в
релизном архиве, и их нельзя перераспространять без разрешения
IMCCE/SYRTE/Observatoire de Paris. См.
[Происхождение данных и лицензия](#происхождение-данных-и-лицензия).

## Варианты

| `Variant` | `param_set` | файл контейнера | константы |
|---|---:|---|---|
| `Variant::Llr` | `2` | `elpmpp02-llr.octant` | подогнан по наблюдениям LLR 1970–2001 (рекомендуется; «новая аналитическая ELP») |
| `Variant::De405` | `3` | `elpmpp02-de405.octant` | подогнан по JPL DE405 на 1950–2060 плюс вековые поправки Table 6 для дальнодиапазонного согласия с DE406 |

Все секции одного контейнера используют один вариант. `Elpmpp02::variant()` и
`variant_name()` (`"llr"` / `"de405"`) сообщают, что хранит контейнер.
`Variant::ALL`, `param_set()`, `from_param_set()`, `name()` и `file_name()` —
публичные хелперы.

## Единицы, система координат и время

| величина | единица | система координат |
|---|---|---|
| входное время | юлианская дата TDB (`JulianDate<Tdb>`) | — |
| `LunarState::longitude_arcsec`, `latitude_arcsec` | угловые секунды | геоцентрическая средняя динамическая эклиптика и инертельное равноденствие **J2000** |
| `LunarState::distance_km` | километры | та же |
| скорости | угловые секунды/сутки, км/сутки | та же |
| `LunarCartesianState` | км, км/сутки | та же |

Внутренняя переменная — `t = (JD_TDB − 2451545)/36525` юлианских веков
(контейнер `time_unit = 2`, `time_frame = TDB`). Светового времени, аберрации,
нутации или преобразования TT/UTC нет. Долгота нормализована к
`[0, 1 296 000)` угловых секунд; `LunarState` преобразуется из того же
декартова вектора J2000, что и `LunarCartesianState`. Итоговая система
координат получается прецессионным поворотом Laskar (1986) `P/Q`,
используемым официальным Fortran; члены датной системы `pA + Δp·t` из PDF
отдельно не добавляются (`Δp` входит только в полином аргумента `ζ`).

Хелперы: `LunarState::angles_arcsec()`, `angle_rates_arcsec_per_day()`,
`LunarCartesianState::position()`, `velocity()`.

## API

```rust
use octant_core::{JulianDate, Tdb};
use octant_elpmpp02::{Elpmpp02, File, Variant};

// Cargo: octant-elpmpp02 (or octant with feature "elpmpp02").
let file = File::open_from_env()?;          // OCTANT_ELPMPP02_FILE or OCTANT_DATA_DIR/elpmpp02.octant
let moon = file.dataset()?;                 // Elpmpp02<'_>, payload verified once

let state = moon.state(JulianDate::<Tdb>::J2000)?;           // arcsec, km, per day
let cart = moon.state_cartesian(JulianDate::<Tdb>::J2000)?;  // km, km/day
println!("λ = {:.6}\", r = {:.3} km", state.longitude_arcsec, state.distance_km);
println!("X = {:.3} km, X' = {:.3} km/day", cart.x_km, cart.vx_km_per_day);

// Explicit variant file inside OCTANT_DATA_DIR:
let de405 = File::open_from_env_variant(Variant::De405)?.dataset()?;
assert_eq!(de405.variant_name(), "de405");

let times = [JulianDate::<Tdb>::J2000];
let mut out = [state; 1];
moon.state_batch(&times, &mut out)?;         // allocation-free, length-checked
# Ok::<(), Box<dyn std::error::Error>>(())
```

| элемент | примечания |
|---|---|
| `Elpmpp02::from_bytes`, `from_bytes_with_verify`, `from_store` | точки входа `no_std`; `from_bytes` проверяет полезную нагрузку, `from_store` работает с любым `DataStore` |
| `Elpmpp02::state`, `state_cartesian` | `Result<_, EvalError>`; проверка диапазона, без зажима; без аллокаций |
| `Elpmpp02::state_batch` | проверяет длину и каждую дату до записи; без аллокаций; результат бит-идентичен `state` (включая `parallel` при ≥ `PARALLEL_MIN_DATES = 128`) |
| `Elpmpp02::extrapolate` | заимствованное представление `Extrapolating<'_>`: `state`, `state_cartesian`, `state_batch` пропускают проверку валидности; граница аргумента на дату всё равно переключает на эталонное ядро при необходимости |
| `Elpmpp02::validity` | `Option<(start_jd, end_jd)>` из контейнера (сейчас всегда `Some((990_545.0, 3_912_545.0))`) |
| `Elpmpp02::container`, `variant`, `variant_name` | сырой `Container` и вариант калибровки |
| `Elpmpp02::series_count`, `term_count`, `main_terms`, `perturbation_terms` | диагностика: 14, 35 901, 2 645, 33 256 для обоих вариантов |
| `Elpmpp02::kernel_name`, `kernel_width` | выбранное при загрузке ядро (`avx2`, `scalar`/переносимое или `reference`) и ширина; общее ядро `poly_phase` также умеет SSE4.1 (2 терма) при явном выборе стратегии |
| `File::open*`, `open_variant*`, `open_from_env*` | загрузчик `std`; `open`/`open_from_env` используют `elpmpp02.octant` (LLR), `open_variant` использует имя файла варианта; у обоих есть `*_with_verify` |
| `File::verify_mode`, `payload_verified`, `verify_payload`, `dataset` | по умолчанию `Verify::Payload`; `HeaderOnly` пропускает только SHA-256 полезной нагрузки и оставляет дайджест отложенному `verify_payload()`. `File::dataset()` кэширует проверенный payload и блок коэффициентов вместе с `ArgumentBound` в `OnceLock`: первый вызов аллоцирует один блок коэффициентов, повторные вызовы заимствуют его (`Cow::Borrowed`) без аллокаций |
| `octant_elpmpp02::EvalError` | `OutOfRange { body_id, start_jd, end_jd, jd }`, `LengthMismatch { expected, found }`; ошибки контейнера/IO — `octant_data::DataError` / `LoadError` |

`Elpmpp02` хранит предвычисленные коэффициенты фаз в `Cow<'a, [f64]>`:
`from_bytes` — `Owned` (один блок 1 436 040 Б), `File::dataset` —
`Borrowed` из кэша `File`. Это одна аллокация блока коэффициентов на
`from_bytes` (вместо трёх) и ноль на повторный `File::dataset`. Вычисление и
батчи память не выделяют.

Константы: `THEORY_ID = 11`, `BODY_ID = 12` (Луна),
`FRAME = Frame::GeocentricEclipticJ2000`, `FILE_NAME = "elpmpp02.octant"`,
`FILE_NAMES = ["elpmpp02-llr.octant", "elpmpp02-de405.octant"]`,
`FILE_ENV = "OCTANT_ELPMPP02_FILE"`, `PARALLEL_MIN_DATES = 128`,
`ARG_NAMES = ["D", "lp", "l", "F", "Me", "Ve", "EM", "Ma", "Ju", "Sa", "Ur", "Ne", "zeta"]`.
`Calibration` открывает разности варианта (`am`, `dtasm`, `delnu`, `delnp`,
`delg`, `dele`, `delep`) и `effective_amplitude`.

### Загрузчики и окружение

- Единственная переменная окружения во время выполнения — **`OCTANT_ELPMPP02_FILE`**.
  Если она задана, она указывает на явный контейнер внутри канонического корня
  `OCTANT_DATA_DIR` (те же правила ограничения, что у ELP2000:
  `DataDirRequiredForExplicitPath`, `PathNotAllowed`, `SymlinkNotAllowed`).
  Когда `open_from_env_variant` используется с явной переменной, набор данных
  сообщает вариант, реально хранящийся в этом файле.
- Без явной переменной загрузчик открывает `OCTANT_DATA_DIR/elpmpp02.octant`
  (`open*`/`open_from_env*`) или
  `OCTANT_DATA_DIR/elpmpp02-llr.octant` / `elpmpp02-de405.octant`
  (`open_variant*` / `open_from_env_variant*`).
- `DataRoot` разрешает имена из белого списка: `elpmpp02.octant`,
  `elpmpp02-llr.octant`, `elpmpp02-de405.octant`.
- Тестовый harness также читает `OCTANT_ELPMPP02_LLR_FILE`,
  `OCTANT_ELPMPP02_DE405_FILE`, `OCTANT_ELPMPP02_DIR`,
  `OCTANT_ELPMPP02_FILE`, `ELPMPP02_REFERENCE_DIR` и `OCTANT_REQUIRE_DATA`;
  это тестовые контроли, а не API библиотеки.
- Применяется аналитический предел размера (128 МиБ); преобразованные
  контейнеры занимают 1 444 928 Б.

## Загрузка, конвертация и проверка

```bash
# 1. Fetch the 9 official files into a cache outside the repository
#    (default: $OCTANT_ELPMPP02_CACHE, else ~/.cache/elpmpp02, else /tmp/elpmpp02).
scripts/fetch-elpmpp02.sh

# 2. Convert into a directory outside any git repository (one file or all variants):
cargo xtask elpmpp02 convert \
    --raw "$HOME/.cache/elpmpp02" \
    --out "$HOME/.cache/elpmpp02-converted" \
    --variant all

# 3. Verify raw hashes, deterministic rebuild, container layout/metadata,
#    term parity, manifest/SHA256SUMS and Table 8 controls:
cargo xtask elpmpp02 check \
    --raw "$HOME/.cache/elpmpp02" \
    --out "$HOME/.cache/elpmpp02-converted"
```

`scripts/fetch-elpmpp02.sh` скачивает с
`https://polac.obspm.fr/pub/2_lunar_solutions/2_elpmpp02/`: `README.TXT`
(4 445 Б), `ELPMPP02.for` (28 112 Б), `elpmpp02.pdf` (215 008 Б),
`ELP_MAIN.S1..S3` (103 360 / 92 755 / 71 141 Б) и `ELP_PERT.S1..S3`
(1 209 918 / 668 038 / 1 281 928 Б) — 9 файлов, всего **3 674 705 Б**. Скрипт
принимает `--dest DIR`, закрепляет каждый размер и SHA-256, проверяет
`Content-Length`, пишет `<file>.sha256` для каждого файла и
`SHA256SUMS.elpmpp02`, и перезагружает устаревшие кэшированные файлы.
`cargo xtask elpmpp02 convert` принимает `--variant llr|de405|all` (по
умолчанию преобразование `llr`), пишет `elpmpp02-<variant>.octant` плюс
`manifest.toml` и `SHA256SUMS`, и **отказывается писать внутри
git-репозитория**. `check` принимает `--variant` (по умолчанию: варианты,
присутствующие в `--out`) и также отказывается работать без вывода; он
проверяет закреплённые исходные входы, пересобирает дважды для детерминизма,
сравнивает контейнер на диске побайтово, разбирает его через модель
писателя v4/v5, проверяет метаданные секций, побитовое совпадение членов с
исходным парсером, manifest/`SHA256SUMS` и эталонные контроли Table 8.
`convert` и `check` также принимают `--out <file.octant>` для одного
варианта.

Локально преобразованы (не в git, 2026-12, x86-64 release xtask):

| файл | байт | SHA-256 |
|---|---:|---|
| `elpmpp02-llr.octant` | 1 444 928 | `130a2e9cb50ed60e5a98c560c7d1064601eca7b80cbf9ab3f0685a1841e934ca` |
| `elpmpp02-de405.octant` | 1 444 928 | `bc058c93f6c6af5da0e39d85df798c97dad2e76dc3e7f609e80606c4f826a795` |
| `manifest.toml` | 7 295 | `7f86c9a928b370a65684bea04910f12f1ad7606a21162d9a058776043607def7` |

Оба контейнера имеют 14 секций и 35 901 член; корни полезной нагрузки —
`9f4a676fb880c825f22bd07b5b7fa7be8805073c16da3a1f2ac4aac206d0549e` (LLR) и
`7337dc15b6dd1afdfd44d45aaabe54a692d2a296503a011af85c8707a13274e0` (DE405).

## Формат контейнера и секции

Контейнеры используют универсальный формат v5 без изменений
(`format_version = 5`, `term_schema = 8`, `OCTBANK4`, `bank_version = 4`,
`CHUNKED_SHA256`); новая или изменённая побайтовая раскладка не добавлялась.
Поля секции:

- `theory_id = 11` (`ELP_MPP02`), `body_id = 12` (Луна), `frame = 4`
  (геоцентрическая эклиптика J2000), `frame_scheme = 0`,
  `coordinate_system = 2` (LBR), `units = 4` (угл. сек + км),
  `time_scale = 1` (TDB), `time_unit = 2` (юлианский век), `arg_set = 2`
  (ELP/MPP02), `param_set = 2` (LLR) или `3` (DE405), `bank_mode = 3`
  (несколько аргументов), `arg_max_power = 4`,
  `coef_count = cal_kind = cal_count = has_period = 0`, валидность
  `990 545` … `3 912 545` JD (J2000 ± 4000 юлианских лет).
- `series_id = 1`, `alpha = 0`: основная задача как три банка с 4 аргументами
  (`arg_ids = [D, lp, l, F]`) для долготы, широты и расстояния
  (`kind = 2` синус, `kind = 3` косинус для расстояния). Калиброванная
  амплитуда `A_eff` материализуется конвертером (`INITIAL`/`READFILE`),
  включая масштаб расстояния `−2A·DELNU/3`; плоскость фазы — логическая
  нулевая плоскость `ZERO_B`, множители — `i16`. Члены: 1 023 долгота,
  918 широта, 704 расстояние = **2 645**.
- `series_id = 2..=5`, `alpha = 0..=3`: возмущения, сгруппированные по
  степени времени, как банки синуса с 13 аргументами
  (`arg_ids = [D, lp, l, F, Me, Ve, EM, Ma, Ju, Sa, Ur, Ne, zeta]`), хранящие
  `A = sqrt(S² + C²)` и `B = atan2(C, S)` в `[0, 2π)`. `kind = 2`. Члены:
  долгота 11 314 + 1 199 + 219 + 2; широта 6 462 + 516 + 52 (координата 2 при
  `alpha = 3` пустая, поэтому секции нет); расстояние 12 115 + 1 165 + 210 + 2
  = **33 256**. Всего **14 секций, 35 901 член**.

Вычисление следует `ELPMPP02.for` (`INITIAL`, `READFILE`, `EVALUATE`):
фундаментальные аргументы в каноническом порядке (делауновы `D, l′, l, F`,
восемь планетарных средних долгот `p(1..8)` = `Me..Ne`, и `ζ` = W1 + скорость
прецессии), полиномы степени 4 по `t`, константы варианта LLR/DE405
(включая вековые поправки Table 6 и члены `W1`/`δW2`/`δW3`), основные
амплитуды `A_eff`, суммы возмущений `A·sin(B + Σ m_j·arg_j(t))·t^α` и их
аналитические производные по времени, масштабирование расстояния
`a405/aelp`, сферически-декартово преобразование и поворот Laskar `P/Q` к
J2000. `B6` не используется Fortran и игнорируется парсером. Вычислитель не
применяет калибровку во время выполнения.

## Выбор ядра

При загрузке крейт раскладывает фазу каждой секции один раз в пять
полиномиальных плоскостей `t^0..t^4` (`c0..c4`, шаг `count`; порядок сложения
аргументов Fortran `READFILE`), строит консервативную границу `ArgumentBound`
по `max|ck|` плоскостей и выбирает ядро по её значению на границе окна
валидности: `Avx2` на хостах AVX2+FMA с фичей `simd`, иначе переносимое
(`force-scalar`, не-x86, `no_std`), а `reference` — когда граница равна `NaN`
или превышает `octant_series::LIMIT = 1e8` рад (актуально для экстраполяции).
Во время выполнения при выходе границы за `LIMIT` происходит переключение на
эталонное ядро.

Суммы членов выполняет [`octant_series::KernelSet::poly_phase`] над
[`octant_series::PolyPhaseBank`]: AVX2+FMA — 8 термов за итерацию (хвосты по
4 и 1), SSE4.1 — 2 терма, плюс переносимый/Scalar/Reference; собственный
`sin`/`cos` и `no_std` + `libm` сохранены. Существующие ядра `multi_arg_phase`
(используется ELP2000 и другими теориями), `linear_phase` и Чебышёва не
менялись. Небезопасный код не добавлен: крейт использует
`#![forbid(unsafe_code)]`; SIMD-интринсики остаются в `octant-series`
(существующий белый список `x86.rs`).

## Валидность и экстраполяция

Официальное уведомление **не публикует фиксированный интервал валидности**.
Конвертер записывает консервативное проектное окно `J2000 ± 4000` юлианских
лет (`990 545` … `3 912 545` JD) в каждую секцию и в манифест. `state*`
возвращают `EvalError::OutOfRange` вне него; `extrapolate()` — явный отказ
от проверки (гладкие серии там можно вычислять, но точность не гарантируется).
`Elpmpp02::validity()` возвращает сохранённое окно.

## Точность

Контрольные значения в `tests/table8.rs` взяты из Table 8 `elpmpp02.pdf`
(5 эпох LLR и 5 эпох DE405; положение в км, скорость в км/сутки) с допуском
`1e-3` (км и км/сутки). Официальные максимумы PDF:

| вариант | макс. ошибка положения | макс. ошибка скорости |
|---|---:|---:|
| LLR | 4,35e-6 км | 1,72e-4 км/сутки |
| DE405 | 1,94e-5 км | 1,75e-4 км/сутки |

Измерено против официального Fortran `ELPMPP02.for` (эталонный драйвер
gfortran, вывод высокой точности; 2 407 дат на 1950–2060 плюс `J2000 ± 3000`
лет, загружается через `ELPMPP02_REFERENCE_DIR` в `tests/fortran_grid.rs`):

| вариант | макс. положение | RMS положения | макс. скорость |
|---|---:|---:|---:|
| LLR | 3,108e-5 км | 2,887e-6 км | 3,183e-4 км/сутки (оба варианта) |
| DE405 | 2,357e-5 км | 2,433e-6 км | |

Эти различия — шум ассоциаций/округления вычислителя против официальной
программы, намного ниже метровых различий подгонки самой теории. Цифры выше
получены полной сеткой 2 407 дат в предыдущем раунде. В раунде OPT-A
официальная сетка Fortran не запускалась (`ELPMPP02_REFERENCE_DIR` не задан);
независимая реплика `READFILE`/`EVALUATE` на 41 + 16 датах дала: LLR — макс.
положение ~2,0e-5 / 2,35e-5 км, скорость ~3,07e-4 км/сутки; DE405 — макс.
положение 2,17e-5 / 3,2e-5 км, скорость ~2,9e-4 км/сутки — в допусках
`1e-4` км / `1e-3` км/сутки (те же допуски у `tests/fortran_grid.rs`).

Сравнение с JPL DE440s/DE441 (release, 1950–2060, 2 679 дат каждые 15 суток,
после поворота системы координат Table 7 к эклиптике J2000; значения —
средние/максимальные абсолютные различия):

| серия | среднее \|Δλ\| | макс. \|Δλ\| | среднее \|Δβ\| | макс. \|Δβ\| | среднее \|Δr\| | макс. \|Δr\| |
|---|---:|---:|---:|---:|---:|---:|
| MPP02 LLR | 0,0430″ | 0,0542″ | 0,0022″ | 0,0087″ | 0,0009 км | 0,0039 км |
| MPP02 DE405 | 0,0091″ | 0,0202″ | 0,0018″ | 0,0074″ | 0,0010 км | 0,0036 км |
| ELP82B | 0,1926″ | 0,7521″ | 0,0084″ | 0,0546″ | 0,0225 км | 0,1088 км |

Улучшение MPP02(LLR) относительно ELP82B на этой сетке: примерно 4,5× по
среднему / 13,9× по максимуму в долготе, 3,8× / 6,3× в широте и 25× / 28× в
расстоянии (официальное сравнение заявляет как минимум 3× в долготе и 8× в
расстоянии). Оговорка: на `J2000 ± 3000` лет различия против DE441 превышают
официальные границы PDF 50″ / 5″ / 10 км — эти границы относятся к
DE405/DE406 в собственной ротации системы координат PDF (Table 7), а
дальнодиапазонное сравнение здесь — диагностика, а не официальная валидация.
Существующие оракулы ELP2000/VSOP87/планетарных теорий не изменялись и не
регрессировали.

## Производительность

Сборка release, AVX2+FMA на хосте разработки (класс Ryzen 5 3500U, шумный
хост; порядок/отношения, а не чистые абсолютные значения; 35 901 член,
13 аргументов).

До OPT-A (историческая база):

| случай | время |
|---|---:|
| `state_cartesian` | 281 мкс/состояние (7,83 нс/член) |
| `state` | 279 мкс/состояние |
| ELP82B `state_cartesian` (37 872 члена) | 130 мкс/состояние |
| `state_batch` 1 / 4 / 64 / 1 024 дат | ~275–278 мкс/состояние (ускорения батча нет) |

OPT-A: фазы раскладываются один раз при загрузке в пять полиномиальных
плоскостей, суммы идут через `KernelSet::poly_phase`. Парные замеры release
(`taskset`, min из 3–5, шумный хост):

| случай | до (нс) | после (нс) | отношение |
|---|---:|---:|---:|
| `state_cartesian` | 633 945 | 314 994 | **2,01×** |
| `state_batch[1]` | 560 018 | 306 603 | 1,83× |
| `state_batch[4]` | 618 222 | 315 948 | 1,96× |
| `state_batch[64]` | 532 316 | 272 823 | 1,95× |
| `state_batch[256]` | 611 090 | 281 351 | 2,17× |
| `state_batch[1024]` | 601 990 | 321 433 | 1,87× |

Инструкций на `state`: ~1,43M → ~0,67M (**≈2,15× меньше**, ~18,6 инструкций на
терм). Абсолютная база парного прогона выше прежних 281 мкс (тихий замер); на
тихом хосте при базе ~281 мкс ожидаемые ~140–150 мкс/состояние — практически
на уровне ELP82B (~130 мкс), а не в 2,2× медленнее. `state`/`state_batch` не
аллоцируют; `state_batch` бит-идентичен `state` (включая `parallel`).

Загрузка и аллокации: `from_bytes` `HeaderOnly` 4,19 → 2,55 мс (1,64×),
`Payload` 5,58 → 4,02 мс (1,39×); `from_bytes` аллокации 3 → 1 (один блок
1 436 040 Б); `File::dataset` первый вызов — 1 аллокация (кэш коэффициентов и
`ArgumentBound` в `OnceLock`), повторный — 0 (~0,08–0,27 мс). Счётчики
инструкций ELP2000/VSOP87/планетарных теорий идентичны — без регрессии.
Воспроизведите с
`cargo bench -p octant-elpmpp02 [--features bench-kernels,parallel]` и
`OCTANT_ELPMPP02_FILE` (бенчмарк также ищет в `~/.cache/elpmpp02-converted` и
`/tmp/elpmpp02-converted`).

## Фичи

| фича | по умолчанию | эффект |
|---|---|---|
| `std` | да | поддержка `std`; требуется `mmap`, `simd`, `parallel` |
| `mmap` | да | загрузка через отображение в память |
| `copy-fallback` | нет | читать файл в память вместо этого |
| `simd` | да | диспетчеризация ядра AVX2+FMA из `octant-series` |
| `force-scalar` | нет | никогда не выбирать интринсик-ядро (переносимый путь) |
| `parallel` | нет | `state_batch` на rayon (`PARALLEL_MIN_DATES = 128`) |
| `libm` | нет | `sqrt`/`atan2` и платформенная тригонометрия вне `std` |
| `bench-kernels` | нет | измерительные хуки (`state_cartesian_with`; не стабильно) |

`no_std`: `default-features = false, features = ["libm"]` и
`Elpmpp02::from_bytes`/`from_store`; крейт вызывает `compile_error!` без
`std` или `libm` (сферическому преобразованию нужны `sqrt`/`atan2`), а
`parallel` требует `std`. Вычисление и батчи не выделяют память; построение
`from_bytes` выделяет ровно один блок коэффициентов фаз (1 436 040 Б), а
`File::dataset` кэширует его и `ArgumentBound` в `OnceLock` (первый вызов —
1 аллокация, повторный — 0).

Фасад: фича `octant` `elpmpp02` (не по умолчанию) реэкспортирует крейт как
`octant::elpmpp02`; `octant-elpmpp02` также является членом workspace. Он не
подключён к `octant::system` (который по-прежнему использует ELP2000-82B) и
не входит в оракулы `octant-tests`.

## Тесты

- `tests/structural.rs` — форма/метаданные контейнера, 14 секций, 35 901 член,
  оба варианта, `from_store`, `HeaderOnly`, повреждённая полезная нагрузка,
  усечение;
- `tests/table8.rs` — контроли Table 8 для LLR и DE405 (допуск `1e-3`),
  различие вариантов;
- `tests/fortran_grid.rs` — опциональное сравнение с сеткой официального
  Fortran (`ELPMPP02_REFERENCE_DIR`, пропуск, если не задано);
- `tests/file_env.rs` — ограничение загрузчика/варианта/env, кэши
  верификации;
- `tests/fixtures.rs` — синтетические контейнеры с несколькими аргументами,
  ручная формула, производные, экстраполяция, откат к эталонному ядру,
  бит-идентичность `state_batch` и `state` (включая параллельную ветку);
- `tests/libm_smoke.rs` — эпоха Table 8 для `no_std + libm`;
- модульные тесты в `model.rs` (константы вариантов/разности калибровки),
  `args.rs`, `eval.rs`, `error.rs`, парсере/модели/convert/check `xtask`;
- `octant-series`: тесты `PolyPhaseBank`/`poly_phase` — проверка раскладки,
  отказ при неверных длинах, бит-в-бит совпадение скаляра с ручной формулой,
  сходимость AVX2/SSE4.1/portable/Reference на разных `count` и хвостах,
  обработка больших фаз эталонным ядром.

Реальные преобразованные данные пропускаются, если не заданы
`OCTANT_ELPMPP02_FILE` / `OCTANT_ELPMPP02_LLR_FILE` /
`OCTANT_ELPMPP02_DE405_FILE` / `OCTANT_ELPMPP02_DIR`;
`OCTANT_REQUIRE_DATA=1` превращает пропуски в сбои. Цель фаззинга `theories`
вызывает `Elpmpp02::from_bytes` на синтетическом сиде
`elpmpp02-synthetic.octant` (реальные коэффициенты MPP02 доступны только
через загрузку и никогда не коммитятся).
`scripts/check-crate-contents.sh` включает `octant-elpmpp02`.

## Происхождение данных и лицензия

- Источник: <https://polac.obspm.fr/pub/2_lunar_solutions/2_elpmpp02/>,
  Observatoire de Paris / SYRTE, файлы датированы декабрём 2002 (9 файлов,
  3 674 705 Б).
- Атрибуция: Chapront J., Francou G., 2003, *The lunar theory ELP revisited.
  Introduction of new planetary perturbations*, Astronomy & Astrophysics **404**,
  735; решение ELP/MPP02, IMCCE/SYRTE — Observatoire de Paris. Файлы Fortran
  содержат заголовок SYRTE/Paris Observatory и атрибуцию декабря 2002.
- **Явная открытая лицензия на серии коэффициентов не опубликована.** Проект
  считает их данными IMCCE/SYRTE только через загрузку по правилам
  Observatoire de Paris / IMCCE; не коммитьте, не вендорьте, не включайте в
  крейт, архив, релиз или корпус фаззинга и не перераспространяйте без
  разрешения. Код крейта — `MIT OR Apache-2.0`; эти лицензии не
  перелицензируют данные или сгенерированные контейнеры.
- `scripts/fetch-elpmpp02.sh` пишет только в запрошенный кэш вне репозитория;
  `cargo xtask elpmpp02 convert` отказывается писать внутри git-репозитория.
  Ограничение зафиксировано в `NOTICE`, `docs/licenses.md` и `THREAT_MODEL.md`.

## Известные ограничения

- Нет светового времени, аберрации, нутации или прецессии координат сверх
  поворота Laskar `P/Q` дата→J2000; вход — только TDB.
- Окно валидности ±4000 лет — консервативный проектный выбор; уведомление не
  публикует интервал. Дальнодиапазонное сравнение с DE441 превышает границы
  DE405/DE406 из PDF и не является гарантией точности.
- Вычислитель следует алгоритму официального Fortran; он не побитово
  идентичен между ядрами/платформами (FMA, порядок суммирования, собственный
  `sin_cos`).
- Данные только через загрузку: в свежей рабочей копии нет контейнера MPP02,
  пока пользователь не запустит скрипты загрузки и конвертации.
- Не интегрирован в `octant::system`; используйте `octant::elp2000` для API
  смешанной системы или вычисляйте MPP02 напрямую.
