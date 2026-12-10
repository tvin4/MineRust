# Отчёт Шага 51 (полный)

## 51.0 — хвост записи шага 50 (сделано, `5c38972`)

- `docs/PROGRESS.md`: добавлен раздел «Шаг 50» (50.0 WORKFLOW/BACKLOG и 50a
  LpVec3), `docs/HANDOFF.md` переведён на шаг 50.
- Gate: `cargo fmt --check` 0, `clippy --workspace --all-targets -- -D warnings`
  0, `cargo test --workspace` 0, тайминг-набор (4 теста, `--test-threads=1
  --ignored`) 0.
- Тест (в) `crates/parity/tests/entity_stream_parity.rs` — `#[ignore]`, не
  запускался (нужна установка владельца); правкой LpVec3 не задет: нормализация
  меняет `entity_id`, скорость проходит decode→encode байт-в-байт.
- `repo 3 948 МБ, data 17 928 МБ, free 159.9 ГБ`.

## 51a — данные дропа (сделано, `81f3411`)

- Добавлен `tools/generate-loot-tables.ps1`: экспорт всех
  `data/minecraft/loot_table/**` из реального `server-26.3.jar` в
  `%MINERUST_DATA%\reports\loot_tables.json` (1447 таблиц, в репозиторий не
  коммитится).
- Таблица «блок → дроп» (stone/grass_block/dirt/oak_log/sand/gravel/
  coal_ore/oak_leaves) — `docs/STEP40-VANILLA-TRACES.md` 7.13, у каждого
  числа источник.
- Параметры: тип сущности 72 (`minecraft:item`); `PickupDelay=10`, `Age=0`,
  `Motion` (±~0.1, +0.2, ±~0.1) — s47drop golden. `Pos` (смещение) и `uuid`
  не записаны — помечены `unverified`; `id` — монотонный счётчик соединения
  (49b, без reuse).

## 51b–51f — не выполнялось

Сессия закончилась на 51a. Следующий — 51b (детерминированный аллокатор
entity id/uuid), затем 51c модель ItemEntity/ItemStack, 51d спавн при
ломании, 51e видимость A/B, 51f сценарий `s50` в run-all.

## Размеры

`repo 3 948 МБ, data 17 928 МБ, free 159.9 ГБ` (на момент 51a; после снятия
данных могут вырасти).

## 51.1 — политика хранения (сделано, `3977778`)

В `tools/generate-loot-tables.ps1` добавлен комментарий: `reports\loot_tables.json`
— класс C (не удаляется), скрипт пишет только этот файл, как пересоздать.

## 51a2 — Pos и uuid (сделано, `9085449`)

Сценарий `s51drop` (20/20 ломаний): все дропы у блока, Age=1, `PickupDelay=9`
(спавн 10), спавн `my=0.2`. Позиция спавна: x/z = центр блока + равномерно
±~0.25 (наблюдаемое -0.20..0.24); y = 200.5 + [-0.35,0.18] — формула всё ещё
`unverified` (нужна выборка Age=0). `uuid`: 20/20 уникальны → случайный на
предмет. Записано в STEP40 7.13.

## 51b — аллокатор entity id (сделано, `8b1ec97`)

`net::game::EntityIdAllocator`: монотонная выдача, без reuse; тесты «одинаковый
вход → тот же ряд id» и «id не переиспользуется». Решение — в
`docs/DECISIONS.md`. UUID аллокатор не трогает (см. 51a2).

## 51c — модель ItemEntity/ItemStack (сделано, `05efdf0`)

`net::game::item_entity::ItemEntity { id, uuid, stack, pos, velocity, age,
pickup_delay }` и `metadata()` = `08 07` + `protocol::ItemStack` + `0xFF`.
Побайтные тесты: метаданные одного камня = `08 07 01 01 00 00`, полный
`set_entity_data` payload = `a7 04 08 07 01 01 00 00 ff`; round-trip стека.

## 51d–51f — не выполнялось

Сессия закончилась на 51c. Осталось: 51d спавн при ломании (регион/сеть),
51e видимость A/B, 51f сценарий `s50` в run-all.

## Gate/размеры

fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0, тайминг-набор 0.
repo 4 030 МБ, data 18 043 МБ, free 159.7 ГБ.

## 51d — спавн предмета при ломании (частично, `feebd1d`, `39cb107`)

**Данные (`feebd1d`).** Повторный `s51drop` с игроком в 3 блоках: 20/20
дропов, Age=1, `PickupDelay=9` (спавн 10), `my=0.2`. Смещение спавна:
x/z = центр блока + U(−0.25,0.25) (наблюдаемое −0.226..0.247), y =
block.y + 0.4 ±0.25 (наблюдаемое 200.16..200.62; константа +0.4
`unverified`, разброс ±0.25 подтверждён). UUID 20/20 уникальны. STEP40 7.13.

**Код (`39cb107`).** `net::game::block_drop`: `drop_position`,
`drop_velocity` (`(±0.1,+0.2,±0.1)`), `spawn_item` (AddEntity тип 72 с LpVec3
+ SetEntityData с ItemStack). Побайтные тесты: метаданные `08 07 01 01 00 00`,
payload `a7 04 08 07 01 01 00 00 ff`, round-trip AddEntity.

**Блокер.** «В мире появился предмет» и отправка пакетов игрокам не сделаны:
нет реестра item protocol-id (block→item id) в рантайме и нет слоя предметов
в `Region`/`Scheduler`; видимость/стрим предметов вынесены в шаг 52. Решение
владельца: делать item-registry + регион-предметы в 51d или в шаге 52.
