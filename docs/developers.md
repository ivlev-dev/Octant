# Octant — руководство разработчика

Этот документ для тех, кто использует библиотеку в приложении или расширяет её.
Он описывает быстрый старт, контракт данных, единицы и системы координат,
ошибки, батч-API, многопоточность, производительность и инварианты безопасности.
Детали формата и дизайна — в [`architecture.md`](architecture.md),
[`container.md`](container.md), [`data.md`](data.md), [`benchmarks.md`](benchmarks.md),
[`system.md`](system.md), [`elp2000.md`](elp2000.md), [`elpmpp02.md`](elpmpp02.md),
[`planetary.md`](planetary.md), [`numerical-sources.md`](numerical-sources.md),
[`astronomy.md`](astronomy.md), [`observer.md`](observer.md),
[`stars.md`](stars.md), [`events.md`](events.md),
[`pck.md`](pck.md),
[`small-bodies.md`](small-bodies.md), [`licenses.md`](licenses.md),
[`design/time-frames.md`](design/time-frames.md),
[`design/star-catalog.md`](design/star-catalog.md),
[`design/events.md`](design/events.md),
[`design/v6-small-bodies.md`](design/v6-small-bodies.md),
[`design/security-astronomy.md`](design/security-astronomy.md),
[`../THREAT_MODEL.md`](../THREAT_MODEL.md) и
[`../SECURITY.md`](../SECURITY.md). Сгенерированная документация API доступна
локально через `cargo doc --workspace --no-deps --all-features --open`.

## 1. Быстрый старт

Данные не входят в Rust-крейты. В рабочей копии контейнеры уже лежат в `data/`:

```bash
# VSOP87 и ELP2000-82B (universal v6, OCTBANK5 / term_schema 9, chunked SHA-256)
cargo xtask check
cargo xtask elp82b check

export OCTANT_DATA_DIR="$PWD/data/vsop87/octant"   # vsop87a..e.octant
# Луна: либо отдельный root, либо общий каталог релизного архива:
export OCTANT_DATA_DIR="$PWD/data/elp82b/octant"   # elp82b.octant
export OCTANT_ELP82B_FILE="$PWD/data/elp82b/octant/elp82b.octant"

# Планетарные теории VSOP2013/VSOP2010/TOP2013/TOP2010 — только fetch-only:
scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
export OCTANT_DATA_DIR=/tmp/octant-planetary-out

# ELP/MPP02 (Луна, fetch-only, варианты LLR/DE405):
scripts/fetch-elpmpp02.sh --dest "$HOME/.cache/elpmpp02"
cargo xtask elpmpp02 convert --raw "$HOME/.cache/elpmpp02" \
    --out "$HOME/.cache/elpmpp02-converted" --variant all
export OCTANT_DATA_DIR="$HOME/.cache/elpmpp02-converted"
export OCTANT_ELPMPP02_FILE="$HOME/.cache/elpmpp02-converted/elpmpp02-llr.octant"

# INPOP21a / EPM2021 / EPM2021H (численные SPK, fetch-only, через xtask spk convert):
scripts/convert-numerical-sources.sh --inpop21a --span 100
scripts/convert-numerical-sources.sh --epm2021
# EPM2021H (~10.9 GiB): scripts/convert-numerical-sources.sh --epm2021h --no-fetch

# Время, системы отсчёта, звёзды, события, видимые места и наблюдатель
# (опциональные фичи фасада time/frames/frames-iau2000a/apparent/observer/events):
cargo test -p octant-time -p octant-frames -p octant-stars \
    -p octant-events -p octant-apparent -p octant-observer --all-features --locked
cargo xtask erfa check

# Звёздный каталог Hipparcos-2/Gaia — только fetch-only вне репозитория:
scripts/fetch-star-catalog.sh --dest "$HOME/.cache/octant-stars" \
    --hipparcos --accept-license
cargo xtask stars convert \
    --hipparcos "$HOME/.cache/octant-stars/hipparcos2/hip2.dat" \
    --provenance "$HOME/.cache/octant-stars/manifest.json" \
    --out "$HOME/.cache/octant-stars/stars.octant"
cargo xtask stars check --in "$HOME/.cache/octant-stars/stars.octant"
# План без сети: scripts/fetch-star-catalog.sh --dry-run --hipparcos

# EOP/leap-данные IERS — только fetch-only вне репозитория (не в git/архиве):
scripts/fetch-iers-eop.sh --dest "$HOME/.cache/octant-iers" \
    --kind all --accept-license
# План без сети: scripts/fetch-iers-eop.sh --dry-run --kind c04

# Лунная PCK-ориентация (только fetch-only данные; фича фасада pck):
scripts/fetch-lunar-pck.sh --dest "$HOME/.cache/octant-pck" \
    --source epm --accept-license
cargo xtask pck convert \
    --in "$HOME/.cache/octant-pck/moonlibr_epm2021.bpc" \
    --tf "$HOME/.cache/octant-pck/moonlibr_epm2021.tf" \
    --source-manifest "$HOME/.cache/octant-pck/manifest.json" \
    --body 301 --out "$HOME/.cache/octant-pck/lunar.octant"
cargo xtask pck check --in "$HOME/.cache/octant-pck/lunar.octant" --inspect
export OCTANT_DATA_DIR="$HOME/.cache/octant-pck"
export OCTANT_PCK_FILE="$HOME/.cache/octant-pck/lunar.octant"
```

В релизном архиве `octant-data-v6.tar.zst` все шесть базовых контейнеров лежат
плоско, поэтому один `OCTANT_DATA_DIR` обслуживает и VSOP87, и Луну:

```bash
mkdir -p "$HOME/.local/share/octant"
tar --zstd -xf octant-data-v6.tar.zst -C "$HOME/.local/share/octant"
(cd "$HOME/.local/share/octant" && sha256sum -c SHA256SUMS)
export OCTANT_DATA_DIR="$HOME/.local/share/octant"
```

### VSOP87 A–E

```rust
use octant::vsop87::a::{Body, File};
use octant::{JulianDate, Tdb};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // File::open_from_env() читает OCTANT_VSOP87A_FILE или
    // OCTANT_DATA_DIR/vsop87a.octant.
    let file = File::open_from_env()?;
    let dataset = file.dataset()?; // проверяет chunked SHA-256 (chunk table + root) и структуру
    let state = dataset.state(Body::Earth, JulianDate::<Tdb>::J2000)?;
    println!(
        "x = {:.9} AU, vx = {:.12} AU/day",
        state.position.x, state.velocity.x
    );
    Ok(())
}
```

Другие варианты: `octant::vsop87::{b,c,d,e}`; у каждого свой `Body`, `Dataset`,
`File` и константы `FRAME`, `COORDINATES`, `FILE_NAME`, `THEORY_ID`.

### ELP2000-82B (Луна)

```rust
use octant::elp2000::File;
use octant::{JulianDate, Tdb};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // OCTANT_ELP82B_FILE или OCTANT_DATA_DIR/elp82b.octant.
    let file = File::open_from_env()?;
    let moon = file.dataset()?;
    let spherical = moon.state(JulianDate::<Tdb>::J2000)?;
    let cartesian = moon.state_cartesian(JulianDate::<Tdb>::J2000)?;
    println!(
        "λ = {:.6}\", r = {:.3} km, X = {:.3} km",
        spherical.longitude_arcsec, spherical.distance_km, cartesian.x_km
    );
    Ok(())
}
```

### ELP/MPP02 (Луна, опциональный апгрейд ELP2000)

Крейт `octant-elpmpp02` (фича фасада `elpmpp02`, **не** включена по умолчанию;
реэкспорт `octant::elpmpp02`). Данные доступны только через загрузку (нет
явной открытой лицензии на коэффициенты IMCCE/SYRTE; не вендорить и не
включать в архив).

```rust
use octant::elpmpp02::{File, Variant};
use octant::{JulianDate, Tdb};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // OCTANT_ELPMPP02_FILE или OCTANT_DATA_DIR/<variant file>.
    let file = File::open_from_env_variant(Variant::Llr)?; // elpmpp02-llr.octant
    let moon = file.dataset()?;
    let spherical = moon.state(JulianDate::<Tdb>::J2000)?;
    let cartesian = moon.state_cartesian(JulianDate::<Tdb>::J2000)?;
    println!(
        "λ = {:.6}\", r = {:.3} km, X' = {:.3} km/day",
        spherical.longitude_arcsec, spherical.distance_km, cartesian.vx_km_per_day
    );
    Ok(())
}
```

Единицы/система те же, что у ELP2000 (геоцентрическая средняя эклиптика
J2000, угл. сек/км, угл. сек/сутки, км/сутки, TDB). `Variant::{Llr, De405}`
(`param_set = 2/3`), `validity() -> Option<(f64, f64)>` (консервативное окно
J2000 ± 4000 лет: JD 990 545…3 912 545), `extrapolate()`, `state_batch`
(`parallel`, бит-идентичен `state`), `File` с `Verify::Payload/HeaderOnly`,
`OCTANT_ELPMPP02_FILE` внутри `OCTANT_DATA_DIR`. Фазы секций раскладываются в
пять полиномиальных плоскостей `t^0..t^4` при загрузке (`Elpmpp02` хранит их
в `Cow`, `File::dataset` кэширует блок и `ArgumentBound` в `OnceLock`), поэтому
`state`/`state_batch` не аллоцируют, а повторный `File::dataset` — 0
аллокаций. Подробности, формат v6 (14 секций, 35 901 терм,
`arg_set = 2`), скрипты, точность, производительность и лицензия —
[`elpmpp02.md`](elpmpp02.md).
Не входит в `octant::system` и в оракулы `octant-tests`.

### Планетарные теории

```rust
use octant::planetary::{Body, File, Theory, Workspace};
use octant::{JulianDate, Tdb};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // OCTANT_PLANETARY_FILE (если задан) или
    // OCTANT_DATA_DIR/<theory>.octant.
    let file = File::open_from_env(Theory::Vsop2013)?;
    let dataset = file.dataset()?;
    let state = dataset.state(Body::Mars, JulianDate::<Tdb>::J2000)?;

    // Workspace переиспользуется в цикле; на no_std это обязательный путь
    // для оценки без аллокаций.
    let mut workspace = Workspace::new();
    let _ = dataset.state_with(Body::Mars, JulianDate::<Tdb>::J2000, &mut workspace)?;
    println!("Mars x = {:.9} AU", state.position.x);
    Ok(())
}
```

Важно: если `OCTANT_PLANETARY_FILE` установлен, он имеет приоритет над
аргументом `Theory` в `File::open_from_env`; фактическую теорию контейнера
проверяйте через `dataset.theory()`. При работе с несколькими контейнерами
удобнее открывать их по имени через `File::open(&root, theory)`.

### JPL DE (численные эфемериды, `octant::jpl`)

```rust
use octant::jpl::{Body, File};
use octant::JulianDate;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Cargo: features = ["jpl"]. OCTANT_SPK_FILE, затем OCTANT_JPL_FILE
    // (внутри OCTANT_DATA_DIR), иначе OCTANT_DATA_DIR/jpl_de.octant.
    let file = File::open_from_env()?;
    let ephemeris = file.ephemeris()?;
    let earth = ephemeris.state(Body::Earth, JulianDate::J2000)?;       // AU, AU/day
    let moon_geo = ephemeris.state_geo(Body::Moon, JulianDate::J2000)?; // Moon - Earth
    let mars_km = ephemeris.state_helio_km(Body::Mars, JulianDate::J2000)?; // km, km/s
    let et = 0.0; // TDB-секунды от J2000 — без потери точности JD
    let _ = ephemeris.state_km_et(Body::Mercury, et)?;
    println!("Earth x = {:.9} AU, Moon x = {:.9} AU", earth.position.x, moon_geo.position.x);
    let _ = mars_km;
    Ok(())
}
```

`state`/`state_helio`/`state_geo` — геометрические **экваториальные
ICRF/J2000** состояния (не эклиптика аналитических теорий; без светового
времени/аберрации/нутации). `Body::Jupiter`…`Pluto` в DE440s/DE440/DE441 —
барицентры (планетных сегментов 599…999 в этих ядрах нет);
`Earth = EMB + (Earth - EMB)`, `Moon = EMB + (Moon - EMB)`, гелио/гео
вычитают Sun/Earth. Контейнеры доступны только через загрузку
(`docs/jpl.md`), `format_version = 6` (чанковый SHA-256: бит 2 флага
заголовка, `required_features = 0`, `chunk_table_offset` в байтах 120..128,
таблица 32-байтных дайджестов 4-MiB чанков, корень `OCTANT-V6-CHUNKED-SHA256`
в `payload_sha256`), `theory_id = 12`, `term_schema = 9`, численный банк
`OCTNUM5` (`bank_version = 5`, раскладка банка не изменилась, поля
`ext_off`/`ext_len`/`required_features`); формат банка —
[`container.md`](container.md#4-численный-банк-octnum5-bank_kind--2).
v1..v5 отклоняются как `UnsupportedVersion { found, supported: 6 }`; v5-ридера,
`rewrap-v5` и `rewrap-v6` нет — старые контейнеры пересобираются из исходных
SPK. Локальные кэши эпохи v5 (`~/.cache/jpl-converted-v5`,
`~/.cache/v5-planetary`) v6-парсером не читаются; новые конвертации пишут v6.
SPK type 21 хранится в encoding 5 (MDA, `MAXDIM` 15..=25, компактный шаг
`DLSIZE*8`); Horizons SPK малых тел загружается `scripts/fetch-horizons-spk.sh`
и конвертируется с `--source-manifest` (см. [`small-bodies.md`](small-bodies.md)).
В фиксированных кодировках 1/3/5 (`ChebUniformFixed`, `ChebVelocity`, `MDA`)
писатель хранит компактные записи с `record_stride == payload` (кратно 8, без
заполнения на запись); области заголовка/дескрипторов/плоскостей,
`data_off`/`time_tags_off`/`aux_off` и конец банка остаются выровненными по
64 байтам. Устаревшие 64-байтовые дополненные записи всё ещё принимаются,
если хвост `[payload..record_stride)` каждой записи нулевой;
SIMD/zero-copy не требуют 64-байтового выравнивания записи (достаточно
кратности 8). Экстраполяции нет: вне покрытия `EvalError::OutOfRange`; батч
(`state_batch`/`states_into`) валидирует длину и все даты до записи.
`octant-spk` — универсальный читатель (произвольные `Target`/`Center`,
7 кодировок, граф); у фасада `octant` опциональные фичи `spk` и `jpl` (обе
выключены по умолчанию).

Для численного читателя (`octant-spk`/`octant-jpl`):

- `Workspace` (`Copy`, без аллокаций, **2880 Б**; ранее 2856 Б) кэширует
  разрешённую топологию пути/`FastPathCache`, последний tabular-bracket, план
  Hermite (обратные знаменатели) и Newton-коэффициенты, MDA-bracket,
  разобранную MDA-запись и дескриптор записи `ChebTable` (`ChebTableCache`).
  В горячих циклах передавайте один `Workspace` в `*_with`-методы;
  методы без `_with` создают временный workspace на вызов. Холодный разовый
  Tabular без `Workspace` — ~1.45× к baseline `a8f1cbf`, с `Workspace` — ~8×.
- Граф путей предвычисляется для small-graph (all-pairs ≤ 64 узла; для больших
  контейнеров — direct-edge fallback), batch/`states_many` идут быстрыми
  путями без BFS и повторной валидации; запросы `states_many` группируются по
  `(target, center)` (до 8 групп по 4 даты, без heap); uniform Chebyshev
  использует zero-copy `ChebFast` и O(1) индекс записи; кодировка 3
  `ChebVelocity` (SPK type 20) — `ChebVelocityFast` (непрерывный срез
  коэффициентов, O(1) индекс, `chbigr3` на 3 компоненты, бит-в-бит);
  `EquinoctialFast` предвычисляет константы type 17. `Tabular` использует
  3-компонентные ядра (`lgresp3`/`lgrint3`/`hrmesp3`/`hrmint3` и
  `*_planned3`), const-generic стековые буферы (окно ≤ 8) и contiguous-срезы;
  plan-путь type 18 применяет кэшированный `1/denom` (последние биты
  отличаются, тесты допусков проходят). MDA пишет результат прямо в
  `Workspace`; `ChebTable` считает 3-компонентные value+derivative за проход.
  Загрузка `Ephemeris::from_bytes` — 5–6 аллокаций (DE440s/INPOP/EPM; было
  43/43/60; `File` 46 → 9) за счёт точных ёмкостей `Vec` и плоского BFS без
  `Vec<Vec>`.
- `File::ephemeris()` парсит и валидирует контейнер **один раз**
  (`Ephemeris::from_container`), кэшируя успешный `Ok` в `OnceLock` (ошибка
  `Container::parse` из этого пути не кэшируется; кэшированный `Err` возможна
  после `verify_payload()`); в `Payload`-режиме двойного парса больше нет,
  повторный вызов при `Ok` переиспользует digest и проходит структурный
  разбор. Для аналитических теорий `File::dataset()` аналогично кэширует
  `Ok`/`Err` в `OnceLock` (см. §4).
- Численные банки в параллельном пути контейнера дополнительно валидируются
  чанками, если секций меньше `2 × threads` (см. «Параллельная валидация»
  ниже).

### Лунная PCK-ориентация (`octant-pck`, `xtask pck`, фича `pck`)

Крейт `octant-pck` (`#![cfg_attr(not(feature = "std"), no_std)]`,
`forbid(unsafe_code)`, `deny(missing_docs)`) читает `OCTAUX1`
(`aux_kind = 3`, `aux_schema = 1`, payload `OCTPCK1`) из v6-контейнера.
Фичи: `default = ["std", "mmap"]`, `std`, `mmap`, `copy-fallback`; без
`std` доступны `Pck::from_bytes`/`from_store`, с `std`+`mmap`/`copy-fallback`
— `File` (`lunar.octant`, `OCTANT_PCK_FILE`, алиас
`OCTANT_LUNAR_PCK_FILE`, `Verify::Payload` по умолчанию, `verify_payload()`).
Фасадная фича `pck` (выключена по умолчанию) подразумевает `frames` и `time`
и реэкспортирует `octant_pck` как `octant::pck`.

```rust
use octant::pck::{LunarOrientation, Pck};
use octant::time::{Epoch, Tdb};

// Cargo: features = ["pck"]; данные — сконвертированный lunar.octant.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read("/tmp/octant-pck/lunar.octant")?;
    let pck = Pck::from_bytes(&bytes)?; // проверяет chunked SHA-256 и OCTAUX1/OCTPCK1
    let frame = pck.frame(301, 1_800_304).ok_or("нет лунного кадра")?;
    let lunar = LunarOrientation::from_bytes(&bytes)?;
    let orientation = lunar.orientation(Epoch::<Tdb>::J2000)?;
    println!(
        "class={} records={} phi={:.9} R00={:.9}",
        frame.frame_class_id,
        frame.records,
        orientation.angles[0],
        orientation.rotation.matrix.rows()[0][0]
    );
    let icrs = lunar.rotation_from_icrs(Epoch::<Tdb>::J2000)?; // frame bias ~20 mas
    println!("icrs R00={:.9}", icrs.matrix.rows()[0][0]);
    Ok(())
}
```

Команды и проверки:

```bash
scripts/fetch-lunar-pck.sh --dest "$HOME/.cache/octant-pck" \
    --source epm|inpop|naif|all --accept-license
cargo xtask pck inspect "$HOME/.cache/octant-pck/moonlibr_epm2021.bpc" \
    --tf "$HOME/.cache/octant-pck/moonlibr_epm2021.tf" --body 301
cargo xtask pck convert --in ... --out "$HOME/.cache/octant-pck/lunar.octant" \
    [--tf ...] [--source-manifest ...] --body 301
cargo xtask pck check --in "$HOME/.cache/octant-pck/lunar.octant" --inspect
cargo xtask pck check --in "$HOME/.cache/octant-pck/moon_pa_de421_1900-2050.bpc"
cargo test -p octant-data -p octant-pck --all-features
cargo test --manifest-path xtask/Cargo.toml pck
cargo check -p octant-pck --no-default-features
cargo check -p octant --no-default-features --features pck
```

`.bpc/.tf` и сконвертированные `.octant` не коммитятся; `scripts/fetch-lunar-pck.sh`
пишет только в кэш вне репозитория, `--accept-license` обязателен,
EPM2021H/m1000 `.bpc` не загружаются. Реальные данные — env-gated:
`OCTANT_EPM_BPC`/`OCTANT_INPOP_BPC`/`OCTANT_NAIF_BPC` (сырые `.bpc` для
`xtask`), `OCTANT_LUNAR_PCK` (сконвертированный `.octant` для `octant-pck`).
Подробно — [`pck.md`](pck.md).

### Внешние численные источники (INPOP21a, EPM2021, EPM2021H)

Отдельного крейта/API нет: используются `octant-spk`/`octant-jpl` и тот же
конвейер `cargo xtask spk convert`. Скрипты:

```bash
scripts/fetch-numerical-sources.sh --inpop21a --span 100|1000|both
scripts/fetch-numerical-sources.sh --epm2021 [--spk-only]
scripts/fetch-numerical-sources.sh --epm2021h --spk-only
scripts/convert-numerical-sources.sh --inpop21a --span 100 --out DIR
scripts/convert-numerical-sources.sh --epm2021
scripts/convert-numerical-sources.sh --epm2021h --no-fetch
# --no-fetch, --no-convert, --dest DIR, OCTANT_FETCH_MAX_TIME=<сек>
```

Кэши: `OCTANT_INPOP_CACHE` (`~/.cache/inpop21a-kernels`),
`OCTANT_EPM_CACHE` (`~/.cache/epm-kernels`), `OCTANT_EPM2021H_CACHE`
(`~/.cache/epm2021h-kernels`); результаты по умолчанию —
`~/.cache/inpop21a-converted` и `~/.cache/epm-converted`. Контейнеры v6:
INPOP21a 13 секций (вкл. TT−TDB), EPM2021 и EPM2021H по 22 секции (Луна
`301←399`, 9 малых тел, TT−TDB). EPM2021H (`epm2021h.bsp` 10 977 106 944 Б,
SHA-256 `ad4d841a…`) полностью скачан и потоково преобразован в
`epm2021h.octant` 10 941 680 064 Б (22 секции, покрытие JD −3 100 000…8 000 000,
81,626 с, MaxRSS 10 728 292 КБ включая mmap-страницы 11 ГиБ входа; SHA-256
пересчитывается при конвертации в v6; локальный v5-хеш `9ec36ddd…`
исторический); сквозная проверка parse/state в release выполнена
интегратором (`cargo test --release -p octant-spk --test
real_numerical_sources` с
`OCTANT_EPM_SPK=/home/ivlev_dev/.cache/epm-converted/epm2021h.octant` —
2 passed). Опциональные тесты `octant-spk/tests/real_numerical_sources.rs`
включаются `OCTANT_INPOP_SPK`/`OCTANT_EPM_SPK` (без них пропускаются; для
EPM2021H отдельной переменной нет — задайте `OCTANT_EPM_SPK` на
`epm2021h.octant`, проверено). PCK `.bpc` (лунная либрация) не входит в
SPK-конвейер; она обрабатывается отдельно `scripts/fetch-lunar-pck.sh` +
`cargo xtask pck convert`/`octant-pck` (см. раздел выше). Для
`ftp.iaaras.ru` fetch-скрипт при ошибке TLS (истёкший сертификат/`Unexpected
TLS EOF`) повторяет запрос с `curl -k` и предупреждением в stderr с проверкой
размера/SHA-256; `OCTANT_FETCH_INSECURE_TLS=1` форсирует этот режим только
для EPM-хостов (INPOP/NAIF без изменений). Лицензии: IMCCE Legal Notice / IAA
RAS Terms of Use, только через загрузку. См.
[`numerical-sources.md`](numerical-sources.md).

### Малые тела и каталог (`octant-catalog`, фича `small-bodies`)

```rust
use octant::catalog::{BodyName, Catalog, File, Lookup, TargetId};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Cargo: features = ["small-bodies"].
    // OCTANT_CATALOG_FILE / OCTANT_SMALL_BODIES_FILE внутри OCTANT_DATA_DIR
    // или bundled OCTANT_DATA_DIR/small-bodies.octant (имя в allowlist).
    let file = File::open_from_env()?;
    let catalog: Catalog<'_> = file.catalog()?; // проверяет payload SHA-256
    let chiron = catalog.resolve(Lookup::Name(BodyName("Chiron")))?;
    let by_id = catalog.resolve_id(TargetId::Naif(20_002_060))?;
    assert_eq!(chiron.spk_id, by_id.spk_id);
    println!("{}: spk_id={}, e={:?}", chiron.name, chiron.spk_id,
        chiron.elements.map(|e| e.eccentricity));
    Ok(())
}
```

Команды: `scripts/fetch-horizons-spk.sh --des 20002060 --name chiron ...`
(SPK Horizons, `xtask spk convert --source-manifest`),
`scripts/fetch-small-body-catalog.sh --sbdb --accept-license`,
`cargo xtask catalog build|verify|inspect`. Формат `OCTCAT1`, ограничения
(MPCORB только нумерованные, алиасы только из источника, `packed_designation`
O(K), fetch-only) — [`small-bodies.md`](small-bodies.md).

### Смешанная система (планеты + Луна)

```rust
use octant::elp2000::File as MoonFile;
use octant::planetary::{Body, File as PlanetFile, Theory};
use octant::system::{Parallelism, System, Target};
use octant::JulianDate;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let vsop_file = PlanetFile::open_from_env(Theory::Vsop2013)?;
    let top_file = PlanetFile::open_from_env(Theory::Top2013)?;
    let moon_file = MoonFile::open_from_env()?;
    let vsop = vsop_file.dataset()?;
    let top = top_file.dataset()?;
    let moon = moon_file.dataset()?;

    let system = System::new()
        .with_planetary(&vsop)
        .with_planetary(&top)
        .with_moon(&moon);

    let targets = [
        Target::planet(Theory::Vsop2013, Body::Mars),
        Target::planet(Theory::Top2013, Body::Neptune),
        Target::moon(),
    ];
    let dates = [JulianDate::J2000];
    let batch = system.states_batch_vec(&targets, &dates, Parallelism::Auto)?;
    let moon_au = batch
        .get(0, 2)
        .and_then(|state| state.to_cartesian_au())
        .expect("Moon slot converts to au");
    println!("Moon x = {:.9} AU (geocentric)", moon_au.position.x);
    Ok(())
}
```

### Время и системы отсчёта (`octant-time`, `octant-frames`)

Опциональные крейты без данных и без `std` (фичи фасада `time`, `frames`,
`frames-iau2000a`, все выключены по умолчанию). `frames` подразумевает
`time`; `frames-iau2000a` включает таблицы IAU 2006/2000A и
`PnModel::Iau2006_2000A` (без неё — `FrameError::ModelUnavailable`), а также
пробрасывает `iau2000a` в подключённые `octant-apparent`/`octant-observer`.
Подробные примеры — [`astronomy.md`](astronomy.md).

```rust
use octant::time::{Epoch, LeapTable, Tt, Utc};
use octant::time::Tdb as EpochTdb;
use octant::frames::{PnModel, icrs_to_equator_of_date};

// Cargo: features = ["frames"] (включает time).
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let leap = LeapTable::iers();
    let utc = Epoch::<Utc>::parse_utc_iso8601("2017-01-01T00:00:00Z", &leap)?;
    let tt: Epoch<Tt> = utc.to_tai(&leap)?.to_tt();
    let tdb: Epoch<EpochTdb> = tt.to_tdb();
    let _julian = tdb.to_julian_date()?; // octant::JulianDate<octant::Tdb>

    let _rot = icrs_to_equator_of_date(tt)?;
    let _model = PnModel::Iau2006_2000B;
    Ok(())
}
```

`octant::Tdb` — маркер `octant-core` для `JulianDate<Tdb>`, а
`octant::time::Tdb` — маркер двухчастной эпохи; между ними только явный мост
`to_julian_date`/`from_julian_date` (один `f64` JD теряет около 40,2 мкс
около J2000).

Валидация и ограничения MVP: `Eop` имеет приватные поля и конструктор
`Eop::new`/геттеры `ut1_minus_tai()`/`orientation()`; `EopTable::new`
проверяет непустоту/id, диапазон дат, монотонность, конечность и
`|UT1−UTC| <= 2` с, `|xp|,|yp| <= 1″`, `|dx|,|dy| <= 100 mas`, а `Eop::new`
— `|UT1−TAI| <= 1000` с и те же пределы ориентации. `LeapTable::new`
проверяет непустоту/id, диапазон дат, строгое возрастание `mjd`,
конечность, `|offset| <= 100` с, `|rate| <= 1` с/сутки и шаг ровно `+1` с.
Конструкторы `Epoch` возвращают `NonFinite`/`OutOfRange` на экстремальных
значениях, а UTC `jd_parts`/`from_jd_parts` необратимы внутри `23:59:60`
(для leap-метки используйте `new`/`from_civil`). `c2ixys`/`eors` и
геодезические функции возвращают `Result` с проверкой домена;
`is_orthonormal` отклоняет нефинитные матрицы и `tol <= 0`/`NaN`/`Inf`.
Детерминированная математика использует точный IEEE `fmod`, Cody–Waite до
`6.7e9` и Payne–Hanek для больших аргументов `sin_cos`; нефинитные входы
`sin`/`cos`/`sin_cos` дают `NaN`.

### Звёзды, видимые места и наблюдатель (`octant-stars`, `octant-apparent`, `octant-observer`)

Новые опциональные фичи фасада `apparent` (подразумевает `frames`;
реэкспортирует `octant::apparent` и `octant::stars`) и `observer`
(подразумевает `apparent`; реэкспортирует `octant::observer`) по умолчанию
выключены. `frames-iau2000a` пробрасывает `iau2000a` в `octant-apparent?` и
`octant-observer?`, `std` фасада — в `octant-observer?/std`. Подробные
примеры (EOP/leap-парсеры, `ObserverState`, `apparent_star`/`StarExt`,
`apparent_body`, `observe`, `find_rise_set`/`find_meridional_transits`) —
в [`observer.md`](observer.md); ниже краткий запуск:

```rust
use octant::apparent::{BarycentricState, EarthSunState, ObserverState, Site};
use octant::frames::PnModel;
use octant::time::{EopSample, EopTable, Epoch, LeapTable, Tai};

// Cargo: features = ["observer"] (или "apparent"; + "frames-iau2000a" для 2000A).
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
    assert!(observer.sun_distance_au() > 0.0);
    Ok(())
}
```

Ограничения: в `octant-apparent` нет планетных дефлекторов и топоцентрической
`TDB−TT`; `StarApparentOptions::exact_space_motion = true` →
`ApparentError::UnsupportedOption`; в `octant-observer` C04 12h отклоняется
`UnsupportedSampling`, рефракция при ненулевом давлении ограничена истинной
высотой >3° (`ObserverError::OutOfRange`), а EOP/leap-данные не входят в
репозиторий и загружаются только скриптом `scripts/fetch-iers-eop.sh`
(`--dest`, `--kind`, `--accept-license`, `--force`, `--dry-run`; `.part` +
rename, `SHA256SUMS`/`manifest.json`). Полный текст ограничений —
[`observer.md`](observer.md) §7.

### Звёздный каталог и события (`octant-stars`, `octant-events`)

Звёздный каталог `stars.octant` (`OCTAUX1`/`OCTSTR1`) — fetch-only данные:
`scripts/fetch-star-catalog.sh` (Hipparcos-2 pinned с CfA-зеркала VizieR и/или
локальный Gaia CSV/TSV/ECSV или одна ADQL-выборка с `TOP N`) пишет в кэш вне
репозитория; `cargo xtask stars convert/inspect/check` собирает и проверяет
контейнер. Реальные Hipparcos-2 (лицензия неясна) и Gaia (CC BY-NC 3.0 IGO)
не входят в git/`data/`/`.crate`/архив; полный Gaia не поддерживается. Крейт
`octant-stars` (`default = []`, фичи `std`/`mmap`/`copy-fallback`) даёт
`StarCatalog`/`StarEntry`/`File`; подробности — [`stars.md`](stars.md).

События — `octant-events` (безусловно `no_std`, без эфемеридных
зависимостей) и фича фасада `events` (подразумевает `apparent`; не в
`default`; `frames-iau2000a` пробрасывает `iau2000a` и в события). Пример:

```rust
use octant::events::{Direction, Illumination};
use octant::stars::StarCatalog;
use octant::time::{Epoch, Tdb};

// Cargo: features = ["events"] (или "events", "frames-iau2000a" для 2000A).
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = Epoch::<Tdb>::from_mjd(51_544.0)?;
    let body = Direction::new([1.0, 0.0, 0.0])?;
    let sun = Direction::new([-1.0, 0.0, 0.0])?;
    let full = Illumination::from_apparent_directions(body, sun)?;
    assert!((full.fraction - 1.0).abs() < 1e-12);

    let bytes = std::fs::read("/path/to/stars.octant")?;
    let catalog = StarCatalog::from_bytes(&bytes)?;
    if let Some(entry) = catalog.find_by_id(32_349) {
        println!("{} RA={:.10}", entry.name(), entry.star().ra_rad());
    }
    Ok(())
}
```

Фазы Луны, соединения/противостояния, минимальные расстояния, наибольшие
элонгации, угловые пересечения и освещённость — [`events.md`](events.md);
видимая величина (S3), затмения/покрытия (S4) и внешние эфемеридные
golden-даты отложены, в MVP только синтетические/аналитические и
property-тесты.

## 2. Карта крейтов и зависимостей

| Крейт | Роль | Зависимости |
|---|---|---|
| `octant-core` | `JulianDate<Tdb>`, `Cartesian`, `Spherical`, `State`, `Frame`, `AU_KM`, `TimeError`. `no_std`, без зависимостей. | — |
| `octant-data` | `.octant` v6 контейнер (`OCTBANK5`/`OCTNUM5`/`OCTCAT1`/`OCTEXT1`/`OCTAUX1`+`OCTPCK1`/`OCTSTR1`), `Container`/`Section`/`Verify`, `DataStore`, `DataRoot`, `MmapStore`, опциональный `CopyStore`, чанковый SHA-256 `OCTANT-V6-CHUNKED-SHA256` (таблица чанков + корень; SHA-NI через `sha2`), белый список путей, `DataError`/`LoadError`, `CatalogBank`/`AuxBank`/`PckBank`/`StarCatalogBank`/`MdaLayout`, `parallel::physical_core_count`/`rayon_thread_limit`, параллельная валидация и чанковое хеширование больших контейнеров (`parallel`). | `octant-core`, `sha2` (`=0.10.9`), `memmap2` (опц.), `rayon` (опц., `=1.12.0`), `libc` (unix) |
| `octant-series` | Общие ядра `sin`/`cos` и диспетчеризация во время выполнения (основное AVX2 256-бит, запасное SSE4.1, переносимый scalar, reference); `PolyPhaseBank` + `KernelSet::poly_phase` (полиномиальные фазы степени 4: AVX2 8 термов/итерацию, SSE4.1 2 терма, portable/Scalar/Reference, `no_std`/`libm`); `ValidatedTermIndices` и суммы членов `*_prevalidated`. | `libm` (опц.) |
| `octant-vsop87` | VSOP87 A–E: позиции и аналитические скорости. | `octant-core`, `octant-data`, `octant-series`, `libm`/`rayon` (опц.) |
| `octant-elp2000` | ELP2000-82B: геоцентрическая Луна. | то же + `alloc` |
| `octant-elpmpp02` | ELP/MPP02: геоцентрическая Луна, варианты LLR/DE405, данные только через загрузку; фазы секций раскладываются в полиномиальные плоскости при загрузке (`PolyPhaseBank`/`poly_phase`), коэффициенты в `Cow` и кэше `File` (`OnceLock`). | `octant-core`, `octant-data`, `octant-series`, `libm`/`rayon` (опц.), `alloc` |
| `octant-planetary` | VSOP2013/2010, TOP2013/2010: эллиптические элементы → `ELLXYZ` → гелиоцентрические состояния. | то же + `alloc` |
| `octant-spk` | Универсальный численный читатель/вычислитель v6 `OCTNUM5`: 7 кодировок (MDA/type 1/21, `MdaLayout`, рантайм-валидация записей), пути графа, батчи, `Workspace` (путь, табличные/MDA-брекеты, план Эрмита, записи MDA, `ChebTableCache`), `ChebFast`/`ChebVelocityFast`/`FastCheb`, трёхкомпонентные Tabular-ядра, const-generic SIMD, `no_std`/`libm`; `forbid(unsafe_code)`. Также читает преобразованные ядра INPOP21a, EPM2021/EPM2021H и Horizons. | `octant-core`, `octant-data`, `octant-series`, `libm`/`rayon` (опц.) |
| `octant-jpl` | Фасад JPL DE над `octant-spk`: `Body`, состояния в а. е./а. е.-сутки и км/км-с, покрытие/сегменты, `File`, `no_std`/`libm`; `forbid(unsafe_code)`. | `octant-core`, `octant-data`, `octant-spk` |
| `octant-catalog` | Резолвер малых тел над `OCTCAT1`: `Catalog`, `SmallBody`, `Elements`, `Lookup`, `TargetId`, `BodyName`, `ResolveError`, `File`; `no_std`/`core`, zero-alloc, `forbid(unsafe_code)`. | `octant-data` |
| `octant-pck` | Лунная PCK-ориентация над `OCTAUX1`/`OCTPCK1`: `Pck`, `LunarOrientation`, `Orientation`, `FrameInfo`, `Workspace`, `PckError`, `File` (`std`); Clenshaw значения+производной, `Rot3`, `rotation_from_icrs` (frame bias ~20 mas), `no_std`-ядро + `std`/`mmap`/`copy-fallback`; `forbid(unsafe_code)`. | `octant-core`, `octant-data`, `octant-time`, `octant-frames` |
| `octant-time` | Двухчастные эпохи `Epoch<S>`, шкалы Tai/Tt/Tdb/Tcg/Tcb/Utc/Ut1, `TimeDelta`, календарь Julian/Gregorian и ISO 8601, `LeapTable`/`EopTable` с валидацией дат, монотонности и физических пределов (интерполяция `UT1−TAI`; `Eop::new`/геттеры), TDB−TT ERFA `eraDtdb` (787 членов), мост к `JulianDate<Tdb>`; точный `fmod` и Payne–Hanek для больших `sin_cos`; безусловно `no_std`, без `alloc`/`libm`, `forbid(unsafe_code)`. | `octant-core` (без default features) |
| `octant-frames` | `Mat3`/`Rot3`/`Transform`, маркеры кадров, IAU 2006 P03 + IAU 2000B и IAU 2006/2000A (`nut00a`/`nut06a` под `iau2000a`), ERA/GMST06/GAST06/`eors`, CIO `s06`, GCRS↔CIRS↔ITRS (`W·Rz(ERA)·Q`), полярное движение, WGS84, `observer_gcrs`; `c2ixys`/`eors`/геодезия возвращают `Result` с проверкой домена; безусловно `no_std`, без `alloc`/`libm`, `forbid(unsafe_code)`. | `octant-core`, `octant-time` |
| `octant-stars` | `Star`, `CatalogEpoch`, `StarError`, `epoch_from_julian_year` и звёздный каталог `OCTSTR1`/`OCTAUX1`: `StarCatalog`/`StarEntry`/`StarEntries`, `File` (`stars.octant`, `OCTANT_STARS_FILE`/`OCTANT_STAR_CATALOG_FILE`); `default = []` (`no_std`-ядро, без `alloc`/`libm`, `forbid(unsafe_code)`), фичи `std`/`mmap`/`copy-fallback`; данных нет; `LICENSE-ERFA` не требуется (собственный код). | `octant-data`, `octant-time` |
| `octant-events` | `EventsError<E>`, `EventWindow`, `SearchOptions`, фазы Луны/соединения/минимальные расстояния/элонгации/угловые пересечения, `Illumination`, `Direction`/`DirectionPair`, координатные помощники из `ApparentPlace`, `true_equator_of_date`/`true_ecliptic_of_date`; безусловно `no_std`, без `alloc`/`libm`, `forbid(unsafe_code)`, фича `iau2000a`, фича фасада `events`. | `octant-time`, `octant-frames`, `octant-apparent` |
| `octant-apparent` | `BarycentricState`/`GeometricState`/`EarthSunState`, `Site`/`ObserverState`, порты ERFA `ab`/`ld`/`ldsun`/`pmpx`/`pmsafe`/`starpm`/`starpv`/`pvstar`, `StarExt`, `apparent_star`/`apparent_body`/`geometric_body`/`astrometric_body`, `GeometricPlace`/`AstrometricPlace`/`ApparentPlace`; безусловно `no_std`, без `alloc`/`libm`, `forbid(unsafe_code)`, `LICENSE-ERFA` (ERFA-порты). | `octant-core`, `octant-time`, `octant-frames`, `octant-stars` |
| `octant-observer` | EOP/leap-парсеры (`parse_*_into`, `EopError`, `EopMeta`, `PredictionPolicy`), `EopFile`/`LeapFile` под `std`, `Weather`/`Refraction`/`refco`, `observe`/`ObservedPlace`, `find_rise_set`/`find_meridional_transits`, `RiseSet*`/`TransitSet`; `no_std`-ядро + `std`, `forbid(unsafe_code)`, `LICENSE-ERFA`. | `octant-core`, `octant-time`, `octant-frames`, `octant-apparent` |
| `octant` | Фасад: реэкспорт стабильного API, `Vsop87`, `system`, опц. `spk`/`jpl`/`elpmpp02`/`time`/`frames`/`frames-iau2000a`/`apparent`/`observer`/`events`/`small-bodies`/`pck`. | `octant-core`, `octant-data`, `octant-vsop87`; опц. `octant-elp2000`/`octant-elpmpp02`/`octant-planetary`/`octant-spk`/`octant-jpl`/`octant-catalog`/`octant-pck`/`octant-time`/`octant-frames`/`octant-stars`/`octant-apparent`/`octant-observer`/`octant-events` |
| `octant-tests` | Кросс-крейтовые интеграционные тесты и бенчмарки (не публикуется). | `octant-core`, `octant-data`, `octant-vsop87`, dev `octant` |
| `xtask` | Отдельный workspace для конвертации/проверки данных (`memmap2` для SPK-входов, `sha2 = "=0.10.9"` с SHA-NI для входных/выходных хешей, `elpmpp02` конвертер/чекер, `pck` inspect/convert/check для DAF/PCK и `.tf`, `stars` inspect/convert/check для `hip2.dat`/Gaia/`OCTSTR1`, `erfa gen/check` — генератор таблиц ERFA v2.0.1, `publish = false`). | `memmap2`, `sha2` |

Направление зависимостей: `octant` → `octant-vsop87` (+ опционально
`octant-elp2000`, `octant-elpmpp02`, `octant-planetary`, `octant-spk`,
`octant-jpl`, `octant-catalog`, `octant-time`, `octant-frames`,
`octant-stars`, `octant-apparent`, `octant-observer`, `octant-events`) →
`octant-series`, `octant-data` → `octant-core`; `octant-jpl` → `octant-spk`;
`octant-catalog` → `octant-data`; `octant-frames` → `octant-time` →
`octant-core`; `octant-stars` → `octant-data`, `octant-time`;
`octant-apparent` → `octant-core`, `octant-time`, `octant-frames`,
`octant-stars`; `octant-events` → `octant-time`, `octant-frames`,
`octant-apparent`; `octant-observer` → `octant-core`, `octant-time`,
`octant-frames`, `octant-apparent`.
Теории не зависят друг от друга; общий numerics — `octant-core`,
`octant-data` и `octant-series`; `octant-time`/`octant-frames`/
`octant-apparent`/`octant-events`/`octant-observer` не зависят от
контейнеров и данных, `octant-stars` использует `octant-data` только как
`no_std`-парсер контейнеров (без данных), и
`octant-apparent`/`octant-events`/`octant-observer` не зависят от
`octant-spk`/`octant-jpl`/`octant-planetary`/`octant-elp2000`.
`octant-tests` и `xtask` не являются частью публичного runtime API.

## 3. Фичи и матрица `no_std` / `std` / `libm`

### Фичи по крейтам

| Крейт | по умолчанию | Остальные фичи |
|---|---|---|
| `octant-core` | — | — |
| `octant-data` | `std`, `mmap` | `copy-fallback`, `parallel` |
| `octant-series` | `std`, `simd` | `force-scalar`, `libm` |
| `octant-vsop87` | `std`, `mmap`, `simd`, `vsop87a`…`vsop87e` | `copy-fallback`, `libm`, `force-scalar`, `parallel`, `bench-kernels` |
| `octant-elp2000` | `std`, `mmap`, `simd` | `copy-fallback`, `libm`, `force-scalar`, `parallel`, `bench-kernels` |
| `octant-elpmpp02` | `std`, `mmap`, `simd` | `copy-fallback`, `libm`, `force-scalar`, `parallel`, `bench-kernels` |
| `octant-planetary` | `std`, `mmap`, `simd` | `copy-fallback`, `libm`, `force-scalar`, `parallel`, `bench-kernels` |
| `octant-spk` | `std`, `mmap`, `simd` | `copy-fallback`, `libm`, `force-scalar`, `parallel` |
| `octant-jpl` | `std`, `mmap`, `simd` | `copy-fallback`, `libm`, `force-scalar`, `parallel` |
| `octant-time` | — | — (фич нет; безусловно `no_std`, без `libm`/`alloc`) |
| `octant-frames` | — | `iau2000a` (таблицы `tables_2000a.rs`, `nut00a`/`nut06a`, `PnModel::Iau2006_2000A`; без неё → `ModelUnavailable`) |
| `octant-stars` | — | `std` (`octant-data/std`; типы `DataRoot`/`LoadError`), `mmap` (`std` + mmap-загрузчик `File`), `copy-fallback` (`std` + копирующий `File`); ядро `default = []` — `no_std`, без `alloc`/`libm` |
| `octant-events` | — | `iau2000a` (`octant-frames/iau2000a`, `octant-apparent/iau2000a`; `PnModel::Iau2006_2000A`); безусловно `no_std`, без `alloc`/`libm` |
| `octant-apparent` | — | `iau2000a` (`octant-frames/iau2000a`) |
| `octant-observer` | — | `std` (`EopFile`/`LeapFile`, чтение файлов), `iau2000a` (`octant-apparent/iau2000a`) |
| `octant-catalog` | `std`, `mmap` | `copy-fallback` |
| `octant-pck` | `std`, `mmap` | `copy-fallback` (`std` включает `octant-data/std`; `mmap`/`copy-fallback` — загрузчик `File`; без `std` — `no_std` `Pck::from_bytes`/`from_store`) |
| `octant` | `std`, `mmap`, `simd`, `vsop87a`…`e`, `elp2000`, `planetary`, `system`, `parallel` | `copy-fallback`, `libm`, `force-scalar`, `bench-kernels`, `spk`, `jpl`, `elpmpp02`, `time`, `frames`, `frames-iau2000a`, `apparent`, `observer`, `events`, `small-bodies`, `pck` (опциональны, не по умолчанию) |

Пояснения:

- `simd` компилирует ядра AVX2/SSE4.1 и выбирает их во время выполнения через
  `is_x86_feature_detected!`; требует `std` на x86-64 (в Cargo-фичах
  `simd = ["std", ...]`). `force-scalar` не отключает компиляцию SIMD, а
  запрещает выбор SIMD в runtime (CI-матрица и отладка; `--all-features`
  остаётся валидной сборкой).
- `parallel` включает `rayon` и требует `std` (`compile_error!` иначе). В
  `octant-data` это `parallel = ["std", "dep:rayon"]` (pinned
  `rayon = "=1.12.0"`) для параллельной валидации больших контейнеров; в
  `octant-vsop87`/`octant-elp2000`/`octant-elpmpp02`/`octant-planetary`/
  `octant-spk`/`octant-jpl` и фасаде `octant` фича `parallel` дополнительно включает
  `octant-data/parallel`. У фасада `parallel` входит в default, у остальных —
  opt-in.
- `mmap` — основной `std`-загрузчик; `copy-fallback` — явный opt-in
  (`CopyStore` читает файл в `Vec<u8>`, без `unsafe`).
- `bench-kernels` — измерительные хуки для бенчмарков/кросс-ядерных тестов,
  **не стабильный API**; `octant-vsop87`/`octant-elp2000`/`octant-planetary`
  используют его для выбора ядра в тестах.
- `system` в фасаде включает `std`, `planetary` и `elp2000`.
- `time` в фасаде реэкспортирует `octant-time` как `octant::time`,
  `frames` — `octant-frames` как `octant::frames` (и подразумевает `time`);
  `frames-iau2000a` включает `octant-frames/iau2000a` (и подразумевает
  `frames`), а также `octant-apparent?/iau2000a`,
  `octant-observer?/iau2000a` и `octant-events?/iau2000a`, если эти крейты
  уже подключены.
  `apparent` подразумевает `frames`, реэкспортирует `octant-apparent` как
  `octant::apparent` и `octant-stars` как `octant::stars`; `observer`
  подразумевает `apparent` и реэкспортирует `octant-observer` как
  `octant::observer`; `events` подразумевает `apparent` и реэкспортирует
  `octant-events` как `octant::events`. Эти фичи не включают
  `std`/`libm`/`parallel` и не
  меняют `default`; `octant-time`/`octant-frames`/`octant-apparent`/
  `octant-events` — безусловно `no_std` без `std`/`libm`,
  `octant-stars` по умолчанию (`default = []`) — `no_std` без
  `alloc`/`libm`, а `std`/`mmap`/`copy-fallback` фасада пробрасывают
  `octant-stars?` (загрузчик `File`); `octant-observer` получает `std`
  только через свою фичу `std` (её пробрасывает `std` фасада).
  `octant::stars::File` доступен при `apparent`/`events` + `std` + хотя бы
  одной из `mmap`/`copy-fallback`. `small-bodies` реэкспортирует
  `octant-catalog` как `octant::catalog`, также не включает `std`/`libm` и
  выключена по умолчанию. `pck` реэкспортирует `octant-pck` как
  `octant::pck` (подразумевает `frames` → `time`, не включает `std`/`libm`;
  `File` фасада доступен только со `std`+`mmap`/`copy-fallback`, как у
  `octant-pck`; `std` фасада пробрасывает `octant-pck?/std`).
- Фича `libm` в теориях включает `octant-series/libm` и math-shims крейта.

### Матрица `no_std`

Сборка `--no-default-features` (при необходимости `--features ...`):

| Крейт | без `libm` | с `libm` | Примечание |
|---|---|---|---|
| `octant-core` | да | да | нет тригонометрии; `forbid(unsafe_code)` |
| `octant-data` | да | да (фичи нет) | `no_std` доступны `Container`, `DataStore`, `DataError`; `std` нужен для `DataRoot`/`File`/`LoadError`/`MmapStore`/`CopyStore`/`parallel` |
| `octant-series` | да | да | без `libm` portable-полином точен до `LIMIT = 1e8` рад; `libm` даёт platform-quality `sin`/`cos` за `LIMIT` |
| `octant-vsop87` | да | да | `default-features = false, features = ["vsop87a"]`; аллокатор не нужен |
| `octant-elp2000` | **нет** (`compile_error!`) | да | нужны `sqrt`/`atan2`; нужен `alloc` |
| `octant-elpmpp02` | **нет** (`compile_error!`) | да | нужны `sqrt`/`atan2`; нужен `alloc`; `state_batch` параллелится только со `std`+`parallel` |
| `octant-planetary` | **нет** (`compile_error!`) | да | нужны `sqrt`/`atan2`/`hypot`/`powf`; нужен `alloc` |
| `octant-spk` | да (encoding 1..6; encoding 7 → `UnsupportedEncoding`) | да | `Ephemeris::from_bytes`/`from_store`, батчи и `Workspace`, без аллокаций; `File` только `std` |
| `octant-jpl` | да (то же ограничение encoding 7) | да | `Ephemeris::from_bytes`/`from_store` без аллокаций; `File` только `std` |
| `octant-time` | да | да (фичи нет) | всегда `no_std`, без `alloc`/`libm`, детерминированная математика; `forbid(unsafe_code)` |
| `octant-frames` | да | да (фичи нет) | всегда `no_std`, без `alloc`/`libm`; зависит от `octant-time`; `iau2000a` опциональна; `forbid(unsafe_code)` |
| `octant-stars` | да | да (фичи нет) | ядро `default = []` без `alloc`/`libm` (`StarCatalog::from_bytes`/`from_store`, `no_std`, `forbid(unsafe_code)`); `std`/`mmap`/`copy-fallback` добавляют `File`/`DataRoot`/`LoadError` и `octant-data/std` |
| `octant-events` | да | да (фичи нет) | всегда `no_std`, без `alloc`/`libm`; `iau2000a` опциональна; `forbid(unsafe_code)` |
| `octant-apparent` | да | да (фичи нет) | всегда `no_std`, без `alloc`/`libm`; `iau2000a` опциональна; без зависимостей от эфемеридных крейтов; `forbid(unsafe_code)` |
| `octant-observer` | да | да (фичи нет) | `no_std`-ядро без `alloc`/`libm`; `std` добавляет `EopFile`/`LeapFile` и чтение файлов; `iau2000a` опциональна; `forbid(unsafe_code)` |
| `octant-catalog` | да | да (фичи нет) | `Catalog::from_bytes`/`from_store` без `alloc`/`std`; `File`/`DataRoot` только со `std`+`mmap`/`copy-fallback`; `forbid(unsafe_code)` |
| `octant-pck` | да | да (фичи нет) | `Pck::from_bytes`/`from_store`, вычисление и батчи без `alloc`/`std`; `File`/`DataRoot` только со `std`+`mmap`/`copy-fallback`; `forbid(unsafe_code)`; `LICENSE-ERFA` не требуется (своего ERFA-кода/таблиц нет) |
| `octant` | да, включая `time`/`frames`/`frames-iau2000a`/`apparent`/`observer`/`events`/`small-bodies`/`pck` (и VSOP87-фичи без `elp2000`/`planetary`/`system`) | да (кроме `system`) | `system` всегда требует `std`; `spk`/`jpl`/`pck` включают соответствующие крейты; `time`/`frames`/`apparent`/`observer`/`events`/`small-bodies`/`pck` не включают `std`/`libm` (только `std` фасада включает `octant-observer?/std`, `octant-pck?/std`, `octant-stars?/std`, а `mmap`/`copy-fallback` — `octant-stars?`); без `std` нет `File`/`DataRoot`/`LoadError` |

На `no_std` контейнеры передаются как байты или через `DataStore`:
`Dataset::from_bytes` / `Elp82b::from_bytes` / `Elpmpp02::from_bytes` /
`Planetary::from_bytes` / `octant_spk::Ephemeris::from_bytes` /
`octant_jpl::Ephemeris::from_bytes` / `octant_catalog::Catalog::from_bytes` /
`octant_pck::Pck::from_bytes` (и `from_store`). `File` и загрузчики по env доступны только при `std` и хотя бы
одной из фич `mmap`/`copy-fallback`. `octant-time` и `octant-frames` не
требуют ни контейнеров, ни `DataStore`, ни аллокатора; проверка фич фасада:

```bash
cargo check -p octant --no-default-features --features time --locked
cargo check -p octant --no-default-features --features frames --locked
cargo check -p octant --no-default-features --features frames-iau2000a --locked
cargo check -p octant --no-default-features --features apparent --locked
cargo check -p octant --no-default-features --features observer --locked
cargo check -p octant --no-default-features --features events --locked
cargo check -p octant --no-default-features --features "events,frames-iau2000a" --locked
cargo check -p octant --no-default-features --features "observer,frames-iau2000a" --locked
cargo check -p octant --no-default-features --features "observer,std" --locked
cargo check -p octant --no-default-features --features pck --locked
cargo check -p octant --no-default-features --features "pck,std" --locked
cargo check -p octant-pck --no-default-features --locked
cargo build -p octant-time --target thumbv7em-none-eabihf --locked
cargo build -p octant-frames --target thumbv7em-none-eabihf --locked
cargo build -p octant-stars --no-default-features --target thumbv7em-none-eabihf --locked
cargo build -p octant-events --no-default-features --target thumbv7em-none-eabihf --locked
cargo build -p octant-apparent --target thumbv7em-none-eabihf --locked
cargo build -p octant-observer --no-default-features --target thumbv7em-none-eabihf --locked
cargo build -p octant --no-default-features --features events --target thumbv7em-none-eabihf --locked
cargo build -p octant --no-default-features --features observer --target thumbv7em-none-eabihf --locked
```

## 4. Данные, контракт окружения и проверка

### Переменные окружения

| Переменная | Назначение |
|---|---|
| `OCTANT_DATA_DIR` | Корень данных: канонизируется `DataRoot::from_env()` / `DataRoot::new()`. В нём ищутся контейнеры по точным именам. |
| `OCTANT_VSOP87A_FILE` … `OCTANT_VSOP87E_FILE` | Явный путь к конкретному VSOP87-контейнеру. |
| `OCTANT_ELP82B_FILE` | Явный путь к `elp82b.octant`. |
| `OCTANT_ELPMPP02_FILE` | Явный путь к контейнеру ELP/MPP02 (`elpmpp02-llr.octant`/`elpmpp02-de405.octant`/`elpmpp02.octant`); без него `open*` берёт `OCTANT_DATA_DIR/elpmpp02.octant`, `open_variant*` — `elpmpp02-<variant>.octant`. |
| `OCTANT_PLANETARY_FILE` | Явный путь к планетарному контейнеру (имеет приоритет над `Theory` в `File::open_from_env`). |
| `OCTANT_JPL_FILE` | Явный путь к численному v6 контейнеру JPL DE внутри `OCTANT_DATA_DIR`; иначе `jpl_de.octant`. |
| `OCTANT_SPK_FILE` | Явный путь к численному v6 контейнеру для `octant-spk`/`octant-jpl`; проверяется раньше `OCTANT_JPL_FILE`. |
| `OCTANT_CATALOG_FILE` | Явный путь к `small-bodies.octant` (`OCTCAT1`) внутри `OCTANT_DATA_DIR` для `octant-catalog::File::open_from_env`; приоритетнее следующей переменной. |
| `OCTANT_SMALL_BODIES_FILE` | Алиас `OCTANT_CATALOG_FILE`. |
| `OCTANT_PCK_FILE` | Явный путь к `lunar.octant` (`OCTAUX1`/`OCTPCK1`) внутри `OCTANT_DATA_DIR` для `octant-pck::File::open_from_env`; проверяется раньше алиаса; без него — `OCTANT_DATA_DIR/lunar.octant`. |
| `OCTANT_LUNAR_PCK_FILE` | Алиас `OCTANT_PCK_FILE`. |
| `OCTANT_STARS_FILE` | Явный путь к `stars.octant`/`hipparcos2.octant`/`gaia-subset.octant` (`OCTAUX1`/`OCTSTR1`) внутри `OCTANT_DATA_DIR` для `octant-stars::File::open_from_env`; проверяется раньше алиаса; без него — `OCTANT_DATA_DIR/stars.octant`. |
| `OCTANT_STAR_CATALOG_FILE` | Алиас `OCTANT_STARS_FILE`. |
| `OCTANT_MAX_FILE_SIZE` | Переопределение лимита размера файла (байты) для `DataRoot::from_env`; по умолчанию 128 MiB (аналитика) / 16 GiB (`DataRoot::new_numeric`). |
| `RAYON_NUM_THREADS`, `RAYON_RS_NUM_CPUS` | Управляют числом потоков rayon; при установке библиотека не переопределяет пул (см. §7). |

Для тестов/бенчмарков (не runtime API): `OCTANT_PLANETARY_DIR` (каталог с
контейнерами; бенчмарки/тесты `octant-planetary` по умолчанию
`/tmp/octant-planetary-out`, тесты/бенчмарк `octant::system` —
`/tmp/opencode/planetary-out`), `OCTANT_PLANETARY_DATA` (исходные `.ctl` для
`reference`, по умолчанию `/tmp/octant-planetary-data`),
`OCTANT_SYSTEM_BENCH_ROUNDS`, `OCTANT_CHK_FILE`, `OCTANT_RAW_DIR`;
для ELP/MPP02 — `OCTANT_ELPMPP02_LLR_FILE`/`OCTANT_ELPMPP02_DE405_FILE`/
`OCTANT_ELPMPP02_DIR` (тестовые пути, приоритетнее `OCTANT_ELPMPP02_FILE`),
`ELPMPP02_REFERENCE_DIR` (сетка официального Fortran) и общий
`OCTANT_REQUIRE_DATA=1`; для численных источников — `OCTANT_INPOP_SPK`,
`OCTANT_EPM_SPK` (опциональные тесты `octant-spk`); для PCK — `OCTANT_EPM_BPC`,
`OCTANT_INPOP_BPC`, `OCTANT_NAIF_BPC` (сырые `.bpc` в `xtask` тестах) и
`OCTANT_LUNAR_PCK` (сконвертированный `.octant` в `octant-pck`); для
звёздного каталога — `OCTANT_STARS_OCTANT` (сконвертированный контейнер в
`octant-stars/tests/reference.rs`), `OCTANT_HIPPARCOS_DAT` (алиас
`OCTANT_HIPPARCOS_FILE`, сырой `hip2.dat` в `xtask`) и `OCTANT_GAIA_CSV`
(Gaia CSV в `xtask`). Кэши скриптов:
`OCTANT_ELPMPP02_CACHE`, `OCTANT_INPOP_CACHE`, `OCTANT_EPM_CACHE`,
`OCTANT_EPM2021H_CACHE`, `OCTANT_FETCH_MAX_TIME`,
`OCTANT_PCK_CACHE`, `OCTANT_LUNAR_PCK_ATTEMPTS`,
`OCTANT_LUNAR_PCK_BACKOFF`, `OCTANT_FETCH_INSECURE_TLS` (только EPM-хосты);
для звёзд — `OCTANT_STARS_CACHE` (по умолчанию `~/.cache/octant-stars`),
`OCTANT_STARS_ATTEMPTS`, `OCTANT_STARS_BACKOFF`,
`OCTANT_STARS_MAX_HIP_DECOMP_BYTES`, `OCTANT_GAIA_MAX_BYTES`,
`OCTANT_GAIA_MAX_ROWS`, `OCTANT_GAIA_QUERY_MAX_BYTES`; для малых тел —
`OCTANT_HORIZONS_CACHE` (и `OCTANT_CATALOG_FILE`/`OCTANT_SMALL_BODIES_FILE`);
для каталога — `OCTANT_SMALL_BODY_CATALOG_CACHE`, `OCTANT_CATALOG_ATTEMPTS`,
`OCTANT_CATALOG_BACKOFF`, `OCTANT_CATALOG_PAUSE`,
`OCTANT_CATALOG_MAX_MPCORB_GZ_BYTES`, `OCTANT_CATALOG_MAX_MPCORB_BYTES`,
`OCTANT_CATALOG_MAX_SBDB_BYTES`.

Правила разрешения путей:

- `OCTANT_DATA_DIR` обязателен для `open_from_env`; без него —
  `LoadError::DataDirNotSet`.
- Явный `OCTANT_*_FILE` разрешается через `DataRoot::from_env()` и
  `DataRoot::open_path`: если `OCTANT_DATA_DIR` не задан, возвращается
  `LoadError::DataDirRequiredForExplicitPath { path }`.
- Путь обязан лежать внутри канонического `OCTANT_DATA_DIR`
  (`LoadError::PathNotAllowed` иначе), без symlink/reparse point
  (`LoadError::SymlinkNotAllowed`), с расширением `.octant`. Файл должен быть
  обычным непустым файлом; проверяются лимит размера и TOCTOU-снимки.
- `DataRoot::open(file_name)` принимает только имена из allowlist:
  `vsop87a.octant` … `vsop87e.octant`, `elp82b.octant`, `elpmpp02.octant`,
  `elpmpp02-llr.octant`, `elpmpp02-de405.octant`, `vsop2013.octant`,
  `vsop2010.octant`, `top2013.octant`, `top2010.octant`, `jpl_de.octant`,
  `small-bodies.octant`, `lunar.octant`, `stars.octant`.
  `octant_catalog::File::open_from_env()` открывает
  `OCTANT_CATALOG_FILE`/`OCTANT_SMALL_BODIES_FILE` (если заданы) или
  `OCTANT_DATA_DIR/small-bodies.octant`; `octant_pck::File::open_from_env()`
  — `OCTANT_PCK_FILE`/`OCTANT_LUNAR_PCK_FILE` или `lunar.octant`;
  `octant_stars::File::open_from_env()` —
  `OCTANT_STARS_FILE`/`OCTANT_STAR_CATALOG_FILE` или `stars.octant`.
  Никакого неявного поиска и сетевого доступа нет; `manifest*.toml` в
  runtime не читаются.
- Лимит файла по умолчанию — `DEFAULT_MAX_FILE_SIZE = 128 MiB`
  (`DataRoot::with_max_file_size` меняет его); для численных загрузчиков
  и `octant-stars::File` `DataRoot::new_numeric` даёт
  `DEFAULT_MAX_FILE_SIZE_NUMERIC = 16 GiB` (если `OCTANT_MAX_FILE_SIZE` не
  задан). `OCTANT_MAX_FILE_SIZE` переопределяет лимит. Это ресурсный лимит,
  не граница безопасности.

### `Verify` и контрольные суммы

`octant-spk`/`octant-jpl` следуют тому же контракту `Verify`:
`File::open*`/`open_from_env` проверяют chunked payload SHA-256 (все дайджесты
4 MiB чанков + root) один раз на handle,
`*_with_verify(Verify::HeaderOnly)` пропускает только checksum (структурная
валидация `OCTNUM5`/`OCTBANK5`/`OCTCAT1` и v6 chunk-таблицы/границ контента,
`OCTEXT1`/`required_features`, path confinement и mmap/`stat`-проверки
остаются). `File::ephemeris()` парсит и валидирует один раз
(`Ephemeris::from_container`) и кэширует `Ok` в `OnceLock` (кэш `Err` — только
через `verify_payload()`), поэтому `Payload`-режим больше не парсит байты
дважды; повторный вызов при `Ok` переиспользует digest и делает структурный
разбор. `Ephemeris::from_bytes` проверяет payload, `from_bytes_with_verify`
принимает режим явно.


Контейнер v6 хранит `payload_sha256` — **корневой** SHA-256
(`domain b"OCTANT-V6-CHUNKED-SHA256"` ‖ u64 LE `CHUNK_SIZE` ‖ u64 LE
`hashed_len` ‖ u64 LE `chunk_count` ‖ дайджесты чанков по порядку, где
`CHUNK_SIZE = 4 MiB`, `hashed_len = chunk_table_offset - 128`, а в байтах
120..128 заголовка лежит `chunk_table_offset`; content =
`bytes[128..chunk_table_offset)` включает таблицу секций, банки, metadata и
index, затем идёт таблица `chunk_count × 32 B` SHA-256 дайджестов и нулевой
pad до `total_len = align64(chunk_table_offset + 32 * chunk_count)`).
`Container::parse(bytes, verify)` принимает:

- `Verify::Payload` — структурная проверка + проверка каждого дайджеста чанка
  по таблице и корня (`DataError::ChecksumMismatch { expected, actual }` при
  несовпадении; при `std` + `parallel` и `chunk_count > 1` чанки хешируются
  параллельно на rayon, проверка/свёртка идут в порядке чанков
  детерминированно, структурная ошибка приоритетнее контрольной суммы);
- `Verify::HeaderOnly` — только структурная проверка (включая флаг
  заголовка/таблицу чанков/смещение/дополнение v6), **без контрольной суммы**.

Одиночный чанк, `no_std` и сборки без `parallel` хешируют последовательно и
без выделений памяти. SHA-256 идёт через закреплённый `sha2 = "=0.10.9"`:
на x86/x86-64 диспетчеризация во время выполнения на SHA-NI (~1 409 МБ/с на
хосте разработки), иначе переносимый запасной вариант; фича `asm` не
включена.

Поведение загрузчиков (одинаково для `octant-vsop87`, `octant-elp2000`,
`octant-elpmpp02` и `octant-planetary`):

- Все аналитические теории (`octant-vsop87`, `octant-elp2000`,
  `octant-elpmpp02`, `octant-planetary`) по умолчанию используют
  `Verify::Payload`: `File::open`,
  `open_path`, `open_copy`, `open_path_copy`, `open_from_env` (в
  `octant-planetary` методы `open`, `open_copy`, `open_from_env` дополнительно
  принимают `Theory`), а также `from_bytes`/`from_store`. Первый вызов
  `File::dataset()` на таком handle **один раз** парсит и валидирует
  `Container` в режиме `Payload` и строит датасет из этого же контейнера
  (`from_container`); результат `Ok`/`Err` кэшируется в `OnceLock`. Повторный
  `dataset()` при `Ok` переиспользует проверенный digest, но снова делает
  структурный разбор (`from_verified_bytes`), при `Err` сразу возвращает
  кэшированную ошибку. При конкурентном первом вызове возможен параллельный
  parse до установки `OnceLock` (корректность сохраняется). Держите
  `Dataset`/`Elp82b`/`Elpmpp02`/`Planetary` один раз, а не вызывайте
  `dataset()` в горячем цикле. `octant-elpmpp02` дополнительно кэширует в
  `File` блок предвычисленных полиномиальных коэффициентов фаз и
  `ArgumentBound` (тот же `OnceLock`): первый `dataset()` выделяет один блок
  1 436 040 Б, повторные заимствуют его (`Cow::Borrowed`) без аллокаций; сам
  `from_bytes` делает одну аллокацию вместо трёх.
- Для явного выбора режима у всех аналитических теорий есть конструкторы
  `open_with_verify`, `open_path_with_verify`, `open_copy_with_verify`,
  `open_path_copy_with_verify`, `open_from_env_with_verify` (в
  `octant-planetary` `open_with_verify`, `open_copy_with_verify` и
  `open_from_env_with_verify` дополнительно принимают `Theory`).
  `Verify::HeaderOnly` — опциональный быстрый старт по явному включению
  для доверенного неизменяемого каталога: он пропускает **только** SHA-256
  полезной нагрузки; структурный парсер (включая проверки конечности
  коэффициентов и индексов), белый список/ограничение путей `DataRoot` и
  проверки TOCTOU mmap/`stat` выполняются как обычно.
- В режиме `HeaderOnly` `File::dataset()` делает один разбор `HeaderOnly` (без
  контрольной суммы), поэтому `File::payload_verified()` остаётся `false`;
  повторный `dataset()` на таком дескрипторе снова делает структурный разбор
  (кэшируется только SHA-256, не набор данных). `File::verify_mode()` сообщает
  **запрошенный** при открытии режим (это не признак успешной проверки), а
  `File::verify_payload()` запускает `Container::parse(..., Verify::Payload)`
  один раз на дескриптор, кэширует результат и возвращает
  `DataError::ChecksumMismatch` при порче полезной нагрузки (неудачный
  результат тоже кэшируется, `payload_verified()` остаётся `false`;
  семантика автономного вызова не изменилась).
- Рекомендуемый паттерн: по умолчанию оставляйте `Verify::Payload`. Переходите
  на `HeaderOnly` только для доверенного каталога только для чтения (или если
  файл уже сверен внешним `SHA256SUMS`); если важна задержка старта, вызовите
  `verify_payload()` сразу после начала первой оценки (например, в рабочем
  потоке) и обработайте ошибку. Для ручного разбора байтов используйте
  `Container::parse(bytes, Verify::Payload)`.

### Параллельная валидация больших контейнеров (P6)

`octant-data` с фичей `parallel` (включена по умолчанию только у фасада
`octant`; у `octant-data`/теорий — по явному включению) ускоряет загрузку
больших контейнеров:

- Порог: `bytes.len() >= 2 MiB` **и** `section_count >= 2`. Меньшие
  контейнеры (все поставляемые VSOP87 0,81–1,31 МБ и ELP82B 1,13 МБ),
  модульные/свойства парсера/фаззинг-входы, `no_std` и сборки без `parallel`
  идут прежним последовательным путём без выделений памяти.
- Независимые проверки по секциям (конечность, индексы, флаги, диапазоны и
  разметка `OCTBANK5`/`OCTNUM5`/`OCTCAT1`, расширение) выполняются в пуле
  rayon; вектор
  результатов собирается в порядке таблицы, затем последовательно идут
  межсекционные проверки (перекрытие диапазонов членов, владение/равенство
  общей таблицы, порядок ключей, метаданные по телам). Первая ошибка по
  индексу секции совпадает с последовательным путём; численные банки
  проверяются тем же путём.
- Внутри параллельного пути, если `section_count < 2 × threads` (мало
  секций, но они большие), банки численных записей (`ChebUniformFixed`,
  `ChebVelocity`, `MDA`, SoA `Tabular`) размером ≥ 1 МиБ дополнительно
  делятся на чанки (`validate_record_payloads_parallel` /
  `validate_finite_region_parallel`). Условия: `std` + `parallel` и
  `current_num_threads() > 1`; маленькие/последовательные/`no_std`/фаззинг-входы
  идут прежним циклом без выделений памяти. При ошибке выбирается чанк с
  минимальным байтовым смещением и возвращается `DataError::CorruptSection` —
  детерминированно, с тем же приоритетом, что у последовательного пути.
  `all_finite_slice` остаётся авто-векторизуемым циклом по 8 элементов (ручные
  битовые трюки и 16-полосные варианты были медленнее и отклонены).
- В `Verify::Payload` для больших контейнеров чанковый SHA-256 полезной
  нагрузки считается одновременно со структурной валидацией (`rayon::join`);
  многочанковые полезные нагрузки (DE441 — 747 чанков) хешируют чанки
  параллельно в том же пуле, дайджесты/корень проверяются в порядке чанков;
  структурная ошибка по-прежнему приоритетнее
  `DataError::ChecksumMismatch`.
- Выделения: маленькие/VSOP87/ELP — 0 байт; VSOP2013
  `HeaderOnly`/`Payload` — 1 выделение / 42 624 Б (вектор результатов на
  592 секции), пути `File`/`dataset` добавляют 1–2 выделения. Первая загрузка
  большого файла в свежем процессе платит разовую инициализацию пула rayon
  (~2–3 мс). Сам `Container` не владеет динамической памятью.
- Потоки: глобальный пул инициализируется лениво через `Once` и
  `octant_data::parallel::rayon_thread_limit()` (физические ядра; уважает
  `RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS` и не пересоздаёт чужой пул).
- Рекомендации: для планетарных контейнеров (VSOP2013/VSOP2010/TOP2013/TOP2010
  > 2 МиБ) оставляйте `Verify::Payload` и включённый `parallel` — SHA-256 и
  валидация перекрываются (VSOP2013 `File::dataset` payload 85,5 → 52,0 мс).
  Для доверенного неизменяемого каталога, где важна каждая миллисекунда
  старта, `HeaderOnly` по-прежнему быстрее (валидация без SHA: 14,8 мс против
  52,0 мс для `File` VSOP2013) и оставляет дайджест на `verify_payload()`. Для
  маленьких VSOP87/ELP фича `parallel` на загрузку не влияет.

```toml
# Фасад: parallel уже в default
octant = "0.1"

# Теория или прямой пользователь octant-data: включить явно
octant-planetary = { version = "0.1", features = ["parallel"] }
octant-data = { version = "0.1", features = ["parallel"] }
```

```rust
use octant_data::{DataRoot, Verify};
use octant_vsop87::vsop87::a::File;

fn open_fast(root: &DataRoot, path: &std::path::Path)
    -> Result<(), Box<dyn std::error::Error>>
{
    // Явный opt-in: структура проверяется, payload SHA-256 — нет.
    let file = File::open_path_with_verify(root, path, Verify::HeaderOnly)?;
    let dataset = file.dataset()?; // structural validation only
    assert!(!file.payload_verified());
    // ... первая оценка / горячий старт ...
    file.verify_payload()?; // SHA-256 один раз, результат кэшируется в handle
    assert!(file.payload_verified());
    let _ = dataset;
    Ok(())
}
```

- Внешний `SHA256SUMS` покрывает целые файлы (`.octant`, исходные данные,
  архив); `octant::sha256` и `octant::verify_sha256` реэкспортированы для
  собственных проверок. `./scripts/verify-data.sh` проверяет релизный архив без
  распаковки, включая белый список, детерминированные метаданные, заголовки
  v6, таблицу чанков, корень и размеры/манифесты. Для конвертации/пересборки
  см. §11 (`rewrap-v6` не реализован).

## 5. Координаты, единицы и время

Входное время теорий везде — `octant_core::JulianDate<Tdb>` (шкала TDB,
юлианская дата); `JulianDate::from_jd` отклоняет `NaN`/бесконечность
(`TimeError::NonFinite`). Световое время, аберрация и нутация в теориях не
учитываются: теории заканчиваются на своих реперах J2000.

Отдельный опциональный слой `octant-time`/`octant-frames`/`octant-stars`/
`octant-apparent`/`octant-observer` (`octant::time`, `octant::frames`,
`octant::stars`, `octant::apparent`, `octant::observer`; фичи
`time`/`frames`/`frames-iau2000a`/`apparent`/`observer`) даёт двухчастные
эпохи `Epoch<S>`, шкалы TAI/TT/TDB/TCG/TCB/UTC/UT1, календарь/ISO 8601,
leap seconds и EOP, полную геоцентрическую модель TDB−TT, чистые повороты
систем отсчёта (ICRS/J2000/эклиптика/экватор даты/CIRS/ITRS), IAU
2006/2000A под фичей `iau2000a`, WGS84 и `observer_gcrs`, а также
состояния тел, `ObserverState`, световое время, аберрацию, солнечное
отклонение, видимые места звёзд и тел, EOP/leap-парсеры, рефракцию,
горизонтные координаты и восходы/заходы/транзиты. Маркер эпохи
`octant::time::Tdb` отличается от маркера `octant::Tdb` (`octant-core`);
между ними только явный мост
`Epoch<Tdb>::to_julian_date`/`from_julian_date` (один `f64` JD теряет около
40,2 мкс около J2000). Подробности, ограничения и примеры —
[`astronomy.md`](astronomy.md) и [`observer.md`](observer.md).

| Теория / модуль | Система координат и эпоха | Позиция | Скорость | Внутреннее время |
|---|---|---|---|---|
| VSOP87 A | гелиоцентрическая эклиптика J2000 | `Cartesian`: а. е. | а. е./сутки | `T = (JD−2451545)/365250` (тысячелетия) |
| VSOP87 B | гелиоцентрическая эклиптика J2000 | `Spherical`: рад, а. е. | рад/сутки, а. е./сутки | то же |
| VSOP87 C | гелиоцентрическая эклиптика даты | `Cartesian`: а. е. | а. е./сутки | то же |
| VSOP87 D | гелиоцентрическая эклиптика даты | `Spherical`: рад, а. е. | рад/сутки, а. е./сутки | то же |
| VSOP87 E | барицентрическая эклиптика J2000 | `Cartesian`: а. е. (Солнце + планеты) | а. е./сутки | то же |
| ELP2000-82B | геоцентрическая средняя динамическая эклиптика и инерциальное равноденствие J2000 | `LunarState`: угл. сек, км; `LunarCartesianState`: км | угл. сек/сутки, км/сутки; км/сутки | `t = (JD−2451545)/36525` (века) |
| Планетарные (VSOP/TOP) | гелиоцентрическая эклиптика J2000; `state_icrf` → ICRF | `State<Cartesian>`: а. е.; элементы `a` а. е., `l` рад, `k,h,q,p` безразмерные | а. е./сутки | `t = (JD−2451545)/365250` (тысячелетия) |
| `SystemState::Planet` | как у источника (планетарная) | а. е. | а. е./сутки | — |
| `SystemState::Moon` | геоцентрическая эклиптика J2000 | `LunarState`: угл. сек, км | угл. сек/сутки, км/сутки | — |

Дополнительно:

- Долгота в `Spherical` (VSOP87 B/D) не нормализуется автоматически; для
  приведения к `[0, 2π)` есть `Spherical::normalized_longitude()`.
- Долгота Луны в `LunarState` нормализована к `[0, 1_296_000)` угл. сек.
- `AU_KM = 149_597_870.7` — точная IAU 2012 астрономическая единица.
- `SystemState::to_cartesian_au()` возвращает `Some` для обоих текущих
  вариантов (`Planet` и `Moon`): планетарный слот — без изменений, лунный
  переводится аналитически из сферических `(arcsec, km)` в геоцентрические
  AU/AU/day с тем же преобразованием угловых скоростей, что в ELP2000. Начало
  координат сохраняется: Луна остаётся геоцентрической и не сдвигается к
  Солнцу. Возвращаемый `Option` оставлен для совместимости с
  `#[non_exhaustive]` `SystemState` (будущий вариант может не иметь
  AU-представления).
- `state_icrf` у планетарных теорий применяет поворот `R3(−φ)·R1(ε)` с
  наклонением/смещением полюса из официальных `.ctl`:
  `ε = 23°26′21.41136″`, `φ = −0.05188″` (TOP2010: `21.40960″`/`−0.05028″`).

### Валидность и экстраполяция: единый контракт

Все аналитические семейства теорий (VSOP87, ELP2000, ELP/MPP02, планетарные)
предоставляют одинаковый контракт:

- `validity(...) -> Option<(f64, f64)>` возвращает окно валидности из
  контейнера в JD (TDB), включительные границы;
- `extrapolate(&self) -> Extrapolating<'_>` возвращает **заимствованное**
  представление (не `bool`-геттер и не владельческую копию). Методы
  представления не проверяют окно и никогда не возвращают `OutOfRange`;
  остальные ошибки (несовпадение длин срезов, отсутствующее тело,
  `Degenerate`) сохраняют обычный смысл. Исходный набор данных продолжает
  проверять окно, его `validity()` не меняется.

| Крейт | Получить окно | Экстраполяция | Примечание |
|---|---|---|---|
| `octant-vsop87` | `dataset.validity() -> Option<(f64, f64)>` | `dataset.extrapolate() -> Extrapolating<'_>` | `validity()` возвращает `Some((start_jd, end_jd))`, только если все тела варианта имеют одинаковое окно; у поставляемых VSOP87 окна различаются по телам, поэтому `None` (по телу — `container().body_validity(body_id)`). Представление: `position`/`state` возвращают значения, `states_into`/`states_for_bodies_into` — `Result<(), EvalError>` только для `LengthMismatch` |
| `octant-elp2000` | `moon.validity() -> Option<(f64, f64)>` | `moon.extrapolate() -> Extrapolating<'_>` | всегда `Some` с окном из контейнера; `state`/`state_cartesian` возвращают значения, `state_batch` — `Result` для `LengthMismatch`; при выходе за `LIMIT` по аргументу — переключение на эталонное ядро во время выполнения |
| `octant-elpmpp02` | `moon.validity() -> Option<(f64, f64)>` | `moon.extrapolate() -> Extrapolating<'_>` | всегда `Some(990545.0, 3912545.0)` (J2000 ± 4000 лет); `state`/`state_cartesian` возвращают значения, `state_batch` — `Result` для `LengthMismatch`; переключение на эталонное ядро при выходе границы за `LIMIT` |
| `octant-planetary` | `dataset.validity(body) -> Option<(f64, f64)>` | `dataset.extrapolate() -> Extrapolating<'_>` | `None` для тела, отсутствующего в теории; представление поддерживает `elements`, `state`, `state_with`, `state_xyz`, `state_icrf`, `state_batch`, `state_batch_parallel`, `states_for_bodies_at`, `states_for_bodies_batch`, `states_batch` и их `_with`-варианты; методы возвращают `Result` из-за `UnsupportedBody`/`LengthMismatch`/`Degenerate` |

`Extrapolating` публичен в каждом крейте (`octant_planetary::Extrapolating`,
`octant_elp2000::Extrapolating`, `octant_elpmpp02::Extrapolating`, а для VSOP87
— в модуле варианта, например `octant_vsop87::vsop87::a::Extrapolating`).

Поведение при ошибках и загрузке:

- VSOP87: границы берутся из секций; `position`/`state` вне окна —
  `EvalError::OutOfRange`. Точность экстраполяции полезна, пока
  `|B + C·T| <= 1e8` (примерно ±200 тыс. лет для VSOP87); дальше результаты
  остаются конечными, но младшие цифры теряют смысл.
- ELP2000: официальный контейнер хранит `J2000 ± 4000` юлианских лет
  (`990545..3912545` JD TDB); вне окна — `EvalError::OutOfRange`.
  `Extrapolating::state/state_cartesian/state_batch` не проверяют диапазон.
- ELP/MPP02: то же окно `990545..3912545` JD TDB (консервативное окно
  проекта; официальное notice интервал не публикует), JSON/manifest
  `validity_note`; ошибки — `EvalError::OutOfRange { body_id = 12, .. }` и
  `LengthMismatch`.
- Планетарные: окно хранится в секциях по каждому телу и проверяется **при
  загрузке**:
  - не-конечное/инвертированное окно секции отклоняет парсер контейнера
    (`DataError::InvalidSection`); в `octant-planetary` есть защитная проверка
    с `DataError::InvalidValidity { body_id }`;
  - расхождение секций одного тела — `DataError::InconsistentValidity { body_id }`;
  - граница дальше **400 дней** от документированного `Theory::validity_jd`
    (календарные окна: `-4000..+8000` для VSOP2013/TOP2013, `-3000..+3000`
    для VSOP2010/TOP2010, Плутон `1500..3000` для всех) —
    `DataError::TheoryWindowMismatch { body_id }`.
  - вне окна — `EvalError::OutOfRange`; `dataset.extrapolate()` снимает проверку
    для всех тел контейнера на время работы view. `System` хранит неизменяемые
    ссылки на датасеты (`&Planetary`, `&Elp82b`), поэтому всегда проверяет окна
    зарегистрированных контейнеров (`Planetary::validity(body)` и
    `Elp82b::validity()`); view в `System` не регистрируется.

## 6. Ошибки и их обработка

Все публичные enum ошибок, которые могут расширяться, помечены
`#[non_exhaustive]`: в `match` нужен wildcard-arm `_ => ...`.

| Тип | Где живёт | Основные варианты / смысл |
|---|---|---|
| `TimeError` | `octant-core` | `NonFinite` из `JulianDate::from_jd` |
| `DataError` | `octant-data` (`octant::DataError`) | Структура/формат контейнера: `InvalidMagic`, `UnsupportedVersion`, `UnsupportedTheory`, `UnsupportedFrame`, `UnsupportedCoordinateSystem`, `UnsupportedUnits`, `UnsupportedTimeScale`, `UnsupportedTermSchema`, `UnsupportedBankVersion`, `BadBankMode`, `InvalidSection`, `CorruptSection`, `BadCoordinate`, `SectionOverlap`, `Unaligned`, `ChecksumMismatch { expected, actual }`, `MissingTheory`, `MissingBody`, `InconsistentValidity`, `InvalidValidity`, `TheoryWindowMismatch`, `NonFiniteTerm { .. }`, `UnsupportedAuxKind { found }`, `UnsupportedAuxSchema { aux_kind, found }`, `CorruptAuxBank`, `NonFiniteAuxValue { aux_kind, row, field }` и др. |
| `LoadError` | `octant-data`, только `std` | `Io`, `Data(DataError)`, `DataDirNotSet`, `DataDirRequiredForExplicitPath { path }`, `FileNotFound`, `NotAFile`, `InvalidFileName`, `EmptyFile`, `PathNotAllowed { path, root }`, `SymlinkNotAllowed { path }`, `SizeChanged`, `ConcurrentModification`, `TooLarge { path, size, limit }`, `MmapFailed { path, source }` |
| `EvalError` (VSOP87) | `octant-vsop87` / `octant::EvalError` | `OutOfRange { body_id, start_jd, end_jd, jd }`, `LengthMismatch { expected, found }` |
| `EvalError` (ELP2000) | `octant-elp2000` / `octant::elp2000::EvalError` | `OutOfRange` (`body_id = 12`), `LengthMismatch` |
| `EvalError` (ELP/MPP02) | `octant-elpmpp02` / `octant::elpmpp02::EvalError` | `OutOfRange { body_id = 12, start_jd, end_jd, jd }`, `LengthMismatch` |
| `EvalError` (planetary) | `octant-planetary` / `octant::planetary::EvalError` | `UnsupportedBody { body_id }`, `OutOfRange`, `LengthMismatch`, `Degenerate { body_id, jd }` (ELLXYZ: `1−q²−p² <= 0`, 40 итераций Кеплера не сошлись или не-конечный результат) |
| `SystemError` | `octant::system` | `LengthMismatch`, `MissingTheory { target }`, `MissingMoon`, `UnsupportedBody { target }`, `OutOfRange { target, start_jd, end_jd, jd }`, `Planet(planetary::EvalError)`, `Moon(elp2000::EvalError)` |
| `PckError` | `octant-pck` / `octant::pck` | `Container(DataError)`, `MissingPck`, `MultiplePck`, `MissingFrame { body_id, frame_class_id }`, `MissingBody { body_id }`, `AmbiguousBodyFrame { body_id, count }`, `UnsupportedBaseFrame { found }`, `UnsupportedFrameScheme { found }`, `OutOfRange { body_id, frame_class_id, coverage_start_jd, coverage_end_jd, jd }`, `NonFiniteTime`, `NonFiniteEvaluation`, `LengthMismatch { expected, found }`, `InvalidMatrix` |
| `PckConvertError` | `xtask` (`pck/error.rs`) | `BadMagic`, `InvalidFileLength`, `UnsupportedSummaryFormat { nd, ni }`, `BadEndianness`, `Truncated`, `SummaryOutOfRange`, `SummaryCycle`, `BadSummary`, `UnsupportedPckType { found }`, `InvalidRsize`, `ZeroRecords`, `TooManyRecords`, `DegreeOutOfRange`, `TrailerInvalid`, `NonFiniteValue`, `SegmentBoundsMismatch`, `SizeOverflow`, `EpochsMismatch`, `NonUniformPckSegment`, `OverlappingPckSegments`, `SegmentWordOverlap`, `UnsupportedBaseFrame`, `ConversionSelfCheck`, `InvalidSegment`, `AllocationFailed`, `BadTf`, `TfTooLarge`, `UnsupportedTfChain`, `TfMismatch`, `BodyRequired`, `BodyMismatch`, `ManifestInvalid`, `MetadataTooLarge`, `ContainerBuild`, `Io` |
| `StarError` | `octant-stars` / `octant::stars` | `InvalidField`, `NonFinite`, `OutOfRange`, `Container(DataError)` |
| `EventsError<E>` | `octant-events` / `octant::events` | `InvalidWindow`, `InvalidOptions`, `WindowTooLong`, `TooManyEvents`, `BudgetExceeded`, `NonFinite`, `OutOfRange`, `Frame(FrameError)`, `NoRoot`, `Ambiguous`, `NoConvergence`, `Source(E)` |
| `StarsError`/`CheckError` | `xtask` (`stars/error.rs`) | типизированные ошибки парсинга `hip2.dat`/Gaia/провенанса/метаданных/сборки/записи/проверки контейнера/`OCTSTR1`/`OCTAUX1` |

Обработка:

- `LoadError::Data(error)` оборачивает `DataError`; `LoadError::MmapFailed`
  хранит `std::io::Error` и отдаёт его через `Error::source()`. У
  `SystemError::Planet`/`Moon` `source()` возвращает исходную ошибку.
- `octant::EvalError` — это **только** VSOP87-ошибка; типы ELP и planetary
  называются одинаково, но лежат в `elp2000::EvalError` и
  `planetary::EvalError`.
- `OutOfRange` содержит `body_id` и границы `start_jd..=end_jd` вместе с
  запрошенным `jd`; границы включительны. Для всех аналитических теорий
  (включая ELP/MPP02) вне окна используйте заимствованный view из
  `dataset.extrapolate()`; численные SPK/INPOP/EPM и PCK (`PckError::
  OutOfRange` с `coverage_start_jd`/`coverage_end_jd`) не экстраполируют.
- В `SystemError` ошибки запроса (`LengthMismatch`, `MissingTheory`,
  `MissingMoon`, `UnsupportedBody`, `OutOfRange`) проверяются **до** первой
  записи; `Planet`/`Moon` (например `Degenerate`) могут возникнуть после
  частичной записи матрицы.

Пример обработки без паник:

```rust
use octant::system::{Parallelism, System, SystemError, Target};
use octant::JulianDate;

fn sample(system: &System<'_>, targets: &[Target]) -> Result<(), SystemError> {
    let dates = [JulianDate::J2000];
    let mut out = vec![Default::default(); targets.len()];
    match system.states_batch(targets, &dates, &mut out, Parallelism::Sequential) {
        Ok(()) => Ok(()),
        Err(SystemError::OutOfRange { target, jd, .. }) => {
            eprintln!("{target} вне окна валидности на JD {jd}");
            Ok(())
        }
        Err(error) => Err(error),
    }
}
```

## 7. Батч-API и атомарность

Во всех теориях батч-методы пишут в **вызывающий** буфер и не аллоцируют.
Проверки длины, наличия тела и валидности диапазона выполняются до первой
записи; ошибка валидации оставляет выходной буфер нетронутым.

| Крейт | API | Валидация до записи | Параллельность |
|---|---|---|---|
| VSOP87 | `states_into(body, times, out)` | длина, все `times` | нет; на 4 эпохи за проход |
| VSOP87 | `states_for_bodies_into(bodies, time, out)` | длина, все тела | одно тело — без rayon; ≥ 2 тел — `parallel`: rayon по телам (без порога) |
| ELP2000 | `state_batch(times, out)` | длина, все даты | `parallel` + `times.len() >= PARALLEL_MIN_DATES` (128) |
| Planetary | `state_batch(body, times, out)` | длина, поддержка тела, все даты | `parallel` + `>= 128` дат |
| Planetary | `state_batch_parallel(body, times, out)` / `state_batch_parallel_with(body, times, out, workspace)` | длина, поддержка тела, все даты | `parallel`: всегда (порог `PARALLEL_MIN_DATES` обойдён; Shared — секции 4-датного блока вокруг общей `trig4`, Dense — блоки дат); `_with` берёт workspace вызывающего потока вместо TLS |
| Planetary | `states_for_bodies_at(bodies, time, out[, workspace])` | длина, тела (до range), дата | всегда sequential |
| Planetary | `states_for_bodies_batch(bodies, times, out)` | длина матрицы, тела, все даты×тела | `parallel` + `>= 128` дат |
| Planetary | `states_batch(times, out)` | матрица по `bodies().len()`, все даты×тела | `parallel` + `>= 128` дат |
| System | `states_batch(states, targets, dates, out, parallelism)` / `states` / `_auto` / `_vec` | длина, поддержка, наличие датасетов, все окна | см. §8 |

Детали:

- **VSOP87**: `states_into` возвращает `LengthMismatch`/`OutOfRange` до записи;
  результаты совпадают с `state` (до последних битов ядра). `File::dataset()`
  не кэширует разобранный `Dataset` — сохраните его.
- **ELP2000**: `state_batch` возвращает `LengthMismatch`/`OutOfRange` до записи;
  параллельная и последовательная ветки вызывают одну и ту же функцию, поэтому
  результаты бит-идентичны.
- **Planetary**: `state_batch`/`states_for_bodies_at`/матрицы проверяют длину,
  поддержку тела и все даты до первой записи. `EvalError::Degenerate`
  обнаруживается только во время вычисления и может оставить частично
  заполненный `out`. Для матриц раскладка **date-major**:
  `out[date * width + target]`; у `states_batch` `width = dataset.bodies().len()`
  и порядок — `dataset.bodies()`. `state_batch`, `states_batch` и
  `states_for_bodies_batch` при `Strategy::Shared` обрабатывают даты блоками
  по 4 (четыре даты — четыре lane одного прохода по `S`/`C`/`index` и общей
  таблице аргументов; хвост <4 и `Strategy::Dense` идут одиночным путём).
  При `parallel` и `>= 128` датах `Shared` раскладывает по пулу суммы секций
  каждого 4-датного блока вокруг одной таблицы `trig4` в workspace
  вызывающего потока, а `Dense` — сами 4-датные блоки.
  `state_batch_parallel` — аддитивный вариант с тем же контрактом валидации и
  бит-идентичным результатом, но с обойдённым порогом 128: при `parallel` и
  `Strategy::Shared` он включает ту же секционную параллельность (внутри
  нового пути — с более мелким chunk'ом заливки `trig4`, 512 аргументов против
  4096 у прежнего пути), а без `parallel` совпадает с `state_batch`.
  `state_batch_parallel_with` дополнительно принимает `&mut Workspace`
  вызывающего потока вместо TLS (в `System` это workspace из `WorkerScratch`);
  при `Strategy::Dense` параллельные воркеры всё равно используют свои TLS-
  workspace, потому что один `Workspace` сериализует доступ. Результаты
  бит-идентичны одиночным вызовам; подробности — в
  [`planetary.md`](planetary.md).
- **System**: `states_batch` и `states` возвращают `SystemError`; ошибки
  запроса атомарны (буфер не тронут), ошибки вычисления — нет. `states_batch_vec`
  и `states_vec` аллоцируют `Vec` и возвращают `SystemBatch`/`Vec`. В
  `SystemBatch` доступны `get(date, target) -> Option<&SystemState>`,
  `date_states(date)`, `as_slice()`, `into_states()`, `date_count()`,
  `target_count()`, `len()`, `is_empty()`, а также `Deref<Target = [SystemState]>`,
  `AsRef`, `IntoIterator`. `SystemBatch::new(states, targets, dates)` проверяет
  форму через checked multiplication.
- Для циклов по датам в планетарных теориях используйте один `Workspace` на
  поток (`state_with`, `elements_with`, `states_for_bodies_at_with`) — это
  устраняет аллокации и на `std`, и на `no_std`.
- В `System` короткие серии (< `BATCH_MIN_DATES = 4` дат) идут прежними
  путями: `Parallelism::Dates` готовит группировку целей по теориям один раз
  за вызов и переиспользует `WorkerScratch` (workspace + буфер состояний) на
  каждого работника; `Sequential` использует тот же планировщик без rayon,
  поэтому детерминирован и годится как эталон.
- Длинные серии (`>= BATCH_MIN_DATES` дат, есть планетарная цель) переключаются
  на 4-датный batch-путь `octant-planetary`: `Sequential` идёт блоками по
  четыре даты в порядке запроса через `Planetary::state_batch` и
  `Elp82b::state_batch` (без rayon, те же TLS-workspace'ы); остальные режимы
  обрабатывают планетарные цели ограниченными чанками (до 256 дат) через
  `Planetary::state_batch_parallel_with` (workspace берётся из
  `WorkerScratch`), затем Луну через `Elp82b::state_batch` (для рядов `>= 128`
  дат, иначе параллельным циклом по 4-датным блокам). Фазы последовательны,
  выполняются внутри одного rayon-воркер-контекста (`rayon::join` с пустой
  второй ветвью) на том же глобальном пуле; рабочая память ограничена чанком
  256 состояний на поток на цель, а не длиной ряда.
  Порог 4 выбран по замерам: 1 дата остаётся на прежнем пути, 2–3 даты не
  дают полного 4-датного блока и на `Auto` регрессируют, 4 даты — первый
  выигрышный случай.

## 8. Многопоточность

### Что можно шарить

`Dataset`, `Elp82b`, `Planetary` и `File` после создания неизменяемы;
вычисления принимают `&self`, не используют разделяемых изменяемых буферов, и
результат каждого слота зависит только от его `(body, date)`. Один и тот же
датасет можно использовать с разных потоков. Для `Planetary` и `System`
`parallel`-ветки возвращают бит-идентичные результаты последовательным
(в тестах это проверяется сравнением).

### TLS и рабочее пространство

- `octant-planetary`: при `std` `state()` и `elements()` используют
  `thread_local!` `RefCell<Workspace>` — один `Workspace` на поток, аллокаций
  после первого вызова нет, в том числе внутри rayon-воркеров. На `no_std`
  thread-local отсутствует: `state()`/`elements()` создают временный
  `Workspace` на вызов; используйте `state_with`/`elements_with`.
- `octant::system`: `WorkerScratch` (`Workspace` + `Vec<State<Cartesian>>` +
  ограниченные staging-векторы `planet_batch`/`moon_batch` для
  параллельного длинного пути) — тоже `thread_local!`; в `Dates`/`Sequential`
  он переиспользуется по датам, в `Targets`/`Both` вызываются
  `Planetary::state` (с его TLS) и `Elp82b::state` (без scratch). План и
  группы целей хранят до 16 целей inline (`InlineList`), для длинных запросов
  список переполняется в heap; 1-датный план в `Sequential`/`Dates` не
  аллоцирует (0 аллокаций против 6/336 Б ранее), steady-state 64/1000 — 0/0.
  Длинный
  последовательный путь использует `state_batch`/`Elp82b::state_batch` с их
  TLS-`Workspace`, а длинный параллельный путь передаёт `WorkerScratch`
  `Workspace` в `Planetary::state_batch_parallel_with` и держит там же staging
  чанков.
- `octant-spk`/`octant-jpl` не используют TLS: `Workspace` передаётся
  вызывающим (`*_with`), методы без `_with` создают временное рабочее
  пространство на вызов. `Workspace` — `Copy` и не выделяет память; один
  экземпляр не стоит разделять между потоками одновременно (он изменяемый).
  Кэши: топология пути/`FastPathCache`, табличные/MDA-брекеты,
  план Эрмита и коэффициенты Ньютона, разобранная запись MDA, дескриптор
  `ChebTable` (`ChebTableCache`).
- `octant-vsop87` и `octant-elp2000` не имеют изменяемых scratch-буферов
  (у VSOP87 при невыровненных/чужих-endian данных декодирование идёт в
  стековые массивы; у ELP калиброванные амплитуды материализуются при
  загрузке). `octant-elpmpp02` хранит предвычисленные полиномы фаз в `Cow`
  (`Owned` из `from_bytes`, `Borrowed` из `OnceLock`-кэша `File`); вычисление
  и батчи не выделяют память (`state_batch` бит-идентичен `state`).

### Rayon-пул и переменные окружения

- `ensure_parallel_pool()` есть в `octant-planetary` (пути
  `state_batch`, `state_batch_parallel`/`_with`, `states_batch`,
  `states_for_bodies_batch`), в `octant::system` (`Dates`/`Targets`/`Both`,
  длинный параллельный batch-путь) и в `octant-data` (параллельная валидация
  контейнеров ≥ 2 MiB и ≥ 2 секций при `std` + `parallel`, включая
  `rayon::join` SHA-256/валидация). Он выполняется один раз через
  `Once`: вызывает `octant_data::parallel::rayon_thread_limit()`.
  - Если установлен `RAYON_NUM_THREADS` или legacy `RAYON_RS_NUM_CPUS`,
    `rayon_thread_limit()` возвращает `None`; библиотека не вызывает
    `build_global()` и оставляет конфигурацию rayon (включая обработку
    некорректных/нулевых значений) ему самому.
  - Иначе берётся `physical_core_count()`: на Linux считаются уникальные пары
    `(physical_package_id, core_id)` из
    `/sys/devices/system/cpu/cpu*/topology`, при неудаче — `physical id`/
    `core id` (или `cpu cores`) из `/proc/cpuinfo`, иначе
    `std::thread::available_parallelism`; результат зажат в
    `1..=logical` и всегда ≥ 1.
  - Строится глобальный пул `num_threads(threads)`; если приложение уже
    инициализировало свой глобальный пул, `build_global()` возвращает ошибку,
    которая игнорируется, и используется существующий пул.
- `octant-vsop87::states_for_bodies_into` (≥ 2 тел; одно тело идёт без rayon) и
  `octant-elp2000::state_batch` используют глобальный пул rayon напрямую, **без**
  `ensure_parallel_pool`. Порог для ELP — `PARALLEL_MIN_DATES = 128`; у VSOP87
  порога нет (более одного тела уже раскладывается по пулу). Все эти пути
  делят один глобальный
  пул с параллельной валидацией `octant-data`; первая инициализация пула
  (кем угодно из них) в свежем процессе стоит ~2–3 мс один раз.

### `Parallelism` в `octant::system`

Порог включения rayon — `PARALLEL_MIN_TASKS = 2` элемента на выбранной оси
(при выключенной фиче `parallel` всё выполняется последовательно). Вызов
никогда не входит во второй rayon-пул: `Dates` вызывает последовательный
`Planetary::states_for_bodies_at_with`/`Elp82b::state`, `Targets`/`Both` —
`Planetary::state`/`Elp82b::state`, а длинный batch-путь выполняет свои
последовательные фазы внутри одного воркер-контекста того же глобального
пула.

| Режим | Ось параллелизма | Что внутри задачи |
|---|---|---|
| `Sequential` | нет | даты по порядку, цели сгруппированы по теории; один `Workspace` на группу; никогда не входит в rayon |
| `Dates` | одна задача на дату | цели даты сгруппированы по теориям (группировка готовится один раз за вызов); на группу — `Workspace` работника, каждая общая таблица аргументов тела считается один раз; Луна — `Elp82b::state` |
| `Targets` | даты по порядку, задача на цель | `Planetary::state` / `Elp82b::state` |
| `Both` | одна плоская задача на пару `(date, target)` | то же |
| `Auto` | выбирает `Mode` по форме запроса | см. ниже |

Таблица выше описывает короткие серии. На длинных сериях
(`dates >= BATCH_MIN_DATES = 4` и есть планетарная цель) все не-`Sequential`
режимы используют общий длинный batch-путь: планетарные цели — чанками до 256
дат через `Planetary::state_batch_parallel_with` (секции 4-датного блока
параллелятся вокруг общей `trig4` в workspace вызывающего потока), затем Луна
— через `Elp82b::state_batch` при `>= 128` датах либо параллельным циклом по
4-датным блокам; `Sequential` идёт тем же 4-датным путём последовательно, без
rayon. Чанки и staging ограничены 256 состояниями на поток, поэтому 1000-датный
вызов не аллоцирует матрицу целиком; после прогрева повторный вызов не делает
аллокаций (кроме самой выходной `Vec` у `states_batch_vec`). `Parallelism::Auto` по-прежнему
разрешается функцией `Parallelism::resolve`, но результат `resolve` на длинной
серии только выбирает `Sequential` или параллельный batch-путь. Moon-only
запрос в не-`Sequential` режиме остаётся на коротком пути, чтобы сохранить
параллельность по датам.

`Parallelism::Auto` ровно по коду `Parallelism::resolve(targets, dates)`:

1. `dates <= 1 && targets <= 1` → `Sequential` (включая `1×1` и пустой запрос);
2. иначе `dates == 1` → `Targets`;
3. иначе `targets > 1 && dates * targets >= AUTO_BOTH_MIN_PAIRS` (4) → `Both`;
4. иначе → `Dates`.

`Parallelism` и `SystemError` — `#[non_exhaustive]`, как и `Target`,
`SystemState`, `SystemUnits`; в `match` предусматривайте `_`.

## 9. Производительность и бенчмарки

### Выбор ядра

- Каждый датасет выбирает ядро один раз при загрузке по консервативной оценке
  максимального аргумента: `Strategy::Avx2` (4×`f64`, AVX2+FMA) — основное,
  `Strategy::Sse41` (2×`f64`, SSE4.1+FMA) — fallback, `Strategy::Scalar`
  (portable-полином) — последний, `Strategy::Reference` — platform/libm
  `sin`/`cos` при `NaN` или `|x| > LIMIT = 1e8` рад (без `std`/`libm`
  reference-ядро переходит на portable-полином до `LIMIT`).
- `simd` включает компиляцию и runtime-dispatch; `force-scalar` запрещает
  выбор SIMD, оставляя код скомпилированным для линта/CI.
- `Dataset::kernel_name()` / `Planetary::kernel_name()` показывают фактически
  разрешённое ядро (`avx2`, `sse4.1`, `scalar`, `reference`); у ELP возможно
  `avx2`/`scalar`/`reference`, а `kernel_name()` отражает выбор на этапе
  загрузки (при экстраполяции ELP может переключиться на `reference` по
  состоянию).
- `octant-series` также предоставляет `PolyPhaseBank` (5 плоскостей `f64`
  `c0..c4` для фазы `Σ c_k t^k` на терм) и `KernelSet::poly_phase(&bank, t,
  amplitudes) -> (sum, rate)`: AVX2+FMA — 8 термов/итерацию, SSE4.1 — 2,
  portable/Scalar/Reference, `no_std`/`libm`; `poly_phase` проверяет
  согласованность банка и длину амплитуд. `octant-elpmpp02` использует это
  ядро после однократного разложения фаз секций при загрузке (порядок Fortran
  `READFILE`), с `ArgumentBound` по `max|ck|`; существующие
  `sin_cos`/`linear_phase`/`multi_arg_phase`/Чебышёв не менялись.
- Планетарные: `Strategy::Shared` (по умолчанию) считает `sin`/`cos` один раз
  на уникальный `(φ0, φ1)` (переиспользование 7,96× на VSOP2013 и 12,36× на
  TOP2010); `Strategy::Dense` — эталонная стратегия, побитово идентичная;
  с OPT-C однодатный `Dense` батчит по 32 члена через `sin_cos_batch` с тем
  же порядком аккумуляторов/свёртки (ранее был ~3× медленнее).
- Пакетные пути планетарных теорий (`state_batch`, `state_batch_parallel`,
  `states_batch`, `states_for_bodies_batch`) при `Shared` объединяют по 4 даты
  в один проход (`FourDateTrig`, `KernelSet::sin_cos_4dates`,
  `KernelSet::sum_terms_4dates` из `octant-series`): плоскости `S`/`C`/`index`
  читаются один раз на группу, хвост <4 дат и `Dense` используют однодатный
  путь; точность и побитовая эквивалентность одиночным вызовам сохранены.
  `System` подключает этот путь с `BATCH_MIN_DATES = 4` дат; P4 (System,
  чередующийся A/B) даёт 2,12× на 64 датах и 2,18× на 1000 датах в `Auto`
  (1,90× и 1,87× в `Sequential`) при побитово идентичном выходе и нулевых
  выделениях рабочего пространства после прогрева; замеры P1 (до/после) и P4
  (System) — в [`benchmarks.md`](benchmarks.md).
- Внутренний `KernelKind::sin_cos` определён как полоса 0 `sin_cos4`, поэтому
  `Shared`/`Dense` и однодатный/четырёхполосный пути согласованы.
- Однодатная сумма членов `Strategy::Shared` планетарных теорий использует
  безопасные `KernelSet::sum_terms_1date_u16`, `sum_terms_1date_pairs`,
  `sum_terms_1date_sine` (`ZERO_C`) и `sum_terms_1date_cosine` (`ZERO_S`) из
  `octant-series`: семантика `Σ(S·sin + C·cos)` (или односторонняя сумма),
  скалярная 4-аккумуляторная группировка `i % 4` со свёрткой
  `(a0 + a1) + (a2 + a3)`, mul+add без FMA — результат **побитово**
  совпадает со скаляром на AVX2 (`hadd_pd` + перестановка для пар, 4 члена на
  вектор), SSE4.1, portable/Scalar/Reference, `no_std`, `libm` и
  `force-scalar`. Проверка индексов имеет два режима: проверяемые
  `sum_terms_1date_*` валидируют индексы вектором (`max_epu16`) на каждом
  вызове, а предвалидированные варианты (Y3) её пропускают.
  `_mm256_i32gather_pd` отвергнут (~2× медленнее на Zen+), prefetch — тоже
  (~20% медленнее). В `octant-planetary` подключены нативные slice-пути
  `SectionData::sum_terms`, native-LE быстрый путь `fill_trig_planes` и
  предвалидированный токен; байтовый запасной путь для невыровненных/BE
  прежний; в Y3 `Dense`/4-датные/параллельные пути не тронуты (в OPT-C
  `Dense` получил батч 32 через `sin_cos_batch`, а `fill_trig_4dates` —
  нативный fast-path; см. OPT-C ниже).
- **Y3 — предвалидированные индексы (историческая база до OPT-C):** в
  `octant-series` добавлен публичный
  `ValidatedTermIndices<'a>` (приватные поля; создаётся только
  `KernelSet::validate_term_indices(index: &[u16], table_len: usize) ->
  Option<ValidatedTermIndices<'_>>`, проверяет все индексы `< table_len`, предел
  65 536; методы `as_slice/len/is_empty/table_len`). Четыре безопасных метода
  `sum_terms_1date_{u16,pairs,sine,cosine}_prevalidated(..., &ValidatedTermIndices)`
  проверяют за O(1) длины плоскостей и `trig.len() >= table_len`, затем идут в
  SIMD/переносимый код без повторного сканирования индексов; проверяемые
  методы сохранены; x86-ядра используют `const CHECK: bool`. Новых
  `unsafe`/allow нет (3 файла / 5 allow + 1 xtask). В `octant-planetary`
  `SectionData::new` валидирует план индексов один раз (нативный срез → токен;
  откат для невыровненных/BE остаётся проверяемым байтовым путём), `sum_terms`
  использует предвалидированные пути, `Dataset::build`/`arguments`
  документируют инвариант `trig.len() == ArgumentTable::len()`,
  `forbid(unsafe_code)` сохранён. Профиль одного Jupiter `state_with`:
  `validate_indices_u16_avx2` занимал 6,59% циклов и исчез; `sum_terms`
  66,5%→73%, `batch_avx2` 11,7→14,2%, `elements_at` 12,8→10,5%, инструкций
  −1,27–1,45%. Парные медианы (шумный хост): однодатные планетарные
  15/16 сценариев положительны, медиана +1,98%, геом. среднее +2,18%
  (Mercury `state_with` +3,43%, Jupiter `state_with` +0,93%, EMB `state_with`
  +5,46%, System 1date Seq +3,56% / Auto +3,87%); батч 4/64/512, VSOP87, ELP,
  System 64/1000 — Δинструкций 0% (шум ±5%); хеши выходов база/текущий
  побитово идентичны. `Dense` (`elements_dense`/`dense_sum`) в Y3 оставался
  скалярным/эталонным; в OPT-C он получил батч по 32 члена через
  `KernelSet::sin_cos_batch` (порядок аккумуляторов/свёртки сохранён,
  бит-идентично; см. OPT-C ниже). `elements_at`/`fill_trig_planes` в Y3 не
  менялись (в OPT-C `fill_trig_4dates` получил нативный fast-path).
- **OPT-A — ELP/MPP02 и общее SIMD-ядро полиномиальных фаз:** публичный
  `PolyPhaseBank<'a>` (пять плоскостей `f64` `c0..c4`, `count`, `cosine`,
  `is_consistent()`, `plane(k)`) и
  `KernelSet::poly_phase(&bank, t, amplitudes) -> (sum, rate)` в
  `octant-series` (AVX2+FMA — 8 термов за итерацию, хвосты 4/1; SSE4.1 — 2
  терма; portable/Scalar/Reference; `no_std`/`libm`; существующие
  `sin`/`cos`, `linear_phase`, `multi_arg_phase` и Чебышёв не менялись;
  инвентарь `unsafe` не изменился). `octant-elpmpp02` раскладывает фазу каждой
  секции один раз при загрузке в 5 плоскостей (порядок Fortran `READFILE`),
  хранит коэффициенты в `Cow` (`Owned` из `from_bytes`, `Borrowed` из
  `OnceLock`-кэша `File`), `ArgumentBound` — по `max|ck|`; `state`/`state_batch`
  — 0 аллокаций, `state_batch` бит-идентичен `state`. Парные замеры (release,
  `taskset`, min из 3–5, шумный хост): `state_cartesian` 633 945 → 314 994 нс
  (2,01×), `state_batch[1/4/64/256/1024]` 1,83–2,17×; инструкций ~1,43M →
  ~0,67M (≈2,15× меньше, ~18,6 на терм). Загрузка: `from_bytes` `HeaderOnly`
  4,19 → 2,55 мс (1,64×), `Payload` 5,58 → 4,02 мс (1,39×), аллокации 3 → 1
  (блок 1 436 040 Б); `File::dataset` первый — 1, повторный — 0 (~0,08–0,27
  мс). Точность: Table 8 LLR 4,35e-6 км / 1,72e-4 км/сутки, DE405 1,94e-5 км /
  1,75e-4 км/сутки (допуск 1e-3); реплика Fortran `READFILE`/`EVALUATE` на
  41+16 датах — в допусках 1e-4 км / 1e-3 км/сутки (официальная сетка в этом
  раунде не запускалась, `ELPMPP02_REFERENCE_DIR` не задан); счётчики
  инструкций ELP2000/VSOP87/планетарных теорий идентичны.
- **OPT-B — SPK/JPL/INPOP/EPM (текущие вычисления и аллокации загрузки):**
  кодировка 3 `ChebVelocity` (SPK type 20, EPM2021/EPM2021H) — zero-copy
  `ChebVelocityFast` (непрерывный срез, O(1) индекс) и `chbigr3` (3 компоненты
  за проход, бит-в-бит), общий enum `FastCheb`; `Tabular` — 3-компонентные
  ядра `lgresp3`/`lgrint3`/`hrmesp3`/`hrmint3`/`lgrint_planned3`/
  `hrmint_planned3`, const-generic стековые буферы (окно ≤ 8), contiguous-срезы
  и блочный индекс; plan-путь type 18 использует кэшированный `1/denom`, из-за
  чего последние биты отличаются (тесты допусков проходят); MDA — contiguous и
  запись прямо в `Workspace`; `ChebTable` — `ChebTableCache` в `Workspace`,
  3-компонентный Кленшоу state+derivative за проход; `states_many` группирует
  запросы по `(target, center)` (до 8 групп×4 даты, без heap); `octant-jpl`
  строит битовую маску planet-centered банков при создании. Загрузка:
  `from_bytes` аллокации 43/43/60 → 5–6 (DE440s/INPOP/EPM; `File` 46 → 9);
  `Workspace` 2856 → 2880 Б. Парные min CPU time: EPM2021 Луна `single_ws`
  274,7 → 110,5 нс (2,49×), `single_nows` 318,6 → 147,5 нс (2,16×),
  `batch4/64/1024` 2,38–2,57×, `states_many` 4 тела/grouped 2,19×/2,41×;
  DE440s/INPOP `single` ~1,0×/0,95× (шум), `batch` 0,90–0,98, `states_many`
  1,45×/1,39×; `octant-jpl` DE440s Mars/Jupiter `single` 1 209 → 89,7 нс
  (13,5×) / 1 167 → 81,9 нс (14,25×), Mars `batch64` 1,43×; синтетика — enc3
  2,1–2,7×, tab8 2,3–2,4×, tab13 ~2×/1,3×, tab18 2,2–2,8×, MDA 1,3–1,6×,
  ChebTable 1,6–2,2×; `Kepler`/`Elements` не менялись, остальные выходы
  бит-идентичны (кроме последних битов type 18).
- **OPT-C — аналитика, System и предвыделение (текущая загрузка/аллокации):**
  VSOP87 — слияние валидации и кэша в один проход `build_checked`, нативные
  срезы для `max_argument`/sine-плоскости (fallback для невыровненных/BE),
  `states_for_bodies_into` для одного тела без rayon; ELP2000 — предвыделение
  `Vec` main(3)/linear(33); планетарные — предвыделение `bodies`/`sections`,
  нативный fast-path `fill_trig_4dates`/parallel (без `from_le_bytes` для
  выровненных, fallback), `Dense` (`dense_with`) батчит 32 члена через
  `KernelSet::sin_cos_batch` (бит-идентично); System — `InlineList` до 16
  целей inline, spill в heap для длинных, 1-датный план в `Sequential`/`Dates`
  — 0 аллокаций (было 6/336 Б), 64/1000 steady-state 0/0. Парные замеры:
  VSOP2013 EMB `Dense state_with` 5,071 → 3,252 мс (0,64×, −8,7 % инструкций),
  `Dense batch64` 551,1 → 415,8 мс (0,75×); TOP2013 Jupiter `Dense state_with`
  0,715 → 0,389 мс (0,54×); `Shared`/VSOP/ELP/System 64/1000 — паритет в шуме,
  биты совпали; batch4/64 планетарных −2,2 % инструкций (шум). Загрузка:
  VSOP87A `Dataset::from_bytes` 2,24 → 1,36 мс (0,65×), `File::dataset` warm
  0,85 → 0,38 мс (0,45×), `File` open+dataset `Payload` 2,08 → 1,75 мс,
  `HeaderOnly` 1,29 → 0,97 мс; ELP82B `from_bytes` аллокации 9/38 408 →
  5/26 416 Б, `File` 12 → 8; VSOP2013 `from_bytes` 54/333 376 → 12/148 456 Б,
  TOP2013 34/250 736 → 8/94 552 Б; System 1 дата Seq/Dates 6/336 → 0/0.
  Остаточные аллокации: `File::open` 3/376 Б, планетарный parallel-batch
  4–5 вызовов/6–7,6 КБ (rayon), `Planetary::bodies()` `Vec`. Бит-идентичность:
  14/14 хешей base/current совпали, оракул 420/420, `.ctl`/дальний диапазон,
  ELP Table H — passed; `cargo test --workspace --all-features --locked` —
  812 passed / 0 failed / 2 ignored, `xtask` 103, `fuzz_like` 1264 seeds,
  fmt/clippy/rustdoc/`no_std` зелёные.
- **Y2 — v5 + SHA-NI (историческая база загрузки/конвертера; шумный хост):**
  v4→v5 DE441 `Container::parse Payload` 2254,6→832,1 мс (2,71×;
  изолированно 1 поток 2520 мс → 8 потоков 557 мс = 4,53×, 4 потока 754 мс),
  `Ephemeris::from_bytes` 2200,4→788,6, `File::open_path+ephemeris`
  2305,3→852,0, отложенная `verify_payload` 2195,5→880,1, `HeaderOnly`
  245,7→254,4 (~1,04 шум); DE440 `Payload` 81,6→28,4 мс (2,88×),
  `open+ephemeris` 84,2→33,0; DE440s `Payload` 24,5→11,9 (2,05×),
  `open+ephemeris` 24,5→10,2 (2,39×), отложенная проверка 25,0→11,2;
  VSOP2013 dataset 42,47→26,19 мс (1,62×, 13 чанков), TOP2010 4,70→3,66
  (1,28×); VSOP87A/ELP dataset ~1,0× (1 чанк, +32–64 Б);
  состояние/HeaderOnly без регрессий. `spk convert` с SHA-NI+чанками: de440s
  0,691→0,129 с (5,35×), de440 1,832→0,290 с (6,32×), de441 44,414→6,318 с
  (7,03×), RSS de441 ~3,26 ГБ (mmap входа), SHA выхода детерминирован;
  `rewrap-v5`: планетарные 0,02–0,14 с, de440s 0,08, de440 0,44, sat441 1,9,
  jup365 3,6, de441 9,04 с.
- Итоги X1–X3 (историческая база эпохи v4 до Y2; шумный хост, читать
  отношения):
  компактные записи уменьшили суммарный набор JPL 6 278 667 328 → 5 912 367 104 Б
  (−5,834%), загрузка `de441` `parse Payload` медиана 4311 → 3086 мс при
  побитово идентичных коэффициентах/состояниях; однопроходная загрузка
  аналитики дала VSOP2013 `Payload` 134,598 → 88,993 мс (0,669), TOP2013
  17,462 → 11,848 мс (0,700), VSOP2010 77,999 → 55,560 мс (0,725), VSOP87A
  2,492 → 2,086 мс (0,746), ELP82B 1,805 → 1,600 мс (0,907); однодатные
  SIMD-суммы планетарных теорий дали Jupiter 1450 → 1004 мкс (медиана,
  1,44×), Mercury 1254 → 795 мкс (1,58×), Mars 1183 → 906 мкс (1,31×), EMB
  1159 → 934 мкс (1,24×) при сокращении инструкций Jupiter-state
  10,476B → 5,469B (−47,8%) и побитово идентичных хешах по всем телам.
  Полные таблицы — в [`benchmarks.md`](benchmarks.md).

### Как читать цифры

Замеры в [`benchmarks.md`](benchmarks.md) и README сделаны на ноутбуке
(AMD Ryzen 5 3500U, Zen+, 4C/8T) с частотным троттлингом; абсолютные значения
зависят от governor/частоты/нагрузки. Сравнивайте **отношения** и
фиксируйте рядом с числом машину, тулчейн, governor, `kernel_name()`,
SHA-256 архива/контейнеров и версию данных. Ориентиры текущего состояния
(аналитика): VSOP87A Earth `state` ≈ 15 мкс, ELP2000 `state` ≈ 143 мкс (AVX2,
37 872 члена), планетарный Mercury `state_with` ≈ 726 мкс; ELP/MPP02 — см.
OPT-A выше (на тихом хосте при базе ~281 мкс ожидается ~140–150
мкс/состояние), численные SPK/JPL — OPT-B (EPM2021 `single_ws` 110,5 нс;
DE440s/INPOP21a `single` ~112/62,7 нс; абсолютные значения шумные). Полные
таблицы — в [`benchmarks.md`](benchmarks.md).

Регрессия v4 (историческая база до v5; двойной harness, тихий прогон,
минимум из 9 серий, нс; база master `6b6d58b`): существующие
теории/`System`/время загрузки в пределах шума (0,90–1,06), отдельные выбросы
на шумном хосте повторились в норме; разбор заголовка VSOP +2–5 % из-за
128-байтовых секций; размеры закоммиченных файлов +0,03–0,22 %. Примеры:
VSOP87A `state` 22,15→21,38 мкс, `states_into_64` 1,422→1,439 мс, ELP
`state` 235,1→237,3 мкс, планетарный `state_with` 1,385 мс (паритет),
batch4 3,422→3,415 мс, batch64 55,49→58,69 мс (шум), parallel512
299,7→307,5 мс, System `Auto` 1000 дат 2,566→2,347 с (0,915), `Sequential`
2,174→2,132 с, планетарный `parse Payload` 53,29→53,11 мс,
`file_dataset payload` 78,58→74,55 мс; VSOP87 file payload 2,315→2,342 мс,
ELP payload 2,071→2,060 мс. Точность между ядрами не обязана быть побитово
идентичной (FMA, порядок суммирования, собственные полиномы `sin`/`cos`,
1 ULP); тесты сравнивают с допусками, а данные воспроизводятся побайтово.

Численный/JPL слой (O1/O2 — историческая база до Y2 и OPT-B, база `a8f1cbf`,
release, taskset, 9 чередующихся раундов; хост шумный, loadavg 12–20 —
читайте отношения, а не абсолютные значения; текущие вычисления и аллокации
загрузки — OPT-B выше, Y2 — историческая база загрузки): `de440s` одно
состояние теперь 1621/2127→191/223 нс (8,5×/9,5×), с
`Workspace` 777/899→162/192 нс (4,8×/4,7×); `de440` одно 8,5×/4,9×; Moon с
`Workspace` ~4,3–5,4×, Mars ~2,6–4,5×; батч `de440s` 4/64/1024 2,7–3,3×;
`states_many` 4×1 7,3–9,5×, 4×4 сгруппированный/чередующийся
3,4–3,6×/6,4–6,5×; `mar099s` 2,5–4,1×, `jup349` 2,5–4,6×; Tabular
`codes_300ast` 8,2–8,5× (Workspace)/6,5–6,9× (батч 64); `sat393` Elements
2,1×/1,35×; `ison` MDA 2,2×/1,8×; `siding` MDA ~1,8×; `c2013a1` 3,1–3,7×
одно/~1,9× батч 1024; AVX2 против candidate scalar ~4,1× одно, 2,0–3,1×
батч. Точность база против candidate: 2675 состояний по всем реальным
контейнерам, `worst_abs` 9,54e-7 км (`de440s`/`de440`), относительная
≤1,75e-13 (Tabular), `sat393`/`ison` 0, `juno` 1,78e-15; счётчики инструкций
аналитических ELP/VSOP не изменились.

Загрузка/конвертер эпохи v4 (историческая база до Y2; Y2 и OPT-C выше): DE440s
`File::open+ephemeris` 43,5→35,1 мс (1,29×), DE440 232→175 мс (1,47×), DE441
`parse Payload` 4245→3804 мс (~1,11×), `File::open+ephemeris` 3731→3698 мс
(медиана в шуме; min 3423→2855 мс, 1,20×); чанковая валидация `c2013a1`
30,4→13,6 мс (2,2×), `sat480` 36,1→15,2 мс (2,4×), `sat393_daphnis`
0,104→0,032 мс, `ison` 0,89→0,11 мс; конвертер `de440s` 0,50→0,33 с (1,5×),
`de440` 1,66→0,82 с (2×; ранее 3,7× при меньшей нагрузке), `de441`
71,1→51,3 с (1,39×; ранее база ~61 с), RSS не вырос (~3,25 ГБ, mmap входа);
`HeaderOnly` в шуме 0,97–1,03×; SHA-256 остаётся последовательным
(~1,5–1,6 ГБ/с с SHA-NI). Исторически против прежнего контейнера Чебышёва:
одно состояние 3,7×, батч 4/64/1024 8,8–10,7×, AVX2 против scalar
~1,6–1,7× на батче; старая конвертация DE441 ~40,3 с на тихом хосте.

### Запуск бенчмарков и порог производительности

```bash
cargo bench -p octant-tests                     # VSOP87 A-E (Criterion eval)
cargo bench -p octant-tests --features parallel # + rayon batch-группы
cargo bench -p octant-tests -- a/j2000/state/Earth
cargo bench -p octant-elp2000 --features bench-kernels,parallel
cargo bench -p octant-planetary                 # нужны контейнеры в OCTANT_PLANETARY_DIR
cargo bench -p octant-tests --bench system      # System, нужны planetary + ELP

# performance gate (release, ignored by default, threshold 1.8x):
cargo test --release -p octant-tests --features bench-kernels --test perf -- --ignored --nocapture
```

- У `octant-vsop87` нет собственного bench-target: используйте `octant-tests`.
- `bench-kernels` (включён по умолчанию в `octant-tests`) открывает
  `state_with_kernel` для сравнения ядер; это не стабильный API.
- Бенчмарки/тесты планетарных данных читают `OCTANT_PLANETARY_DIR` (по
  умолчанию `/tmp/octant-planetary-out` у `octant-planetary` и
  `/tmp/opencode/planetary-out` у `system`), сырые `.ctl` для `reference` —
  `OCTANT_PLANETARY_DATA` (по умолчанию `/tmp/octant-planetary-data`).
  `cargo bench -p octant-tests --bench system` использует
  `DataRoot::with_max_file_size(..., 256 MiB)` и `File::open_path`, поэтому не
  зависит от дефолтного лимита 128 MiB; при отсутствии файлов бенчмарк
  печатает путь и завершается успешно.
- Бенчмарк `system` учитывает `OCTANT_SYSTEM_BENCH_ROUNDS` для числа серий.
- Бенчмарки не включают загрузку/проверку checksum и разовую селекцию ядра,
  если это явно не указано; смотрите группы и `Throughput::Elements` в
  [`benchmarks.md`](benchmarks.md).

## 10. Инварианты безопасности

- **Белый список `unsafe` (код крейтов):** ровно **3 файла / 5 `#[allow(unsafe_code)]`**:
  - `octant-data/src/mmap.rs` — 1 разрешение: создание mmap только для чтения
    (`MmapOptions::map`, без `map_mut`/записи);
  - `octant-data/src/container.rs` — 3 разрешения: проверенные zero-copy
    хелперы `F64Array::as_slice`, `I16Array::as_slice`, `U16Array::as_slice`
    (проверяют little-endian, длину и выравнивание, возвращают
    `Option<&[T]>`, иначе вызывающий декодирует через `from_le_bytes`);
  - `octant-series/src/sincos/x86.rs` — 1 разрешение: интринсики AVX2/SSE4.1,
    доступные только после `is_x86_feature_detected!`.
  `octant-core`, `octant-vsop87`, `octant-elp2000`, `octant-elpmpp02`,
  `octant-planetary`, `octant-spk`, `octant-jpl`, `octant-catalog`,
  `octant-pck`, `octant-time`, `octant-frames`, `octant-stars`,
  `octant-events`, `octant-apparent`, `octant-observer`, `octant` и
  `system` — `#![forbid(unsafe_code)]`;
  `octant-data` и `octant-series` — `#![deny(unsafe_code)]` только с этим
  белым списком. Отдельно **`xtask`**:
  `xtask/src/main.rs` держит `#![deny(unsafe_code)]`, единственное разрешение —
  `xtask/src/spk/mmap.rs` (mmap входов SPK только для чтения). CI-задача
  `unsafe-audit` проверяет оба белых списка.
- **mmap только для чтения:** файл открывается только для чтения, отображается
  через `MmapOptions::map`; в Unix последний компонент открывается с
  `O_NOFOLLOW` плюс проверки симлинков; в Windows точки повторного разбора
  проверяются до открытия, но финальная гонка замены компонента между
  проверкой и `open` остаётся задокументированным остаточным риском
  (`THREAT_MODEL.md` T-02, Windows вне релизной матрицы). До/после открытия и
  отображения сравниваются снимки device/inode/size/mtime; изменения дают
  `LoadError::SizeChanged`/`ConcurrentModification`. Специальные файлы, пустые
  файлы и симлинки отклоняются.
- **Ограничение путей:** `DataRoot` канонизируется; имена вендоренных файлов —
  по белому списку; явные пути из окружения и `open_path` обязаны лежать
  внутри корня, `..`/абсолютные выходы → `PathNotAllowed`, симлинк →
  `SymlinkNotAllowed`. Сети и неявного поиска нет.
- **SIGBUS:** mmap отражает файл; если файл урезать/переписать после
  отображения, чтение может дать `SIGBUS` (Unix) или несогласованные данные.
  Храните каталог данных неизменяемым/только для чтения; если это невозможно —
  используйте `copy-fallback` (ценой копии в память) или монтирование только
  для чтения. Это задокументированный остаточный риск, а не повреждение памяти
  (отображение только для чтения).
- **Контрольная сумма — целостность, а не подлинность:** SHA-256 полезной
  нагрузки + внешний `SHA256SUMS` ловят порчу/подмену, но атакующий с правом
  записи в каталог может пересчитать хеш полезной нагрузки; подписи нет.
  Парсер контейнера не паникует на произвольных байтах, проверяет
  границы/выравнивание/переполнение и возвращает типизированную `DataError`;
  для компактных фиксированных записей проверяются
  `record_stride >= payload`, `record_stride % 8 == 0`, ненулевое значение и
  нулевой хвост устаревших дополненных записей (включая чанковый параллельный
  путь). SIMD-суммы членов проверяют все индексы `u16` до доступа к таблице
  (вне границ → паника, без чтения за границами); `./fuzz/run-fuzz-like.sh` и
  `./scripts/check-crate-contents.sh` — вспомогательные проверки.
- **Чанковый SHA-256 v6:** `payload_sha256` — корень над дайджестами 4-MiB
  чанков (домен `OCTANT-V6-CHUNKED-SHA256`, `CHUNK_SIZE`, `hashed_len`,
  `chunk_count`, дайджесты), таблица дайджестов лежит после содержимого по
  `chunk_table_offset` (байты заголовка 120..128), бит 2 флага заголовка
  обязателен; парсер проверяет смещение/размер/дополнение/границы содержимого
  и `required_features = 0`, `Verify::Payload` — все чанки и корень; при
  `std`+`parallel` и `chunk_count > 1` чанки хешируются параллельно на rayon,
  ошибки/порядок детерминированы, структурная ошибка приоритетнее
  `ChecksumMismatch`; `Verify::HeaderOnly` не хеширует. v1..v5 отклоняются
  (`UnsupportedVersion { found, supported: 6 }`), `OCTCAT1`/`OCTEXT1`/
  `OCTAUX1`/`OCTPCK1`/`OCTSTR1` валидируются в том же последовательном/параллельном
  конвейере; неизвестный `aux_kind` → `UnsupportedAuxKind`, неподдержанная
  схема → `UnsupportedAuxSchema`, структурные ошибки → `CorruptAuxBank`,
  `NaN`/`±Inf` → `NonFiniteAuxValue` (коды `field` зависят от `aux_kind`).
  `OCTAUX1` поддержан для `(aux_kind = 3, aux_schema = 1)` (PCK) и
  `(aux_kind = 4, aux_schema = 1)` (звёздный каталог); EOP/leap — нет.
- **Звёздный каталог:** `octant-data` валидирует `OCTSTR1` (заголовок,
  SoA-колонки/выравнивание/нулевые промежутки, сортировка/уникальность
  `source_id`, диапазоны/конечность, флаги, канонический UTF-8 пул имён,
  эпохи/`validity`, `aux_index = 0/0`); парсер zero-copy, без `alloc`/`unsafe`,
  без паник. `octant-stars::File` использует `DataRoot::new_numeric`-лимит
  (16 GiB по умолчанию, `OCTANT_MAX_FILE_SIZE` переопределяет), белый
  список (`stars.octant`) и `OCTANT_STARS_FILE`/`OCTANT_STAR_CATALOG_FILE`
  внутри `OCTANT_DATA_DIR`, `Verify::Payload` по умолчанию/`OnceLock`-кэш,
  `HeaderOnly` — явный режим. Реальные Hipparcos-2/Gaia — fetch-only;
  `xtask stars` отклоняет `--out` внутри git/`data/`/`dist/`/`.crate`,
  читает входы как регулярные файлы с лимитами (Hipparcos 64 MiB,
  Gaia 4 GiB, строка 64 KiB, поле 1024 B, провенанс/метаданные 1 MiB) и
  пишет атомарно с повторной проверкой. `scripts/fetch-star-catalog.sh`
  требует `--accept-license`, пишет только в кэш вне git/`data/`/`dist/`/
  `.crate`/symlink, `.part` + rename, один HTTPS GET для TAP с `TOP N`
  (без пагинации), проверяет заголовок Gaia CSV; полный Gaia не
  скачивается. `octant-events` — безусловно `no_std`, без `alloc`/`unsafe`,
  ошибки/лимиты/окно типизированы; замыкания вызывающего — граница доверия,
  ошибки заворачиваются в `EventsError::Source`.
- **PCK-ориентация:** `xtask pck`/`octant-pck` проверяют DAF/PCK type 2/20
  (LE/BE), `.tf` (только identity `MATRIX`-цепочки), `OCTAUX1`/`OCTPCK1`
  (заголовки/смещения/порядок/покрытие/конечность/лимиты), `base_frame_id = 1`,
  chunked SHA-256 v6; вне покрытия — `OutOfRange`, без экстраполяции; матрица
  проверяется на ортонормальность/`det = +1` (`InvalidMatrix`). `.bpc/.tf` и
  сконвертированные `.octant` — fetch-only, не входят в git/`data/`/`.crate`/
  архив; `octant-pck` не содержит `unsafe` и собственного ERFA-кода/таблиц,
  `LICENSE-ERFA` ему не требуется.
- **Предвалидированные индексы Y3:** `ValidatedTermIndices<'a>` создаётся
  только `KernelSet::validate_term_indices`, `*_prevalidated` методы проверяют
  длины плоскостей и `trig.len() >= table_len` за O(1) и не сканируют индексы
  повторно; `octant-planetary` хранит токен для нативных LE-плоскостей и
  сохраняет проверяемый байтовый путь для невыровненных/BE; SIMD-индексы вне
  границ по-прежнему вызывают панику без чтения за границами.
- **Полиномиальные фазы OPT-A:** `KernelSet::poly_phase` проверяет, что
  `coefficients.len() == 5 * count` (checked multiply) и
  `amplitudes.len() == count`; SIMD-загрузки в `x86.rs` читают только внутри
  этих границ (unaligned load), нового `unsafe`/allow нет.
- **Астрономический слой (`octant-time`, `octant-frames`, `octant-stars`,
  `octant-events`, `octant-apparent`, `octant-observer`):** все шесть
  крейтов `#![forbid(unsafe_code)]`; `octant-time`/`octant-frames`/
  `octant-apparent`/`octant-events` безусловно `#![no_std]` без
  `alloc`/`std`/`libm`; `octant-stars` — `no_std`-ядро по умолчанию
  (`default = []`) плюс `std`/`mmap`/`copy-fallback` только для загрузчика
  `File`; `octant-observer` — `#![no_std]` ядро плюс опциональная `std` (только
  владеющие `EopFile`/`LeapFile` и чтение регулярных файлов с лимитом
  размера). В библиотеке нет сети и автоматической загрузки; парсеры
  `eop` принимают недоверенные байты (`&[u8]`) и пишут в срез вызывающего:
  проверяются лимиты `max_bytes`/`max_rows`/длина строки 512/`id`, UTF-8,
  ASCII-числа без `NaN`/`Inf`/экспонент, календарная сверка MJD, строгая
  монотонность и `max_gap_mjd`, физические пределы, частичные CIP-поправки
  и политика прогнозов; ошибки — `EopError`, без паник. `EopFile`/
  `LeapFile` отклоняют не-регулярные файлы и симлинки по метаданным, но
  проверка метаданных и `open` не атомарны (TOCTOU/симлинк-гонка —
  остаточный риск). `ApparentPlace` включает суточную аберрацию
  (`observe` её не повторяет); рефракция при ненулевом давлении ограничена
  истинной высотой >3° (`ObserverError::OutOfRange`); `exact_space_motion`
  возвращает `ApparentError::UnsupportedOption`; C04 12h —
  `UnsupportedSampling`.
  Входы проверяются на конечность/диапазон (`TimeError`/`FrameError`,
  `InvalidOrientation`, `GeodeticDomain`, `StarError`, `ObserverError`,
  `ApparentError`, `RiseSetError`); таблицы leap/EOP валидируются на
  непустоту/id, диапазон дат, монотонность и физические пределы
  (`EopTable`: `|UT1−UTC| <= 2 с`, `|xp|,|yp| <= 1″`, `|dx|,|dy| <= 100 mas`;
  `Eop::new`: `|UT1−TAI| <= 1000 с`; `LeapTable`: `|offset| <= 100 с`,
  `|rate| <= 1 с/сутки`, шаг `+1 с`); конструкторы `Epoch` отклоняют
  экстремальные значения, UTC `jd_parts`/`from_jd_parts` необратимы внутри
  leap second; вне покрытия — `MissingEop`/`LeapSecondUnknown` без
  экстраполяции. Детерминированная математика не использует
  `mul_add`/платформенный `libm`; `fmod` точен по IEEE, большие аргументы
  `sin_cos` обрабатываются Payne–Hanek (нефинитные → `NaN`), бесцикловая
  нормализация насыщает `day` и не зацикливается на экстремальных входах.
  Вендоренный ERFA v2.0.1 (`data/erfa/`, BSD-3-Clause, 6 файлов / 226 900 Б,
  включая `nut00a.c` и `tables_2000a.rs`) проверяется по `SHA256SUMS` при
  `cargo xtask erfa gen/check`; в `.crate` входят только сгенерированные
  `tables.rs`/`tables_2000a.rs` и `LICENSE-ERFA` (в `octant-time`,
  `octant-frames`, `octant-apparent`, `octant-observer`), а `data/erfa/` —
  нет. Подробности — [`astronomy.md`](astronomy.md),
  [`observer.md`](observer.md) и
  [`design/security-astronomy.md`](design/security-astronomy.md).
- Полная модель угроз и остаточные риски — в
  [`../THREAT_MODEL.md`](../THREAT_MODEL.md) и [`../SECURITY.md`](../SECURITY.md).

## 11. Воспроизводимость данных и `xtask`

`cargo xtask` — псевдоним из `.cargo/config.toml` на отдельный workspace
`xtask/` (закреплённый `sha2 = "=0.10.9"` с SHA-NI для входных/выходных
хешей, `publish = false`; `memmap2` для mmap входов SPK только для чтения).

| Команда | Что делает |
|---|---|
| `cargo xtask convert` | Исходные VSOP87 → v6 `data/vsop87/octant/vsop87a..e.octant` + манифест + SHA256SUMS (псевдоним `vsop87 convert6`) |
| `cargo xtask check` | VSOP87: SHA-256 исходников, разбор, пересборка в памяти, побайтовое сравнение с закоммиченными, манифест, валидация контейнеров, SHA256SUMS (псевдоним `vsop87 check6`) |
| `cargo xtask elp82b convert` | Исходные ELP2000-82B → v6 `data/elp82b/octant/elp82b.octant` + манифест + SHA256SUMS |
| `cargo xtask elp82b check` | ELP2000-82B: хеши, детерминированная пересборка, структурный разбор, сверка членов с исходным парсером, перекрёстная проверка period/phi1 |
| `cargo xtask elpmpp02 convert --raw <dir> --out <dir|file.octant> [--variant llr|de405|all]` | Исходные ELP/MPP02 → v6 `elpmpp02-<variant>.octant` + `manifest.toml` + `SHA256SUMS` (`OCTBANK5`, `arg_set = 2`, `param_set = 2/3`, 14 секций, 35 901 член); отказывается писать внутрь git-репозитория |
| `cargo xtask elpmpp02 check --raw <dir> --out <dir> [--variant ...]` | ELP/MPP02: SHA-256 исходников, детерминированная пересборка, побайтовое сравнение, разбор v6/метаданных, побитовое совпадение членов, manifest/SHA256SUMS, Table 8 |
| `cargo xtask planetary convert --raw <dir> --out <dir>` | VSOP2013/2010, TOP2013/2010 → контейнеры v6 (`OCTBANK5`, чанковый SHA-256); отказывается писать внутрь репозитория |
| `cargo xtask planetary check --raw <dir> --out <dir>` | Проверка планетарного конвертера/формата |
| `cargo xtask spk convert --raw <spk|dir>... --out <file.octant> [--fixed-frame ...] [--skip-unsupported-frames] [--source-manifest FILE]` | Потоковый DAF/SPK → v6 `OCTNUM5` (псевдоним `jpl convert`; type 21/`MAXDIM`/`DLSIZE`/`N`; SHA-NI, таблица чанков/корень, хеш входа в фоновых потоках; `--source-manifest` переносит provenance Horizons) |
| `cargo xtask catalog build --mpcorb FILE --sbdb FILE --provenance FILE --out FILE` | Сборка `small-bodies.octant` (`OCTCAT1`) из MPCORB/SBDB; нужен хотя бы один источник; атомарная запись `.part` → rename |
| `cargo xtask catalog verify --in FILE` | Независимая проверка v6-контейнера/`OCTCAT1` (заголовок, чанки/корень, SoA/индексы/строки, метаданные) |
| `cargo xtask catalog inspect --in FILE [--resolve QUERY]...` | Счётчики/размеры/SHA-256 и примеры резолвинга (по умолчанию Chiron) |
| `cargo xtask spk inspect <spk|dir>...` | Сводки DAF/имена входов SPK |
| `cargo xtask spk dump <file.octant>` | Секции/численные банки контейнера v6 |
| `cargo xtask pck inspect <file.bpc> [--in FILE] [--raw FILE] [--tf FILE] [--body ID] [--json]` | DAF/PCK header, summary, трейлер, покрытие, углы/матрица; при `--tf` — имена/алиасы |
| `cargo xtask pck convert --in FILE.bpc [--raw FILE.bpc] --out FILE.octant [--body ID] [--tf FILE] [--source-manifest FILE]` | DAF/PCK type 2/20 (LE/BE) → v6 `OCTAUX1`/`OCTPCK1` атомарно; `--tf` проверяет KPL/алиасы; без `--tf` нужен `--body` |
| `cargo xtask pck check --in FILE [--raw FILE] [--inspect]` | Специализированная проверка сырого `.bpc` или v6-контейнера PCK (заголовки, покрытие, порядок, chunked SHA-256) |
| `cargo xtask stars inspect --in FILE [--id ID] [--json]` | Проверка v6-контейнера `OCTSTR1`/`OCTAUX1` и сводка/запись |
| `cargo xtask stars convert [--hipparcos FILE] [--gaia FILE] [--provenance FILE] --out FILE [--gaia-epoch YEAR] [--strict] [--no-hipparcos-names] [--gaia-delimiter auto\|csv\|tsv\|ecsv]` | Hipparcos-2 `hip2.dat` и/или Gaia CSV/TSV/ECSV → v6 `OCTAUX1`/`OCTSTR1` атомарно; guard git/`data/`/`dist/`/`.crate`; проверка провенанса |
| `cargo xtask stars check --in FILE` | Независимая проверка v6-контейнера, сырого `OCTSTR1` или сырого `OCTAUX1` (автоопределение) |
| `cargo xtask dump <file.octant> [--terms N]` | Просмотр заголовка/секций/членов |
| `cargo xtask elp82b dump <file>` | Просмотр контейнера ELP |
| `cargo xtask erfa gen` | Проверяет `data/erfa/SHA256SUMS`, разбирает вендоренные C-файлы ERFA v2.0.1 и атомарно перезаписывает `crates/octant-time/src/tables.rs`, `crates/octant-frames/src/tables.rs` и `crates/octant-frames/src/tables_2000a.rs` (из `nut00a.c`) |
| `cargo xtask erfa check` | Пересобирает все три таблицы ERFA в памяти и побайтово сравнивает с закоммиченными (`check` проверяет `tables_2000a.rs` всегда, даже без фичи `iau2000a`); при расхождении печатает путь/первый байт и возвращает 1 |

Скрипт звёздного каталога (не `xtask`):

```bash
scripts/fetch-star-catalog.sh --dest DIR --accept-license \
    [--hipparcos] [--gaia-file FILE | --gaia-query FILE | --all] \
    [--force] [--dry-run]
```

Кэш по умолчанию `$OCTANT_STARS_CACHE` или `~/.cache/octant-stars`;
Hipparcos-2 закреплён на CfA-зеркале VizieR (`ReadMe`, `hip2.dat.gz`,
ограниченный gunzip до `hip2.dat`; SHA-256 pinned; канонический CDS URL
отдавал 404 в проверочной сессии); Gaia — только локальный файл ≤ 256 MiB
или одна ADQL-выборка с ровно одним `TOP N` (по умолчанию до 200 000,
потолок 10 000 000; один HTTPS GET, без пагинации); `--accept-license`
обязателен для реального запуска; отказ писать в git/`data/`/`dist/`/
`.crate`/symlink; `.part` + rename, `SHA256SUMS`, `SHA256SUMS.stars`,
`manifest.json`. Данные не входят в git/`data/`/`.crate`/архив; Hipparcos
(статус лицензии неясен) и Gaia (CC BY-NC 3.0 IGO) не перелицензируются.
См. [`stars.md`](stars.md).

Скрипт EOP/leap (не `xtask`):

```bash
scripts/fetch-iers-eop.sh --dest DIR [--kind finals|c04|leap|all]... \
    --accept-license [--force]
scripts/fetch-iers-eop.sh --dry-run [--dest DIR] [--kind ...]
```

`--out` — псевдоним `--dest`; жёсткий HTTPS allowlist (`finals2000A.all`,
`eopc04.1962-now`, `leap-seconds.list`), TLS без `-k`, лимит 64 MiB, до 3
попыток, `<file>.part` + атомарное переименование, `SHA256SUMS`,
`manifest.json` и `<file>.json`; запись в git-репозиторий запрещена; данные
не входят в git/`data/`/`.crate`/архив.

Скрипт лунной PCK (не `xtask`):

```bash
scripts/fetch-lunar-pck.sh --dest DIR --accept-license \
    [--source epm|epm2021|inpop|inpop21a|inpop21a-m100|naif|naif-de421|all] \
    [--force] [--dry-run] [--help]
```

Кэш по умолчанию `$OCTANT_PCK_CACHE` или `~/.cache/octant-pck`; allowlist —
EPM2021 `moonlibr_epm2021.bpc/.tf`, INPOP21a m100 архив
`inpop21a_TDB_m100_p100_spice.tar.gz` (извлекаются только `.bpc`/`.tf`),
NAIF DE421 `moon_pa_de421_1900-2050.bpc`; `--accept-license` обязателен,
`--dest` вне git-репозитория, `.part` + атомарное переименование, pinned
размер/SHA-256, `SHA256SUMS`/`SHA256SUMS.pck`/`manifest.json` (совместим с
`--source-manifest`); для `ftp.iaaras.ru` — TLS fallback `-k` по ошибке TLS
или `OCTANT_FETCH_INSECURE_TLS=1` с предупреждением, размер/SHA-256 всё равно
проверяются; `ftp.imcce.fr` и `naif.jpl.nasa.gov` — только проверенный TLS.
EPM2021H/m1000 `.bpc` не качаются; `.bpc/.tf`/сконвертированные `.octant` не
входят в git/`data/`/`.crate`/архив.

Данные и воспроизводимость:

- Все контейнеры — `format_version = 6`, `term_schema = 9`, банк
  `bank_version = 5`: аналитический `OCTBANK5`, численный `OCTNUM5`,
  каталог `OCTCAT1`, PCK `OCTAUX1` (`aux_kind = 3`, `aux_schema = 1`,
  `OCTPCK1`) или звёздный каталог `OCTAUX1` (`aux_kind = 4`,
  `aux_schema = 1`, `OCTSTR1`), обязательный бит 2 флага заголовка
  (`CHUNKED_SHA256`),
  `required_features = 0`, `chunk_table_offset` в байтах 120..128, таблица
  32-байтных дайджестов 4-MiB чанков и корень `OCTANT-V6-CHUNKED-SHA256` в
  `payload_sha256`; поля расширения `ext_off`/`ext_len`/`required_features` и
  TLV `OCTEXT1`; EOP/leap и прочие `aux_kind`/схемы
  отклоняются типизированно. Устаревшие
  v1..v5, старые схемы членов и банки отклоняются при загрузке
  (`UnsupportedVersion { found, supported: 6 }`,
  `UnsupportedTermSchema`/`UnsupportedBankVersion`/`UnsupportedNumericEncoding`
  для схемы/ревизии/кодировки); таблица аргументов >65 536 даёт
  `BadSharedArgumentCount`.
- VSOP87: 5 файлов, 208 823 члена, 726 секций, 5 308 032 Б (размер v5 сохранён;
  размеры 1 083 776 / 897 600 / 1 202 752 / 815 680 / 1 308 224; SHA-256 в
  `docs/container.md` §9). ELP2000-82B: 36 секций, 37 872 члена, 1 135 616 Б
  (SHA-256 файла `c43c9353…200ba4a3`, корень полезной нагрузки
  `f1fd0e5e…f6b228d`). Всего закоммиченных контейнеров 6 443 648 Б.
- Планетарные контейнеры доступны только через загрузку и не вендорятся:
  VSOP2013 52 411 520 Б (52,41 МБ), VSOP2010 50 777 280 Б (50,78 МБ), TOP2013
  6 752 320 Б (6,75 МБ), TOP2010 5 461 440 Б (5,46 МБ), всего 115 402 560 Б
  (115,40 МБ); 27 секций с `ZERO_S`, остальные 1 910 — `INTERLEAVED_SC`;
  `scripts/fetch-planetary-data.sh` закрепляет SHA-256 всех вышестоящих
  файлов.
- `convert` пишет атомарно (временный файл + переименование); `check`
  сравнивает побайтово; `A` для VSOP87 считается как `sqrt(S²+K²)` для
  детерминизма. Вычисление не обязано быть побитово идентичным между
  платформами/ядрами; воспроизводимы именно **данные**.
- Упаковка: `./scripts/package-data.sh` (дважды собирает детерминированный
  ustar с режимом 0644, uid/gid 0, mtime 0, `zstd -19 -T1`, сравнивает байты)
  → `dist/octant-data-v6.tar.zst` + `dist/SHA256SUMS`; архив
  (**2 980 858 Б**, SHA-256
  `df6345b4ad9e1f795312296adebb8b224a35e010986245592a157d32b3356069`)
  содержит 13 файлов (6 контейнеров, 3 манифеста, NOTICE, 2 PROVENANCE,
  SHA256SUMS) и никогда не содержит данные VSOP/TOP, JPL/DE, Horizons SPK,
  каталог MPCORB/SBDB или EOP/leap-данные IERS. Манифесты v6: `format_version = 6`,
  `container = "v6"`, `term_layout` v6, `bank_version = 5`,
  `term_schema = 9`. `./scripts/verify-data.sh` проверяет архив без
  распаковки, включая таблицу чанков/корень, размеры и манифесты; архив v5
  удалён.
- ELP/MPP02 только через загрузку: `scripts/fetch-elpmpp02.sh` (9 файлов,
  3 674 705 Б, SHA-256/Content-Length, кэш `$OCTANT_ELPMPP02_CACHE`/
  `~/.cache/elpmpp02`/`/tmp/elpmpp02`, `SHA256SUMS.elpmpp02`),
  `cargo xtask elpmpp02 convert/check`; локальные v6-контейнеры
  `elpmpp02-llr.octant`/`elpmpp02-de405.octant` по 1 444 928 Б каждый
  (14 секций, 35 901 член; SHA-256 пересчитывается, в git не входят). Имена в
  `octant-data::path::ALLOWED_FILE_NAMES`.
- INPOP21a/EPM2021/EPM2021H только через загрузку:
  `scripts/fetch-numerical-sources.sh`, `scripts/convert-numerical-sources.sh`
  (вызывает `xtask spk convert`); локальные v6-контейнеры 26,5/265,5 МБ
  (INPOP21a ±100/±1000, 13 секций), 153,8 МБ (EPM2021, 22 секции) и
  10 941 680 064 Б (EPM2021H, 22 секции, покрытие JD −3 100 000…8 000 000,
  конвертация 81,626 с; размеры v5 сохранены, SHA-256 пересчитывается) в
  `~/.cache/{inpop21a,epm}-converted`; `.bpc` лунной либрации этим
  SPK-конвейером не преобразуется (отдельно `scripts/fetch-lunar-pck.sh` +
  `xtask pck convert`/`octant-pck`, см. [`pck.md`](pck.md));
  `epm2021h.bpc` в этой работе не скачивался. Fetch-скрипт для EPM-хостов при
  ошибке TLS автоматически повторяет запрос с `-k`
  (`OCTANT_FETCH_INSECURE_TLS=1` — принудительно), проверяя размер/SHA-256.
- PCK-ориентация только через загрузку: `scripts/fetch-lunar-pck.sh`
  (allowlist EPM2021/INPOP21a m100/NAIF DE421, `--accept-license`, кэш вне
  git, `.part`, pinned размер/SHA-256, `SHA256SUMS`/`manifest.json`; EPM-хост
  с TLS fallback по ошибке/`OCTANT_FETCH_INSECURE_TLS=1`, INPOP/NAIF только
  verified TLS) и `cargo xtask pck convert`/`inspect`/`check`; локальный
  `lunar.octant` не коммитится и не архивируется. EPM2021H/m1000 `.bpc` не
  проверялись и не качаются.
- Звёздный каталог только через загрузку: `scripts/fetch-star-catalog.sh`
  (Hipparcos-2 CfA-зеркало pinned; Gaia локальный файл ≤ 256 МиБ или один
  TAP-запрос с `TOP N`; `--accept-license`, кэш вне git, `.part`, pinned
  SHA-256, `SHA256SUMS(.stars)`/`manifest.json`) и `cargo xtask stars
  convert/inspect/check`; реальные данные и `stars.octant` не коммитятся,
  не входят в `.crate`/архив. Hipparcos-2 — статус лицензии неясен,
  Gaia — CC BY-NC 3.0 IGO (ESA/Gaia/DPAC); полный Gaia не поддерживается.
- JPL/SPK только через загрузку: `scripts/fetch-jpl-ephemeris.sh`,
  `scripts/convert-jpl-ephemeris.sh`, `cargo xtask spk convert` (псевдоним
  `jpl convert`, `--source-manifest`), `cargo xtask spk inspect/dump`;
  `rewrap-v5`/`rewrap-v6` отсутствуют. Малые тела: `scripts/fetch-horizons-spk.sh`
  (Horizons API, чанки ≤ 200 лет, `manifest.json`) + `xtask spk convert
  --source-manifest`; каталог: `scripts/fetch-small-body-catalog.sh` (MPCORB/
  SBDB, `--accept-license`) + `xtask catalog build|verify|inspect`; см.
  [`small-bodies.md`](small-bodies.md).
  конвертер потоковый (mmap, планирование в первом проходе, слияние,
  временный файл + переименование), `OCTANT_SPK_FILE`/`OCTANT_JPL_FILE`.
  Конвейер `spk convert`: SHA-256 входа считается в фоновых ограниченных
  потоках параллельно разбору/планированию/записи; `PayloadWriter` форматирует
  содержимое в 4-MiB промежуточные буферы, выделенный работник пишет их и за
  один проход (без дополнительного прохода) считает SHA-256 каждого 4-MiB
  чанка через `sha2`/SHA-NI, затем пишет таблицу чанков, дополнение и корень.
  Выход детерминирован и побайтово идентичен по содержимому; новых `unsafe`
  нет. Локальные кэши эпохи v5 (`~/.cache/jpl-converted-v5`,
  `~/.cache/v5-planetary`) v6-парсером не читаются; конвертер пишет v6
  (`~/.cache/jpl-converted-v6`). `rewrap-v5` удалён. См. `docs/jpl.md`,
  `docs/data.md`, `docs/small-bodies.md` и `docs/benchmarks.md` (Y2).
- `octant-spk/tests/writer_roundtrip.rs` подключает исходники
  `xtask/src/container4.rs`, `xtask/src/sha256.rs` и `xtask/src/spk/*` по
  относительным путям (`#[path = "../../../xtask/..."]`). Это тест
  монорепозитория, а не автономного опубликованного крейта: при публикации
  `octant-spk` отдельно от репозитория этот тест нужно исключить/заменить
  фикстурами.
- `data/erfa/` — вендоренные исходники ERFA v2.0.1 (тег `v2.0.1`, коммит
  `9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`): `LICENSE` (BSD-3-Clause),
  `dat.c`, `dtdb.c`, `nut00a.c` (118 469 Б, SHA-256
  `a1538ec0277745db974ab76ca4b678a7602249bccecf9474e2b0268f9c2032ef`),
  `nut00b.c`, `s06.c`, `SHA256SUMS`, `PROVENANCE.md` (6 файлов, 226 900 Б).
  C-файлы не компилируются; `cargo xtask erfa gen` генерирует
  `crates/octant-time/src/tables.rs` (`DTDB_TERMS` 787,
  `IERS_LEAP_ENTRIES` 42), `crates/octant-frames/src/tables.rs`
  (`NUT00B_TERMS` 77, `S06_S0`..`S06_S4` 66, `S06_SP` 6) и
  `crates/octant-frames/src/tables_2000a.rs` (236 092 Б; `NUT00A_TERMS` 678,
  `NUT00A_PLANET_TERMS` 687; подключается только под
  `#[cfg(feature = "iau2000a")]`), `check` сверяет побайтово все три файла.
  `data/erfa/` не входит в `.crate` и релизный архив; копии `LICENSE-ERFA`
  лежат в `octant-time`, `octant-frames`, `octant-apparent`,
  `octant-observer`. Атрибуция/происхождение — [`astronomy.md`](astronomy.md)
  §7, [`observer.md`](observer.md) §8 и
  [`../data/erfa/PROVENANCE.md`](../data/erfa/PROVENANCE.md). Менять
  ERFA-данные нужно синхронно с `SHA256SUMS`, `PROVENANCE.md` и
  перегенерацией таблиц.
- EOP/leap-данные IERS только через загрузку: `scripts/fetch-iers-eop.sh`
  (URL allowlist `finals2000A.all`, `eopc04.1962-now`, `leap-seconds.list`;
  `--dest/--out`, `--kind`, `--accept-license`, `--force`, `--dry-run`;
  `.part` + rename, `SHA256SUMS`, `manifest.json`, лимит 64 MiB, отказ
  писать в репозиторий/`data/`). Библиотека их не скачивает и не содержит;
  парсеры — `octant-observer::eop` (`parse_*_into` и `EopFile`/`LeapFile`
  под `std`), см. [`observer.md`](observer.md) §3.
- Манифесты (`manifest*.toml`) — происхождение/инспекция, во время выполнения не
  читаются.

## 12. Как добавить теорию или формат (кратко)

Новая теория в существующем контейнере:

1. Добавьте идентификаторы (`theory_id`, при необходимости новые `frame`/
   `units`/`arg_set`/`param_set`) в `octant-data::ids` и валидацию в новый
   крейт `octant-<theory>` (паттерн: `octant-core`, `octant-data`,
   `octant-series`; `from_bytes`/`from_store`; `File` с `DataRoot`/env
   confinement; `EvalError` с `#[non_exhaustive]`; `alloc` при необходимости).
2. Переиспользуйте `KernelSet`/`Strategy` из `octant-series` и аналитический
   банк `OCTBANK5` (`LinearView`/`MultiArgView`, zero-плоскости, `U16Array`
   индексы, `INTERLEAVED_SC`), не дублируйте SIMD/`unsafe`; теория-специфичный
   код — только декодирование фаз/коэффициентов и сборка состояния. Для
   численных данных используйте `octant-spk` (`OCTNUM5`) и новый
   `NumericEncoding`, если нужен новый layout.
3. Добавьте конвертер в `xtask` по образцу
   `xtask/src/{vsop87,elp82b,planetary,catalog}`; зафиксируйте raw SHA-256,
   детерминированную запись и SHA256SUMS.
4. Подключите данные: имя контейнера в allowlist `DataRoot`, env-переменную
   `OCTANT_<THEORY>_FILE` (через `DataRoot::from_env` + `open_path`),
   документацию, лицензию/происхождение (`NOTICE`, `docs/licenses.md`), тесты
   (структурные/оракульные/`file_env`/доктесты), при публичной фиче —
   реэкспорт в `octant`.
5. Для смешанной системы добавьте вариант `Target`/`SystemState` (enum'ы
   `#[non_exhaustive]`, это не breaking change), обновите `System` и
   `docs/system.md`; проверьте атомарность и `source()` у ошибок.

Новый формат контейнера (или ревизия банка):

1. Меняйте `octant-data/src/container.rs` / `numeric.rs` / `index.rs` (парсер,
   константы, валидация, возможно новые `Verify`-режимы/варианты `DataError`),
   `xtask/src/container4.rs` (писатель) и `docs/container.md` синхронно;
   держите `no_std`-парсер и последовательный путь allocation-free (параллельный
   путь при `std` + `parallel` может аллоцировать только ограниченный результат
   по числу секций и инициализировать rayon-пул) и никаких новых `unsafe` вне
   allowlist (включая отдельный `xtask/src/spk/mmap.rs`).
2. Сохраните обратную совместимость или явно отклоняйте старые версии
   типизированными ошибками (`UnsupportedVersion`/`UnsupportedTermSchema`/
   `UnsupportedBankVersion`); новые форматы (как v6 с `OCTEXT1`/`OCTCAT1`)
   поднимают `format_version` и `supported`, без dual-reader; обновите
   `scripts/package-data.sh` и
   `scripts/verify-data.sh` (allowlist имён/размеров/хешей), `docs/data.md`,
   `THREAT_MODEL.md` (формат — security-relevant изменение), тесты
   `octant-data`/`octant-tests` и fuzz-корпус; для служебных банков обновите
   `octant-catalog`/`DataError`.
3. Пересоберите committed контейнеры (`cargo xtask check`,
   `cargo xtask elp82b check`, при наличии данных — `planetary check`),
   проверьте `SHA256SUMS`/архив и бенчмарки; при изменении горячего пути
   зафиксируйте новые замеры в `docs/benchmarks.md`.

## 13. Полезные команды и документы

```bash
cargo test --workspace --all-features --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo fmt --all -- --check
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features --locked
cargo test --doc --workspace --all-features --locked
cargo test -p octant-tests --test oracle --locked
cargo test -p octant-time -p octant-frames -p octant-stars \
    -p octant-events -p octant-apparent -p octant-observer --all-features --locked
cargo test --doc -p octant-time -p octant-frames -p octant-stars \
    -p octant-events -p octant-apparent -p octant-observer --all-features --locked
cargo test -p octant-observer --no-default-features --features std,iau2000a --locked
cargo test -p octant-apparent --no-default-features --features iau2000a --locked
cargo test -p octant-stars --no-default-features --locked
cargo test -p octant-stars --no-default-features --features std,mmap --locked
cargo test -p octant-events --no-default-features --locked
cargo test -p octant-events --no-default-features --features iau2000a --locked
cargo test --manifest-path xtask/Cargo.toml stars
cargo xtask erfa gen
cargo xtask erfa check
cargo check -p octant --no-default-features --features time --locked
cargo check -p octant --no-default-features --features frames --locked
cargo check -p octant --no-default-features --features frames-iau2000a --locked
cargo check -p octant --no-default-features --features apparent --locked
cargo check -p octant --no-default-features --features observer --locked
cargo check -p octant --no-default-features --features events --locked
cargo check -p octant --no-default-features --features "events,frames-iau2000a" --locked
cargo check -p octant --no-default-features --features "observer,std" --locked
cargo check -p octant --no-default-features --features pck --locked
cargo check -p octant --no-default-features --features "pck,std" --locked
cargo check -p octant-pck --no-default-features --locked
cargo test -p octant-data -p octant-pck --all-features --locked
cargo test --manifest-path xtask/Cargo.toml pck
scripts/fetch-lunar-pck.sh --dry-run --source epm
scripts/fetch-iers-eop.sh --dry-run --kind all
scripts/fetch-star-catalog.sh --dry-run --hipparcos
```

Для `no_std`-проверки новых крейтов и фасада см. команды в §3 (`thumbv7em-none-eabihf`).

Документы: [`architecture.md`](architecture.md) (дизайн, фичи, unsafe,
тесты), [`container.md`](container.md) (бинарный формат), [`data.md`](data.md)
(конвейер, архив, окружение, безопасность), [`benchmarks.md`](benchmarks.md)
(замеры, методика, порог производительности), [`system.md`](system.md)
(смешанные системы), [`elp2000.md`](elp2000.md), [`elpmpp02.md`](elpmpp02.md),
[`planetary.md`](planetary.md), [`jpl.md`](jpl.md),
[`numerical-sources.md`](numerical-sources.md) (теории, точность, данные),
[`pck.md`](pck.md) (лунная PCK-ориентация, `OCTAUX1`/`OCTPCK1`, `xtask pck`,
`octant-pck`),
[`astronomy.md`](astronomy.md) (время, шкалы, календарь, leap/EOP, системы
отсчёта, IAU 2006/2000A, ERFA), [`observer.md`](observer.md) (звёзды,
видимые места, наблюдатель, EOP/leap-парсеры, рефракция, восходы/заходы),
[`stars.md`](stars.md) (звёздный каталог `OCTSTR1`/`OCTAUX1`, `octant-stars`,
`xtask stars`, fetch-only Hipparcos/Gaia), [`events.md`](events.md)
(`octant-events` и фича `events`),
[`design/time-frames.md`](design/time-frames.md),
[`design/apparent-observer.md`](design/apparent-observer.md),
[`design/star-catalog.md`](design/star-catalog.md),
[`design/events.md`](design/events.md),
[`design/v6-small-bodies.md`](design/v6-small-bodies.md),
[`design/security-astronomy.md`](design/security-astronomy.md),
[`licenses.md`](licenses.md) (лицензии данных/кода),
[`../THREAT_MODEL.md`](../THREAT_MODEL.md), [`../SECURITY.md`](../SECURITY.md),
[`../NOTICE`](../NOTICE). Rustdoc: `cargo doc --workspace --no-deps --all-features --open`.
