# HANDOFF (state for the next session)

**Текущий этап: Шаг 47 (8.12.2026) — 47a сделано; 47b–47f впереди.**
47a: слияние — лежащие камни сливаются на 40-м тике, падающие на 10-м (по
одному `tick step 1`; `tick step N` одним вызовом не сливает), порог 0.8–1.0;
дроп при ломании блока — `PickupDelay=10`, `Motion=(±0.1, +0.2, ±0.1)`;
`PickupDelay=10` из 46a — дефолт блочного дропа. E: свободно 173.6 ГБ, падение
не проектное. Новые сценарии `s47a`/`s47drop`. Предыдущий шаг 46 (id/скорость/
Age, 46a-д заблокирован stateId) — `STEP40-VANILLA-TRACES.md` таблица 6.
47f: класс B у корня данных (без ссылок в docs) — удалено 47 каталогов,
освобождено 1 483 МБ; repo 3 813 МБ, data 13 588 МБ, свободно 174.9 ГБ.
47b: (д) снято — мод-команда `state` показывает клиентский `stateId=0` в
креативном экране (не меняется после content), ванильный сервер отвечает
resync (`container_set_content`); CLONE/QUICK_CRAFT последовательности в
таблице 6. (ж) не выполнялось. **47c–47e не выполнялись** — см. отчёт шага 47.
Gate: fmt/clippy/test — 0. Записи — `docs/PROGRESS.md`
«Шаги 44–45».

**Одна команда для владельца (полный живой прогон):**

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools/testclient/run-all.ps1 -Full -Resume
```

**Уровни прогона (Шаг 42e).** `-Quick` (~10 мин, без GUI), `-Standard`
(быстрый живой набор `s1,s12,s17,s21-time,s27a,s29,s36`, цель ≤ 25 мин; замер
на расширенном наборе из 12 сценариев — 47 мин, поэтому список урезан до
категорий владельца), `-Full` (всё). `-Tags pose|dig|place|commands|inventory|clock`
фильтрует по `tags` сценариев (schema:2). Правило: после каждого шага —
`-Standard`; `-Full` — перед закрытием этапа и по запросу владельца.
`-Tags` тоже включает живой путь; время шагов — в `summary-all.md`.
Тайминг-тесты (`#[ignore = "timing"]`) идут отдельным шагом `L0 timing tests`
(`--test-threads=1 --ignored …`) последовательно после основной сюиты, без
повторов. Диск/данные: `tools/cleanup-data.ps1` (`-Report`, `-Apply -Class A`),
автоуборка run-all (retention 3 + сводки), правило хранения — `AGENTS.md`.

`-Resume` продолжит после сбоя с места остановки (состояние —
`<RunDir>\run-all-state.json`). Перед запуском: закрыть свои Minecraft-клиенты
(раннер убивает только процессы проекта); `-DryRun` показывает план и
предусловия. Итог — `<RunDir>\summary-all.md` + `.json` + `.junit.xml`. Оценка
времени `[гипотеза]`: ~40–90 минут (каждый сценарий поднимает стенд, а
s17/s22/s26b/s24-tab ещё и ванильный golden-producer).

**Проектное правило (решение Шага 36): механика не считается сделанной без
автоматического сценария, включённого в `run-all`**
(`tools/testclient/run-all.ps1`, `AGENTS.md` п.7). Владелец больше не проверяет
шаги вручную.

**Что раньше проверялось руками — теперь автоматически.** Чек-листы ручной
проверки из этого файла переносятся в автотесты так:

| раньше руками | автоматически |
|---|---|
| sky light под/над крышей, вода/стекло/листья/лёд, границы x/z (34c) | сценарий `s27b` (golden + `run-scenario.ps1`), `-Quick` проверяет валидность/паритет |
| block light, светокамень, поздний вход, рестарт (33d) | сценарий `s27a` + `step30-light` |
| постановка/ломание, `use_item_on`, creative (24–28) | `s17`, `s18`, `s26b`, `s14` |
| чат/команды/Tab (25) | `s19`, `s20`, `s21`, `s24-tab` |
| сохранение мира, kill, автосейв (22b) | `s16a`, `s16b` |
| часы мира и погода (36b) | часы — `s29` + `s21-time` (ключи/аргументы `/time`); погода — **нет сценария**, отдельный долг |
| Debug World / скриншоты | формула снята инструментом `debug_world_dump` (`docs/TESTING.md` §13) |

Полный список «нет сценария» — в отчёте Шага 36; новые механики обязаны иметь
сценарий в `run-all` (правило п.7).

**Справка для отладки (вручную больше не требуется).**

**Ручная проверка sky light (Шаг 34c).** Локальный `server.toml` (не в git):
`light_report = 'E:/MineRust-data/reports/lightprops.json'`,
`light_recalc = true` (теперь и по умолчанию), `light_budget_cells = 4096`,
`ops = ["<твой_ник>"]`. Возьми `dev_geometry` из любого прогона S27b
(`.../s27b-dev-geometry.txt`, 57 команд) и **чистый** `save_dir`; сервер
применит фикстуру в память до тика. Все пробы — F3 → Light: sky.

1. `/tp 133 203 -38` и `/setblock 133 202 -41 minecraft:stone` (крыша A).
   `(133,201,-41)` = `0`, `(134,201,-41)` = `0`, `(133,201,-40)` = `0`,
   `(133,203,-41)` = `15` (над крышей).
2. `/setblock 133 202 -41 minecraft:air` → `(133,201,-41)` = `15`.
3. Боковой проход: `/setblock 149 202 -42 minecraft:air` →
   `(154,201,-42)=15`, `(153,201,-42)=14`, `(152,201,-42)=13`,
   `(150,201,-42)=11`, `(148,201,-42)=9`, `(146,201,-42)=7`.
4. Вода: `(132,201,-36)=11`, `(132,203,-36)=13`, `(132,205,-36)=15`;
   стекло: `(136,201,-36)=15`, `(136,202,-36)=15`; листья:
   `(140,201,-36)=13`, `(140,202,-36)=14`; лёд: `(144,201,-36)=13`,
   `(144,202,-36)=14`.
5. Склон: `/setblock 156 202 -33 minecraft:air` → `(156,201,-33)=15` и
   `(156,202,-33)=15`.
6. Граница x: `/setblock 160 202 -42 minecraft:air` → при `y=201`,
   `z=-42` от `x=157` до `163`: `12,13,14,15,14,13,12`;
   `(160,203,-42)=15`. Граница z: `/setblock 172 202 -32 minecraft:air` →
   при `x=172`, от `z=-35` до `-29`: `12,13,14,15,14,13,12`;
   `(172,203,-32)=15`.
7. Поздний вход: пока крыша закрыта, подключи второго игрока — те же числа.
8. Рестарт на том же `save_dir`: камень в `(167,202,-46)` (place
   `persist stone`) на месте, `h_probe` там `0`; dev-геометрия применяется
   снова, поэтому `a_center` снова `0` — это ожидаемо.

**Шаг 32 (предыдущий).** Живой Tab, эксперимент S27a, block light M5 стадии 1.
32a: S24-Tab golden-hit, 0 диффов (`8cc95d6`). 32b: клиент сам пересчитывает
block light на `block_update`, при загрузке чанка — нет (`ecc311a`). 32c:
block light стадии 1 — `LightProps`, nibble в `ChunkStore`, BFS в чанке, лимит
клеток, opt-in `light_recalc` (`dd23bdd`), замеры (`6a4fce0`); живой S27a
`2026-12-01_s27a-ours-step32c-release-r1` — вход позже/рестарт видят 14/13/11,
`d8` = 0 (стадия 3), 7 из 8 строк; `light_update` отложен. Gate 32:
`protocol` 170, `net` 301. Полная запись — `docs/archive/PROGRESS-steps-26-36.md` «Шаг 32».

**Шаг 31 (предыдущий):** Tab-подсказки (31a.2, `5130695`), `spawn-protection=0`
(31b, `51b2ffd`), световые точки (31c, `d8c901c`), replay (`c085b80`); 31d не
начат, живой S24-Tab тогда не снят. Полная запись — `docs/archive/PROGRESS-steps-26-36.md` «Шаг 31».

**Шаг 30 (предыдущий):** единый живой скрипт `run-live-step30.ps1`, `/tp`
redirect (`8a094ec`), регрессия масок света 24 чанка (`711b1d1`), кодек
`light_update` + 12 фикстур (`c1b8e9a`). `step30-live-r2` (19,9 мин, exit 1 —
два честных FAIL): предусловия/light/lightprops PASS, s26b golden **0 diffs**,
s22 — 3 известных `loadedChunks` (26a), replay `identical=false` (29a.3);
s17 golden был блокером (первые шесть кейсов; причина — `spawn-protection`,
закрыта в 31b). Полная запись — `docs/archive/PROGRESS-steps-26-36.md` «Шаг 30».

**Шаг 29 (предыдущий):** 29a.4 / исправление расхождений света 28a
(`ae2321f`) и команды мода `light`/`lightprops` (`6d1b349`). 29a.1/29a.2/29c
тогда не выполнялись; 29b — стоп без трейса. Полная запись —
`docs/archive/PROGRESS-steps-26-36.md` «Шаг 29».

**Шаг 28 (предыдущий):** свет чанка, дерево команд, replay-сжатие, план
света M5. Закрыты 28a.1, 28a.2, 28a.4, 28b(i), 28b(ii), 28c (код+тесты),
28e, 28f. Полная запись — `docs/archive/PROGRESS-steps-26-36.md` «Шаг 28»; план света —
`docs/LIGHT-M5-PLAN.md`; провенанс — `docs/SOURCES.md`; записи 28 —
`problems.md`.

- **28a** (`4d67764`): правило масок света выведено из S22/S26b/S17 и внедрено
  в `wire_light.rs`; payload чанка 92 445 → 53 732 Б, вход 2-го клиента
  40.7 → 23.1 MiB. Остаток +5% — долг (гипотеза про +1 sky-массив).
- **28b** (`a9bc3c7`): кодировщик suggestions (флаг 0x10, строка после
  properties); сверка заголовков узлов с S21; `record-s24-tab.ps1` (сухой
  прогон прошёл) для записи владельцем; **реализация сервера — по трейсу**.
- **28c** (`34b3dc2`): `compress_schedule` + `--speed`/`--max-gap-ticks`;
  live-доказ 0 diffs и тайминги **не снимались**.
- **28e** (`ce50f3a`): `docs/LIGHT-M5-PLAN.md` — `light_update` **id 49** (не
  118), byte-length BitSet-маски, 119+234 пакета с 0 trailing; стадии 1/2/3.
- **Gate:** `cargo fmt --all -- --check` 0; `cargo clippy --workspace
  --all-targets -- -D warnings` 0; `cargo test --workspace` 0 (80 наборов
  `test result: ok`).

**Дальше:** запись S24-Tab владельцем (`record-s24-tab.ps1`) → реализация
автодополнения; поднятый стенд для 28a.3/28c-live/28d; ответы владельца по
`docs/LIGHT-M5-PLAN.md` §10 (id, объём, источник света, бюджет).

**Шаг 27 (закрыт, 30.11.2026):** 27.0–27e, 27g; 27f заблокирован (нет трейса
автодополнения). Коммиты: `6f82b24`, `3a526f1`, `408bbc8`, `9239908`,
`65969f3`, `f97b798`.

**Шаг 26 (закрыт, 29–30.11.2026):** 26a телепорт/чанки (`8b5191e`), 26b
ступеньки/люки, 26d регрессия. Запись — `docs/archive/PROGRESS-steps-26-36.md` «Шаг 26».

**Шаг 25 (закрыт): чат и команды (18–19.11.2026).** Коммиты: `83b2063`
(25.0), `b1d7117` (25a), `90eae64` (25b), `477cfcd` (25c), `eb95b0d`
(25d + docs). Полная запись — `docs/archive/PROGRESS-steps-16-25.md` «Шаг 25»; таблицы и hex —
`docs/MECHANICS.md` «25.0a–c», «25b–25d»; решения — `docs/DECISIONS.md`
«Шаг 25b», «Шаг 25c».

- **25a** (`b1d7117`): `player_chat` (66) всем, включая автора;
  `system_chat` (124) входа/выхода в порядке S20; своего join-сообщения нет;
  кик по duplicate login даёт одну строку выхода. Побайтные тесты 39/258/270/
  9/21/31.
- **25b** (`90eae64`): своё обрезанное дерево команд (`commands`, 16) +
  `ServerConfig.ops` (имена/UUID) + `OP_LEVEL = 2`; `/help`, `/gamemode`,
  `/tp`, `/time set`, `/say` с ответами и ошибками из трейса; **важно: в
  конце `commands` идёт VarInt индекса корня** — без него клиент кикается
  `DecoderException` (найдено живьём). `/op` не реализован, `~`/`^` в `/tp`
  нет, `noon/night/midnight` — wiki, unverified.
- **25c** (`477cfcd`): порядок смены режима `player_abilities` →
  `player_info_update` → `game_event` → `player_abilities` → chat;
  **`update_attributes` при смене режима не шлётся** (трейс, закрыт долг 24c);
  spectator-правило в `visibility_pass` (`remove_entities`/`add_entity`);
  режим сохраняется через `snapshot_of`, `force_gamemode` решает при входе.
- **25d** (наш сервер, `-Release`): S19 12/12, S20 6/6, S21 non-op 18/18,
  S21 l2 38/38, S21 l4 38/38 (`-OursOps CmdA,CmdB`; `/op` у нас нет, поэтому
  B выдан конфигом — единственное расхождение l4). Прогоны
  `2026-11-18_step25b-ours-*`.
- **Gate:** `cargo fmt --all`, `cargo clippy --workspace --all-targets --
  -D warnings`, `cargo test --workspace` — exit 0 (net 270/4, protocol 167,
  server 53 + интеграционные, parity 35, playerdata 19, world 42,
  worldsave 21).

**Шаг 24 (закрыт): творческий инвентарь и постановка блоков (18.11.2026).**

- **24.0a–e** (данные ванили, `2026-11-18_s24-vanilla-step24-r1`): меню
  креатива → `set_creative_mode_slot` (id 57) без ответа, слоты меню `36..41` =
  инвентарь `0..5`; join — `container_set_content` (18, окно 0, 46 слотов) +
  `set_held_slot` (107); клавиши 1..9 и колесо → только `set_carried_item` (54);
  предел 4.5 — попадание, 5.0/5.5/6.0 — `MISS`; своя клетка отбита;
  `light_update` 118 (только данные); waterlogged-лестница `5473`; форма
  лестниц `straight`/`outer_left`.
- **24a/24b/24d** (коммиты `e279eba`, `e231308`, `01d5fed`): пакеты и
  data-lookup (id→имя, свойства состояния), 46-слотовый инвентарь окна `0`,
  pick/`set_creative_mode_slot`/`set_carried_item`, `use_item_on` с правилами
  цели/предела/замены и ответом автору+наблюдателям, `Inventory` в playerdata.
  Подробности — `docs/PROGRESS.md`.
- **24c S17** (`2026-11-18_s17-ours-step24-r4`, наш клиент): 12 положительных
  кейсов побайтно равны ванили (`use_item_on`, три `block_update` в том же
  порядке, ack `01..0c`, `block_update` наблюдателю) и дают те же state id;
  `occupied-by-player`/`out-of-range` не посылают `use_item_on` — как и у
  ванили (`interact` 2 / `use_item` 2). Таблица — `BLOCK-PLACING.md` §9.2.
- **24c S18** (`2026-11-18_s18-ours-step24-r2`, 24/24 PASS): три блока
  переживают graceful stop (`exitCode=0`, оба flush) и рестарт тем же
  `save_dir`; оба клиента видят те же state id; хотбар A — в `.dat`.
- **Разрыв join, найденный 24c:** у нас не было `update_attributes` **своего**
  игрока, поэтому креативный предел оставался 4.5 и клиент не отправлял
  `use_item_on`; теперь пакет идёт 8-м, сразу после `Set Health` (коммит
  `a60fa3b`). Не установлено: переотправка при смене режима уже в игре
  (`set_gamemode`).
- **Коммиты после 24c:** `a60fa3b` (свои атрибуты в join), `c5e055e`
  (постановка в кликнутую заменяемую клетку), `79e0b92` (S17 на нашем сервере +
  S18 stop/restart + тест геометрии рестарта), этот коммит — docs.
- **Gate:** `cargo fmt --all`, `cargo clippy --workspace --all-targets --
  -D warnings`, `cargo test --workspace` — exit 0 (net 255 passed/4 ignored,
  server 51, protocol 153, parity 35, playerdata 19, world 42, worldsave 21).

**Дальше (на тот момент):** следующий шаг был не назначен; владельцу
предложен чат и команды (Шаг 25). Вопрос «переотправка атрибутов при смене
режима в игре» Шаг 25 закрыл: в трейсе её нет (см. `docs/DECISIONS.md`
«Шаг 25c»). Остальные кандидаты — свет/высотные карты/коллизии поставленного
блока, block entities и предметы. Долги Шага 24 —
`docs/archive/PROGRESS-steps-16-25.md` «Не установлено / долги Шага 24».

**Шаг 23 (закрыт): V4 duplicate-login, автоматизация S16, гипотеза periodic
sync, ванильный S17.**

- **23a (коммит `5b62ea3`):** поздний дубль UUID отклоняется **в
  configuration** тем же NBT-`disconnect` (play id `32` → configuration id `2`,
  payload побайтно равен V4). `ConfigurationClaims` — `Mutex<HashSet<Uuid>>` на
  accept-loop, RAII-claim, не в тике. Живой V4
  `2026-11-18_s15-v4-ours-step23-r2` — 6/6 PASS; V1/V2 — 0 failed.
- **23b (закрывает приёмку Шага 22):** раннер получил `Start-OursServer`/
  `Stop-OursServer`/`Restart-OursServer` + сценарии `s16a`/`s16b`. Graceful stop
  — ванильная console-команда `stop` в stdin (`crates/net/src/connection.rs`,
  `watch_console`/`is_stop_command`, 3 теста `console_tests`); hard kill —
  `Stop-Process -Force`. **S16a** `2026-11-18_s16a-ours-step23-r4` — 18/18 PASS
  (graceful `exitCode=0` + три flush-строки, restart тем же config, A/B видят
  отсутствие, SHA template v3 и `vanilla\world` без изменений, CRC/tmp чисто);
  **S16b** `2026-11-18_s16b-ours-step23-r2` — 14/14 PASS (durable pre-kill, kill
  без flush, durable сохранён, late consistent, SHA без изменений). Строки
  `server.toml` и команда — `tools/testclient/README.md` §«S16».
- **23c:** гипотеза владельца «`tail` = `on_ground`, sync при смене
  `on_ground`» **опровергнута** (таблица 12 sync в `docs/MECHANICS.md` «23c»):
  все 300 movement имеют `on_ground=true`, 6 sync при `tail=0`. Кода нет, тест
  (в) не менялся и по этому пункту не запускался.
- **23d (только данные, кода сервера нет):** ванильный S17 r3
  `2026-11-18_s17-vanilla-step23-r3` — **0 failed**. Полный разбор и план
  (поток serverbound, «блок → state id → из чего», замена блока, инвентарь и
  `.dat`, связь с `ChunkStore`/dirty/свет, стадии 1–5, вопросы) —
  `docs/BLOCK-PLACING.md`; краткая таблица — `docs/MECHANICS.md` «23d». Факт:
  `set_creative_mode_slot` в pick-флоу 26.3 не участвует; блок ставится
  `use_item_on`; замена — одним `use_item_on`. У нас `use_item_on` и модели
  инвентаря нет.

**Шаг 22 (закрыто): S16 живым стендом выполнен в Шаге 23b (S16a/S16b).** Ниже —
запись Шага 22.

- **22a.1:** spawn `entity_position_sync` после metadata #2 и перед
  attributes, только `game_mode != 3`; C5/C6 закрыты (`c9a95e2`).
- **22a.2:** `Player::previous_yaw`, head yaw предыдущего серверного тика;
  44/50, таблица 20 примеров в `MECHANICS.md` (`4e7d128`).
- **22a.3:** `AttributeModifier` = String + f64 + u8; creative range modifiers
  +2.0/+0.5 в порядке C6, побайтный 123-B тест (`5a3dff1`).
- **22a.4:** periodic sync не реализован: trigger не установлен. Таблица 15
  строк (12 periodic + C5/C6 spawn + C1 negative control) в `MECHANICS.md`.
  Тест (в) №2: 240 diff, C1/C5/C6 green, C2 138/C4 102 red из-за periodic
  sync и индексного сдвига; внешний отчёт
  `E:\MineRust-data\traces\entity-stream-parity.md`.
- **Kelp:** очередь потери опоры, один блок за tick (`13669cb`), тест на три
  состояния + аудиторию A/B.
- **22b:** новый `worldsave`, versioned per-chunk diff + CRC; `world.json`
  SHA-256/DataVersion; mismatch отказывает до bind, override применяет с
  warn; atomic file + directory fsync; only blocks.
- **Конкурентность:** `DirtyChunk` generations + `in_flight`, durable
  `LoadedChunk`, max 256/pass, bounded writer 32; periodic submit не ждёт.
  После game join полный `shutdown_batch` идёт `Flush` с disk-result/5s,
  затем bounded writer shutdown. Accept-loop error тоже проходит cleanup;
  flush/shutdown error даёт non-zero exit. Join-timeout game thread запрещает
  рacy snapshot. Final player snapshots staged и queue'ятся только после
  успешного world flush.
  Неизменённый loaded diff не переписывается; правка после ack не теряет
  ранее сохранённые клетки.
- **Startup:** diff apply в `TemplateWorld::build_batch` до warm/bind;
  malformed format/CRC → warn/template, I/O → startup error. `dev_geometry`
  не сохраняется. Общий `save_dir`, playerdata marker v2, v1 мигрирует.
- **Замеры release:** synthetic snapshot 1/16/64/256 cells =
  0.1/0.2/0.3/0.6 µs, write ≈3.0–3.35 ms; real v3 snapshot 0.1 µs,
  atomic write 3.37 ms, second client enters play 120.52 ms. Commands/tests —
  `WORLD-SAVE.md` §12; `worldsave_measure` passed in 9.51 s.
- **Не выполнено:** живой S16 (обычные + водные блоки, restart, A/B,
  template + `vanilla\world` SHA). Причина: GUI scenario runner не умеет
  restart посреди run; ручной launcher требует владельца/двух GUI.
  Process-kill writer-тест выполнен отдельно: child после успешного autosave
  убит без shutdown, новый process прочитал CRC diff (release, 2 passed), но
  не выдавать его за полный GUI-server kill.
- **Вне 22b:** block entities, light, items/drops, Anvil export. **Не
  установлено:** periodic sync C2/C4. Старый V4 duplicate-login race остаётся
  отдельным долгом.
- **Коммиты:** код 22b — `d7a9014`; основной отчёт/документация — `91c0342`.
  Финализация handoff — `1b6dc67`. Push `main` в `origin` выполнен после
  чистого gate. Graph обновлён (`graphify update .`).

**Шаг 21.0 (перепроверка S15, 17.11.2026): обычный повторный вход
выбрасывает старого, отказа новому с отдельным текстом нет.** V1 (`Dup`,
старый в игре) — старый выброшен play-`disconnect` с
`multiplayer.disconnect.duplicate_login` (три прогона, 0 failed на нашем
сервере). V2 (`Alice`/`alice`) — регистр даёт разные offline UUID, оба
остаются (0 failed у нас). V3 (`online-mode=true`) — не проверялось. V4
(`Race` x2 подряд) — ваниль отклоняет позднее соединение тем же ключом до
play-логина; у нас оба успевают войти в play, затем старый закрывается без
пакета (`Disconnected`), это расхождение. Код сервера не менялся.
**Решение владельца нужно по V4:** отклонять соединение до play-входа, пока
другое с тем же UUID в configuration, или не удалять старого, пока
`disconnect` не отправлен. Детали — `docs/PLAYERDATA.md` §13.1, §14.1–14.2,
`docs/archive/PROGRESS-steps-16-25.md` «Шаг 21.0».

**Шаг 20 (playerdata-решения, parity-разбор, план мира): 20a — дубликат
имени выкидывает старое соединение (живой S15 — 0 failed), маркер `save_dir`
и `fsync` каталога, автосейв 6000 и online-режим — решения зафиксированы;
20b — разбор C2/C4/C5/C6, сервер не правился; 20c — план сохранения мира
`docs/WORLD-SAVE.md`, кода нет. Ждут решения владельца: минимальная правка
`entity_position_sync` (C5/C6), формат `AttributeModifier` (C6) и 7 вопросов
§10 `docs/WORLD-SAVE.md`. Следующий шаг — на выбор владельца: сохранение
мира (21a) или закрытие C5/C6.** 17.11.2026.

**Шаг 20 (закрыто, 17.11.2026).** Решения владельца по
`docs/PLAYERDATA.md` §13.5; код — только 20a.

- **20a.1 — дубликат имени (код).** Ваниль снята в
  `2026-11-17_s15-vanilla-r2`: второй вход с тем же ником выбрасывает старый
  клиент, в его трейсе `minecraft:disconnect` (play id 32) с NBT-причиной
  `{"translate":"multiplayer.disconnect.duplicate_login"}`. Реализовано по
  трейсу: `protocol::DisconnectPlay` (play id `0x20`) + побайтный тест,
  `KickReason::DuplicateLogin`, `ServerMessage::Disconnect`, в `ToGame::Join`
  старый игрок с тем же offline UUID получает `Disconnect`, сохраняется и
  удаляется из региона; play-цикл пишет пакет и закрывается. Тест
  `a_second_login_with_the_same_name_kicks_the_first`. Живой
  `2026-11-17_s15-ours-r1` — **0 failed**: байты причины совпали с ванилью,
  в `save_dir` один файл игрока (267 Б) — снимок выброшенной сессии.
  Харнесс: `-Instance`, `Invoke-S15`, `Get-S15TraceFacts`,
  `ConvertFrom-TraceDisconnectText`, опрос трейсов до 20 с, сценарий
  `s15-duplicate-login.json`; seed-опции чинят зависание свежего game dir.
- **20a.2/3 — автосейв 6000 оставлен, online-режим отложен.** Кода нет.
- **20a.4 — маркер `save_dir`:** `minerust-save.json` (`format`,
  `version: 1`, `data_version`) в пустом каталоге; непустой без маркера,
  битый или будущая версия — `warn` и работа. 3 теста.
- **20a.5 — `sync_dir` после `rename`:** Unix `fsync`, Windows no-op; тест
  не падает на обеих платформах. `cargo test -p playerdata` — 17 passed.
  Записано в `docs/PLAYERDATA.md` §13–14, `docs/MECHANICS.md` строка 11.
- **20b — анализ C2/C4/C5/C6 (без кода).** Полностью в `docs/MECHANICS.md`
  (раздел «Разбор parity C2/C4/C5/C6»). Реальные расхождения: нет
  `entity_position_sync` о наблюдателе (C2 8, C4 4, C5 1, C6 1 пакет),
  head yaw в C4 отстаёт на полшага (8 payload), состав/темп движения
  (причина не установлена, гипотеза — окно коалесинга), формат модификатора
  креатива (identifier-строка, а не UUID — скрытая ошибка кодека). Остальные
  169/99 диффов — сдвиг выравнивания из-за сравнения по номеру пакета.
  C5/C6: sync через +291/+170 мс после `add_entity`, `teleport=1, flags=1,
  rotation=2`, tail `1`, сразу перед `update_attributes`; триггер
  периодического sync не установлен.
- **20c — план мира (без кода).** `docs/WORLD-SAVE.md`: рекомендован гибрид
  (свой дифф `.mrchunk` поверх шаблона, Anvil-экспорт отдельным этапом),
  маркер version 2 + `world.json` с SHA-256 `level.dat`, снимок грязных
  чанков в тике и отдельный поток записи, разбивка 21a–21e, тесты и живой
  `s16-world-save`, 7 вопросов владельцу (§10).
- **Долги шага 20:** минимальная правка sync (C5/C6) не сделана; формат
  `AttributeModifier` не исправлен; вопросы §10 `docs/WORLD-SAVE.md` без
  ответа; кик не пишет системное сообщение «игрок вышел» (чата нет).

**Шаг 19 (закрыто, 17.11.2026).** Стенд владельца: release-сервер, `mcproxy`,
Fabric-тест-клиент 26.3.
- **19a (живой S13):** `2026-11-17_s13-live-r7` — **0 failed**. Движение и
  поворот (yaw 27, pitch 9) пишутся автосейвом и на выходе, повторный вход
  телепортирует в сохранённую позу (dxz 0), B видит A (`add_entity`),
  `force_gamemode=true` берёт режим конфига, битый файл → спавн + `warn`,
  шаблон и `vanilla\world` без изменений (SHA-256). Отдельно:
  `s13-stop-r1` (закрытие консоли → flush, dxz 0) и `s13-gamemode-r2`
  (`force_gamemode=false`: файл 2 → клиент adventure), оба 0 failed.
  Проверка (5): `autosave queued` — `save_us` 19/23 мкс, диск пишет отдельный
  поток. Детали — `docs/PLAYERDATA.md` §12.
- **Исправлено по ходу:** `playerdata::file_name` (байты UUID по порядку, а не
  реверс строки; новый тест на файл ParityBot); потеря rotation-only пакета
  (`MoveSlot::take_rotation` + `PlayerPos::apply_rotation`, 3 теста `net`);
  вакуумная проверка (5) + новая строка лога `autosave queued`; харнесс:
  `Get-OfflinePlayerFileName`, `Read-Trace` терпит недописанную строку,
  `s13-gamemode` патчит файл до входа.
- **19b:** тест (в) сравнивает `update_attributes` как набор (сортировка в
  `normalized()`), решение — `docs/DECISIONS.md`. C1 стал чистым; остаточные
  красные — поведение ванили: C2/C4 (sync, порядок
  `rotate_head`/`move_entity_pos*`, байты углов) и C5/C6 (нет одного
  `entity_position_sync` перед `update_attributes`); модификаторы креатива в
  C6 из-за сдвига пока не сравнивались. Правку сервера не делали — нужно
  решение владельца.
- **19c:** `docs/PLAYERDATA.md` §13 (дубликат имени, окно потерь, смена
  `save_dir`, offline/online UUID) + пять вопросов владельцу.
- **Известная проблема (не 19):** клиент пишет
  `WARN [LevelChunk] ... minecraft:trial_spawner ... Registry does not exist`
  при загрузке чанков из шаблона — наша configuration-фаза не шлёт
  datapack-реестры; клиент переживает, блок-сущность пустая.

**Шаг 18 playerdata (17.11.2026).** Метод — наблюдение/трейсы, план —
`docs/PLAYERDATA.md`.
- **18.0 (хвосты 17):** `dig_tolerance_ticks` по умолчанию `None` (доверяем
  finish; `Some(n)` — настройка, временное решение); гипотеза «порог ~70 %»
  опровергнута, diagnostic `digpacket` расширен (режим, предмет, клиентская
  скорость), живых пар нет — **не установлено**; аномальная последняя стадия —
  факт ванильного трейса, нас не задевает. Коммит `b8c7ade`.
- **18a (закрыто):** новый крейт `crates/playerdata` — ванильный gzip-NBT
  `players/data/<uuid>.dat`, обновление известных полей с сохранением
  незнакомых тегов, атомарная запись `.tmp` + `sync_all` + `rename`, защита
  пути (шаблон v3 / стенд) до bind, очередь + отдельный поток записи
  (тик только снимает снапшот). `SetHealth` (106) в `protocol`.
  `PlayerdataRuntime` в `GameConfig`/`GameHandle`; вход читает файл через
  `spawn_blocking`, шлёт `player_position` с сохранённой позой и затем
  `set_health`; `Quit`, автосейв (default 6000) и финальный `save_all`
  пишут снапшоты. Конфиг: `save_dir`, `force_gamemode` (default true),
  `autosave_interval_ticks`; без `save_dir` запись выключена (`warn`).
  Коммиты `55dfd0f`, `147e4b5`, `41c658c`, `9499d9d`.
- **Тесты:** `playerdata` 13, `net` 213 (+10 entry/режим/join, +3
  снапшот/quit/автосейв), `server` 50, `--test join`/`--test status` читают
  `Set Health`; workspace и clippy `-D warnings` зелёные.
- **18b (анализ):** тест (в) `entity_stream_parity` сравнивает payload
  побайтно и нормализует только id/позиции, `update_attributes` — только
  `entity_id`, поэтому порядок записей остаётся красным (в DECISIONS порядок
  не критерий parity; на шаге 18 тест по условию не менялся — исправлено в
  19b). C5/C6: у нас 11 пакетов против 12, лишний — `entity_position_sync`
  о наблюдателе, поведение не установлено, сервер не правили (разобрано в
  19b, решение за владельцем).
- **Не установлено / долги:** живой S13 — **закрыт шагом 19**; остальное:
  смерть/респавн, урон и голод не моделируются; online-UUID; инвентарь,
  эффекты, достижения не пишутся; два соединения с одним именем не защищены
  (**закрыто шагом 20a**).

**Шаг 18 (закрыто, 17.11.2026).** Подшаг перед playerdata, метод — чёрный ящик.
Сценарий `tools/testclient/scenarios/s14-instantbreak.json` (две стойки z −34/−30,
девять одноблочных ячеек по x, база y200).
- **Диагностика ours** `2026-11-17_s14-ours` и ванильные трейсы
  `2026-11-17_s14-vanilla`; правила — `docs/BLOCK-BREAKING.md` §1.12/§4.3.4.
- **Правила из трейса:** (1) блок `hardness = 0` ломается на **start** (клиент
  шлёт только `player_action 0x00`; ack на start есть и он после `block_update`);
  (2) замена — **вода** (`state 89`) для `waterlogged` и водных растений, иначе
  воздух; `2001` несёт `data` = id сломанного состояния; (3) каскады:
  `tall_seagrass` — обе половины, `kelp`/`kelp_plant` — весь столбец выше;
  (4) аудитория `2001`: прицельный блок — всем, кроме копающего; каскадная
  часть — всем, включая копающего.
- **Код:** новый `crates/net/src/game/break_block.rs` (`break_blocks`,
  `replacement` через `BlockStates::water_surface`, `cascade`, `announce`);
  `crates/net/src/game/block_action.rs` — `start` ломает мгновенный блок
  (`is_instant`), `deliver`/`AIR_STATE` → `pub(super)`. Тесты
  `block_action_tests` (199 в `net`) и байтовые S14 в `crates/protocol`
  (`s14_instant_break_packets_roundtrip_the_trace`, 139 в `protocol`).
- **Live ours** `2026-11-17_s14-ours-r2`/`-r3` — **0 failed checks**; наборы
  `2001`, замена, каскады и аудитория совпали с ванилью.
- **Долг (Шаг 18):** `section_blocks_update` не реализован (ванильный батч
  замены при 2+ изменённых блоках); каскады только у `tall_seagrass`/`kelp`;
  shape-update `kelp_plant`→`kelp` на дне столбца не моделируем; `level_event`
  2019/2020 не шлём. Playerdata — см. блок выше (18a).

**Открытый вопрос из Шага 17:** правило ванильного приёма `finish` не
установлено (`docs/BLOCK-BREAKING.md` §1.11, план §6 п.9) — ваниль проверяет
finish, но не долей прогресса (граница между T = 2250 и 3000); наш допуск
`T − 3` тика оставлен. **16a.5** (звук/частицы `level_event` 2019/2020)
отложен, данных достаточно в §1.9/§4.4.

**Шаг 17 (закрыто):**
- **17.0** — `server.example.toml` описывает оба отчёта, `crates/server/src/lib.rs`
  даёт ровно одно предупреждение на старт с подсказкой (`set collision_report=<path>`,
  `generate ... with the test client's shapes`/`hardness` command), тесты на текст
  и на единственность; release грузит оба отчёта, повтор S12 22/22.
- **17a** — `hardness.json` несёт `toolRequired` (18035 состояний); у состояний с
  `requiresCorrectToolForDrops()` прогресс делится на 100, не на 30
  (`TOOL_REQUIRED_DIVISOR`): камень пустой рукой — 151 тик, стадии 0..10 каждые
  ~15 тиков; live `2026-11-17_1745_s12-ours` 22/22. Инструменты и зачарования —
  отдельный шаг 17a.4 (**не сделано**).
- **17b** — ваниль 26.3 finish **проверяет**, но не долей прогресса: на одном
  стенде принят через 1 клиентский тик у stone (T = 150) … ender_chest (2250) и у
  dirt, отклонён у ancient_debris (3000), obsidian (5000), bedrock; finish без
  `start` — отказ. Граница между T = 2250 и 3000, правило не установлено, поэтому
  допуск `T − 3` оставлен; вопрос владельцу — `docs/BLOCK-BREAKING.md` §1.11 и
  §6 п.9. `destroyBlock`/`stopDestroyBlock()` шлют action 2 (abort), измерение идёт
  пакетом (`digpacket`, только диагностика, сценариями не используется).
- **17c** — чек-лист владельца (пруд, ползание 1.0/1.5, waterlogged, копание
  листвы/dirt/grass/камня ≈151, прыжок, вода) в `tools/testclient/geometry/README.md`.
- **17d** — план playerdata `docs/PLAYERDATA.md` (вариант A: ванильный NBT,
  отдельная папка сохранений, temp+rename, 7 вопросов владельцу); код — в 18a.
- Долги 17: только пустая рука; копающий не видит серверных стадий; в creative
  трещин нет; finish в воздухе/воде доверяется; последняя стадия в
  `digpacket`-трейсах аномальна (**не установлено**).

**16a.4 (закрыто):**
- **Оракул интервалов** — `crates/net/src/game/dig_oracle_tests.rs`, 5 тестов:
  стадия 0 на тике 1, `k ≥ 1` на `ceil(k·T/10)`, один постоянный сдвиг
  доставки на копание (медиана), затем каждая стадия/переход/span в ±1 тике.
  9 из 10 копаний проходят (худшее 0.85), 1644 — 2.33 (пачка доставки, тест
  требует > 2 и метит её). Сдвиг 1.47...1.85 тика у всех.
- **Grass закрыт из данных:** `T = 18` верна, «16 тиков» — сдвиг доставки
  первого пакета (§1.8). `on_ground = true` до и после, смены предмета нет,
  штрафы ×5 и ÷100 исключены.
- **Допуск:** `finish − T` = −1.93...+0.41 по 10 копаниям; N = 0 отклонил бы 5,
  N = 1 — 2, N = 2 и 3 — 0. Оставлено `Some(3)` (запас 1.07 тика), §6 п.8.
- **Live A/B** — `2026-11-17_0142_s12-ours` и `_0149` (воздух `digSettleMs: 0`):
  оба 22/22, 10 сломанных блоков, 10 `0xFF`, 10 × 2001, 10 `block_update`,
  ни одного отказа (§4.3.2). Вода: ноги в воде с сухими глазами не штрафуют
  (dirt 14 при T = 15), а камень в яме (всплывание + глаза в воде) не сломан
  за 481 тик при 151 на земле — ≥3.2×, согласуется с ×5; присед = земля
  (17/15/151/6).
- **Долг:** камень пустой рукой — 151 тик у клиента при T = 45; стадии B идут
  0..33 все 151 тик, т.е. полная стадия к ~44 тикам вместо ~135 (нет штрафа
  «не тот инструмент»). В `_0131` первое копание листвы заняло 2.65 серверных
  тика (клиент догнал 11 тиков за 1.4 мс) и было **отклонено** — честный
  финиш откатился; обход стенда и `dig_tolerance_ticks = None` в §6 п.8.
- **Воздух live не проверен:** прицеливание (~250 мс) дольше падения (~50 мс
  прокси), стойка приземляется до старта в обоих прогонах; только юнит-тесты.
- **2019/2020:** в 1644 их получили оба соединения (12×2019 + 4×2020), 2001 —
  только наблюдатель; комментарий `LevelEvent` исправлен, реализации нет
  (16a.5).

**16a.2 закрыт сам, без владельца:** `E:\MineRust-data\reports\hardness.json`
сгенерирован командой `hardness` на подключённом Fabric-клиенте Bob (наш
`server.exe` + `launch-fabric-client.ps1`, контрольный порт 25573). 35723
состояния, 116 несокрушимых, 2863 с `hardness = 0`, `handSpeed = 1.0`.
`T = 30·hardness/speed` совпало точно для листвы (0.2 → 6 тиков), dirt
(0.5 → 15) и dark_oak_log (2.0 → 60); grass_block (0.6 → 18) в трейсах короче
на 2 тика — вопрос, закрытый оракулом 16a.4 (это сдвиг доставки, §1.8).

- **16a.2 побочно:** первый экспорт дал `handSpeed = 0.2` у всех состояний —
  клиент ещё падал после входа, а игра делит скорость копания на 5 в воздухе.
  Команда `hardness` теперь отказывается работать не на земле, файл
  перегенерирован (локальный коммит `fix(testclient): refuse an airborne
  hardness export`).

**Дальше:** 16a.5 — звук и частицы ломания (`level_event` 2019/2020) по
данным 1644: их получают и копающий, и наблюдатель, а 2001 — только
наблюдатель; реализации в 16a.4 нет. Не делать дропы/инструменты/звук сверх
уже сделанного. План — `docs/BLOCK-BREAKING.md` §1.9 и §4.4, секция 16a.4 —
§1.7.1/§1.8/§4.3.2; реестр — `docs/MECHANICS.md`.

- **16.0a — `collision.json`/`reports/`/`E:\MineRust-data` не в репозитории;
  сервер без `collision_report` работает.** `git ls-files` даёт только
  `crates/data/src/collision.rs` (загрузчик). Отсутствие настройки выключает
  правило ползания (`free_headroom` = `None`) и пишет `warn`; тест
  `a_server_without_the_collision_report_disables_the_crawl_rule_and_warns`.
- **16.0b — красный диагностический прогон (в).** `entity_stream_parity
  --ignored`: **1 failed**, 286 расхождений (C1 1, C2 173, C4 100, C5/C6 по 6).
  Сравнение идёт **по номеру пакета**, поэтому корень один: у нас нет
  `entity_position_sync` о самом игроке и другой темп `rotate_head`/
  `move_entity_*` (причины Шага 4). Тест **не менялся**. Отчёт
  `C:\MineRust-data\traces\entity-stream-parity.md`.
- **16.0c — готовые dev_geometry-сцены.** `tools/testclient/geometry/`:
  `pond.txt`, `crawl.txt`, `waterlogged.txt`, `README.md` (строки `server.toml`,
  команда `observe`, таблицы ожидаемого поведения B). По умолчанию **не
  включаются**; тест `shipped_dev_geometry_files_parse`.
- **16.0d — сводка долгов механик** (таблица ниже).
- **16a.1 — экспорт твёрдости + серверная настройка `hardness_report`.**
  Команда `hardness` тест-клиента пишет `reports/hardness.json`
  (`BlockState.getDestroySpeed` + `Player.getDestroySpeed` пустой рукой);
  загрузчик `crates/data::BlockHardness`; без настройки `GameConfig.hardness =
  None` + `warn`, с битым путём — отказ старта.
- **16a.2 — модель стадий/времени выведена из трейсов и подтверждена
  `hardness.json`.** `stage` = `floor(progress·10)` без клиппинга (0..13 в
  трейсах), `0xFF` — сброс (и при прерывании), шлётся только при смене стадии;
  прогресс +`speed/hardness/30` за тик; **сервер не ломает блок сам** — блок
  убирает клиентский `player_action 0x03`. Шкала: листва 0.2, dirt 0.5,
  grass 0.6, dark_oak_log 2.0, stone 1.5; `30·hardness` = 6/15/18/60/45 тиков,
  grass в трейсах короче на 2 тика — закрыто в 16a.4 (§1.8). Таблица —
  `docs/BLOCK-BREAKING.md` §1.7, гипотезы — §5 п.7.
- **16a.3 — серверный таймер копания (закрыто).** `BlockDestruction` (id 5) в
  `crates/protocol` с побайтными тестами; `DigState` у игрока; `game/dig.rs`
  (тик после `scheduler.tick`, `progress += step` в **f32**, стадия
  `floor(progress·10)` без клиппинга, пакет только при смене, наблюдателям и
  никогда копающему). `block_action`: start/abort/finish/refuse, `0xFF` →
  2001 → `block_update` → ack, проверка времени
  `progress + t·step >= 1.0` с `GameConfig.dig_tolerance_ticks = Some(3)`
  (гипотеза, `None` — выключить), отказ возвращает реальное состояние
  копающему; `hardness = 0` мгновенно, `< 0` не ломаемо, без отчёта — доверие
  клиенту; quit сбрасывает трещины. 18 тестов, `cargo test --workspace`
  зелёный.
- **Дальше:** 16a.5 — звук/частицы (`level_event` 2019/2020) по фактам 1644,
  без дропов и инструментов. План — `docs/BLOCK-BREAKING.md` §1.9/§4.4;
  реестр — `docs/MECHANICS.md`.

## Долги механик плавания/ползания (16.0d)

Не реализованы (Шаг 15 п.6). В `docs/MECHANICS.md` строка 12 перечисляет их
по частям; здесь одна точка входа.

| Долг | Суть | Данные есть? |
|---|---|---|
| Симуляция жидкости | нет перетекания/растекания воды (в S10 `G4-wl-slab-bottom` ваниль разнесла воду, у нас клетка `air`) | частично (S10) |
| Модель коллизий | нет столкновений: поза понижается по месту над **текущей** позицией, не по попытке входа; `G4-wl-fence` при sneak | нет |
| Воздух (`air supply`) | index 1 не шлётся (ваниль 299→201), `oxygen_bonus` (key 28) не шлётся | есть (S8, 13c) |
| Утопление | урон/регенерация от воздуха | нет |
| Звук всплеска | звуков входа/выхода из воды нет (в S8 ваниль тоже не слала) | не подтверждён |
| Подводность глаз | старт плавания по глазам под водой | нет (r3 не различает) |

Подробности и ссылки на разделы — `docs/SWIMMING.md` §2.1/§2.2/§5.

## История (M4.5)

**M4.5 (сервер), Шаги 7.1–7.5 выполнены** — 13.11.2026. База: 7.1 `e251b39`, 7.2 `c66a650`/`0830200`, 7.3a `397dbb2`, 7.3 `34e607b`.
- **Причина живого «наблюдателя» (7.1)**: `entity_packets.rs` слал константы из spectator-трейса C1 — `PLAYER_INFO_GAME_MODE = 3` и entity flags `0x20` (невидимость) во втором `set_entity_data`. Login слал `game_mode: 0`; нормализация в (в) скрывала первое.
- **7.2 (ванильные C5/C6, `two_bot_gamemode.rs`)**: от режима зависят `player_info_update` offset 30 (`03`/`00`/`01`) и состав второго `set_entity_data` (`0x20` — только spectator, 14 Б; в C5/C6 11 Б, как первый); 11 Б базового снапшота одинаковы везде. Третья зависимость найдена в 7.3: первый байт нулевого `move_entity_pos` — `02` в C1, `03` в C5/C6.
- **7.3 (режим как параметр)**: `GameConfig::default_game_mode` (default 0, `0..=3`, иначе ошибка старта), `PlayerJoin/Player/EntitySpawn/EntityMove.game_mode`, `metadata_second`, заголовок `ZeroDelta` по режиму. В `server.toml`/`config.rs` **не добавляли** (решение владельца). Тест (в) без нормализации режима: C1 — 1 дифф (iii), C5/C6 — по 6 строк (i + iii + сдвиг на пакет), байтовых диффов по режиму нет; C2/C4 — прежние (i)/(ii)/(iv). net 117 ok, gate зелёный.
- **7.4 (опоздания тика)**: тик стартует **после** прогрева (`build_world` → `warm_world` → `bind` → `serve_with`); замер 20 с без игроков — 400 тиков, `late_ticks=0`, `late_max_ms=0.000`. Живые 7–9 с / 103 мс **не установлено** — нужен лог с `uptime_ms` и меткой входа.
- **Открыто**: остатки (в) (i)–(iv) — за владельцем; долг «три `player_info_update` на входе» (self-записи) не закрыт; spectator (3) поддержан только байтами о других игроках (нет `player_abilities`/полёта).
- **Вне M4.5 (M5+)**: экипировка, скины, анимации, чат, атаки/предметы, мобы. `server.toml` не трогать.
- Graph: `graphify update .` после правок кода.

## M4.5 (сервер), Шаг 8 — код написан, ждём трейсы S1–S4 (14.11.2026)

Код по принятому плану Шага 8: коммиты (a) `e0ccda6` player_input/punch +
состояние игрока, (b) `28fe8bd` фазовая диагностика тика, (c) non_blocking
stdout writer, (d) этот документ + запись трейсов. Gate зелёный на каждом
шаге (fmt, clippy -D warnings, test --workspace).

**Что сделано:** serverbound `player_input` (0x2B)/`player_command` (0x2A)/
`punch` (0x2E) декодируются с тестами по живому трейсу; состояние игрока
несёт sneak/sprint (из `player_input`, биты 0x20/0x40 — гипотеза, помечена
«SOURCE: wiki, unverified»), счётчик swings и `head_yaw` (следует за телом).
`MoveSlot` хранит движение/ввод/взмахи независимо (новых `Mutex` нет).
Warn «tick phases» при late > 50 мс: `late_ms = finished − deadline` (общее
опоздалость), `wake_late_ms = woke − deadline` (только пробуждение) —
большой wake при малых фазах = стопор снаружи (ОС/консоль/антивирус).
`tracing-appender`, `lossy(false)`, guard в `main` (backpressure при полном
буфере, flush до 1 с при выходе). Запись трейсов автоматизирована:
`tools/record-step8.ps1 -Scenario S1|S2|S3|S4` (+`-DryRun`), разбор —
`tools/trace-analyze/m45-step80-scenarios.py`.

**Что НЕ сделано (ждёт трейсов S1–S4):** кодировщики `add_entity`,
`set_entity_data`, `animate` для наблюдателей; байт-правила позы (B),
взмаха (C), плавания (D) и поворот при входе (A). **Клиентбайты не
придумываем.** Живая проверка после Шага 8 показала те же дефекты A–D, что и
до кодировщиков — это ожидаемое состояние (поза/взмах/плавание/поворот ещё
не кодируются для наблюдателей).

**Дальше (Шаг 9):** владелец записывает трейсы S1–S4
(`docs/RUNBOOK-STEP8-TRACES.md`, `tools/record-step8.ps1`), приносит
`<сценарий>-A/B.jsonl` + `summary.txt`; по ним пишем кодировщики наблюдателю
и байт-правила. Тест (в) (`parity/tests/entity_stream_parity.rs`) остаётся
красным диагностическим до кодировщиков.


## Шаг 49 (10.12.2026)

Готово: 49a громкость клиентов (0.2/0.0, `Set-ClientOptions`, тест), 49b
данные формата скорости (декодер не найден; 3×i16 и упаковки отвергнуты,
id после kill не переиспользуются), 49c вода/лава/окно/песок душ, 49d
`chunkstore stats` + `perf-baseline.json` (запись), 49e документы.
Не сделано: подбор после смерти, id после рестарта, декодер LpVec3
(что снимать — `problems.md`). Шаг 50 (реализация предметов) не начат: ждёт
просмотра 49b–49e владельцем.

## Шаг 50 (11.12.2026)

Сделан 50.0 (WORKFLOW/BACKLOG) и 50a (LpVec3: формат, код, тесты; 49b закрыт).
50b–50i не начаты; следующий — 50b (предметы-сущности, этап 1). Полный отчёт:
`docs/reports/step-50.md`, хвосты 49 — в `docs/BACKLOG.md`.

## Шаг 61 (12.12.2026)

Ускорение тестов, часть 1: замер `run-all -Standard`, шаблон мира только на
чтение (наш сервер) / robocopy-зеркало (ваниль), `CARGO_BUILD_JOBS` = ядра−2,
наша `/tick freeze|step|query`, golden-ключ печатает причину смены. Порядок gate
(быстрый цикл по затронутым крейтам, полный workspace в конце шага) —
`docs/WORKFLOW.md`. Полный отчёт — `docs/reports/step-61.md`.

## Шаг 63 (12.12.2026)

Правило уровней прогона (решение владельца): после каждого шага — `run-all
-Smoke` (≤ 5 мин); `-Standard`/`-Tags` — при закрытии блока; ночной `run-all
-Full` — регрессия. Записано в `docs/WORKFLOW.md` (§ «Порядок gate»), требование
`-Standard` после каждого шага снято. Долги 58: теги `mineable/*`,
`set_carried_item` в survival, креатив/instant-неизнос.
