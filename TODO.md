# Octant: оставшиеся задачи

Состояние на ветке `feat-astronomy` после реализованных этапов: контейнер
`.octant` v6, SPK type 21 (MDA), Horizons/Chiron, каталог малых тел
`OCTCAT1`, `octant-time`/`octant-frames` (IAU 2006/2000A), `octant-stars`,
`octant-apparent`, `octant-observer`, лунная PCK-ориентация (`OCTAUX1`/
`OCTPCK1`, `octant-pck`), звёздный каталог `OCTAUX1`/`OCTSTR1` и MVP
`octant-events`. Ниже — только то, что ещё не сделано или требует отдельной
проверки.

Приоритеты: **P1** — блокирует достоверность/релиз; **P2** — следующая
функциональность или важная проверка; **P3** — отложенные/опциональные
расширения.

## События и астрономия

| Приоритет | Задача | Описание и ссылки |
|---|---|---|
| P1 | Внешние golden-даты событий | Добавить интеграционные тесты в `octant-tests`: реальные фазы Луны, соединения/противостояния, элонгации, освещённость; зафиксировать первоисточник и допуск (Meeus гл. 48/49, USNO/NASA, JPL Horizons, Astropy/Skyfield), с оговоркой про `UTC`/`ΔT` и выбранную эфемериду. Сейчас в `octant-events` только синтетика/аналитика/property. См. [`docs/events.md`](docs/events.md), [`docs/design/events.md`](docs/design/events.md) §5, §9. |
| P1 | Интеграция `octant-events` с эфемеридами | Собрать проверочную цепочку `ObserverState` + `apparent_body`/`apparent_star` + координатные помощники/замыкания в `octant-tests`; покрыть геоцентрические и топоцентрические сценарии (для Луны сдвиг фаз заметен). Крейт `octant-events` намеренно не зависит от эфемеридных/данных-крейтов. См. [`docs/events.md`](docs/events.md) §7, [`docs/design/events.md`](docs/design/events.md). |
| P2 | Видимая величина (S3) | `ApparentMagnitude`/`PhotometricModel`: планеты по Mallama & Hilton (2018) с закреплёнными коэффициентами/провенансом, H-G для малых тел (сверить коэффициенты Bowell et al. 1989 и `G`), модель Луны; проверка против Horizons/Almanac и границ области применимости. Нужны детерминированные `exp`/`ln`/`log10`/`tan` в `octant-time::__math` (сейчас их нет; в `__math` только `sin`/`cos`/`sqrt`/`atan`/`atan2`/`fmod`/`floor`) либо отдельные ядра с тем же аудитом. См. [`docs/design/events.md`](docs/design/events.md) §6, [`docs/events.md`](docs/events.md). |
| P2 | Топоцентрическая `TDB−TT` | Реализовать/подключить `tdb_minus_tt_topo(tt, ut1, elong, u_km, v_km)` и проверить ограничения; сейчас используется геоцентрическая модель `octant-time`. См. [`docs/design/time-frames.md`](docs/design/time-frames.md), [`docs/astronomy.md`](docs/astronomy.md) §9, [`docs/observer.md`](docs/observer.md). |
| P2 | Планетные дефлекторы и релятивистские уточнения | Добавить планетные гравитационные дефлекторы (`eraLdn`-эквивалент), вторые релятивистские порядки и ненулевые производные `Wdot`/`sdot`/CIP-поправок при необходимости. См. [`docs/design/apparent-observer.md`](docs/design/apparent-observer.md), [`docs/astronomy.md`](docs/astronomy.md) §9. |
| P2 | `exact_space_motion` (3D-пропагация звёзд) | Работает `pmpx`-цепочка; `StarApparentOptions::exact_space_motion = true` возвращает `ApparentError::UnsupportedOption`. Реализовать 3D-ветку (позиция/скорость, параллакс, радиальная скорость) и тесты. См. [`docs/design/apparent-observer.md`](docs/design/apparent-observer.md), [`docs/observer.md`](docs/observer.md), [`docs/astronomy.md`](docs/astronomy.md) §9. |
| P3 | Затмения, покрытия, транзиты (S4) | Отдельная проектная спецификация, затем 3D-геометрия тени/конуса, топоцентрия, Besselian elements или эквивалент, лимб Луны (LOLA/Уоттс), контакты P1–P4/U1–U4, покрытия Луной/астероидами; сверить конвенции (`ΔT`, радиусы, увеличение тени) с NASA Canon (Espenak & Meeus) и IOTA/Occult, проверить лицензии эталонов. `find_lunar_phases` не является предсказанием затмения. См. [`docs/design/events.md`](docs/design/events.md) §7, [`docs/events.md`](docs/events.md). |
| P3 | Расширение `octant-apparent`/`octant-observer` | По мере S3/S4: топоцентрические обстоятельства, угловые радиусы/параллакс для затмений и покрытий, при необходимости C04 12h (сейчас `UnsupportedSampling`). См. [`docs/design/apparent-observer.md`](docs/design/apparent-observer.md), [`docs/observer.md`](docs/observer.md). |

## Звёздный каталог

| Приоритет | Задача | Описание и ссылки |
|---|---|---|
| P2 | Угловой индекс | Добавить HEALPix/RA-дерево и заполнение `aux_index` (сейчас `aux_index = 0/0`, поиск только по `source_id`/индексу); расширение через `aux_schema = 2` без ломки схемы 1. См. [`docs/stars.md`](docs/stars.md) §9, [`docs/design/star-catalog.md`](docs/design/star-catalog.md). |
| P2 | Фотометрия Gaia и фильтры | Расширить `OCTSTR1`/схему 2: `phot_g_mean_mag`, ошибки, `ruwe`, `astrometric_params_solved` и необходимые фильтры; аудит раскладки и совместимости. См. [`docs/stars.md`](docs/stars.md) §9, [`docs/design/star-catalog.md`](docs/design/star-catalog.md). |
| P2 | Gaia DR4: `ref_epoch` и TCB→TDB | Проверить реальную подвыборку DR4 (`ref_epoch = 2017.5`) и `NULL`/неполные поля; решить/реализовать точную конверсию TCB→TDB для эпох Gaia (сейчас `ref_epoch` — номинальная split TDB-пара, конверсия не делается). См. [`docs/stars.md`](docs/stars.md) §5.2, §9, [`docs/design/star-catalog.md`](docs/design/star-catalog.md) §1.2, §9. |
| P2 | Лицензии и провенанс Hipparcos/Gaia | Отдельно проверить статус Hipparcos-2 (в `ReadMe` нет явной открытой лицензии) и условия Gaia CC BY-NC 3.0 IGO, зафиксировать атрибуцию/провенанс в манифестах и `docs/licenses.md`/`NOTICE`; данные и производные контейнеры остаются fetch-only. См. [`docs/stars.md`](docs/stars.md) §6, §9, [`docs/licenses.md`](docs/licenses.md). |
| P3 | Полный Gaia вне MVP | Поддержка полного `gaia_source` (объём, лимиты 10 000 000 записей, пагинация TAP, память/индексы) — только после отдельного решения по лицензии/объёму; сейчас допустимы локальный CSV/TSV/ECSV ≤ 256 МиБ и одна TAP-выборка с `TOP N`. См. [`docs/stars.md`](docs/stars.md) §5.2, §9. |
| P3 | Имена контейнеров `hipparcos2.octant`/`gaia-subset.octant` | Уточнить и задокументировать опциональные имена производных контейнеров (сейчас рекомендуются `stars.octant`/`hipparcos2.octant`/`gaia-subset.octant`, единого перечисления имён нет); при необходимости добавить в allowlist/документацию без расширения прав доступа. См. [`docs/stars.md`](docs/stars.md), [`docs/data.md`](docs/data.md). |

## Каталог малых тел и малые тела

| Приоритет | Задача | Описание и ссылки |
|---|---|---|
| P1 | Полный MPCORB bulk-прогон | Прогнать `MPCORB.DAT` целиком (~сотни МБ, порядка 10^6 записей) на реальном файле: проверить память, время сборки/загрузки, лимиты и детерминизм; сейчас проверены синтетические MPCORB/SBDB и выборочный SBDB, полный MPCORB не прогонялся. Учесть, что адаптер MPCORB рассчитан на нумерованные объекты. См. [`docs/small-bodies.md`](docs/small-bodies.md), [`docs/design/v6-small-bodies.md`](docs/design/v6-small-bodies.md) фаза C. |
| P1 | Оптимизация `packed_designation` | Убрать O(K) линейный просмотр key-индекса на вызов `SmallBody::packed_designation` (отдельный индекс по `body_index` или кэш/расширение раскладки без ломки `OCTCAT1`). См. [`docs/small-bodies.md`](docs/small-bodies.md) §3, [`docs/design/v6-small-bodies.md`](docs/design/v6-small-bodies.md). |
| P1 | Бенчмарки `resolve` и SPK type 21 | Добавить `crates/octant-catalog/benches/resolve.rs` (100k/1M синтетических записей и фрагмент MPCORB при наличии) и сценарии MDA/type 21 в существующие бенчмарки; зафиксировать baseline в [`docs/benchmarks.md`](docs/benchmarks.md) (сейчас отдельных замеров MDA/type 21 и `resolve` нет). См. [`docs/design/v6-small-bodies.md`](docs/design/v6-small-bodies.md) §4. |
| P2 | Массовая SBDB-выгрузка | Сейчас скрипт поддерживает `--sbdb-object`/`--sbdb-objects` и локальный `--sbdb-file`; продумать/добавить массовую выгрузку SBDB (CSV/JSON или query API с соблюдением Fair Use, лимитов и манифеста), не ломая детерминированную сборку. См. [`docs/small-bodies.md`](docs/small-bodies.md) §3.3, [`docs/design/v6-small-bodies.md`](docs/design/v6-small-bodies.md) §3.3. |
| P3 | `sb441-n16`/`sb441-n373s` и N-body | Добавить fetch-only группу `--small-body-perturbers` (NAIF) с манифестом/SHA-256, gated-конвертацию/`xtask spk inspect`; в рантайме не использовать до появления модели возмущений/интегратора N-body. См. [`docs/design/v6-small-bodies.md`](docs/design/v6-small-bodies.md) §3.2, фаза D. |

## Контейнер и данные

| Приоритет | Задача | Описание и ссылки |
|---|---|---|
| P1 | Проверка реальных `finals2000A`/`tai-utc.dat` | Локальная env-gated проверка полных реальных файлов IERS/USNO (`finals2000A.all`, `eopc04`, `leap-seconds.list`, `tai-utc.dat`): формат, лимиты, прогнозы/пропуски, воспроизводимость; сейчас тесты синтетические, данные fetch-only. Прогнать `scripts/fetch-iers-eop.sh` и парсеры на полном `finals2000A`/`tai-utc.dat`. См. [`docs/observer.md`](docs/observer.md) §4, [`docs/developers.md`](docs/developers.md). |
| P2 | `OCTAUX1` для EOP/leap | Реализовать `aux_kind = 1` (EOP) и `aux_kind = 2` (leap seconds, `service_id = 2/3`) в `octant-data` и интеграцию с `octant-observer`/`octant-time`; сейчас отклоняются `UnsupportedAuxSchema`. Формат v6 менять не требуется. См. [`docs/design/v6-small-bodies.md`](docs/design/v6-small-bodies.md) §1.4, [`docs/container.md`](docs/container.md), [`docs/astronomy.md`](docs/astronomy.md) §9. |
| P2 | `rewrap-v6` | Опциональный потоковый `cargo xtask spk rewrap-v6` для локальных v5-кэшей (проверка v5-корня, переписывание заголовка/секций/magic/домена) без v5-ридера в библиотеке. Если не нужен — явно закрепить переконвертацию как единственный путь. См. [`docs/design/v6-small-bodies.md`](docs/design/v6-small-bodies.md) §3.1, §6, [`docs/container.md`](docs/container.md). |
| P2 | Обновление локальных v5-кэшей | Переконвертировать локальные кэши эпохи v5 (`~/.cache/jpl-converted-v5`, `~/.cache/v5-planetary` и аналогичные) в v6; данные fetch-only, в репозиторий/архив не попадают. См. [`docs/data.md`](docs/data.md), [`docs/developers.md`](docs/developers.md). |
| P2 | Переименование `aux.rs`/`tests/aux.rs` | `crates/octant-data/src/aux.rs` и `tests/aux.rs` используют зарезервированное в Windows имя `aux` (предупреждение/совместимость Cargo на Windows); переименовать модуль/тест с обновлением ссылок и документации, не меняя формат. См. [`docs/design/star-catalog.md`](docs/design/star-catalog.md) §1.2 и примечания к фазе A. |
| P2 | Проверка `EPM2021H` `.bpc` | `epm2021h.bpc` (852 485 120 Б) не проверялся и не загружается скриптом; проверить формат/тип PCK (ожидается type 20), конвертацию и gated-тест, либо окончательно зафиксировать как неподдерживаемый. См. [`docs/pck.md`](docs/pck.md) §9/§11, [`docs/design/pck-aux.md`](docs/design/pck-aux.md). |
| P3 | Оптимизации и SIMD AVX2 | Только по результатам профилирования и с бенчмарками; существующие AVX2/SSE4.1-ядра `octant-series` и другие ядра не трогать без отдельного обоснования; `unsafe`-allowlist не расширять. См. [`docs/design/v6-small-bodies.md`](docs/design/v6-small-bodies.md) §4, [`docs/benchmarks.md`](docs/benchmarks.md). |

## Инфраструктура и качество

| Приоритет | Задача | Описание и ссылки |
|---|---|---|
| P1 | `cargo-deny` локально/в окружении | В CI шаг `cargo deny check` есть (версия `0.22.3`, см. `.github/workflows/ci.yml`); проверить/задокументировать локальный запуск в среде разработки и отсутствие расхождений с `deny.toml`. См. [`docs/developers.md`](docs/developers.md), `deny.toml`. |
| P2 | Windows-совместимость | Явно проверить сборку/тесты на Windows: `aux.rs`/`tests/aux.rs` (зарезервированное имя), отсутствие `O_NOFOLLOW` и проверки reparse points/symlink-гонок (`THREAT_MODEL.md` T-02), пути/`mmap`; оформить матрицу или документированные ограничения. См. [`docs/design/star-catalog.md`](docs/design/star-catalog.md), [`docs/data.md`](docs/data.md), [`THREAT_MODEL.md`](THREAT_MODEL.md). |
| P2 | Fuzz-корпус и цели для stars/events/EOP | Цели `eop` и `events_root` уже есть, `StarCatalogBank` обходится общим `container`/`fuzz_like` walker'ом и синтетическим семенем `synthetic/star-catalog.octant`; добавить отдельную цель `stars` (при необходимости) и закрепить постоянные seed-корпуса для `cargo-fuzz` (stars/events/EOP), синхронизировать `fuzz/README.md` со структурой целей (сейчас в разделе «Структура» перечислены не все). См. `fuzz/README.md`, `fuzz/fuzz_targets/{eop,events_root,common}.rs`, [`docs/design/star-catalog.md`](docs/design/star-catalog.md). |
| P2 | Feature-комбинации и `dead_code` | Проверить фасад `octant` и крейты на предупреждения `dead_code`/`unused` в отдельных комбинациях фич (`no_std`, `events` без `frames-iau2000a`, `observer` без `std`, `stars` без `mmap` и т. п.) с `-D warnings`; добавить проблемные комбинации в матрицу. См. [`docs/developers.md`](docs/developers.md), `.github/workflows/ci.yml`. |

## Документация и релизы

| Приоритет | Задача | Описание и ссылки |
|---|---|---|
| P1 | Лицензии данных перед распространением | Перед любым распространением данных/производных контейнеров проверить условия Hipparcos-2, Gaia, EPM2021/EPM2021H, INPOP21a, JPL/NAIF и IERS; данные остаются fetch-only и не входят в git/`data/`/`.crate`/архив. Сверить `NOTICE`, [`docs/licenses.md`](docs/licenses.md), `scripts/check-crate-contents.sh`. |
| P2 | Версия и тег релиза | Выбрать версию (сейчас крейты `0.1.0`) и тег; убедиться, что `workspace.dependencies` и версии синхронны, что `octant-tests`/`xtask` не публикуются (`publish = false`), зафиксировать порядок публикации. |
| P2 | `cargo publish --dry-run` и содержимое пакетов | Прогнать `cargo publish --dry-run` для публикуемых крейтов и `scripts/check-crate-contents.sh`: отсутствие данных/тестовых артефактов/`data/` в `.crate`, наличие `LICENSE-ERFA` где нужно, корректность `include`/`exclude`. |
| P2 | Актуализация `CHANGELOG.md`/`README.md` при релизе | Перенести раздел `[Не выпущено]` в версию/дату, обновить статус, ссылки и версии в `README.md`, [`docs/astronomy.md`](docs/astronomy.md), [`docs/developers.md`](docs/developers.md); пересобрать/синхронизировать `dist/SHA256SUMS` при изменении архива. |
| P3 | Актуализация статусов дизайн-документов | По мере закрытия пунктов обновлять статусы и пометки «проект/не проверено» в [`docs/design/events.md`](docs/design/events.md), [`docs/design/star-catalog.md`](docs/design/star-catalog.md), [`docs/design/v6-small-bodies.md`](docs/design/v6-small-bodies.md), [`docs/design/security-astronomy.md`](docs/design/security-astronomy.md), [`docs/astronomy.md`](docs/astronomy.md) §9. |
