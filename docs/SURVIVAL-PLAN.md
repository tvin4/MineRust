# План ядра выживания (M5.5): дроп, подбор, инвентарь, инструменты, урон, смерть, голод

Порядок проекта (решение владельца): **ядро выживания → генерация мира (M6) →
структуры → мобы.** Ядро выживания идёт раньше M6.

Статус: **S3 (инвентарь и клики) реализован шагом 41** в объёме: окно 0 (46
слотов), state_id, курсор, `container_click` (PICKUP/QUICK_MOVE/SWAP/THROW/
PICKUP_ALL), `container_close`, крафт 2×2 по данным, ответы
`container_set_slot` (только реально изменённые слоты; результат крафта —
отдельным пакетом, как в трейсе), сценарий `s36` на нашем сервере. Данные 26.3
(38d) собраны шагом 40 (`docs/STEP40-VANILLA-TRACES.md`). Остальные этапы
(S1+S2, S4–S6) **не начаты**.

Долги S3 (в `docs/PROGRESS.md`): `CLONE`/`QUICK_CRAFT` (нет в s31), выброс и
подбор (сущности — S1/S2), сохранение всех слотов с компонентами
(playerdata, компонентный NBT), закрытие окна при полном инвентаре (остаток
остаётся в сетке, а не выбрасывается), точные hashed-компоненты предсказаний
(сейчас item+count).

**Шаг 42:** сохранение всех слотов (хотбар/main/armor/offhand) с damage и
неизвестными компонентами (hex) реализовано; живой restart-сценарий ещё не
снят. Данные для S1/S2 (42c: наблюдатель/физика по тикам/summon/close/CLONE+
QUICK_CRAFT) и таблица физики (42d) — **не выполнялись**; S1/S2 код не начат
(Шаг 43 после просмотра данных владельцем).

Источники истины по порядку: (1) `reports/packets.json` (id пакетов 26.3),
(2) ванильные трейсы s30–s34, (3) `blocks.json`/`registries.json`/`hardness.json`,
(4) `reports/items.json` (max stack/damage, экспорт мода) и
`reports/recipes.json` (рецепты+теги из data-pack серверного jar).

## Что уже есть в проекте

- `net::game::Inventory` (hotbar + контейнер, creative-слоты, `set_carried_item`,
  `set_creative_mode_slot`), `playerdata` (NBT инвентаря и health).
- `ChunkStore`/`set_block` (ломание/установка, палитры, свет), `dig` (таймер
  копания, стадии `block_destruction`, `hardness.json`).
- `net::game::entities` (трекинг сущностей для игроков: `add_entity`/
  `remove_entities`/`move_entity`).
- `protocol` кодеки: `add_entity`, `remove_entities`, `set_entity_data`,
  `set_entity_motion`, `move_entity_*`, `set_health`, `entity_event`,
  `container_set_content`/`container_set_slot`, `player_action`,
  `set_creative_mode_slot`, `set_held_slot`, `game_event`, `respawn`.
  **Кодеков `container_click` (serverbound), `use_item`, `client_command`
  (respawn) и `set_cursor_item` нет** — их надо добавить.

## Подтверждённые факты 26.3 (шаг 40b)

- ItemStack на проводе: **count, затем item-id**, затем компоненты (`00 00` =
  нет). Компонент прочности — `minecraft:damage` (в `/give`:
  `wooden_pickaxe[minecraft:damage=N]`).
- `container_click` режимы (`ContainerInput` ordinal): 0 PICKUP, 1 QUICK_MOVE,
  2 SWAP, 4 THROW, 6 PICKUP_ALL; `pickup_all` требует пустой слот под курсором
  и непустой курсор.
- `player_action` action: 0 start, 2 abort, 3 stop, 4 drop-all, 5 drop-one.
- Формула времени копания подтверждена шестью случаями (рука 7.5 с; дерево
  1.125; камень 0.5625; железо 0.375; алмаз 0.28125 на камне hardness 1.5).
- `set_health`: f32 health, VarInt food, f32 saturation.
- Респавн: serverbound `client_command` action 0 → clientbound `respawn`.
- `game_event` event 3 = смена режима, f32 = ordinal.
- `set_cursor_item`/`container_set_data` в клиентских путях инвентаря не
  приходили (курсор ведёт клиент).

## Этапы (каждый — отдельный шаг с gate и сценарием в run-all)

### S3. Инвентарь и клики — РЕАЛИЗОВАНО (шаг 41), долги ниже
- **Пакеты (данные s31):** serverbound `container_click` (window, state,
  slot, button, mode, hashed changed slots, hashed carried), `container_close`;
  clientbound `container_set_content`/`container_set_slot`;
  `set_creative_mode_slot` (есть).
- **Что есть:** окно 0 (46 слотов), состояние `state_id`, курсор, режимы
  0/1/2/4/6, крафт 2×2 (`reports/recipes.json`), ответы по трейсу (результат
  крафта — отдельный `container_set_slot`), `container_close` возвращает сетку.
- **Тесты/сценарий:** `s36` (наш сервер, `run-all -Full`); юнит-тесты правил в
  `crates/net/src/game/inventory.rs`; байтовый разбор `container_click` в
  `crates/protocol`.
- **Долги:** `CLONE`/`QUICK_CRAFT`, сохранение всех слотов с компонентами,
  выброс/подбор (S1/S2), полный инвентарь при закрытии.
- **Оценка остатка `[гипотеза]`:** 4–8 шагов.

### S1. Сущности-предметы и дроп при ломании — НЕ НАЧАТ
- **Пакеты (данные s30):** `add_entity` (type `minecraft:item`, позиция, UUID),
  `set_entity_data` (стек), `set_entity_motion` (физика), `remove_entities`
  (подбор/despawn), `level_event`+`block_changed_ack` вокруг ломания.
- **Что есть:** `entities`, `Inventory`, `ChunkStore`, `dig`.
- **С нуля:** сущность-предмет (id, стек, позиция, скорость, возраст), физика
  (гравитация/трение/слияние), таблица дропа по блоку (данные из отчёта),
  время жизни.
- **Тесты:** L0 (ItemStack кодек, физика — юнит), L1 (in-process: сломал →
  предмет появился/упал), L2 (трейс A/B совпадает с ванилью), L3 (клиент видит).
- **Сценарий run-all:** `s30` (уже пишущий на ванили; на нашем — сравнение).
- **Оценка `[гипотеза]`:** 10–16 шагов (как шаг 24 ×3).

### S2. Подбор предметов
- **Пакеты (данные s30):** сервер сам шлёт `remove_entities` и обновление
  инвентаря (`container_set_slot`/`container_set_content`); звук.
- **Что есть:** `Inventory`, `entities`.
- **С нуля:** правило подбора (радиус/задержка/слияние), ответы инвентаря,
  выброс (уже виден: `player_action` 4/5 на клиенте — наш сервер должен
  обрабатывать).
- **Тесты/сценарий:** `s30` (продолжение), новый pickup на нашем.
- **Оценка `[гипотеза]`:** 6–10 шагов.

### S3. Инвентарь и клики
- **Пакеты (данные s31):** serverbound `container_click` (window, state, slot,
  button, mode, changed+carried), `container_close`; clientbound
  `container_set_content`/`container_set_slot`; `set_creative_mode_slot` (есть).
- **Что есть:** `Inventory`, creative-слоты.
- **С нуля:** обработка кликов (все режимы), state_id, крафт 2×2 (рецепты —
  данные), открытие/закрытие окна.
- **Тесты/сценарий:** `s31` (уже пишущий на ванили).
- **Оценка `[гипотеза]`:** 10–16 шагов.

### S4. Инструменты и скорость копания
- **Пакеты (данные s32):** `player_action` start/finish, `level_event`,
  `block_changed_ack`, `container_set_slot` (износ).
- **Что есть:** `dig` (таймер, стадии), `hardness.json`, `toolRequired`.
- **С нуля:** скорость по инструменту/блоку (формула подтверждена), износ
  (durability) и компонент `minecraft:damage`, `/give`.
- **Тесты/сценарий:** `s32` (уже пишущий).
- **Оценка `[гипотеза]`:** 8–12 шагов.

### S5. Урон, смерть, респавн
- **Пакеты (данные s33):** `set_health`, `entity_event` (урон), `add_entity`
  (дропы), `remove_entities`, serverbound `client_command` (respawn),
  clientbound `respawn`, `player_info_update`, `game_event`.
- **Что есть:** `set_health`, `playerdata` (health).
- **С нуля:** урон (падение/удар/окружение), смерть/экран, дропы при
  `keep_inventory=false`, респавн, позиция спавна.
- **Тесты/сценарий:** `s33` (уже пишущий).
- **Оценка `[гипотеза]`:** 10–16 шагов.

### S6. Голод, регенерация, еда
- **Пакеты (данные s33):** `set_health` с food/saturation, шаги регенерации,
  serverbound `use_item` (еда) и финиш.
- **Что есть:** `playerdata` (food/saturation), `use_item`.
- **С нуля:** голод (расход/насыщение; сорбция saturation раньше food),
  регенерация (`natural_health_regeneration`), еда (восстановление, время).
- **Тесты/сценарий:** `s33` (продолжение).
- **Оценка `[гипотеза]`:** 6–10 шагов.

## Порядок и зависимости

Решение владельца (шаг 41): **S3 (инвентарь/клики, сделано) → S1+S2
(предметы/дроп/подбор) → S4 (инструменты) → S5 (урон) → S6
(смерть/респавн — в S5) → S6 (голод/регенерация/еда)**.

1. S1 (дроп) → S2 (подбор) — предметы нужны для подбора.
2. S3 (инвентарь) — уже реализован, нужен как база для S4 (durability в слотах).
3. S4 (инструменты) — после S3 (durability/компоненты).
4. S5 (урон/смерть/респавн) — независимо от S1–S4, но инвентарь после смерти
   зависит от S3.
5. S6 (голод/еда) — после S5 (health).

**Итого `[гипотеза]`: 50–80 шагов** (S1–S6), крупнее M5, меньше M6.
Стоимость относительно шага 24: S1 — примерно ×3 шага 24 (сущности + физика +
дроп), S3 — ×2 (клики/крафт), S4/S5/S6 — по 1–1.5 шага 24. Данные 38d
собраны, поэтому оценки можно уточнять по факту, а не по вики.

## Данные для S1/S2 (шаг 46)

Шаг 46 собирает записи до кода S1/S2. 46a (сделано частично, таблица 6 в
`STEP40-VANILLA-TRACES.md`): id сущностей (последовательные, не
переиспользуются), начальная скорость `/summon`, `Age`/`PickupDelay`, время
жизни 6000, слияние (обычные тики; `tick step` не сливает). Не снято: ответы
CLONE/QUICK_CRAFT (клик шёл с устаревшим `stateId` → resync), «предмет+игрок в
одном тике», id после перезапуска ванили. 46b (физика по тикам, масштаб i16,
`take_item_entity`) и далее — впереди.

## Сценарии в run-all

- Записывающий шаг `survival vanilla traces s30-s34` (ванильный стенд) —
  источник данных; запускается в `-Full` до сценариев на нашем сервере.
- После реализации каждый Sx получает сценарий на **нашем** сервере с
  сравнением с golden `s<NN>-samples.json` (parity по ключевым пакетам).

## Риски

- Порядок полей ItemStack (count,item) и компоненты — новый формат; нужен
  реестр компонентов.
- Крафт 2×2 — рецепты из данных; объём зависит от набора рецептов в критерии.
- Смерть/респавн затрагивает playerdata и join — риск для существующих тестов.
- Подбор/дропы шлются сервером как `add_entity`/`remove_entities`; трекинг
  сущностей сейчас рассчитан на игроков.

## Вопросы владельцу

1. Объём крафта: только 2×2 или верстак 3×3 в критерий?
2. Рецепты — все из данных или подмножество для тестов?
3. `keepInventory`/`immediate_respawn` — оба режима в критерий?
4. Debug World: подтвердить, что неразмещённых состояний **два** (air, cave_air),
   а не четыре; см. `docs/STEP40-VANILLA-TRACES.md`, раздел «Что НЕ установлено».
5. Начинать реализацию с S1+S2 (предметы) или S3 (инвентарь) — что важнее для
   следующего видимого результата?
