# Отчёт Шага 60 (полный): долги 59 — респавн, смерть, урон-анимация

Правила: `docs/WORKFLOW.md`. Промпт: `docs/prompts/step-60.md`. Данные —
`docs/STEP40-VANILLA-TRACES.md` 7.16 (`s59fall`/`s33`).

## 60a — окно чанков при респавне (сделано)

Запись s33/s59fall: после `respawn` идёт `player_position`,
`set_default_spawn_position`, `game_event` 13, `entity_event` 24, затем
**`set_chunk_cache_center` и полное окно чанков** (`level_chunk_with_light`).
Код: новый `ServerMessage::ResyncChunks { center }`; `Scheduler::respawn` шлёт
его после `set_health`; connection пишет `set_chunk_cache_center` и
`PendingBatch::reset_window` заново ставит в очередь всё окно (sent/queue
очищаются, центр первым). Сценарий `s57` после респавна **без `/tp`** читает
блок под игроком — чанк загружен.

## 60b — сообщение смерти (сделано)

`SystemChat::death(name, uuid)`: `translate` = `death.attack.generic`,
`with` = компонент имени (click/hover/insertion, как в записи). `die` шлёт его
всем игрокам перед `entity_event` 3 (порядок записи). Тест
`system_chat_death_carries_the_generic_translation_and_the_name` +
`a_death_sends_the_death_message`. **Отличие:** порядок ключей NBT — наш
сортированный (`translate`, `with`), в записи `with` первым; NBT порядок не
задаёт (как у `join_leave`).

## 60c — payload `respawn` без заглушек (сделано)

`seed` теперь = `hashed_seed` мира (`GameConfig.hashed_seed` ←
`WorldInfo.hashed_seed`, тот же, что в `LoginPlay`; в s33 = `hashed_seed(12345)`
= `04 13 91 24 51 35 54 e1`). `data_to_keep` = 0, sea level 63, portal cooldown
0, death location — место смерти; `data_to_keep` — имя `unverified`, значение
из записи. Тест `respawn_reports_the_seed_and_resyncs_the_chunks`.

## 60d — анимация урона (данные: пакета нет)

`s59fall2`: после не-смертельного падения (health 19/18/…/3) у игрока
(eid 76) **нет** `entity_event` — только `set_health`; события 24/3/60 приходятся
на вход/смерть. Клиент играет анимацию урона сам от падения здоровья.
Наблюдатели в записи отсутствуют (один клиент) — их событие **не снято**,
`unverified`, не реализовано. Сценарий `s57` подтверждает: `set_health` есть,
смерти нет.

## 60e — сценарий и run-all (сделано)

`s57` (ours, survival, op): падение 6 (3 урона, жив) → падение 31 (смерть,
сообщение смерти + `entity_event` 3) → респавн → **без `/tp`** блок под
игроком не air; на проводе `system_chat` смерти и `level_chunk_with_light`
после `respawn`. В `run-all -Standard` (`-OursOps RespA`).

**Долги:** сообщение смерти — общий `death.attack.generic` (generic-урон);
для падения ключ ванили (`death.fell.*`) не снимался. Урон-анимация
наблюдателям не реализована (нет записи).

## Gate и размеры

`cargo fmt --all --check` 0, `cargo clippy --workspace --all-targets -- -D warnings`
0, `cargo test --workspace` 0, тайминг-набор 0.
`run-all -Standard`: PASS=29 FAIL=0 SKIP=0 INFO=0 FLAKY=0 (s57 PASS; run
`2026-12-12_183550`).
`repo 4 383 МБ, data 19 509 МБ, free 158.6 ГБ`.

## Коммиты

- `7992f44` — backlog + prompts шага 60 (первый коммит).
- `e834d58` — 60a–60e: `ResyncChunks` (окно чанков), сообщение смерти,
  `hashed_seed` в `respawn`, `s57`, STEP40 7.16-уточнения, PROGRESS/BACKLOG,
  отчёт.