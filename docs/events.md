# Астрономические события: `octant-events`

`octant-events` — отдельный безусловно `no_std`-крейт для поиска событий по
замыканиям вызывающего: фаз Луны, соединений/противостояний по долготе или
прямому восхождению, минимальных угловых расстояний, наибольших элонгаций,
пересечений угловых функций и геометрической освещённости. Крейт
`#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`, не использует `alloc`,
`std`, `libm` и не зависит от эфемеридных крейтов. Проектная спецификация —
[`design/events.md`](design/events.md).

## 1. Что входит в MVP

Реализованы этапы S1–S2 спецификации и геометрическая освещённость:

- **Ядро поиска (S1):** валидация окна/опций, равномерная сетка TDB,
  adaptive guard по угловому изменению, bracketing + Brent с бисекцией,
  golden-section/Brent-минимизация экстремумов, обнаружение касаний/плато,
  сортировка результатов, оценка знаков скоростей (ретроградность) внутри
  окна конечными разностями.
- **События (S2):**
  - `find_lunar_phases` — четыре главные фазы Луны (новолуние, первая
    четверть, полнолуние, последняя четверть) по разности видимых
    геоцентрических (или топоцентрических) эклиптических долгот даты;
  - `find_longitude_aspects` — соединения/противостояния по видимой
    эклиптической долготе даты или по видимому RA даты, включая несколько
    решений в ретроградной петле;
  - `find_minimum_separations` — локальные минимумы углового расстояния двух
    направлений (сближения/«аппульсы» в точечном приближении);
  - `find_greatest_elongations` — локальные максимумы элонгации тела от
    Солнца с признаком восточная/западная;
  - `find_angle_crossings` и `find_first_angle_crossing` — низкоуровневые
    корни `f(t) = 0 (mod 2π)` для собственных систем координат;
  - `Illumination` — фазовый угол, его косинус и доля освещённого диска.
- **Координатные помощники:** `Direction`, `DirectionPair`,
  `AngleCoordinate`, `true_equator_of_date`, `true_ecliptic_of_date`,
  `longitude_rad`, `right_ascension_rad`, `declination_rad`, а также
  `wrap_2pi`/`wrap_pi`.

Крейт **не** вызывает эфемериды сам: замыкание вызывающего возвращает пару
углов, пару направлений или вектор, а результат пишется в срез
`&mut [T]`. Геоцентрический/топоцентрический случай, выбор модели
прецессии-нутации и световое время определяются тем, как вызывающий
строит `ApparentPlace` через `octant-apparent`/`octant-observer`.

### Что отложено (не входит в MVP)

- **Видимая величина (S3):** `ApparentMagnitude`, модели Mallama & Hilton
  2018, H-G для астероидов, фотометрия Луны и таблицы коэффициентов —
  следующая фаза; в крейте их нет.
- **Затмения, покрытия, транзиты (S4):** солнечные/лунные затмения,
  покрытия Луной/астероидами, Besselian elements, лунный лимб, топоцентрия
  обстоятельств. `find_lunar_phases` возвращает **только фазу** и не
  предсказывает затмения.
- **Внешние эфемеридные golden-даты реальных фаз/соединений** (Meeus, USNO,
  NASA, Horizons, Astropy, Skyfield): в `octant-events` их нет, поскольку
  крейт не зависит от эфемерид. План верификации — интеграционные тесты в
  `octant-tests` с реальной цепочкой `ObserverState` + `apparent_body`/
  `apparent_star` + координатные помощники, с зафиксированными
  первоисточником, датами и допусками.
- Топоцентрические обстоятельства затмений, поиск по координатам
  наблюдателя, кометы/переменные звёзды/спутники планет как отдельные
  события — вне рамок.

## 2. Подключение и фичи

Крейт:

```toml
octant-events = { path = "crates/octant-events", default-features = false }
```

| Фича | По умолчанию | Действие |
|---|---|---|
| `default` | `[]` | ядро `no_std`; IAU 2006 P03 + IAU 2000B (`PnModel::Iau2006_2000B`) |
| `iau2000a` | нет | пробрасывает `iau2000a` в `octant-frames`/`octant-apparent`; открывает `PnModel::Iau2006_2000A` для координатных помощников |

Зависимости: `octant-time`, `octant-frames`, `octant-apparent` (все с
`default-features = false`). `octant-observer` не является зависимостью:
топоцентрия передаётся замыканием.

Фасад `octant`:

- фича `events` (не входит в `default`) подразумевает `apparent`, включает
  `octant-events` и реэкспортирует его как `octant::events`; не включает
  `std`/`libm`;
- `frames-iau2000a` пробрасывает `iau2000a` также в
  `octant-events?/iau2000a`, поэтому `PnModel::Iau2006_2000A` доступен в
  координатных помощниках при `events` + `frames-iau2000a`;
- `std` фасада не добавляет `std` в `octant-events`.

```toml
octant = { path = "crates/octant", default-features = false, features = ["events"] }
# При необходимости IAU 2006/2000A:
# features = ["events", "frames-iau2000a"]
```

При выключенной фиче `iau2000a` вызов `true_equator_of_date`/
`true_ecliptic_of_date` с `PnModel::Iau2006_2000A` возвращает
`EventsError::Frame(FrameError::ModelUnavailable)` (как и в
`octant-frames`).

## 3. Окно, опции и ошибки

### 3.1. Окно `[start, end)`

```rust
pub struct EventWindow {
    pub start: Epoch<Tdb>,
    pub end: Epoch<Tdb>,
    pub step: TimeDelta,
}
```

- Все замыкания принимают `Epoch<Tdb>` и возвращают события в `Epoch<Tdb>`.
  Внутри поиска используется смещение в секундах от `start` и checked-add
  к двухчастной эпохе, поэтому длинные окна и далёкие эпохи не теряют
  точность.
- Окно **полуоткрытое** `[start, end)`: корень/событие ровно в `start`
  включается, ровно в `end` — исключается (склейка соседних окон не даёт
  дубликатов).
- `EventWindow::new(start, end, step)` — явный шаг; `EventWindow::lunar`
  (шаг 0,25 сут = 21 600 с) — для Луны; `EventWindow::planetary` (шаг
  0,5 сут = 43 200 с) — для планет/Солнца/звёзд без Луны. Фактический шаг
  сетки `h = span / ceil(span / step)`; последний узел сетки — ровно
  `end`.
- Валидация: `start < end`, конечный положительный span, положительный
  конечный `step`; иначе `InvalidWindow`/`InvalidOptions`. `span/step` и
  число узлов ограничены `max_samples` (иначе `WindowTooLong`).
- Экстремумы (минимумы расстояния, максимумы элонгации) на границах окна
  не возвращаются — расширьте окно.

### 3.2. `SearchOptions`

```rust
#[non_exhaustive]
pub struct SearchOptions {
    pub max_iter: u32,               // 64, допустимо 1..=1024
    pub time_tol_seconds: f64,       // 1e-3
    pub value_tol: f64,              // 1e-10 (рад или безразмерно)
    pub angular_guard_rad: f64,      // π/4, (0, π/2)
    pub derivative_step_seconds: f64,// 60
    pub max_depth: u8,               // 8, >= 1
    pub max_samples: usize,          // 100_000, 2..=MAX_SAMPLES_HARD (1_000_000)
    pub max_events: usize,           // 256, 1..=MAX_EVENTS_HARD (65_536)
}
```

`SearchOptions` помечен `#[non_exhaustive]`; создавайте его через
`SearchOptions::default()` и меняйте публичные поля. Некорректные
(нефинитные/вне диапазона) значения → `InvalidOptions`.

### 3.3. Ошибки `EventsError<E>`

`#[non_exhaustive]`, `E` — ошибка замыкания (`Infallible` для помощников):

| Вариант | Смысл |
|---|---|
| `InvalidWindow` | `start >= end`, нефинитный/нулевой интервал или переполнение шкалы |
| `InvalidOptions` | нефинитный/вне диапазона `step`, допуск, лимит и т. п. |
| `WindowTooLong` | сетка требует больше `max_samples` или `span/step` не конечно |
| `TooManyEvents` | событий больше `max_events` или размера выходного среза |
| `BudgetExceeded` | adaptive guard/уточнение исчерпали бюджет `max_samples`/глубину |
| `NonFinite` | значение замыкания/направления/вектора не конечно |
| `OutOfRange` | выход за область определения (нулевой вектор, переполнение) |
| `Frame(FrameError)` | ошибка преобразования кадра/модели прецессии-нутации |
| `NoRoot` | в окне нет корня (single-root API) |
| `Ambiguous` | функция слишком быстра для сетки/guard либо касание/плато/вырожденная функция/неопределимый знак `east` |
| `NoConvergence` | Brent/golden-section не сошлись за `max_iter` |
| `Source(E)` | ошибка замыкания вызывающего (поиск немедленно прекращается) |

При успехе функции возвращают `usize` — число записанных событий; хвост
выходного среза не изменяется; события отсортированы по возрастанию
`epoch_tdb`. При `TooManyEvents` частичный результат не считается успехом.

## 4. API событий

### 4.1. Фазы Луны

```rust
pub enum Phase { NewMoon, FirstQuarter, FullMoon, LastQuarter }

impl Phase {
    pub fn longitude_target_rad(self) -> f64; // 0, π/2, π, 3π/2
}

pub struct PhaseEvent {
    pub epoch_tdb: Epoch<Tdb>,
    pub phase: Phase,
    pub tangential: bool,
}

pub fn find_lunar_phases<F, E>(
    window: EventWindow,
    moon_sun_longitudes: F,
    opts: SearchOptions,
    out: &mut [PhaseEvent],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<(f64, f64), E>;
```

Замыкание возвращает `(λ_Луны, λ_Солнца)` в радианах в одной системе — по
конвенции видимые геоцентрические (или топоцентрические) эклиптические
долготы даты. Фазы определяются условием
`λ_Луны − λ_Солнца = 0, π/2, π, 3π/2 (mod 2π)` — это альманашное
определение, а не моменты 50 % освещённости в точной 3D-модели. Все четыре
цели ищутся за один проход сетки (замыкание вызывается один раз на узел).
Новолуние/полнолуние/четверти не являются предсказанием затмений.

### 4.2. Соединения, противостояния и минимальные расстояния

```rust
pub enum Aspect { Conjunction, Opposition }

pub enum ConjunctionKind {
    EclipticLongitude,
    RightAscension,
    MinimumSeparation,
}

pub enum AngleCoordinate {
    EclipticLongitudeOfDate,
    RightAscensionOfDate,
}

pub struct ConjunctionEvent {
    pub epoch_tdb: Epoch<Tdb>,
    pub kind: ConjunctionKind,
    pub aspect: Aspect,
    pub coordinate: AngleCoordinate,
    pub value_rad: f64,
    pub rate_rad_per_day: f64,
    pub retrograde_a: bool,
    pub retrograde_b: bool,
    pub tangential: bool,
}

pub fn find_longitude_aspects<F, E>(
    window: EventWindow,
    coordinate: AngleCoordinate,
    aspects: &[Aspect],
    angles: F,
    opts: SearchOptions,
    out: &mut [ConjunctionEvent],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<(f64, f64), E>;
```

- `angles(t)` возвращает `(θ_A, θ_B)` в радианах в одной системе;
  `coordinate` задаёт тег и `ConjunctionKind` (`EclipticLongitude` или
  `RightAscension`), но поиск использует переданную пару углов.
  Соединение — `θ_A − θ_B ≡ 0 (mod 2π)`, противостояние — `≡ π`.
  Допустимы `aspects = &[Aspect::Conjunction]`, `&[Aspect::Opposition]` или
  оба; дубликаты в срезе игнорируются. Если `aspects` пуст — `Ok(0)`.
- Возвращаются все корни в окне хронологически, включая несколько решений
  в ретроградной петле. `value_rad` — общая долгота/RA `θ_A` (`[0, 2π)`) у
  соединения/противостояния; `rate_rad_per_day` — скорость `θ_A` по
  конечной разности `derivative_step_seconds` внутри окна (у границы —
  односторонняя), `retrograde_a/b` — знак скорости `θ_A`/`θ_B`
  (`rate < 0`), `tangential` — корень найден касанием без смены знака.
- Для RA-соединений `AngleCoordinate::RightAscensionOfDate` — тег
  `α` истинного равнодушения даты; равенство разности RA не зависит от
  общего сдвига уравнения начал, но вблизи полюсов RA-соединения плохо
  обусловлены — используйте минимальное угловое расстояние.

```rust
pub fn find_minimum_separations<F, E>(
    window: EventWindow,
    directions: F,
    opts: SearchOptions,
    out: &mut [ConjunctionEvent],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<DirectionPair, E>;
```

Замыкание возвращает пару единичных направлений в любой общей инерциальной
системе; `ρ(t) = atan2(‖a×b‖, a·b) ∈ [0, π]`. Возвращаются локальные
минимумы; `kind = MinimumSeparation`, `aspect = Conjunction`,
`coordinate = EclipticLongitudeOfDate` (номинальный тег — фактическая
система задаётся замыканием), `value_rad = ρ` (минимум), `rate_rad_per_day`
— численный наклон `ρ` в точке минимума (близок к нулю); ретроградные флаги
считаются по азимутам `atan2(y, x)` в системе вызывающего. Нулевой минимум
(точечное покрытие/транзит) всё равно находится; классификация покрытий —
S4. Постоянная/плоская функция даёт `Ambiguous`.

### 4.3. Наибольшие элонгации

```rust
pub struct GreatestElongation {
    pub epoch_tdb: Epoch<Tdb>,
    pub elongation_rad: f64,
    pub east: bool,
}

pub fn find_greatest_elongations<F, E>(
    window: EventWindow,
    directions: F,
    opts: SearchOptions,
    out: &mut [GreatestElongation],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<DirectionPair, E>;
```

`directions(t)` возвращает `(направление на тело, направление на Солнце)` в
**истинной эклиптике даты** (ось `x` к равноденствию, `z` к северному
полюсу эклиптики). Ищутся локальные максимумы угла `ρ` между направлениями.
Восток/запад: `east = ((u_sun × u_body) · z) > 0`, то есть
`0 < λ_тела − λ_Солнца < π` (вечерняя видимость); если z-компонента по
модулю `<= value_tol`, возвращается `Ambiguous`. Для нижних планет
(Меркурий, Венера) это наибольшие восточная/западная элонгации; для верхних
планет локальный максимум приближается к `π` у противостояния, и
восток/запад может стать неопределённым (`Ambiguous`). Экстремумы на
границах окна не возвращаются.

### 4.4. Произвольные угловые пересечения

```rust
pub struct CrossingEvent {
    pub epoch_tdb: Epoch<Tdb>,
    pub value_rad: f64,
    pub tangential: bool,
}

pub fn find_angle_crossings<F, E>(
    window: EventWindow,
    f: F,
    opts: SearchOptions,
    out: &mut [CrossingEvent],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<f64, E>;

pub fn find_first_angle_crossing<F, E>(
    window: EventWindow,
    f: F,
    opts: SearchOptions,
) -> Result<CrossingEvent, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<f64, E>;
```

Ищутся корни `wrap_pi(f(t)) = 0`; `CrossingEvent::value_rad` — обёрнутый
остаток в `(-π, π]`. `find_first_angle_crossing` останавливается на первом
по времени корне и возвращает `NoRoot`, если корня нет. Это низкоуровневый
примитив для собственных систем координат/условий.

## 5. Направления, координаты и освещённость

```rust
pub struct Direction(/* private [f64; 3] */);

impl Direction {
    pub fn new(v: [f64; 3]) -> Result<Self, EventsError<Infallible>>;
    pub fn from_unit(v: [f64; 3]) -> Result<Self, EventsError<Infallible>>;
    pub fn as_array(self) -> [f64; 3];
    pub fn dot(self, other: Self) -> f64;
    pub fn cross(self, other: Self) -> [f64; 3];
    pub fn separation(self, other: Self) -> f64;
}

pub struct DirectionPair { pub a: Direction, pub b: Direction }
```

`Direction::new` проверяет конечность/ненулевость и нормирует;
`from_unit` дополнительно требует длину в пределах `1 ± 1e-6`. `dot`
клэмпится в `[-1, 1]`, `separation` использует `atan2(‖a×b‖, a·b)`.

### 5.1. Из `ApparentPlace` в систему даты

```rust
pub fn true_equator_of_date(
    place: &octant_apparent::ApparentPlace,
    tt: octant_time::Epoch<octant_time::Tt>,
    model: octant_frames::PnModel,
    orient: octant_time::EarthOrientation,
) -> Result<Direction, EventsError<Infallible>>;

pub fn true_ecliptic_of_date(
    place: &octant_apparent::ApparentPlace,
    tt: octant_time::Epoch<octant_time::Tt>,
    model: octant_frames::PnModel,
    orient: octant_time::EarthOrientation,
) -> Result<Direction, EventsError<Infallible>>;

pub fn longitude_rad(dir: Direction) -> f64;          // [0, 2π)
pub fn right_ascension_rad(dir: Direction) -> f64;    // [0, 2π)
pub fn declination_rad(dir: Direction) -> f64;        // [-π/2, π/2]
```

Цепочка: `place.unit_cirs` → обратный `Q = gcrs_to_cirs(tt, model, orient)`
→ GCRS → `icrs_to_true_equator_of_date(tt, model)` → истинный экватор даты;
для эклиптики — поворот вокруг оси даты на `ε_true = obl06(tt) + Δε`, где
`Δε = nut00b(tt).deps` для `PnModel::Iau2006_2000B` и `nut06a(tt).deps`
для `PnModel::Iau2006_2000A` (под фичей `iau2000a`). Нутация в долготе
`Δψ` уже входит в `NPB` и повторно не добавляется. `place` должен быть
построен с теми же `tt`, `model`, `orient`; световое время, аберрация
(включая суточную) и солнечная дефлекция уже содержатся в `ApparentPlace`
и повторно не применяются. Нефинитные/не-единичные поля `place` →
`NonFinite`/`OutOfRange`; ошибка модели/кадра → `EventsError::Frame`.

Почему так: разность долгот двух тел инвариантна к общему повороту `Δψ`,
но зависит от выбора «эклиптика даты vs J2000» и от «долгота vs RA»;
принята альманашная конвенция видимых долгот даты. Для J2000 или
произвольной системы используйте свой замыкатель и низкоуровневый
`find_angle_crossings`/`find_longitude_aspects` (поле `AngleCoordinate` в
событии отражает номинальную конвенцию).

### 5.2. Освещённость

```rust
pub struct Illumination {
    pub phase_angle_rad: f64,  // [0, π]: 0 — полная фаза, π — новолуние/новый объект
    pub cos_phase_angle: f64,  // [-1, 1]
    pub fraction: f64,         // (1 + cos i) / 2 ∈ [0, 1]
}

impl Illumination {
    pub fn from_observer_vectors(
        body_from_observer: [f64; 3],
        sun_from_observer: [f64; 3],
    ) -> Result<Self, EventsError<Infallible>>;

    pub fn from_apparent_directions(
        body_dir: Direction,
        sun_dir: Direction,
    ) -> Result<Self, EventsError<Infallible>>;

    pub fn elongation_from_directions(
        body_dir: Direction,
        sun_dir: Direction,
    ) -> Result<f64, EventsError<Infallible>>;
}
```

- `from_observer_vectors` — точная геометрия по векторам «наблюдатель→тело»
  `B` и «наблюдатель→Солнце» `S` в одной системе/единицах: тело→наблюдатель
  `−B`, тело→Солнце `S−B`; `cos i = (−B)·(S−B)/(|B|·|S−B|)`. Нулевой
  вектор/совпадение — `OutOfRange`, нечисловые данные — `NonFinite`.
  Для точной освещённости предпочтительны геометрические векторы, а не
  только направления.
- `from_apparent_directions` — приближение «бесконечное расстояние»:
  `cos i = −(u_body · u_sun)`; для Луны ошибка фазового угла до ~0.15°.
- `elongation_from_directions` — угол между направлениями `[0, π]`
  (`= π − i` в приближении бесконечности).
- `acos` не используется: фазовый угол считается через `atan2` по
  `cos`/`sin` (устойчиво у 0 и π); `cos` клэмпится в `[-1, 1]`,
  `fraction = (1 + cos)/2`.

### 5.3. Как строится замыкание для реальной эфемериды

Схема (не компилируется без эфемеридных данных/наблюдателя): на каждую
эпоху `Epoch<Tdb>` вызывающий строит `ObserverState` (геоцентрический — с
`Site::new(0,0,0)`, или топоцентрический) и `ApparentPlace` для Луны,
Солнца, планеты или звезды через `octant-apparent`; затем переводит
`ApparentPlace` в направление даты `true_ecliptic_of_date(&place, tt,
model, orient)` и извлекает долготу `longitude_rad(dir)`. Для
`find_lunar_phases` замыкание возвращает `(λ_Луны, λ_Солнца)`; для
`find_longitude_aspects` — `(λ_A, λ_B)`; для
`find_minimum_separations`/`find_greatest_elongations` — `DirectionPair`.
Замыкание обязано быть чистым (одинаковый вход → одинаковый выход), не
вызываться вне `[start, end)` и возвращать все ошибки через `Err(E)`
(они попадут в `EventsError::Source(e)`).

Важно: точность события ограничена точностью выбранной эфемериды,
`PnModel`, EOP/leap и координатной цепочки. Крейт гарантирует только
численную сходимость скобки по времени к `SearchOptions::time_tol_seconds`
(по умолчанию 1 мс), а не физическую точность конкретной модели.

## 6. Примеры

Полностью исполняемый синтетический пример (без эфемерид): один синодический
месяц равномерного движения Луны относительно Солнца и геометрия
освещённости.

```rust
use std::f64::consts::PI;
use octant_events::{
    Direction, EventWindow, Illumination, Phase, PhaseEvent, SearchOptions,
    find_lunar_phases,
};
use octant_time::{Epoch, Tdb};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let synodic_days = 29.530_588_853_f64;
    let start = Epoch::<Tdb>::from_mjd(51_544.0)?;
    let end = Epoch::<Tdb>::from_mjd(51_544.0 + synodic_days)?;
    let window = EventWindow::lunar(start, end);
    let omega = 2.0 * PI / (synodic_days * 86_400.0);

    let mut out = [PhaseEvent {
        epoch_tdb: start,
        phase: Phase::NewMoon,
        tangential: false,
    }; 8];
    let count = find_lunar_phases(
        window,
        |epoch| -> Result<(f64, f64), core::convert::Infallible> {
            let seconds = epoch.difference(start)
                .expect("finite difference")
                .to_seconds();
            Ok((omega * seconds, 0.0))
        },
        SearchOptions::default(),
        &mut out,
    )?;
    // [start, end): новолуние в start включено, новолуние в end исключено.
    assert_eq!(count, 4);
    println!("phases in one lunation: {count}");
    for event in out.iter().take(count) {
        println!("{:?} at {:?}", event.phase, event.epoch_tdb);
    }

    // Освещённость по направлениям: тело в противофазе Солнцу — полная фаза.
    let sun = Direction::new([1.0, 0.0, 0.0])?;
    let body = Direction::new([-1.0, 0.0, 0.0])?;
    let full = Illumination::from_apparent_directions(body, sun)?;
    assert!((full.fraction - 1.0).abs() < 1e-12);
    println!("full fraction = {:.3}", full.fraction);
    Ok(())
}
```

Обратите внимание: в примере один синодический месяц содержит новолуние в
`start`, первую четверть, полнолуние и последнюю четверть; новолуние в
`end` не входит из-за полуоткрытого окна, поэтому `count = 4`. На два
месяца (как в doc-тесте крейта) приходится 8 событий.

Минимальный пример соединения по эклиптической долготе:

```rust
use octant_events::{
    AngleCoordinate, Aspect, ConjunctionEvent, ConjunctionKind,
    EventWindow, SearchOptions, find_longitude_aspects,
};
use octant_time::{Epoch, Tdb};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start = Epoch::<Tdb>::from_mjd(51_544.0)?;
    let end = Epoch::<Tdb>::from_mjd(51_544.0 + 1.0)?;
    let window = EventWindow::planetary(start, end);
    let mut out = [ConjunctionEvent {
        epoch_tdb: start,
        kind: ConjunctionKind::EclipticLongitude,
        aspect: Aspect::Conjunction,
        coordinate: AngleCoordinate::EclipticLongitudeOfDate,
        value_rad: 0.0,
        rate_rad_per_day: 0.0,
        retrograde_a: false,
        retrograde_b: false,
        tangential: false,
    }; 4];
    let count = find_longitude_aspects(
        window,
        AngleCoordinate::EclipticLongitudeOfDate,
        &[Aspect::Conjunction],
        |epoch| -> Result<(f64, f64), core::convert::Infallible> {
            let days = epoch.difference(start)
                .expect("finite difference")
                .to_seconds() / 86_400.0;
            Ok((0.5 * days, 0.0))
        },
        SearchOptions::default(),
        &mut out,
    )?;
    // Соединение в start (включено); второе на дне 2 не входит в окно.
    assert_eq!(count, 1);
    println!("conjunctions: {count}");
    Ok(())
}
```

## 7. Верификация и ограничения

- В крейте — синтетические и аналитические тесты
  (`tests/events_synthetic.rs`, `root_search.rs`, `extrema.rs`,
  `geometry_coords.rs`, `properties.rs`): равномерные фазы за две лунации,
  полуоткрытое окно/склейка, полиномиальные корни, разрыв `wrap` без
  ложного корня, касания/плато (`Ambiguous`), несколько корней в
  ретроградной петле, восток/запад элонгаций, минимальные расстояния,
  геометрия освещённости, координатная цепочка против
  `octant-frames`/`octant-apparent` (включая `Iau2006_2000A` под фичей
  `iau2000a`), детерминированные property-проверки без паник и
  ограничений бюджета.
- Внешние golden-даты реальных фаз/соединений/элонгаций в этот крейт не
  встроены и в текущем MVP не проверяются: для них нужна реальная
  эфемерида (`ObserverState` + `apparent_body`/`apparent_star`), а
  крейт намеренно не зависит от эфемеридных/данных-крейтов. План —
  отдельные интеграционные тесты в `octant-tests` с записанным
  первоисточником (Meeus гл. 48/49, USNO/NASA, JPL Horizons,
  Astropy/Skyfield) и допуском, учитывающим выбранную эфемериду. Числа
  golden-дат в документации не выдумываются.
- События задаются выбранной вызывающим цепочкой координат: по умолчанию
  рекомендуется видимая геоцентрическая эклиптическая долгота даты; RA
  даты — отдельная явная конвенция (`AngleCoordinate::RightAscensionOfDate`);
  J2000/произвольные системы — через собственные замыкания и
  `find_angle_crossings`.
- Топоцентрия не встроена: передайте топоцентрические
  `ApparentPlace`/замыкание; для Луны сдвиг фаз/соединений относительно
  геоцентрических может достигать часов, для планет — секунд–минут.
- Ограничения модели: нет планетных гравитационных дефлекторов и вторых
  релятивистских порядков (они ниже секунд для моментов событий), нет
  топоцентрической `TDB−TT`; `Epoch<Tdb>` — шкала событий, перевод в UTC —
  задача вызывающего.
- Тангенциальные/быстрые/плоские функции дают `Ambiguous` вместо
  угадывания; `max_iter`/`max_samples`/`max_depth` ограничивают бюджет;
  при `NoConvergence`/`BudgetExceeded`/`TooManyEvents` успешный результат
  не возвращается.
- Видимая величина (S3) и затмения/покрытия/транзиты/Besselian/лимб (S4)
  отложены; `find_lunar_phases` не является предсказанием затмения.

## 8. См. также

- [`design/events.md`](design/events.md) — архитектурная спецификация и
  обоснование решений.
- [`observer.md`](observer.md) — `octant-apparent`/`octant-observer`
  (видимые места, EOP/leap, восходы/заходы).
- [`astronomy.md`](astronomy.md) — время, системы отсчёта, IAU 2006/2000A.
- [`stars.md`](stars.md) — звёздный каталог `OCTSTR1`/`octant-stars`.
