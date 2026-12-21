# Octant

Аналитические эфемериды на Rust, построенные вокруг единого
самоописывающего контейнера данных. v0.1 покрывает планетарные решения VSOP87
A–E (гелиоцентрические и барицентрические позиции плюс аналитические скорости,
AU и радианы); v0.2 добавляет лунную теорию ELP2000-82B (геоцентрические
угловые секунды/километры, эклиптика J2000); v0.3 добавляет
VSOP2013/VSOP2010 и TOP2013/TOP2010 (только fetch-only). Общие ядра
`sin`/`cos` живут в `octant-series`.

Библиотека не поставляет численные данные внутри Rust-крейтов. Данные
устанавливаются отдельно (релизный архив `octant-data-v3.tar.zst` или
вендоренное дерево во время разработки) и отображаются в память только для
чтения, проверяются по контрольной сумме и ограничиваются по пути.

## Статус

v0.1 реализует решения VSOP87 A–E: единый контейнер `.octant`, загрузчик
read-only mmap с allowlist путей и контрольными суммами, а также позиции и
аналитические скорости для девяти тел VSOP87 (включая EMB и Солнце).
Конвейер данных воспроизводим, а интеграционный набор покрывает официальный
oracle `vsop87.chk`.

v0.2 добавляет `octant-elp2000`: лунную теорию ELP2000-82B из официальных 36
файлов (37 872 терма) в том же формате контейнера schema-6 revision-3, с
калибровкой по DE200/LE200 (плоскость смещения main problem — логический ноль,
партиалы остаются сохранёнными и применяются), oracle Table H из notice, общие
ядра AVX2+FMA, переносимый путь `no_std` + `libm` и опциональный batch на
rayon.

v0.3 добавляет `octant-planetary`: аналитические теории VSOP2013/VSOP2010 и
TOP2013/TOP2010 для Меркурия..Плутона в линейном контейнере schema-6
revision-3, с вычислением общих аргументов (7.96x повторного использования в
VSOP2013), interleaved-плоскостями пар `S`/`C` или логическими нулевыми
плоскостями, общими `u16`-индексами таблиц, общими ядрами `sin`/`cos`
AVX2+FMA, поддержкой `no_std` + `libm` и опциональным batch на rayon. Данные
**только fetch-only** (условия использования IMCCE); см.
[`docs/planetary.md`](docs/planetary.md) о единицах, точности и provenance, а
[`docs/architecture.md`](docs/architecture.md) — о дизайне, и
[`docs/container.md`](docs/container.md) — о бинарном формате.
Руководство разработчика: [`docs/developers.md`](docs/developers.md).

## Рабочее пространство

| Крейт | Роль |
|---|---|
| `octant-core` | Время (`JulianDate<Tdb>`), координаты, системы отсчёта, базовые ошибки. `no_std`, без зависимостей. |
| `octant-data` | Контейнер `.octant`, `DataStore`/`DataRoot`/`MmapStore`, SHA-256, безопасность путей, опциональная валидация/overlap `parallel` для больших контейнеров. |
| `octant-series` | Общие ядра `sin`/`cos`: основной путь AVX2 256-bit (4×`f64`), fallback SSE4.1/scalar, runtime-диспетчеризация. `no_std` работает без `libm` через переносимый полином до `|x| <= 1e8`; `libm` опционален для платформенного качества `sin`/`cos` за этим пределом. Содержит единственный SIMD-модуль `unsafe` в workspace (`sincos/x86.rs`). |
| `octant-vsop87` | Семантика и вычислитель VSOP87, фичи по вариантам. |
| `octant-elp2000` | Вычислитель лунной теории ELP2000-82B (геоцентрическая J2000). |
| `octant-planetary` | Планетарные теории VSOP2013/2010 и TOP2013/2010 (гелиоцентрическая J2000). |
| `octant` | Фасад, реэкспортирующий стабильный API. |
| `octant-tests` | Межкрейтовые интеграционные тесты. |
| `xtask` | Автономный конвертер/проверщик данных (не публикуется). |

## Сборка

Инструментарий: стабильный Rust (проверено на 1.100.1), edition 2024 (см.
`rust-toolchain.toml`; MSRV 1.85). CI явно закрепляет 1.100.1.

```bash
cargo build --workspace --all-features
cargo test --workspace --all-features
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

## Данные

В checkout сгенерированные контейнеры уже присутствуют:

```bash
cargo xtask check            # VSOP87 schema-6 rev3 containers
cargo xtask elp82b check     # ELP2000-82B schema-6 rev3 container

# VSOP87 in this checkout
export OCTANT_DATA_DIR="$PWD/data/vsop87/octant"

# Moon: switch the root in this checkout (an explicit path must stay inside it).
# The flat release archive uses one OCTANT_DATA_DIR for both VSOP87 and the Moon.
export OCTANT_DATA_DIR="$PWD/data/elp82b/octant"
export OCTANT_ELP82B_FILE="$PWD/data/elp82b/octant/elp82b.octant"
```

Файлы VSOP87 — `data/vsop87/octant/vsop87a.octant` … `vsop87e.octant`
(версия формата 3, schema-6 revision-3 линейные per-term банки с `ZERO_S`;
всего 5 296 256 B); Луна — `data/elp82b/octant/elp82b.octant` (версия формата
3, schema-6 revision 3: 3 multi-argument + 33 линейные секции, 37 872 терма,
1 134 976 B).

Планетарные данные **не вендорятся** (условия использования IMCCE). Загрузите
и сконвертируйте их во временный каталог:

```bash
scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
cargo xtask planetary check   --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
export OCTANT_DATA_DIR=/tmp/octant-planetary-out
# Optional explicit path, confined to OCTANT_DATA_DIR:
export OCTANT_PLANETARY_FILE=/tmp/octant-planetary-out/vsop2013.octant
```

Луна читается из `data/elp82b/octant/elp82b.octant`; укажите `OCTANT_DATA_DIR`
на его каталог или держите контейнеры вместе (как в релизном архиве). Явный
`OCTANT_ELP82B_FILE` должен лежать внутри `OCTANT_DATA_DIR`; без
`OCTANT_DATA_DIR` загрузчик возвращает `LoadError::DataDirRequiredForExplicitPath`,
а пути с выходом за корень (абсолютные/`..`/симлинки) отклоняются с
`PathNotAllowed` или `SymlinkNotAllowed`.

Чтобы установить релизный архив:

```bash
mkdir -p "$HOME/.local/share/octant"
tar --zstd -xf octant-data-v3.tar.zst -C "$HOME/.local/share/octant"
(cd "$HOME/.local/share/octant" && sha256sum -c SHA256SUMS)
export OCTANT_DATA_DIR="$HOME/.local/share/octant"
```

Текущий архив — 2 973 500 байт с SHA-256
`5f5218991eb01e257bbf9d77efca1d92d7a3c879c403db9aad895e15948a8f98`; суффикс
`v3` — это `format_version` контейнера. Его 13 файлов в сумме содержат
6 684 654 байт payload.

Архив содержит 13 файлов: шесть контейнеров (`vsop87a.octant` …
`vsop87e.octant`, `elp82b.octant`; все `format_version = 3`,
`term_schema = 6`, `bank_version = 3`), два манифеста теорий
(`manifest-vsop87.toml`, `manifest-elp82b.toml`), объединённый индекс
`manifest.toml`, `NOTICE`, оба файла `PROVENANCE` и `SHA256SUMS`. Он никогда
не содержит данных VSOP2013/VSOP2010/TOP2013/TOP2010.

`OCTANT_DATA_DIR` должен содержать `vsop87a.octant` … `vsop87e.octant`;
добавьте туда `elp82b.octant` (и, если вы их сконвертировали, планетарные
контейнеры) для Луны. Манифесты — это provenance и вспомогательные средства
инспекции; библиотека не читает их во время выполнения. Явные пути для
вариантов (`OCTANT_VSOP87A_FILE` … `E`, `OCTANT_ELP82B_FILE`,
`OCTANT_PLANETARY_FILE`) также принимаются, но только внутри канонического
корня `OCTANT_DATA_DIR`: `OCTANT_DATA_DIR` обязателен всякий раз, когда задан
такой путь (иначе `LoadError::DataDirRequiredForExplicitPath`), а выходы за
корень/симлинки отклоняются с `PathNotAllowed`/`SymlinkNotAllowed`. Неявного
поиска и сетевого доступа нет.

Перегенерировать и проверить данные (требуются вендоренные сырые файлы):

```bash
cargo xtask convert          # writes schema-6 rev3 data/vsop87/octant/
cargo xtask elp82b convert   # writes data/elp82b/octant/
cargo xtask check            # VSOP87 hashes + byte-for-byte reproducibility
cargo xtask elp82b check     # ELP2000-82B hashes + reproducibility
./scripts/package-data.sh    # builds and verifies dist/octant-data-v3.tar.zst
./scripts/verify-data.sh     # independent archive audit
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
Экстраполяция явная и включается отдельно: все три семейства теорий
предоставляют `validity(...) -> Option<(f64, f64)>` (JD, TDB; планетарная
принимает тело) и `extrapolate() -> Extrapolating<'_>` — заимствованное
представление, которое пропускает проверку диапазона:

```rust
let state = dataset.extrapolate().state(Body::Earth, time);
```

Пакетное вычисление заполняет предоставленные вызывающим срезы и ничего не
аллоцирует:

```rust
// Many epochs of one body (four per pass on AVX2).
let times: Vec<JulianDate<Tdb>> = /* ... */;
let mut states = vec![dataset.state(Body::Earth, times[0])?; times.len()];
dataset.states_into(Body::Earth, &times, &mut states)?;

// Many bodies at one epoch; with `parallel` this uses the rayon pool.
let bodies = Body::ALL;
let mut states = vec![dataset.state(bodies[0], time)?; bodies.len()];
dataset.states_for_bodies_into(&bodies, time, &mut states)?;
```

Луна использует тот же загрузчик и формат контейнера:

```rust
use octant::elp2000::File;

let file = File::open_from_env()?; // OCTANT_ELP82B_FILE or OCTANT_DATA_DIR
let moon = file.dataset()?;
let lunar = moon.state(JulianDate::<Tdb>::J2000)?;
println!(
    "longitude = {:.6} arcsec, distance = {:.6} km",
    lunar.longitude_arcsec, lunar.distance_km
);
```

По умолчанию `File::dataset()` один раз на дескриптор проверяет SHA-256
payload во всех трёх загрузчиках (`octant-vsop87`, `octant-elp2000`,
`octant-planetary`). С фичей `parallel` (по умолчанию в фасаде `octant`) и
контейнерами не менее 2 MiB и не менее 2 секций — то есть планетарными —
`octant-data` валидирует секции на пуле rayon и перекрывает SHA-256 payload со
структурной валидацией, сохраняя тот же порядок и приоритет ошибок
(структурные ошибки раньше `ChecksumMismatch`). Для доверенного неизменяемого
каталога данных конструкторы `File::*_with_verify(..., Verify::HeaderOnly)` —
это явный opt-in быстрого запуска: они по-прежнему выполняют полный
структурный разбор, ограничение путей и проверки mmap/`stat`, но **пропускают
контрольную сумму payload** (`File::payload_verified()` остаётся `false`;
вызовите `File::verify_payload()` позже, чтобы вычислить хеш и закешировать
результат). По умолчанию используется `Verify::Payload`.

VSOP2013/VSOP2010/TOP2013/TOP2010 используют `octant-planetary` с
`OCTANT_PLANETARY_FILE` внутри `OCTANT_DATA_DIR` (только fetch-only, см.
выше) или путь по встроенному имени через `OCTANT_DATA_DIR`.

Смешанные планетарные и лунные системы используют `octant::system` (фича
`system`, по умолчанию): один вызов вычисляет список целей по нескольким
теориям в матрицу с порядком «дата — основной».

```rust
use octant::JulianDate;
use octant::planetary::{Body, Theory};
use octant::system::{Parallelism, System, Target};

// Datasets opened as in the examples above: VSOP2013, TOP2013 and ELP2000-82B.
let system = System::new()
    .with_planetary(&vsop2013)
    .with_planetary(&top2013)
    .with_moon(&moon);

let targets = [
    Target::planet(Theory::Vsop2013, Body::Mars),
    Target::planet(Theory::Top2013, Body::Neptune),
    Target::moon(),
];
let dates = [JulianDate::J2000];
let batch = system.states_batch_vec(&targets, &dates, Parallelism::Auto)?;
// batch.get(date, target), or the flat batch.as_slice()[date * targets.len() + target]
let mars_au = batch.get(0, 0).and_then(|state| state.to_cartesian_au());
```

`System::with_planetary` регистрирует набор данных под его собственным
`Planetary::theory()`, поэтому контейнер не может разойтись с маршрутизацией
целей. `SystemBatch` владеет матрицей с порядком «дата — основной» и
индексирует её через `get(date, target)`; `SystemState::units()` сообщает,
находится ли слот в au или в угловых секундах/километрах, а
`SystemState::to_cartesian_au()` нормализует оба (Луну через точный
`octant::AU_KM`).

`Parallelism::{Auto, Sequential, Dates, Targets, Both}` распределяет работу по
rayon, когда включена фича `parallel` и есть хотя бы две даты, цели или пары;
`Sequential` — детерминированный однопоточный эталон (и то, что `Auto`
выбирает для вызова `1 x 1`), а `Dates` группирует цели по теории, чтобы одно
общее рабочее пространство обслуживало каждый контейнер. См.
[`docs/system.md`](docs/system.md) о раскладке, единицах, ошибках и правилах
атомарности.

## Производительность

Вычислитель выбирает ядро один раз на набор данных. **AVX2 256-bit
(4×`f64`) — основной SIMD-путь**, и `Strategy::Avx2` выбирается первым, когда
CPU поддерживает AVX2+FMA. SSE4.1 (2 полосы) и переносимое скалярное ядро —
fallback для CPU без AVX2, для сборок `force-scalar` и для аргументов за
пределом полиномиального сокращения (они идут эталонным путём: платформенные
`sin`/`cos`, `libm` при включении или переносимый fallback без `std`/`libm`).

Базовые замеры schema-6 revision-2 на AMD Ryzen 5 3500U (Zen+), release-профиль,
`scaling_governor = performance`, ~2.3–3.4 ГГц, loadavg 3–5 на 8 логических
CPU, декабрь 2026. Машина шумная, поэтому смотрите на отношения:

| Случай | Было | Сейчас | Ускорение |
|---|---:|---:|---:|
| VSOP87A Земля, `state` | 20.88 µs | 15.09 µs | 1.38× |
| ELP2000 `state` | 168.0 µs | 143.2 µs | 1.17× |
| Планетарный Меркурий, `state_with` | 938.9 µs | 725.7 µs | 1.29× |
| Планетарный Меркурий, `state_batch[1]` | 1209.7 µs | 725.1 µs | 1.67× |
| System 1 дата, `Sequential` | 3.476 ms | 2.072 ms | 1.68× |
| System 1 дата, `Auto` | 2.011 ms | 1.955 ms | ~1.03× (в пределах шума) |
| System 64 даты, `Auto` | 82.59 ms | 73.63 ms | 1.12× |
| System 1000 дат, `Auto` | 1.332 s | 1.127 s | 1.18× |

Schema-6 revision-3 (interleaved/zero-плоскости, `u16`-индексы, отсортированные
планетарные термы) против revision 2, измерено на той же машине в release-режиме
с закреплением через `taskset`, медианы (R5): VSOP2013 на одну дату
**−10.5 %**, batch из 4 **−12.9 %**, batch из 64 **−11.9 %**; TOP2013 остаётся
в пределах шума (±1–2 %). Только сортировка термов даёт около 12–15 % на
VSOP2013, а interleaved-плоскость пар добавляет 1.7–3.3 % на batch-ах; время
загрузки на R5 не изменилось в пределах шума (базовая линия до P6).

P6 (параллельная валидация больших контейнеров и overlap SHA payload в
`octant-data`, `HEAD 6cbbc76`, та же машина, release, `taskset`, шесть
чередующихся раундов, медианы) ускоряет пути загрузки планетарных данных:
VSOP2013 `File::dataset` payload 85.46 → **52.01 ms** (1.64×), только заголовок
30.19 → **14.81 ms** (2.04×), только валидация контейнера 21.88 → **7.72 ms**
(2.84×). VSOP2010/TOP2013/TOP2010 также превышают порог 2 MiB; небольшие
контейнеры VSOP87 и ELP82B остаются на последовательном пути без аллокаций в
пределах шума. См.
[`docs/benchmarks.md`](docs/benchmarks.md#валидация-при-загрузке-и-перекрытие-overlap-p6-2026-12).

Точность текущей сборки: официальный oracle `vsop87.chk` проходит все 420
записей A–E, эталонная сетка планетарных `.ctl` имеет худшую разность
5.106×10⁻¹¹ при допуске 5.198×10⁻¹¹ (векторы Чебышёва дальнего диапазона
4.814×10⁻⁹ au при 10⁻⁸ au), а ELP2000-82B совпадает с Table H из notice в
пределах 5.241×10⁻⁶ km (допуск 10⁻⁵ km).

Более ранняя базовая линия v0.1 ниже измерена на том же ноутбуке с
`scaling_governor = conservative` (макс. 2.1 ГГц, 1.1–1.5 ГГц во время
прогонов), поэтому её абсолютные числа не сравнимы напрямую с таблицей выше:

| Случай | Было | Стало |
|---|---|---|
| Земля, `state` в J2000 | 195 µs | 32 µs (6.2×) |
| Сатурн, `state` в J2000 | 419 µs | 65 µs (6.5×) |
| 9 тел, batch, последовательно | ~2.0 ms | 376 µs (5.3×) |
| 9 тел, batch, `parallel` | — | 128 µs (15.6×) |

Переносимое ядро само по себе в 2.2× быстрее предыдущей реализации без
какого-либо `unsafe`. См. [`docs/benchmarks.md`](docs/benchmarks.md) о полных
таблицах, сравнении ядер, performance gate и бюджете точности.

Фичи, влияющие на производительность: `simd` (по умолчанию), `force-scalar`
(никогда не использовать SIMD, для CI и отладки), `parallel` (`rayon` для
`states_for_bodies_into` и параллельной валидации/overlap SHA в `octant-data`
для контейнеров ≥ 2 MiB с ≥ 2 секциями; по умолчанию в фасаде `octant`,
включается отдельно в каждом крейте). Сами ядра `sin`/`cos` живут в
`octant-series`, который разделяют VSOP87, ELP2000 и планетарные теории.

Workspace сводит `unsafe` к трём документированным файлам (пять
`#[allow(unsafe_code)]`-атрибутов): `octant-data/src/mmap.rs` (read-only
отображение памяти, один allow), `octant-data/src/container.rs` (проверяемые
zero-copy-хелперы `F64Array`/`I16Array`/`U16Array::as_slice`, три allow) и
`octant-series/src/sincos/x86.rs` (первичное ядро AVX2 и его fallback SSE4.1,
один allow). `octant-data` и `octant-series` используют
`#![deny(unsafe_code)]` только с этими исключениями; все остальные крейты —
`#![forbid(unsafe_code)]`.

Для целей `no_std` передавайте байты контейнера напрямую:

```toml
octant = { version = "0.1", default-features = false, features = ["vsop87a"] }
```

```rust
let dataset = octant::vsop87::a::Dataset::from_bytes(&FLASH_DATA)?;
```

`octant-series` и `octant-vsop87` больше не требуют `libm` в `no_std`: без
`std` или `libm` эталонное ядро переходит на переносимый полином, точный до
`LIMIT = 1e8` rad (поставляемая граница аргумента VSOP87 — ~2.8e6). Добавьте
`libm` для платформенного качества `sin`/`cos` за этим пределом.
`octant-elp2000` и `octant-planetary` по-прежнему требуют `libm` в `no_std`:
их шимы `math.rs` нуждаются в `sqrt`/`atan2`, а планетарный крейт также в
`hypot`/`powf`; оба выдают `compile_error!` без `std`/`libm`.

См. [`docs/data.md`](docs/data.md) о конвейере данных, правилах валидации,
контрольных суммах и runtime-модели безопасности, а
[`docs/benchmarks.md`](docs/benchmarks.md) — о производительности.

## Атрибуция данных и лицензирование

Исходный код — `MIT OR Apache-2.0`. Данные VSOP87 и ELP2000-82B
рассматриваются как общественное достояние с атрибуцией Bretagnon & Francou
(1988) и Chapront-Touzé & Chapront (1983, 1988) соответственно и
распространяются IMCCE; они **не** перелицензируются под лицензии кода.
VSOP2013/VSOP2010 и TOP2013/TOP2010 доступны только fetch-only и этим проектом
не распространяются.

Прочитайте [`NOTICE`](NOTICE), [`docs/licenses.md`](docs/licenses.md) и оба
файла [`data/vsop87/PROVENANCE.md`](data/vsop87/PROVENANCE.md) и
[`data/elp82b/PROVENANCE.md`](data/elp82b/PROVENANCE.md) перед
распространением данных.
