//! Offline unit tests for the sc1233 library: pure parts (CRC, packing,
//! assets, recipes, frame parse) plus the transport layer driven through a
//! fake FT4222 API table. No FTDI hardware or library needed — a port of
//! dten_re/tests/test_units.c.

use std::sync::{Arc, Mutex, OnceLock};

use sc1233::assets::Assets;
use sc1233::crc::{crc16_ccitt_false, window_crc};
use sc1233::ft4222::{set_api_for_tests, FtApi, FtBool, FtStatus, FT_OK};
use sc1233::pack::{pack_bulk, pack_read, pack_write, FIFO_FRAME_ADDR, STATUS_REG};
use sc1233::parse::{parse_distance_frame, DEFAULT_PEAK_MIN, FIFO_FRAME_LEN};
use sc1233::recipe::host_recipe;
use sc1233::transport::{chipboot, read_distance_regs, rs_start_kick, setup_seq};

fn assets_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../dten_re/assets")
}

#[test]
fn test_host_recipe() {
    let r = host_recipe("BOARD_B");
    assert_eq!(r.order, "p0_p1");
    assert_eq!(r.ab_ms, 20.0);
    let r = host_recipe("BOARD_A");
    assert_eq!(r.order, "p1_p0");
    assert_eq!(r.ab_ms, 5.0);
    let r = host_recipe("p0_p1_5");
    assert_eq!(r.order, "p0_p1");
    assert_eq!(r.ab_ms, 5.0);
    let r = host_recipe("");
    assert_eq!(r.order, "p1_p0");
    assert_eq!(r.ab_ms, 5.0);
    let r = host_recipe("  board_b ");
    assert_eq!(r.order, "p0_p1");
}

#[test]
fn test_pack_layouts() {
    assert_eq!(
        pack_write(0x9B, 0x1FFC44),
        [0x02, 0x00, 0x00, 0x9B, 0x00, 0x1F, 0xFC, 0x44]
    );
    assert_eq!(pack_read(STATUS_REG), [0x0B, 0x00, 0x00, 0x0F]);
    assert_eq!(pack_read(FIFO_FRAME_ADDR), [0x0B, 0x01, 0x00, 0x00]);
    assert_eq!(
        pack_bulk(0x9B, &[0xAA, 0xBB, 0xCC]),
        vec![0x02, 0x00, 0x00, 0x9B, 0xAA, 0xBB, 0xCC]
    );
}

#[test]
fn test_crc() {
    // CRC-16/CCITT-FALSE standard check value.
    assert_eq!(crc16_ccitt_false(b"123456789", 0xFFFF), 0x29B1);
    // window_crc composes addr (BE u16) with the payload.
    let data = [0x00u8, 0x01, 0x02];
    let joined = [0x12u8, 0x34, 0x00, 0x01, 0x02];
    let expect = crc16_ccitt_false(&joined, 0xFFFF);
    assert_eq!(window_crc(0x1234, &data), expect);
}

#[test]
fn test_assets() {
    let assets = Assets::load(&assets_dir()).expect("assets load");
    assert_eq!(assets.addrs.len(), 54);
    assert_eq!(assets.fw_20000.len(), sc1233::assets::FW_20000_LEN);
    assert_eq!(assets.fw_30000.len(), sc1233::assets::FW_30000_LEN);
    // Known-windows values from the DTENMotion RE.
    assert_eq!(assets.crc_20000, 0xCCFD);
    assert_eq!(assets.crc_30000, 0x10A7);
    assert_eq!(window_crc(0x0000, &assets.fw_20000), assets.crc_20000);
    assert_eq!(window_crc(0x0000, &assets.fw_30000), assets.crc_30000);
}

/// Build the 52-byte register window: dist slot j at byte offset
/// SLOT_BYTE_OFFSETS[j], peak u32 i at byte 12+4i (layout from DTENMotion
/// 0xdfd0 disasm).
fn make_frame(dists: &[u16; 5], peak_u32s: &[u32; 5]) -> [u8; FIFO_FRAME_LEN] {
    let mut blob = [0u8; FIFO_FRAME_LEN];
    for (slot, &off) in sc1233::parse::SLOT_BYTE_OFFSETS.iter().enumerate() {
        blob[off] = (dists[slot] & 0xFF) as u8;
        blob[off + 1] = (dists[slot] >> 8) as u8;
    }
    for (i, &p) in peak_u32s.iter().enumerate() {
        let off = sc1233::parse::PEAK_OFFSET + 4 * i;
        blob[off..off + 4].copy_from_slice(&p.to_le_bytes());
    }
    blob
}

const K_DISTS: [u16; 5] = [0x0100, 0x0040, 0x0400, 0x0100, 0x0180];

#[test]
fn test_parse_person_vs_empty() {
    let person_peaks = [250_000u32, 0, 0, 0, 0];
    let empty_peaks = [0u32, 0, 0, 0, 0];

    let blob = make_frame(&K_DISTS, &person_peaks);
    let frame = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
    // Slot 0: dist 0x0100 <= 0x15e0, peak trunc(log10(250000)*10) = 53.
    assert!(frame.person);
    assert_eq!(frame.valid_slots, 1);
    assert_eq!(frame.distance, 0x0100);
    assert_eq!(frame.peak, 53);
    assert_eq!(frame.best_slot, 0);

    let blob = make_frame(&K_DISTS, &empty_peaks);
    let frame = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
    assert!(!frame.person);
    assert_eq!(frame.valid_slots, 0);
    assert_eq!(frame.distance, 0);
}

#[test]
fn test_parse_log10_scaling() {
    let low = [10u32, 0, 0, 0, 0];
    let blob = make_frame(&K_DISTS, &low);
    let frame = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
    assert!(!frame.person); // log10(10)*10 = 10 < 15

    let ok = [100u32, 0, 0, 0, 0];
    let blob = make_frame(&K_DISTS, &ok);
    let frame = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
    assert!(frame.person); // log10(100)*10 = 20 >= 15
    assert_eq!(frame.peak, 20);
}

#[test]
fn test_parse_clamp() {
    let far_dists = [0x2000u16, 0, 0, 0, 0];
    let peaks = [1_000_000u32, 0, 0, 0, 0];
    let blob = make_frame(&far_dists, &peaks);
    let frame = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
    assert!(!frame.person); // 0x2000 > 0x15e0 -> slot invalid
}

#[test]
fn test_parse_best_first_max_peak() {
    let peaks = [100_000u32, 1_000_000, 0, 0, 0];
    let blob = make_frame(&K_DISTS, &peaks);
    let frame = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
    assert_eq!(frame.valid_slots, 2);
    // log10(1e6)*10 = 60 beats log10(1e5)*10 = 50.
    assert_eq!(frame.best_slot, 1);
    assert_eq!(frame.peak, 60);
}

#[test]
fn test_parse_short_blob_empty() {
    let frame = parse_distance_frame(&[0x40, 0x00], DEFAULT_PEAK_MIN);
    assert!(!frame.person);
    assert_eq!(frame.valid_slots, 0);
}

#[test]
fn test_parse_raw_extra() {
    let blob: Vec<u8> = (0..FIFO_FRAME_LEN as u8).collect();
    let frame = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
    // Bytes 32..51 carry 10 raw u16 distances (offsets 32,34,...,50).
    assert_eq!(frame.raw_extra_len, 10);
    assert_eq!(frame.raw_extra[0], 0x2120); // le u16 at 32
    assert_eq!(frame.raw_extra[9], 0x3332); // le u16 at 50
}

// -------------------------------------------------------------------
// Fake FT4222 API — drives the transport layer without hardware.
// -------------------------------------------------------------------

const MAX_FAKE_WRITES: usize = 512;
const MAX_FAKE_EXCHANGES: usize = 256;

#[derive(Default)]
struct FakeState {
    writes: Vec<Vec<u8>>,
    exchanges: Vec<Vec<u8>>,
    gpio_calls: Vec<(u32, u32)>,
    busy_status: bool,
}

static FAKE: OnceLock<Mutex<FakeState>> = OnceLock::new();

fn fake() -> &'static Mutex<FakeState> {
    FAKE.get_or_init(|| Mutex::new(FakeState::default()))
}

fn fake_reg_value(addr: u32) -> u32 {
    for (i, reg) in sc1233::parse::DIST_REGS.iter().enumerate() {
        if u32::from(*reg) == addr {
            return 0xAABBCC00 + i as u32;
        }
    }
    if addr == 0xF6 {
        return 0x00000310;
    }
    if addr == 0xCC {
        return 0xCCFD10A7;
    }
    if addr == STATUS_REG {
        return 0x00000000;
    }
    0
}

unsafe extern "C" fn fake_single_write(
    _h: *mut std::ffi::c_void,
    buf: *mut u8,
    size: u16,
    transferred: *mut u16,
    _is_end: FtBool,
) -> FtStatus {
    let bytes = std::slice::from_raw_parts(buf, usize::from(size)).to_vec();
    let mut state = fake().lock().expect("fake lock");
    if state.writes.len() < MAX_FAKE_WRITES {
        state.writes.push(bytes);
    }
    *transferred = size;
    FT_OK
}

unsafe extern "C" fn fake_single_readwrite(
    _h: *mut std::ffi::c_void,
    rbuf: *mut u8,
    wbuf: *mut u8,
    size: u16,
    transferred: *mut u16,
    _is_end: FtBool,
) -> FtStatus {
    let wbytes = std::slice::from_raw_parts(wbuf, usize::from(size)).to_vec();
    let rslot = std::slice::from_raw_parts_mut(rbuf, usize::from(size));
    let mut state = fake().lock().expect("fake lock");
    if state.exchanges.len() < MAX_FAKE_EXCHANGES {
        state.exchanges.push(wbytes.clone());
    }
    if size == 3 {
        // Direct rs_start status read: whole buffer replaced.
        rslot[0] = 0;
        rslot[1] = 0;
        rslot[2] = u8::from(state.busy_status);
    } else {
        // spi_exchange framing: [tx][pad 1][rx rx_len]; respond big-endian
        // into the tail window, like the chip does.
        let addr = (u32::from(wbytes[1]) << 16) | u32::from(wbytes[2]) << 8 | u32::from(wbytes[3]);
        let value = fake_reg_value(addr);
        let n = usize::from(size);
        if addr == STATUS_REG {
            rslot[n - 1] = value as u8;
        } else {
            rslot[n - 4] = (value >> 24) as u8;
            rslot[n - 3] = (value >> 16) as u8;
            rslot[n - 2] = (value >> 8) as u8;
            rslot[n - 1] = value as u8;
        }
    }
    *transferred = size;
    FT_OK
}

unsafe extern "C" fn fake_gpio_write(
    _h: *mut std::ffi::c_void,
    port: u32,
    value: FtBool,
) -> FtStatus {
    let mut state = fake().lock().expect("fake lock");
    if state.gpio_calls.len() < 16 {
        state.gpio_calls.push((port, u32::from(value != 0)));
    }
    FT_OK
}

// Placeholder bindings for API entries the transport tests never reach.
// Each stub has the exact ABI signature of its slot.
unsafe extern "C" fn stub_device_info_list(_num_devs: *mut u32) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_device_info_detail(
    _index: u32,
    _flags: *mut u32,
    _kind: *mut u32,
    _id: *mut u32,
    _loc: *mut u32,
    _serial: *mut std::ffi::c_void,
    _desc: *mut std::ffi::c_void,
    _handle: *mut *mut std::ffi::c_void,
) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_open_ex(
    _arg: *mut std::ffi::c_void,
    _flags: u32,
    _handle: *mut *mut std::ffi::c_void,
) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_close(_handle: *mut std::ffi::c_void) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_timeouts(
    _handle: *mut std::ffi::c_void,
    _read_ms: u32,
    _write_ms: u32,
) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_clock(_handle: *mut std::ffi::c_void, _clk: u32) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_bool(_handle: *mut std::ffi::c_void, _enable: FtBool) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_spimaster_init(
    _handle: *mut std::ffi::c_void,
    _io: u32,
    _clock: u32,
    _cpol: u32,
    _cpha: u32,
    _sso: u8,
) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_lines(_handle: *mut std::ffi::c_void, _mode: u32) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_strength(
    _handle: *mut std::ffi::c_void,
    _clk: u32,
    _io: u32,
    _sso: u32,
) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_gpio_init(_handle: *mut std::ffi::c_void, _dirs: *mut u32) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_gpio_read(
    _handle: *mut std::ffi::c_void,
    _port: u32,
    _value: *mut FtBool,
) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_trigger(
    _handle: *mut std::ffi::c_void,
    _port: u32,
    _trigger: u32,
) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_trigger_status(
    _handle: *mut std::ffi::c_void,
    _port: u32,
    _queue_size: *mut u16,
) -> FtStatus {
    FT_OK
}
unsafe extern "C" fn stub_read_queue(
    _handle: *mut std::ffi::c_void,
    _port: u32,
    _events: *mut u32,
    _read_size: u16,
    _size_read: *mut u16,
) -> FtStatus {
    FT_OK
}

fn fake_api() -> Arc<FtApi> {
    Arc::new(FtApi {
        create_device_info_list: stub_device_info_list,
        get_device_info_detail: stub_device_info_detail,
        open_ex: stub_open_ex,
        close: stub_close,
        set_timeouts: stub_timeouts,
        set_clock: stub_clock,
        set_suspend_out: stub_bool,
        set_wakeup_interrupt: stub_bool,
        chip_reset: stub_close,
        spimaster_init: stub_spimaster_init,
        spimaster_set_lines: stub_lines,
        spimaster_single_write: fake_single_write,
        spimaster_single_readwrite: fake_single_readwrite,
        spi_set_driving_strength: stub_strength,
        gpio_init: stub_gpio_init,
        gpio_read: stub_gpio_read,
        gpio_write: fake_gpio_write,
        gpio_set_input_trigger: stub_trigger,
        gpio_get_trigger_status: stub_trigger_status,
        gpio_read_trigger_queue: stub_read_queue,
    })
}

fn fake_reset() {
    let mut state = fake().lock().expect("fake lock");
    *state = FakeState::default();
    set_api_for_tests(fake_api());
}

fn fake_wrote(bytes: &[u8]) -> bool {
    let state = fake().lock().expect("fake lock");
    state.writes.iter().any(|w| w == bytes)
}

fn make_spi_gpio() -> (sc1233::ft4222::Spi, sc1233::ft4222::Gpio) {
    (
        sc1233::ft4222::Spi {
            ft: std::ptr::dangling_mut(),
        },
        sc1233::ft4222::Gpio {
            ft: std::ptr::dangling_mut(),
        },
    )
}

// -------------------------------------------------------------------
// Transport-layer tests (fake FT4222). These share the process-global
// fake API table, so they run sequentially inside one test function —
// mirroring the C test main().
// -------------------------------------------------------------------

fn test_read_distance_regs_offline() {
    fake_reset();
    let (spi, _gpio) = make_spi_gpio();
    let out = read_distance_regs(&spi).expect("read_distance_regs");
    {
        let state = fake().lock().expect("fake lock");
        assert_eq!(state.exchanges.len(), sc1233::parse::DIST_REGS.len());
        // Brackets: 0x15 opens, 0x14 closes.
        assert_eq!(state.writes.len(), 2);
        assert_eq!(state.writes[0], vec![0x15]);
        assert_eq!(state.writes[1], vec![0x14]);
    }
    // Each 4-byte chip reply is big-endian and reversed (read_reg
    // 0x12510 byte-swap), concatenated in DIST_REGS order.
    let mut expect = [0u8; FIFO_FRAME_LEN];
    let mut off = 0usize;
    for (i, _reg) in sc1233::parse::DIST_REGS.iter().enumerate() {
        let v = 0xAABBCC00u32 + i as u32;
        for j in 0..4 {
            expect[off] = (v >> (8 * j)) as u8;
            off += 1;
        }
    }
    assert_eq!(out, expect);
}

fn test_chipboot_offline() {
    fake_reset();
    let (spi, gpio) = make_spi_gpio();
    let recipe = sc1233::recipe::Recipe {
        order: "p1_p0",
        ab_ms: 0.0,
    };
    let boot = chipboot(&spi, &gpio, Some(&recipe), 0.0).expect("chipboot");
    assert!(boot.ok);
    assert_eq!(boot.chip_status, "id_0x03");
    assert_eq!(boot.chip_id_byte, 0x03);
    assert_eq!(&boot.f6[..4], &[0x00, 0x00, 0x03, 0x10]);
    // p1_p0: GPIO1 first, then GPIO0 — both driven high.
    {
        let state = fake().lock().expect("fake lock");
        assert_eq!(state.gpio_calls.len(), 2);
        assert_eq!(state.gpio_calls[0], (1, 1));
        assert_eq!(state.gpio_calls[1], (0, 1));
    }
    assert!(fake_wrote(&[0xAB]));
    assert!(fake_wrote(&pack_write(0xBE, 1)));
    assert!(fake_wrote(&pack_write(0x9B, 0x1FFC44)));
    assert!(fake_wrote(&pack_write(0x40, 0))); // id_0x03 follow-up
}

fn test_setup_seq_offline() {
    fake_reset();
    let (spi, _gpio) = make_spi_gpio();
    let assets = Assets::load(&assets_dir()).expect("assets load");
    let seq = setup_seq(&spi, &assets).expect("setup_seq");
    assert!(seq.ok);
    assert_eq!(seq.fail, None);
    assert_eq!(seq.writes, 54);
    assert!(seq.crc20000_ok);
    assert_eq!(seq.crc20000_got, 0xCCFD);
    assert!(seq.crc30000_ok);
    assert_eq!(seq.crc30000_got, 0x10A7);
    // Trailer: 0x9B/0x1FFC77 then 0xAB, 0xBF=1, 0xAB.
    assert!(fake_wrote(&pack_write(0x9B, 0x1FFC77)));
    assert!(fake_wrote(&[0xAB]));
    assert!(fake_wrote(&pack_write(0xBF, 1)));
    // 2 CRC exchanges + 0 table writes to the chip in the fake.
    let state = fake().lock().expect("fake lock");
    assert_eq!(state.exchanges.len(), 2);
}

fn test_rs_start_offline() {
    fake_reset();
    let (spi, _gpio) = make_spi_gpio();
    let start = rs_start_kick(&spi).expect("rs_start_kick");
    assert!(start.ok);
    assert_eq!(start.fail, None);
    assert_eq!(start.status_05_len, 3);
    assert_eq!(start.status_05, [0x00, 0x00, 0x00]);
    assert!(fake_wrote(&pack_write(0xB0, 0x9F0)));
    assert!(fake_wrote(&pack_write(0xB0, 0)));
    assert!(fake_wrote(&pack_write(0x9B, 0x101FFC77)));
    assert!(fake_wrote(&[0xB9]));
    assert!(fake_wrote(&[0x11]));
    assert!(fake_wrote(&[0x13]));
}

fn test_rs_start_busy_offline() {
    fake_reset();
    let (spi, _gpio) = make_spi_gpio();
    // st bit 0 set on the direct status read -> status_busy, no kicks.
    fake().lock().expect("fake lock").busy_status = true;
    let start = rs_start_kick(&spi).expect("rs_start_kick");
    fake().lock().expect("fake lock").busy_status = false;
    assert!(!start.ok);
    assert_eq!(start.fail, Some("status_busy"));
    assert_eq!(start.status_05_len, 3);
    assert_eq!(start.status_05[2], 0x01);
}

#[test]
fn test_transport_offline() {
    test_read_distance_regs_offline();
    test_chipboot_offline();
    test_setup_seq_offline();
    test_rs_start_offline();
    test_rs_start_busy_offline();
    sc1233::ft4222::clear_api();
}
