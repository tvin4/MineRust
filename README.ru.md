# MineRust

[English](README.md) | **Русский**

Сервер для **Minecraft: Java Edition 26.3**, написанный на Rust. Ванильный
клиент 26.3 может подключиться, играть и менять мир; сервер загружает шаблон
мира, который вы ему укажете, и сохраняет состояние мира и игроков.

[![CI](https://github.com/tvin4/MineRust/actions/workflows/ci.yml/badge.svg)](https://github.com/tvin4/MineRust/actions/workflows/ci.yml)

*Не связан с Mojang или Microsoft — см. [Правовая часть](#правовая-часть).*

## Статус

Ранняя стадия, но ванильный клиент уже может подключиться и играть. Этап **M5
закрыт**: вход, чанки из шаблона мира, ломание и установка блоков, освещение,
чат и команды, часы мира и сохранение мира/игроков работают и покрыты
автоматическим живым набором тестов.

Многопоточность есть, но скромная: сеть работает на рантайме Tokio, писатель
данных игроков и блокирующий дисковый ввод-вывод — в отдельных потоках, а тики
идут через пул региональных воркеров — шаблон мира сейчас один регион.

Этап **M6 (генерация мира)** и **ядро выживания** ещё не начаты; см.
[План](#план).

## Быстрый старт

Нужен стабильный тулчейн Rust и **собственная** установка Minecraft 26.3
(сервер читает реестры и теги из вашего клиентского jar; в репозитории их нет).

```bash
git clone https://github.com/tvin4/MineRust.git
cd MineRust
cargo build --release
cp server.example.toml server.toml     # затем поправьте пути/версию ниже
cargo run --release -p server          # читает ./server.toml
```

Минимальный `server.toml` (полный список — в [`server.example.toml`](server.example.toml)):

```toml
listen = "0.0.0.0:25565"
motd = "A MineRust server"
max_players = 20
client_jar = "path/to/minecraft-26.3-client.jar"   # ваша копия; обязательна
protocol_version = 0                                # из version.json внутри jar
version_name = "26.3"                               # из version.json внутри jar
world_dir = "path/to/a/vanilla/world/template"      # чанки, которые отдавать
save_dir = "path/to/a/writable/save"                # необязательно; сохраняет состояние
```

Файлы разработки автора лежат в `E:\MineRust-data`; считайте это примером пути
для `world_dir`/`save_dir`/отчётов, а не требованием — подойдёт любой путь.
`light_recalc` включён по умолчанию и требует `light_report` (JSON, снятый из
вашего jar тестовым клиентом); без него сервер оставляет массивы света из
шаблона и один раз предупреждает.

Затем запустите Minecraft **26.3**, откройте *Сетевая игра → Добавить сервер* и
подключитесь к `localhost:25565`.

## Что работает

- Пинг статуса/списка серверов (MOTD, имя версии, число игроков).
- Вход/подключение по протоколу 26.3, фаза конфигурации, стриминг чанков.
- Чанки и блоки из **шаблона мира** (генерация рельефа — это M6).
- Ломание и установка блоков: мгновенное ломание в creative, таймер выживания
  по экспортированной твёрдости, стадии трещин, обновления соседей.
- Пересчёт блочного и небесного света (BFS), сохраняется в сейве.
- Состояние инвентаря/хотбара, creative-слоты, синхронизация предмета в руке.
- Чат, команды (`/gamemode`, `/tp`, `/time`, `/say`, `/help`, `/op`) и
  автодополнение по Tab.
- Часы мира: `/time set|add|query`, `advance_time`, периодический `set_time`.
- Сохранение мира и игроков: chunk-diff сейв и ванильные `.dat`-файлы игроков.
- Позы и движение: присед, спринт, плавание, ползание, взмах, стриминг
  сущностей, телепорт и границы чанков.
- Ступеньки, люки, вода/waterlogged-блоки.
- Обработка входа под тем же именем с ванильным сообщением об отключении.

## План

Ничего из перечисленного не реализовано; это план.

1. **Ядро выживания** — выпадение предметов, подбор, клики в инвентаре и крафт,
   инструменты и прочность, урон/смерть/респавн, голод и еда. План:
   [`docs/SURVIVAL-PLAN.md`](docs/SURVIVAL-PLAN.md) (шаги S1–S6).
2. **Генерация мира (M6.1–M6.10)** — биомы, density functions, surface rules,
   карверы, features, структуры. План: [`docs/M6-PLAN.md`](docs/M6-PLAN.md).
3. **Структуры, затем мобы.**

Клиент на Rust и **лаунчер** с проверкой владения игрой описаны в долгосрочной
архитектуре, но не начаты. В текущий сервер они не входят.

## Конфигурация

Все ключи описаны в [`server.example.toml`](server.example.toml). Главные:
`listen`, `motd`, `max_players`, `client_jar`, `protocol_version`,
`version_name`, `world_dir`, `save_dir`, `view_distance`,
`simulation_distance`, `light_recalc`, `light_report`, `advance_time`.
`server.toml` в `.gitignore`; не коммитьте свои реальные пути и версии.

## Тестирование

Тесты уровней L0–L4 (см. [`docs/TESTING.md`](docs/TESTING.md) §6 и
[`docs/TESTING-PLAN.md`](docs/TESTING-PLAN.md)):

- **L0** юнит-тесты, форматирование, clippy.
- **L1** in-process тесты (тики сервера, пакеты, replay).
- **L2** чёрный ящик: паритет с настоящим ванильным сервером и прокси.
- **L3** факты реального клиента из мод-клиента.
- **L4** ручные проверки (Debug World).

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Живой набор (нужен ванильный стенд владельца и тестовый клиент):
pwsh tools/testclient/run-all.ps1 -Quick    # L0 + проверки schema/golden
pwsh tools/testclient/run-all.ps1 -Full     # весь живой набор
```

Гигиена репозитория проверяется на каждом прогоне и в CI:
`pwsh tools/check-repo-hygiene.ps1` (см. [`docs/REPO-AUDIT.md`](docs/REPO-AUDIT.md)).

## Архитектура

Workspace из маленьких крейтов (подробности — в [`ARCHITECTURE.md`](ARCHITECTURE.md)):

| Крейт | Назначение |
|---|---|
| `protocol` | Пакеты, кодеки, NBT, формат чанков для версии 26.3 |
| `data` | Загрузка реестров и тегов из вашего клиентского jar (данных в репо нет) |
| `world` | Чтение/запись регионов (`.mca`), модель чанка, свет, wire-кодирование |
| `worldsave` | Chunk-diff сохранение мира (`.mrchunk`) |
| `playerdata` | Ванильные файлы игроков (`players/data/<uuid>.dat`) |
| `net` | Сеть на Tokio, регионы, блоки, сущности, команды, чат |
| `server` | Бинарь сервера, конфигурация, точка входа |
| `parity` | Паритет-тесты: прокси, сравнение трейсов, replay |
| `bench` | Бенчмарки |

## Документация

- [`ARCHITECTURE.md`](ARCHITECTURE.md) — долгосрочный дизайн и этапы.
- [`docs/PROGRESS.md`](docs/PROGRESS.md) — текущий прогресс (шаги 37–39); старые шаги: [`1–15`](docs/archive/PROGRESS-steps-1-15.md), [`16–25`](docs/archive/PROGRESS-steps-16-25.md), [`26–36`](docs/archive/PROGRESS-steps-26-36.md).
- [`docs/MECHANICS.md`](docs/MECHANICS.md) — наблюдаемое поведение ванили и источники.
- [`docs/DECISIONS.md`](docs/DECISIONS.md) — решения и их причины.
- [`docs/TESTING.md`](docs/TESTING.md), [`docs/TESTING-PLAN.md`](docs/TESTING-PLAN.md) — уровни тестов.
- [`docs/SOURCES.md`](docs/SOURCES.md) — что проверено и как.
- [`docs/SURVIVAL-PLAN.md`](docs/SURVIVAL-PLAN.md), [`docs/M6-PLAN.md`](docs/M6-PLAN.md) — план.
- [`docs/REPO-AUDIT.md`](docs/REPO-AUDIT.md) — аудит репозитория и файлов.

## Лицензия

[MIT](LICENSE).

## Правовая часть

- В репозитории нет кода, ассетов или данных Mojang/Microsoft.
- Поведение написано по наблюдениям и публичной документации протокола.
- Планируемый лаунчер проверял бы владение только через официальные сервисы
  Microsoft/Minecraft; обходов аутентификации нет.

> Not an official Minecraft product. Not approved by or associated with Mojang
> or Microsoft. The repository contains no Mojang code or assets; you need your
> own copy of the game.