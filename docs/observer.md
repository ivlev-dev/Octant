# Наблюдатель, видимые места и звёзды (`octant-stars`, `octant-apparent`, `octant-observer`)

Статус: реализованная итерация ветки `feat-astronomy` поверх
`octant-time` (MVP), `octant-frames` (включая IAU 2006/2000A) и
универсального контейнера v6. Спецификация —
[`design/apparent-observer.md`](design/apparent-observer.md); время, шкалы и
системы отсчёта — [`astronomy.md`](astronomy.md); малые тела —
[`small-bodies.md`](small-bodies.md); лицензии и данные —
[`licenses.md`](licenses.md).

Добавлены три независимых от `std` крейта:

| Крейт | Назначение | Зависимости | Фичи |
|---|---|---|---|
| `octant-stars` | `Star`, `CatalogEpoch`, `StarError` и звёздный каталог `OCTAUX1`/`OCTSTR1` (`StarCatalog`/`StarEntry`/`StarEntries`/`File`; см. [`stars.md`](stars.md)); ядро `no_std` по умолчанию | `octant-data`, `octant-time` | `default = []`, `std`, `mmap`, `copy-fallback` |
| `octant-apparent` | астрометрия, световое время, аберрация, отклонение света Солнцем, видимые места звёзд и тел, `Site`/`ObserverState`, порты ERFA; безусловно `no_std` | `octant-core`, `octant-time`, `octant-frames`, `octant-stars` | `iau2000a` |
| `octant-observer` | парсеры EOP/leap, `Weather`, `Refraction`/`refco`, `observe`/`ObservedPlace`, `find_rise_set`/`find_meridional_transits`; `no_std`-ядро плюс опциональный `std` | `octant-core`, `octant-time`, `octant-frames`, `octant-apparent` | `std`, `iau2000a` |

Все три крейта `#![forbid(unsafe_code)]` и `#![deny(missing_docs)]`.
`octant-stars` по умолчанию (`default = []`) и `octant-apparent` не
используют `alloc`/`std`/`libm`; фичи `octant-stars` `std`/`mmap`/
`copy-fallback` добавляют только загрузчик `File` и `octant-data/std`.
`octant-observer` без фичи `std` также не использует `alloc`/`std`/`libm`,
а `std` добавляет только владеющие `EopFile`/`LeapFile` и чтение файлов.
Ни один крейт не содержит сетевого доступа, встроенных таблиц EOP или
загружаемых каталогов/эфемерид (реальные Hipparcos-2/Gaia — только
fetch-only вне репозитория; см. [`stars.md`](stars.md)).

## 1. Установка и фичи фасада

Новые фичи фасада `octant` не входят в `default` и не меняют поведение
существующих пользователей:

| Фича | По умолчанию | Действие |
|---|---|---|
| `apparent` | нет | реэкспорт `octant_apparent` как `octant::apparent` и `octant_stars` как `octant::stars`; подразумевает `frames` (и `time`); не включает `std`/`libm` |
| `observer` | нет | реэкспорт `octant_observer` как `octant::observer`; подразумевает `apparent`; не включает `std`/`libm` |
| `frames-iau2000a` | нет | включает `octant-frames/iau2000a`, а также `octant-apparent?/iau2000a`, `octant-observer?/iau2000a` и `octant-events?/iau2000a`, если эти крейты подключены |
| `std` | да (у фасада) | пробрасывает `octant-stars?/std` (типы загрузчика `File`) и `octant-observer?/std` (владеющие `EopFile`/`LeapFile` и чтение файлов); `mmap`/`copy-fallback` фасада пробрасывают `octant-stars?/mmap`/`copy-fallback` |

```toml
[dependencies]
# Видимые места и звёзды (без файловых загрузчиков и без std):
octant = { version = "0.1", default-features = false, features = ["apparent"] }

# Плюс EOP/leap-парсеры, рефракция, горизонт и восходы/заходы:
octant = { version = "0.1", default-features = false, features = ["observer"] }

# IAU 2006/2000A (PnModel::Iau2006_2000A) для apparent/observer:
octant = { version = "0.1", default-features = false, features = ["observer", "frames-iau2000a"] }

# Владеющие EopFile/LeapFile и чтение файлов (std):
octant = { version = "0.1", default-features = false, features = ["observer", "std"] }
```

Крейты можно подключать напрямую:

```toml
octant-stars = "0.1"
octant-apparent = "0.1"
octant-observer = "0.1"
```

Пути фасада: `octant::stars::*` (`Star`, эпохи и звёздный каталог;
`stars::File` доступен с `apparent` + `std` + `mmap`/`copy-fallback`),
`octant::apparent::*` (включая реэкспорт `octant::apparent::Star`),
`octant::observer::*`. Без фичи `frames-iau2000a` (или
`octant-frames/iau2000a`) `PnModel::Iau2006_2000A` возвращает
`FrameError::ModelUnavailable`; с фичей доступны таблицы 2000A
(`tables_2000a.rs`, 678 luni-solar + 687 planetary членов, генерируются
`cargo xtask erfa gen/check`). Подробности — [`astronomy.md`](astronomy.md).

Граф зависимостей:

```text
octant-core ── octant-time ── octant-stars
      │             │               │
      │             ├── octant-frames ──┐
      │             │        │          │
      │             │        ▼          ▼
      │             │   octant-apparent ── octant-observer
      │             │        ▲
      │             │        │ (опционально events)
      │             └── octant-events
      └─ octant-data ── octant-stars (разбор OCTSTR1; default-features = false)
```

Нет зависимостей на `octant-spk`, `octant-jpl`, `octant-planetary`,
`octant-elp2000` или `octant-catalog`: состояния тел передаются вызывающим
через структуры/замыкания. `octant-stars` зависит от `octant-data` только
как `no_std`-парсер контейнеров (без данных и сети); `File` включается
только фичами `std`/`mmap`/`copy-fallback`. `octant-events` зависит от
`octant-time`/`octant-frames`/`octant-apparent` и не тянет `octant-observer`
или парсеры EOP/leap ([`events.md`](events.md)).

## 2. Состояния тел и единицы

Контракт не зависит от эфемеридного крейта. Все величины — в осях
BCRS/ICRS (для GCRS-векторов оси те же, различие только в начале
координат) и в шкале TDB для времени; единицы — а. е. и а. е./сутки:

- `BarycentricState { position_au, velocity_au_per_day }` — SSB → тело;
- `GeometricState { position_au, velocity_au_per_day }` — наблюдатель →
  тело, без светового времени, аберрации и отклонения света;
- `EarthSunState { earth, sun }` — состояния Земли (SSB → геоцентр) и
  Солнца (SSB → Солнце) на одну эпоху TDB.

Конструкторы `new`, `from_au_per_day`, `from_km`, `from_km_per_s`
(`BarycentricState`, `GeometricState`), `EarthSunState::new` проверяют
конечность и переполнение при преобразовании единиц и возвращают
`ApparentError::InvalidState`. Предел `|v| < c` проверяется там, где
формируется `bm1` (`ObserverState`), а не в конструкторе. Эпоха не
хранится неявно в состоянии: её передаёт аргумент функции/замыкания.
Константы `AU_M`, `SECONDS_PER_DAY`, `C_AU_PER_DAY` доступны из
`octant::apparent`.

Адаптеры вызывающего:

- `octant-spk`/`octant-jpl`: `state_au`/`state_au_et` уже дают AU и
  AU/сутки; для км/км-с используйте `from_km`; при необходимости
  получение состояния относительно Земли и вычитание/сложение
  геоцентрического вектора наблюдателя — на стороне вызывающего.
- `octant-planetary`: гелиоцентрическое `state_icrf` (ICRF, AU/сутки) +
  барицентрическое состояние Солнца → `BarycentricState`.
- `octant-elp2000`/`octant-elpmpp02`: геоцентрическая Луна в эклиптике
  J2000; переведите в ICRS (`octant_frames::ecliptic_j2000_to_icrs`) и
  прибавьте состояние Земли для барицентрического состояния либо
  вычтите геоцентрический вектор наблюдателя для топоцентрического.

## 3. EOP и leap-second данные (`octant-observer::eop`)

Парсеры недоверенного текстового ввода написаны без `alloc`: результат
пишется в срез вызывающего, ошибки — `EopError` (`#[non_exhaustive]`,
`Display`, `core::error::Error`). Общие ограничения:
`EopParseOptions` по умолчанию — `predictions = PredictionPolicy::Reject`,
`max_bytes = 64 MiB`, `max_rows = 1_000_000`, `max_gap_mjd = 1`,
`max_header_lines = 256` (считаются все строки до первой строки данных,
включая пустые и комментарии; официальный `leap-seconds.list` содержит 85
строк заголовка); длина строки ≤ 512 байт; в строках-комментариях и
заголовках до данных допустим ASCII tab (`0x09`), а строки данных строгие —
без управляющих символов, включая tab; прочие ASCII control-символы и DEL
отклоняются везде; `id` непустой, ≤ 128 байт, без управляющих символов;
вход обязан быть UTF-8; срезы и числа проверяются детерминированно, без
паник.

### 3.1. Форматы и единицы

- **`finals2000A`** (`parse_finals2000a_into`): фиксированные 1-based
  колонки USNO/IERS. `xp`/`yp` — угловые секунды, `UT1−UTC` — секунды,
  `dX`/`dY` — миллисекунды дуги (mas), переводятся в радианы через
  `DAS2R`. Полный блок Bulletin B из пяти полей (`xp`, `yp`, `UT1−UTC`,
  `dX`, `dY`) имеет приоритет; частично заполненный B-блок —
  `IncompleteRow`. Иначе используется Bulletin A с флагами `I`/`P`:
  P-строка при `PredictionPolicy::Reject` даёт
  `EopError::PredictionNotAllowed`, при `Allow` принимается и
  учитывается в `EopMeta::predicted_rows`. Если весь ряд не содержит
  `dX/dY`, выставляются нули и `has_cip_offsets = false`; смешение строк
  с CIP и без — `PartialCipOffsets`. Даты сверяются с календарём
  (`InvalidCalendar`) и должны строго возрастать с шагом ≤ `max_gap_mjd`.
- **EOP 20 C04** (`parse_c04_into`): поля через пробелы, заголовки
  `#` (в комментариях/заголовках до данных допустим tab; строки данных
  строгие); принимаются 13 базовых колонок либо 21 (13 значений + 8 колонок
  ошибок), иное число полей — `InvalidFormat`. `x`, `y`, `dX`, `dY` —
  **угловые секунды** (не mas), `UT1−UTC` — секунды. Поддерживаются
  только строки 0h UTC (`HH == 0`); строки 12h (и иной час) отклоняются
  `EopError::UnsupportedSampling`. `has_cip_offsets = true`, прогнозных
  флагов нет.
- **`leap-seconds.list`** (`parse_leap_seconds_into`): строки
  `ntp_seconds tai_minus_utc`, комментарии `#`, директивы `$`/`#@`
  игнорируются (официальный формат с tab-отступами в комментариях и
  хвостовым `#`-блоком принимается штатными лимитами); `ntp_seconds` —
  секунды от 1900-01-01 (MJD 15020) и должны быть кратны 86 400 (иначе
  `UnsupportedSampling`). Каждая запись — постоянный скачок
  (`ref_mjd = mjd`, `rate_per_day = 0`).
- **`tai-utc.dat`** (`parse_leap_dat_into`): ограниченная грамматика
  `YYYY MON D [HH:MM:SS] [JD <jd>] TAI-UTC= <value> S [ + (MJD|JD - <ref>)
  X <rate> S ]`; комментарии `#`/заголовки могут содержать tab,
  сохраняются drift-записи 1960–1971 (`offset_at_ref`, `rate_per_day`) и
  постоянные скачки 1972+.
- Оба leap-парсера проверяют монотонность/дубликаты/пределы
  (`|offset| <= 100`, `|rate| <= 1`), а правило ровно `+1` с между
  соседними постоянными смещениями проверяет `ParsedLeap::table()`
  (`LeapTable::new`); встроенная `LeapTable::iers()` покрывает
  1960–2017 и не предсказывает будущие скачки.

### 3.2. Владеющие `std`-обёртки и чтение файлов

С фичей `std` доступны `EopFile` и `LeapFile` (реэкспорт в
`octant::observer` и `octant::observer::eop`):

- `EopFile::parse_finals2000a`, `parse_c04`, `from_path_finals2000a`,
  `from_path_c04`, `samples`, `meta`, `id`, `table`;
  `LeapFile::parse_leap_seconds`, `parse_tai_utc_dat`,
  `from_path_leap_seconds`, `from_path_tai_utc_dat`, `entries`, `id`,
  `table`.
- `id` строится из даты: `finals2000A-YYYY-MM-DD`,
  `eopc04-YYYY-MM-DD`, `leap-seconds-YYYY-MM-DD`,
  `tai-utc-YYYY-MM-DD`.
- Чтение файла проверяет `symlink_metadata` (регулярный файл, не
  симлинк/каталог, иначе `EopError::NotRegularFile`), проверяет размер по
  метаданным до и после открытия и фактически прочитанный объём
  (`InputTooLarge`), ошибки ввода-вывода — `EopError::Io(kind)`.
  **Остаточный риск:** между проверкой метаданных и `open` возможна
  гонка подмены симлинка/файла (TOCTOU); `O_NOFOLLOW` здесь не
  используется, и для недоверенных каталогов это документированное
  ограничение.

Пример (синтетические данные, реальные файлы IERS не входят в
репозиторий):

```rust
use octant::observer::{EopFile, EopParseOptions, LeapFile};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Одна строка C04 0h UTC (13 полей); в реальной таблице нужен
    // ежедневный ряд, покрывающий эпоху наблюдения.
    let c04 = "2013 04 02 0 56384.00 0.1234560 -0.1000000 0.1550675 0.0500000 -0.0400000 0.000000 0.000000 0.000000\n";
    let eop_file = EopFile::parse_c04(c04.as_bytes(), EopParseOptions::default())?;
    assert_eq!(eop_file.meta().row_count, 1);
    let eop = eop_file.table()?;

    let leap_file = LeapFile::parse_leap_seconds(
        b"2272060800 10\n2287785600 11\n",
        EopParseOptions::default(),
    )?;
    let leap = leap_file.table()?;

    let _ = (&eop, &leap);
    Ok(())
}
```

Без `std` (no_std) парсеры пишут в срез вызывающего; например, для
leap-файла:

```rust
use octant::observer::{EopParseOptions, parse_leap_seconds_into};
use octant::time::{LeapEntry, LeapTable};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut entries = [LeapEntry {
        mjd: 0,
        ref_mjd: 0,
        offset_at_ref: 0.0,
        rate_per_day: 0.0,
    }; 2];
    let parsed = parse_leap_seconds_into(
        b"2272060800 10\n2287785600 11\n",
        &mut entries,
        EopParseOptions::default(),
        "leap-synthetic",
    )?;
    let table: LeapTable<'_> = parsed.table()?;
    assert_eq!(parsed.len(), 2);
    let _ = table;
    Ok(())
}
```

### 3.3. Загрузка данных: только скрипт, не библиотека

Данные IERS EOP и leap seconds **не хранятся** в git, `data/`, `.crate`
или релизном архиве: они меняются, содержат прогнозы и новые leap
seconds. В библиотеке нет HTTP-клиента, чтения URL из окружения или
автоматической загрузки. Реальный файл можно получить только вне
репозитория скриптом `scripts/fetch-iers-eop.sh` (fetch-only):

```bash
scripts/fetch-iers-eop.sh --dest "$HOME/.cache/octant-iers" \
    --kind all --accept-license
scripts/fetch-iers-eop.sh --dest "$HOME/.cache/octant-iers" \
    --kind c04 --dry-run
```

Скрипт:

- использует жёсткий HTTPS allowlist (URL нельзя передать аргументом
  или переменной окружения): `finals2000A.all` с
  `datacenter.iers.org`, `eopc04.1962-now` и `leap-seconds.list` с
  `hpiers.obspm.fr`;
- требует `--accept-license` для загрузки и отказывается писать в
  git-репозиторий (включая `data/` и корень проекта; `--out` — псевдоним
  `--dest`, `--kind finals|c04|leap|all` повторяемый, `--force` нужен
  для перезаписи, `--dry-run` печатает план без сети);
- проверяет TLS (`--proto '=https'`, `--proto-redir '=https'`,
  `--tlsv1.2`, без `-k`), запрещает редиректы (`--max-redirs 0`, чтобы
  запрос не мог уйти с allowlist-хоста), ограничивает время/размер
  (64 MiB, повторная проверка размера), делает до 3 попыток;
- пишет `<file>.part` и атомарно переименовывает, ведёт `SHA256SUMS`,
  `manifest.json` и `<file>.json` (`source_url`/`fetched_at`/`sha256`/
  `bytes`);
- печатает атрибуцию IERS/USNO/Paris Observatory и IERS/NIST; данные не
  перелицензируются, условия upstream сохраняются.

## 4. Наблюдатель (`octant-apparent`)

`Site` хранит провалидированные геодезические координаты WGS84
(`GeodeticWgs84 { lon_rad, lat_rad, height_m }`): долгота к востоку,
нормализуется `fmod` в `[0, 2π)`, `|lat| <= π/2`, `|height| <= 1e9` м,
иначе `ObserverError::InvalidSite`.

`ObserverState` — полное состояние наблюдателя на эпоху; поля приватные,
геттеры: `tdb()`, `tt()`, `tai()`, `ut1()`, `site()`, `orientation()`,
`model()`, `earth()`, `sun()`, `geocentric()`, `observer_barycentric()`,
`sun_to_observer_unit()`, `sun_distance_au()`, `velocity_over_c()`,
`bm1()`.

Конструкторы:

```rust
ObserverState::from_tai(
    site, tai, &leap, &eop, model,
    |tdb| -> Result<EarthSunState, ObserverError> { /* адаптер эфемериды */ },
)
ObserverState::from_utc(site, utc, &leap, &eop, model, earth_sun_at)
```

`from_tai` переводит `TAI → TT → TDB` (геоцентрическая модель
`tdb_minus_tt_geocentric`), требует EOP на эпоху (`EopTable::at`,
`MissingEop → ObserverError::MissingEop`), вызывает
`octant_frames::observer_gcrs` (позиция и скорость вращения наблюдателя
в GCRS), складывает геоцентрическое положение/скорость с состоянием
Земли и проверяет конечность, `sun_distance_au > 0`, `|v| < c` и
`bm1 = sqrt(1 − |v|²)`. Ошибка адаптера отображается в
`ObserverError::Ephemeris`. EOP обязательны: молчаливая подстановка
`UT1 = UTC` или нулевых `xp/yp/dx/dy` запрещена.

Пример с синтетическим состоянием Земли и Солнца:

```rust
use octant::apparent::{
    BarycentricState, EarthSunState, ObserverState, Site,
};
use octant::frames::PnModel;
use octant::time::{EopSample, EopTable, Epoch, LeapTable, Tai};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let leap = LeapTable::iers();
    let samples = [
        EopSample {
            mjd_utc: 51_544,
            ut1_minus_utc: 0.0,
            xp: 0.0,
            yp: 0.0,
            dx: 0.0,
            dy: 0.0,
        },
        EopSample {
            mjd_utc: 51_545,
            ut1_minus_utc: 0.0,
            xp: 0.0,
            yp: 0.0,
            dx: 0.0,
            dy: 0.0,
        },
        EopSample {
            mjd_utc: 51_546,
            ut1_minus_utc: 0.0,
            xp: 0.0,
            yp: 0.0,
            dx: 0.0,
            dy: 0.0,
        },
    ];
    let eop = EopTable::new(&samples, "synthetic-2000")?;

    let deg = core::f64::consts::PI / 180.0;
    let site = Site::new(37.6173 * deg, 55.7558 * deg, 150.0)?;

    // Синтетика: Земля в (1, 0, 0) AU, Солнце в SSB.
    let earth = BarycentricState::from_au_per_day([1.0, 0.0, 0.0], [0.0; 3])?;
    let sun = BarycentricState::from_au_per_day([0.0; 3], [0.0; 3])?;
    let earth_sun = EarthSunState::new(earth, sun)?;

    let tai = Epoch::<Tai>::from_jd_parts(2_451_545.0, 0.0)?;
    let observer = ObserverState::from_tai(
        site,
        tai,
        &leap,
        &eop,
        PnModel::Iau2006_2000B,
        |_tdb| Ok(earth_sun),
    )?;
    assert!(observer.sun_distance_au() > 0.0);
    assert!(observer.bm1() > 0.0 && observer.bm1() <= 1.0);
    Ok(())
}
```

## 5. Видимые места (`octant-apparent`)

Стадии разделены типами, чтобы нельзя было перепутать системы координат
или повторно применить поправку:

| Стадия | Что учтено | Что не учтено | Система |
|---|---|---|---|
| `GeometricPlace` | геометрическое направление/расстояние наблюдатель → тело на эпоху TDB | световое время, аберрация, отклонение, прецессия/нутация, рефракция | ICRS/BCRS-оси |
| `AstrometricPlace` | световое время (итерация для тел / `pmpx` для звёзд), собственное движение/параллакс/лучевая скорость, солнечное отклонение `Ldsun` | аберрация, `Q`, Earth rotation, рефракция | ICRS/BCRS-оси |
| `ApparentPlace` | `Astrometric` + аберрация `Ab` по полной барицентрической скорости наблюдателя (годовая + суточная, включая потенциал Солнца) + `gcrs_to_cirs` (`Q`: frame bias, IAU 2006 precession, 2000B/2000A nutation, CIP `dx/dy`, CIO `s06`) | Earth rotation (UT1), полярное движение `W`, горизонт, рефракция | CIRS (CIO-based) |

Поля `ApparentPlace`: `ra_cirs_rad` (`[0, 2π)`), `dec_cirs_rad`,
`unit_cirs`, `light_time_days: Option<f64>`, `t_emit_tdb: Option<Epoch<Tdb>>`
(для звёзд оба `None`). `ApparentPlace` — **топоцентрическое** место:
суточная аберрация уже включена в `Ab`, и `observe` её повторно не
применяет.

Публичные порты ERFA v2.0.1 (BSD-3-Clause):

- `ab(pnat, v, s, bm1) -> Result<[f64; 3], ApparentError>` (`eraAb`) —
  релятивистская аберрация с членом потенциала Солнца (`ERFA_SRS_AU`);
  `eraAbp` в ERFA v2.0.1 отсутствует и не реализован;
- `ld(bm, p, q, e, em, dlim)` (`eraLd`) и `ldsun(p, e, em)` (`eraLdsun`);
- `pmpx`, `pmsafe`, `starpm`, `starpv`, `pvstar` — звёздная кинематика
  (координатные `pmr = dα/dt` у ERFA-портов; `Star` хранит `μ_α*`).

### 5.1. Звёзды (`Star`, `StarExt`)

`Star` (`octant-stars`, реэкспорт `octant::apparent::Star` и
`octant::stars::Star`):

- поля: RA/Dec (рад), `μ_α* = cos(dec)·dα/dt` и `μ_δ` (рад/юлианский
  год), параллакс (угл. сек), лучевая скорость (км/с, + удаление),
  `ref_epoch: Epoch<Tdb>`;
- `Star::new(...)`, `Star::from_julian_year_tdb(..., year)`,
  `Star::epoch_from_julian_year_tdb(year)`;
- валидация: конечность, `|dec| <= π/2`, RA нормализуется `fmod` в
  `[0, 2π)`, `|pm| <= 1e-3` рад/год, `|parallax| <= 1e4` угл. сек,
  `|rv| <= 1e5` км/с; ошибки `StarError::{InvalidField, NonFinite,
  OutOfRange}`. Неположительный параллакс допускается типом, но
  `pmsafe`-цепочка заменяет его на минимальный и сообщает
  `StarWarnings::PARALLAX_OVERRIDDEN` (или ошибку при
  `strict_parallax`);
- `CatalogEpoch::{J1991_25, J2000, J2016}`,
  `from_julian_year`, `to_epoch_tdb`, `from_epoch_tdb`;
- `propagate_to(to, StarPropagationOptions { strict_parallax,
  strict_velocity }) -> Result<PropagatedStar, ApparentError>` (порт
  `eraPmsafe`/`eraStarpm`; `PropagatedStar { catalog, warnings }`;
  вблизи полюса `|cos(dec)| <= 1e-8` используется 3D-касательный вектор
  без деления на `cos(dec)`);
- `StarExt` (нужно импортировать трейт): `star.propagate_to(...)`,
  `star.astrometric(&observer)`, `star.apparent(&observer, model)`,
  `star.apparent_with_options(&observer, model, opts)`;
- свободные функции: `apparent_star(star, observer, model)`,
  `apparent_star_with_options(...)`, `astrometric_star`,
  `propagate_star`.

Цепочка `apparent_star`: приведение каталога к J2000 через
`pmsafe` (если эпоха не J2000) → `pmpx` с барицентрическим положением
наблюдателя → `ldsun` → `ab` → `Q = gcrs_to_cirs(tt, model,
orientation)`; это ERFA-совместимая цепочка `eraAtciq` (golden
`eraAtco13`). `StarApparentOptions::exact_space_motion = true`
зарезервирован и возвращает `ApparentError::UnsupportedOption` (тихий
откат на `pmpx` исключён). Для больших PM/далёких эпох используйте
явную 3D-пропагацию `pmsafe`/`starpv` через `propagate_to`; `pmpx`
линеен по времени и не является точным 3D-решением на тысячелетиях.

Пример:

```rust
use octant::apparent::{Star, StarExt, apparent_star};
use octant::frames::PnModel;
// observer — из примера §4.

fn star_example(observer: &octant::apparent::ObserverState)
    -> Result<(), Box<dyn std::error::Error>>
{
    let star = Star::from_julian_year_tdb(
        1.234, 0.789, 1.0e-5, -2.0e-5, 0.01, 10.0, 2000.0,
    )?;
    let model = PnModel::Iau2006_2000B;
    let place = star.apparent(observer, model)?;
    assert!((0.0..core::f64::consts::TAU).contains(&place.ra_cirs_rad));
    let same = apparent_star(&star, observer, model)?;
    assert_eq!(place, same);
    Ok(())
}
```

### 5.2. Тела Солнечной системы

`apparent_body(observer, model, target_at, opts)` принимает замыкание
`FnMut(Epoch<Tdb>) -> Result<BarycentricState, ApparentError>` (SSB →
цель), итерирует `t_emit = t_obs − |r_target(t_emit) − r_obs(t_obs)| / c`
(`LightTimeOptions { max_iter: 16, tol_days: 1e-13 }` по умолчанию;
несходимость — `ApparentError::NoConvergence`, последний итерат не
возвращается молча), применяет солнечное отклонение по
`ApparentBodyOptions::deflection` (`Deflection::{Solar (по умолчанию),
None}`), аберрацию и `Q`. `apparent_body_geometric` принимает уже
топоцентрическое `GeometricState` относительно наблюдателя на `t_obs`.
Есть также стадии `geometric_body` и `astrometric_body`; адаптеры-трейты
`BarycentricEphemeris`/`GeometricEphemeris` реализованы для замыканий.

Пример с адаптером состояния (без зависимости на `octant-spk`):

```rust
use octant::apparent::{
    ApparentBodyOptions, BarycentricState, ObserverState, apparent_body,
};
use octant::frames::PnModel;

fn body_example(observer: &ObserverState)
    -> Result<(), Box<dyn std::error::Error>>
{
    // В реальном коде здесь: octant_spk::Ephemeris::state_au (SSB/центр)
    // или octant_planetary::state_icrf + состояние Солнца.
    let target = BarycentricState::from_au_per_day(
        [0.5, 0.2, -0.1],
        [0.0, 0.001, 0.0],
    )?;
    let place = apparent_body(
        observer,
        PnModel::Iau2006_2000B,
        |_tdb| Ok(target),
        ApparentBodyOptions::default(),
    )?;
    assert!(place.light_time_days.is_some());
    assert!(place.t_emit_tdb.is_some());
    Ok(())
}
```

Ограничения тел: планетные гравитационные дефлекторы (`eraLdn` и т. п.),
релятивистские поправки второго порядка и топоцентрическая поправка
`TDB−TT` не реализованы; используется геоцентрическая модель `TDB−TT`
из `octant-time`. Состояния должны быть геометрическими (без светового
времени/аберрации). Точность ограничена качеством переданной эфемериды
и выбранной моделью прецессии-нутации (`PnModel`).

## 6. Горизонт, рефракция, восходы/заходы и транзиты (`octant-observer`)

`Weather` (валидируется при создании и в `refco`/`observe`):
`pressure_hpa ∈ [0, 1200]` (0 отключает рефракцию),
`temperature_c ∈ [-100, 60]`, `humidity ∈ [0, 1]`,
`wavelength_um ∈ [0.1, 1e6]`; `Weather::standard_optical()` =
`1013.25 hPa, 10 °C, 0.5, 0.55 µm`; вне домена —
`ObserverError::InvalidWeather`. `refco(weather) -> Result<(f64, f64),
ObserverError>` — порт `eraRefco`, возвращает коэффициенты `(A, B)` для
`dZ = A tan Z + B tan³ Z` (радианы; при нулевом давлении ровно нули).

`observe(&apparent, &observer, refraction) -> Result<ObservedPlace,
ObserverError>` применяет CIRS → ITRS (`W·Rz(ERA)`), локальный горизонт
ENU, опциональную рефракцию и возвращает `ObservedPlace`:
`azimuth_rad` (N = 0, E = π/2, `[0, 2π)`), `zenith_rad` (наблюдаемое,
с рефракцией), `altitude_rad = π/2 − zenith`, `true_zenith_rad`,
`hour_angle_rad` (CIO-соглашение, как `hob` в `eraAtioq`),
`declination_rad`, `ra_observed_rad` (CIO-based, как `rob`) и
`equation_of_origins_rad: Option<f64>`.

Точность и домен рефракции:

- при `pressure_hpa == 0` `refa = refb = 0`, `zenith == true_zenith`;
- `Refraction::None` даёт геометрическое зенитное расстояние;
- `Refraction::Standard(weather)` при ненулевом давлении допускает только
  истинную высоту выше ~3° (точнее `true_zenith < π/2 − 3°`); при больших
  зенитных расстояниях возвращается `ObserverError::OutOfRange`
  (проектное условие `RefractionDomain` отображается в этот общий
  вариант ошибки);
- заявленная ERFA точность модели (<0,05″ оптика / <1″ радио при
  z < 70°, <30″ при z = 85°, у горизонта — до ~20′/30′) относится к
  рефракционной модели, а не к каталогу/эфемериде; у горизонта и для
  восходов/заходов используйте `Refraction::None` и параметр `h0`;
- `observe` требует согласованного `ObserverState` (тот же сайт, время,
  EOP и модель, что и для `ApparentPlace`); `ApparentPlace` уже содержит
  аберрацию.

Пример горизонтальных координат:

```rust
use octant::observer::{Refraction, Weather, observe};
use octant::apparent::{ObserverState, apparent_star};
use octant::apparent::Star;
use octant::frames::PnModel;

fn horizontal_example(observer: &ObserverState)
    -> Result<(), Box<dyn std::error::Error>>
{
    let star = Star::from_julian_year_tdb(
        1.234, 0.4, 0.0, 0.0, 0.0, 0.0, 2000.0,
    )?;
    let apparent = apparent_star(&star, observer, PnModel::Iau2006_2000B)?;
    let weather = Weather::standard_optical();
    let observed = observe(&apparent, observer, Refraction::Standard(weather))?;
    assert!((0.0..core::f64::consts::TAU).contains(&observed.azimuth_rad));
    assert!((observed.altitude_rad + observed.zenith_rad
        - core::f64::consts::FRAC_PI_2).abs() < 1e-12);
    let geometric = observe(&apparent, observer, Refraction::None)?;
    assert_eq!(geometric.zenith_rad, geometric.true_zenith_rad);
    Ok(())
}
```

### 6.1. Восходы, заходы и кульминации

Поиск — численный, а не формула `cos H0`: `find_rise_set(start, end,
altitude, opts)` и `find_meridional_transits(start, end, hour_angle,
opts)` работают с замыканием, вычисляющим высоту/часовой угол на каждый
момент `Epoch<Tt>`, поэтому для Солнца/Луны/планет/звёзд можно строить
актуальное видимое место на каждом шаге.

- `RiseSetOptions { altitude_rad, step_seconds = 600.0, max_iter = 64,
  tol_seconds = 1e-3, max_samples = 20_000 }`; порог `h0`
  (`altitude_rad`) задаёт вызывающий (например, −0.8333° для верхнего
  края Солнца); рефракция — его политика.
- Алгоритм: равномерная сетка, bracketing смены знака, уточнение корня
  методом Брента; ошибки источника пробрасываются; более одного
  восхода/захода одного вида — `RiseSetError::MultipleCrossings`;
  полярные случаи — `RiseSetKind::{AlwaysAbove, AlwaysBelow, NoCrossing}`
  (касание/узкий пик без пересечения между узлами — `NoCrossing`);
  `RiseSet { kind, rise: Option<Epoch<Tt>>, set: Option<Epoch<Tt>> }`.
- `find_meridional_transits` ищет корни `sin H = 0` с проверкой ветви
  `cos H > 0` (верхняя кульминация) / `cos H < 0` (нижняя);
  возвращает `TransitSet { upper, lower }`.
- Времена возвращаются в `Epoch<Tt>` (монотонная шкала); для UTC
  выполните `tt.to_tai().to_utc(&leap, &eop)`.

Пример (звезда, синтетические EOP/состояния; окно — одни сутки):

```rust
use octant::apparent::{BarycentricState, EarthSunState, ObserverState, Site, Star, StarExt};
use octant::frames::PnModel;
use octant::observer::{
    Refraction, RiseSetKind, RiseSetOptions, RiseSetError, find_meridional_transits,
    find_rise_set, observe,
};
use octant::time::{EopSample, EopTable, Epoch, LeapTable, Tt};

fn rise_set_example() -> Result<(), Box<dyn std::error::Error>> {
    let leap = LeapTable::iers();
    let samples = [
        EopSample { mjd_utc: 51_544, ut1_minus_utc: 0.0, xp: 0.0, yp: 0.0, dx: 0.0, dy: 0.0 },
        EopSample { mjd_utc: 51_545, ut1_minus_utc: 0.0, xp: 0.0, yp: 0.0, dx: 0.0, dy: 0.0 },
        EopSample { mjd_utc: 51_546, ut1_minus_utc: 0.0, xp: 0.0, yp: 0.0, dx: 0.0, dy: 0.0 },
    ];
    let eop = EopTable::new(&samples, "synthetic-rise")?;
    let site = Site::new(0.0, 0.6, 0.0)?;
    let model = PnModel::Iau2006_2000B;
    let star = Star::new(1.234, 0.4, 0.0, 0.0, 0.0, 0.0, Epoch::<octant::time::Tdb>::J2000)?;

    let earth = BarycentricState::from_au_per_day([1.0, 0.0, 0.0], [0.0; 3])?;
    let sun = BarycentricState::from_au_per_day([0.0; 3], [0.0; 3])?;
    let earth_sun = EarthSunState::new(earth, sun)?;

    let start = Epoch::<Tt>::from_jd_parts(2_451_545.0, 0.0)?;
    let end = Epoch::<Tt>::from_jd_parts(2_451_546.0, 0.0)?;

    let mut altitude = |t: Epoch<Tt>| -> Result<f64, RiseSetError> {
        let observer = ObserverState::from_tai(
            site,
            t.to_tai(),
            &leap,
            &eop,
            model,
            |_tdb| Ok(earth_sun),
        )
        .map_err(|_| RiseSetError::Source)?;
        let apparent = star.apparent(&observer, model).map_err(|_| RiseSetError::Source)?;
        let observed = observe(&apparent, &observer, Refraction::None)
            .map_err(|_| RiseSetError::Source)?;
        Ok(observed.altitude_rad)
    };
    let opts = RiseSetOptions {
        altitude_rad: 0.0,
        step_seconds: 600.0,
        tol_seconds: 1e-2,
        ..RiseSetOptions::default()
    };
    let events = find_rise_set(start, end, &mut altitude, opts)?;
    assert_eq!(events.kind, RiseSetKind::RisesSets);
    assert!(events.rise.is_some() && events.set.is_some());

    let mut hour_angle = |t: Epoch<Tt>| -> Result<f64, RiseSetError> {
        let observer = ObserverState::from_tai(
            site,
            t.to_tai(),
            &leap,
            &eop,
            model,
            |_tdb| Ok(earth_sun),
        )
        .map_err(|_| RiseSetError::Source)?;
        let apparent = star.apparent(&observer, model).map_err(|_| RiseSetError::Source)?;
        let observed = observe(&apparent, &observer, Refraction::None)
            .map_err(|_| RiseSetError::Source)?;
        Ok(observed.hour_angle_rad)
    };
    let transits = find_meridional_transits(start, end, &mut hour_angle, opts)?;
    assert!(transits.upper.is_some());
    Ok(())
}
```

## 7. Ограничения и точность

- **Модель прецессии-нутации:** IAU 2006 P03 + IAU 2000B по умолчанию;
  IAU 2006/2000A (`PnModel::Iau2006_2000A`) работает только при
  включённой фиче `iau2000a` (`frames-iau2000a` у фасада), иначе —
  `FrameError::ModelUnavailable`. Расхождение 2000B против 2000A может
  достигать mas и более; golden 2000A (`t_nut00a`, `t_nut06a`,
  `t_pnm06a`, `t_c2i06a`, `t_xys06a`, `t_gst06a`, `eraAtco13`) не
  смешивается с 2000B.
- **Аберрация:** `ApparentPlace` включает годовую и суточную аберрацию
  (полная барицентрическая скорость наблюдателя); не применяйте её
  повторно в горизонтных вычислениях.
- **Планетные дефлекторы и точные 3D-звёзды:** не реализованы;
  `exact_space_motion = true` → `ApparentError::UnsupportedOption`;
  `apparent_star` — ERFA-совместимая `pmpx`-цепочка.
- **Топоцентрическая `TDB−TT`:** не реализована, используется
  геоцентрическая модель `octant-time` (доли миллисекунды времени;
  суб-µas/единицы µas для направлений в типовых задачах).
- **Рефракция:** модель `eraRefco` + `A tan Z + B tan³ Z`; домен
  `true_zenith < π/2 − 3°` при ненулевом давлении; вне домена —
  `ObserverError::OutOfRange`; для наблюдений у горизонта/восходов —
  `Refraction::None` и явный `h0`.
- **EOP/leap:** таблицы EOP 0h UTC; C04 12h не поддержан
  (`UnsupportedSampling`); `finals2000A` прогнозы по умолчанию
  отклоняются; вне покрытия — `MissingEop` без экстраполяции;
  встроенные leap seconds покрывают 1960–2017; новые/будущие скачки
  задаёт пользовательская таблица.
- **Данные и сеть:** EOP/leap не входят в репозиторий/архив/крейты;
  библиотека не ходит в сеть и не читает переменные окружения с URL.
  `EopFile`/`LeapFile` читают только регулярные файлы с лимитом размера,
  но проверка метаданных и `open` не атомарны (TOCTOU/симлинк-гонка —
  остаточный риск; используйте доверенные локальные файлы).
- **Звёздный каталог:** парсер/контейнер `OCTAUX1` (`aux_kind = 4`,
  `aux_schema = 1`, `OCTSTR1`), `octant-stars` (`StarCatalog`/`File`),
  конвертер `cargo xtask stars` и fetch-only загрузчик
  `scripts/fetch-star-catalog.sh` (Hipparcos-2/Gaia) реализованы; данные не
  входят в репозиторий/`.crate`/архив, полный Gaia не поддерживается,
  фотометрия и угловой индекс — вне MVP. Подробности —
  [`stars.md`](stars.md) и [`design/star-catalog.md`](design/star-catalog.md).
- **Точность рефракции/наблюдаемого места:** golden-векторы ERFA
  `Refco`, `Atio13`, `Atco13` проверяют модель при согласованных
  эфемериде, погоде и EOP; фактическая точность видимого места
  ограничена выбранной эфемеридой, моделью `PnModel`, качеством EOP и
  рефракционной моделью.

## 8. Лицензии и атрибуция

- `octant-stars` — собственный код `MIT OR Apache-2.0`, без ERFA-кода и
  без `LICENSE-ERFA` в крейте.
- `octant-apparent` и `octant-observer` содержат портированные формулы
  ERFA v2.0.1 (`ab.c`, `ld.c`, `ldsun.c`, `pmpx.c`, `pmsafe.c`,
  `starpm.c`, `starpv.c`, `pvstar.c`, `refco.c`, `atioq`/`atco13`
  цепочки) и несут `LICENSE-ERFA` (BSD-3-Clause, Copyright (C) 2013-2023
  NumFOCUS Foundation) в корне крейтов для `.crate`. Лицензия Octant
  `MIT OR Apache-2.0` не перелицензирует ERFA-производные части.
- `data/erfa/` (включая `nut00a.c` и сгенерированные
  `crates/octant-frames/src/tables_2000a.rs`/`tables.rs`) не входит в
  `.crate` как исходные C-файлы; атрибуция ERFA сохранена в заголовках
  сгенерированных таблиц и портов. Подробности —
  [`../data/erfa/PROVENANCE.md`](../data/erfa/PROVENANCE.md).
- IERS EOP (`finals2000A`, EOP 20 C04) и IERS/NIST leap seconds — данные
  IERS/USNO/Paris Observatory и IERS/NIST; Octant их не поставляет,
  не перелицензирует и загружает только скриптом
  `scripts/fetch-iers-eop.sh` вне репозитория. При использовании/распространении
  производных сохраняйте атрибуцию и условия upstream; см.
  [`licenses.md`](licenses.md) и [`../NOTICE`](../NOTICE).

## 9. См. также

- [`astronomy.md`](astronomy.md) — время, шкалы, календарь, EOP-таблица,
  системы отсчёта, IAU 2006/2000A, ERFA-таблицы.
- [`stars.md`](stars.md) — звёздный каталог `OCTSTR1`/`OCTAUX1`,
  `octant-stars`, `xtask stars`, Hipparcos-2/Gaia и fetch-only лицензии.
- [`events.md`](events.md) — `octant-events`: фазы Луны, соединения,
  минимальные расстояния, элонгации, освещённость.
- [`small-bodies.md`](small-bodies.md) — каталог малых тел `OCTCAT1` и
  SPK-конвейер (не путать с `octant-stars`).
- [`licenses.md`](licenses.md) — лицензии кода, ERFA и данных.
- [`architecture.md`](architecture.md) — карта крейтов, фичи, unsafe,
  тесты и CI.
- [`developers.md`](developers.md) — команды сборки, feature-матрица,
  `fetch-iers-eop.sh`.
- [`design/apparent-observer.md`](design/apparent-observer.md) — полная
  проектная спецификация.
