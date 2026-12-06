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

**Disputed:** `light_updates.json` stores complete vanilla network payloads, not
just numbers. It is a tiny protocol sample used to prove our
decode/encode round-trip, but the repository's own rule is strict about not
carrying game data. Options: keep it (small, interoperability sample), or
regenerate it locally with `parity/examples/light_update_fixture.rs` and keep
the file out of the repo. Owner decides; it is **not** Mojang code or an asset.

## Personal paths and test credentials

| file | finding | proposal |
|---|---|---|
| `tools/testclient/New-ClientLaunch.ps1` | default parameter values contain `C:\Users\Tvinch\AppData\...` (username + launcher paths) | genericize to `$env:APPDATA`/`$env:LOCALAPPDATA` defaults, or keep as a clearly-labelled local helper |
| `tools/record-step8.ps1`, `tools/run-server-vanilla.bat`, `tools/run-server.bat`, `tools/run-two-clients.bat`, `tools/testclient/*.ps1` | default to `E:\MineRust-data\...` (the owner's data root) | keep; document as the owner's data root / an env/config value, not a repo path |
| `docs/RUNBOOK-STEP8-TRACES.md` | references `C:\Users\Tvinch\...\verify_water_depth.py` (temp script) | genericize the reference |
| `tools/testclient/Invoke-Rcon.ps1` | `$Password = 'test'` for the local vanilla stand (127.0.0.1) | not a secret; keep (test-only), optionally pass via parameter |
| `crates/**` source comments | `SOURCE: E:\MineRust-data\autotests\...` provenance citations | keep — they document where observations came from |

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

### Proposed history cleanup (needs approval)

`graphify-out/` is generated tooling output and is already gitignored going
forward, but it bloats history. Removing it rewrites history:

```bash
# on a fresh mirror clone; requires git-filter-repo
git clone --mirror https://github.com/tvin4/MineRust.git minerust.git
cd minerust.git
git filter-repo --path graphify-out --invert-paths
git push --force --mirror
```

Consequences: **every commit hash after the first affected commit changes**,
force-push is required, collaborators must re-clone (a normal `pull` cannot
reconcile rewritten history), and open PRs/branches based on old hashes must be
recreated. Benefit: history shrinks by ~23 MB. This is optional because 31 MB
is not large; the audit only reports it.

Status: **waiting for the owner's decision.** No force-push or history rewrite
was performed.