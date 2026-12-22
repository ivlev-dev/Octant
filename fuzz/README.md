# Фаззинг парсера контейнеров `.octant` (v6)

Парсер в `crates/octant-data` является границей безопасности: он читает
отображённые в память файлы, которые могут быть обрезаны, повреждены или
созданы сбойным конвертером. Путь разбора и валидации работает в `no_std`,
не выделяет память и не содержит `unsafe` (три проверенных zero-copy-хелпера
`F64Array`/`I16Array`/`U16Array::as_slice` в `container.rs` — единственные
места с `allow(unsafe_code)`; см. THREAT_MODEL T-11), но ошибка валидации всё
равно стала бы дефектом корректности и доступности (паника, выход за границы
среза, бесконечный цикл) или способом заставить вычислитель потреблять
нефинитные коэффициенты. Эти цели существуют, чтобы эта граница оставалась
честной.

Здесь ничто не меняет парсер. `crates/**` не затрагивается. Единственный
допустимый формат на уровне байтов — `format_version = 6`,
`term_schema = 9`, со 128-байтовым заголовком и записями секций,
аналитическими банками `OCTBANK5` (`bank_version = 5`), численными банками
`OCTNUM5` (`bank_version = 5`), доменом целостности
`OCTANT-V6-CHUNKED-SHA256`, опциональным индексом `OCTIDX1` и опциональным
TLV-расширением `OCTEXT1` в зарезервированных полях заголовков банков,
банком каталога `OCTCAT1` (`bank_kind = 3`), служебным банком `OCTAUX1`
(`bank_kind = 4`) и полезными нагрузками `OCTPCK1` (`aux_kind = 3`,
`aux_schema = 1`) и `OCTSTR1` (`aux_kind = 4`, `aux_schema = 1`; парсер
`octant-data`/`octant-stars` его поддерживает, но текущие fuzz-цели и
`fuzz_like` обходят `StarCatalogBank` (`walk_star_catalog`: `get`/`iter`/
`find_index`/`find_by_source_id`/аксессоры), а `make-corpus.py` содержит
синтетическое семя `synthetic/star-catalog.octant` (`OCTAUX1` `aux_kind = 4`
+ `OCTSTR1`); EOP/leap и остальные известные схемы — типизированный
`UnsupportedAuxSchema`, неизвестные — `UnsupportedAuxKind`).
Старые контейнеры v1..v5 отклоняются типизированной ошибкой
`UnsupportedVersion { found, supported: 6 }`; v5-байты
(`format_version = 5`, `term_schema = 8`, `OCTBANK4`/`OCTNUM4`) входят в
корпус как **негативные** семена и не должны приниматься v6-парсером.

## Структура

```text
fuzz/
├── Cargo.toml                 cargo-fuzz workspace (libfuzzer-sys)
├── octant.dict                libFuzzer dictionary: magics, versions, flags
├── fuzz_targets/
│   ├── common.rs              parse + walk every accessor, edit-script helper
│   ├── container.rs           arbitrary bytes, current v6 layout
│   ├── container_v6.rs        edit script over elp82b.octant (v6)
│   └── theories.rs            Elpmpp02/Planetary/Elp82b/Dataset::from_bytes caches
├── scripts/make-corpus.py     deterministic prefix/negative corpus generator
├── fuzz_like/                 standalone harness used when cargo-fuzz is absent
└── run-fuzz-like.sh           one-command fallback runner
```

## Что покрывается

| Класс входных данных | Цель | Проверяемая граница |
|---|---|---|
| произвольные байты | `container` | магия, версия формата, порядок байтов, усечение, legacy v5-отказ |
| префиксы ELP82B / правки полей | `container_v6`, `container` | 128-байтовые записи секций с `term_schema = 9`, заголовок банка `OCTBANK5` (`bank_version = 5`), нулевые/перемежающиеся плоскости, плоскости калибровки/периода/линейные, индексы `u16`, таблица/корень чанкового SHA-256 v6 |
| кэши теорий | `theories` | `Elpmpp02::from_bytes` (многоаргументные банки ELP/MPP02, `arg_set = 2`, `param_set = 2/3`, секции с 4/13 аргументами), `Planetary::from_bytes`, `Elp82b::from_bytes`, VSOP87 `Dataset::from_bytes`: кэши секций, общие таблицы аргументов, границы ядер |
| каждое усечение | префиксы корпуса + `edit_seed` | короткие чтения, изменение длины mmap, несоответствие `total_len` |
| опциональный индекс | `synthetic/planetary-shared-index.octant` | таблицы пар/рёбер `OCTIDX1`, ссылки на секции, границы индекса |
| численные банки | `synthetic/numeric-*.octant` | все кодировки `OCTNUM5` 1..7 (хранимая/вычисляемая скорость, нормализованная скорость, сетки и блочные индексы Lagrange/Lagrange18/Hermite/split-Hermite, MDA/type 1 с `DLSIZE = 71` и MDA/type 21 с `DLSIZE = 111`, Kepler равномерный/неравномерный, Elements 12/17), компактные фиксированные шаги записей с точной полезной нагрузкой, аксессоры записей и флаги |
| неподдерживаемые legacy-id | `container`, `fuzz_like`, `negative/*` | `format_version = 5`, `term_schema = 8`, `bank_version = 4` и v5-домен отклоняются типизированной ошибкой; v5-семена никогда не принимаются |
| служебные банки и расширения v6 | `container` | `OCTCAT1` (каталог) валидируется и отклоняет битые SoA/индексы/строки типизированно; `OCTAUX1`/`OCTPCK1` (PCK orientation) и `OCTAUX1`/`OCTSTR1` (звёздный каталог) валидируются и обходятся (`TermView::Aux`, `AuxBank`/`PckBank`/`StarCatalogBank`, все аксессоры, включая бинарный поиск и итератор), ошибки — `UnsupportedAuxKind`/`UnsupportedAuxSchema`/`CorruptAuxBank`/`NonFiniteAuxValue`; `OCTEXT1` TLV валидируется (неизвестный критический тег — `UnsupportedExtensionTag`, битые длины/порядок/дополнение — `CorruptExtension`) |

Генератор корпуса записывает префиксы на каждой структурной границе: 0..128 и
поля заголовка, конец таблицы секций, начало/заголовок/конец каждого банка,
последний байт и каждые 8 KiB. Префиксные семена намеренно невалидны; свойство
в том, что они порождают типизированную `DataError`, но никогда не паникуют.

Закоммиченные файлы v6 `vsop87a..e.octant` и `elp82b.octant` — настоящие
семена. `make-corpus.py` генерирует синтетическую аналитическую раскладку с
общей таблицей (с индексом `OCTIDX1` и без него), синтетическое семя
многоаргументной теории `elpmpp02-synthetic.octant` (`arg_set = 2`,
`param_set = 2`, `ZERO_B`, банки с 4 и 13 аргументами, метаданные секции
ELP/MPP02), синтетическое семя каталога `catalog-chiron.octant` (`OCTCAT1`,
Chiron, элементы, key/id-индексы, строковый пул), синтетические PCK-семена
`pck-orientation.octant` (один сегмент) и `pck-orientation-multi.octant`
(два сегмента, body 301, frame classes 1800304/1900301, Чебышёвы
коэффициенты и метаданные контейнера; `OCTAUX1` с `aux_kind = 3`,
`aux_schema = 1`, payload `OCTPCK1`) и компактные семена
`OCTNUM5` для каждой кодировки, семейства флагов и варианта индекса
(кодировки 1/3/5 используют точные
компактные шаги полезной нагрузки и 64-байтовое выравнивание банков;
устаревшие шаги с дополнением нулевым хвостом покрыты модульными тестами в
`octant-data`). Отдельно генерируется группа `negative/`: валидные v5-байты,
полученные из синтетических v6-семян заменой версии/схемы/магии банков и
домена чанкового корня на v5, — они обязаны отклоняться v6-парсером.

Закоммиченный корпус содержит **1 738 файлов** (31 валидное корневое семя,
включая `synthetic/catalog-chiron.octant`, `synthetic/star-catalog.octant`,
`pck-orientation.octant` и `pck-orientation-multi.octant`, 4 v5-негативных
корня и их префиксы; `vsop87: 235`, `elp82b: 41`, `synthetic: 1230`,
`negative: 232`; 9 388 943 Б; 98 PCK-файлов — 2 корня + 96 префиксов,
33 936 Б; группа `star-catalog` — 49 файлов: корень и 48 префиксов); он
остаётся в районе низких двузначных мегабайт. Синтетические контейнеры не содержат реальных
значений эфемерид; они существуют потому,
что планетарные контейнеры IMCCE, серии ELP/MPP02, ядра INPOP21a/EPM, лунные
PCK `.bpc/.tf` и JPL DE доступны только через загрузку и не могут быть
закоммичены. Словарь `fuzz/octant.dict` включает `OCTAUX1\0`, `OCTPCK1\0` и
`DAF/PCK `. Синтетические PCK-семена входят в корпус; `OCTAUX1`/`OCTPCK1`
валидируются и обходятся (`TermView::Aux`, `AuxBank`/`PckBank`) как в
`fuzz/fuzz_targets/common.rs`, так и в `fuzz_like` (`fuzz/fuzz_like/src/main.rs`).
Синтетическое звёздное семя `synthetic/star-catalog.octant` (`OCTAUX1` с
`aux_kind = 4`, `aux_schema = 1`, payload `OCTSTR1`; префиксы генерируются
автоматически) входит в закоммиченный корпус и создаётся `make-corpus.py`;
`fuzz/fuzz_targets/common.rs` и `fuzz_like/src/main.rs` обходят
`StarCatalogBank` (`walk_star_catalog`), а словарь `fuzz/octant.dict`
дополнен `OCTSTR1\0` и пробами флагов/полей звёздного каталога. Реальные
Hipparcos-2/Gaia в корпус не добавляются — только синтетика. Число файлов и
размер в этом README соответствуют текущему корпусу; после локального
изменения семян перегенерируйте его командой
`python3 fuzz/scripts/make-corpus.py`.

## С cargo-fuzz (рекомендуется)

Требуются nightly Rust и `cargo-fuzz`:

```bash
rustup toolchain install nightly
cargo install cargo-fuzz          # network access needed
python3 fuzz/scripts/make-corpus.py

cargo +nightly fuzz run container    -- -dict=fuzz/octant.dict -max_total_time=300
cargo +nightly fuzz run container_v6 -- -dict=fuzz/octant.dict -max_total_time=300
cargo +nightly fuzz run theories fuzz/corpus/synthetic -- -dict=fuzz/octant.dict -max_total_time=300
```

Каталоги корпусов для каждой цели — `fuzz/corpus/<target>`. Генератор
создаёт `vsop87`, `elp82b`, `synthetic` и `negative`; направьте
`container_v6` на группу ELP, если предпочитаете явный корпус, а `container`
— на `negative`, чтобы сразу гонять v5-отказ:

```bash
cargo +nightly fuzz run container_v6 fuzz/corpus/elp82b -- -dict=fuzz/octant.dict
cargo +nightly fuzz run container fuzz/corpus/negative -- -dict=fuzz/octant.dict
```

Крэши записываются в `fuzz/artifacts/<target>/`. Крэш — блокер релиза:
сократите его (`cargo fuzz tmin ...`), добавьте в корпус семян и исправьте
валидатор до выпуска. Не заглушайте его ослаблением проверки.

## Без cargo-fuzz

`cargo-fuzz` установлен не в каждом окружении. `fuzz_like` собирает настоящий
парсер (с отключёнными фичами по умолчанию, в release-режиме) и прогоняет тот
же корпус с детерминированным расписанием мутаций, производным от содержимого
файла, так что сбой воспроизводим из того же дерева:

```bash
./fuzz/run-fuzz-like.sh 200     # 200 mutations per valid seed
```

Он проверяет:

1. каждое валидное семя, не являющееся префиксом, разбирается с
   `Verify::Payload` и имеет `format_version = 6`;
2. каждое негативное v5-семя (каталог `negative/`) отклоняется с
   типизированной ошибкой и никогда не принимается;
3. каждый префикс (все длины до 4 KiB, затем каждые 8 KiB, плюс хвост) либо
   разбирается, либо возвращает типизированную ошибку, и каждый принятый
   префикс обходится;
4. мутации каждого валидного и негативного семени (инверсии битов, записи
   байтов, серии нулей, копирование блоков, усечение) никогда не паникуют и
   не открывают непроверенный аксессор;
5. случайные буферы до 4 KiB никогда не паникуют.

Харнесс детерминирован: без часов, без энтропии ОС, с фиксированным бюджетом
мутаций. Он не заменяет фаззинг с покрытием и не претендует на
доказательство отсутствия ошибок.

## Семена и воспроизводимость

`fuzz/scripts/make-corpus.py` побайтово копирует закоммиченные контейнеры v6,
строит синтетические семена с общей таблицей, PCK-семена (`OCTAUX1`/`OCTPCK1`),
численные семена, описанные выше, и негативные v5-семена, и генерирует
префиксы для всех них. Реальные
серии VSOP2013/VSOP2010/TOP2013/TOP2010, ELP/MPP02, INPOP21a, EPM2021/EPM2021H,
лунные PCK `.bpc/.tf` и JPL DE **не** используются: они доступны только через
загрузку и никогда не должны коммититься, даже как фаззинг-семена. См.
`docs/licenses.md` и `docs/pck.md`.

Сгенерированные корпуса игнорируются git. `container_v6` встраивает
закоммиченный контейнер ELP82B через `include_bytes!`, поэтому свежий клон
собирается без запуска генератора; цель `theories` стартует из сгенерированных
каталогов корпусов (`vsop87`, `elp82b`, `synthetic`). Задайте
`OCTANT_FUZZ_CORPUS_DIR`, чтобы хранить сгенерированный корпус вне worktree
(это делает CI-задача).
