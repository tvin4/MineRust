# Отчёт Шага 58 (полный): инструменты и износ (S4, 50h)

Правила: `docs/WORKFLOW.md`. Промпт: `docs/prompts/step-58.md`. Данные — s32
(шаг 40b, `E:\MineRust-data\golden\step40\s32-samples.json`).

## 58a — данные (сделано, записано в STEP40 7.15)

По `s32-samples.json`: время копания камня (hardness 1.5, `toolRequired`) —
рука 7465 мс, дерево 1098, камень 548, железо 344, алмаз 252. Это
`T = 30·hardness/speed` при верном инструменте (speed тира 2/4/6/8) и `/100` для
пустой руки: **делитель 30 снимается не «требованием инструмента», а наличием
правильного инструмента**. **Износ:** одно ломание = `minecraft:damage` +1, ответ
`container_set_slot … 01 00 03 <varint>` (57 → 58). **Поломка:** damage 58 + 1 =
59 = max → слот пуст (`container_set_slot`, count 0). **`/give`** с
`[minecraft:damage=N]` работает, компонент на проводе. Всё внесено в STEP40 и
`docs/BLOCK-BREAKING.md §1.10`.

## 58b — скорость, износ, поломка (сделано)

`net::game::tools`: `ToolKind` + тир-скорость из идентификатора
(`diamond_pickaxe` → 8), `mining(held, block) -> Mining { speed, correct }`.
`Scheduler`: `registries` (id → имя), `held_mining`, `wear_held_tool` (пишет
повреждённый/пустой слот, возвращает `container_set_slot`).
`block_action::step_per_tick` считает `canHarvest = !toolRequired || correct` и
берёт делитель 30 при `canHarvest`, 100 иначе, умножая на скорость инструмента;
после успешного ломания — износ + пакет слота. Креатив инструмент не изнашивает
(`instabuild`), instant-ломание (`hardness = 0`) тоже (оба правила — `unverified`).

**Ограничение (долг).** «Какой инструмент нужен блоку» — эвристика по имени
(`tools::block_tool`); полные теги `minecraft:mineable/<tool>` в игру не проведены.
Некаталогизированные блоки считаются «любой инструмент — не тот», но для блоков
без `toolRequired` это не влияет на делитель (30). Помечено `unverified`.

**Тесты:** `tool_kind_and_tier_come_from_the_identifier`,
`mining_uses_the_tool_only_when_it_matches_the_block`,
`wear_adds_one_and_breaks_at_max`,
`breaking_wears_the_held_tool_and_breaks_it_at_max` (damage 1, 2, затем пустой
слот), `a_correct_tool_digs_at_the_thirty_divisor` (алмазная кирка рвёт камень за
~6 тиков, ответ несёт damage 1).

## 58c — `/give` с компонентом (сделано)

`commands::give`: `/give <target> <item>[minecraft:damage=N]`; имя → id через
`RegistryIds`, стек кладётся в инвентарь (`add_stack`), цель получает
`container_set_slot`. Тест `give_adds_an_item_with_a_damage_component` (item
1027, damage 57 в слоте 36). Команда доступна операторам.

## 58d — сценарий `s55` (сделано)

`s55` (ours, survival, op): A получает деревянную кирку
`/give @s minecraft:wooden_pickaxe[minecraft:damage=58]` в выбранный слот 36 и
ломает **стекло** (hardness 0.3, без требований к инструменту, без дропа) → кирка
ломается (58+1 = 59 = max), `container_set_slot` слота 36 пуст. Стекло ничего не
роняет, поэтому следующая `/give` (свежая алмазная кирка) снова попадает в
**тот же выбранный** слот 36 без переключения хотбара; ломание камня изнашивает её
на 1 → `container_set_slot` слота 36 несёт `minecraft:damage 1`. В
`run-all -Standard` (`-OursOps ToolA`, `-ItemsReport`).

## Gate и размеры

`cargo fmt --all --check` 0, `cargo clippy --workspace --all-targets -- -D warnings`
0, `cargo test --workspace` 0, тайминг-набор (`--test-threads=1 --ignored`) 0.
`run-all -Standard`: PASS=27 FAIL=0 SKIP=0 INFO=0 FLAKY=0 (s55 PASS; run
`2026-12-11_195457`).
`repo 4 359 МБ, data 19 005 МБ, free 158.3 ГБ`.

## Коммиты

- `6b1b65d` — backlog + prompts шага 58 (первый коммит).
- `8c15a0b` — 58a/58b (tools, скорость, износ, поломка).
- `ea8b5e9` — 58c (/give).
- `5bf4285` — 58d harness (`s55`), делитель при верном инструменте, креатив-гард,
  STEP40 7.15, BLOCK-BREAKING §1.10, PROGRESS/BACKLOG, отчёт.
