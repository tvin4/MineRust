# Отчёт Шага 59 (полный): урон, смерть, респавн игрока (S5)

Правила: `docs/WORKFLOW.md`. Промпт: `docs/prompts/step-59.md`. Данные —
`s59fall` (новый ванильный прогон, `E:\MineRust-data\step59-s59fall`) и `s33`
(шаг 40b). Записано в `docs/STEP40-VANILLA-TRACES.md` 7.16.

## 59a — данные (сделано, STEP40 7.16)

- **Урон от падения** (`s59fall`): с 20 здоровья высоты 4/5/6/7/8/10/13/20 →
  урон 1/2/3/4/5/7/10/17 = **`h - 3`** (`ceil(fallDistance - 3)`).
- **Смерть** (`s33` + `s59fall`): `system_chat` с `translate`
  `death.attack.generic` (generic-урон), затем `entity_event` (id 34,
  `i32 eid + u8 event`) **event 3**, затем `set_health` health 0. Дропы при
  `keep_inventory=false` — предметы (`PickupDelay 40`, `Motion ≈ (±0.1,0.2,±0.1)`).
- **Респавн** (`s33`): `client_command` (id 12) `00` → `respawn` (id 84, 65
  байт: dimType, dimension, seed, gamemode, prev, debug, flat, death location,
  portal cooldown, sea level 63, `data_to_keep`=`00` — unverified) →
  `player_position` → `game_event` 13 → `entity_event` 24 → `set_health` 20/20/5.
- **`immediate_respawn=true`**: `game_event` 11 value 1.0; клиент сам шлёт
  `client_command 0` — правило клиентское.
- **`keep_inventory=true`**: подтверждён (`step59-s59fall2`, камень 5 → 5);
  при `false` предметы падают (`PickupDelay 40`).

## 59b — урон от падения (сделано)

`Player` ведёт `fall_distance`/`pending_fall_damage` из `move_player_pos`
(накопление вниз, посадка по `on_ground`); `Scheduler::apply_fall_damage`
применяет `ceil(distance - 3)` после тика. `Scheduler::damage_player`:
`set_health` (f32 health, VarInt food, f32 saturation) только пострадавшему,
креатив/спектатор не получают урон. Тесты
`fall_damage_is_ceil_distance_minus_three`, `a_lethal_fall_kills_the_player`.

## 59c — смерть, дропы, респавн (сделано)

- Смерть: health 0, `dead`, `entity_event` 3 игроку и наблюдателям региона,
  запись позиции смерти.
- Дропы при `keep_inventory=false`: все непустые слоты → `ItemEntity`
  (`PickupDelay 40`, `[±0.1, 0.2, ±0.1]`), инвентарь очищается.
  `keep_inventory=true` — инвентарь сохраняется, дропов нет. Правило —
  `GameConfig.keep_inventory` (по умолчанию false).
- Респавн по `client_command 0`: сброс health/food/saturation, `respawn`,
  `player_position`, `game_event` 13, `entity_event` 24,
  `container_set_content`, `set_health`. Позиция — мировой спавн.

**Новые пакеты (protocol):** `ClientCommand` (sb 12), `Respawn` (cb 84),
`EntityEvent` (cb 34) с побайтными тестами на записях s33.

**Долги:** экран/сообщение смерти записаны, но `system_chat` не отправляется
(payload есть в STEP40 7.16). Респавн на мировой спавн без пере-отправки окна
чанков (клиент после `respawn` мог забыть чанки; для `s56` позиция возвращается
`/tp`). `data_to_keep`/seed в `respawn` — заглушки (seed 0, `unverified`).

## 59d — подбор после смерти (сделано)

`Scheduler::respawn` сбрасывает игрока у спавна; предметы смерти лежат с PD 40.
Сценарий `s56` возвращает игрока на место смерти `/tp` и проверяет, что камень
снова в инвентаре.

## 59e — сценарий `s56` (сделано)

`s56` (ours, survival, op): 31 блок падения → смерть (28 урона), дроп камня,
`respawn` (жив, 20), `/tp` назад и подбор камня. В `run-all -Standard`
(`-OursOps DeathA`).

## Gate и размеры

`cargo fmt --all --check` 0, `cargo clippy --workspace --all-targets -- -D warnings`
0, `cargo test --workspace` 0, тайминг-набор 0.
`run-all -Standard`: PASS=28 FAIL=0 SKIP=0 INFO=0 FLAKY=0 (s56 PASS; run
`2026-12-12_172759`).
`repo 4 367 МБ, data 19 338 МБ, free 158.8 ГБ`.

## Коммиты

- `3caf49a` — backlog + prompts шага 59 (первый коммит).
- `227c839` — 59a–59e: пакеты `client_command`/`respawn`/`entity_event`, урон от
  падения, смерть/дропы/респавн, `s56`, `s59fall`, STEP40 7.16, PROGRESS/BACKLOG,
  отчёт.