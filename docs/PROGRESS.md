# PROGRESS.md — прогресс проекта

Полный план: `ARCHITECTURE.md` (раздел 8 — этапы M0–M10).
Правила для агента: `AGENTS.md`.

**Текущий этап: Шаг 77 — 77a/77b/77c сделаны; 77d частично. Проект временно заморожен 24.12.2026 (см. `docs/STATUS.md`).**

## Архив (шаги 1–36)

Исторические записи вынесены дословно (хеши коммитов не менялись):

- [`archive/PROGRESS-steps-1-15.md`](archive/PROGRESS-steps-1-15.md) — M0–M4.x и шаги 1–15.
- [`archive/PROGRESS-steps-16-25.md`](archive/PROGRESS-steps-16-25.md) — шаги 16–25.
- [`archive/PROGRESS-steps-26-36.md`](archive/PROGRESS-steps-26-36.md) — шаги 26–36.

## Шаг 37: правила 26.3, часы мира (данные), golden-профиль, resume (4.12.2026)

### 37a — имена gamerule и честная проверка (сделано)

- Заменены все старые имена новыми: 17 вызовов в `run-scenario.ps1`
  (`doImmediateRespawn`→`immediate_respawn`, `doMobSpawning`→`spawn_mobs`,
  `randomTickSpeed`→`random_tick_speed`), профиль `golden.ps1:38`
  (`immediate_respawn=true;spawn_mobs=false;random_tick_speed=0`),
  `golden.Tests.ps1`.
- `Set-VanillaGamerule` (`run-scenario.ps1`, рядом с `Invoke-VanillaConsole`):
  пишет `gamerule <имя> <знач>`, ждёт в `vanilla-stdout.log` «Game rule …
  is now set to», затем `gamerule <имя>` и сверяет «currently set to <знач>»;
  бросает при отсутствии ответа или отличии. Хелпер `Wait-LogMatch` читает
  новые байты лога. Все `Invoke-S*` используют его через общий сетап.
- Ключ golden: `Get-GoldenProfileHash`/`Get-GoldenKey` принимают
  `-GameRulesPath` и добавляют SHA-256 фактического `game_rules.dat` шаблона;
  `golden.Tests.ps1` проверяет, что изменение файла меняет ключ. Следствие:
  все эталоны стали **miss** (ключ изменился) — пересоздание в 37d.
- `problems.md`: запись про лёд (26b) исправлена (правило не срабатывало) +
  урок «команда, ответ которой не проверяется, молча не работает».
- **37a.4 (живые перепрогоны S26b/S27a/b/S10/S11/S12/S14/S17/S18/S24/S3) не
  выполнены** — нужен GUI-стенд.

Ожидаемое влияние (не перепроверено живым прогоном; `[гипотеза]`):

| сценарий | правило, которое раньше не срабатывало | эталон мог измениться? |
|---|---|---|
| S26b | `random_tick_speed 0` | да: раньше лёд/растения при тиках 3 — случайность; теперь тики 0 |
| S27a | `random_tick_speed 0` | вероятно нет (свет не зависит от тиков) |
| S27b | `random_tick_speed 0` | возможно (лёд `d_ice`) |
| S10, S11, S12, S14 | `spawn_mobs false`, `immediate_respawn true` | маловероятно на коротких фикстурах |
| S17, S18, S24 | `spawn_mobs false` | маловероятно (камень/креатив) |
| S3 | нет | нет |

### 37b — часы мира и погода — СДЕЛАНО (погода только clear)

- Данные (`join-vanilla.json` + проба `step37_time_probe.rs`): join `set_time`
  31 Б (два часа), периодика каждые 20 тиков 9 Б с 0 часов; `game_time` —
  world age, растёт всегда; часовой счётчик замирает при `advance_time=false`
  (`rate=0.0`); погодного `game_event` при clear нет.
- Реализация: `net::game::clock::WorldClock` (atomics), общий `Arc` в
  `GameConfig`/`World`/`Scheduler`; join `set_time` сразу после `game_event 13`;
  периодика каждые 20 тиков; `/time set` двигает часы; конфиг `advance_time`
  (true); `world.json` `clock{game_time:i64, day_time:i32}` (атомарно,
  `serde(default)`, загрузка/запись на graceful stop). Тесты: `clock.rs` (3),
  `meta.rs` (round-trip), join-тесты net/server обновлены.
- **S29** (`s29-clock.json`, ours-only, `-OursOps ClockA`): 6/6 PASS —
  join 2 часа, рост `game_time`, `/time set day` → 25000, `/time add day`,
  `/time query gametime`, рестарт не сбрасывает (`861 → 1469`).
  `advance_time=false` покрыт юнит-тестами.
- **`/time add|query`** — сделано: дерево команд (`time add`, `time query
  gametime|time`), числовой `parse_time` (`<n>`, `<n>t`, `<n>s`, `<n>d`),
  ответы `commands.time.added` / `commands.time.query.*`; юнит-тест.
- **Долг:** смена погоды (`/weather`) — оказалась потиковым рамом событий 7/8
  (см. `docs/TESTING.md` §3.11); отдельная механика, не реализована.

### 37c — Debug World (проверка)

`level-type=minecraft:debug_all_block_states` **принимается** (имя пресета, не
генератора); `minecraft:debug` отвергается. Формула раскладки не снята (нужен
дампер block states из `.mca`). Гипотеза ~190×190 не подтверждена.

### 37d/37e — golden и живой паритет — СДЕЛАНО

- **37d:** эталоны `s17/s22/s24-tab/s26b` пересозданы с новым ключом 37a.2 и
  сейчас **hit** (полный прогон `2026-12-04_193246`: golden все hit). s27a/s27b
  не golden-способны — проходят inline-проверками.
- **37e:** `Invoke-UnifiedScenario` (обёртка в `unified.ps1`) и флаг
  `run-scenario.ps1 -Unified`: для s27b/s26b загружается `scenarios/v2/…`,
  валидируется строго, проверяется совпадение плана (`Test-UnifiedParity`), и
  запускается **та же** legacy-логика на том же golden. Живые прогоны:
  - `s27b -Unified` — 2 parity-чека PASS + все legacy PASS, 0 failed;
  - `s26b -Unified` — 2 parity-чека PASS, golden **hit, 0 diff(s)**, 0 failed.
  Вёрдка/значения совпадают с legacy; `Invoke-S*` не переписаны.

### 37f — run-all `-Resume`/`-DryRun` (сделано)

`tools/testclient/run-all.ps1`: `-Resume` читает `run-all-state.json`
(`step → PASS`) и пропускает пройденные шаги; `-DryRun` печатает план,
проверяет отсутствие чужих процессов, наличие релизных бинарей и golden
hit/miss; `-Full` включает L0, golden audit, bot replay (при
`MINERUST_REPLAY_S26B`) и все сценарии (S13, S15, S16a/b, S17, S18, S21, S22,
S24-Tab, S26b, S27a, S27b, S29). Команда для владельца — `docs/HANDOFF.md`.
- **Исправление после первого запуска владельцем:** `-Full` теперь собирает
  релизные `server.exe`/`mcproxy.exe`/`trace-dump.exe` (иначе
  `Assert-RunnerBinaries` отказывал из-за устаревшего после RLE `mcproxy.exe`);
  дочерний сценарий запускается через `Start-Process` с редиректами (нативный
  stderr больше не бросает `NativeCommandError`); `-Resume` без `-RunDir`
  продолжает самый свежий прогон; отсутствующий сценарий (S29 до 37b) — SKIP;
  ops-сценариям передаются `-OursOps`/`-VanillaOpsLevel`.
- **Второй запуск владельца выявил ещё три бага** (исправлены): (1) `dump.rs`
  `read_rows` падал на оборванной последней строке живого трейса — теперь
  последняя строка без завершающего `\n` может быть неполной и пропускается
  (с предупреждением), внутренняя битая строка по-прежнему ошибка (тест
  `a_torn_last_line_is_ignored_but_an_inner_one_is_not`); (2) `Test-S16MrChunk`
  принимал только `.mrchunk` v1, а писатель давно пишет v2 — теперь v1 и v2;
  (3) `run-all` ждал сценарий через `Start-Process -Wait`, и `-Wait` зависал
  навсегда, если дочерний powershell умирал, а осиротевший клиент держал
  унаследованный handle редиректа — теперь опрос `HasExited` с таймаутом и
  `Stop-ProjectProcesses` до/после каждого сценария.
- **Доводка по живому прогону владельца (Шаг 37):** (1) `Assert-RunnerBinaries`
  стал зависимостным (server.exe — по графу server, mcproxy/trace-dump — по
  графу parity), правка `parity/dump.rs` больше не метит server устаревшим;
  (2) релиз пересобирается при каждом `-Full` (`-Always` для шагов сборки);
  (3) run-all запускает сценарий через `$LASTEXITCODE` (`Start-Process
  -PassThru` в PS 5.1 даёт пустой `ExitCode` при редиректе и метил PASS как
  FAIL); (4) перед каждым (пере)запуском сценария каталог `scenarios\<id>`
  очищается (грязный `save_dir` ломал S16); (5) `-OursDevGeometry`
  авто-подставляется и для s18 (был пропущен); (6) golden s22 сравнивает
  `loadedChunks` с допуском max(12, 5 %) (потоковая метрика), а golden s17 не
  сравнивает `selectedSlot` (у ours намеренно другой сетап хотбара, 24a).
  Итог полного живого прогона `-Full -Resume` (`2026-12-04_193246`): **PASS=20,
  FAIL=0, SKIP=2** (JUnit tests=22, failures=0, skipped=2). SKIP — `bot replay`
  (не задан `MINERUST_REPLAY_S26B`) и `s29` (37b не реализован). Все 11 живых
  сценариев (s13, s15, s16a, s16b, s17, s18, s21-l2, s22, s24-tab, s26b, s27a,
  s27b) прошли; golden s17/s22/s24-tab/s26b — hit.

### Gate (Шаг 37)

`cargo fmt --all --check` — 0; `cargo clippy --workspace --all-targets --
-D warnings` — 0; `cargo test --workspace` — 0; все затронутые `.ps1`
проходят парсер PowerShell. Тест (в) не менялся.

## Шаг 38: покрытие run-all, хвосты часов, Debug World, ядро выживания (6.12.2026)

Решение владельца: формальная таблица «старый→новый эталон» не нужна (одна
строка в `TESTING.md`); S29 — через мод-команду «время клиента»; формула Debug
World — инструментом в `crates/parity/examples`; погода — позже; обёртка
schema:2 — ок; механика без сценария в run-all не считается сделанной.
Порядок: ядро выживания → M6 (генерация) → структуры → мобы.

### 38a — покрытие run-all (сделано)

- Матрица «механика → сценарий → Quick/Full» и пропуски — `docs/TESTING.md` §12.
- В `-Full` добавлены: s1, s1b, s2, s3, s5, s7, s9, s10, s11, s12, s14, s19,
  s20. Пропуски осознанны: s4, s6, s8, s15b/c, s21-l4/nonop, s24a/b
  (vanilla-only), step30-light, s13-stop/gamemode.
- Bot replay: run-all сам ищет `s26b.*vanilla`/`vanilla.*s22` и выставляет env;
  SKIP только если трейса нет.
- **Полный `-Full`**: первый прогон `PASS=24 FAIL=3` (s7/s12/s14), затем разбор.
  Причина — run-all гнал **все** сценарии в creative (`-OursGameMode 1`), а
  s7/s12/s14 — survival (`spawn_metadata` кладёт позу приседа только в
  survival; dig-таймер и стадии `block_destruction` — тоже). Исправлено:
  s7/s12/s14 запускаются с `-OursGameMode 0`; `-Full -Resume` дал
  **PASS=27 FAIL=0 SKIP=0** (`E:\MineRust-data\autotests\run-all\step38-full`);
  s7 — 8/8, s12 — 20/20 в survival (проверено отдельно). Затем добавлен
  `s21-time` — итог **PASS=28 FAIL=0 SKIP=0** (`...-resume3`).

### 38b — хвосты часов (сделано)

- Мод-команда `time` (`TimeCommand.java`): `{gameTime, dayTime}` клиента
  (`Level.getGameTime()` / `getOverworldClockTime()`), зарегистрирована.
- S29 переписан на мод: клиент видит рост gameTime и dayTime, `/time set day`
  (dayTime≈25000), `/time add day` (≈50000), `/time query gametime`, рестарт
  сохраняет, `advance_time=false` (конфиг патчится перед рестартом) замораживает
  dayTime и оставляет gameTime растущим. **8/8 PASS** (`s29-clock-r10`).
- `/time add|query` реализованы ранее (37b). **38b.2: ключи и аргументы
  сверены с ванилью** — новый сценарий `s21-time` (op level 2) прогнан на обоих
  таргетах. Ваниль 26.3:
  - `/time set <day|noon|night|midnight>` → `commands.time.set.time_marker`
    с `["minecraft:overworld","minecraft:<маркер>"]`;
  - `/time set <число>` и `/time add <число>` → `commands.time.set.absolute`
    с `[{"":"minecraft:overworld"},{"":<абсолютные тики>}]`;
  - `/time query gametime` → `commands.time.query.gametime` с `[<int>]`;
  - неизвестный query-аргумент (`daytime`) → `argument.resource.not_found`
    с `["minecraft:<арг>","minecraft:timeline"]`;
  - лишний токен (`/time add 1 day`) → `command.unknown.argument`.
  Ошибки — в красной обёртке `{color:"red",extra:[...],text:""}`.
  **Исправлено:** раньше `/time add` слал `commands.time.added` с дельтой (и
  принимал лишний токен); теперь наши ответы совпадают с ванилью побайтно
  (кроме зависящего от прогона числа). Тесты — `net::game::commands`.

### 38c — Debug World (сделано)

`level-type=minecraft:debug_all_block_states` принимается (37c). Инструмент
`crates/parity/examples/debug_world_dump.rs` читает `.mca` крейтом `world` (без
сервера/сети) и снял формулу на полном мире (`debugdump-full`, seed 12345,
`DataVersion 5023`, 2500 чанков):

- `rows = ceil(sqrt(N)) = 190`, `cols = ceil(N/rows) = 189` (N = 35723);
- `id = col*190 + row`, `x = 1 + 2*col`, `z = 1 + 2*row`, `y = 70`;
- барьерный пол `y = 60`; границы x 1..377, z 1..379; `spawn (0,80,0)`;
  world border не задан;
- 35721 непустая ячейка, **35719/35719 совпали с `blocks.json` (0 расхождений)**;
  не размещены только `air` (0) и `cave_air` (18650).

Данные — `docs/TESTING.md` §13. Сценария S28 в harness нет; формула снята
инструментом из файлов мира (трейс ванильного мира не нужен). Гипотеза
«~190×190 шаг 2» подтверждена измерением (190 строк × 189 столбцов, шаг 2).

### 38d — ванильные данные для ядра выживания (не выполнено)

Сбор трейсов A/B по дропу/подбору/инвентарю/инструментам/урону/смерти/голоду
не проводился. `docs/SURVIVAL-PLAN.md` написан на именах пакетов из
`packets.json` и структурах проекта; поля помечены `[гипотеза]` до сбора 38d.

### 38e — план ядра выживания (сделано)

`docs/SURVIVAL-PLAN.md`: этапы S1–S6 (дроп, подбор, инвентарь/клики,
инструменты, урон/смерть/респавн, голод/еда), пакеты, что есть/с нуля,
`[гипотеза]` 50–80 шагов, риски, тесты L0–L3, сценарии, вопросы. M6-этапы
переименованы в M6.1–M6.10, порядок «ядро выживания → M6» в `docs/M6-PLAN.md`.

### Gate/не выполнено (Шаг 38)

- Rust-код менялся только примером `debug_world_dump` (38c); gate
  fmt/clippy/test — 0 (проверено на текущем дереве). `.ps1` парсятся; мод
  собирается (`gradle build`).
- Полный `-Full`: **PASS=28 FAIL=0 SKIP=0** (после правки режима s7/s12/s14
  и добавления `s21-time`).
- **Не выполнено:** 38d (данные выживания). 38b.2 — сделано.

### Блокер 38d — ванильные данные выживания (не выполнено)

Нужно снять ванильные A/B трейсы по 6 темам (дроп, подбор, инвентарь/клики/
крафт, инструменты/время копания/прочность/`/give`, урон/смерть/респавн/
регенерация/голод/еда, переходы режимов). Две попытки и причина:

1. **Существующий мод-клиент.** Он умеет `digpacket`, `key`
   (up/down/left/right/jump/attack/use/pick/hotbar/scroll/look), `observe`,
   `tp`, `session`, `time`, `creative`. Дроп/подбор/использование предмета/урон
   частично снимаемы, но **нет команды клика по слоту инвентаря** и нет отправки
   `container_click`, поэтому инвентарь/клики/крафт без новой мод-команды снять
   нельзя.
2. **Без мода (ванильные команды через RCON/консоль).** Дроп блоков даёт
   `add_entity`, но подбор и клики инвентаря инициирует **клиент**, а не консоль;
   снять их без клиента невозможно.

Вывод: 38d — отдельный крупный шаг. Нужны (а) мод-команда «клик по слоту /
окно инвентаря» и отправка `container_click`, (б) мод-команды «использовать
предмет N мс» и «выбросить», (в) сценарии A/B на ванили по 6 темам с распаковкой
компонентов. Вопрос владельцу: делать это отдельным шагом (и какой объём крафта
— только 2×2 или 3×3), или взять иной источник данных. `docs/SURVIVAL-PLAN.md`
написан на именах пакетов и `[гипотеза]` до сбора 38d.

## Шаг 39: страница GitHub, аудит файлов и истории, гигиена, README (6.12.2026)

### 39a — аудит (анализ, ничего не удалено)

Индекс: 408 файлов; крупнейший — `docs/PROGRESS.md` 430 120 Б; **нет** файлов
>500 КБ, нет отслеживаемых `.exe/.dll/.jar/.zip/.jsonl/.mca/.dat/.nbt`, нет
`reports/`, `autotests/`, `golden/`, `clients/`, `save_dir/`, `world-template/`,
`target/`, `node_modules/`, `graphify-out/`, нет `server.toml`/`server-ops.toml`
(они на диске, но в `.gitignore`). История: `git count-objects -vH` = 31.15 MiB;
крупнейшие блобы — старые `graphify-out/` (238 блобов, ~23.4 МБ, до 1.16 МБ);
игровых файлов/конфигов в истории не было. Секретов нет (шаблоны `ghp_`,
`github_pat_`, `AKIA`, `BEGIN * PRIVATE KEY`, `xoxb-`, `sk-` — 0; `gitleaks`/
`trufflehog` не установлены). Спорное: `light_updates.json` — сырые ванильные
payload'ы (hex), 101 КБ; остальные фикстуры — числа/наблюдения. Личные пути:
`tools/testclient/New-ClientLaunch.ps1` (`C:\Users\<user>\...`) и dev-скрипты
(`E:\MineRust-data\...`). **Решение владельца (39-доп):** личные пути заменены
на `$env:APPDATA`/`$env:LOCALAPPDATA`; `E:\MineRust-data` в скриптах — значение
по умолчанию `$env:MINERUST_DATA` (описано в `tools/testclient/README.md`).
`light_updates.json` оставлен, происхождение — `docs/SOURCES.md`.

**Очистка истории (`graphify-out/`) НЕ выполняется — решение владельца:**
это граф нашего кода, не секрет и не данные Mojang; ~31 МБ; переписывание
сломало бы хеши коммитов в документах. См. `docs/REPO-AUDIT.md`.

### 39b — гигиена (сделано)

`tools/check-repo-hygiene.ps1` проверяет **индекс**: файл >1 МБ, запрещённые
расширения (exe/dll/jar/zip/jsonl/mca/dat/nbt/…), запрещённые каталоги
(reports/autotests/golden/clients/save_dir/target/node_modules/graphify-out/
world-template), корневые `server.toml`/`server-ops.toml`, шаблоны секретов.
Исключения — `tools/hygiene-allow.json`. Тест
`tools/test-check-repo-hygiene.ps1` (7 кейсов, положительные и отрицательные)
проходит. Подключено к `run-all -Quick` и `-Full` и к CI (`.github/workflows/ci.yml`,
pwsh на ubuntu/windows). `.gitignore` дополнен игровыми/бинарными шаблонами.

### 39c — README (сделано)

`README.md` переписан (EN) и добавлен `README.ru.md` (со ссылками друг на
друга): статус (M5 закрыт, M6/ядро выживания — план), «что работает»,
«чего нет», быстрый старт (`cargo build --release`, `server.toml` из
`server.example.toml`, свой клиентский jar, `world_dir`/`save_dir`), тесты
L0–L4 и `run-all`, архитектура (9 реальных крейтов), документация, план,
лицензия, юридическая оговорка. Убрано устаревшее: статус M1, «Rust client and
launcher» как существующие, несуществующие крейты (`worldgen`, `ecs`, `sim`,
`scheduler`, `client`, `launcher`), «closes on login (M2)». Клиент/лаунчер —
только в Roadmap.

### 39d — лицензия и мета (сделано)

`LICENSE` — MIT (совпадает с `Cargo.toml` `license = "MIT"`), copyright tvin4
2026. Крейты не публикуются: добавлен `publish = false` (8 крейтов, `bench`
уже имел). Description/repository наследуются из workspace; keywords/categories
не нужны для непубликуемых крейтов.

### 39e — About и темы (сделано через gh)

`gh` авторизован как `tvin4`. Выставлено описание (без «client»/«launcher»/
«game engine», ≤350 символов): «Vanilla-compatible Minecraft Java Edition server
written in Rust (protocol 26.3): world loading, block editing, lighting,
persistence, commands. Work in progress.» Темы: minecraft, minecraft-server,
minecraft-protocol, rust, voxel, multithreading, minecraft-java-edition,
game-server. Homepage пустой. «Multithreaded» в About не вынесено (одна
регион-полоса), но тема `multithreading` подтверждена кодом (Tokio, потоки
диска/писателя, region pool).

### 39f — проверка (сделано)

Обе README: по 24 ссылки, все относительные существуют. Чистый клон
(`git clone`, коммит `6ad3c83`) собирается `cargo build --release --offline`
(1m39s). `E:\MineRust-data` в README — пример пути, не требование.

### 39-доп — закрытие страницы GitHub и гигиены (6.12.2026)

`docs/PROGRESS.md` разделён: актуальные шаги 37–39 здесь, шаги 1–36 дословно
в `docs/archive/PROGRESS-{1-15,16-25,26-36}.md` (хеши коммитов не менялись,
ссылки обновлены в `docs/HANDOFF.md` и README). Авторство: все 490 коммитов —
`tvin4 <131000757+tvin4@users.noreply.github.com>`, личного адреса нет.
CI: последние прогоны зелёные (два красных были из-за само-теста гигиены,
исправлено); cargo кэшируется (`Swatinem/rust-cache@v2`), данные Mojang не
нужны — тесты с трейсами помечены `#[ignore = "requires the owner's ..."]`,
`run-all` шаги SKIP. GitHub security: secret scanning и push protection
включены; Dependabot alerts и security updates включены через API. Репозиторий
публичный; About/темы/лицензия подтверждены `gh repo view`. Решения владельца:
историю не чистить, `light_updates.json` оставить, личные пути убрать,
картинки не добавлять. Подробности — `docs/REPO-AUDIT.md`, `docs/SOURCES.md`.

### Gate/итог Шага 39

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace` — 0 (один раз `the_first_flush_is_nine_then_the_vanilla_paced_tail`
упал под параллельной нагрузкой, отдельно и при повторе — PASS; флейк).
Гигиена — OK. Коммиты: `.gitignore`, hygiene, `publish=false`, аудит, README,
README.ru. Force-push/историю не трогал.

## Шаг 40: расширение мода и ванильные данные ядра выживания (7.12.2026)

**Шаг 40a — команды мода (сделано).** Новые файлы
`InventoryCommands.java`, `ItemStacks.java`, `SurvivalReadCommands.java`; в
`TestClientMod`/`CommandDispatcher`/`Json` добавлена регистрация и JSON-хелперы.
Команды: `container_open` (реальный `InventoryScreen`), `container_close`,
`container_click` (slot/button/mode через `MultiPlayerGameMode.handleContainerInput`),
`use_item N` (еда), `drop` (Q/Ctrl+Q через `dropItem`), `respawn`
(`LocalPlayer.respawn()` → `client_command` PERFORM_RESPAWN), `inventory`
(слоты 0..45, курсор), `items` (сущности-предметы вокруг), `vitals`
(health/food/saturation/dead/gameMode/pos). Сборка `gradle build --offline` —
SUCCESS. Сигнатуры 26.3 сверены по Loom named jar без `-c` (`ContainerInput`,
`handleContainerInput`, `dropItem`, поля меню).

**Шаг 40b — ванильные данные 38d (сделано).** Записывающие сценарии
`s30`–`s34` прогнаны на ванильном стенде; таблицы 1–6 (id, имя, поля, hex),
golden и «что не установлено» — `docs/STEP40-VANILLA-TRACES.md`. Итоги
подтверждены живой трассой: ItemStack 26.3 = count,item,компоненты; режимы
`ContainerInput` 0/1/2/4/6; action 0/2/3/4/5; формула времени копания (шесть
случаев); `set_health` = f32,VarInt,f32; респавн `client_command` 0 →
`respawn`; `game_event` 3 = смена режима. `pickup_all` требует пустой слот и
непустой курсор; `set_cursor_item` в клиентских путях инвентаря не приходил.

**Стенд (сделано по ходу).** Чтение stdout ванильного сервера переведено на
`logs\latest.log` (PowerShell-событие `Add-Content` могло замолчать под
конкуренцией за файл — геймрулы «не принимались»); `Set-VanillaGamerule` терпит
«already set to» и делает до двух попыток; `-Scenarios` принимает список через
запятую; пол сценариев s30–s33 — `bedrock` на y=199 (иначе падение и смерть).

**Шаг 40c — план (сделано).** `docs/SURVIVAL-PLAN.md` переписан по фактам:
статус 38d закрыт, подтверждённые поля/пакеты по этапам S1–S6, стоимость
относительно шага 24, сценарии в run-all, открытые вопросы. `docs/M6-PLAN.md`:
порядок «ядро выживания → генерация → структуры → мобы» сохранён, долги 2–3
ссылаются на данные 40.

**Шаг 40d — Debug World (сделано).** Повторный разбор полной сетки
(`debug_world_dump`, 2500 чанков) показал: неразмещённых состояний **два** —
`minecraft:air` (0) и `minecraft:cave_air` (18650). Арифметика
`35723 − 35719 = 4` ошибочна: два состояния barrier (14380 `waterlogged=true`,
14381 `waterlogged=false`) размещены как образцы в (151,261)/(151,263) и входят
в 35721 непустую ячейку. Исправлено в `docs/TESTING.md` §13 и `docs/M6-PLAN.md`.
Вопрос владельцу — в отчёте.

**Реализация сервера не начата** — это следующий этап (S1+S2 или S3).

### Gate/итог шага 40

`cargo fmt`, `cargo clippy --workspace`, `cargo test --workspace` — 0.
`run-scenario -Target vanilla -Scenarios s30,s31,s32,s33,s34` — все 5 сценариев
без упавших проверок (`summary.json`). Записывающий шаг добавлен в
`run-all -Full`. Пуш `main` (fast-forward).

## Шаг 41: ядро выживания, S3 — инвентарь и клики (7.12.2026)

**41a — реализовано.** Протокол: `ContainerClick` (sb 18) и `ContainerClose`
(sb 19); 26.3 шлёт **hashed** предсказания (`HashedStack`: item+count+хэш
компонентов), не ItemStack — разбор и байтовые тесты на 12 кликах s31.
Сервер: окно 0 (46 слотов), `state_id`, серверный курсор, режимы
PICKUP/QUICK_MOVE/SWAP/THROW/PICKUP_ALL, крафт 2×2 из `reports/recipes.json`
(shaped со сдвигом + shapeless, теги), `container_close` возвращает сетку,
ответы `container_set_slot`/`container_set_content`; результат крафта
отправляется отдельным пакетом при изменении сетки (наблюдение трейса s31).
Новые данные: `reports/items.json` (сценарий `s35`, мод
`items_report`) и `reports/recipes.json` (`tools/generate-recipes.ps1` из
data-pack серверного jar). Конфиг: `items_report`, `recipes_report`.

**41a.9 — сценарий.** `s36` (`-Target ours`): creative-фикстура, `/gamemode
survival` (op), клики s31; проверено состояние после каждого шага и ровно два
`container_set_slot` слота 0 (state 2/3). В `run-all -Full`.

**41b.** S33: окна голода/регенерации/смерти привязаны к `gameTime`
(мод `time`), не к секундам. Обновлены `SURVIVAL-PLAN`, `MECHANICS`, `TESTING`,
`DECISIONS`, `STEP40-VANILLA-TRACES` (разбор `add_entity`).

**Не сделано (долги, явно):** 41a.8 — сохранение всех 46 слотов с
компонентами (playerdata всё ещё только хотбар, без компонентов); `CLONE` и
`QUICK_CRAFT`; выброс/подбор как сущности (S1/S2); дополнения 41-а/б/в
(наблюдатель `take_item_entity`, физика по тикам, слияние/время жизни) — они
относятся к S1/S2 и будут сняты перед кодом этих этапов. Найден долг:
`protocol::AddEntity` пишет `data` до поворотов и не имеет `movement`, а 26.3
пишет movement (3×i16), затем повороты, затем data (нужен отдельный шаг).

### Gate/итог шага 41

`cargo fmt`, `cargo clippy --workspace`, `cargo test --workspace` — 0.
`s36` на нашем сервере — 15/15 PASS (включая байтовые ответы). Полный
`run-all -Full` (2026-12-07_144917): **PASS=40 FAIL=0 SKIP=0 INFO=0 FLAKY=0**,
4078.5 с; s30–s35 (ванильные данные) и s36 — PASS. `run-all -Full` — см. отчёт
шага.

## Шаг 42: провенанс, сохранение инвентаря, AddEntity, уровни (7.12.2026)

**42.0 — провенанс (сделано).** `AGENTS.md`: запрет `javap -c`/декомпиляторов/
тел методов; `javap` без `-c` — только сигнатуры. `docs/SOURCES.md` — таблица
того, что читалось `javap -c` в шагах 40–41, что подтверждено записями
(`container_click`/`HashedStack` — 12 кликов s31; результат-слот/state_id;
pickup_all; THROW button 1) и что помечено `unverified` (THROW button 0,
раскладка `add_entity` до 42b, масштаб movement, close с полным инвентарём).
Комментарии с внутренними именами ванили заменены описанием поведения.

**42a — сохранение инвентаря (ядро сделано).** `SavedItem` расширен
`damage`/`raw_components`; сохраняются все слоты окна 0 в нумерации player NBT
(хотбар 0..8, main 9..35, броня 100..103, оффхенд -106; сетка не хранится).
`damage` → `components`, неизвестные сетевые компоненты → hex в
`minerust_raw_components`; неизвестные ключи старой записи сохраняются.
Тесты: `playerdata` round-trip (все слоты/damage/raw/старая запись/броня/
оффхенд), `inventory` mapping. **Живой restart-сценарий (graceful + hard kill)
не выполнялся** — см. «Не сделано».

**42b — `add_entity` (сделано, без изменения кода).** По 4 записям
(S1/S1b игрок, s30 предмет) подтверждена раскладка `id, uuid, type, x/y/z,
data, pitch, yaw, head, tail`; `AddEntity` верен, прежние сверки проходили не
«по нулям». 52/53-байтовые варианты того же type 72 с 5 лишними байтами
`unverified` и не используются. Диссертационная `movement`-раскладка удалена.

**42e — уровни (код сделан, прогон см. отчёт).** `run-all -Standard` (быстрый
набор), `-Tags` по schema:2 `tags`; теги добавлены 12 сценариям; время шагов в
summary.

**Не сделано (явно):** 42a.3 живой restart-сценарий; 42c (A/B-записи подбора,
физики по тикам, summon/слияние/время жизни, close с полным инвентарём,
CLONE/QUICK_CRAFT); 42d (таблица физики и план S1/S2 по данным 42c); 42f —
README-раздел про внешние jar/reports (частично уже есть). Причина — объём
шага; предложено разбить (см. отчёт).

### Gate/итог шага 42

`cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test
--workspace` — 0; hygiene — OK. `run-all -Standard` (запущен до урезания
списка, 12 сценариев): **PASS=21 FAIL=0 SKIP=2 INFO=0 FLAKY=0**, 2831.1 с
(~47 мин), run dir `…\autotests\run-all\2026-12-07_171544`; s36 — PASS.
Поэтому `-Standard` урезан до `s1,s12,s17,s21-time,s27a,s29,s36` (категории
владельца) с целью ≤ 25 мин; повторный замер — в отчёте.

## Шаг 43: add_entity по записям, оракул мира, каталог (7.12.2026)

**43a — `add_entity` (сделано).** Гипотеза владельца подтверждена записями:
скорость — 1 байт `0x00` при нуле, иначе 3×i16 BE; порядок `id, uuid, type,
x/y/z, velocity, pitch/yaw/head, data`. Нулевые (47/48 Б) и движущиеся (52/53 Б)
пакеты одного type 72 различаются ровно на 5 байт; velocity совпадает с
`set_entity_motion` тех же id (26/49/37). Кодек `AddEntity` исправлен
(velocity, без `tail`), побайтные тесты на 6 образцах; все L0/parity зелёные.
Масштаб i16 — `unverified` (нужен опыт 43c-б); угол «ненулевая скорость с
ведущим 0x00» не записан — `unverified`, декодер предпочитает нулевую форму.

**43e — дизайн симуляции (сделано, план).** `docs/SIMULATION-DESIGN.md`:
единица параллелизма, границы регионов и варианты слияния, что не
параллелится, тест детерминизма (1/2/4/8 потоков, один вход → один снимок),
связь с оракулом 43d, что есть/нужно, этапы 100–165 шагов, риски, вопросы.
Каталог 43d не заполнен, поэтому пункты, зависящие от опыта, помечены
`[нужен 43d]`.

**43b.3 — THROW button 0 (сделано записью).** В s31 добавлен клик throw
button 0: снят ровно один предмет (сущность `stick×1`, в слоте остался 1),
затем button 1 очистил слот; 13 кликов, golden s31 обновлён. Оба режима
`verified`.

**43b.2 — замер `-Standard` (сделано).** Урезанный список (7 сценариев):
**1297.1 с (21.6 мин)**, сценарии все PASS; L0 `cargo test` упал на двух
тайминг-флейках под нагрузкой (`the_first_flush_is_nine_then_the_vanilla_paced_tail`,
`the_thread_stops_on_request_within_the_timeout`) — отдельно оба PASS. Свод
`PASS=17 FAIL=1 SKIP=0`.

**43b.1 / 43c / 43d — не выполнялись в этом проходе:** живой restart
инвентаря, A/B-данные предметов (а–е), прототип оракула и каталог. Причина —
объём; шаг предложено разбить, чтобы 43c (данные) шёл отдельно перед S1/S2
(Шаг 44).

## Шаг 44: диск, тайминг-тесты, перезапуск, данные предметов (8.12.2026)

**44.0 — диск (сделано).** Измерение: `target\debug` = 117 959 МБ (incremental
52 670 + deps 63 586), release 852 МБ; данные: autotests 36.5 ГБ, traces 4 ГБ,
testclient-natives 1.5 ГБ, tmp 1.2 ГБ, клиенты 468 МБ, gradle-home/dist 0.7 ГБ,
миры/stale ~0.5 ГБ. Причина 116 ГБ — полный debuginfo у тестовых бинарников +
incremental. Инструмент `tools/cleanup-data.ps1` (`-Report`/`-Apply -Class A`/
`-WhatIf`/`-Keep`, защита путей) + `tools/test-cleanup-data.ps1`. Класс A
выполнен: `target\debug`, `tmp`, mod build, логи/скриншоты клиентов —
**освобождено ~116 ГБ** (свободно 105.7 → 212.6 ГБ). Профиль: `[profile.dev]`/
`[profile.test]` = `line-tables-only`, `incremental=false`; `target\debug`
2 315 МБ, полная отладочная сборка ~90 с. Автоуборка run-all: retention 3
последних run-каталога (сводки сохраняются в `summaries\`), сырые трассы
зелёных сценариев удаляются, `world.stale-*` — 2 последних; база run-all
8561 → 586 МБ. Класс B (autotests/traces) — только отчёт, ждём решения.

**44a — тайминг-тесты (сделано).** `#[ignore = "timing"]` на
`the_first_flush_is_nine_then_the_vanilla_paced_tail`,
`the_thread_stops_on_request_within_the_timeout`,
`a_two_bot_smoke_paced_run_keeps_its_deadlines`,
`a_final_flush_times_out_while_the_queue_stays_full`; отдельный шаг run-all
`L0 timing tests` (`cargo test --workspace -- --test-threads=1 --ignored …`)
после основной, без повторов. `-Quick` зелёный (PASS=8 FAIL=0).

**44b / 44c / 44d — не выполнялись в этом проходе.** Живой restart инвентаря,
данные предметов (в),(д),(а),(б),(г),(е), бюджет ресурсов. Причина — объём;
следующий проход: 44b, затем 44c (в),(д) и т.д., Шаг 45 — оракул/каталог.

## Шаг 45: класс B диска и завершение 44 (8.12.2026)

**45a — диск, класс B (сделано).** `tools/cleanup-data.ps1 -Apply -Class B` по
политике владельца: последние 3 записи на сценарий (`sNN`), всё, чьё имя
встречается в документах, и `run-all` (его держит автоуборка). Показаны топ-10
по размеру и «оставлено по ссылкам», затем удалено 318 записей на **22 973 МБ**
(журнал `cleanup-20261208-021900.log`). Класс A добрал `target\debug` (после
пересборки) и `.opencode\node_modules` (53 МБ, ignored и воспроизводим) — ещё
2 667 МБ. Итог: репозиторий **1 406 МБ**, данные **13 930 МБ**, свободно
**243.4 ГБ**. Класс C не тронут. `testclient-natives` (1.5 ГБ) и
`gradle-home`/`gradle-dist` (0.7 ГБ) оставлены: воспроизводимы, но ускоряют
живые прогоны и offline-сборку мода (объяснено). Класс B сверх `autotests`
(`step40-*`, `live-repro-p2`, `world-window-p*`) — предложение, ждём решения.

**45b — перезапуск инвентаря (сделано).** Новый сценарий `s37` (ours-only, в
`-Standard`): фикстура кладёт кирку с `minecraft:damage`, камень, шлем, щит,
`minecraft:unbreakable` и damage+unbreakable через реальный креатив-путь;
грациозный `stop` и hard kill после автосейва — все слоты и оба компонента
совпадают; затем `gamemode survival`, лог в сетку 2×2, `container_close` —
сетка пуста, лог в инвентаре. Попутно (не было известно): клиент шлёт
компоненты с **префиксом длины**, а сервер — без; наш сервер эхо-слал
serverbound-байты и клиент не мог декодировать `container_set_content` после
рестарта. Добавлен `canonical_component_patch` (protocol) и ответ на закрытие
окна (`close_grid` теперь возвращает предмет в хотбар-первым порядком и шлёт
изменённые слоты с инкрементом state id, как ваниль). Данные — в
`STEP40-VANILLA-TRACES.md` (таблица 5), решения — в `DECISIONS.md`.

**45c / 45d — не выполнялись** (Шаг 45 остановлен после 45b; данные перенесены
в Шаг 46).

## Шаг 46: данные предметов (8.12.2026)

**46a — быстрые данные (частично/сделано).** Новые сценарии `s46a` (ванильный
стенд: RCON + `/tick freeze/step`, платформа строится `fill`) и `s46d` (клики).
Снято (таблица 6 в `STEP40-VANILLA-TRACES.md`):

- **(ж)** id: 675/676/677/678 по порядку спавна (+1), пакеты в том же порядке,
  id **не переиспользуются** после `remove_entities`. «Предмет+игрок в одном
  тике» и «id после перезапуска» — не снято.
- **(з)** `/summon` без Motion → скорость 0 (`add_entity` 1 байт `0x00`),
  default `Age=0`, `PickupDelay=0`; с Motion предмет едет и останавливается.
- **(в)** время жизни 6000 тиков; `PickupDelay`: `/summon` 0, Q 40, генерация 10;
  слияние — **`/tick step` не сливает, обычные тики сливают**; 0.0 слилось,
  1.0 нет, 0.4–0.8 гонка чтения, порог `unverified`.
- **(д)** CLONE/QUICK_CRAFT последовательности сняты, но сервер отвечал
  `container_set_content` (resync): клик шёл с `stateId=0` при серверном 3+ →
  ответы CLONE/QUICK_CRAFT **не установлены** (точная причина — устаревший
  `stateId`).

**46b–46e — не выполнялись** (см. отчёт шага 46).

## Шаг 47: уточнения данных предметов (8.12.2026)

**47a — вопросы к 46a (сделано).** Новые ванильные сценарии `s47a` (слияние по
одному тику) и `s47drop` (дроп при ломании блока).

- **Слияние** (по одному `/tick step 1`, 3 повтора): лежащие камни сливаются на
  40-м тике, падающие — на 10-м; 1.0 — не слились, 0.8 слились (порог между
  0.8 и 1.0, `unverified`); `PickupDelay`/`Age` тик не меняют. `/tick step N`
  одним вызовом слияние не даёт — правился вывод 46a.
- **Дроп при ломании блока** (алмазная кирка, 20 повторов): `PickupDelay=10`,
  `Age=0`, `Motion=(±~0.1 случайно, +0.2, ±~0.1)`; дальше воздух (drag 0.98,
  гравитация 0.04). Предметы шаблона мира имеют `PickupDelay=0` — образец «10»
  из 46a это дефолт блочного дропа.
- **E:** (только чтение): 953.9 ГБ всего, 173.6 свободно; проект — 14.9
  (data) + 17.2 (projects), остальное чужое (obsvideo 144.8, SteamLibrary 75,
  instances 62.5, Fortnite 51, temp 48 ГБ …). Падение свободного места не наше.

**47f — диск, класс B у корня данных (сделано).** Сначала показан список с
проверкой ссылок в `docs/*.md`/`problems.md`/`README`/`AGENTS.md`; оставлены
5 каталогов со ссылками (`live-repro-p2` 611 МБ, `step45-comp-vanilla` 62,
`step45-close-vanilla` 31, `step45-probe` 30, `live-repro` 0); удалены 47
без ссылок — **освобождено 1 483 МБ** (журнал `cleanup-rootB-20261208-222541.log`,
защита пути). Итог: repo 3 813 МБ, data **13 588 МБ**, свободно 174.9 ГБ.

**47b — (д) CLONE/QUICK_CRAFT (сделано), (ж) не выполнялось.** Сценарий `s47b`
+ мод-команда `state` (`containerMenu.getStateId()`). Клиентский `stateId` в
креативном экране **0** и не меняется после `container_set_content` → ванильный
сервер отвечает на клики **`container_set_content` (resync)**, не
`container_set_slot`. Последовательности CLONE (`slot 36, button 2, mode 3`) и
QUICK_CRAFT (`start 9/0, add 10/1, 11/1, end −999/2, mode 5`) сняты; CLONE
работает локально (курсор `stone ×10`). Таблица 6. (ж) «предмет+игрок в одном
тике» и «id после перезапуска» (два клиента / рестарт стенда) — не выполнялось.

**47c–47e — не выполнялись** (см. отчёт шага 47).

## Шаг 48: данные предмета для шага 49 (9–10.12.2026)

**48a — физика предмета (сделано, кроме i16-масштаба и частоты пакетов).**
Новые ванильные сценарии `s48phys`, `s48water`, `s48collide` (20 полос на
серию, `/tick step 1` + подтверждение роста `gametime` через `Step-StandTick`;
без этого ~1 из 4 чтений попадало до тика).

- **Земля.** `Pos += Motion`, затем `mx' = mx·f·0.98`; f: grass/stone 0.6,
  ice 0.98, blue_ice 0.989, soul_sand 0.4. Независимая серия x=0.2 даёт ту же
  долю 0.588. Воздух: `my' = (my−0.04)·0.98`; посадка: y=200.0, my=0,
  OnGround=1.
- **«Сон» покоящегося предмета.** На земле при `|v_h| < 0.003` физика идёт
  только на тиках `(age + entityId) % 4 == 0`; между ними `my -= 0.04`, Pos и
  трение стоят. Порог проверен свипом (0.003 — ещё активен, 0.0025/0.002/0.001
  — сон). Полная остановка при `|v| < sqrt(1e-7) ≈ 3.2e-4`: move() не двигает
  Pos, трение продолжает применяться. Подтверждено и в живом времени без
  `/tick freeze`.
- **Вода.** `mx' = mx·0.9702`, `my' = (my + 0.0005)·0.98` (проверено от −0.5:
  −0.48951, −0.4792298, …), предел всплытия ~0.0245; стена бассейна режет x до
  105.875 (полуширина 0.125).
- **Коллизии.** Стена x=101 → x=100.875, mx=0; потолок y=201 → y=200.75,
  my=0; угол режет x и z; щель x=100/102 → x=101.875. Полуширина предмета
  0.125, высота 0.25.
- **i16-масштаб и частота пакетов — заблокировано**, см. `problems.md`:
  в trace `set_entity_motion` не сопоставляется с `/data get Motion`, id,
  вероятно, переиспользуются после `kill`. Нужен односущностный trace с
  метками тиков или клиентский счётчик.

Артефакты: `E:\MineRust-data\step48a-phys5`, `step48a-water2`,
`step48a-col3`; таблицы 7.1–7.6 в `docs/STEP40-VANILLA-TRACES.md`.

**48a-4 — броски (сделано).** Сценарии `s48throw-q/-all/-move/-death`
(мир замораживается на дроп, поэтому Age=0). Q: одна сущность `Item.count=1`, `PickupDelay=40`,
Pos = ноги+(0,1.32,0), `Motion = look·0.3 + (0,0.1,0)` + разброс; Ctrl+Q — то же, `count=64`;
в движении скорость ходьбы не добавляется; смерть — `count=64`, `PickupDelay=40`, `my=0.2`,
горизонталь ±~0.5. Артефакты `step48a-throwq2`, `step48a-throw3`, `step48a-death3`; таблица 7.7.

**48b — пикап (сделано).** Сценарии `s48pickup`, `s48pickup2`, `s48quickcraft`.
`take_item_entity` = VarInt itemId, collectorId, count; count — размер стака (1/64).
Порядок: take → `container_set_slot` (slot 36) → `remove_entities`; отдельного
звукового пакета нет. Пакет получают **все трекающие** (A и B в двухклиентном
тесте), не только собиратель. Радиус 1.4/1.5; PD0 — сразу, PD40 — на 40-м тике;
частичный подбор (32 из 64) take-пакета не даёт, только `container_set_slot` +
`set_entity_data`; полный инвентарь блокирует, creative берёт, spectator нет.
Survival QUICK_CRAFT: stateId=3, 64 камня разложены 32/32 в слоты 10/11.
Не проверено: пикап после смерти; `take_item_entity` для дальнего наблюдателя.

**48c — слияние и время жизни (частично).** Сценарий `s48merge`. `PickupDelay=32767` —
sentinel: такие предметы не сливаются (d=0.8/0.85 за 60 тиков), а PD 0/5/10/20/39/40/41
сливаются на 40-м тике. Порог: 0.8/0.85/0.9/0.95 — слияние на 40 (3/3), 1.0 — нет;
граница (0.95,1.0]. Слияние проверяется раз в 10 физических тиков, покоящийся предмет
тикает раз в 4 game tick → 40, падающий → 10. Лимиты: 40+40/10+10/1+1 не сливаются
(сумма > max), count 1+1 сливается. Age 6000 — точный деспавн (5995 → 5 шагов,
5990 → 10). Не сделано: вода/лава (смерть/пакеты/звук), закрытие окна с полным
инвентарём, id после рестарта, положительные контроли лимитов 64/16.

**49b — формат скорости (не определён).** Сценарий `s49vec`: 9 Motion × 3 повтора,
плюс оси и Rotation. Нулевой Motion — 1 байт `00`, ненулевой — 6 байт; поворот не
влияет. 3×i16 не сходится (у [0.5,0,0]/[0,0.5,0]/[0,0,0.5] первый short одинаков
−1537; [0.5,0,0] и [3,0,0] не пропорциональны); перебор 15/14/13/10-битных упаковок
с общим масштабом даёт ошибку > 0.55. `set_entity_motion` после тика тоже нелинейно
меняет первый short. Декодер не добавлен; что снимать — в problems.md. id после kill
**не переиспользуются**: 588..607 (+1), затем живые 608..627. Таблица 7.10.

**49c — остаток данных (сделано частично).** `s49fluid`: вода — всплытие без гибели
(y 200.50→201.14 за 60 тиков), падение с 210 в воду без гибели; лава — Health 1/Fire 300
на 1-м тике, remove_entities + sound на 2-м. `s49window`: при полном инвентаре курсор
возвращается в освободившийся слот; если слот снова заполнить — при закрытии дропается
1 item (PD 40, Motion ≈(0,0,0.085)). `s49soul`: x=0.5 → 0.392 = 0.4·0.98 (модель 0.6·0.4
отвергнута). id после kill не переиспользуется (588..607). Не снято: подбор после
смерти и id после рестарта (нужен клиент/респавн-цикл). Таблица 7.11.

**49d — ChunkStore stats и perf-baseline (сделано).** Сервер раз в 10 с пишет
`chunkstore stats chunks=<n> bytes=<n> dirty=<n> sections=<n>` (атомарные счётчики,
обновляются при публикации снапшота; dirty читается раз в 10 с). Проверено на s1:
`chunks=4481 bytes=960289856 dirty=0 sections=107544`. `run-all` кладёт последнюю строку
в `summary-all.json` (`chunkstore`). `run-scenario` пишет `perf-baseline.json` на сценарий:
RSS start/end/peak, CPU, tick p50/p99/max, late_ticks, второе подключение, `.mrchunk` size;
только запись. Пример s1: RSS 356.6→359.8 МБ, CPU 0.42 %, p50 0.011 / p99 0.175 /
max 8.833 мс, late_ticks=81.

**49e — документы (сделано).** DECISIONS (физика/слияние/id), SURVIVAL-PLAN (параметры
и требование оптимизации), MECHANICS (модель), SIMULATION-DESIGN (детерминизм id),
HANDOFF/PROGRESS, problems (49b).

**49f — диск (сделано).** `cleanup-data.ps1 -Report` + `-Apply -Class A`:
освобождено 2 480 МБ (`target\debug`, mod build, логи клиентов). Класс B:
0 удаляемых, 61 оставлен (все по ссылкам/run-all); топ-15 файлов показан
(`step48a-death3` 669 МБ, `step48a-throw3` 661, `step48a-death2` 654, …).
Итог: **repo 1 423 МБ, data 17 745 МБ, свободно 162.5 ГБ**; журнал
`cleanup-20261210-191519.log`.

## Шаг 50: WORKFLOW, LpVec3 (10–11.12.2026)

**50.0 — WORKFLOW/BACKLOG (сделано).** `docs/WORKFLOW.md` (стоячие правила,
формат digest ≤ 40 строк, политика решений), `docs/BACKLOG.md` (50a–50i с
критериями + хвосты 49), ссылки в `AGENTS.md` и `tools/testclient/README.md`.

**50a — LpVec3 (сделано).** Формат скорости раскрыт по 25+ образцам: ноль `00`,
иначе 6 байт + VarInt при continuation; `scale=(extra<<2)|base`,
`component=(raw*2/32766−1)*scale`, порог `|v|²<1e-9`. Реализовано в
`crates/protocol/src/lp_vec3.rs`, `AddEntity.velocity:[f64;3]`, новый
`SetEntityMotion` (0x67), побайтные тесты на 26 образцах. Ряд 48a сходится:
0.58799/0.34572/0.20332/… и my −0.03998/−0.08/−0.12. 49b закрыт.

**50b–50i — не выполнялись** (сессия завершилась на 50a).

## Шаг 51: предметы, подготовка (11.12.2026)

51.0/51.1/51a/51a2/51b/51c/51d приняты как **подготовка**: данные Pos/uuid
(сценарий `s51drop`), `ItemEntity`, детерминированный аллокатор id, пакетный
слой `block_drop` (`drop_position`/`drop_velocity`/`spawn_item`). Механика
«предмет в мире» закрывается в 52–54. Полный отчёт — `docs/reports/step-51.md`.

## Шаг 52: предметы в мире (11.12.2026)

**52a — реестр дропа (сделано, `f0abaf7`).** `crates/data/src/loot.rs`:
парсер `reports/loot_tables.json` → «блок → основной дроп» (первый пул, первая
ветка без silk touch/shears). 1099 блоков; stone→cobblestone, dirt→dirt,
oak_leaves→oak_sapling. protocol-id — через `RegistryIds::entry_id`. Тесты.

**52b — слой предметов в регионе (сделано, `0a150fd`).** `Region.items`
(`BTreeMap<i32, ItemEntity>`) рядом с игроками, без блокировок; insert/remove/
item(s)/item_count. `Scheduler::insert_item` кладёт предмет в регион по гриду;
id — `EntityIdAllocator` (база `ITEM_IDS_START`), разброс/uuid — `DropRng`.

**52c — спавн при ломании (сделано, `0a150fd`).** `DropRules` протянут
`apply→start/finish→break_blocks`; по успешному ломанию (не creative)
`spawn_block_drop` создаёт предмет и шлёт `add_entity` (тип 72) +
`set_entity_data` в порядке S3: level_event → add_entity → set_entity_data →
block_update → ack. In-process тесты: сломал → предмет; id растёт, uuid разные;
ровно 2 пакета. Конфиг: `loot_report` + `load_loot`.

**Хвосты 52:** fortune/shears/шёлк не моделируются; каскад келпа дроп не
спавнит; видимость A/B и `s50` — шаг 53; физика — шаг 54.

**Gate 52:** fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0,
тайминг-набор 0. `repo 4 241 МБ, data 18 076 МБ, free 159.5 ГБ`.

## Шаг 53: видимость предметов и сценарий s50 (11.12.2026)

**53.0 — регрессия (сделано).** Первый `run-all -Standard` на дереве 52: 20
PASS, 1 FAIL — `repo hygiene` ругался на `docs/reports/step-50..52.md` из-за
регулярки запрещённых каталогов `(^|/)(reports|...)`. Это баг инструмента:
`docs/reports/` — место отчётов по WORKFLOW. Регулярка привязана к корню
(`^(reports|...)(/|$)`) + кейс теста; `4693bd0`. Итог финального
`run-all -Standard`: **PASS=22, FAIL=0** (включая s50).

**53a — видимость предметов (сделано, `7a91b37`).** `item_visibility_pass`:
отдельный проход; вход — `add_entity` (тип 72) + `set_entity_data`, выход — один
`remove_entities`; ни tab/`player_info`/`update_attributes`. `StreamEntities`
получил `item_spawn`/`item_remove`; `refresh_entities` сливает проходы игроков и
предметов (`merge_entity_events`). Прямая рассылка `SpawnItem` из 52c убрана.

**53b — A/B (сделано, `7a91b37`).** In-process: два зрителя видят предмет, уход
B из зоны → `item_remove` только B; состав пакетов — на уровне кодека.

**53c — сценарий s50 (сделано, `8cf8381`).** Оurs-only survival: A ломает
камень, A и B видят предмет. Harness: `-LootReport` в run-scenario, s50 в
`run-all -Standard`. Standalone — 5/5 PASS; обе трассы `items=1 okPairs=1`;
`set_entity_data` `c0 84 3d 08 07 01 3e 00 00 ff` (форма как S3).

**Хвосты 53:** точный ванильный радиус трекинга предметов (гипотеза — view
distance); живое удаление при выходе из зоны (покрыто in-process); межпакетный
порядок предметов/игроков — выбор.

**Gate 53:** fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0,
тайминг-набор 0, `run-all -Standard` PASS=22 FAIL=0.
`repo 4 316 МБ, data 18 193 МБ, free 159.3 ГБ`.

## Шаг 54: физика предметов, часть 1 (11.12.2026)

**54.0 — фаза физики/id (сделано, `bd45c1f`).** Вариант (б): правило
`(age + entityId) % 4` сохраняется, абсолютная фаза отличается (наши id из
`ITEM_IDS_START`); сценарий сверяет относительное расписание. DECISIONS.

**54.0b — protocol-id и радиус (частично).** Item-id разобран по
`registries.json`: cobblestone = 62 (`0x3e`), dirt = 55 (`0x37`); наш s50 шлёт
`… 01 3e 00 00`, S3-запись `… 01 37 00 00` — это земля (S3 ломал state 9).
Маппинг верный. Радиус трекинга предметов — `unverified`. STEP40 7.13.

**54a/54b/54c — интегратор/коллизии/вода/покой (сделано, `fb20680`).**
`crates/net/src/game/item_physics.rs`: гравитация (воздух `my−=0.04`, вода
`(my+0.0005)·0.98`), `pos += motion` с коллизиями (бокс 0.25×0.25, Y→X→Z),
трение (земля `slip·0.98`, воздух `0.98`, вода `0.9702`), покой
`|v_h|<0.003` → раз в 4 тика, порог остановки `|v|²<1e-7`. 10 тестов на ряды
48a (трение 0.588, воздух −0.0392…, вода 0.9702/0.00049, коллизии
стена/потолок/щель/угол). `ItemEntity.on_ground`; `Scheduler::step_items`.
`s50` после этого PASS.

**54e — бюджет (сделано, `9991dd8`).** Зонд 500 предметов × 200 тиков: release
80.17 µs/тик (160 ns/предмет). criterion-бенч отложен (нет зависимости).

**54d/54f — не сделано (блокер: нет данных).** Частота/форма пакетов движения
предметов не сняты (§7.4 устарел: i16 → LpVec3, 50a); без трейса 54f нечем
сверять. Нужен ванильный трейс движения предмета — вопрос владельцу.

**Gate 54:** fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0,
`run-all -Standard` PASS=22 FAIL=0. `repo 4 332 МБ, data 18 261 МБ, free 159.2 ГБ`.

**54d0 — движение предмета по проводу (сделано, `41a5a18`).** Ванильный трейс
`s54move` (`/tick freeze` + `/tick step 1`, mcproxy): спавн `add_entity` +
`set_entity_data` + нулевой `move_entity_pos` + второй `set_entity_data`;
движение — `set_entity_motion` (LpVec3) + позиция (`move_entity_pos` в воздухе
с накопленной дельтой, `entity_position_sync` на земле). Значения
`set_entity_motion` сходятся с 48a/54a (0.2940/0.1729…, тики сна `my=−0.04`).
Таблица — STEP40 7.14.

**54d/54f — блокер (решение владельца).** Частота пакетов идёт пачками (burst:
~4 тика между обновлениями), точный порог/интервал записью не снят; выбор
`move_entity_pos`/`entity_position_sync` тоже `unverified`. Без этого нельзя
гарантировать «лишних пакетов нет», поэтому поток не реализован и `s51` не
построен. Нужен либо контролируемый трейс без `/tick freeze`, либо решение
принять отклонение частоты.

**54d0b — второй трейс (сделано, `41a5a18`).** Ванильный `s54tick` без
`/tick freeze`: интервал движения предмета — **20 тиков (1 с)** (отношения
`set_entity_motion` = `0.98²⁰`), выбор `move_entity_pos` (дельта ≤±8) против
`entity_position_sync` (больше). 9-байтовый хвост item-варианта sync —
`unverified`. STEP40 7.14.

**54d — поток движения (сделано, `a59e72a`).** `ItemEntity`
`ticks_since_update`/`last_update_pos`/`update_due`; `step_items` ставит due
каждые 20 тиков и на посадке; `item_visibility_pass` → `ItemMove`;
`push_item_motion` = `set_entity_motion` + `move_entity_pos`. При дельте > i16
шлётся только `set_entity_motion` (item-sync не разобран — отклонение).

**54f — сценарий `s51` (сделано, см. коммит).** Ours survival: A ломает камень,
дроп падает/останавливается; проверки — предмет на проводе, ≥1 `set_entity_motion`,
последняя |v| мала (цикл сна). `s51` в `run-all -Standard`.

**Gate 54 (продолжение):** fmt 0, clippy `-D warnings` 0, `cargo test --workspace`
0, `run-all -Standard` PASS=23 FAIL=0.

## Шаг 55: подбор предметов + долги 54 (11.12.2026)

**55.0 — долги 54 (сделано, `2a73694`).** Item `entity_position_sync` разобран
(`id, teleport VarInt, x/y/z f64, yaw f32, pitch f32, onGround`); абсолют шлётся
при |дельта| > 8, байты совпадают с записью (тест). Радиус трекинга предметов —
`unverified`. `s51` — сверка с 54d0b (golden нет, diff объяснён).

**55a/55b/55c — подбор (сделано, `b26a278`).** Пакет `TakeItemEntity`;
`Scheduler::pickup_items` (после физики): PD тикает, собиратель — ближайший
не-spectator в 1.4; `add_stack`; порядок take → container_set_slot →
remove_entities. Частичный подбор (`add_partial`): container_set_slot +
set_entity_data уменьшенного стака, предмет с остатком. Тесты: подбор, PD40,
радиус 1.4, частичный.

**55d — окно/режимы (частично, `9df8b06`).** spectator не подбирает, creative
подбирает, полный инвентарь — нет (тесты). Подбор после смерти — **долг** (наш
сервер не моделирует смерть).

**55e — сценарий `s52` (сделано, `9e84dac`).** Ours survival: A ломает камень,
дроп PD10 падает у ног и подбирается; проверки — take_item_entity,
container_set_slot, remove_entities. `s52` в `run-all -Standard`.

**Gate 55:** fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0,
`run-all -Standard` PASS=24 FAIL=0.
`repo 4 344 МБ, data 18 634 МБ, free 158.8 ГБ`.

## Шаг 56: слияние и деспавн предметов (11.12.2026)

**56a — слияние (сделано, `cd562c7`).** `Scheduler::maintain_items`: у предмета
с `merge_due` ищется ближайший совместимый в `< 1.0` (порог 48c `(0.95,1.0]`);
сумма ≤ max stack (64/16/1), иначе нет; `PD 32767` — sentinel. Проверка раз в
**10 физических тиков** (`Step.active`): покоящийся — 40 game-тиков, падающий —
10. Поглощённый удаляется, выживший получает `set_entity_data` + один
`remove_entities`. Тесты: слияние 0.8, лимит 40+40, sentinel.

**56b — деспавн (сделано, `cd562c7`).** `Age >= 6000` → удаление +
`remove_entities`, id убирается из видимых наборов. Тест.

**56c — сценарий `s53` (сделано, `cde87ef`).** Ours: два соседних камня
(x=100/101), дропы у A; проверка «каждое удаление — подбор или слияние»
(порог 1.0 не гарантирован из-за случайного дрейфа). В `run-all -Standard`.
Живое положительное слияние/деспавн без `/summon` не воспроизвести — покрыто
юнит-тестами (diff объяснён).

**Gate 56:** fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0,
`run-all -Standard` PASS=25 FAIL=0.
`repo 4 351 МБ, data 18 763 МБ, free 158.8 ГБ`.

## Шаг 57: урон/смерть предметов — лава (11.12.2026)

**57a — предмет в лаве (сделано, `9f63df4`).** Провод переснят (`s49fluid`):
предмет в лаве не получает `set_entity_data` с Health/Fire (только метадата
стека), затем `remove_entities` + `sound`. Health/Fire — серверные. Код:
`Store::is_lava_at`, `ItemEntity.lava_ticks`, `Scheduler::damage_items` (2 тика →
удаление + `sound`), новый пакет `Sound` (id 119; sound 700, source 8, volume 0.4,
pitch 2.2602763, seed случаен). Тесты: префикс payload, смерть на 2-м тике.

**57b — огонь вне лавы (не сделано, данных нет).** 49c огонь без лавы не покрыл;
поведение помечено `unverified` и не используется.

**57c — сценарий `s54` (сделано).** Над лавой целевой камень; A ломает, дроп
падает в лаву и гибнет; проверки — предмет, `remove_entities`, `sound` 700. В
`run-all -Standard`.

**Gate 57:** fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0,
`run-all -Standard` PASS=26 FAIL=0.
`repo 4 354 МБ, data 18 909 МБ, free 158.4 ГБ`.

## Шаг 58: инструменты и износ (11.12.2026)

**58a — данные (сделано, STEP40 7.15).** По `s32` (шаг 40b) на камне (hardness
1.5, `toolRequired`): рука 7465 мс, дерево 1098, камень 548, железо 344, алмаз
252. Это `T = 30·hardness/speed` при верном инструменте (speed тира 2/4/6/8) и
`/100` для пустой руки: делитель 100 снимается **наличием правильного
инструмента**, а не отсутствием флага. Износ: одно ломание = `minecraft:damage`
+1 (`container_set_slot … 01 00 03 <n>`); поломка при достижении max (слот пуст);
`/give [minecraft:damage=N]` работает. `docs/BLOCK-BREAKING.md §1.10`.

**58b — скорость, износ, поломка (сделано, `8c15a0b`).** `net::game::tools`
(kind/тир, `mining`, `wear`); `Scheduler::held_mining`/`wear_held_tool`;
`step_per_tick` берёт `canHarvest = !toolRequired || правильный инструмент`
(делитель 30/100) и скорость инструмента; после ломания — износ + пакет слота.
Креатив и instant-ломание инструмент не изнашивают (`unverified`). Долг:
«инструмент для блока» — эвристика по имени (теги `mineable/*` не проведены).
Тесты: kind/тир, `mining`, `wear`, износ через `wear_held_tool`, делитель 30 с
верным инструментом.

**58c — `/give` с damage (сделано, `ea8b5e9`).** `/give <target>
<item>[minecraft:damage=N]` для операторов; тест.

**58d — сценарий `s55` (сделано).** A (op, survival) ломает стекло деревянной
киркой damage 58 — кирка ломается (58+1 = 59 = max, слот 36 пуст); следующая
`/give` (алмазная кирка) попадает в тот же выбранный слот, ломание камня даёт
`minecraft:damage 1`. В `run-all -Standard` (`-OursOps ToolA`, `-ItemsReport`).

**Gate 58:** fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0,
тайминг-набор 0, `run-all -Standard` PASS=27 FAIL=0 (s55 PASS).
`repo 4 359 МБ, data 19 005 МБ, free 158.3 ГБ`.

## Шаг 59: урон, смерть, респавн игрока (12.12.2026)

**59a — данные (сделано, STEP40 7.16).** Новый ванильный `s59fall`: с 20
здоровья падения с 4/5/6/7/8/10/13/20 → урон 1/2/3/4/5/7/10/17 = **`h - 3`**.
Смерть (`s33`+`s59fall`): `system_chat` (`translate death.attack.generic`),
`entity_event` (id 34, event 3), `set_health` 0; дропы `keep_inventory=false`
(`PickupDelay 40`, `Motion (±0.1,0.2,±0.1)`). Респавн: `client_command` (12)
`00` → `respawn` (84) → `player_position` → `game_event` 13 → `entity_event`
24 → `set_health` 20/20/5. `immediate_respawn` — клиентское (сам шлёт
`client_command 0`, `game_event` 11).

**59b — урон от падения (сделано).** `Player.fall_distance`/
`pending_fall_damage`; `Scheduler::apply_fall_damage` → `ceil(d-3)`;
`damage_player` шлёт `set_health` пострадавшему (креатив/спектатор — нет).

**59c — смерть/дропы/респавн (сделано).** `entity_event` 3 игроку и
наблюдателям; дроп всех слотов (`keep_inventory=false`, `PickupDelay 40`),
иначе инвентарь сохраняется (`GameConfig.keep_inventory`, по умолчанию false);
`respawn` по `client_command 0` (сброс vitals, `respawn`, `player_position`,
`game_event` 13, `entity_event` 24, `container_set_content`, `set_health`).
Новые пакеты protocol: `ClientCommand` (12), `Respawn` (84), `EntityEvent` (34),
побайтные тесты на s33.

**59d — подбор после смерти (сделано).** `s56` возвращает игрока `/tp` на
место смерти; камень снова в инвентаре.

**59e — `s56` (сделано).** 31 блок падения → смерть (28), дроп, респавн,
`/tp` назад, подбор. В `run-all -Standard` (`-OursOps DeathA`).

**Долги 59:** сообщение смерти записано, но `system_chat` не отправляется;
респавн на мировой спавн без пере-отправки окна чанков (в `s56` позиция
возвращается `/tp`); seed/`data_to_keep` в `respawn` — заглушки (`unverified`).

**Gate 59:** fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0,
тайминг-набор 0, `run-all -Standard` PASS=28 FAIL=0 (s56 PASS).
`repo 4 367 МБ, data 19 338 МБ, free 158.8 ГБ`.

## Шаг 60: долги 59 — респавн, сообщение смерти, урон-анимация (12.12.2026)

**60a — окно чанков после `respawn` (сделано).** По записи после `respawn`
сервер шлёт `set_chunk_cache_center` и полное окно чанков. Новый
`ServerMessage::ResyncChunks { center }`; `Scheduler::respawn` шлёт его после
`set_health`; connection пишет центр и `PendingBatch::reset_window` заново
ставит всё окно в очередь. Сценарий `s57` после респавна **без `/tp`** читает
блок под игроком: `minecraft:dark_oak_leaves`, `air=false` — чанк загружен.

**60b — сообщение смерти (сделано).** `SystemChat::death(name, uuid)`:
`translate death.attack.generic`, `with` — компонент имени; `die` шлёт всем
перед `entity_event` 3. Тесты (protocol + scheduler). Порядок ключей NBT —
наш сортированный (NBT порядок не задаёт).

**60c — `respawn` без заглушек (сделано).** `seed` = `hashed_seed` мира
(`GameConfig.hashed_seed` ← `WorldInfo.hashed_seed`; в s33 =
`hashed_seed(12345)`); `data_to_keep` 0, sea level 63, portal cooldown 0,
death location — место смерти. Тест `respawn_reports_the_seed_and_resyncs_the_chunks`.

**60d — анимация урона (данные: пакета нет).** `s59fall2`: не-смертельный урон
у игрока даёт только `set_health`, `entity_event` нет; клиент анимирует сам.
Наблюдатели в записи отсутствуют — `unverified`, не реализовано.

**60e — `s57` (сделано).** Падение 6 (3 урона, жив) → падение 31 (смерть,
сообщение смерти + `entity_event` 3) → респавн → без `/tp` блок под игроком
не air; на проводе `system_chat` смерти и 473 `level_chunk_with_light` после
`respawn`. В `run-all -Standard` (`-OursOps RespA`).

**Gate 60:** fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0,
тайминг-набор 0, `run-all -Standard` PASS=29 FAIL=0 (s57 PASS).
`repo 4 383 МБ, data 19 509 МБ, free 158.6 ГБ`.

## Шаг 61: ускорение тестов, часть 1 (12.12.2026)

**61.0 — замер (сделано).** `-Standard` = 2108 с: сценарии 1857 с (88%),
bot replay 122 с, L0 109 с, сборка 14 с. Топ-3: `s27a` 231, `s17` 206, `s12`
193 с. Старт нашего сервера 16.5 с (было ~57 с на шаге 29).

**61a — без пересборки (проверено).** cargo пропускает компиляцию без правок
(1.1 с — старт процесса); мод в `run-all` не собирается.

**61b — gate по частям (сделано).** `WORKFLOW.md` §«Порядок gate»; `run-all`
ставит `CARGO_BUILD_JOBS = ядра−2`; HANDOFF ссылается.

**61c — шаблон (сделано).** Наш сервер: `world_dir` = `world-template-v3`
(только чтение), `save_dir` = прогон, без копии 61 МБ (проверено `s57`).
Ваниль: `robocopy /MIR` вместо полной копии.

**61d — `/tick freeze|step|query` (сделано).** `Scheduler` `frozen`/`step_budget`;
команда (op) в дереве и обработчике; цикл пропускает часы/копание на паузе.
Ответы — plain text `unverified` (записи `/tick` из клиента нет). Тест +
живая проверка в `s57`.

**61e — ожидание по условию (отложено в 62).** Сценарии уже ждут условия;
крупные паузы — реальные `holdMs`/старт клиента. Снижение дистанций — с
golden-ключом, это 62.

**61f — golden drift (сделано).** `Get-GoldenKeyDrift` печатает, какой компонент
сменил ключ (scenario/jar/level.dat/профиль).

**61g — цели.** `-Standard` ≤ 20 мин не достигнут: 88% — старт и реальные
действия; рычаги (`-Smoke`, карта влияния, дистанции) — шаг 62.

**Gate 61:** fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0,
тайминг-набор 0, `run-all -Standard` PASS=29 FAIL=0 (2197 с; s57 PASS).
`repo 4 386 МБ, data 19 572 МБ, free 158.5 ГБ`.

## Шаг 62: ускорение тестов, часть 2 (12.12.2026)

**62a — `-Smoke`/`-Tags` (сделано).** `-Smoke` = L0 + hygiene + `s36,s56,s55`,
без replay и ванильных трейсов: **284.6 с (4.75 мин)**, PASS=15 FAIL=0.
`-Tags` — тот же быстрый путь. `-Tags auto` через `select-tags.ps1`.

**62b — карта влияния (сделано).** `impact-map.json` (код → теги) +
`select-tags.ps1` (`git diff` → теги; `-SelfTest` 9 кейсов); `run-all -Tags auto`.

**62c — разметка gui (частично).** `scenario-gui.json` — все 80 сценариев
размечены; `-Quick` проверяет полноту. Перенос на replay/юнит не делался (долг:
нужен replay-бот с проверкой ответов сервера).

**62d — ночной `-Full` (сделано).** `run-nightly.ps1` + инструкция `schtasks` в
README; dry-run проверен.

**62e — старт/ОЗУ (замер + обоснование).** Старт 12.1 с (0.72 с конфиг/мир,
11.4 с прогрев). `chunkstore bytes=960 МБ` — сериализованный payload, не RSS
(~360 МБ). Ленивая загрузка регионов отложена: нужен отдельный архитектурный
шаг (готовность чанков, join/окно, свет).

**62f — линковка (замер + решение).** `cargo test --workspace` 68 с, тесты 61 с
(light 49 с), сборка/линк ~7 с → lld не нужен.

**62g — incremental (замер + решение).** Оставляем `false` (шаг 44: 52.7 ГБ);
сейчас `target` 3.94 ГБ, gate 68 с.

**62h — воркеры (отложено).** Нужны изоляция портов/каталогов клиентов и бюджет
ОЗУ; отдельный шаг. **62i — ожидание по условию (перенесено).**

**Gate 62:** fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 0,
тайминг-набор 0; `run-all -Smoke` PASS=15 FAIL=0 (284.6 с);
`run-all -Quick` PASS=12 FAIL=0 (77.4 с, gui-разметка).
`repo 4 388 МБ, data 19 564 МБ, free 158.5 ГБ`.

## Шаг 63: долги 58 (13.12.2026)

**63.0 — правило прогонов (сделано).** `WORKFLOW.md` § «Порядок gate»: после
шага — `run-all -Smoke`; `-Standard`/`-Tags` — при закрытии блока; ночной
`-Full` — регрессия. `HANDOFF.md` обновлён.

**63a — теги `mineable/*` (сделано).** `tools/generate-block-tags.ps1` →
`reports/block_tags.json` (300 файлов). `data::BlockTools` раскрывает `#`-ссылки
и даёт `блок → ToolTag` (pickaxe/axe/shovel/hoe); `net::game::tools::mining`
берёт тип оттуда, эвристика имени удалена. Config `block_tags_report`,
`GameConfig.block_tools`, `Scheduler::held_mining`. `s55` с тегами — PASS.
Тесты: камень/брёвна/земля/стекло, ссылки. Долг: тир в тегах не задан.

**63b — `set_carried_item` (сделано: причина — сценарий).** Ключ мода `hotbarN`
**1-based** (`hotbar1` = первый слот); старый `s55` использовал `hotbar1` за
второй слот. Исправлено на `hotbar2`; `s55` проверяет `selectedSlot == 1` и
`set_carried_item` (count=1). Сервер/мод корректны.

**63c — креатив/instant-неизнос (сделано).** `s63wear` (ваниль):
survival камень 5→6, creative 5→5, instant (`short_grass`) 5→5. `unverified`
снят, SOURCE `s63wear` в `block_action::wear`. STEP40 7.17.

**Gate 63:** `-Smoke` PASS=15 FAIL=0 (300 с); L0 зелёный; fmt/clippy/test/timing 0.
`repo 4 398 МБ, data 19 768 МБ, free 158.3 ГБ`.

## Шаг 64: тир инструмента + урон от окружения (13.12.2026)

**64.0 — тир (сделано).** `BlockTools` читает `needs_stone/iron/diamond_tool`
(77/12/5) → `min_tier`; `data::Tier` (Wood=0..Netherite=4; золото=дерево).
`mining(held, required, min_tier)`: правильный инструмент при совпадении вида и
тира (иначе скорость 1). Тесты: obsidian (дерево не берёт, алмаз берёт),
iron_ore.

**64a — данные (частично, `s64dmg`; STEP40 7.19).** Лава 4/0.5 с
(`death.attack.lava`), огонь ≈1/0.5 с (`death.attack.inFire`), пустота
4/0.5 с (`death.attack.outOfWorld`). **Заблокировано:** кактус/удушение
(фикстуры не сработали), PvP (урон 20→20).

**64b — окружение (сделано: лава/огонь/пустота).** `apply_environment_damage`
(10-тик каденция); `Player.fire_ticks`/`hazard_due`/`reset_hazards`; ключ смерти
из источника. Тесты каденции/капа/ключа; `respawn` чистит огонь. Кактус/
удушение — нет записи.

**64c — удар (заблокировано).** Нет данных PvP — пункт явно заблокирован.

**64d — `s58` (сделано).** Лава (смерть ~2.5 с), респавн, пустота; ключи
`death.attack.lava`/`death.attack.outOfWorld`. В `-Smoke`/`-Standard`/`-Tags`.

**Gate 64:** `-Smoke` (s58,s56,s55) PASS=15 FAIL=0 SKIP=1 (289 с); L0 зелёный.
`repo 4 414 МБ, data 20 118 МБ, free 158 ГБ`.

## Шаг 65: S5-остаток — кактус, удушение, PvP (13.12.2026)

**65.0 — `-Smoke` (сделано).** `-Smoke` = `s36,s56,s58` (команды + предметы +
урон); `s55` убран (покрыт `-Tags auto`). Замер — в gate.

**65a — данные (сделано частично).** Кактус (с опорой) ≈1 урон / 0.4 с (ключ
`unverified`). **Заблокировано (две попытки):** удушение (блок в голове даёт 1
урон и игрока выталкивает) и PvP (в трейсе нет `interact`/`player_action`,
урон 20→20). STEP40 7.19.

**65b — кактус (сделано).** `touches_cactus` в `apply_environment_damage`:
1 урон, ключ `death.attack.cactus` (`unverified`). Удушение — нет записи.

**65c — PvP (заблокировано).** Нет данных; в коде нет.

**65d — `s58` (сделано).** Кактус (19→15) + лава/пустота; в `-Smoke`.

**65e — doc-комментарий `block_tools.rs` (сделано).**

**Gate 65:** `-Smoke` (s36,s56,s58) PASS=15 FAIL=0 SKIP=1 — **275 с (4.6 мин)**
(устойчиво; 402 с с полной пересборкой L0); L0 зелёный.
`repo 4 417 МБ, data 20 339 МБ, free 157.8 ГБ`.

## Шаг 66: чтение кода ванили + пилот случайных тиков (13.12.2026)

**Решение владельца.** Код ванили разрешено читать локально
(`%MINERUST_DATA%\vanilla-src`) как источник правил; в репозиторий код/`.java`/
длинные идентификаторы не попадают; поведение подтверждается оракулом.

**66a — `tools/vanilla-src.ps1` (сделано).** Владелец разрешил Vineflower 1.12.0
(Apache-2.0) в `%MINERUST_DATA%\tools\`; серверный jar 26.3 декомпилирован в
`vanilla-src` (**5 037 `.java`, ~22 МБ**), индекс `vanilla-src.index.txt`,
инструкция `docs/VANILLA-SRC.md`; клиентский jar не трогали.

**66b — гигиена (сделано).** Запрет `.java`, `vanilla-src/`, `specs/` в индексе
(исключение — наш мод `tools/testclient/mod/**`); `.gitignore` дополнен; тест
10/10 PASS; `repo hygiene: OK (526 files)`.

**66c — `tools/similarity-check.ps1` (сделано).** N-граммы ≥ 12 токенов против
`vanilla-src`; справочный (exit 0), строка в digest. Без `vanilla-src` — 0.

**66d — `docs/SOURCES.md` (сделано).** Таблица «механика | источник | дата |
оракул» по ключевым механикам; оракул ещё не построен → `н/д`.

**66e — документы (сделано).** `DECISIONS.md` (решение + гигиена + блокер),
`README.md` (локальная копия игры, без кода Mojang).

**66f — пилот случайных тиков (сделано; живой оракул отложен).** Правила словами
— `docs/specs-notes/random-ticks.md`; счётчиковый RNG на чанк-тик
(`rng.rs`: `PosStream`, `random_tick_seed`); проход `random_ticks` в
`Scheduler` (радиус `simulation_distance`, секции снизу вверх, `speed` попыток на
тикающую секцию); кактус (возраст +1/рост/потолок 3; цветок — пробел);
`random_tick_speed` в конфиге (по умолчанию 0). 8+6 тестов зелёные, χ² по 200 000
выборок проходит. Живой `/tick`-оракул — следующий прогон (`unverified`).

**Gate 66:** `-Smoke` (s36,s56,s58) PASS=15 FAIL=0 SKIP=1 INFO=0 (258.7 с, 4.3 мин);
L0 зелёный; `repo hygiene` PASS. `similarity-check` вручную: 3 ложные n-граммы.
`repo 4 427 МБ, data 20 381 МБ, free 157.7 ГБ`.
## Шаг 67 · AUDIT-1: ломание блоков (13.12.2026)

**67.0 — долги 66f.** `random_tick_speed` по умолчанию **3** (ваниль); харнесс
вставляет 0 в каждый профиль и 3 только для `s67rt` (`-OursRandomTickSpeed`).
Живой оракул `/tick` — сценарий `s67rt` (поле 16×16 кактусов, клиент читает
возраст клеток командой `block`) реализован, но **заблокирован**: клиент
играбелен, серверный `tp` применён, а клиент читает воздух в клетках поля
(чанки не доставлены); точный текст — `docs/reports/step-67.md`. Из `-Standard`
сценарий убран. Исправлен баг харнесса с `$releaseArg` (строка вместо массива).

**67a — правила словами.** `docs/audit/block-breaking.md` §1: проверки старта,
`прогресс = скорость/твёрдость/30|100`, скорости материалов (включая медь 5),
эффективность/спешка/усталость/атрибуты/вода/воздух, стадии `floor(p·10)`,
события 2019/2020, завершение 0.7 + отложенное 1.0, дроп по «правильному»
инструменту, износ, мгновенное копание.

**67b — таблица.** §2: 13 правил; 5 расхождений, 4 исправлены.

**67c — исправления (с тестами).** Низкий тир сохраняет скорость инструмента
(тир — только дроп); медные инструменты (уровень между камнем и железом,
скорость 5); мгновенное копание при `step ≥ 1` уже на старте; дроп только с
«правильным» инструментом (тот же флаг, что делитель 30). Тесты:
`mining_respects_the_minimum_tier`, `a_fast_tool_on_a_soft_block_breaks_on_the_start`,
`a_bare_hand_break_of_a_tool_block_drops_nothing`.

**67d — пробелы.** `docs/MECHANICS.md` («67d: пробелы AUDIT-1») и BACKLOG:
события 2019/2020, завершение 0.7/таймер, вода/воздух, спавн-защита/приключение,
зачарования/эффекты/атрибуты.

**67e — итог.** `SOURCES.md`: строка по ломанию (код ванили + старые записи,
оракул частично). Счётчик: проверено 13 / расхождений 5 / подтверждено 5 /
исправлено 4 / отложено 4.

**Gate 67:** см. `docs/reports/step-67.md`.
## Шаг 68 · AUDIT-2: установка блоков (13.12.2026)

**68a — правила словами.** `docs/audit/block-placing.md` §1: цель клика и
`canPlace`, заменяемость (флаг `replaceable`, жидкости, ветка плит → двойная),
состояния по блокам (бревно, плита, ступени, люк, калитка, дверь/кровать,
настенные, формы заборов/стен через соседей), `waterlogged`, отказы
(`stateForPlacement == null`, `canSurvive`, `isUnobstructed`, предел/защита),
порядок и звук установки.

**68b — таблица.** §2: 17 правил; 6 расхождений, 2 исправлены.

**68c — исправления (с тестами).** Замена лавы (вода и лава несут `replaceable`);
двойная плита из своей плиты (`type=double`, `waterlogged=false`; другой
предмет — только ack). Тесты `a_block_replaces_lava_and_water`,
`a_slab_on_its_own_slab_becomes_double`.

**68d — пробелы.** `docs/MECHANICS.md` («68d: пробелы AUDIT-2») и BACKLOG:
двери/кровати двумя клетками, калитка забора, `canSurvive` и настенные блоки,
форма заборов/стен, звук. Архитектурное ограничение (нужна система обновлений
соседей) — `docs/SIMULATION-DESIGN.md` §6, решение о приоритете за владельцем.

**68e — итог.** `SOURCES.md`: строка по установке (код ванили + записи
S17/S24b/S26b, оракул частично). Счётчик: проверено 17 / расхождений 6 /
подтверждено 6 / исправлено 2 / отложено 4.

**Gate 68:** см. `docs/reports/step-68.md`.
## Шаг 69 · AUDIT-4: предметы-сущности (13.12.2026)

**69a — правила словами.** `docs/audit/item-entities.md` §1: поля (`Health` 5,
`Age`, `PickupDelay` + sentinel 32767), деспавн `Age >= 6000`, слияние
(`tickCount % (двигался ? 2 : 40)`, бокс +0.5 по x/z, условия и правила выбора
выжившего), подбор (бокс игрока +1.0/0.5, `PD == 0`, владелец, партиал), урон
сред (лава 4/тик и смерть на 2-м, огонь 1/20 тиков, вода без урона), физика
покоя (гравитация 0.04, 0.98, трение, отскок, фаза `(age+id)%4`, вода/лава).

**69b — таблица.** §2: 13 правил; 5 расхождений, 1 исправлено.

**69c — исправление (с тестом).** Sentinel `PickupDelay` 32767 больше не
уменьшается (`scheduler::INFINITE_PICKUP_DELAY`; тест
`the_infinite_pickup_delay_never_ticks_down`). Не подтверждено живым опытом и не
правилось: периодичность слияния 2/40 против наших 10 физических тиков; порог
слияния по осям 0.75/0.25 против сферы 1.0; радиус подбора по вертикали;
движение в лаве/воде; урон огня.

**69d — пробелы.** `docs/MECHANICS.md` («69d: пробелы AUDIT-4») и BACKLOG.

**69e — итог.** `SOURCES.md`: строка по предметам (код ванили + записи, оракул
частично). Счётчик: проверено 13 / расхождений 5 / подтверждено 5 / исправлено 1
/ отложено 4.

**Gate 69:** см. `docs/reports/step-69.md`.
## Шаг 70 · AUDIT-5: инвентарь и клики (13.12.2026)

**70a — правила словами.** `docs/audit/inventory-clicks.md` §1: меню 46 слотов,
предсказания слотов в пакете клика, режимы 0..10 (PICKUP/QUICK_MOVE/SWAP/CLONE/
THROW/PICKUP_ALL/QUICK_CRAFT с заголовком и типом), правила PICKUP (пустой/
занятый слот, совпадение, обмен, «сколько влезает»), QUICK_MOVE, SWAP (хотбар и
вторая рука 40), CLONE, THROW (пустой курсор), PICKUP_ALL (две проходки),
QUICK_CRAFT (фазы и количество на слот), крафт 2×2 (зеркальные shaped,
shapeless, теги, возврат сетки при закрытии), синхронизация (state id, только
изменённые слоты, полная пересылка) и NBT игрока.

**70b — таблица.** §2: 12 правил; 5 расхождений, 3 исправлены.

**70c — исправления (с тестами).** SWAP кнопкой 40 меняется со слотом второй
руки (45); THROW при непустом курсоре игнорируется (раньше выбрасывал курсор);
shaped-рецепты матчатся зеркально. Тесты
`swap_with_the_offhand_button_uses_slot_45`,
`a_throw_with_a_stack_on_the_cursor_does_nothing`,
`a_shaped_recipe_matches_mirrored`.

**70d — пробелы.** `docs/MECHANICS.md` («70d: пробелы AUDIT-5») и BACKLOG:
CLONE (режим 3, нужен флаг бесконечных ресурсов), QUICK_CRAFT (протяжка 6..10),
NBT компонентов стека.

**70e — итог.** `SOURCES.md`: строка по инвентарю (код ванили + записи, оракул
частично). Счётчик: проверено 12 / расхождений 5 / подтверждено 5 / исправлено 3
/ отложено 2.

**Gate 70:** см. `docs/reports/step-70.md`.
## Шаг 71 · AUDIT-3: свет (13.12.2026)

**71a — правила словами.** `docs/audit/light.md` §1: числа на состояние
(`emission`, `dampening` 15/0/1 с минимумом 1, `permeable`, `propagatesSky`);
затенение формами (новое в 26.3: объединение форм по грани, полный блокер,
быстрый путь для пустых форм); алгоритм (набор «проверить» → уменьшение →
увеличение за тик; нибблы по секциям, пустые секции; пересчёт только при смене
световых свойств); небо (нижний источник столбца, боковое распространение,
15 вниз через открытые небу клетки); что отправляется (четыре маски + группы
массивов, `light_update` после правки, высотные карты 1/4/5).

**71b — таблица.** §2: 10 правил; 4 расхождения (формы, пересчёт при смене
свойств, небо, `light_update`/высотные карты).

**71c — исправлений нет.** Все расхождения требуют новой функциональности
(формы затенения, `light_update`, пересчёт высотных карт) или живого оракула
(общий случай неба); «не делать новую функциональность» прямо запрещено
промптом. Зафиксировано `unverified`.

**71d — пробелы.** `docs/MECHANICS.md` («71d: пробелы AUDIT-3») и BACKLOG:
формы затенения, `light_update` (32c.3), высотные карты, небо.

**71e — итог.** `SOURCES.md`: строка по свету (код ванили + записи, оракул
частично). Счётчик: проверено 10 / расхождений 4 / подтверждено 4 / исправлено
0 / отложено 4.

**Gate 71:** см. `docs/reports/step-71.md`.
## Шаг 72 · AUDIT-6: позы и движение (13.12.2026)

**72a — правила словами.** `docs/audit/poses-movement.md` §1: позы (порядок
выбора, размеры/глаза по позе, плавание по глазам/ногам, присед/ползание по
месту, телепорт позу не сбрасывает); телепорт (`player_position` + ack, окно
чанков после смены секции: `set_chunk_cache_center`, forget/новые чанки);
дальности взаимодействия (блок 4.5/5.0 от глаз до AABB с buffer 1.0 при
копании; сущность 3.0/3.5; дальность оружия 26.3); порядок пакетов движения/
поворотов/флагов.

**72b — таблица.** §2: 9 правил; 3 расхождения (дальность копания, дальность
сущности/оружия, доставка чанков при `/tp` — проверена).

**72c — гипотеза 67.0 проверена сценарием `s67rt`** (ваниль, 3 прогона):
клиент играбелен, телепорт применён, клиент в overworld, `loadedChunks=473`,
камень под ногами (y=200) виден — **доставка чанков опровергнута** как причина;
при этом слой y=201 (кактусы поля и воздух над головой) клиент читает
воздухом при «Successfully filled 256» на сервере. Корень не найден — блокер
живого оракула, записан в BACKLOG. Исправлений кода нет (дальность копания и
атака — новая функциональность/решение владельца).

**72d — пробелы.** `docs/MECHANICS.md` («72d: пробелы AUDIT-6») и BACKLOG:
дальность копания на сервере, дальность сущностей/оружия, расхождение по y=201
при `/tp` (дамп чанка клиента — следующая попытка).

**72e — итог.** `SOURCES.md`: строка по позам/движению (код ванили + записи,
оракул частично). Счётчик: проверено 9 / расхождений 3 / подтверждено 3 /
исправлено 0 / отложено 3; гипотеза `/tp` проверена и опровергнута.

**Gate 72:** см. `docs/reports/step-72.md`.
## Шаг 73 · AUDIT-7: отслеживание сущностей (13.12.2026)

**73a — правила словами.** `docs/audit/entity-tracking.md` §1: дальности по
типам (предмет 6 чанков = 96 блоков, стрела 4, игрок 32, мобы 10; проверка —
квадрат 3D-расстояния **и** отслеживание чанка); каденция (интервал типа:
предмет 20, игрок 2, стрела 20; поворот по упакованному углу ≥1; отдельный
`rotate_head`; позиция — при изменении **или `tickCount % 60 == 0`**; телепорт
при точной позиции/`teleportDelay > 400`/пассажире/`on_ground`; скорость при
изменении >1e-7); вход/выход (`add_entity` → данные → скорость; `remove_entities`);
границы регионов у нас.

**73b — таблица.** §2: 11 правил; 3 расхождения.

**73c — исправление (с тестами).** Дальность трекинга предметов: 6 чанков
(96 блоков) из реестра сущностей, не «как окно прорисовки»
(`entities::ITEM_TRACKING_CHUNKS`, `item_tracking_radius`); тесты
`the_item_tracking_range_is_capped_at_six_chunks`,
`a_small_view_distance_still_limits_items`. Не правилось (`unverified`):
вертикальная форма дальности игроков, период позиции 60 против 20 (запись 7.4 —
основа), порог поворота/`rotate_head`, телепорт-порог.

**73d — пробелы.** `docs/MECHANICS.md` («73d: пробелы AUDIT-7») и BACKLOG.

**73e — итог.** `SOURCES.md`: строка по отслеживанию. Счётчик: проверено 11 /
расхождений 3 / подтверждено 2 / исправлено 1 / отложено 3. Долг «радиус
предметов — `unverified`» закрыт.

**Gate 73:** см. `docs/reports/step-73.md`.
## Шаг 74 · AUDIT-8: команды, чат, подсказки (13.12.2026)

**74a — правила словами.** `docs/audit/commands-chat.md` §1: разбор и ошибки
(два сообщения: текст + контекст с серым префиксом, красным подчёркнутым
остатком и `command.context.here`; красная обёртка `system_chat`;
`commands.help.failed`; тексты аргументов/ресурсов/парсинга); права (уровни 0..4,
«неизвестна» вместо «нет доступа», дерево только с доступными командами); дерево
подсказок (флаги, редирект, свойства чисел, `suggestions_type`, без дублей
литералов из парсера); Tab (id, `start`, `length`, совпадения, пустой ответ);
чат (`player_chat` всем, включая отправителя, подписи; вход/выход `system_chat`
с ключами и порядком; `/say`).

**74b — таблица.** §2: 13 правил; 4 расхождения (тексты ошибок аргументов,
уровни прав, типы подсказок, проверка подписей).

**74c — исправлений нет.** Все четыре — новая функциональность (парсеры с
текстами, права 0..4, серверные подсказки, валидация подписей) либо решение
владельца; правки «на глаз» запрещены промптом 74. Зафиксировано `unverified`.

**74d — пробелы.** `docs/MECHANICS.md` («74d: пробелы AUDIT-8») и BACKLOG.

**74e — итог.** `SOURCES.md`: строка по командам/чату. Счётчик: проверено 13 /
расхождений 4 / подтверждено 4 / исправлено 0 / отложено 4.

**Gate 74:** см. `docs/reports/step-74.md`.
## Шаг 75 · AUDIT-9: мир и часы (13.12.2026)

**75a — правила словами.** `docs/audit/world-clock.md` §1: время
(`game_time` каждый тик, `day_time` только при цикле дня, заворот 24000;
`/time set/add/query` и ключи; пакет времени — `game_time` + список часов, всем
и каждые 20 тиков; восстановление из `world.json`); погода (флаги/таймеры;
диапазоны: дождь 12000..24000/пауза 12000..180000, гроза 3600..15600/пауза
12000..180000; уровни ±0.01 за тик с событием; затемнение неба на 3; молнии);
высотные карты (5 типов, обновление при правках); сохранение (level.dat,
регионы `.mca`, entities/poi/playerdata/data, идентичность DataVersion/seed);
генерация чанков, граница мира, спавн; §1.6 — наша архитектура сохранения
(диффы `.mrchunk` + `world.json`, шаблон на чтение).

**75b — таблица.** §2: 13 правил; 5 расхождений (погода, высотные карты,
генерация, граница, сохранение — последнее осознанно).

**75c — исправлений нет.** Погода, высотные карты, генерация и граница —
новые системы; заглушки запрещены промптом 75.

**75d — пробелы.** `docs/MECHANICS.md` («75d: пробелы AUDIT-9») и BACKLOG.

**75e — итог области и блока AUDIT.** Счётчик 75: проверено 13 / расхождений 5
/ подтверждено 5 / исправлено 0 / отложено 5. Общий итог AUDIT (67–75):
**проверено 111, расхождений 40, подтверждено 39, исправлено 11, отложено 33**;
сводная таблица и список вынесенных шагов — `docs/reports/step-75.md`.

**Gate 75:** см. `docs/reports/step-75.md`.
## Шаг 76: оракул состояния мира (D1) — прототип (13.12.2026)

**76a — формат снимка (сделано).** `crates/world/src/snapshot.rs`: канонический
снимок диапазона (блоки — палитра и данные в 4096 текстов на секцию, свет —
сохранённые массивы, высотные карты, блок-сущности с хешем NBT), сортировка
чанков/секций/карт/сущностей, zlib + SHA-256 от несжатых байтов, `SnapshotError`;
тесты round-trip, стабильности хеша, независимости от порядка и адресного диффа.

**76b — ванильная сторона (сделано).** `tools/testclient/probe-oracle.ps1`
(стенд: forceload/setblock/fill/tick freeze+step/save-all flush) +
`world-snapshot --region <...>`. Живой прогон: до `1d855d77…`, после
`76c7d743…`, дифф — ровно 5 изменённых клеток, 11 секций света и 4 карты;
повтор серии дал тот же хеш (детерминизм).

**76c — наша сторона (частично, блокер формата).** Наш сервер хранит диффы
`.mrchunk`, а не `.mca`; нужна команда `/snapshot` в сервере (или материализация
«шаблон + диффы»). Формат и дифф уже принимают любые чанки. Ложных снимков не
делали.

**76d — дифф (сделано).** `world-snapshot diff a b`: адресные расхождения
(клетки с координатами и состояниями, секции света, карты, блок-сущности),
счётчики и хеши.

**76e — серии (частично).** Одна серия на ванили с детерминированным хешем;
ломание/размещение/случайные тики и встраивание в `run-all` — после 76c.

**Gate 76:** см. `docs/reports/step-76.md`.
**76c (продолжение, сделано).** Добавлены dev-команды op: `/snapshot <x1 y1 z1>
<x2 y2 z2> <path>` (канонический снимок из живого `ChunkStore` — блоки,
эффективный block/sky свет, высотные карты, блок-сущности), `/setblock` и
`/fill` (объём ≤ 32768) — серия для оракула. Сценарий `s76` (тег `world`,
`-Standard`): три снимка области, дифф релизным `world-snapshot` — серия меняет
ровно 5 клеток (+6 секций света и 3 карты), повтор даёт тот же хеш
(`bf05eff0…`, «worlds match»). Оракул подтвердил: высотные карты у нас
пересчитываются при правках (34c.3) — запись AUDIT-3/MECHANICS поправлена.

**76e (частично).** На ванили одна серия с детерминизмом; наша сторона —
детерминизм и адресный дифф. Осталось: кросс-сравнение на одном базовом мире
(ванильный стенд на копии шаблона), серии ломание/размещение/случайные тики,
golden.

**Диск (шаг 76).** `cleanup-data.ps1 -Apply -Class A`: освобождено 5 993 МБ;
`repo 1 541 МБ, data 20 993 МБ, free 159.8 ГБ`.
**76e (продолжение, 13.12.2026).** Кросс-сравнение на одном базовом мире (ваниль
на копии шаблона, наш сервер на шаблоне). По ходу введена канонизация состояний
через отчёт (--blocks): полный набор свойств на обеих сторонах. Итог: **база
blocks=0**, **после серии blocks=0** (ваниль 2c7ed1dd…, наш f05eff0…);
серия ванили и наша меняют одни и те же 5 клеток. Остаточные базовые
расхождения — представление: свет (69/74 секций), 4 высотные карты, 44
блок-сущности (канонизация NBT) — записано как ограничение оракула. Байтово
подтверждена одна комбинированная серия (setblock+fill); ломание/размещение
(тот же путь setblock) и статистика случайных тиков — остаток.
**76f (канонизация, 13.12.2026).** Свет сравнивается только по секциям с
массивом у обеих сторон, высотные карты — по столбцам (`OCEAN_FLOOR` не в wire),
блок-сущности — по позиции/id с отдельным счётчиком различий NBT-payload. Итог:
база и серия `setblock`+`fill` дают **полное совпадение** ваниль ↔ наш
(«worlds match»: ваниль `a4935109…`/`47ea87e9…`, наш `1d855b85…`/`bf05eff0…`).

**76g/76h (частично).** Отдельные серии ломания/размещения (тот же `setblock`) и
статистика случайных тиков (χ² 66f; байтово не сравниваем, ESCALATE A) —
остаток. Golden: `%MINERUST_DATA%\golden\world\base-v0.bin` и
`series-setblock-fill-v1.bin`; сравнение с golden в `run-all` — после стабильного
пути файлов сценария.
## Шаг 77: обновления соседей и запланированные тики (D3) — 77a/77b (13.12.2026)

**77a — правила словами.** `docs/audit/neighbor-updates.md`: флаги записи блока
и порядок `setBlock` (рассылка → соседи → формы с лимитом), обход шести
направлений, формы заборов/стен/ступеней, запланированные тики (ключ, порядок,
дедупликация, отличие от случайных, лимит каскада).

**77b — очередь (сделано).** `crates/net/src/game/scheduled.rs`:
`ScheduledTicks` (BTreeMap `(due, x, y, z, kind)`, индекс для дедупликации,
`take_due` в каноническом порядке), в `Scheduler` (игровой поток, без
блокировок), дренаж в тике, публичный `schedule_tick`/`scheduled_len`;
4 юнит-теста зелёные.

**77c — сделано.** `crates/net/src/game/neighbors.rs`: каскад обновления форм
после правки блока (порядок обхода: вниз, вверх, север, юг, запад, восток;
лимит 8; вызов из `break_block.rs`, `placing.rs`, `/setblock`, `/fill`).
Формы: ступени (через существующие помощники `placing`) и заборы (теги
`BlockTools`, сплошная грань по `LightProps::dampening == 15`, ось калитки,
исключения ванили: листья/барьер/тыквы/шалкеры). Стены пока не реализованы.
Юнит-тесты (3) зелёные. `s76` расширен до 10 клеток (`oak_fence` 106/107,
`oak_fence_gate[facing=north]` 108, `oak_stairs` 109/110), `probe-oracle.ps1`
— серия `shapes` и `gamerule random_tick_speed 0`; `run-all` передаёт
`-BlockTagsReport` для `s76`. Живой прогон: 10/10 клеток, повтор
детерминирован; дифф с ванильной серией `shapes` — **`blocks=0`**,
`heightmaps=0`, расходятся только 5 секций sky-света (известное различие
пересчёта света).

**77d — частично.** Детерминизм подтверждён (`s76` повтор даёт тот же хеш);
полный тест 1/2/4/8 потоков и оракул случайных тиков — после появления
потребителей очереди и решения блокера `s67rt`.

**Диск.** После `cleanup-data.ps1 -Apply -Class A` (шаг 76) репозиторий ~4.1 ГБ.

## Заморозка проекта (24.12.2026)

Проект временно заморожен по решению владельца. Подробный статус, блокеры,
открытые долги и инструкция по продолжению — **`docs/STATUS.md`**.

- WIP 77c закоммичен: `46ee2f5 feat: neighbor shape cascade for fences and
  stairs (step 77c)`; `cargo fmt`/`clippy`/`test --workspace` зелёные.
- `cleanup-data.ps1 -Apply -Class A`: освобождено **5 034 МБ** (`target/debug`,
  `mod/build`, логи клиентов), лог `E:\MineRust-data\cleanup-20261224-022811.log`.
- По решению владельца дополнительно удалены исследования и кэши (24.12.2026):
  в `E:\MineRust-data` — 94 каталога (`autotests`, `testclient-natives`,
  `clients`, `oracle-base`, все `step*`, `live-repro*`, stale-миры) на
  **20 011 МБ**; удалён `target` (**1 123 МБ**). Оставлено для возобновления:
  шаблоны миров, `golden`, `reports`, `vanilla`, `vanilla-src`, `server.jar`,
  `gradle-home`/`gradle-dist`, `traces`, `testclient-libs`, `deslop`, `tools`.
- `repo 437 МБ, data 1 261 МБ, free 90.9 ГБ`.
- Блокеры без изменений: `s67rt` (y=201 `minecraft:air`), остатки шага 65.
