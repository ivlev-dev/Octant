# Фаззинг парсера контейнеров `.octant`

Парсер в `crates/octant-data` — это граница безопасности: он читает
memory-mapped файлы, которые могут быть усечены, повреждены или созданы
конвертером с ошибками. Путь разбора/валидации — `no_std`, без аллокаций и
без `unsafe` (три аудированных zero-copy-хелпера
`F64Array`/`I16Array`/`U16Array::as_slice` в `container.rs` — единственные
`allow(unsafe_code)` там; см. THREAT_MODEL T-11), но ошибка валидации всё равно
была бы багом корректности и доступности (паника, выход за границы среза,
бесконечный цикл) или способом заставить вычислитель использовать
неконечные коэффициенты. Эти цели существуют, чтобы эта граница оставалась
честной.

Здесь ничто не меняет парсер. `crates/**` не затрагивается. Единственный
принимаемый wire-формат — `format_version = 3`, `term_schema = 6` с
revision-3 банком `OCTBANK3` размером 192 байта (`bank_version = 3`); целей
или seed'ов для legacy-схем 1/3/5 нет.

## Структура

```text
fuzz/
├── Cargo.toml                 cargo-fuzz workspace (libfuzzer-sys)
├── octant.dict                libFuzzer dictionary: magics, versions, flags
├── fuzz_targets/
│   ├── common.rs              parse + walk every accessor, edit-script helper
│   ├── container.rs           arbitrary bytes, current schema-6 rev3 layout
│   ├── container_v3.rs        edit script over elp82b.octant (schema-6 rev3)
│   └── theories.rs            Planetary/Elp82b/Dataset::from_bytes caches
├── scripts/make-corpus.py     deterministic prefix corpus generator
├── fuzz_like/                 standalone harness used when cargo-fuzz is absent
└── run-fuzz-like.sh           one-command fallback runner
```

## Что покрывается

| Класс входа | Цель | Проверяемая граница |
|---|---|---|
| произвольные байты | `container` | magic, версия формата, endianness, усечение |
| префиксы / правки полей ELP82B | `container_v3`, `container` | 112-байтные записи секций, заголовок банка schema-6 rev3, zero/interleaved-плоскости, плоскости калибровки/периода/linear, `u16`-индексы, SHA payload |
| кеши теорий | `theories` | `Planetary::from_bytes`, `Elp82b::from_bytes`, VSOP87 `Dataset::from_bytes`: кеши секций, общие таблицы аргументов, границы ядер |
| каждое усечение | префиксы корпуса + `edit_seed` | короткие чтения, изменения длины mmap, несовпадение `total_len` |
| неподдерживаемые legacy-id | `container` | `format_version != 3`, `term_schema != 6` и `bank_version != 3` отклоняются типизированной ошибкой |

Генератор корпуса записывает префиксы на каждой структурной границе: 0..128 и
поля заголовка, конец таблицы секций, начало/заголовок/конец каждого банка,
последний байт и каждые 8 KiB. Префиксные seed'ы намеренно невалидны;
свойство состоит в том, что они дают типизированную `DataError`, но никогда не
панику.

Закоммиченные файлы `vsop87a..e.octant` и `elp82b.octant` — настоящие seed'ы.
Полный прогон `fuzz/scripts/make-corpus.py` записывает в сумме 4 845 seed'ов.
Генератор также записывает `synthetic/planetary-shared.octant`: крошечную
трёхсекционную, двухтельную раскладку VSOP2013 с общими таблицами
`(phi0, phi1)` уровня тела, interleaved-плоскостью пар `[S_i, C_i]`,
логическими zero-плоскостями `ZERO_S`/`ZERO_C` и `u16`-индексами аргументов.
Она не содержит настоящих значений эфемерид и существует только потому, что
планетарные контейнеры IMCCE доступны лишь fetch-only и не могут быть
закоммичены. Синтетические legacy-контейнеры не создаются: входы schema-1/3/5
проверяли бы только путь отклонения.

## С cargo-fuzz (рекомендуется)

Требуются nightly Rust и `cargo-fuzz`:

```bash
rustup toolchain install nightly
cargo install cargo-fuzz          # network access needed
python3 fuzz/scripts/make-corpus.py

cargo +nightly fuzz run container    -- -dict=fuzz/octant.dict -max_total_time=300
cargo +nightly fuzz run container_v3 -- -dict=fuzz/octant.dict -max_total_time=300
cargo +nightly fuzz run theories fuzz/corpus/synthetic -- -dict=fuzz/octant.dict -max_total_time=300
```

Каталоги корпусов для каждой цели — `fuzz/corpus/<target>`. Генератор создаёт
`vsop87`, `elp82b` и `synthetic`; направьте `container_v3` на группу ELP, если
предпочитаете явный корпус:

```bash
cargo +nightly fuzz run container_v3 fuzz/corpus/elp82b -- -dict=fuzz/octant.dict
```

Падения записываются в `fuzz/artifacts/<target>/`. Падение — блокер релиза:
сократите его (`cargo fuzz tmin ...`), добавьте в seed-корпус и исправьте
валидатор до релиза. Не заглушайте его ослаблением проверки.

## Без cargo-fuzz

`cargo-fuzz` установлен не в каждом окружении. `fuzz_like` собирает настоящий
парсер (с отключёнными фичами по умолчанию, в release-режиме) и прогоняет тот
же корпус по детерминированному расписанию мутаций, выведенному из содержимого
файла, так что сбой воспроизводим на том же дереве:

```bash
./fuzz/run-fuzz-like.sh 200     # 200 mutations per valid seed
```

Он проверяет:

1. каждый не-префиксный seed разбирается с `Verify::Payload`;
2. каждый префикс (все длины до 4 KiB, затем каждые 8 KiB, плюс хвост) либо
   разбирается, либо возвращает типизированную ошибку, и каждый принятый
   префикс полностью обходится;
3. мутации каждого валидного seed'а (перевороты битов, записи байтов, серии
   нулей, копирования блоков, усечения) никогда не паникуют и никогда не
   открывают неконтролируемый доступ к аксессорам;
4. случайные буферы до 4 KiB никогда не паникуют.

Харнесс детерминирован: без часов, без OS-энтропии, фиксированный бюджет
мутаций. Он не заменяет coverage-guided фаззинг и не претендует на
доказательство отсутствия багов.

## Сид-значения и воспроизводимость

`fuzz/scripts/make-corpus.py` копирует закоммиченные контейнеры schema-6
revision 3 побайтово, строит описанный выше синтетический seed с общими
таблицами и генерирует префиксы для обоих. Настоящие серии
VSOP2013/VSOP2010/TOP2013/TOP2010 **не** используются: они доступны только
fetch-only на условиях IMCCE и никогда не должны коммититься, даже как
фаззинг-seed'ы. См. `docs/licenses.md`.

Сгенерированные корпуса игнорируются git. `container_v3` встраивает
закоммиченный контейнер ELP82B через `include_bytes!`, поэтому свежий клон
собирается без запуска генератора; цель `theories` стартует из
сгенерированных каталогов корпусов (`vsop87`, `elp82b`, `synthetic`).
Установите `OCTANT_FUZZ_CORPUS_DIR`, чтобы хранить сгенерированный корпус вне
рабочего дерева (CI-задача так и делает).
