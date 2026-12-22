# Лицензии и распространение данных

Octant различает три вещи, которые часто смешивают:

1. **программное обеспечение**, лицензированное как `MIT OR Apache-2.0`;
2. **вендоренные данные эфемерид**, которые не перелицензируются проектом и
   условия вышестоящего источника для которых различаются по теориям;
3. **данные, доступные только через загрузку** (планетарные теории IMCCE,
   ELP/MPP02, INPOP21a, EPM2021/EPM2021H, SPK-ядра NAIF/JPL и лунные
   либрационные PCK `.bpc/.tf`), которые этот проект не должен
   распространять.

Эта страница — заявление проекта, а не юридическая консультация.
Распространители отвечают за собственную оценку.

| Компонент | Где | Статус | Распространяется Octant? |
|---|---|---|---|
| Код на Rust, скрипты, `xtask` | `crates/**`, `scripts/**`, `xtask/**` | `MIT OR Apache-2.0` | Да, на этих лицензиях |
| Сгенерированные коэффициенты и ядра | `crates/octant-series/src/sincos/{coeffs,chebyshev}.rs` | сгенерированы этим проектом; `MIT OR Apache-2.0` | Да |
| Исходники ERFA v2.0.1 | `data/erfa/` | `BSD-3-Clause` (Copyright (C) 2013-2021, NumFOCUS Foundation; происхождение SOFA) | Да, побайтово с оригинальным `LICENSE`; **не** в `.crate` |
| Сгенерированные таблицы и портированный код ERFA | `crates/octant-time/src/tables.rs`, `crates/octant-frames/src/tables.rs`, `crates/octant-frames/src/tables_2000a.rs` (из `nut00a.c`), портированные формулы в `octant-time`/`octant-frames`/`octant-apparent`/`octant-observer` | производные ERFA под `BSD-3-Clause`; не перелицензируются под `MIT OR Apache-2.0` | Да, в `.crate` вместе с `LICENSE-ERFA` (копии также в `octant-apparent`/`octant-observer`) |
| Код `octant-stars` | `crates/octant-stars/**` | `MIT OR Apache-2.0` (собственный код; ERFA не используется) | Да, как код |
| Hipparcos-2 (CDS I/311, van Leeuwen 2007) | загружается `scripts/fetch-star-catalog.sh --hipparcos` в кэш вне git | в `ReadMe` нет явной открытой лицензии; статус неясен; атрибуция van Leeuwen 2007 / CDS I/311 | **Нет**, только загрузка |
| Gaia (ESA/Gaia/DPAC) | регистрируется/загружается `scripts/fetch-star-catalog.sh` в кэш вне git | **CC BY-NC 3.0 IGO**; атрибуция ESA/Gaia/DPAC; некоммерческое использование — ответственность пользователя; полный `gaia_source` не поддерживается | **Нет**, только загрузка |
| Производные звёздные контейнеры `stars.octant`/`hipparcos2.octant`/`gaia-subset.octant` | локальный кэш вне git (`cargo xtask stars convert`) | условия исходных данных Hipparcos-2/Gaia; Octant не перелицензирует | **Нет**, только локальный артефакт |
| Код `octant-stars`, `xtask stars` и `scripts/fetch-star-catalog.sh` | `crates/octant-stars/**`, `xtask/src/stars/**`, `scripts/fetch-star-catalog.sh` | `MIT OR Apache-2.0` (собственный код) | Да, как код |
| Код `octant-events` | `crates/octant-events/**` | `MIT OR Apache-2.0` (собственный код; ERFA не используется) | Да, как код |
| EOP и leap-second данные IERS (`finals2000A`, EOP 20 C04, `leap-seconds.list`, `tai-utc.dat`) | загружаются скриптом `scripts/fetch-iers-eop.sh` в кэш вне git | продукты IERS/USNO/Paris Observatory и IERS/NIST; Octant не перелицензирует, сохраняется атрибуция и условия upstream | **Нет**, только загрузка; парсеры `octant-observer::eop` работают с байтами вызывающего |
| Серии VSOP87 (A–E) | `data/vsop87/` | рассматриваются как общественное достояние по принятию риска; явной лицензии вышестоящего источника нет | Да, без изменений, с атрибуцией, **не** перелицензированы |
| Серии ELP2000-82B | `data/elp82b/ELP1`…`ELP36` | рассматриваются как общественное достояние по принятию риска; явной лицензии вышестоящего источника нет | Да, без изменений, с атрибуцией, **не** перелицензированы |
| Сгенерированные контейнеры VSOP87 | `data/vsop87/octant/*.octant`, архив | тот же статус, что у исходных данных VSOP87 | Да |
| Сгенерированный контейнер ELP82B | `data/elp82b/octant/elp82b.octant`, архив | тот же статус, что у исходных данных ELP2000-82B | Да |
| VSOP2013 / VSOP2010 / TOP2013 / TOP2010 | загружаются во временный каталог | условия IMCCE: требуется разрешение, коммерческое/профессиональное использование ограничено | **Нет**, только загрузка |
| Серии ELP/MPP02 и преобразованные контейнеры | загружаются в кэш (`~/.cache/elpmpp02`) и преобразуются вне git | явной открытой лицензии нет; условия использования IMCCE/SYRTE/Observatoire de Paris | **Нет**, только загрузка |
| Ядра INPOP21a и преобразованные контейнеры | загружаются в `~/.cache/inpop21a-kernels` и преобразуются вне git | Legal Notice IMCCE: воспроизведение и коммерческое/профессиональное использование требуют разрешения | **Нет**, только загрузка |
| Ядра EPM2021 / EPM2021H и преобразованные контейнеры | загружаются в `~/.cache/epm*-kernels` и преобразуются вне git | Terms of Use ИПА РАН: научное использование с атрибуцией/признанием | **Нет**, только загрузка |
| SPK-ядра JPL/NAIF и преобразованные контейнеры DE | загружаются/преобразуются во временный каталог/кэш | условия NASA/JPL-Caltech/NAIF; проект не заявляет лицензию на них | **Нет**, только загрузка |
| Лунные либрационные PCK `.bpc/.tf` EPM2021 / INPOP21a m100 / NAIF DE421 и преобразованные `lunar.octant` | загружаются в кэш вне git (`scripts/fetch-lunar-pck.sh`) и преобразуются `cargo xtask pck convert` | IAA RAS Terms of Use (EPM), IMCCE Legal Notice (INPOP), NASA/JPL public data/NAIF (DE421, локальный эталон); проект не перелицензирует | **Нет**, только загрузка |
| Код `octant-pck`, `xtask pck` и `scripts/fetch-lunar-pck.sh` | `crates/octant-pck/**`, `xtask/src/pck/**`, `scripts/fetch-lunar-pck.sh` | `MIT OR Apache-2.0` (собственный код; своих ERFA-файлов/таблиц нет, `LICENSE-ERFA` не требуется) | Да, как код |
| Fortran и бинарники ELP2000-82B | только архив вышестоящего источника | неясно | **Нет** |
| Исходники Fortran VSOP87 | только архив вышестоящего источника | неясно | **Нет** |
| Каталог малых тел MPCORB/SBDB (`small-bodies.octant`) | загружается/собирается в кэш вне git (`scripts/fetch-small-body-catalog.sh`, `xtask catalog`) | MPC: условия и атрибуция Minor Planet Center; SBDB: NASA/JPL SSD Fair Use; контейнер — производная данных | **Нет**, только загрузка |
| Horizons SPK малых тел | загружается в кэш вне git (`scripts/fetch-horizons-spk.sh`) | NASA/JPL Horizons Terms of Use/Fair Use (последовательные запросы ≤ 200 лет) | **Нет**, только загрузка |
| Код `octant-catalog` | `crates/octant-catalog/**` | `MIT OR Apache-2.0` (только код, не данные) | Да, как код |
| Сторонние крейты | `Cargo.lock` | собственные лицензии (сегодня все разрешительные) | через crates.io, не вендорятся |

Архив, создаваемый `scripts/package-data.sh` (`octant-data-v6.tar.zst`),
содержит шесть аналитических контейнеров v6 (VSOP87 и ELP2000-82B; те же
коэффициенты и раскладка банков `OCTBANK5`, `format_version = 6`,
`term_schema = 9`, домен `OCTANT-V6-CHUNKED-SHA256`), три манифеста
(`manifest-vsop87.toml`, `manifest-elp82b.toml` и объединённый индекс
`manifest.toml`, все v6), оба файла происхождения, `NOTICE` и `SHA256SUMS`.
Текущий архив — **2 980 858 Б**, SHA-256
`df6345b4ad9e1f795312296adebb8b224a35e010986245592a157d32b3356069`. Он
никогда не содержит планетарные данные
VSOP2013/VSOP2010/TOP2013/TOP2010, ELP/MPP02, INPOP21a, EPM2021/EPM2021H,
данные JPL/NAIF SPK/DE, Horizons SPK малых тел, каталог MPCORB/SBDB или
EOP/leap-данные IERS.

## 1. Программное обеспечение

Исходный код распространяется на условиях либо лицензии MIT, либо лицензии
Apache License, Version 2.0, на ваш выбор. Полные тексты: `LICENSE-MIT` и
`LICENSE-APACHE`.

Сгенерированные коэффициенты синуса/косинуса в
`crates/octant-series/src/sincos/coeffs.rs` создаются
`scripts/gen_sincos.py` из математических констант, а хелперы вычисления
полиномов Чебышёва являются кодом проекта. Никакая сторонняя таблица
коэффициентов не копируется, поэтому на них распространяются те же условия
`MIT OR Apache-2.0`, что и на код.

## 2. VSOP87

Источник: <https://ftp.imcce.fr/pub/ephem/planets/vsop87/> (IMCCE —
Observatoire de Paris), каталог CDS VI/81. Вендоренные файлы — официальные
серии `VSOP87A`…`E` плюс `README`, `vsop87.doc` и `vsop87.chk`, побайтово.

Атрибуция (сохраняется независимо от статуса лицензии):

- Bretagnon P., Francou G., 1988, *Planetary theories in rectangular and
  spherical variables: VSOP87 solution*, Astronomy & Astrophysics **202**, 309.
- Bretagnon P., 1982, *Théorie du mouvement de l'ensemble des planètes
  (VSOP82)*, Astronomy & Astrophysics **114**, 278 (предшественница).
- Bureau des Longitudes (BDL-9502); распространяется IMCCE — Observatoire de
  Paris, 77 avenue Denfert-Rochereau, F-75014 Paris, France.

Статус лицензии:

- Вышестоящее распространение **не содержит явной лицензии, уведомления об
  авторских правах или разрешения на распространение**. `README` и
  `vsop87.doc` содержат только научные ссылки и контактные адреса.
- Проект **рассматривает** данные как общественное достояние. Это
  задокументированное принятие риска, а не подтверждённый юридический факт и
  не заявление IMCCE.
- Данные распространяются без изменений, с приведённой выше атрибуцией, «как
  есть», без гарантий. Они **не** перелицензируются под MIT или Apache-2.0.
- Исходники Fortran `vsop87.f` и `example.f` исключены из репозитория, так как
  их статус ещё менее ясен.

Принятие риска: отсутствие явной лицензии создаёт правовую неопределённость.
Проект принимает её для поставляемых версий. Письменное подтверждение от IMCCE
(`comments@imcce.fr`) или заявление о лицензии в CDS VI/81 устранили бы
неопределённость, и его следует зафиксировать здесь, если оно будет получено.

## 3. ELP2000-82B

Источник: <https://ftp.imcce.fr/pub/ephem/moon/elp82b/> (IMCCE — Observatoire de
Paris), каталог CDS VI/79. Вендоренные файлы — `ELP1`…`ELP36`, `README` и
`elp82b.ps`, побайтово.

Атрибуция:

- Chapront-Touzé M., Chapront J., 1983, *The lunar ephemeris ELP 2000*, Astronomy
  & Astrophysics **124**, 50.
- Chapront-Touzé M., Chapront J., 1988, *ELP 2000-85: a semi-analytical lunar
  ephemeris adequate for historical times*, Astronomy & Astrophysics **190**,
  342.
- Решение ELP2000-82B; константы подогнаны под JPL DE200/LE200; распространяется
  IMCCE — Observatoire de Paris.
- Эталонные программы чтения: Bureau des Longitudes, MCJCGF.9601; `README`
  составлен G. Francou (BDL), февраль 1996.

Статус лицензии:

- Как и в случае VSOP87, вышестоящий архив **не содержит явной лицензии**. К
  нему применяется то же принятие риска для общественного достояния.
- Данные не перелицензируются и распространяются без изменений с полной
  атрибуцией и без гарантий.
- Программы чтения на Fortran `elp82b_1`, `elp82b_2` и исполняемые файлы 1995
  года `test1.x`, `test1.exe`, `test2.x`, `test2.exe` **не вендорятся и не
  распространяются**; они использовались только для перекрёстной проверки
  форматов вне репозитория.

## 4. VSOP2013 / VSOP2010 / TOP2013 / TOP2010 (только загрузка)

Источник: <https://ftp.imcce.fr/pub/ephem/planets/>. Эти серии **не** входят в
репозиторий, ни в один крейт и ни в один релизный архив.

Дерево FTP IMCCE указывает:

> THE USE OF THESE DATA IS SUBJECTED TO CONDITIONS.

(«ИСПОЛЬЗОВАНИЕ ЭТИХ ДАННЫХ ПОДЧИНЕНО УСЛОВИЯМ».)

и отсылает к <https://www.imcce.fr/mentions-legales>, которая требует явного
разрешения на воспроизведение данных и ограничивает коммерческое или
профессиональное использование.

Следовательно:

- `scripts/fetch-planetary-data.sh` загружает файлы в каталог **вне**
  репозитория (по умолчанию `/tmp/octant-planetary-data`);
- `cargo xtask planetary convert` отказывается записывать результат внутри
  репозитория;
- ничего из этого каталога нельзя коммитить, вендорить в крейт, использовать
  как фаззинг-семя или публиковать в релизном архиве без письменного
  разрешения IMCCE;
- конвертер и верификатор архива активно отклоняют эти имена файлов.

Пользователи, загружающие данные, делают это под собственную ответственность
и на условиях IMCCE. Octant не даёт никаких заверений об их пригодности для
каких-либо целей.

## 5. ELP/MPP02 (только загрузка)

Источник: <https://polac.obspm.fr/pub/2_lunar_solutions/2_elpmpp02/>
(IMCCE/SYRTE -- Observatoire de Paris; распространение декабря 2002 года,
9 файлов, 3 674 705 B). Серии **не** входят в репозиторий, ни в один крейт и ни
в один релизный архив.

Атрибуция:

- Chapront J., Francou G., 2003, *The lunar theory ELP revisited. Introduction
  of new planetary perturbations*, Astronomy & Astrophysics **404**, 735.
- Файлы ELP/MPP02, IMCCE/SYRTE -- Observatoire de Paris.

Статус лицензии:

- Для серий коэффициентов не опубликовано явной открытой лицензии или
  разрешения на распространение. Проект рассматривает их как данные
  IMCCE/SYRTE, доступные только через загрузку, на условиях использования
  Observatoire de Paris / IMCCE.
- `scripts/fetch-elpmpp02.sh` пишет в кэш вне репозитория;
  `cargo xtask elpmpp02 convert` отказывается писать внутри git-репозитория;
  ни исходные файлы, ни `elpmpp02-llr.octant`/`elpmpp02-de405.octant` нельзя
  коммитить, вендорить, использовать как фаззинг-семя или включать в релизный
  архив без разрешения.
- Крейт `octant-elpmpp02` и скрипты распространяются как `MIT OR Apache-2.0`;
  это не перелицензирует данные и производные контейнеры. Файлы
  `ELPMPP02.for`, `README.TXT` и `elpmpp02.pdf` загружаются для справки и
  проверки и не вендорятся.

## 6. INPOP21a, EPM2021 и EPM2021H (только загрузка)

Источники: <https://ftp.imcce.fr/pub/ephem/planets/inpop21a/> (IMCCE,
Observatoire de Paris) и <https://ftp.iaaras.ru/pub/epm/EPM2021/SPICE/>,
<https://ftp.iaaras.ru/pub/epm/EPM2021H/SPICE/> (Институт прикладной
астрономии РАН). Ни одно из этих ядер или преобразованных контейнеров
`.octant` не входит в репозиторий, крейт или релизный архив.

- **INPOP21a** (Legal Notice IMCCE, <https://www.imcce.fr/mentions-legales>):
  воспроизведение и коммерческое/профессиональное использование требуют
  предварительного разрешения IMCCE. Только загрузка; не распространять и не
  поставлять в архиве.
- **EPM2021 / EPM2021H** (Terms of Use ИПА РАН,
  <https://iaaras.ru/en/dept/ephemeris/epm/2021/>): научное использование с
  атрибуцией и признанием проекта EPM и его публикаций; не представлять как
  собственные и не распространять в составе Octant.
- Скрипты загружают данные в пользовательские кэши вне репозитория, проверяют
  `Content-Length`/SHA-256 и записывают `SHA256SUMS.<source>`; преобразование
  использует потоковую команду `cargo xtask spk convert`, а полученные
  контейнеры остаются только локальными кэшами. SPK-части EPM2021 и EPM2021H
  локально преобразованы в 22-секционные контейнеры v6; `.bpc` лунной
  либрации этим SPK-конвейером не конвертируется. Лунные PCK `.bpc/.tf`
  EPM2021 (`moonlibr_epm2021.bpc/.tf`, 11 985 920 / 2 290 Б) и INPOP21a m100
  (`inpop21a_TDB_m100_p100_spice.bpc/.tf`, 2 400 256 / 541 Б из архива
  24 194 181 Б) загружаются отдельным скриптом `scripts/fetch-lunar-pck.sh`
  (`--accept-license`, кэш вне репозитория) и преобразуются `cargo xtask pck
  convert` в локальный `lunar.octant` (`OCTAUX1`/`OCTPCK1`); эталонный
  `moon_pa_de421_1900-2050.bpc` (NAIF) — только локальные тесты. Ни `.bpc/.tf`,
  ни сконвертированные `.octant` не коммитятся, не включаются в `.crate`/
  архив и не распространяются; EPM2021H/m1000 `.bpc` не проверялись и не
  загружаются скриптом. Код `octant-pck`, `xtask pck` и скрипта —
  `MIT OR Apache-2.0`, данные не перелицензируются. Условия вышестоящих
  источников не меняются; см. [`pck.md`](pck.md) и
  [`numerical-sources.md`](numerical-sources.md).

## 7. SPK-ядра JPL/NAIF и преобразованные численные контейнеры (только загрузка)

SPK-ядра JPL Development Ephemeris (например, `de440s.bsp`, `de440.bsp`,
`de441_part-1.bsp`/`de441_part-2.bsp`, `de442s.bsp`, `de442.bsp`, более старые
ядра `a_old_versions`), SPK-ядра спутников/астероидов/комет/космических
аппаратов и любые численные контейнеры `.octant`, созданные из них, **не**
входят в этот репозиторий, ни в один опубликованный крейт и ни в один
релизный архив.

- `scripts/fetch-jpl-ephemeris.sh` загружает их из NAIF/JPL
  (<https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/>) во временный или
  кэш-каталог вне репозитория;
- `cargo xtask spk convert` (псевдоним `jpl convert`) записывает результат по
  указанному пути; репозиторий не содержит ни SPK-ядра, ни преобразованного
  контейнера DE, ни каталога кэша;
- проект не заявляет лицензию или право собственности на эти ядра или их
  производные контейнеры и не перелицензирует их под MIT/Apache-2.0. Их
  использование и любое распространение регулируются условиями вышестоящего
  источника NASA/JPL-Caltech/NAIF; пользователи должны провести собственную
  юридическую оценку.

## 8. Сгенерированные контейнеры

Контейнеры, доступные только через загрузку (`elpmpp02-*.octant`,
`inpop21a_*.octant`, `epm2021*.octant`, JPL DE, `lunar.octant` из
`.bpc/.tf`), являются локальными артефактами пользователя, никогда не
коммитятся и не архивируются и несут
условия исходных данных вышестоящего источника, а не лицензии кода
MIT/Apache.


`data/vsop87/octant/*.octant` и `data/elp82b/octant/elp82b.octant` — это
воспроизводимые побайтово преобразования v6 сырых серий (chunked SHA-256;
раскладка банков `OCTBANK5` та же, что в v4/v5; см. `docs/container.md`). Они
содержат те же
числовые коэффициенты, что и исходные данные, и поэтому несут **ту же
атрибуцию и то же принятие риска**, что и сырые файлы. Они не
перелицензируются под MIT/Apache-2.0.

Файлы `manifest.toml` для каждой теории, объединённый индекс `manifest.toml`
архива и `SHA256SUMS` — это сгенерированные метаданные об этих файлах, и они
распространяются на тех же условиях, что и описываемые ими данные.

## 9. ERFA v2.0.1 (BSD-3-Clause)

Источник: <https://github.com/liberfa/erfa>, тег `v2.0.1`, коммит
`9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3` (2023-10-13). ERFA
(Essential Routines for Fundamental Astronomy) — перелицензированная с
разрешения IAU SOFA Board версия библиотеки SOFA с префиксом `era`.

В репозиторий побайтово вендорены шесть файлов: `LICENSE`, `dat.c`, `dtdb.c`,
`nut00a.c` (118 469 Б, SHA-256
`a1538ec0277745db974ab76ca4b678a7602249bccecf9474e2b0268f9c2032ef`,
`eraNut00a`: `xls[678]` + `xpl[687]`), `nut00b.c` и `s06.c` — всего 226 900 Б.
Подробности происхождения, размеры, SHA-256, правила генерации таблиц и
перечень вручную портированных функций собраны в
[`data/erfa/PROVENANCE.md`](../data/erfa/PROVENANCE.md) и
`data/erfa/SHA256SUMS`; исходный C-код не компилируется и используется только
генератором `cargo xtask erfa gen/check`.

ERFA распространяется под **BSD-3-Clause** (Copyright (C) 2013-2021, NumFOCUS
Foundation; в заголовках C-файлов — 2013-2023). Оригинальный текст лицензии
лежит в `data/erfa/LICENSE`, а его неизменённые копии — в корневом
[`LICENSE-ERFA`](../LICENSE-ERFA), `crates/octant-time/LICENSE-ERFA`,
`crates/octant-frames/LICENSE-ERFA`, `crates/octant-apparent/LICENSE-ERFA` и
`crates/octant-observer/LICENSE-ERFA`; копии внутри крейтов попадают в
`.crate`. Лицензия сохраняет признание происхождения SOFA и запрещает
использовать имена Standards Of Fundamental Astronomy Board, IAU и участников
для продвижения производных продуктов без письменного разрешения.

* `data/erfa/` (включая C-файлы) **не** входит в `.crate`: упаковываются
  только сгенерированные `crates/octant-time/src/tables.rs`,
  `crates/octant-frames/src/tables.rs`, `crates/octant-frames/src/tables_2000a.rs`
  (236 092 Б; из `nut00a.c`, подключается в `lib.rs` только под фичей
  `iau2000a`, без неё не компилируется), `LICENSE-ERFA` и исходники Rust
  крейтов. Это проверяет `scripts/check-crate-contents.sh`.
* Портированные из ERFA v2.0.1 формулы живут также в `octant-apparent`
  (`eraAb`, `eraLd`/`eraLdsun`, `eraPmpx`, `eraPmsafe`, `eraStarpm`,
  `eraStarpv`, `eraPvstar`, интеграция `eraAtciq`-цепочки) и
  `octant-observer` (`eraRefco`, `eraAtioq`/`eraAtco13`-совместимое
  наблюдаемое место); оба крейта несут `LICENSE-ERFA`. `octant-stars`
  содержит только собственный код и `LICENSE-ERFA` не требует.
* `octant-pck` не содержит собственных ERFA-производных файлов или таблиц:
  frame bias ICRS↔J2000 берётся вызовом
  `octant_frames::icrs_to_equator_j2000()`, поэтому `LICENSE-ERFA` в
  `octant-pck` не копируется; атрибуция ERFA сохраняется в зависимом
  `octant-frames` (его `LICENSE-ERFA` входит в `.crate`).
* Сгенерированные таблицы `tables.rs`/`tables_2000a.rs` и файлы с прямым
  портом формул несут атрибуцию ERFA в заголовках/комментариях:
  `// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA`.
* Поле `license = "MIT OR Apache-2.0"` в `Cargo.toml` и общие лицензии проекта
  применяются **только к оригинальному коду Octant** и не перелицензируют
  ERFA-производные таблицы и портированный код; для них действует BSD-3-Clause
  с сохранением оригинального текста лицензии.
* `cargo-deny` уже разрешает `BSD-3-Clause` в `deny.toml`; новых внешних
  Cargo-зависимостей ERFA не добавляет.

## 10. IERS EOP и leap-second данные (только загрузка)

Источники (жёсткий HTTPS allowlist в `scripts/fetch-iers-eop.sh`):

- `finals2000A.all` — USNO/IERS Bulletin A/B Earth orientation parameters
  (<https://datacenter.iers.org/data/latestVersion/finals2000A.all>);
- EOP 20 C04 `eopc04.1962-now` — IERS / Paris Observatory
  (<https://hpiers.obspm.fr/iers/eop/eopc04/eopc04.1962-now>);
- `leap-seconds.list` — IERS/NIST NTP leap-second таблица
  (<https://hpiers.obspm.fr/iers/bul/bulc/ntp/leap-seconds.list>).

Условия и статус распространения:

- EOP-данные производятся IERS (International Earth Rotation and Reference
  Systems Service) и её продуктовыми центрами (USNO, Paris Observatory/OP, IGN
  и др.); leap-second данные распространяются IERS/NIST. Octant **не**
  перелицензирует эти данные и не заявляет для них лицензию MIT/Apache-2.0.
- Файлы EOP/leap **не** входят в git, `data/`, `.crate` или релизный архив;
  библиотека не содержит HTTP-клиента, не читает URL из переменных окружения и
  не скачивает данные автоматически. Парсеры `octant-observer::eop`
  (`parse_finals2000a_into`, `parse_c04_into`, `parse_leap_seconds_into`,
  `parse_leap_dat_into`) обрабатывают только переданные байты; `std`-обёртки
  читают локальные регулярные файлы с лимитом размера.
- `scripts/fetch-iers-eop.sh` (fetch-only) требует `--accept-license`,
  отказывается писать внутри git-репозитория (включая `data/` и корень
  проекта), пишет `<file>.part` с атомарным переименованием, ведёт
  `SHA256SUMS`, `manifest.json` и per-file JSON с `source_url`, `fetched_at`,
  `sha256`, `bytes`, проверяет TLS и ограничивает время/редиректы/размер
  (64 MiB). Скачанные файлы остаются локальным кэшем пользователя; при
  использовании/распространении производных сохраняйте атрибуцию и условия
  upstream (<https://www.iers.org/>).
- Код парсеров и скрипт распространяются под `MIT OR Apache-2.0`; это не
  перелицензирует данные IERS/NIST. См. [`observer.md`](observer.md) и
  [`../NOTICE`](../NOTICE).

## 11. Hipparcos-2 и Gaia (только загрузка)

Файлы **Hipparcos-2** (`ReadMe`, `hip2.dat.gz`, `hip2.dat`) и **Gaia**
(локальный CSV/TSV/ECSV-экспорт или ответ Gaia Archive TAP), а также любые
производные звёздные контейнеры `stars.octant`, `hipparcos2.octant`,
`gaia-subset.octant` (`OCTAUX1`, `aux_kind = 4`, `aux_schema = 1`,
`OCTSTR1`) **не** входят в репозиторий, `data/`, `.crate`, fuzz-корпус или
релизный архив. Их загружает/регистрирует только
`scripts/fetch-star-catalog.sh` (требует `--accept-license`, пишет в кэш вне
репозитория, `.part` + атомарное переименование, `SHA256SUMS`/
`SHA256SUMS.stars`/`manifest.json`); `cargo xtask stars convert` отказывается
писать в git/`data/`/`dist/`/`.crate`. Библиотека и `xtask` не ходят в сеть.

- **Hipparcos-2** — CDS I/311, van Leeuwen F., 2007, A&A **474**, 653.
  Источник: <https://cdsarc.cds.unistra.fr/viz-bin/cat/I/311>; в проверочной
  сессии 2026-12-22 канонический FTP-путь отдавал HTTP 404, скрипт
  закрепляет зеркало VizieR CfA
  <https://vizier.cfa.harvard.edu/ftp/cats/I/311/> (pinned размеры/SHA-256:
  `ReadMe` 10 375 Б, `hip2.dat.gz` 8 977 907 Б, `hip2.dat` 32 673 535 Б).
  В `ReadMe` нет явного текста открытой лицензии; статус неясен. Проект
  рассматривает данные как доступные только через загрузку с атрибуцией
  van Leeuwen (2007)/CDS I/311; не коммитить, не вендорить, не включать в
  архив/крейты и не распространять без собственной юридической оценки.
  Данные происходят из миссии ESA Hipparcos.
- **Gaia** — ESA/Gaia/DPAC,
  <https://www.cosmos.esa.int/web/gaia-users/license>: **CC BY-NC 3.0 IGO**.
  Требуется атрибуция ESA/Gaia/DPAC; некоммерческое использование —
  ответственность пользователя; Octant не перелицензирует данные. Скрипт
  принимает только локальный файл ≤ 256 МиБ (`--gaia-file`) или одну
  ADQL-выборку с ровно одним `TOP N` (по умолчанию до 200 000, потолок
  10 000 000; `--gaia-query`, один HTTPS GET, без пагинации); полный
  `gaia_source` не скачивается и не поддерживается. URL/запрос/лицензия
  сохраняются в `manifest.json` и метаданных контейнера.
- **Скрипт и конвертер** `scripts/fetch-star-catalog.sh`, `xtask stars`,
  `octant-stars` и изменения `octant-data` распространяются под
  `MIT OR Apache-2.0`; это не перелицензирует Hipparcos-2/Gaia или
  производные контейнеры. `octant-stars` не содержит ERFA-кода/таблиц и
  `LICENSE-ERFA` не требует. Подробности — [`stars.md`](stars.md) и
  `NOTICE`.

## 12. Стороннее программное обеспечение

Используются только разрешительные зависимости. Опциональные фичи подключают:

| Крейт | Используется в | Лицензия |
|---|---|---|
| `sha2` | `octant-data` (дайджест payload) | MIT OR Apache-2.0 |
| `memmap2` | `octant-data` (`mmap`, по умолчанию), `xtask` | MIT OR Apache-2.0 |
| `libc` | `octant-data` (Unix `O_NOFOLLOW`) | MIT OR Apache-2.0 |
| `libm` | `octant-spk`, `octant-jpl`, крейты теорий, включая `octant-elpmpp02` (фича `libm`) | MIT |
| `rayon` | опциональные фичи `parallel` | MIT OR Apache-2.0 |
| `criterion` | только бенчмарки, не публикуется | Apache-2.0 OR MIT |

Точные версии закреплены в `Cargo.lock`; запустите `cargo metadata` для
авторитетного списка. Их тексты лицензий в этом репозитории не
воспроизводятся.

## 13. Малые тела: MPCORB, SBDB и Horizons (только загрузка)

- **MPCORB** (<https://minorplanetcenter.net/>) — выгрузка Minor Planet
  Center. Условия использования/авторские права MPC требуют указания
  источника (Minor Planet Center); данные не входят в Octant. Скрипт
  `scripts/fetch-small-body-catalog.sh` требует `--accept-license` перед
  сетевыми запросами; `xtask catalog build` только читает локальные файлы.
- **Small-Body Database (SBDB)** (<https://ssd.jpl.nasa.gov/>) и **Horizons**
  (<https://ssd.jpl.nasa.gov/horizons/>) — NASA/JPL Solar System Dynamics;
  использование подчинено NASA/JPL/Caltech и JPL SSD Fair Use; требуется
  атрибуция NASA/JPL. `scripts/fetch-small-body-catalog.sh` и
  `scripts/fetch-horizons-spk.sh` пишут только в кэш вне репозитория,
  используют последовательные HTTPS-запросы с лимитами и не перераспространяют
  данные; Horizons-запросы ограничены ≤ 200 лет на запрос.
- **Каталог `small-bodies.octant` (`OCTCAT1`)** и **SPK малых тел** — локальные
  производные артефакты пользователя; их нельзя коммитить, вендорить в крейты,
  включать в релизный архив или публиковать без разрешения. Алиасы в каталоге
  берутся только из полей источника; истинность/полнота данных — на стороне
  MPC/JPL.
- `octant-catalog` и скрипты распространяются под `MIT OR Apache-2.0`; это не
  перелицензирует MPC/SBDB/Horizons-данные и производные контейнеры. См.
  [`small-bodies.md`](small-bodies.md) и `NOTICE`.

## 14. Чек-лист распространения

Перед публикацией форка, архива или контейнера:

1. Сохраняйте `NOTICE`, `PROVENANCE-vsop87.md`, `PROVENANCE-elp82b.md`,
   `data/erfa/PROVENANCE.md` и `LICENSE-ERFA` (в корне и в `octant-time`,
   `octant-frames`, `octant-apparent`, `octant-observer`);
   `octant-pck`, `octant-stars` и `octant-events` собственных
   ERFA-файлов/таблиц не содержат и `LICENSE-ERFA` не требуют.
   При изменении `NOTICE` релизный архив `octant-data-v6.tar.zst`
   пересобирается, а его размер/SHA-256 в `dist/SHA256SUMS`
   синхронизируются.
2. **Не** перелицензируйте данные под MIT/Apache или любую другую лицензию
   кода.
3. **Не** добавляйте файлы, контейнеры или производные коэффициенты
   VSOP2013/VSOP2010/TOP2013/TOP2010, ELP/MPP02 или INPOP21a без письменного
   разрешения IMCCE (и ИПА РАН для данных EPM) и не добавляйте данные
   EPM2021/EPM2021H в нарушение Terms of Use ИПА РАН.
4. **Не** поставляйте SPK-ядра NAIF/JPL, ядра INPOP21a/EPM2021/EPM2021H или
   преобразованные DE/численные контейнеры в составе релизного
   архива/крейтов Octant; за распространённые преобразованные контейнеры
   пользователь отвечает сам на условиях вышестоящего источника.
5. Проверьте архив: `./scripts/verify-data.sh <archive>`; сравните его SHA-256
   с независимо полученным значением.
6. Проверьте, что ни один крейт не содержит данных:
   `./scripts/check-crate-contents.sh`.
7. Если вы изменяете данные или преобразование, явно укажите это; вышестоящие
   теории не отвечают за ваши изменения.
8. Не коммитьте и не включайте в архив/крейты Horizons SPK, `small-bodies.octant`
   или выгрузки MPCORB/SBDB; сохраняйте атрибуцию MPC и NASA/JPL SSD.
9. Не включайте в git/`data/`/архив/крейты файлы IERS EOP/leap
   (`finals2000A`, `eopc04`, `leap-seconds.list`, `tai-utc.dat`); они
   загружаются только локально `scripts/fetch-iers-eop.sh` с
   `--accept-license` и сохранением атрибуции IERS/USNO/Paris Observatory и
   IERS/NIST.
10. Не включайте в git/`data/`/архив/крейты лунные PCK `.bpc/.tf`
    (EPM2021/INPOP21a m100/NAIF DE421) и сконвертированный `lunar.octant`;
    загружайте их только `scripts/fetch-lunar-pck.sh --accept-license` в кэш
    вне репозитория и сохраняйте атрибуцию ИПА РАН/IMCCE/NASA/JPL; EPM2021H и
    INPOP21a m1000 `.bpc` не проверялись и не загружаются скриптом.
11. Не включайте в git/`data/`/архив/крейты Hipparcos-2 (`hip2.dat*`,
    `ReadMe`), Gaia-выгрузки/ответы TAP и производные `stars.octant`/
    `hipparcos2.octant`/`gaia-subset.octant`; загружайте их только
    `scripts/fetch-star-catalog.sh --accept-license` в кэш вне репозитория и
    сохраняйте атрибуцию van Leeuwen (2007)/CDS I/311 и ESA/Gaia/DPAC и
    условия CC BY-NC 3.0 IGO для Gaia; полный `gaia_source` не скачивайте.
12. Проведите собственную юридическую оценку; этот документ не является
    юридической консультацией.
