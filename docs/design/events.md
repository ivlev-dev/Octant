# Астрономические события: архитектурная спецификация MVP `octant-events`

Статус: **проектная спецификация MVP (реализовано)**. Ветка `feat-astronomy`,
база `46e3bfc`; реализация находится в `crates/octant-events/**`, фича
фасада `events` и тесты синтетики/property — в `crates/octant-events/tests/`.
Отложенные S3/S4 и интеграционные эфемеридные golden-даты не реализованы и
описаны ниже как план; фактическое состояние API и ограничений —
[`../events.md`](../events.md).

Обозначения:

- **MVP** — объём первой реализации `octant-events` (этапы S1–S2 и
  геометрическая освещённость; см. §1).
- **TDB** — динамическое время, аргумент эфемеридных замыканий; все эпохи
  событий в публичном API — `Epoch<Tdb>`.
- **Видимое место** — `octant_apparent::ApparentPlace` (CIRS, световое
  время, аберрация, солнечная дефлекция, `Q`).
- **Проверено** — утверждение подтверждено кодом этого репозитория или
  явно указанным первоисточником в рамках подготовки документа.
- **Не проверено** — требует сверки исполнителем (обычно S5/S3/S4);
  такие места помечены явно и не должны попадать в публичные обещания
  точности.
- Все углы — радианы, если не сказано иное. Эпохи `Epoch<S>` —
  двухчастные (`day: i64` + `sec: f64`), как в `octant-time`.

---

## 0. Итоговые решения

| Вопрос | Решение | Обоснование |
|---|---|---|
| Крейт | Отдельный `octant-events`, безусловно `no_std`, `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`, без `alloc`/`std`/`libm` | События — слой поиска корней/экстремумов поверх координат; смешивать с `octant-apparent` (астрометрия) или `octant-observer` (EOP/рефракция/rise-set) не нужно. Отдельный крейт проще аудировать, тестировать и подключать опциональной фичей |
| Зависимости | `octant-time`, `octant-frames`, `octant-apparent` (`default-features = false`) | Нужны `Epoch`/`__math`, `PnModel`/вращения/`Q`/`NPB`/`obl06`, `ApparentPlace`. `octant-core` не требуется (математика берётся из `octant-time::__math`). `octant-observer` **не** зависит: топоцентрия приходит через замыкание; крейт не тянет парсеры EOP/leap |
| Знание эфемерид | Ноль: только замыкания `FnMut(Epoch<Tdb>) -> Result<..., E>` | Соответствует стилю `apparent_body`/`find_rise_set`; работает с VSOP87, ELP2000, SPK/JPL, каталогом, звёздами |
| MVP-события | Фазы Луны (4 вида); соединения/противостояния по видимой эклиптической долготе даты и по RA даты; минимальное угловое расстояние; наибольшие элонгации (локальные максимумы); `phase_angle`/`illumination_fraction` (геометрия) | Реализуемо за одну итерацию, не требует новых эфемерид/данных, проверяемо по Meeus/USNO/Horizons |
| Видимая величина | **Не в MVP**; S3 (следующая фаза) | Нужны сверенные таблицы Mallama & Hilton 2018, модель H-G, `exp/ln/tan` в `__math`, отдельный аудит коэффициентов и лицензий |
| Затмения/покрытия | **Не в MVP**; S4 (этап 2) с отдельной спецификацией | 3D-геометрия тени, топоцентрия, Besselian elements, лимб Луны, эталоны NASA Canon/IOTA; без верификации нельзя обещать точность |
| Координаты событий | По умолчанию: геоцентрические **видимые** эклиптические долготы даты (истинное равноденствие даты, `PnModel` вызывающего); RA — истинного экватора даты; допускается топоцентрия через то же замыкание | Совпадает с альманашной конвенцией соединений/фаз; различие долгот инвариантно к общей поправке нутации в долготе, но не к выбору «дата vs J2000» и не к замене долготы на RA |
| Поиск корней | Равномерная сетка + adaptive guard по угловому изменению + bracketing + Brent с бисекцией; экстремумы — golden-section/Brent-минимизация по тройке сетки | Наследует проверенный подход `find_rise_set`, но добавляет защиту от пропуска корней при слишком крупном шаге и работу с угловыми функциями без разрыва на `2π` |
| Ограничения ресурсов | `EventWindow { start, end, step }`, `SearchOptions` с `max_iter`, `time_tol_seconds`, `value_tol`, `max_samples`, `max_events`; вывод в `&mut [T]`; жёсткий потолок `MAX_SAMPLES_HARD = 1_000_000` | Zero-alloc, детерминизм, защита от случайного «повесить» no_std-цель |
| Ошибки | `EventsError<E>`: `InvalidWindow`, `InvalidOptions`, `WindowTooLong`, `TooManyEvents`, `BudgetExceeded`, `NonFinite`, `OutOfRange`, `Frame(FrameError)`, `NoRoot`, `Ambiguous`, `NoConvergence`, `Source(E)` | Типизированные, без `panic!`/`unwrap`; отсутствие событий в окне — не ошибка (`Ok(0)`), кроме single-root API |
| Фича фасада | `events = ["apparent", "dep:octant-events"]`; `frames-iau2000a` пробрасывает `octant-events?/iau2000a`; в `default` не входит | Не меняет существующих пользователей; no_std-сборки сохраняются |
| Эталоны | Meeus ch. 49/48, USNO/NASA таблицы фаз, независимые Skyfield/Astropy/Astronomy Engine + Horizons; допуски задаются с учётом эфемериды | Точность события ограничена эфемеридой; крейт обещает только численную сходимость `time_tol_seconds` |

---

## 1. Область MVP и границы

### 1.1. Что входит в MVP

1. **Ядро поиска (S1):**
   - валидация окна/опций; равномерная сетка по `Epoch<Tdb>` без потери
     точности (отсчёт от `start`, двухчастные эпохи);
   - поиск нулей скалярной функции с контролем знака на ячейке сетки;
   - adaptive guard: дробление ячейки, если угловое/векторное изменение
     между концами превышает порог (`angular_guard_rad`, по умолчанию
     `π/4`), с лимитом глубины/бюджета → `Ambiguous`;
   - Brent (обратная квадратичная интерполяция + секущая с защитой) с
     детерминированным fallback на бисекцию; критерий остановки — ширина
     скобки по времени `≤ time_tol_seconds`; `max_iter` → `NoConvergence`;
   - поиск экстремумов на тройках сетки + golden-section/Brent-минимизация;
   - обработка границ окна, узлов сетки, касаний, дубликатов, сортировка
     результатов; ретроградность/скорости — центральные/односторонние
     разности внутри окна.

2. **События (S2):**
   - `find_lunar_phases`: новолуние, первая четверть, полнолуние, последняя
     четверть — корни `λ_Луны − λ_Солнца = target (mod 2π)` по видимым
     геоцентрическим (или топоцентрическим) эклиптическим долготам даты;
   - `find_longitude_aspects` (соединения/противостояния по
     эклиптической долготе даты или RA даты): `λ_A − λ_B = 0` или `π`
     (mod 2π); возвращает все корни в окне (включая 2–3 соединения в
     ретроградной петле);
   - `find_minimum_separations`: локальные минимумы углового расстояния
     двух направлений (аппульс/минимальное сближение);
   - `find_greatest_elongations`: локальные максимумы элонгации тела от
     Солнца с признаком «восточная/западная» (для нижних планет — наибольшие
     элонгации; для верхних максимум совпадает с противостоянием и это
     документируется);
   - геометрия фазы/освещённости: `Illumination` (`phase_angle_rad`,
     `cos_phase_angle`, `fraction`) по векторам «тело→наблюдатель» и
     «тело→Солнце» (точно) или по двум видимым направлениям (приближение
     бесконечно удалённого Солнца).

3. **Координатные помощники:** перевод `ApparentPlace` (CIRS) в истинный
   экватор даты / истинную эклиптику даты / RA / долготу с использованием
   публичных `gcrs_to_cirs`, `pnm`/`icrs_to_true_equator_of_date`, `obl06`,
   `nut00b`/`nut06a`.

### 1.2. Что явно НЕ входит в MVP

- **Видимая величина** (планеты, Луна, астероиды, звёзды) — S3, см. §6.
- **Затмения и покрытия** (солнечные/лунные, покрытия Луной/астероидами,
  транзиты) — S4, см. §7. В MVP нет даже «предсказания затмения» по
  новолунию: `find_lunar_phases` даёт только фазу.
- **Топоцентрические обстоятельства затмений**, Besselian elements,
  лунный лимб, звёздные каталоги, поиск по координатам наблюдателя —
  S4.
- **Собственная реализация эфемерид, EOP/leap-парсеров, рефракции,
  rise/set** — используются существующие крейты.
- **Аллокации/итераторы с внутренней памятью**: только срезы
  `&mut [T]`; convenience-обёртки с `Vec` — задача пользователя/фасада
  с `std`, не этого крейта.
- **Кометы, переменные звёзды, спутники планет, события в
  нетривиальных системах отсчёта** — вне рамок.

### 1.3. Почему отдельный крейт, а не модуль `octant-apparent`/`octant-observer`

- `octant-apparent` отвечает за **одно** видимое место в **одну** эпоху и
  намеренно не знает ни о поиске по времени, ни о втором теле. Добавление
  поиска корней раздует минимальный астрометрический крейт и его аудит.
- `octant-observer` уже содержит поиск восходов/заходов, но привязан к
  EOP/leap-парсингу, погоде/рефракции и горизонту. События соединений/фаз
  не требуют наблюдателя вообще (геоцентрический случай), а топоцентрия
  нужна лишь как выбор замыкания. Зависимость `events → observer` тянула бы
  парсеры недоверенного ввода в чисто вычислительный крейт.
- Отдельный `octant-events` даёт независимую точку расширения (S3
  фотометрия, S4 затмения) без изменения публичного API уже выпущенных
  крейтов и без циклических зависимостей.

### 1.4. Граф зависимостей и Cargo

```text
octant-time ── octant-frames ── octant-apparent ── octant-events
       └───────────────┴──────────────────────────────┘
```

`crates/octant-events/Cargo.toml`:

```toml
[package]
name = "octant-events"
version = "0.1.0"
edition = "2024"
rust-version = "1.85"
license = "MIT OR Apache-2.0"
description = "Astronomical event searches (lunar phases, conjunctions, elongations, illumination) for Octant"
keywords = ["astronomy", "ephemeris", "events", "moon-phase", "no-std"]
categories = ["science", "no-std"]

[dependencies]
octant-time = { path = "../octant-time", version = "0.1.0", default-features = false }
octant-frames = { path = "../octant-frames", version = "0.1.0", default-features = false }
octant-apparent = { path = "../octant-apparent", version = "0.1.0", default-features = false }

[features]
default = []
# Пробрасывает IAU 2006/2000A для PnModel::Iau2006_2000A.
iau2000a = ["octant-frames/iau2000a", "octant-apparent/iau2000a"]

[lints]
workspace = true
```

В корневом `Cargo.toml`: `octant-events = { path = "crates/octant-events",
version = "0.1.0", default-features = false }` в `[workspace.dependencies]` и
`"crates/octant-events"` в `members`.

Фасад `crates/octant/Cargo.toml`:

```toml
octant-events = { workspace = true, optional = true }

events = ["apparent", "dep:octant-events"]
# существующая строка расширяется:
frames-iau2000a = [
  "frames",
  "octant-frames/iau2000a",
  "octant-apparent?/iau2000a",
  "octant-observer?/iau2000a",
  "octant-events?/iau2000a",
]
```

`std`, `mmap`, `copy-fallback`, `libm` в `octant-events` не пробрасываются:
крейт безусловно `no_std` и не имеет feature-зависимостей от `std`.
Реэкспорт в `octant`: `#[cfg(feature = "events")] pub use octant_events as events;`
(или точечные реэкспорты ключевых типов/функций; решение оформить в S5 по
стилю фасада, не ломая `events` как модуль).

---

## 2. Определения событий и координаты

### 2.1. Время и окно

- Аргумент всех замыканий — `Epoch<Tdb>`. Событие возвращается как
  `Epoch<Tdb>`.
- TDB−TT — миллисекундная периодическая величина (`octant-time`).
  Событие в TT отличается на `≤ ~2 мс`, что ниже `time_tol_seconds` по
  умолчанию (`1e-3 с` не гарантирует различимость TDB/TT на краю допуска —
  поэтому шкала фиксирована и документирована). Перевод в UTC — задача
  вызывающего (нужны leap seconds; для дат после 1972 — `LeapTable`, EOP
  не требуется, так как `UTC = TAI − leap` и `TT−TAI = 32.184 с`).
- Окно `[start, end)` — **полуоткрытое**: корень `t` включается, если
  `start ≤ t < end`. Корень ровно в `start` включается, ровно в `end` —
  нет; это устраняет дубликаты при склейке соседних окон. Сравнение —
  по точной двухчастной эпохе после уточнения, без «магического»
  прилипания к границе.
- Валидация: `start < end`, `span = end − start` конечен и `> 0`,
  `step > 0` конечен, `span / step` конечен. `n = ceil(span / step)`
  интервалов, фактические узлы равномерны с шагом `h = span / n`,
  `n + 1 ≤ max_samples` (иначе `WindowTooLong`). Последний узел —
  ровно `end`.
- Внутри поиска используется скалярное смещение `u` в секундах от `start`;
  эпоха восстанавливается через `start.checked_add(TimeDelta::from_seconds(u))`
  (ошибка → `OutOfRange`/`Source`-независимая `OutOfRange` для переполнения
  шкалы). Это сохраняет точность для далёких эпох и длинных окон.

### 2.2. Видимые места, геоцентрия и топоцентрия

Крейт **не** вызывает `apparent_body`/`apparent_star` сам и не строит
`ObserverState`: замыкание вызывающего возвращает либо направления/углы,
либо `ApparentPlace`-производные. Контракт:

- Входное замыкание должно быть **чистым** (одинаковый вход → одинаковый
  выход); кэширование внутри допустимо, если не меняет значений и не
  зависит от порядка вызовов. Крейт вправе вызывать замыкание на
  `start`, `end`, узлах, серединах интервалов при дроблении, в точках
  уточнения и в точках оценки производной; вне `[start, end]` вызовов
  **нет** (производная у границы — односторонняя).
- Все ошибки замыкания заворачиваются в `EventsError::Source(e)` и
  немедленно прекращают поиск (без «проглатывания»).
- Геоцентрический случай: вызывающий строит `ApparentPlace` для
  геоцентра (в текущем API — `ObserverState` с `Site::new(0,0,0)`,
  нулевой широтой/долготой/высотой; суточная аберрация и параллакс при
  этом отсутствуют, `dx/dy` влияют лишь на `Q` на уровне долей mas) и
  `ApparentBodyOptions::default()`. Требование EOP/leap для
  `ObserverState` — свойство текущего API `octant-apparent`, не
  `octant-events`.
- Топоцентрический случай: то же замыкание строит `ObserverState` в
  точке наблюдения (с EOP/leap) на каждой итерации; события получаются
  топоцентрическими (для Луны сдвиг фаз/соединений относительно
  геоцентрических — часы; для планет — секунды–минуты).
- Звёзды: `apparent_star(&star, &observer, model)` даёт `ApparentPlace`;
  звёздный каталог/парсер не нужен — `Star` уже есть в `octant-stars`.
  Соединения/минимальные расстояния Луны/планет со звездой и покрытия —
  через те же замыкания (покрытие как событие — S4).

### 2.3. Системы координат и роль прецессии/нутации

Из `ApparentPlace { ra_cirs_rad, dec_cirs_rad, unit_cirs, .. }` (CIRS):

1. **GCRS/ICRS:** `Q = gcrs_to_cirs(tt, model, orient)`;
   `p_gcrs = Q.inverse().apply_position(unit_cirs)`.
2. **Истинный экватор и равноденствие даты:**
   `p_true = icrs_to_true_equator_of_date(tt, model).apply_position(p_gcrs)`.
   Здесь `tt` — TT-эпоха наблюдения (у `ObserverState` есть `tt()` и
   `model()`; `orientation()` даёт `orient`). Для согласованности `orient`
   должен быть тем же, что использовался при построении `ApparentPlace`
   (для геоцентрического расчёта с нулевыми EOP — нулевой).
   `α = atan2(p_true[1], p_true[0]) mod 2π`, `δ = atan2(p_true[2], sqrt(x²+y²))`.
3. **Истинная эклиптика даты:** `ε_true = obl06(tt) + Δε`, где `Δε` —
   `nut00b(tt).deps` для `PnModel::Iau2006_2000B` и `nut06a(tt).deps`
   для `PnModel::Iau2006_2000A` (последнее — под фичей `iau2000a`);
   `Δψ` в долготу явно не добавляется, потому что `NPB` уже включает
   нутацию. Поворот экватор→эклиптика:
   `x' = x`, `y' = y cos ε_true + z sin ε_true`,
   `z' = −y sin ε_true + z cos ε_true`;
   `λ = atan2(y', x') mod 2π`, `β = atan2(z', sqrt(x'²+y'²))`.

Почему так:

- **Нутация в долготе `Δψ`** — общий поворот вокруг оси полюса даты; в
  разности долгот двух тел она сокращается (при одинаковом `model` и
  одинаковой форме цепочки), поэтому фазы/соединения по `Δλ` к ней
  нечувствительны (остаточный эффект — через `Δε` и широту).
- **Нутация в наклонности `Δε`** меняет `λ` тел с `β ≠ 0`
  (максимум `~Δε·tan β`; у Луны `β ≤ 5.1°`, `Δε ≤ 9.2″` → до `~0.8″`,
  что для Луны `~1.5 с` времени события). Используется истинная
  эклиптика даты, поэтому эффект учтён последовательно.
- **Прецессия** (`~50.3″/год` по долготе) сдвигает обе долготы почти
  одинаково, но выбор «эклиптика даты vs J2000» меняет моменты
  соединений на секунды–минуты для тел с заметной широтой (и на
  существенно большее время при сравнении с RA-соединениями).
  Альманашная конвенция соединений/фаз — **видимые долготы даты**;
  она и принята по умолчанию.
- **RA vs долгота:** соединение по RA — другое событие (проекция на
  небесный экватор); оно может отличаться на часы и даже иметь другое
  число решений в ретроградной петле. Поэтому вид координаты — явное
  поле `AngleCoordinate` в событии и параметр функции.
- Для **RA-соединений** различие «CIRS RA vs RA истинного равноденствия
  даты» — общий сдвиг на уравнение начал `EO` (не зависит от тела), поэтому
  разность `α_A − α_B` (и моменты равенства) в CIRS и в системе даты
  совпадают; в API возвращается поле `coordinate: RightAscensionOfDate`,
  а помощник даёт именно RA истинного равноденствия даты для отчётности.
  Вблизи полюсов RA-соединения плохо обусловлены — документируется;
  для произвольных тел вызывающий может использовать минимальное угловое
  расстояние.
- **Широта/долгота в J2000:** если пользователю нужна фиксированная
  система J2000, он передаёт свои замыкания, вычисленные через
  `icrs_to_ecliptic_j2000()`; функция поиска работает с любой парой
  углов, но поле `AngleCoordinate` должно отражать фактическую систему
  (см. §3.3, `AngleCoordinate::Custom` не вводится — документируется, что
  перечисленные варианты относятся к стандартным помощникам; для
  произвольной системы используется низкоуровневый `find_angle_crossings`).

**Точность CIRS↔GCRS:** `ObserverState`/`apparent_body` уже включают
световое время, аберрацию (включая суточную для топоцентра), солнечную
дефлекцию и `Q`. Повторно применять аберрацию/дефлекцию при переводе
CIRS→эклиптика нельзя — это только повороты. Планетные дефлекторы и
релятивистские поправки второго порядка вне MVP `octant-apparent`; их
вклад в моменты событий существенно ниже секунд.

### 2.4. Соединения, противостояния, элонгации

- **Соединение по долготе (`Conjunction`, `EclipticLongitude`):**
  `λ_A(t) − λ_B(t) ≡ 0 (mod 2π)`, где `λ` — видимые долготы в одной
  системе (по умолчанию истинная эклиптика даты). `λ_A = λ_B`.
- **Противостояние (`Opposition`, `EclipticLongitude`):**
  `λ_A(t) − λ_B(t) ≡ π (mod 2π)`; обычно `A` — планета/астероид, `B` —
  Солнце. Для произвольной пары это «аспект 180° по долготе», не более.
- **Соединение/противостояние по RA:** те же условия для `α_A − α_B`
  (`0`/`π`); вид координаты — `RightAscensionOfDate`.
- **Ретроградные петли:** у внешних планет возможны 3 соединения с
  Солнцем/другим телом за один сезон (два прямых и одно ретроградное);
  у пары планет — несколько решений. Поиск возвращает **все** корни в
  окне, хронологически; для каждого корня — знаки скоростей `dλ/dt`
  (`retrograde_a/b`) и относительная скорость, вычисленные разностями
  внутри окна. Порог «стационарности» не вводится: знак при
  `|rate| < rate_eps` помечается `tangential`/неопределённым только если
  `|rate| ≤ value_tol/time_tol` — на практике станции не совпадают с
  соединениями; поле `retrograde` — `bool`, а `rate` — число, по которому
  вызывающий сам решает.
- **Минимальное угловое расстояние (`ConjunctionKind::MinimumSeparation`):**
  локальный минимум `ρ(t) = atan2(‖u_A × u_B‖, u_A · u_B) ∈ [0, π]` по
  единичным направлениям в общей инерциальной системе (обычно истинная
  эклиптика даты или GCRS; для внутренней геометрии безразлично).
  Это «аппульс»/тесное сближение; не путать с соединением по долготе:
  при большой широте тела моменты различаются. Если `ρ` достигает нуля
  (покрытие/транзит в точечном приближении), минимум всё равно находится
  (функция имеет излом, но унимодальна в окрестности); классификация
  покрытия — S4.
- **Наибольшая элонгация (`GreatestElongation`):** локальные максимумы
  элонгации `ε(t) = angle(u_body, u_sun)` по направлениям из истинной
  эклиптики даты (ожидается для нижних планет — Меркурий, Венера; для
  верхних максимум `≈ π` около противостояния — документируется, не
  запрещается). `east = (λ_body − λ_sun) mod 2π ∈ (0, π)` (тело восточнее
  Солнца — вечерняя видимость); проверяется по знаку z-компоненты
  `u_sun × u_body` в эклиптической системе даты. Максимум в границах
  окна не является внутренним и не возвращается (расширьте окно).

### 2.5. Фазы Луны; фаза и освещённость

- **Фазы Луны** определяются по разности **видимых геоцентрических
  эклиптических долгот даты**:
  `Δλ(t) = λ_Луны(t) − λ_Солнца(t)` (нормализуется по модулю `2π`):
  `NewMoon: 0`, `FirstQuarter: π/2`, `FullMoon: π`, `LastQuarter: 3π/2`.
  Это стандартное альманашное определение (Meeus ch. 49); оно **не**
  совпадает тождественно с моментом «50 % освещённости» в точной 3D-модели
  (см. ниже) и не является моментом экстремума элонгации/освещённости.
- `Δλ` для Луны–Солнца монотонно возрастает (средняя скорость
  `360°/29.530588853 сут ≈ 12.19°/сут`; мгновенная ~11–14.5°/сут),
  поэтому каждому значению target соответствует ровно один корень за
  синодический месяц; тем не менее поиск использует общий алгоритм с
  контролем знака/охранным шагом, не полагаясь на монотонность.
- **Фаза/освещённость тела** — отдельные геометрические величины:
  - Из векторов в одной системе и единицах (например, AU, от наблюдателя):
    `B` — вектор наблюдатель→тело, `S` — наблюдатель→Солнце.
    Вектор тело→наблюдатель `= −B`, тело→Солнце `= S − B`.
    `cos i = (−B)·(S − B) / (‖B‖·‖S − B‖)` — точный косинус фазового
    угла `i ∈ [0, π]` в точке тела (`i = 0` — полная фаза, `i = π` —
    новолуние/новый объект). Численно устойчиво:
    `i = atan2(‖(−B)×(S−B)‖, (−B)·(S−B))`; деление на нулевые длины →
    `OutOfRange`, нечисловые → `NonFinite`.
  - Приближение по видимым направлениям (Солнце и тело на бесконечности
    от наблюдателя): `u_b` — наблюдатель→тело, `u_s` — наблюдатель→Солнце;
    `cos i ≈ −(u_b · u_s)` (эквивалентно `i ≈ π − ε`, где `ε` — элонгация).
    Для Луны это даёт ошибку фазового угла до `~0.15°` (конечность
    расстояния до Солнца/Луны); для планет — много меньше, но для
    отчётности предпочтительна векторная форма.
  - Доля освещённого диска: `fraction = (1 + cos i) / 2 ∈ [0, 1]`.
  - В `Illumination` хранятся `phase_angle_rad`, `cos_phase_angle`
    (клэмп `[−1, 1]` после деления), `fraction`. `acos` не используется
    (в `__math` его нет и он теряет точность у 0/π — `atan2` устойчив).

---

## 3. API-эскиз

Все публичные типы — `#[derive(Clone, Copy, Debug, PartialEq)]` (где
уместно `Eq`); `#[non_exhaustive]` у ошибок и расширяемых перечислений.
Крейт не использует `alloc`, `std`, `libm`, `unsafe`, `panic!`, `unwrap`,
`expect`, индексирование без проверки. Примеры ниже — сигнатуры, не
готовый к компиляции код.

### 3.1. Ошибки, окно, опции

```rust
use core::convert::Infallible;
use octant_time::{Epoch, Tdb, TimeDelta};

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventsError<E = Infallible> {
    /// start >= end, нулевой/неконечный интервал или переполнение шкалы.
    InvalidWindow,
    /// Некорректный шаг/допуск/лимит итераций/размер буфера.
    InvalidOptions,
    /// Сетка требует больше max_samples (или span/step не конечно).
    WindowTooLong,
    /// Событий больше max_events или меньше, чем размер выходного среза.
    TooManyEvents,
    /// Adaptive guard/уточнение исчерпали бюджет samples или глубину.
    BudgetExceeded,
    /// Значение функции/направления не конечно.
    NonFinite,
    /// Выход за область определения (нулевой вектор, несовместимые данные).
    OutOfRange,
    /// Ошибка преобразования фрейма/модели прецессии-нутации (`PnModel`).
    Frame(octant_frames::FrameError),
    /// В окне нет корня (single-event API / явный refine без скобки).
    NoRoot,
    /// Касание/плато/слишком быстрая функция: нельзя однозначно отделить
    /// корни или обеспечить заявленную точность (в т.ч. вырожденная
    /// тождественно нулевая функция).
    Ambiguous,
    /// Brent/минимизация не сошлись за max_iter.
    NoConvergence,
    /// Ошибка входного замыкания.
    Source(E),
}

impl<E: core::fmt::Display> core::fmt::Display for EventsError<E> { /* ... */ }
impl<E: core::error::Error + 'static> core::error::Error for EventsError<E> { /* ... */ }

pub const MAX_SAMPLES_HARD: usize = 1_000_000;
pub const MAX_EVENTS_HARD: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EventWindow {
    pub start: Epoch<Tdb>,
    pub end: Epoch<Tdb>,
    /// Положительный конечный шаг; фактический шаг h = span/ceil(span/step).
    pub step: TimeDelta,
}

impl EventWindow {
    pub fn new(start: Epoch<Tdb>, end: Epoch<Tdb>, step: TimeDelta) -> Self;
    /// 0.25 сут (21600 с) — для фаз Луны и любых событий с Луной.
    pub fn lunar(start: Epoch<Tdb>, end: Epoch<Tdb>) -> Self;
    /// 0.5 сут (43200 с) — для планет/Солнца/звёзд без Луны.
    pub fn planetary(start: Epoch<Tdb>, end: Epoch<Tdb>) -> Self;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SearchOptions {
    pub max_iter: u32,            // 64
    pub time_tol_seconds: f64,    // 1e-3
    pub value_tol: f64,           // 1e-10 (рад для углов; безразмерно для скаляров)
    pub angular_guard_rad: f64,   // π/4
    pub derivative_step_seconds: f64, // 60
    pub max_depth: u8,            // 8
    pub max_samples: usize,       // 100_000
    pub max_events: usize,        // 256
}
impl Default for SearchOptions { /* значения выше */ }
```

Валидация опций (`InvalidOptions`): `max_iter ∈ [1, 1024]`,
`time_tol_seconds > 0`, `value_tol ≥ 0`, `angular_guard_rad ∈ (0, π/2)`,
`derivative_step_seconds > 0`, `max_depth ≥ 1`, `max_samples ∈ [2,
MAX_SAMPLES_HARD]`, `max_events ∈ [1, MAX_EVENTS_HARD]`. Все значения
должны быть конечными; `angular_guard_rad` не больше `π/2`, иначе
адаптивная защита бессмысленна.

### 3.2. Направления и координатные помощники

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Direction([f64; 3]);

impl Direction {
    /// Проверяет конечность/ненулевость и нормирует; ошибки — NonFinite/OutOfRange.
    pub fn new(v: [f64; 3]) -> Result<Self, EventsError<Infallible>>;
    pub fn from_unit(v: [f64; 3]) -> Result<Self, EventsError<Infallible>>;
    pub fn as_array(self) -> [f64; 3];
    pub fn dot(self, other: Self) -> f64;
    pub fn cross(self, other: Self) -> [f64; 3];
    /// Угол [0, π] через atan2(‖a×b‖, a·b).
    pub fn separation(self, other: Self) -> f64;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirectionPair {
    pub a: Direction,
    pub b: Direction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AngleCoordinate {
    /// Видимая долгота в истинной эклиптике даты (истинное равноденствие).
    EclipticLongitudeOfDate,
    /// Видимое RA в истинной системе экватора/равноденствия даты.
    RightAscensionOfDate,
}

/// CIRS ApparentPlace -> направление в истинном экваторе даты.
/// tt, model, orient должны соответствовать тем, с которыми получено place.
pub fn true_equator_of_date(
    place: &octant_apparent::ApparentPlace,
    tt: octant_time::Epoch<octant_time::Tt>,
    model: octant_frames::PnModel,
    orient: octant_time::EarthOrientation,
) -> Result<Direction, EventsError<Infallible>>;

/// CIRS ApparentPlace -> направление в истинной эклиптике даты.
pub fn true_ecliptic_of_date(
    place: &octant_apparent::ApparentPlace,
    tt: octant_time::Epoch<octant_time::Tt>,
    model: octant_frames::PnModel,
    orient: octant_time::EarthOrientation,
) -> Result<Direction, EventsError<Infallible>>;

/// Угол в [0, 2π) из направления (для эклиптики — λ, для экватора — α).
pub fn longitude_rad(dir: Direction) -> f64;
pub fn right_ascension_rad(dir: Direction) -> f64;
pub fn declination_rad(dir: Direction) -> f64;
```

Реализация `true_equator_of_date`/`true_ecliptic_of_date` — ровно цепочка
§2.3 через публичные `gcrs_to_cirs`, `Transform::inverse`,
`icrs_to_true_equator_of_date`/`pnm`, `obl06`, `nut00b`/`nut06a`.
Для `PnModel::Iau2006_2000A` без фичи `iau2000a` `pnm` вернёт
`FrameError::ModelUnavailable`; обёртка возвращает
`EventsError::Frame(FrameError)`, сохраняя причину. Ошибки входного
`ApparentPlace` (нефинитные/не-единичные поля) → `NonFinite`/`OutOfRange`.

### 3.3. События и функции поиска

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase { NewMoon, FirstQuarter, FullMoon, LastQuarter }

impl Phase {
    /// 0, π/2, π, 3π/2 — цель для λ_Луны − λ_Солнца по модулю 2π.
    pub fn longitude_target_rad(self) -> f64;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhaseEvent {
    pub epoch_tdb: Epoch<Tdb>,
    pub phase: Phase,
    /// true, если корень найден касанием (без смены знака) — см. §4.4.
    pub tangential: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aspect { Conjunction, Opposition }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConjunctionKind {
    EclipticLongitude,
    RightAscension,
    MinimumSeparation,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConjunctionEvent {
    pub epoch_tdb: Epoch<Tdb>,
    pub kind: ConjunctionKind,
    /// Для MinimumSeparation всегда Conjunction.
    pub aspect: Aspect,
    pub coordinate: AngleCoordinate,
    /// Общая долгота/RA (рад) для соединений/противостояний;
    /// для MinimumSeparation — минимальное угловое расстояние ρ (рад).
    pub value_rad: f64,
    /// d(value)/dt в рад/сутки (для MinimumSeparation — наклон ρ в точке
    /// экстремума, т.е. ~0 с точностью разностной оценки).
    pub rate_rad_per_day: f64,
    pub retrograde_a: bool,
    pub retrograde_b: bool,
    pub tangential: bool,
}

/// Все корни λ_A − λ_B = target (0 — соединение, π — противостояние)
/// для перечисленных аспектов; на одну ячейку/цель — не более одного корня
/// при соблюдении guard. Буфер заполняется по возрастанию эпохи.
pub fn find_longitude_aspects<F, E>(
    window: EventWindow,
    coordinate: AngleCoordinate,
    aspects: &[Aspect],
    mut angles: F, // возвращает (angle_a, angle_b) в радианах в одной системе
    opts: SearchOptions,
    out: &mut [ConjunctionEvent],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<(f64, f64), E>;

/// Фазы Луны; angles возвращает (λ_Луны, λ_Солнца) в видимой
/// эклиптике даты. Один проход сетки на все 4 цели.
pub fn find_lunar_phases<F, E>(
    window: EventWindow,
    mut moon_sun_longitudes: F,
    opts: SearchOptions,
    out: &mut [PhaseEvent],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<(f64, f64), E>;

/// Минимальные угловые расстояния (локальные минимумы) двух направлений
/// в общей системе. Направления могут быть в любой инерциальной системе;
/// для классификации ретроградности используется проекция на плоскость
/// z=0 этой системы (документируется).
pub fn find_minimum_separations<F, E>(
    window: EventWindow,
    mut directions: F, // (направление A, направление B)
    opts: SearchOptions,
    out: &mut [ConjunctionEvent],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<DirectionPair, E>;

/// Локальные максимумы элонгации тела от Солнца.
/// directions обязаны быть в истинной эклиптике даты (см. §2.4).
pub fn find_greatest_elongations<F, E>(
    window: EventWindow,
    mut directions: F, // (направление на тело, направление на Солнце)
    opts: SearchOptions,
    out: &mut [GreatestElongation],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<DirectionPair, E>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GreatestElongation {
    pub epoch_tdb: Epoch<Tdb>,
    /// Угол тело–Солнце (рад), локальный максимум.
    pub elongation_rad: f64,
    /// true — тело восточнее Солнца (вечерняя видимость).
    pub east: bool,
}

/// Низкоуровневый примитив: нули угловой функции f(t) (рад) на окне,
/// f — например λ(t) − target, период 2π. Удобен для собственных систем.
pub fn find_angle_crossings<F, E>(
    window: EventWindow,
    mut f: F,
    opts: SearchOptions,
    out: &mut [CrossingEvent], // { epoch_tdb, value_rad, tangential }
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<f64, E>;

/// Single-root вариант: первый корень f(t)=0 в окне; NoRoot, если нет.
pub fn find_first_angle_crossing<F, E>(/* те же параметры + &mut F */)
    -> Result<CrossingEvent, EventsError<E>>;
```

Замечания к API:

- `conjunction` по RA/долготе — **один** вызов `find_longitude_aspects` с
  `aspects = &[Aspect::Conjunction]` / `&[Aspect::Opposition]` /
  `&[Conjunction, Opposition]`; для двух тел/Солнца/Луны/звезды.
- Один проход сетки: на каждом узле замыкание вызывается один раз;
  цели (4 фазы или 2 аспекта) проверяются по уже полученному значению.
  Уточнение корня вызывает замыкание только в пределах его скобки.
- Буфер: если событий больше `out.len()` или `opts.max_events` —
  `TooManyEvents` (частичный результат не выдаётся как успех);
  вызывающий может увеличить буфер/`max_events` или разбить окно.
- `out` может быть пустым только если `max_events == 0`, что запрещено
  валидацией; для запроса «сколько событий» без записи используйте
  достаточный буфер или отдельный счётный проход (не в MVP).
- Возвращаемое `usize` — число записанных событий; хвост среза не
  трогается; порядок — строго по возрастанию `epoch_tdb` (при совпадении
  эпох — по порядку целей/фаз, детерминированно).
- Все функции не аллоцируют, не используют `std`, не зависят от
  глобального состояния.

### 3.4. Освещённость (MVP, геометрия)

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Illumination {
    /// Фазовый угол i ∈ [0, π]: 0 — полная фаза, π — новолуние/новый объект.
    pub phase_angle_rad: f64,
    pub cos_phase_angle: f64,
    /// (1 + cos i) / 2 ∈ [0, 1].
    pub fraction: f64,
}

impl Illumination {
    /// Точно по векторам из наблюдателя: B = наблюдатель→тело,
    /// S = наблюдатель→Солнце (одинаковые единицы, например AU).
    pub fn from_observer_vectors(
        body_from_observer: [f64; 3],
        sun_from_observer: [f64; 3],
    ) -> Result<Self, EventsError<Infallible>>;

    /// Приближение «Солнце и тело на бесконечности»:
    /// u_b — наблюдатель→тело, u_s — наблюдатель→Солнце.
    /// cos i = −(u_b · u_s).
    pub fn from_apparent_directions(
        body_dir: Direction,
        sun_dir: Direction,
    ) -> Result<Self, EventsError<Infallible>>;

    /// Угол между двумя направлениями (элонгация) — для справки.
    pub fn elongation_from_directions(
        body_dir: Direction,
        sun_dir: Direction,
    ) -> Result<f64, EventsError<Infallible>>; // = π − i
}
```

- `from_observer_vectors`: `v_bo = −B`, `v_bs = S − B`;
  `dot = v_bo·v_bs`, `cross = ‖v_bo × v_bs‖`, `i = atan2(cross, dot)`;
  `cos = dot / (‖v_bo‖ ‖v_bs‖)`, клэмп `[−1,1]`; `fraction = (1+cos)/2`.
  Нулевые/нефинитные длины → `OutOfRange`/`NonFinite`.
- Для Луны и планет с эфемеридой `B` и `S` берутся из состояний
  (`BarycentricState`/`GeometricState`) в одной системе; для Солнца
  `S = −r_earth_barycentric + r_sun_barycentric` (или геоцентрический
  вектор Солнца). Указывать в документации, что световое время уже
  учтено в направлениях `ApparentPlace`, а для точной освещённости
  нужны геометрические векторы на эпоху наблюдения (без светового
  времени для расстояний; влияние светового времени на `B`, `S` —
  пренебрежимо для `fraction`, но фиксируется в тесте).

### 3.5. Как собирается замыкание (пример схемы, не компилируемый)

```rust
// Геоцентрические видимые долготы даты:
// на каждый tdb:
//   let obs = ObserverState::from_tai(geocentric_site, tdb.to_tai?, &leap, &eop,
//                                     PnModel::Iau2006_2000B, earth_sun_at)?; // детали шкалы — как в observer.md
//   let moon = apparent_body(&obs, obs.model(), moon_state_at, opts)?;
//   let sun  = apparent_body(&obs, obs.model(), sun_state_at,  opts)?;
//   let dm = true_ecliptic_of_date(&moon, obs.tt(), obs.model(), obs.orientation())?;
//   let ds = true_ecliptic_of_date(&sun,  obs.tt(), obs.model(), obs.orientation())?;
//   Ok((longitude_rad(dm), longitude_rad(ds)))
//
// find_lunar_phases(window, closed_over_tables, SearchOptions::default(), &mut buf)?;
```

Топоцентрический вариант отличается только `Site`/`ObserverState`;
замыкание для звёзд использует `apparent_star(&star, &obs, model)`.
Никаких эфемеридных крейтов `octant-events` не импортирует.

### 3.6. Фотометрия (S3, не MVP)

См. §6; типы `ApparentMagnitude`, `MagnitudeModel` появятся в S3 и не
влияют на MVP-API.

---

## 4. Алгоритмы поиска

### 4.1. Сетка и adaptive guard

1. Проверить окно/опции; вычислить `span`, `n = ceil(span / step)`,
   `h = span / n`; `n + 1 ≤ max_samples`, иначе `WindowTooLong`.
   `h` и `span` конечны, `h > 0`.
2. Узлы `t_i = start + i·h` (внутри — через `TimeDelta::from_seconds`),
   `i = 0..=n`; последний узел — точно `end`.
3. Для каждой ячейки `[t_i, t_{i+1}]` вычислить значения на концах
   (значение в узле переиспользуется соседней ячейкой).
4. **Guard (угловые пары):** для `Δ = wrap_pi(θ_a − θ_b)` проверить
   `|wrap_pi(Δ(t_{i+1}) − Δ(t_i))| ≤ guard`. Если больше — ячейка
   дробится пополам с рекурсивной проверкой детей (глубина ≤
   `max_depth`), пока изменение не станет ≤ guard. Каждая новая точка
   считается в бюджет `max_samples` (адаптивные добавления сверх сетки
   учитываются отдельным счётчиком; превышение → `BudgetExceeded`).
   Если на `max_depth` изменение всё ещё > guard — `Ambiguous`
   (шаг слишком крупный для данной функции; вызывающий должен уменьшить
   `step` или разбить окно).
5. **Guard (направления):** для каждого тела вычислить угловое изменение
   между концами (`angle(u_i, u_{i+1})`); если > guard — дробить
   аналогично. Это защищает и от пропуска экстремума/двойного корня, и
   от скачка направления.
6. **Guard (скалярная угловая функция `find_angle_crossings`):** то же
   по `wrap_pi(f(t_{i+1}) − f(t_i))` (для функций с периодом `2π`).
7. Для функций вне угловой природы (не используются в MVP, кроме
   `Illumination`) guard не применяется; контракт требует от вызывающего
   достаточный шаг.

Ограничение: никакой алгоритм для чёрного ящика не гарантирует
нахождение осцилляций с частотой выше сетки. Контракт: вызывающий
выбирает `step` по таблице §4.5 (физические скорости ограничены);
guard ловит нарушение на масштабе ячейки и превращает его в
`Ambiguous`/дробление, а не в молчаливый пропуск.

### 4.2. Нули: знак, wrap, Brent

Для ячейки и цели (аспект/фаза) функция `g(t) = wrap_pi(Δ(t) − target)`
(либо `wrap_pi(f(t))` для низкоуровневого примитива). `wrap_pi(x)`
приводит к `(−π, π]` детерминированно через `fmod`/`atan2(sin, cos)`
(использовать `sin_cos`/`atan2` из `__math`, без `%` для отрицательных
углов). Алгоритм на ячейке:

1. Если `g_a == 0.0` точно — корень в левом узле (записать один раз;
   см. дедупликацию). Если `g_b == 0.0` точно — корень в правом узле
   (записать при обработке следующей ячейки либо сразу с дедупликацией;
   для последнего узла `end` — исключить по полуоткрытости).
2. Иначе корень в открытом интервале ищется только при смене знака
   **без wrap-скачка**: `g_a * g_b < 0` и `|g_a| + |g_b| < π`.
   Если знаки противоположны, но сумма близка к `2π` (оба около
   `±π`) — это переход через разрез `±π`, а не корень: пропустить
   (при корректном guard это невозможно как «настоящий» корень;
   проверка защищает от артефакта `fmod`).
   При `|g_a| + |g_b| ≥ π` и смене знака — защитная реакция:
   `Ambiguous` (шаг/guard не согласованы; на практике не должно
   случаться при `guard ≤ π/4`).
3. Уточнить корень Brent-методом на `[a,b]` с `g_a, g_b`. Реализация:
   - если `|g_b| < |g_a|` поменять местами; стандартный Brent–Dekker
     с обратной квадратичной интерполяцией/секущей, если кандидат внутри
     скобки и шаг не меньше половины предыдущего, иначе бисекция;
   - остановка: `(b − a) ≤ time_tol_seconds` (в секундах) или `g == 0.0`;
     при `max_iter` без выполнения критерия — `NoConvergence`;
   - любое нефинитное значение `g` → `NonFinite` немедленно;
   - возвращается середина финальной скобки, приведённая к `Epoch<Tdb>`;
     проверяется `start ≤ t < end` (для последнего корня у `end` —
     исключение).
   - при `g_a == 0` или `g_b == 0` узел не передаётся в Brent (точный
     корень).
4. **Дедупликация:** корень, совпавший с узлом, не должен появиться
   дважды из двух соседних ячеек; для касаний (см. ниже) — не
   дублировать один и тот же экстремум. Точные корни на узлах
   сравниваются по эпохе; уточнённые корни из разных ячеек не могут
   быть ближе `h/2` при корректном guard, но проверка
   `t > last_t` при записи в отсортированный результат обязательна
   (если `t` не больше предыдущего — сортировка в конце + проверка
   строгой монотонности; при нарушении — `Ambiguous`).

Угловые пары и несколько целей: для каждой цели `target` (0/π для
аспектов, 4 значения для фаз) проверяется своя функция `g_target`; при
`guard ≤ π/4` на ячейку для одной цели — не более одного корня. Корни
разных целей в одной ячейке возможны (например, при грубом шаге для фаз
между 0 и π/2) — они уточняются независимо и затем сортируются по
эпохе; если эпохи совпали в пределах `time_tol` для разных целей —
`Ambiguous` (в физике фаз Луны цели разнесены на ~7 сут и не совпадают).

Численная точность: `time_tol_seconds = 1e-3` при typical rate
`~0.5″/с` даёт угловую неопределённость `~0.0005″`, что заведомо ниже
точности эфемерид; устанавливать более жёсткий допуск по умолчанию не
нужно. `value_tol` не используется как критерий остановки по времени
(мелкий наклон/плоское плато не должны давать «успех» с огромной
временной скобкой).

### 4.3. Экстремумы (минимальное расстояние, элонгация)

Для `find_minimum_separations` и `find_greatest_elongations`:

1. Вычислить скалярную функцию на узлах: `ρ(t) = directions.separation()`
   или `ε(t) = angle(u_body, u_sun)` (через `atan2(‖cross‖, dot)`).
   Guard по направлениям (§4.1).
2. Для каждой внутренней тройки `(i−1, i, i+1)`:
   - минимум: `v_i < v_{i−1}` и `v_i < v_{i+1}`;
   - максимум: `v_i > v_{i−1}` и `v_i > v_{i+1}`;
   - если значения в тройке неразличимы на уровне `value_tol`
     (плато) — пропустить; если вся окрестность плоская и содержит
     экстремум по данным guard — `Ambiguous` только при явном
     требовании `strict` (в MVP плато молча пропускается, кроме
     случая полностью постоянной функции на нескольких узлах:
     для минимума расстояния двух совпадающих направлений `ρ≡0` →
     `Ambiguous`, чтобы не выдавать бесконечное семейство «минимумов»).
3. Уточнить экстремум на скобке `[t_{i−1}, t_{i+1}]` методом
   golden-section с параболической интерполяцией (Brent minimization,
   детерминированный fallback на золотое сечение); критерий остановки —
   ширина скобки `≤ time_tol_seconds`; `max_iter` → `NoConvergence`.
   Для максимумов минимизируется `−v`. Оценка значения в найденной
   точке — повторное вычисление функции (не интерполяция).
4. Перекрывающиеся скобки (широкое плато/два соседних узла с
   экстремумом) объединить/оставить один экстремум; если после
   уточнения два события ближе `h` и оба удовлетворяют признаку —
   `Ambiguous`.
5. Для элонгации `east` вычисляется в уточнённой точке:
   `east = ((u_sun × u_body) · ẑ) > 0` для эклиптической системы даты
   (`z` — северный полюс эклиптики); при `|z| ≤ value_tol` (тело на
   линии Солнце–Земля, элонгация ~0/π) направление «восток/запад»
   не определено — событие не является максимумом элонгации, кроме
   вырожденного случая; вернуть `Ambiguous`, если такой максимум всё же
   классифицируется.
6. Событие в точности на границе окна не является внутренним
   экстремумом и не возвращается; вызывающий расширяет окно.

Производительность: один проход сетки + ~30–60 вычислений на
экстремум; для окна 2 года с шагом 0.5 сут это ~1460 + несколько
сотен вызовов замыкания (каждый вызов — световое время/эфемерида;
замеры оформить в S5, бюджет — не более `max_samples` вызовов без
адаптивных добавлений).

### 4.4. Границы, касания, вырождения, ретроградность

- **Полуоткрытое окно `[start, end)`:** корень в `start` включается,
  в `end` — нет. Тест: окно `[t0, t0+ε]` с корнем в `t0` → 1 событие;
  окно `[t0−ε, t0]` → 0 событий; склейка `[a,b)` и `[b,c)` даёт то же
  множество, что `[a,c)`.
- **Касание (двойной корень):** без смены знака. Обнаруживается по
  локальному экстремуму `g` внутри ячейки/на тройке, где модуль мал:
  уточнить экстремум `g` (golden-section на `f` или `|g|`), вычислить
  `g(t*)`. Если `|g(t*)| ≤ value_tol` → вернуть корень с
  `tangential = true` (в `PhaseEvent`/`ConjunctionEvent`/`CrossingEvent`).
  Если `value_tol < |g(t*)| ≤ 10·value_tol` → `Ambiguous` (нельзя
  надёжно отличить касание от промаха при данной точности);
  если больше — корня нет. Для фаз Луны касание физически невозможно
  (монотонная `Δλ`), для планет у границы видимости петли — возможно;
  тест с синтетической параболой обязателен.
- **Тождественный нуль/плато:** если на трёх подряд узлах
  `|g| ≤ value_tol` и guard не требует дробления (функция плоская) —
  `Ambiguous` (нельзя вернуть один корень или перечислить
  континуум). Для `f ≡ 0` на всей сетке — `Ambiguous`.
- **Несколько корней в окне:** возвращаются все; порядок — по времени.
  Ретроградная петля Меркурия/Марса даёт 2–3 соединения; тест на
  синтетической функции `Δλ(t) = ω t + A sin(ν t)` с 3 корнями в окне
  (подобрать параметры аналитически) и на реальном Меркурии/Марсе с
  Horizons/Skyfield.
- **Ретроградность:** в точке события оценить
  `rate_a = (θ_a(t+δ) − θ_a(t−δ)) / (2δ)` (внутри окна; у границы —
  односторонняя разность), `δ = derivative_step_seconds` в сутках.
  Если `t−δ < start` или `t+δ > end`, использовать одностороннюю
  разность. Для события-пересечения нуля `g'(t*) = rate_a − rate_b ≠ 0`
  (иначе это касание, см. выше), поэтому знак разности определён;
  индивидуальные `rate_a` и `rate_b` могут быть близки к нулю (около
  станции), тогда `retrograde_a/b` — просто строгое `rate < 0.0`, а
  вызывающий видит саму величину `rate_rad_per_day`. Документируется,
  что это разностная оценка с шагом `derivative_step_seconds`
  (погрешность `O(δ²)` для гладкой функции; для 60 с достаточно для
  классификации вне станций).
- **Ошибки замыкания:** любая `Err(e)` немедленно → `EventsError::Source(e)`;
  частичные результаты не возвращаются.
- **Переполнение/нефинитность:** `Epoch`-арифметика через `checked_add`;
  преобразование `span` в f64; нефинитные значения → `NonFinite`;
  превышение бюджета/глубины → `BudgetExceeded`/`Ambiguous`.

### 4.5. Шаг и оценки периодов

| Задача | Период/скорость | Рекомендуемый `step` | Запас относительно guard `π/4` |
|---|---|---|---|
| Фазы Луны, соединения Луна–Солнце | синодический месяц 29.530588853 сут; `Δλ` до ~14.5°/сут | 0.25 сут (21600 с) | ~3.6° за шаг — в 12 раз меньше guard |
| Луна–планета/звезда (долгота/RA) | до ~15°/сут относительно | 0.25 сут | ~3.75° |
| Планета–планета / планета–Солнце (долгота/RA) | синодические периоды от ~116 сут (Меркурий) до ~780 сут (Марс); геоцентрические скорости в петлях до ~3°/сут | 0.5 сут | ≤ ~1.5°; ретроградные петли длятся недели |
| Минимальное расстояние, планеты/Луна | меняется медленно; у Луны до ~15°/сут | 0.25 сут (с Луной), 0.5 сут (без) | |
| Наибольшие элонгации | Меркурий ~116 сут, Венера ~584 сут | 0.5 сут | |
| Окно по умолчанию | 1 год: 1465 узлов (0.25 сут) / 731 (0.5 сут) | | `max_samples = 100_000` хватает на ~68 лет шагом 0.25 сут; длинные интервалы — цепочкой окон |

- Меньший шаг безопаснее, но дороже; адаптивный guard дробит ячейки
  автоматически (до `max_depth`/бюджета), поэтому можно передать и
  более крупный шаг, но получить `Ambiguous`/`BudgetExceeded` вместо
  тихого пропуска — это ожидаемое поведение.
- Для фаз Луны `Δλ` монотонна; для планет с ретроградностью
  контроль знаков/guard обязателен.
- Синодический/драконический периоды для затменных кандидатов (S4):
  синодический 29.53 сут, драконический 27.212 сут; для поиска
  новолуний/полнолуний используется тот же `0.25 сут`; для условий
  затмения — отдельные функции S4 (не в MVP).

### 4.6. `no_std`, математика, детерминизм

- Математика: только `octant_time::__math::{sin, cos, sin_cos, sqrt,
  atan2, atan, fmod, floor}`. `acos` не используется (углы через
  `atan2`), `%` для отрицательных углов не используется (нормализация
  через `fmod`/`floor` или `atan2(sin, cos)`). `sin_cos` уже делает
  Payne–Hanek редукцию для больших аргументов; тем не менее углы перед
  `sin_cos` нормализуются в `(−π, π]`/`[0, 2π)`.
- Деление на нуль/нефинитность проверяются до вычислений; инварианты:
  `fraction ∈ [0,1]`, `separation ∈ [0,π]`, `rate` конечен; выход
  всегда конечен при успехе.
- Детерминизм: фиксированный порядок обхода узлов и целей, никаких
  глобальных/потоковых состояний, времени, случайности, аллокаций.
  Одинаковый вход и чистое замыкание → побитово одинаковый результат
  на одной платформе; кроссплатформенные различия возможны только из-за
  libm-независимой арифметики `__math` (она детерминирована) и
  особенностей f64 (IEEE-754).
- Ошибки не паникуют; `debug_assert!` отсутствуют в вычислительных
  путях (или не влияют на результат); индексация срезов — через
  `get`/`get_mut` или после проверки длины.

---

## 5. Верификация и допуски

### 5.1. Уровни проверки

1. **Численное ядро (без эфемерид):** синтетические гладкие функции с
   аналитически известными корнями/экстремумами (линейная, квадратичная,
   синусоида, `ω t + A sin νt` с 3 корнями, касание-парабола,
   тождественный нуль, разрыв знака на wrap). Точность времени —
   `≤ time_tol_seconds` (1 мс); число корней — точное; проверка
   границ/дедупликации/сортировки/бюджетов/ошибок.
2. **Алгоритм + полная цепочка на фиксированной эфемериде:** сравнение
   с независимой реализацией той же эфемериды (или с эталонной
   эфемеридой при известной разнице моделей). Для этого в S5 делаются
   фикстуры с замыканиями, возвращающими заранее посчитанные/аналитические
   положения; эфемеридные крейты в dev-dependencies тестов не входят в
   библиотечный граф (тесты могут быть интеграционными в `octant-tests`
   или в `tests/` с dev-deps; проверить политику `no_std`-сборки — тесты
   не влияют на `cargo build -p octant-events --no-default-features`).
3. **Внешние эталоны (golden):** Мeeus/USNO/NASA для фаз; Horizons/
   Skyfield/Astropy/Astronomy Engine для соединений/элонгаций;
   Horizons `Illu%`/phase angle для освещённости. Все числа вносятся в
   тестовые таблицы с указанием источника, версии, эпохи, системы
   координат и режима; **не по памяти**. В этом документе конкретные
   числовые golden-значения не приводятся как проверенные — они
   помечены TBD и должны быть заполнены в S5 из первоисточников.

### 5.2. Эталоны и допуски

| Событие | Источник-эталон | Что сравниваем | Начальный допуск (до калибровки) |
|---|---|---|---|
| Фазы Луны | Meeus, *Astronomical Algorithms* 2nd ed., ch. 49 (worked examples, JDE TT/TDB); USNO «Phases of the Moon» / NASA GSFC Moon Phases (UTC) | момент фазы | Синтетика/ядро: 1 мс. Meeus: секунды–десятки секунд (проверить по изданию; зафиксировать измеренное). USNO/NASA: `≤ 60 с` для ELP2000/MPP02-цепочки; цель `≤ 10–20 с` после сверки; для грубой аналитики — `≤ 2–3 мин`. **Не проверено до S5** |
| Соединения/противостояния по долготе | Skyfield/Astropy + DE440/DE441 или Horizons (геоцентрические видимые долготы даты; для сверки с нашим крейтом — одинаковое определение) | момент корня | Планеты: `≤ 5–15 мин` при разных эфемеридах (VSOP87 vs DE); после калибровки — зафиксировать факт. Луна–Солнце: `≤ 1–2 мин`; Луна–планета: `≤ 2–5 мин`. **Не проверено** |
| Соединения по RA | те же источники, RA истинного равноденствия даты | момент | То же; проверить, что число решений в петле совпадает |
| Минимальное расстояние | Skyfield/DE + прямое минимизирование; Horizons (если есть готовый продукт — иначе самостоятельный оракул) | момент и `ρ` | Время `≤ 10–30 мин` (плоская вершина у далёких/медленных пар), `ρ` `≤ 1′` (проверить); для Луны/звезды — секунды–минуты по времени при точной эфемериде Луны |
| Наибольшая элонгация | Horizons/Skyfield (Венера, Меркурий; даты из альманахов/онлайн-таблиц) | момент, `ε`, east/west | Время `≤ 10–30 мин` для планетных эфемерид; `ε` `≤ 0.1°`; проверить классификацию east/west |
| Фаза/освещённость | Horizons `Illu%`, phase angle (для Луны/планет); Meeus ch. 48 (пример) | `fraction`, `i` | `fraction ± 0.002`, `i ± 0.2°` — стартовые цели; для точной векторной формы с той же эфемеридой должно быть существенно лучше (измерить); **не проверено** |
| Затмения/покрытия (S4) | NASA Five Millennium Canon of Solar/Lunar Eclipses; IOTA/Occult; MPC | даты/обстоятельства | Отдельные допуски S4; в MVP не тестируется |

**Важно о UTC:** USNO/NASA таблицы фаз в UTC зависят от принятой модели
ΔT/leap seconds; для сравнения либо переводим эталон в TT/TDB с той же
моделью, либо сравниваем в UTC после 1972 с нашим `LeapTable` и
исключаем неопределённость ΔT (для будущего — предсказанные leap seconds
не использовать как эталон секундной точности). Meeus даёт JDE (TT/TDB
различие < 2 мс) — сравнивать напрямую с нашим TDB, не переводя в UTC.

### 5.3. Property-тесты, fuzz, CI

- **Свойства:**
  - `out` отсортирован строго по возрастанию `epoch_tdb` (или
    документированный порядок при совпадении), нет дубликатов;
  - все эпохи в `[start, end)`; корень в `start` есть, в `end` нет;
  - склейка соседних полуоткрытых окон аддитивна (на синтетике с
    известными корнями);
  - `|g(t*)|` мало (или `tangential`); уточнение не выходит за
    исходную скобку; повторный вызов даёт побитово тот же результат;
  - число вызовов замыкания ≤ бюджета; при `max_samples`/`max_events`
    — соответствующие ошибки, не паника и не частичный успех;
  - нефинитные входы/выходы замыкания → `NonFinite`; нулевой вектор →
    `OutOfRange`; ошибка замыкания → `Source` с исходным кодом;
  - `Illumination`: `fraction ∈ [0,1]`, `cos_phase_angle ∈ [−1,1]`,
    `i ∈ [0,π]`, полная/новая фаза (коллинеарные векторы) дают 1/0,
    инвариантность к масштабу векторов, перестановка аргументов
    (тело↔Солнце) не меняет `i` (симметрия);
  - `find_greatest_elongations`: east/west на синтетическом круговом
    движении; максимум на границе окна не возвращается;
  - `find_lunar_phases`: на синтетической равномерной `Δλ` за 2
    синодических месяца — 8 событий в правильном порядке фаз; на
    реальной цепочке — интервалы между фазами в разумных пределах
    (проверить измерением, не жёстко кодировать до сверки).
- **Fuzz:** цель `events_root` в `fuzz/fuzz_targets/`: случайные
  коэффициенты синтетических функций/окон/опций → нет паник, все
  ошибки типизированы, при успехе инварианты §4.6; отдельно — замыкания,
  возвращающие `NaN/Inf`/ошибки. Входные данные не эфемеридные (без
  тяжёлых данных) — быстрый fuzz.
- **CI:** `octant-events` в `cargo test --workspace --all-features
  --locked`; `thumbv7em-none-eabihf` без default-features (крейт
  безусловно no_std); `clippy -D warnings`, `cargo doc -D warnings`;
  `forbid(unsafe_code)` в `unsafe-audit`; тест отсутствия аллокаций
  (глобальный счётчик в тестовом бинаре / проверка отсутствия `alloc`
  в зависимостях); детерминизм-джоб; `cargo package` не тянет
  `data/` (в крейте нет данных). Бенчмарк/оценка числа вызовов
  замыкания — в S5.

### 5.4. Сверка с Horizons

Как в `docs/design/apparent-observer.md` §7.3: фиксировать версию
эфемериды Horizons (DE440/DE441), сайт (для топоцентрии), шкалу времени,
систему координат (ICRF/J2000 vs of-date), режим `APPARENT`/airless,
учитывать, что Horizons может использовать другие модели прецессии/
нутации/EOP. Для событий:

- Геоцентрические события: запрашивать барицентрические/гелиоцентрические
  векторы (или geocentric apparent RA/Dec) и независимо находить корень/
  экстремум offline-скриптом; сравнивать моменты с учётом разницы
  эфемерид. Нельзя сравнивать «дату события из Horizons» без фиксации
  определения (долгота даты vs RA vs minimum separation) и системы.
- Топоцентрические события: задать WGS84-координаты, высоту, UTC,
  EOP-режим; расхождение из-за рефракции/моделей — минуты; для событий
  без рефракции (соединения) — секунды–минуты.
- Все скрипты сверки и сгенерированные таблицы — с провенансом
  (URL/дата/версия/лицензия), в репозиторий коммитятся только
  небольшие таблицы-факты с указанием источника; retrieval-скрипты —
  без встроенных ключей/токенов.

---

## 6. Видимая величина (S3, вне MVP)

**Рекомендация:** не включать в MVP. Причины: (1) нужны большие
таблицы коэффициентов и их сверка с первоисточником; (2) в
`octant-time::__math` нет `exp/ln/log10/tan` — их добавление требует
отдельных детерминированных ядер и тестов; (3) для Сатурна/Урана
нужны дополнительные геометрические параметры (кольца, наклон оси),
для Луны — отдельная фотометрическая модель; (4) величина не влияет
на события фаз/соединений и может быть добавлена без изменения MVP-API.
В MVP есть только геометрическая `Illumination` (§3.4).

План S3 (после MVP):

1. **Общая геометрия:** из эфемеридных состояний получить
   гелиоцентрический вектор тела `r_vec` (`r = ‖r_vec‖`, AU),
   геоцентрический/топоцентрический вектор `Δ_vec` (`Δ = ‖Δ_vec‖`, AU),
   фазовый угол `i` из `Illumination::from_observer_vectors(B=Δ_vec,
   S=sun_from_observer)`. Проверить `r>0`, `Δ>0`, `i∈[0,π]`.
2. **Планеты (Меркурий–Нептун):** модель Mallama & Hilton (2018),
   *Computing Apparent Planetary Magnitudes for The Astronomical
   Almanac*, Astronomy and Computing 25, 10–24
   (arXiv:1808.01973) — полиномиальные/специальные функции фазового
   угла, отдельные коэффициенты по планетам, члены для колец Сатурна
   и, где предусмотрено, орбитально-вращательные поправки. **Коэффициенты
   в этом документе не приводятся (не проверены);** S3 обязан
   перенести их из таблиц статьи в отдельный модуль с закреплённым
   SHA-256/цитатой, покрыть каждую строку таблицы тестом и сверить
   результат с Horizons/Almanac на нескольких эпохах и фазовых углах.
   Лицензия: проверить условия распространения таблиц/статьи перед
   включением (факты/числа с цитированием; код — самостоятельная
   реализация формул).
3. **Малые тела (H-G):** Bowell et al. (1989) H-G система:
   `V = H + 5 log10(r Δ) − 2.5 log10((1−G) Φ1(i) + G Φ2(i))`,
   `Φ_j(i) = exp(−A_j (tan(i/2))^{B_j})`, `i` в градусах/радианах
   согласованно. Стандартные `A1=3.33, B1=0.63, A2=1.87, B2=1.22`,
   `G=0.15` по умолчанию — **коэффициенты не проверены в этом
   документе**, сверить с Bowell et al. 1989 (Asteroids II, pp. 524–556)
   и MPC перед реализацией. Область применимости `i ≲ 120°`; вне неё
   возвращать флаг `reliability: Poor/OutOfDomain` (не подменять
   модель молча). H/G берутся из каталога малых тел `octant-catalog`
   (проверить, какие поля доступны; иначе — входные параметры
   вызывающего). `H-V` для других полос — отдельно, не в MVP S3.
4. **Луна:** отдельная модель (проверить первоисточник; кандидаты —
   модели в Almanac/Meeus/Allen; не выдумывать коэффициенты). До
   сверки не включать; звёзды — просто каталожная величина (без
   модели), если понадобится.
5. **Типы (черновик):**

```rust
pub enum PhotometricModel { MallamaHilton2018, Hg { g: f64 }, Catalog }
pub struct ApparentMagnitude {
    pub value: f64,            // звёздные величины (V)
    pub model: PhotometricModel,
    pub phase_angle_rad: f64,
    pub heliocentric_distance_au: f64,
    pub observer_distance_au: f64,
    pub valid: bool,           // false вне области применимости модели
}
pub fn planet_magnitude(...) -> Result<ApparentMagnitude, EventsError<Infallible>>;
pub fn hg_magnitude(h: f64, g: f64, r_au: f64, delta_au: f64, phase_angle_rad: f64)
    -> Result<ApparentMagnitude, EventsError<Infallible>>;
```

6. **Математика:** добавить в `octant-time::__math` (или локально, если
   политика не позволяет расширять `__math`) детерминированные
   `exp`, `ln`, `log10`, `tan` с тестами относительно эталонных
   значений и без `std`/libm; либо реализовать `exp/ln` в S3-модуле с
   тем же аудитом. До этого S3 не начинать.
7. **Проверка S3:** Horizons `Illu%`/phase angle/видимая величина (если
   продукт доступен) + Almanac-таблицы; допуск по величине стартово
   `±0.02 mag` (планеты, проверить), `±0.05 mag` (H-G); фиксировать
   измеренное, не обещать точность до сверки. Тесты: граничные
   `i=0, π`, `r/Δ` масштабирование (`+5 log10`), `G=0/1`, маршруты
   `valid=false`.

---

## 7. Затмения и покрытия (S4, этап 2, не MVP)

**Решение:** не входит в MVP; отдельная спецификация и отдельный
этап после стабилизации событий/фотометрии. Ниже — детальный план и
границы, чтобы MVP-API не пришлось ломать.

### 7.1. Почему это отдельный этап

- Нужна 3D-геометрия и топоцентрия: угловой радиус Луны/Солнца,
  параллакс, конус тени, WGS84-наблюдатель, вращение Земли, EOP.
- Солнечные затмения: полоса/частные фазы зависят от точки наблюдения;
  глобальная классификация (частное/полное/кольцеобразное/гибридное,
  центральное/нецентральное) требует проверки пересечения оси тени с
  Землёй и Besselian elements либо эквивалентной 3D-геометрии.
- Лунные затмения: тень Земли, полутень/умбра/ядро тени, параметры
  увеличения тени (эмпирика, калибруется по канону), контакты P1/U1/U2/
  greatest/U3/U4/P4.
- Покрытия: звёздный каталог (точность/эпоха/собственное движение),
  лунный лимб (LOLA/Уоттс; средняя сфера недостаточна для grazing),
  астероидные эфемериды/радиусы и полоса тени; прогнозная
  неопределённость часто минуты/сотни км.
- Эталоны (NASA Canon, IOTA) имеют собственные конвенции (ΔT,
  увеличение тени, радиусы, лимб) — без явной фиксации конвенций
  «секундная точность» недостижима.

### 7.2. Лунные затмения (план)

- Кандидаты: полнолуния из `find_lunar_phases` (или корни
  `λ_Луны − λ_Солнца = π`); для каждого — окно ±1 сут.
- 3D-векторы: геоцентрические положения Солнца/Луны (высокоточная
  эфемерида, желательно DE440/DE441 или полный ELP/MPP02 + планетные
  возмущения); ось тени — направление от Солнца через Землю
  (`−u_sun`), расстояние Луны; условие входа в тень/полутень — по
  угловому расстоянию от оси тени до центра Луны в геоцентрической
  проекции (или 3D-расстоянию до конуса).
- Радиусы: `R_sun` (IAU 2015 nominal `6.957e8 м` — сверить),
  `R_moon` (средний `1737.4 км`, IAU WGCCRE — сверить), `R_earth`
  (WGS84/средний радиус; для тени — эффективный радиус с учётом
  атмосферы); увеличение тени (Danjon/канон) — **не выдумывать
  коэффициент**, взять из Espenak & Meeus (NASA TP-2009-214172) и
  откалибровать по канону.
- Контакты: корни `ρ_axis(t) = R_shadow ± R_moon` (внешний/внутренний
  контакт) для полутени/умбры; уточнение тем же Brent-ядром; тип
  затмения по набору контактов; максимум — минимум `ρ_axis` (то же
  ядро экстремумов). Геоцентрическая видимость/локальная видимость —
  по высоте Луны у наблюдателя (потребуется `octant-observer`;
  возможно, S4 зависит от `observer`).
- API-черновик: `LunarEclipse { kind: Penumbral|Partial|Total,
  contacts: { p1, u1, u2, greatest, u3, u4, p4 }: Option<Epoch<Tdb>>, magnitude_umbral, magnitude_penumbral }`.

### 7.3. Солнечные затмения (план)

- Кандидаты: новолуния из `find_lunar_phases`; окно ±1 сут.
- Глобально: проверить минимальное расстояние оси лунной тени от центра
  Земли (с учётом радиуса Земли/эллипсоида); классификация:
  частное (ось не пересекает Землю, но полутень/конус задевает),
  центральное (ось пересекает), кольцеобразное/полное по угловым
  радиусам Луны и Солнца у наблюдателя/в точке оси, гибридное — по
  смене типа вдоль траектории.
- Локально для пункта: топоцентрические видимые направления Солнца и
  Луны (уже есть `apparent_body`/`apparent_star`-стиль; нужны радиусы
  и параллакс), контакты — корни разности углового расстояния и суммы
  угловых радиусов (`ρ(t) = r_sun(t) + r_moon(t)` для внешнего
  касания, `|r_sun − r_moon|` для внутреннего), с учётом высоты над
  горизонтом и рефракции (обычно не включается в «геометрические»
  контакты; фиксировать). Для полной/кольцеобразной фазы — корни
  `ρ = |r_sun − r_moon|` и максимум покрытия.
- Besselian elements: либо вычислять (x, y, d, l1, l2, μ, tan f1,
  tan f2) и использовать для локальных обстоятельств/полосы, либо
  ограничиться прямыми 3D-векторами; в любом случае **сверить с NASA
  Canon** (Espenak & Meeus, NASA TP-2006-214141): даты, тип,
  максимальная точка, контакты для выбранных городов; допуски
  стартово — минуты по времени/десятки км по полосе (измерить),
  не обещать секунды до сверки.
- Сложности: край тени/лимб Луны (горы/долины), ΔT для исторических
  дат, EOP/UT1 для топоцентрии, точность лунной эфемериды (секунды
  дуги → километры полосы), высота наблюдателя, вращение Земли.
  Требуется высокоточная эфемерида; с грубой аналитикой — только
  «кандидаты/грубая классификация» с явными допусками.

### 7.4. Покрытия звёзд Луной и астероидами (план, S4+)

- Луна–звезда: топоцентрическое минимальное расстояние (`find_minimum_separations`
  с `apparent_star` и `apparent_body` для Луны); условие покрытия —
  `ρ_min < R_moon_angular + R_star_angular` (звезда — точка);
  исчезновение/появление — корни `ρ(t) = R_moon_angular(t)` (средняя
  сфера); для grazing/точных предсказаний — профиль лимба
  (LOLA/Kaguya, Watts) и позиционный угол; яркий лимб/рефракция —
  вне геометрического MVP. Проверка — IOTA/Occult (проверить лицензию
  данных; не встраивать каталоги без права распространения).
- Астероид–звезда: `ρ_min` топоцентрического расстояния звезды и
  астероида (эфемерида из `octant-jpl`/`octant-spk`/`octant-catalog`
  у вызывающего); условие `ρ_min < R_ast_angular` (угловой радиус по
  H/диаметру — нужны данные диаметра/альбедо, их в MVP нет);
  полоса тени на Земле — пересечение цилиндра/конуса с WGS84;
  точность ограничена эфемеридой астероида и звездой; прогнозы —
  только при наличии обновлённой эфемериды; эталоны — MPC/IOTA
  (лицензии проверить). В MVP/S3 не входит.

### 7.5. Риски S4

Точность/модели (ΔT, EOP, радиусы, лимб, увеличение тени), лицензии и
объём каталогов/канонов, вычислительная стоимость (топоцентрические
корни по секундам для каждого пункта), ложные обещания точности.
**DoD S4** невозможен без отдельной спецификации, фиксации конвенций и
сверки с канонами на репрезентативной выборке; до этого публичный API
не должен называть результат «затмением» без классификации/допусков.

---

## 8. Этапы, файлы, владение, риски

### 8.1. Этапы

| Этап | Содержание | Артефакты | Зависит от |
|---|---|---|---|
| **S1. Ядро** | `error.rs`, `window.rs`, `root.rs` (Brent/бисекция/guard/границы/дедуп), `extrema.rs` (golden/Brent), `math.rs` (wrap/normalize/angle), юнит-тесты синтетики | Крейт собирается, тесты ядра зелёные | — |
| **S2. События + освещённость (MVP)** | `coords.rs` (CIRS→экватор/эклиптика даты), `phases.rs`, `conjunctions.rs` (долгота/RA, min separation), `elongation.rs`, `illumination.rs`, публичные реэкспорты, doc-примеры (без эфемерид), фича `iau2000a` | Публичный API MVP, golden-тесты на синтетике/оракулах, интеграционные фикстуры | S1 |
| **S3. Величина** | `__math` `exp/ln/log10/tan` (или локальные ядра), таблицы Mallama & Hilton 2018, H-G, модель Луны (после сверки), тесты против Horizons/Almanac | Модуль `magnitude` + сверенные таблицы с провенансом | S2, проверка лицензий |
| **S4. Затмения/покрытия** | Отдельный дизайн-документ; затем `eclipse/` (лунные/солнечные), `occultation/`; топоцентрия, канон-тесты | Этап 2; не блокирует MVP | S2, возможно зависимость от `octant-observer`, высокоточные эфемериды |
| **S5. Интеграция/CI/доки** | Фасад `events`, фича `frames-iau2000a`, no_std thumbv7em, clippy/doc `-D warnings`, unsafe-audit, zero-alloc, fuzz-цель, golden-таблицы с источниками, обновление `docs/astronomy.md`/`observer.md`/`licenses.md` (или отдельный `docs/events.md`), CHANGELOG | Всё в CI, документация с «проверено/не проверено» | S2 (S3/S4 — по мере готовности) |

Рекомендуемый объём первой итерации — **S1 + S2 + S5-часть для MVP**
(без S3/S4); это законченный вертикальный срез: типы/поиск/фазы/
соединения/элонгации/освещённость, тесты, фича фасада, no_std/CI.

### 8.2. Файлы (предлагаемая структура)

```text
crates/octant-events/
  Cargo.toml
  src/lib.rs            # #![no_std] #![forbid(unsafe_code)] #![deny(missing_docs)]
  src/error.rs          # EventsError<E>
  src/math.rs           # wrap_pi, normalize, angle utilities через __math
  src/window.rs         # EventWindow, SearchOptions, валидация, сетка
  src/root.rs           # guard, bracketing, Brent/bisection, crossings, дедуп
  src/extrema.rs        # golden/Brent-минимизация, поиск экстремумов
  src/coords.rs         # Direction, DirectionPair, CIRS->экватор/эклиптика даты
  src/phases.rs         # Phase, PhaseEvent, find_lunar_phases
  src/conjunctions.rs   # Aspect, ConjunctionKind/Event, поиск долгот/RA/min sep
  src/elongation.rs     # GreatestElongation, find_greatest_elongations
  src/illumination.rs   # Illumination
  tests/                # синтетика/свойства (без эфемеридных зависимостей)
crates/octant/          # Cargo.toml (dep+feature+frames-iau2000a), src/lib.rs реэкспорт
docs/design/events.md   # этот документ
docs/astronomy.md       # обновить «Что дальше» (после реализации, в S5)
fuzz/fuzz_targets/events_root.rs (S5)
```

Владение при параллелизации: S1 — один владелец `root.rs`/`extrema.rs`/
`window.rs`/`error.rs`; S2 — разные файлы (`phases.rs`, `conjunctions.rs`,
`coords.rs`, `illumination.rs`) можно вести параллельно после фиксации
S1-контрактов; общие `lib.rs`/`Cargo.toml`/фасад — один владелец,
сериализовать записи.

### 8.3. Риски и меры

| Риск | Последствие | Мера |
|---|---|---|
| Пропуск корней из-за крупного шага/быстрой функции | Неверный список событий | Guard по угловому изменению + дробление до глубины/бюджета → `Ambiguous`/`BudgetExceeded`; таблица шагов §4.5; тесты с 3 корнями/петлями; контракт на физические скорости |
| Wrap `2π`/знак у 0/π | Ложный или пропущенный корень | `wrap_pi` через `fmod`/`atan2`, условие `|g_a|+|g_b|<π`, отдельная обработка `g==±π`, тесты на границе ветви |
| Ретроградные петли и несколько решений | Пропуск 2-го/3-го соединения | Возврат всех корней, без предположения о единственности; тесты Меркурий/Марс |
| Касания/плато/тождественный нуль | Ложные события/бесконечные корни | Экстремум + `value_tol`, `tangential`, `Ambiguous` для плато/почти-касания; тесты параболой/константой |
| Границы окна/дубликаты | Двойной счёт или потеря корня | Полуоткрытое `[start,end)`, дедупликация узлов, тесты склейки |
| Точность эфемериды vs обещания | Неверные допуски в тестах/доках | Трёхуровневая верификация (§5.1); допуски калибруются измерением; явно указать зависимость от эфемериды/модели PnModel |
| Система координат (дата vs J2000, долгота vs RA) | Сравнение с эталоном «не сходится» | Явные `AngleCoordinate`, документированные помощники, проверка golden в той же системе; RA-инвариантность к EO оговорена |
| Ошибки/нефинитные значения замыкания | Паника/NaN в результате | Early return `Source`/`NonFinite`, проверка всех длин/делений, fuzz |
| Бюджет/производительность (световое время на каждом узле) | Долгий поиск/зависание no_std | `max_samples`/`max_events`/hard cap; один проход сетки на все цели; адаптивные добавления в бюджете; бенчмарк S5 |
| `no_std`/отсутствие `exp/log` в `__math` | S3 блокирован | S3 начинается только после добавления/аудита математических ядер |
| Лицензии моделей/эталонов (Mallama & Hilton, H-G, каноны NASA, IOTA, каталоги) | Юридические проблемы/утечка данных | Не включать таблицы без проверки; фиксировать цитаты/лицензии в `docs/licenses.md`; retrieval-скрипты без данных в репо; golden-факты с провенансом |
| Объём S4 (затмения) | Срыв сроков MVP | S4 явно вне MVP; отдельная спецификация; не обещать точность до канон-сверки |
| Совместимость API при S3/S4 | Ломающие изменения | Ошибки `#[non_exhaustive]`, новые модули/функции, MVP-типы расширяемы; `SearchOptions` — `#[non_exhaustive]`? В текущем стиле поля публичные; для MVP зафиксировать поля и добавлять новые только через `#[non_exhaustive]`/конструктор `Default` (решение S1: пометить `SearchOptions` `#[non_exhaustive]`, чтобы добавление `derivative_step`/`strict` не ломало пользователей) |

---

## 9. Проверено / не проверено и ссылки

### 9.1. Что проверено по коду репозитория (HEAD `46e3bfc`)

- Публичные API, упомянутые в §2–§3: `octant_apparent::{ApparentPlace,
  apparent_body, apparent_star, ObserverState, Site, BarycentricState}`
  (поля/сигнатуры — по `crates/octant-apparent/src/{step,star,observer}.rs`);
  `octant_time::{Epoch, Tdb, Tt, TimeDelta, EarthOrientation,
  __math::{sin_cos, sin, cos, atan2, sqrt, fmod, floor}}`;
  `octant_frames::{PnModel, gcrs_to_cirs, pnm,
  icrs_to_true_equator_of_date, obl06, nut00b, nut06a (cfg iau2000a),
  Rot3/Transform::apply_position/inverse}`;
  `octant_observer::{find_rise_set, find_meridional_transits,
  RiseSetError}` (образец подхода и стиля ошибок).
- `octant-apparent`/`octant-observer`: `#![no_std]`, `#![forbid(unsafe_code)]`,
  `#![deny(missing_docs)]`; замыкания `FnMut(Epoch<Tdb>) -> Result<...,
  ApparentError>`; фичи `iau2000a`; ошибки без `std` (`core::error::Error`).
- В `octant-time::__math` **нет** `acos`, `exp`, `ln`, `log10`, `tan` —
  отсюда дизайн без `acos` в MVP и вынесение величины в S3.
- `octant-observer::find_rise_set` уже реализует сетку + Brent с
  бисекцией; в S1 допускается портировать/адаптировать приватный
  `brent` (дублирование ~100 строк допустимо; общий модуль в
  `octant-core` — отдельное решение, не требующее изменения API).

### 9.2. Что НЕ проверено (требует S1/S3/S4/S5)

- Числовые golden-векторы фаз/соединений/элонгаций/освещённости: в
  документе намеренно не приведены конкретные числа; их нужно взять из
  первоисточников (Meeus ch. 49/48 worked examples; USNO/NASA; Horizons
  или Skyfield+DE440) и зафиксировать с провенансом. Допуски в §5.2 —
  стартовые, подлежат калибровке измерением (не подгонять молча).
- Точные коэффициенты Mallama & Hilton (2018), Bowell et al. (1989)
  H-G (`3.33/0.63/1.87/1.22` — по памяти, **сверить**) и модель
  яркости Луны; лицензионные условия таблиц.
- Коэффициенты/конвенции затмений (увеличение тени, радиусы, лимб
  Луны, ΔT) и допуски S4 относительно NASA Canon/IOTA.
- Точные оценки погрешности событий для конкретных эфемерид
  (`octant-vsop87`, `octant-elp2000`, `octant-elpmpp02`, SPK/DE) —
  определяются тестами S5, а не априорными обещаниями.
- Формулировка §2.3 о величине эффекта `Δε·tanβ` — порядковая оценка
  (проверить численно в тесте чувствительности).

### 9.3. Источники (для S3/S4/S5; проверить лицензии перед копированием)

- J. Meeus, *Astronomical Algorithms*, 2nd ed., Willmann-Bell, 1998 —
  ch. 49 «Phases of the Moon», ch. 48 «Illumination of the Moon»;
  ch. 7 (JD), ch. 22 (nutation/obliquity) для сверки.
- USNO, «Phases of the Moon» (таблицы/сервис); NASA GSFC «Moon Phase and
  Libration» — внешние эталоны дат фаз (UTC; учитывать ΔT/leap).
- F. Espenak, J. Meeus, *Five Millennium Canon of Solar Eclipses:
  −1999 to +3000*, NASA TP-2006-214141; *Five Millennium Canon of
  Lunar Eclipses: −1999 to +3000*, NASA TP-2009-214172.
- A. Mallama, J. L. Hilton, «Computing Apparent Planetary Magnitudes
  for The Astronomical Almanac», *Astronomy and Computing* 25 (2018)
  10–24, arXiv:1808.01973.
- E. Bowell et al., «Application of Photometric Models to Asteroids»,
  *Asteroids II* (1989), 524–556 (H-G система; проверить коэффициенты).
- IAU 2015 Resolution B3 (nominal solar radius `6.957e8 м` и др.);
  IAU WGCCRE report (средний радиус Луны `1737.4 км` — сверить
  издание); WGS84 (`octant-frames`).
- JPL Horizons (NASA/JPL-Caltech; политика использования данных);
  Skyfield (MIT), Astropy (BSD-3-Clause), Astronomy Engine (MIT —
  проверить версию/лицензию); PyMeeus (GPL — не копировать код,
  допустимо использовать как внешний оракул/для сверки).
- IOTA / Occult 4 / MPC — эталоны и данные покрытий (S4; проверить
  лицензии и условия распространения; не включать каталоги в
  библиотеку без права).
- ERFA v2.0.1 (BSD-3-Clause) — атрибуция уже в `LICENSE-ERFA`;
  `octant-events` использует только публичные обёртки Octant и
  `octant-time::__math`, новых порций ERFA не содержит.
