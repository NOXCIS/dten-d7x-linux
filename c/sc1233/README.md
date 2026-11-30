# libsc1233 / sc1233ctl / ch567ctl

C transport for the DTEN SC1233 presence radar (FT4222 SPI/GPIO) and CH567 HID
helpers. Protocol logic lives here; presence *policy* (hysteresis, blank/wake)
belongs in your OS / agent.

```bash
make && make check
sudo make install   # optional
./sc1233ctl init --assets ../../assets --recipe board_a
```
