# DTEN D7X hardware stack (Linux view)

The D7X Windows Edition is an OPS x86 host behind a panel with several vendor
USB/serial peers. Under Windows, services such as `DTENMotion`, `DTENServer`,
`DTENOTA`, and `DTENShare` own those peers. On a wiped Linux install you still
have the silicon; this project recovers the transports so a custom OS can use
them.

## Goals on Linux

1. **Presence** — wake / blank policy driven by the SC1233 radar.  
2. **True dark** — turn the backlight off without dropping HDMI sync (so the
   matrix does not lose the source and the panel does not show “No Signal”).  
3. **Microphone** — make the built-in array usable as a room mic.  

## Windows signal chain (reference)

| Windows component | Role |
|-------------------|------|
| `DTENMotion.exe` | Radar bring-up over FT4222; presence |
| `DTENServer.exe` | Standby window, brightness policy |
| `DTENOTA.exe` | Localhost UDP commands → serial frames |
| `DTENShare.exe` | CH567 board MCU, camera/source/scaler, bulk channels |
| `dtenmic.sys` / `Beamformer.dll` | Mic driver / DSP (not redistributed) |

OTA packages on owned hardware were the primary binary source for RE. Analysis
used Ghidra / IDA; decompiler dumps and vendor PE files stay **out** of this
public tree.

## Linux peers

```text
OPS Linux host
 ├── FT4222 ── SPI/GPIO ── SC1233AR3 radar (DETOUT on P3)
 ├── /dev/ttyS0 (16550) ── 32-byte envelope ── 3458 backlight (BLSET 0–80)
 ├── USB 351e:* HID ── CH567/CH569 command/bulk (when enumerated)
 ├── USB 351e:0001 ── Mic Array 7 (libusb UAC1 bridge)
 └── USB 351e:00d0 ── UVC camera (kernel uvcvideo)
```

False peers that wasted time (do not use for backlight):

- CH341 `1a86:5523` — radar SENSOR UART, not backlight  
- CP210x `10c4:ea60` — buzzer  
- DDC/CI luminance / standby — OSD or wedges I²C; not true dark  

## Status

| Subsystem | Status |
|-----------|--------|
| Radar | Working; pick `board_a` or `board_b` GPIO recipe |
| Backlight | Working via COM1 envelope; levels **0–80** (`100` rejected) |
| CH567 | Catalog verified statically; device often absent on wiped images |
| Mic | Working via `dten-mic`; beamformer is a clean-room port in progress |
| Camera | UVC path preferred over userspace libusb |

See [protocols.md](protocols.md) for byte-level formats and
[superseded-theories.md](superseded-theories.md) for corrected false starts.
