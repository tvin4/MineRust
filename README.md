# MineRust

**English** | [Русский](README.ru.md)

A server for **Minecraft: Java Edition 26.3**, written in Rust. A vanilla 26.3
client can join, play and edit the world; the server loads a world template you
provide and persists world and player state.

[![CI](https://github.com/tvin4/MineRust/actions/workflows/ci.yml/badge.svg)](https://github.com/tvin4/MineRust/actions/workflows/ci.yml)

*Not affiliated with Mojang or Microsoft — see [Legal](#legal).*

## Status

Early, but a vanilla client can already join and play. Milestone **M5 is
closed**: login, chunks from a template world, block breaking/placing, lighting,
chat and commands, the world clock, and world/player persistence work and are
covered by an automated live suite.

Threading is real but modest: networking runs on a Tokio runtime, the player-data
writer and blocking disk I/O have their own threads, and ticks go through a
region worker pool — the template world is a single region today.

Milestone **M6 (world generation)** and the **survival core** have not started;
see [Roadmap](#roadmap).

## Quick start

Requires a stable Rust toolchain and **your own** Minecraft 26.3 installation
(the server reads registries and tags from your client jar; none are shipped
here).

```bash
git clone https://github.com/tvin4/MineRust.git
cd MineRust
cargo build --release
cp server.example.toml server.toml     # then edit the paths/version below
cargo run --release -p server          # reads ./server.toml
```

The minimum `server.toml` (full list in [`server.example.toml`](server.example.toml)):

```toml
listen = "0.0.0.0:25565"
motd = "A MineRust server"
max_players = 20
client_jar = "path/to/minecraft-26.3-client.jar"   # your copy; required
protocol_version = 0                                # from version.json in the jar
version_name = "26.3"                               # from version.json in the jar
world_dir = "path/to/a/vanilla/world/template"      # chunks to serve
save_dir = "path/to/a/writable/save"                # optional; persists state
```

The author's development files live under `E:\MineRust-data`; treat that as one
example of a `world_dir`/`save_dir`/report path, not a requirement — any path
works. `light_recalc` is on by default and needs `light_report` (a JSON generated
from your own jar by the test client); without it the server keeps the template's
light arrays and warns once.

Then launch Minecraft **26.3**, open *Multiplayer → Add Server* and connect to
`localhost:25565`.

## What works

- Status/server-list ping (MOTD, version name, player count).
- Login/join on the 26.3 protocol, configuration phase, chunk streaming.
- Chunks and blocks served from a **world template** (terrain generation is M6).
- Block breaking and placing: creative instant break, survival timing from
  exported hardness, crack stages, neighbour updates.
- Block light and sky light recalculation (BFS), persisted in the save.
- Inventory/hotbar state, creative item slots and held-item synchronisation.
- Chat, commands (`/gamemode`, `/tp`, `/time`, `/say`, `/help`, `/op`) and Tab
  completion.
- World clock: `/time set|add|query`, `advance_time`, periodic `set_time`.
- World and player persistence: chunk-diff save and vanilla `.dat` player files.
- Poses and movement: sneak, sprint, swim, crawl, swing animation, entity
  streaming, teleport and chunk boundaries.
- Stairs, trapdoors, waterlogged and fluid blocks.
- Duplicate-login handling with the vanilla disconnect message.

## Not yet / Roadmap

Nothing below is implemented; it is the plan.

1. **Survival core** — item drops, pickup, inventory clicks and crafting, tools
   and durability, damage/death/respawn, hunger and food. Plan:
   [`docs/SURVIVAL-PLAN.md`](docs/SURVIVAL-PLAN.md) (steps S1–S6).
2. **World generation (M6.1–M6.10)** — biomes, density functions, surface
   rules, carvers, features, structures. Plan:
   [`docs/M6-PLAN.md`](docs/M6-PLAN.md).
3. **Structures, then mobs.**

A Rust **client** and an ownership-verifying **launcher** are described in the
long-term architecture but are not started. They are not part of the current
server.

## Configuration

All keys are documented in [`server.example.toml`](server.example.toml). The most
important ones: `listen`, `motd`, `max_players`, `client_jar`,
`protocol_version`, `version_name`, `world_dir`, `save_dir`, `view_distance`,
`simulation_distance`, `light_recalc`, `light_report`, `advance_time`,
`random_tick_speed`.
`server.toml` is gitignored; never commit your real paths or version values.

## Testing

Tests are layered L0–L4 (see [`docs/TESTING.md`](docs/TESTING.md) §6 and
[`docs/TESTING-PLAN.md`](docs/TESTING-PLAN.md)):

- **L0** unit tests, formatting, clippy.
- **L1** in-process tests (server ticks, packets, replay).
- **L2** black-box parity against a real vanilla server and proxy.
- **L3** real-client facts from the test-client mod.
- **L4** manual checks (Debug World).

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Live suite (needs the owner's vanilla stand and a test client):
pwsh tools/testclient/run-all.ps1 -Quick    # L0 + schema/golden checks
pwsh tools/testclient/run-all.ps1 -Full     # the whole live suite
```

Repository hygiene is checked on every run and in CI:
`pwsh tools/check-repo-hygiene.ps1` (see [`docs/REPO-AUDIT.md`](docs/REPO-AUDIT.md)).

## Architecture

The workspace is small crates (details in [`ARCHITECTURE.md`](ARCHITECTURE.md)):

| Crate | Purpose |
|---|---|
| `protocol` | Packets, codecs, NBT, chunk format for version 26.3 |
| `data` | Loads registries and tags from your client jar (no data in this repo) |
| `world` | Region (`.mca`) read/write, chunk model, light, wire encoding |
| `worldsave` | Chunk-diff world save (`.mrchunk`) |
| `playerdata` | Vanilla-compatible player files (`players/data/<uuid>.dat`) |
| `net` | Tokio networking, regions, blocks, entities, commands, chat |
| `server` | Server binary, configuration, entry point |
| `parity` | Parity testing: proxy, trace comparison, replay |
| `bench` | Benchmarks |

## Documentation

- [`ARCHITECTURE.md`](ARCHITECTURE.md) — the long-term design and milestones.
- [`docs/PROGRESS.md`](docs/PROGRESS.md) — current progress (steps 37–39); older steps: [`1–15`](docs/archive/PROGRESS-steps-1-15.md), [`16–25`](docs/archive/PROGRESS-steps-16-25.md), [`26–36`](docs/archive/PROGRESS-steps-26-36.md).
- [`docs/MECHANICS.md`](docs/MECHANICS.md) — observed vanilla behaviour and sources.
- [`docs/DECISIONS.md`](docs/DECISIONS.md) — design decisions and their reasons.
- [`docs/TESTING.md`](docs/TESTING.md), [`docs/TESTING-PLAN.md`](docs/TESTING-PLAN.md) — the test layers.
- [`docs/SOURCES.md`](docs/SOURCES.md) — which facts are verified and how.
- [`docs/SURVIVAL-PLAN.md`](docs/SURVIVAL-PLAN.md), [`docs/M6-PLAN.md`](docs/M6-PLAN.md) — the plan.
- [`docs/REPO-AUDIT.md`](docs/REPO-AUDIT.md) — repository/file audit.

## License

[MIT](LICENSE).

## Legal

- No Mojang/Microsoft code, assets or data are stored in this repository.
- Behaviour is written from observation, public protocol documentation and
  **rules read in the owner's own copy of the game, decompiled locally and kept
  outside the repository** (conditions, formulas, constants, order). Only those
  rules are used; no decompiled source, `.java` file or vanilla identifier
  sequence is copied into this repository, its documents or its history.
- The planned launcher would verify ownership only through the official
  Microsoft/Minecraft services; no authentication bypasses.

> Not an official Minecraft product. Not approved by or associated with Mojang
> or Microsoft. The repository contains no Mojang code or assets; you need your
> own copy of the game.