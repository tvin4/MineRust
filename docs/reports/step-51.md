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