# tools/testclient — тестовые клиенты 26.3 для автосценариев видимости (Шаг 9)

Автономная проверка «что видит клиент B у игрока A» (поза, углы, взмах, режим
игры) вместе с сетевым трейсом. Два клиента, ограничение памяти, запуск одной
командой.

**Юридическое.** Здесь нет кода и ассетов Minecraft. Клиентский jar, библиотеки
и ассеты берутся из **уже установленной игры владельца** (ElyPrismLauncher /
`.minecraft`) и подчиняются EULA и лицензии игры владельца. Скачивание ведётся
только с официальных серверов Mojang (piston-meta/piston-data) и Fabric
(meta.fabricmc.net/maven), с проверкой SHA1/SHA256 там, где манифест её даёт.
Реальных учётных данных нет и не используется: токен — заглушка, подключения
только к `127.0.0.1`. Декомпилированные исходники игры не читаются и не
включаются.

## Состав (Этап А)

| Файл | Что делает |
|---|---|
| `client.bat <ник> [адрес]` | запуск одного ванильного клиента 26.3 (обёртка над `launch-client.ps1`) |
| `launch-client.ps1` | правка `options.txt` (дальность 10), старт java, логи в gameDir |
| `New-ClientLaunch.ps1` | сборка команды из `version.json` (main class, classpath, natives, аргументы) |
| `print-launch.ps1` | отладка: печать собранной команды без запуска |

Всё вне Cargo workspace — Rust-код проекта и тесты не трогаются.

## Каталог данных и пути

Скрипты не содержат личных путей. Корень данных задаётся переменной
окружения `MINERUST_DATA` (по умолчанию `E:\MineRust-data`); его можно
переопределить на своей машине:

```powershell
$env:MINERUST_DATA = 'D:\MineRust-data'
```

Внутри него лежат `clients\`, `testclient-natives\`, `world-template-v3\`,
`server.jar`, `reports\`, `golden\` и `autotests\`. Установка игры
(`.minecraft` и ElyPrismLauncher) ищется в `$env:APPDATA`; путь к jar,
библиотекам, ассетам и java можно задать параметрами `New-ClientLaunch.ps1`
(`-VersionJson`, `-LibrariesRoot`, `-ClientJar`, `-AssetsRoot`, `-JavaExe`,
`-ClientsRoot`, `-NativesRoot`). Скрипты анализа в `tools/trace-analyze`
используют ту же переменную `MINERUST_DATA`.

## Источники фактов (проверены запуском 14.11.2026)

- **Java**: `java-runtime-epsilon` (Microsoft OpenJDK 25.0.1) из
  `ElyPrismLauncher\java\` — та же, что указана в манифесте версии
  (`javaVersion.component=java-runtime-epsilon`, major 25).
- **Клиентский jar 26.3**:
  `ElyPrismLauncher\libraries\com\mojang\minecraft\26.3\minecraft-26.3-client.jar`
  (sha1 `e877b6a0…` из манифеста; путь подтверждён логом `data::load`).
- **Библиотеки/natives**: `ElyPrismLauncher\libraries` (те же, что качает
  лаунчер), natives распаковываются в temp по правилу из манифеста
  (`${natives_directory}/java`).
- **Ассеты**: `ElyPrismLauncher\assets` (assetIndex id `34`).
- **Аргументы запуска**: секции `jvm`/`game` официального
  `versions/26.3/26.3.json` (из version_manifest_v2). Секция
  `default-user-jvm` лаунчера (ZGC и пр.) намеренно не применяется; лимиты
  памяти по правилу задания: `-Xms512M -Xmx2048M`.
- **Автоподключение**: 26.3 поддерживает `--quickPlayMultiplayer <host:port>`
  (ключ `is_quick_play_multiplayer` в манифесте) — клиент сам заходит на
  сервер. Проверено запуском (см. отчёт Шага 9).
- **UUID offline**: MD5 от `OfflinePlayer:<ник>` с битами RFC 4122 v3 — сверен
  с тем, что показывает ванильный сервер в логе.
- **options.txt**: ключи `renderDistance`, `simulationDistance` сверены с
  настоящим файлом игры 26.3; ставятся в 10.

## Запуск

Ручной клиент (этап А, **без мода и без токенов**; обёртка — `client.bat`):

```bat
tools\testclient\client.bat Alice 127.0.0.1:25565
tools\testclient\client.bat Bob   127.0.0.1:25565
```

Из проводника: двойной клик по `tools\testclient\client.bat` открывает консоль и
просит ник — так удобно для одного клиента; для двух клиентов надёжнее запустить
команду из консоли дважды (или создать два ярлыка с аргументами `Alice` / `Bob`).

Настройки — те же, что у автостенда: отдельный `--gameDir
E:\MineRust-data\clients\<ник>` (вне репозитория), `-Xms512M -Xmx2048M`,
`renderDistance`/`simulationDistance` = 10, offline UUID по правилу
`OfflinePlayer:<ник>` и автоподключение quickPlay на указанный адрес.
Логи клиента — `<gameDir>\client-stdout.log` / `client-stderr.log`.

**Проверено запуском 15.11.2026** (наш сервер, `listen 127.0.0.1:25565`, мир из
`E:\MineRust-data\world`): оба клиента вошли — серверный лог
`player joined player=Alice entity_id=1` и `player joined player=Bob
entity_id=2`; на клиентах дальше видна загрузка чанков.

## Живой прогон Шага 30 (одна команда, без ручных шагов)

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\testclient\run-live-step30.ps1
```

Скрипт сам проверяет предусловия (Java 25, свежесть `server`/`mcproxy`/
`trace-dump`/`replay-bot` и мода, `gamemode=survival`, свободные порты
`25565/25566/25575` и `25571..25581`, отсутствие чужих java-процессов проекта,
семь световых точек, трейсы S22/S26b, `reports/`), затем выполняет шаги и
пишет `summary-step30.md`/`.json` в каталог прогона (`-RunDir`, по умолчанию
`E:\MineRust-data\autotests\step30-live-<время>`):

1. golden S22/S26b/S17: `miss` (ванильный producer пишет эталон) → `hit`
   (наш сервер), таблица времени/`hit`/`miss`/`diffs`;
2. свет клиентом в семи точках, ваниль и наш сервер, допуск 0;
3. экспорт `lightprops` в `reports/lightprops.json`;
4. replay-bot S22/S26b медленно и с `--speed`/`--max-gap-ticks`.

Полезные флаги: `-DryRun` (всё проверить и напечатать план без GUI), `-Build`
(собрать бинарники и мод), `-SkipGolden`/`-SkipLight`/`-SkipReplay`,
`-StepTimeoutSec` (таймаут шага), `-RunDir`, `-FastSpeed`. Каждый шаг при FAIL
печатает последние 50 строк лога и прогон продолжается; в конце убиваются
только процессы проекта. Коды выхода: `0` всё прошло, `1` был FAIL, `2` среда
не готова, `3` нет интерактивного GUI (точная причина — в сводке).

For the light probe the cells come from `step30-light-points.json` (chosen with
`cargo run -p parity --example light_points -- <trace>`) and the scenario is
`scenarios/step30-light.json`. The mod needs the `light` and `lightprops`
commands; the seven cells are open sky, under an overhang, a pit, a cave near
spawn, a pond, a shadowed slope and a surface cell above a cave.

Our server's block-light recalculation (Шаг 32c) is opt-in:
`-OursLightReport <lightprops.json> -OursLightRecalc` (default budget 4096,
`-OursLightBudget N` overrides it). The runner keeps a `RUST_LOG` the caller
set, so `RUST_LOG=info,net::store=debug` prints the per-edit/step measurements.

## Что ещё не в репозитории (намеренно)

Скачанные jar/ассеты, папки `clients/`, `autotests/`, `traces/`, `natives`,
токены и собранный jar мода лежат **вне репозитория** — под `E:\MineRust-data`
(путь задаётся в скриптах: `-ClientsRoot`, `-NativesRoot`, `RunDir`). В
репозиторий они не попадают в принципе; `.gitignore` дополнительно исключает
`target/`, `server.toml`, `graphify-out/` и `__pycache__/`. В репозитории —
только скрипты, исходники мода, README и JSON-сценарии.

## Состав (Этап Б, мод)

Каталог `mod/` — Fabric-мод, который превращает клиент 26.3 в управляемый
тестовый клиент (JSON-команды по локальному сокету). Исходники мода в репо;
jar-сборка, кэш Gradle/Loom и run-каталоги — нет.

| Файл | Что делает |
|---|---|
| `mod/build.gradle`, `settings.gradle`, `gradle.properties` | каркас Loom по официальным версиям Fabric (см. ниже) |
| `mod/src/main/resources/fabric.mod.json` | манифест мода (`id=testclient`, entrypoint `client`) |
| `mod/src/main/java/dev/minerust/testclient/` | код мода: `TestClientMod` (entrypoint), `ControlServer` (JSON-сокет 127.0.0.1), `CommandDispatcher` (команды на клиентском тике), `InputCommands` (`look`/`key`), `ObserveCommand` (`observe`), `SessionCommands` (сессия), `TickQueue` (планировщик тиков) |
| `Invoke-Rcon.ps1` | RCON-клиент консоли ванили (`save-all flush`, `/tp`, `/gamemode` для оркестратора; RCON включён в `server.properties` стенда, только 127.0.0.1) |

**Версии (все — официальные источники Fabric/Mojang, проверены 14.11.2026):**
Minecraft `26.3`, fabric-loader `0.20.1` (meta.fabricmc.net/v2/versions/*),
fabric-loom `1.19.4` (maven.fabricmc.net), Fabric API `0.166.2+26.3`
(maven.fabricmc.net), Gradle `9.9.1` (services.gradle.org, SHA256 сверен),
Java 25 (JDK Adoptium 25.0.4 — совместим с runtime клиента 25.0.1).

**Сборка** (из каталога `mod/`, Gradle-дистрибутив и кэш — на E:):

```powershell
$env:JAVA_HOME = 'C:\Program Files\Eclipse Adoptium\jdk-25.0.4.7-hotspot'
$env:GRADLE_USER_HOME = 'E:\MineRust-data\gradle-home'
& 'E:\MineRust-data\gradle-dist\gradle-9.9.1\bin\gradle.bat' build
```

Артефакт: `mod/build/libs/testclient-mod-<версия>.jar`. Loom скачивает
Minecraft и библиотеки только с официальных серверов Mojang/Fabric
(piston, launcher.mojang.com, maven.fabricmc.net).

**Запуск Fabric-клиента** (мод + сокет, команды — newline-delimited JSON):

```powershell
& tools\testclient\launch-fabric-client.ps1 -Nick Alice -Address 127.0.0.1:25565 -ControlPort 25571
```

Протокол сокета: запрос `{"id":1,"cmd":"ping","args":{}}` (по строке),
ответ `{"id":1,"ok":true,"result":{...}}` либо `{"id":1,"ok":false,"error":"..."}`.
Сокет слушает только `127.0.0.1`, по умолчанию порт `25571`
(переопределяется `-Dtestclient.port`). Мод ставится в `<gameDir>/mods`,
Fabric loader + fabric-api берутся с официального maven.fabricmc.net
(SHA1 сверяется) и кэшируются в `E:\MineRust-data\testclient-libs`.
Профиль клиента — официальный JSON Fabric
(`meta.fabricmc.net/v2/versions/loader/26.3/0.20.1/profile/json`).

**Команды этапа Б3** (все только через клиентский путь ввода, ни одного
пакета вручную; имена пакетов/идентификаторы —
`E:\MineRust-data\reports\packets.json`):

- `look {dx, dy}` — дельты мыши через `Entity.turn(double,double)`.
  Измерено: 1000 дельт по вертикали ≈ 150° (0.15°/дельта при сенсе по
  умолчанию); точные углы после поворота читаются через `observe`.
- `key {key, action, hold_ms}` — `action` = `down`/`up`/`tap` (по умолчанию
  tap), `hold_ms` длительность tap (по умолчанию 100). Ключи:
  `up/down/left/right/jump/shift/sprint` — held-клавиши через
  `KeyMapping.setDown` (путь GLFW-состояния; сервер получает
  `player_input`, id 43, при изменении input — подтверждено hold ≥ 2 с);
  `attack`/`use` — клавиши-биндинги через `KeyMapping.setDown` +
  `KeyMapping.click(getDefaultKey())` (путь GLFW-клика; сервер получает
  `punch`, id 46, и `player_action`, id 41, при копании — подтверждено);
  `swing` — `player.swing(MAIN_HAND, SwingAnimation.DEFAULT, broadcast)`
  (сам по себе 46 не даёт; используется как часть сценария).
  Путь `path:"mouse"` (`MouseHandler.onButton`) — **только диагностический,
  сценариями не используется** (решение владельца, Б4): он не производит ни
  41, ни 46. Для S3: взмах в воздух и удержание на блоке различаются по
  трейсу (удержание даёт много 46 — факт и порядок пакетов, количество не
  считается).
- `observe` — снимок состояния: позиция, yaw/pitch, режим игры, версия,
  maxMemory, `windowActive`, `mouseGrabbed`, `paused`, `keyAttackDown`,
  `keyUseDown`, тип цели прицела (`MISS`/`BLOCK`/`ENTITY`) и блок под
  прицелом. `screen == null` в 26.3 публичного API не имеет — факт
  «экран открыт» заменён эквивалентом `mouseGrabbed == false`.
  Форма `observe {player:"Alice"}` — что видит этот клиент у другого
  игрока (поза/углы из `ClientLevel.players()`, режим игры из
  player-info): это и есть проверка «клиент B у игрока A» (Б5, подтверждено
  запуском: yaw A у B 12.66 ≈ локальные 12.75 с учётом квантизации углов
  сервером, режим игры совпадает).

**Команды этапа Б4** (сессия):

- `wait {ms}` — ответ приходит после `ms` реальных клиентских тиков
  (мир продолжает тикать; клиентский тред никогда не блокируется).
  Таймаут сокета поднимается автоматически (мс + 3 с).
- `disconnect` — `Minecraft.disconnectFromWorld(Component)` (путь кнопки
  Disconnect): сервер сразу видит чистый `Disconnected`. Альтернатива
  `disconnectWithSavingScreen` (попытка 1) обнуляет игрока, но оставляет
  соединение до keepalive-таймаута — не используется.
- `command {text}` — чат-команда через `ClientPacketListener.sendCommand`
  (путь экрана чата); ответ сервера приходит как chat, не в ответе.
- `screenshot {name?}` — `Screenshot.takeScreenshot` (путь F2) пишет
  `<gameDir>/screenshots/<name>.png` и возвращает путь + факт файла.
- `connect` — **заблокировано, причина не установлена** (две попытки,
  третья не делается — решение владельца, Б4). Гипотезы (не проверены,
  декомпиляция запрещена): (а) parent-экран обязателен ненулевой
  (`JoinMultiplayerScreen`); (б) приватное `Minecraft.pendingConnection`
  блокирует повторный connect; (в) `ServerData` требует
  инициализированного состояния. Команда остаётся в коде; сценарии
  используют запуск клиента сразу подключённым (quickPlay
  `launch-fabric-client.ps1`).

**Команды сбора данных из jar** (данные игры, не сценарии):

- `shapes {path}` — пишет `{path}` = `reports/collision.json`: для каждого
  непустого состояния `BlockState.getCollisionShape(level,pos).min(Y)`
  (низ коллизионных коробок в клетке), измеренный в воздушной клетке над
  игроком. Источник правила ползания (Шаг 15 п.5, `collision_report`).
- `hardness {path}` — пишет `{path}` = `reports/hardness.json`: для каждого
  состояния `BlockState.getDestroySpeed(level,pos)` (твёрдость; `< 0` —
  неразрушимо) и `Player.getDestroySpeed(state)` (скорость копания держащим
  руку пустой), плюс список неразрушимых id и список состояний с
  `requiresCorrectToolForDrops()` (`toolRequired`, Шаг 17a). Источник
  серверного таймера копания (Шаг 16a/17a, `hardness_report`). Обе команды
  читают только публичный API игры и пишут файл вне репозитория.
- `digpacket {k, start?, x?, y?, z?}` — диагностический путь Шага 17b;
  S16 дополнительно использует явную координату, потому что проверяет
  сохранение, а не raycast. Шлёт `player_action` **start** (`0`) по блоку под прицелом или по `(x,y,z)` и
  через `k` клиентских тиков **finish** (`3`) для той же позиции и грани; пакет
  `ServerboundPlayerActionPacket` собирается и отправляется сам
  (`ClientPacketListener.send`), номера последовательности выдаёт команда.
  `start:false` — управляющий опыт: finish без start (сервер его игнорирует).
  Нужна, чтобы измерить, при каком `k` ванильный сервер принимает finish,
  вместо подбора допуска. **Ключевой факт:** `MultiPlayerGameMode.destroyBlock`
  и `stopDestroyBlock()` шлют action **2 (abort)**, а не 3 — abort не
  принимается никогда (доказано трейсом, первая версия команды так и падала);
  action 3 клиент шлёт только сам при полном локальном прогрессе. Никогда не
  вызывается из `run-scenario.ps1`. С Шага 18.0.2 результат несёт ещё и
  контекст клиента на момент пакета (`gameMode`, `onGround`, `heldItem`,
  `heldCount`, `blockDestroySpeed` = `Player.getDestroySpeed(state)`), чтобы
  проверить, не по ним ли ванильная граница приёма.

**Диагностика входа атаки (Б3, решение владельца: сначала факты).**
Факты `observe` до/во время/после атаки: при пустом приёме
`MouseHandler.onButton` (все ворота открыты — окно активно, мышь
захвачена, экранов нет, прицел на блоке) состояние `keyAttackDown`
остаётся `false` и серверных пакетов нет. Путь через `KeyMapping`
(`setDown` + `click`) — `keyAttackDown: true` во время удержания,
копание начинается, трейс: `player_action` ×4 + `punch` ×19; атака в
воздух (тип прицела `MISS`): ровно 3 `punch` на 3 тапа. Принятый путь
атаки — KeyMapping (вариант 2); вывод «реализуемость через
`MouseHandler.onButton`» — SOURCE: наблюдение запуском, механизм отбора
внутри клиента не изучался (декомпиляция запрещена).

## Этап В: автосценарии видимости A→B

`run-scenario.ps1` — оркестратор: стенд (ваниль + mcproxy), клиенты Alice/Bob,
сценарии из `scenarios/s1..s4.json`, проверки по `observe`-командам мода и трейсам
mcproxy, итог `summary.json` в каталоге `E:\MineRust-data\autotests\<дата-время>\`.
Стенд поднимается и гасится автоматически; клиенты убиваются между сценариями
(живой процесс держит natives и после `disconnect` валидно сидит на экране списка
серверов — это не баг входа).

- **S1** (поза через перезапуск, сценарий владельца): A заходит, поворачивается
  (tap движения — см. находки), отключается; `save-all flush` по RCON; процесс A
  убит и перезапущен через quickPlay; затем B. Проверки: (1) B видит ненулевые
  yaw/pitch A в течение 500 мс после входа; (2) поворот пережил перезапуск — по
  NBT playerdata (primary) ИЛИ по трейсу входа A (secondary).
- **S2** (углы): три поворота, B наблюдает дельты yaw/pitch по seq (tolerance 1.5°).
- **S3** (взмах): воздух — punch без player_action; удержание на блоке —
  player_action + punch после; порядок по seq. Количество не считается.
- **S4** (game mode): B видит survival → creative (RCON `gamemode`) → survival.

### Находки отладки (26.3, по трейсам mcproxy)

1. **Поворот не уходит серверу сам по себе**: `look` меняет углы только на клиенте;
   serverbound `move_player_rot` / `player_input` появляются после тапа движения
   (`up` tap) — он проталкивает углы. Сценарии делают tap после каждого поворота.
2. **Клиент готов к командам не сразу**: `player_loaded` уходит ~3.5 с после входа;
   команды, посланные сразу после join-строки лога, молча не отправляются по проводу.
   `Start-Client` ждёт join-строку + 5 с.
3. **Протокол big-endian**: float в пакетах и в NBT читаются BE (BitConverter LE даёт
   мусор). `Find-RotationInTrace` и `Get-PlayerRotationFromNbt` читают BE.
4. **playerdata 26.3**: `<world>/players/data/<uuid>.dat`, первые три группы UUID
   в имени файла реверсятся по байтам (08059210-... → 10920508-...). Тег `Rotation`
   — TAG_List из двух float BE.
5. **`Write-Host` не попадает в pipeline**: launch-скрипт дублирует offline-uuid
   через `Write-Output`, иначе оркестратор не находит playerdata.

### `trace-dump` (Шаг 27a): поля пакетов без ручного декодирования

`cargo build -p parity --bin trace-dump` собирает утилиту; она читает
`proxy-conn-*.jsonl` и печатает выбранные пакеты с раскодированными полями
(`pos`, `face`, `state`, `yaw`, `pitch`, `sequence`). Пакеты без кодека
печатаются как `hex` + длина; `--json`/`--csv` дают машинный вывод, `--dir sb|cb`
и `--from-ms/--to-ms` — фильтры.

```powershell
# все клики и ack одного трейса: поля + коалесценция ack по sequence
.\target\debug\trace-dump.exe <runDir>\mcproxy\proxy-conn-1.jsonl `
  --packet minecraft:use_item_on,minecraft:block_changed_ack --fields

# только движение в окне времени, JSON (по строке на пакет)
.\target\debug\trace-dump.exe <trace> --packet minecraft:move_player_pos_rot `
  --dir sb --from-ms 61000 --to-ms 62000 --fields --json

# какие пакеты вообще есть в трейсе
.\target\debug\trace-dump.exe <trace> --list-names
```

`block_changed_ack` печатает `covers=<n> coalesced=<bool>`: сервер
коалесцирует ack одного тика, поэтому `ack < use` — норма, а сверять надо
по `sequence` (`problems.md`, шаг 26b). Раннер использует ту же утилиту через
`Invoke-TraceDump` (`scenario-lib.ps1`); перед прогоном `trace-dump.exe` должен
быть собран (раннер сам бинарники не собирает).

### Эталоны (golden) и флаги раннера (шаг 27b)

Ванильный прогон сценария (`s17`, `s22`, `s26b`) сохраняет свой артефакт
(`s17-samples.json`, `s26b-samples.json`, `s22-client-chunks.json`) в хранилище
вне репозитория: `E:\MineRust-data\golden\<сценарий>\<ключ>\` (`samples.json` +
`meta.json`). Ключ — SHA-256 от четырёх входов:

1. SHA-256 файла сценария (`scenarios/*.json`);
2. SHA-256 `server.jar` (версия игры);
3. SHA-256 `world-template-v3\level.dat` (шаблон мира);
4. хеш профиля настроек: выбранные ключи `vanilla\server.properties` (без
   временной метки в заголовке, секретов и портов) плюс канонические gamerules
   `doImmediateRespawn=true;doMobSpawning=false;randomTickSpeed=0`.

Поэтому смена сценария, версии игры, шаблона мира или профиля настроек — это
промах по построению, а совпадение означает тот же эталон.

```powershell
# vanilla: создать/обновить эталон (miss пишет, hit не перезаписывает)
.\run-scenario.ps1 -Scenarios s26b -Target vanilla -RefreshGolden

# ours: сравнить с эталоном по кейсам, без запуска ванили
.\run-scenario.ps1 -Scenarios s26b -Target ours -OursDevGeometry <file>

# только выбранные кейсы
.\run-scenario.ps1 -Scenarios s17 -Target ours -Cases stone,glass

# быстрый цикл ours без эталонов
.\run-scenario.ps1 -Scenarios s26b -Target ours -OursOnly
```

Если на ours-прогоне эталона нет (или передан `-RefreshGolden`), раннер до
старта своего сервера запускает ванильный подпрогон в
`<runDir>\golden-producer-*`, чтобы получить/обновить эталон; при попадании
ваниль не запускается вообще. Раннер печатает `golden: hit|miss|wrote|refresh`
и пишет это в `summary.txt`; при промахе сравнение по кейсам даёт
`golden: ... matches the stored vanilla baseline`.

Свежесть бинарников: без `-Build` раннер отказывается работать, если
`server.exe`/`mcproxy.exe`/`trace-dump.exe` старше самого нового
`crates\**\*.rs`; `-Build` пересобирает их (`cargo build -p server`,
`cargo build -p parity --bin mcproxy --bin trace-dump`; с `-Release` —
`--release`). Чистые функции эталонов проверяются
`tools\testclient\tests\golden.Tests.ps1`.

## Этап Г: прогоны против нашего сервера, таблица «байты → эффект»

`run-scenario.ps1 -Target ours` — тот же оркестратор и те же сценарии, но вместо
ванили за mcproxy (127.0.0.1:25565 → 25566) стоит наш `server.exe` (конфиг
собирается из рабочего `server.toml` с заменённым `listen`; наш сервер слушает
25566 напрямую — порт upstream mcproxy берётся из ванильного `server.properties`).

**Конфигурация mcproxy:** перед запуском `mcproxy.exe` переменная
`MINECRAFT_SERVER_TOML` должна указывать на полный, валидный `server.toml` со
всеми обязательными полями конфигурации MineRust, включая `motd`, а также с
правильными путями к `vanilla_server_jar`, `vanilla_server_dir` и
`packets_report`. Не указывайте урезанный файл только с `listen` и путями:
`mcproxy` загружает его как полную конфигурацию приложения и завершится с
ошибкой `missing field motd`. Harness явно передаёт полный конфиг проекта
процессу mcproxy. Значение `motd` по умолчанию в конфигурации mcproxy отдельно
не менялось.

### S22: телепортация и окно чанков (Шаг 26a, диагностический прогон)

Запуск сначала на MineRust, затем на ванили:

```powershell
$env:MINECRAFT_SERVER_TOML = 'E:\MineRust-data\live-repro\server.toml'
& .\tools\testclient\run-scenario.ps1 -Scenarios s22 -Target ours `
  -RunDir 'E:\MineRust-data\autotests\step26a-ours-s22'

& .\tools\testclient\run-scenario.ps1 -Scenarios s22 -Target vanilla `
  -VanillaOpsLevel 2 -VanillaOpsPlayer TpA `
  -RunDir 'E:\MineRust-data\autotests\step26a-vanilla-s22'
```

`-VanillaOpsLevel` обязан совпадать с `opLevel` в `s22-teleport-chunks.json`
(сейчас 2 — столько нужно ванильному `/tp`): harness проверяет это до старта
клиентов и останавливает прогон с `[FAIL] S22 vanilla operator configuration`.

Оба таргета получают `/tp` одинаково: TpA шлёт команду через control-порт
клиент-мода (`New-CommandCmd`, тот же путь, что в S21). Ванильная консоль для
`/tp` не годится — `tp x y z` и `tp <ник>` из консоли отвечают
`An entity is required to run this command here` (прогон 2026-11-29 vanilla r2:
ни один из семи телепортов не сработал). Клиент-мод только опрашивает
публичный `observe.loadedChunks` и подаёт ввод ходьбы. Сценарий записывает
`summary.json`, `s22-client-chunks.json`, `s22-server-commands.json`, mcproxy
JSONL трассы; на MineRust дополнительно включается `MINECRAFT_SESSION_TRACE` и
`RUST_LOG=net=debug` для логов центра, окна, `teleport_id` и чанковых пакетов.
Сравнить в отчётах нужно повторный `/tp` подряд и перемещения между spawn, целью
игрока и координатами вне начальной зоны. Серверный код до сравнения этих двух
прогонов не меняется. Ходьба после телепорта проверяется на 20–30 блоков;
неуспешный ходовой замер нельзя считать PASS.

**Геометрия S22:** шаблонный мир — это океан с холмами (read-only сканирование
1224 чанков не нашло ни одного ровного 36-блочного коридора), поэтому сценарий
строит каменную плиту (`geometry` в `s22-teleport-chunks.json`, верх y=182 —\nна 4 блока выше максимума рельефа в зоне плиты y=178; плита на y=145\nоказалась внутри горы, и ходьба в прогоне vanilla r3 прошла 0.20 блока) за
пределами начального окна. На MineRust плита подаётся на старте через
`-OursDevGeometry` (harness сам подставляет путь `<RunDir>\s22-dev-geometry.txt`,
если флаг не передан); на ванили те же команды выполняются после входа клиента
через консоль: сначала `forceload add` (блоковые координаты из
`forceloadBlocks` — ванильный `/forceload add` принимает блоки и сам переводит
их в чанки; в прогоне r2 передача чанковых координат замарковала `[1,-1]..[1,0]`
и оба `fill` упали с `That position is not loaded`), затем `fill`. Цели
телепортов (`insideTarget`, `farTarget`, `farTarget2`, `walkTarget`) задаются в
том же JSON и проверяются на достижение позиции.

Свежий позиционный старт: для ours-прогона S22 harness автоматически берёт
`-OursSaveDir <RunDir>\save`, чтобы join-поза совпадала с ванилью (обе —
world spawn `(96.5,145,-31.5)`), а не повторяла сохранённую позу прошлого
прогона внутри ствола дерева.

**Конфигурация mcproxy:** перед запуском `mcproxy.exe` переменная
`MINECRAFT_SERVER_TOML` должна указывать на полный, валидный `server.toml` со
всеми обязательными полями конфигурации MineRust, включая `motd`, а также с
правильными путями к `vanilla_server_jar`, `vanilla_server_dir` и
`packets_report`. Не указывайте урезанный файл только с `listen` и путями:
`mcproxy` загружает его как полную конфигурацию приложения и завершится с
ошибкой `missing field motd`. В тестовом harness mcproxy получает полный
рабочий `server.toml` проекта; его upstream-порт по-прежнему читает из
`vanilla_server_dir/server.properties`. Значение `motd` по умолчанию в
конфигурации mcproxy отдельно не менялось.
У нашего сервера нет RCON и playerdata, поэтому `save-all flush` и `gamemode`
в этом режиме пропускаются с явной записью пробела в отчёт, а join-gate идёт по
self-`observe` (`inGame`), а не по логу ванили.

### S16: автоматическая проверка сохранения мира (Шаг 23b)

Готовые строки локального `server.toml` владельца:

```toml
save_dir = 'E:\MineRust-data\worlds\s16-manual'
world_autosave_ticks = 40
save_ignore_world_mismatch = false
```

`save_dir` обязан быть отдельным каталогом: не template v3 и не
`vanilla\world`. `40` тиков — тестовые 2 секунды; для обычного сервера default
остаётся `6000`.

Автопрогон release (runner всё равно генерирует отдельный config внутри
`RunDir` и повторно использует его при restart):

```powershell
$run = 'E:\MineRust-data\autotests\2026-11-18_s16-ours'
& .\tools\testclient\run-scenario.ps1 `
  -Scenarios @('s16a','s16b') -Target ours -Release `
  -RunDir $run -OursSaveDir (Join-Path $run 'save') `
  -OursWorldAutosaveTicks 40 -OursSaveIgnoreWorldMismatch false
```

- **S16a:** dirt, short grass, seagrass и kelp ломаются; runner посылает
  нашему серверу console-команду `stop` в stdin (как ванильная консоль), требует
  завершившийся процесс (`exitCode=0`) и строки
  `final world save flushed` → `world-save writer stopped` →
  `player saves flushed`, перезапускает тот же config, затем A и поздний B
  читают клетки командой `block {x,y,z}`.
- **S16b:** первая правка ждёт больше `world_autosave_ticks` и CRC-valid
  `.mrchunk`; вторая делается после autosave. Runner жёстко завершает точный
  PID (`Stop-Process -Force`), перезапускает сервер и требует сохранения первой
  правки; вторая может сохраниться или откатиться. Все `.mrchunk` проверяются по
  CRC, `.tmp` не допускаются.
- Обе фазы сравнивают SHA-256 всех файлов template v3 и `vanilla\world` до и
  после. `mcproxy` между поколениями сервера не перезапускается; GUI-клиенты
  перезапускаются через quickPlay.

### S17/S18: творческий инвентарь и постановка блоков (Шаг 24c)

`scenarios/s17-creative-place.json` (`s17`) — 14 кейсов творческой постановки
(pick → hotbar → `use_item_on`), фикстура собирается командами
`setblock`/`fill`. С 24c сценарий идёт и на ванили, и на нашем сервере:

- **vanilla**: фикстура уходит в консоль сервера, клиенты телепортируются
  `/tp`, раннер пишет `s17-samples.json` (кейсы + wire-строки + инвентарь из
  `players/data/*.dat`) и требует, чтобы клиенты отключились **до** чтения
  трейсов (иначе поток entity-пакетов не даёт чтению сойтись).
- **ours**: та же фикстура пишется в файл `-OursDevGeometry` и применяется
  нашим сервером при старте (у нас нет консоли/`/fill`), телепорт — командой
  тест-мода (`tp`), режим на входе — `-OursGameMode 1`, сейв — `-OursSaveDir`.
  Проверки те же плюс итоговый state id: мод возвращает имя и `properties`
  блока, раннер резолвит id по `reports/blocks.json`.

`scenarios/s18-block-persist.json` (`s18`) — три постановки живым путём
(меню креатива → клавиша хотбара → `use`), graceful stop (`stop` в stdin),
рестарт на том же `save_dir` и проверка, что A и B видят те же state id и
свойства, а хотбар A лежит в `players/data/<uuid>.dat`. На рестарт раннер
пишет отдельный конфиг с платформенной геометрией (только пол под стойкой):
dev-геометрия применяется на каждом старте после загрузки сейва и иначе
вернула бы `dest` в `initial` (баг r1, тест
`tests/placement-runner.Tests.ps1`).

> **`spawn-protection=0` в ванильном `server.properties` (Шаг 31b).** Мировой
> спавн шаблона — `(96,145,-32)`; первые шесть клеток S17 (`x=80…110`,
> `z=-20…-21`) лежат внутри квадрата 16 блоков, и ванильный сервер молча
> отбивает их постановку (`spawn-protection=16`). Гипотеза проверена: при
> значении `0` ванильный прогон дал 104/104 проверки без ошибок и записал
> эталон. Поэтому харнесс держит `spawn-protection=0`; на наш сервер это не
> влияет — только на ванильный эталон.

```powershell
$run = 'E:\MineRust-data\autotests\2026-11-18_s17-vanilla'
& .\tools\testclient\run-scenario.ps1 -Scenarios s17 -Target vanilla -Release `
  -RunDir $run

$run = 'E:\MineRust-data\autotests\2026-11-18_s17-ours'
& .\tools\testclient\run-scenario.ps1 -Scenarios s17 -Target ours `
  -RunDir $run -OursDevGeometry "$run\dev-geometry.txt" `
  -OursSaveDir "$run\save" -OursGameMode 1

$run = 'E:\MineRust-data\autotests\2026-11-18_s18-ours'
& .\tools\testclient\run-scenario.ps1 -Scenarios s18 -Target ours `
  -RunDir $run -OursDevGeometry "$run\dev-geometry.txt" `
  -OursSaveDir "$run\save" -OursGameMode 1
```

Прогон **2026-11-14_1735** (чистый): S2 **6/6 PASS**, остальное — честные пробелы
возможностей нашего сервера (не баги стенда). S4 **3/3 PASS** остался за ванилью
(там RCON есть).

### Таблица «байты → эффект» (26.3, наш сервер, трейсы 2026-11-14_1735)

Что клиент шлёт (serverbound, id из `reports/packets.json`) → что видит второй
клиент B (факты `observe` + clientbound-трейс B):

| Байты (A → сервер) | Что делает наш сервер | Эффект у B |
|---|---|---|
| 32 `move_player_rot` (S2: 3, S3: 2) | `store_move` → тик `apply_move` | **углы доходят**: 3 clientbound `move_entity_rot` (57) у B, дельты yaw/pitch сходятся (6/6, ошибка ≤ 0.7° — квантование 1.40625°) |
| 31 `move_player_pos_rot` (0) / 30 `move_player_pos` | `store_move` → `apply_move` | поза доходит: `entity_position_sync` (35) при прыжках за пределы delta-кодирования; B видит координаты A |
| 43 `player_input` (S2: 6, S3: 0) | `store_input` → `apply_input` | флаги в состоянии игрока; с шага 10 подтверждённые переходы sneak/sprint дают B `set_entity_data` (101) `02 → 00 → 08 → 00` + `update_attributes` (134) для sprint (S5, `01 00 00 02 ff` …) |
| 46 `punch` (S3: 4) | `store_swing` → тик `record_swings` | **взмах невидим**: clientbound `swing_animation` (123) / `animate` у B — 0 (броадкаст не подключён: `drain_swings` не вызывается) |
| 1 `attack` (S3: 4) | игнорируется (default-ветка) | нет эффекта |
| 41 `player_action` (S3: **0**) | — | **копание не стартует**: на ванили удержание на блоке даёт `player_action` ×4 + `punch` ×19, у нас — только `attack`(1) + `punch`(46); клиент не считает это копанием (SOURCE: наблюдение, причина не установлена — чанки присланы, 473 `level_chunk_with_light`) |
| 44 `player_loaded` | маркер готовности клиента | join-gate для `-Target ours` (self-`observe` `inGame`) |

Что B получает от сервера (clientbound) → что проверяет `observe` у B:

| Байты (сервер → B) | Кто шлёт | Факт у B (`observe {A}`) |
|---|---|---|
| 57 `move_entity_rot` (3) | повороты A | `rot.yaw/pitch` — **дельты сходятся** (S2 6/6) |
| 35 `entity_position_sync` / 33 `move_entity_pos` | движение A | `pos` — координаты A |
| 1 `add_entity` (1) | вход A | `found: true`, A появляется в мире B |
| 73 `player_position` (1 при входе) / 74 `player_rotation` (0) | телепорт входа | вход в спавн; поворот клиента при входе — 74 не шлётся |
| 123 `swing_animation` (0) | **не шлётся** | взмахи A невидимы (S3 check 3 FAIL — ожидаемый пробел) |
| `player_info_update` (game mode) | вход A | `gameMode: survival` (S4 check 1 PASS); смена режима — только консолью, у нашего сервера нет RCON (S4 check 2/3 — записанный пробел) |

### Пробелы возможностей нашего сервера (результат этапа Г, не баги стенда)

1. **Сохранение позы при перезаходе** (S1): playerdata не пишется, `player_rotation`
   (74) при входе не шлётся — B видит yaw=0/pitch=0 (ваниль: сохранённые 60°/37.95°).
   Решение о персистентности — за планом M-этапов (реестр: `docs/MECHANICS.md`, п. 11).
2. **Броадкаст взмахов** (S3 check 3) — **закрыт** (коммит `c2011c2`,
   `feat: broadcast swing_animation to observers on accepted punches`). Live
   S3-air `2026-11-15_1857` на нашем сервере: 3 тапа → 3 clientbound
   `swing_animation` у B, payload `VarInt id + 00 01 06` (чек `every swing
   payload is VarInt id + 00 01 06` PASS). Ванильная связь punch→swing
   по-прежнему не один-к-одному (шаг 10 C, `docs/PROGRESS.md`).
3. **`player_action` (копание)** (S3 check 2) — **открыт**: клиент не присылает
   41; у нашего сервера нет ни декодера 41, ни пути изменения блока, поэтому
   ломание блока не работает (ручная проверка владельца 15.11.2026: блок
   исчезает только у копающего клиента — клиентский прогноз; наблюдатель блок
   не теряет). План — `docs/BLOCK-BREAKING.md`.
4. **Смена game mode** (S4 checks 2/3): у сервера нет RCON/командной строки.

Эти пробелы — содержимое плана следующих M-этапов; тест-харнес их фиксирует,
чтобы закрытие пробелов сразу подтверждалось PASS-ом тех же сценариев.

## Статус

- Этап А (батники): готов, приёмка пройдена (оба клиента на ванили 25566
  через mcproxy 25565, `-Xms512M -Xmx2048M`). Перепроверено 15.11.2026 на
  нашем сервере (`127.0.0.1:25565`): оба клиента вошли (шаг 12, п. 6).
- Этап Б (Fabric-мод): B1 (каркас Loom + сборка) готов; B2 (JSON-сокет,
  команда ping) готов, приёмка пройдена; B3 (команды ввода) готов,
  приёмка пройдена трейсом mcproxy: serverbound `player_input` (43) при
  hold движения, `punch` (46) при атаке в воздух, `player_action` (41) +
  `punch` (46) при копании блока; B4 (wait/disconnect/command/screenshot)
  готов, приёмка пройдена; `connect` заблокировано (см. выше); B5 (полная
  приёмка этапа Б) готов: два клиента, у A ввод (43/46/41 в трейсе),
  B наблюдает A через `observe {player}` (поза/углы/режим игры).
- Этап В (оркестратор S1–S4): готов, приёмка пройдена — **14/14 PASS** на ванили
  (чистый прогон 2026-11-14_1644, без ручного ввода в окнах клиентов; загрязнённые
  ручным вводом прогоны не учитывались).
- Этап Г (прогоны против нашего сервера, таблица «байты → эффект»): готов —
  прогон 2026-11-14_1735 (S2 6/6 PASS; S1/S3/S4 — зафиксированные пробелы
  возможностей нашего сервера, см. выше), таблица и выводы в разделе выше.
  Попутно найден и починен баг entry-point нашего сервера (двойная инициализация
  tracing паниковала до разбора аргументов; guard-тест `crates/server/tests/entrypoint.rs`).

## run-all и единая точка входа

`tools/testclient/run-all.ps1` — сводный раннер (Шаг 36e/37f):

```powershell
# быстрая проверка без GUI: L0 (fmt/clippy/test), предупреждения схемы,
# паритет schema:2, аудит golden
powershell -NoProfile -ExecutionPolicy Bypass -File tools/testclient/run-all.ps1 -Quick

# план и предусловия без запуска (проверено)
powershell -NoProfile -ExecutionPolicy Bypass -File tools/testclient/run-all.ps1 -Full -DryRun

# полный живой прогон; после сбоя — тот же путь с -Resume (продолжит с места)
powershell -NoProfile -ExecutionPolicy Bypass -File tools/testclient/run-all.ps1 -Full -Resume
```

Итоги: `<RunDir>\summary-all.{json,md,junit.xml}`. `-Resume` читает
`run-all-state.json` и пропускает шаги со статусом PASS.

## Gamerule: только имена 26.3

Старые имена (`randomTickSpeed`, `doMobSpawning`, `doImmediateRespawn`,
`doDaylightCycle`, `doWeatherCycle`) сервер 26.3 отвергает («Incorrect
argument»). Рабочие: `random_tick_speed`, `spawn_mobs`, `immediate_respawn`,
`advance_time`, `advance_weather`. Раннер ставит их через
`Set-VanillaGamerule`, который **читает значение обратно** и падает, если
правило не принято.

## Часы мира (S29)

Сервер ведёт `game_time` (растёт каждый тик) и `day_ticks` (только при
`advance_time`), шлёт `set_time` при входе (два часа) и каждые 20 тиков
(пустые часы), двигает часы через `/time set` и хранит их в `world.json`
(`clock{game_time,day_time}`). Сценарий `s29-clock.json` проверяет это на
живом клиенте; ему нужны права оператора (`-OursOps ClockA`).

## schema:2 паритет (37e)

`run-scenario.ps1 -Target ours -Scenarios s27b|s26b -Unified …` прогоняет v2-
документ `scenarios/v2/…`: строгая валидация, проверка совпадения плана с
legacy и та же legacy-логика на том же golden. Оба сценария дают тот же
вердикт и значения, что legacy.

## Покрытие run-all и время клиента (Шаг 38)

`-Full` теперь включает вход/углы (s1/s1b/s2), взмах (s3), позы (s5/s7),
creative/мгновенное ломание (s9/s12/s14, s12/s14 с `-HardnessReport`),
плавание/ползание (s10/s11), чат/вход/выход (s19/s20) в дополнение к прежним.
Bot replay сам ищет ванильные трейсы (`s26b.*vanilla`, `vanilla.*s22`) и
выставляет `MINERUST_REPLAY_S26B`/`MINERUST_REPLAY_S22`.

Мод-команда `time` отдаёт `{gameTime, dayTime}` клиента; S29 проверяет по ней
рост времени, `/time set|add`, рестарт и `advance_time=false`.

## Ядро выживания: мод-команды и запись данных (Шаг 40)

Мод (Шаг 40a) получил команды для реальных клиентских путей выживания:

| команда | args | что делает |
|---|---|---|
| `container_open` | — | открывает настоящий `InventoryScreen` (как клавиша E) |
| `container_close` | — | закрывает экран (`container_close`) |
| `container_click` | `slot`, `button`, `mode` | `MultiPlayerGameMode.handleContainerInput`; `mode` ∈ pick/quick_move/swap/throw/clone/quick_craft/pickup_all |
| `use_item` | `ms` | удерживает «использовать» (еда); таймаут поднимается в `CommandDispatcher` |
| `drop` | `all` | Q / Ctrl+Q через `dropItem` |
| `respawn` | — | `LocalPlayer.respawn()` → serverbound `client_command` (PERFORM_RESPAWN) |
| `inventory` | — | слоты 0..45, курсорный стек, компоненты |
| `items` | `radius` | сущности-предметы вокруг (id, тип, поза, движение, стек) |
| `vitals` | — | health/food/saturation/dead/gameMode/pos |

Запись ванильных данных — сценарии `scenarios/s30-drop-pickup.json` …
`s34-gamemode.json`; в `run-all -Full` это шаг «survival vanilla traces s30-s34».
Список сценариев передаётся **через запятую** (`-Scenarios s30,s31,s32,s33,s34`):
`powershell -File` не разворачивает `[string[]]` из нескольких значений, и
`run-scenario.ps1` делит строку сам. Артефакты — `mcproxy\s<NN>-samples.json`;
таблицы — `docs/STEP40-VANILLA-TRACES.md`.

Стенд: ванильный лог читается из `logs\latest.log` (а не через PowerShell-событие
на stdout), `Set-VanillaGamerule` терпит ответ «already set to» и повторяет
запись/чтение до двух раз. В s30–s33 пол на y=199 — `bedrock` (иначе игрок
падает и умирает после пролома).

### Шаг 41: данные S3 и сценарий s36

- `s35` (vanilla) — мод-команда `items_report` пишет
  `reports/items.json` (max stack size, max damage).
- `tools/generate-recipes.ps1` — рецепты и item-теги из data-pack серверного
  jar в `reports/recipes.json`.
- `s36` (ours) — клики s31 на нашем сервере: creative-фикстура, `/gamemode
  survival` (op), затем 12 кликов; проверяются состояние после каждого шага и
  ровно два `container_set_slot` слота 0 (state 2/3). В `run-all -Full`.
- Новые ключи конфига нашего сервера: `items_report`, `recipes_report`
  (run-scenario: `-ItemsReport`, `-RecipesReport`).

### Шаг 42: уровни прогона и гигиена данных

- `run-all -Quick` — L0 + schema warnings + schema:2 parity + golden + hygiene,
  без GUI (~10 мин).
- `run-all -Smoke` — L0 + hygiene + три самых коротких живых сценария
  (`s36,s56,s55`), без replay и ванильных трейсов; цель ≤ 5 мин (Шаг 62a).
- `run-all -Standard` — быстрый живой набор (`s1,s12,s17,s21-time,s27a,s29,s36,
  s37,s50..s57`): поза, копание, установка, команды, свет, часы, S3, перезапуск
  инвентаря, предметы, инструменты, смерть/респавн; L0/build/golden/replay
  выполняются. Замер 2026-12-12 — 2197 с (~37 мин): 88% — старт сервера/клиента и
  реальные действия; цель ≤ 20 мин — шаг 62 (Smoke/карта влияния/дистанции).
- `run-all -Full` — всё. `run-all -Tags pose` (или `dig,place,commands,
  inventory,clock,item,save`) — фильтр по `tags` из JSON (schema:2).
  `run-all -Tags auto` берёт теги из `git diff` через `select-tags.ps1` и
  `impact-map.json` (Шаг 62b).
- Время каждого шага — колонка `ms` в `summary-all.md`.

### Шаг 62: карта влияния, `-Smoke`, ночной `-Full`

- `tools/testclient/impact-map.json` — префикс кода → теги сценариев.
  `tools/testclient/select-tags.ps1` читает `git diff` (рабочее дерево + индекс
  против `-Base HEAD`) и печатает теги; `-Paths a.rs,b.rs` — явно; `-SelfTest` —
  9 встроенных кейсов. `run-all -Tags auto` вызывает его сам.
- `run-all -Smoke` — ≤ 5 мин (L0 + 3 коротких сценария); `-Tags` — ≤ 10 мин
  (без replay/ванильных трейсов). Ночной `-Full` — `run-nightly.ps1`; регистрация:
  `schtasks /Create /TN "MineRust nightly" /SC DAILY /ST 03:00 /RL HIGHEST /TR
  "powershell -NoProfile -ExecutionPolicy Bypass -File <repo>\tools\testclient\run-nightly.ps1"`.
  Утром — `<RunDir>\summary-all.md`. Dry-run: `run-nightly.ps1 -DryRun`.

### Шаг 45b: перезапуск инвентаря, сценарий s37

- `s37` (ours, в `-Standard`) — фикстура кладёт кирку с damage, камень, шлем,
  щит, `minecraft:unbreakable` и damage+unbreakable (креатив-команда мода;
  run-all добавляет `-OursOps SaveOurs`, `-OursAutosaveTicks 40`). Затем
  грациозный `stop`, hard kill после автосейва и `gamemode survival` с логом в
  сетке 2×2 и закрытием окна. Проверки: слоты и компоненты совпадают, сетка не
  пишется в файл и возвращается в инвентарь при закрытии.
- Мод: у команды `creative` появились аргументы `damage` и `unbreakable`.
- Пробы для снятия данных (удалены после записи): `s45probe` (damage),
  `s45close` (закрытие сетки), `s45comp` (unbreakable). Результат —
  `docs/STEP40-VANILLA-TRACES.md`, таблица 5.
- Живые прогоны стенда — с `-Release` (debug `mcproxy.exe` удалён классом A
  уборки).

### Шаг 46a: данные предметов, сценарии s46a/s46d

- `s46a` (vanilla) — `RCON` + `/tick freeze|step`, платформа `fill`, `kill @e`,
  `/summon item` с Motion/без, `/data get` Pos/Motion/Age/PickupDelay; время
  жизни и слияние. `/tick step` слияние **не** выполняет — слияние снимается
  при обычном ходе времени.
- `s46d` (vanilla) — CLONE (mode 3) и QUICK_CRAFT (mode 5). Если `stateId` клика
  устарел, сервер отвечает `container_set_content` (resync) и клик не
  применяет; для чистых ответов нужен актуальный `stateId`.
- Оба добавлены в ванильный шаг `survival vanilla traces` (`-Full`), на ours они
  дают `INFO`, а не FAIL.

### Шаг 47a: слияние по тикам и блочный дроп

- `s47a` (vanilla) — слияние кусками по одному тику: два камня, `tick step 1`
  до 60, расстояния 0.0–1.25, 3 повтора, лежит/падает. Лежащие сливаются на
  40-м тике, падающие на 10-м; `/tick step N` одним вызовом слияние не даёт.
- `s47drop` (vanilla) — 20 ломаний камня алмазной киркой (наведение S32
  `tp … 0 90`), чтение дропа в окне `PickupDelay` (опрос сразу после ломания):
  `PickupDelay=10`, `Motion=(±0.1, +0.2, ±0.1)`.
- Оба в ванильном шаге `survival vanilla traces`.
- `s47b` (vanilla) + мод-команда `state`: читает клиентский `stateId`. В
  креативном экране он 0 и не меняется после `container_set_content`, поэтому
  ванильный сервер отвечает на CLONE/QUICK_CRAFT resync'ом
  (`container_set_content`). Последовательности — в `STEP40-VANILLA-TRACES.md`,
  таблица 6.
- Внешние данные: `tools/generate-recipes.ps1` читает **ваш** серверный jar
  (`versions/<ver>/server-<ver>.jar`), `items_report` — **ваш** клиент; отчёты
  лежат в `$env:MINERUST_DATA\reports` и в Git не попадают (это проверяет
  hygiene).

### Шаг 44: диск, тайминг-тесты

- `tools/cleanup-data.ps1` — измерение и уборка (`-Report` по умолчанию,
  `-Apply -Class A`, `-Apply -Class B`, `-WhatIf`, `-Keep N`);
  `tools/test-cleanup-data.ps1` — проверка защиты путей. Политика хранения и
  классы A/B/C — в `AGENTS.md`. Класс B: последние N записей на сценарий, всё,
  на что есть ссылки в docs/problems/README, и `run-all`; перед удалением
  печатаются топ-10 и «оставлено по ссылкам».
- `run-all` после прогона держит 3 последних run-каталога (сводки — в
  `summaries\`), удаляет сырые трассы зелёных сценариев, оставляет 2 последних
  `world.stale-*`. Профиль debug/test = `line-tables-only`, `incremental=false`.
- Тайминг-тесты (`#[ignore = "timing"]`) идут отдельным шагом `L0 timing tests`
  последовательно после основной сюиты.

## Громкость клиентов (шаг 49a)

Все наши тестовые клиенты по умолчанию стартуют с общей громкостью **20 %**
и категорией **Музыка 0 %**. Это делает общий модуль
`client-options.ps1` (`Set-ClientOptions`): он обновляет или добавляет
`soundCategory_master` и `soundCategory_music` в уже существующем
`<gameDir>/options.txt`, не трогая остальные ключи (renderDistance,
simulationDistance и т. д.), и вызывается при каждом запуске
`launch-client.ps1` / `launch-fabric-client.ps1` (включая клиентов
`run-scenario`/`run-all`).

Переопределение: `-MasterVolume` / `-MusicVolume` у лаунчеров или
переменные `MINERUST_MASTER_VOLUME` / `MINERUST_MUSIC_VOLUME`
(значения 0..1, по умолчанию 0.2 / 0.0). Тест:
`powershell -NoProfile -File tools\testclient\tests\client-options.Tests.ps1`.

**Prism-экземпляры владельца не трогаются**: модуль пишет только в
`%MINERUST_DATA%\clients\<nick>\options.txt`.

Стоячие правила и формат отчёта: docs/WORKFLOW.md; список работ: docs/BACKLOG.md.
