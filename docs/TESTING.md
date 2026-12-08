# Система тестирования MineRust: аудит, принципы, формат, оракул

Шаг 35 (3–4.12.2026). Это **исследование и план**: код в пунктах 1–6 не писался.
Единственный код шага — RLE для `.mrchunk` (пункт 7, см. `docs/DECISIONS.md`
«Шаг 35» и `docs/TESTING-PLAN.md`). Plan-таблица — `docs/TESTING-PLAN.md`.

MineRust — **сервер**: рендеринга у проекта нет, изображение рисует настоящий
клиент Minecraft. Тестовые структуры, скриншоты, трейсы, `E:\MineRust-data`,
`reports`, `save_dir`, `server.toml` в репозиторий не коммитятся.

Помечено: **[данные]** — проверено по записанным артефактам/файлам;
**[гипотеза]** — предположение, требует опыта; **[вопрос]** — открытый вопрос.

---

## 1. Аудит существующей системы

### 1.1. Раннер сценариев и мод

**`tools/testclient/run-scenario.ps1`** (6 870 строк) — единственный живой
раннер. Ключевое [данные]:

- Параметры: `-Scenarios`, `-RunDir`, `-Target {vanilla|ours}`, `-OursGameMode`,
  `-OursSpawnOverride`, `-OursDevGeometry`, `-CollisionReport`, `-HardnessReport`,
  `-OursLightReport`, `-OursLightRecalc`, `-OursLightBudget`, `-Release`,
  `-OursSaveDir`, `-OursAutosaveTicks`, `-OursWorldAutosaveTicks`,
  `-OursSaveIgnoreWorldMismatch`, `-OursForceGamemode`, `-VanillaOpsLevel`,
  `-VanillaOpsPlayer`, `-OursOps`, `-KeepStand`, `-GoldenDir`, `-RefreshGolden`,
  `-OursOnly`, `-Cases`, `-Build`, `-LightPoints`, `-LightPropsPath`,
  `-VanillaGamerules`.
- Сценарий ищется по полю `id` (`Get-ScenarioFile`); файл конфигурации
  читается `ConvertFrom-Json`; далее `switch ($cfg.id)` → один из ~40
  `Invoke-S*`.
- Проверки — `Add-Check $Scenario $Name $Pass $Fact` (`scenario-lib.ps1:537`):
  пишет `{name,pass,fact}`, ставит `failed` и печатает `[PASS]/[FAIL]`.
- Итог: `summary.json` (`runDir,target,generated,runStartedAt,durationSec,
  worldAudit,golden,scenarios`), `summary.txt`; `exit 1` при любом `failed`.
- Артефакты по сценариям имеют **разные схемы**: `s17-samples.json`
  `{cases:...}`, `s26b-samples.json` `{facts,wire}`, `s24a` `{menu,slotOps,wire}`,
  `s22-client-chunks.json` (массив), `s24-tab-samples.json` `{requests}`.

**`tools/testclient/golden.ps1`** [данные]: ключ
`SHA-256(scenario | server.jar | level.dat | profileHash)`; профиль — 16
отсортированных ключей `server.properties` + **константная** строка
`gamerules=doImmediateRespawn=true;doMobSpawning=false;randomTickSpeed=0`
(`golden.ps1:28-38`). Хранение — `E:\MineRust-data\golden\<scenario>\<key>\
{meta.json,samples.json}`. Статусы `hit|miss|wrote|refresh|skip`. Golden
сравнивает только выбранные поля: s17 (block states/items), s22 (loadedChunks),
s26b (состояния), s24-tab (start/length/matches). Время, sequence и wire
исключены намеренно.

**Мод** (`tools/testclient/mod`, Fabric) отдаёт по TCP JSON control-команды.
Полный список [данные]: `ping`, `look`, `key`, `scroll`, `observe`, `block`,
`connect`, `disconnect`, `wait` (тики), `chat`, `command`, `completion`,
`suggest`, `screenshot`, `creative`, `tp`, `shapes`, `hardness`, `light`,
`lightprops`, `digpacket`. `wait`/`TickQueue` — единственная тик-ориентированная
единица времени; остальное — миллисекунды и `Start-Sleep` в раннере.

**Схема сценария сегодня** [данные]: верхний уровень — `id`, `title`,
`playerA/B`, `controlPortA/B`, `instanceA/B`; далее сценарно-специфичные
блоки (`geometry`, `cases`, `placements`, `probes`, `steps`, `targets`,
`menu`, `commands`, `requests`, `messages`, `modes`, `poses`, `turns`, …).
Ожидания внутри кейсов: `expect`, `expectMid`, `taps` (только `s26b`),
`initial`, `reads`. `facts`/`wire` — это **выходные** артефакты, а не поля
сценария. Мёртвые поля: `s20.steps`, `s26b.observerStand`, `s16*.settleMs`,
`s22.settleMs`, `step30-light.{settleMs,viewDistance}`, `s13-gamemode-check.*`.

**`scenario-fill-expect.ps1`** [данные]: текстово заменяет **только**
`"expect": null`/`"expectMid": null` по фактам ванильного прогона; не умеет
`initial`, `reads`, `taps`; ломается на первом вхождении `"name"`.

**`record-s24-tab.ps1`** — ручной одноразовый рекордер с человеком за Tab;
**`run-live-step30.ps1`** — «одна команда»: предусловия (Java 25, порты,
GUI, точки света, replay-трейсы), golden s22/s26b/s17, свет, `lightprops`,
replay медленный/быстрый, `summary-step30.{json,md}`.

### 1.2. Крейт `parity`

[данные] `crates/parity/src`: `client.rs` (скриптовый клиент, `Step`),
`trace.rs` (hex/base64 трейсы), `diff.rs` (`diff_traces`, `normalize`,
`render_report`), `dump.rs` (декодер `trace-dump`), `proxy.rs` (записывающий
прокси), `replay.rs` (`schedule_from_rows`, `replay_diff*`, `run_replay_pair`),
`walk.rs` (скриптовый walk-бот), `steps.rs`, `env.rs`, `vanilla.rs`,
`preload.rs`. Бины: `mcproxy`, `trace-dump`, `replay-bot`.

Интеграционные тесты [данные]: ~50 файлов, большинство `#[ignore]` (ручные).
Готовые к CI без данных: `light_mask_fixture`, `light_update_fixture`,
`trace_dump` (self-skip), `live_vs_vanilla` (self-skip),
`build_template_v3` (2 из 3). Есть сравнения: `entity_stream_parity`,
`chunk_codec`, `section_map`, `heightmap_ids`, `registry_data_parity`,
`update_tags_parity`, `chunk_slice`, `join_window_ours`, `preload_measure` и др.

**Examples**: `chunk_weights`, `command_tree` (`--dump`), `light_compare`,
`light_dump`, `light_masks`, `light_pin`, `light_points`, `light_fixture`,
`light_update_fixture`.

**Фикстуры в репозитории**: `tests/fixtures/light_masks.json` (5 051 Б),
`tests/fixtures/light_updates.json` (101 702 Б). Больше крупных фикстур нет.

### 1.3. Юнит-тесты и бенчмарки

[данные] `cargo test --workspace`: `protocol` 170, `net` 344 (+20 tokio),
`parity` ~126 (55 ignored), `data` 48, `server` 64, `world` 51, `worldsave` 30,
`playerdata` 19, `bench` 4. `proptest!`/`criterion` **не используются**.
`tools/deslop.ps1` (обёртка `deslop-please`, всегда `exit 0`, allow-list
`tools/deslop-allow.json`). `crates/bench` — свой CLI (`capacity`, `paced`,
`streaming`, `load`, `priority`, `phase`, `visibility*`); `tools/tickbench` —
внешний пакет (wake-latency).

### 1.4. Окружение

[данные] Шаблон v3 `E:\MineRust-data\world-template-v3` (55 файлов), ванильный
стенд `E:\MineRust-data\vanilla` (порт 25566, RCON 25575, `spawn-protection=0`,
`random_tick_speed=3`, `difficulty=easy`, seed 12345). Живой мир копируется
из шаблона `Prepare-RunWorld`; старые — `world.stale-*`, `Prune-StaleWorlds`
оставляет 2. `world-audit.json` — снимок SHA-256/playerdata до запуска.
Защита путей: `save_dir` (Rust `playerdata::store` + PowerShell) не внутри
шаблона/стенда; шаблон менять нельзя. **нет** защиты `RunDir`/`GoldenDir`/
`reports`; `generate-reports.ps1` по умолчанию пишет в `generated/` в репо.
Очистка процессов: `run-live-step30.ps1` **только детектирует** чужие
процессы до запуска и убивает свои в `finally` (`Stop-ProjectProcesses`);
`run-scenario.ps1` — по никам клиентов и своему стенду. CI (`.github/workflows/
ci.yml`) — только `fmt`/`clippy`/`test` на ubuntu+windows, живые тесты не
запускаются.

---

## 2. Принципы GameTest: что уже есть

Источник принципов — публичная документация GameTest и наблюдаемые данные
(дерево команд, регистры). По каждому — «есть (где) / частично / нет».

| # | Принцип | Состояние | Где / чего нет |
|---|---|---|---|
| а | Декларативное описание теста | частично | Сценарии JSON декларативны, но логика — императивные `Invoke-S*`; ожидания только в `s26b` (`expect`/`expectMid`) |
| б | Тестовые структуры/шаблоны | частично | `geometry`/`fill`/`setblock` и шаблон v3; нет NBT-шаблонов и структурных блоков; `scenario-fill-expect.ps1` заполняет только ожидания |
| в | Тики как единица времени | частично | Мод `wait`/`TickQueue` в тиках; раннер ждёт мс и `Start-Sleep`; `/tick freeze/step/rate` не используется |
| г | Обязательные/необязательные тесты | нет | Все проверки обязательны; есть «факт-проверки», всегда `$true` (S24a, S27a `light_update`, S26b neighbor-rows) |
| д | Повтор нестабильных | частично | 2 попытки в проверках aim/pose (S14, S17); общего retry/`untilFailed` нет |
| е | Пакетный запуск и теги | частично | `-Scenarios`, `-Cases`; тегов нет, сценарии делят один мир последовательно |
| ж | Отчёт (JUnit/JSON) | частично | `summary.json` + разные `*-samples.json`; JUnit/XML нет, схемы артефактов разные |
| з | Проверки мира/инвентаря/сущностей | частично | Мод `block`/`observe`; инвентарь/playerdata через NBT; нет снимка/диффа диапазона блоков |
| и | Изоляция тестов | частично | Копия мира на прогон, per-nick каталоги; сценарии последовательны, параллели нет |
| к | Детерминизм | частично | `randomTickSpeed 0` в части сценариев; реальное время; ключ golden фиксирует сценарий+jar+level.dat+профиль, но не `game_rules.dat` |

### 2.1. Реальные недостатки (с примерами)

1. **Нет валидации схемы:** `Get-ScenarioFile` сверяет только `id`; дубликаты
   `id` молча берут первый файл; отсутствующие поля → `$null` и поздний сбой
   (аудит раннера).
2. **Мёртвые поля сценариев:** `s20.steps` не читается (сценарий зашит),
   `s26b.observerStand`, `s16*.settleMs`, `s22.settleMs`, `s13-gamemode-check.*`
   (аудит).
3. **Факт-проверки всегда проходят:** S24a «hotbar follows the wheel»,
   S27a «light_update is recorded», S26b «neighbour rows recorded» — не гейты.
4. **Размер и жёсткие пути:** `run-scenario.ps1` 6 870 строк; порты
   25565/25566/25571–25581 и `E:\MineRust-data` зашиты; одна машина.
5. **Golden покрывает 4 сценария** и исключает wire/таймингы; baseline s22/s26b
   устарел после `spawn-protection=0` (Step 31b), `s17` на диске пуст
   [данные: profile `d8c60d9a…` = `spawn-protection=16`], только `s24-tab`
   попадает в ключ.
6. **Профиль gamerules зашит и устарел:** константа использует
   `doImmediateRespawn/doMobSpawning/randomTickSpeed`, а живое дерево 26.3
   даёт `immediate_respawn/spawn_mobs/random_tick_speed` [данные §3]. Профиль
   не читает `game_rules.dat` шаблона, и `-VanillaGamerules` — opt-in.
7. **Схемы артефактов разные, JUnit нет** — сводку нельзя потребить машиной
   единообразно.
8. **`scenario-fill-expect.ps1` текстовый и хрупкий.**
9. **Атрибуция трейсов эвристическая** (по наличию пакетов/позиции), не по
   UUID/порту.
10. **Нет проверок отказов/нарушений протокола** и нагрузочного профиля как
    теста (см. §6).
11. **Пути:** нет защиты `RunDir`/`GoldenDir`/`reports`;
    `generate-reports.ps1` пишет в репо по умолчанию.
12. **CI без живых тестов**; `bench` smoke есть, parity — нет.

---

## 3. Ваниль как источник эталонов (пункт 3)

Всё ниже — **[данные]**, получено из записанных ванильных артефактов,
кода проекта и отчётов, а не по памяти. Живой сервер в этом шаге не
поднимался; семантика (что именно делает команда) помечена отдельно.

### 3.1. Дерево команд 26.3 (S21)

`parity/examples/command_tree.rs --dump` по ванильным трейсам S21
`2026-11-18_s21-l2-vanilla-step25-r1` и `…-l4-vanilla-step25-r1` [данные].

**Детерминированное управление временем есть в 26.3:**
`tick/{freeze,unfreeze,step,step/stop,step/time,rate,rate/rate,sprint,
sprint/stop,sprint/time,query}` (уровень 4; в l2-дереве `tick` отсутствует —
дерево фильтруется по правам), а также `time/{pause,resume,rate,rate/rate}` и
`time/of/clock/{pause,resume,rate,set,query}`. [вопрос] точная семантика
`tick sprint` и `time/of/clock` — по опыту.

**`test` (GameTest) присутствует** с подкомандами [данные]:
`test/{run,runmultiple,runthat,runthese,runclosest,runfailed,create,clearall,
clearthat,clearthese,locate,pos,resetclosest,resetthat,resetthese,stop,verify}`,
включая `runfailed/onlyRequiredTests` и `…/untilFailed/rotationSteps/testsPerRow`.

Новые для 26.3 корни, которых нет в старом списке проекта [данные]:
`compute`, `stopwatch`, `swing`, `rotate`, `version`, `waypoint`,
`fetchprofile`, `dialog`, `posteffect`, `fillbiome`, `perf`, `jfr`, `transfer`.

`place/template` присутствует [данные]; `execute/if/{block,blocks,data,
entity,items,loaded,predicate,score,slots,biome,dimension,function,stopwatch}`
присутствует.

### 3.2. Регистры в configuration

Декодирование `target/parity/join-vanilla.json` [данные] показывает в
configuration-state `minecraft:registry_data`:

`minecraft:test_environment`, `minecraft:test_instance`, плюс
`world_clock`, `timeline`, `block_transformer`, `dialog`, `sulfur_cube_archetype`
и др. Тест `registry_data_parity` подтверждает состав: **32 регистра,
432 записи** [данные, прогон в этом шаге].

Внутренние типы GameTest [данные, `reports/registries.json`]:
`minecraft:test_instance_type` = {`block_based`,`function`};
`minecraft:test_environment_definition_type` = {`all_of`,`clock_time`,
`difficulty`,`function`,`game_rules`,`timeline_attributes`,`weather`};
`minecraft:test_function` = {`always_pass`}.

Вывод: GameTest в 26.3 включён и доступен серверу из коробки; эталон
состояний можно снимать без мода.

### 3.3. Что можно эталонировать

| Механика | Детерминизм | Как снимать | Статус |
|---|---|---|---|
| Постановка/ломание, `setblock`/`fill` | точный | снимок block states диапазона | [данные: S17/S26b golden] |
| Свет (block/sky) | точный | `light` mod / блок света чанка | [данные: S27a/S27b] |
| Редстоун (провода, повторители, поршни, наблюдатели) | **[гипотеза]** точный при фикс. планировании тиков | `/tick freeze` + `/tick step N` + снимок | нужен опыт |
| Падающие блоки | **[гипотеза]** точный | `step N` + снимок | нужен опыт |
| Жидкости (потоки, источники) | **[гипотеза]** точный при одинаковом плане тиков; проверить | `step N` + снимок | нужен опыт |
| Растения, саженцы, водоросли, костная мука | **[гипотеза]** зависит от RNG; при `random_tick_speed=0` не растут | `random_tick_speed` + `step N` | нужен опыт |
| Огонь, распространение | статистический | серия прогонов | [гипотеза] |
| Спавн мобов | статистический | gamerule `spawn_mobs` | [гипотеза] |

### 3.4. Как читать состояние без клиента

- `save-all flush` → чтение `<world>/region/*.mca` **нашим** крейтом `world`
  (NBT/секции) — точные block states, без GUI [данные: `world_inspect`,
  `raw_palettes`].
- Серверные команды `execute if block/score/…`, `data get block`, `test`
  (GameTest) — быстрые проверки без чтения файлов [данные §3.1].
- Мод-клиент `block`/`observe`/`light`/`shapes`/`hardness` — точка в мире и
  факты клиента [данные §1.1].

### 3.5. Формат эталона и ключ

Предложение: эталон — **снимок состояний блока по диапазону** (палитра +
упакованные данные, как секция провода) или разреженный дифф от шаблона,
сжатие zlib; ключ = `SHA-256(сценарий | server.jar | level.dat |
game_rules.dat | профиль | seed)`. Обновление — `-RefreshGolden` (уже есть).
Сейчас golden хранит только выбранные поля; расширение — на снимок диапазона
(см. `docs/TESTING-PLAN.md`).

### 3.6. GameTest как оракул состояний

Запуск headless: `test run <id>` (и `runthese`/`runmultiple`) работают из
консоли/RCON, клиент не нужен [данные: `test` в дереве]. Что брать как
эталон: **состояния мира/тика**, не пакеты: (1) наши сценарии-фикстуры
повторяют структуру ванильного GameTest и сравнивают блоки после `step N`;
(2) `test run` на ванили даёт ответ «pass/fail» по своим тестам — как
дополнительный сигнал совместимости. Ванильные тестовые структуры в репо не
кладём; храним текстом «что/где/ожидание».

### 3.7. Опыты 36.0 (живые, ванильный 26.3)

Живые опыты проводились на отдельном стенде (копия шаблона, свой
`server.properties`, порт 25599) вне репозитория; скрипт стенда — во временном
каталоге, в git не попал.

**36.0.1 Gamerules.** Каждая команда `gamerule` из стенда/профиля/сценариев
выполнена на ванили, значение прочитано обратно (`gamerule <имя>`):

| имя в стенде | принимается? | читается обратно? | новое имя 26.3 |
|---|---|---|---|
| `randomTickSpeed` | **нет** («Incorrect argument for command») | — | `random_tick_speed` |
| `doMobSpawning` | **нет** | — | `spawn_mobs` |
| `doImmediateRespawn` | **нет** | — | `immediate_respawn` |
| `doDaylightCycle` | **нет** | — | `advance_time` |
| `doWeatherCycle` | **нет** | — | `advance_weather` |

Новые имена: `random_tick_speed` (шаблон `3`), `spawn_mobs` (`true`),
`advance_time` (`true`), `advance_weather` (`true`), `immediate_respawn`
(`false`) — команды установки/чтения работают.

**Вывод:** старые имена — **не псевдонимы**, команды молча не срабатывали
(раннер их не проверял). Значит, все прогоны, где ожидалось
`randomTickSpeed 0` (S26b, S27a, S27b), фактически шли при
`random_tick_speed = 3`; `doMobSpawning false` (S10/S11/S12/S14/S17/S18/S24/S26b/
S27) не применялся; `doImmediateRespawn true` (S10/S11/S12/S14, `-VanillaGamerules`)
не применялся. Кандидаты на изменение результата: S26b и S27b (лёд/растения при
случайных тиках), S17 (спавн мобов на платформе маловероятен). Профиль golden
(`golden.ps1:38`) хеширует старые имена, то есть устарел. Исправление — 36d.

**36.0.2 `tick`.** `tick freeze` → «The game is frozen»; `tick step 1` /
`tick step 20` → «Stepping N tick(s)»; `tick unfreeze` → «The game is running
normally»; `tick query` → состояние + целевой тикрейт + перцентили;
`tick rate 20` → «Set the target tick rate to 20.0 per second» (без аргумента
`tick rate` — неизвестная команда; запрос через `tick query`). Заморозка
останавливает мир (не только мобов).

**36.0.3 Детерминизм при freeze+step.** Один и тот же сценарий выполнен на
**двух свежих копиях** одного шаблона; последовательность проверок
`execute if block` совпала полностью (13 из 13), после `tick step 5`:

| класс | результат | точность |
|---|---|---|
| вода (источник на плоскости) | 1 блок за 5 тиков, одинаково в двух прогонах | точный при `freeze+step` |
| падающий песок | падает на опору, одинаково | точный |
| редстоун (лампочка от редстоун-блока) | загорается, одинаково | точный |
| огонь, растения (случайные тики) | не проверялись | [гипотеза] статистические |

**36.0.4 GameTest.** `test create exp 3 3 3` → «Created test setup for test
minecraft:exp»; `test run exp` → «No matches for selector 'minecraft:exp' of
type 'minecraft:test_instance'» (созданная структура не появляется в
загруженном реестре `test_instance`); `test locate` — неизвестная команда.
**Вывод:** встроенных `test_instance` на дефолтном мире нет; GameTest как
готовый оракул **непригоден из коробки**, требует своих test-структур
(datapack), которые мы не коммитим. Оставляем наш собственный слой снимков.

**36.0.5 Debug World.** `level-type=minecraft:debug` в `server.properties`
**отвергнут**: `[Worker-Main/WARN]: Failed to parse level-type minecraft:debug,
defaulting to minecraft:normal`. Запасной путь (подмена генератора в
`level.dat` копии) в этом шаге **не выполнялся**. Формула раскладки не снята
(нужен `level.dat`-писатель или чтение чанков сгенерированного debug-мира);
`blocks.json` = 1 286 типов / 35 723 состояния. Гипотеза владельца (сетка
~190×190, шаг 2) **не проверена**.

---

## 4. Единый формат тестов (пункт 2)

### 4.1. Что не хватает текущему JSON

Чтобы описывать: начальное состояние, создание фикстуры, действия игроков и
систем, ожидание N **тиков**, проверки блоков/инвентаря/сущностей/пакетов,
ожидаемые результаты (inline/golden/ваниль), условия успеха, обязательность и
retry, теги. Сегодня этого нет системно: ожидания — в кейсах отдельных
сценариев, времена — в мс, оракул — только golden для 4 сценариев.

### 4.2. Схема как расширение (обратно совместимо)

Не новый формат: те же ключи + необязательные блоки. `Invoke-S*` читают
легаси-поля как сейчас; новый ветка `Invoke-UnifiedScenario` включается только
при `schema >= 2`. Предлагаемые поля:

```jsonc
{
  "id": "s27b", "title": "...", "schema": 2,        // 1 = легаси (по умолчанию)
  "tags": ["light", "sky"],                          // теги набора
  "required": true,                                  // необязательный тест, если false
  "repeat": { "times": 3, "onFailure": "retry" },    // нестабильные
  "world": { "template": "v3", "clean": true, "saveDir": true, "seed": 12345 },
  "oracle": { "kind": "golden|inline|vanilla", "tolerance": 0 },
  "setup": [                                          // детерминированно, до клиентов
    { "geometry": "s27b" },                           // из geometry-файла
    { "fill": [126,200,-46, 178,200,-28, "minecraft:stone"] },
    { "tick": { "freeze": true } },
    { "gamerule": "random_tick_speed 0" }
  ],
  "timeline": [                                       // at = тики от старта окна
    { "at": 0,  "name": "place persist stone", "actor": "A", "action": "place",
      "item": "minecraft:stone", "target": [167,202,-46], "stand": [167.5,201,-43.5,180,17.2] },
    { "at": 20, "name": "break roof A", "actor": "A", "action": "break",
      "target": [133,202,-41], "stand": [133.5,203,-38.5,180,45] },
    { "at": 20, "action": "wait", "ticks": 40 },
    { "at": 60, "name": "late join", "actor": "B", "action": "join" }
  ],
  "assert": [
    { "name": "a_center", "kind": "block_light", "at": [133,201,-41], "expect": 0 },
    { "name": "after break roof", "kind": "block_light", "at": [133,201,-41], "expect": 15, "after": "break roof A" },
    { "name": "h_probe survives", "kind": "block", "at": [167,202,-46],
      "expect": "minecraft:stone", "after": "place persist stone" }
  ]
}
```

**Валидатор:** JSON Schema (`tools/testclient/scenario.schema.json`) +
`Test-ScenarioSchema` (PowerShell) — обязательные поля, типы, `at` не убывает,
ссылки `after` на существующие шаги, `id` уникален; ошибка до запуска.

**Версионирование:** целое `schema`; раннер поддерживает 1 (легаси) и 2
(расширение), неизвестное — ошибка. Ключ golden уже включает хеш файла
сценария, поэтому смена схемы автоматически инвалидирует baseline.

**Обёртка без переписывания `Invoke-S*`:** общий драйвер исполняет
`setup`/`timeline`/`assert` через уже существующие примитивы (`Add-Check`,
`New-*Cmd`, `Invoke-TestCmd`, `Read-Trace`, `Invoke-TraceDump`,
`Invoke-GoldenCompare`). `Invoke-S*` остаются как есть для легаси-сценариев;
миграция — по одному сценарию, через `ConvertTo-ScenarioV2` (офлайн, с
сохранением исходных полей до проверки).

### 4.3. Пример преобразования

**s26b (легаси → v2), фрагмент:**

```jsonc
// легаси
{ "id":"s26b", "geometry":[...], "cases":[
  { "name":"stair north", "kind":"stair", "approach":"...", "stand":[...],
    "hit":[...], "place":"minecraft:oak_stairs", "item":"...",
    "reads":["..."], "initial":{...}, "expect":{...}, "expectMid":{...}, "taps":1 } ] }

// v2
{ "id":"s26b", "schema":2, "tags":["placing","stairs"], "oracle":{"kind":"golden"},
  "setup":[{"geometry":"s26b"}],
  "timeline":[
    { "at":0, "name":"stair north", "actor":"A", "action":"use",
      "item":"minecraft:oak_stairs", "target":[...], "stand":[...], "taps":1 } ],
  "assert":[
    { "name":"stair north after", "kind":"block", "at":[...], "expect":{...},
      "expectMid":{...}, "after":"stair north" } ] }
```

**s27b (легаси → v2):** `steps[]` → `timeline[]` (поле `kind` → `action`),
`probes[]` → `assert[]` (`kind:"light"`, `expect`), `standA/standB` →
`setup.tick`/позы, `geometry` → `setup`, `oracle:{kind:"golden",tolerance:0}`,
`tags:["light","sky"]`. Полный пример — блок `schema:2` выше.

---

## 5. Протокольное тестирование (пункт 4)

Отдельное направление, не смешивать с симуляционным (§7).

**Уже есть** [данные]: `mcproxy` (запись всех пакетов: state/dir/имя/id/base64),
`trace-dump` (декодер/фильтры по имени и окну времени), `replay-bot`
(воспроизведение расписания + diff), `parity::diff_traces`/`normalize`/
`render_report`, golden (выбранные поля), examples `chunk_weights`/`light_*`,
бот `parity::Client` и bench-боты, `parity::walk`.

**Чего нет:** сравнение пакетов как **набора классов событий**
(порядконезависимо, с окнами времени); ожидание конкретного ответа;
сценарии **отказов и нарушений** (битый пакет, отсутствующий ack, превышение
размеров, повторная регистрация); нагрузочный профиль как тест; проверка
содержимого пакета помимо полей golden.

**Граница со слоем симуляционных тестов (внутри процесса, без сети):**
симуляционный слой работает на `net::game::Region`/`ChunkStore` и **фиктивных
игроках** (аналог GameTest), в `cargo test`, быстро и детерминированно:
блоки, инвентарь, свет, планирование тиков, команды. Протокольный слой —
настоящее TCP через `mcproxy`, настоящий клиент или бот; медленно и зависит
от сети/времени; проверяет кодирование/порядок/таймингы пакетов. Оба слоя
делят **описание** теста (`schema:2`): симуляционный адаптер транслирует
`timeline`/`assert` в прямые вызовы API, протокольный — в пакеты и чтение
трейсов. Не дублировать: то, что проверяется юнит-тестом кодека, не повторять
живым прогоном; golden — только для того, что нельзя точно вывести из
внутреннего состояния.

---

## 6. Слои L0–L4

| Слой | Что проверяет | Скорость | Детерминизм | Стоимость | Уже есть |
|---|---|---|---|---|---|
| **L0** байтовые/юнит | кодеки, кадры, свет, NBT, save | мс–сек | полный | низкая | да (cargo test) |
| **L1** симуляционные (in-process) | регион/чанк, правки, свет, тики, команды на фиктивных игроках | сек | полный | низкая | частично (`net::game` тесты, `replay_tests`, `entity_stream_parity` поднимает in-process сервер) |
| **L2** протокольные (бот+прокси+эталон) | пакеты, порядок/классы, окна, golden | мин | частичный (сеть) | средняя | частично (`parity`, `mcproxy`, golden, replay) |
| **L3** клиентские (мод, факты клиента) | клиентские факты: поза, инвентарь, свет, скриншоты | десятки сек | частичный (GUI) | высокая | да (`tools/testclient/mod`) |
| **L4** визуальная лаборатория (Debug World + скриншоты) | изображение настоящего клиента | мин | частичный (рендер) | высокая | нет |

L0/L1 должны запускаться в CI; L2/L3/L4 — по требованию/по расписанию.
`run-all` (§ TESTING-PLAN) — тонкая оболочка над L0–L3 с единым отчётом.

---

## 7. Визуальная лаборатория: Debug World (пункт 5)

1. **Включение.** В 26.3 `minecraft:debug` — зарегистрированный
   `worldgen/chunk_generator` [данные, `reports/registries.json`], т.е.
   `level-type=minecraft:debug` в `server.properties` должен приниматься.
   Запасной путь, если сервер откажет: правка `generator`/`level-type` в
   `level.dat` копии мира (опыт не проводился в этом шаге).
2. **Раскладка.** Debug World выкладывает **каждый block state** (`blocks.json`:
   1 286 типов, **35 723 состояния** [данные]) на плоскую сетку под барьером.
   Точная формула `(x,z) → состояние`, высота и спавн **не выводятся из
   данных** — их надо снять, сгенерировав debug-мир на ванили и прочитав чанки
   нашим крейтом `world` [гипотеза/вопрос; не выдумывать].
3. **Наш сервер.** Реализовать генератор debug-чанков без шаблона (формула →
   `state id` через наш кодировщик) и сравнить с ванильным
   `level_chunk_with_light` **по компонентам** (`chunk_weights`, diff). Это же
   — первая цель M6 (генерация чанков, `docs/M6-PLAN.md`).
4. **Обнаружение визуальных проблем без рендера MineRust.** Первично — точное
   сравнение **данных** чанка (покрывает свет/формы/состояния). Вторично —
   скриншоты настоящего клиента ванили и нашего сервера при одинаковой позе
   камеры, времени (`/time set`), погоде (`/weather clear`) и отключённых
   HUD/частицах (API мода: `screenshot`, `tp`, `observe`, `key`); метрика —
   доля пикселей выше порога + карта отличий; шум от анимаций/частиц/воды/
   облаков учитывать. Известный долг: наш сервер при входе не шлёт `set_time`/
   `game_event` погоды — сперва исправить, иначе сцены нестабильны.
5. **Сцены.** Блок-состояния (сетка Debug World), свет (S27a/S27b),
   игроки/поза, ступеньки/люки — 4–6 сцен; время прогона зависит от запуска
   клиента (десятки секунд на сцену) [гипотеза].
6. **Компактные метрики по блокам.** По клеткам сетки Debug World сравнивать
   состояние/форму/свет поодиночке — «сколько клеток не совпало и какие
   блоки», вместо картинки целиком.

---

## 8. Открытые вопросы

1. Структуры M6 — отдельный шаг (решение владельца, Шаг 35): подтверждает ли
   владелец сохранение «диффы поверх детерминированной генерации»?
2. Debug World: снимать формулу генерации (какой файл/режим) — можно ли
   поднять debug-мир на ванили в этом окружении?
3. Детализация `tick sprint`, `time/of/clock` — нужна ли для сцен.
4. Входят ли packet-level проверки отказов в объём L2.
5. Нужен ли JUnit-выход для CI или достаточно JSON.
6. Владелец больше не проверяет шаги вручную (решение 5): все «ручные
   проверки» заменяются автотестами; подтвердить список замен.

## 9. Статус реализации (Шаг 36)

- **36.0 опыты** — §3.7: gamerule-имена (старые отвергнуты), `tick`
  freeze/step/rate, детерминизм воды/песка/редстоуна на двух копиях,
  GameTest-пригодность, Debug World (`level-type` отвергнут).
- **36a честная отчётность** — сделано: `Add-Info`/`status` в
  `scenario-lib.ps1`; 10 факт-проверок переведены в INFO;
  `summary.json` получил `counts {asserts,passed,failed,info}` и
  `schemaWarnings`; валидатор предупреждений (`unified.ps1`,
  `Invoke-ScenarioWarnings`: дубликаты id, мёртвые и неизвестные поля, 9
  предупреждений на текущих сценариях); защита путей
  (`Assert-WriteOutsideRepo` для RunDir/GoldenDir/saveDir, предупреждение для
  report-путей).
- **36c формат** — частично: `tools/testclient/unified.ps1` (валидатор,
  `ConvertTo-ScenarioV2`, `Get-UnifiedPlan`, `Test-UnifiedParity`),
  `scenario.schema.json` (см. §4), v2-формы `scenarios/v2/s27b-light.json` и
  `scenarios/v2/s26b-stairs-trapdoors.json`; **структурный** паритет — 0
  расхождений. Живой драйвер `Invoke-UnifiedScenario` и живой паритет — не
  сделаны (нужен GUI-прогон).
- **36e run-all** — частично: `tools/testclient/run-all.ps1` (`-Quick`/`-Full`,
  JUnit, `Stop-ProjectProcesses`); `-Quick` выполнен (L0 fmt/clippy/test PASS,
  9 warnings, паритет s27b/s26b PASS, golden s24-tab hit, s17/s22/s26b miss).
  `-Full` не выполнялся (нужен живой стенд/GUI).
- **Не сделано в этом шаге:** 36b (часы мира/погода), 36d (пересоздание
  golden), живой паритет 36c, `-Full`.

### 3.8. Debug World, вторая попытка (37c)

`level-type=minecraft:debug` (имя генератора) отвергается; **принимается имя
пресета мира: `level-type=minecraft:debug_all_block_states`** — в журнале нет
`Failed to parse level-type`, сервер пишет «No existing world data, creating
new world» и готовит уровень. Вариант без префикса (`debug_all_block_states`)
не проверялся отдельно. Формула раскладки `(x,z) → состояние` **не снята**:
для этого нужен читатель произвольных block states из `.mca` (наш `world`
отдаёт сырой NBT секции, готового «блок в (x,y,z)» нет); следующий шаг —
временный дампер поверх `world::load_region` + палитра контейнера. Гипотеза
владельца (~190×190, шаг 2) не подтверждена и не опровергнута.

## 10. Статус реализации (Шаг 37)

- **37a** — сделано: имена gamerule заменены везде (17 вызовов в
  `run-scenario.ps1`, профиль `golden.ps1`, `golden.Tests.ps1`); новая
  `Set-VanillaGamerule` пишет правило, ждёт «now set to», читает обратно
  «currently set to» и падает при отличии/непринятии; `golden.ps1` включает
  SHA-256 фактического `game_rules.dat` в профиль (ключ изменился, эталоны
  стали miss — это ожидаемо, 37d); `golden.Tests.ps1` дополнен тестом на
  `game_rules.dat`; `problems.md` про лёд (26b) исправлен + урок.
- **37c** — сделано: `minecraft:debug_all_block_states` принимается; формула
  не снята (см. §3.8).
- **37f** — сделано: `run-all.ps1 -Resume` (state-файл, пропуск PASS-шагов) и
  `-DryRun` (план + предусловия + golden hit); `-Full` включает L0, golden
  audit, bot replay (при `MINERUST_REPLAY_S26B`) и все сценарии; одна команда
  для владельца — `docs/HANDOFF.md`.
- **37b, 37d, 37e, 37a.4** — не выполнены: 37b требует изменения пути входа
  (join `set_time`/часы) и своего шага с живой проверкой; 37d/37e/37a.4 —
  живые GUI-прогоны, которые запускает владелец.

### 3.9. Часы мира: живые данные (37b)

Проба `crates/parity/tests/step37_time_probe.rs` (`--ignored`): реальный vanilla
26.3, бот `parity::Client` входит и простаивает ~40 с, затем `advance_time=false`
и ещё ~40 с. Трейсы — `target/parity/step37-time-{true,false}.json`.

| состояние | join `set_time` | периодика | `game_time` (world age) |
|---|---|---|---|
| `advance_time=true` | 31 Б, `game_time=G`, часы `[(0,G),(1,G)]`, rate `1.0` | ~каждые 20 тиков, **9 Б**, часы `[]` | растёт: 1167 → 1359 за 40 с |
| `advance_time=false` | 31 Б, `game_time=G2`, часы `[(0,T),(1,T)]`, rate `0.0`, где `T` — **замороженный** часовой счётчик | так же ~20 тиков, 9 Б, часы `[]` | всё равно растёт: 1417 → 1599 |

Вывод: `game_time` — это **world age** (растёт каждый тик независимо от
`advance_time`); часы (id 0 и 1) несут `total_ticks` «времени суток» и `rate`,
которые при `advance_time=false` замирают (`rate=0.0`, `total_ticks`
не меняется). Периодическая рассылка с пустыми часами не прекращается.

Погода: в join-трейсе только `game_event 13` (start waiting for chunks), при
clear погодного `game_event` нет. Смена погоды (`/weather`) — долг.
`/time set day` — 21 Б, один час 25000 (`crates/protocol/src/packets/play.rs`);
`/time query gametime` на консоли отвечает «The game time is N tick(s)».

### 3.10. Часы мира: реализация (37b)

`net::game::clock::WorldClock` (atomics) двигается каждый тик; join шлёт
`set_time` с двумя часами, периодика — каждые 20 тиков с 0 часов; `/time set`
двигает `day_ticks`; `advance_time` в конфиге; `clock` в `world.json`.
Сценарий **S29** (ours-only, `-OursOps ClockA`) — 6/6 PASS: join 2 часа, рост
`game_time`, `/time set day` → 25000, `/time add day`, `/time query gametime`,
рестарт не сбрасывает. Смена погоды — отдельный долг (§3.11).

### 3.11. Погода: живые данные (37b, долг)

Проба `crates/parity/tests/step37_weather_probe.rs` (`--ignored`): vanilla,
`advance_weather=false`, бот в игре, консольные `/weather rain|thunder|clear`.

Оказалось: смена погоды — **непрерывный рам-переход**, а не одно событие.
На каждый тик перехода шлётся `game_event` **7** (уровень дождя) или **8**
(уровень грозы) со значением, меняющимся на `0.01` за тик, плюс `event 1`
(конец дождя) на некоторых границах. Наблюдённое:
- `weather rain`: `event 7` 0.01 → 1.0 за ~100 тиков; промежуточно `event 1`
  value 0;
- `weather thunder`: `event 8` 0.01 → … (до 0.6 за 60 тиков);
- `weather clear`: `event 7`/`8` идут вниз к 0; в конце `event 8 value 0`.
Сигнатура `game_event` = `u8 event + f32 value` (big-endian), например
`073f800000` = event 7, value 1.0.

**Вывод:** корректная погода требует потикового состояния `rain_level`/
`thunder_level` и рассылки событий 7/8 на каждом тике перехода — это отдельная
механика, не однострочная команда. Реализация оставлена долгом; данные и
формат пакета зафиксированы здесь.

## 12. Покрытие run-all (Шаг 38a)

**Quick** = L0 (cargo) + schema warnings + schema:2 parity + golden audit (без GUI).
**Full** = L0 + сборка релиза + golden audit + bot replay + запись ванильных
трейсов ядра выживания (`s30-s34`) + живые сценарии.

| механика | сценарий | Full | Quick | примечание |
|---|---|---|---|---|
| вход/углы/поза | s1, s1b, s2 | да | — | добавлены |
| взмах | s3 | да | — | добавлен |
| позы/присед/спринт | s5, s7 | да | — | s7 в survival (присед только там) |
| ломание creative/мгновенное/стадии | s9, s12, s14 | да | — | s12/s14 в survival + `-HardnessReport` |
| ломание (факты) | s6 | — | — | только факты, не гейт |
| вода/плавание | s8, s10, s11 | s10/s11 да | — | s8 нужен `-OursSpawnOverride` |
| установка блоков | s17 | да | — | |
| ступеньки/люки | s26b | да | — | |
| чат/вход/выход | s19, s20 | да | — | добавлены |
| команды | s21-l2, s21-time | да | — | s21-time — ключи/аргументы `/time` (38b.2); l4/nonop — отдельно |
| подсказки | s24-tab | да | — | |
| телепорт/чанки | s22 | да | — | |
| свет block/sky | s27a, s27b | да | — | `step30-light` — нужен `-LightPoints` |
| часы | s29 | да | — | мод `time`, `advance_time=false` |
| дубликаты имён | s15 | да | — | s15b/s15c — отдельно |
| сохранение мира/игрока | s13, s16a, s16b, s18 | да | — | s13-stop/gamemode — отдельно |
| RLE `.mrchunk` | юнит (`worldsave`) | L0 | да | |
| инвентарь | s17 (creative), s24a/b | s17 да | — | s24a/b vanilla-only |
| ядро выживания (данные) | s30–s34 (vanilla) | да | — | запись ванильных трейсов; ours — после реализации |

**Режим игры:** run-all запускает сценарии в creative (`-OursGameMode 1`),
кроме `s7`/`s12`/`s14` — они в **survival** (`-OursGameMode 0`): присед
отражается в позе только в survival (`spawn_metadata`), а dig-таймер и стадии
`block_destruction` требуют survival. Поэтому у сценариев свой game mode в
`run-all.ps1` (`$gameMode` в extras).

**Пропуски (осознанно):** `s4` (нужен RCON/vanilla), `s6` (факты), `s8`
(`-OursSpawnOverride`), `s15b/s15c` (варианты S15), `s21-l4`/`s21-nonop`
(иные op-уровни), `s24a`/`s24b` (vanilla-only, `throw` на ours),
`step30-light` (нужен `-LightPoints`), `s13-stop`/`s13-gamemode` (зависят от
предыдущего `s13` save).

**Bot replay** (38a.3): run-all сам ищет ванильный трейс (`s26b.*vanilla`,
`vanilla.*s22`) под `E:\MineRust-data\autotests` и выставляет
`MINERUST_REPLAY_S26B`/`MINERUST_REPLAY_S22`; SKIP только если трейса нет.

## 13. Debug World: формула раскладки (Шаг 38c)

Инструмент: `cargo run -p parity --example debug_world_dump -- <region_dir> --blocks <blocks.json>`
(читает `.mca` крейтом `world`, без сервера и сети; `--list` печатает ячейки,
`--rect x0 z0 x1 z1` — колонки). Живой прогон на полном мире:

- `level-type=minecraft:debug_all_block_states`, seed 12345, `DataVersion 5023`;
- мир `E:\MineRust-data\tmp\step36\debugdump-full` (2500 чанков), частичный —
  `debugdump`.

**Данные (полная сетка):**

- состояний в `blocks.json` — **35723**;
- непустых ячеек сетки — **35721** (35719 не-barrier + 2 состояния barrier),
  все совпали с `blocks.json` — **0 расхождений**;
- не размещены только `minecraft:air` (id 0) и `minecraft:cave_air` (id 18650) —
  эти две ячейки остаются пустыми. Шаг 40d подтвердил: `35723 − 35719 = 4` —
  ошибка счёта, потому что два состояния barrier (14380 `waterlogged=true`,
  14381 `waterlogged=false`) размещены как образцы в ячейках (151,261)/(151,263)
  и входят в 35721 непустую ячейку; отсутствуют ровно два состояния.

**Формула** (N — число состояний, `id` — индекс состояния):

- `rows = ceil(sqrt(N))` = **190**, `cols = ceil(N / rows)` = **189**;
- `col = id / 190`, `row = id % 190`;
- `x = 1 + 2*col`, `z = 1 + 2*row` (только нечётные), `y = 70`;
- барьерный пол — `y = 60` (barrier) по всей площади;
- границы сетки: `x 1..377`, `z 1..379`;
- spawn — `(0, 80, 0)` (`level.dat` → `Data.spawn.pos`), world border не задан
  (по умолчанию 29999984).

**Формат палитры 26.3** (важно для чтения): запись — строка `name` (нет свойств),
`{"": name}` (состояние по умолчанию) или `{"id": name, "properties": {...}}`.
Упаковка `data`: `bits = max(4, ceil(log2(palette_len)))`, `64 / bits` записей на
long, запись не переносится через границу long (формат с 1.16); старый
непрерывный битовый поток даёт мусор.

**S28-трейс:** сценария S28 в `run-scenario.ps1` нет; формула снята инструментом
из файлов мира (трейс для ванильного мира не нужен). Гипотеза «~190×190 шаг 2»
подтверждена измерением: 190 строк × 189 столбцов, шаг 2.

## 14. Ответы команды `/time` (Шаг 38b.2)

Сценарий `tools/testclient/scenarios/s21-time.json` (op level 2) прогнан на
ванильном 26.3 и на нашем сервере; компоненты `system_chat` сняты из трейсов
(`mcproxy/proxy-conn-*.jsonl`) и совпали **побайтно** (кроме зависящего от
прогона числа тиков):

| команда | ключ | аргументы (`with`) |
|---|---|---|
| `/time set day` | `commands.time.set.time_marker` | `["minecraft:overworld","minecraft:day"]` |
| `/time set <число>` | `commands.time.set.absolute` | `[{"":"minecraft:overworld"},{"":<тики>}]` |
| `/time add <число>` | `commands.time.set.absolute` | `[{"":"minecraft:overworld"},{"":<абс. тики>}]` |
| `/time add 1 day` (лишний токен) | `command.unknown.argument` | — (красная обёртка) |
| `/time query gametime` | `commands.time.query.gametime` | `[<int>]` |
| `/time query daytime` (нет ресурса) | `argument.resource.not_found` | `["minecraft:daytime","minecraft:timeline"]` |

Ошибки приходят в обёртке `{color:"red",extra:[<translate>],text:""}` и второй
строкой — контекст `command.context.here`. Раньше наш `/time add` отвечал
`commands.time.added` с дельтой и принимал лишний токен; исправлено.

## 15. Ядро выживания: запись ванильных трейсов (Шаг 40b)

`run-all -Full` запускает записывающий шаг **«survival vanilla traces s30-s34»**
на ванильном стенде (до сценариев на нашем сервере; пропускается, если вызваны
явные `-Scenarios`). Прямой запуск:

```
powershell -File tools/testclient/run-scenario.ps1 -Target vanilla `
  -Scenarios s30,s31,s32,s33,s34 -RunDir <dir>
```

`[string[]]`-переключатель через `-File` не разворачивается из нескольких
значений, поэтому список — одна строка с запятыми; `run-scenario.ps1`
разбивает её в начале. Артефакты: `<runDir>\mcproxy\s<NN>-samples.json`,
golden — `E:\MineRust-data\golden\step40`. Полные таблицы пакетов —
`docs/STEP40-VANILLA-TRACES.md`. Новые команды мода: `container_open`,
`container_close`, `container_click`, `use_item`, `drop`, `respawn`, `inventory`,
`items`, `vitals`.

## 16. Стенд: поток консольного лога (Шаг 40b)

Вывод ванильного сервера больше не перекладывается в файл через PowerShell-событие
`Add-Content`: под конкуренцией за файл событие могло замолчать, и ответы
геймрулов «пропадали» (геймрул при этом менялся). `Start-Stand` читает
собственный `logs\latest.log` сервера (удаляется перед стартом, чтобы не было
ложного `Done (`), а stdout/stderr всё ещё перенаправляются и дренируются.
`Set-VanillaGamerule` принимает ответ «is now set to» и «is already set to» и
делает до двух попыток записи/чтения. `Stop-Stand` копирует `latest.log` в
`<runDir>\vanilla-stdout.log` для артефактов.

Сценарии s30–s33 ставят на y=199 пол из `minecraft:bedrock`: без него игрок
после пролома падает и умирает (peaceful не спасает от урона падения), и
дальнейшие ключи атаки игнорируются.

## 17. Данные для S3: items.json и recipes.json (Шаг 41)

Два отчёта вне репозитория, оба нужны серверу для кликов:

- `reports/items.json` — `max_stack_size` и `max_damage` по каждому предмету;
  пишет сценарий `s35` командой мода `items_report` (публичный item API:
  `Item.getDefaultMaxStackSize`, `ItemStack.getMaxDamage`). В `run-all -Full`
  входит в записывающий шаг.
- `reports/recipes.json` — рецепты и item-теги из data-pack серверного jar;
  `tools/generate-recipes.ps1` кладёт `data/minecraft/recipe/*.json` и
  `data/minecraft/tags/item/*.json` в один JSON (сырой текст рецептов, чтобы не
  терять регистр ключей). Сервер берёт из него только 2×2 (shaped ≤2×2,
  shapeless ≤4 ингредиента).

Сервер читает пути из `items_report`/`recipes_report` (необязательные). Без
`items_report` клики игнорируются (неверный лимит стека испортил бы инвентарь);
без `recipes_report` слот результата пуст.

## 18. S3 на нашем сервере: сценарий s36 (Шаг 41)

`scenarios/s36-ours-inventory.json`, только `-Target ours`. Клиент входит в
creative (`-OursGameMode 1`), фикстура ставится реальным
`set_creative_mode_slot` (мод-команда `creative`), затем `/gamemode survival`
(клиент — op, `-OursOps BagOurs`), потому что 2×2-сетка есть только в
survival `InventoryScreen`; экран creative её не имеет.

Сценарий повторяет клики s31 и проверяет состояние инвентаря после каждого
шага, а также провод: ровно **два** `container_set_slot` слота 0 (state 2 и 3)
и 12 serverbound `container_click`. `run-all -Full` добавляет s36 в список
сценариев нашего сервера и передаёт `-ItemsReport`/`-RecipesReport`.

## 19. Сохранение инвентаря: все слоты и компоненты (Шаг 42a)

Player NBT `Inventory`: хотбар `0..=8`, основной `9..=35`, броня `100..=103`,
оффхенд `-106`; сетка крафта не хранится. `minecraft:damage` пишется в
`components`, неизвестные сетевые компоненты — hex в `minerust_raw_components`
(читаются обратно, ваниль игнорирует). Неизвестные ключи записи сохраняются
слиянием. Тесты: `playerdata` round-trip (damage/raw/старая запись/броня/
оффхенд), `inventory` mapping/`component_facts`. Живой restart-сценарий —
долг (отчёт 42).

## 20. `add_entity` по байтам (Шаги 42b/43a)

Раскладка из записей (S1/S1b игрок, s30 предметы): `id VarInt`, `UUID`, `type
VarInt`, `x/y/z f64`, `velocity` (нулевая — 1 байт `0x00`, ненулевая — 3×i16
BE), `pitch/yaw/head u8`, `data VarInt`. Нулевые образцы (47/48 Б) и движущиеся
предметы (52/53 Б) различаются ровно на 5 байт скорости; значения velocity
совпадают с `set_entity_motion` тех же id. Порядок углов подтверждён позой S1b.
Кодек исправлен и побайтно проверен на 6 образцах (2 игрока, 4 предмета).
Масштаб i16 по этим записям не установлен (`unverified`, опыт 43c-б).

## 21. Уровни `run-all` (Шаг 42e)
- `-Quick` — L0, schema warnings, schema:2 parity, golden hit, hygiene (без GUI).
- `-Standard` — живой быстрый набор (`s1,s12,s17,s21-time,s27a,s29,s36`:
  поза, копание, установка, команды, свет, часы, S3), цель ≤ 25 мин; запускает
  L0/build/golden/replay. Замер на расширенном наборе (12 сценариев) — 47 мин,
  поэтому список урезан до категорий владельца.
- `-Full` — все сценарии (как раньше).
- `-Tags` — фильтр по `tags` из JSON сценариев (schema:2), например
  `-Tags pose` или `-Tags dig,place`; включает живой путь.
Время каждого шага уже пишется в `summary-all.md` (колонка `ms`).

## 22. Тайминг-тесты (Шаг 44a)

Тесты, проверяющие реальные сроки, помечены `#[ignore = "timing"]` и идут
**последовательно** отдельным шагом run-all `L0 timing tests`
(`cargo test --workspace -- --test-threads=1 --ignored the_first_flush
the_thread_stops a_two_bot_smoke_paced a_final_flush_times_out`), после основной
параллельной сюиты, без повторов. Остальные тесты параллельны. Список:
`the_first_flush_is_nine_then_the_vanilla_paced_tail`,
`the_thread_stops_on_request_within_the_timeout`,
`a_two_bot_smoke_paced_run_keeps_its_deadlines`,
`a_final_flush_times_out_while_the_queue_stays_full`.

## 23. Диск и данные (Шаг 44.0)

`tools/cleanup-data.ps1` (`-Report` по умолчанию; `-Apply -Class A`; `-WhatIf`;
`-Keep N`) и `tools/test-cleanup-data.ps1` (защита путей). Классы A/B/C — в
`AGENTS.md`. Профиль сборки `[profile.dev]`/`[profile.test]` =
`line-tables-only`, `incremental=false` (`target\debug` 118 ГБ → 2.3 ГБ).
Автоуборка run-all: держит 3 последних run-каталога (сводки — в `summaries\`),
удаляет сырые трассы зелёных сценариев, `world.stale-*` — 2 последних.

## 24. Перезапуск инвентаря (Шаг 45b)

Сценарий `s37-ours-inventory-restart.json` (`s37`), ours-only, в `-Standard`.
Фикстура (креатив-команда мода, `-OursGameMode 1`): повреждённая деревянная
кирка (damage 10) в хотбаре 36, камень в основном 9, шлем в броне 5, щит в
оффхенде 45, `minecraft:unbreakable` в хотбаре 37 и damage 10 + unbreakable в
основном 11. Проверки:

- грациозный `stop` → лог `player saves flushed`, все слоты совпали;
- неизвестный компонент (`unbreakable`) пережил грациозный рестарт;
- hard kill после автосейва (`-OursAutosaveTicks 40`) → все слоты совпали и
  неизвестный компонент на месте;
- `gamemode survival` (клиент — оператор, `-OursOps SaveOurs`), экран
  `InventoryScreen`, лог в сетке 2×2, `container_close` → сетка пуста, лог
  вернулся в инвентарь (ванильное поведение снято пробой `s45close`).

Клиент перезапускается после каждого рестарта сервера (quickPlay подключается
при запуске). Сетка и результат в файл не пишутся (`saved_slots` не хранит
слоты 0..=4).

## 25. Данные предметов (Шаг 46a)

Два ванильных (не ours) сценария для сбора данных, не в `-Standard`:

- `s46a` — `RCON` (`Invoke-StandRcon`, уровень 4) + `/tick freeze|step`.
  Строит платформу `fill`, чистит мир `kill @e[type=!player]`, вызывает
  `/summon minecraft:item` с Motion/без, снимает `add_entity`/`set_entity_motion`
  из трассы и `/data get entity` (Pos/Motion/Age/PickupDelay). Проверяет время
  жизни (`Age:5995s` + `tick step 10`) и слияние. **`/tick step` не выполняет
  слияние** — слияние меряется при обычном ходе времени.
- `s46d` — клики `clone` (mode 3) и `quick_craft` (mode 5) через мод.
  Caveat: если `stateId` клика устарел, сервер отвечает `container_set_content`
  (resync) и клик не применяет — для чистых ответов нужен актуальный `stateId`.

Данные и таблица — `docs/STEP40-VANILLA-TRACES.md`, таблица 6.

Шаг 47a добавил `s47a` (слияние: 2 камня, `tick step 1` до 60, расстояния
0.0–1.25, 3 повтора, лежит/падает) и `s47drop` (20 ломаний камня алмазной
киркой, чтение дропа в окне `PickupDelay`). Оба — в ванильном шаге `survival
vanilla traces` (`-Full`). Правило: слияние/физику мерить по одному `tick step
1`, не одним вызовом `tick step N`.

