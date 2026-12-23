# Статус проекта — заморозка 24.12.2026

Проект **временно заморожен** по решению владельца (24.12.2026). Код, тесты и
исходники не тронуты; рабочее дерево на момент заморозки зафиксировано в
коммите `46ee2f5` (77c) и последующих docs-коммитах.

## Текущее состояние

- **Этап:** Шаг 77 (обновления соседей и запланированные тики, D3).
- **Сделано:** шаги 66–76 (включая оракул мира 76f: `blocks=0`, «worlds
  match»), 77a (правила), 77b (очередь `ScheduledTicks`), **77c** (каскад форм
  соседей: заборы, калитки, ступени; `crates/net/src/game/neighbors.rs`).
- **77c проверено:** `cargo fmt`, `cargo clippy --workspace --all-targets -D
  warnings`, `cargo test --workspace` — зелёные; сценарий `s76` — 10/10
  изменённых клеток, заборы `east=true,west=true`; дифф с ванильной серией
  `shapes` — `blocks=0`, `heightmaps=0`, расходятся только 5 секций sky-света
  (известное различие пересчёта света).
- **77d:** частично. Детерминизм серии подтверждён (`s76` повтор даёт тот же
  хеш); полный тест 1/2/4/8 потоков и оракул случайных тиков — после
  появления потребителей очереди и решения блокера `s67rt`.
- **Известные блокеры:** `s67rt` (живой оракул 66f) — клиент видит
  `minecraft:air` на y=201 при загруженных чанках (`loadedChunks=473`, камень
  y=200 виден); причина не найдена, записано в `docs/audit/poses-movement.md`
  §3 и `docs/BACKLOG.md`. Остатки шага 65: удушение игрока и PvP-атака (нет
  данных трейса).
- **Открытые долги:** 76g/76h (серии ломания/размещения, статистика случайных
  тиков, golden в `run-all`), 77d (см. выше), стены и полные флаги записи в
  каскаде соседей, сериализация очереди scheduled-тиков, отложенные пункты
  AUDIT (33, см. `docs/BACKLOG.md`), 6 непроверенных записей AUDIT-7.

## Что сделано при заморозке

1. Закоммичен незакоммиченный WIP 77c (код + сценарии + probe-oracle):
   `46ee2f5 feat: neighbor shape cascade for fences and stairs (step 77c)`.
2. Выполнена безопасная чистка класса A:
   `tools/cleanup-data.ps1 -Apply -Class A` — удалены `target/debug`,
   `tools/testclient/mod/build` и пустые логи клиентов; освобождено
   **5 034 МБ** (лог: `E:\MineRust-data\cleanup-20261224-022811.log`).
   Класс C (шаблон мира, `server.jar`, рабочие миры, players, golden, reports,
   docs, .git, исходники) не тронут.
3. По решению владельца (24.12.2026, «максимально освободить, но оставить
   возможность возобновления») удалены исследовательские данные и кэши:
   - `E:\MineRust-data`: `autotests` (9 757 МБ), `testclient-natives`
     (2 963 МБ), `clients` (841 МБ), `oracle-base`, все `step45…step65*`,
     `live-repro*`, `world-v2-run*`, `world.stale-*` — **94 каталога,
     20 011 МБ**; после чистки в data осталось **1 261 МБ**.
   - `E:\projects\MineRust\target` (release-сборка) — **1 123 МБ**;
     пересобирается `cargo` из локального кэша реестра.
   - Сохранены для возобновления: `golden` (28 МБ), `reports` (17 МБ),
     `world-template-v3`/v2/v1, `world`, `worlds`, `players`, `server.jar`
     (59 МБ), `vanilla` (251 МБ), `vanilla-src` (38 МБ), `traces` (6 МБ),
     `testclient-libs`, `gradle-home` (407 МБ), `gradle-dist` (274 МБ),
     `deslop`, `tools`. В репозитории сохранён `graphify-out` (283 МБ) как
     граф знаний для возобновления.
   - `autotests/`, `clients/`, `testclient-natives/`, `oracle-base/`
     пересоздаются харнессом (`New-ClientLaunch.ps1`, `probe-oracle.ps1`,
     `run-scenario.ps1`); `target` — `cargo build --release`.
4. Отчёт `cleanup-data.ps1 -Report` по классу B больше не актуален: его
   кандидаты удалены в п. 3.

## Размеры после чистки (24.12.2026)

- `repo 437 МБ, data 1 261 МБ, free 90.9 ГБ` (E:).
- `target/` удалён полностью; `target/release` восстанавливается при первой
  сборке (`cargo build --release --workspace`).

## Как продолжить после разморозки

1. Проверить `git status` и `git log --oneline -5`.
2. Собрать всё заново:
   - `cargo build --release --workspace` (и `cargo test --workspace`);
   - для клиентского мода: `GRADLE_USER_HOME=E:\MineRust-data\gradle-home`,
     `E:\MineRust-data\gradle-dist\gradle-9.9.1\bin\gradle.bat --offline build`
     в `tools/testclient/mod`.
3. Первый же `run-all`/`probe-oracle` заново создаст `autotests/`, `clients/`,
   `testclient-natives/`, `oracle-base/` (нужна установленная копия
   ванильного клиента 26.3 в `%APPDATA%\ElyPrismLauncher`, как и раньше).
4. Следующий шаг — 77d (тест детерминизма/воркеров, оракул серий с формами,
   golden) и закрытие 76g/76h; подробности в `docs/reports/step-77.md`,
   `docs/BACKLOG.md`, `docs/PROGRESS.md`.
5. `cargo` может отсутствовать в PATH новой оболочки — использовать
   `C:\Users\Tvinch\.rustup\toolchains\stable-x86_64-pc-windows-msvc\bin`.

## Ссылки

- Прогресс: `docs/PROGRESS.md` (раздел «Заморозка проекта (24.12.2026)»).
- Отчёт шага 77: `docs/reports/step-77.md`.
- Правила соседей: `docs/audit/neighbor-updates.md`.
- Очередь задач и долги: `docs/BACKLOG.md`.
- История чистки: `E:\MineRust-data\cleanup-20261224-022811.log`.
