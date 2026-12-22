# Астрономический слой: время, системы отсчёта, видимые места и наблюдатель

Статус: в ветке `feat-astronomy` реализованы:

- `octant-time` — двухчастные эпохи, шкалы времени, календарь, ISO 8601,
  leap seconds, EOP, TDB−TT;
- `octant-frames` — матрицы и производные, маркеры систем отсчёта, IAU 2006
  P03 + IAU 2000B и IAU 2006/2000A (фича `iau2000a`), звёздное время,
  GCRS↔CIRS↔ITRS, WGS84, наблюдатель в GCRS;
- `octant-stars` — звёздные типы `Star`/`CatalogEpoch`/`StarError` и
  zero-copy загрузчик звёздного каталога `OCTAUX1`/`OCTSTR1`
  (`StarCatalog`/`StarEntry`/`File`, фичи `std`/`mmap`/`copy-fallback`;
  Hipparcos-2/Gaia — fetch-only) — см. [`stars.md`](stars.md);
- `octant-apparent` (астрометрия, световое время, аберрация, солнечное
  отклонение, видимые места звёзд и тел, `ObserverState`) и
  `octant-observer` (парсеры EOP/leap, погода, рефракция, горизонтальные
  координаты, восходы/заходы и транзиты) — см. [`observer.md`](observer.md);
- `octant-events` — безусловно `no_std` поиск фаз Луны, соединений/
  противостояний, минимальных расстояний, наибольших элонгаций, угловых
  пересечений и геометрической освещённости по замыканиям вызывающего
  (фича `iau2000a`) — см. [`events.md`](events.md);
- `octant-pck` — чтение и вычисление лунной PCK-ориентации из `OCTAUX1`
  (`aux_kind = 3`, `aux_schema = 1`, `OCTPCK1`) с конвертером `xtask pck`
  и fetch-only загрузкой — см. [`pck.md`](pck.md).

Фасад `octant` получил опциональные фичи `time`, `frames`,
`frames-iau2000a`, `apparent`, `observer`, `events`, `pck` (все выключены
по умолчанию). Проектные спецификации —
[`design/time-frames.md`](design/time-frames.md),
[`design/apparent-observer.md`](design/apparent-observer.md),
[`design/star-catalog.md`](design/star-catalog.md),
[`design/events.md`](design/events.md),
[`design/pck-aux.md`](design/pck-aux.md); требования безопасности —
[`design/security-astronomy.md`](design/security-astronomy.md).

Контейнер `.octant` v6 (`OCTBANK5`/`OCTNUM5`/`OCTCAT1`/`OCTAUX1` с `OCTPCK1`
и `OCTSTR1`/`OCTEXT1`), SPK type 21 (MDA), каталог малых тел
(`octant-catalog`, фича фасада `small-bodies`), Horizons SPK, PCK-ориентация
и звёздный каталог уже реализованы в этой ветке — см.
[`container.md`](container.md), [`jpl.md`](jpl.md),
[`small-bodies.md`](small-bodies.md), [`pck.md`](pck.md) и
[`stars.md`](stars.md); проектным остаётся
[`design/v6-small-bodies.md`](design/v6-small-bodies.md) для нереализованных
частей (EOP/leap-таблицы `OCTAUX1`, `rewrap-v6`).

Остаются вне реализованного объёма (см. раздел
[«Что дальше»](#9-что-дальше)): топоцентрическая поправка TDB−TT; ненулевые
производные `Wdot`/`sdot` и поправок CIP; планетные гравитационные
дефлекторы (`eraLdn`) и вторые релятивистские порядки; 3D-ветка
`exact_space_motion` для звёзд; `OCTAUX1` для EOP/leap; видимая величина (S3)
и затмения/покрытия (S4) в `octant-events`; `rewrap-v6`.

## 1. Что входит в слой

| Крейт | Назначение | Зависимости | Фичи |
|---|---|---|---|
| `octant-time` | `Epoch<S>`, шкалы `Tai`/`Tt`/`Tdb`/`Tcg`/`Tcb`/`Utc`/`Ut1`, `TimeDelta`, календарь Julian/Gregorian, ISO 8601, `LeapTable`, `EopTable`, `tdb_minus_tt_geocentric`, мост к `JulianDate<Tdb>` | только `octant-core` (без default features) | нет |
| `octant-frames` | `Mat3`/`Rot3`/`Transform`, маркеры систем отсчёта, IAU 2006 P03 + IAU 2000B, IAU 2006/2000A (`nut00a`/`nut06a` под `iau2000a`), ERA/GMST06/GAST06/`eors`, CIO `s06`, GCRS↔CIRS↔ITRS (`W·Rz(ERA)·Q`), полярное движение, WGS84, `observer_gcrs` | `octant-core`, `octant-time` | `iau2000a` (таблицы `tables_2000a.rs` и `PnModel::Iau2006_2000A`) |
| `octant-stars` | `Star`, `CatalogEpoch`, `StarError` и звёздный каталог `OCTAUX1`/`OCTSTR1`: zero-copy `StarCatalog`/`StarEntry`/`StarEntries`, бинарный поиск по `source_id`, `File` (`stars.octant`, `OCTANT_STARS_FILE`/`OCTANT_STAR_CATALOG_FILE`) | `octant-data`, `octant-time` | `default = []` (`no_std`-ядро, без `alloc`/`libm`), `std`, `mmap`, `copy-fallback` |
| `octant-apparent` | `BarycentricState`/`GeometricState`/`EarthSunState`, `Site`/`ObserverState`, порты `Ab`/`Ld`/`Ldsun`/`Pmpx`/`Pmsafe`/`Starpm`/`Starpv`/`Pvstar`, `StarExt`, `apparent_star`/`apparent_body`, стадии `GeometricPlace`/`AstrometricPlace`/`ApparentPlace` | `octant-core`, `octant-time`, `octant-frames`, `octant-stars` | `iau2000a` |
| `octant-observer` | EOP/leap-парсеры (`parse_finals2000a_into`, `parse_c04_into`, `parse_leap_seconds_into`, `parse_leap_dat_into`), `EopFile`/`LeapFile` под `std`, `Weather`/`Refraction`/`refco`, `observe`/`ObservedPlace`, `find_rise_set`/`find_meridional_transits` | `octant-core`, `octant-time`, `octant-frames`, `octant-apparent` | `std`, `iau2000a` |
| `octant-events` | Фазы Луны, соединения/противостояния, минимальные расстояния, наибольшие элонгации, угловые пересечения, `Illumination`, координатные помощники из `ApparentPlace` | `octant-time`, `octant-frames`, `octant-apparent` | `default = []`, `iau2000a` |

Ядро `octant-stars` (`default = []`) и `octant-events` безусловно
`#![no_std]`, не используют `alloc` и `libm`; `octant-stars` с фичами
`std`/`mmap`/`copy-fallback` получает `std`-загрузчик `File` (и
`octant-data/std`). `octant-time`/`octant-frames`/`octant-apparent`
безусловно `#![no_std]`, без `alloc`/`std`/`libm` и сторонних зависимостей;
`octant-observer` — `#![no_std]` в ядре и `#![cfg_attr(not(feature = "std"),
no_std)]`, `std` добавляет только владеющие `EopFile`/`LeapFile` и чтение
регулярных файлов с лимитом размера. Все шесть крейтов используют
`#![forbid(unsafe_code)]` и `#![deny(missing_docs)]`. Детерминированная
математика (`sin`, `cos`, `sin_cos`, `sqrt`, `atan2`, `atan`, точный IEEE
`fmod`, `floor`; Cody–Waite для рабочих аргументов и Payne–Hanek для больших)
живёт в `octant-time` и переиспользуется остальными через doc-hidden модуль
`octant_time::__math` (не является стабильным публичным API).

## 2. Установка и фичи фасада

Фичи фасада `octant` (все **не** входят в `default`; существующий набор
default-фич не менялся):

| Фича | По умолчанию | Действие |
|---|---|---|
| `time` | нет | реэкспорт `octant_time` как `octant::time`; не включает `std`/`libm` |
| `frames` | нет | реэкспорт `octant_frames` как `octant::frames`; подразумевает `time` |
| `frames-iau2000a` | нет | включает `octant-frames/iau2000a` (таблицы IAU 2006/2000A), а также `octant-apparent?/iau2000a`, `octant-observer?/iau2000a` и `octant-events?/iau2000a`, если эти крейты подключены; подразумевает `frames` |
| `apparent` | нет | реэкспорт `octant_apparent` как `octant::apparent` и `octant_stars` как `octant::stars`; подразумевает `frames`; не включает `std`/`libm`; `std`/`mmap`/`copy-fallback` фасада пробрасываются в `octant-stars?` |
| `observer` | нет | реэкспорт `octant_observer` как `octant::observer`; подразумевает `apparent`; не включает `std`/`libm` (используйте фичу `std` фасада для `EopFile`/`LeapFile`) |
| `events` | нет | реэкспорт `octant_events` как `octant::events` (фазы Луны, соединения/противостояния, минимальные расстояния, элонгации, освещённость); подразумевает `apparent`; не включает `std`/`libm`; см. [`events.md`](events.md) |
| `small-bodies` | нет | реэкспорт `octant_catalog` как `octant::catalog` (`OCTCAT1`-резолвер; см. [`small-bodies.md`](small-bodies.md)) |
| `pck` | нет | реэкспорт `octant_pck` как `octant::pck` (лунная PCK-ориентация; подразумевает `frames` → `time`; данные — только загруженный/сконвертированный `lunar.octant`; см. [`pck.md`](pck.md)) |

```toml
[dependencies]
# Только время (двухчастные эпохи, шкалы, календарь, leap/EOP):
octant = { version = "0.1", default-features = false, features = ["time"] }

# Время и системы отсчёта:
octant = { version = "0.1", default-features = false, features = ["frames"] }

# IAU 2006/2000A (PnModel::Iau2006_2000A):
octant = { version = "0.1", default-features = false, features = ["frames-iau2000a"] }

# Видимые места и наблюдатель (см. observer.md):
octant = { version = "0.1", default-features = false, features = ["observer"] }

# Звёздный каталог (stars::File) и события (см. stars.md, events.md):
octant = { version = "0.1", default-features = false, features = ["events", "std", "mmap"] }
# IAU 2006/2000A и в событиях:
# features = ["events", "frames-iau2000a"]

# Лунная PCK-ориентация (подразумевает frames/time; см. pck.md):
octant = { version = "0.1", features = ["pck"] }

# С существующими теориями фасада:
# octant = { version = "0.1", features = ["time", "frames"] }
```

`octant::stars::File` доступен только при `apparent` (или `events`) + `std`
и хотя бы одной из `mmap`/`copy-fallback` (в `default` фасада `std` и
`mmap` уже есть; при `default-features = false` их нужно включить явно).
`events` не включает `frames-iau2000a`: для `PnModel::Iau2006_2000A` в
координатных помощниках `octant-events` включите обе фичи.

`PnModel::Iau2006_2000A` работает, когда включена фича `iau2000a` у
`octant-frames` (или `frames-iau2000a` у фасада): таблицы
`crates/octant-frames/src/tables_2000a.rs` (236 092 Б; `NUT00A_TERMS` — 678
luni-solar и `NUT00A_PLANET_TERMS` — 687 planetary членов) сгенерированы
`cargo xtask erfa gen` из `data/erfa/nut00a.c` (118 469 Б, SHA-256
`a1538ec0277745db974ab76ca4b678a7602249bccecf9474e2b0268f9c2032ef`).
Без фичи файл таблиц не компилируется (`#[cfg(feature = "iau2000a")]`), и
любая функция с `PnModel::Iau2006_2000A` возвращает
`FrameError::ModelUnavailable`.

Крейты можно подключать и напрямую:

```toml
octant-time = "0.1"
octant-frames = "0.1"
octant-stars = "0.1"
octant-events = "0.1"
octant-apparent = "0.1"
octant-observer = "0.1"
```

При включённых фичах фасада доступны пути `octant::time::*`,
`octant::frames::*`, `octant::stars::*`, `octant::apparent::*`,
`octant::observer::*`, `octant::events::*`; примеры ниже используют именно
их (примеры для `apparent`/`observer` — в [`observer.md`](observer.md),
для звёздного каталога — в [`stars.md`](stars.md), для событий — в
[`events.md`](events.md)). Имя `octant::Tdb` —
это маркер `octant-core` для `JulianDate<Tdb>`, а маркер эпохи —
`octant::time::Tdb`; это разные типы с явным мостом между ними.

## 3. Время (`octant-time`)

### 3.1. Представление `Epoch<S>`

`Epoch<S>` хранит два поля: `day: i64` (целые сутки от MJD 51544,
то есть от 2000-01-01 00:00) и `sec: f64` — секунды от начала номинальных
суток. Двухчастное представление не теряет субсекундную точность при
больших смещениях от J2000, в отличие от одного `f64` JD. `S` — один из
запечатанных маркеров `Tai`, `Tt`, `Tdb`, `Tcg`, `Tcb`, `Utc`, `Ut1`;
сравнение и вычитание определены только для одной шкалы.

- `Epoch::<S>::J2000` — `day = 0, sec = 43 200.0` (полдень 2000-01-01 в
  номинальном календаре шкалы).
- Для равномерных шкал (`Tai`, `Tt`, `Tdb`, `Tcg`, `Tcb`, `Ut1`; трейт
  `UniformScale`) `sec` нормализуется в `[0, 86400)`, а конструкторы
  `new`/`from_parts`, `from_jd_parts`, `from_mjd`, `from_j2000_seconds`
  проверяют конечность и диапазон. Не-конечные входы дают
  `TimeError::NonFinite`; экстремальные значения (перенос за
  `[MIN_DAY, MAX_DAY]`, `|mjd| > 1e12`, `|d1−2451544.5| > 1e15` или
  `|d2| > 1e15`) — `TimeError::OutOfRange` без паники и зацикливания.
  Внутренняя нормализация ограничивает перенос и бесциклова.
- Для `Utc` допустимы сутки длиной 86 400 с и 86 401 с на подтверждённый
  leap day; конструкторы `new`/`from_parts`/`from_jd_parts`/`from_mjd`/
  `from_civil` требуют `&LeapTable`. `Epoch::<Utc>::jd_parts()` необратим
  внутри `23:59:60`: `2016-12-31T23:59:60.5` и
  `2017-01-01T00:00:00.5` дают одинаковые `(d1, d2)`, а `from_jd_parts`
  восстанавливает вторую метку; для leap-метки используйте `new` или
  `from_civil`.
- Поддерживаемые годы: `MIN_YEAR = -4799` … `MAX_YEAR = 9999`
  (астрономическая нумерация, год 0 = 1 до н. э.),
  `day ∈ [MIN_DAY, MAX_DAY] = [-2 483 283, 2 921 939]`; вне диапазона —
  `TimeError::OutOfRange`.
- `TimeDelta` хранит целые секунды и дробную часть отдельно; для UTC
  физическая арифметика идёт через TAI (`checked_add_utc`, `checked_sub_utc`,
  `difference_utc`), поэтому прибавление секунды к `23:59:59` даёт
  `23:59:60`, а не перескакивает сразу на следующие сутки.

### 3.2. Шкалы и преобразования

Граф преобразований:

```text
TAI <-> TT <-> TDB <-> TCB
 |      |
 |      +-> TCG
 +<-> UTC <-> UT1 (всегда через TAI и EopTable)
```

- `TAI ↔ TT` — точная постоянная `TTMTAI = 32.184` с (`TT = TAI + 32.184`).
- `TT ↔ TDB` — полная геоцентрическая модель ERFA `eraDtdb`: 787 членов
  Фэрхеда–Бретаньона (`DTDB_TERMS`) плюс поправка на массы JPL; амплитуда
  TDB−TT около 1,7 мс. Свободная функция
  `tdb_minus_tt_geocentric(tt) -> f64` возвращает секунды; методы
  `tt.to_tdb()` и `tdb.to_tt()` добавляют/вычитают её без итераций.
- `TT ↔ TCG` — константа `ELG = 6.969290134e-10` и опорная эпоха
  1977-01-01 (`JD 2443144.5003725`).
- `TDB ↔ TCB` — константы `ELB = 1.550519768e-8` и `TDB0 = -6.55e-5` с,
  та же опорная эпоха.
- `TCG` и `TCB` напрямую не преобразуются: только через `TT`/`TDB`.
- `UTC ↔ TAI` требует явную `LeapTable`, `TAI ↔ UT1` — явную `EopTable`
  и `LeapTable` (см. §3.3).

```rust
use octant::time::{Epoch, Tai, Tcb, Tcg, Tdb, TimeDelta, Tt, tdb_minus_tt_geocentric};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let tai = Epoch::<Tai>::new(0, 0.0)?;              // 2000-01-01T00:00:00 TAI
    let tt: Epoch<Tt> = tai.to_tt();
    let tdb: Epoch<Tdb> = tt.to_tdb();
    let tcg: Epoch<Tcg> = tt.to_tcg();
    let tcb: Epoch<Tcb> = tdb.to_tcb();

    let delta_seconds = tdb_minus_tt_geocentric(tt);   // TDB - TT
    let _tt_again: Epoch<Tt> = tdb.to_tt();
    let _tai_again: Epoch<Tai> = _tt_again.to_tai();
    let _tt_from_tcg: Epoch<Tt> = tcg.to_tt();
    let _tdb_from_tcb: Epoch<Tdb> = tcb.to_tdb();

    // Другие конструкторы равномерных шкал:
    let j2000 = Epoch::<Tt>::J2000;
    let from_jd = Epoch::<Tt>::from_jd_parts(2_451_545.0, 0.0)?;
    let from_mjd = Epoch::<Tt>::from_mjd(51_544.0)?;
    let from_seconds = Epoch::<Tt>::from_j2000_seconds(0.0)?;
    assert_eq!(j2000, from_jd);
    assert_eq!(j2000, from_seconds);

    let later = tt.checked_add(TimeDelta::from_seconds(3600.0)?)?;
    let diff = later.difference(tt)?.to_seconds();
    assert!((diff - 3600.0).abs() < 1e-9);

    let (d1, d2) = from_mjd.jd_parts();
    let _centuries = from_mjd.julian_centuries();
    let _millennia = from_mjd.julian_millennia();
    let _ = (delta_seconds, d1, d2);
    Ok(())
}
```

### 3.3. UTC, leap seconds и EOP

Встроенная `LeapTable::iers()` содержит 42 записи ERFA v2.0.1 `dat.c`
(идентификатор `"IERS-Bulletin-C-2017"`): 14 drift-записей 1960–1971 и
28 скачков 1972–2017 (последнее значение `TAI−UTC = 37` с). До 1960-01-01
UTC не определён и любое обращение возвращает `TimeError::LeapSecondUnknown`.
После последней записи (2017-01-01) значение 37 с удерживается постоянно;
будущие скачки не угадываются. Для собственных будущих записей можно
собрать `LeapTable::new(&entries, "id")`: проверяются непустые таблица и
`id`, диапазон `mjd`/`ref_mjd` в поддерживаемых эпохах, строгое возрастание
`mjd` (без дублей), конечность `offset_at_ref`/`rate_per_day`,
`|offset_at_ref| <= 100` с, `|rate_per_day| <= 1` с/сутки и шаг ровно
`+1` с между соседними постоянными смещениями; отрицательные и
неединичные скачки отклоняются как `TimeError::InvalidTable`. Историческую
корректность значений сверх этих пределов библиотека не проверяет.

`parse_utc_iso8601` принимает секунду `60`/`60.xxx` только в `23:59`
подтверждённого leap day; `format_utc_iso8601` пишет строку в буфер
вызывающего (например, 40 байт) и возвращает длину, округляя дробную часть
half-up с переносом (включая перенос в следующий leap second/сутки).

`EopTable` хранит заимствованный срез `EopSample` на 0h UTC:
`mjd_utc`, `ut1_minus_utc`, `xp`, `yp`, `dx`, `dy` (углы — радианы).
`EopTable::new` проверяет непустоту таблицы/`id`, диапазон дат эпох,
строгое возрастание `mjd_utc`, конечность и физические пределы:
`|UT1−UTC| <= 2` с, `|xp|,|yp| <= 1″`, `|dx|,|dy| <= 100 mas`
(границы включительны; нарушение — `TimeError::InvalidTable`).
Возвращаемый `Eop` имеет приватные поля: используйте `Eop::new`
(`|UT1−TAI| <= 1000` с, те же пределы ориентации; ошибки
`NonFinite`/`OutOfRange`), геттеры `ut1_minus_tai()`/`orientation()` и
`ut1_at(tai)` (бесцикловая безопасная нормализация, всегда конечный
результат). Встроенной таблицы EOP нет: данные IERS предоставляет
вызывающий. Интерполяция линейная и выполняется **по `UT1−TAI` в шкале
TAI** между соседними сэмплами, а не по `UT1−UTC`, поэтому на границе leap
second UT1 остаётся непрерывной. Вне покрытия таблицы —
`TimeError::MissingEop`, без экстраполяции и «ближайшего» значения;
немонотонные TAI-эпохи или нефинитный результат интерполяции —
`TimeError::InvalidTable`. В `octant-time` по-прежнему нет парсинга
внешних файлов; строгие парсеры `finals2000A`, EOP 20 C04 (0h UTC),
`leap-seconds.list` и `tai-utc.dat` находятся в `octant-observer::eop`
(см. [`observer.md`](observer.md) §3), а сетевой доступ остаётся только у
fetch-only скрипта `scripts/fetch-iers-eop.sh`.

```rust
use octant::time::{
    Calendar, Eop, EopSample, EopTable, Epoch, LeapTable, Tai, Ut1, Utc, TimeDelta,
    ymd_to_mjd,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let leap = LeapTable::iers();

    // Подтверждённая положительная leap second в UTC:
    let utc = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:60.5Z", &leap)?;
    let tai = utc.to_tai(&leap)?;
    let _utc_back = tai.to_utc(&leap)?;

    let mut buf = [0u8; 40];
    let n = utc.format_utc_iso8601(&leap, 3, &mut buf)?;
    assert_eq!(core::str::from_utf8(&buf[..n])?, "2016-12-31T23:59:60.500Z");

    // Физическая секунда через TAI переводит 23:59:60.5 в следующие сутки:
    let next = utc.checked_add_utc(TimeDelta::from_seconds(1.0)?, &leap)?;
    let mut buf2 = [0u8; 40];
    let n2 = next.format_utc_iso8601(&leap, 3, &mut buf2)?;
    assert_eq!(core::str::from_utf8(&buf2[..n2])?, "2017-01-01T00:00:00.500Z");

    // EOP-таблица задаётся вызывающим; значения ниже — иллюстративные.
    let samples = [
        EopSample {
            mjd_utc: ymd_to_mjd(Calendar::Gregorian, 2017, 1, 1)?,
            ut1_minus_utc: -0.410_000,
            xp: 1.2e-6, // рад, ~0.25″
            yp: 2.0e-6, // рад, ~0.41″
            dx: 0.0,
            dy: 0.0,
        },
        EopSample {
            mjd_utc: ymd_to_mjd(Calendar::Gregorian, 2017, 1, 2)?,
            ut1_minus_utc: -0.409_900,
            xp: 1.2e-6, // рад, ~0.25″
            yp: 2.0e-6, // рад, ~0.41″
            dx: 0.0,
            dy: 0.0,
        },
    ];
    let eop = EopTable::new(&samples, "example")?;

    let utc = Epoch::<Utc>::parse_utc_iso8601("2017-01-01T12:00:00Z", &leap)?;
    let tai: Epoch<Tai> = utc.to_tai(&leap)?;
    let ut1: Epoch<Ut1> = eop.tai_to_ut1(tai, &leap)?;
    let _tai_back = ut1.to_tai(&eop, &leap)?;
    let e = eop.at(tai, &leap)?;                 // UT1-TAI, xp, yp, dX, dY
    let ut1_minus_tai = e.ut1_minus_tai();
    let orientation = e.orientation();           // EarthOrientation
    let _validated = Eop::new(ut1_minus_tai, orientation)?;

    // UTC <-> UT1 только через TAI и EOP:
    let ut1_from_utc = utc.to_ut1(&leap, &eop)?;
    let _utc_from_ut1 = ut1_from_utc.to_utc(&leap, &eop)?;
    let _ = ut1;
    Ok(())
}
```

### 3.4. Календарь и ISO 8601

`Calendar::Julian` и `Calendar::Gregorian` выбираются явно; историческая
реформа 1582 года автоматически не применяется. `GREGORIAN_REFORM_MJD =
-100_840` соответствует 1582-10-15 в григорианском календаре и доступна для
справки, но переход между календарями делает вызывающий. Поддерживается
астрономическая нумерация лет (`-0001` и т. п.).

`parse_iso8601` разбирает расширенную форму
`YYYY-MM-DDTHH:MM:SS[.дробь][Z]` (разделитель даты/времени — `T` или пробел,
необязательный ведущий `-` для отрицательных лет) и возвращает
`(CivilDateTime, bool)` с флагом наличия `Z`. Смещения часовых поясов,
недельные/порядковые даты, `24:00` и иные формы отклоняются
(`TimeError::InvalidFormat`). Синтаксическая `SS = 60` возвращается
парсером, а для UTC проверяется по `LeapTable` в
`Epoch::<Utc>::parse_utc_iso8601`/`from_civil`.

Для равномерных шкал есть `Epoch::to_civil(cal)`,
`Epoch::from_civil(cal, datetime)`, `Epoch::format_iso8601(cal,
frac_digits, out)` и `Display` для `CivilDateTime`; для UTC —
`to_civil(cal, leap)`, `from_civil(cal, dt, leap)`,
`parse_utc_iso8601(s, leap)` и `format_utc_iso8601(leap, frac_digits, out)`
(всегда с `Z`). `frac_digits` ограничен `0..=9`; округление half-up с
переносом. Форматирование пишет в буфер вызывающего без аллокаций.

```rust
use octant::time::{
    Calendar, CivilDate, CivilDateTime, Epoch, Tt,
    days_in_month, format_iso8601, mjd_to_ymd, parse_iso8601, ymd_to_mjd,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mjd = ymd_to_mjd(Calendar::Gregorian, 2025, 1, 1)?;
    let julian_mjd = ymd_to_mjd(Calendar::Julian, 1700, 3, 1)?;
    let _ = julian_mjd; // календарь выбран явно; автоперехода 1582 года нет

    let date: CivilDate = mjd_to_ymd(Calendar::Gregorian, mjd)?;
    let _feb_days = days_in_month(Calendar::Gregorian, 2024, 2)?;

    let (dt, has_z) = parse_iso8601("2025-01-01T12:34:56.25Z")?;
    assert!(has_z);
    let tt = Epoch::<Tt>::from_civil(Calendar::Gregorian, dt)?;

    let mut buf = [0u8; 40];
    let n = tt.format_iso8601(Calendar::Gregorian, 3, &mut buf)?;
    assert_eq!(core::str::from_utf8(&buf[..n])?, "2025-01-01T12:34:56.250");

    let civil: CivilDateTime = tt.to_civil(Calendar::Gregorian)?;
    assert_eq!(civil.date, date);
    let mut buf2 = [0u8; 40];
    let n2 = format_iso8601(civil, 0, &mut buf2)?;
    assert_eq!(core::str::from_utf8(&buf2[..n2])?, "2025-01-01T12:34:56");
    Ok(())
}
```

### 3.5. Мост к `JulianDate<Tdb>`

Существующие вычислители Octant принимают `JulianDate<octant_core::Tdb>`
(один `f64` JD). Для `Epoch<octant_time::Tdb>` есть только явные методы:

- `Epoch::<Tdb>::to_julian_date() -> Result<JulianDate<octant_core::Tdb>, TimeError>`;
- `Epoch::<Tdb>::from_julian_date(JulianDate<octant_core::Tdb>) -> Result<Epoch<Tdb>, TimeError>`.

Однократный переход теряет точность одного `f64` JD: около J2000 один ULP
составляет примерно `4.66e-10` суток, то есть около 40,2 мкс. Обратное
преобразование сохраняет доступные секунды разделением целой и дробной
части, но уже потерянную в `f64` информацию не восстанавливает. Внутри
собственных вычислений времени используйте `Epoch<Tdb>` напрямую и
переходите к `JulianDate` только на границе с эфемеридами.

```rust
use octant::time::{Epoch, Tdb};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let tdb = Epoch::<Tdb>::from_julian_date(octant::JulianDate::J2000)?;
    let jd = tdb.to_julian_date()?;
    assert_eq!(jd.to_jd(), 2_451_545.0);
    Ok(())
}
```

## 4. Системы отсчёта (`octant-frames`)

Все углы — радианы. `Rot3` и `Transform` хранят производную матрицы по
**TT-суткам**; скорости в `apply_state_per_second` задаются в единицах в
секунду. Преобразования — чисто вращения осей: они не меняют начало
координат, поэтому `Transform<Icrs, Itrs>` применяется к геоцентрическому
вектору, а ответственность за выбор начала (барицентр/геоцентр/топоцентр)
лежит на вызывающем. `Gcrs` — псевдоним `Icrs`: различие ICRS и GCRS — в
начале координат, а не в осях.

### 4.1. Матрицы, повороты и производные

- `Mat3` — матрица 3×3, row-major, `v' = M v`; `new`, `rows`, `get`,
  `rx`/`ry`/`rz`, `mul`, `mat_vec`, `transpose`, `det`,
  `is_orthonormal(tol)` (возвращает `false` при нефинитных элементах или
  `tol <= 0`/`NaN`/`Inf`).
- `Rot3` — `{ matrix: Mat3, rate: Mat3 }`, где `rate = d(matrix)/d(TT day)`;
  `IDENTITY`, `from_matrix`, `rx`/`ry`/`rz(phi, phi_rate_per_day)`,
  `then(next)` (сначала `self`, затем `next`), `inverse`,
  `apply_position`, `apply_state_per_day`, `apply_state_per_second`.
- `Transform<F, T>` — типизированное вращение `F -> T`: `identity`,
  `from_rot3`, `matrix()`, `rate()`, `apply_position`,
  `apply_state_per_day`, `apply_state_per_second`, `inverse()`,
  `then(&Transform<T, U>) -> Transform<F, U>`.

Маркеры систем отсчёта: `Icrs`/`Gcrs`, `EquatorJ2000`, `EclipticJ2000`,
`EquatorOfDate`, `TrueEquatorOfDate`, `Cirs`, `Tirs`, `Itrs`.

### 4.2. J2000, эклиптика, экватор и истинный экватор даты

Модель по умолчанию — `PnModel::Iau2006_2000B`: прецессия IAU 2006 P03
(`eraPfw06`) плюс нутация IAU 2000B (`eraNut00b`, 77 членов). Это **не**
ERFA `eraPnm00b`: в ERFA `Pnm00b` использует прецессию IAU 2000, а здесь
явно P03 + `Nut00b`.

`PnModel::Iau2006_2000A` — IAU 2006/2000A: P03 (`eraPfw06`) плюс
`eraNut06a` (поправки P03 к `eraNut00a`, 678 luni-solar + 687 planetary
членов из `data/erfa/nut00a.c`), что соответствует ERFA `eraPnm06a`. Модель
доступна при включённой фиче `iau2000a` у `octant-frames` (или
`frames-iau2000a` у фасада); с ней также доступны публичные `nut00a(tt)` и
`nut06a(tt) -> Nutation`. Без фичи таблицы `tables_2000a.rs` не
компилируются, а `pnm`, `gast06`, `gcrs_to_cirs`, `gcrs_to_itrs`,
`icrs_to_true_equator_of_date` и `observer_gcrs` с `Iau2006_2000A`
возвращают `FrameError::ModelUnavailable`.

Функции:

- `icrs_to_equator_j2000()`, `equator_j2000_to_icrs()` — матрица frame bias
  `B`;
- `equator_j2000_to_ecliptic_j2000()`,
  `ecliptic_j2000_to_equator_j2000()`, `icrs_to_ecliptic_j2000()`,
  `ecliptic_j2000_to_icrs()` — поворот вокруг X на наклонность IAU 2006
  `EPS0_J2000 = 84 381.406″` (не IAU 1976 `84 381.448″`), скорость нулевая;
- `icrs_to_equator_of_date(tt) -> Result<Transform<Icrs, EquatorOfDate>, FrameError>`
  — средний экватор/равноденствие даты (P03, `B·P`);
- `icrs_to_true_equator_of_date(tt, model) -> Result<Transform<Icrs,
  TrueEquatorOfDate>, FrameError>` — истинный экватор даты (NPB);
- `pnm(tt, model) -> Result<Rot3, FrameError>`, `precession_bias(tt) ->
  Rot3`, `frame_bias() -> Rot3`, `obl06(tt)`, `obl06_rate_per_day(tt)`,
  `pfw06(tt)`, `fw2m(&fw, &nut)`, `nut00b(tt) -> Nutation`.

```rust
use octant::frames::{
    PnModel, ecliptic_j2000_to_icrs, icrs_to_ecliptic_j2000,
    icrs_to_equator_of_date, icrs_to_true_equator_of_date, pnm,
};
use octant::time::{Epoch, Tt};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // ICRS <-> эклиптика J2000 (чистый поворот, начало координат не меняется):
    let to_ecliptic = icrs_to_ecliptic_j2000();
    let v_icrs = [1.0, 0.0, 0.0];
    let v_ecl = to_ecliptic.apply_position(v_icrs);
    let back = ecliptic_j2000_to_icrs().apply_position(v_ecl);
    assert!((back[0] - v_icrs[0]).abs() < 1e-15);
    assert!(to_ecliptic.matrix().is_orthonormal(1e-15));

    // Средний и истинный экватор даты (TT):
    let tt = Epoch::<Tt>::from_jd_parts(2_460_000.5, 0.0)?;
    let model = PnModel::Iau2006_2000B;
    let mean = icrs_to_equator_of_date(tt)?;
    let true_eq = icrs_to_true_equator_of_date(tt, model)?;
    let npb = pnm(tt, model)?;
    assert!(npb.matrix.is_orthonormal(1e-14));
    assert!(true_eq.matrix().is_orthonormal(1e-14));
    let _p = mean.apply_position([1.0, 0.0, 0.0]);

    // IAU 2006/2000A требует фичу `frames-iau2000a` (или
    // `octant-frames/iau2000a`); без неё будет FrameError::ModelUnavailable.
    let npb_2000a = pnm(tt, PnModel::Iau2006_2000A)?;
    assert!(npb_2000a.matrix.is_orthonormal(1e-14));
    Ok(())
}
```

### 4.3. GCRS ↔ CIRS ↔ ITRS, звёздное время и CIO

- `s06(tt, x, y)` — локатор CIO `s` (радианы), таблицы ERFA `s06.c`
  (66 членов + 6 полиномиальных коэффициентов), фундаментальные аргументы
  IERS 2003;
- `c2ixys(x, y, s) -> Result<Rot3, FrameError>` — матрица
  `Rz(−(e+s))·Ry(d)·Rz(e)` с нулевой производной; ошибки `NonFinite` для
  нефинитных аргументов и `OutOfRange` при `x² + y² > 1`; `gcrs_to_cirs(tt,
  model, orient) -> Result<Transform<Icrs, Cirs>, FrameError>` — та же
  матрица с аналитической производной `Qdot` (координаты CIP — строка 2
  матрицы NPB плюс `orient.dx`/`orient.dy`; для CIP требуется `r² < 1`,
  иначе `InvalidOrientation`);
- `era00(ut1)`, `gmst06(ut1, tt)`, `gast06(tt, ut1, model) -> Result<f64,
  FrameError>`, `eors(rnpb, s) -> Result<f64, FrameError>` (ошибки
  `NonFinite` для нефинитных входа и `OutOfRange` при `r[2][2] == −1` или
  нефинитном результате), `sp00(tt)`, `pom00(xp, yp, sp) -> Rot3`;
- `gcrs_to_itrs(tt, ut1, orient, model) -> Result<Transform<Icrs, Itrs>,
  FrameError>` — композиция `W · Rz(ERA) · Q`, где `W = pom00(xp, yp,
  sp00(tt))`; `itrs_to_gcrs(...)` — точная обратная с производными.

`EarthOrientation { xp, yp, dx, dy }` (радианы) реэкспортирована из
`octant-time`; `xp`/`yp` — полярное движение, `dx`/`dy` — поправки CIP,
которые прибавляются к координатам CIP из NPB. В MVP производная `W` и
производные `s` и поправок CIP равны нулю (см. §5), а производная `Q` и
скорость ERA включены.

```rust
use octant::frames::{
    EarthOrientation, Mat3, PnModel, gcrs_to_itrs, itrs_to_gcrs,
};
use octant::time::{Epoch, Tt, Ut1};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let tt = Epoch::<Tt>::from_jd_parts(2_460_000.5, 0.0)?;
    // В реальном коде UT1 получается через EopTable/LeapTable (см. §3.3);
    // здесь показан прямой конструктор UT1 для краткости.
    let ut1 = Epoch::<Ut1>::from_jd_parts(2_460_000.5, 0.0)?;
    let orient = EarthOrientation {
        xp: 0.0,
        yp: 0.0,
        dx: 0.0,
        dy: 0.0,
    };
    let model = PnModel::Iau2006_2000B;

    let transform = gcrs_to_itrs(tt, ut1, orient, model)?;
    let r_gcrs = [6_778_137.0, 0.0, 0.0]; // геоцентрический вектор, метры
    let r_itrs = transform.apply_position(r_gcrs);
    let rate: Mat3 = transform.rate();    // dM/d(TT day)

    let inverse = itrs_to_gcrs(tt, ut1, orient, model)?;
    let back = inverse.apply_position(r_itrs);
    assert!((back[0] - r_gcrs[0]).abs() < 1e-6);
    let _ = (rate, inverse.matrix());
    Ok(())
}
```

### 4.4. WGS84 и наблюдатель в GCRS

`GeodeticWgs84 { lon_rad, lat_rad, height_m }` (долгота к востоку от
Гринвича, широта в `[-π/2, π/2]`, высота над эллипсоидом в метрах) и
`ItrsMeters { x_m, y_m, z_m }` (ITRS, метры). Эллипсоид WGS84:
`a = 6 378 137.0` м, `f = 1 / 298.257223563`. Домен: конечные значения,
`|lat_rad| <= π/2`, `|height_m| <= 1e9` м (`geodetic_to_itrs`), а для
обратного преобразования `|x|, |y|, |z| <= 1e10` м
(`itrs_to_geodetic`); долгота редуцируется через `fmod` по `2π`, результат
обязан быть конечным. Нарушение домена или нефинитный результат —
`FrameError::GeodeticDomain`.

`observer_gcrs(observer, tt, ut1, orient, model) -> Result<ObserverGcrs,
FrameError>` переводит геодезическую точку в ITRS, затем в GCRS через
`itrs_to_gcrs`; фиксированный в ITRS наблюдатель имеет нулевую скорость в
ITRS, поэтому скорость в GCRS определяется производной вращения
(`T.rate · r_ITRS / 86 400`). Результат — `ObserverGcrs { position_m,
velocity_m_per_s }`.

```rust
use octant::frames::{
    EarthOrientation, GeodeticWgs84, ItrsMeters, PnModel, geodetic_to_itrs,
    itrs_to_geodetic, observer_gcrs,
};
use octant::time::{Epoch, Tt, Ut1};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let deg = core::f64::consts::PI / 180.0;
    let site = GeodeticWgs84 {
        lon_rad: 37.6173 * deg,
        lat_rad: 55.7558 * deg,
        height_m: 150.0,
    };
    let itrs: ItrsMeters = geodetic_to_itrs(site)?;
    let _x = itrs.x_m;
    let back = itrs_to_geodetic(itrs)?;
    assert!((back.lat_rad - site.lat_rad).abs() < 1e-12);

    let tt = Epoch::<Tt>::from_jd_parts(2_460_000.5, 0.0)?;
    let ut1 = Epoch::<Ut1>::from_jd_parts(2_460_000.5, 0.0)?;
    let orient = EarthOrientation {
        xp: 0.0,
        yp: 0.0,
        dx: 0.0,
        dy: 0.0,
    };
    let obs = observer_gcrs(site, tt, ut1, orient, PnModel::Iau2006_2000B)?;
    println!(
        "r = {:?} m, v = {:?} m/s",
        obs.position_m, obs.velocity_m_per_s
    );
    Ok(())
}
```

### 4.5. Производные и скорости

Для вращений с аналитическими производными (`icrs_to_equator_of_date`,
`icrs_to_true_equator_of_date`, `gcrs_to_cirs`, `gcrs_to_itrs`) доступны
`matrix()`/`rate()` и методы применения к состоянию:

- `apply_state_per_day(p, v_per_day)` возвращает `(M p, M v + M' p)`,
  где `v` — в единицах длины в сутки;
- `apply_state_per_second(p, v_per_second)` возвращает `(M p, M v +
  (M' p) / 86 400)`, где `v` — в единицах длины в секунду.

```rust
use octant::frames::{Mat3, Rot3, icrs_to_equator_of_date};
use octant::time::{Epoch, Tt};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let transform = icrs_to_equator_of_date(Epoch::<Tt>::J2000)?;
    let p = [1.0, 0.0, 0.0];
    let v_per_day = [0.0, 1.0e-3, 0.0];
    let (p_out, v_out) = transform.apply_state_per_day(p, v_per_day);
    let (p_out2, v_out2) =
        transform.apply_state_per_second(p, [0.0, 1.0e-3 / 86_400.0, 0.0]);
    let _rate: Mat3 = transform.rate();
    let _ = (p_out, v_out, p_out2, v_out2);

    let composed: Rot3 = Rot3::rz(0.5, 1.0e-5).then(Rot3::rx(0.2, 0.0));
    assert!(composed.matrix.is_orthonormal(1e-14));
    let inv = composed.inverse();
    assert!(inv.matrix.is_orthonormal(1e-14));
    Ok(())
}
```

## 5. Точность и ограничения

- **Модель прецессии-нутации.** По умолчанию `Iau2006_2000B`: P03
  (`eraPfw06`) + IAU 2000B (`eraNut00b`, 77 членов + фиксированная
  планетарная поправка). `Iau2006_2000A` (P03 + `eraNut06a`, 678 + 687
  членов, golden `t_nut00a`/`t_nut06a`/`t_pnm06a`/`t_c2i06a`/`t_xys06a`/
  `t_gst06a`) доступен под фичей `iau2000a` / `frames-iau2000a`; без неё —
  `FrameError::ModelUnavailable`. Расхождение 2000B против 2000A может
  достигать mas и более, поэтому golden 2000A не смешиваются с 2000B.
- **Нулевые производные в MVP.** `Wdot` (полярное движение) равен нулю в
  `pom00`/`gcrs_to_itrs`; `sdot` и производные поправок CIP `dx`/`dy`
  равны нулю в `Qdot`/`gcrs_to_cirs`/`gcrs_to_itrs` (см. комментарии в
  `terrestrial.rs`/`ciel.rs` и [`design/time-frames.md`](design/time-frames.md)
  §3.6). `Qdot` и скорость ERA включены.
- **TDB−TT только геоцентрическая.** `tdb_minus_tt_geocentric(tt)`
  использует полные 787 членов ERFA `eraDtdb` плюс поправку масс JPL при
  `u = v = 0`; топоцентрические члены Мойера/Мюррея не реализованы (в
  дизайне предусмотрена будущая `tdb_minus_tt_topo(tt, ut1, elong, u_km,
  v_km)`). Заявленная ERFA точность модели — около ±3 нс в 1950–2050
  относительно JPL DE405; тесты требуют обратимости TDB↔TT лучше 1 нс.
- **EOP задаёт вызывающий.** Встроенной таблицы EOP нет; `EopTable::new`
  валидирует диапазон дат, монотонность, конечность и физические пределы
  (`|UT1−UTC| <= 2` с, `|xp|,|yp| <= 1″`, `|dx|,|dy| <= 100 mas`), а
  `Eop::new` — `|UT1−TAI| <= 1000` с и те же пределы ориентации. Таблица
  заимствует срез вызывающего, не экстраполирует вне покрытия
  (`TimeError::MissingEop`) и интерполирует только `UT1−TAI` в TAI.
  Парсинг `finals2000A`/EOP 20 C04 (только 0h UTC) и leap-файлов реализован
  в `octant-observer::eop` (no_std-ядро + `std`-обёртки `EopFile`/`LeapFile`),
  но сами данные библиотека не скачивает и не ходит в сеть; загрузка —
  только локальным fetch-only скриптом `scripts/fetch-iers-eop.sh` (см.
  [`observer.md`](observer.md) §3). `OCTAUX1` для EOP/leap не реализован
  (`aux_kind = 1/2` → `UnsupportedAuxSchema`); реализованы `aux_kind = 3`
  (PCK orientation, `aux_schema = 1`, [`pck.md`](pck.md)) и `aux_kind = 4`
  (звёздный каталог, `aux_schema = 1`, `OCTSTR1`,
  [`stars.md`](stars.md)).
- **Leap seconds.** Встроенная таблица покрывает 1960–2017 (`LeapTable::iers`,
  42 записи); до 1960 UTC не определён (`LeapSecondUnknown`), после 2017
  используется последнее смещение 37 с без будущих скачков. Пользовательская
  таблица может добавить будущие записи; `LeapTable::new` проверяет
  непустоту/id, диапазон дат, монотонность, конечность, `|offset| <= 100` с,
  `|rate| <= 1` с/сутки и шаг ровно `+1` с (историческую корректность не
  проверяет).
- **Календарь.** Юлианский и григорианский календари выбираются явно;
  автоматической реформы 1582 года нет. Диапазон годов `-4799..=9999`
  (астрономическая нумерация); ISO 8601 поддерживается только в описанном
  расширенном подмножестве.
- **Мост к `JulianDate<Tdb>`.** Однократный `to_julian_date` округляет до
  одного `f64` JD (~40,2 мкс около J2000), поэтому внутри вычислений времени
  используйте `Epoch<Tdb>`.
- **Начала координат и видимые места.** `octant-frames` делает только
  вращения осей; переносы барицентр↔геоцентр↔топоцентр и видимые места
  реализованы в `octant-apparent` (состояния тел, `ObserverState`, световое
  время, солнечное отклонение, аберрация, `ApparentPlace` в CIRS) и
  `octant-observer` (EOP/leap-парсеры, рефракция, горизонт, восходы/заходы
  и транзиты). `ApparentPlace` включает суточную аберрацию, `observe` её
  повторно не применяет. Ограничения: планетные дефлекторы и вторые
  релятивистские порядки не реализованы; топоцентрическая `TDB−TT` не
  реализована (только геоцентрическая); `exact_space_motion` для звёзд
  возвращает `ApparentError::UnsupportedOption`. Звёздный каталог
  `OCTAUX1`/`OCTSTR1` (`aux_kind = 4`) реализован в `octant-data`/
  `octant-stars` (Hipparcos-2/Gaia — только fetch-only загрузка; см.
  [`stars.md`](stars.md)); события — в `octant-events` (MVP без видимой
  величины и затмений; см. [`events.md`](events.md)). Подробности —
  [`observer.md`](observer.md).
- **Контейнер v6, малые тела, звёздный каталог и PCK реализованы.** Формат `.octant` v6
  (`format_version = 6`, `term_schema = 9`, `OCTBANK5`/`OCTNUM5`/`OCTCAT1`/
  `OCTAUX1`/`OCTPCK1`/`OCTSTR1`, `OCTEXT1`), SPK type 21/MDA, Horizons SPK, каталог
  малых тел (`octant-catalog`, фича `small-bodies`), звёздный каталог
  (`octant-stars`, `xtask stars`, `scripts/fetch-star-catalog.sh`) и лунная PCK-ориентация
  (`octant-pck`, `xtask pck`, фича `pck`) доступны в этой ветке. `OCTAUX1`
  поддерживает `(aux_kind = 3, aux_schema = 1)` и `(aux_kind = 4,
  aux_schema = 1)`; EOP/leap-таблицы (`aux_kind = 1/2`) остаются
  зарезервированными и отклоняются `UnsupportedAuxSchema`. `OCTCAT1` не
  поставляется в основном архиве (каталог fetch-only),
  `.bpc/.tf` и сконвертированный `lunar.octant` — только локальные fetch-only
  артефакты (как и Hipparcos/Gaia и `stars.octant`). Текстовые парсеры
  EOP/leap при этом реализованы в `octant-observer::eop`, а
  `small-bodies.octant`, `lunar.octant` и `stars.octant` входят в
  `ALLOWED_FILE_NAMES`.

## 6. `no_std`, детерминизм и безопасность

- `octant-time`, `octant-frames`, `octant-apparent` и `octant-events`
  безусловно `#![no_std]`, без `alloc`, `std` и `libm`; `octant-stars`
  по умолчанию (`default = []`) — `no_std`-ядро без `alloc`/`libm`, а его
  фичи `std`/`mmap`/`copy-fallback` добавляют только загрузчик `File` и
  `octant-data/std`; `octant-observer` — `#![no_std]`-ядро без
  `alloc`/`std`/`libm`, а его опциональная фича `std` добавляет только
  владеющие `EopFile`/`LeapFile` и чтение файлов.
  В no_std-ядре таблицы статические (или заимствованные срезы), парсеры
  пишут в срез вызывающего, форматирование — в буфер вызывающего, ошибки
  реализуют `core::error::Error`. Фичи фасада `std`/`libm` в
  `octant-time`/`octant-frames`/`octant-apparent`/`octant-events` не
  пробрасываются; `std`/`mmap`/`copy-fallback` фасада пробрасываются в
  `octant-stars?` (загрузчик `File`), а `std` — также в
  `octant-observer?/std` и `octant-pck?/std`. `octant-pck` — `no_std`-ядро
  (`Pck::from_bytes`/`from_store`, вычисление и батчи без `alloc`/`std`),
  `forbid(unsafe_code)`; `std`/`mmap`/`copy-fallback` нужны только для
  загрузчика `File` ([`pck.md`](pck.md)).
- Математика детерминированная: только операции IEEE, битовые операции и
  целочисленные преобразования; без `libm`, `std` и `mul_add` (FMA), чтобы
  результаты воспроизводились побитово между платформами. `fmod` — точный
  IEEE-остаток с знаком `x`; `sin`/`cos`/`sin_cos` используют точное
  пятичастное Cody–Waite до `6.7e9` рад и Payne–Hanek по 1152-битной
  `2/π` за этим пределом, поэтому любой конечный аргумент даёт конечный
  результат (тесты: не хуже 4 ULP до `1e7` рад и до 16 ULP на крупных
  аргументах, включая `1e308`). Нефинитные входы задокументированы:
  `sin`/`cos`/`sin_cos` возвращают `NaN` (`(NaN, NaN)`). `sqrt` (≤ 4 ULP),
  `atan2` и `atan` (≤ 10 ULP) проверяются отдельными ULP-тестами и
  golden-векторами.
- `octant-time`, `octant-frames`, `octant-stars`, `octant-events`,
  `octant-apparent` и `octant-observer` — `#![forbid(unsafe_code)]`; новых
  файлов/атрибутов `unsafe` не добавлено, инвентарь workspace не меняется
  (см. [`architecture.md`](architecture.md) §7.1).
- Ошибки: `TimeError` (`NonFinite`, `OutOfRange`, `InvalidCalendarDate`,
  `InvalidTime`, `InvalidFormat`, `LeapSecondUnknown`, `NotLeapSecond`,
  `MissingEop`, `InvalidTable`) и `FrameError` (`NonFinite`, `OutOfRange`,
  `Time(TimeError)`, `ModelUnavailable`, `InvalidOrientation`,
  `GeodeticDomain`) — оба `#[non_exhaustive]`, реализуют `Display` и
  `core::error::Error`; `From<TimeError> for FrameError`. Новые типы ошибок
  (`#[non_exhaustive]`): `StarError`, `ObserverError`/`ApparentError`
  (`octant-apparent`), `EopError`/`RiseSetError` (`octant-observer`) и
  `EventsError<E>` (`octant-events`); подробности — [`observer.md`](observer.md),
  [`stars.md`](stars.md) и [`events.md`](events.md).
- Валидация входов: конечность и диапазоны эпох/дельт; конструкторы
  `Epoch` отклоняют экстремальные значения (`NonFinite`/`OutOfRange`, без
  паники и зацикливания; UTC `jd_parts`/`from_jd_parts` необратимы внутри
  `23:59:60`). `LeapTable::new` проверяет непустоту/id, диапазон дат,
  монотонность, конечность, `|offset| <= 100` с, `|rate| <= 1` с/сутки и
  шаг `+1` с; `EopTable::new` — непустоту/id, диапазон дат, монотонность,
  конечность, `|UT1−UTC| <= 2` с, `|xp|,|yp| <= 1″`, `|dx|,|dy| <= 100 mas`;
  `Eop::new` — `|UT1−TAI| <= 1000` с и те же пределы ориентации (ошибки
  `InvalidTable`/`NonFinite`/`OutOfRange`). Проверка ориентации
  (`InvalidOrientation`), домен широты/высоты/координат и конечность WGS84
  (`GeodeticDomain`), отказ на `NaN`/`Inf` на входах.
  `Rot3::apply_*`/`Transform::apply_*` (и `Mat3::mat_vec`) значения не
  валидируют — это ответственность вызывающего, как и у value-типов
  `octant-core`. `Mat3::is_orthonormal(tol)` возвращает `false` при
  нефинитных элементах матрицы и при `tol`, не являющемся конечным и
  строго положительным; `c2ixys`, `eors` и геодезические функции возвращают
  типизированные ошибки домена вместо `NaN`/`Inf`.

## 7. Данные ERFA и генерация таблиц

В `data/erfa/` вендорены без изменений исходники ERFA v2.0.1
(тег `v2.0.1`, коммит `9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`,
`https://github.com/liberfa/erfa`):

- `LICENSE` (BSD-3-Clause), `dat.c`, `dtdb.c`, `nut00a.c`, `nut00b.c`,
  `s06.c` — всего 6 файлов, 226 900 байт; `nut00a.c` (118 469 Б, SHA-256
  `a1538ec0277745db974ab76ca4b678a7602249bccecf9474e2b0268f9c2032ef`)
  содержит `xls[678]` и `xpl[687]` для `eraNut00a`. `SHA256SUMS` и
  детальное происхождение —
  [`../data/erfa/PROVENANCE.md`](../data/erfa/PROVENANCE.md).
- Таблицы генерируются детерминированным парсером C-инициализаторов в
  `xtask/src/erfa/`:

```bash
cargo xtask erfa gen     # проверить SHA256SUMS и перезаписать tables.rs/tables_2000a.rs
cargo xtask erfa check   # пересобрать в памяти и побайтово сравнить с закоммиченными
```

`gen` атомарно перезаписывает
`crates/octant-time/src/tables.rs` (`DTDB_TERMS: [DtdbTerm; 787]`,
`IERS_LEAP_ENTRIES: [LeapEntry; 42]`),
`crates/octant-frames/src/tables.rs` (`NUT00B_TERMS: [Nut00bTerm; 77]`,
`NUT00B_DPPLAN`/`NUT00B_DEPLAN`, `S06_S0`..`S06_S4` суммарно 66 членов,
`S06_SP: [f64; 6]`) и
`crates/octant-frames/src/tables_2000a.rs` (236 092 Б;
`NUT00A_TERMS: [Nut00aTerm; 678]`,
`NUT00A_PLANET_TERMS: [Nut00aPlanetTerm; 687]`, подключается только под
`#[cfg(feature = "iau2000a")]`). `check` печатает путь и первый
отличающийся байт и возвращает код 1 при расхождении. Сгенерированные
файлы помечены
`// @generated by \`cargo xtask erfa gen\`; DO NOT EDIT.` и заголовком
атрибуции ERFA; вручную их править нельзя.

Короткие формулы и полиномы портированы вручную с указанием функции ERFA
(`eraTaitt`, `eraTttai`, `eraTttcg`, `eraTcgtt`, `eraDtdb`, `eraTcbtdb`,
`eraTdbtcb`, `eraPfw06`, `eraObl06`, `eraFw2m`, `eraEra00`, `eraGmst06`,
`eraS06`, `eraSp00`, `eraPom00`, `eraC2ixys`, `eraEors`, `eraGd2gce`,
`eraGc2gde`, `eraNut06a`, `eraPnm06a`-цепочка и др.). В
`octant-apparent` портированы `eraAb`, `eraLd`, `eraLdsun`, `eraPmpx`,
`eraPmsafe`, `eraStarpm`, `eraStarpv`, `eraPvstar` и `eraAtciq`-цепочка;
в `octant-observer` — `eraRefco` и `eraAtioq`/`eraAtco13`-совместимое
наблюдаемое место. Исходники C не компилируются и не входят в сборку.

Лицензирование: ERFA распространяется под BSD-3-Clause, Copyright (C)
2013-2023 NumFOCUS Foundation (в `LICENSE` — 2013-2021; ERFA — производная
SOFA, перелицензированная с разрешения IAU SOFA Board). Копии лицензии
лежат в `crates/octant-time/LICENSE-ERFA`,
`crates/octant-frames/LICENSE-ERFA`, `crates/octant-apparent/LICENSE-ERFA`
и `crates/octant-observer/LICENSE-ERFA`, чтобы попадать в `.crate`; сам
`data/erfa/` в `.crate` не входит (упаковываются только сгенерированные
`src/tables.rs`/`src/tables_2000a.rs` и `LICENSE-ERFA`). Лицензия Octant
(MIT OR Apache-2.0) не перелицензирует ERFA-производные части. Атрибуция
также отражена в заголовках файлов с портированными формулами. См.
[`../data/erfa/PROVENANCE.md`](../data/erfa/PROVENANCE.md).

## 8. Тесты и эталоны

Основные наборы:

- `crates/octant-time/tests/golden_erfa.rs` — golden-векторы ERFA v2.0.1
  (`t_erfa_c.c` и таблица §5.1 дизайна): TAI↔TT, TT↔TCG, TDB↔TCB,
  `tdb_minus_tt_geocentric`, обратимость и монотонность TDB↔TT, смещения
  `LeapTable::iers` (1960/1966/1968, 1972–2017), поведение leap second
  (парсинг/форматирование/арифметика), границы и ошибки.
- `crates/octant-time/tests/calendar.rs` — известные даты MJD, високосные
  годы Julian/Gregorian, реформа 1582 года (`GREGORIAN_REFORM_MJD =
  -100_840`), нормализация и диапазоны `Epoch`, `TimeDelta`, ISO 8601
  parse/format и UTC-форматирование.
- `crates/octant-time/tests/math.rs` — точность и специальные значения
  детерминированной математики (`sin`/`cos`/`sin_cos`, `sqrt`, `atan2`,
  `atan`, точный IEEE `fmod`, `floor`), включая Payne–Hanek на больших
  аргументах (до `1e308`) и `NaN` для нефинитных `sin_cos`/`fmod`.
- `crates/octant-time/tests/validation.rs` — экстремальные входы конструкторов
  `Epoch`/`TimeDelta` (ошибки без паники), необратимость UTC `jd_parts` внутри
  leap second, физические пределы `EopTable`/`Eop`/`LeapTable` и
  устойчивость преобразований к огромным/нефинитным значениям.
- `crates/octant-time/tests/property.rs` — свойства преобразований,
  таблиц и календаря.
- `crates/octant-frames/tests/golden_erfa.rs` — `era00`, `gmst06`,
  `gast06`, `obl06`, `pfw06`, `nut00b`, `pmat06`, `pnm` (P03+2000B),
  `pom00`, `c2ixys`, `gcrs_to_itrs`/`itrs_to_gcrs`, WGS84
  (`gc2gd`/`gd2gc`), `fw2m` против `precession_bias`, независимые значения
  `sp00` и геометрия эклиптического поворота, `observer_gcrs` на экваторе
  (~465,1 м/с и численная производная), ортонормальность/`det = +1`;
  под фичей `iau2000a` — golden-векторы ERFA `t_nut00a`, `t_nut06a`,
  `t_pnm06a`, `t_c2i06a`, `t_xys06a`, `t_gst06a` и многодатный harness
  `eraPnm06a`/`eraC2i06a`/`eraGst06a`; без фичи — тест
  `golden_model_2000a_is_unavailable` (`FrameError::ModelUnavailable`).
- `crates/octant-frames/tests/property.rs` — ортонормальность и
  `det = +1` на сетке дат, производные против конечных разностей на сетке
  дат (`pnm`, `nut00b`, `Q`, `gcrs_to_itrs`), композиция/обращение `Rot3` и
  `Transform`, единицы `per_day`/`per_second`, обратимость WGS84 и проверки
  домена/ориентации, граничные случаи `c2ixys`/`eors`/`is_orthonormal`/WGS84;
  под `iau2000a` — производные `pnm`/`nut00a`/`Q`/`gcrs_to_itrs` для 2000A.
- `crates/octant-stars/tests/star.rs` — нормализация RA, эпохи
  `CatalogEpoch`, валидация полей/пределов, полярные звёзды и допустимый
  отрицательный параллакс; `catalog.rs` — синтетический `OCTSTR1`/`OCTAUX1`,
  парсинг/итерация/бинарный поиск/флаги/эпохи/ошибки/проверка SHA-256;
  `file.rs` — `File` mmap/copy, `HeaderOnly`/отложенная проверка, env;
  `property.rs` — усечения/случайные байты/мутации без паник; `reference.rs`
  — env-gated `OCTANT_STARS_OCTANT` (реальный Hipparcos-контейнер);
  `octant-data/tests/stars.rs` — контракт/мутации/лимиты/ошибки `OCTSTR1`.
- `crates/octant-events/tests/` — `events_synthetic.rs` (фазы/аспекты/
  ретроградность/полуоткрытое окно), `root_search.rs` (корни/wrap/касания),
  `extrema.rs` (минимальные расстояния/элонгации/восток-запад), `geometry_coords.rs`
  (освещённость, направления, `true_equator_of_date`/`true_ecliptic_of_date`,
  2000A под `iau2000a`), `properties.rs` (детерминированные property-проверки
  без паник); внешних эфемеридных golden-дат в крейте нет (план — интеграция
  в `octant-tests`, см. [`events.md`](events.md)).
- `crates/octant-apparent/tests/golden_erfa.rs` — golden-векторы ERFA
  `t_ab`, `t_ld`, `t_ldsun`, `t_pmpx`, `t_pmsafe`, `t_starpm`, `t_starpv`,
  `t_pvstar` (включая round-trip), большие собственные движения, политика
  `PARALLAX_OVERRIDDEN`/`VELOCITY_ZEROED` и типизированные ошибки домена;
  `observer_chain.rs` — `Site`, обязательность EOP, геометрия `ObserverState`
  против `eraApco`, композитная `apparent_star` против `eraAtciq`
  (`PnModel::Iau2006_2000A`), полюсная защита, единицы состояний, световое
  время/`apparent_body`/`apparent_body_geometric`/`geometric_body`/
  `astrometric_body`, влияние `dx/dy` на CIRS и непрерывность UT1 на leap
  дне; `property.rs` — детерминизм/конечность/отсутствие паник на случайных
  битах.
- `crates/octant-observer/tests/eop_parsers.rs` — синтетические
  `finals2000A` (приоритет Bulletin B, единицы, флаги/прогнозы, частичные
  CIP, календарь/лимиты, leap-граница UT1), C04 (единицы, 13/21 колонок,
  отказ 12h), `leap-seconds.list`, `tai-utc.dat`, мутированные/усечённые
  входы без паник, `std`-обёртки и лимиты чтения; `golden_erfa.rs` —
  `Refco`, `Atio13`, `Atco13` (под `iau2000a`), нулевое давление и домен
  рефракции; `horizontal.rs` — стороны света/азимут, южное полушарие,
  погода/рефракция, валидация `ApparentPlace`; `rise_set.rs` — аналитический
  оракул, полярные случаи, касание/множественные пересечения, движущееся
  склонение, ошибки опций/источника, полная цепочка «звезда -> observer ->
  observe -> rise/set».
- `octant-pck`: `tests/synthetic.rs` (синтетические контейнеры `OCTAUX1`/
  `OCTPCK1`, Clenshaw/границы/стыки/зазоры/`OutOfRange`, `Workspace`/батч,
  `File`/env), `property.rs` (мутации без паник, Clenshaw против независимой
  рекурсии) и `reference.rs` (эталоны J2000 EPM2021/INPOP21a и frame bias;
  env-gated `OCTANT_LUNAR_PCK` — реальный сконвертированный `.octant`).
  `octant-data/tests/aux.rs` проверяет `OCTAUX1`/`OCTPCK1`/`OCTSTR1` и
  ошибки; `xtask pck/tests.rs` — DAF/PCK type 2/20 LE/BE, `.tf`, манифест и
  реальные env-gated `OCTANT_EPM_BPC`/`OCTANT_INPOP_BPC`/`OCTANT_NAIF_BPC`;
  `xtask/src/stars/tests.rs` — `hip2.dat`/Gaia-парсеры, слияние/дубликаты,
  провенанс/метаданные, `check`, guard/атомарная запись и env-gated
  `OCTANT_HIPPARCOS_DAT`/`OCTANT_GAIA_CSV`.

Типичные команды:

```bash
cargo test -p octant-time -p octant-frames -p octant-stars \
    -p octant-events -p octant-apparent -p octant-observer --all-features --locked
cargo test --doc -p octant-time -p octant-frames -p octant-stars \
    -p octant-events -p octant-apparent -p octant-observer --all-features --locked
cargo test --manifest-path xtask/Cargo.toml stars
cargo check -p octant --no-default-features --features time
cargo check -p octant --no-default-features --features frames
cargo check -p octant --no-default-features --features frames-iau2000a
cargo check -p octant --no-default-features --features apparent
cargo check -p octant --no-default-features --features observer
cargo check -p octant --no-default-features --features events
cargo check -p octant --no-default-features --features "events,frames-iau2000a"
cargo check -p octant --no-default-features --features "observer,frames-iau2000a"
cargo check -p octant --no-default-features --features pck
cargo xtask erfa check
```

В CI, помимо общего `cargo test --workspace --all-features --locked`, данные
ERFA проверяются `erfa check` (включая `tables_2000a.rs`), а
`octant-time`, `octant-frames`, `octant-stars`, `octant-events`,
`octant-apparent`, `octant-observer` и фасад с
`frames`/`frames-iau2000a`/`apparent`/`observer`/`events` собираются для
`thumbv7em-none-eabihf` без `default-features`; список
`forbid(unsafe_code)` в `unsafe-audit` включает все новые крейты.
`octant-observer` без `std` не использует `alloc`, а с `std` проверяется
отдельно; `octant-stars` отдельно проверяется без фич, с `std`, `std,mmap`
и `std,copy-fallback`.

## 9. Что дальше

- **Топоцентрическая TDB−TT и производные.** В дизайне предусмотрены
  `tdb_minus_tt_topo(tt, ut1, elong, u_km, v_km)` и ненулевые
  `Wdot`/`sdot`/производные CIP при необходимости; сейчас используется
  геоцентрическая `TDB−TT` и нулевые `Wdot`/`sdot` (см.
  [`design/time-frames.md`](design/time-frames.md) и [`observer.md`](observer.md)).
- **Видимые места: уточнения.** Планетные гравитационные дефлекторы
  (`eraLdn`), релятивистские поправки второго порядка и 3D-ветка
  `StarApparentOptions::exact_space_motion` (сейчас
  `ApparentError::UnsupportedOption`) — следующие шаги; базовая цепочка
  «геометрия → световое время/`pmsafe` → `Ld`/`Ldsun` → `Ab` → `Q` →
  горизонт/рефракция/rise-set» уже реализована.
- **Звёздный каталог (реализовано, расширения).** `OCTAUX1`/`OCTSTR1`
  (`aux_kind = 4`), `octant-stars` (`StarCatalog`/`File`), `cargo xtask
  stars inspect|convert|check` и fetch-only `scripts/fetch-star-catalog.sh`
  (Hipparcos-2/Gaia) реализованы; см. [`stars.md`](stars.md). Вне MVP схемы
  1: фотометрия/ошибки/`ruwe`, угловой индекс (`aux_index`; возможен
  `aux_schema = 2`), полный Gaia и точная конверсия TCB→TDB (`ref_epoch`
  DR4 `2017.5` на реальной выгрузке не проверялся).
- **События (реализовано, S3/S4).** `octant-events` реализует MVP
  (фазы/аспекты/расстояния/элонгации/пересечения/освещённость); видимая
  величина (S3), затмения/покрытия/транзиты/Besselian/лимб (S4) и внешние
  эфемеридные golden-даты в интеграционных тестах — следующие этапы; см.
  [`events.md`](events.md) и [`design/events.md`](design/events.md).
- **v6, малые тела, звёзды и PCK (реализовано), оставшееся.** Универсальный
  контейнер `.octant` v6, SPK type 21 (MDA), каталог малых тел `OCTCAT1`
  (MPCORB/SBDB), Horizons SPK, резолвер `octant-catalog`, звёздный каталог
  (`OCTSTR1`, `octant-stars`, `xtask stars`) и лунная PCK-ориентация
  (`OCTAUX1`/`OCTPCK1`, `octant-pck`, `xtask pck`, скрипт
  `scripts/fetch-lunar-pck.sh`) реализованы; см.
  [`small-bodies.md`](small-bodies.md), [`container.md`](container.md),
  [`jpl.md`](jpl.md), [`pck.md`](pck.md) и [`stars.md`](stars.md). Остаются
  на будущее: `OCTAUX1` для EOP/leap (`aux_kind = 1/2` сейчас отклоняются
  `UnsupportedAuxSchema`), `rewrap-v6`; требования безопасности —
  [`design/security-astronomy.md`](design/security-astronomy.md).
- **Данные EOP/leap.** Парсеры и fetch-only скрипт
  `scripts/fetch-iers-eop.sh` реализованы; локальный бинарный кэш
  `OCTAUX1` (`aux_kind = 1/2`, `service_id = 2/3`) и интеграция с
  `octant-data` не делались (формат v6 не менялся).

## 10. См. также

- [`observer.md`](observer.md) — `octant-stars` (типы), `octant-apparent`,
  `octant-observer`: состояния тел, EOP/leap-парсеры, `ObserverState`,
  видимые места звёзд и тел, горизонт/рефракция, восходы/заходы/транзиты,
  ограничения и лицензии.
- [`stars.md`](stars.md) — звёздный каталог `OCTSTR1`/`OCTAUX1`,
  `octant-stars`, `xtask stars`, `scripts/fetch-star-catalog.sh`,
  Hipparcos-2/Gaia и ограничения.
- [`events.md`](events.md) — `octant-events`: фазы Луны, соединения/
  противостояния, минимальные расстояния, элонгации, освещённость,
  координаты/окно/лимиты/ошибки и отложенные S3/S4.
- [`pck.md`](pck.md) — лунная PCK-ориентация: `OCTAUX1`/`OCTPCK1`, реальные
  файлы EPM2021/INPOP21a/NAIF DE421, `xtask pck`, `octant-pck`, фича `pck`,
  ограничения и лицензии.
- [`licenses.md`](licenses.md) — лицензии кода, ERFA и данных (включая
  IERS EOP/leap, Hipparcos-2/Gaia и лунные PCK).
- [`design/time-frames.md`](design/time-frames.md) — полная спецификация
  `octant-time` и `octant-frames` (MVP и IAU 2006/2000A).
- [`design/apparent-observer.md`](design/apparent-observer.md) — полная
  спецификация `octant-apparent`/`octant-observer` (исходные типы
  `octant-stars`; реализованный звёздный каталог —
  [`design/star-catalog.md`](design/star-catalog.md) и [`stars.md`](stars.md)).
- [`design/star-catalog.md`](design/star-catalog.md) — спецификация
  звёздного каталога `OCTSTR1`.
- [`design/events.md`](design/events.md) — спецификация `octant-events`
  (MVP и отложенные S3/S4).
- [`design/v6-small-bodies.md`](design/v6-small-bodies.md) — архитектурная
  спецификация v6, SPK type 21 и каталога малых тел (реализованные части —
  [`container.md`](container.md) и [`small-bodies.md`](small-bodies.md);
  EOP/leap-части `OCTAUX1` и `rewrap-v6` остаются проектными;
  PCK-часть реализована и описана в [`design/pck-aux.md`](design/pck-aux.md)
  и [`pck.md`](pck.md), звёздный каталог — в
  [`design/star-catalog.md`](design/star-catalog.md) и
  [`stars.md`](stars.md)).
- [`design/security-astronomy.md`](design/security-astronomy.md) — модель
  угроз и требования безопасности астрономического расширения.
- [`architecture.md`](architecture.md) — карта крейтов, фичи, unsafe,
  тесты.
- [`developers.md`](developers.md) — команды сборки/проверки, no_std и
  feature-матрица.
- [`../data/erfa/PROVENANCE.md`](../data/erfa/PROVENANCE.md) — происхождение
  и SHA-256 данных ERFA.
