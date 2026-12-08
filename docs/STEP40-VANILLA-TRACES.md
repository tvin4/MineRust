# Шаг 40: ванильные трейсы ядра выживания (38d)

Шаг 40b. Записаны ванильные A/B-данные ядра выживания 26.3 **шестью темами**.
Код сервера ещё не писался (это следующий шаг, см. `docs/SURVIVAL-PLAN.md`);
здесь только наблюдения клиента и провода, снятые реальными клиентскими
путями через мод (`tools/testclient/mod`), а не собранными вручную пакетами.

## Как воспроизвести

```
powershell -File tools/testclient/run-scenario.ps1 -Target vanilla `
  -Scenarios s30,s31,s32,s33,s34 -RunDir <dir>
```

`run-all -Full` запускает то же одним шагом «survival vanilla traces s30-s34»
(до сценариев на нашем сервере). Записывающие сценарии:

| id | файл | тема |
|---|---|---|
| s30 | `scenarios/s30-drop-pickup.json` | 1+2: дроп при ломании, Q / Ctrl+Q, подбор |
| s31 | `scenarios/s31-inventory-clicks.json` | 3: окно инвентаря, клики, крафт 2×2, меню креатива |
| s32 | `scenarios/s32-tools.json` | 4: инструменты, время копания, прочность, `/give` |
| s33 | `scenarios/s33-damage-death.json` | 5: урон, голод, регенерация, еда, смерть, респавн |
| s34 | `scenarios/s34-gamemode.json` | 6: переходы режимов |

Артефакт каждого прогона — `<runDir>\mcproxy\s<NN>-samples.json` (трассировочные
строки: имя, направление, id, длина, hex; плюс наблюдения клиента). Копии вне
репозитория: `E:\MineRust-data\golden\step40\s<NN>-samples.json`.

Валинальные настройки прогона: копия `world-template-v3`, `spawn_mobs=false`,
`random_tick_speed=0`, `spawn-protection` в шаблоне, фиксированный шаг времени
(сценарий S29 проверяет, что мир детерминирован). Правила ставятся
`Set-VanillaGamerule` с чтением ответа обратно (26.3 отвечает «is now/already
set to»); геймрулы s33: `keep_inventory=false`, `natural_health_regeneration=true`,
`immediate_respawn=false`, `show_death_messages=true`.

## 26.3: порядок полей ItemStack поменялся (данные)

Наблюдение из s31 (`set_creative_mode_slot`, serverbound): байты
`00 26 01 f4 07 00 00` — slot `0x0026`=38, затем **count VarInt = 1**,
**item VarInt = `f4 07` = 1012 = `minecraft:diamond`**, затем `00 00` = нет
компонентов. То есть в 26.3 ItemStack пишется как **count, item-id**, а не
`id, count` (как в 1.20.5–1.21). Это подтверждает кодировку
`crates/protocol/src/packets/play.rs::ItemStack::encode`.

Другие поля, снятые в этом шаге и отражённые в таблицах:

- `set_health` (106): `f32 health`, `VarInt food`, `f32 saturation`
  (пример `41a000001440a00000` → 20.0, 20, 5.0).
- `player_action` (41 serverbound): `VarInt action`, `packed position` (8 B),
  `byte face`, `VarInt sequence`. Значения action этой версии:
  0 START_DESTROY_BLOCK, 2 ABORT_DESTROY_BLOCK, 3 STOP_DESTROY_BLOCK,
  4 DROP_ALL_ITEMS, 5 DROP_ITEM (5 = одиночный Q, 4 = Ctrl+Q — видно по порядку
  дропов в s30).
- `player_abilities` (65): `byte flags`, `f32 flySpeed`, `f32 walkSpeed`
  (`003d4ccccd3dcccccd` → 0.05 / 0.1).
- `game_event` (39) о смене режима: event `3`, `f32` = ordinal режима
  (0 survival, 1 creative, 2 adventure, 3 spectator).

## Таблица 1. Дроп при ломании блока (тема 1, s30)

Стенд: игрок стоит на платформе, блок `(100,200,-50)` заменён на
`minecraft:dirt`, удержание атаки 2.5 с. Наблюдения клиента: `items` не видел
предмет, но `inventory` сразу показал подобранный `dirt×1` (игрок стоит прямо
над блоком, подбор мгновенный); на проводе — `add_entity` типа `minecraft:item`.

| id | имя | напр. | поля | hex (первая строка) |
|---|---|---|---|---|
| 41 | `minecraft:player_action` | serverbound | action=0 start, pos=(100,200,-50), face=1, seq | `000000193ffffce0c80101` |
| 41 | `minecraft:player_action` | serverbound | action=3 stop | `030000193ffffce0c80102` |
| 1 | `minecraft:add_entity` | clientbound | VarInt id, UUID, VarInt type=72 (`minecraft:item`), pos, … | см. `s30-samples.json` |
| 103 | `minecraft:set_entity_motion` | clientbound | VarInt eid, 3×i16 velocity | `4969d8809902c1` |
| 101 | `minecraft:set_entity_data` | clientbound | VarInt eid, metadata (в т.ч. ItemStack стека) | `3a090341a00000ff` |
| 78 | `minecraft:remove_entities` | clientbound | VarInt count, VarInt id… | `0110` |
| 20 | `minecraft:container_set_slot` | clientbound | window VarInt, slot i16, item | `0002000000` |
| 18 | `minecraft:container_set_content` | clientbound | window VarInt, state VarInt, slots VarInt, items… | `00012e00…` |
| 47 | `minecraft:level_event` | clientbound | event id, pos, data (частицы/звук ломания) | `000004010000197ffffef0730000000000` |
| 4 | `minecraft:block_changed_ack` | clientbound | VarInt sequence | `01` |

Вывод по данным: при ломании **сервер** шлёт `block_changed_ack` (подтверждает
последовательность копания), `level_event` (частицы `2000`/звук), `add_entity`
(предмет) и далее `container_*` при подборе. Дроп блока — не пакет drop, а
сущность `minecraft:item`.

## Таблица 2. Выброс и подбор (тема 2, s30)

| действие (клиент) | пакет | id | поля | hex |
|---|---|---|---|---|
| Q, один предмет | `player_action` | 41 serverbound | action=`5` DROP_ITEM, pos=0, face=0, seq=0 | `0500000000000000000000` |
| Ctrl+Q, весь стек | `player_action` | 41 serverbound | action=`4` DROP_ALL_ITEMS | `0400000000000000000000` |
| подбор | `remove_entities` | 78 clientbound | id предмета удаляется | `0110` |
| подбор | `container_set_slot` | 20 clientbound | слот инвентаря с полученной вещью | `0002000000` |

Наблюдения: Q → сущность `stone×1`, подбор вернул стек 10; Ctrl+Q →
`stone×10`. Сетевой путь подбора — сервер сам удаляет сущность и обновляет
инвентарь (`container_set_*`), клиентский `take_item_entity` в s30 не пришёл
(в предыдущей записи он был; клиент также шлёт свой `player_action` не всегда).

## Таблица 3. Инвентарь и клики (тема 3, s31)

Открытие — реальный `InventoryScreen` (клавиша E через мод); закрытие —
`container_close`. Каждый клик — `MultiPlayerGameMode.handleContainerInput`.

| id | имя | напр. | поля | hex |
|---|---|---|---|---|
| 18 | `minecraft:container_click` | serverbound | window VarInt, state VarInt, slot i16 BE, button byte, mode VarInt, changed slots, carried | `0004002400000100240001a301040000` |
| 19 | `minecraft:container_close` | serverbound | window VarInt | `00` |
| 57 | `minecraft:set_creative_mode_slot` | serverbound | slot i16, item (count, id, components) | `002601f4070000` |
| 18 | `minecraft:container_set_content` | clientbound | window, state, 46 slots, carried | `00012e00…` |
| 20 | `minecraft:container_set_slot` | clientbound | window, slot, item | `0002000000` |
| 101 | `minecraft:set_entity_data` | clientbound | метаданные сущностей | — |
| 107 | `minecraft:set_held_slot` | clientbound | слот хотбара | `00` |

Режимы `ContainerInput` (ordinal в VarInt `mode`), снятые в s31:
`0` PICKUP, `1` QUICK_MOVE, `2` SWAP, `4` THROW, `6` PICKUP_ALL. Порядок и
числа подтверждены живой трассой
(`modes=0,0,0,1,2,0,0,0,0,6,0,4,4`; 13 кликов после добавления throw button 0).

Сценарий выполнил: pick/place, крафт 2×2 (1 бревно → 4 доски в слоте
результата 0), quick_move результата, swap на ключ хотбара 4, разделение стака
на два слота, pickup_all (в 26.3 требует **пустой** слот под курсором и
непустой курсор: первый `pick` снимает стек, второй `pickup_all` собирает
совпадения), затем **оба** throw: button `0` снял ровно один предмет
(сущность `stick×1`, в слоте остался 1), button `1` очистил слот. Оба —
`verified (trace s31, шаг 43b.3)`.

**`set_cursor_item` (98) в трейсе нет.** Курсорный стек ведёт клиент локально;
сервер не присылал `set_cursor_item` ни в одной из операций (в т.ч. при
pickup_all и throw). Это отдельный факт: нашему серверу, возможно, не нужно
слать `set_cursor_item` в этих путях (проверить на реализации).
`container_set_data` (19 clientbound) в s31 тоже не пришёл.

## Таблица 4. Инструменты и прочность (тема 4, s32)

Каждый случай: `clear`, выдать инструмент, `setblock` камня в `(100,200,-50)`,
`tp` сверху и удержание атаки. Длительность = serverbound `player_action`
start(0) → первый finish(stop=3/abort=2). Пол (y=199) сделан `bedrock`, чтобы
игрок не падал и не умирал (иначе после первого пролома он гибнет — так и
случилось в первой попытке; см. `problems.md`).

| случай | hold, мс | старт→финиш, мс (данные) | урон инструмента |
|---|---|---|---|
| рука | 9000 | 7488 | — |
| деревянная кирка | 3000 | 1092 | 0→1 |
| каменная кирка | 2500 | 548 | 0→1 |
| железная кирка | 2000 | 353 | 0→1 |
| алмазная кирка | 2000 | 252 | 0→1 |
| деревянная, damage=57 | 9000 | 1100 | 57→58 |
| деревянная, damage=58 | 9000 | 1105 | 58→предмет сломан (count 0) |

Совпадает с формулой времени копания (hardness 1.5 у камня): рука 7.5 с,
дерево 1.125 с, камень 0.5625 с, железо 0.375 с, алмаз 0.28125 с.

| id | имя | напр. | поля |
|---|---|---|---|
| 41 | `minecraft:player_action` | serverbound | start/finish копания (см. таблицу 1) |
| 47 | `minecraft:level_event` | clientbound | стадии/финал ломания |
| 4 | `minecraft:block_changed_ack` | clientbound | VarInt sequence |
| 20 | `minecraft:container_set_slot` | clientbound | обновление повреждённого инструмента |

`/give` 26.3 с компонентом прочности: **`minecraft:wooden_pickaxe[minecraft:damage=57]`**
(форма с неймспейсом принята; форма `[damage=57]` тоже принимается сервером —
обе проверены в `Get-S40GiveTool`). Старый NBT `{Damage:57}` не использовать.

## Таблица 5. Урон, голод, регенерация, еда, смерть, респавн (тема 5, s33)

| шаг | наблюдение клиента | пакеты |
|---|---|---|
| свежий игрок | health 20/20, food 20 | `set_health` |
| `/damage <nick> 6` | health 14.83 | `set_health`, `entity_event` (анимация урона) |
| регенерация | health растёт до 20 | `set_health` (периодически) |
| эффект Hunger | сначала расходуется saturation, затем food падает | `set_health` |
| поедание говядины | food растёт, предмет −1 | serverbound `use_item` (67) |
| `/damage 100` | health 0, экран смерти | `set_health` |
| дропы смерти | 2 предмета (`add_entity` типа `minecraft:item`) | `add_entity` ×2 |
| респавн | жив, health 20, позиция спавна | serverbound `client_command` (12, action 0), clientbound `respawn` (84), `game_event` |

| id | имя | напр. | поля | hex |
|---|---|---|---|---|
| 106 | `minecraft:set_health` | clientbound | f32 health, VarInt food, f32 saturation | `41a000001440a00000` |
| 34 | `minecraft:entity_event` | clientbound | VarInt eid, byte event, … | `0000004c18` |
| 39 | `minecraft:game_event` | clientbound | byte event, f32 value | `0d00000000` |
| 1 | `minecraft:add_entity` | clientbound | предметы смерти (type 72) | — |
| 78 | `minecraft:remove_entities` | clientbound | очистка трекинга перед respawn | — |
| 71 | `minecraft:player_info_update` | clientbound | — | `ff00` |
| 84 | `minecraft:respawn` | clientbound | dimension type, seed, gamemode, … | `00136d696e6563726166743a6f766572776f726c6404…` |
| 12 | `minecraft:client_command` | serverbound | VarInt action (`0` PERFORM_RESPAWN) | `00` |
| 67 | `minecraft:use_item` | serverbound | hand VarInt, sequence VarInt, rotation | — |

`difficulty normal`; `keep_inventory=false`, `natural_health_regeneration=true`,
`immediate_respawn=false`. Урон наносился командой `/damage <nick> <amount>`
(26.3). Дропы при смерти наблюдаются как `add_entity` типа `minecraft:item`;
клиентский `items` их не увидел, потому что клиент очищает список сущностей
вокруг смерти/респавна — поэтому проверка считается и по проводу.

## Таблица 6. Переходы режимов (тема 6, s34)

`/gamemode <mode>` → `game_event` event=3, `f32` = ordinal режима; клиент
применяет режим (`vitals.gameMode`).

| id | имя | напр. | поля | hex |
|---|---|---|---|---|
| 39 | `minecraft:game_event` | clientbound | event=3, value | `033f800000` (creative=1.0) |
| 65 | `minecraft:player_abilities` | clientbound | byte flags, f32 flySpeed, f32 walkSpeed | `003d4ccccd3dcccccd` |
| 106 | `minecraft:set_health` | clientbound | при входе в режим | `41a000001440a00000` |

Наблюдено: creative(1), survival(0), adventure(2), spectator(3), creative(1);
на входе дополнительно `game_event` id 13 (не смена режима) — точное значение
этого id не устанавливалось (гипотеза: включение экрана респавна/лимит крафта;
проверить при необходимости).

## Таблица 5. Компоненты предметов и закрытие окна (шаг 45b)

Снято пробами на ванильном стенде и на нашем сервере (трейсы `step45-probe`,
`step45-close-vanilla`, `step45-comp-vanilla`; декодер —
`tools/testclient/run-scenario.ps1`).

**`minecraft:damage` (type id 3).** Клиент (serverbound
`set_creative_mode_slot`) пишет значение с префиксом длины: `01 00 03 <len>
<LEB128>`; сервер (clientbound `container_set_slot`/`content`, `/give`) — без
длины: `01 00 03 <LEB128>`.

| damage | клиент (serverbound) | сервер (clientbound) |
|---|---|---|
| 0 | `00 00` (нет компонента) | `00 00` |
| 1 | `01 00 03 01 01` | `01 00 03 01` |
| 10 | `01 00 03 01 0a` | `01 00 03 0a` |
| 57 | `01 00 03 01 39` | `01 00 03 39` |
| 300 (алмаз) | `01 00 03 02 ac 02` | `01 00 03 ac 02` |

Деревянная кирка зажимает damage по `max_damage−1` (59 = `3b`, проверено
значениями 127/128/300/1000/32000 — все дали `3b`). Только damage 0 убирает
компонент.

**`minecraft:unbreakable` (type id 4, unit).** Клиент `01 00 04 00` (len 0),
сервер `01 00 04`. Два компонента (damage 10 + unbreakable): клиент
`02 00 03 01 0a 04 00`, сервер `02 00 03 0a 04`.

Вывод: серверная форма — это клиентская без байта длины у каждого добавленного
значения. `canonical_component_patch` (`crates/protocol/src/packets/play.rs`)
делает это преобразование при разборе serverbound стека, поэтому наш сервер
хранит и пересылает неизвестные компоненты в клиентской форме.

**Закрытие окна (`container_close`).** При непустой сетке 2×2 ваниль шлёт три
`container_set_slot` с последовательными state id: результат (slot 0) пуст,
слот сетки (1) пуст, предмет возвращается в слот 36 (первый слот хотбара).
Пример: state 4 slot 0 `00`, state 5 slot 1 `00`, state 6 slot 36
`01 a3 01 00 00` (oak_log). При пустой сетке (s31) ответа нет. Наш сервер
раньше не отвечал на закрытие; теперь `close_grid` возвращает предмет
порядком «хотбар, затем основной инвентарь» и шлёт изменённые слоты с
инкрементом state id на слот.

## Что НЕ установлено (и почему)

- **Физика и слияние предметов**: ни в s30, ни в s31 не снято слияние стеков и
  разброс при выбрасывании (при выбрасывании скорость движения не читалась).
- **`set_cursor_item`/`container_set_data`**: не приходили в этих клиентских
  путях; нужен ли их шлёт сервер — определить на реализации (s31).
- **Компоненты кроме `damage` и `unbreakable`**: снята общая форма (см. таблицу
  5), но кодеки отдельных значений (`custom_name`, `enchantments`, NBT и т. п.)
  — позже; сейчас сервер хранит их сырыми и пересылает в клиентской форме.
- **Точные поля `add_entity` (позиция/скорость/данные)** в таблицах даны как
  hex; разобраны только id/uuid/type (type 72 = `minecraft:item`).
  Полный разбор добавится, если понадобится (сейчас его достаточно).
- **`entity_event`**: id сущности и event сняты, но семантика event-кодов
  (2 = hurt) не доказывалась по всем строкам.
- **Крафт 3×3 (верстак)**: вне области шага 40 (решение владельца — только 2×2).
- **`game_event` id 13**: наблюдался при входе, значение не установлено.
- **Debug World, «четыре» состояния**: по факту отсутствуют **два** состояния
  (`minecraft:air` id 0, `minecraft:cave_air` id 18650). Арифметика владельца
  `35723 − 35719 = 4` считает отсутствующими и два состояния barrier
  (14380/14381), но измерение (`debug_world_dump`, полная сетка 2500 чанков)
  показывает их размещёнными — (151,261) `barrier[waterlogged=true]`,
  (151,263) `barrier[waterlogged=false]`. То есть `barrier` входит в 35721
  непустую ячейку как образец, и реально не размещены только air/cave_air.
  Вопрос владельцу в отчёте шага 40.

## `add_entity` по байтам (Шаги 42b/43a; записи s30/s33/S1/S1b)

Раскладка по записям: `id VarInt`, `UUID` 16 Б, `type VarInt`, `x/y/z f64`,
**velocity (1 байт 0x00 при нуле, иначе 3×i16 big-endian)**, `pitch u8`,
`yaw u8`, `head u8`, `data VarInt`. Четыре нулевых образца (5-байтовый хвост):

| образец | len | id | type | x | y | z | velocity | pitch | yaw | head | data |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S1 join | 47 | 77 | 159 | 96.5 | 145.0 | −31.5 | 0 (1 Б) | 0 | 0 | 0 | 0 |
| S1b поза | 47 | 46 | 159 | 93.302 | 126.0 | −21.759 | 0 (1 Б) | 64 | 69 | 69 | 0 |
| s30 предмет A | 47 | 4 | 72 | 74.759 | −41.0 | −79.487 | 0 (1 Б) | 0 | 105 | 0 | 0 |
| s30 предмет B | 47 | 20 | 72 | 147.505 | −1.0 | 0.875 | 0 (1 Б) | 0 | 112 | 0 | 0 |

Два движущихся предмета (10-байтовый хвост, velocity = 6 Б):

| образец | len | id | type | velocity (i16) | pitch | yaw | head | data | `set_entity_motion` того же id |
|---|---|---|---|---|---|---|---|---|---|
| s30 | 52 | 26 | 72 | (−1537, 32766, −2623) | 0 | 196 | 0 | 0 | (−1537, 32766, −2623) |
| s30 | 52 | 23 | 72 | (−1537, 32766, −5247) | 0 | 170 | 0 | 0 | — |

Байтово:
```
S1b:  2e | 10920508d5d83eed93d292f193afe7d7 | 9f01 | 4057534c420fa30c 405f800000000000 c035c24ff3bbe78f | 00 | 40 45 45 | 00
s30A: 04 | 8c4e8adee72e488594e49f87fdd665b3 | 48 | 4052b0936f508fbd c044800000000000 c053df2bf653452a | 00 | 00 69 00 | 00
s30C: 1a | a62bec956acb4d5c92b7cbeb30a4bf4f | 48 | 40626988c203dd2b bff0000000000000 3fec000000000000 | f9ff 7ffe f5c1 | 00 c4 00 | 00
```

Вывод: гипотеза владельца подтверждена — нулевая скорость = 1 байт, ненулевая =
3×i16; 47/52-байтовые пакеты одного type 72 различаются ровно на 5 байт. Порядок
углов подтверждён позой S1b (`pitch=0x40`, `yaw=0x45` совпали с `observe`).
`set_entity_motion` = `VarInt id` + 3×i16 (те же значения для id 26/49/37).
Масштаб i16 — **`unverified`** по этим записям (движение шаблонных сущностей
неконтролируемое); нужен опыт 43c-б. Кодек `AddEntity` исправлен: 5/10-байтовый
хвост, побайтные тесты на 6 образцах. Угол «ненулевая скорость с ведущим 0x00»
не записан — `unverified`, декодер предпочитает нулевую форму, если обе
разбираются.

## Добавления 41-а/б/в: не собраны

По решению о порядке реализации (S3 → S1+S2) записи наблюдателя (`take_item_entity`
у B), физики предмета по тикам, слияния стеков и времени жизни **не
выполнялись**: они относятся к S1/S2 и будут сняты перед кодом этих этапов
(сценарий с двумя клиентами A/B). В отчёте шага 41 это отмечено как
«не выполнялось»; в `docs/SURVIVAL-PLAN.md` — долг с планом.

## Наблюдения о флейках стенда (для следующих шагов)

- Поток stdout ванильного сервера через PowerShell-событие `Add-Content` может
  перестать доставлять строки под конкуренцией за файл; ответы геймрулов тогда
  «пропадают». Стенд переведён на собственный `logs/latest.log` сервера
  (см. `run-scenario.ps1`, `Start-Stand`).
- Игрок, прокопавший пол насквозь, падает и умирает (peaceful не спасает от
  урона падения); пол в s30–s33 сделан `bedrock` на y=199.
- `-File` у `powershell.exe` не разворачивает `[string[]]`-переключатель из
  нескольких значений: список сценариев передаётся строкой `s30,s31,…` и
  разбивается в начале `run-scenario.ps1`.

## Таблица 6. Предметы: id, скорость, Age, слияние (шаг 46a)

Снято сценариями `s46a` (ванильный стенд, RCON + `/tick`) и `s46d` (клики).
Платформа строится внутри сценария (`fill` на y=199 bedrock, y=200..202 air):
`platform`/`forceload` в JSON применяет только `Invoke-S10`, не стенд.

**(ж) Идентификаторы сущностей.** Четыре `/summon minecraft:item` подряд дали
id **675, 676, 677, 678** — по порядку вызовов, шаг +1. Пакеты `add_entity`
идут в том же порядке; `velocity` у трёх без Motion — нулевая форма (1 байт
`0x00`). После массового `remove_entities` (сотни id, до 528) следующее
появление получило 675+ — **id не переиспользуются** в рамках сессии. Счётчик
растёт от 1 при загрузке мира (первые мобы/предметы получают 1, 2, 3…). Что
влияет на видимое поведение: клиент адресует сущность только по id (последующие
`set_entity_motion`/`set_entity_data`/`remove_entities`), поэтому важны
уникальность и стабильность id, а порядок `add_entity` в одном тике клиент не
использует. «Предмет + игрок в одном тике» и «id после перезапуска ванили» —
**не снято** (нужен второй клиент и рестарт стенда).

**(з) Начальная скорость `/summon`.** Без Motion: `add_entity` velocity — 1
байт `0x00` (нулевая), `/data get Motion` сразу после спавна `[0,0,0]`, затем
падает (`OnGround` 0 → 1, на полу Motion `[0,-0.04,0]`). Default `Age=0`,
`PickupDelay=0`. С Motion `[0.1,0.2,0.3]`: предмет за ~20 тиков сместился с
(105.5,200,−48.5) на (106.45,200,−45.65) (x +0.95, z +2.85) и остановился.
`add_entity` для него — ненулевая форма (`29 33 a6 65 33 32`), но числовой
масштаб i16 по этим двум точкам не сходится (см. 46b: масштаб меряется
покадрово).

**(в) Age, PickupDelay, время жизни, слияние.**

| величина | значение | источник |
|---|---|---|
| `Age` при `/summon` | 0, +1 за тик | `s46a` |
| `PickupDelay` при `/summon` | 0 | `s46a` |
| `PickupDelay` выброшенного игроком (Q) | 40 (2 с) | `s46a` |
| `PickupDelay` предмета из генерации мира | 10 | `s46a` |
| время жизни | 6000 тиков (Age 5995/5996 → после `tick step 10` сущности нет) | `s46a` |

Слияние (шаг 47a, `tick step 1` по одному тику, 3 повтора, потолок 60):

| фаза | 0.0 | 0.2 | 0.4 | 0.5 | 0.6 | 0.8 | 1.0 | 1.25 |
|---|---|---|---|---|---|---|---|---|
| лежит (y=200) | 0/40/40 | 40/40/40 | 40 | 40 | 40 | 40 | нет | нет |
| падает (y=206) | 10/10/10 | 10 | 10 | 10 | 10 | 10 | нет | нет |

Числа — тик, на котором `execute if entity` вернул Count 1; «нет» = не слились
за 60 шагов. `PickupDelay:40` и `Age:100` тик слияния не меняют (те же 40 для
лежащих). Вывод: слияние идёт **не каждый тик** — у движущихся (падающих) на
10-м тике, у лежащих на 40-м; порог по расстоянию между 0.8 и 1.0 (0.8
слились, 1.0 нет), точное значение `unverified`. Условия: одинаковый предмет и
компоненты, суммарный стек ≤ max. Важно: `/tick step 40` **одним** вызовом в
предыдущей пробе слияния не дал, а 40×`/tick step 1` дал — метод «одним
большим step» для слияния не годится.

**Дроп при ломании блока (шаг 47a).** Камень под игроком, алмазная кирка,
реальная атака (S32-наведение `tp … 0 90`), 20 повторов. `PickupDelay=10`,
`Age=0`, начальная `Motion = (±~0.1 случайно, +0.2, ±~0.1 случайно)`; далее
по тикам (воздух, drag 0.98, гравитация 0.04): Age0 `y=0.2`, Age1 ≈0.157,
Age2 `0.11446`, Age3 `0.072975`, Age4 `0.032315`. Предметы шаблона мира
(`moss_carpet`, `wheat_seeds`, `azalea`, `kelp`, `leaf_litter` и т. п.) при
входе имеют `PickupDelay=0` — это сохранённые в мире дропы; образец
`PickupDelay=10` из 46a — дефолт дропа при ломании блока (подтверждено здесь).

**(д) CLONE (3) и QUICK_CRAFT (5) — шаг 47b.** Клиентский `stateId` прочитан из
мода (`state`: `containerMenu.getStateId()`): в креативном экране он **0** и не
меняется после получения `container_set_content` от сервера (state 1/2/3).
Поэтому ванильный сервер на каждый клик отвечает **`container_set_content`
(resync)** state 4…11, а не `container_set_slot`. Последовательности
serverbound (все `window 0, stateId 0`):

| клик | slot | button | mode | carried |
|---|---|---|---|---|
| CLONE | 36 | 2 | 3 | `stone ×10` (клиентское предсказание клона) |
| QUICK_CRAFT start | 9 | 0 | 5 | — |
| add | 10 | 1 | 5 | — |
| add | 11 | 1 | 5 | — |
| end | −999 | 2 | 5 | — |

CLONE на слот с предметом при пустом курсоре **работает** (курсор получает
копию стака — `stone ×10`), QUICK_CRAFT-перетаскивание раздаёт по слоту; но это
клиентское предсказание, серверный ответ — resync. `stateId=0` зафиксирован как
поведение клиента 26.3 в креативном экране; в выживании `stateId` не проверялся.
