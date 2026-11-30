# Superseded theories

False starts that shaped the final design. Kept so others do not repeat them.

| Earlier theory | Correction |
|----------------|------------|
| The CH341 UART is the panel backlight peer. | It is the radar SENSOR UART. |
| The CP210x is the panel MCU. | It is the buzzer. |
| DDC/CI luminance `0x10` can blank the panel. | It changes the OSD, not the backlight. |
| DDC/CI standby `0xD6` is a safe sleep. | It wedges I²C and can drop the OPS network. |
| OPS COM1 is silent; the 3458 peer is absent. | False negative: frames need the **32-byte envelope**. |
| The 569 is the BLSET serial peer. | 569 is firmware/mic-camera path; BLSET goes to the main 3458 on COM1. |
| CH567 power may gate `55d3` enumeration. | Plausible, not required for backlight. |
| `peak` is an SPI register. | It is a host-side threshold. |
| The radar can blank the panel directly. | Radar decides presence; panel MCU actuates backlight. |
| A black software overlay is “dark enough”. | Backlight stays on; room still glows. Measure wall power if unsure. |
