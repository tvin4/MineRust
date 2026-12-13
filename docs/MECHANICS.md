# MECHANICS.md — реестр механик сервера

Назначение: одна таблица, по которой видно, что уже работает на нашем сервере,
что в работе и что не начато, откуда взяты байты и что именно осталось
неустановленным. Реестр обновляется по мере закрытия пунктов.

**Правило источников (AGENTS.md):** байты и поведение берём из трейсов и данных
генератора (`E:\MineRust-data\reports\*`), не из декомпилированного кода.
Строка «не установлено» означает: подтверждённого трейса/теста нет, механику
нельзя реализовывать «по памяти».

**Статусы:** `сделано` — есть проверка (трейс/юнит-тест/live), `в работе` —
начато и не закрыто, `не начато` — кода нет.

Планы: ломание блока — `docs/BLOCK-BREAKING.md`, плавание — `docs/SWIMMING.md`.

## Реестр

| # | Механика | Статус | Источник байтов | Что установлено | Что не установлено |
|---|---|---|---|---|---|
| 1 | Углы и поза при входе игрока (`add_entity`) | сделано | ванильный S1b `2026-11-14_1831` (B: хвост спawn-пакета `00 40 45 45 00`), наш живой S1b `2026-11-14_s1b-ours-final` | `pitch/yaw/head_yaw` кодируются из сохранённой `PlayerPos` (квантование `pitch_byte`/`byte_angle`); побайтный юнит-тест `spawn_carries_the_stored_pose_angles`; live S1b PASS (yaw −15.47°, pitch 22.5°) | смысл байт `data` (0) и `trailing` (0) в хвосте `add_entity` |
| 2 | Присед и спринт (`set_entity_data` flags/pose + `update_attributes`) | сделано | ванильные S5 `2026-11-14_1843`, `2026-11-14_s5-creative`; наш live S5 `2026-11-15_s5-live-clean`, `2026-11-15_step10-live-ours-s5-observe` | flags index 0 type 0: `02` sneak, `08` sprint, `00` сброс; pose index 6 type 0x14: `05` sneaking, `00` standing; sprint `update_attributes` (`01 01 1a … minecraft:sprinting …`); порядок «движение → metadata → attribute» (sprint) | комбинация флагов `0x0a` не подтверждена трейсом; режимы кроме survival (и creative-перехода) не проверялись |
| 3 | Взмах руки (`swing_animation` наблюдателям) | сделано (коммит `c2011c2`) | ванильный S3 `2026-11-14_1644` (B: `8a 08 00 01 06`), наш live S3-air `2026-11-15_1857` — 3/3 PASS | payload = VarInt entity id + `00 01 06`; рассылка только наблюдателям (сам A swings не получает); юнит-тесты `entities_tests`, `state_tests`, `swing_live_tests` | смысл хвоста `00 01 06`; правило «punch → swing» (в ванили 22 `punch` на 11 `swing_animation` — связи нет) |
| 4 | Ломание блока (серверное подтверждение) | сделано (survival 13b, creative 13c, мгновенное/вода 18, gradual kelp 22) | ванильные S3 `2026-11-14_1644`, S9 `2026-11-16_0932` и S14 `2026-11-17_s14-vanilla` (A: `player_action` 41 — `00`/`03`; B: `block_update` 8; creative: только `00` на каждый блок, ответ сразу) | `PlayerAction`/`BlockUpdate`/`BlockChangedAck` в `crates/protocol`; finish меняет `ChunkStore`, шлёт update всем и ack копающему; мгновенный блок (`hardness = 0`) ломается на start, waterlogged/водное растение оставляет воду, прочее воздух; `tall_seagrass` убирает обе половины в одном тике; **Шаг 22:** kelp выше теряет опору и ломается по одному блоку за серверный тик снизу вверх; `2001` прицельного блока — всем, кроме копающего, каскадной части — всем; тест `breaking_kelp_removes_the_column_above_one_block_per_tick`; S14 ours r3 — 0 failed | проверка дальности отсутствует; `section_blocks_update` при 2+ изменениях не реализован; каскады только `tall_seagrass`/`kelp`; shape-update нижнего `kelp_plant` не моделируется; tap attack не даёт пакетов даже на ванили |
| 5 | Трещины (`block_destruction`) | сделано (16a.3: таймер, стадии, сброс, допуск времени; 16a.4: оракул интервалов и live A/B) | 5 ванильных прогонов 14.11.2026 (11 копаний, `docs/BLOCK-BREAKING.md` §1.7); `reports/hardness.json` (35723 состояния, сгенерирован командой `hardness`); live `2026-11-17_0142_s12-ours` / `0149` (22/22 проверки) | `stage` = `floor(progress·10)` **без клиппинга** (в трейсах 0..13), `0xFF` — сброс (и при прерывании); шлётся только при смене стадии; прогресс +`speed/hardness/30` за тик, `T = 30·hardness`; для состояний с `requiresCorrectToolForDrops()` и пустой рукой делитель 100 (Шаг 17a): `T = 100·hardness`, флаг экспортируется в `hardness.json` как `toolRequired` (18035 состояний); твёрдость: листва 0.2, dirt 0.5, grass 0.6, log 2.0, stone 1.5, `hardness = 0` — мгновенно, `< 0` — не ломается (116 состояний); **сервер не ломает блок сам** — блок убирает клиентский `player_action 0x03`, прогресс нужен только для трещин; `T` подтверждена на всех 4 блоках, grass «16» — сдвиг доставки первого пакета (оракул ±1: 9/10 копаний, 1644 — пачка 2.33 тика); live: листва 6 тиков, dirt 15, grass 17–18; камень после 17a — 151 тик при модели 150, стадии 0..10 через ≈15 тиков (живой S12 `2026-11-17_1745_s12-ours`, сброс на 151); вода: ноги с сухими глазами 14 при T = 15 (без штрафа), а в яме с глазами в воде камень не сломан за 481 тик при 151 на земле (≥3.2×, ×5 — гипотеза); присед = земля; B видит стадии, `0xFF`, 2001 и воздух, отказов нет; допуск 3 тика (N=0 → 5 отказов, N=1 → 2, N=2/3 → 0); **ваниль 26.3 приём finish проверяет** (Шаг 17b, `docs/BLOCK-BREAKING.md` §1.11: на одном стенде приняты finish через **1 клиентский тик** у stone (T = 150), iron_block (500), ender_chest (2250) и dirt, а у ancient_debris (3000), obsidian (5000) и bedrock отклонены; без `start` — отказ), но не долей прогресса — правило не установлено, поэтому наш допуск `T − 3` оставлен | инструменты и зачарования в модели (только пустая рука); воздушный темп стадий и live-копание в воздухе (стойка приземляется до старта); завершённое копание в воде (множитель ×5 не подтверждён финишем); звук/частицы 2019/2020 — 16a.5; чем ваниль оправдывает приём раннего finish (граница между T = 2250 и 3000 в Шаге 17b не объяснена) и оставлять ли наш допуск `T − 3` — решение владельца |
| 6 | Звук и частицы ломания (`level_event` и др.) | не начато | ванильные S3 `2026-11-14_1644`, S9 `2026-11-16_0932` (`level_event`) | раскладка установлена: event int32 BE + packed pos + data int32 BE + лишний байт `00`; у события 2001 (разрушение) data = block state id ломаемого блока (`9` = grass_block, `450` = dark_oak_leaves); `sound` (119) при ломании не приходит ни в survival, ни в creative; **2019/2020 идут обоим** соединениям 1644 (копающему 12×2019 + 4×2020 и наблюдателю столько же, data 1), а 2001 прицельного блока — только наблюдателю (§1.9/§1.12) | смысл `data` у 2019/2020 (всегда 1); лишний байт; какие частицы; почему 12/4 пакета, а не раз в тик |
| 7 | Освещение после удаления/установки блока | не начато | — | движка света нет: свет копируется из NBT (`crates/world/src/wire_light.rs`), секция без sky light отправляется как 15; решение — `docs/DECISIONS.md` §141/89/105–108/164–186 | пересчёт света, затухание, обновление соседних секций |
| 8 | Выпадение и подбор предметов | не начато | частично ванильный S3 (`add_entity` предмета — `docs/BLOCK-BREAKING.md`) | предмет как сущность в трейсе наблюдался (n*a — уточнить по трейсу) | инвентарь, стопки, правитла подбора, `collect_item`/`set_entity_data` предмета |
| 9 | Установка блоков | не начато | — | ничего; `use` (`player_action`) не декодируется | байты установки, выбор места, замена блока, подтверждение |
| 10 | Сохранение мира на диск | сделано в коде (Шаг 22b), live S16 не выполнен | решения владельца + данные v3; `docs/WORLD-SAVE.md`, `docs/DECISIONS.md` | versioned `.mrchunk`-диффы блоков на чанк поверх read-only шаблона; CRC, `world.json` SHA-256/DataVersion, mismatch fail/explicit override, dirty generations + in-flight, writer thread, atomic rename/fsync, загрузка до bind, autosave 6000/256, подтверждённый final flush; общий `save_dir`, marker v2; release-v3 snapshot 0.1 мкс/write 3.37 мс/second join 120.52 мс; headless process-kill после ack сохранил CRC-diff | **не проверено живьём:** S16 restart A/B + SHA шаблона/vanilla и kill полного GUI-server; block entities, light, items/drops, Anvil export вне scope; жёсткое ограничение — никогда не писать в шаблон v3/vanilla stand |
| 11 | playerdata (позиция, поворот, здоровье) | сделано (Шаг 18a; дубликат имени — 20a; общий marker v2 — 22b) | ванильные трейсы S1/S7 (значения читаются), NBT `players/data/<uuid>.dat`, `docs/PLAYERDATA.md` | сервер читает файл при входе и пишет на выходе/автосейве/остановке; `player_position` несёт сохранённые позицию и поворот, затем `set_health` (106) — health/food/saturation; формат — ванильный gzip-NBT, незнакомые теги сохраняются; путь защищён от шаблона v3 и стенда; запись из отдельного потока (`.tmp` + `sync_all` + `rename` + `fsync` каталога на Unix); повторный вход с тем же offline UUID выкидывает старое соединение с `multiplayer.disconnect.duplicate_login`; общий `save_dir` получает `minerust-save.json` version 2, v1 мигрирует атомарно без потери `data_version`; автосейв 6000; S13 r7 и S15 ours r1 — 0 failed | смерть/респавн и урон не моделируются; online-UUID; инвентарь/эффекты/достижения не пишутся; системного сообщения «игрок вышел» при кике нет (чата нет) |
| 12 | Плавание: поза/flags у ног | сделано (шаги 14d → 14e) | ванильный S8 `2026-11-16_0918` (шаг 13c); ванильный S10 `2026-11-16` r3 (16 геометрий, `E:\MineRust-data\autotests\s10-vanilla-r3`); наш live S8 `2026-11-16_1420` | pose index 6 = varint `3` (SWIMMING) при спринте в воде, `5` при sneak, `0` иначе; flags `0x10` (SWIMMING), `0x18` (SWIMMING+SPRINTING), `0x02` (sneak), сброс `0x00`; **правило 14e (из S10):** `swim = feet_in_water ∧ sprint`, `pose = swim?3 : sneak?5 : 0`, `flags = sneak?0x02 \| sprint?0x08 \| swim?0x10`; вода у ног — по **высоте поверхности жидкости** (`BlockStates::water_surface`: источник `(8−level)/9`, waterlogged-блок и 5 водных растений `8/9`, lava — не вода); oracle `crates/net/src/game/swim_tests.rs` — 50/68 точно (73.5 %), 66/68 (97.1 %) в пределах ±1 события; наш live S8 14e фиксирует «в покое не SWIMMING, при спринте SWIMMING» | воздух (index 1, 299→ −1/тик), `oxygen_bonus` (key 28), `minecraft:sprinting` в воде, звуки/события, истощение воздуха и урон, выныривание прыжком, частицы/всплески — **не реализованы**; **подводность глаз** (старт только с глазами под водой) данными r3 не различается — не реализована, долг (`docs/SWIMMING.md` §2.1); 2 остаточных расхождения oracle — транзиенты sprint-флага на телепорте (G5-bubble-column, G5-seagrass); `water_movement_efficiency` (37) не отправляется |
| 13 | Ползание | сделано (шаг 15) | ванильный S11 `2026-11-16` r2 (`E:\MineRust-data\autotests\s11-vanilla-r2`, 2 кейса × 56 сэмплов); наш live `s11-ours-r1` (dev_geometry) | **правило S11:** поза форсируется по свободному месту над головой — `< 1.5` → pose `3` SWIMMING/ползание (flags `0x00`, hitbox `0.6`), `1.5..1.8` → pose `5` CROUCHING (`0x02`, hitbox `1.5`), `>= 1.8` → входная поза; место считается от ступней до нижайшей коллизионной коробки над footprint-ом `0.6` (`ChunkStore::free_headroom` + `reports/collision.json`, новый конфиг `collision_report`); `Forced::from_headroom` + `pose_and_flags`; oracle `swim_tests` 112/112, live 94/94 выровненных сэмплов (у нас нет рантайм-постановки блоков `block-above-dynamic`) | условие понижения позы при **входе** под низкий проём (ходьба в него позу не понижает — упор в край делает клиент, модели коллизий у нас нет); динамическая постановка блока в рантайме (только ванильный стенд) |
| 14 | Проверка дальности и допустимости действий | не начато | — | в трейсах есть `block_interaction_range` (key 8 = 4.5) и `entity_interaction_range` (key 13 = 3.0) в `update_attributes` | как сервер отклоняет действие вне дальности; реклыи `player_action` |
| 15 | Несколько игроков на одном блоке | не начато | — | ничего | порядок подтверждений, кто «владеет» блоком, что видят остальные |

## Долги механик плавания/ползания (сведены в шаге 16.0d)

Сознательно не реализованы (Шаг 15 п.6). Строка 12 перечисляет их по частям;
здесь одна точка входа, чтобы не искать.

| Долг | Суть | Данные есть? | Где |
|---|---|---|---|
| Симуляция жидкости | нет перетекания/растекания воды: в S10 `G4-wl-slab-bottom` ваниль разнесла воду на поверхность платформы, у нас клетка остаётся `air` | частично (S10) | `docs/SWIMMING.md` §2.2 |
| Модель коллизий | нет проверки столкновений: поза понижается по свободному месту над **текущей** позицией, а не по попытке входа; в `G4-wl-fence` при sneak ваниль не приседает | нет | `docs/SWIMMING.md` §2.2, §5 |
| Воздух (`air supply`) | index 1 не отправляется (ваниль 299→…), `oxygen_bonus` (key 28) не шлётся | есть (S8, 13c) | `docs/SWIMMING.md` §2.1 |
| Утопление | урон/регенерация от воздуха не реализованы | нет | `docs/SWIMMING.md` §2.1 |
| Звук всплеска | звуков входа/выхода из воды нет (в S8 ваниль тоже не слала) | не подтверждён | `docs/SWIMMING.md` §2.1 |
| Подводность глаз | старт плавания по глазам под водой (r3 не различает) | нет | `docs/SWIMMING.md` §2.1 |

## Разбор parity C2/C4/C5/C6 (Шаг 20b, анализ без кода)

Метод: трейсы теста (в) (`E:\MineRust-data\traces\two-c2[-ours]-A/B.jsonl` и
т.д.), разбор — `c2c4_20b.py` (`counts`, `timeline`), `c5c6_20b.py`,
`sb_20b.py`, `syncs_20b.py`; полный отчёт — `entity-stream-parity.md`
(280 диффов: C2 169, C4 99, C5 6, C6 6). B в ванильном и нашем прогонах
шлёт одно и то же: serverbound-движение 200 пакетов в C2 и 100 в C4,
значения yaw совпадают (C2 — чередование 45°/−135°, байты `0x20`/`0xa0`;
C4 — поворот шагами 9°, `-171°…-54°`). Значит расхождения — в том, что
сервер шлёт наблюдателю, а не в том, что присылает клиент.

### Состав пакетов о B (ваниль / мы)

| пакет | C2 (ходьба) | C4 (поворот на месте) | C5 (survival) | C6 (creative) |
|---|---|---|---|---|
| `entity_position_sync` | 8 / 0 | 4 / 0 | 1 / 0 | 1 / 0 |
| `move_entity_pos` | 36 / 35 | 5 / 2 | 4 / 4 | 4 / 4 |
| `move_entity_pos_rot` | 60 / 65 | 1 / 0 | 0 / 0 | 0 / 0 |
| `move_entity_rot` | 0 / 3 | 46 / 51 | 0 / 0 | 0 / 0 |
| `rotate_head` | 65 / 68 | 50 / 51 | 0 / 0 | 0 / 0 |
| `set_entity_data` | 2 / 2 | 2 / 2 | 2 / 2 | 2 / 2 |
| `update_attributes` | 1 / 1 | 1 / 1 | 1 / 1 | 1 / 1 |
| `remove_entities` | 1 / 1 | 1 / 1 | 1 / 1 | 1 / 1 |

### Таблица классов

| # | Класс | Сколько диффов | Причина | Реальное расхождение? |
|---|---|---|---|---|
| 1 | нет `entity_position_sync` о наблюдателе | 14 пакетов (C2 8, C4 4, C5 1, C6 1) | сервер не шлёт его никогда; ваниль шлёт и при входе, и во время движения | **да** |
| 2 | сдвиг выравнивания после него | C2: 1 счёт + 142 тип + 25 payload (`move_entity_pos_rot` yaw `0x20` vs `0xa0`) + 1 `rotate_head`; C4: 1 счёт + 89 тип + 1 `move_entity_rot` (`0xa6` vs `0xac`) | тест сравнивает пакеты **по номеру**; лишний sync сдвигает нумерацию, и с индексом `k` сопоставляются разные значения (в C2 yaw чередуется каждый пакет, поэтому сдвиг даёт ровно `0x80` = 180°) | нет, артефакт сравнения |
| 3 | `rotate_head` в C4 | 8 payload | head yaw ванили отстаёт от body на ~6–7 байтовых единиц (≈9°, половина шага поворота B); у нас head = body | **да** |
| 4 | состав/темп движения | C2: 103 vs 96 пакетов движения (35/65/3 vs 36/60/0), `rotate_head` 68 vs 65; C4: `move_entity_rot` 51 vs 46, `move_entity_pos` 2 vs 5 | **гипотеза:** разное окно коалесинга (ваниль отправляет не больше одного пакета движения на сущность за тик и сливает позицию с поворотом); правило не установлено | **да** (темп/смесь), причина не установлена |
| 5 | `update_attributes` креатива (C6) | 1 пакет (заблокирован сдвигом, байты не сравнивались) | в 26.3 модификатор — resource-location **строка** + `f64` + `u8`, а наш `AttributeModifier` — UUID | **да, скрытая ошибка кодека**: ванильный C6-пакет наш декодер не разбирает |

### C5/C6: когда ваниль шлёт `entity_position_sync`

Тайминг относительно пакетов о B (C5, survival; C6 — то же со сдвигом):

| момент | C5, мс | C6, мс |
|---|---|---|
| `add_entity` | 1167,5 | 1445,3 |
| первый `set_entity_data` | 1167,5 | 1445,3 |
| нулевой `move_entity_pos` (`00`, delta 0) | 1207,9 | 1478,7 |
| второй `set_entity_data` | 1207,9 | 1478,7 |
| **`entity_position_sync`** | **1458,4 (+291)** | **1614,9 (+170)** |
| `update_attributes` | 1458,4 (тем же кадром) | 1614,9 |
| `player_loaded` (serverbound B) | 1530,2 | 1532,6 |
| дальше | `move_entity_pos` каждые ~3 с | то же |

Payload (C5, eid 101; C6 — eid 77, байты те же):
`65 01 01 4058200000000000 4062200000000000 c03f800000000000 02 00000000 00000000 01`,
т.е. `teleport=1`, `flags=1`, `x=96.5`, `y=145.0`, `z=-31.5`,
`rotation=2`, `yaw=0`, `pitch=0`, `tail=1`. C6: `...02000000000000000001`
— те же поля, `tail=1`. В C2/C4 `tail` встречается и `1`, и `0`, а интервалы
между sync — пары через ~100 мс и паузы 1–5,5 с (C2: 2668, 2998, 3087, 4237,
4351, 9853, 9958, 12623 мс; C4: 10198, 10362, 11450, 14914 мс). **Что
именно включает sync, не установлено** (вход/`player_loaded`/первое
движение не объясняют тайминг: sync бывает и до, и после `player_loaded`).

**Минимальная правка (сделана в Шаге 22a.1).** Один `EntityPositionSync` о
вошедшем игроке наблюдателям при спавне — в теле же спавна, после второго
`set_entity_data` и перед первым `update_attributes`, только для видимых
режимов (`game_mode != 3`; у спектаторов C1/C2/C4 спавн несёт
`update_attributes` сразу, без sync). Код: `spawn_packets` в
`crates/net/src/entity_packets.rs`, константы payload'а из C5/C6,
побайтный тест там же. C5/C6 закрыты; периодический sync C2/C4 остаётся
(см. 22a.4).

### C6: формат модификаторов креатива

Ванильный `update_attributes` (creative, 56 Б):
`4d 03` (eid 77, 3 атрибута)
`0d 4008000000000000 01 24 "minecraft:creative_mode_entity_range" 4000000000000000 00`
`08 4012000000000000 01 23 "minecraft:creative_mode_block_range" 3fe0000000000000 00`
`1a 3fb99999a0000000 00`.

То есть модификатор = **identifier (String) + `f64` amount + `u8` operation**
(`0` — add), а не UUID: `entity_interaction_range` 3.0 + 2.0 = 5,
`block_interaction_range` 4.5 + 0.5 = 5, `movement_speed` (26) 0.1 без
модификаторов. У нас `AttributeModifier { id: Uuid, amount, operation }`,
поэтому ванильный C6-пакет не декодируется (parity падает обратно на сырые
байты), а сравнение заблокировано сдвигом. Сейчас модификаторы мы не шлём
вовсе, так что живой клиент не страдает; ошибка проявится, как только
появится creative-reach или сравнение C6. Правка: `id: String` +
`write_string`/`read_string` (+ сортировка в parity по строке), тест на
байтах C6. **Сделано в Шаге 22a.3** (см. ниже).

## Шаг 22a: правки entity-stream по C2/C4/C5/C6 (18.11.2026)

Проверка — тест (в): `cargo test -p parity --release --test entity_stream_parity
-- --ignored --nocapture` (отчёт `E:\MineRust-data\traces\entity-stream-parity.md`).
Прогон №2 после правок: **240 диффов**, C1/C5/C6 зелёные, C2 (138) и C4 (102)
красные. Причина у обоих одна и та же — периодический
`entity_position_sync` (22a.4): лишний/недостающий пакет сдвигает сравнение
по номеру, и класс 2 таблицы выше даёт сотни ложных диффов.

### 22a.1 sync о наблюдателе при спавне

Реализовано в `spawn_packets` (`crates/net/src/entity_packets.rs`): после
второго `set_entity_data` и перед первым `update_attributes`, только при
`game_mode != 3`. Поля — как в C5/C6: `teleport_id=1`, `flags=1`,
`rotation=2`, поза и углы вошедшего, `tail=true`. Побайтный тест на payload
C5 и на отсутствие sync у спектатора. C5/C6 закрыты.

### 22a.2 head yaw отстаёт на один серверный тик

В C4 `rotate_head` наблюдателя несёт head yaw, равный body yaw **предыдущего**
серверного тика: 44 из 50 пар (остальные 6 — границы записи около входа).
Правило однозначное (±1 тик), поэтому реализовано: `Player::previous_yaw`
(`crates/net/src/game/region.rs`), обновляется в конце тика в
`crates/net/src/game/entities.rs`, а `pose.head_yaw` берёт предыдущее
значение. Diff'ы класса 3 (8 payload'ов C4) закрыты.

20 примеров из `head_rule_22a.py` (байты угла; `dt` — интервал между
serverbound-вводом, давшим head, и следующим вводом, давшим body). В 16 из
этих 20 строк есть однозначная пара около одного тика; четыре строки —
граница/пакетный burst без пары. По всему C4 — 44/50 пар.

| # | observer t, мс | body | head | dt входов, мс | результат |
|---:|---:|---:|---:|---:|---|
| 1 | 8954.1 | `86` | `86` | — | граница, пары нет |
| 2 | 10265.8 | `a0` | `99` | 48.2 | −1 тик |
| 3 | 10343.9 | `ac` | `a6` | 56.1 | −1 тик |
| 4 | 10346.8 | `b9` | `b3` | 49.6 | −1 тик |
| 5 | 10349.7 | `c6` | `c0` | 42.9 | −1 тик |
| 6 | 10351.6 | `d3` | `cc` | 44.7 | −1 тик |
| 7 | 10354.2 | `e0` | `d9` | 43.7 | −1 тик |
| 8 | 10356.9 | `ec` | `e6` | 50.2 | −1 тик |
| 9 | 10358.9 | `f9` | `f3` | 47.5 | −1 тик |
| 10 | 10362.1 | `f9` | `00` | — | burst, пары нет |
| 11 | 11449.8 | `f9` | `06` | — | граница, пары нет |
| 12 | 11453.6 | `20` | `19` | 51.0 | −1 тик |
| 13 | 11455.9 | `2c` | `26` | 55.7 | −1 тик |
| 14 | 11458.2 | `39` | `33` | 46.5 | −1 тик |
| 15 | 11460.0 | `46` | `40` | 54.4 | −1 тик |
| 16 | 12091.7 | `53` | `46` | — | burst, пары нет |
| 17 | 12094.1 | `60` | `59` | 40.4 | −1 тик |
| 18 | 12095.7 | `6c` | `66` | 46.2 | −1 тик |
| 19 | 12098.0 | `79` | `73` | 54.0 | −1 тик |
| 20 | 12100.3 | `86` | `80` | 54.8 | −1 тик |

Проверка альтернатив: `head == body` только 1/50; `head == предыдущий
отправленный наблюдателю body` только 1/49. Совпадает именно состояние yaw,
сохранённое перед текущим серверным тиком, а не предыдущий пакет в потоке.

### 22a.3 `AttributeModifier` = identifier + f64 + u8

`protocol::AttributeModifier` переведён с UUID на
`id: String` + `amount: f64` + `operation: u8` (порядок полей как на проводе,
`operation=0` — add). Creative-спавн шлёт модификаторы в порядке C6:
`entity_interaction_range` (13) 3.0 + `minecraft:creative_mode_entity_range`
2.0, `block_interaction_range` (8) 4.5 + `minecraft:creative_mode_block_range`
0.5, `movement_speed` (26) 0.1 без модификаторов — итого 123 байта payload'а.
Побайтный тест в `entity_packets.rs`; survival-спавн модификаторов не несёт.

### 22a.4 периодический `entity_position_sync`: триггер не установлен

В C2/C4 есть только 12 периодических sync; чтобы не придумывать требуемый
15-й положительный пример, таблица ниже добавляет два spawn-sync C5/C6 и
один отрицательный контроль C1 (**sync отсутствует**). Источник 1–12 —
`sync_trigger2_22a.py`; времена — wire-time трейсов, не время записи строки.

| # | сцена / класс | t, мс | gap, мс | позиция / изменение | yaw | tail | ближайший факт B |
|---:|---|---:|---:|---|---:|---:|---|
| 1 | C2 periodic | 2667.7 | — | 96.70,145,−31.5 | 45 | 1 | `chunk_batch_received` −12.4 мс |
| 2 | C2 periodic | 2997.7 | 330.0 | +0.80 x | −135 | 0 | `move_player_pos_rot` −5.9 мс |
| 3 | C2 periodic | 3087.3 | 89.6 | +0.40 x | 45 | 1 | `move_player_pos` −2.0 мс |
| 4 | C2 periodic | 4236.7 | 1149.5 | +3.00 x | −135 | 0 | `bundle_delimiter` −19.4 мс |
| 5 | C2 periodic | 4351.3 | 114.5 | +0.20 x | −135 | 1 | `chunk_batch_received` −5.5 мс |
| 6 | C2 periodic | 9853.3 | 5502.0 | +14.80 x | 45 | 0 | `set_entity_motion` −21.3 мс |
| 7 | C2 periodic | 9958.3 | 105.1 | +0.20 x | −135 | 1 | `set_entity_motion` −28.3 мс |
| 8 | C2 periodic | 12622.8 | 2664.5 | +7.00 x | −135 | 0 | `client_tick_end` −42.8 мс |
| 9 | C4 periodic | 10197.8 | — | 96.5,145,−31.5; Δpos=0 | −153 | 1 | B получает свой sync в тот же wire-time |
| 10 | C4 periodic | 10362.1 | 164.3 | Δpos=0 | 0 | 0 | `level_chunk_with_light` −2.0 мс |
| 11 | C4 periodic | 11449.8 | 1087.7 | Δpos=0 | 27 | 1 | `move_player_rot` −12.0 мс |
| 12 | C4 periodic | 14913.5 | 3463.7 | Δpos=0 | 0 | 0 | `rotate_head` в тот же wire-time |
| 13 | C5 spawn | 1458.4 | +291 от `add_entity` | 96.5,145,−31.5 | 0 | 1 | тем же кадром перед `update_attributes` |
| 14 | C6 spawn | 1614.9 | +170 от `add_entity` | 96.5,145,−31.5 | 0 | 1 | тем же кадром перед `update_attributes` |
| 15 | C1 spawn, контроль | — | — | spectator, sync **нет** | — | — | после metadata сразу `update_attributes` |

Интервалы C2 — 330, 90, 1149, 114, 5502, 105, 2664 мс; в C4 все четыре
sync приходят при **неизменной** позиции. Ни вход, ни `player_loaded`, ни
первое движение, ни смена чанка/окна, ни отправка `move_entity_*` не
объясняют моменты (sync бывает и до, и после `player_loaded`, одиночно и
парами с gap ≈100 мс; tail просто чередуется 1/0). Вывод: периодический
триггер неоднозначен, поэтому **не реализовывался** — иначе это гадание, а
не parity. Чтобы закрыть C2/C4, нужен ещё один ванильный трейс с потиковыми
метками сервера (или сравнение, устойчивое к лишнему sync: сопоставление по
паре «тип + значение», а не по индексу).

### 23c: гипотеза `tail = on_ground`, sync при смене on_ground — опровергнута

Проверялась только гипотеза владельца, без изменения сервера. Для независимых
часов A/B использован общий `player_info_update`: offset A−B = 936.081 мс
(C2) и 1076.719 мс (C4). Окно serverbound movement наблюдаемого игрока:
последние 300 мс перед каждым sync. `P` = pos, `PR` = pos+rot, `R` = rot;
после типа указано `on_ground`, в скобках — Δ до sync, мс.

| sync | t A, мс | tail | movement в окне 300 мс | последний og | смен og |
|---|---:|---:|---|---:|---:|
| C2-1 | 2667.722 | 1 | `PR/1(-86.7), R/1(-53.1), P/1(-3.0)` | 1 | 0 наблюдаемых |
| C2-2 | 2997.682 | 0 | `PR/1(-282.4), R/1(-228.7), P/1(-180.8), PR/1(-118.0), R/1(-71.7), P/1(-29.4)` | 1 | 0 |
| C2-3 | 3087.272 | 1 | `P/1(-270.4), PR/1(-207.6), R/1(-161.3), P/1(-119.0), PR/1(-68.2), R/1(-21.0)` | 1 | 0 |
| C2-4 | 4236.744 | 0 | `R/1(-263.8), P/1(-215.4), PR/1(-168.8), R/1(-119.3), P/1(-68.6), PR/1(-11.5)` | 1 | 0 |
| C2-5 | 4351.271 | 1 | `PR/1(-283.3), R/1(-233.8), P/1(-183.1), PR/1(-126.0), R/1(-78.8), P/1(-26.1)` | 1 | 0 |
| C2-6 | 9853.270 | 0 | `P/1(-274.2), PR/1(-234.0), R/1(-178.1), P/1(-131.4), PR/1(-82.6), R/1(-34.6)` | 1 | 0 |
| C2-7 | 9958.339 | 1 | `R/1(-283.2), P/1(-236.4), PR/1(-187.6), R/1(-139.6), P/1(-91.6), PR/1(-27.6)` | 1 | 0 |
| C2-8 | 12622.849 | 0 | `PR/1(-298.5), R/1(-251.5), P/1(-204.5), PR/1(-156.4), R/1(-93.3)` | 1 | 0 |
| C4-1 | 10197.771 | 1 | `R/1(-278.6)` | 1 | 0 |
| C4-2 | 10362.093 | 0 | нет movement; предыдущий `R/1(-442.9)` | 1 | 0 |
| C4-3 | 11449.800 | 1 | `R/1(-276.5,-232.3,-185.8,-127.6,-73.2,-2.0)` | 1 | 0 |
| C4-4 | 14913.542 | 0 | `R/1(-286.8,-239.5,-192.4,-145.5,-98.2)` | 1 | 0 |

Полная выборка: C2 — 200 movement (66 P + 67 PR + 67 R), C4 — 100 R;
у всех trailing flags `0x01`, то есть `on_ground=true`. Для C2-1 неизвестно
состояние до первого записанного movement, но остальные 11 sync происходят
без перехода. Шесть sync имеют `tail=0` при последнем `on_ground=true`.
Следовательно, `tail` не является копией on_ground, а смена on_ground не
является обязательным trigger. Гипотеза **опровергнута**, 23c-кода нет, тест
(в) не менялся и повторно по этому пункту не запускался.

### 23d: постановка блоков в творческом режиме (ванильный S17, только данные)

Полный разбор и план — `docs/BLOCK-PLACING.md`. Здесь — ключевая таблица
«блок → state id у ванили → из чего вычисляется» (S17 vanilla r1,
`E:\MineRust-data\autotests\2026-11-18_s17-vanilla-step23-r1`, `blocks.json`).

| кейс | ставим | state id | свойства | из чего |
|---|---|---:|---|---|
| `stone` | `stone` | 1 | `{}` | единственное состояние |
| `dirt` | `dirt` | 10 | `{}` | то же |
| `planks` | `oak_planks` | 15 | `{}` | то же |
| `glass` | `glass` | 661 | `{}` | то же |
| `log-face` | `oak_log` | 141 | `axis=z` | ось нормали грани клика (`face=2` → z; `x=139`, `y=140`) |
| `slab-low-click` | `oak_slab` | 15180 | `type=bottom` | `cursor_y=0.2264 < 0.5`; верх — `15178` |
| `slab-high-click` | `oak_slab` | 15178 | `type=top` | `cursor_y ≥ 0.5` (r2) |
| `stairs-south-view` | `oak_stairs` | 5494 | `facing=south, half=bottom, shape=straight` | `facing` ← горизонтальный `yaw`; `half` ← `cursor_y`; `shape` ← соседи; `waterlogged` ← вода |
| `stairs-west-view` | `oak_stairs` | 5514 | `facing=west, …` | `yaw=90` (запад) |

Поток: `pick_item_from_block` (36) → сервер `container_set_slot` (20, слоты
`36..42`) + `set_held_slot` (107) → `use_item_on` (66) ставит блок;
`set_creative_mode_slot` (57) в трейсе **нет** (0). Замена существующего блока
(`short_grass`/`snow`/`water`) идёт одним `use_item_on` без отдельного ломания.
У нас `use_item_on` и модели инвентаря нет — код сервера в 23d не писался.

### 24.0a–e: творческий инвентарь и постановка — данные до кода

Прогон `2026-11-18_s24-vanilla-step24-r1` (ванильный сервер, mcproxy,
Fabric-клиент, команды тест-мода). Артефакты:
`mcproxy/s24a-samples.json`, `mcproxy/s24b-samples.json`.

| пункт | что снято | результат |
|---|---|---|
| 24.0a | клик по меню креатива | `MultiPlayerGameMode.handleCreativeModeItemAdd` → serverbound `set_creative_mode_slot` (**57**), ответа нет; слоты меню `36..41` = индексы инвентаря `0..5`; в руку предмет попадает, только когда его слот выбран (первый — слот 0 — сразу), до этого в руке прежний стек |
| 24.0b | join-пакеты окна | `container_set_content` (id 18): окно `0`, state `1`, **46** слотов; затем `set_held_slot` (107); `selectedItemSlot:7` в `playerdata` |
| 24.0c | клавиши 1..9 и колесо | только `set_carried_item` (**54**), `set_creative_mode_slot` нет; колесо: +1 → слот 8, +1 → 7, −1 → 8, +2 → 7 |
| 24.0d | предел взаимодействия | 4.5 — `hitType=BLOCK` (hit point ровно 4.5), 5.0 / 5.5 / 6.0 — `MISS`; граница клиента исключающая |
| 24.0e | отказ «в свою клетку» | блока нет; автору два `block_update` (своя клетка + цель) и ack, наблюдателю ничего |
| 24.0e | свет | `light_update` — **118** пакетов (только данные, движка света у нас нет) |
| 24.0e | waterlog | лестница рядом с водой: `5473` (`facing=north, half=bottom, shape=straight, waterlogged=true`) |
| 24.0e | форма лестниц | одиночная и «за собой» — `straight`; `front_north` + `behind_north` — `outer_left` |

Инвентарь/хотбар и постановка реализованы в 24a/24b/24d: 46 слотов окна `0`,
`container_set_content` + `set_held_slot` в join, `set_carried_item`,
`set_creative_mode_slot` (57) без ответа, `pick_item_from_block` → `container_set_slot`
+ `set_held_slot`, `use_item_on` (66) → `block_update` автору (клик, предсказанный
сосед, цель) + `block_changed_ack`, наблюдателям один `block_update`; слоты в
`Inventory` нашего `playerdata`. Свет, высотные карты и коллизии
поставленного блока — по-прежнему не реализованы.

Живой S17 (24c) добавил ещё один факт к join: предел взаимодействия клиент
берёт из `update_attributes` **своего** игрока, и в креативе — из модификаторов
`creative_mode_entity_range`/`creative_mode_block_range` (ваниль шлёт этот пакет
на 3.04 с после входа и повторяет при входе в креатив). Без него клиент
остаётся с 4.5 и не ставит блок на 4.5+, поэтому наш join теперь отправляет
`update_attributes` собственного entity сразу после `Set Health`.

### 25.0a: чат — ваниль, S19 (`2026-11-18_s19s20-vanilla-step25-r1`)

Ванильный сервер, чистый мир, два Fabric-клиента (`ChatA` = conn-1,
`ChatB` = conn-2), `online-mode=false`. Сообщения набираются клиентским путём
чата (`ClientPacketListener.sendChat`).

| seq A | направление | пакет (id) | поля / hex |
|---|---|---|---|
| 62417 | serverbound | `chat` (9) | `10` + `s19 hello from A` + `timestamp i64` `00 00 01 a1 ef fe 1a a0` + `salt i64` `77 0f 7f 60 99 73 65 85` + `00 00 00 00 00 01` = 39 байт |
| 62427 | clientbound A/B | `player_chat` (66) | `global_index=0`, `sender UUID` ChatA (`14 af be 82 … 9d e6`, big-endian, совпадает с NBT `IntArray`), `index=0`, подписи нет (`00`), текст, `timestamp` `00 00 01 a1 ef fe 1a ab`, `salt=0`, `00 00 00 01`, NBT-компонент имени, `target` нет; **258** байт |
| 63507 | clientbound A/B | `player_chat` (66) | то же для ChatB: `global_index=1`, sender ChatB (`e7 83 4b 75 … 3c b4 3a`) |
| 64350 / 64407 | A | `chat` / `player_chat` | второй текст `s19 second from A`, `global_index=2` |

Факты:
- `global_index` — счётчик сервера по всем сообщениям (A=0, B=1, A=2), не по отправителю.
- `player_chat` получает и сам отправитель (S19: и A, и B видят обе строки).
- В offline-режиме подписи нет: `index=0`, байт подписи `00`, `salt=0`.
- `00 00 00 01` между `salt` и компонентом имени — константа во всех трёх
  сообщениях; раскладка полей (unsigned content / filter / chat type) по
  трассе **не установлена**.
- Компонент имени: `{click_event:{action:"suggest_command",command:"/tell <ник> "},
  insertion:<ник>, text:<ник>, hover_event:{name:<ник>, action:"show_entity",
  id:"minecraft:player", uuid:[4×i32]}}`. Порядок ключей в NBT — порядок
  вставки ванили; наш `BTreeMap` пишет их сортированными, длина и разбор от
  этого не меняются.
- `minecraft:chat_type` в `registries.json` 26.3 отсутствует; пакета «прав»
  (permission level) в `packets.json` нет.

### 25.0b: вход и выход другого игрока — S20 (`2026-11-18_s20-vanilla-step25-r4`)

| seq (conn-1 = A) | направление | пакет (id) | поля / hex |
|---|---|---|---|
| 49174 | clientbound A | `system_chat` (124) | `{color:"yellow", translate:"multiplayer.player.joined", with:[<компонент имени JoinB>]}` + `overlay=false`; **270** байт |
| 49175 | clientbound A | `player_info_update` (71) | `ff 01` + UUID JoinB + имя + свойства + gamemode/latency — запись в tab-list |
| 49177 | clientbound A | `add_entity` | JoinB |
| 3614 (conn-5 = B2) | clientbound B2 | `system_chat` (124) | `multiplayer.player.left`, **268** байт |
| 3615 | clientbound B2 | `remove_entities` (78) | сущность A |
| 3617 | clientbound B2 | `player_info_remove` (70) | UUID A |

Факты:
- Порядок входа: сообщение → tab-list → сущность. Порядок выхода:
  сообщение → `remove_entities` → `player_info_remove`.
- Своё сообщение о входе клиент **не получает** (у B1 нет строки `joined`
  про себя).
- Вход/выход идут именно `system_chat`, не `player_chat`.

### 25.0c: команды и права — S21 (`…s21-nonop-…-r2`, `…s21-l2-…-r2`, `…s21-l4-…-r1`)

Уровень оператора задаётся на запуск раннера (`-VanillaOpsLevel`/`-VanillaOpsPlayer`):
`ops.json` читается только при старте сервера.

| сценарий | проверки | пакеты |
|---|---|---|
| non-op (18/18) | дерево при входе | `commands` (16) — **265** байт |
| l2 (38/38) | дерево при входе | `commands` — **34126** байт (34 КБ; в код не переносим — долг) |
| non-op | `/gamemode`, `/tp`, `/time set` | `system_chat` с `command.unknown.command` + `command.context.here` |
| non-op | `/help` | ~73 отдельных `system_chat`, компоненты — простые строки, не `translate` |
| l2/l4 | `/gamemode <режим>` у актора | `player_abilities` (9) → `player_info_update` (19) → `game_event` (5) → `player_abilities` (9) → `system_chat` `commands.gamemode.success.self` (seq 78583–78587) |
| l2/l4 | наблюдатель | `player_info_update`; spectator → `remove_entities`, возврат в survival/creative → `add_entity` |
| l2/l4 | `/tp x y z` | `player_position` с точными координатами |
| l2/l4 | `/tp <ник>` | телепорт к игроку (координаты цели) |
| l2/l4 | `/say` | `player_chat` от актора (не `system_chat`) |
| l4 | `/op CmdB` | `commands.op.success` + `chat.type.admin`; после этого B сам может `/gamemode creative`. На **l2** `/op` требует уровень 3 и даёт `command.unknown.command` |
| l2/l4 | ошибка аргумента | `argument.gamemode.invalid` + `command.context.here` |
| l2/l4 | `/time set day` | `set_time` (115), **21** байт |
| l2/l4 | `/time set <число>` / `/time add <число>` | `system_chat` `commands.time.set.absolute` с `with=[{"":"minecraft:overworld"},{"":<абс. тики>}]` |
| l2/l4 | `/time query gametime` | `system_chat` `commands.time.query.gametime` с `with=[<int>]` |
| l2/l4 | `/time query <неизвестное>` | `argument.resource.not_found` + `command.context.here`, `with=["minecraft:<арг>","minecraft:timeline"]` |
| l2/l4 | ошибка `/time` (лишний токен) | `command.unknown.argument` + `command.context.here` |

Строки `/time` — сценарий `s21-time` (Шаг 38b.2, `docs/TESTING.md` §14);
ваниль 26.3 и наш сервер сверил побайтно.

Hex-факты (побайтно подтверждены):

| пакет | hex | смысл |
|---|---|---|
| `player_abilities` (65), creative | `0d 3d 4c cc cd 3d cc cc cd` | flags `0x0d`, flying 0.05, walking 0.1 |
| `player_abilities`, spectator | `07 3d 4c cc cd 3d cc cc cd` | flags `0x07` |
| `player_abilities`, survival/adventure | `00 3d 4c cc cd 3d cc cc cd` | flags `0x00` |
| `game_event` (39) | `03 3f 80 00 00` | событие 3 (смена режима), f32 `1.0` |
| `player_info_update` (71) | `04 01 <uuid 16> 01` | только действие gamemode |
| `set_time` (115) join | `00 00 00 00 00 00 0b b5 02 01 b5 17 00 00 00 00 3f 80 00 00 00 b5 17 00 00 00 00 3f 80 00 00` | `game_time`, 2 clock (id 1 и 0), 2997 тиков |
| `set_time` обычный тик | `00 00 00 00 00 00 0b b6 00` | `game_time` + 0 clock |
| `set_time` после `/time set day` | `00 00 00 00 00 00 13 41 01 00 a8 c3 01 00 00 00 00 3f 80 00 00` | 1 clock, 25000 тиков |

`update_attributes` при смене режима **не приходит** (ни актору, ни
наблюдателю) — переотправка собственных атрибутов в ванили к смене режима
не относится. Наш join уже шлёт свои `update_attributes`, и этого достаточно.

### 25a: чат и сообщения входа/выхода — реализация

- `protocol::ChatMessage` (9) читает только текст; `protocol::PlayerChat` (66)
  и `protocol::SystemChat` (124) пишут раскладку выше. Компонент имени —
  `PlayerChat::name_component`, строка входа/выхода — `SystemChat::join_leave`.
- `ToGame::Chat` → `game::chat::broadcast`: `player_chat` **всем**, включая
  автора; `global_index` — счётчик сервера (`Scheduler::next_chat_index`).
- `ToGame::Join` → `chat::announce_join`, `ToGame::Quit` (и кик по
  duplicate login) → `chat::announce_leave`: `system_chat` остальным, до
  tab-записи и спавна/удаления — порядок S20. Своего сообщения о входе нет.
- Кик по duplicate login шлёт строку выхода один раз (её отправляет то
  удаление, которое реально находит игрока); отдельного трейса ванили на этот
  путь нет — гипотеза, помечена в коде.
- Побайтные тесты: `chat_tests` в `crates/protocol/src/packets/play.rs`
  (39, 258, 270, 9, 21 и 31 байт из трасс), `game::chat::tests`.

### 25b: дерево команд, права и ответы — реализация

- Дерево — **своё**, только узлы реализованных команд, обрезанное по уровню
  оператора: non-op = 3 узла (`root → help → command`, 24 байта), op = 13.
  Ванильные 265 байт / 26 узлов (non-op) и 34 КБ (l2/l4) не воспроизводятся
  — долг, следствие: клиент предлагает только то, что сервер понимает.
- Раскладка узла (S21 non-op seq 52): flags, children count + индексы,
  [redirect], имя (literal/argument), parser id, свойства; **после всего
  списка узлов — VarInt индекса корня**. Flags: `0x03` тип, `0x04`
  executable, `0x08` redirect, `0x10` suggestions (в трейсе —
  `minecraft:ask_server` у `/trigger`). Свойства парсеров из наших:
  `brigadier:string` — VarInt kind (2 = greedy), `minecraft:entity` —
  flags-байт, `minecraft:time` — i32 min; числовые `brigadier:` парсеры
  (в трейсе `/random`) несут flags-байт `0x01`/`0x02` = min/max.
- Кодировщик `protocol::CommandTree` валидирует: первый узел — root,
  индексы внутри дерева, redirect и children взаимоисключающие; пишет
  root index в конце. Без root index ванильный клиент **разрывает
  соединение** (`DecoderException: Failed to decode packet
  'clientbound/minecraft:commands'`) — найдено живьём 19.11.2026.
- `commands` уходит в join **после** `set_center_chunk` и перед
  `game_event` (у ванили он позже, seq 52; расхождение в позиции,
  клиенту всё равно).
- Уровень: `ServerConfig.ops` (имена или UUID) → `GameConfig.ops` →
  `op_level` игрока, `OP_LEVEL = 2`; `ops.json` ванили читается только на
  старте, поэтому у нас список тоже статичен.
- Ответы/ошибки: `/help`, `/gamemode`, `/tp`, `/time set`, `/say` — ключи
  из трейса; неизвестная/недоступная по уровню команда = две
  `system_chat` (`command.unknown.command` + контекст
  `command.context.here`), `/help <чужое>` = `commands.help.failed`,
  `/gamemode banana` = `argument.gamemode.invalid`. `/say` — `player_chat`
  от актора, не `system_chat`.
- `/op` не реализован (в l2 отвечает `command.unknown.command` — как
  ваниль; на l4 ваниль выполняет — расхождение, долг).
- `/time set`: `set_time` 21 байт + `commands.time.set.time_marker`;
  `noon/night/midnight` — `SOURCE: wiki, unverified`. `/tp` принимает
  только числа (`~`/`^` не реализованы, долг), целые x/z центрируются.

### 25c: смена режима в игре, spectator, playerdata — реализация

- Порядок у актора по трейсу (seq 78583–78587): `player_abilities` (новый
  режим) → `player_info_update` (только action gamemode, 19 байт, всем) →
  `game_event` (`03` + f32 режима) → `player_abilities` → `system_chat
  commands.gamemode.success.self`.
- **`update_attributes` при смене режима в трейсе нет** (окно 78583–78587);
  пакеты 78709+ относятся к entity 76 (другой игрок), не к актору.
  Итог: креативный предел взаимодействия после `/gamemode creative`
  клиенту не пересылается — как в ванили. Это закрывает долг 24c про
  переотправку при смене режима: её у ванили нет.
- Наблюдатель: `player_info_update` при каждой смене; из spectator
  актор уходит `remove_entities`, возвращается `add_entity`
  (правило в `game::entities::visibility_pass`: spectator виден только
  spectator'ам, spectator видит всех).
- Режим в playerdata: `Player::set_game_mode` меняет состояние тика,
  `snapshot_of` берёт его в файл; `force_gamemode` решает при входе
  (`resolve_game_mode`, тесты в `connection/play/tests.rs`).

### 25d: S19–S21 на нашем сервере (19.11.2026)

| прогон (наш сервер, `-Release`) | результат |
|---|---|
| `2026-11-18_step25b-ours-s19s20-r2`: S19 + S20 | 12/12 + 6/6 |
| `2026-11-18_step25b-ours-s21-nonop`: S21 non-op | 18/18 |
| `2026-11-18_step25b-ours-s21-l2`: S21 l2 (`-OursOps CmdA`) | 38/38 |
| `2026-11-18_step25b-ours-s21-l4-r2`: S21 l4 (`-OursOps CmdA,CmdB`) | 38/38 |

Первый прогон S19 после 25b оборвался на join: `DecoderException` на
`clientbound/minecraft:commands` — не хватало root index (см. 25b).
Первый прогон l4 (`...-s21-l4`) дал 37/38: B не оператор, потому что `/op`
у нас нет; для сравнения остальных команд B выдан через `ops` конфига —
единственное расхождение l4 с ванилью.

Живой A–B: S19 — переписка в обе стороны (`player_chat` видят оба), S20 —
вход/выход/повторный вход, S21 l2 — A (op) прогоняет
creative → survival → spectator → adventure → creative, `/tp` по
координатам и к нику, `/time set`, `/say`, `/help`; B видит смены режима,
а из spectator A исчезает и возвращается. Без прав все команды дают
`command.unknown.command` + контекст, как ваниль non-op.

Побайтно: S19/S20 сверяются по длинам и содержимому (39/258/270 байт —
юнит-тесты), S21 — по компонентам ответов и hex-тестам пакетов
(`player_info_update` 19, `game_event` 5, `player_abilities` 9, `set_time`
21). Дерево команд побайтно не сравнивается — оно своё (24 байта против
265 / 34 КБ).

### 26a: телепортация и окно чанков

Два фикса в `crates/net`, оба проверены сценарием S22 (телепорт между
зонами чанков): `tools/testclient/run-scenario.ps1`,
`scenarios/s22-teleport-chunks.json`, README §S22.

**Гейт телепорта.** `Player::teleport` (`game/region.rs`) теперь ставит
`teleport_confirmed = false`: движение клиента не применяется, пока не
пришёл `accept_teleportation`, как в ванили — входящий телепорт и каждый
последующий `/tp`. Гейт в `Region::tick` выполняет `take_move` /
`take_rotation` **до** проверки `teleport_confirmed`, поэтому устаревший
`move_player_pos`, отправленный до телепорта, берётся и отбрасывается, а
не применяется после `/tp` с откатом позиции. Тест:
`a_teleport_drops_a_queued_move_until_the_client_acks`
(`crates/net/src/game/commands.rs`).

**Единственный писатель `window_center`.** `Player::window_move(region, seq)`
(`game/region.rs`) — единственный писатель `Player::window_center`;
`Region::tick` вызывает его в начале обхода игрока и в ветке применения
движения (фикс окна из варианта «A + тик», закрывающий `debug_assert` в
`connection/play/batch.rs`). Окно следует за позицией, даже если пакета
движения не приходило — `/tp` двигает позу сам по себе — и центр и
`StreamChunks`, его несущий, меняются всегда вместе.

**Порядок очереди при смене центра.** `PendingBatch::move_window`
(`connection/play/batch.rs`) теперь **пересортировывает всю очередь** по
`order_key` от нового центра (по возрастанию квадрата расстояния, tie-break
по координатам) вместо дописывания новых чанков в хвост. Источник правила:
наблюдение по нашим трейсам ванили 26.3 (`SOURCE: our vanilla 26.3
traces`) — после каждого `set_chunk_cache_center` первым на провод идёт
чанк-центр, далее по неубывающему расстоянию. Без пересортировки остаток
старого окна отдавался в старом порядке, и чанк-центр приходил 21-м, через
667 мс после телепорта: клиент проваливался сквозь блоки (S22 r6:
y=145 → y=136, чек back-to-spawn FAIL). После фикса чанк-центр приходит
через ~5.8 мс (ваниль — 90 мс). Тест:
`a_window_move_reorders_the_queue_around_the_new_centre`
(`crates/net/src/connection/play/tests.rs`; красный до фикса — первым шёл
`(0,-1)` вместо `(5,0)`).

**Прогоны S22.**

| прогон | результат |
|---|---|
| ours r7 — `E:\MineRust-data\autotests\step26a-ours-s22-r7` | 15/15 PASS |
| vanilla r4 — `E:\MineRust-data\autotests\step26a-vanilla-s22-r4` | 15/15 PASS |

**Сопоставление трасс** (mcproxy, `proxy-conn-1.jsonl`):

| пакет | ours | vanilla |
|---|---|---|
| `player_position` | 7 | 7 |
| `set_chunk_cache_center` | 7 | 7 |
| `forget_level_chunk` | 355 | 570 |
| `chunk_batch_start` | 355 | 601 |
| `level_chunk_with_light` | 717 | 609 |
| `system_chat` | 7 | 10 |

Факты:
- Последовательности центров **идентичны** (7 = 7): `(6,-2) (19,-4) (19,0)
  (6,-2) (19,-4) (19,-3) (19,-2)`.
- `system_chat` ours 7 = 1 сообщение входа (`multiplayer.player.joined`) +
  6 ответов об успешном телепорте; vanilla 10 = те же 6 телепортов +
  2× `commands.fill.success` (обратная связь серверных fill-команд) +
  2 служебных сообщения (одно — клик-компонент `suggest_command`, второе —
  с `Server` в `with`).
- **Объяснено в 27e:** размер полезной нагрузки чанка — ours
  `(19,-4)` = 108768 байт против vanilla 69816 (24 секции с обеих сторон);
  `(6,-2)` ours 88900 против vanilla 45846. Разрыв почти целиком в
  синтезированном sky light — см. «27e: вес чанка».

### 26b: ступеньки и люки

Сценарий `tools/testclient/scenarios/s26b-stairs-trapdoors.json` (37 кейсов,
ветка `Invoke-S26b` в `run-scenario.ps1`): постановка лестниц во всех формах,
постановка люков по таблице и ПКМ-toggle. Ванильный прогон r3 снял эталон
(`expect=null` печатал факты), скрипт `tools/testclient/scenario-fill-expect.ps1`
перенёс их в `expect`/`expectMid`; r4 проверяет те же состояния на свежем
ванильном сервере.

**Форма лестниц.** `stair_shape` (`crates/net/src/game/placing.rs`) —
полное правило, восстановленное по трейсам S26b: `straight`,
`outer_left`/`outer_right` (перпендикулярный сосед спереди/сзади),
`inner_left`/`inner_right` (сосед и спереди, и сзади, «угол» не занят);
проверка «угол занят» сравнивает `half` и `facing`. После постановки
`recompute_stair_neighbours` пересчитывает `shape` четырёх горизонтальных
соседей и рассылает изменившиеся. S26b подтвердил все 23 off-`straight`
случая: `b-north-e`→`outer_right`, `b-north-w`→`outer_left`,
`b-pair-ne`→`inner_left`, `b-pair-we`→`inner_right`,
`a-pair-ns`→`inner_left`+`inner_right`.

**Половина лестницы.** `half` зависит от грани клика, а не только от
курсора: `UP`→`bottom`, `DOWN`→`top`, горизонтальная грань→курсор `>0.5`
(`b-*` — клик сверху с высоким курсором остаётся `bottom`, `c-*` — снизу
`top`).

**Люки.** Постановка (`placed_state`) по таблице: горизонтальная грань по
незаменяемой клетке → `facing` = нормаль грани, `half` по курсору
(`t-side-*`); иначе `facing` = противоположность взгляду, `half` =
`bottom` для клика сверху / `top` снизу (`t-top-*`, `t-bottom`, `t-water`).
Всегда `open=false`, `waterlogged` = была ли вода в целевой клетке.
ПКМ по ловушке (`toggle_trapdoor`, после проверки дистанции) **флипает**
`open` с предметом и пустой рукой; `facing`/`half`/`powered`/`waterlogged`
сохраняются.

**Дефекты шага.**

- `half` лестниц считался только по курсору → все `b-*` уходили в `top`;
  исправлено на правило по грани (см. выше).
- toggle люка стоял **до** проверки дистанции; перенесён после (ваниль
  сначала отсекает далёкий клик).
- первый `tp` кейса на нашем сервере (фикстура уже стоит на старте, без
  console-settle) давал cold-load MISS; добавлен warm-up `tp` в
  `Invoke-S26b` (только ours).

**Результаты.**

| прогон | результат |
|---|---|
| vanilla r3 — `2026-11-30_s26b-vanilla-r3` | 0 FAIL, `use=41 ack=41`, `block_update=1455` |
| vanilla r5 — `2026-11-30_s26b-vanilla-r5` | **0 FAIL**, валидация `expect` (r4 поймал замерзание воды в лёд — `problems.md`) |
| ours r2 — `2026-11-30_s26b-ours-r2` | **0 FAIL**, `use=41 ack=41`, `block_update=162` |

Долг: проверка «угол занят» сравнивает только `*_stairs`, не тип лестницы (в
трейсе везде `oak_stairs`); sneak-приоритет (ПКМ с зажатым Shift ставит
блок вместо toggle) не реализован — TODO. Провенанс правила — врезка в
`docs/SOURCES.md` (трейсы, не декомпилированный код).

### 27e: вес чанка — почему наш payload вдвое тяжелее

Инструмент `crates/parity/examples/chunk_weights.rs` декодирует
`minecraft:level_chunk_with_light` и раскладывает payload по компонентам
(`chunk_payload.rs`), сверяя сумму с реальной длиной:
`cargo run -p parity --example chunk_weights -- <vanilla.jsonl> <ours.jsonl>`.

**Замер** S22 r4/r7 (`step26a-vanilla-s22-r4` / `step26a-ours-s22-r7`):
609 против 717 пакетов; 31.0 МБ против 66.3 МБ.

Таблица, байт на чанк:

| компонент | vanilla | ours | разница |
|---|---|---|---|
| coords | 8 | 8 | 0 |
| heightmaps | 895 | 895 | 0 |
| sections (заголовки + блоки + биомы) | 28 210 | 28 736 | +1.9% |
| block_entities | 19 | 28 | +9 |
| **light (маски + массивы)** | **21 800** | **62 779** | **+188%** |
| **итого payload** | **50 932** | **92 445** | **+81%** |

Разрыв веса почти целиком в свете (40 979 из 41 513 байт разницы на чанк,
~99%); блоковый контент совпадает.

**Свет.** vanilla — 10.63 массива/чанк (sky 4.11 + block 6.51), биты масок
sky=4.11 / empty_sky=10.41; наш — 30.62 (sky **24.00** = на каждый слот,
block 6.62), empty_sky=0. 90.2% наших sky-массивов — сплошные `0xFF`
(уровень 15). У ванили тоже есть полные sky-15 (1075 из 2505), но не в
каждом слоте.

**Причина** — `crates/world/src/wire_light.rs` (решение §141): свет берётся
из NBT секции (`SkyLight`/`BlockLight`), при отсутствии `SkyLight`
синтезируется `vec![0xFF; 2048]`, и бит `sky_mask` ставится безусловно.
Блоковый свет при этом почти совпадает с ванилью (real arrays, all-FF=0).

**Батчи/забывания.** `chunk_batch_start`: vanilla 601 (1 чанк/батч + один
стартовый из 9), наш 354 (2 чанка/батч + стартовый из 9); payload пуст.
`forget_level_chunk`: 570 против 355; оба шлют forget вне батчей, пачками.

**Предложенная правка (не делалась, нужно решение).** Не слать явный
sky-массив для тривиальных секций: держать слот вне масок (клиент держит
дефолт 15) или в `empty_sky_mask`, как ваниль. Экономия ~40 КБ/чанк (~-44%
payload). Меняет §141 и пиннутое отклонение `parity/light_framing`. Тест:
сравнивать `sky`-массивы/чанк с ванилью (24 против 4.11) и запрещать
полный массив 15 в секции без непустого света.

**Инструменты Шага 27.** `trace-dump` (именованный декодер, 27a),
`tools/testclient/golden.ps1` (golden-эталоны вне репо, 27b),
`replay-bot` (`--trace`/`--compare`/`--port2`, 27c),
`tools/deslop.ps1` (информационный линтер, 27d).

### 28a: правило масок света чанка и правка `wire_light`

Правило выведено `parity/examples/light_masks.rs` из ванильных трейсов S22 r4
(609 чанков), S26b r5 (1442), S17 r2 (1164):

| условие | маска | массив |
|---|---|---|
| слот выше `max(top solid 3×3) + 2` | ни в одной | нет (дефолт клиента sky 15 / block 0) |
| в диапазоне, sky all-zero | `empty_sky` | нет |
| в диапазоне, sky непустой (all-`0xFF` тоже) | `sky_mask` | есть (2048 Б) |
| в диапазоне, block all-zero | `empty_block` | нет |
| в диапазоне, block непустой | `block_mask` | есть |

Верх = `max(top solid в 3×3) + 2`: S22 598/609, S26b 1424/1442, S17 1110/1164;
остальное — батч-границы. Квирк: у S22/S26b 22/1 sky-массив all-zero без
`empty_sky`, у S17 — 0.

`crates/world/src/wire_light.rs` переписан под правило (сигнатура
`light(chunk, sections, top_solid)`), `highest_non_air` в `wire_section.rs`,
`Chunk::level_chunk_with_top`, `TemplateWorld` — 3×3 top. Реальный свет из NBT
сохраняется; полный `0xFF`-массив без непустого света запрещён тестом.

**Замер** (`chunk_weights`, release, S22; байт/чанк и вход 2-го клиента):

| метрика | vanilla r4 | ours до | ours после |
|---|---|---|---|
| байт/чанк conn-1 | 50 932 | 92 445 | 53 732 |
| light % | 42.8 | 67.9 | 44.9 |
| sky-массивов/чанк | 4.11 | 24.00 | 5.15 |
| `empty_sky` бит/чанк | 10.41 | 0.00 | 9.58 |
| conn-2 clientbound | 22.4 MiB | 40.7 MiB | 23.1 MiB |

Остаток +5% (conn-1) / +4.4% (conn-2) — ≈1 лишний all-FF sky-массив/чанк.

**29a.4 (исправлено):** гипотеза про сдвиг подтвердилась. Маски адресуют
padding-секцию ниже мира: секция `i` = бит `i+1`, бит 0 всегда в
`empty_sky`/`empty_block`, а хвостовые нули маски не шлются
(`BitSet.toByteArray`). После правки `light_pin` против vanilla S22 r4:
554/601 чанков с байт-в-байт одинаковыми масками, 47 — один лишний верхний
sky-слот (граница батча, `max(top 3×3)+2`), 6158 массивов совпали, 181
разошёлся: 72 block — мелкие nibble (NBT против пересчёта), 109 sky — все в
32 чанках x=18..21, z=−6..1, где NBT-свет темнее живого ванильного
(0xEE против 0xFF); записано и не правилось (свет берётся из NBT). План
движка света M5 — `docs/LIGHT-M5-PLAN.md`.

### 28c: сжатие простоя replay-бота

`parity/src/replay.rs::compress_schedule(schedule, speed, max_gap_ticks)`
ограничивает паузы между пакетами `max_gap_ticks*50мс`, затем делит на
`speed`; флаги `replay-bot --speed/--max-gap-ticks`. По умолчанию — записанный
темп (identity), тиковая выравненность движения сохраняется. Live-доказ
0 diffs и тайминги до/после не снимались (нет поднятого сервера в сессии).

### 30a: единый живой прогон `run-live-step30.ps1`

Одна команда владельца, без ручных шагов:
`powershell -NoProfile -ExecutionPolicy Bypass -File tools\testclient\run-live-step30.ps1`.
Скрипт проверяет предусловия (Java 25, свежесть `server`/`mcproxy`/`trace-dump`/
`replay-bot` и мода, `gamemode=survival`, порты `25565/25566/25575` и
`25571..25581`, чужих java проекта, семь световых точек, наличие трейсов и
`reports/`), печатает таблицу шагов и пишет `summary-step30.md`/`.json` в
каталог прогона. Каждый шаг имеет таймаут (`-StepTimeoutSec`, по умолчанию
3600 с), при FAIL в сводку попадают последние 50 строк лога, прогон
продолжается, в `finally` убиваются только процессы проекта. `-DryRun`
проверяет всё и печатает план без GUI/стенда; `-Build` собирает бинарники и мод.
Коды выхода: `0` всё прошло, `1` был FAIL, `2` среда не готова (ничего не
запускалось), `3` нет интерактивного GUI для клиентских шагов (точная причина в
сводке). Шаги: golden S22/S26b/S17 (miss → ванильный producer → hit),
свет клиентом в семи точках (допуск 0), экспорт `lightprops`, replay-bot
S22/S26b медленно и с `--speed`/`--max-gap-ticks`.

### 30b: `/tp` — redirect на `teleport`

Ванильное дерево S21: узел 64 — литерал `teleport` (`destination` — сущность
`flags 0x01`, затем `location` — vec3), узел 65 — литерал `tp` с флагом
redirect на 64. У нас оба имени ведут в один обработчик; `tp` — литерал с
`redirect = Some(teleport)`, без детей (`crates/net/src/game/commands.rs`).
`parity/examples/command_tree.rs` дампит сырые байты узлов и разрешает redirect
в имя цели, поэтому алиас сверяется по пути, а не по индексу. Поддерево
`targets` осталось в долгах. Tab-подсказки — по-прежнему нужен трейс владельца.

### 30c: регрессия масок света на фикстуре

`crates/parity/examples/light_fixture.rs` извлекает из ванильных
`level_chunk_with_light` (S22/S26b) только числа: координаты чанка, четыре
маски, два счётчика массивов. Фикстура
`crates/parity/tests/fixtures/light_masks.json` — 24 чанка; тест
`crates/parity/tests/light_mask_fixture.rs` строит свет тем же путём, что
`light_pin` (`server::TemplateWorld`, 3×3), и требует побайтного совпадения
масок с единственным допуском — известный верхний sky-слот на границе батча
(`sky_mask` ровно на `vanilla top + 1`, массив all-`0xFF`). 24/24 чанка
прошли, 0 на допуске. Скрипт пересборки — `tools/extract-light-fixture.ps1`.

### 30d: `light_update` (id 49) — кодек и фикстура

`protocol::LightUpdate` (`crates/protocol/src/packets/chunk.rs`) читает и пишет
payload как два **VarInt** координаты чанка + ровно блок света
`level_chunk_with_light` (четыре BitSet-маски, затем группы sky/block:
VarInt count и массивы по 2048 Б). Фикстура
`crates/parity/tests/fixtures/light_updates.json` — 12 реальных пакетов
(из 353 проверенных в S22/S26b; 49 364 Б payload: 8 block-only, 4 со sky),
extractor
`crates/parity/examples/light_update_fixture.rs` доказывает round-trip каждого
перед записью; тест `crates/parity/tests/light_update_fixture.rs` повторяет
decode → encode → байт-в-байт и проверяет, что маски и число массивов
согласованы. Полный движок пересчёта (хранение block light, BFS
источников/затухания по `lightprops.json`, лимит клеток, соседние секции и
чанки, рассылка `light_update` при ломании/установке) **не начат** — вынесен в
долги следующего шага, см. `docs/LIGHT-M5-PLAN.md` §0.

### 31a.2: подсказки Tab — `command_suggestion`/`command_suggestions`

Трейс владельца `2026-12-01_s24-tab-vanilla-step28-r1` (seq 125579/125580) —
единственная пара пакетов в 26.3, 12 и 72 Б. Запрос: VarInt id + String
(ведущий `/` сохраняется, поля длины курсора в 26.3 нет). Ответ: id, start,
length, count и записи String + optional tooltip; `/time set ` → id 0,
start 10, length 0, `minecraft:day|midnight|night|noon`.

Наш сервер: `net::game::commands::suggest_for` идёт по дереву
`tree(op_level)` (права — само дерево: у не-оператора нет `/time`), на пустом
partial у `time` отдаёт те же четыре значения, у `entity` (`/tp destination`) —
ники онлайн, у литералов — префикс. `CommandSuggestion`/`CommandSuggestions`
в `protocol::packets::play`; побайтные тесты в `play.rs` и `commands.rs`
воспроизводят 12/72 Б.

### 32a: живой S24-Tab — клиентский путь против вынужденного запроса

Сценарий `tools/testclient/scenarios/s24-tab.json`, `Invoke-S24Tab`
(`run-scenario.ps1`), golden `s24-tab` (`golden.ps1`). Один клиент с правами
уровня 2; для каждого текста мод сначала гоняет **свой** путь автодополнения
(`completion`: `dispatcher.parse` + `getCompletionSuggestions`, ведущий `/`
снимается как в `CommandSuggestions.updateCommandInfo`), затем посылает тот же
`ServerboundCommandSuggestionPacket` с явным id (`suggest`). Записаны sb-15/cb-15,
start/length/список ответа и список клиента.

Ваниль (`2026-12-01_s24-tab-vanilla-step32-r2`) и наш
(`2026-12-01_s24-tab-ours-step32-r1`), golden-hit, 0 диффов:

| текст | start/length ваниль=наш | ответ сервера ваниль | ответ сервера наш | клиент ваниль | клиент наш |
|---|---|---|---|---|---|
| `/time set ` | 10/0 = 10/0 | 4 маркера `minecraft:*` | 4 маркера (те же) | 4 маркера | **пусто** |
| `/gamemode ` | 10/0 = 10/0 | adventure/creative/spectator/survival | те же 4 | те же 4 | те же 4 |
| `/tp ` | 4/0 = 4/0 | `@a,@e,@n,@p,@r,@s,<ник>,~,~ ~,~ ~ ~` | только `<ник>` | список селекторов + ник | `<ник>,~,~ ~,~ ~ ~` |
| `/g` | 1/1 = 1/1 | gamemode/gamerule/give | gamemode | gamemode/gamerule/give | gamemode |

Выводы:

- `time/set/time` в дереве **совпадает** с ванилью побайтно
  (`06 00 04 "time" 2b 00000000`, флага `0x10` нет) — пин-тест
  `the_time_argument_node_matches_the_vanilla_tree_bytes`. Ответ `/time set `
  (start 10, length 0, четыре маркера) совпадает.
- `/gamemode ` (start 10, length 0, четыре режима) совпадает.
- ~~**`/tp ` серверные подсказки у нас свои:** по трейсу не требуются.~~
  **Опровергнуто в 33a:** ванильный ответ — это селекторы `@a @e @n @p @r @s`,
  ники онлайн-игроков и координаты `~`, `~ ~`, `~ ~ ~`; наш сервер теперь
  отдаёт тот же набор (см. 33a ниже).
- `/g` — подмножество: наше дерево объявляет меньше команд, поэтому список
  короче; golden не сравнивает список, только start/length.
- **Открытый вопрос:** у ванили в ветке `time/set` есть ещё узел
  `time/set/timemarker` (resource-аргумент, `suggestions=minecraft:ask_server`),
  которого у нас нет. Из-за него клиент ванили завершает `/time set ` локально
  (4 маркера), а наш клиент — пусто (у `time` нет провайдера, а запрос клиент не
  шлёт). Ответ **сервера** при этом верный. Узел не добавляли: детали
  `resource`-аргумента по трейсу не установлены. Решение — за владельцем.

**Как проверить руками.** `tools\run-server-ops.bat` (Alice и Bob по
умолчанию) поднимает сервер с `ops` уровня 2 через сгенерированный
`server-ops.toml`; `tools\run-two-clients.bat` — два клиента на
`localhost:25565`. В чате набрать `/time set `, `/gamemode `, `/tp `, `/g` и
нажать Tab. Без `ops` дерево не-оператора почти пустое, и проверка ничего не
показывает.

### 33a: живой S24-Tab-2 — два игрока, селекторы и пустой ответ

Сценарий `s24-tab.json` стал двухклиентным: `TabA` входит первым, `TabB` —
вторым (`controlPortB` 25578); `Invoke-S24Tab` поднимает B и отдельно
проверяет, что пустой `/tp ` содержит оба ника. Остальные тексты — `/tp @`,
`/tp t` (нижний регистр), `/tp TAB` (верхний), `/tp TabB ` (второй аргумент),
`/gamemode creative `. Ванильный эталон
`2026-12-01_s24-tab2-vanilla-step33-r4`, наш
`2026-12-01_s24-tab2-ours-step33-r1`: golden-hit, 0 диффов.

| текст | start/length ваниль=наш | ответ сервера (ваниль = наш) |
|---|---|---|
| `/time set ` | 10/0 | 4 маркера `minecraft:*` |
| `/tp ` | 4/0 | `@a,@e,@n,@p,@r,@s,TabA,TabB,~,~ ~,~ ~ ~` |
| `/tp @` | 4/1 | `@a,@e,@n,@p,@r,@s` |
| `/tp t` | 4/1 | `TabA,TabB` |
| `/tp TAB` | 4/3 | `TabA,TabB` (префикс без учёта регистра) |
| `/tp TabB ` | 0/0 | пусто — Brigadier `Suggestions.empty()` |
| `/gamemode ` | 10/0 | adventure/creative/spectator/survival |
| `/gamemode creative ` | 19/0 | `@a..@s,TabA,TabB` (ваниль; у нас записано, не сравнивается) |
| `/g` | 1/1 | ваниль `gamemode/gamerule/give`, наш `gamemode` (подмножество дерева) |

Что сделано в `commands.rs`:

- `ArgumentParser::Entity` отдаёт шесть селекторов `@a @e @n @p @r @s`, затем
  всех онлайн-игроков динамически (`Scheduler::players()` по всем регионам),
  с фильтром по префиксу без учёта регистра.
- `ArgumentParser::Vec3` (ребёнок `location` у `teleport`) отдаёт `~`, `~ ~`,
  `~ ~ ~` — так же, как `/tp ` у ванили.
- Пустой список — это `Suggestions.empty()` Brigadier: `start=0, length=0`, а
  не смещение набранного токена. Пин: `/tp TabB ` → 0/0, `matches=[]`.
- golden сравнивает `matches` как **множество** для `/tp ` и `/tp <префикс>`
  (токен без завершающего пробела); `/tp <ник> ` сверяет только start/length;
  `/gamemode creative ` пишется в артефакт, но не сравнивается; `/g` — только
  start/length (дерево у нас — осознанное подмножество).

Наблюдение по багу владельца: список ников уже был динамическим (с двумя
клиентами видны оба), а расхождение с ванилью давали именно отсутствующие
селекторы/координаты и неверный пустой ответ.

**Долг:** `/gamemode <mode> [<target>]` — ваниль объявляет необязательный
`<target>` (`minecraft:entity`), у нас его нет, и обработчик `/gamemode`
меняет режим только актору. Поэтому `/gamemode creative ` у нас пуст.

### 32b: пересчитывает ли клиент свет сам — живой S27a

Сценарий `tools/testclient/scenarios/s27a-light.json`, `Invoke-S27a`
(`run-scenario.ps1`), новый хелпер `New-LightCmd` (`scenario-lib.ps1`). Один
прогон на цель: A и B стоят на плите `y=200` (блок-свет 0 до правки), A через
настоящий клиентский путь (`creative` → `hotbar1` → `use`) ставит светокамень в
`(170,202,-40)`, затем ломает его `attack`, ставит/ломает непрозрачный камень в
`(171,202,-40)`; мод читает `Level.getBrightness(BLOCK)` в 1/2/4/8 блоках
(`d1/d2/d4/d8`) до, сразу после и через 1 с. B переподключается после правки
(вошёл позже). На нашем сервере дополнительно `stop` + старт на том же
`save_dir`, затем свежий вход A (после перезапуска).

Ваниль (эталон) `2026-12-01_s27a-vanilla-step32-r2`, все проверки PASS:
`light_update` в трёх трейсах (170/71/42). Наш
`2026-12-01_s27a-ours-step32-r2`, все проверки PASS, `light_update=0` во всех
трейсах — сервер шлёт только `block_update`.

Блок-свет (`d1/d2/d4/d8`), A=B во всех строках, кроме позднего входа:

| шаг | ваниль A/B | наш A/B |
|---|---|---|
| до источника | 0/0/0/0 | 0/0/0/0 |
| светокамень поставлен | 14/13/11/7 | **14/13/11/7** |
| +1 с | 14/13/11/7 | 14/13/11/7 |
| светокамень сломан | 0/0/0/0 | 0/0/0/0 |
| поставлен снова | 14/13/11/7 | 14/13/11/7 |
| непрозрачный камень в d1 | 0/11/9/5 | 0/11/9/5 |
| непрозрачный сломан | 14/13/11/7 | 14/13/11/7 |
| **B вошёл позже** | **14/13/11/7** | **0/0/0/0** |
| **после перезапуска (A)** | — | **0/0/0/0** |

Вывод (проверено, не по памяти):

- **Клиент сам пересчитывает block light на `block_update`.** Играющий A и
  наблюдатель B видят 14/13/11/7 сразу, хотя наш сервер не отправил ни одного
  `light_update`. Ломание и непрозрачный сосед тоже сходятся с ванилью
  0-в-0. Гипотеза владельца подтверждена для «в игре».
- **Клиент НЕ пересчитывает block light при загрузке чанка.** Свежий B после
  правки и свежий A после перезапуска видят 0: клиент доверяет массивам света,
  пришедшим в `level_chunk_with_light`. Ваниль в этих случаях отдаёт
  14/13/11/7, потому что сервер уже пересчитал и сохранил свет.
- Значит, серверный пересчёт нужен **для вошедших позже и после перезапуска**
  (и вообще для любого повторного чтения чанка с диска), а не для живой
  картинки у уже подключённых игроков. Рассылка `light_update` в игре по этим
  данным **не обязательна** для корректности; обязательны пересчёт и
  правильные массивы в чанке/сохранении.
- Небо (стадия 2) в 32b не проверялось: сценарий меряет block light, а
  «открыть небо» на глубине `y=200` над рельефом не воспроизводится. Это
  остаётся стадией 2.

### 32c: block light стадии 1 — хранение, BFS в чанке, живой S27a

Код (коммит `dd23bdd` — 32c.1/32c.2; инструменты замера — 32c.4):

- `crates/data/src/light.rs` — `LightProps` из `reports/lightprops.json`
  (`emission`/`dampening`/`permeable`; 35 723 состояния; отчёт генерируется из
  копии игры владельца и в репозиторий не попадает).
- `crates/net/src/light.rs` — nibble-массив block light в секции (мировой слот
  `i` = бит `i+1`), BFS уменьшения и увеличения **в пределах одного чанка**
  (x/z 0..15, y −64..319), `after_edit`, `full_relight`, `block_light_at`.
- `crates/net/src/store.rs` — свет живёт в `ChunkStore` рядом с блоками;
  `set_block` сначала доделывает отложенный пересчёт этого чанка, затем
  считает новый; лимит `light_budget_cells` (по умолчанию 4096) на правку,
  остаток уходит в очередь и по одному шагу за тик; `with_light`
  пересчитывает при старте чанки с сохранённым диффом.
- `crates/server/src/config.rs` — `light_report`, `light_recalc` (по умолчанию
  `false`), `light_budget_cells`; `light_recalc=true` без `light_report` —
  отказ старта. `crates/server/src/lib.rs` — `load_light`.
- Формат `.mrchunk` не менялся (вариант B из 32b): пишутся блоки, свет
  выводится из них при старте.

Живой S27a: `2026-12-01_s27a-ours-step32c-release-r1` (release,
`light_budget_cells=4096`), сценарий `scenarios/s27a-light.json` **не менялся**,
все 14 структурных проверок PASS, `light_update=0` в 4 трейсах. Ванильный
эталон — `2026-12-01_s27a-vanilla-step32-r2` (снят в 32b) и наш эталон 32b
`2026-12-01_s27a-ours-step32-r2`. Блок-свет `d1/d2/d4/d8`, A=B:

| шаг | ваниль A/B | наш A/B |
|---|---|---|
| до источника | 0/0/0/0 | 0/0/0/0 |
| светокамень поставлен | 14/13/11/7 | 14/13/11/7 |
| +1 с | 14/13/11/7 | 14/13/11/7 |
| светокамень сломан | 0/0/0/0 | 0/0/0/0 |
| поставлен снова | 14/13/11/7 | 14/13/11/7 |
| непрозрачный камень в d1 | 0/11/9/5 | 0/11/9/5 |
| непрозрачный сломан | 14/13/11/7 | 14/13/11/7 |
| **B вошёл позже** | **14/13/11/7** | **14/13/11/0** |
| **после перезапуска (A)** | — | **14/13/11/0** |

Что изменилось против 32b: вход позже и перезапуск больше не дают `0/0/0/0` —
сервер отдаёт пересчитанные массивы чанка источника (14/13/11). Осталось одно
расхождение — `d8`.

**Граница чанка (причина `d8=0`).** Источник `(170,202,-40)` лежит в чанке
`(10,-3)`. Точки `d1/d2/d4` (`x=171/172/174`) — в нём же, а `d8`
(`x=178`) — уже в чанке `(11,-3)`. BFS стадии 1 не выходит за границу чанка,
поэтому в массивах `(11,-3)` вклада источника нет, а клиент при загрузке
чужой свет не пересчитывает (вывод 32b). Это ровно риск «свет залипнет на
границе» (`docs/LIGHT-M5-PLAN.md` §8); межчанковое распространение — стадия 3.
При допуске 0 из 8 строк с ванильным числом **7 совпали полностью**; девятая
(наш перезапуск) ванилью не снималась. Расходится только `d8` в строке «B
вошёл позже» и, соответственно, в перезапуске. Полного прохода S27a при
допуске 0 на границе нет, поэтому `light_recalc` остаётся opt-in (`false`).

Замеры (release; `RUST_LOG=info,net::store=debug`; генерация 1):

| что | значение |
|---|---|
| правок с работой света (260 постановок плиты + 2 `setblock` + 5 клиентских) | 267 |
| из них реально меняли свет | 5 (светокамень и камень: постановка/ломание) |
| максимум на правку | 2212 клеток, 878 мкс (лимит 4096 не достигнут) |
| среднее на правку (по строкам лога) | 28 клеток, 16 мкс |
| сумма на правку | 4.3 мс (счётчик store 6.0 мс считает и запись debug-лога) |
| шагов очереди в тике при лимите 4096 | 0 (`pending=0`; `light_us` 0–1 в 8 warn-тиках) |
| тот же сценарий при лимите 512 (`...step32c-b512-r1`) | 13 шагов по 512 клеток, 281–441 мкс; строки света те же |
| старт: 1 чанк с диффом | 3825 клеток, 4421 изменений, 2.7 мс |
| тик p99 / max (лимит 4096, 2302 тика) | 0.273 / 13.772 мс; late-тики — паузы клиента |

Смоук 32c.1: живой `step30-light` на нашем сервере с включённым пересчётом
(`2026-12-01_step30-light-ours-step32c-r1`) даёт те же 7 точек, что ванильный
эталон 30a.3 (`step30-live-r2/light-vanilla`): допуск 0, 0 расхождений.

Выводы:

- Серверный пересчёт работает: вход позже и перезапуск видят 14/13/11 в чанке
  источника (в 32b было 0/0/0/0).
- Одна правка стоит до ~0.9 мс синхронно (в фазе `apply`); при лимите 4096
  очередь тика пуста, `light_us=0`. Малый лимит (512) даёт шаг 0.3–0.4 мс за
  тик и ту же картинку — перенос остатка работает.
- `light_update` не шлётся (32c.3 отложен): для живой картинки клиент считает
  сам (32b), а вход позже читает массивы чанка. Byte-parity потребует стадии 3.
- Стартовая цена — ~2.7 мс на чанк с диффом и растёт с числом изменённых
  чанков: это цена варианта B (свет не пишется в `.mrchunk`).
- **Не сделано:** побайтное сравнение массива одной секции с ванильным
  `light_update` (49) не выполнялось; сверка шла по живым значениям
  (14/13/11/7 и 0/11/9/5) и юнит-тестам `net::light`.

### 33b: межчанковый block light — BFS через границы, живой S27a на допуск 0

Код (`crates/net/src/light.rs`, `crates/net/src/store.rs`; решение —
`docs/DECISIONS.md`, «Шаг 33b»):

- `LightJob` больше не владеет одним чанком: `Arc<ReadyChunks>` (базовый
  снимок) + `HashMap<(i32,i32), LevelChunkWithLight>` (рабочий набор). `Pos`
  в мировых координатах; `neighbours` — шесть мировых соседей, поэтому BFS
  переходит четыре боковые границы чанка (вертикальная граница уже была внутри
  чанка). Чтение нетронутого соседа идёт из снимка, первая запись клонирует
  его в рабочий набор.
- Публикация заменяет `Arc` каждого затронутого чанка (`ReadyChunks::with_chunk`);
  остальные чанки остаются теми же указателями.
- `set_block` перед правкой доделывает **все** отложенные задания
  (`flush_pending_light`), поэтому рабочий набор не читает устаревший сосед.
- Старт: все чанки с сохранённым диффом засеваются в **одно** задание
  (обнуление + эмиттеры), затем один BFS растёт и в соседей без диффа — это
  закрывает `d8` после перезапуска. Ограничение (долг): свет, который
  *исчезает* из-за сломанного у границы блока, в чужих чанках без диффа при
  старте не убирается.
- Край готовой зоны (соседнего чанка нет в снимке) не пересекается: счётчик
  `LightStats.edges` (в логе `edges`). В этом прогоне `edges=0`, потому что
  весь нужный квадрат загружен; непересечение края проверяет юнит-тест.

Юнит-тесты `net::light` (22 всего, новые в 33b): граница по x и по z, угол
четырёх чанков, непрозрачная оболочка, два источника (максимум, не сумма),
источник на границе и его ломание, край зоны помечен, старт с сохранённым
диффом зажигает соседний чанк без диффа. Живой сценарий
`scenarios/s27a-light.json` расширен точками `bx` (`x=176`, чанк `(11,-3)`),
`bz` (`z=-32`, чанк `(10,-2)`) и `corner` (`x=176,z=-32`, чанк `(11,-2)`);
плита расширена до `z=-32`.

Живой прогон: ваниль `2026-12-01_s27a-vanilla-step33b-r2` — все проверки PASS;
наш `2026-12-01_s27a-ours-step33b-release-r2` (release, `light_recalc=true`,
`light_update=0` в 4 трейсах) — все проверки PASS. Блок-свет, A=B, **допуск 0**:

| шаг | ваниль | наш |
|---|---|---|
| до источника | `0 0 0 0 0 0 0` | `0 0 0 0 0 0 0` |
| светокамень поставлен | `14 13 11 7 9 7 1` | `14 13 11 7 9 7 1` |
| +1 с | `14 13 11 7 9 7 1` | `14 13 11 7 9 7 1` |
| светокамень сломан | `0 0 0 0 0 0 0` | `0 0 0 0 0 0 0` |
| поставлен снова | `14 13 11 7 9 7 1` | `14 13 11 7 9 7 1` |
| непрозрачный в `d1` | `0 11 9 5 7 7 1` | `0 11 9 5 7 7 1` |
| непрозрачный сломан | `14 13 11 7 9 7 1` | `14 13 11 7 9 7 1` |
| B вошёл позже | `14 13 11 7 9 7 1` | `14 13 11 7 9 7 1` |
| после перезапуска (A) | — | `14 13 11 7 9 7 1` |

Столбцы: `d1 d2 d4 d8 bx bz corner`. `bx=9`, `bz=7`, `corner=1` — ровно
`15 − L1(источник, точка)` через границу; в 32c `d8` был `0` в строках позднего
входа и перезапуска. Теперь совпадают все строки, включая `d8`, и наш
перезапуск. `sky` в этом сценарии всегда `15` (открытое небо), кроме клетки
самого непрозрачного блока (`0`).

Замеры (release; `light_budget_cells=4096`):

| что | значение |
|---|---|
| генерация 1: пересчётов / клеток / изменений | 307 / 9 993 / 11 181 |
| генерация 1: сумма времени света | 13.4 мс (включая 300 клеток плиты геометрии) |
| очередь в тиках | `pending=0`; шагов в тике нет (`light_us` 0–1 в warn-тиках) |
| старт генерации 2: 1 чанк с диффом | 4 419 клеток, 5 330 изменений, 6.55 мс |
| край зоны (`edges`) | 0 (весь квадрат загружен) |

Две правки сценария по ходу (обе — багфикс теста, не сервера):
замена удержания `attack` 250 мс на один тап 100 мс (удержание достигало
5-тикового кулдауна и на ванили иногда ломало базовый блок под поставленным,
из-за чего `glow2`/`opaque` были флаки) и удаление `fill ... air` из геометрии
(на ванили это no-op, но dev-геометрия применяется после сохранённого диффа на
рестарте и затирала восстановленный светокамень).

**Не сделано (информационно, по решению владельца):** побайтное сравнение
секции с ванильным `light_update` (49) не выполнялось; сверка идёт по живым
значениям, которые клиент берёт из присланных/сохранённых массивов. `light_update`
не шлётся (32c.3).

### 33c: sky light для позднего входа — данные, без реализации

Данные сняты тем же расширенным S27a (33b) плюс строка «roof kept: fresh B
under it»: непрозрачный камень ставят рядом с источником в `d1`
`(171,202,-40)`, затем B перезаходит, пока камень стоит. Ваниль
`2026-12-01_s27a-vanilla-step33c-r1`, наш
`2026-12-01_s27a-ours-step33c-release-r1` (release, `light_recalc=true`,
`light_update=0`). Небо `sky`, столбцы `d1 d2 d4 d8 bx bz corner`:

| шаг | ваниль sky | наш sky | вывод |
|---|---|---|---|
| непрозрачный поставлен в `d1` (A и B в игре) | `0 15 15 15 15 15 15` | `0 15 15 15 15 15 15` | живой клиент сам считает sky на `block_update` |
| непрозрачный сломан | `15 15 ...` | `15 15 ...` | обратно, тоже сам |
| **roof kept, свежий B** | **`0 15 ...`** | **`15 15 ...`** | свежий клиент доверяет массиву сервера |
| после перезапуска (A) | — | `15 15 ...` | то же на рестарте |

Блок-свет в этих же строках у нас уже верный: `0 11 9 5 7 7 1` (33b), потому
что сервер его пересчитывает. Расходится только sky.

Выводы (проверено):

- **Клиент сам пересчитывает sky на `block_update`.** Живущий A/B видят `d1=0`
  сразу после установки камня, хотя наш сервер не шлёт `light_update` и не
  трогает sky-массивы. Ломание возвращает `15`. Это случай 4 «ломание блока
  сверху открывает небо» на клетке самого блока.
- **Клиент НЕ пересчитывает sky при загрузке чанка.** Свежий B под тем же
  камнем видит `15` (в шаблоне чанка там воздух), а ваниль — `0`. Значит,
  серверный пересчёт sky нужен **для вошедших позже и после перезапуска**,
  ровно как block light (32b).
- Случай 3 из 32b («непрозрачный рядом с источником и его ломание») на блоке
  уже сходится с ванилью (33b); на небе он сходится только у живого клиента.

**Оценка стадии 2 (sky light).** Тот же каркас, что 33b, плюс:
высотная карта (`WORLD_SURFACE`/`MOTION_BLOCKING`) и её инкрементальное
обновление при `set_block`; разлив sky колонкой (источники — клетки, открытые
в небо, уровень 15) с удалением/добавлением; старт — вывод sky из блоков и
перестройка высотной карты (как block light сейчас); переиспользование
межчанкового `LightJob` 33b. Тесты: колонка (открыто, навес, яма, окно),
граница x/z, угол, рестарт, живой S27a под навесом на допуск 0. По объёму —
сопоставимо с 33b, примерно +30–50% из-за высотной карты и колонок; одна
стадия (следующий шаг), не отдельный M5.

**Не сделано:** реализация sky и запись sky-массивов; `light_recalc`
остаётся opt-in. Сырые строки — в `s27a-light.json` обоих прогонов.

### 33d: `light_recalc` в локальном `server.toml` — итоговые строки и ручная проверка

Локальный `server.toml` (не в git) получил три строки после `save_dir`:

```text
light_report = 'E:/MineRust-data/reports/lightprops.json'
light_recalc = true
light_budget_cells = 4096
```

`light_report` — фактический путь к отчёту из копии игры владельца
(`E:\MineRust-data\reports\lightprops.json`, 6 993 576 Б, 35 723 состояния).
Без отчёта `light_recalc = true` не стартует. Ручная проверка — в
`docs/HANDOFF.md`, «Ручная проверка block light»: точные координаты S27a,
`/tp` и предупреждение, что **sky light сервер ещё не пересчитывает**.

### 33e: `time/set/timemarker` — расшифровка узла (долг)

Ванильное дерево уровня 2 — `2026-11-18_s21-l2-vanilla-step25-r2`,
`mcproxy/proxy-conn-1.jsonl` (первый clientbound `minecraft:commands`).
Узел `time/set/timemarker` (`command_tree --dump`):

```text
16 00 0a "timemarker" 24 14 "minecraft:ask_server"
```

Расшифровка (флаги/поля — как у остальных узлов, `crates/protocol`):

| поле | значение |
|---|---|
| flags | `0x16` = argument (`0x02`) + executable (`0x04`) + suggestions (`0x10`), redirect нет |
| children | `0` |
| name | `timemarker` |
| parser | `0x24` = 36 = `minecraft:resource_location` (`reports/registries.json`, `command_argument_type`) |
| parser properties | нет (`resource_location` не несёт байтов свойств) |
| suggestions | `minecraft:ask_server` (строка 20 байт) |

`set` — литерал с **двумя** детьми (`time` и `timemarker`). `time` — тот же
байт-в-байт узел, что и у нас: `06 00 04 "time" 2b 00000000`
(`minecraft:time`, min 0), без провайдера. `timemarker` — второй аргумент,
принимает resource location и просит сервер дать подсказки
(`ask_server`); ваниль использует его для маркеров времени из датапаков,
которых в дереве нет литералами.

**Решение.** Узел не добавляем: `/time set ` уже совпадает с golden по
start/length и по списку ответа сервера (33a: `10/0`, четыре
`minecraft:day|midnight|night|noon`). Видимое расхождение — только
клиентский локальный список нашего клиента; это долг низкого приоритета
(`docs/PROGRESS.md`, «Шаг 33», вопрос владельцу). Связь `timemarker` с
четырьмя встроенными маркерами по трейсу **не установлена** (гипотеза:
встроенные маркеры отдаёт серверный `minecraft:time`, а `timemarker` —
датапак; код не копируем).

### 34a: sky light S27b — ванильный эталон, высотные карты и правила

Данные до кода стадии 2. Ванильный прогон
`E:\MineRust-data\autotests\2026-12-01_s27b-vanilla-step34a-r3` (далее
`van`), наш baseline до стадии 2 —
`2026-12-01_s27b-ours-step34a-r1` (далее `ours`). Сценарий —
`tools/testclient/scenarios/s27b-light.json` (57 geometry-команд, 45 проб,
шаги place/break, столы-stands для ломания). Допуск при сравнении — 0.

**Сцена.** Плоская каменная платформа `y=200` на `x=126..178`,
`z=-46..-28`; вокруг природный рельеф `~y=143..160`. Крыша A ставится в
`(133,202,-41)`, проба под ней — `a_center` в `(133,201,-41)`; камень
`persist stone` ставится в `(167,202,-46)` (проба `h_probe`).

**Ванильные sky-значения (эталон, `light step`).**

| точка | действие | ванильный sky |
|---|---|---|
| `a_center`, `a_x1/x2/z1/z2` под крышей | после постановки камня в `(167,202,-46)` | `0` |
| `a_above` над крышей | то же | `15` |
| `b_*` в шахте | открытый столб | `15` |
| `c_open`, `c_1`, `c_2`, `c_4`, `c_6`, `c_8` | боковое отверстие, глубина 0/1/2/4/6/8 | `15,14,13,11,9,7` |
| вода над точкой | `y=201` (вода), `203`, `205` | `11`, `13`, `15` |
| стекло над точкой | `y=201`/`202` | `15`, `15` |
| листья над точкой | `y=201`/`202` | `13`, `14` |
| лёд над точкой | `y=201`/`202` | `13`, `14` |
| `e_pocket`, `e_step` | карман/ступень до правки | `0` |
| `f_x0..f_x6` | после ломания над склоном | `12,13,14,15,14,13,12` |
| `g_z0..g_z6` | после ломания по z | `12,13,14,15,14,13,12` |
| `h_probe` | до/после place камня в самой пробе | `15` / `0` |

Наш baseline (`ours`) на том же сценарии: почти везде `0` (устаревший
массив из NBT шаблона), `e_pocket/e_step/f_*/g_*` = `15` (небо не
пересчитывается после правок). `light_update` не шлётся ни разу
(`blockUpdate 8/6/0/0`), тогда как ваниль: `lightUpdate 226/29/16`.

**Высотные карты (`level_chunk_with_light`, `heightmaps`).**

- 3 записи; ванильный порядок id `4, 1, 5`, наш `4, 5, 1`. Имена:
  `4 = MOTION_BLOCKING`, `5 = MOTION_BLOCKING_NO_LEAVES`,
  `1 = WORLD_SURFACE`. Каждая — 37 `long`.
- Кодек: 9 бит на ячейку, 7 ячеек на `long`, LSB-first
  (`shift = index*bits`), `index = lx + 16*lz`; **не** как у блочного
  контейнера (`per_word = 64/bits` тоже, но порядок бит тот же LSB).
- Значение = `(top_y + 1) - min_y` = `top_y + 65` при `min_y = -64`.
  Проверено: платформа `y=200` → `265`, крыша `y=202` → `267`,
  верх воды `y=204` → `269`.
- Ваниль `conn-1/conn-2` записаны **до** применения console-geometry
  (клиенты стартуют раньше), поэтому у них карты — шаблон; у позднего
  `conn-3` после правок — обновлённые (`265/267/269`).
- **Сделано в 34c.3:** `net::heightmap` пересчитывает три ячейки колонки
  правки прямо в payload (`recompute_column`), а сохранённый дифф при
  рестарте пересчитывает колонки своих клеток (`recompute_cells`, зовётся
  из `server::template`). Значения проверены юнит-тестами:
  платформа `265`, крыша `267`, верх воды `269`, листья
  (`MOTION_BLOCKING_NO_LEAVES` пропускает их). `MOTION_BLOCKING` считается
  как «непустая коллизия ИЛИ жидкость», `WORLD_SURFACE` — «не воздух».

**Хранение света (34c.4).** `.mrchunk` v2 несёт, кроме блочных клеток,
рассчитанные 24-секционные массивы block и sky light (Шаг 34b). Файл
пишется, если есть клетки **или** свет отличается от массивов шаблона;
поэтому сосед без блочного диффа, в который зашёл свет, тоже сохраняется.
При старте массивы ставятся в payload без пересчёта (`with_light`
пропускает загруженные v2-чанки). Документ v1 читается, пересчитывается
общим джобом 33b и помечается грязным — ближайший автосейв переписывает
его как v2. Тесты: `a_saved_v2_light_is_not_recalculated`,
`a_light_only_neighbour_is_saved`, `a_saved_v1_diff_is_relit_and_marked_for_its_v2_rewrite`,
round-trip `light_and_its_neighbour_survive_a_restart_without_a_relight`,
процессный `kill_after_a_completed_autosave_keeps_the_diff` (v2-документ
переживает жёсткое завершение).

**Правила света из ДАННЫХ (`E:\MineRust-data\reports\lightprops.json`,
35 723 состояния).** Ровно 4 комбинации `(emission, dampening,
permeable, propagatesSky)`; во всём отчёте
`propagatesSky == (dampening == 0)`. Единственное исключение —
`tinted_glass` (`propagatesSky=false`, `dampening=15`).

| условие (состояние) | sky | block |
|---|---|---|
| `air`, `dampening=0` | вниз 15→15; в сторону/вверх `−1` | 0 |
| `dampening=0`, `propagatesSky=true` (стекло, факелы, растения) | вниз 15→15; в сторону/вверх `−1` | 0 |
| `dampening=1..14` (листья `1`, вода `1`, лёд `1`) | шаг `−max(1, dampening)`; исключение — 15 **вниз** в `propagatesSky=true` | так же |
| `dampening=15`, `propagatesSky=false` (камень, tinted_glass) | `0` | `0` |
| `emission>0` | не влияет на sky | старт `emission` |

Шаг света в ванильном движке — `−max(1, dampening)` для всех направлений
(это же правило теперь и у блока, 34c.2), кроме одного: sky-уровень 15,
идущий **вниз** в состояние с `propagatesSky=true`, не теряет ничего — так
открытый столб остаётся 15 на любой глубине. Под листьями/водой уровень
становится 14 и дальше убывает на 1 за клетку; это и даёт S27b
`13/14` под листьями, `11/13/15` в воде и `14,13,11,9,7` в боковом
проходе. `PropagatesSky` парсится в
`crates/data/src/light.rs` с 34c.1 (без него — правило отчёта
`dampening == 0`).

**Границы и маски.** Ванильные значения выше сняты на `y=201..205` в
одном чанке; межчанковые границы (`x/z = 16`) на эталоне дают те же
правила, что 33b для блока (BFS через 4 боковые границы). `sky_mask`
(`empty_sky`) и `empty_block` формируются из итоговых nibble-массивов:
секция с ненулевым sky идёт в маску, пустая — в `empty_sky` (как 28a).
После правки под крышей у ванили меняется только sky, block остаётся
прежним; после ломания крыши — наоборот растёт sky.

**Ошибки сценария, не сервера.** `restart-h` читался раннером по
`150 202 -46` вместо `167 202 -46` (поставленный камень «не пережил
рестарт») — исправлено в `run-scenario.ps1`; сохранённые диффы при этом
верны (4 файла: `10.-3`, `9.-3`, `8.-3`, `10.-2`).

### 34c: sky light стадии 2 — BFS, высотные карты, `.mrchunk` v2, живой S27b

Реализация к подпунктам 34c.1–34c.6. Код: `crates/net/src/light.rs`
(`sky_light_nibble`, `set_sky_light_nibble`, `LightJob::seed_edit`,
`step_remove_sky`, `step_add_sky`, `ChunkLight`), `crates/net/src/store.rs`
(`ChunkStore::sky_light`, `record_light`, `light_for_save`),
`crates/net/src/heightmap.rs`, `crates/server/src/template.rs`,
`crates/worldsave/src/format.rs`.

**Правило вертикали.** Шаг `−max(1, dampening)` во все стороны; исключение —
sky-уровень 15, идущий **вниз** в состояние с `propagatesSky=true`, не теряет
ничего. Старт колонки сверху `y=319`: `15 − dampening` для проницаемых,
`15` для `propagatesSky`. Удаление (крыша) чистит клетку прямо снизу при
равном уровне, иначе столб под ней остался бы 15. Всё — из
`lightprops.json`, без чисел из памяти.

**Маски секций.** Секция, которой нет ни в `sky_mask`, ни в `empty_sky_mask`,
читается как **открытое небо** (15), а не 0; `empty_sky` — 0. Это важно для
шаблона: в NBT верхние секции часто отсутствуют, а не лежат нулями.
Материализация такой секции заполняет оба ниббла упакованным байтом
`level * 0x11` (тест `a_roof_plane_keeps_the_cell_above_it_open`); ошибка
«сырой уровень в оба ниббла» давала `a_above=14` в прогоне r2 — см.
`problems.md`.

**Высотные карты.** `recompute_column` в `set_block` пересчитывает три
колонки payload (id `1/4/5`, 9 бит, 7/лонг, `index = lx + 16*lz`,
`top_y + 65`); `recompute_cells` делает то же для клеток сохранённого диффа
при старте. Юнит-тесты: платформа `265`, крыша `267`, вода `269`, листья
пропускаются только `MOTION_BLOCKING_NO_LEAVES`.

**Сохранение.** `.mrchunk` v2 (`MRSV`, ver 2) несёт блочные клетки и два
24-секционных массива света; флаги секций `0/1/2` (нули / `0xFF` / сырые
2048 Б). v1 читается и после ближайшего автосейва переписывается как v2.
Файл пишется при блочном диффе **или** отличии света от шаблона, поэтому
сосед без клеток, в который зашёл свет, тоже сохраняется; `with_light` при
старте пересчитывает только v1. Тесты round-trip, битого CRC, жёсткого
`kill` и «v1 → v2 с теми же блоками».

**Живой S27b (34c.5).** Прогон
`2026-12-01_s27b-ours-step34c-r4`, release, два клиента, допуск 0: все 16
проверок PASS, 45 проб, 8 сравнимых шагов совпали с ванильным эталоном
`2026-12-01_s27b-vanilla-step34a-r3` побитово.

| шаг | действие | ванильный sky | наш sky |
|---|---|---|---|
| before | закрытая фикстура | `a_center=0`, `a_above=15`, шахта `15`, проход `15,14,13,11,9,7` | то же |
| before | вода/стекло/листья/лёд | `11/13/15`, `15/15`, `13/14`, `13/14` | то же |
| before | склон/границы, до правок | `e/f/g=0`, `f_out/g_out=15` | то же |
| place persist stone | камень в пробу `h_probe` | `15 → 0` | `15 → 0` |
| break roof A | крыша `(133,202,-41)` | `a_center 0 → 15` | то же |
| break side roof C | боковая крыша | `c_4/c_6/c_8: 11/9/7 → 14/14/12` | то же |
| break slope E | склон | `e_pocket/e_step: 0/0 → 15/15` | то же |
| break x border F | граница `+x` | `f_x0..f_x6 = 12,13,14,15,14,13,12` | то же |
| break z border G | граница `+z` | `g_z0..g_z6 = 12,13,14,15,14,13,12` | то же |
| late join B | второй клиент после правок | все пробы как у A | то же |
| restart | только наш шаг | — | dev-геометрия применяется снова, фикстура снова закрыта (`a_center=0`, `a_above=15`); сохранённый камень пережил рестарт |

**Замеры (34c.6).** 2670 тиков, 1449 клеток dev-геометрии:
`relights=1453 cells=2012023 us=1598793` → 1.26 клеток/мкс (0.79 мкс/клетка),
1.10 мс на джоб; медиана `.mrchunk` v2 — 22.6 КБ (цель 20 КБ пробита на
13 %, RLE — долг); tick duration p50/p99/max `0.034/1.284/25.252` мс;
store-side вход второго клиента `120.21` мс. Полностью —
`docs/DECISIONS.md` «Шаг 34c.6».

### 34d: `light_recalc` по умолчанию, без отчёта — один warn

`ServerConfig::light_recalc` теперь `true` по умолчанию
(`default_light_recalc`, serde). `light_report` остаётся необязательным:
если пересчёт включён, а отчёта нет, `load_light` пишет **один** `warn`
(«light_report is not set: chunk light arrays stay as the template stored
them») и возвращает `None` — старт не отказывает. `light_recalc = false`
возвращает прежнее поведение (массивы шаблона, клиент сам пересчитывает
block light на `block_update`). Тесты: `light_recalc_is_on_by_default_and_the_budget_has_a_default`,
`light_recalc_accepts_a_missing_report_and_still_refuses_a_zero_budget`,
`recalc_without_a_report_warns_once_and_keeps_the_template_light`,
`recalc_off_reads_no_report`. `server.example.toml` и README обновлены;
локальный `server.toml` не в git. Итоговая строка остановки теперь
`light totals` (раньше `block light totals`): она включает sky.

### 34e: где уходит время тика (анализ, без правок)

Живой прогон `2026-12-01_s27b-ours-step34c-r4` (release, два клиента). На 181
позднем тике `late_ms` почти совпадает с задержкой пробуждения
(`late_ms` p50 87.0 мс против `wake_late_ms` 86.1 мс): время уходит на то, что
поток просыпается позже дедлайна, а не на работу. Вся работа тика p50 —
28 мкс, p99 — 10.5 мс (одна планировочная вспышка: `sched_us` 10 515 мкс),
свет — максимум 213 мкс, применение блоков — 11 мкс. Drift 706.861 мс за
2670 тиков (0.53 %), late 181/2670 — следствие двух Java-клиентов на машине
(для сравнения, 32c r1 без правок света: drift 0.671 мс, late 21/2302).
Правок в свете или в длительности тика не требуется; таблица фаз —
`docs/DECISIONS.md` «Шаг 34e».

### 31b: `spawn-protection` — причина первых шести FAIL S17

Мировой спавн шаблона — `(96,145,-32)`. Первые шесть клеток S17
(`x=80,86,92,98,104,110`, `z=-20/-21`) лежат в квадрате 16 блоков, седьмая
(`x=116`) — уже нет; ванильный сервер при `spawn-protection=16` молча отбивал
именно их. Проверка: `spawn-protection=0` → ванильный прогон 104/104 без
ошибок, эталон записан (`8709…ee6`). Значение входит в хеш golden-профиля
(`tools/testclient/golden.ps1`), поэтому профиль меняется вместе с ним.
Гипотеза подтверждена; ванильный эталон S17 пересоздан.

## Общие ограничения серверной части (обновлено 18.11.2026)

- **Путь изменения блока есть, и с Шага 22b он сохраняется.** Шаг 13a добавил
  `net::store::ChunkStore` (снимок провода + `BlockStates`), шаг 13b —
  `set_block` из `player_action`: изменённый чанк пересобирается, остальные
  чанки остаются теми же `Arc`. Шаг 22b добавил диффы на чанк в
  `<save_dir>/chunks/*.mrchunk` и автосейв; Шаг 34c.4 — рассчитанный свет в
  `.mrchunk` v2, Шаг 35 — RLE секций света (v2.1, флаг `3`, медиана S27b
  22.6 → 4.9 КБ; `docs/WORLD-SAVE.md` §11/§13).
- **Кеш чанков — `Arc<ChunkStore>` с инвалидацией по чанку.** Снимок
  `ReadyChunks` публикуется через один `RwLock<Arc<..>>`; вход (и каждая
  под-порция) берёт `snapshot()`, поэтому вошедший позже видит изменённый блок
  (`crates/net/src/store.rs`, `docs/DECISIONS.md` «Шаг 13a/13b»).
- **Движок света — block + sky с межчанковым распространением** (`ChunkStore`,
  BFS через рабочий набор чанков 33b, пересчёт при правке и старте, Шаг 34).
  `light_recalc` по умолчанию `true` (34d); без `light_report` — один warn.
  `light_update` (49) по-прежнему не шлётся (решение владельца).
- **Имена gamerule 26.3:** `immediate_respawn`, `random_tick_speed`,
  `spawn_mobs`, `advance_time`, `advance_weather`. Старые имена
  (`doImmediateRespawn`, `randomTickSpeed`, `doMobSpawning`, `doDaylightCycle`,
  `doWeatherCycle`) отвергаются сервером (опыт 36.0.1; `docs/TESTING.md` §3.7).
- **`blocks.json` не содержит твёрдости:** полей `hardness`/`resistance` в отчёте
  нет (1286 состояний, только `id`/`property`/`states`). Источник твёрдости —
  отдельный `reports/hardness.json` от команды `hardness` тест-клиента (16a.1),
  который сервер читает настройкой `hardness_report` (без неё таймер копания
  выключен и сервер доверяет клиенту). Полнота формулы времени копания — по
  данным 16a.2 (`docs/BLOCK-BREAKING.md`).
- **Реестр блоков:** `E:\MineRust-data\reports\registries.json` (реестр
  `minecraft:block`, имя → protocol_id).
- **Планируемый этап:** `ARCHITECTURE.md` — M5 «блоки + свет (+ чат/команды)».

## Журнал изменений

- **18.11.2026, шаг 24.** Творческий инвентарь и постановка блоков: меню
  креатива → `set_creative_mode_slot` (57) без ответа; окно `0` на 46 слотов
  (`container_set_content` 18 + `set_held_slot` 107 в join); клавиши/колесо —
  `set_carried_item` (54); `pick_item_from_block` → `container_set_slot` 20 +
  `set_held_slot`; `use_item_on` (66) с целью «кликнутая заменяемая клетка или
  клик + нормаль», пределом 4.5/5.0 и ответом автору (клик, предсказанный
  сосед, цель) + ack, наблюдателю один `block_update`; `Inventory` в
  playerdata. Живой S17 на нашем сервере побайтно равен ванили на 12
  положительных кейсах, S18 — блоки переживают graceful stop и рестарт. Найден
  разрыв join: клиент берёт креативный предел из `update_attributes` **своего**
  игрока — теперь пакет идёт 8-м, сразу после `Set Health`. Детали —
  `docs/PROGRESS.md` «Шаг 24», `docs/BLOCK-PLACING.md` §9.

- **17.11.2026, шаг 21.0 (перепроверка S15).** Ваниль проверена в четырёх
  условиях. V1 (один ник, старый уже в игре) — выброшен старый
  play-`disconnect` с `multiplayer.disconnect.duplicate_login` (три
  прогона). V2 (`Alice`/`alice`) — регистр даёт разные offline UUID, оба
  остаются. V3 (`online-mode=true`) — не проверялось, нужны учётные
  записи. V4 (два соединения подряд) — позднее соединение получило тот же
  play-`disconnect` до своего play-логина, первое осталось. Отдельного
  ключа «имя занято» нет. Наш сервер совпал в V1/V2 (живые прогоны,
  0 failed); в V4 оба успевают войти в play, затем старый закрывается без
  пакета `disconnect` (клиент видит общий `Disconnected`) — расхождение
  записано, решение за владельцем. Код сервера не менялся. Детали —
  `docs/PLAYERDATA.md` §13.1, §14.1–14.2.

- **17.11.2026, шаги 20a–20c.** 20a: повторный вход с тем же ником
  выкидывает старое соединение play-`disconnect` с
  `{"translate":"multiplayer.disconnect.duplicate_login"}` (байты сняты с
  ванильного S15 `2026-11-17_s15-vanilla-r2`, совпали побайтно); старый
  снимок сохраняется перед удалением. `save_dir` получает маркер
`minerust-save.json` (version 2; v1 мигрирует без потери) в пустом каталоге, непустой без маркера —
  `warn`; после `rename` — `fsync` каталога на Unix (Windows no-op).
  Автосейв 6000 оставлен, online-режим отложен. Живой S15 на нашем сервере
  `2026-11-17_s15-ours-r1` — 0 failed. Детали — `docs/PLAYERDATA.md`
  §13–14. 20b: разбор C2/C4/C5/C6 (таблица классов выше) — реальные
  расхождения: нет `entity_position_sync` (14 пакетов), head yaw в C4
  отстаёт на полшага, состав движения, формат модификатора креатива
  (строка, не UUID); правку сервера не делали. 20c: план сохранения мира —
  `docs/WORLD-SAVE.md`; реализовано в Шаге 22b (разделы 22/§11–12).

- **17.11.2026, шаг 19c (риски playerdata, анализ).** В `docs/PLAYERDATA.md` §13:
  два соединения с одним именем (общий файл, «последний записал — победил»),
  окно потерь между автосейвами (default 6000 тиков ≈ 5 мин; запись
  атомарная, `fsync` каталога нет), смена `save_dir` (миграции нет, чужой
  каталог не детектируется), offline/online UUID и судьба offline-файлов.
  Пять вопросов владельцу (§13.5); код не менялся.

- **17.11.2026, шаг 19b (parity-тест (в)).** `entity_stream_parity` теперь
  сравнивает `update_attributes` как набор: `normalized()` сортирует записи по
  `(key, base bits, modifiers)` — тот же критерий, что
  `UpdateAttributes::records_match` (`docs/DECISIONS.md`). C1 стал чистым;
  остаточные расхождения — поведение ванили, а не порядок записей: C2/C4
  (`entity_position_sync`, порядок `rotate_head`/`move_entity_pos*`, байты
  углов) и C5/C6 (нет одного `entity_position_sync` перед
  `update_attributes`). Модификаторы креатива в C6 из-за сдвига пока не
  сравнивались. Минимальную правку сервера не делали — нужно решение
  владельца.

- **17.11.2026, шаг 19a (живая проверка playerdata).** S13
  (`2026-11-17_s13-live-r7`, release-сервер + mcproxy + Fabric-клиент):
  движение и поворот (yaw 27, pitch 9) сохраняются автосейвом и на выходе,
  повторный вход телепортирует в сохранённую позу (dxz 0), B видит A в ней
  (`add_entity`), `force_gamemode=true` берёт режим конфига, битый файл →
  спавн + `warn`, шаблон и `vanilla\world` неизменны (SHA-256). Отдельные
  прогоны: `s13-stop` (закрытие консоли → flush, dxz 0) и `s13-gamemode`
  (`force_gamemode=false`: в файле 2 → клиент вошёл в adventure). По ходу
  исправлены имя файла (байты UUID по порядку) и потеря rotation-only пакета;
  в сервер добавлена строка `autosave queued` (тик только снимает снапшот и
  кладёт его в очередь, `save_us` 19/23 мкс). Итоги —
  `docs/PLAYERDATA.md` §12.

- **17.11.2026, шаг 18a (playerdata).** Новый крейт `crates/playerdata`:
  ванильный gzip-NBT `players/data/<uuid>.dat`, обновление известных полей с
  сохранением незнакомых тегов, атомарная запись `.tmp` + `sync_all` +
  `rename`, защита пути от шаблона v3 и `vanilla_server_dir`, очередь и
  отдельный поток записи (тик делает только снимок). `GameConfig`/
  `GameHandle` получили `PlayerdataRuntime`; вход читает файл через
  `spawn_blocking` и шлёт `player_position` с сохранённой позой и `set_health`
  (106) с health/food/saturation (S7-порядок); `ToGame::Quit`, автосейв
  (`autosave_interval_ticks`, default 6000) и финальный `save_all` на
  остановке пишут снапшоты. Конфиг: `save_dir`, `force_gamemode` (default
  true), `autosave_interval_ticks`. Без `save_dir` сохранение выключено
  (`warn`). Тесты: 13 в `playerdata`, 10 новых в `net` (entry, режим,
  `set_health` в join), 3 на снапшот/quit/автосейв; `--test join`/`--test
  status` читают `Set Health`. Живой S13 закрыт в шаге 19a (0 failed, r7);
  смерть/респавн, inventory и online-UUID — вне шага. Решения —
  `docs/DECISIONS.md` «Шаг 18a», детали — `docs/PLAYERDATA.md` §11–12.

- **17.11.2026, шаг 18.0 (хвосты 17).** 18.0.1: `dig_tolerance_ticks` по
  умолчанию `None` (сервер доверяет finish клиента; `Some(n)` остаётся
  настройкой, временное решение по данным одного стенда); стадии трещин у
  наблюдателей не меняются. 18.0.2: гипотеза «порог ~70 % прогресса»
  опровергнута, diagnostic `digpacket` расширен полями режима игры, предмета
  в руке и клиентской скорости копания; живого прогона пар
  принят/отклонён не было — **не установлено**. 18.0.3: аномалия последней
  стадии в `digpacket`-трейсах — факт ванильного трейса, наш сервер не
  затронут (`dig::stage` от свежего `DigState`, 0..13). Разбор —
  `docs/BLOCK-BREAKING.md` §1.11–1.12/§6.9.

- **17.11.2026, шаг 18 (мгновенное ломание и водные блоки).** По ванильному
  S14-прогону (`2026-11-17_s14-vanilla`, сценарий
  `tools/testclient/scenarios/s14-instantbreak.json`) и живому ours
  `2026-11-17_s14-ours-r3` (0 failed): мгновенный блок (`hardness = 0`)
  ломается **на start** (клиент шлёт только `0x00`), замена — вода (`state 89`)
  для waterlogged-блоков и водных растений, иначе воздух; каскад
  `tall_seagrass` (обе половины) и `kelp`/`kelp_plant` (весь столбец выше);
  `2001` прицельного блока — всем, кроме копающего, каскадной части — всем
  (включая копающего). Новый модуль `crates/net/src/game/break_block.rs`;
  `block_action::start` ломает мгновенный блок; байтовые тесты S14 в
  `crates/protocol`; таблица правил — `docs/BLOCK-BREAKING.md` §1.12/§4.3.4.
  Долг: `section_blocks_update`, прочие двойные растения, `kelp_plant`→`kelp`
  на дне столбца.

- **17.11.2026, шаг 16a.3.** Таймер копания на сервере. `block_destruction`
  (id 5) реализован и проверен побайтно; `DigState` у игрока (одно копание);
  тик после `scheduler.tick` наращивает `progress` в **f32** (иначе шесть
  шагов `1/6` не дают traced-стадию 10) и рассылает наблюдателям изменившиеся
  стадии `floor(progress·10)` без клиппинга; `0xFF` — сброс на abort, успешном
  finish (до `level_event`/`block_update`) и выходе игрока; копающему стадии не
  шлются. Finish проверяется по времени: `progress + t·step >= 1.0`,
  `t = GameConfig.dig_tolerance_ticks = Some(3)` (мягкий допуск §6 п.8,
  гипотеза), `None` — без проверки; отказ возвращает реальное состояние
  копающему. `hardness = 0` мгновенно, `< 0` неломаемо, без отчёта — прежнее
  доверие клиенту; creative не затронут. 18 тестов `block_action`.

- **17.11.2026, шаг 16a.2 (закрыт).** Шкала твёрдости подтверждена экспортом:
  `reports/hardness.json` (35723 состояния, 116 несокрушимых, 2863 с
  `hardness = 0`, `handSpeed = 1.0`). Листва 0.2 → 6 тиков, dirt 0.5 → 15,
  dark_oak_log 2.0 → 60 — `T = 30·hardness/speed` совпадает точно; grass 0.6
  даёт по формуле 18, а в трейсах 16 — расхождение 2 тика, закрытое оракулом
  16a.4 (сдвиг доставки первого пакета, §1.8).
  Первый экспорт дал `handSpeed = 0.2` (клиент падал после входа, игра делит
  скорость на 5 в воздухе); команда теперь отказывается работать не на земле.
  Допуск проверки времени (вопрос 16a.3) выбран мягкий: «не раньше чем за
  3 тика до T», помечается гипотезой.

- **16.11.2026, шаг 16a.1.** Твёрдость как данные: команда `hardness` тест-клиента
  пишет `reports/hardness.json` (`BlockState.getDestroySpeed` + `Player.getDestroySpeed`
  пустой рукой) только через публичный API; `crates/data::BlockHardness` парсит
  его; сервер читает настройкой `hardness_report` — без неё таймер копания
  выключен (`GameConfig.hardness = None`, `warn`). Заготовка под трещины (16a).

- **16.11.2026, шаг 16.0.** Подготовка к трещинам. 16.0a: `collision.json`,
  `reports/` и `E:\MineRust-data` не в индексе; сервер без `collision_report`
  работает (правило ползания выключено, `warn`), загрузка коллизий вынесена в
  `load_collisions` + тест. 16.0b: `entity_stream_parity --ignored` — красный
  диагностический, 286 расхождений по номеру пакета (корень — нет
  `entity_position_sync` о самом игроке и темп `rotate_head`/`move_entity_*`).
  16.0c: готовые dev_geometry-сцены `tools/testclient/geometry/` (pond / crawl /
  waterlogged) с README, по умолчанию выключены. 16.0d: долги плавания/ползания
  сведены в таблицу выше.

- **16.11.2026, шаг 15.** Закрытие плавания. п.1: sprint ведётся от
  `player_command` (не от бита `player_input` 0x40), метрика перешла на 50 мс-тики
  — точно 4605/4633 (99.4 %), в пределах ±1 тика 4629/4633. п.2: dev-параметр
  `dev_geometry` (команды `/setblock`/`/fill` в in-memory store, мир на диске не
  пишется). п.3: сетка G1..G6 прогнана на нашем сервере (`s10-ours-r1`, 16/16) и
  сверена с ванилью тем же кодом — 732/742 (98.7 %). п.4: 10 расхождений —
  только G4-wl; причины доказаны разбором Anvil-мира (обновление жидкости у
  slab-bottom; отсутствие модели коллизий у забора), гипотез нет, полный разбор
  — §2.2 `docs/SWIMMING.md`. п.5: **ползание** — поза форсируется по свободному
  месту над текущей позицией (`< 1.5` crawl, `1.5..1.8` crouch, `>= 1.8` входная);
  данные о формах блоков добавлены новым `reports/collision.json` (тест-клиент
  командой `shapes`), сервер читает его как `collision_report`; oracle по S11 r2 —
  112/112, live `s11-ours-r1` — 94/94 против ванильного r2. п.6 (долг, не
  делали): воздух, утопление, звук всплесков, подводность глаз. Ручной сценарий
  ползания под низким потолком проверен (S11).

- **16.11.2026, шаг 14e.** Правило плавания (поза/flags) выведено black-box из
  ванильного S10-прогона по 16 геометриям (`s10-vanilla-r3`, `docs/SWIMMING.md`
  §2.1): `swim = feet_in_water ∧ sprint`, `pose = swim?3 : sneak?5 : 0`. Вода у
  ног считается по **высоте поверхности жидкости** (`BlockStates::water_surface`,
  `ChunkStore::feet_in_water`), а не по имени блока, — waterlogged-блоки и водные
  растения различаются верно. Временный sprint-гейт 14e удалён. Oracle
  `swim_tests` — 50/68 точно и 66/68 (97.1 %) в пределах ±1 события, два
  остатка — транзиенты sprint-флага на телепорте. **Live S8 на нашем сервере**
  (`2026-11-16`, `s8-ours-14e`, `-OursSpawnOverride 106,41,-31`, 3/3 PASS):
  A в пруду, в покое B видит `STANDING`/`isSwimming=false`, при forward+sprint
  — `SWIMMING`/`isSwimming=true`. **Не реализованы/не установлены:** подводность
  глаз, ползание (туннели G7 дали только sneak).

- **16.11.2026, шаг 14d.** Плавание (поза/flags): сервер определяет water state
  у ног из общего `ChunkStore` (`crates/net/src/game/scheduler.rs`,
  `crates/data/src/blocks.rs`, `crates/net/src/store.rs`) и рассылает наблюдателям
  pose `3` (SWIMMING) + flags (`0x10`). Побайтные тесты
  `swimming_transitions_match_the_s8_metadata_bytes` и
  `traced_swimming_pose_is_three_and_exit_is_standing`. Dev-параметр
  `spawn_override` в `server.toml` (runner `-OursSpawnOverride`) ставит игрока
  над водой, не меняя шаблон v3 и файлы мира. Live S8 на нашем сервере
  (`2026-11-16_1420`, 2/2 PASS): A падает из воздуха в воду, B видит SWIMMING;
  байты B `01 00 00 10 06 14 03 ...`. Правка после live: проба у ног —
  `floor(y)`, не `floor(y − 0.1)` (иначе у пловца на дне берётся блок под ногами
  и swimming ложно `false`). Не реализованы воздух/урон, глаза, всплески, звуки.

- **16.11.2026, шаг 13c.** Записаны ванильные трейсы S8 (вода) и S9 (creative-
  ломание) автоматическими сценариями стенда. S8: поза SWIMMING (3), флаги
  `0x10`/`0x18`, air supply (index 1, 299→201, регенерация), `oxygen_bonus`
  при погружении; `water_movement_efficiency` не отправляется; звук входа/
  выхода из воды отсутствует. S9: creative = `player_action 0x00` на каждый
  блок → сразу `block_update` + ack (`0x03` не шлётся); наблюдателю —
  `level_event` 2001 (data = state id блока) + `swing_animation`;
  `block_destruction`/`sound` нет. Тап attack не даёт пакетов даже на ванили.
- **15.11.2026, шаг 13b.** Ломание блока в survival: разбор serverbound
  `player_action` (41) и серверное подтверждение по байтам S3. Финиш меняет
  блок в `ChunkStore`, `block_update` уходит всем (копающему тоже), затем
  `block_changed_ack` с эхом sequence. Отказ — гипотеза. Не реализованы:
  трещины (`block_destruction`), звук (`level_event`), предмет, свет.
- **15.11.2026, шаг 12.** Реестр заведён; статусы A/B/C подтверждены ручной
  проверкой владельца (два клиента, survival): углы при входе, присед, присед
  при входе к приседающему, спринт (с частицами), взмах в воздух и при ломании.
  D (плавание/ползание) и ломание блока — не реализованы.

- **Gamerule 26.3 (Шаг 37a):** раннер ставит правила через
  `Set-VanillaGamerule`, который читает значение обратно и падает при
  непринятии; старые имена (`randomTickSpeed` и др.) отвергаются.
- **Время мира (Шаг 37b, данные):** vanilla join шлёт `set_time` (31 Б,
  `game_time`, два часа `[(0,…),(1,…)]`), затем каждые 20 тиков `set_time` с
  0 часов (9 Б); погодного `game_event` при clear нет. **Реализовано:**
  `net::game::clock::WorldClock`, join `set_time` (2 часа, rate 1.0/0.0),
  периодика каждые 20 тиков, `/time set`, конфиг `advance_time`,
  `clock{game_time,day_time}` в `world.json` (S29 — 4/4 PASS).

## Ядро выживания: ванильные данные 26.3 (Шаг 40b)

Снято записывающими сценариями S30–S34 (полные таблицы —
`docs/STEP40-VANILLA-TRACES.md`; golden `E:\MineRust-data\golden\step40`).

- **ItemStack 26.3:** порядок полей — **count VarInt, item-id VarInt**, затем
  компоненты (`00 00` = нет). Подтверждено `set_creative_mode_slot`
  (`00 26 01 f4 07 00 00` = slot 38, count 1, diamond 1012). Компонент
  прочности — `minecraft:damage` (`/give item[minecraft:damage=N]`).
- **`container_click` (18 S→C):** window VarInt, state VarInt, slot i16 BE,
  button byte, mode VarInt, changed slots (i16+item), carried. Режимы: 0 PICKUP,
  1 QUICK_MOVE, 2 SWAP, 4 THROW, 6 PICKUP_ALL. `pickup_all` требует пустой слот
  под курсором и непустой курсор. `set_cursor_item`/`container_set_data` в этих
  путях не приходили — курсор ведёт клиент.
- **`player_action` (41 S→C):** action 0 start, 2 abort, 3 stop, 4 drop-all,
  5 drop-one; `packed position` 8 Б, face byte, sequence VarInt.
- **Копание:** рука на камне (hardness 1.5) 7.5 с; дерево 1.125; камень 0.5625;
  железо 0.375; алмаз 0.28125. Износ 1 за блок; `damage=58` при durability 59 →
  предмет ломается. Смена блока подтверждается `block_changed_ack`, финал —
  `level_event` (частицы/звук).
- **`set_health` (106 C→S... clientbound):** f32 health, VarInt food, f32
  saturation (`41a000001440a00000` = 20.0/20/5.0). Голод тратит saturation
  раньше food; еда — serverbound `use_item` (67).
- **Смерть/респавн:** дропы — `add_entity` типа `minecraft:item` (72);
  serverbound `client_command` (12) action 0 → clientbound `respawn` (84).
- **Режимы:** `game_event` (39) event 3, `f32` = ordinal (0 survival, 1 creative,
  2 adventure, 3 spectator); `player_abilities` (65) — flags u8, flySpeed f32,
  walkSpeed f32.
- **Debug World:** не размещены **два** состояния — `minecraft:air` (0) и
  `minecraft:cave_air` (18650); barrier (14380/14381) размещён как образцы.

## S3: инвентарь и клики — реализация (Шаг 41)

- **Модель:** окно 0, 46 слотов (0 результат, 1–4 сетка 2×2, 5–8 броня,
  9–35 основной, 36–44 хотбар, 45 offhand), `state_id`, серверный курсор.
  Владелец модели — игрок региона; пишет только тик-поток региона (без новых
  блокировок).
- **`container_click` (18):** `window VarInt`, `state VarInt`, `slot i16`,
  `button i8`, `mode VarInt`, карта изменённых слотов
  (`VarInt count` + `slot i16` + `HashedStack`), `HashedStack` курсора.
  **26.3 шлёт hashed-стеки, не ItemStack**: `optional(VarInt item, VarInt count,
  hashed patch)`; сервер восстанавливает только item+count и сверяет
  предсказание, компоненты в предсказании не разбираются (долг).
- **Режимы:** 0 PICKUP, 1 QUICK_MOVE, 2 SWAP, 3 CLONE (долг), 4 THROW
  (инвентарная часть; сущность — S1/S2), 5 QUICK_CRAFT (долг), 6 PICKUP_ALL.
- **Ответы:** предсказания клиента переносятся в `remote`; после клика
  сравниваются модель и `remote`. Изменение сетки 2×2 заставляет пересчитать
  результат и отправить **отдельный** `container_set_slot` слота 0 со следующим
  `state_id` (в трейсе — отдельный `container_set_slot` слота 0 после изменения
  сетки). Остальные расхождения — по слоту; больше половины окна —
  `container_set_content` (resync).
- **Крафт 2×2:** рецепты из `reports/recipes.json` (data-pack), теги
  (`#minecraft:planks`) разворачиваются в id; shaped (со сдвигом) и shapeless.
  Забор результата расходует по 1 из каждой непустой ячейки сетки; shift-клик
  крафтит, пока помещается (обратный скан 9..44 — планки в s31 попадают в 44).
- **`container_close` (19):** сетка возвращается в основной инвентарь/хотбар;
  остаток при полном инвентаре остаётся в сетке (долг: ваниль выбрасывает).
- **Playerdata:** по-прежнему сохраняется только хотбар и без компонентов —
  долг шага 41 (нужен компонентный NBT).
- **Сценарий:** `s36` (наш сервер): creative-фикстура через
  `set_creative_mode_slot`, `/gamemode survival` (op), затем клики s31; проверено
  состояние после каждого шага и ровно два `container_set_slot` слота 0
  (state 2 и 3).

## Сохранение инвентаря и `add_entity` (Шаг 42)

- **Player NBT `Inventory`:** хотбар `0..=8`, основной `9..=35`, броня
  `100..=103`, оффхенд `-106`; сетка крафта/результат не хранятся. `damage` →
  `components`, неизвестные сетевые компоненты → hex в
  `minerust_raw_components` (читаются обратно), неизвестные ключи старой записи
  сохраняются слиянием.
- **`add_entity` 26.3 (6 записей):** `id VarInt`, `UUID`, `type VarInt`,
  `x/y/z f64`, `velocity` (1 байт `0x00` при нуле, иначе 3×i16 BE),
  `pitch/yaw/head u8`, `data VarInt`. Движущиеся предметы (52/53 Б) отличаются
  от покоящихся (47/48 Б) ровно на 5 байт скорости. Значения velocity совпадают
  с `set_entity_motion` тех же id; масштаб i16 по записям не установлен
  (`unverified`, опыт 43c-б). Кодек исправлен, 6 побайтных образцов.


## Предмет: физика, пикап, слияние (шаг 49)

Модель снята с ванильного 26.3 (20 полос на серию, `/tick step 1` с
подтверждением gametime): трение/вода/коллизии, 4-тиковый ритм покоя, порог
остановки, слияние (порог 0.95–1.0, лимиты стаков, PD 32767), Age 6000,
лава (2 тика), окно с полным инвентарём (курсор дропается), пикап
(`take_item_entity` всем трекающим, только полный подбор), броски Q/Ctrl+Q/
движение/смерть. Точные таблицы — `docs/STEP40-VANILLA-TRACES.md` 7.1–7.11.
Формат скорости в `add_entity`/`set_entity_motion` пока **не определён**
(49b): 3×i16 и 15/14/13/10-битные упаковки отвергнуты по данным.
## 67d: пробелы AUDIT-1 (ломание блоков, 13.12.2026)

Источник правил — код ванили, прочитанный локально (`docs/audit/block-breaking.md`).
Проверено 13 правил, исправлено 4 расхождения (низкий тир, медные инструменты,
мгновенное копание при прогрессе ≥ 1, дроп только с верным инструментом).
Не реализовано (по ценности):
- события копания 2019/2020 наблюдателям (частицы и звук) — видно игроку;
- завершение по порогу 0.7 и отложенное разрушение до 1.0 — редкий край
  (ранний стоп, обрыв связи);
- зачарования, эффекты и атрибуты скорости (эффективность, спешка, усталость,
  скорость разрушения) — систем зачарований/зелий пока нет;
- вода (×0.2) и воздух (÷5) в темпе стадий — видно при плавании и в прыжке;
- спавн-защита и ограничения режима приключения — появятся вместе с режимами.
## 68d: пробелы AUDIT-2 (установка блоков, 13.12.2026)

Источник правил — код ванили локально (`docs/audit/block-placing.md`).
Проверено 17 правил, исправлено 2 расхождения (замена лавы, двойная плита).
Не реализовано (по ценности):
- двери и кровати двумя клетками (`setPlacedBy`) — ставится один блок;
- калитка забора: `in_wall`, сигнал соседа, парное открытие;
- `canSurvive`: факелы, знаки, черепа и другие блоки без опоры ставятся
  «в воздухе»;
- настенные варианты блоков (факел/знак по грани клика);
- форма заборов и стен по соседям — нужна система обновлений соседей
  (`SIMULATION-DESIGN.md` §1 п.1): архитектурное ограничение;
- звук установки (`(volume+1)/2`, `pitch·0.8`) — в трейсах отфильтрован.
## 69d: пробелы AUDIT-4 (предметы-сущности, 13.12.2026)

Источник правил — код ванили локально (`docs/audit/item-entities.md`).
Проверено 13 правил, исправлено 1 расхождение (sentinel `PickupDelay` 32767
больше не уменьшается). Не реализовано / расходится (все — `unverified` без
живого оракула):
- периодичность слияния: ваниль `tickCount % (двигался ? 2 : 40)`, у нас
  10 «полных физических» тиков;
- порог слияния: ваниль — бокс, раздутый на (0.5; 0; 0.5) (0.75 по x/z,
  0.25 по y), у нас — сфера радиусом 1.0;
- радиус подбора: ваниль — бокс игрока, раздутый на (1.0; 0.5; 1.0); у нас
  радиус 1.4 от центра (вертикальная граница шире);
- движение в жидкостях: вода ×0.99 с подъёмом 5e-4, лава ×0.95 (у нас только
  вода, коэффициент 0.9702); урон огня предметов (1 раз в 20 тиков) не сделан.
## 70d: пробелы AUDIT-5 (инвентарь и клики, 13.12.2026)

Источник правил — код ванили локально (`docs/audit/inventory-clicks.md`).
Проверено 12 правил, исправлено 3 расхождения (SWAP кнопкой 40 — вторая рука;
THROW при непустом курсоре игнорируется; зеркальные shaped-рецепты).
Не реализовано (по ценности):
- CLONE (творческий режим 3): копия стака на курсор — нужен флаг
  «бесконечные ресурсы» в модели инвентаря;
- QUICK_CRAFT (режимы 6..10): протяжка с распределением по слотам — нужен
  протокольный код режима и хранение протяжки между пакетами;
- NBT компонентов стека (зачарования и пр.) в файле игрока — долг 24d.
## 71d: пробелы AUDIT-3 (свет, 13.12.2026)

Источник правил — код ванили локально (`docs/audit/light.md`).
Проверено 10 правил, исправлений нет: все расхождения требуют новой
функциональности или живого оракула. Не реализовано:
- перекрытие грани формами (частичная непрозрачность ступеней, плит, оград) —
  нужны формы затенения состояний и их объединение по грани;
- `light_update` после правки блока (долг 32c.3) — изменённые секции не
  рассылаются;
- высотные карты пересчитываются при правках (34c.3, подтверждено оракулом 76);
- точный алгоритм неба («нижний источник» столбца и боковые источники) — нужен
  живой оракул на общем случае (навесы, пещеры).
Отдельно: мы пересчитываем свет на каждую правку (бюджет), а ваниль — только
при смене световых свойств; это лишняя работа, но безопаснее.
## 72d: пробелы AUDIT-6 (позы и движение, 13.12.2026)

Источник правил — код ванили локально (`docs/audit/poses-movement.md`).
Проверено 9 правил, исправлений нет. Не реализовано / расходится:
- дальность копания на сервере не проверяется (клиент не шлёт дальше; защита от
  модифицированного клиента — отдельное решение владельца);
- дальность сущности (3.0, творческий 3.5) и «дальность оружия» атаки (26.3) —
  атака/PvP не сделаны;
- проверка гипотезы 67.0 про `/tp`: доставка чанков **не** виновата (клиент
  видит камень под ногами, `loadedChunks=473`), но слой y=201 клиент читает
  воздухом при 256 кактусах на сервере — корень не найден, блокер оракула.
## 73d: пробелы AUDIT-7 (отслеживание сущностей, 13.12.2026)

Источник правил — код ванили локально (`docs/audit/entity-tracking.md`).
Проверено 11 правил, исправлено 1 расхождение (дальность трекинга предметов:
6 чанков = 96 блоков из реестра сущностей; раньше — гипотеза «как окно»).
Не реализовано / расходится:
- вертикальная граница дальности игроков (у нас горизонтальный круг);
- периодическая позиция: ваниль `tickCount % 60 == 0`, у нас каждые 20 тиков
  (по записям 7.4) — без живого оракула не меняем, `unverified`;
- порог поворота (упакованный угол ≥1) и `rotate_head` — появятся с мобами;
- дальность стрел (4 чанка) — стрел нет.
## 74d: пробелы AUDIT-8 (команды, чат, подсказки, 13.12.2026)

Источник правил — код ванили локально (`docs/audit/commands-chat.md`).
Проверено 13 правил, исправлений нет (все расхождения — новая функциональность).
Не реализовано / упрощено:
- тексты ошибок аргументов (`command.unknown.argument`,
  `command.expected.separator`, `command.exception`, `argument.resource.not_found`,
  `parsing.*`): у нас свои тексты для реализованных команд;
- уровни оператора 0..4 и требования по командам (сейчас один порог 2);
- `suggestions_type` (ask_server/available_sounds) и серверные подсказки;
- проверка подписей чата (пересылаем форму из записи S19, не валидируем) —
  решение владельца;
- полный набор ванильных команд — по шагам.
## 75d: пробелы AUDIT-9 (мир и часы, 13.12.2026)

Источник правил — код ванили локально (`docs/audit/world-clock.md`).
Проверено 13 правил, исправлений нет (расхождения — новые системы).
Не реализовано:
- погода: флаги/таймеры, диапазоны (дождь 12000..24000, пауза 12000..180000;
  гроза 3600..15600, пауза 12000..180000), уровни ±0.01 за тик с событием,
  затемнение неба на 3, молнии;
- высотные карты пересчитываются при правках (34c.3; оракул 76); `light_update` — отдельный долг;
- генерация чанков по требованию и граница мира (`world_border`, урон).
Архитектурное (осознанно): сохранение — по-чанковые диффы `.mrchunk` +
`world.json` против шаблона на чтение (DECISIONS 22b), а не запись ванильных
регионов; менять только решением владельца.
## 77d: пробелы D3 (обновления соседей и запланированные тики, 13.12.2026)

Источник правил — код ванили локально (`docs/audit/neighbor-updates.md`).
Проверено 8 правил, сделано: детерминированная очередь запланированных тиков
(`ScheduledTicks`, ключ `(due, позиция, вид)`, дедупликация, дренаж в тике,
4 юнит-теста). Не реализовано:
- обновления соседей (`updateNeighboursAt`, 6 направлений) и флаги записи
  (соседи/клиенты/известная форма/лимит каскада) — у нас `set_block` пишет и
  рассылает вручную;
- формы заборов/стен по соседям (ступени пересчитываются только при постановке);
- сериализация очереди запланированных тиков в сохранение.
