# Protocol reference

## SC1233 radar over FT4222

### Bring-up

1. FT4222 chip reset on interface A, ~1.5 s settle  
2. `sc1233_chipboot` — chip id in `rx[2]` (`0x03` expected)  
3. `setup_seq` — register table + FW windows from `assets/A02_*.bin`  
4. `rs_start_kick` — enable ranging  
5. DETOUT — GPIO P3 rising edge on presence  

| Recipe alias | GPIO order | `ab_ms` |
|--------------|------------|---------|
| `board_a` (default) | `p1_p0` | 5.0 |
| `board_b` | `p0_p1` | 20.0 |

### SPI frames

**Register write** (8 bytes):

```
02 <addr[23:16]> <addr[15:8]> <addr[7:0]> <value[31:24]> <value[23:16]> <value[15:8]> <value[7:0]>
```

**Register read** (4 bytes):

```
0B <addr[23:16]> <addr[15:8]> <addr[7:0]>
```

**FIFO frame** — 52 bytes at `0x010000` (13 distance registers + peak/telemetry).

### CRC

CRC-16/CCITT-FALSE, poly `0x1021`, init `0xFFFF`, no reflection, no final XOR.
`window_crc` hashes two address bytes then the payload.

| Table | Address | Length |
|-------|---------|--------|
| `A02_fw_20000.bin` | `0x20000` | `0xB20` |
| `A02_fw_30000.bin` | `0x30000` | `0x80` |
| `A02_addrs.bin` / `A02_vals.bin` | setup | 54 × (u16 + u32) |

Known CRCs for the published tables: `0xCCFD` / `0x10A7` (see `assets/SHA256SUMS.txt`).

Distance: `INVALID = 0x7FFF`; clamp `0x15E0` (far/none).

---

## CH567 / CH569 HID

| VID | PID | Meaning |
|-----|-----|---------|
| `0x351E` | `0x0264` | CH567 app mode (`mi_00` bulk, `mi_01` command) |
| `0x351E` | `0x0259` | CH567 bootloader |
| `0x351E` | `0x025A` | CH569 board |

Command payload (6 bytes), `F5 … 5F`:

| Frame | Meaning |
|-------|---------|
| `F5 02 00 00 00 5F` | status poll |
| `F5 03 <src> 0A 00 5F` | GSV source (`0x0A` HDMI, `0x0B` Type-C) |
| `F5 04 0B 0C <lvl> 5F` | CH569 power rail (`0`/`1`) |
| `F5 04 0B 02 <lvl> 5F` | main camera switch |
| `F5 0C <lvl> 00 00 5F` | ITE9323 scaler power |
| `F5 10 <res> 00 00 5F` | EDID resolution code |

---

## OPS COM1 backlight envelope

Port: `/dev/ttyS0` (PNP0501 16550A). Bare peer frames are **ignored**.

32-byte envelope:

```
02 05 20 <frame_len> <frame padded to 26 bytes> 7E <sum8(first 31 bytes)>
```

- `frame_len` example `0x15` (21-byte `BLSET`/`BLGET` peer frame)  
- `sum8` = low 8 bits of the sum of the first 31 bytes  

| Command | Effect |
|---------|--------|
| `BLGET` | reply `BL=<n>` |
| `BLSET:0` | panel dark |
| `BLSET:80` | nominal |
| `BLSET:100` | rejected (firmware accepts **0–80**) |

Wake should restore the remembered level (default 80), not 100.

---

## Mic Array 7 (`351e:0001`)

- UAC1 streaming interface 1 / alt 1 / EP `0x81`, 16 ch @ 16 kHz  
- `snd-usb-audio` fails on the vendor control interface — use libusb (`dten-mic`)  
- Per-sample XOR mask (repeats every 3 channels): `0xABCD` / `0xCDEF` / `0xEFAB`  
- After unmask, channel 12 × gain 16 → stereo ALSA loopback (matches `audiocfg.ini`)  

Do not ship `Beamformer.dll`; optional clean-room DSP lives under `rust/dten-beamformer` and friends.
