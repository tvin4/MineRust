# Repository audit (Step 39a)

Read-only audit of the git index and history. Nothing was deleted or rewritten;
the destructive history cleanup is **waiting for the owner's decision** (see the
end). The working tree keeps only source, tests, docs and small text fixtures.

## Index: 408 tracked files

- Largest tracked file: `docs/PROGRESS.md` — 430 120 bytes (0.41 MiB).
- **No tracked file exceeds 500 KB.** No tracked `.exe/.dll/.jar/.zip/.jsonl/
  .mca/.dat/.nbt`, no `reports/`, `autotests/`, `golden/`, `clients/`,
  `save_dir/`, `world-template/`, `target/`, `node_modules/`, `graphify-out/`,
  no tracked `server.toml`/`server-ops.toml`.
- `server.toml` and `server-ops.toml` exist on disk but are gitignored and
  untracked (local config from the owner's copy of the game).

Top tracked files by size:

| bytes | path |
|---|---|
| 430 120 | `docs/PROGRESS.md` |
| 377 780 | `tools/testclient/run-scenario.ps1` |
| 171 915 | `docs/ARCH-M4.md` |
| 163 154 | `docs/DECISIONS.md` |
| 150 962 | `docs/MECHANICS.md` |
| 127 537 | `crates/protocol/src/packets/play.rs` |
| 103 032 | `docs/BLOCK-BREAKING.md` |
| 101 702 | `crates/parity/tests/fixtures/light_updates.json` |
| 94 775 | `crates/net/src/store.rs` |
| 81 427 | `tools/testclient/scenarios/v2/s26b-stairs-trapdoors.json` |

Extensions: `.rs` 225 files (3.15 MB), `.md` 35 (1.63 MB), `.ps1` 27 (0.60 MB),
`.json` 48 (0.31 MB), `.py` 23 (0.19 MB), `.java` 17 (0.07 MB), plus manifests.

## Verbatim game output vs. observations

The project rule is: no Mojang code, assets or registry JSON in the repo; data
sources are the owner's jar/generator and parity traces (AGENTS.md,
`ARCHITECTURE.md` §5). Current fixtures:

| file | content | verdict |
|---|---|---|
| `crates/parity/tests/fixtures/light_masks.json` | numbers only (4 light masks, array counts, chunk x/z) extracted from the owner's `level_chunk_with_light` recordings | keep — observation, no payload |
| `crates/net/src/game/s10_fixture.rs`, `s11_fixture.rs` | numbers (flags bytes, poses, run-length samples) generated from the owner's traces | keep — observations |
| `crates/world/src/wire_fixture.rs` | synthetic ids that stand in for reports; no game values | keep |
| `crates/data/src/fixtures.rs` | builds in-memory test jars from per-test file lists; no game data stored | keep |
| `crates/data/src/registry_ids.rs` | loads numeric registry ids from `reports/registries.json` at runtime (outside the repo) | keep |
| `crates/protocol/src/packets/*` | hand-written codecs from observed behaviour / public protocol docs | keep |
| **`crates/parity/tests/fixtures/light_updates.json`** | **raw vanilla `light_update` payloads (hex), 101 KB** | **disputed** — see below |

**Resolved (Step 39 mobile, owner decision):** kept. Provenance is recorded in
`docs/SOURCES.md` (table 10, «Происхождение `fixtures/light_updates.json`»):
the payloads come from the owner's vanilla test stand on `world-template-v3`
(traces S22 r4 / S26b r5), extracted by `parity/examples/light_update_fixture.rs`
with a byte-for-byte round-trip check. It is observed network output for
interoperability, **not** Mojang code or an asset; the traces themselves stay
outside the repository.

## Personal paths and test credentials

**Resolved (Step 39 mobile):** all tracked scripts now take the data root from
`$env:MINERUST_DATA` (default `E:\MineRust-data`) and the game install from
`$env:APPDATA`; no Windows user name remains in the tree. The mapping is
documented in `tools/testclient/README.md` («Каталог данных и пути»).
`docs/RUNBOOK-STEP8-TRACES.md` no longer points at a personal temp directory.

| file | finding | status |
|---|---|---|
| `tools/testclient/New-ClientLaunch.ps1` | default parameter values contained `C:\Users\<user>\AppData\...` | fixed — `$env:APPDATA`, data root via `$env:MINERUST_DATA` |
| `tools/record-step8.ps1`, `tools/run-server-vanilla.bat`, `tools/run-server.bat`, `tools/run-two-clients.bat`, `tools/testclient/*.ps1` | defaulted to `E:\MineRust-data\...` | fixed — `$env:MINERUST_DATA` with the same default |
| `docs/RUNBOOK-STEP8-TRACES.md` | referenced `C:\Users\<user>\...\verify_water_depth.py` | fixed — generic reference |
| `tools/testclient/Invoke-Rcon.ps1` | `$Password = 'test'` for the local vanilla stand (127.0.0.1) | not a secret; kept (test-only) |
| `crates/**` source comments | `SOURCE: E:\MineRust-data\autotests\...` provenance citations | kept — they document where observations came from |

No access tokens, private keys, cloud keys or real passwords were found in the
working tree or in history (`ghp_`, `github_pat_`, `AKIA`, `BEGIN * PRIVATE
KEY`, `xoxb-`, `sk-` — 0 hits). `gitleaks`/`trufflehog` are not installed; the
search used `git grep` and `git log -S`.

## History

- `git count-objects -vH`: **31.15 MiB** total, all loose (no packs).
- The largest blobs in history are **old `graphify-out/` artifacts**
  (`graph.json`, `graph.html`, up to 1.16 MB each). 238 unique blobs,
  **~23.4 MB** — about 75% of the history size.
- No `server.toml`, `.mca`, `.jar`, `.dat`, `.nbt`, report, golden, save or
  trace file was ever tracked. History contains only `graphify-out/` from the
  sensitive categories.

### History cleanup — not performed (owner decision, Step 39 mobile)

`graphify-out/` is generated output of **our own code graph**, not a secret and
not Mojang data, and the repository is only ~31 MB. Rewriting history would
change every commit hash after the first affected commit and break the hashes
quoted throughout the docs, so the owner decided **not to clean it**. History
stays as is; no force-push was performed.

For the record, the cleanup would have been:

```bash
# on a fresh mirror clone; requires git-filter-repo
git clone --mirror https://github.com/tvin4/MineRust.git minerust.git
cd minerust.git
git filter-repo --path graphify-out --invert-paths
git push --force --mirror
```

Consequences if it were done: **every commit hash after the first affected
commit changes**, force-push is required, collaborators must re-clone, and open
PRs/branches based on old hashes must be recreated. Not worth it for 23 MB of
our own generated graph.

Status: **closed — decision recorded.** No force-push or history rewrite was
performed, and none is planned.