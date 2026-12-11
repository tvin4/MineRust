# Отчёт Шага 57 (полный): урон/смерть предметов — лава (50f)

Правила: `docs/WORKFLOW.md`. Промпт: `docs/prompts/step-57.md`. Данные — 49c
(`docs/STEP40-VANILLA-TRACES.md` 7.11); провод переснят (`s49fluid`,
`%MINERUST_DATA%\step57-s49fluid`).

## 57a — предмет в лаве (сделано, `9f63df4`)

**Данные (провод, не память).** В лаве предмет **не** получает `set_entity_data`
с `Health`/`Fire`: на проводе только стартовая метадата стека (`08 07 …`), затем
`remove_entities` и `sound`. NBT `/data get`: tick0 Health 5 Fire 0; tick1 Health 1
Fire 300; tick2 удалён. Значит Health/Fire — серверные, клиенту не
синхронизируются; смерть = `remove_entities` + `sound` (записано в STEP40 7.11/57a).

**Код.** `Store::is_lava_at` (блок `minecraft:lava`); `ItemEntity.lava_ticks`;
`Scheduler::damage_items` (после физики): 2 тика в лаве → предмет удаляется,
id убирается из видимых наборов, всем игрокам `remove_entities` и затем `sound`.
Новый пакет `Sound` (protocol, id 119): `sound_event` VarInt, source VarInt,
`i32 = round(coord*8)` ×3, volume f32, pitch f32, seed i64. Значения из записи:
sound 700, source 8, volume 0.4, pitch `2.2602763`; seed случаен.

**Тесты.** `the_item_death_sound_prefix_matches_the_trace` (префикс payload
побайтно), `an_item_in_lava_dies_on_the_second_tick` (жив на 1-м, на 2-м
`remove_entities` + `sound` 700).

## 57b — огонь вне лавы (не сделано, данных нет)

Запись 49c огонь без лавы не покрывает; поведение `Health`/урона от огня не
снято. Пункт помечен как `unverified` и **не используется** (огонь предмету
сейчас не наносит урона). Нужен отдельный прогон, если понадобится.

## 57c — сценарий `s54` (сделано)

`s54` (ours, survival): над лавой стоит целевой камень; A ломает его, дроп падает
в лаву и гибнет. Проверки A: предмет на проводе, `remove_entities` для него,
`sound` с `sound_event` 700. В `run-all -Standard`. Побайтно звук не сравнивается
целиком (seed случаен) — сравнение префикса в юнит-тесте (diff объяснён).

## Gate и размеры

`cargo fmt --all --check` 0, `cargo clippy --workspace --all-targets -- -D warnings`
0, `cargo test --workspace` 0.
`run-all -Standard`: PASS=26 FAIL=0.
`repo 4 354 МБ, data 18 909 МБ, free 158.4 ГБ`.

## Коммиты

- `9f63df4` — 57a (lava death + sound).
- 57c harness + отчёт — см. git log.
