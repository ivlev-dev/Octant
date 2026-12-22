# Наблюдатель, видимые места и звёзды: архитектура MVP `octant-apparent` и `octant-observer`

Статус: проектная спецификация следующей итерации ветки `feat-astronomy`
(после уже реализованных `octant-time`/`octant-frames` и параллельно
добавляемой модели IAU 2006/2000A). Документ самодостаточен: реализатору
достаточно этого файла, существующего API `octant-time`/`octant-frames` и
эталонных векторов ERFA v2.0.1. Код в рамках подготовки документа не
меняется; сам документ — единственный создаваемый файл.

Обозначения:

- **MVP** — объём первой реализации следующей итерации.
- **fetch-only** — данные скачиваются локально пользователем/скриптом,
  не коммитятся, не попадают в `.crate`, `data/` и релизный архив.
- **ERFA v2.0.1** — тег `v2.0.1`, коммит
  `9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`; эталонные значения берутся из
  `src/t_erfa_c.c` (SHA-256
  `8a92d0099c48df31ca566bea881c19497dc295dba58dba7136cc2f8443c31f15`).
- Все углы — радианы, если явно не указано иное; эпохи `Epoch<S>` —
  двухчастные (`day: i64` + `sec: f64`), как в `octant-time`.

---

## 0. Итоговые решения

| Вопрос | Решение | Обоснование |
|---|---|---|
| Разделение крейтов | `octant-stars` (только тип `Star` в MVP), `octant-apparent` (астрометрия и видимые места), `octant-observer` (EOP/leap-парсеры, погода/рефракция, горизонтальные координаты, восходы/заходы) | `Star` не смешивается с `octant-catalog` (малые тела); астрометрия не зависит от парсинга файлов; наблюдатель зависит от астрометрии, обратной зависимости нет |
| Граф зависимостей | `octant-stars → octant-time`; `octant-apparent → octant-stars + octant-time + octant-frames (+ octant-core)`; `octant-observer → octant-apparent + octant-time + octant-frames`; `octant` — опциональные фичи | Никаких зависимостей на `octant-spk`/`octant-jpl`/`octant-planetary`/`octant-elp2000`; состояния тел передаются через структуры/замыкания |
| Состояния тел | `BarycentricState` (SSB→тело, BCRS/ICRS, AU и AU/сутки TDB), `GeometricState` (наблюдатель→тело, те же оси и единицы), `ObserverState` (полное состояние наблюдателя) | Единый контракт без знания эфемеридного крейта; вызывающий сам конвертирует км/км-с, а.е./сутки, гео/гелиоцентрические координаты |
| EOP | `parse_finals2000a`, `parse_c04`, `parse_leap_seconds` в `octant-observer::eop`; ядро разбора в `&mut [EopSample]`/`&mut [LeapEntry]` (zero-alloc), `std`-обёртки `EopFile`/`LeapFile` с `Vec` | Парсер не тянет `std`/`alloc` в no_std-ядро; файлы и сеть — только вне библиотеки |
| Поля EOP | `EarthOrientation { xp, yp, dx, dy }` и `EopSample { mjd_utc, ut1_minus_utc, xp, yp, dx, dy }` уже есть в `octant-time`; все углы в радианах | Новых полей `EarthOrientation` не требуется; нужен только парсер единиц (`arcsec→rad`, `mas→rad`) и политика отсутствующих `dX/dY` |
| Интерполяция EOP | Только существующая `EopTable`: линейно по `UT1−TAI` в TAI; `xp,yp,dx,dy` линейно между сэмплами; вне покрытия — `MissingEop` | Не интерполировать `UT1−UTC` через leap second; сохранять непрерывность UT1 |
| Наблюдатель | `Site` (WGS84) + `Weather` + `ObserverState`; обязательны `LeapTable`, `EopTable`, состояния Земли и Солнца в BCRS; без EOP — типизированная ошибка | `observer_gcrs` и `itrs_to_gcrs` уже требуют UT1/ориентацию; молчаливое `UT1=UTC` запрещено |
| Режимы мест | Отдельные структуры/стадии `Geometric`, `Astrometric`, `Apparent`, `Observed`; `Apparent` — топоцентрическое CIRS-направление с аберрацией (включая суточную), световым отклонением Солнцем и Q; `Observed` добавляет ERA/полярное движение/горизонт/рефракцию, но **не** аберрацию повторно | Разделение ответственности и совпадение с цепочкой ERFA `Atciq` + `Atioq` при `Apco`; невозможно случайно применить аберрацию дважды |
| Аберрация | Порт ERFA `eraAb`; `eraAbp` в ERFA v2.0.1 **нет**; скорость наблюдателя — полная барицентрическая (годовая + суточная) в единицах `c`; `bm1 = sqrt(1−|v|²)` | `eraAb` включает релятивистскую аберрацию и солнечный потенциал (до ~0,4 µas); `abp` не выдумываем |
| Отклонение света | Порт `eraLd`/`eraLdsun` для Солнца; планеты и вторые порядки — вне MVP; отклонение другими телами — будущее | Солнечное отклонение даёт до ~1,75″ у лимба; планетные дефлекторы суб-µas для типовых задач |
| Световое время | Для тел — итерация `t_emit = t_obs − τ` с фиксированным максимумом итераций (по умолчанию 16, допуск `1e-13` суток); для звёзд — `pmsafe`/`starpm`/`pmpx` (ERFA-совместимая цепочка) + явная 3D-опция для больших PM/далёких эпох | Сходимость гарантируется проверкой; последний итерат не возвращается молча как успех |
| Рефракция | Порт `eraRefco` + модель `dZ = A tan Z + B tan³ Z` (SOFA `Atco13`/`Atioq`); строгая валидация погоды; у горизонта — типизированная ошибка/оговорка, не «точность 0,05″» | Требования `eraRefco`/`eraAtco13`: <0,05″ (оптика) при z<70°, у горизонта ошибка растёт до десятков угловых минут |
| Восход/заход/кульминация | Не формулы, а поиск корня по высоте/часовому углу: сетка + bracketing + Brent, `no_alloc`, максимум итераций/шагов, `h0` — параметр; полярные случаи — `AlwaysAbove`/`AlwaysBelow` | Для Луны/Солнца склонение и прямое восхождение заметно меняются за сутки; формула `cos H0 = ...` даёт минуты ошибки |
| Каталог звёзд | В MVP — только тип `Star` и один звёздный объект; формат/парсер `octant-stars` (`OCTAUX1`, `aux_kind = 4`, `service_id = 5`) — отдельная фаза; Hipparcos-2/Gaia — fetch-only | Не путать с `octant-catalog` (малые тела `OCTCAT1`); Gaia имеет NC-ограничения, Hipparcos — неясный статус |
| Фичи фасада `octant` | Новые `apparent` (включает `frames`) и `observer` (включает `apparent`), все **не** в `default`; `frames-iau2000a` пробрасывает `iau2000a` в новые крейты; `std`/`mmap` в ядро не пробрасываются | Не менять поведение существующих пользователей; no_std-сборки остаются возможными |
| Рекомендуемый MVP | `octant-stars` (тип), `octant-apparent` (звёзды + тела + ObserverState), `octant-observer` (EOP/leap-парсеры, горизонтальные, рефракция, rise/set). Каталог `OCTAUX1` и 3D-exact звёздная ветка — отложены | Это даёт законченный вертикальный срез: файл EOP → наблюдатель → видимое место → az/alt → восход/заход, без эфемеридных зависимостей и без каталога |

---

## 1. Границы, крейты и зависимости

### 1.1. Структура крейтов

```text
octant-core
  └── octant-time  (Epoch, шкалы, LeapTable, EopTable, __math)
        ├── octant-stars       (Star, CatalogEpoch; только тип, без загрузчика)
        │     └── octant-apparent   (ObserverState, Star, видимые места)
        │           └── octant-observer (EOP/leap-парсеры, погода,
        │                                горизонтальные, рефракция, rise/set)
        └── octant-frames  (PnModel, Q, W, ERA, WGS84, observer_gcrs)
              ├── octant-apparent
              └── octant-observer
```

- `octant-stars` — новый тонкий крейт `#![no_std]`, `#![forbid(unsafe_code)]`,
  без `alloc`/`std`/`libm`. В MVP содержит только `Star`, `StarError`,
  `CatalogEpoch`/вспомогательные функции валидации. Парсер/контейнер
  каталога в него добавляется позже (см. §6), поэтому тип не придётся
  переносить между крейтами.
- `octant-apparent` — `#![no_std]`, `#![forbid(unsafe_code)]`, без `alloc`,
  `std` и `libm`; безусловно компилируется под `thumbv7em-none-eabihf`.
  Содержит модель наблюдателя (`Site`, `ObserverState`), состояния тел,
  звёздную астрометрию, световое время, аберрацию/дефлекцию и стадии
  `Geometric`/`Astrometric`/`Apparent`.
- `octant-observer` — `#![no_std]`, `#![forbid(unsafe_code)]`; безусловное
  ядро без `alloc`/`std`/`libm`; опциональная фича `std` добавляет
  `EopFile`/`LeapFile` с владеющими `Vec` и чтение файлов с лимитом размера.
  Содержит парсеры EOP/leap, `Weather`, `Refraction`, `ObservedPlace`,
  горизонтальные координаты, `find_rise_set`, `find_meridional_transits`.
  `mmap` не нужен: текстовые EOP/leap-файлы имеют ограниченный размер и
  читаются/парсятся по байтам; `mmap` остаётся в `octant-data` для
  бинарных контейнеров.
- Объединение `octant-apparent` и `octant-observer` в один крейт не
  рекомендуется: парсеры EOP/leap — недоверенный ввод и отдельный аудит
  парсеров/лимитов; астрометрия должна оставаться минимальной и без
  файловых API. Отдельный `octant-stars` оправдан, чтобы `Star` не смешивать
  с `octant-catalog` и не ломать путь типа при появлении загрузчика.

### 1.2. Cargo-конфигурации

`crates/octant-stars/Cargo.toml`:

```toml
[package]
name = "octant-stars"
version = "0.1.0"
edition = "2024"
rust-version = "1.85"
license = "MIT OR Apache-2.0"

[dependencies]
octant-time = { path = "../octant-time", version = "0.1.0", default-features = false }

[features]
default = []
```

`crates/octant-apparent/Cargo.toml`:

```toml
[package]
name = "octant-apparent"
version = "0.1.0"
edition = "2024"
rust-version = "1.85"
license = "MIT OR Apache-2.0"

[dependencies]
octant-core = { path = "../octant-core", version = "0.1.0", default-features = false }
octant-time = { path = "../octant-time", version = "0.1.0", default-features = false }
octant-frames = { path = "../octant-frames", version = "0.1.0", default-features = false }
octant-stars = { path = "../octant-stars", version = "0.1.0", default-features = false }

[features]
default = []
# Пробрасывает таблицы IAU 2006/2000A в octant-frames (для golden atco13).
iau2000a = ["octant-frames/iau2000a"]
```

`crates/octant-observer/Cargo.toml`:

```toml
[package]
name = "octant-observer"
version = "0.1.0"
edition = "2024"
rust-version = "1.85"
license = "MIT OR Apache-2.0"

[dependencies]
octant-core = { path = "../octant-core", version = "0.1.0", default-features = false }
octant-time = { path = "../octant-time", version = "0.1.0", default-features = false }
octant-frames = { path = "../octant-frames", version = "0.1.0", default-features = false }
octant-apparent = { path = "../octant-apparent", version = "0.1.0", default-features = false }

[features]
default = []
# Владеющие EopFile/LeapFile, чтение файлов с лимитом размера (std::fs).
std = []
iau2000a = ["octant-apparent/iau2000a"]
```

Для `octant-stars` и `octant-apparent` — безусловно `#![no_std]`; для
`octant-observer` — `#![cfg_attr(not(feature = "std"), no_std)]`
(no_std-ядро не использует `alloc`; `std`-фича включает только
`EopFile`/`LeapFile` и чтение файлов). Все три крейта:

```rust
#![forbid(unsafe_code)]
#![deny(missing_docs)]
```

`alloc` в безусловном ядре не используется: парсеры пишут в буфер
вызывающего, таблицы и результаты — фиксированные `Copy`-структуры, ошибки
реализуют `Display` и `core::error::Error`. В `octant-observer` с фичей
`std` допустимы `Vec`/`String` только для удобных `EopFile`/`LeapFile` и
чтения файлов; ядро вычислений и разбора от `std` не зависит.

### 1.3. Фичи фасада `octant`

В `crates/octant/Cargo.toml` (существующие default-фичи не меняются):

```toml
[dependencies]
octant-stars = { workspace = true, optional = true } # если нужен прямой реэкспорт
octant-apparent = { path = "../octant-apparent", version = "0.1.0", default-features = false, optional = true }
octant-observer = { path = "../octant-observer", version = "0.1.0", default-features = false, optional = true }

[features]
apparent = ["frames", "dep:octant-apparent", "dep:octant-stars"]
observer = ["apparent", "dep:octant-observer"]

# Существующая фича этапа 2 дополняется пробросом в новые крейты:
frames-iau2000a = [
    "frames",
    "octant-frames/iau2000a",
    "octant-apparent?/iau2000a",
    "octant-observer?/iau2000a",
]

# std фасада может включать std-загрузчики наблюдателя, но не наоборот:
std = [
    # ... существующие элементы ...
    "octant-observer?/std",
]
```

```rust
#[cfg(feature = "apparent")]
pub use octant_apparent as apparent;

#[cfg(feature = "observer")]
pub use octant_observer as observer;
```

- `apparent` не включает `std`/`libm`/`mmap`; `observer` не включает `std`,
  пока пользователь явно не включил `std` фасада или
  `octant-observer/std`.
- `octant::apparent::Star` (реэкспорт из `octant-stars`) — единственный
  звёздный тип MVP; отдельной фичи `stars` в `default` нет.
- `force-scalar`/`simd` в новые крейты не пробрасываются: в них нет SIMD,
  математика детерминированная и использует `octant_time::__math`
  (doc-hidden).
- `octant-time`/`octant-frames` не меняют публичный API; для `octant-observer`
  достаточно уже публичных `observer_gcrs`, `gcrs_to_cirs`, `gcrs_to_itrs`,
  `pom00`, `sp00`, `era00`, `gast06`, `eors`, `pnm`.

### 1.4. Состояния тел без зависимостей на эфемериды

Все величины — в **ICRS/BCRS-осях** (для GCRS-векторов оси совпадают с
ICRS, различие только в начале координат) и в шкале **TDB** для времени.
Единицы: астрономические единицы и сутки (`AU`, `AU/day`). Константы
`AU_KM = 149_597_870.7` и `SECONDS_PER_DAY = 86_400` уже доступны; скорость
света `C_AU_PER_DAY = 173.14463267424034` (та же, что `DAU/DC/DAYSEC` в
ERFA; проверить значение по `octant-core`/ERFA при реализации).

```rust
/// Состояние тела относительно барицентра Солнечной системы (SSB→тело),
/// оси BCRS/ICRS, эпоха TDB передаётся отдельным аргументом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarycentricState {
    /// Позиция, AU.
    pub position_au: [f64; 3],
    /// Скорость, AU/сутки TDB.
    pub velocity_au_per_day: [f64; 3],
}

/// Геометрическое состояние тела относительно наблюдателя
/// (наблюдатель→тело), те же оси и единицы; без светового времени,
/// аберрации и отклонения света.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeometricState {
    pub position_au: [f64; 3],
    pub velocity_au_per_day: [f64; 3],
}

/// Состояния Земли и Солнца в BCRS на одну эпоху TDB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EarthSunState {
    pub earth: BarycentricState,
    pub sun: BarycentricState,
}
```

Правила:

- Конструкторы/методы `BarycentricState::new`, `GeometricState::new`,
  `from_km`/`from_km_per_s` (деление на `AU_KM` и умножение на `86400` для
  скорости), `from_au_per_day` проверяют конечность каждого компонента;
  `ObserverError::InvalidState`/`ApparentError::InvalidState` при
  `NaN`/`Inf` или переполнении. Проверка `|v| < c` делается там, где
  появляется `bm1`, а не в конструкторе (геометрическая скорость может быть
  задана в других единицах).
- `GeometricState` **не** содержит неявной эпохи: эпоха — аргумент функции
  или замыкания. Это исключает рассинхронизацию «состояние от одной даты,
  время от другой».
- Адаптеры вызывающего:
  - `octant-spk`/`octant-jpl`: берутся `state_km`/`state_au` (или `_et`)
    для `target` и `center = SSB (0)`, при необходимости с `center = Earth`
    и последующим вычитанием/сложением; TDB уже соответствует контракту.
    `state_au`/`state_au_et` уже дают AU и AU/сутки; для км/км-с
    использовать `from_km`.
  - `octant-planetary`: `state_icrf` (гелиоцентрический ICRF, AU/сутки) +
    барицентрическое состояние Солнца/Земли → `BarycentricState`; без
    знания внутренней геометрии крейта.
  - `octant-elp2000`: геоцентрическое состояние Луны в эклиптике J2000;
    перевести в ICRS через `octant-frames::ecliptic_j2000_to_icrs` (или
    прямой поворот), прибавить барицентрическое состояние Земли (если
    нужен `BarycentricState`) либо вычесть геоцентрический вектор
    наблюдателя (если нужен `GeometricState`).
- `octant-stars` не зависит от эфемеридных крейтов; `octant-apparent` не
  импортирует `octant-spk`/`octant-jpl`/`octant-planetary`/`octant-elp2000`
  даже в dev-dependencies (тесты используют синтетические состояния и
  константы ERFA). Проверка интеграции с эфемеридами — в `octant-tests` или
  отдельном интеграционном крейте.

---

## 2. EOP и leap-second данные

### 2.1. Что уже есть в `octant-time`

Проверено по `crates/octant-time/src/eop.rs` и `leap.rs`:

```rust
pub struct EarthOrientation {
    pub xp: f64, // рад
    pub yp: f64, // рад
    pub dx: f64, // рад, поправка CIP dX (0, если нет)
    pub dy: f64, // рад, поправка CIP dY (0, если нет)
}

pub struct EopSample {
    pub mjd_utc: i64,       // гражданские сутки UTC (0h)
    pub ut1_minus_utc: f64, // секунды
    pub xp: f64,            // рад
    pub yp: f64,            // рад
    pub dx: f64,            // рад
    pub dy: f64,            // рад
}
```

- **Новых полей в `EarthOrientation`/`EopSample` для dX/dY не требуется**:
  они уже есть и выражены в радианах. `gcrs_to_cirs`/`gcrs_to_itrs` уже
  прибавляют `dx`/`dy` к координатам CIP (`NPB[2][0]`, `NPB[2][1]`) и
  передают в `c2ixys`/`Q`.
- `EopTable::new(samples, id)` проверяет: непустые `samples`/`id`; даты в
  диапазоне эпох; строгое возрастание `mjd_utc`; конечность; пределы
  `|UT1−UTC| <= 2 с`, `|xp|,|yp| <= 1″`, `|dx|,|dy| <= 100 mas`.
- `EopTable::at(tai, leap)`:
  - переводит каждый 0h UTC-сэмпл в TAI через `LeapTable`
    (`tai_sample = mjd_utc + (TAI−UTC)/86400`);
  - хранит/интерполирует `ut1_minus_tai = ut1_minus_utc − (TAI−UTC)` и
    `xp, yp, dx, dy` линейно между соседними сэмплами;
  - вне `[tai_first, tai_last]` возвращает `TimeError::MissingEop`, без
    экстраполяции;
  - `Eop` содержит `ut1_minus_tai` и `EarthOrientation`; `ut1_at(tai)`
    даёт `Epoch<Ut1>`.
- `LeapTable::iers()` — 42 записи ERFA `dat.c` (14 drift 1960–1971 + 28
  скачков 1972–2017), `LeapTable::new(entries, id)` проверяет монотонность,
  конечность, пределы и шаг `+1 с` между постоянными смещениями.

Что нужно **добавить** для EOP/leap-данных:

1. Парсеры внешних форматов (в `octant-observer::eop`, не в `octant-time`).
2. Явную политику флагов `I`/`P` и Bulletin B/A в `finals2000A`; в
   `EopSample` флагов нет, поэтому они сохраняются в метаданных
   `ParsedEop`/`EopFile`, а в `EopTable` попадают только допустимые строки.
3. Политику отсутствующих `dX/dY`: если весь принятый ряд не содержит
   CIP-поправок — `dx = dy = 0` и флаг `has_cip_offsets = false`; если
   поправки есть только в части строк — ошибка `PartialCipOffsets` (нельзя
   молча смешивать реальные dX/dY с нулями).
4. Валидацию покрытия/шага дат (по умолчанию — ежедневные строки, разрыв не
   более 1 суток; настраиваемый `max_gap_mjd`) и календарную сверку
   `year/month/day` с MJD.
5. Парсер leap-файлов (`leap-seconds.list`, `tai-utc.dat`) с переводом в
   `LeapEntry`; при отсутствии 1960–1971 drift-записей допустима таблица с
   1972 года (до первой записи UTC не определён).

### 2.2. API парсеров

Ядро — без `alloc`: разбор в заранее выделенный вызывающим срез. Ошибки —
`EopError` (`#[non_exhaustive]`), без строк/паник.

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PredictionPolicy {
    /// По умолчанию: строки прогноза (P) и неполные финальные строки
    /// отклоняются.
    Reject,
    /// Разрешить P-строки; они помечаются в метаданных и не смешиваются
    /// с финальными без явного решения вызывающего.
    Allow,
}

#[derive(Clone, Copy, Debug)]
pub struct EopParseOptions {
    pub predictions: PredictionPolicy,
    pub max_bytes: usize,       // по умолчанию 64 MiB
    pub max_rows: usize,        // по умолчанию 1_000_000
    pub max_gap_mjd: i64,       // по умолчанию 1 (ежедневные данные)
    pub max_header_lines: usize,// по умолчанию 64
}

impl Default for EopParseOptions {
    fn default() -> Self { /* ... */ }
}

#[derive(Clone, Copy, Debug)]
pub struct EopMeta {
    pub has_cip_offsets: bool,
    pub predicted_rows: usize,
    pub row_count: usize,
    pub start_mjd: i64,
    pub end_mjd: i64,
}

pub struct ParsedEop<'a> {
    samples: &'a [EopSample],
    meta: EopMeta,
    id: &'a str,
}

impl<'a> ParsedEop<'a> {
    pub fn samples(&self) -> &'a [EopSample];
    pub fn meta(&self) -> EopMeta;
    pub fn id(&self) -> &'a str;
    pub fn table(&self) -> Result<EopTable<'a>, TimeError>; // EopTable::new
}

pub fn parse_finals2000a_into<'a>(
    input: &[u8],
    out: &'a mut [EopSample],
    opts: EopParseOptions,
    id: &'a str, // например "finals2000A-2026-12-20"
) -> Result<ParsedEop<'a>, EopError>;

pub fn parse_c04_into<'a>(
    input: &[u8],
    out: &'a mut [EopSample],
    opts: EopParseOptions,
    id: &'a str,
) -> Result<ParsedEop<'a>, EopError>;

pub fn parse_leap_seconds_into<'a>(
    input: &[u8],
    out: &'a mut [LeapEntry],
    opts: EopParseOptions,
    id: &'a str,
) -> Result<ParsedLeap<'a>, EopError>;

pub fn parse_leap_dat_into<'a>(
    input: &[u8],
    out: &'a mut [LeapEntry],
    opts: EopParseOptions,
    id: &'a str,
) -> Result<ParsedLeap<'a>, EopError>;

#[derive(Clone, Copy, Debug)]
pub struct ParsedLeap<'a> {
    entries: &'a [LeapEntry],
    id: &'a str,
    first_mjd: i64,
    last_mjd: i64,
}

impl<'a> ParsedLeap<'a> {
    pub fn entries(&self) -> &'a [LeapEntry];
    pub fn table(&self) -> Result<LeapTable<'a>, TimeError>;
}
```

`std`-обёртки (фича `std`, владеют памятью):

```rust
#[cfg(feature = "std")]
pub struct EopFile { samples: Vec<EopSample>, id: String, meta: EopMeta }
#[cfg(feature = "std")]
impl EopFile {
    pub fn parse_finals2000a(bytes: &[u8], opts: EopParseOptions) -> Result<Self, EopError>;
    pub fn parse_c04(bytes: &[u8], opts: EopParseOptions) -> Result<Self, EopError>;
    pub fn from_path_finals2000a(path: &std::path::Path, opts: EopParseOptions)
        -> Result<Self, EopError>; // проверка regular file + лимит max_bytes
    pub fn table(&self) -> Result<EopTable<'_>, TimeError>;
    pub fn meta(&self) -> EopMeta;
    pub fn id(&self) -> &str;
}

#[cfg(feature = "std")]
pub struct LeapFile { entries: Vec<LeapEntry>, id: String }
#[cfg(feature = "std")]
impl LeapFile {
    pub fn parse_leap_seconds(bytes: &[u8], opts: EopParseOptions) -> Result<Self, EopError>;
    pub fn parse_tai_utc_dat(bytes: &[u8], opts: EopParseOptions) -> Result<Self, EopError>;
    pub fn table(&self) -> Result<LeapTable<'_>, TimeError>;
}
```

Требования к `id`/провенансу: `id` непустой, без управляющих символов и
ограниченной длины (≤ 128 байт); он попадает в `EopTable::id()`/
`LeapTable::id()`. Для `EopFile` при чтении файла лимит `max_bytes`
проверяется по метаданным **до** чтения и повторно по фактически
прочитанному объёму; чтение только regular-файла (без симлинков, по
возможности `O_NOFOLLOW` на Unix — это отдельная `std`-обёртка, не
библиотечный парсер).

### 2.3. Форматы и единицы

#### `finals2000A` (USNO/IERS, фиксированные колонки, 1-based)

Спецификация USNO `readme.finals2000A`:

| Колонки | Поле | Единицы | Примечание |
|---:|---|---|---|
| 1–2 | год (YY) | — | 1900+ для MJD ≤ 51543, 2000+ для MJD ≥ 51544 |
| 3–4, 5–6 | месяц, день | — | сверять с MJD |
| 8–15 | MJD UTC | сутки | F8.2, 0h UTC |
| 17 | флаг Bulletin A PM | `I`/`P` | `I` — окончательное, `P` — прогноз |
| 19–27, 38–46 | `xp`, `yp` (Bull. A) | угл. секунды | `* DAS2R` → рад |
| 58 | флаг Bulletin A UT1−UTC | `I`/`P` | |
| 59–68 | `UT1−UTC` (Bull. A) | секунды | |
| 80–86 | LOD (Bull. A) | мс | в `EopSample` не входит; можно игнорировать/сохранять в метаданных |
| 96 | флаг Bull. A dX/dY | `I`/`P` | |
| 98–106, 117–125 | `dX`, `dY` (Bull. A) | мс дуги (mas) | `* 0.001 * DAS2R` → рад |
| 135–144 | `xp` (Bull. B) | угл. секунды | предпочтительно при полном наборе |
| 145–154 | `yp` (Bull. B) | угл. секунды | |
| 155–165 | `UT1−UTC` (Bull. B) | секунды | |
| 166–175, 176–185 | `dX`, `dY` (Bull. B) | мс дуги (mas) | `* 0.001 * DAS2R` |

Правила разбора:

- Кодировка ASCII/UTF-8; отклонять `NUL`, управляющие символы, строки >
  `max_line_len` (например, 512 байт). Заголовки — только пустые строки,
  строки, начинающиеся с `#`, или до `max_header_lines` строк с известными
  метками (`MJD`, `YEAR`, `YR`); после начала данных нечисловая строка —
  ошибка.
- Поля фиксированных колонок читать через проверяемые срезы
  `line.get(a..b)`; не использовать `line[a..b]` без проверки длины.
  Допустимы короткие строки только если все обязательные поля присутствуют;
  поле может быть пустым → `None`.
- Числа — только десятичные ASCII без `NaN`/`Inf`/экспоненты; парсить
  детерминированно (можно через ограниченный целочисленный/десятичный
  разбор, а не локалезависимый `f64::from_str`; если используется
  `core::str::parse::<f64>()`, он не зависит от локали и проверяет формат,
  но обязательно проверять `is_finite()` и диапазоны).
- Приоритет значений: если **все пять** полей Bulletin B (`xp`, `yp`,
  `UT1−UTC`, `dX`, `dY`) присутствуют и конечны — берутся они; иначе
  используется Bulletin A, но только при допустимом флаге (`I`;
  `P` — только при `PredictionPolicy::Allow`). Частично заполненный B-блок
  считается ошибкой, а не смесью A/B. Если для строки нет полного набора
  (A или B) — ошибка `IncompleteRow`.
- Если весь ряд не содержит `dX/dY` (старые данные/пустые поля), после
  проверки единообразия выставить `dx = dy = 0`, `has_cip_offsets = false`;
  смешение строк с и без CIP — `PartialCipOffsets`.
- Даты: MJD строго возрастает; дубликат — `DuplicateEpoch`; разрыв
  `mjd[i] − mjd[i−1] > max_gap_mjd` — `GapTooLarge`; первая/последняя даты
  задают покрытие; `year/month/day` сверяются с MJD (если поля присутствуют).
- Проверка единиц и пределов до `EopTable::new`: `|xp|,|yp| <= 1″`,
  `|UT1−UTC| <= 2 с`, `|dX|,|dY| <= 100 mas`; не-конечные/вне пределов —
  `EopError::OutOfRange`.
- `predictions == Reject` и встречена P-строка (или P-флаг при отсутствии
  B) — `PredictionNotAllowed`; для `Allow` строка принимается с
  `predicted_rows += 1`, но потребитель обязан знать, что это прогноз.

#### `20 C04` (IERS EOP 20 C04, 0h/12h UTC)

Современный формат `EOP_20_C04` (Paris Observatory / IERS) — строки,
разделённые пробелами, заголовки `#`:

```text
YR MM DD HH MJD  x(")  y(")  UT1-UTC(s)  dX(")  dY(")  xrt(") yrt(") LOD(s)  ...
```

- Первые 13 полей: `year, month, day, hour, mjd, x, y, ut1_minus_utc, dx,
  dy, xrt, yrt, lod`; далее 8 ошибок (формально 21 поле). Парсер проверяет
  точное число полей (либо явно поддерживаемые 13/21; лишние/недостающие —
  ошибка), конечность и пределы; ошибки и `xrt/yrt/lod` в MVP не
  используются, но проверяются на конечность/формат.
- Единицы C04: `x, y, dX, dY` — **угловые секунды** (не mas!), `UT1−UTC` —
  секунды, `LOD` — секунды, `xrt/yrt` — угл. секунды/сутки. Перевод:
  `xp = x * DAS2R`, `yp = y * DAS2R`, `dx = dX * DAS2R`,
  `dy = dY * DAS2R`. Это ключевое отличие от `finals2000A` (там dX/dY в
  mas); тесты обязательны на оба формата.
- `EopSample.mjd_utc` — целые сутки 0h UTC. Поэтому `parse_c04` в MVP
  принимает только `HH == 0`; строки с `HH == 12` (или иным) отклоняются
  `UnsupportedSampling` до расширения `EopSample` дробным временем. Для
  0h C04 `mjd` может быть целым или `.00`; проверять `mjd == ymd_to_mjd(...)`.
- Даты строго возрастают, разрыв ≤ `max_gap_mjd`, прогнозных флагов в
  стандартном C04 0h файле нет; при наличии неизвестных колонок/флагов —
  ошибка, а не пропуск.

#### `leap-seconds.list` (NIST/IERS NTP-формат)

Строки:

```text
# comment
$ expiry...
2272060800 10  # 1 Jan 1972
...
3692217600 37  # 1 Jan 2017
```

- Игнорировать пустые строки, строки `#`, директивы `$`/`#@`/`#h`; числовые
  строки: `ntp_seconds tai_minus_utc` (оба десятичные целые; допустим
  комментарий `#...` после значений).
- `ntp_seconds` — секунды от 1900-01-01 00:00 UTC (NTP epoch, MJD 15020).
  Требовать `ntp_seconds >= 0`, `ntp_seconds % 86400 == 0` (leap-эпохи в
  0h UTC), `mjd = 15020 + ntp_seconds / 86400`; проверять диапазон MJD
  `octant-time`; `tai_minus_utc` целое/конечное, `|value| <= 100`.
- В `LeapEntry` писать `mjd = ref_mjd = mjd`, `offset_at_ref = tai_minus_utc`,
  `rate_per_day = 0.0`. `LeapTable::new` проверит строгую монотонность и
  шаг `+1`; перед этим парсер проверяет дубликаты/неубывание и сообщает
  `NotMonotonic`/`DuplicateEpoch`. Для таблицы с 1972 года UTC до 1972-01-01
  закономерно вернёт `LeapSecondUnknown`; объединять с встроенной
  `LeapTable::iers()` или использовать отдельную таблицу — решение
  вызывающего (в MVP парсер не смешивает источники автоматически).

#### `tai-utc.dat` (USNO/IERS)

Строки вида:

```text
1961 JAN  1 JD 2437300.5 TAI-UTC= 1.4228180 S + (MJD - 37300.) X 0.001296 S
1972 JAN  1 JD 2441317.5 TAI-UTC= 10.0 S + (MJD - 2441317.5) X 0.0 S
```

- Грамматика ограниченная: `YYYY MON D HH:MM:SS? JD ... TAI-UTC= <value> S
  + (MJD - <ref>) X <rate> S`; допустить отсутствие времени/эпохи JD и
  комментарии `#`. В `LeapEntry`: `mjd = ymd_to_mjd(Gregorian, Y, M, D)`,
  `ref_mjd = round(ref)` если `ref` — MJD (в `(... - 37300.)`), иначе
  перевести JD→MJD; `offset_at_ref = value`, `rate_per_day = rate`.
  Проверить дату в диапазоне, конечность, пределы `|offset| <= 100`,
  `|rate| <= 1`; для записей без drift (`rate = 0`) — `ref_mjd = mjd`.
  Если формат не распознан — `InvalidFormat` (не пытаться угадать).
- Историческую корректность `tai-utc.dat` библиотека не гарантирует;
  golden-тесты сверяют 1960/1961/1972/2017 с ERFA `dat.c`. Если объём
  `tai-utc.dat` в MVP не успевает — функция может быть отложена, при этом
  `parse_leap_seconds` и ручной `LeapTable::new` остаются обязательными.

### 2.4. Валидация, интерполяция и ошибки

- Парсеры проверяют лимиты **до** чтения/итерации: `input.len() <=
  max_bytes`; число строк `<= max_rows`; длина строки `<= 512`; счётчики
  `checked_add`; никаких `usize as i64` из данных без `try_from`;
  индексация — через `get`/`split_at_checked`; ошибки детерминированы по
  первому нарушению в порядке строк/колонок.
- `EopError` (в `#[non_exhaustive]`): `InvalidUtf8`, `LineTooLong`,
  `TooManyLines`, `CapacityTooSmall`, `InvalidFormat`, `NonFinite`,
  `OutOfRange`, `InvalidCalendar`, `NotMonotonic`, `DuplicateEpoch`,
  `GapTooLarge`, `IncompleteRow`, `PredictionNotAllowed`,
  `PartialCipOffsets`, `UnsupportedSampling`, `MissingId`, `EmptyTable`.
- `ParsedEop::table()` вызывает `EopTable::new`; ошибки `TimeError::
  InvalidTable` пробрасываются как `EopError::InvalidTable` или сохраняются
  типизированными (`EopError::Time(TimeError)` — выбрать одно и
  зафиксировать; предпочтительно `EopError::InvalidTable` с отдельным
  тестом на `TimeError`).
- **Интерполяция только в `EopTable`**: `parse_*` не создаёт собственный
  интерполятор и не интерполирует `UT1−UTC`. Это особенно важно на
  положительной leap second: `UT1−UTC` скачет на +1 с на границе
  `2016-12-31/2017-01-01`, а `UT1−TAI` и `UT1` непрерывны.
- Покрытие: если запрос `tai` вне `[tai_first, tai_last]` (с учётом
  `LeapTable` при преобразовании UTC-сэмплов) — `TimeError::MissingEop`;
  `octant-observer` оборачивает это в `ObserverError::MissingEop`/
  `ObserverError::Time(TimeError)`. Никакой экстраполяции и «ближайшего
  сэмпла» по умолчанию.
- `dX/dY` подставляются в `EarthOrientation` (рад) и далее в
  `gcrs_to_cirs`/`gcrs_to_itrs`. Если `has_cip_offsets == false`, это
  допустимо только как явно известное отсутствие поправок; потребитель
  может увидеть флаг через `EopMeta`.

### 2.5. Хранение, провенанс, лицензии, скрипт

- **Не хранить EOP/leap в репозитории, `data/`, `.crate` или релизном
  архиве.** Данные IERS меняются (еженедельные/ежедневные обновления,
  прогнозы, новые leap seconds). В тестах — только синтетические строки
  фиксированного формата; реальные файлы допускаются только как внешние
  `#[ignore]`/env-пути и не коммитятся.
- Будущий `OCTAUX1` в v6 (`aux_kind = 1` — EOP, `2` — leap; `service_id`
  секции `2` — EOP, `3` — leap) — зарезервированное место для локального
  бинарного кэша. В этой итерации формат v6 и `octant-data` не меняются;
  при реализации банка потребуется сохранить флаги качества/прогноза,
  `has_cip_offsets`, провенанс и SHA-256, а `EopSample` дополнить полями
  качества или хранить их в метаданных банка.
- Провенанс: для каждого файла фиксировать `source` (`IERS finals2000A`,
  `IERS EOP 20 C04`, `IERS/NIST leap-seconds.list`), URL, дату получения
  (UTC ISO 8601), размер, SHA-256, диапазон дат, версию/комментарий
  upstream. Для `EopTable::id()`/`LeapTable::id()` использовать
  `finals2000A-YYYY-MM-DD`, `eopc04-YYYY-MM-DD`, `leap-seconds-YYYY-MM-DD`;
  `id` — метаданные, не влияет на числа.
- Лицензии/атрибуция: IERS EOP и leap-данные — продукты IERS/Paris
  Observatory/USNO; при распространении производных указывать источник и
  условия upstream; библиотека не перелицензирует данные. `scripts/fetch-
  iers-eop.sh` печатает/сохраняет атрибуцию; для Gaia/Hipparcos — см. §6.
- Скрипт (вне библиотеки и CI-сети):
  `scripts/fetch-iers-eop.sh --out <cache-dir> [--kind finals|c04|leap]`.
  Жёсткий allowlist URL (без URL из аргументов/файлов), HTTPS с проверкой
  TLS (без `curl -k`), `--fail --location --max-time`, `--max-filesize`,
  запись во временный файл рядом с целевым + `rename`, SHA-256 в
  `SHA256SUMS`, `manifest.json` с `source_url/fetched_at/sha256/bytes`.
  Каталог должен быть вне git-репозитория; скрипт отказывается писать в
  `data/` и в корень проекта. Сеть — только в скрипте, не в крейтах.
- В библиотеке нет HTTP-клиента, чтения переменных окружения с URL,
  автоматической загрузки или системного tzdata/leap-справочника.

---

## 3. Наблюдатель

### 3.1. Типы `Site`, `Weather`, `ObserverState`

```rust
/// Наземный наблюдатель на эллипсоиде WGS84.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub geodetic: GeodeticWgs84, // lon_rad (восток+), lat_rad, height_m
}

impl Site {
    /// Проверяет конечность, |lat| <= π/2, |height| <= 1e9 м,
    /// нормализует долготу fmod по 2π (как geodetic_to_itrs).
    pub fn new(lon_rad: f64, lat_rad: f64, height_m: f64)
        -> Result<Self, ObserverError>;
    pub fn from_geodetic(g: GeodeticWgs84) -> Result<Self, ObserverError>;
}
```

`Weather` живёт в `octant-observer` (нужен только рефракции):

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub pressure_hpa: f64,    // гПа (= мбар); 0 — без рефракции
    pub temperature_c: f64,   // °C
    pub humidity: f64,        // 0..=1
    pub wavelength_um: f64,   // мкм; <=100 — оптика/ИК, >100 — радио
}

impl Weather {
    pub fn new(pressure_hpa: f64, temperature_c: f64, humidity: f64,
               wavelength_um: f64) -> Result<Self, ObserverError>;
    pub fn standard_optical() -> Self; // 1013.25, 10.0, 0.5, 0.55
}
```

Домен `Weather` — строгие физические/числовые пределы: конечные значения;
`pressure_hpa ∈ [0, 1200]` (0 — рефракция выключена), `temperature_c ∈
[-100, 60]`, `humidity ∈ [0, 1]`, `wavelength_um ∈ [0.1, 1e6]`; вне —
типизированная `ObserverError::InvalidWeather`. В отличие от ERFA
`Refco`, который молча зажимает крайние значения, мы отклоняем их; внутри
домена формулы ERFA не требуют дополнительного обрезания. Для
`pressure_hpa == 0` рефракция нулевая.

`ObserverState` (в `octant-apparent`; все поля приватные с геттерами):

```rust
/// Полное состояние наземного наблюдателя на эпоху наблюдения.
pub struct ObserverState {
    tdb: Epoch<Tdb>,
    tt: Epoch<Tt>,
    tai: Epoch<Tai>,
    ut1: Epoch<Ut1>,
    site: Site,
    orientation: EarthOrientation, // xp, yp, dx, dy из EOP
    model: PnModel,
    earth: BarycentricState,       // SSB -> геоцентр, TDB, AU, AU/day
    sun: BarycentricState,         // SSB -> Солнце, TDB
    geocentric: ObserverGcrs,      // геоцентр -> наблюдатель, GCRS, m, m/s
    observer_barycentric: BarycentricState, // SSB -> наблюдатель
    sun_to_observer_unit: [f64; 3],
    sun_distance_au: f64,
    velocity_over_c: [f64; 3],
    bm1: f64, // sqrt(1 - |v|^2)
}
```

Инварианты конструктора: все поля конечны; `sun_distance_au > 0`;
`|velocity_over_c| < 1` (практически < 0.5; проверить `sqrt` домен);
`observer_barycentric` конечен; `orientation` прошла проверки
`Eop`/`EopTable`; `geocentric` — результат `observer_gcrs`.

### 3.2. Построение и топоцентрический вектор

```rust
impl ObserverState {
    /// Строит состояние из TAI и явных таблиц.
    /// `earth_sun_at(tdb)` — адаптер к эфемериде (octant-jpl/spk/planetary
    /// и т.п.), возвращающий BCRS-состояния Земли и Солнца в AU/AU/day.
    pub fn from_tai<F>(
        site: Site,
        tai: Epoch<Tai>,
        leap: &LeapTable<'_>,
        eop: &EopTable<'_>,
        model: PnModel,
        mut earth_sun_at: F,
    ) -> Result<Self, ObserverError>
    where
        F: FnMut(Epoch<Tdb>) -> Result<EarthSunState, ObserverError>;

    /// UTC -> TAI (LeapTable) -> from_tai; без EOP невозможно.
    pub fn from_utc<F>(
        site: Site,
        utc: Epoch<Utc>,
        leap: &LeapTable<'_>,
        eop: &EopTable<'_>,
        model: PnModel,
        earth_sun_at: F,
    ) -> Result<Self, ObserverError>
    where
        F: FnMut(Epoch<Tdb>) -> Result<EarthSunState, ObserverError>;

    // Геттеры: tdb(), tt(), tai(), ut1(), site(), orientation(), model(),
    // earth(), sun(), geocentric(), observer_barycentric(),
    // sun_to_observer_unit(), sun_distance_au(), velocity_over_c(), bm1().
}
```

Алгоритм `from_tai`:

1. `tt = tai.to_tt()`; `tdb = tt.to_tdb()` (обратимая geocentric-модель
   `tt.to_tdb()`; `TDB−TT` geocentric; топоцентрическая поправка не
   реализуется — оговорка в §4.5).
2. `eop_at = eop.at(tai, leap)` → `Result<Eop, TimeError>`;
   `MissingEop` → `ObserverError::MissingEop`; прочие ошибки →
   `ObserverError::Time(..)`. `ut1 = eop_at.ut1_at(tai)`,
   `orientation = eop_at.orientation()` (xp, yp, dx, dy). **Не**
   использовать `utc`/`ut1_minus_utc` напрямую и не подменять отсутствие
   EOP нулями/UTC.
3. `itrs = geodetic_to_itrs(site.geodetic)`; `geocentric =
   observer_gcrs(site.geodetic, tt, ut1, orientation, model)` — позиция и
   скорость относительно геоцентра в GCRS (m, m/s), с учётом вращения
   Земли/полярного движения по существующим `octant-frames`.
4. `let rel_pos_au = geocentric.position_m / (AU_KM * 1000.0)`;
   `let rel_vel_au_day = geocentric.velocity_m_per_s *
   (86400.0 / (AU_KM * 1000.0))`.
5. `earth_sun = earth_sun_at(tdb)?`: оба состояния конечны; `earth` — это
   SSB→геоцентр в TDB. `observer_barycentric.position_au = earth.position_au
   + rel_pos_au`; `velocity_au_per_day = earth.velocity_au_per_day +
   rel_vel_au_day`.
6. Солнце: `d = observer_barycentric.position_au - sun.position_au`;
   `em = |d|` — расстояние Солнце→наблюдатель (AU); проверить `em > 0`,
   конечность; `e = d / em` — единичный вектор от Солнца к наблюдателю
   (`eh` в ERFA). `v_c = observer_barycentric.velocity_au_per_day /
   C_AU_PER_DAY`; проверить `|v_c|^2 < 1`; `bm1 = sqrt(1 - |v_c|^2)`.
7. Вернуть состояние; иначе `ObserverError::InvalidState`/`NonFinite`.
   Все вычисления — в `f64` без `mul_add`/`libm`; при отсутствии
   `EarthSunState` — `ObserverError::Ephemeris` (единый вариант для
   ошибок адаптера; детали адаптер обрабатывает у себя).

Топоцентрический вектор тела: если известно `BarycentricState` тела
`r_target`, то геометрический топоцентрический вектор в той же BCRS-системе:

```text
r_geo(t) = r_target(t) - r_observer(t_obs)       [AU]
```

Если вызывающий уже имеет `GeometricState` (например, результат
преобразования геоцентрической эфемериды), он передаёт его напрямую; важно,
чтобы `GeometricState` был относительно **наблюдателя**, а не геоцентра.
Для `octant-elp2000` (геоцентрическая Луна) вычитание
`geocentric.position_m/…` из геоцентрического вектора Луны даёт
топоцентрический вектор; для `octant-jpl`/`octant-spk` можно запросить
`center = Earth` и вычесть геоцентрический вектор наблюдателя.

Ошибки `ObserverError` (`#[non_exhaustive]`): `InvalidSite`,
`InvalidWeather`, `InvalidState`, `MissingEop`, `Time(TimeError)`,
`Frame(FrameError)`, `Ephemeris`, `NonFinite`, `OutOfRange`.

---

## 4. Видимые места

### 4.1. Стадии и их содержимое

Стадии разделяются типами, чтобы нельзя было перепутать системы координат
и повторно применить поправки. Общий принцип: каждая следующая стадия
принимает предыдущую (или её явные поля) и добавляет ровно один блок
физических эффектов.

| Стадия | Что уже учтено | Что не учтено | Система/поля |
|---|---|---|---|
| `Geometric` | Геометрическое направление/состояние наблюдатель→тело на один момент TDB; топоцентрический параллакс как следствие вычитания векторов | Световое время, аберрация, отклонение света, прецессия/нутация, рефракция | BCRS/ICRS-оси; `unit_vector`, `distance_au`, `epoch_tdb` |
| `Astrometric` | Световое время (итерация для тел / `pmpx`/`pmsafe` для звёзд), собственное движение/параллакс/лучевая скорость, солнечное гравитационное отклонение `Ldsun`; направление из BCRS-точки наблюдения | Годичная/суточная аберрация, Q (bias/precession/nutation), Earth rotation, рефракция | ICRS/BCRS-оси; `ra_icrs`, `dec_icrs`, `unit_icrs`, `distance_au`, `t_emit_tdb`, `light_time_days` |
| `Apparent` | `Astrometric` + аберрация `Ab` по полной барицентрической скорости наблюдателя (годовая + суточная, включая потенциал Солнца) + `gcrs_to_cirs` (Q: frame bias, IAU 2006 precession, 2000B/2000A nutation, CIP `dx/dy`, CIO `s06`) | Earth rotation angle (UT1), полярное движение `W`, местный горизонт, рефракция | CIRS (CIO-based, истинный экватор/CIP); `ra_cirs`, `dec_cirs`, `unit_cirs`; топоцентрическое (velocity observer включает суточную скорость) |
| `Observed` | `Apparent` + CIRS→ITRS (`W·Rz(ERA)`), геодезический горизонт ENU, `az/zd/alt`, часовой угол/склонение/наблюдаемое RA, опционально рефракция | Атмосферная дисперсия, депрессия горизонта, планетные дефлекторы | ITRS/локальный горизонт; `azimuth_rad` (N=0,E=π/2), `zenith_rad`, `altitude_rad`, `hour_angle_rad`, `declination_rad`, `ra_observed_rad` |

```rust
/// Геометрическое место (без светового времени и без аберрации).
pub struct GeometricPlace {
    pub epoch_tdb: Epoch<Tdb>,
    pub unit_icrs: [f64; 3],
    pub distance_au: f64,
}

pub struct AstrometricPlace {
    pub ra_icrs_rad: f64,
    pub dec_icrs_rad: f64,
    pub unit_icrs: [f64; 3],
    pub distance_au: Option<f64>, // None для бесконечно далёких звёзд
    pub t_emit_tdb: Option<Epoch<Tdb>>, // для звёзд — None/эквивалент pmpx
    pub light_time_days: Option<f64>,
}

pub struct ApparentPlace {
    pub ra_cirs_rad: f64,
    pub dec_cirs_rad: f64,
    pub unit_cirs: [f64; 3],
    pub light_time_days: Option<f64>,
    pub t_emit_tdb: Option<Epoch<Tdb>>,
}
```

Замечания:

- `ApparentPlace` — **топоцентрическое** видимое место: скорость
  наблюдателя в `Ab` состоит из барицентрической скорости Земли + скорости
  вращения наблюдателя (`observer_gcrs`). Поэтому суточная аберрация уже
  включена; `Observed` её не добавляет. Это соответствует `Apco` в ERFA:
  `Apco` формирует `astrom` с `v`, включающей геоцентрическую скорость
  станции, и обнуляет `diurab`, а `Atioq` применяет только вращение
  Земли/полярное движение/рефракцию.
- Если нужна «геоцентрическая видимая» величина, в будущем можно добавить
  отдельный конструктор наблюдателя в геоцентре или явный флаг; в MVP
  `ObserverState` всегда наземный.
- `GeometricPlace` удобен для тел и отладки; для звёзд он не является
  обязательным входом `Astrometric` (звёзды идут из каталога).

### 4.2. Константы, аберрация и отклонение света

Все углы/векторы проверяются на конечность до и после вычислений. Векторные
операции (`dot`, `cross`, `norm`, `scale`, `add`, `sub`) локальны, без
`libm`; `sqrt`/`atan2`/`sin_cos`/`floor`/`fmod` берутся из
`octant_time::__math` (doc-hidden, единая реализация).

**Аберрация (`eraAb`, ERFA v2.0.1 `src/ab.c`).** Вход: `pnat` — единичный
вектор «естественного» направления (после светового времени и отклонения);
`v` — барицентрическая скорость наблюдателя в единицах `c`; `s` — расстояние
Солнце–наблюдатель в AU; `bm1 = sqrt(1 − v·v)`. ERFA-формула:

```text
pdv = pnat · v
w1  = 1 + pdv / (1 + bm1)
w2  = ERFA_SRS / s
w_i = pnat_i * bm1 + w1 * v_i + w2 * (v_i - pdv * pnat_i)
ppr = w / |w|                     // строгая нормировка
```

Здесь `ERFA_SRS` — константа ERFA (радиус Шварцшильда Солнца в AU, взять из
ERFA v2.0.1; член `w2` учитывает потенциал Солнца, макс. эффект ~0.4 µas).
Требования: `|v| < 1`, `s > 0`, `|pnat| ≈ 1`; `bm1` вычислять из
фактической `v`, не подменять единицей (для Земли `|v|~1e-4`, `bm1 ≈
1 − 5e-9`, но для точности µas важно). `eraAbp` в ERFA v2.0.1
**отсутствует** (`abp.c` нет в `src/`); реализуется только `Ab`.
Возвращать `Result<[f64;3], ApparentError>` и проверять конечность/норму
результата.

**Отклонение света (`eraLd`, `eraLdsun`):**

```text
// eraLd:
w = bm * ERFA_SRS / em / max(q·(q + e), dlim)
p1 = p + w * (p × (e × q))

// eraLdsun:
bm = 1, q = p, dlim = 1e-6 / max(em*em, 1)
p1 = Ld(1, p, p, e, em, dlim)
```

где `p` — направление наблюдатель→источник, `q` — направление тело→источник,
`e` — единичный вектор тело→наблюдатель, `em` — расстояние тело–наблюдатель
в AU, `bm` — масса в массах Солнца. Для Солнца `q = p`, `e =
sun_to_observer_unit` (от Солнца к наблюдателю), `em = sun_distance_au`.
`eraLd`/`eraLdsun` не нормируют результат (отклонение от единичной длины
пренебрежимо, но после порта всё равно можно проверить и при необходимости
нормировать). Для планет и вторых порядков дефлекторов в MVP отдельных
вызовов нет.

### 4.3. Звёзды: `Star`, эпоха, собственное движение, `pmsafe`

Тип `Star` в `octant-stars` (поля приватные, конструктор валидирует):

```rust
/// Звезда в каталоге ICRS/BCRS на эпоху `ref_epoch` (TDB).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Star {
    ra_rad: f64,
    dec_rad: f64,
    /// μ_α* = cos(dec) * dα/dt, радианы/юлианский год.
    pm_ra_cosdec_rad_per_year: f64,
    /// dδ/dt, радианы/юлианский год.
    pm_dec_rad_per_year: f64,
    /// Годичный параллакс, угловые секунды (может быть <= 0 в каталоге —
    /// обрабатывается pmsafe-политикой, см. ниже).
    parallax_arcsec: f64,
    /// Лучевая скорость, км/с (+ удаление).
    radial_velocity_km_per_s: f64,
    /// Эпоха каталога в TDB (J1991.25, J2000.0, J2016.0 и т.п.).
    ref_epoch: Epoch<Tdb>,
}

impl Star {
    pub fn new(
        ra_rad: f64, dec_rad: f64,
        pm_ra_cosdec_rad_per_year: f64, pm_dec_rad_per_year: f64,
        parallax_arcsec: f64, radial_velocity_km_per_s: f64,
        ref_epoch: Epoch<Tdb>,
    ) -> Result<Self, StarError>;

    /// Юлианская эпоха (например, 1991.25) -> Epoch<Tdb>.
    /// J2000 = JD 2451545.0 TDB; год = 365.25 суток.
    pub fn epoch_from_julian_year_tdb(year: f64) -> Result<Epoch<Tdb>, StarError>;
    pub fn from_julian_year_tdb(..., year: f64) -> Result<Self, StarError>;

    // Геттеры; нормализация RA в [0, 2π) через fmod.
}
```

Валидация `Star::new`: все значения конечны; `|dec| <= π/2`;
`ra` нормализуется детерминированно `fmod` в `[0, 2π)`; консервативные
пределы против переполнения: `|pm_*| <= 1e-3 rad/год`, `|parallax| <=
1e4 arcsec`, `|rv| <= 1e5 km/s`, `ref_epoch` в диапазоне `Epoch`.
Ошибки `StarError` (`InvalidField`, `NonFinite`, `OutOfRange`).

**Шкала и единицы.**

- В ERFA `Pmsafe`/`Starpm`/`Starpv` эпохи — двухчастные **TDB** JD
  (SOFA замечает, что строго это TCB, но различие TDB/TCB для каталогов
  обычно пренебрежимо; при необходимости `Epoch<Tcb>`/перевод — будущее).
  `Star` хранит `Epoch<Tdb>`; при чтении каталога, где эпоха задана в
  TT/TCB, вызывающий делает явное преобразование и документирует это.
- `Pmsafe` ожидает `pmr` = `dα/dt` (координатный угол, радианы/год), а не
  `μ_α*`. Наш `Star` хранит `μ_α*` (так удобнее и без полюсной
  сингулярности). При переходе к ERFA-порту:
  `pmr = if |cosδ| > 1e-8 { pm_ra_cosdec / cosδ } else { ... }`.
  Вблизи полюса деление на `cosδ` неустойчиво: для `|cosδ| <= 1e-8`
  использовать 3D-вектор тангенциальной скорости (единичный вектор +
  `d n/dt = μ_α* e_α + μ_δ e_δ`, где `e_α, e_δ` — ортонормированный базис
  на сфере) и не обращаться к `dα/dt`; это свойство покрывается тестом у
  полюса.
- В `Pmsafe`/`Starpm` `parallax` — в угловых секундах, `rv` — км/с; `px <= 0`
  или очень малый к parallax заменяется на `PXMIN = 5e-7` в `Pmsafe`
  (или `1e-7` в `Starpv`) с предупреждением. Мы не скрываем это:
  `StarPropagationOptions`/результат содержит `StarWarnings` (биты
  `PARALLAX_OVERRIDDEN`, `VELOCITY_ZEROED`); невесть откуда взявшееся
  «расстояние» документируется. Неконвергенция релятивистской итерации
  (статус 4 в ERFA) — **ошибка** `ApparentError::NoConvergence`, а не
  тихое предупреждение.

**Преобразование каталога к дате и большие PM.** Два уровня:

1. **ERFA-совместимая цепочка (MVP, golden `Atco13`).**
   - Если `ref_epoch != J2000`, привести каталог к J2000 TDB через
     `pmsafe`-порт (`eraPmsafe`/`eraStarpm`/`eraStarpv`); здесь `pmr`
     получается из `μ_α*` с полюсной защитой. Это устраняет линейную
     ошибку по времени для каталогов с эпохой J1991.25/J2016.0.
   - Затем для наблюдения на `t_obs` (TDB) вычислить `pmt = (t_obs −
     J2000)/365.25` (юлианские годы, как в ERFA `Pmpx`/`Atciq`). Взять
     `pco = pmpx(ra_j2000, dec_j2000, pmr, pmd, px, rv, pmt,
     observer_barycentric.position_au)` — порт `eraPmpx`; `pmpx` включает
     приближённый эффект Ромера (`dt = pmt + p·pob * AULTY`) и параллакс.
   - `pnat = ldsun(pco, eh, em)`.
   - `ppr = ab(pnat, v_obs/c, em, bm1)`.
   - `unit_cirs = Q * ppr`, где `Q = gcrs_to_cirs(tt, model, orientation)`
     (`Transform<Icrs, Cirs>`; `apply_position` — только вращение).
     `ra_cirs = atan2(y, x)`, `dec_cirs = atan2(z, hypot(x,y))`.
   - Это в точности соответствует `eraAtciq` (поэтому даёт эталон
     `eraAtco13` при совпадении модели/эфемерид/погоды) и годится для
     обычных звёзд в пределах эпох каталога. Между `Star` (`μ_α*`) и
     ERFA-портами (`pmr = dα/dt`) конвертация выполняется с полюсной
     защитой: после `pmsafe` можно передавать полученный `pmr` напрямую в
     `pmpx`; при сохранении в `Star` — обратно `μ_α* = pmr · cosδ`.
   - `eraPmpx` линеен по времени и не заменяет полноценное 3D-движение на
     больших базах; см. п. 2.

2. **3D-пропагация для больших PM / далёких эпох (опционально/следующий
   шаг, но API резервируется).** Для звёзд с `|μ|` в единицы угловых
   секунд/год и/или наблюдений на сотни/тысячи лет от эпохи:
   - преобразовать каталог в BCRS-состояние `starpv`-портом (позиция на
     расстоянии `r = ARCSEC_PER_RAD / px` AU, скорость из `μ`/`rv` с
     релятивистской поправкой `starpv`; при недопустимом `px` — та же
     политика предупреждений);
   - решить `t_emit = t_obs − |r_star(t_emit) − r_obs(t_obs)| / c`
     итерацией (тот же ограниченный решатель, что для тел, с
     `t_emit = t_catalog + (t_emit − t_catalog)` и линейной скоростью
     звезды);
   - получить `pnat` из разности, применить `ldsun`, `ab`, `Q`.
     Прямая 3D-ветка не обязана совпадать с `pmpx` до долей µas; она
     документируется как более физически корректная для больших PM.
     В MVP можно оставить только п. 1 + публичный `Star::propagate_to`
     (через `pmsafe`), а 3D-видимое место пометить как `Exact`/future.

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarWarnings(u8);
impl StarWarnings {
    pub const NONE: Self;
    pub const PARALLAX_OVERRIDDEN: Self;
    pub const VELOCITY_ZEROED: Self;
    pub fn contains(self, other: Self) -> bool;
}

pub struct StarPropagationOptions {
    pub strict_parallax: bool, // true => ошибка вместо override
    pub strict_velocity: bool,
}

pub struct PropagatedStar {
    pub catalog: Star,       // координаты/PM/px/rv на новую эпоху
    pub warnings: StarWarnings,
}

impl Star {
    /// Порт eraPmsafe/eraStarpm: перевод каталога на эпоху `to`
    /// (TDB, юлианские годы для PM).
    pub fn propagate_to(&self, to: Epoch<Tdb>,
        opts: StarPropagationOptions) -> Result<PropagatedStar, ApparentError>;

    /// Видимое место звёзды (ERFA-совместимая цепочка).
    pub fn apparent(&self, observer: &ObserverState, model: PnModel)
        -> Result<ApparentPlace, ApparentError>;

    pub fn apparent_with_options(
        &self, observer: &ObserverState, model: PnModel,
        opts: StarApparentOptions,
    ) -> Result<ApparentPlace, ApparentError>;
}
```

`StarApparentOptions` в MVP: `exact_space_motion: bool` (по умолчанию
`false` — `pmpx`-цепочка; `true` — зарезервированный/реализуемый 3D-путь,
если не реализован — `ApparentError::UnsupportedOption`, не тихий обход).
`ApparentError`: `NonFinite`, `OutOfRange`, `InvalidStar`, `InvalidState`,
`InvalidObserver`, `Time(TimeError)`, `Frame(FrameError)`,
`Observer(ObserverError)`, `Ephemeris`, `NoConvergence`,
`UnsupportedOption`.

### 4.4. Тела Солнечной системы

Источник состояний тел — замыкание/трейт, не зависящий от эфемеридного
крейта:

```rust
/// Адаптер эфемериды: состояние цели (SSB→цель, BCRS, AU/AU/day, TDB).
pub trait BarycentricEphemeris {
    fn state_at(&mut self, tdb: Epoch<Tdb>)
        -> Result<BarycentricState, ApparentError>;
}

/// Адаптер уже топоцентрической геометрической эфемериды
/// (наблюдатель фиксирован на t_obs; аргумент — время испускания).
pub trait GeometricEphemeris {
    fn state_at(&mut self, tdb: Epoch<Tdb>)
        -> Result<GeometricState, ApparentError>;
}

pub struct LightTimeOptions {
    pub max_iter: u32,      // по умолчанию 16
    pub tol_days: f64,      // по умолчанию 1e-13 суток (~8.6 нс)
}

impl Default for LightTimeOptions { /* ... */ }

pub struct ApparentBodyOptions {
    pub deflection: Deflection, // Solar (по умолчанию) | None
    pub light_time: LightTimeOptions,
}

pub enum Deflection { None, Solar }

/// Видимое место тела по барицентрической эфемериде.
pub fn apparent_body<F>(
    observer: &ObserverState,
    model: PnModel,
    mut target_at: F,
    opts: ApparentBodyOptions,
) -> Result<ApparentPlace, ApparentError>
where
    F: FnMut(Epoch<Tdb>) -> Result<BarycentricState, ApparentError>;

/// То же по заранее топоцентрической (geometric) эфемериде;
/// адаптер отвечает за вычитание положения наблюдателя на t_obs.
pub fn apparent_body_geometric<F>(
    observer: &ObserverState,
    model: PnModel,
    mut geometric_at: F,
    opts: ApparentBodyOptions,
) -> Result<ApparentPlace, ApparentError>
where
    F: FnMut(Epoch<Tdb>) -> Result<GeometricState, ApparentError>;
```

Алгоритм `apparent_body`:

1. `t_obs = observer.tdb()`; `r_obs = observer.observer_barycentric().position_au`.
2. Итерация светового времени (в TDB):
   ```text
   t_0 = t_obs − τ_guess,  τ_guess = 0 (или начальная оценка по геоцентр.
                                     расстоянию, если она есть)
   для i = 0..max_iter:
       r_target = target_at(t_e).position_au      // проверка конечности
       d = r_target − r_obs
       dist = |d|;  если !finite или dist == 0 -> ошибка
       τ = dist / C_AU_PER_DAY
       t_new = t_obs − TimeDelta(τ * 86400 с)     // checked_sub
       если |t_new − t_e| <= tol_days (в сутках) -> успех
       t_e = t_new
   иначе -> ApparentError::NoConvergence
   ```
   Начальное приближение `t_e = t_obs` (τ=0) обычно требует 2–4
   итераций; для тел с большой скоростью/близости — до 8; лимит 16.
   Сравнение `Epoch<Tdb>` в сутках: использовать `difference`/секунды
   `TimeDelta`, не вычитать `day` без `sec`; `tol_days * 86400` секунд.
   Если `target_at` возвращает ошибку — пробросить; не заменять состояние
   приближением. Для Солнца (`target == Sun`) `dist` — расстояние
   наблюдатель–Солнце; световое время ~8.3 мин; тот же алгоритм.
3. `p_emit = (r_target(t_emit) − r_obs) / dist` — единичный геометрический
   вектор; это `pnat` до дефлекции (для тела в MVP **не** применять
   планетные дефлекторы; солнечное отклонение — по `opts.deflection`):
   `if opts.deflection == Solar { pnat = ldsun(p_emit, eh, em) }`.
4. `ppr = ab(pnat, v_obs/c, em, bm1)`.
5. `unit_cirs = Q * ppr`; `ra_cirs`, `dec_cirs`; вернуть `ApparentPlace`
   с `light_time_days = Some(τ)`, `t_emit_tdb = Some(t_emit)`,
   `distance_au` — для `Astrometric` / отладки; для `ApparentPlace`
   достаточно единичного вектора и времени.
6. `apparent_body_geometric` делает то же, но `geometric_at(t_e)` уже даёт
   `r_target(t_e) − r_obs(t_obs)`; вызывающий гарантирует, что адаптер
   использует фиксированного наблюдателя на `t_obs` (иначе световое время
   будет для другого наблюдателя). Для геоцентрических эфемерид без
   вращения наблюдателя это может быть удобно; в сомнительных случаях
   использовать `apparent_body`.

Ограничения тел в MVP:

- Эфемеридные состояния должны быть **геометрическими** (без светового
  времени/аберрации); `octant-spk`/`octant-jpl`/`planetary` уже таковы;
  `octant-elp2000` — геоцентрическая Луна, вызывающий добавляет геоцентр.
- Планетные гравитационные дефлекторы, релятивистские поправки второго
  порядка, топоцентрическая поправка `TDB−TT`, эффекты Юпитера/Сатурна и
  т.п. вне MVP. Точность видимого места тела ограничена точностью
  переданной эфемериды и модели прецессии/нутации (`PnModel`).
- Если эфемерида задана в км/км-с или а.е./сутки, преобразование в
  `BarycentricState` делает адаптер; библиотека не угадывает единицы.

### 4.5. Что именно доступно в ERFA v2.0.1 (проверено по `src/`)

| Функция | Наличие | Использование в проекте |
|---|---|---|
| `eraAb` | есть (`ab.c`) | аберрация; порт формул; golden |
| `eraAbp` | **нет** (`abp.c` отсутствует) | не использовать, не выдумывать |
| `eraLd`, `eraLdsun` | есть (`ld.c`, `ldsun.c`) | солнечное отклонение; `Ld` — общий примитив |
| `eraLdn` | есть (`ldn.c`) | не входит в MVP (планетные дефлекторы) |
| `eraPmsafe`, `eraStarpm`, `eraStarpv` | есть | звёздная пространственная кинематика; golden |
| `eraPmpx` | есть | ERFA-совместимая цепочка `Atciq`; Roemer/параллакс |
| `eraRefco` | есть (`refco.c`) | коэффициенты рефракции `refa/refb` |
| `eraAtciq`, `eraAtioq` | есть | эталон цепочки ICRS→CIRS→observed; сверка |
| `eraAtco13`, `eraAtio13`, `eraAtoc13`, `eraAtoi13` | есть | golden-векторы; `Atco13` требует 2000A/эфемериду |
| `eraApco13`, `eraApcs13`, `eraApio13`, `eraPvtob` | есть | эталонные параметры наблюдателя/позиции станции |
| `eraAoppr` | **нет** в ERFA v2.0.1 | не планировать как готовый вызов |
| готовая `eraRiseSet`/восход-заход | **нет** | реализуем bracketing+Brent сами (§5.3) |

Точность и ограничения:

- Формулы `Ab`/`Ld`/`Ldsun` и `Atciq` рассчитаны на модель IAU 2006/2000A и
  точную модель Земли; при `PnModel::Iau2006_2000B` расхождение с 2000A
  может быть порядка mas и более (зависит от даты); документировать, не
  смешивать golden 2000A с 2000B.
- `eraAtco13`/`eraAtioq` заявляют <0,05″ (оптика) и <1″ (радио) при
  z < 70°; <30″ при z = 85°; у горизонта — до ~20′ (оптика)/30′ (радио).
  Это точность **рефракционной модели**, а не каталога/эфемериды.
- Световое время: для тел ошибка эфемериды и модели доминирует; наш допуск
  итерации `1e-13` суток ≈ 8.6 нс (≈ 2.6 м хода луча) выбран с запасом
  для µas-уровня на 1 а.е.; при неудаче — ошибка, не последний итерат.
- Для звёзд `pmpx` использует линейное собственное движение + приближение
  Ромера; для больших PM/далёких эпох — 3D-ветка `pmsafe`/`starpv` (см.
  §4.3), не выдавать `pmpx` за точное решение на тысячелетиях.
- Топоцентрическая `TDB−TT` не реализована (в `octant-time` только
  геоцентрическая `tdb_minus_tt_geocentric`); ошибка порядка долей
  миллисекунды времени и суб-µas/единицы µas для направлений в
  подавляющем большинстве задач; зафиксировать как ограничение MVP.

---

## 5. Горизонтальные координаты, рефракция и восходы/заходы

### 5.1. CIRS → ITRS → локальный горизонт

Для наблюдателя `ObserverState` и `ApparentPlace`:

```text
T_cirs_itrs = W(xp, yp, sp00(tt)) · Rz(ERA(ut1))
```

где `W = pom00(xp, yp, sp00(tt))`, `ERA = era00(ut1)`, `pom00`/`sp00`/
`era00` уже публичны в `octant-frames`; кроме того,
`T_cirs_itrs = gcrs_to_cirs(tt, model, orient).inverse().then(
gcrs_to_itrs(tt, ut1, orient, model))` — можно использовать готовую
композицию без нового API `frames`. `dx/dy` влияют на `Q` стадии
`Apparent`; в `T_cirs_itrs` их уже нет.

Вектор направления в ITRS (безразмерный единичный; расстояние не нужно):

```text
v_cirs = [cos δ cos α, cos δ sin α, sin δ]     // α,δ в CIRS
v_itrs = T_cirs_itrs · v_cirs
```

Локальный базис ENU в геодезической точке `(λ, φ)` WGS84:

```text
E = [−sin λ,        cos λ,       0]
N = [−sin φ cos λ, −sin φ sin λ, cos φ]
U = [ cos φ cos λ,  cos φ sin λ, sin φ]

e = v_itrs · E,  n = v_itrs · N,  u = v_itrs · U
rub = sqrt(e² + n²)
azimuth_rad = wrap_2pi(atan2(e, n))     // N=0, E=π/2, S=π, W=3π/2
zenith_rad  = atan2(rub, u)             // без рефракции (0..π)
altitude_rad = FRAC_PI_2 − zenith_rad   // π/2 − z
```

- При `e = n = 0` (зенит/надир) азимут по соглашению `0.0`; проверять
  конечность, не делить на ноль.
- `zenith_rad` после рефракции (`ObservedPlace`) может быть меньше
  геометрического; `altitude_rad = π/2 − zenith_rad`; ниже горизонта
  `zenith_rad > π/2`, `altitude_rad < 0` (без рефракции корректно).
- Часовой угол/звёздное время:
  - `GAST = gast06(tt, ut1, model)` — истинное звёздное время по
    гринвичскому меридиану;
  - `LST = wrap_2pi(GAST + lon_rad)`;
  - классический `H = LST − α_true_of_date` (нормализовать в `[−π, π)`);
  - для CIRS/CIO-координат используется `ERA + lon` и CIO-прямое
    восхождение; `ObservedPlace` возвращает `hour_angle` и `ra_observed`
    в том же CIO-соглашении, что `eraAtioq`, а также может предоставить
    классические `H`/`RA` — не смешивать их без указания системы.
- Полярное движение: `xp, yp` уже входят в `W`/`itrs_to_gcrs` и в
  `ObserverState.orientation`; при отсутствии данных EOP наблюдать нельзя
  (не подставлять 0 молча). `s'` (`sp00`) — из `octant-frames`.

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObservedPlace {
    /// Азимут от севера к востоку, [0, 2π).
    pub azimuth_rad: f64,
    /// Наблюдаемое зенитное расстояние (с рефракцией, если включена).
    pub zenith_rad: f64,
    /// alt = π/2 − zenith.
    pub altitude_rad: f64,
    /// Геометрическое (без рефракции) зенитное расстояние.
    pub true_zenith_rad: f64,
    /// Часовой угол (CIO-соглашение, как hob в eraAtioq).
    pub hour_angle_rad: f64,
    /// Склонение наблюдаемого места.
    pub declination_rad: f64,
    /// Наблюдаемое RA (CIO-based, как rob в eraAtioq).
    pub ra_observed_rad: f64,
    /// Уравнение начал (ERA − GAST), если нужно для отладки/сверки.
    pub equation_of_origins_rad: Option<f64>,
}

pub fn observe(
    apparent: &ApparentPlace,
    observer: &ObserverState,
    refraction: Refraction,
) -> Result<ObservedPlace, ObserverError>;
```

`observe` использует `observer.site()`, `observer.tt()`, `observer.ut1()`,
`observer.orientation()` и `observer.model()`; нельзя смешивать видимое
место одного времени/наблюдателя с горизонтом другого. Для произвольного
`ApparentPlace` без `ObserverState` низкоуровневый `horizontal_from_cirs`
может быть добавлен отдельно, но основной API требует согласованности.

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refraction {
    None,
    Standard(Weather),
}
```

`Refraction::None` передаёт геометрическое зенитное расстояние; `Standard`
применяет модель §5.2 только в допустимом домене.

### 5.2. Рефракция

Порт `eraRefco` (ERFA v2.0.1 `refco.c`): вход `phpa` (гПа), `tc` (°C),
`rh` (0..1), `wl` (мкм); выход `(refa, refb)` в радианах для

```text
dZ = A * tan Z + B * tan³ Z
```

где `Z` — наблюдаемое (преломлённое) зенитное расстояние, `dZ` —
добавка к `Z`, дающая топоцентрическое (вакуумное) зенитное расстояние.
Модель:

- `optic = (wl <= 100.0)`;
- насыщенный паровой давление (при `p > 0`):
  ```text
  ps = 10^((0.7859 + 0.03477*t)/(1 + 0.00412*t))
       * (1 + p*(4.5e-6 + 6e-10*t²))
  pw = r * ps / (1 − (1 − r)*ps/p)
  ```
- `tk = t + 273.15`;
  ```text
  optic: gamma = ((77.53484e-6 + (4.39108e-7 + 3.666e-9/wl²)/wl²)*p
                  − 11.2684e-6*pw) / tk
  radio: gamma = (77.6890e-6*p − (6.3938e-6 − 0.375463/tk)*pw) / tk
  ```
- `beta = 4.4474e-6 * tk; if !optic { beta -= 0.0074 * pw * beta; }`
- `refa = gamma * (1 − beta)`;
  `refb = −gamma * (beta − gamma/2)`.

Требуется детерминированная `pow10(x)` (в `octant_time::__math` или
локально в `octant-observer` — одна реализация, без `libm`/FMA), с
полиномиальной редукцией аргумента и тестами против `10^x` на домене
`[-150, 200]`/`[0, 1e6]`; без неё `pow` из `std`/`libm` запрещён. Если
расширять `__math` в `octant-time`, это нужно согласовать с владельцем
`crates/octant-time/src/math.rs` (параллельный агент 2000A трогает
`octant-frames`, не `math.rs`).

Применение к зенитному расстоянию:

- `Refraction::None` — `zenith = true_zenith`.
- `Refraction::Standard(w)` — вычислить `A,B` (`refa, refb`) один раз;
  решить `Z_obs + A tan Z_obs + B tan³ Z_obs = Z_true` (или напрямую
  портировать векторный шаг `eraAtioq` с `CELMIN/SELMIN` для совпадения
  с golden). Итерация Ньютона:
  `f(z) = z + A tan z + B tan³ z − z_true`,
  `f'(z) = 1 + A sec² z + 3B tan² z sec² z`; максимум 8 итераций, допуск
  `1e-14` рад; при `cos z` около нуля/нефинитном результате — ошибка.
- **Домен и оговорки.** Для `Refraction::Standard` в MVP разрешать
  `true_zenith < π/2 − 3°` (высота > ~3°); при больших z возвращать
  `ObserverError::RefractionDomain` (или явный
  `Refraction::Clamped`/флаг, если нужна совместимость с `eraAtco13` на
  весь диапазон; по умолчанию — ошибка, не выдавать модельные минуты за
  точность). Причина: SOFA `Atioq` использует `SELMIN = 0.05` (~2.9° по
  синусу) и `CELMIN = 1e-6`, а точность `eraRefco`/`Atco13`:
  <0,05″ (оптика) / <1″ (радио) при z < 70°, <30″ при 85°, у горизонта —
  <20′ (оптика) / <30′ (радио). Для наблюдений ниже горизонта и для
  восходов/заходов использовать `Refraction::None` и параметр `h0`.
- При `pressure_hpa == 0` `refa = refb = 0` — рефракция тождественно
  нулевая, `ObservedPlace.zenith == true_zenith`.

### 5.3. Восходы, заходы, кульминации

Никаких формул `cos H0 = (sin h0 − sin φ sin δ)/(cos φ cos δ)` в
реализации: для неподвижной звезды они допустимы как тестовый оракул, но
для Солнца/Луны и планет склонение/RA меняются за сутки, азимут и высота
зависят от полного видимого места, рефракции/EOP. Поэтому — численный
поиск по высоте.

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiseSetOptions {
    /// Порог высоты (рад): для геометрической точки 0;
    /// для верхнего края Солнца/звёзд с рефракцией вызывающий задаёт
    /// −0.8333° (Солнце) / −0.5667° (звёзды) и т.п. — это его политика.
    pub altitude_rad: f64,
    /// Шаг грубой сетки, секунды (по умолчанию 600).
    pub step_seconds: f64,
    /// Максимум итераций Brent на один корень (по умолчанию 64).
    pub max_iter: u32,
    /// Допуск по времени, секунды (по умолчанию 1e-3).
    pub tol_seconds: f64,
    /// Максимум точек грубой сетки (по умолчанию 20 000).
    pub max_samples: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiseSetKind {
    RisesSets,
    AlwaysAbove,
    AlwaysBelow,
    NoCrossing, // окно/касание: корней нет, но классификация неоднозначна
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiseSet {
    pub kind: RiseSetKind,
    pub rise: Option<Epoch<Tt>>,
    pub set: Option<Epoch<Tt>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransitSet {
    pub upper: Option<Epoch<Tt>>,
    pub lower: Option<Epoch<Tt>>,
}

/// `altitude(t)` — истинная (без рефракции) высота центра объекта
/// или observed altitude, если вызывающий сам включил рефракцию.
pub fn find_rise_set<F>(
    start: Epoch<Tt>,
    end: Epoch<Tt>,
    mut altitude: F,
    opts: RiseSetOptions,
) -> Result<RiseSet, RiseSetError>
where
    F: FnMut(Epoch<Tt>) -> Result<f64, RiseSetError>;

/// Поиск кульминаций по часовому углу H(t) (рад, любая ветвь):
/// верхняя — H ≡ 0 (cos H > 0), нижняя — H ≡ π (cos H < 0).
pub fn find_meridional_transits<F>(
    start: Epoch<Tt>,
    end: Epoch<Tt>,
    mut hour_angle: F,
    opts: RiseSetOptions,
) -> Result<TransitSet, RiseSetError>
where
    F: FnMut(Epoch<Tt>) -> Result<f64, RiseSetError>;
```

Алгоритм `find_rise_set`:

1. Проверить: `start < end`, конечность; `opts.altitude_rad` конечна и в
   `[-π/2, π/2]`; `step_seconds > 0`, `max_iter > 0`, `tol_seconds > 0`,
   `max_samples >= 2`; `span_seconds = (end − start).to_seconds()` конечно
   и `ceil(span/step)+1 <= max_samples` (иначе `WindowTooLong`/
   `InvalidOptions`). Окно не ограничивается «сегодня»: вызывающий сам
   выбирает сутки/интервал; для типичных суток 10-минутный шаг даёт ~145
   точек и не выделяет памяти.
2. Для `i = 0..n` вычислить `t_i` (равномерная сетка, последняя точка
   ровно `end`; не накапливать ошибку `f64` шагами — считать по индексу),
   `h_i = altitude(t_i)?`; проверить конечность; `f_i = h_i − h0`.
   Если ошибка источника — немедленно вернуть (не продолжать с дырами).
3. Отслеживать `min/max` высоты и пересечения:
   - если `f_{i-1}` и `f_i` имеют разные знаки (или один равен нулю) —
     это кандидат на восход (`f` растёт: `- → +`) или заход (`+ → -`);
     уточнить корень на `[t_{i-1}, t_i]` методом Brent (внутри —
     `f(t) = altitude(t) − h0`; допуск по времени `tol_seconds`,
     максимум `max_iter`); если Brent не сошёлся или вернул не конечное —
     `RiseSetError::NoConvergence`. События упорядочивать по времени;
     если в окне больше одного восхода или более одного захода (возможно
     для синтетического источника), вернуть `RiseSetError::MultipleCrossings`,
     чтобы не терять данные; один восход и один заход — нормальный случай.
   - если знаков не было: по `min/max` выборки:
     `min > h0` → `AlwaysAbove`; `max < h0` → `AlwaysBelow`; иначе
     (касание/узкий пик между узлами) → `NoCrossing` (или выполнить
     дополнительное исследование экстремумов; для MVP — `NoCrossing` с
     явной оговоркой, без ложного `AlwaysAbove/Below`). Для полярных
     случаев это даёт однозначный результат по выборке; если максимум/минимум
     близок к порогу — консервативно `NoCrossing`.
4. `Transit`: отдельный проход по `hour_angle(t)` в
   `find_meridional_transits`:
   - вычислять `H(t)` на той же сетке; нормализовать `sin H` и `cos H`
     (не разворачивать угол через разрывы); верхняя кульминация — корень
     `sin H = 0` при `cos H > 0`, нижняя — `sin H = 0` при `cos H < 0`;
     bracketing по смене знака `sin H` с проверкой `cos H` в концах;
     Brent по `sin H` (или по развёрнутому H в окрестности корня после
     определения ветви). Не подменять кульминацию максимумом высоты для
     движущихся тел: часовой угол — определение меридианного прохождения;
     при желании вызывающий может отдельно искать максимум высоты.
   - Заполнить `upper`/`lower` в `TransitSet` (`Option`),
     если в окне есть; иначе `None`. Здесь же применимы `max_iter/tol`;
     таймаут — `NoConvergence`.
5. Для Солнца/Луны/планет замыкание `altitude` должно на каждом вызове
   строить актуальное `ApparentPlace`/`ObservedPlace` (с EOP/эфемеридой на
   это время), а не использовать координаты, вычисленные один раз. Для
   звёзд можно использовать `Star::apparent` на каждом шаге. `h0` — чисто
   параметр задачи; библиотека не угадывает семантику «восход Солнца» —
   вызывающий сам задаёт `-0.8333°` и/или включает рефракцию.
6. Возврат времён — `Epoch<Tt>` (монотонная шкала, удобная для поиска);
   для UTC вызывающий делает `tt.to_tai()` и `to_utc(&leap)`. Никаких
   неявных преобразований UTC/системного времени.

`RiseSetError` (`#[non_exhaustive]`): `InvalidWindow`, `WindowTooLong`,
`InvalidOptions`, `NonFinite`, `Source`, `NoConvergence`,
`MultipleCrossings`.

---

## 6. Звёздный каталог `octant-stars` (MVP-тип и следующий шаг)

### 6.1. Границы

- **Не путать с `octant-catalog`** — это резолвер малых тел `OCTCAT1`
  (MPCORB/SBDB). Звёздный каталог — отдельный крейт **`octant-stars`**
  (альтернативное имя `octant-star-catalog`; в документе используется
  `octant-stars`). В MVP `octant-stars` содержит только `Star`,
  `CatalogEpoch`/конвертеры эпохи и валидацию; загрузчик, контейнерный
  парсер, `xtask`-конвертер и индексы — следующая фаза.
- В `octant-apparent` звёздный объект один — `Star`; пакетные операции
  (срезы `&[Star]`, выборки по каталогу) не входят в MVP. Никакой
  зависимости `octant-apparent` на `octant-data`/`octant-catalog`.

### 6.2. Формат будущего каталога

Рекомендуемый носитель — `OCTAUX1` v6 (`bank_kind = 4`, `aux_kind = 4`
«star catalog», служебная секция `service_id = 5`, `series_id = 5` по
`docs/container.md`/`docs/design/v6-small-bodies.md`), отдельный файл
fetch-only `stars.octant`/`hipparcos2.octant`/`gaia-subset.octant`.

SoA-колонки (фиксированный порядок, выравнивание 8/64, little-endian):

| # | Колонка | Тип | Единицы/смысл |
|---:|---|---|---|
| 0 | `source_id` | `u64` | HIP/GAIA source id; уникальный |
| 1 | `ra_rad` | `f64` | ICRS, `[0, 2π)` |
| 2 | `dec_rad` | `f64` | `[-π/2, π/2]` |
| 3 | `pm_ra_cosdec_rad_per_yr` | `f64` | `μ_α*` |
| 4 | `pm_dec_rad_per_yr` | `f64` | `μ_δ` |
| 5 | `parallax_arcsec` | `f64` | угл. сек |
| 6 | `radial_velocity_km_s` | `f64` | км/с, + удаление |
| 7 | `ref_epoch_jd_tdb` | `f64` | JD TDB (или отдельная колонка MJD/год; не терять точность эпохи — хранить `i64` день + `f64` секунда или `f64` JD с оговоркой) |
| 8 | `flags` | `u8` | бит 0 — есть RV; бит 1 — есть имя; бит 2 — Gaia/Hip; остальные нулевые |
| 9 | `mag`/фотометрия | `f32`/`f64` | опционально, вне MVP; не влиять на астрометрию |
| 10 | `name_off`/`name_len` | `u32`/`u16` | строковый пул UTF-8, без управляющих символов |

Индексы: `id` (сортировка по `source_id`), опционально угловой индекс
(HEALPix/RA-дерево) — в следующей фазе; парсер обязан проверить
сортировку/покрытие, дубликаты ID, границы строк, конечность всех `f64`,
диапазоны RA/Dec/PM/px/RV/эпохи, отсутствие перекрытий и ненулевого
padding. Лимиты: `row_count <= 50_000_000` (как для каталога v6; для
полного Gaia это требует подвыборки/внешнего индекса), строка ≤ 4 КиБ,
файл ≤ 16 ГиБ (численный лимит) или меньше; `Vec::with_capacity` по
счётчику из файла запрещён. Все проверки — как в
`docs/design/security-astronomy.md` §2.2/§2.4.

Парсер/загрузчик в MVP не реализуется; при появлении — только
`no_std`-парсер `from_bytes` + `std`-загрузчик с `Verify::Payload`, без
сети.

### 6.3. Источники и лицензии

- **Hipparcos-2** (van Leeuwen 2007): эпоха J1991.25, RA/Dec, `pmRA*`,
  `pmDE`, parallax, `RV` (если есть), `Hpmag`; поля каталога
  пересчитываются в `Star` явно (mas→rad, год→рад/год, `pmRA*` уже
  `μ_α*`). Лицензионный статус каталога неясен/требует проверки; не
  включать в git/`.crate`/`data/`/архив без явного решения.
- **Gaia** (DR2/DR3/EDR3): `source_id`, `ra`, `dec`, `parallax`,
  `pmra`, `pmdec`, `radial_velocity`, `ref_epoch` (J2016.0); Gaia `pmra`
  — это `μ_α*` (уточнить по документации релиза при конвертации), parallax
  в mas → arcsec. Данные Gaia имеют NC-ограничения (CC BY-NC 3.0 IGO /
  условия ESA; проверить актуальную лицензию релиза); **никогда** не
  коммитить, не класть в `data/`, `.crate` или релизный архив, не
  использовать как fuzz-семена. Только fetch-only скрипт с явным
  `--accept-license`, лимитами, SHA-256 и провенансом; тесты используют
  синтетические звёзды.
- Общие правила: каталог-контейнер — локальный производный артефакт
  пользователя; конвертер (`xtask stars convert`) пишет вне репозитория,
  проверяет результат парсером, сохраняет upstream SHA-256 и параметры
  лицензии; библиотека не ходит в сеть.

---

## 7. Верификация

### 7.1. Golden-векторы ERFA v2.0.1

Тесты — в `crates/octant-apparent/tests/golden_erfa.rs`,
`crates/octant-frames/...` (уже есть) и
`crates/octant-observer/tests/golden_erfa.rs`. Значения ниже дословно из
`src/t_erfa_c.c` ERFA v2.0.1; единицы — как в ERFA (радианы, AU, км/с,
угл. сек). Допуски — с запасом на portable-математику.

| Проверка | Вход | Ожидание | Допуск |
|---|---|---|---|
| `eraAb` | `pnat=[-0.76321968546737951, -0.60869453983060384, -0.21676408580639883]`, `v=[2.1044018893653786e-5, -8.9108923304429319e-5, -3.8633714797716569e-5]`, `s=0.99980921395708788`, `bm1=0.99999999506209258` | `ppr=[-0.7631631094219556269, -0.6087553082505590832, -0.2167926269368471279]` | `1e-12` на компоненту |
| `eraLd` | `bm=0.00028574`, `p=q=[-0.763276255, -0.608633767, -0.216735543]`, `e=[0.76700421, 0.605629598, 0.211937094]`, `em=8.91276983`, `dlim=3e-10` | `p1=[-0.7632762548968159627, -0.6086337670823762701, -0.2167355431320546947]` | `1e-12` |
| `eraLdsun` | `p=[-0.763276255, -0.608633767, -0.216735543]`, `e=[-0.973644023, -0.20925523, -0.0907169552]`, `em=0.999809214` | `p1=[-0.7632762580731413169, -0.6086337635262647900, -0.2167355419322321302]` | `1e-12` |
| `eraRefco` | `phpa=800`, `tc=10`, `rh=0.9`, `wl=0.4` | `refa=0.2264949956241415009e-3`, `refb=-0.2598658261729343970e-6` | `1e-15`/`1e-18` |
| `eraPmsafe` | `ra1=1.234`, `dec1=0.789`, `pmr1=1e-5` (`dRA/dt`), `pmd1=-2e-5`, `px1=1e-2`, `rv1=10`; `ep1=2400000.5+48348.5625`, `ep2=2400000.5+51544.5` | `ra2=1.234087484501017061`, `dec2=0.7888249982450468567`, `pmr2=0.9996457663586073988e-5`, `pmd2=-0.2000040085106754565e-4`, `px2=0.9999997295356830666e-2`, `rv2=10.38468380293920069`, status `0` | `1e-12`, `pmd2` `1e-16`, `rv2` `1e-10` |
| `eraStarpm` | `ra1=0.01686756`, `dec1=-1.093989828`, `pmr1=-1.78323516e-5`, `pmd1=2.336024047e-6`, `px1=0.74723`, `rv1=-21.6`; `ep1=2400000.5+50083.0`, `ep2=2400000.5+53736.0` | `ra2=0.01668919069414256149`, `dec2=-1.093966454217127897`, `pmr2=-0.1783662682153176524e-4`, `pmd2=0.2338092915983989595e-5`, `px2=0.7473533835317719243`, `rv2=-21.59905170476417175`, status `0` | `1e-13`, `pm` `1e-17`, `rv` `1e-11` |
| `eraAtco13` (при 2000A и совпадающей эфемериде) | `rc=2.71`, `dc=0.174`, `pr=1e-5`, `pd=5e-6`, `px=0.1`, `rv=55`; UTC JD `2456384.5+0.969254051`, `dut1=0.1550675`, `elong=-0.527800806`, `phi=-1.2345856`, `hm=2738`, `xp=2.47230737e-7`, `yp=1.82640464e-6`, `phpa=731`, `tc=12.8`, `rh=0.59`, `wl=0.55` | `aob=0.9251774485485515207e-1`, `zob=1.407661405256499357`, `hob=-0.9265154431529724692e-1`, `dob=0.1716626560072526200`, `rob=2.710260453504961012`, `eo=-0.003020548354802412839`, status `0` | `1e-12` (`eo` `1e-14`) |
| `eraAtio13` (CIRS→observed, без эфемериды Земли) | `ri=2.710121572969038991`, `di=0.1729371367218230438`; те же дата/погода/координаты/погода | `aob=0.9233952224895122499e-1`, `zob=1.407758704513549991`, `hob=-0.9247619879881698140e-1`, `dob=0.1717653435756234676`, `rob=2.710085107988480746`, status `0` | `1e-12` |

Замечания к golden:

- Полный промежуточный вектор `eraApco13` из `t_erfa_c` (поля `astrom.pmt`,
  `eb`, `eh`, `em`, `v`, `bm1`, `bpn`, `along`, `xpl`, `ypl`, `sphi`, `cphi`,
  `eral`, `refa`, `refb`) — дополнительный golden для `ObserverState`/
  `AstroParams`: он проверяет связку времени, EOP, WGS84, полярного
  движения и рефракции до вызова `Atciq`/`Atioq`.
- `eraAtco13` использует встроенную ERFA-модель Земли (`eraEpv00`), IAU
  2000A и UTC-вход; для воспроизведения в тесте `octant-apparent` нужен
  тестовый адаптер, подставляющий те же состояния Земли/Солнца (значения
  `ebpv`/`ehp`/`em`/`v`/`bm1` из `t_erfa_c` или отдельно вычисленные вне
  библиотеки) и `PnModel::Iau2006_2000A` под фичей `iau2000a`. Если
  2000A/эфемерида не совпадают — тест `Atco13` помечается `cfg(feature =
  "iau2000a")` и сравнивается через `Atio13`-часть; `Atio13` не зависит
  от эфемериды Земли и обязателен всегда.
- Для `Pmsafe`/`Starpm` единицы `pmr` — `dRA/dt`, не `μ_α*`; тест
  конвертирует `Star`-поля или вызывает низкоуровневый порт с явным
  `pmr`. Тест `Star` с `pm_ra_cosdec` обязан отдельно проверить
  `pmr = μ_α* / cosδ` на наклонном объекте и полюсную защиту.
- Дополнительно сверить `hub`/`LST`/`GAST` с уже существующими
  golden-тестами `octant-frames`; новые константы не вводить без ссылки
  на ERFA/тег.

### 7.2. EOP/leap, наблюдатель, горизонт, rise/set

- **Парсеры (синтетические фикстуры, не реальные данные IERS):**
  - `finals2000A`: строка с B-полями приоритетнее A; P-строка
    отклоняется по умолчанию; A-строка с `I` принимается; пустые `dX/dY`
    у всего ряда → `dx=dy=0`, `has_cip_offsets=false`; частичные CIP →
    `PartialCipOffsets`; неверные единицы (mas→rad) проверяются численно;
    скачок MJD назад/дубль/огромный разрыв/битая дата/NaN/короткая
    строка/нечисловой символ → соответствующие `EopError`; ровно
    `max_rows`/`max_bytes` — границы включительно/исключительно
    задокументированы.
  - `C04`: 0h строка принимается, `dX/dY` переводятся как arcsec (не
    mas!), `HH=12` → `UnsupportedSampling`; неверное число полей/NaN/
    выход за пределы — ошибка.
  - `leap-seconds.list`: 1972→10, 2017→37, перевод NTP→MJD, комментарии
    и `$`-строки; дубли/немонотонность/шаг не +1; пустая таблица;
    `tai-utc.dat`: 1961 drift, 1972 постоянная, 2017; при отложенной
    функции — `#[ignore]`/пометка в отчёте, не выдавать за реализованное.
  - Fuzz/property: произвольные байты и усечения не паникуют; ошибка
    детерминирована; `catch_unwind` в тестах; никаких аллокаций в
    `_into`-путях (проверка счетчиком/капасити или отдельным тестом).
- **Наблюдатель/EOP:** leap day 2016-12-31: `EopTable::at` непрерывен по
  `UT1−TAI`; `ObserverState::from_tai` на том же TAI внутри
  `23:59:60`/после скачка даёт непрерывный UT1; запрос вне покрытия
  EOP → `MissingEop`; без `EopTable` API не позволяет построить
  наблюдателя; `dX/dY` реально меняют CIRS-координату (тест с
  `dx/dy = 1 mas` даёт ожидаемый сдвиг ~1 mas); `xp/yp` меняют
  `Observed`/`observer_gcrs`; `Wdot=0` документировано.
- **Горизонт/рефракция:** `Atio13` golden; `observe` с `Refraction::None`
  и `Standard` при `z≈70°` совпадает с `Atio13` в допуске; перестановка
  ENU/азимута (N=0,E=90), зенит/надир, южное/северное полушарие,
  отрицательная долгота; `pressure=0` даёт нулевую рефракцию; `z` у
  горизонта → `RefractionDomain`; `Weather` вне домена → ошибка;
  свойство `az ∈ [0,2π)`, `alt = π/2−z`, конечность.
- **Rise/set/транзиты:**
  - тестовый оракул для неподвижной звезды: аналитические `H0`/восход/
    заход (проверка алгоритма, не реализации) на средних широтах;
  - полярные случаи: звезда всегда выше/ниже порога, `AlwaysAbove`/
    `AlwaysBelow`; касание/узкий пик — `NoCrossing`, без ложного события;
  - Солнце/Луна: `altitude(t)` — полная цепочка с меняющимся apparent
    местом; сравнение с независимым/эталонным расчётом (USNO/ERFA harness
    или Horizons), допуск по времени с учётом `h0` и рефракции;
  - границы окна (событие ровно на конце/чуть за концом), `WindowTooLong`,
    `NoConvergence` при искусственном источнике с разрывом, дубликат
    событий; детерминизм, отсутствие аллокаций.
- **Свойства/детерминизм:** все публичные вычислители на конечном входе
  дают конечный `Result` (никаких `NaN/Inf`); `Ab` сохраняет единичную
  норму в допуске; `Ld/Ldsun` при `dlim` не дают скачка; `Q`/`W`
  ортонормальны; `Star::propagate_to` roundtrip (туда-обратно) в допуске
  для малых PM; `Star` у полюса не делится на ноль; `C_AU_PER_DAY` и
  единицы проверены; результат не зависит от порядка вызовов/потоков;
  сборка `thumbv7em-none-eabihf` без default features, `forbid(unsafe)`
  проверен CI; `cargo package` не содержит `data/`/EOP/каталогов.
- **Fuzz-цели:** `eop_leap` (оба парсера + `EopTable::new`/`LeapTable::new`
  на результат), `star` (валидация/`pmsafe` на синтетике), `rise_set`
  (искусственные высоты с разрывами). Новые цели — в
  `fuzz/fuzz_targets/`, с синтетическими семенами; реальные IERS/Gaia/
  Hipparcos данные в корпус не коммитить.

### 7.3. Сверка с JPL Horizons

Horizons удобен как независимая проверка **после** golden ERFA, но это не
источник эталонных констант:

- Horizons может выдавать astrometric/apparent RA/Dec, топоцентрические
  az/el, airless/refracted; для сравнения нужно явно задать:
  сайт (координаты WGS84/высота), UTC-эпоху, референц-фрейм/эпоху
  (`ICRF/J2000` для astrometric, apparent of date — с оговоркой о модели),
  учитывать/не учитывать рефракцию (`APPARENT`/airless), а для тел —
  версию эфемериды Horizons.
- Horizons по умолчанию/в разных продуктах может использовать прецессию-
  нутацию IAU 1976/1980, другую модель Земли/EOP и другой набор
  leap seconds; наш MVP — IAU 2006 + 2000A/2000B и EOP вызывающего.
  Ожидаемые расхождения — порядка долей–единиц угловой секунды в
  apparent RA/Dec (зависит от эпохи и модели), у горизонта — минуты
  из-за рефракции; поэтому:
  - для **apparent RA/Dec** (без рефракции) разумный допуск сверки —
    ~1–2″ на современных эпохах (и больше при далёких эпохах/2000B),
    с обязательной фиксацией режима Horizons;
  - для **airless az/el** — ~0.05° вдали от горизонта (азимут у зенита
    неустойчив), с ростом допуска у горизонта;
  - для **refracted az/el** — только качественная/грубая сверка
    (десятки угловых секунд–минуты), поскольку модели рефракции разные;
  - для **rise/set** — допуск минуты (модели/эфемериды/порог `h0`),
    а не секунды; для звёзд при одинаковом `h0` и airless — жёстче
    (секунды).
- В CI Horizons не используется (нет сети); сверка — ручной скрипт/
  `#[ignore]`-тест с фиксированными сохранёнными строками ответа и
  провенансом, либо локальный тест, не входящий в `.crate`/git с
  реальными данными.

---

## 8. Этапность, владение файлами, риски и MVP

### 8.1. Этапы и задачи

| Этап | Задача | Файлы/модули | Владелец/зависимости |
|---|---|---|---|
| S0 (параллельно) | IAU 2006/2000A в `octant-frames` | `crates/octant-frames/src/**`, тесты | другой агент; не трогать в этой работе |
| S1 | `octant-stars`: `Star`, `CatalogEpoch`, ошибки, тесты | `crates/octant-stars/{Cargo.toml,src/lib.rs,src/star.rs}`, `tests/star.rs` | владелец A; зависит только от `octant-time` |
| S2 | `octant-apparent`: состояния, `ObserverState`, `Ab`/`Ld`/`Ldsun`, световое время, звёздная/планетная цепочка | `crates/octant-apparent/src/{lib.rs,error.rs,state.rs,observer.rs,relativity.rs,light.rs,star.rs,step.rs}`; `tests/golden_erfa.rs`, `tests/property.rs` | владелец B; зависит от S1; не трогает `octant-time`/`frames` (кроме feature-проброса) |
| S3 | `octant-observer`: EOP/leap-парсеры | `crates/octant-observer/src/eop/{mod.rs,finals.rs,c04.rs,leap.rs}`; `tests/eop_parsers.rs`, fuzz-цель | владелец C; зависит от S2 (крейт) и `octant-time`; работает с синтетическими фикстурами |
| S4 | `octant-observer`: погода/`Refco`/горизонт/`ObservedPlace` | `src/{weather.rs,refraction.rs,horizontal.rs}`; `tests/horizontal.rs` | владелец D (или C после S3); зависит от API S2/S3 |
| S5 | `octant-observer`: `find_rise_set`/`find_meridional_transits`, Brent | `src/rise_set.rs`; `tests/rise_set.rs` | владелец D; зависит только от S2/S4 API |
| S6 | Фасад, CI, скрипт, документация | `crates/octant/{Cargo.toml,src/lib.rs}`, `scripts/fetch-iers-eop.sh`, `docs/astronomy.md`/`architecture.md`/`licenses.md`/`NOTICE`, `.github/workflows/ci.yml`, `unsafe-audit`, `check-crate-contents.sh` | владелец E; последовательно после S1–S5 |
| S7 | Верификация/безопасность/факт-чекинг | проверка golden, fuzz, no_std, security-чек-лист | независимый ревьюер/тестировщик; после S1–S5 |

Параллелизация: S1 и S3 (парсер на синтетике) можно начинать после
фиксации контрактов §1–§2; S2 — после S1; S4/S5 — после публичного API S2;
S6 (общие `Cargo.toml`/`lib.rs`) — один владелец, чтобы не было конфликтов
записи. Потолок — 3–5 одновременных задач. Файлы `octant-time`/`frames` в
MVP не меняются; если для `pow10` решено расширять
`octant-time::__math`, это отдельная микрозадача с владельцем `octant-time`
и тестами, не смешиваемая с 2000A.

### 8.2. Риски и меры безопасности

| Риск | Мера |
|---|---|
| Паника/зависание парсера на недоверенном EOP/leap/каталоге | `get`/`split_at_checked`, `checked_*`, лимиты `max_bytes/max_rows/max_line/max_gap`, запрет индексации/`unwrap`; fuzz-цели; ошибки без `String` в no_std |
| Подмена/смешение `UT1−UTC` через leap second | Только `EopTable::at(tai, leap)` с интерполяцией `UT1−TAI` в TAI; тесты на 2016-12-31; запрет собственного интерполятора в парсере |
| Тихая экстраполяция/нулевые EOP | `MissingEop` вне покрытия; `ObserverState` требует `EopTable`; нули `dx/dy` только при явном `has_cip_offsets=false`; прогнозы по умолчанию отклоняются |
| Ошибка единиц (mas vs arcsec, км vs AU, год vs сутки) | Явные константы/конвертеры; отдельные тесты `finals` (mas) и `C04` (arcsec); `BarycentricState` только AU/AU/day; `Star` — радианы и юлианские годы; комментарии в API |
| NaN/Inf/домены (`sqrt`, `asin`, деление, `atan2(0,0)`) | Валидация всех входов/выходов; `is_finite` после каждой стадии; `|v|<1`, `s>0`, `em>0`, `dist>0`; `atan2(0,0)` → 0 только для зенита; типизированные ошибки |
| Несходимость/зацикливание светового времени, `pmsafe`, Brent | Жёсткие `max_iter`, проверка `tol`; ошибка `NoConvergence`; нет «последнего итерата»; лимит точек/окна rise-set; детерминированные ошибки |
| Двойной учёт аберрации/параллакса | Явные стадии; `Apparent` уже включает топоцентрическую аберрацию; `Observed` не вызывает `Ab`; тесты `Atio13`/`Atco13` |
| Некорректная точность у горизонта/полюса | `RefractionDomain` для z>87° (если не явный clamped-режим); полюсная защита `cosδ`; `pmsafe` предупреждения и 3D-ветка; документированные ограничения моделей |
| Лицензионное загрязнение Gaia/Hipparcos/MPC | Fetch-only вне git/`.crate`/`data/`; `octant-stars` без данных; скрипт с `--accept-license`; CI `check-crate-contents.sh` |
| Сеть/секреты в библиотеке | Нет HTTP/tokio/curl в крейтах; только `scripts/fetch-iers-eop.sh` с allowlist URL/TLS/лимитами; нет env-URL |
| Конфликты с параллельной веткой 2000A | `octant-frames` не редактируется в этой задаче; feature `iau2000a` только пробрасывается; golden `Atco13` gated feature |
| Разрастание API/зависимостей | Новые крейты без внешних зависимостей; `octant-stars` без `alloc`; каталог и 3D-звезда отложены; `mmap` не добавляется |

### 8.3. Рекомендуемый объём MVP на одну итерацию

**Рекомендуется сделать в одну итерацию:**

1. `octant-stars`: только тип `Star` (и `CatalogEpoch`/валидация) — без
   парсера, контейнера, индексов, загрузчика.
2. `octant-apparent`: `BarycentricState`/`GeometricState`/`EarthSunState`,
   `Site`/`ObserverState` (через `LeapTable`/`EopTable`/`earth_sun_at`),
   порты `Ab`, `Ld`, `Ldsun`, `Pmpx`, `Pmsafe`/`Starpm`/`Starpv`
   (последние — в объёме, нужном для звёзд), итерация светового времени
   для тел, `apparent_star`/`apparent_body` и стадии
   `Geometric`/`Astrometric`/`Apparent`.
3. `octant-observer`: `parse_finals2000a_into`/`parse_c04_into`/
   `parse_leap_seconds_into` (+ `EopFile`/`LeapFile` под `std`), `Weather`,
   `refco`/`Refraction`, `ObservedPlace`/горизонтальные координаты
   (CIRS→ITRS→ENU, `observe`), `find_rise_set`/`find_meridional_transits`
   с Brent.
4. Фасад: фичи `apparent`, `observer` (не default), проброс `iau2000a`;
   CI: no_std/thumbv7em, `forbid(unsafe)`, `check-crate-contents`,
   rustdoc; golden-тесты ERFA (обязательно `Ab/Ld/Ldsun/Refco/Pmsafe/
   Starpm/Atio13`; `Atco13` — под `iau2000a` + тестовый Earth adapter).
5. `scripts/fetch-iers-eop.sh` — если остаётся время; он не блокирует
   библиотечный MVP, но нужен для практического получения данных.
6. `Star`-каталог `OCTAUX1`/`octant-stars`-парсер, Gaia/Hipparcos
   конвертеры, 12h C04, планетные дефлекторы, топоцентрическая
   `TDB−TT`, 3D-exact звёздная ветка, `EopSample` с дробным временем —
   **не входят** в эту итерацию, только описаны как следующие шаги.

**Обоснование объёма.** Такой срез замыкает полный путь «EOP/leap →
наблюдатель → звёзды/тела → видимое место → az/alt → восход/заход» и
проверяется независимыми golden-векторами ERFA без необходимости
скачивать/парсить звёздный каталог или добавлять зависимости на
эфемеридные крейты. Парсеры EOP/leap и rise/set невелики и не требуют
внешних данных (синтетические фикстуры), а `OCTAUX1`/каталог звёзд —
самостоятельная фаза с лицензионными и объёмными ограничениями; её
исключение снижает риск срыва и сохраняет no_std/zero-alloc. Если
ресурсов на одну итерацию меньше, приоритет: `octant-apparent` (типы +
`ObserverState` + звёзды/тела + golden) → `octant-observer` (парсеры +
горизонтальные/рефракция) → `find_rise_set`; но `EopTable`/`LeapTable`
уже есть, поэтому парсеры — первый кандидат на сокращение только при
крайней нехватке времени (пользователь может передать готовые таблицы).

---

## 9. Ссылки и происхождение

- ERFA v2.0.1 (`liberfa/erfa`, тег `v2.0.1`, коммит
  `9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`): `ab.c`, `ld.c`,
  `ldsun.c`, `refco.c`, `pmsafe.c`, `starpm.c`, `starpv.c`, `pmpx.c`,
  `atciq.c`, `atioq.c`, `atco13.c`, `atio13.c`, `atoc13.c`, `atoi13.c`,
  `apco13.c`, `apco.c`, `apcs.c`, `pvtob.c`, `t_erfa_c.c`. Исходники ERFA
  не вендорятся в новые крейты; переносимые формулы сопровождаются
  атрибуцией BSD-3-Clause и `LICENSE-ERFA` (как в `octant-time`/
  `octant-frames`). Новые крейты, содержащие порты ERFA, должны иметь
  `LICENSE-ERFA` и заголовки с атрибуцией; `docs/licenses.md` и `NOTICE`
  обновляются отдельным изменением.
- IERS `finals2000A` (USNO `readme.finals2000A`), IERS EOP 20 C04
  (Paris Observatory), `leap-seconds.list` (NIST/IERS), `tai-utc.dat`
  (USNO) — только внешние/локальные данные, без распространения в
  репозитории/крейте.
- Существующие проектные документы: `docs/design/time-frames.md`,
  `docs/design/security-astronomy.md`, `docs/design/v6-small-bodies.md`,
  `docs/astronomy.md`, `docs/architecture.md`, `docs/container.md`,
  `docs/licenses.md`.
