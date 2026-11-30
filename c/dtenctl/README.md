# dtenctl

Minimal C CLI for DTEN D7X panel hardware paths on a Linux OPS host.

Implements the bring-up chain without Windows DTENOTA:

1. **POWERON** + **WHO** on the buzzer CP210x (`10c4:ea60`)
2. **CH569 HID power** on WCH `351e:*` (`F5 04 0B 0C <on> 5F`)
3. **BLSET/BLGET** on the OPS JAE COM1 (`/dev/ttyS0`), wrapped in the
   32-byte PC-serial envelope (`02 05 20 <len> <frame> 7e <sum8>`)

A bare 21-byte frame is ignored by the panel MCU; the envelope is required.

## Build

```bash
cd c/dtenctl
make
sudo make install   # optional → /usr/local/bin/dtenctl
```

## Usage

```bash
# Read backlight level (0–80)
dtenctl blget

# True panel dark / restore
dtenctl blset 0
dtenctl blset 80

# CH569 power rail (when 351e HID enumerates)
dtenctl ch569 on
dtenctl ch569 off
```

Ensure your user can open `/dev/ttyS0` (typically the `dialout` group).

Offline frame parity tests:

```bash
make -C tests   # or run tests/verify_frames.py against generated frames
```
