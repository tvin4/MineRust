# Отчёт Шага 50 (полный)

## 50.0 — WORKFLOW, BACKLOG, ссылки (сделано, `3d62231`)

- Создан `docs/WORKFLOW.md`: стоячие правила, формат digest ≤ 40 строк,
  политика решений (рутина — сам, к владельцу только по списку).
- Создан `docs/BACKLOG.md`: 50a–50i с критерием «закончен, когда», плюс
  хвосты 49 (ChunkStore bytes, подбор после смерти, id после рестарта).
- Ссылки добавлены в `AGENTS.md` и `tools/testclient/README.md`.

## 50a — LpVec3 (сделано, `8786f36`)

Формат подтверждён на 25+ независимых образцах (`s50vec`, 49b):

- ноль — 1 байт `00`;
- 6 байт: `v = b0 | b1<<8 | u32_be(b2..b5)<<16`; `base=v&3`,
  `cont=(v>>2)&1`; `x=(v>>3)&0x7fff`, `y=(v>>18)&0x7fff`,
  `z=(v>>33)&0x7fff`;
- `component=(raw*2/32766-1)*scale`; `scale=base` (1..3), при `cont=1` —
  `VarInt extra` и `scale=(extra<<2)|base`;
- порог нуля `|v|^2 < 1e-9` (3e-5 → ноль, 3.2e-5 → 6e-5; минимум 6e-5);
- кодирование `scale=max(1,ceil(max|c|))`,
  `raw=round((c/scale+1)/2*32766)`, clamp 0..32766.

Проверка на ряд 48a: `set_entity_motion` friction-grass x=1.0 декодируется в
0.58799/0.34572/0.20332/0.11951/0.02429/0.004944/0.001709/0.000977/0.000610
(NBT 0.588/0.3457/0.2033/0.1195/0.0243/0.0049/0.0017/0.001/0.0006), my
−0.03998/−0.08/−0.12.

Код: `crates/protocol/src/lp_vec3.rs` (encode/decode + `decode_lp_vec3_slice`),
`AddEntity.velocity: [f64;3]`, новый `SetEntityMotion` (play id 0x67),
тесты на 26 образцах, `net` player spawn обновлён. Прежние 3×i16 удалены.
Побайтные тесты зелёные; `cargo test --workspace` зелёный.

`/summon Motion` 20/30/100 живая ваниль записывает как 0 (|Motion| > 10
обнуляется) — extra>2 нужен через `set_entity_motion`; в коде поддержано
любым VarInt.

## 50b–50i — не выполнялось

Сессия закончилась на 50a. Следующий пункт — 50b (предметы-сущности, этап 1):
критерий в `docs/BACKLOG.md`; данные — `docs/STEP40-VANILLA-TRACES.md` 7.1–7.12
и `docs/SURVIVAL-PLAN.md`.

## 49-хвосты

- ChunkStore `bytes` 960 289 856 не сходится с RSS ~360 МБ: в BACKLOG.
- Подбор после смерти, id после рестарта: в BACKLOG.