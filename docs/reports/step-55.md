# Отчёт Шага 55 (полный): подбор предметов + долги 54

Правила: `docs/WORKFLOW.md`. Промпт: `docs/prompts/step-55.md`. Данные —
`docs/STEP40-VANILLA-TRACES.md` 7.8 (48b/49c).

## 55.0 — долги 54 (сделано, `2a73694`)

**item `entity_position_sync` разобран.** Payload = `id VarInt`, `teleport
VarInt (0)`, `x/y/z f64`, `yaw f32`, `pitch f32`, `onGround bool` (36 байт при
2-байтовом id). «Хвост» из 54d0b — это `yaw f32` (у шаблонных предметов
ненулевой) + `pitch f32` + `onGround`; полей `flags`/`rotation` нет. Проверено
по 1700+ записям. Абсолют теперь шлётся при |дельта| > 8 блоков на ось
(`push_item_motion`), байты совпадают с записью (юнит-тест). Отклонение снято
(`DECISIONS`). STEP40 7.14 дополнен.

**Радиус трекинга предметов** остаётся `unverified` (гипотеза: view distance
зрителя, `DECISIONS` 53a) — ванильный свип дистанции не снимался.

**`s51` (54f)** — сверка состава/значений с 54d0b; golden для s51 нет (нужен
`/summon`, которого у нашего сервера нет) — diff объяснён.

## 55a/55b/55c — take, радиус/PD, частичный подбор (сделано, `b26a278`)

- **Пакет** `TakeItemEntity` (protocol, id 0x7F, `VarInt itemEntityId`,
  `collectorId`, `count`).
- **Пасс `Scheduler::pickup_items`** (после физики, до видимости): `PickupDelay`
  тикает вниз; собиратель — ближайший не-spectator в радиусе `1.4` от центра
  предмета; стек кладётся в инвентарь (`Inventory::add_stack`). Порядок как
  7.8: `take_item_entity` всем → `container_set_slot` собирателю →
  `remove_entities` всем; предмет удаляется.
- **Частичный подбор (55c):** если весь стек не влезает, `Inventory::add_partial`
  добивает существующие стаки; шлются `container_set_slot` по изменённым слотам
  и `set_entity_data` с уменьшенным count, `take_item_entity` нет, предмет
  остаётся с остатком (7.8: слот 35 → 64, предмет 32).
- **Радиус/PD (55b):** 1.4 подбирается, 1.5 нет; PD0 — сразу, PD40 — на 40-м
  тике (тест тикает 40 раз). Значения — 7.8.

**Тесты:** `a_nearby_player_picks_up_the_item`, `the_pickup_delay_blocks_the_early_pickup`,
`an_item_beyond_the_pickup_radius_stays`, `pickup_adds_whole_or_partial_stacks`,
`take_packet`/order.

## 55d — окно, creative/spectator, смерть (частично)

- spectator не подбирает, creative подбирает — тесты
  `a_spectator_does_not_pick_up_the_item`, `a_creative_player_picks_up_the_item`.
- полный инвентарь: `add_stack` = None и `add_partial` = 0 → ничего (тест
  `pickup_adds_whole_or_partial_stacks`).
- **подбор после смерти — долг:** наш сервер не моделирует смерть/респавн
  (нет сценария death → respawn → возврат к предмету).

## 55e — сценарий `s52` и run-all (сделано)

`s52` (ours, survival): A ломает камень, дроп (PD10) падает у ног и
подбирается. Проверки A: предмет на проводе, пришёл `take_item_entity`,
`container_set_slot`, предмет в `remove_entities`. В `run-all -Standard`.

## Gate и размеры

`cargo fmt --all --check` 0, `cargo clippy --workspace --all-targets -- -D warnings`
0, `cargo test --workspace` 0.
`run-all -Standard`: PASS=24 FAIL=0.
`repo 4 344 МБ, data 18 634 МБ, free 158.8 ГБ`.

## Коммиты

- `2a73694` — 55.0 (item sync).
- `b26a278` — 55a–55c (pickup core).
- 55d-тесты + 55e harness + отчёт — см. git log.
