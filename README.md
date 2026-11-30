# dten-d7x-linux

Linux interop for **DTEN D7X** conference panels (Windows Edition OPS hardware)
when you want to run a **custom Linux OS** on owned units.

This repo documents reverse-engineered transports and ships clean-room C/Rust
tools for:

1. **Presence** — SC1233 24 GHz radar over FT4222 SPI/GPIO  
2. **True panel dark** — backlight `BLSET`/`BLGET` on OPS COM1 (`/dev/ttyS0`)  
3. **Microphone** — userspace UAC1 bridge for Mic Array 7 (`351e:0001`)  
4. **Board MCU** — CH567/CH569 HID command catalog (when the device enumerates)

It is **not** a product fleet stack. Vendor Windows binaries and OTA packages
are not redistributed. See [CLEANROOM.md](CLEANROOM.md) and [NOTICE](NOTICE).

## Hardware snapshot

| Subsystem | Path | Status |
|-----------|------|--------|
| SC1233 radar | FT4222 SPI + GPIO P3 DETOUT | Live bring-up |
| Backlight (3458) | OPS `/dev/ttyS0` 32-byte envelope | Live `BLSET` 0–80 |
| CH567 / CH569 | USB `351e:*` HID `F5…5F` | Decompiler-verified; may not enumerate on wiped Linux images |
| Mic Array 7 | libusb UAC1 → ALSA loopback | Live via `dten-mic` |
| Camera | UVC `351e:00d0` | Kernel UVC preferred |

USB vendor ID for DTEN peripherals: **`351e`**.

## Layout

```text
docs/           hardware stack, protocols, methodology
c/sc1233/       libsc1233 + sc1233ctl + ch567ctl
c/dtenctl/      panel serial/HID CLI (BLSET envelope)
rust/           clean-room crates (sc1233, dten-mic, beamformer stubs, …)
assets/         A02 SC1233 setup tables (+ SHA256SUMS)
CLEANROOM.md    what may / may not ship
```

## Quick start

### Radar (C)

```bash
cd c/sc1233 && make && make check
sudo ./sc1233ctl init --assets ../../assets --recipe board_a
```

Host recipes (GPIO order / settle):

| Alias | Order | `ab_ms` |
|-------|-------|--------|
| `board_a` (default) | `p1_p0` | 5 |
| `board_b` | `p0_p1` | 20 |

If your board needs the other recipe, pass `--recipe board_b` (or `p0_p1` / `p1_p0`).

### Backlight (C)

```bash
cd c/dtenctl && make
./dtenctl blget
./dtenctl blset 0    # true dark
./dtenctl blset 80   # nominal
```

### Microphone (Rust)

```bash
cd rust
cargo build -p dten-mic --release
# avoid snd-usb-audio binding the array; then:
sudo ./target/release/dten-mic
```

## Documentation

- [docs/hardware-stack.md](docs/hardware-stack.md) — narrative overview  
- [docs/protocols.md](docs/protocols.md) — wire formats  
- [docs/methodology.md](docs/methodology.md) — owned-hardware RE boundary  
- [docs/superseded-theories.md](docs/superseded-theories.md) — false starts worth knowing  

## License

MIT for original code in this repository. Do not redistribute proprietary
DTEN/Orbit binaries or full OTA trees.
