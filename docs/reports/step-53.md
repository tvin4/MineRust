# Отчёт Шага 53 (полный)

Правила: `docs/WORKFLOW.md`. Промпт: `docs/prompts/step-53.md`. Зависит от шага
52 (предмет спавнится при ломании и живёт в регионе).

## 53.0 — регрессия `run-all -Standard` (сделано)

Первый прогон на дереве шага 52 (`step53-standard`): **20 PASS, 1 FAIL**.
Все сценарии прошли (s1, s12, s17, s21-time, s27a, s29, s36, s37 — PASS),
L0 fmt/clippy/test, тайминг-набор, сборка release, golden s17/s22/s24-tab/s26b
и bot replay — PASS. Единственный FAIL — `repo hygiene`: он ругался на
`docs/reports/step-50.md`, `step-51.md`, `step-52.md`.

**Причина (баг инструмента, не шага 52).** Регулярка запрещённых каталогов
`(^|/)(reports|...)` матчила `docs/reports/` — то есть место отчётов по
WORKFLOW. Исправлено: матч привязан к корню репозитория
(`^(reports|...)(/|$)`), добавлен кейс теста «вложенный docs/reports проходит».
Коммит `4693bd0`. После фикса — финальный `run-all -Standard` (resume того же
прогона): `repo hygiene: OK`, итог **PASS=22, FAIL=0** (включая `s50`).

## 53a — видимость предметов (сделано, `7a91b37`)

`net::game::entities::item_visibility_pass`: отдельный проход (не матрица
игроков). Для каждого зрителя сравнивается множество видимых id предметов с
прошлым тиком; вход — `add_entity` (тип 72) + `set_entity_data`, выход — один
`remove_entities` на пачку. Ни tab, ни `player_info`, ни `update_attributes`.
Радиус — собственный view distance зрителя (гипотеза/долг, `docs/DECISIONS.md`).

`StreamEntities` получил `item_spawn: Vec<ItemSpawn>` и `item_remove: Vec<i32>`;
`Scheduler::refresh_entities` сливает проход игроков и предметов по
`(region, player)` (`merge_entity_events`). `entity_packets::push_entity_stream`
строит пару пакетов на предмет (`push_item_spawn_record`) и один
`remove_entities` на пачку выходов. `ServerMessage::SpawnItem` из 52c удалён:
предмет теперь стримится видимостью, а не рассылается при ломании.

**Тесты.** `an_item_spawn_is_exactly_add_entity_then_set_entity_data` (52c,
payload `c6 0a 08 07 01 37 00 00 ff`);
`item_stream_is_only_add_entity_set_entity_data_and_remove_entities` (ровно 2
пакета на вход, один remove на выход);
`an_item_enters_and_leaves_a_viewers_zone`; `an_item_outside_the_view_radius_is_not_streamed`;
`a_survival_break_spawns_the_drop_item_and_the_pass_streams_it` (сломал →
предмет в регионе → стрим обоим игрокам).

## 53b — двухклиентный тест A/B (сделано, `7a91b37`)

In-process `two_viewers_see_the_item_until_one_leaves_the_zone`: два зрителя
видят предмет; когда B уходит из зоны, он получает `item_remove`, A — нет.
Состав и порядок пакетов у B проверяются на уровне кодека (две записи
`add_entity`/`set_entity_data` подряд, `remove_entities` на выходе).

## 53c — сценарий `s50` и run-all (сделано, `8cf8381`)

Сценарий `s50` (`scenarios/s50-items.json`), ours-only, survival. Геометрия
(камень-пол, воздух, целевой камень (100,200,-50)) пишется в
`-OursDevGeometry`; диг-таймер — `-HardnessReport`; дроп — `-LootReport`;
конфиг патчится новыми параметрами в `run-scenario.ps1`. A (ItemA) смотрит вниз
(pitch 90) и держит атаку 14 с, B (ItemB) рядом. Сценарий добавлен в
`run-all -Standard` (`$standardIds` + `$extra`: game_mode 0, hardness, loot).

Standalone прогон: **все 5 проверок PASS** (`step53-s50`). Обе трассы дали
`items=1 okPairs=1`. Байты предмета (A conn-1 seq 2195/2196, B conn-2 seq
1237/1238):

- `add_entity` (id `1000000` из `EntityIdAllocator`) с типом `0x48` = 72;
- `set_entity_data` `c0 84 3d 08 07 01 3e 00 00 ff` — id, метаданные
  `08 07`, count 1, item `0x3e` = 62 (`minecraft:cobblestone` 26.3),
  компоненты `00 00`, терминатор `ff`.

Форма совпадает с S3-записью (`docs/BLOCK-BREAKING.md` §1.3: `c6 0a 08 07 01 37 00 00 ff`),
отличаются только id и item-id (версия/реестр). Golden-базы для `s50` нет (он
не в golden-capable наборе): сверка — по форме S3, что и требуется. `s50`
входит в финальный `run-all -Standard` (PASS); `FAIL=0`.

## Что НЕ в 53

Физика по тикам — шаг 54; подбор/деспавн/слияние/урон — 55+.

## Gate и размеры

`cargo fmt --all --check` 0, `cargo clippy --workspace --all-targets -- -D warnings`
0, `cargo test --workspace` 0, тайминг-набор 0.
`run-all -Standard` — итог **PASS=22, FAIL=0** (включая `s50`).

`repo 4 316 МБ, data 18 193 МБ, free 159.3 ГБ`.

## Хвосты

- Точный ванильный радиус трекинга предметов не снят (гипотеза: view distance
  зрителя).
- Живое удаление предмета при выходе зрителя из зоны отложено (нужна ходьба;
  покрыто in-process в 53a/53b).
- Порядок пакетов предметов относительно пакетов игроков в одном событии —
  выбор (сначала игроки), межпакетная перестановка не снята трейсом.

## Коммиты

- `7a91b37` — 53a+53b (видимость предметов и тесты).
- `8cf8381` — 53c (сценарий s50, harness).
- `4693bd0` — фикс repo hygiene (root-anchored).
- `131b1af` — DECISIONS (радиус/порядок).
