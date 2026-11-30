"""ctypes binding over libsc1233.so — same API as the historical
display_agent/sc1233_radar.py transport.

All SC1233/FT4222 protocol logic lives in the C library under dten_re
(include/sc1233.h). This module only marshals arguments; the Python agent
(display_agent/sc1233_presence.py) consumes these names unchanged.
"""

from __future__ import annotations

import ctypes
import ctypes.util
import os
from pathlib import Path
from typing import Any

# ------------------------------------------------------------------ #
# Protocol constants (mirror include/sc1233.h; tests import these)   #
# ------------------------------------------------------------------ #

FIFO_FRAME_ADDR = 0x010000
FIFO_FRAME_LEN = 52
STATUS_REG = 0x0F
DIST_REGS = (
    0x1BC, 0x1BD, 0x1BE,
    0x19B, 0x19C, 0x19D, 0x19E, 0x19F,
    0x1A0, 0x1A1, 0x1A2, 0x1A3, 0x1A4,
)
INVALID_DISTANCE = 0x7FFF
_DIST_CLAMP = 0x15E0
_PEAK_LOG10_SCALE = 10.0
_SLOT_BYTE_OFFSETS = (2, 0, 6, 4, 8)
_PEAK_OFFSET = 12

# ------------------------------------------------------------------ #
# Library loading                                                    #
# ------------------------------------------------------------------ #


def _lib_paths() -> list[str]:
    paths: list[str] = []
    env = os.environ.get("SC1233_LIB")
    if env:
        paths.append(env)
    found = ctypes.util.find_library("sc1233")
    if found:
        paths.append(found)
    here = Path(__file__).resolve()
    # bindings/python/dten_sc1233/radar.py → dten_re is parents[3]
    paths.append(str(here.parents[3] / "libsc1233.so"))
    return paths


def _load_lib() -> ctypes.CDLL:
    last: Exception | None = None
    for path in _lib_paths():
        try:
            return ctypes.CDLL(path)
        except OSError as exc:  # pragma: no cover - environment-specific
            last = exc
    raise ImportError(
        "libsc1233.so not found (set SC1233_LIB or `make` in dten_re and "
        f"install it): {last}"
    )


_lib = _load_lib()

# ------------------------------------------------------------------ #
# ctypes ABI (struct layouts mirror include/sc1233.h exactly)        #
# ------------------------------------------------------------------ #

U8 = ctypes.c_uint8
U16 = ctypes.c_uint16
U32 = ctypes.c_uint32
SIZE = ctypes.c_size_t


class _Recipe(ctypes.Structure):
    _fields_ = [
        ("order", ctypes.c_char_p),
        ("ab_ms", ctypes.c_double),
    ]


class _Assets(ctypes.Structure):
    _fields_ = [
        ("addrs", U16 * 54),
        ("vals", U32 * 54),
        ("table_len", SIZE),
        ("fw_20000", ctypes.POINTER(U8)),
        ("fw_20000_len", SIZE),
        ("fw_30000", ctypes.POINTER(U8)),
        ("fw_30000_len", SIZE),
        ("crc_20000", U16),
        ("crc_30000", U16),
    ]


class _BootResult(ctypes.Structure):
    _fields_ = [
        ("ok", ctypes.c_int),
        ("f6", U8 * 4),
        ("f6_len", SIZE),
        ("chip_id_byte", ctypes.c_int),
        ("chip_status", ctypes.c_char_p),
    ]


class _SeqResult(ctypes.Structure):
    _fields_ = [
        ("ok", ctypes.c_int),
        ("writes", SIZE),
        ("crc20000_got", U16),
        ("crc20000_expect", U16),
        ("crc20000_ok", ctypes.c_int),
        ("crc30000_got", U16),
        ("crc30000_expect", U16),
        ("crc30000_ok", ctypes.c_int),
        ("fail", ctypes.c_char_p),
    ]


class _StartResult(ctypes.Structure):
    _fields_ = [
        ("ok", ctypes.c_int),
        ("status_05", U8 * 3),
        ("status_05_len", SIZE),
        ("fail", ctypes.c_char_p),
    ]


class _Frame(ctypes.Structure):
    _fields_ = [
        ("person", ctypes.c_int),
        ("valid_slots", ctypes.c_int),
        ("dists", U16 * 5),
        ("peaks", U8 * 5),
        ("best_slot", ctypes.c_int),
        ("distance", U16),
        ("peak", U16),
        ("raw_extra", U16 * 10),
        ("raw_extra_len", SIZE),
    ]


def _prototype(name: str, restype, argtypes) -> Any:
    fn = getattr(_lib, name)
    fn.restype = restype
    fn.argtypes = argtypes
    return fn


_crc16 = _prototype(
    "sc1233_crc16_ccitt_false", U16,
    [ctypes.POINTER(U8), SIZE, U16],
)
_window_crc = _prototype(
    "sc1233_window_crc", U16,
    [U16, ctypes.POINTER(U8), SIZE],
)
_assets_load = _prototype(
    "sc1233_assets_load", ctypes.c_int,
    [ctypes.c_char_p, ctypes.POINTER(_Assets), ctypes.c_char_p, SIZE],
)
_assets_free = _prototype(
    "sc1233_assets_free", None, [ctypes.POINTER(_Assets)],
)
_host_recipe = _prototype(
    "sc1233_host_recipe", _Recipe, [ctypes.c_char_p],
)
_ft4222_present = _prototype("sc1233_ft4222_present", ctypes.c_int, [])
_c_list_locations = _prototype(
    "sc1233_list_locations", ctypes.c_int,
    [ctypes.c_int, ctypes.POINTER(U32), SIZE, ctypes.POINTER(SIZE),
     ctypes.c_char_p, SIZE],
)
_open_spi = _prototype(
    "sc1233_open_spi", ctypes.c_void_p,
    [U32, ctypes.c_char_p, SIZE],
)
_open_gpio = _prototype(
    "sc1233_open_gpio", ctypes.c_void_p,
    [U32, ctypes.c_char_p, SIZE],
)
_close_quiet = _prototype(
    "sc1233_close_quiet", None, [ctypes.c_void_p, ctypes.c_void_p],
)
_heal_reset = _prototype("sc1233_heal_reset", None, [])
_spi_write = _prototype(
    "sc1233_spi_write", ctypes.c_int,
    [ctypes.c_void_p, ctypes.POINTER(U8), SIZE, ctypes.c_char_p, SIZE],
)
_spi_exchange = _prototype(
    "sc1233_spi_exchange", ctypes.c_int,
    [ctypes.c_void_p, ctypes.POINTER(U8), SIZE, ctypes.POINTER(U8), SIZE,
     ctypes.c_char_p, SIZE],
)
_gpio_set = _prototype(
    "sc1233_gpio_set", ctypes.c_int,
    [ctypes.c_void_p, U8, ctypes.c_int, ctypes.c_char_p, SIZE],
)
_gpio_read = _prototype(
    "sc1233_gpio_read", ctypes.c_int,
    [ctypes.c_void_p, U8, ctypes.POINTER(U8), ctypes.c_char_p, SIZE],
)
_chipboot = _prototype(
    "sc1233_chipboot", ctypes.c_int,
    [ctypes.c_void_p, ctypes.c_void_p, ctypes.POINTER(_Recipe),
     ctypes.c_double, ctypes.POINTER(_BootResult), ctypes.c_char_p, SIZE],
)
_setup_seq = _prototype(
    "sc1233_setup_seq", ctypes.c_int,
    [ctypes.c_void_p, ctypes.POINTER(_Assets), ctypes.POINTER(_SeqResult),
     ctypes.c_char_p, SIZE],
)
_rs_start_kick = _prototype(
    "sc1233_rs_start_kick", ctypes.c_int,
    [ctypes.c_void_p, ctypes.POINTER(_StartResult), ctypes.c_char_p, SIZE],
)
_arm_detout_trigger = _prototype(
    "sc1233_arm_detout_trigger", ctypes.c_int, [ctypes.c_void_p, U8],
)
_detout_trigger_rising = _prototype(
    "sc1233_detout_trigger_rising", ctypes.c_int, [ctypes.c_void_p, U8],
)
_read_distance_regs = _prototype(
    "sc1233_read_distance_regs", ctypes.c_int,
    [ctypes.c_void_p, ctypes.POINTER(U8), ctypes.c_char_p, SIZE],
)
_read_fifo_frame = _prototype(
    "sc1233_read_fifo_frame", ctypes.c_int,
    [ctypes.c_void_p, ctypes.POINTER(U8), SIZE, ctypes.c_char_p, SIZE],
)
_parse_distance_frame = _prototype(
    "sc1233_parse_distance_frame", None,
    [ctypes.POINTER(U8), SIZE, ctypes.c_int, ctypes.POINTER(_Frame)],
)
_pick_gpio_loc = _prototype(
    "sc1233_pick_gpio_loc", ctypes.c_int,
    [U32, ctypes.POINTER(U32), SIZE],
)
_pack_write = _prototype(
    "sc1233_pack_write", ctypes.c_int, [U32, U32, ctypes.POINTER(U8)],
)
_pack_read = _prototype(
    "sc1233_pack_read", ctypes.c_int, [U32, ctypes.POINTER(U8)],
)
_pack_bulk = _prototype(
    "sc1233_pack_bulk", SIZE,
    [U32, ctypes.POINTER(U8), SIZE, ctypes.POINTER(U8)],
)

# ------------------------------------------------------------------ #
# Helpers                                                            #
# ------------------------------------------------------------------ #

_ERR_LEN = 256


def _errbuf() -> ctypes.Array:
    return ctypes.create_string_buffer(_ERR_LEN)


def _raise(err: ctypes.Array, op: str) -> None:
    raise RuntimeError(f"{op} failed: {err.value.decode(errors='replace')}")


def _buf(data: bytes) -> ctypes.Array:
    data = bytes(data)
    arr = (U8 * len(data))()
    if data:
        ctypes.memmove(arr, data, len(data))
    return arr


def _decode(ptr: bytes | None) -> str | None:
    if not ptr:
        return None
    return ptr.decode(errors="replace")


class _SpiHandle:
    __slots__ = ("handle",)

    def __init__(self, handle: int | None) -> None:
        self.handle = handle


class _GpioHandle:
    __slots__ = ("handle",)

    def __init__(self, handle: int | None) -> None:
        self.handle = handle


def _default_assets_dir() -> Path:
    env = os.environ.get("SC1233_ASSETS_DIR")
    if env:
        return Path(env)
    here = Path(__file__).resolve()
    for cand in (here.parent / "assets", here.parents[3] / "assets"):
        if (cand / "A02_addrs.bin").is_file():
            return cand
    return here.parents[3] / "assets"


DEFAULT_ASSETS_DIR = _default_assets_dir()

# ------------------------------------------------------------------ #
# Public API — names identical to the old sc1233_radar.py transport  #
# ------------------------------------------------------------------ #


def crc16_ccitt_false(data: bytes, init: int = 0xFFFF) -> int:
    return int(_crc16(_buf(data), len(data), init & 0xFFFF))


def window_crc(addr: int, payload: bytes) -> int:
    return int(_window_crc(addr & 0xFFFF, _buf(payload), len(payload)))


def load_assets(assets_dir: Path | str | None = None) -> dict[str, Any]:
    root = Path(assets_dir) if assets_dir else DEFAULT_ASSETS_DIR
    assets = _Assets()
    err = _errbuf()
    if _assets_load(str(root).encode(), ctypes.byref(assets), err, _ERR_LEN) != 0:
        _raise(err, f"load_assets({root})")
    try:
        return {
            "table": list(zip(list(assets.addrs), list(assets.vals), strict=True)),
            "fw_20000": ctypes.string_at(assets.fw_20000, assets.fw_20000_len),
            "fw_30000": ctypes.string_at(assets.fw_30000, assets.fw_30000_len),
            "crc_20000": int(assets.crc_20000),
            "crc_30000": int(assets.crc_30000),
        }
    finally:
        _assets_free(ctypes.byref(assets))


def host_recipe(room_name: str = "") -> tuple[str, float]:
    recipe = _host_recipe(room_name.encode(errors="replace"))
    return (_decode(recipe.order) or "p1_p0", float(recipe.ab_ms))


def _list_locations(want_a: bool) -> list[int]:
    err = _errbuf()
    n = SIZE(0)
    if _c_list_locations(1 if want_a else 0, None, 0, ctypes.byref(n), err,
                       _ERR_LEN) != 0:
        _raise(err, "list_locations")
    if n.value == 0:
        return []
    arr = (U32 * n.value)()
    if _c_list_locations(1 if want_a else 0, arr, n.value, ctypes.byref(n), err,
                       _ERR_LEN) != 0:
        _raise(err, "list_locations")
    return [int(x) for x in arr[: n.value]]


def list_a_locations() -> list[int]:
    return _list_locations(True)


def list_b_locations() -> list[int]:
    return _list_locations(False)


def ft4222_present() -> bool:
    try:
        return bool(_ft4222_present())
    except Exception:
        return False


def open_spi(loc: int) -> _SpiHandle:
    err = _errbuf()
    handle = _open_spi(U32(loc), err, _ERR_LEN)
    if not handle:
        _raise(err, f"open_spi({loc})")
    return _SpiHandle(handle)


def open_gpio(loc: int) -> _GpioHandle:
    err = _errbuf()
    handle = _open_gpio(U32(loc), err, _ERR_LEN)
    if not handle:
        _raise(err, f"open_gpio({loc})")
    return _GpioHandle(handle)


def close_quiet(*handles: Any) -> None:
    spi = next((h for h in handles if isinstance(h, _SpiHandle)), None)
    gpio = next((h for h in handles if isinstance(h, _GpioHandle)), None)
    _close_quiet(spi.handle if spi else None, gpio.handle if gpio else None)


def heal_reset() -> None:
    _heal_reset()


def spi_write(spi: Any, payload: bytes) -> None:
    err = _errbuf()
    data = bytes(payload)
    if _spi_write(spi.handle, _buf(data), len(data), err, _ERR_LEN) != 0:
        _raise(err, "spi_write")


def spi_exchange(spi: Any, tx: bytes, rx_len: int) -> bytes:
    err = _errbuf()
    txb = _buf(bytes(tx))
    rx = (U8 * rx_len)()
    if _spi_exchange(spi.handle, txb, len(txb), rx, rx_len, err, _ERR_LEN) != 0:
        _raise(err, "spi_exchange")
    return bytes(rx)


def gpio_set(gpio: Any, port: int, high: bool) -> None:
    err = _errbuf()
    if _gpio_set(gpio.handle, U8(port), 1 if high else 0, err, _ERR_LEN) != 0:
        _raise(err, f"gpio_set({port})")


def gpio_read(gpio: Any, port: int) -> int:
    err = _errbuf()
    level = U8(0)
    if _gpio_read(gpio.handle, U8(port), ctypes.byref(level), err,
                  _ERR_LEN) != 0:
        _raise(err, f"gpio_read({port})")
    return int(level.value)


def arm_detout_trigger(gpio: Any, *, port: int = 3) -> bool:
    return bool(_arm_detout_trigger(gpio.handle, U8(port)))


def detout_trigger_rising(gpio: Any, *, port: int = 3) -> bool:
    return bool(_detout_trigger_rising(gpio.handle, U8(port)))


def chipboot(
    spi: Any,
    gpio: Any,
    *,
    settle_ms: float = 1.0,
    ab_ms: float = 5.0,
    gpio_order: str = "p1_p0",
) -> dict[str, Any]:
    recipe = _Recipe(gpio_order.encode(), float(ab_ms))
    out = _BootResult()
    err = _errbuf()
    if _chipboot(spi.handle, gpio.handle, ctypes.byref(recipe),
                 float(settle_ms), ctypes.byref(out), err, _ERR_LEN) != 0:
        _raise(err, "chipboot")
    return {
        "gpio_order": gpio_order,
        "f6": bytes(out.f6[: out.f6_len]).hex(),
        "chip_id_byte": int(out.chip_id_byte),
        "ok": bool(out.ok),
        "chip_status": _decode(out.chip_status) or "unexpected",
    }


def _assets_struct(assets: dict[str, Any]) -> _Assets:
    a = _Assets()
    table = assets["table"]
    if len(table) != 54:
        raise ValueError(f"unexpected A02 table length: {len(table)}")
    a.addrs = (U16 * 54)(*[int(addr) for addr, _ in table])
    a.vals = (U32 * 54)(*[int(val) for _, val in table])
    a.table_len = len(table)
    fw2 = bytes(assets["fw_20000"])
    fw3 = bytes(assets["fw_30000"])
    a.fw_20000 = ctypes.cast(_buf(fw2), ctypes.POINTER(U8))
    a.fw_30000 = ctypes.cast(_buf(fw3), ctypes.POINTER(U8))
    a.fw_20000_len = len(fw2)
    a.fw_30000_len = len(fw3)
    a.crc_20000 = int(assets["crc_20000"])
    a.crc_30000 = int(assets["crc_30000"])
    return a


def setup_seq(spi: Any, assets: dict[str, Any]) -> dict[str, Any]:
    a = _assets_struct(assets)
    out = _SeqResult()
    err = _errbuf()
    if _setup_seq(spi.handle, ctypes.byref(a), ctypes.byref(out), err,
                  _ERR_LEN) != 0:
        _raise(err, "setup_seq")
    return {
        "writes": int(out.writes),
        "crc_20000": {
            "got": int(out.crc20000_got),
            "expect": int(out.crc20000_expect),
            "ok": bool(out.crc20000_ok),
        },
        "crc_30000": {
            "got": int(out.crc30000_got),
            "expect": int(out.crc30000_expect),
            "ok": bool(out.crc30000_ok),
        },
        "ok": bool(out.ok),
        "fail": _decode(out.fail),
    }


def rs_start_kick(spi: Any) -> dict[str, Any]:
    out = _StartResult()
    err = _errbuf()
    if _rs_start_kick(spi.handle, ctypes.byref(out), err, _ERR_LEN) != 0:
        _raise(err, "rs_start_kick")
    return {
        "status_05": bytes(out.status_05[: out.status_05_len]).hex(),
        "ok": bool(out.ok),
        "fail": _decode(out.fail),
    }


def read_fifo_frame(spi: Any, length: int = FIFO_FRAME_LEN) -> bytes:
    err = _errbuf()
    out = (U8 * length)()
    if _read_fifo_frame(spi.handle, out, length, err, _ERR_LEN) != 0:
        _raise(err, "read_fifo_frame")
    return bytes(out)


def read_distance_regs(spi: Any) -> bytes:
    err = _errbuf()
    out = (U8 * FIFO_FRAME_LEN)()
    if _read_distance_regs(spi.handle, out, err, _ERR_LEN) != 0:
        _raise(err, "read_distance_regs")
    return bytes(out)


def parse_distance_frame(blob: bytes, peak_min: int = 15) -> dict[str, Any]:
    frame = _Frame()
    _parse_distance_frame(_buf(bytes(blob)), len(blob), int(peak_min),
                          ctypes.byref(frame))
    return {
        "person": bool(frame.person),
        "valid_slots": int(frame.valid_slots),
        "dists": list(frame.dists),
        "peaks": list(frame.peaks),
        "best_slot": int(frame.best_slot),
        "distance": int(frame.distance),
        "peak": int(frame.peak),
        "raw_extra": list(frame.raw_extra[: frame.raw_extra_len]),
    }


def pick_gpio_loc(spi_loc: int, b_locs: list[int]) -> int | None:
    if not b_locs:
        return None
    arr = (U32 * len(b_locs))(*[int(loc) for loc in b_locs])
    result = _pick_gpio_loc(U32(spi_loc), arr, len(b_locs))
    return None if result == -1 else int(result)


def pack_write(addr: int, value: int) -> bytes:
    out = (U8 * 8)()
    _pack_write(U32(addr), U32(value), out)
    return bytes(out)


def pack_read(addr: int) -> bytes:
    out = (U8 * 4)()
    _pack_read(U32(addr), out)
    return bytes(out)


def pack_bulk(addr: int, payload: bytes) -> bytes:
    data = bytes(payload)
    size = _pack_bulk(U32(addr), _buf(data), len(data), None)
    out = (U8 * size)()
    _pack_bulk(U32(addr), _buf(data), len(data), out)
    return bytes(out)
