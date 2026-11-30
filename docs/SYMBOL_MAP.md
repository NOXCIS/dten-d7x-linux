# Symbol map (high level)

Mapping from Windows DTENMotion / related RE to the clean C API in `c/sc1233`.

| Area | Clean implementation | Notes |
|------|----------------------|-------|
| Asset load + CRC | `assets.c` / `rust/sc1233` `Assets::load` | Tables under `assets/A02_*.bin` |
| Chipboot / setup / rs_start | `transport.c`, `recipe.c` | Recipes `board_a` / `board_b` |
| DETOUT watch | `sc1233ctl` + FT4222 GPIO P3 | Rising edge = presence |
| CH567 reports | `ch567_report.c`, `ch567ctl` | HID `F5…5F` catalog |
| Backlight envelope | `c/dtenctl` | Not in libsc1233 (panel path) |

Decompiler dumps and PE files are intentionally **not** in this repository.
Keep a private evidence archive if you need VA↔function checklists.
