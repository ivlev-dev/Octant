# Время и системы отсчёта: архитектура MVP `octant-time` и `octant-frames`

Статус: проектная спецификация первой итерации (ветка `feat-astronomy`).
Документ самодостаточен: реализатору не нужен доступ к истории обсуждения,
нужны только этот файл, вендоренные файлы ERFA и существующие соглашения
рабочего пространства Octant.

## 0. Цель, границы и краткие решения

**Цель.** Добавить в Octant два независимых от `std` крейта:

* `octant-time` — двухчастные эпохи, шкалы времени, календарь, таблицы
  leap seconds и EOP, переходы TAI/TT/TDB/TCG/TCB/UTC/UT1;
* `octant-frames` — матрицы и производные, маркеры систем отсчёта,
  прецессия/нутация, звёздное время, GCRS↔CIRS↔ITRS, WGS84.

**Не-цели MVP.** Сеть и загрузка EOP; парсинг `finals2000A`/C04 внутри
библиотеки; IAU 2000A (только API и feature-заготовка); видимые места
(aberration, light deflection, light-time, рефракция); топоцентрические
поправки TDB-TT; преобразования с переносом начала координат (барицентр ↔
геоцентр ↔ топоцентр); IERS-прогнозы после последней записи leap seconds.

**Ключевые решения.**

| Вопрос | Решение |
|---|---|
| Зависимости | `octant-time` → только `octant-core`; `octant-frames` → `octant-core` + `octant-time`; никаких `libm`/`std`/`alloc` и сторонних крейтов |
| `no_std` | Оба крейта безусловно `#![no_std]`, `#![forbid(unsafe_code)]`, без `alloc` |
| Математика | Внутренний детерминированный модуль `math` (sin/cos/sqrt/atan2/floor) без libm; `octant-frames` использует doc-hidden `octant_time::__math` |
| Шкалы `octant-core` | Не пытаться реализовать запечатанный `octant_core::Scale`; в `octant-time` собственный sealed-трейт `TimeScale` и свои маркеры, включая свой `Tdb` |
| Мост к `octant-core` | Только явные `Epoch<Tdb>::to_julian_date` / `from_julian_date`; однократный `JulianDate<Tdb>` теряет ~40 мкс около J2000 |
| Представление времени | `day: i64` (0 = 2000-01-01 00:00, MJD 51544) + `sec: f64` (0 ≤ sec < длины суток) |
| TDB−TT | Полная таблица ERFA `eraDtdb` (787 троек, 18 888 Б), геоцентрическая часть; усечённая USNO-модель не нужна |
| UTC | Встроенная таблица IERS (42 записи: 14 drift-записей 1960–1971 + 28 скачков 1972–2017); пользовательская `LeapTable` — срез |
| UT1 | Только через EOP; хранить/интерполировать `UT1−TAI`, а не `UT1−UTC`; никакой линейной интерполяции поперёк leap second |
| Модель прецессии/нутации MVP | IAU 2006 (P03, `eraPfw06`) + IAU 2000B (`eraNut00b`), классическая equinox-матрица `NPB`; CIRS/ITRS через X,Y,s и CIO |
| 2000A | Отдельный feature `iau2000a`; таблицы `eraNut00a` + `eraNut06a`; API `PnModel` уже имеет вариант |
| Математические константы | Малые формулы и коэффициенты портируются вручную с указанием функции/тега ERFA; большие таблицы только генерируются из вендоренного C |
| Вендоринг | `data/erfa/` — исходники ERFA v2.0.1 и `LICENSE` (BSD-3), не попадают в `.crate`; генератор `cargo xtask erfa gen/check` |
| Фасад `octant` | Новые фичи `time`, `frames`, `frames-iau2000a`, по умолчанию выключены; существующие default-фичи не менять |
| Производные | Аналитические для P03, нутации 2000B, `fw2m`, `R3(ERA)`, Q; `Wdot` и `sdot` в MVP нулевые с оценкой ошибки |

---

## 1. Крейты, зависимости и фичи

### 1.1. Граф и Cargo-конфигурация

```text
octant-core          (без изменений; без зависимостей)
   ├── octant-time     (только octant-core)
   │      └── octant-frames  (octant-core + octant-time)
   └── octant          (опционально оба крейта через фичи)
```

`crates/octant-time/Cargo.toml`:

```toml
[package]
name = "octant-time"
version = "0.1.0"
edition = "2024"
rust-version = "1.85"
license = "MIT OR Apache-2.0"
# description, keywords, categories — как у остальных крейтов

[dependencies]
octant-core = { path = "../octant-core", version = "0.1.0", default-features = false }

[features]
default = []
# Features нет: std/libm не нужны, публичный API одинаков во всех сборках.

[lints]
workspace = true
```

`crates/octant-frames/Cargo.toml`:

```toml
[package]
name = "octant-frames"
version = "0.1.0"
edition = "2024"
rust-version = "1.85"
license = "MIT OR Apache-2.0"

[dependencies]
octant-core = { path = "../octant-core", version = "0.1.0", default-features = false }
octant-time = { path = "../octant-time", version = "0.1.0", default-features = false }

[features]
default = []
# IAU 2006/2000A: добавляет таблицы Nut00a и вариант PnModel::Iau2006_2000A.
iau2000a = []
```

Оба `lib.rs`:

```rust
#![no_std]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
```

`alloc` не требуется: все таблицы статические, EOP и пользовательская
leap-таблица — заимствованные срезы, форматирование — через `core::fmt` в
буфер вызывающего. `std` не требуется: ошибки реализуют
`core::error::Error` (стабильно с Rust 1.81, при MSRV 1.85). Внешние
крейты в графе отсутствуют, поэтому `cargo-deny` и лицензионная матрица не
меняются.

### 1.2. Свой `TimeScale`, а не переиспользование `octant_core::Tdb`

В `octant-core` трейт `Scale` запечатан (`sealed::Sealed`), а `JulianDate<S>`
хранит один `f64` JD. Реализовать `octant_core::Scale` для новых марок
невозможно без изменения `octant-core`, а добавление `Tt/Tcg/...` в
`octant-core` размыло бы его контракт «одно число JD».

**Решение:** в `octant-time` ввести собственный запечатанный трейт
`TimeScale` и собственные zero-sized маркеры:

```rust
mod sealed { pub trait Sealed {} }

pub trait TimeScale: sealed::Sealed + Copy + 'static {
    /// Стабильное имя шкалы: "TAI", "TT", "TDB", "TCG", "TCB", "UTC", "UT1".
    const NAME: &'static str;
}

pub struct Tai;
pub struct Tt;
pub struct Tdb;
pub struct Tcg;
pub struct Tcb;
pub struct Utc;
pub struct Ut1;
```

Почему не `octant_core::Tdb` в качестве параметра `Epoch<Tdb>`:

1. `octant_core::Tdb` документирован как маркер `JulianDate` с точностью
   одного `f64`; его использование для двухчастной эпохи создаёт две
   несовместимые семантики одного типа и путаницу в документации.
2. Свой `Tdb` можно использовать только в `octant-time`-трейте; это не
   ломает `octant-core` и позволяет позже менять состав шкал без
   зависимости от запечатанного `Scale`.
3. Мост остаётся явным и узким: `Epoch<octant_time::Tdb>` ↔
   `JulianDate<octant_core::Tdb>`. В фасаде `octant` типы различаются
   путями: `octant::Tdb` (core) и `octant::time::Tdb` (epoch).

Мост (реализуется в `octant-time`, использует только публичный API
`octant-core`):

```rust
impl Epoch<Tdb> {
    /// Однократное преобразование в JulianDate<Tdb>.
    /// Точность: 1 f64 JD, около J2000 ULP ≈ 4.66e-10 сут ≈ 40.2 мкс.
    pub fn to_julian_date(self) -> Result<octant_core::JulianDate<octant_core::Tdb>, TimeError>;

    /// Обратное преобразование; не-finite JD -> TimeError::NonFinite.
    pub fn from_julian_date(jd: octant_core::JulianDate<octant_core::Tdb>)
        -> Result<Self, TimeError>;
}
```

`to_julian_date` возвращает `Ok` всегда для конечной эпохи в допустимом
диапазоне; `JulianDate::from_jd` повторно проверит конечность (или
сконструировать через `from_jd_unchecked`, так как эпоха уже конечна).
Обратное преобразование разбивает JD на целые сутки и долю до сложения,
чтобы не терять секунды; но информация, уже потерянная в одном `f64`,
конечно, не восстанавливается. Внутри вычислительных трактов (VSOP87 и
т.п.) использовать `Epoch<Tdb>` напрямую, не гонять его через
`JulianDate`.

### 1.3. Детерминированная математика без libm

`std`/`libm` запрещены в core-пути. В `octant-time/src/math.rs` (и
doc-hidden `pub mod __math` для `octant-frames`) реализуются:

```rust
pub(crate) fn sin(x: f64) -> f64;
pub(crate) fn cos(x: f64) -> f64;
pub(crate) fn sin_cos(x: f64) -> (f64, f64);
pub(crate) fn sqrt(x: f64) -> f64;
pub(crate) fn atan2(y: f64, x: f64) -> f64;
pub(crate) fn atan(x: f64) -> f64;
pub(crate) fn fmod(x: f64, y: f64) -> f64;
pub(crate) fn floor(x: f64) -> f64;
```

Doc-hidden фасад `__math` экспортирует те же `sin`/`cos`/`sin_cos`/
`sqrt`/`atan2`/`atan`/`fmod`/`floor` для `octant-frames` (не стабильный
публичный API).

Требования:

* только операции `+ - * /` и `to_bits/from_bits`/целочисленные cast;
  **не использовать `f64::mul_add`** (FMA различается по платформам и
  ломает побитовую детерминированность);
* `fmod` — точный остаток IEEE-754 с знаком `x`, бит-в-бит как C/musl
  `fmod`/_host `%`: частное не формируется в `f64`, поэтому субнормали и
  огромные отношения `|x|/|y|` сводятся без потери точности; `NaN` при
  `NaN`-операнде, `x = ±Inf` или `y = 0`; возвращает `x` при `y = ±Inf`;
  сохраняет знак `x` (включая `-0.0`) на точном делении;
* `sin`/`cos`/`sin_cos`: для `|x| <= 6.7e9` (рабочие аргументы `dtdb` до
  ~10^7 рад и аргументы `s06`/нутации после `fmod`) — точное пятичастное
  Cody–Waite сведение к `[-π/4, π/4]` с целочисленным квадрантом; для
  больших конечных `|x|` — Payne–Hanek по фиксированной 1152-битной
  аппроксимации `2/π` с 124 дробными битами, поэтому любой конечный
  аргумент даёт конечные `sin`/`cos`. Нефинитные входы документированы:
  `sin`/`cos` и пара `sin_cos` возвращают `NaN`;
* `sqrt`: начальное приближение по экспоненте `to_bits` + 5–6 итераций
  Ньютона (или эквивалент, не использующий `std`), `atan2`: сведение к
  `[0, π/4]` и полином `atan`;
* целевая и тестовая точность: `sin`/`cos` не хуже 4 ULP на рабочем
  диапазоне (±10^7 рад) и не хуже 16 ULP на крупных аргументах (проверено
  до `1e308`); `sqrt` ≤ 4 ULP, `atan2`/`atan` ≤ 10 ULP; `fmod` — побитовое
  совпадение с IEEE `%` на случайных конечных парах; golden-векторы ERFA
  дополняют допуски, не маскируя ошибки формул;
* `floor` и нормализация секунд — целочисленными cast и вычитанием, без
  вызова `std` и без циклов по величине аргумента.

`octant-frames` импортирует `octant_time::__math` (модуль помечен
`#[doc(hidden)]`, не является стабильным API). Дублирование кода в двух
крейтах не допускается: одна реализация, одна библиотека тестов.

### 1.4. Встраивание в фасад `octant`

Новые фичи **не добавляются в `default`**: существующий набор
`std, mmap, simd, vsop87*, elp2000, planetary, system, parallel` не
меняется, чтобы не увеличивать поверхность и не менять поведение
пользователей без явного запроса.

`crates/octant/Cargo.toml` (добавить к существующим зависимостям/фичам):

```toml
[dependencies]
octant-time = { path = "../octant-time", version = "0.1.0", default-features = false, optional = true }
octant-frames = { path = "../octant-frames", version = "0.1.0", default-features = false, optional = true }

[features]
# Время (без 2000A); фича не включает std и не меняет default.
time = ["dep:octant-time"]
# Системы отсчёта зависят от времени.
frames = ["time", "dep:octant-frames"]
# Этап 2: таблицы IAU 2006/2000A (большие таблицы, off by default).
frames-iau2000a = ["frames", "octant-frames/iau2000a"]
```

`crates/octant/src/lib.rs`:

```rust
#[cfg(feature = "time")]
pub use octant_time as time;
#[cfg(feature = "frames")]
pub use octant_frames as frames;
```

`std`, `libm`, `force-scalar`, `simd` в `octant` не пробрасываются в
`octant-time`/`octant-frames`: у них нет таких фич и нет кода, зависящего
от платформенной математики. Корневой `octant::Tdb` остаётся маркером
`octant-core`; маркер эпохи доступен как `octant::time::Tdb`. В
`workspace.dependencies` корневого `Cargo.toml` добавить
`octant-time`/`octant-frames` с `version = "0.1.0"` для единообразия
(публикация/патчи путей как у остальных крейтов).

---

## 2. Время: `octant-time`

### 2.1. Представление `Epoch<S>`

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Epoch<S: TimeScale> {
    day: i64,
    sec: f64,
    _scale: core::marker::PhantomData<fn() -> S>,
}
```

**Начало суток.** `day = 0`, `sec = 0` — это 2000-01-01 00:00:00 в
номинальном календаре данной шкалы, то есть MJD 51544, JD 2451544.5.
J2000.0 (2000-01-01 12:00:00) — это `day = 0, sec = 43200.0`; для TT/TDB
это JD 2451545.0.

```text
JD(epoch) = 2451544.5 + day + sec / 86400.0
```

`day` — целое число суток от MJD 51544 (не от полудня J2000), поэтому
границы гражданских суток и leap second совпадают с началом/концом
`day`, а не с полуднем.

**Диапазон.** Проверяемые конструкторы и календарь поддерживают годы
`MIN_YEAR = -4799` … `MAX_YEAR = 9999` (астрономическая нумерация: год 0
= 1 до н. э.), что соответствует `day ∈ [MIN_DAY, MAX_DAY]`:

```text
MIN_DAY = -2_483_283   // -4799-01-01 (MJD -2_431_739)
MAX_DAY =  2_921_939   //  9999-12-31 (MJD  2_973_483)
```

Для представления `i64` шире, но все публичные конструкторы/операции
проверяют диапазон и возвращают `TimeError::OutOfRange`. Вне этого
диапазона точность моделей и календарных алгоритмов не гарантируется.

**Инвариант нормализации:**

* `sec` всегда конечен;
* для шкал с фиксированной длиной суток (`Tai`, `Tt`, `Tdb`, `Tcg`, `Tcb`,
  `Ut1`): `0.0 <= sec < 86400.0`; `-0.0` нормализуется в `+0.0`;
* для `Utc`: `0.0 <= sec < 86400.0` в обычные сутки и
  `0.0 <= sec < 86401.0` в сутки с положительным leap second; значение
  ровно `86401.0` переносится в следующие сутки (`day + 1, sec = 0`);
  допустимость `sec >= 86400.0` проверяется по `LeapTable` (см. 2.5);
* равномерная нормализация ограничивает перенос (`|carry| <= 1e12` или
  максимум один шаг суток после разложения) и проверяет итоговый `day` в
  `[MIN_DAY, MAX_DAY]`; не-конечные `day`/`sec` и выход за диапазон или
  переполнение при `checked_add` → `TimeError::NonFinite`/`OutOfRange` без
  циклов по величине аргумента;
* внутренняя нормализация без проверок (`normalize_parts_unchecked`,
  используемая после валидации, например в `Eop::ut1_at`) тотальна и
  бесциклова: на экстремальных конечных `sec` она насыщает `day`, но
  возвращает конечные секунды в `[0, 86400)`.

Точность: `sec` около 86400 имеет ULP ~1.5e-11 с (субнаносекунда);
целый `day` не размывает секунды. При переходе через сутки секунды
переносятся целым числом суток, без накопления ошибки в `day`.

### 2.2. Базовый API и арифметика

```rust
/// Длительность: значение = sec + frac, 0 <= frac < 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeDelta {
    sec: i64,
    frac: f64,
}

impl TimeDelta {
    pub const ZERO: Self;
    pub fn from_seconds(seconds: f64) -> Result<Self, TimeError>;
    pub fn to_seconds(self) -> f64;
    pub fn checked_add(self, other: Self) -> Result<Self, TimeError>;
    pub fn checked_sub(self, other: Self) -> Result<Self, TimeError>;
    pub fn neg(self) -> Self;
}
```

`TimeDelta` хранит целые секунды и дробную часть отдельно, чтобы
прибавление длительности в годах не теряло секунды; для отрицательных
значений каноническая запись — `sec = floor(value)`, `frac = value - sec`
(например, −0.25 с = `sec = -1, frac = 0.75`). Конструктор проверяет
конечность и диапазон.

Для шкал с фиксированной длиной суток (`UniformScale: TimeScale` —
sealed-трейт, реализованный для `Tai`, `Tt`, `Tdb`, `Tcg`, `Tcb`, `Ut1`):

```rust
impl<S: UniformScale> Epoch<S> {
    /// Нормализует (day, sec) по 86400; проверяет диапазон и конечность.
    pub fn new(day: i64, sec: f64) -> Result<Self, TimeError>;
    pub fn from_parts(day: i64, sec: f64) -> Result<Self, TimeError>;

    /// Двухчастный JD в форме ERFA: d1 = 2451544.5 + day, d2 = sec / 86400.
    pub fn jd_parts(self) -> (f64, f64);
    /// Принимает произвольное разбиение ERFA (d1, d2); доли обеих частей
    /// разделяются до целочисленного сложения, чтобы не терять секунды.
    pub fn from_jd_parts(d1: f64, d2: f64) -> Result<Self, TimeError>;
    /// Удобное, но теряющее точность представление (не для вычислений).
    pub fn to_jd_f64(self) -> f64;

    pub fn julian_centuries(self) -> f64; // (JD - 2451545.0) / 36525
    pub fn julian_millennia(self) -> f64; // (JD - 2451545.0) / 365250

    pub fn checked_add(self, dt: TimeDelta) -> Result<Self, TimeError>;
    pub fn checked_sub(self, dt: TimeDelta) -> Result<Self, TimeError>;
    pub fn difference(self, earlier: Self) -> Result<TimeDelta, TimeError>;
}

impl<S: TimeScale> Epoch<S> {
    pub fn day(self) -> i64;
    pub fn seconds_of_day(self) -> f64;
    pub fn scale_name(self) -> &'static str { S::NAME }
}
```

Публичные конструкторы не паникуют на экстремальных значениях: не-конечные
`sec`/`mjd`/`d1`/`d2` (или `TimeDelta::from_seconds`) → `NonFinite`;
перенос за `[MIN_DAY, MAX_DAY]`, `|mjd| > 1e12` или `|d1−2451544.5| > 1e15`/
`|d2| > 1e15` → `OutOfRange`. `from_jd_parts` разделяет дробные части обеих
компонент и переносит секунды до целочисленного сложения; внутренняя
`normalize_uniform` не зацикливается на больших `sec`.

Для `Utc` методы `checked_add_utc`/`checked_sub_utc`/`difference_utc`
определены в специализированном `impl Epoch<Utc>` и требуют `&LeapTable`;
они работают в физических SI секундах через TAI (`utc -> tai`, сложение,
`tai -> utc`), поэтому прибавление 1 с к `2016-12-31T23:59:59` даёт
`2016-12-31T23:59:60`, а не перескакивает сразу на 1 января. Календарная
арифметика «плюс один день» делается через календарь, а не через
`TimeDelta`.

`Epoch::<Utc>::jd_parts()`/`from_jd_parts(..., &LeapTable)` используют
номинальные сутки 86 400 с и поэтому необратимы внутри `23:59:60`:
`2016-12-31T23:59:60.5` и `2017-01-01T00:00:00.5` дают одинаковые
`(d1, d2)`, и `from_jd_parts` восстановит вторую метку. Для сохранения
leap-метки используйте `Epoch::<Utc>::new` или `Epoch::<Utc>::from_civil`;
это зафиксировано в rustdoc и тесте
`utc_jd_parts_are_not_invertible_inside_a_leap_second`.

`Epoch::<S>::J2000` (для всех марок) — `day = 0, sec = 43200.0`
(номинальный полдень 2000-01-01 в данной шкале); для `Utc` это не
физический TAI-полдень, а гражданская метка, поэтому для UTC лучше
пользоваться календарными конструкторами.

### 2.3. Календарь и ISO 8601

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calendar {
    Gregorian, // пролептический григорианский
    Julian,    // пролептический юлианский
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilDate {
    pub year: i32,  // астрономический год, 0 = 1 до н.э.
    pub month: u8,  // 1..=12
    pub day: u8,    // 1..=31
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CivilDateTime {
    pub date: CivilDate,
    pub hour: u8,   // 0..=23
    pub minute: u8, // 0..=59
    pub second: f64, // [0, 60) обычно; [0, 60] на leap second UTC
}

pub fn ymd_to_mjd(cal: Calendar, y: i32, m: u8, d: u8) -> Result<i64, TimeError>;
pub fn mjd_to_ymd(cal: Calendar, mjd: i64) -> Result<CivilDate, TimeError>;
pub fn days_in_month(cal: Calendar, y: i32, m: u8) -> Result<u8, TimeError>;
```

* Григорианское правило: год високосный при `y % 4 == 0 && (y % 100 != 0
  || y % 400 == 0)`; юлианское — `y % 4 == 0`.
* Используется астрономическая нумерация лет (год 0 существует). Для
  отрицательных лет форматирование ISO использует знак и минимум 4
  цифры; для MVP достаточно поддержки `-4799..=9999`.
* Историческая реформа 1582 года **не** применяется автоматически:
  вызывающий выбирает `Calendar::Julian` или `Calendar::Gregorian`
  явно; переход 1582-10-04 (юлианский) → 1582-10-15 (григорианский)
  можно сделать вручную. Константа `GREGORIAN_REFORM_MJD = -100840`
  (1582-10-15) может быть экспортирована для справки.
* `mjd` в календарных функциях — стандартный MJD (0 = 1858-11-17).
  Связь с `Epoch`: `mjd = 51544 + day` плюс доля `sec/86400`.

**ISO 8601 (минимально).** Поддерживается только расширенный формат без
часовых поясов, с необязательным `Z` и дробной частью секунды:

```text
YYYY-MM-DDTHH:MM:SS[.дробь][Z]
YYYY-MM-DD HH:MM:SS[.дробь]
```

Парсер возвращает `CivilDateTime` и флаг наличия `Z`; смещения вида
`+03:00`, недельные даты, юлианские обозначения и `24:00` отклоняются
(`InvalidFormat`). Для UTC дополнительно разрешено `SS = 60` (и
`60.xxx`) только если день является leap day по переданной `LeapTable`.

```rust
pub fn parse_iso8601(s: &str) -> Result<(CivilDateTime, bool), TimeError>;

impl Epoch<Utc> {
    pub fn parse_utc_iso8601(s: &str, leap: &LeapTable) -> Result<Self, TimeError>;
    /// Пишет в буфер вызывающего; возвращает длину. Без alloc.
    pub fn format_utc_iso8601(
        self, leap: &LeapTable, frac_digits: u8, out: &mut [u8],
    ) -> Result<usize, TimeError>;
}
```

Для равномерных шкал (TT/TDB/...) предоставляется `Display` для
`CivilDateTime` и аналогичный `format_iso8601`; для UTC `Display` без
таблицы не реализуется, чтобы не было скрытой зависимости от встроенной
таблицы. `frac_digits` в MVP ограничивается `0..=9`; округление
выполняется с переносом в следующую секунду/сутки/leap second (как в
ERFA `d2dtf`), чтобы не напечатать `60.000` на обычном дне.

### 2.4. Шкалы и преобразования

Константы (значения ERFA/SOFA, радианы/секунды):

```rust
pub const DAS2R: f64 = 4.848136811095359935899141e-6;
pub const D2PI: f64 = 6.283185307179586476925287;
pub const TTMTAI: f64 = 32.184;           // TT - TAI, s
pub const ELG: f64 = 6.969290134e-10;    // L_G
pub const ELB: f64 = 1.550519768e-8;     // L_B
pub const TDB0: f64 = -6.55e-5;          // s
```

#### TAI ↔ TT

```rust
impl Epoch<Tai> { pub fn to_tt(self) -> Epoch<Tt>; }
impl Epoch<Tt>  { pub fn to_tai(self) -> Epoch<Tai>; }
```

`TT = TAI + 32.184 с`, `TAI = TT − 32.184 с` (перенос через сутки
нормализацией). Это точные определения, ошибок нет.

#### TT ↔ TDB (полная модель ERFA)

Выбрана **полная** геоцентрическая модель Fairhead–Bretagnon + поправка
масс JPL из ERFA `eraDtdb`:

```text
TDB − TT = wf(t) + wj(t),   t = (JD_TT − 2451545.0) / 365250
```

где `t` — юлианские тысячелетия от J2000, а `wf` — сумма 787 троек
`(amp_s, freq_rad_per_millennium, phase_rad)` с группировкой по степеням
`t`:

```text
w0 = Σ_{j=473..0}   amp_j * sin(freq_j * t + phase_j)   // T^0
w1 = Σ_{j=678..474} amp_j * sin(...)                    // T^1
w2 = Σ_{j=763..679} amp_j * sin(...)                    // T^2
w3 = Σ_{j=783..764} amp_j * sin(...)                    // T^3
w4 = Σ_{j=786..784} amp_j * sin(...)                    // T^4
wf = t * (t * (t * (t * w4 + w3) + w2) + w1) + w0
```

Поправка на массы JPL (входит в ERFA `dtdb.c`):

```text
wj = 0.00065e-6 * sin(6069.776754 * t + 4.021194)
   + 0.00033e-6 * sin( 213.299095 * t + 5.543132)
   - 0.00196e-6 * sin(6208.294251 * t + 5.696701)
   - 0.00173e-6 * sin(  74.781599 * t + 2.435900)
   + 0.03638e-6 * t * t
```

(все амплитуды в секундах; порядок суммирования в генераторе и
реализации — как в ERFA: от больших индексов к меньшим, чтобы сохранить
воспроизводимость на уровне допусков). Геоцентрическая часть использует
`u = v = 0`, поэтому топоцентрические члены Мойера/Мюррея (`wt`) равны
нулю и UT1/долгота не требуются. Топоцентрическая часть — отдельный
второй этап (`tdb_minus_tt_topo(tt, ut1, elong, u_km, v_km)`).

```rust
pub fn tdb_minus_tt_geocentric(tt: Epoch<Tt>) -> f64; // секунды
impl Epoch<Tt>  { pub fn to_tdb(self) -> Epoch<Tdb>; }
impl Epoch<Tdb> { pub fn to_tt(self) -> Epoch<Tt>; }
```

Соглашение: `tt.to_tdb()` вычисляет `Δ = dtdb_geocentric(tt)` и
прибавляет `Δ`; `tdb.to_tt()` вычисляет `Δ = dtdb_geocentric(tdb)` и
вычитает. Это соответствует `eraTttdb`/`eraTdbtt` с `dtr = eraDtdb(...)`
(ERFA разрешает использовать TT вместо TDB в аргументе `eraDtdb` с
пренебрежимо малой ошибкой). Итерации не нужны: ошибка обращения
`~Δ' * Δ < 0.1 нс`; в тестах roundtrip допуск 1 нс. Заявленная точность
модели: **±3 нс в 1950–2050** относительно численных эфемерид JPL DE405
(по документации ERFA); вне этого интервала — формально работает, но
точность не гарантируется.

Усечённая 7-членная USNO-модель в MVP не реализуется: она даёт ошибку
порядка 10–30 мкс, а полная таблица занимает всего 787 × 3 × 8 =
**18 888 Б** и не требует ветвления кода.

#### TCG ↔ TT

С точностью до членов порядка `L_G²` (ERFA использует точные формы):

```text
elgg = ELG / (1 − ELG)
JD_ref = 2443144.5003725  // 1977-01-01 00:00:32.184 TT
TCG − TT = elgg * (JD_TT − JD_ref)   [сутки]
TT  − TCG = ELG  * (JD_TCG − JD_ref) [сутки]  (обратное)
```

В координатах `Epoch` удобно считать `days_since_ref = (day + 8400) +
(sec − 32.184)/86400` (проверка: `day = -8400`, `sec = 32.184` даёт 0;
это 1977-01-01 00:00:32.184 TT, то есть 1977-01-01 00:00:00 TAI +
32.184 с). Прибавлять смещение к `sec`, затем нормализовать.

```rust
impl Epoch<Tt>  { pub fn to_tcg(self) -> Epoch<Tcg>; }
impl Epoch<Tcg> { pub fn to_tt(self) -> Epoch<Tt>; }
```

#### TDB ↔ TCB

Константы `ELB`, `TDB0`; `JD_ref` тот же:

```text
TDB = TCB + TDB0/86400 − ELB * (TCB − JD_ref)          [сутки]
TCB − JD_ref = (TDB − JD_ref − TDB0/86400) / (1 − ELB) [сутки]
```

Первое равенство — точная форма `eraTcbtdb`; второе — алгебраически
эквивалентная форма `eraTdbtcb` (ERFA считает через `elbb =
ELB/(1−ELB)`; результат совпадает). TCG и TCB не преобразуются напрямую
без TT/TDB: `TCG -> TT -> TDB -> TCB` и обратно.

```rust
impl Epoch<Tdb> { pub fn to_tcb(self) -> Epoch<Tcb>; }
impl Epoch<Tcb> { pub fn to_tdb(self) -> Epoch<Tdb>; }
```

#### UTC ↔ TAI и `LeapTable`

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeapEntry {
    /// День вступления в силу (MJD, 0h UTC), начиная с которого
    /// применяется эта запись.
    pub mjd: i64,
    /// Опорный MJD для offset_at_ref (для пострисок совпадает с mjd).
    pub ref_mjd: i64,
    /// TAI − UTC на опорном MJD, секунды (ERFA `delat`).
    pub offset_at_ref: f64,
    /// Скорость изменения, с/сутки; 0 начиная с 1972-01-01.
    pub rate_per_day: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct LeapTable<'a> {
    entries: &'a [LeapEntry],
    id: &'a str, // версия/идентификатор, например "IERS-Bulletin-C-2017"
}

impl LeapTable<'static> {
    /// Встроенная таблица Octant (ERFA v2.0.1 `dat.c`):
    /// 14 drift-записей 1960–1971 + 28 скачков 1972–2017.
    pub const fn iers() -> Self;
}
impl<'a> LeapTable<'a> {
    pub fn new(entries: &'a [LeapEntry], id: &'a str) -> Result<Self, TimeError>;
    pub fn id(&self) -> &'a str;
    pub fn is_leap_day(&self, utc_day: i64) -> bool;
    pub fn day_length(&self, utc_day: i64) -> f64; // 86400 или 86401
    /// Скорость TAI−UTC для дня d, с/сутки (0 после 1972-01-01).
    pub fn rate_per_day(&self, utc_day: i64) -> Result<f64, TimeError>;
    pub fn tai_minus_utc(&self, utc_day: i64, sec: f64) -> Result<f64, TimeError>;
}
```

`utc_day` здесь — `day` из `Epoch` (MJD − 51544), `sec` — секунды от
полуночи (номинальные UTC, для drift-эпохи до 1972 допустимы дробные).
Абсолютный `mjd_query = 51544 + utc_day + sec/86400`. Выбирается
последняя запись с `mjd <= 51544 + utc_day` (сравнение по дню, не по
`mjd_query`, чтобы скачок в 0h применялся в тот же день); значение:

```text
TAI−UTC = offset_at_ref + (mjd_query − ref_mjd) * rate_per_day
```

Для пострисочных записей `rate_per_day = 0`, `ref_mjd = mjd`,
`offset_at_ref` — новое значение TAI−UTC. Для 1960–1971 генератор
переносит пары `(drift_ref_mjd, rate)` из ERFA `dat.c` и `delat`; формула
точно воспроизводит `eraDat`, включая, например,
`TAI−UTC(1960-01-01) = 0.943482` (не 1.417818 — в ERFA `delat` задан на
опорном MJD 37300, то есть на 1961-01-01). Публичные таблицы:

* 1972-01-01 … 2017-01-01: 28 значений TAI−UTC = 10 … 37 (каждое
  эффективное число с 0h; конкретные даты: 1972-01-01=10, 1972-07-01=11,
  1973-01-01=12, 1974-01-01=13, 1975-01-01=14, 1976-01-01=15,
  1977-01-01=16, 1978-01-01=17, 1979-01-01=18, 1980-01-01=19,
  1981-07-01=20, 1982-07-01=21, 1983-07-01=22, 1985-07-01=23,
  1988-01-01=24, 1990-01-01=25, 1991-01-01=26, 1992-07-01=27,
  1993-07-01=28, 1994-07-01=29, 1996-01-01=30, 1997-07-01=31,
  1999-01-01=32, 2006-01-01=33, 2009-01-01=34, 2012-07-01=35,
  2015-07-01=36, 2017-01-01=37);
* 14 drift-записей 1960-01-01 … 1968-02-01 — дословно из ERFA `dat.c`
  (таблица генерируется, не набирается вручную);
* до 1960-01-01 UTC не определён: всегда `LeapSecondUnknown` (не
  `OutOfRange`: так вызывающий отличает отсутствие UTC-эпохи от выхода
  за диапазон календарных дат);
* после последней записи (2017-01-01) используется последнее значение 37
  без дополнительных скачков (политика «future unknown = no leap seconds
  yet»). Для попытки сконструировать `23:59:60` в будущем без записи
  таблицы — `LeapSecondUnknown`.

`LeapTable::new` принимает пользовательские записи (включая будущие) и
проверяет: непустые `entries`/`id`; `mjd` и `ref_mjd` в диапазоне эпох
`[MJD_DAY_ZERO + MIN_DAY, MJD_DAY_ZERO + MAX_DAY]`; строго возрастающий
`mjd` (дубли отклоняются); конечность `offset_at_ref`/`rate_per_day`;
`|offset_at_ref| <= 100` с и `|rate_per_day| <= 1` с/сутки; для соседних
записей с `rate_per_day == 0` смещение обязано расти ровно на `+1` с
(отрицательные и неединичные leap seconds отклоняются явно). Любое
нарушение — `InvalidTable`. Историческую корректность значений сверх этих
пределов библиотека не проверяет. Арифметика `TAI -> UTC` ограничена 8
итерациями и проверяет конечность знаменателя `1 + rate/86400 > 0.5` и
промежуточных значений.

Преобразования (реализуются как методы `Epoch<Utc>`/`Epoch<Tai>` и/или
свободные функции; методы вызывают таблицу явно):

```rust
impl Epoch<Utc> {
    pub fn to_tai(self, leap: &LeapTable) -> Result<Epoch<Tai>, TimeError>;
    pub fn checked_add_utc(self, dt: TimeDelta, leap: &LeapTable) -> Result<Self, TimeError>;
    pub fn checked_sub_utc(self, dt: TimeDelta, leap: &LeapTable) -> Result<Self, TimeError>;
    pub fn difference_utc(self, earlier: Self, leap: &LeapTable) -> Result<TimeDelta, TimeError>;
}
impl Epoch<Tai> {
    pub fn to_utc(self, leap: &LeapTable) -> Result<Epoch<Utc>, TimeError>;
}
```

**UTC → TAI.** Для `Utc(day=d, sec=s)` возьмём запись таблицы для дня
`d`: `δ0 = tai_minus_utc(d, 0.0)` и `r = rate_per_day(d)` (с/сутки; для
пострисочных записей `r = 0`). ERFA моделирует до-1972 drift как
изменение темпа UTC, поэтому

```text
TAI = (day=d, sec = δ0 + s * (1 + r / 86400))
```

с обычной нормализацией по 86400 (при `r=0` это прежняя формула
`δ0 + s`). На leap day `s` может быть `[86400,86401)`; `sec = 86401`
нормализуется в следующие сутки. Пример: `2016-12-31 23:59:60.5 UTC`
(`r=0`, `δ0=36`) → TAI `2017-01-01 00:00:36.5` (до перехода на смещение
37 в следующие UTC-сутки). Для 1960–1971 это воспроизводит `eraUtctai`
(там `dlod = rate`, `fd *= 1 + dlod/86400`).

**TAI → UTC.** Ищем `utc_day` и `s` из условия
`TAI = (utc_day, δ0(utc_day) + s*(1 + r(utc_day)/86400))` и
`0 <= s < day_length(utc_day)`. Алгоритм: начать с `d = tai.day()`,
вычислить `s`, затем сдвигать `d` на `-1`/`+1`, пока `s < 0` или
`s >= day_length(d)` (обычно ≤ 2–3 итерации). Для дня `d` с `r != 0`
`δ` зависит от `s`; использовать обратную формулу
`s = (tai_seconds - δ0) / (1 + r/86400)` (или эквивалентную
фиксированную итерацию `s = tai_seconds - δ(d, s)`, сходящуюся за 2–3
раза). На границе leap second:
`2016-12-31 23:59:59 UTC` = TAI `2017-01-01 00:00:35`, `23:59:60` = TAI
`00:00:36`, `2017-01-01 00:00:00 UTC` = TAI `00:00:37`. Это обязательно
проверить тестами с обеих сторон.

#### UT1, EOP и непрерывность

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EarthOrientation {
    pub xp: f64, // рад
    pub yp: f64, // рад
    pub dx: f64, // рад, CIP dX (IERS), 0 если нет
    pub dy: f64, // рад, CIP dY (IERS), 0 если нет
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eop {
    ut1_minus_tai: f64, // секунды; приватное поле
    orientation: EarthOrientation, // приватное поле
}

impl Eop {
    /// Валидирует значение: не-конечные поля → `NonFinite`; |UT1−TAI| > 1000 с,
    /// |xp|,|yp| > 1″ или |dx|,|dy| > 100 mas → `OutOfRange`.
    pub fn new(ut1_minus_tai: f64, orientation: EarthOrientation)
        -> Result<Self, TimeError>;
    /// `UT1−TAI` в секундах.
    pub fn ut1_minus_tai(self) -> f64;
    /// Полярное движение и поправки CIP (`EarthOrientation`).
    pub fn orientation(self) -> EarthOrientation;
    /// UT1 = TAI + ut1_minus_tai (одно сложение секунд, без leap-таблицы).
    /// Безопасная бесцикловая нормализация; для значений из `EopTable::at`
    /// результат всегда конечен.
    pub fn ut1_at(self, tai: Epoch<Tai>) -> Epoch<Ut1>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EopSample {
    /// Гражданские сутки UTC (MJD, 0h), к которым относится значение.
    pub mjd_utc: i64,
    /// IERS UT1−UTC на 0h UTC, секунды. На leap day скачет на +1 с
    /// (TAI−UTC растёт на 1 с, а UT1−TAI непрерывна).
    pub ut1_minus_utc: f64,
    pub xp: f64, // рад (IERS arcsec * DAS2R)
    pub yp: f64,
    pub dx: f64, // рад (0, если таблица без CIP-поправок)
    pub dy: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct EopTable<'a> {
    samples: &'a [EopSample],
    id: &'a str, // например "finals2000A-2026-12-20"
}
```

`EopTable::new(samples, id)` проверяет: непустые `samples`/`id`; даты
`samples[i].mjd_utc` в диапазоне эпох `[MJD_DAY_ZERO + MIN_DAY,
MJD_DAY_ZERO + MAX_DAY]` и строго возрастают (дубли/перестановки
отклоняются); конечность всех значений и физические пределы:
`|UT1−UTC| <= 2` с, `|xp|,|yp| <= 1″` (в радианах `<= DAS2R`),
`|dx|,|dy| <= 100 mas` (`<= 0.1·DAS2R`). Границы включительны; любое
нарушение — `InvalidTable`. Те же пределы ориентации действуют в
`Eop::new` (там `|UT1−TAI| <= 1000` с). Память не выделяется. Встроенной
таблицы EOP в MVP нет (IERS-данные меняются и загружаются отдельно, вне
библиотеки); всегда используется срез вызывающего.

Ключевое требование: **интерполировать только `UT1−TAI`.** Для каждого
сэмпла на 0h UTC с `δ = leap.tai_minus_utc(day, 0)`:

```text
tai_sample  = mjd_utc + δ/86400          (в шкале TAI, в сутках)
ut1mta_sample = ut1_minus_utc − δ        (секунды)
```

Тогда на leap day `ut1_minus_utc` растёт на 1 с (UTC «отстаёт» на
добавленную секунду), `δ = TAI−UTC` тоже растёт на 1 с, а
`ut1_minus_tai` остаётся непрерывной. Интерполяция линейная по времени
TAI между соседними сэмплами для `ut1_minus_tai`, `xp`, `yp`, `dx`, `dy`.
Запрос вне `[tai_sample[0], tai_sample[n-1]]` → `MissingEop` (никакой
экстраполяции и «ближайшего» значения в MVP). `EopTable::at`:

```rust
impl<'a> EopTable<'a> {
    pub fn new(samples: &'a [EopSample], id: &'a str) -> Result<Self, TimeError>;
    pub fn id(&self) -> &'a str;
    pub fn at(&self, tai: Epoch<Tai>, leap: &LeapTable) -> Result<Eop, TimeError>;
    pub fn tai_to_ut1(&self, tai: Epoch<Tai>, leap: &LeapTable) -> Result<Epoch<Ut1>, TimeError>;
    pub fn ut1_to_tai(&self, ut1: Epoch<Ut1>, leap: &LeapTable) -> Result<Epoch<Tai>, TimeError>;
}
impl Epoch<Ut1> {
    pub fn to_tai(self, eop: &EopTable<'_>, leap: &LeapTable) -> Result<Epoch<Tai>, TimeError>;
}
```

`ut1_to_tai`: решить `ut1 = tai + d(tai)`; функция `tai + d(tai)`
кусочно-линейна и строго возрастает (|d| < 1 с, скорость изменения
мала). Найти сегмент `i` по значению `ut1`, затем обратить линейное
уравнение сегмента; проверить монотонность/конечность. `EopTable::at`
возвращает `Eop` со значениями в запрошенном TAI. Вне покрытия — `MissingEop`;
при немонотонных TAI-эпохах, неположительном/нефинитном span или
нефинитном результате интерполяции — `InvalidTable`; ошибки `LeapTable`
для непокрытых UTC-дат пробрасываются. `ut1_at` использует безопасную
бесцикловую нормализацию и всегда даёт конечные секунды для значений из
таблицы.

`UTC ↔ UT1` — **только** через TAI: `utc.to_tai(leap)` затем
`tai.to_ut1(eop, leap)`. Запрещено брать `UT1−UTC` из таблицы и
прибавлять/интерполировать его напрямую через границу leap second —
это даст скачок 1 с и неверную скорость. Для `Epoch<Utc>` нет
непосредственного `to_ut1` без EOP; метод:

```rust
impl Epoch<Utc> {
    pub fn to_ut1(self, leap: &LeapTable, eop: &EopTable<'_>) -> Result<Epoch<Ut1>, TimeError>;
}
impl Epoch<Ut1> {
    pub fn to_utc(self, leap: &LeapTable, eop: &EopTable<'_>) -> Result<Epoch<Utc>, TimeError>;
}
```

(внутри — через `Epoch<Tai>` и `EopTable::ut1_to_tai`). В `Epoch<Ut1>`
сутки всегда 86400 с, leap seconds отсутствуют.

### 2.5. Ошибки времени

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeError {
    NonFinite,
    OutOfRange,          // день/год/секунды вне допустимого диапазона, overflow
    InvalidCalendarDate, // месяц/день/високосность
    InvalidTime,         // час/минута/секунда (в т.ч. 23:59:60 не в тот день)
    InvalidFormat,       // ISO 8601
    LeapSecondUnknown,   // до 1960 или leap second там, где таблица не подтверждает
    NotLeapSecond,       // sec >= 86400 на обычном дне (отдельный код для диагностики)
    MissingEop,          // нет EOP или запрос вне покрытия таблицы
    InvalidTable,        // неупорядоченные/не-конечные/пустые таблицы
}
```

Политика ошибок для `sec >= 86400` в `Epoch<Utc>`/парсере:

* день покрыт таблицей и является leap day — значение допустимо
  (`[86400, 86401)`), `sec = 86401.0` переносится в следующие сутки;
* день покрыт таблицей и не является leap day — `NotLeapSecond`;
* день вне покрытия (до 1960 или будущий день после последней записи,
  где leap second не подтверждён) — `LeapSecondUnknown`.

`LeapSecondUnknown` также возвращается для дат до 1960-01-01 при любом
обращении к UTC. `InvalidTime` используется для некорректных полей
времени (например, `SS = 60` в не-UTC шкале). Реализовать `Display` и
`core::error::Error`; `#[non_exhaustive]` разрешает расширение.

---

## 3. Системы отсчёта: `octant-frames`

### 3.1. Матрицы, вращения и производные

Соглашение: векторы — столбцы; `Mat3` действует `v' = M v`. Матрицы
осевых поворотов — как в ERFA/SOFA (`eraRx/eraRy/eraRz`):

```rust
pub struct Mat3([[f64; 3]; 3]); // row-major

impl Mat3 {
    pub const IDENTITY: Self;
    pub const fn new(rows: [[f64; 3]; 3]) -> Self;
    pub fn rx(phi: f64) -> Self; // [[1,0,0],[0,c,s],[0,-s,c]]
    pub fn ry(phi: f64) -> Self; // [[c,0,-s],[0,1,0],[s,0,c]]
    pub fn rz(phi: f64) -> Self; // [[c,s,0],[-s,c,0],[0,0,1]]
    pub fn mul(self, rhs: Self) -> Self; // self * rhs
    pub fn mat_vec(self, v: [f64; 3]) -> [f64; 3];
    pub fn transpose(self) -> Self;
    pub fn det(self) -> f64;
    /// false при не-конечных элементах или tol <= 0 / NaN / Inf.
    pub fn is_orthonormal(self, tol: f64) -> bool;
}
```

```rust
/// Матрица и её производная по времени. Единица производной — TT-сутки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rot3 {
    pub matrix: Mat3,
    pub rate: Mat3, // d(matrix)/d(TT day)
}

impl Rot3 {
    pub const IDENTITY: Self;
    pub fn from_matrix(matrix: Mat3) -> Self; // rate = 0
    pub fn rx(phi: f64, phi_rate_per_day: f64) -> Self;
    pub fn ry(phi: f64, phi_rate_per_day: f64) -> Self;
    pub fn rz(phi: f64, phi_rate_per_day: f64) -> Self;

    /// Композиция: результат применяет self, затем next.
    /// matrix = next.matrix * self.matrix
    /// rate   = next.rate * self.matrix + next.matrix * self.rate
    pub fn then(self, next: Self) -> Self;
    pub fn inverse(self) -> Self; // R^T; rate_inv = -R^T R' R^T

    pub fn apply_position(self, p: [f64; 3]) -> [f64; 3];
    /// v — скорость в единицах «длина в сутки».
    pub fn apply_state_per_day(self, p: [f64; 3], v_per_day: [f64; 3])
        -> ([f64; 3], [f64; 3]);
    /// v — скорость в единицах «длина в секунду»; rate делится на 86400.
    pub fn apply_state_per_second(self, p: [f64; 3], v_per_second: [f64; 3])
        -> ([f64; 3], [f64; 3]);
}
```

`Rot3::rx(phi, phidot)` и т.д. строят `rate = dM/dphi * phidot`.
Производная берётся по TT-суткам, потому что эфемеридные скорости в
Octant обычно в единицах/сутки; для км/с используйте
`apply_state_per_second` (делит `rate` на 86400). Внутри `Rot3` не
смешивайте единицы: все `rate` — строго за сутки.

```rust
/// Чистое вращение F -> T: координаты в F переводятся в T.
pub struct Transform<F: ReferenceFrame, T: ReferenceFrame> {
    rot: Rot3,
    _marker: core::marker::PhantomData<fn() -> (F, T)>,
}

impl<F: ReferenceFrame, T: ReferenceFrame> Transform<F, T> {
    pub const fn identity() -> Self;
    pub fn from_rot3(rot: Rot3) -> Self;
    pub fn matrix(&self) -> Mat3;
    pub fn rate(&self) -> Mat3;
    pub fn apply_position(&self, p: [f64; 3]) -> [f64; 3];
    pub fn apply_state_per_day(&self, p: [f64; 3], v_per_day: [f64; 3])
        -> ([f64; 3], [f64; 3]);
    pub fn apply_state_per_second(&self, p: [f64; 3], v_second: [f64; 3])
        -> ([f64; 3], [f64; 3]);
    pub fn inverse(&self) -> Transform<T, F>;
    /// self: F -> T, next: T -> U => Transform<F, U>.
    pub fn then<U: ReferenceFrame>(&self, next: &Transform<T, U>) -> Transform<F, U>;
}
```

**Важно:** `Transform` — только вращение осей; начало координат не
меняется. `Transform<Icrs, Itrs>` применяется к геоцентрическим
векторам; `EclipticJ2000` может использоваться с гелиоцентрическими
векторами VSOP87 после того, как вызывающий сам учёл начало координат.
Никаких неявных сдвигов начала координат в `Transform` нет.

### 3.2. Маркеры и `PnModel`

```rust
mod sealed { pub trait Sealed {} }
pub trait ReferenceFrame: sealed::Sealed + Copy + 'static {
    const NAME: &'static str;
}

pub struct Icrs;               // ICRS/ICRF; оси GCRS совпадают с ICRS
pub type Gcrs = Icrs;          // алиас осей; геоцентричность задаётся вектором
pub struct EquatorJ2000;       // средний экватор/равноденствие J2000
pub struct EclipticJ2000;      // средняя эклиптика/равноденствие J2000
pub struct EquatorOfDate;      // средний экватор/равноденствие даты (P03)
pub struct TrueEquatorOfDate;  // истинный экватор/равноденствие даты (P03+нутация)
pub struct Cirs;               // небесная промежуточная система
pub struct Tirs;               // промежуточная земная система (до W)
pub struct Itrs;               // международная земная система
```

`Gcrs` — псевдоним `Icrs`: в MVP `Transform` не кодирует начало
координат, а различие ICRS/GCRS — это различие начал (барицентр vs
геоцентр). Документация обязана явно писать «GCRS-вектор» там, где
подразумевается геоцентрическое начало; в коде это ответственность
вызывающего. Отдельный маркер `Gcrs` (новый тип) не вводится, чтобы не
создавать иллюзию, что `Transform<Icrs, Gcrs>` что-то вращает.

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PnModel {
    /// IAU 2006 (P03) прецессия + IAU 2000B нутация (`eraPfw06` + `eraNut00b`).
    Iau2006_2000B,
    /// IAU 2006/2000A: P03 + `eraNut06a` (требует feature `iau2000a`).
    Iau2006_2000A,
}
impl Default for PnModel {
    fn default() -> Self { Self::Iau2006_2000B }
}
```

`PnModel::Iau2006_2000B` — **не** ERFA `eraPnm00b`: в ERFA `Pnm00b`
использует прецессию IAU 2000 (`Bp00`), а здесь явно P03
(`Pfw06`) + `Nut00b`. Это разные модели; golden-векторы для нашей
комбинации получаются композицией `Fw2m` с углами `Pfw06` и поправками
`Nut00b` (см. 5). `Iau2006_2000A` существует в API всегда; без feature
`iau2000a` функции с этой моделью возвращают `FrameError::ModelUnavailable`
(чтобы код, использующий enum, компилировался одинаково с feature и
без него; таблицы `Nut00a` при этом не компилируются). Альтернативно
можно `#[cfg]`-исключить вариант; выбран первый вариант ради стабильности
API.

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FrameError {
    NonFinite,
    OutOfRange,
    Time(TimeError),
    ModelUnavailable,
    InvalidOrientation,
    GeodeticDomain,
}
impl From<TimeError> for FrameError { /* ... */ }
```

### 3.3. Функции прецессии, нутации и звёздного времени (MVP)

Константа `EPS0_J2000 = obl06(J2000) = 84381.406"` (IAU 2006). Все углы —
радианы. `t = tt.julian_centuries()`.

```rust
pub fn obl06(tt: Epoch<Tt>) -> f64;
pub fn obl06_rate_per_day(tt: Epoch<Tt>) -> f64;
```

Полином (`t` — юлианские века TT от J2000):

```text
eps0(t) = ( 84381.406
          + (-46.836769
          + (-0.0001831
          + ( 0.00200340
          + (-0.000000576
          + (-0.0000000434) * t) * t) * t) * t) * t) * DAS2R
```

P03 (`eraPfw06`):

```text
gamb(t) = (    -0.052928
          + (    10.556378
          + (     0.4932044
          + (    -0.00031238
          + (    -0.000002788
          + (     0.0000000260) * t) * t) * t) * t) * t) * DAS2R
phib(t) = ( 84381.412819
          + (   -46.811016
          + (     0.0511268
          + (     0.00053289
          + (    -0.000000440
          + (    -0.0000000176) * t) * t) * t) * t) * t) * DAS2R
psib(t) = (    -0.041775
          + (  5038.481484
          + (     1.5584175
          + (    -0.00018522
          + (    -0.000026452
          + (    -0.0000000148) * t) * t) * t) * t) * t) * DAS2R
epsa(t) = obl06(t)
```

```rust
#[derive(Clone, Copy, Debug)]
pub struct Fw06 {
    pub gamb: f64, pub phib: f64, pub psib: f64, pub epsa: f64,
    // производные по TT-суткам (для Rot3; могут быть приватными полями):
    pub gamb_d: f64, pub phib_d: f64, pub psib_d: f64, pub epsa_d: f64,
}
pub fn pfw06(tt: Epoch<Tt>) -> Fw06;

/// Fw2m: матрица поворота. Внимание: порядок множителей ERFA!
/// v_true = Rx(-eps) * Rz(-psi) * Rx(phib) * Rz(gamb) * v_gcrs
pub fn fw2m(fw: &Fw06, nut: &Nutation) -> Rot3;
```

`fw2m` принимает `psi = fw.psib + nut.dpsi`, `eps = fw.epsa + nut.deps`, а
скорости углов — как сумму `*_d` из `fw` и `nut` (`Nutation::ZERO` даёт
прецессию без нутации и нулевые скорости). Матрица:
`Rx(-eps) · Rz(-psi) · Rx(phib) · Rz(gamb)` (именно в таком
порядке; проверено по `eraFw2m`: последовательность ERFA `Rz(gamb)`,
`Rx(phib)`, `Rz(-psi)`, `Rx(-eps)` при левом умножении даёт
`Rx(-eps)·Rz(-psi)·Rx(phib)·Rz(gamb)`). Производные углов:
`df/d(day) = (df/dt_century) * DAS2R / 36525`; для `eps` — из полинома
`obl06`.

Нутация IAU 2000B (`eraNut00b`), 77 членов:

```rust
#[derive(Clone, Copy, Debug)]
pub struct Nutation {
    pub dpsi: f64, pub deps: f64,       // рад
    pub dpsi_d: f64, pub deps_d: f64,   // рад / TT-сутки
}
impl Nutation { pub const ZERO: Self = /* 0 */; }
pub fn nut00b(tt: Epoch<Tt>) -> Nutation;
```

Параметры `t = (JD_TT − 2451545.0)/36525`; фундаментальные аргументы
(в радианах, `TURNAS = 1296000`):

```text
el  = fmod(485868.249036  + 1717915923.2178 * t, TURNAS) * DAS2R
elp = fmod(1287104.79305  + 129596581.0481  * t, TURNAS) * DAS2R
f   = fmod(335779.526232  + 1739527262.8478 * t, TURNAS) * DAS2R
d   = fmod(1072260.70369  + 1602961601.2090 * t, TURNAS) * DAS2R
om  = fmod(450160.398036  - 6962890.5431   * t, TURNAS) * DAS2R
```

Каждый член таблицы: `{nl,nlp,nf,nd,nom, ps,pst,pc, ec,ect,es}` (целые
`i8`, коэффициенты `f64` в единицах 0.1 мкс дуги):

```text
arg = fmod(nl*el + nlp*elp + nf*f + nd*d + nom*om, D2PI)
dp += (ps + pst*t) * sin(arg) + pc * cos(arg)
de += (ec + ect*t) * cos(arg) + es * sin(arg)
dpsi = dp * (DAS2R / 1e7) + DPPLAN,  DPPLAN = -0.135 * DAS2R / 1e3
deps = de * (DAS2R / 1e7) + DEPLAN,  DEPLAN =  0.388 * DAS2R / 1e3
```

Суммирование в ERFA идёт от последнего элемента к первому; сохраняйте
тот же порядок. Производная по суткам аналитическая:
`d/dt_century` каждого слагаемого (`pst`, `ect`, `arg_dot`) умножается на
`1/36525`; `arg_dot = nl*el_d + ...` (линейные части аргументов).

```rust
pub fn frame_bias() -> Rot3;                       // B, rate = 0
pub fn precession_bias(tt: Epoch<Tt>) -> Rot3;    // P03 B*P (GCRS -> EquatorOfDate)
pub fn pnm(tt: Epoch<Tt>, model: PnModel) -> Result<Rot3, FrameError>; // NPB (GCRS -> TrueEquatorOfDate)
```

* `frame_bias()` — `Fw2m(Pfw06(J2000))` при `t=0` (все углы P03 при
  `t=0`); соответствует `eraPfw06(2400000.5, 51544.5)` + `eraFw2m`.
  `rate = 0`.
* `precession_bias(tt)` — `Fw2m(Pfw06(tt), Nutation::ZERO)` (bias +
  P03 precession); `rate` — из производных P03.
* `pnm(tt, Iau2006_2000B)` — `Fw2m(Pfw06(tt), nut00b(tt))`; `rate` —
  аналитическая производная углов и нутации.
* `pnm(tt, Iau2006_2000A)` — то же, но `dpsi,deps` из `eraNut06a`:
  `nut06a = nut00a` с поправками `dpsi *= 1 + (0.4697e-6 + fj2)`,
  `deps *= 1 + fj2`, `fj2 = -2.7774e-6 * t` (см. ERFA `nut06a.c`).
  Без feature `iau2000a` → `ModelUnavailable`.

**Звёздное время:**

```rust
pub fn era00(ut1: Epoch<Ut1>) -> f64; // [0, 2π)
pub fn gmst06(ut1: Epoch<Ut1>, tt: Epoch<Tt>) -> f64;
pub fn gast06(tt: Epoch<Tt>, ut1: Epoch<Ut1>, model: PnModel)
    -> Result<f64, FrameError>;
```

* `era00`: `2π * (f + 0.7790572732640 + 0.00273781191135448 * t)` по модулю
  2π, где `t = JD(UT1) − 2451545.0`, `f` — дробная часть JD, включающая
  полусуточный сдвиг MJD/JD (как в ERFA: `f = 0.5 + sec/86400`; для нашего
  `Epoch<Ut1>`: `t = day - 0.5 + sec/86400`).
* `gmst06`: `ERA(ut1) + (0.014506 + 4612.156534 t +
  1.3915817 t² − 0.00000044 t³ − 0.000029956 t⁴ − 0.0000000368 t⁵) *
  DAS2R`, нормализовать в `[0,2π)`, где `t = tt.julian_centuries()`.
* `gast06`: `normalize(ERA(ut1) − EO)`, где
  `EO = eors(NPB, s)`, `NPB = pnm(tt, model)`, `x = NPB[2][0]`,
  `y = NPB[2][1]`, `s = s06(tt, x, y)`; `eors(rnpb, s) -> Result<f64, FrameError>`
  проверяет конечность `s` и элементов матрицы (`NonFinite`), а также
  сингулярность `rnpb[2][2] == −1`/нефинитный результат (`OutOfRange`):

```text
ax = x / (1 + rpn[2][2])
xs = 1 − ax*x; ys = −ax*rpn[2][1]; zs = −x
p = rpn[0][0]*xs + rpn[0][1]*ys + rpn[0][2]*zs
q = rpn[1][0]*xs + rpn[1][1]*ys + rpn[1][2]*zs
eo = (p != 0 || q != 0) ? s − atan2(q, p) : s
```

`gast06` возвращает `normalize(ERA(ut1) − EO)` и проверяет конечность
результата (`OutOfRange`), пробрасывая ошибки `pnm`/`eors`.

### 3.4. CIO-locator `s06`, CIRS и GCRS↔ITRS

```rust
/// CIO locator s, радианы; x,y — координаты CIP в GCRS (рад).
pub fn s06(tt: Epoch<Tt>, x: f64, y: f64) -> f64;
```

Таблица `s06` — 66 членов (`s0`: 33, `s1`: 3, `s2`: 25, `s3`: 4,
`s4`: 1) и 6 полиномиальных коэффициентов `sp[0..=5]` из ERFA `s06.c`.
Фундаментальные аргументы `fa[0..8]` — `l, l', F, D, Om, L_Ve, L_E, p_A`
(полиномы из ERFA `fal03`, `falp03`, `faf03`, `fad03`, `faom03`,
`fave03`, `fae03`, `fapa03`; в `t = (JD_TT − 2451545)/36525`):

```text
l    = fmod(485868.249036 + t*(1717915923.2178 + t*(31.8792 + t*(0.051635 - 0.00024470*t))), TURNAS)*DAS2R
l'   = fmod(1287104.793048 + t*(129596581.0481 + t*(-0.5532 + t*(0.000136 - 0.00001149*t))), TURNAS)*DAS2R
F    = fmod(335779.526232 + t*(1739527262.8478 + t*(-12.7512 + t*(-0.001037 + 0.00000417*t))), TURNAS)*DAS2R
D    = fmod(1072260.703692 + t*(1602961601.2090 + t*(-6.3706 + t*(0.006593 - 0.00003169*t))), TURNAS)*DAS2R
Om   = fmod(450160.398036 + t*(-6962890.5431 + t*(7.4722 + t*(0.007702 - 0.00005939*t))), TURNAS)*DAS2R
LVe  = fmod(3.176146697 + 1021.3285546211*t, D2PI)
LE   = fmod(1.753470314 + 628.3075849991*t, D2PI)
pA   = (0.024381750 + 0.00000538691*t)*t
```

Вклад каждой группы `k=0..4`: `w_k = sp[k] + Σ_i (s_i * sin(arg_i) +
c_i * cos(arg_i))`, `arg_i = Σ_j nfa_i[j]*fa[j]`; `w5 = sp[5]`;
`w0..w4` инициализируются `sp[0]..sp[4]`. Результат:

```text
s = (w0 + (w1 + (w2 + (w3 + (w4 + w5*t)*t)*t)*t)*t) * DAS2R - x*y/2
```

(в ERFA `s06.c` поля `s_i,c_i` — это `f64`-литералы, уже включающие
множитель `e-6`, то есть значения в угловых секундах; сумма умножается на
`DAS2R` один раз; переносите литералы ERFA без дополнительного
масштабирования).

**CIRS из NPB:** `c2ixys(x, y, s) -> Result<Rot3, FrameError>`:

```text
r2 = x*x + y*y
e = r2 > 0 ? atan2(y, x) : 0
d = atan(sqrt(r2 / (1 - r2)))       // = asin(sqrt(r2))
Q = Rz(-(e+s)) * Ry(d) * Rz(e)
```

Домен: конечные `x`, `y`, `s` (`NonFinite`) и `x² + y² <= 1` (`OutOfRange`);
`gcrs_to_cirs` дополнительно требует `r² < 1` для CIP из NPB/поправок и
возвращает `InvalidOrientation` при нарушении.

```rust
pub fn c2ixys(x: f64, y: f64, s: f64) -> Result<Rot3, FrameError>; // rate=0; c2ixys_rot3 внутри с rate
pub fn gcrs_to_cirs(
    tt: Epoch<Tt>, model: PnModel, orient: EarthOrientation,
) -> Result<Transform<Icrs, Cirs>, FrameError>;

pub fn pom00(xp: f64, yp: f64, sp: f64) -> Rot3;
pub fn sp00(tt: Epoch<Tt>) -> f64; // -47e-6 * t * DAS2R
```

`gcrs_to_cirs`: `NPB = pnm(tt, model)`; `x = NPB[2][0] + orient.dx`,
`y = NPB[2][1] + orient.dy` (для EOP без CIP-поправок передайте
`EarthOrientation::default()`), `s = s06(tt, x, y)`; `Q = c2ixys(x, y, s)?` (ошибка домена — `FrameError`).
Для производной `Qdot` используйте `NPB.rate`, `xdot = NPB.rate[2][0]`,
`ydot = NPB.rate[2][1]`, `sdot = 0` (оценка ниже); `edot =
(x*ydot − y*xdot)/r2` при `r2>0`, иначе 0; `ddot = (x*xdot + y*ydot)/
(sqrt(r2)*sqrt(1−r2))` при `r2>0`, иначе 0; затем
`Rot3::rz(e, edot).then(Rot3::ry(d, ddot)).then(Rot3::rz(-(e+s), -(edot+sdot)))`
(порядок `then` соответствует `Q = Rz(-(e+s))·Ry(d)·Rz(e)` — проверьте
тестом finite difference!).

Полярное движение: `W = Rx(-yp) · Ry(-xp) · Rz(sp)` (ERFA `eraPom00`
строит `Rx(-yp)` после `Ry(-xp)` после `Rz(sp)`). `pom00` возвращает
`Rot3` с `rate = 0` в MVP (см. 3.6).

**GCRS → ITRS:**

```rust
pub fn gcrs_to_itrs(
    tt: Epoch<Tt>,
    ut1: Epoch<Ut1>,
    orient: EarthOrientation,
    model: PnModel,
) -> Result<Transform<Icrs, Itrs>, FrameError>;

pub fn itrs_to_gcrs(
    tt: Epoch<Tt>,
    ut1: Epoch<Ut1>,
    orient: EarthOrientation,
    model: PnModel,
) -> Result<Transform<Itrs, Icrs>, FrameError>;
```

Матрица (порядок применения справа налево):

```text
v_ITRS = W(xp, yp, sp00(tt)) · Rz(ERA(ut1)) · Q(tt, model, dX, dY) · v_GCRS
```

`W = pom00(xp, yp, sp00(tt))`, `Q` — из `gcrs_to_cirs` с `dx,dy` из
`orient`, `Rz(ERA)`; `era00` вычисляется из `ut1`. Это в точности
`eraC2tcio(Q, ERA, W)` (с учётом CIP-поправок, если они заданы).
`itrs_to_gcrs` — обратное вращение (`Rot3::inverse`), не пересчёт с
другими знаками. Пример цепочки с EOP:

```rust
let tai = tt.to_tai();
let eop = eop_table.at(tai, &leap)?;
let ut1 = eop.ut1_at(tai);
let xform = gcrs_to_itrs(tt, ut1, eop.orientation(), PnModel::Iau2006_2000B)?;
```

### 3.5. ICRS ↔ J2000 ↔ дата и WGS84

```rust
pub fn icrs_to_equator_j2000() -> Transform<Icrs, EquatorJ2000>; // B
pub fn icrs_to_ecliptic_j2000() -> Transform<Icrs, EclipticJ2000>; // Rx(EPS0_J2000) * B
pub fn ecliptic_j2000_to_icrs() -> Transform<EclipticJ2000, Icrs>;
pub fn icrs_to_equator_of_date(tt: Epoch<Tt>)
    -> Result<Transform<Icrs, EquatorOfDate>, FrameError>; // P03 bias+precession
pub fn icrs_to_true_equator_of_date(tt: Epoch<Tt>, model: PnModel)
    -> Result<Transform<Icrs, TrueEquatorOfDate>, FrameError>; // NPB
```

* `B = frame_bias()` (постоянная, `rate=0`).
* `EquatorJ2000` → `EclipticJ2000`: `Rx(+EPS0_J2000)`, где
  `EPS0_J2000 = obl06(J2000) = 84381.406"` (не 84381.448" от IAU 1976;
  разница 42 mas — осознанный выбор IAU 2006, зафиксировать в
  документации; VSOP87-координаты, определённые со старой наклонностью,
  при необходимости должны конвертироваться вызывающим с явной
  поправкой).
* `ICRS → EclipticJ2000` = `Rx(EPS0_J2000) · B` (rate=0).
* `EquatorOfDate` (средний) = `precession_bias(tt)` (P03).
* `TrueEquatorOfDate` = `pnm(tt, model)` (P03 + нутация). Для
  `model=Iau2006_2000B` это гибрид P03/2000B; `pnm` включает frame bias.

WGS84 (геодезические vs геоцентрические):

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeodeticWgs84 {
    pub lon_rad: f64,
    pub lat_rad: f64,
    pub height_m: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItrsMeters {
    pub x_m: f64, pub y_m: f64, pub z_m: f64,
}

pub fn geodetic_to_itrs(g: GeodeticWgs84) -> Result<ItrsMeters, FrameError>;
pub fn itrs_to_geodetic(p: ItrsMeters) -> Result<GeodeticWgs84, FrameError>;
```

WGS84: `a = 6378137.0 м`, `f = 1/298.257223563`, `e² = (2−f)f`.
Проверять конечность, `|lat| <= π/2`, `|height_m| <= 1e9` м, а для обратного
преобразования также `|x|, |y|, |z| <= 1e10` м; долгота редуцируется через
`fmod` по `2π`, результат обязан быть конечным (иначе `GeodeticDomain`).
Прямая формула (ERFA `eraGd2gce`):

```text
sp=sin(lat), cp=cos(lat), w=1−f, w2=w*w
d = cp*cp + w2*sp*sp
ac = a/sqrt(d); as = w2*ac
r = (ac + h)*cp
x = r*cos(lon); y = r*sin(lon); z = (as + h)*sp
```

Обратная формула — алгоритм `eraGc2gde` (не итерация по широте, а
замкнутая Halley-схема):

```text
p2=x²+y²; lon = p2>0 ? atan2(y,x) : 0; absz=|z|; e2=(2−f)f; ec2=1−e2; ec=sqrt(ec2); b=a*ec
если p2 <= a²*1e-32: lat=±π/2 (знак z), h=absz−b
иначе:
 p=sqrt(p2); s0=absz/a; pn=p/a; zc=ec*s0
 c0=ec*pn; c02=c0²; c03=c02*c0; s02=s0²; s03=s02*s0
 a02=c02+s02; a0=sqrt(a02); a03=a02*a0
 d0=zc*a03+e2*s03; f0=pn*a03−e2*c03
 e4t=1.5*e2*e2; b0=e4t*s02*c02*pn*(a0−ec)
 s1=d0*f0−b0*s0; cc=ec*(f0*f0−b0*c0)
 lat=atan(s1/cc); s12=s1*s1; cc2=cc*cc
 h=(p*cc+absz*s1−a*sqrt(ec2*s12+cc2))/sqrt(s12+cc2)
 если z<0: lat=−lat
```

(это точный порт `eraGc2gde`/`eraGc2gd` для WGS84; GRS80/WGS72 в MVP не
нужны, но `Ellipsoid` можно добавить позже).

### 3.6. Производные: что входит в MVP и что отложено

`Rot3.rate` — производная по TT-суткам. В MVP:

| Матрица/функция | `rate` в MVP |
|---|---|
| `B`, `Rx(EPS0_J2000)`, ICRS↔EclipticJ2000, ICRS↔EquatorJ2000 | 0 (константы) |
| `obl06`, `pfw06`, `fw2m`, `precession_bias`, `pnm` | **аналитическая** (полиномы P03 + производная Nut00b/2000A) |
| `c2ixys`/`gcrs_to_cirs` | **аналитическая** по `NPB.rate`; `sdot=0`, `dxdot=dydot=0` |
| `Rz(ERA)` | **точная**: `ERA_rate = D2PI * 1.00273781191135448` рад/сутки |
| `pom00`/`W` | `rate=0` (xp,yp,sp считаются постоянными на масштабе скорости) |
| `gcrs_to_itrs` | композиция `W · Rz(ERA) · Q`: `Qdot` и `ERA_dot` учтены, `Wdot=0` |
| `itrs_to_gcrs` | `Rot3::inverse` обратной матрицы (учитывает все ненулевые rate) |

Обоснование нулевых `Wdot`, `sdot`, `dXdot`: скорость полярного движения
— порядка 0.004"/сутки; на радиусе ГСО 42 000 км это даёт
`< 0.01 мм/с`, у поверхности Земли — на два порядка меньше; производная
`s` и CIP-поправок даёт ещё меньше. Для скоростей планет на 1 а.е.
вклад `Qdot` (прецессия/нутация), напротив, существенен (порядка м/с на
а.е. при пропуске), поэтому `Qdot` обязателен. Если позже понадобится
субмиллиметровая точность скоростей наблюдателя на ГСО, добавить
`xp_dot,yp_dot` в `EarthOrientation` и `Wdot`; API `Rot3` уже готов.

Проверка производных (обязательные тесты):

* `M * M^T = I`, `det M = 1` на сетке дат (включая 1900, 2000, 2100);
* `rate` против центральной разности `M(t+h) − M(t−h)` с шагом, выбранным
  по масштабу (для P03/Nut00b `h=1e-3` суток; для ERA — аналитически,
  либо `h=1e-4` суток);
* `Rot3::then` и `inverse` против численного произведения/обращения;
* `apply_state_per_day` и `apply_state_per_second` согласованы
  (`v_day = 86400 * v_sec`).

### 3.7. Топоцентрический наблюдатель (API зафиксировать, реализация — второй шаг)

В MVP входит только WGS84 ↔ ITRS. Следующий шаг — тонкая композиция уже
готовых функций:

```rust
pub struct ObserverGcrs {
    pub position_m: [f64; 3],      // геоцентрический GCRS, метры
    pub velocity_m_per_s: [f64; 3] // относительно геоцентра, м/с
}

pub fn observer_gcrs(
    observer: GeodeticWgs84,
    tt: Epoch<Tt>,
    ut1: Epoch<Ut1>,
    orient: EarthOrientation,
    model: PnModel,
) -> Result<ObserverGcrs, FrameError>;
```

* `p_itrs = geodetic_to_itrs(observer)?` (в метрах);
* `T = itrs_to_gcrs(tt, ut1, orient, model)?`;
* `position_m = T.apply_position([x,y,z])` (или `apply_state_*` с
  нулевой скоростью в ITRS; скорость фиксированного наблюдателя
  относительно геоцентра = `T.rate * r_itrs / 86400`, если нужна
  скорость в м/с; учесть, что `Transform` — только вращение);
* топоцентрическое положение относительно геоцентра затем переводится
  в единицы, нужные эфемериде (км/а.е.), вызывающим; никаких
  неявных единичных преобразований в `Transform` нет.

Видимые места (световое время, аберрация, гравитационное отклонение,
рефракция, топоцентрические поправки TDB-TT) в MVP не реализуются; для
них зарезервированы отдельные модули/фичи, чтобы не менять сигнатуры
`gcrs_to_itrs`.

---

## 4. Источники данных, лицензии и генерация

### 4.1. Что вендорить в `data/erfa/`

Вендорить **байт-в-байт** из ERFA v2.0.1 (тег `v2.0.1`, коммит
`9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`, 2023-10-13,
<https://github.com/liberfa/erfa>). Причина выбора ERFA: BSD-3-Clause,
явное разрешение SOFA Board, стабильные проверенные таблицы и тесты;
`sofars`/`hifitime`/`anise` не подходят по `std`/MPL/лицензиям.

Минимальный вендоренный набор MVP:

| Файл | Байт | SHA-256 | Что извлекается/используется |
|---|---:|---|---|
| `LICENSE` | 2651 | `b1858f9a263f22c438a455a32945da51a31a0ae25a21055da13bb7ed57cc3b51` | BSD-3-Clause + SOFA heritage |
| `dtdb.c` | 62193 | `228bd7c7c1c88dda44c29a076f289c968f64d77a2dc389138b03ab5d1d442105` | `eraDtdb`: `fairhd[787][3]` (таблица TDB−TT) |
| `dat.c` | 11826 | `09e3377ff0c770372c759dc16af12aadc70975d3c549d9524e5c3dd44e24fa88` | `eraDat`: `drift[14][2]`, `_changes[42]` |
| `nut00b.c` | 17696 | `a5246d525e987eb587bbe786b2846160e01be85b5d12af573870b89235695f49` | `eraNut00b`: 77 членов + `DPPLAN/DEPLAN` |
| `s06.c` | 14065 | `6ad19dd59c3150d9f065b3f76d254c1cf3adb0cb6bacd6422c1dc6b6f14122ea` | `eraS06`: 66 членов + `sp[6]` |

Для второго этапа (feature `iau2000a`, в MVP не генерируется/не
компилируется, но файлы можно добавить сразу как источник):

| Файл | Байт | SHA-256 | Что извлекается |
|---|---:|---|---|
| `nut00a.c` | 118469 | `a1538ec0277745db974ab76ca4b678a7602249bccecf9474e2b0268f9c2032ef` | `eraNut00a`: 678 luni-solar + 687 planetary |
| `xy06.c` | 132290 | `5cc7f82bf46ef50fa9248b218c0bc607698a2d69b652c5f11646d45870d6df34` | `eraXy06` (если нужен прямой X,Y вместо `Pnm06a`; опционально) |
| `eect00.c` | 10981 | `771d6e118a12b8fdc80894ea0a6c55f63ce2c9a407c75fd176aafb80b43ed4a2` | `eraEect00` (если понадобится уравнение равноденствий; опционально) |

Файлы `fal03.c`…`fapa03.c` (фундаментальные аргументы `s06`, 8 файлов
по ~4.4 КБ) **не обязательно вендорить**: это короткие полиномы,
которые портируются в `octant-frames/src/fund_args.rs` с комментариями
`// ERFA v2.0.1 src/fal03.c:eraFal03` и т.д. В `PROVENANCE.md` они
перечисляются как direct-port с указанием пути/тега. Аналогично
портятся (без вендоринга C) `pfw06.c`, `obl06.c`, `era00.c`,
`gmst06.c`, `sp00.c`, `fw2m.c`, `pom00.c`, `c2ixys.c`, `bpn2xy.c`,
`eors.c`, `gst06.c`, `gd2gce.c`, `gc2gde.c`, `taitt.c`, `tttai.c`,
`tttcg.c`, `tcgtt.c`, `tcbtdb.c`, `tdbtcb.c`, `utctai.c`, `taiutc.c`,
`taiut1.c`, `ut1tai.c` и (для этапа 2) `nut06a.c`, `pnm06a.c`,
`c2i06a.c`, `gst06a.c`. Все они перечисляются в `PROVENANCE.md` с
хэшами/путями; в исходниках Rust у формул ставится ссылка на функцию и
тег. Это гибридный подход: **таблицы только генерируются, короткие
формулы портируются вручную** — меньше кода генератора, меньше риска
ошибки в ручном наборе больших массивов.

`data/erfa/PROVENANCE.md` (по образцу `data/vsop87/PROVENANCE.md`) должен
содержать: URL/тег/коммит, дату получения, метод (`git clone --branch
v2.0.1 --depth 1`), таблицу файлов/размеров/SHA-256, лицензию BSD-3,
перечень direct-port функций и их исходных файлов, замечание, что C-код
не компилируется и не входит в `.crate`, а `data/` исключается из
пакета. `data/erfa/SHA256SUMS` — машинный список (в стиле
`data/vsop87/SHA256SUMS`), проверяется в CI. В `.gitattributes` добавить
`data/erfa/** -text` (C-файлы и `LICENSE` байт-точные).

### 4.2. Лицензии и NOTICE

ERFA распространяется под BSD-3-Clause (текст в `data/erfa/LICENSE`,
Copyright (C) 2013–2021 NumFOCUS Foundation; исходники содержат
Copyright 2013–2023; сохранять оригинальный текст без изменений).
Требуется:

* положить копию `LICENSE` также как `LICENSE-ERFA` в корне репозитория
  и в каждый крейт, содержащий портированный код/таблицы
  (`crates/octant-time/LICENSE-ERFA`, `crates/octant-frames/LICENSE-ERFA`),
  чтобы она попадала в `.crate` (требование BSD-3 для бинарных и
  исходных распространений; `cargo package` не берёт файлы вне каталога
  крейта);
* в каждом сгенерированном `.rs` и в каждом файле с прямым портом
  формул — заголовок:
  `// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA`;
* обновить `NOTICE`: раздел «ERFA (BSD-3-Clause)» с атрибуцией
  NumFOCUS Foundation, указанием, что ERFA является перелицензированной
  с разрешения IAU SOFA Board версией SOFA с префиксом `era`, ссылкой на
  `LICENSE-ERFA`, перечнем вендоренных файлов и замечанием, что
  `data/erfa` не входит в `.crate`;
* обновить `docs/licenses.md`: ERFA — BSD-3-Clause (разрешена
  `deny.toml`), исходники в `data/erfa` распространяются с оригинальной
  BSD-3, сгенерированные таблицы и портированный код несут BSD-3
  атрибуцию; общий `Cargo.toml` `license = "MIT OR Apache-2.0"` относится
  к оригинальному коду Octant, но не перелицензирует ERFA-производные
  части. `cargo-deny` не требует изменений: `BSD-3-Clause` уже в
  `allow`.

`scripts/check-crate-contents.sh`: добавить `octant-time` и
`octant-frames` в список проверяемых крейтов; существующее правило
`(^|/)(data|dist)/` уже не пропустит `data/erfa` внутрь `.crate`.
Сгенерированные `src/tables*.rs` и `LICENSE-ERFA` упаковываются — это
код/лицензия, а не данные наблюдений.

### 4.3. Генератор `xtask erfa`

Добавить в `xtask` (отдельный workspace, `std`, уже имеет `sha2`)
команды:

```text
cargo run --locked --manifest-path xtask/Cargo.toml -- erfa gen
cargo run --locked --manifest-path xtask/Cargo.toml -- erfa check
```

`xtask/src/erfa/` (новый модуль, подключить в `xtask/src/main.rs` по
образцу `spk`/`vsop87`):

* `mod.rs` — CLI `gen`/`check`, разбор аргументов;
* `parse.rs` — минимальный детерминированный парсер C-инициализаторов
  (только ожидаемые формы массивов ERFA; числа читать как decimal-строку
  и преобразовывать в `f64` один раз; не использовать эвристики,
  зависящие от локали);
* `tables.rs` — форматирование Rust-файлов по шаблонам, проверки длин
  (`assert_eq!` при генерации), запись атомарно (tmp + rename) в `gen`;
* `check` — проверить `data/erfa/SHA256SUMS` (sha2), перегенерировать
  все файлы **в память**, сравнить побайтово с закоммиченными; при
  расхождении печатать путь и первый отличающийся байт, код возврата 1;
  в CI также допустим `erfa gen && git diff --exit-code`.

Генерируемые файлы:

```text
crates/octant-time/src/tables.rs       (из dat.c + dtdb.c)
crates/octant-frames/src/tables.rs     (из nut00b.c + s06.c)
# этап 2, только при включении feature:
crates/octant-frames/src/tables_2000a.rs (из nut00a.c; cfg(feature="iau2000a"))
```

Каждый файл начинается с `// @generated by \`cargo xtask erfa gen\`; DO NOT EDIT.`
и содержит SHA-256 исходного C-файла в комментарии. Формат данных:

```rust
#[repr(C)]
pub(crate) struct DtdbTerm {
    pub amp_s: f64,
    pub freq_rad_per_millennium: f64,
    pub phase_rad: f64,
}
pub(crate) static DTDB_TERMS: [DtdbTerm; 787] = [ /* ... */ ];

#[repr(C)]
pub(crate) struct Nut00bTerm {
    pub nl: i8, pub nlp: i8, pub nf: i8, pub nd: i8, pub nom: i8,
    pub ps: f64, pub pst: f64, pub pc: f64,
    pub ec: f64, pub ect: f64, pub es: f64,
}
pub(crate) static NUT00B_TERMS: [Nut00bTerm; 77] = [ /* ... */ ];

#[repr(C)]
pub(crate) struct S06Term { pub nfa: [i8; 8], pub s: f64, pub c: f64 }
// s0: 33, s1: 3, s2: 25, s3: 4, s4: 1; sp: [f64; 6]

#[repr(C)]
pub(crate) struct LeapEntry {
    pub mjd: i64, pub ref_mjd: i64,
    pub offset_at_ref: f64, pub rate_per_day: f64,
}
pub(crate) static IERS_LEAP_ENTRIES: [LeapEntry; 42] = [ /* ... */ ];
```

Размеры в скомпилированном виде: `DtdbTerm` 24 Б × 787 = **18 888 Б**;
`Nut00bTerm` 56 Б × 77 = **4 312 Б**; `S06Term` 24 Б × 66 = **1 584 Б**
+ 48 Б `sp`; `LeapEntry` 32 Б × 42 = **1 344 Б** (если `i64`; можно
хранить day-индексы в `i32` и получить 24 Б, но выигрыш несущественен).
Суммарно MVP-данные ≈ **26 КБ** в бинарнике; сгенерированный исходный
код — примерно 60–80 КБ. На этапе 2 `nut00a.c` даёт ~678 терминов
luni-solar (56 Б каждый) + 687 planetary (~48 Б) ≈ **71 КБ**; полный
бюджет 2000A — **80–110 КБ**, включается только feature `iau2000a`.
Никакие `data/erfa/*.c` в `.crate` не попадают: генерируются только
`.rs` внутри `src/`.

CI:

* добавить job/шаг `erfa-tables`: `cargo run --locked --manifest-path xtask/Cargo.toml -- erfa check`
  (в `data` или в `generated-constants`); при желании — `erfa gen` +
  `git diff --exit-code -- crates/octant-time/src/tables.rs crates/octant-frames/src/tables.rs`;
* `generated-constants` уже проверяет `scripts/gen_sincos.py`; новый
  генератор от него независим;
* `unsafe-audit`: добавить проверки `grep -q 'forbid(unsafe_code)'` для
  `octant-time/src/lib.rs` и `octant-frames/src/lib.rs`; белый список
  `unsafe`-файлов не меняется;
* `no-std`: добавить сборки под `thumbv7em-none-eabihf` для
  `octant-time`, `octant-frames`, `octant --no-default-features --features frames[,iau2000a]`;
* `package-size`/`check-crate-contents.sh`: новые крейты в списке.

---

## 5. Верификация

### 5.1. Golden-векторы ERFA v2.0.1

Версии значений — из `t_erfa_c.c` ERFA v2.0.1 (SHA-256 файла
`8a92d0099c48df31ca566bea881c19497dc295dba58dba7136cc2f8443c31f15`;
см. `PROVENANCE.md`) либо из композиции ERFA-функций,
явно указанной в столбце «Источник». Время в тестах переводить в
`Epoch` через `Epoch::from_jd_parts(2400000.5, d2)` или
`from_jd_parts(d1, 0.0)`, чтобы проверять именно формулы, а не
календарь.

| Проверка | Вход (JD-части, TT/TDB/UT1) | Ожидание | Допуск | Источник |
|---|---|---|---|---|
| `era00` | `(2400000.5, 54388.0)` UT1 | `0.4022837240028158102` рад | `1e-12` рад | `t_erfa_c:t_era00` |
| `gmst06` | UT1=`(2400000.5,53736.0)`, TT=`(2400000.5,53736.0)` | `1.754174971870091203` рад | `1e-12` | `t_erfa_c:t_gmst06` |
| `gst06a` (этап 2) | те же | `1.754166137675019159` рад | `1e-12` | `t_erfa_c:t_gst06a` |
| `gast06` P03/2000B | те же | `1.7541661361700926` рад | `2e-12` | композиция ERFA: `Pfw06`+`Nut00b`+`S06`+`Eors`, harness v2.0.1 |
| `obl06` | `(2400000.5, 54388.0)` TT | `0.4090749229387258204` рад | `1e-14` | `t_erfa_c:t_obl06` |
| `pfw06` | `(2400000.5, 50123.9999)` TT | `gamb=-0.2243387670997995690e-5`, `phib=0.4091014602391312808`, `psib=-0.9501954178013031895e-3`, `epsa=0.4091014316587367491` | `1e-12` (углы), `1e-14` для малых | `t_erfa_c:t_pfw06` |
| `nut00b` | `(2400000.5, 53736.0)` TT | `dpsi=-0.9632552291148362783e-5`, `deps=0.4063197106621159367e-4` рад | `1e-13` | `t_erfa_c:t_nut00b` |
| `pmat06` (`precession_bias`) | `(2400000.5, 50123.9999)` TT | `[[0.9999995505176007047, 0.8695404617348208406e-3, 0.3779735201865589104e-3], [-0.8695404723772031414e-3, 0.9999996219496027161, -0.1361752497080270143e-6], [-0.3779734957034089490e-3, -0.1924880847894457113e-6, 0.9999999285679971958]]` | `1e-12` диагональ, `1e-14` малые | `t_erfa_c:t_pmat06` |
| `pnm` P03/2000B | `(2400000.5, 50123.9999)` TT | `x=rbpn[2][0]=-0.3639344931852659e-3`, `y=-0.4163294210801638e-4`, `s06=-0.37067041530821814e-8`; матрица `rbpn` из harness | `1e-12` | композиция ERFA `Pfw06`+`Nut00b`+`Fw2m` |
| `pnm00b` (справочно, НЕ наша модель) | `(2400000.5, 50123.9999)` TT | `rbpn[0][0]=0.9999995832776208280`, `[0][1]=0.8372401264429654837e-3`, `[0][2]=0.3639691681450271771e-3`, `[1][0]=-0.8372552234147137424e-3`, `[1][1]=0.9999996486477686123`, `[1][2]=0.4132832190946052890e-4`, `[2][0]=-0.3639344385341866407e-3`, `[2][1]=-0.4163303977421522785e-4`, `[2][2]=0.9999999329092049734` | `1e-12` | `t_erfa_c:t_pnm00b` (только для сравнения) |
| `xys06a` (этап 2) | `(2400000.5, 53736.0)` TT | `x=0.5791308482835292617e-3`, `y=0.4020580099454020310e-4`, `s=-0.1220032294164579896e-7` | `1e-14` / `1e-15` / `1e-18` | `t_erfa_c:t_xys06a` |
| `pom00` | `xp=2.55060238e-7`, `yp=1.860359247e-6`, `sp=-0.1367174580728891460e-10` (рад) | матрица из `t_erfa_c:t_pom00`: `[0][0]=0.9999999999999674721`, `[0][1]=-0.1367174580728846989e-10`, `[0][2]=0.2550602379999972345e-6`, `[1][1]=0.9999999999982695317`, `[1][2]=-0.1860359246998866389e-5`, `[2][2]=0.9999999999982370039` | `1e-12` диагональ, `1e-16` малые | `t_erfa_c:t_pom00` |
| `gcrs_to_itrs` P03/2000B | TT=UT1=`(2400000.5,53736.0)`, `xp=2.55060238e-7`, `yp=1.860359247e-6`, `dX=dY=0` | `[[-0.18103321283039364, 0.98347698069387601, 6.555579761382982e-05], [-0.98347681341404081, -0.18103322036491171, 0.00057497936745694669], [0.00057734674942345478, 3.9617755263853435e-05, 0.99999983255056812]]` | `2e-12` | композиция ERFA `C2tcio` (Pfw06+Nut00b+S06+Era00+Pom00) |
| `dtdb` (топо-вектор) | `(2448939.5,0.123, ut=0.76543, elong=5.0123, u=5525.242, v=3190.0)` | `-0.1280368005936998991e-2` с | `1e-15` | `t_erfa_c:t_dtdb` |
| `dtdb` геоцентр. | `(2400000.5,53736.0)` TT, `u=v=0` | `-5.5412841609843899e-5` с | `1e-13` с | ERFA v2.0.1 `eraDtdb` harness |
| `taitt` | TAI `(2453750.5,0.892482639)` | TT `(2453750.5,0.892855139)` | `1e-12` с | `t_erfa_c:t_taitt` |
| `tttai` | TT `(2453750.5,0.892482639)` | TAI `(2453750.5,0.892110139)` | `1e-12` с | `t_erfa_c:t_tttai` |
| `tttcg` | TT `(2453750.5,0.892482639)` | TCG `(2453750.5,0.8924900312508587113)` | `1e-12` | `t_erfa_c:t_tttcg` |
| `tcgtt` | TCG `(2453750.5,0.892862531)` | TT `(2453750.5,0.8928551387488816828)` | `1e-12` | `t_erfa_c:t_tcgtt` |
| `tcbtdb` | TCB `(2453750.5,0.893019599)` | TDB `(2453750.5,0.8928551362746343397)` | `1e-12` | `t_erfa_c:t_tcbtdb` |
| `tdbtcb` | TDB `(2453750.5,0.892855137)` | TCB `(2453750.5,0.8930195997253656716)` | `1e-12` | `t_erfa_c:t_tdbtcb` |
| `utctai` | UTC `(2453750.5,0.892100694)` | TAI `(2453750.5,0.8924826384444444444)` | `1e-12` | `t_erfa_c:t_utctai` |
| `taiutc` | TAI `(2453750.5,0.892482639)` | UTC `(2453750.5,0.8921006945555555556)` | `1e-12` | `t_erfa_c:t_taiutc` |
| `taiut1` / `ut1tai` | `tai=(2453750.5,0.892482639)`, `dut1=-32.6659`; обратный `ut1=(2453750.5,0.892104561)` | `ut1=(2453750.5,0.8921045614537037037)`; `tai=(2453750.5,0.8924826385462962963)` | `1e-12` | `t_erfa_c:t_taiut1/t_ut1tai` |
| `utcut1` / `ut1utc` | UTC/UT1 контроль | значения `t_erfa_c` (`utcut1`: `0.8921045608981481481`; `ut1utc` при `dut1=0.3341`: `0.8921006941018518519`) | `1e-12` | `t_erfa_c` |
| `dat` | 2003-06-01, 2008-01-17, 2017-09-01 | `32.0`, `33.0`, `37.0` с | точно | `t_erfa_c:t_dat` |
| `gc2gd` WGS84 | `xyz=(2e6,3e6,5.244e6)` м | `lon=0.9827937232473290680`, `lat=0.97160184819075459`, `h=331.4172461426059892` | `1e-14` рад, `1e-8` м | `t_erfa_c:t_gc2gd` |
| `gd2gc` WGS84 | `(lon=0.9827937232473290680, lat=0.97160184819075459, h=331.4172461426059892)` | `(2e6,3e6,5.244e6)` м | `1e-6` м | обратный к предыдущему |

Примечания к таблице:

1. Для `t_pmat06`/`pnm`/`gast` фиксированная точность double на разных
   платформах может отличаться на несколько ulp; указанные допуски
   оставляют запас для внутренней portable-математики.
2. `pnm00b` приведён только чтобы явно предотвратить ошибку: наша
   модель `Iau2006_2000B` **не равна** ERFA `Pnm00b`; тестировать её
   нужно против композиции `Pfw06` + `Nut00b` (и против `Pmat06` +
   `Nut00b`). Для этапа 2 `pnm06a`/`xys06a`/`gst06a` уже совпадают с
   ERFA.
3. В тестах time-конверсий (`taitt`, `tttcg`, ...) использовать именно
   тестовые даты ERFA, а не только J2000: они проверяют перенос
   секунд/суток и знаки смещений.

**Как получить и зафиксировать golden.**

* Официальные значения копируются из `t_erfa_c.c` ERFA v2.0.1 без
  изменений (в тесте рядом с константой указывается имя `t_*` и тег).
  Файл `t_erfa_c.c` в репозиторий не вендорится; его SHA-256
  (`8a92d0099c48df31ca566bea881c19497dc295dba58dba7136cc2f8443c31f15`)
  и URL фиксируются в `data/erfa/PROVENANCE.md`.
* Композитные векторы (`gast` P03/2000B, `pnm` P03/2000B, `c2t`
  P03/2000B, геоцентрический `dtdb`) получаются однократным
  вспомогательным harness вне репозитория: клонировать ERFA на тег
  `v2.0.1` во временный каталог, собрать shared library без
  `erfaversion.c`/`t_erfa_c*.c` (например,
  `gcc -O2 -fPIC -shared -I src src/*.c -lm -o /tmp/liberfa.so` с
  исключением тестовых файлов) и вызвать нужные `era*` функции; для
  P03/2000B — `Pfw06` -> `Nut00b` -> `Fw2m`, затем `Bpn2xy`/`S06`/
  `C2ixys`/`Era00`/`Pom00`/`C2tcio`. Полученные числа записываются в
  `tests/golden_erfa.rs` с комментарием «ERFA v2.0.1 composition:
  ...», входными JD и допуском; harness в сборку/CI не входит.
* Допуски: для прямых ERFA-векторов — из таблицы выше; для композитных
  — не строже `2e-12` рад для углов/матриц и `1e-13` с для `dtdb`,
  чтобы покрыть различия portable-математики на разных платформах.
* Любое изменение таблиц/формул требует повторного прогона golden и
  `cargo xtask erfa check`; новые golden не принимаются без указания
  источника и версии ERFA.

### 5.2. Специальные тесты UTC, leap seconds, EOP

* Leap table: `1972-01-01 → 10`, `1972-07-01 → 11`, `1999-01-01 → 32`,
  `2006-01-01 → 33`, `2017-01-01 → 37`; до 1960 — `LeapSecondUnknown`;
  `eraDat(1960,1,1)=0.943482` (drift-формула!), `(1966,1,1)=4.31317`,
  `(1968,2,1)=6.185682` — сверить с эталонным harness (эти значения
  получены вызовом ERFA v2.0.1 `eraDat`, не путать с `delat` в таблице).
* `2016-12-31` — leap day (длина 86401 с), `2017-01-01` — обычный.
  Проверить:
  * `UTC 2016-12-31 23:59:59` → TAI `2017-01-01 00:00:35`;
  * `UTC 2016-12-31 23:59:60.0` → TAI `2017-01-01 00:00:36.0`;
  * `UTC 2016-12-31 23:59:60.5` → TAI `2017-01-01 00:00:36.5`;
  * `UTC 2017-01-01 00:00:00` → TAI `2017-01-01 00:00:37`;
  * обратные переходы дают те же UTC, включая `23:59:60.5`;
  * `23:59:60` на не-leap дне (`2016-12-30`, `2017-01-01`) отклоняется
    с `NotLeapSecond`; `sec=86401` на leap day
    переносится в `2017-01-01 00:00:00 UTC`;
  * `checked_add_utc(TimeDelta(1 s))` от `23:59:59` даёт `23:59:60`,
    ещё один — `00:00:00` следующих суток; `difference_utc` между этими
    эпохами равен 2 с.
* EOP: синтетические сэмплы на 2016-12-31 (`mjd_utc=57753`,
  `ut1_minus_utc=-0.4`, `tai_minus_utc=36`) и 2017-01-01 (`57754`,
  `ut1_minus_utc=+0.6`, `tai_minus_utc=37`) дают
  `ut1_minus_tai = -36.4` в обоих сэмплах; `EopTable::at` для TAI
  внутри интервала возвращает непрерывную линейную функцию без скачка;
  `tai_to_ut1` и `ut1_to_tai` взаимно обратны с точностью `< 1e-9` с;
  запрос до/после покрытия — `MissingEop`; неупорядоченные сэмплы —
  `InvalidTable`.
* Валидация EOP/leap (`tests/validation.rs`): `EopTable::new` отклоняет
  пустые `samples`/`id`, выход `mjd_utc` за диапазон эпох, неубывание дат,
  не-конечные/выходящие за `|UT1−UTC| <= 2 с`, `|xp|,|yp| <= 1″`,
  `|dx|,|dy| <= 100 mas` значения; включительные границы принимаются.
  `Eop::new` отклоняет не-конечные поля, `|UT1−TAI| > 1000 с` и
  нефизическую ориентацию. `LeapTable::new` отклоняет пустые таблицы/id,
  даты вне диапазона эпох, не-конечные значения, `|offset| > 100 с`,
  `|rate| > 1 с/сутки`, не-возрастающие `mjd` и шаг не `+1 с` (включая
  отрицательный/неединичный leap second).
* `Epoch::<Utc>::jd_parts`/`from_jd_parts` внутри `23:59:60`: пара `(d1,d2)`
  для `2016-12-31T23:59:60.5` совпадает с `2017-01-01T00:00:00.5`;
  `from_jd_parts` восстанавливает вторую метку (необратимость
  зафиксирована в rustdoc и тесте).
* Проверить, что `UTC → UT1` реализовано через TAI: при подмене
  `ut1_minus_utc` на скачок +1 на leap day результат `UT1` остаётся
  непрерывным (в пределах изменения EOP), а не прыгает на +1 с.

### 5.3. Свойства, календарь и no_std

* **Календарь:** григорианские переходы 1900 (не leap), 2000 (leap),
  2100 (не leap); юлианский 1900 (leap); MJD↔YMD roundtrip на сетке
  -4799..9999; 1582-10-04 Julian / 1582-10-15 Gregorian; невалидные
  месяцы/дни/часы; ISO parse→format→parse с `Z`, дробными секундами,
  leap second; отказ от `+03:00`/`24:00`/мусора.
* **Нормализация:** `sec` отрицательный/больше суток, перенос через
  границы лет и `MIN_DAY`/`MAX_DAY`; `NaN`/`±∞` → `NonFinite`; `-0.0`
  нормализуется; `sec=86400.999...` на обычном дне отклоняется.
  Экстремальные конечные значения (`i64::MIN/MAX`, `1e30`, `1e308`,
  `f64::MAX`) отклоняются `OutOfRange`/`NonFinite` без паники и зацикливания;
  внутренняя бесцикловая нормализация насыщает `day` и оставляет конечные
  секунды в `[0, 86400)`.
* **Математика:** `fmod` побитово совпадает с IEEE `%` на случайных
  конечных парах (включая субнормали и огромные отношения) и возвращает
  `NaN` для `NaN`/`±Inf` делимого/нулевого делителя; `sin_cos` точен
  (≤ 4 ULP в рабочем диапазоне ±10^7, ≤ 16 ULP на крупных аргументах,
  включая `1e308`), конечен для любого конечного входа (Payne–Hanek за
  пределами Cody–Waite) и даёт `(NaN, NaN)` на нефинитных входах.
* **Шкалы:** roundtrip TAI↔TT↔TCG, TT↔TDB↔TCB на сетке дат
  (1800, 1900, 1950, 2000, 2050, 2100, 2200); ошибка roundtrip ≤ 1 нс;
  монотонность `to_tdb`/`to_tt` (для разумных шагов); независимость от
  разбиения `(d1,d2)` в `from_jd_parts`.
* **Матрицы:** ортогональность и `det=1`; `Transform::then` и `inverse`
  на случайных/детерминированных тройках углов; derivative против
  конечных разностей; `apply_state_per_day` vs `per_second`;
  `is_orthonormal` возвращает `false` для не-конечных элементов и
  `tol <= 0`/`NaN`/`Inf`.
* **WGS84:** roundtrip geodetic→ITRS→geodetic на точках экватора,
  полюсов, средних широт, отрицательных высот; полюс `p2≈0`; выброс
  `NaN`, `|lat| > π/2`, `|height| > 1e9`, `|x|,|y|,|z| > 1e10` →
  `GeodeticDomain`.
* **Векторы/матрицы:** не-конечные входы `Transform` не валидируются
  (как `Cartesian` в `octant-core`) — задокументировать; валидируются
  только углы/эпохи/геодезия.
* **Property-тесты без новых зависимостей:** детерминированный
  xorshift/LCG-генератор в `tests/property.rs` (как в существующих
  property-тестах workspace); проверить инварианты на 10^4–10^5
  выборках. Fuzz-цели (позже, если нужно) — только парсер ISO и
  `EopTable::new`, без сети/unsafe.
* **CI-матрица:** `cargo test -p octant-time -p octant-frames
  --no-default-features`; `--features iau2000a` (этап 2); сборка
  `thumbv7em-none-eabihf` для обоих крейтов и
  `octant --no-default-features --features frames` (и с `iau2000a`);
  `RUSTDOCFLAGS=-D warnings cargo doc --workspace --all-features`;
  `clippy -D warnings`; `cargo fmt --check`; `unsafe-audit` (добавить
  новые `forbid`-проверки); `check-crate-contents.sh`; `erfa check`.
  `force-scalar`/`libm` для новых крейтов не имеют кода-ветвлений, но
  сборки фасада с этими фичами должны остаться зелёными.

---

## 6. Этапность, задачи и риски

### 6.1. Объём первой итерации

**Входит:**

1. `octant-time` целиком: `Epoch<S>`, календарь Julian/Gregorian,
   `TimeDelta`, шкалы TAI/TT/TDB/TCG/TCB/UTC/UT1, полная TDB-таблица,
   встроенная `LeapTable`, `EopTable`/интерполяция UT1−TAI, ISO
   parse/format, мост `Epoch<Tdb>`↔`JulianDate<Tdb>`.
2. `octant-frames`: `Mat3`, `Rot3`, `Transform`, маркеры, `PnModel`
   с `Iau2006_2000B`, `obl06`, `pfw06`, `fw2m`, `nut00b`, `s06`, `NPB`,
   `Pmat06`, `ERA/GMST06/GAST`, CIO/Q/CIRS, `pom00`, GCRS↔ITRS,
   ICRS↔EquatorJ2000/EclipticJ2000/EquatorOfDate/TrueEquatorOfDate,
   WGS84 geodetic↔ITRS, аналитические производные из таблицы 3.6.
3. Данные/провенанс/генератор/CI/лицензии из раздела 4.
4. Golden и property-тесты из раздела 5.

**Не входит (вторая итерация):**

* `PnModel::Iau2006_2000A` + `nut00a.c`/таблицы (`iau2000a`), при
  необходимости `xy06.c`/`eect00.c`;
* `observer_gcrs` (API можно объявить, но не выпускать в MVP, если не
  успевается; зависит только от WGS84 и GCRS↔ITRS) и видимые места;
* топоцентрическая часть `dtdb` (нужны UT1, долгота, u,v);
* загрузка/парсинг EOP (`finals2000A`/C04) вне библиотеки, кэш,
  CLI-утилита; `EopTable` в MVP наполняет вызывающий;
* `EclipticOfDate`/другие системы, IAU 1976/2000A-совместимые режимы,
  GRS80/WGS72, рефракция/аберрация/световое время.

### 6.2. Разбиение на задачи и владение файлами

Параллелить чтение/анализ и независимые тестовые файлы можно, но записи
в общие `Cargo.toml`/`lib.rs`/CI — только одним владельцем.

| Задача | Исполнитель | Владеет файлами (никто другой не пишет) | Зависит от |
|---|---|---|---|
| T0. Данные/генератор ERFA | сильный/средний на `deepseek-4.1-flash` | `data/erfa/**`, `xtask/src/erfa/**`, `xtask/src/main.rs`, `scripts/check-crate-contents.sh` (добавление крейтов), `.github/workflows/ci.yml` (job erfa) | — |
| T1. `octant-time` ядро | senior (`deepseek`) | `crates/octant-time/src/{lib,epoch,calendar,scale,leap,tdb,math,error}.rs`, `crates/octant-time/Cargo.toml`; **не** редактирует `tables.rs` (генерируется T0) | T0 (для таблиц), интерфейсы из раздела 2 |
| T2. `octant-frames` ядро | senior (`deepseek`) | `crates/octant-frames/src/{lib,mat,rot,frame,fw,nutation,math_bridge,error}.rs`, `Cargo.toml`; **не** редактирует `tables.rs` | T0, T1 (API); можно начинать с `Mat3/Rot3` и P03 без T1 |
| T3. EOP/UT1 + WGS84/наблюдатель | middle/senior (`deepseek`) | `crates/octant-time/src/eop.rs`, `crates/octant-frames/src/{s06,sidereal,ciel,terrestrial,geodetic,observer}.rs` | T1, T2; после согласования интерфейсов |
| T4. Верификация | senior-тестировщик (`deepseek`, golden) + middle (`beam-free`, рутинные unit-тесты) | `crates/octant-time/tests/**`, `crates/octant-frames/tests/**` (разные файлы на разных исполнителей); golden — только senior | T1–T3 по мере готовности; можно заранее писать таблицы тестов из раздела 5 |
| T5. Фасад/документация/лицензии | senior-архитектор/документатор (`beam-free` — черновики, `deepseek` — факт-чекинг) | `crates/octant/Cargo.toml`, `crates/octant/src/lib.rs`, корневой `Cargo.toml`, `NOTICE`, `docs/licenses.md`, `docs/architecture.md`, `.gitattributes`, crate-local `LICENSE-ERFA` | T1–T4 |

Правила: никто, кроме T0, не пишет `tables.rs`; T5 единолично правит
`crates/octant/Cargo.toml` и корневой `Cargo.toml`; CI-файл — один
владелец (T0 или T5), чтобы не было конфликтов. T2 может использовать
временные заглушки только в своих тестах, не коммитить `TODO`;
интеграция T1→T2→T3 — последовательная по границам API, внутри задач
параллелить файлы.

### 6.3. Риски и меры

| Риск | Проявление | Мера |
|---|---|---|
| Знаки/порядок матриц ERFA | `fw2m`, `pom00`, `c2ixys`, `GCRS→ITRS` дают транспонированные/неверные знаки | Зафиксировать порядок в разделе 3; golden `pmat06`/`pom00`/`c2t`; тест `M·v` на известных векторах и finite-difference derivative |
| Неверная модель 2000B | Сравнение с `Pnm00b` даёт расхождение и путаницу | Явно указано: наша модель `Pfw06`+`Nut00b`, отдельные golden; `Pnm00b` только справочно; тесты на компоненты |
| Ошибка производных | Скорости после поворота неверны на порядки | Аналитические формулы для P03/нутации/Q/ERA; центральные разности; `rate` только per-day; документировать нулевые `Wdot/sdot` |
| Ручной набор таблиц | Скрытая опечатка в 787/77/66 терминах | Только генерация из вендоренного ERFA; `erfa check` в CI; SHA-256; проверка длин |
| Расхождение `data/erfa`/лицензий | Нарушение BSD-3 или утечка C в `.crate` | `LICENSE-ERFA` в каждом крейте; заголовки; `check-crate-contents.sh`; `PROVENANCE.md`; `cargo-deny` |
| no_std/математика | Ошибка sin/sqrt/atan2, зависимость от libm | Свой `math`; тесты против ERFA; запрет `mul_add`; сборка `thumbv7em`; никаких внешних крейтов |
| Точность f64/два представления | Потеря 40 мкс при мосте с `JulianDate`; путаница шкал | Явный мост только на границе; внутри `Epoch`; тесты разбиения JD; документация |
| Leap seconds | Скачок 1 с в UT1, неверный 23:59:60, будущие даты | `UT1−TAI` интерполяция; отдельные тесты границ 2016/2017; политика future=last offset, `LeapSecondUnknown` для неизвестного leap |
| EOP | Скачок на границе таблицы, немонотонный inverse | Строгий `MissingEop` вне покрытия; линейная интерполяция в TAI; тест синтетического leap day; проверка `InvalidTable` |
| MSRV 1.85 / edition 2024 | Использование новых API | Явный MSRV; CI `cargo check --workspace --all-features --locked` на 1.85; только стабильные конструкции |
| Дефолтные фичи фасада | Неожиданное раздувание/ломание semver | `time`/`frames`/`frames-iau2000a` выключены по умолчанию; существующие default не трогать |
| Производительность TDB | 787 sin на каждую конверсию | Конвертировать на границах, не в горячих циклах теорий; при необходимости позже кэш/быстрая аппроксимация без изменения API |
| 2000A | Большие таблицы/время компиляции | Feature `iau2000a` выключен по умолчанию; таблицы генерируются отдельно; API `PnModel` уже стабилен |

---

## Приложение A. Константы и ссылки ERFA v2.0.1 (для реализации)

Все ссылки — на тег `v2.0.1`, коммит
`9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`.

* `erfam.h`: `D2PI`, `DAS2R`, `DMAS2R`, `DAYSEC`, `DJC`, `DJM`, `DJ00`,
  `DJM0`, `DJM00`, `DJM77`, `TTMTAI`, `ELG`, `ELB`, `TDB0`, `TURNAS`.
* `pfw06.c:eraPfw06`, `obl06.c:eraObl06`, `fw2m.c:eraFw2m` — формулы
  раздела 3.3.
* `nut00b.c:eraNut00b` — 77 терминов, `DPPLAN/DEPLAN`.
* `s06.c:eraS06` — 66 терминов и `sp[6]`; фундаментальные аргументы
  `fal03/falp03/faf03/fad03/faom03/fave03/fae03/fapa03`.
* `era00.c:eraEra00`, `gmst06.c:eraGmst06`, `eors.c:eraEors` — время.
* `pmat06.c:eraPmat06` (P03 bias+precession), `pnm06a.c:eraPnm06a`
  (этап 2), `c2i06a.c:eraC2i06a`, `c2ixys.c:eraC2ixys`, `pom00.c:eraPom00`,
  `c2tcio.c:eraC2tcio`, `gst06a.c:eraGst06a` (этап 2).
* `dtdb.c:eraDtdb`, `dat.c:eraDat`, `taitt.c`, `tttai.c`, `tttcg.c`,
  `tcgtt.c`, `tcbtdb.c`, `tdbtcb.c`, `utctai.c`, `taiutc.c`, `taiut1.c`,
  `ut1tai.c`.
* `gd2gce.c:eraGd2gce`, `gc2gde.c:eraGc2gde`, `eform.c:eraEform` —
  WGS84.
* `t_erfa_c.c` — источник golden-векторов; `LICENSE` — BSD-3-Clause.
