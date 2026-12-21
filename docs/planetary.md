# `octant-planetary`: VSOP2013, VSOP2010, TOP2013, TOP2010

Крейт вычисляет официальные аналитические планетарные теории IMCCE для
Меркурия..Плутона из контейнера `.octant` schema-6 revision-3 и преобразует
эллиптические элементы в гелиоцентрические состояния эталонным алгоритмом
`ELLXYZ`.

Schema-6 revision 3 — единственная раскладка, которую загружает
`octant-planetary`. Её пишет `cargo xtask planetary convert`; schema 5,
schema-6 revision 1 и schema-6 revision 2 (контейнер `format_version = 2` /
`bank_version = 2`) — legacy-раскладки, отклоняемые при сборке набора данных.

| теория | подогнана к | тела | контейнер |
|---|---|---|---|
| VSOP2013 | INPOP10a | Меркурий, Венера, EMB, Марс, Юпитер..Плутон | `vsop2013.octant` |
| VSOP2010 | DE405 | те же | `vsop2010.octant` |
| TOP2013 | INPOP10a | Юпитер..Плутон | `top2013.octant` |
| TOP2010 | DE405 | Юпитер..Плутон | `top2010.octant` |

## API

```rust
use octant_core::{JulianDate, Tdb};
use octant_planetary::{Body, File, Planetary, Strategy, Theory, Workspace};

let file = File::open_from_env(Theory::Vsop2013)?;   // OCTANT_PLANETARY_FILE / OCTANT_DATA_DIR
let mut dataset = file.dataset()?;                    // validates the container
let state = dataset.state(Body::Mars, JulianDate::<Tdb>::J2000)?;
assert!((state.position.x).is_finite());

// Reuse a workspace in hot loops (the shared strategy needs a `sin`/`cos` table).
let mut workspace = Workspace::new();
let _ = dataset.state_with(Body::Mars, JulianDate::<Tdb>::J2000, &mut workspace)?;

// Batch, date-major over all bodies.
let dates = [JulianDate::<Tdb>::J2000];
let mut out = vec![state; dates.len() * dataset.bodies().len()];
dataset.states_batch(&dates, &mut out)?;
```

Основные точки входа:

| элемент | смысл |
|---|---|
| `Planetary::from_bytes` / `from_store` / `File::dataset` | разбор и валидация контейнера |
| `state`, `state_with`, `state_xyz` | гелиоцентрическое состояние эклиптики J2000, au и au/day |
| `state_icrf` | то же состояние, повёрнутое в систему ICRF эталонного кода |
| `elements` | `a` (au), `l` (rad), `k, h, q, p` (безразмерные) |
| `state_batch`, `states_batch` | выходные срезы, принадлежащие вызывающему; валидируются до записи |
| `validity`, `has`, `bodies` | метаданные (`validity(body) -> Option<(f64, f64)>`) |
| `extrapolate` | заимствованное представление `Extrapolating<'_>`, вычисляющее вне окна validity (методы state/elements/batch/matrix) |
| `set_strategy` | `Shared` (по умолчанию) или `Dense` (эталонный путь) |
| `kernel`, `term_count`, `argument_count` | диагностика |

Ошибки — [`EvalError`]: `UnsupportedBody`, `OutOfRange { start_jd, end_jd, jd }`,
`LengthMismatch { expected, found }`, `Degenerate { body_id, jd }`. Проблемы
контейнера проявляются как [`octant_data::DataError`].

## Загрузка и проверка

`File` открывает контейнер только для чтения (по умолчанию mmap,
`copy-fallback` по запросу) и валидирует его в два шага: структурный разбор
всего файла и SHA-256 дайджест payload (`bytes[128..]`). Конструкторы по
умолчанию всегда сравнивают дайджест до успешного завершения `dataset()`:

| элемент | проверка |
|---|---|
| `File::open`, `open_path`, `open_from_env`, `open_copy`, `open_path_copy` | `Verify::Payload` (по умолчанию) |
| `File::*_with_verify(..., Verify::HeaderOnly)` | только структура; **контрольная сумма не проверяется** |
| `File::verify_payload` | один раз вычисляет дайджест payload и кеширует результат |
| `File::payload_verified` | был ли у этого дескриптора успешный дайджест |
| `File::verify_mode` | режим, запрошенный при открытии |

`Verify::HeaderOnly` — явный opt-in-путь быстрого запуска для доверенного
неизменяемого каталога данных. Он убирает только проход SHA-256: каждая
структурная проверка, allowlist путей `DataRoot` и проверки TOCTOU mmap/`stat`
выполняются точно как раньше, а формат и данные не меняются. В этом режиме
`dataset()` **не** проверяет контрольную сумму — `payload_verified()` остаётся
`false`, — поэтому вызовите `verify_payload()` один раз, когда первое
вычисление уже идёт (или в любой более поздний момент), чтобы закрыть разрыв:

```rust
use octant_data::Verify;

let file = File::open_path_with_verify(&root, "vsop2013.octant", Verify::HeaderOnly)?;
let dataset = file.dataset()?;       // structural validation only
// ... start evaluating ...
file.verify_payload()?;              // SHA-256, cached per handle
```

Оба пути сообщают о повреждении как `DataError::ChecksumMismatch`; разница —
только *когда* выполняется проверка.

При `std` + `parallel` (по умолчанию в фасаде `octant`, включается отдельно в
крейте `octant-planetary`) контейнеры не менее **2 MiB** с как минимум
**2 секциями** валидируют независимые per-section проверки на пуле rayon и
перекрывают SHA-256 payload со структурной валидацией (`rayon::join`). Все
четыре планетарных контейнера (VSOP2013 52.40 MB, VSOP2010 50.77 MB, TOP2013
6.75 MB, TOP2010 5.46 MB) превышают порог. Порядок и приоритет ошибок не
изменились: первая структурная ошибка в порядке таблицы побеждает
`ChecksumMismatch`, а cross-section проверки остаются последовательными.
Последовательный путь (без `parallel` или `no_std`) остаётся без аллокаций;
параллельный путь аллоцирует небольшой вектор результатов и при первом
использовании в свежем процессе — рабочие потоки пула rayon. См.
[`benchmarks.md`](benchmarks.md#валидация-при-загрузке-и-перекрытие-overlap-p6-2026-12).

## Единицы, система отсчёта и время

* **Время**: `JulianDate<Tdb>`; внутренняя переменная —
  `t = (JD − 2451545)/365250` юлианских тысячелетий. Каждая секция объявляет
  `time_unit = 1` (тысячелетие); любая другая единица отклоняется при загрузке.
* **Система отсчёта**: гелиоцентрическая эклиптика J2000, в которой определены
  теории. `state_icrf` применяет вращение, используемое официальными файлами
  `.ctl` (`ε = 23°26′21.41136″`, `φ = −0.05188″`; TOP2010 использует
  `21.40960″`/`−0.05028″`).
* **Единицы**: au, au/day, радианы.
* Световое время, аберрация и нутация отсутствуют: VSOP/TOP заканчиваются на
  эклиптике J2000.

## Серии, стратегии и ядра

Секция schema-6 revision-3 хранит каждый терм как

```
S·sin(φ0 + φ1·t) + C·cos(φ0 + φ1·t)
```

а элемент — это `Σ_α t^α · Σ_terms(...)`. Одна и та же пара `(φ0, φ1)`
встречается до шести раз в координатах и в нескольких степенях: измеренное
повторное использование — **7.96×** для VSOP2013 и **12.36×** для TOP2010.

Пары `(φ0, φ1)` дедуплицируются в файле: одна таблица на тело (ограничена
`1..=65 536` записями) плюс `u16`-индекс на терм. Банк — это 192-байтный
заголовок `OCTBANK3` (`bank_version = 3`, `time_unit = 1` для юлианских
тысячелетий, `bank_mode = 1` linear-shared). Термы стабильно отсортированы по
индексу аргумента; порядок таблицы и секций не меняется. 27 секций с полностью
нулевым синусом устанавливают `ZERO_S` (плоскость косинуса + `u16`-индекс,
10 B/терм); остальные 1 910 секций используют `INTERLEAVED_SC` с парами
`[S_i, C_i]` (`s_off`, `c_off = 0`) плюс `u16`-индекс, 18 B/терм. Загрузчик
читает таблицу и индексы `U16Array` zero-copy вместо их пересборки;
`tests/schema6.rs` покрывает раскладку revision-3, zero/interleaved-плоскости,
`u16`-индексы, учёт общих таблиц и побитово идентичные стратегии
`Shared`/`Dense`.

Schema 5, schema-6 revision 1 и schema-6 revision 2 — legacy-раскладки, и
`octant-planetary` их не загружает: `Planetary::from_bytes`/`File::dataset`
падают с `DataError::UnsupportedVersion` (версия формата 1/2),
`DataError::UnsupportedTermSchema` или `DataError::UnsupportedBankVersion`.
Таблица общих аргументов более 65 536 записей отклоняется парсером с
`DataError::BadSharedArgumentCount { found }`. `convert` пишет только
revision 3, поэтому legacy-контейнер нужно пересобрать перед использованием.

| теория | термов | общих аргументов | schema 5 | schema-6 rev 3 |
|---|---:|---:|---:|---:|
| `vsop2013` | 2 607 947 | 327 677 | 83.67 MB | 52.40 MB (52 402 008 B) |
| `vsop2010` | 2 525 121 | 318 609 | 81.02 MB | 50.77 MB (50 767 768 B) |
| `top2013` | 336 428 | 34 538 | 10.90 MB | 6.75 MB (6 746 248 B) |
| `top2010` | 275 738 | 22 303 | 8.96 MB | 5.46 MB (5 455 432 B) |
| **итого** | 5 745 234 | | 184.54 MB (176.0 MiB) | 115.37 MB (110.03 MiB) |

Размеры — в десятичных MB, если не указано MiB. Revision 3 примерно на 37 %
меньше schema 5 и примерно на 9 % меньше revision 2.

* `Strategy::Shared` (по умолчанию) вычисляет `sin`/`cos` один раз на каждый
  различный аргумент и собирает значение для каждого терма.
* `Strategy::Dense` вычисляет четыре последовательных терма на вызов, читая
  плоскости фаз последовательно. Это эталонный путь для тестов, и он примерно в
  3× медленнее.

`KernelKind::sin_cos` определён как полоса 0 `KernelKind::sin_cos4` для каждого
ядра (скалярный полином, AVX2+FMA четырёхполосный, платформенный/libm-fallback),
поэтому две стратегии возвращают побитово идентичные результаты. Ядро AVX2
выбирается во время выполнения (`simd`, не `force-scalar`) и иначе переходит
на переносимый полином 1-ULP; когда наибольший аргумент контейнера может
превысить `1e8` rad, вместо него используется платформенная реализация.

Порядок накопления — по секциям в локальную сумму, затем в элемент. Это не
косметика: при `|t| = 6.5` средняя долгота достигает 1.5×10⁵ rad (один ULP —
3×10⁻¹¹ rad), а сложение каждого терма в большой аккумулятор вместо этого
стоит ~7×10⁻¹⁰ rad и ~2×10⁻¹⁰ au в позиции.

### Блокировка по нескольким датам

Точки входа batch `state_batch`, `states_for_bodies_batch` и `states_batch`
обрабатывают даты блоками по четыре. При стратегии по умолчанию
`Strategy::Shared` каждый полный блок — один четырёхполосный проход: плоскости
термов `S`, `C` и `index` читаются один раз на четыре даты, плоскости фаз
читаются один раз для заполнения буфера фаз `4 × arguments`, а общее ядро
заполняет одну строку `FourDateTrig` `[sin(d0..d3), cos(d0..d3)]` на каждый
различный аргумент. Затем один проход по термам (`KernelSet::sum_terms_4dates`)
накапливает четыре даты с той же четырёхполосной группировкой по датам и
порядком свёртки `(lane0 + lane1) + (lane2 + lane3)`, что и путь одной даты.

`Strategy::Dense` и хвостовая группа менее четырёх дат используют путь одной
даты. `states_for_bodies_at`/`_with` всегда последовательны и работают по одной
дате. Результаты побитово идентичны вызовам `state()` по одной дате для той же
стратегии и ядра (тесты покрывают блоки с хвостами, повторяющиеся тела и
параллельную матрицу), поэтому точность не изменилась.

Публичные безопасные примитивы живут в `octant-series`: `FourDateTrig` (строка
с выравниванием на 64 байта, открывающая `sin()`/`cos()`),
`KernelSet::sin_cos_4dates` (четыре значения фазы на аргумент; каждая полоса
побитово совпадает с `KernelSet::sin_cos` для того же ядра) и
`KernelSet::sum_terms_4dates` (проходит плоскости `sine`/`cosine`/`index` один
раз для четырёх дат; паникует при несовпадении длин плоскостей или индексе вне
диапазона).

С `--features parallel` и как минимум `PARALLEL_MIN_DATES` (128) датами путь
`Shared` строит одну четырёхдатную таблицу `trig4` в `Workspace` вызывающего
потока (генерация фаз и четырёхдатное ядро распределяются по чанкам
аргументов) и параллелит суммы по секциям вокруг этой общей таблицы только для
чтения, а затем сворачивает секции в порядке контейнера. `Strategy::Dense`
распределяет четырёхдневные блоки напрямую по пулу rayon, каждый со своим
thread-local workspace. Оба параллельных пути остаются побитово идентичны
последовательному вычислению.

## Валидность

Окно берётся **из секций контейнера**; `Theory::validity_jd` хранит
документированный интервал в календарных годах, а `Planetary::from_bytes`
проверяет сохранённое окно против него во время выполнения (больше не только
через `debug_assert!`): неконечное или инвертированное сохранённое окно
возвращает `DataError::InvalidValidity { body_id }`, а сохранённая граница,
отстоящая от документированной более чем на **400 дней**, возвращает
`DataError::TheoryWindowMismatch { body_id }` (допуск учитывает округление
опубликованного окна теории).

| теория | планеты (календарные годы) | Плутон |
|---|---|---|
| VSOP2013, TOP2013 | −4000 … +8000 | 1500 … 3000 |
| VSOP2010, TOP2010 | −3000 … +3000 | 1500 … 3000 |

Плутон опубликован только для 1500–3000 (`VSOP2013/ephemerides/README.pdf`,
"Remark for Pluto"), поэтому каждый контейнер хранит для Плутона это более
узкое окно. Дата вне окна возвращает `OutOfRange`; clamp отсутствует.
`dataset.extrapolate()` возвращает заимствованное представление
`Extrapolating<'_>`, которое всё равно вычисляет (`state`, `state_with`,
`state_batch`, `states_batch`, `states_for_bodies_batch`, …); исходный набор
данных по-прежнему отклоняет даты вне окна, а риск несёт вызывающий.

## Точность

Против официальных сеток `.ctl` (33 комбинации тело/дата на семейство, по 11
дат, элементы + эклиптические XYZ и скорости + ICRF XYZ и скорости):

| набор | сравнено значений | худшая разность | допуск |
|---|---:|---:|---|
| официальные сетки `.ctl` (четыре теории) | 308 записей | **5.106×10⁻¹¹** | 5.198×10⁻¹¹ |
| дальнодиапазонный Чебышёв `VSOP2013_ctl.txt` | 245 векторов | **4.814×10⁻⁹ au** | 10⁻⁸ au |

Цифры `.ctl` — на точности печати эталонных файлов (десять знаков после
запятой), то есть неотличимы от точных. Дальнодиапазонная цифра — это сам
фит Чебышёва; вычисление серий гораздо точнее. Разбивка по теориям печатается
`tests/reference.rs`.

Это сравнение требует официальных файлов IMCCE, поэтому оно **не** входит в
pull-request CI. Оно запускается в еженедельном/ручном workflow
`planetary-reference`; см.
[Данные](#данные-только-для-загрузки-fetch-only-не-распространять).

Pull-request gate не требует данных: `tests/structural.rs` покрывает парсер
контейнеров, банк revision-3 и отклонение legacy-раскладок, а
`tests/reference_synthetic.rs` вычисляет контейнер schema-6 revision-3 с
фиксированными коэффициентами (четыре общих аргумента на 18 термов, все шесть
элементов и две степени времени) против ручной таблицы сумм элементов и
независимого классического решения Кеплера.

## Производительность

Абсолютные таблицы ниже измерены 2026-12-14 на AMD Ryzen 5 3500U (Zen+, 4C/8T),
release-профиль, `scaling_governor = performance`, ~2.3–3.4 GHz, loadavg 3–5 на
8 логических CPU (шумная машина — читайте отношения) на контейнерах schema-6
revision-2 с AVX2 + FMA. Измерения revision-3 (R5, та же машина, release,
`taskset`, медианы) относительно revision 2: VSOP2013 на одну дату
**−10.5 %**, batch из 4 **−12.9 %**, batch из 64 **−11.9 %**; TOP2013 в
пределах шума (±1–2 %). Сортировка термов даёт около 12–15 % на VSOP2013;
interleaved-плоскость пар добавляет 1.7–3.3 % на batch-ах; время загрузки не
изменилось в пределах шума на R5 (базовая линия до P6; см.
[P6 load-time](benchmarks.md#валидация-при-загрузке-и-перекрытие-overlap-p6-2026-12)).
Полная таблица VSOP2013/TOP2013 — в [`benchmarks.md`](benchmarks.md).

Пути одной даты (горячий путь `state` не изменён P1/P2):

| путь | ns/терм | µs на дату |
|---|---:|---:|
| VSOP2013, одно тело (Меркурий) | 3.50 | 952.8 |
| **VSOP2013, все тела (`Shared`)** | **3.69** | **9 620** |
| VSOP2013, все тела (`Dense`) | 17.24 | 44 974 |
| **TOP2013, все тела (`Shared`)** | **2.50** | **840.2** |
| TOP2013, все тела (`Dense`) | 15.03 | 5 057.9 |

### Блокировка по нескольким датам (P1)

Базовая линия VSOP2013 schema-6 revision-2, release, thin LTO, Ryzen 5 3500U,
2026-12-14; до/после добавления четырёхдатной блокировки:

| случай | до | после | ускорение |
|---|---:|---:|---:|
| Меркурий `state_batch[4]` | 3.12 ms | 1.49 ms | 2.09× |
| Меркурий `state_batch[11]` | 7.51 ms | 5.04 ms | 1.49× |
| Меркурий `state_batch[64]` | 44.3 ms | 23.4 ms | 1.90× |
| все тела `states_batch[64]` | 411.7 ms | 210.9 ms | 1.95× |
| `parallel` Меркурий `state_batch[512]` | 194.0 ms | 116.3 ms | 1.67× |
| `parallel` все тела `states_batch[512]` | 2.243 s | 1.060 s | 2.12× |

Результаты остаются побитово идентичными вызовам по датам. Текущая сборка
schema-6 revision-3 имеет худшую разность `.ctl` 5.106×10⁻¹¹ (допуск
5.198×10⁻¹¹) и худшее дальнодиапазонное значение Чебышёва 4.814×10⁻⁹ au
(допуск 10⁻⁸ au).

### Время загрузки и проверка (P2)

Эти цифры P2 — **базовая линия до P6**. Release, `taskset`, медианы, 2026-12,
измерено на контейнере VSOP2013 revision-2 (57.64 MB); время загрузки
revision-3 не изменилось в пределах шума на R5 до P6:

| путь | до | после | ускорение |
|---|---:|---:|---:|
| `Container::parse`, `Verify::Payload` | 85.5 ms | 53.0 ms | 1.61× |
| `Container::parse`, `Verify::HeaderOnly` | 51.0 ms | 18.1 ms | 2.82× |
| `open_path_with_verify(Payload)` + `dataset()` | 150.0 ms | 80.2 ms | 1.87× |
| `open_path_with_verify(HeaderOnly)` + `dataset()` | 63.0 ms | 26.9 ms | 2.34× |

Прирост даёт векторизованная проверка конечности/индексов в `octant-data`
(семантика не изменилась); `sha2` уже использует runtime SHA-NI на x86/x86-64
(1.02 GB/s против 0.15 GB/s с программным fallback, фича `asm` не включена).
`HeaderOnly` пропускает только SHA-256 payload, как описано в
[Загрузка и проверка](#загрузка-и-проверка). Горячий путь `state()` не
изменился.

P6 (параллельная валидация + overlap SHA, контейнеры schema-6 revision-3, AMD
Ryzen 5 3500U, release, `taskset`, 6 чередующихся раундов, медианы против `HEAD`
`6cbbc76`), измерено на VSOP2013:

| сценарий | до | после | ускорение |
|---|---:|---:|---:|
| `container.header` | 21.88 ms | 7.72 ms | 2.84× |
| `container.payload` | 55.12 ms | 34.19 ms | 1.61× |
| `file.header` | 30.19 ms | 14.81 ms | 2.04× |
| `file.payload` | 85.46 ms | 52.01 ms | 1.64× |

Установившийся TOP2013 улучшился с 2.77 → 1.09 ms (header) и 6.88 → 4.47 ms
(payload); один только `sha256` не изменился (`sha2 = "=0.10.9"`, SHA-NI).
Полная таблица, счётчики аллокаций и заметки о пуле потоков — в
[`benchmarks.md`](benchmarks.md#валидация-при-загрузке-и-перекрытие-overlap-p6-2026-12).
Воспроизвести измерение загрузки:

```bash
cargo test -p octant-planetary --release --test file_verify -- --ignored --nocapture
```

Воспроизвести цифры пропускной способности:

```bash
cargo bench -p octant-planetary
```

## Данные: только для загрузки (fetch-only), не распространять

Серии — данные IMCCE, и их использование подчинено условиям
(<https://www.imcce.fr/mentions-legales>). Они **не** входят в этот репозиторий,
в опубликованные крейты и ни в один релизный архив библиотеки.

```bash
scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
export OCTANT_DATA_DIR=/tmp/octant-planetary-out
# Optional explicit path; it must stay inside OCTANT_DATA_DIR:
# export OCTANT_PLANETARY_FILE=/tmp/octant-planetary-out/vsop2013.octant
```

`convert` пишет контейнеры schema-6 revision-3; флага для записи legacy-раскладки
нет. `scripts/fetch-planetary-data.sh` закрепляет каждый URL и SHA-256 и
печатает условия; `cargo xtask planetary convert` отказывается писать внутрь
репозитория. См. `NOTICE` об атрибуции.

Тесты и бенчмарки читают `OCTANT_PLANETARY_DIR` и по умолчанию используют
`/tmp/octant-planetary-out`, когда переменная не задана; направьте её на
каталог, в который вы конвертировали, если использовали другой `--out`.

### CI: без данных в запросах на слияние, официальные данные в плановом прогоне

Pull-request CI никогда не скачивает серии. Он запускает `tests/structural.rs`,
`tests/schema6.rs` и `tests/reference_synthetic.rs`: последний строит контейнер
schema-6 revision-3 с известными коэффициентами (четыре общих аргумента на 18
термов, все шесть элементов и обе степени времени), проверяет элементы против
ручной суммы, а состояние — против независимого решения Кеплера.
`tests/reference.rs` компилируется, но при отсутствии данных ничего не делает.

Сравнение с официальными `.ctl` запускается в
`.github/workflows/planetary-reference.yml`, еженедельно по расписанию и
доступно через *Run workflow*. Он загружает сырые серии и конвертирует их в
контейнеры schema-6 revision-3 в `/tmp`, затем запускает `tests/reference`
против сеток `.ctl` и дальнодиапазонных векторов Чебышёва. Ничто не
коммитится, не кешируется и не загружается, потому что условия IMCCE запрещают
распространение.

Локальный эквивалент:

```bash
scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out

# what the scheduled workflow runs
OCTANT_PLANETARY_DIR=/tmp/octant-planetary-out \
OCTANT_PLANETARY_DATA=/tmp/octant-planetary-data \
  cargo test -p octant-planetary --release --test reference -- --nocapture

# data-free pull-request suites
cargo test -p octant-planetary --test structural --test reference_synthetic --test schema6
```

Четыре имени контейнеров входят в name allowlist `DataRoot`
(`octant_data::path::ALLOWED_FILE_NAMES`), поэтому `File::open`/`open_from_env`
находят их в `OCTANT_DATA_DIR` по точному имени. Явный
`OCTANT_PLANETARY_FILE` ограничен каноническим корнем `OCTANT_DATA_DIR`:
`OCTANT_DATA_DIR` обязателен всякий раз, когда задана явная переменная (иначе
загрузчик возвращает `LoadError::DataDirRequiredForExplicitPath`), а пути вне
корня (включая абсолютные/`..`-выходы) или симлинки отклоняются с
`LoadError::PathNotAllowed` / `LoadError::SymlinkNotAllowed`. `DataRoot::new`
разрешает до 128 MiB на файл — это ресурсный лимит, а не граница безопасности —
что покрывает каждый контейнер revision-3: TOP2010/TOP2013 (5.46 и 6.75 MB),
VSOP2010 (50.77 MB) и VSOP2013 (52.40 MB). Используйте
`DataRoot::with_max_file_size`, только если хотите более строгую границу.

## Фичи

| фича | по умолчанию | эффект |
|---|---|---|
| `std` | да | поддержка `std`; требуется для `mmap`, `simd` и `parallel` |
| `mmap` | да | загрузка файла через memory mapping |
| `copy-fallback` | нет | читать файл в память вместо отображения |
| `simd` | да | скомпилировать ядро AVX2 и диспетчеризировать во время выполнения |
| `force-scalar` | нет | никогда не выбирать интринсик-ядро |
| `parallel` | нет | вычислять даты `state_batch` на пуле rayon; также включает `octant-data/parallel` (параллельная валидация и overlap SHA для контейнеров ≥ 2 MiB с ≥ 2 секциями, что покрывает все четыре планетарных контейнера) |
| `libm` | нет | `sqrt`/`atan2`/`hypot`/`powf` (и платформенное качество `sin`/`cos` за `LIMIT`) для сборок `no_std` |
| `bench-kernels` | нет | хуки межъядерных измерений (не стабильно) |

Сборкам `no_std` нужен `libm`; таблица общих аргументов использует `alloc` в
обоих режимах. Сам `octant-series` компилируется без `std` и `libm`
(переносимый fallback `sin`/`cos` до `LIMIT = 1e8`), но шимы `math.rs` этого
крейта без `libm` возвращают `NaN` для `sqrt`/`atan2`/`hypot`/`powf`, а
`lib.rs` отклоняет `no_std` без `libm` через `compile_error!` (сбой в орбитной/
frame-математике, а не в `sin`/`cos`). `force-scalar` меняет только выбор во
время выполнения, поэтому SIMD-код остаётся скомпилированным и проверяемым
линтером, пока CI упражняет переносимый путь.

## `unsafe`

Крейт — `forbid(unsafe_code)`. Ядра `sin`/`cos` и их AVX2 256-bit основная
(SSE4.1 fallback) диспетчеризация живут в `octant-series`, который владеет
единственным SIMD-модулем `unsafe` workspace (`sincos/x86.rs`). Allowlist
workspace — три файла с пятью `#[allow(unsafe_code)]`-атрибутами:
`octant-data/src/mmap.rs` (1, read-only map),
`octant-data/src/container.rs` (3, `F64Array`/`I16Array`/`U16Array::as_slice`) и
`octant-series/src/sincos/x86.rs` (1). `KernelKind` остаётся публичным
словарём и отображается на общий `KernelSet`.
