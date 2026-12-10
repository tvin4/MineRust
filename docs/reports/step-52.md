# Отчёт Шага 52 (полный)

Правила: `docs/WORKFLOW.md`. Промпт: `docs/prompts/step-52.md`. Зависимости
шага 51: `ItemEntity` (51c), `EntityIdAllocator` (51b), `net::game::block_drop`
(51d).

## 52a — реестр дропа в рантайме (сделано, `f0abaf7`)

`crates/data/src/loot.rs`: `LootTables` читает `reports/loot_tables.json`
(51a, `%MINERUST_DATA%\reports`, в репозиторий не коммитится) и строит
«блок → основной дроп» — первый пул таблицы, первая ветка без `tool/can_silk_touch`
и `tool/can_shear`. `any_of`/`all_of` разбираются как текст: комбинация
считается инструментально-закрытой, только если закрыты все её термы, поэтому
`all_of(survives_explosion, table_bonus)` (саженец листвы) — базовый путь.

Проверено зондом по реальному файлу: **1099 блоков** с основным дропом;
stone→cobblestone, dirt→dirt, oak_leaves→oak_sapling, grass_block→dirt,
coal_ore→coal, oak_log→oak_log, sand→sand, diamond_ore→diamond, gravel→flint
(первый базовый путь гравия — кремень 10 %, второй — гравий; см. хвосты).

protocol-id берётся через `RegistryIds::entry_id("minecraft:item", name)`
(уже есть). Юнит-тесты: маппинг блок→дроп; «дроп→protocol-id» через фикстуру
`registries.json`; пустой/битый отчёт отвергается (`EmptyLootReport`).
Источник каждого маппинга — `blocks/stone` и т. п. в самом отчёте.

## 52b — слой предметов во владении региона (сделано, `0a150fd`)

`Region` получил `items: BTreeMap<i32, ItemEntity>` рядом с игроками (та же
единственная владеющая сторона, без `Mutex`; обход по id детерминирован).
Методы: `item_count`, `items`, `item`, `item_mut`, `insert_item`,
`remove_item`. `Scheduler`: `entity_ids` (`EntityIdAllocator`, база
`ITEM_IDS_START = 1_000_000`, выше пространства id соединений), `drop_rng`
(`DropRng`), `insert_item` (регион по гриду), `allocate_entity_id`,
`drop_rng`. Новых `Mutex` в тике нет → запись в `DECISIONS` о базе id и о
детерминированном разбросе. Тест
`items_are_owned_and_removed_by_their_region`.

## 52c — спавн при ломании и отправка клиенту (сделано, `0a150fd`)

`block_drop::DropRules { loot, registries }` протянут
`block_action::apply → start/finish → break_blocks → break_one`
(в creative — `DropRules::none()`). По успешному ломанию (не creative)
`break_drop::spawn_block_drop` решает дроп: имя блока → `LootTables.drop_item`
→ `RegistryIds.entry_id`; без отчёта/записи предмет не появляется.

Предмет: id из `EntityIdAllocator`; uuid и разброс — из `DropRng`;
позиция `drop_position` (центр блока ±0.25, y = block.y+0.4±0.25),
скорость `drop_velocity` (±0.1, +0.2, ±0.1); стек `ItemStack::new(item, 1)`,
`PickupDelay=10`, `Age=0`; владение — регион по гриду.

Порядок пакетов — по S3 (`docs/BLOCK-BREAKING.md` §1.2/§1.3):
`level_event` (наблюдателям) → `add_entity` (тип 72) → `set_entity_data`
(стек) → `block_update` (всем) → `block_changed_ack` (копающему). Новая
`ServerMessage::SpawnItem { add, data }`; соединение строит два пакета через
`entity_packets::push_item_spawn`. `announce` разбита на
`announce_level_event`/`announce_block_update`, чтобы вставить предмет между ними.

In-process тесты: `a_survival_break_spawns_the_drop_item_before_the_block_update`
(предмет в регионе: стек 48×1, id = база, `pickup_delay=10`, `age=0`, поза и
скорость в пределах ±0.25/±0.1; копающему — SpawnItem, block_update, ack;
наблюдателю — level_event(1), SpawnItem, block_update); `two_breaks_get_rising_ids_and_different_uuids`;
`an_item_spawn_is_exactly_add_entity_then_set_entity_data` (ровно 2 пакета,
payload `c6 0a 08 07 01 37 00 00 ff`).

Конфиг: `loot_report` (optional) + `load_loot` в `server` (без
`registries_report` — предупреждение, дроп отключён).

## Хвосты 52 (долг)

- Лут с fortune/shears/шёлком не моделируется — берётся базовый дроп; редкие
  бонусы (кремень, саженцы/палки листвы, fortune руд) не спавнятся.
- Очередь kelp (`Scheduler::tick → tick_pending`) не имеет `DropRules`, поэтому
  блоки каскада келпа дроп не спавнят; спавнится только прицельный блок.
- Дуплексный «дроп при cascades» и слияние/подбор/деспавн — шаги 54–56.
- Видимость предметов для A и B и сценарий `s50` — шаг 53.
- Реестр item id — в рантайме через `registries_report`; отдельный `ItemInfo`
  для стека не понадобился (count берётся из loot = 1).

## Gate и размеры

`cargo fmt --all --check` 0, `cargo clippy --workspace --all-targets -- -D warnings`
0, `cargo test --workspace` 0 (net lib 366+ passed), тайминг-набор
(`--test-threads=1 --ignored`) 0.

`repo 4 241 МБ, data 18 076 МБ, free 159.5 ГБ`.

## Коммиты

- `f0abaf7` — 52a (data: парсер loot-таблиц).
- `0a150fd` — 52b+52c (region item layer + spawn on break), один коммит из-за
  тесной связи: методы региона используются только спавном, по отдельности
  давали dead-code.
