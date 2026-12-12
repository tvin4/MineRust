# Отчёт Шага 63 (полный): долги 58 — теги инструментов, хотбар, креатив-неизнос

Правила: `docs/WORKFLOW.md`. Промпт: `docs/prompts/step-63.md`. Цель — качество
уже сделанного S4 перед продолжением S5/S6.

## 63.0 — правило уровней прогона (сделано)

`docs/WORKFLOW.md` § «Порядок gate»: после каждого шага — `run-all -Smoke`
(≤ 5 мин); `-Standard`/`-Tags` — при закрытии блока; ночной `run-all -Full` —
регрессия. Требование «`-Standard` после каждого шага» снято; `HANDOFF.md`
обновлён.

## 63a — теги `minecraft:mineable/*` (сделано)

- `tools/generate-block-tags.ps1` выгружает `data/minecraft/tags/block/*.json`
  (300 файлов) в `reports/block_tags.json` (вне репозитория, политика в
  комментарии).
- `data::BlockTools` (новый): раскрывает `#`-ссылки (278) и строит
  `блок → ToolTag` из `minecraft:mineable/pickaxe|axe|shovel|hoe`
  (449/55/21/… блоков). Тесты: камень→pickaxe, брёвна (по ссылке)→axe,
  земля→shovel, стекло→нет тега; опциональная/требуемая отсутствующая ссылка.
- `net::game::tools::mining` берёт **тип** из `BlockTools` (эвристика имени
  удалена); `mining_speed`/`block_tool` больше нет. `GameConfig.block_tools`,
  `Scheduler::held_mining`, config `block_tags_report` (как loot/recipes).
- `s55` прогнан с `-BlockTagsReport`: PASS (износ/поломка алмазной и
  деревянной кирки). Долг: тир (дерево vs алмаз на obsidian) в тегах не задан.

## 63b — `set_carried_item` в survival (сделано: причина — сценарий)

Проба в `s55`: дать вторую кирку в слот 37, нажать `hotbar2`, прочитать
`selectedSlot` и посчитать `set_carried_item` в трейсе. **Причина найдена:** не
сервер, а сам сценарий. Ключ мода `hotbarN` **1-based** (`hotbar1` = первый
слот, `hotbarN` = слот N-1), а старый `s55` использовал `hotbar1` как «второй
слот» → клиент оставался на слоте 0 и пакета не было. Исправление — в сценарии:
`hotbar2` для второго слота. `s55` теперь проверяет `selectedSlot == 1` и
`set_carried_item` на проводе (см. gate).

## 63c — креатив/instant-неизнос (сделано)

Новый ванильный `s63wear` (`keep_inventory=true`, кирка `[damage=5]`):
survival камень → 5 → **6**; creative камень → 5 → **5**; survival instant
(`short_grass`, hardness 0) → 5 → **5**. Правило «креатив/instant не изнашивают»
совпадает с записью; `unverified` в `block_action::wear` заменён на SOURCE
`s63wear`. STEP40 7.17.

## Gate

- `run-all -Smoke`: PASS=15 FAIL=0 (285 с) — L0
  (fmt/clippy/test/timing) зелёный; `s55` включает проверки 63b (hotbar2 →
  selectedSlot 1, `set_carried_item` count=1).
- `repo 4 398 МБ, data 19 768 МБ, free 158.3 ГБ`.

## Коммиты

- `38c7cfa` — backlog + prompts + CURATOR (первый коммит).
- `41efdf2` — 63.0/63a/63b/63c: `data::BlockTools` + генератор тегов, тип
  инструмента из тегов, `hotbar2` в `s55`, `s63wear`, STEP40 7.17/7.18,
  WORKFLOW/HANDOFF, PROGRESS/BACKLOG, отчёт.