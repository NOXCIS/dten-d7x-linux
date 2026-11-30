"""dten_sc1233 — ctypes binding for libsc1233.

The SC1233/FT4222 transport logic lives in the C library (../.. →
libsc1233.so, see dten_re). This package is a thin binding that keeps the
Python API of the old display_agent/sc1233_radar.py transport so the
Transport only: no
presence policy, no panel, no blank/wake decisions.
"""

from dten_sc1233.radar import (  # noqa: F401
    DEFAULT_ASSETS_DIR,
    DIST_REGS,
    FIFO_FRAME_ADDR,
    FIFO_FRAME_LEN,
    INVALID_DISTANCE,
    STATUS_REG,
    arm_detout_trigger,
    chipboot,
    close_quiet,
    crc16_ccitt_false,
    detout_trigger_rising,
    ft4222_present,
    gpio_read,
    gpio_set,
    heal_reset,
    host_recipe,
    list_a_locations,
    list_b_locations,
    load_assets,
    open_gpio,
    open_spi,
    pack_bulk,
    pack_read,
    pack_write,
    parse_distance_frame,
    pick_gpio_loc,
    read_distance_regs,
    read_fifo_frame,
    rs_start_kick,
    setup_seq,
    spi_exchange,
    spi_write,
    window_crc,
)
