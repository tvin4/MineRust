# AGENTS.md — правила для ИИ-агента (opencode)

Стоячие правила и формат отчёта: `docs/WORKFLOW.md`. Список работ:
`docs/BACKLOG.md`.

Проект: многопоточный Minecraft: Java Edition 26.3 на Rust (сервер + клиент + лаунчер).
Рабочее название: <PROJECT_NAME>. Полный план: `ARCHITECTURE.md`. Прогресс: `docs/PROGRESS.md`.

## Главные правила
1. Работай ТОЛЬКО над текущим этапом (milestone) из `docs/PROGRESS.md`. Не перескакивай вперёд.
2. Маленькие шаги: один шаг = одна понятная задача = один коммит.
3. Перед каждым коммитом ОБЯЗАТЕЛЬНО: `cargo fmt`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`. Если что-то красное — чини, не коммить.
4. Язык кода, комментариев и коммитов: английский (Conventional Commits: `feat:`, `fix:`, `test:`, `docs:`, `refactor:`). Общение с владельцем проекта: русский.
5. После каждого этапа обнови `docs/PROGRESS.md` (что сделано, что дальше, известные проблемы) и сделай `git push`.
6. Не выдумывай детали протокола, ID блоков и числа из памяти. Данные берутся из генератора данных пользовательской копии игры (см. ARCHITECTURE.md, раздел 5). Если данных нет — оставь `TODO` и спроси владельца.
7. **Механика не считается сделанной, пока для неё нет автоматического сценария, включённого в `run-all`** (`tools/testclient/run-all.ps1`, решение владельца Шага 36). Ручная проверка владельцем больше не используется: всё, что раньше проверялось руками, проверяется автоматически, владелец смотрит сводку.

## Юридические границы (строго)
- НЕ копируй код, ассеты и данные Mojang/Microsoft в репозиторий. Ни декомпилированный код, ни текстуры, ни JSON-файлы реестров.
- Код пишется по наблюдаемому поведению и по публичной документации протокола (wiki.vg-подобные описания).
- Лаунчер проверяет владение игрой только через официальные сервисы Microsoft/Minecraft. Никаких обходов проверки и «пиратских» режимов.
- В README держи дисклеймер: «Не является официальным продуктом Minecraft, не одобрен Mojang или Microsoft».

## Стиль кода
- Rust stable, edition 2021 или новее. Workspace из маленьких крейтов.
- Без `unwrap()`/`expect()` вне тестов. Ошибки: `thiserror` в библиотеках, `anyhow` в бинарниках.
- `unsafe` только с комментарием `// SAFETY:` и отдельным тестом.
- Файл не длиннее ~500 строк; функция не длиннее ~60 строк. Дели на модули.
- Публичные типы и функции — с doc-комментариями.
- Многопоточность: никаких `Mutex` в горячем пути тика. Используй передачу сообщений (каналы) и владение данными регионом. Любая новая блокировка требует записи в `docs/DECISIONS.md` с обоснованием.
- Логи через `tracing`, не `println!`.

## Как ориентироваться в проекте (graphify)
- Graphify: используй для вопросов «где формируется / кто вызывает / как связано» перед чтением незнакомых модулей. Для поиска конкретного имени или строки используй grep. Свежие файлы, не попавшие в коммит, в графе не видны: после крупных правок делай `graphify update .`. В конце шага одной короткой строкой пиши «Graph: ...» или «граф не использовался».
- `target/` исключён через `.graphifyignore`.

## Источники истины (порядок)
1. Данные из jar/генератора игры (`data/reports/*`, `reports/packets.json`, реестры из client jar).
2. Сравнение с ванильным сервером через parity-тесты (крейт `parity`).
3. Вики — только как подсказка.

**Запрет на чтение кода ванили (решение владельца, Шаг 42).**
- Запрещены: `javap -c`, `javap -p -c`, декомпиляторы (CFR, Fernflower, Vineflower и
  т. п.), чтение тел методов и байт-кода ванильных классов, восстановление
  структуры тела метода.
- Разрешены: `javap` **без** `-c` — только публичные сигнатуры (имена классов,
  методов, полей, типов), необходимые для компиляции мода и для вызова
  публичного клиентского API; имена пакетов и полей из `reports/*`.
- Поведение берётся только из сетевых записей (трейсы), управляемых опытов и
  данных генератора. Если факт получен иным путём или не подтверждён записью,
  он помечается `unverified, derived from disassembly` и не используется в коде
  до проверки трейсом/опытом.
- В комментариях к коду описывай **наблюдаемое поведение**, а не внутренние
  методы ванили (`InventoryMenu.slotsChanged` → «в трейсе после изменения сетки
  приходит отдельный `container_set_slot` слота 0»).

Любая механика без проверки по пунктам 1 или 2 считается непроверенной и в коде
помечается комментарием `// SOURCE: wiki, unverified`. Аудит текущего состояния —
`docs/SOURCES.md`.

## Тесты
- Юнит-тесты рядом с кодом, интеграционные в `tests/`.
- Крейт `parity` сравнивает наш сервер с ванильным (jar берётся у пользователя, в репозитории его нет).
- Любая багфикс-задача начинается с теста, который падает.
- Бенчмарки (`criterion`) для горячих мест: тик региона, генерация чанка, освещение, сериализация пакетов.

## Процесс работы
1. На каждый новый список задач заводи todo-лист opencode (todowrite): все
   пункты сразу, статусы pending / in_progress / completed, одновременно
   один in_progress. Completed ставь после проверки результата (fmt/clippy/test
   или замер). В конце ответа покажи итоговое состояние списка. Если
   инструмент todowrite недоступен в среде — веди тот же список прямо в
   ответе с теми же статусами и структурой.
2. Субагенты opencode для независимых задач (поиск и чтение кода, замеры,
   тесты, ревью). Файлы правит один агент одновременно, субагенты по умолчанию
   только читают и отчитываются. В задаче субагенту указывай файлы и цель и пиши
   «не придумывай, если не нашёл, скажи». Результат проверяй сам, коммитишь
   только ты. Если не использовал, пиши «субагенты не использовались».

## Если застрял
Не угадывай и не ломай соседний код. Запиши проблему в `docs/PROGRESS.md` в раздел «Блокеры», коротко опиши варианты и спроси владельца.

## graphify

This project has a knowledge graph at graphify-out/ with god nodes, community structure, and cross-file relationships.

When the user types `/graphify`, use the installed graphify skill or instructions before doing anything else.

Rules:
- For codebase questions, first run `graphify query "<question>"` when graphify-out/graph.json exists. Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts. These return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- Dirty graphify-out/ files are expected after hooks or incremental updates; dirty graph files are not a reason to skip graphify. Only skip graphify if the task is about stale or incorrect graph output, or the user explicitly says not to use it.
- If graphify-out/wiki/index.md exists, use it for broad navigation instead of raw source browsing.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).

## Диск и данные (Шаг 44.0)

- Любой скрипт, создающий файлы в `$env:MINERUST_DATA` (или в репозитории),
  **обязан объявлять политику хранения** в своём комментарии/README: что
  удаляется, что остаётся, retention.
- Каждый шаг заканчивается **одной строкой замера** размера репозитория и
  данных в отчёте (например: `repo 3.4 ГБ, data 61 ГБ`).
- Уборка: `tools/cleanup-data.ps1` (`-Report` по умолчанию, `-Apply -Class A`),
  `tools/test-cleanup-data.ps1` (защита путей). Классы: A — воссоздаётся
  (`target/debug`, `tools/testclient/mod/build`, `tmp`, старые `world.stale-*`
  кроме 2, логи/скриншоты клиентов); B — исследовательские данные (автотесты,
  traces) только с решения владельца; C — никогда (`world-template-v3`,
  server.jar, рабочие миры, players, golden, reports, server.toml, docs, .git).
- Профиль сборки: `[profile.dev]`/`[profile.test]` = `debug="line-tables-only"`,
  `incremental=false` (полный debuginfo давал 118 ГБ `target/debug`).
