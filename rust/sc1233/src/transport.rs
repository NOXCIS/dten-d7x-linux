//! SC1233 bring-up and frame transport — behavior-identical port of
//! display_agent/sc1233_radar.py (chipboot → setup_seq → rs_start_kick;
//! DETOUT P3 trigger; 13-reg distance window; FIFO latch clear).

use crate::assets::Assets;
use crate::ft4222::{self, FtStatus, Gpio, Spi, FT_OK, GPIO_TRIGGER_RISING};
use crate::pack::{pack_bulk, pack_read, pack_write, FIFO_FRAME_ADDR, STATUS_REG};
use crate::parse::{DIST_REGS, FIFO_FRAME_LEN};
use crate::recipe::Recipe;

fn ms_sleep(ms: f64) {
    if ms <= 0.0 {
        return;
    }
    std::thread::sleep(std::time::Duration::from_secs_f64(ms / 1000.0));
}

/// Chipboot outcome (0xF6 read + id follow-up).
#[derive(Debug, Clone)]
pub struct BootResult {
    pub ok: bool,
    pub f6: [u8; 4],
    pub f6_len: usize,
    /// rx[2] of the F6 read, or -1 when the read was short (always 4 here).
    pub chip_id_byte: i32,
    /// "id_0x03" | "id_0x02_ok" | "unexpected"
    pub chip_status: &'static str,
}

/// setup_seq outcome (table writes + the two FW window CRCs).
#[derive(Debug, Clone)]
pub struct SeqResult {
    pub ok: bool,
    pub writes: usize,
    pub crc20000_got: u16,
    pub crc20000_expect: u16,
    pub crc20000_ok: bool,
    pub crc30000_got: u16,
    pub crc30000_expect: u16,
    pub crc30000_ok: bool,
    /// None, Some("crc_20000"), or Some("crc_30000")
    pub fail: Option<&'static str>,
}

/// rs_start_kick outcome.
#[derive(Debug, Clone)]
pub struct StartResult {
    pub ok: bool,
    pub status_05: [u8; 3],
    pub status_05_len: usize,
    /// None or Some("status_busy")
    pub fail: Option<&'static str>,
}

/// chipboot: GPIO rail order, 0xAB boot command, 0xBE=1, 0x9B=0x1FFC44,
/// then read 0xF6 and dispatch on the chip id byte.
pub fn chipboot(
    spi: &Spi,
    gpio: &Gpio,
    recipe: Option<&Recipe>,
    settle_ms: f64,
) -> Result<BootResult, String> {
    let (first, second) = match recipe {
        Some(r) if r.order == "p0_p1" => (0u8, 1u8),
        _ => (1u8, 0u8),
    };
    let ab_ms = recipe.map_or(5.0, |r| r.ab_ms);

    ft4222::gpio_set(gpio, first, true)?;
    ms_sleep(settle_ms);
    ft4222::gpio_set(gpio, second, true)?;
    ft4222::spi_write(spi, &[0xAB])?;
    ms_sleep(ab_ms);
    ft4222::spi_write(spi, &pack_write(0xBE, 1))?;
    ms_sleep(0.001);
    ft4222::spi_write(spi, &pack_write(0x9B, 0x1FFC44))?;

    let mut rx = [0u8; 4];
    ft4222::spi_exchange(spi, &pack_read(0xF6), &mut rx)?;
    let mid = rx[2];

    let mut out = BootResult {
        ok: false,
        f6: rx,
        f6_len: rx.len(),
        chip_id_byte: i32::from(mid),
        chip_status: "unexpected",
    };
    if mid == 0x03 {
        ft4222::spi_write(spi, &pack_write(0x40, 0))?;
        out.ok = true;
        out.chip_status = "id_0x03";
    } else if mid == 0x02 {
        out.ok = true;
        out.chip_status = "id_0x02_ok";
    }
    Ok(out)
}

/// setup_seq: 54-entry register table, 0xBF=0, 0x9B=0x1FFC44, FW window
/// bulk writes with CRC verification at 0xCC, then the 0x1FFC77/AB/BF=1/AB
/// trailer.
pub fn setup_seq(spi: &Spi, assets: &Assets) -> Result<SeqResult, String> {
    let mut out = SeqResult {
        ok: false,
        writes: assets.addrs.len(),
        crc20000_got: 0,
        crc20000_expect: assets.crc_20000,
        crc20000_ok: false,
        crc30000_got: 0,
        crc30000_expect: assets.crc_30000,
        crc30000_ok: false,
        fail: None,
    };

    for i in 0..assets.addrs.len() {
        ft4222::spi_write(spi, &pack_write(u32::from(assets.addrs[i]), assets.vals[i]))?;
    }
    ms_sleep(0.005);
    ft4222::spi_write(spi, &pack_write(0xBF, 0))?;
    ft4222::spi_write(spi, &pack_write(0x9B, 0x1FFC44))?;

    let bulk = pack_bulk(0x20000, &assets.fw_20000);
    ft4222::spi_write(spi, &bulk)?;
    let mut rx = [0u8; 4];
    ft4222::spi_exchange(spi, &pack_read(0xCC), &mut rx)?;
    out.crc20000_got = (u16::from(rx[0]) << 8) | u16::from(rx[1]);
    out.crc20000_ok = out.crc20000_got == out.crc20000_expect;
    if !out.crc20000_ok {
        out.fail = Some("crc_20000");
        return Ok(out);
    }

    let bulk = pack_bulk(0x30000, &assets.fw_30000);
    ft4222::spi_write(spi, &bulk)?;
    ft4222::spi_exchange(spi, &pack_read(0xCC), &mut rx)?;
    out.crc30000_got = (u16::from(rx[2]) << 8) | u16::from(rx[3]);
    out.crc30000_ok = out.crc30000_got == out.crc30000_expect;
    if !out.crc30000_ok {
        out.fail = Some("crc_30000");
        return Ok(out);
    }

    ft4222::spi_write(spi, &pack_write(0x9B, 0x1FFC77))?;
    ft4222::spi_write(spi, &[0xAB])?;
    ft4222::spi_write(spi, &pack_write(0xBF, 1))?;
    ft4222::spi_write(spi, &[0xAB])?;
    out.ok = true;
    Ok(out)
}

/// rs_start_kick: 0xAB, 0xB0=0x9F0 pulse, direct 3-byte status read
/// (SingleReadWrite(b"\x05" + b"\x00\x00")), 0x9B=0x101FFC77, then the
/// 0xB9/0x11/0x13 kicks.
pub fn rs_start_kick(spi: &Spi) -> Result<StartResult, String> {
    let mut out = StartResult {
        ok: false,
        status_05: [0; 3],
        status_05_len: 0,
        fail: None,
    };
    ft4222::spi_write(spi, &[0xAB])?;
    ms_sleep(0.005);
    ft4222::spi_write(spi, &pack_write(0xB0, 0x9F0))?;
    ft4222::spi_write(spi, &pack_write(0xB0, 0))?;
    // Python: raw = SingleReadWrite(b"\x05" + b"\x00\x00"); st = raw[-1].
    let api = ft4222::ft_api()?;
    let mut buf = [0x05u8, 0x00, 0x00];
    let mut transferred: u16 = 0;
    let st: FtStatus = unsafe {
        (api.spimaster_single_readwrite)(
            spi.ft,
            buf.as_mut_ptr(),
            buf.as_mut_ptr(),
            3,
            &mut transferred,
            1,
        )
    };
    if st != FT_OK || transferred != 3 {
        return Err(format!(
            "rs_start status read failed: status={st} got={transferred}"
        ));
    }
    out.status_05 = buf;
    out.status_05_len = buf.len();
    if buf[2] & 1 != 0 {
        out.fail = Some("status_busy");
        return Ok(out);
    }
    ft4222::spi_write(spi, &pack_write(0x9B, 0x101FFC77))?;
    for kick in [0xB9u8, 0x11, 0x13] {
        ft4222::spi_write(spi, &[kick])?;
    }
    out.ok = true;
    Ok(out)
}

/// Arm the DETOUT P3 rising trigger (drain pending, SetInputTrigger).
/// Returns false (with a stderr note) when the arm fails; callers
/// continue without the trigger queue.
#[must_use]
pub fn arm_detout_trigger(gpio: &Gpio, port: u8) -> bool {
    let Ok(api) = ft4222::ft_api() else {
        return false;
    };
    let mut pending: u16 = 0;
    let st = unsafe { (api.gpio_get_trigger_status)(gpio.ft, u32::from(port), &mut pending) };
    if st != FT_OK {
        eprintln!("SC1233: arm DETOUT trigger: GetTriggerStatus status={st}");
        return false;
    }
    if pending != 0 {
        let mut events = vec![0u32; usize::from(pending)];
        let mut read: u16 = 0;
        let st = unsafe {
            (api.gpio_read_trigger_queue)(
                gpio.ft,
                u32::from(port),
                events.as_mut_ptr(),
                pending,
                &mut read,
            )
        };
        if st != FT_OK {
            eprintln!("SC1233: arm DETOUT trigger: ReadTriggerQueue status={st}");
            return false;
        }
    }
    let st = unsafe { (api.gpio_set_input_trigger)(gpio.ft, u32::from(port), GPIO_TRIGGER_RISING) };
    if st != FT_OK {
        eprintln!("SC1233: arm DETOUT trigger: SetInputTrigger status={st}");
        return false;
    }
    true
}

/// True when the FT4222 trigger queue reports a rising edge on port.
#[must_use]
pub fn detout_trigger_rising(gpio: &Gpio, port: u8) -> bool {
    let Ok(api) = ft4222::ft_api() else {
        return false;
    };
    let mut pending: u16 = 0;
    let st = unsafe { (api.gpio_get_trigger_status)(gpio.ft, u32::from(port), &mut pending) };
    if st != FT_OK || pending == 0 {
        return false;
    }
    let mut events = vec![0u32; usize::from(pending)];
    let mut read: u16 = 0;
    let st = unsafe {
        (api.gpio_read_trigger_queue)(
            gpio.ft,
            u32::from(port),
            events.as_mut_ptr(),
            pending,
            &mut read,
        )
    };
    if st != FT_OK {
        return false;
    }
    events[..usize::from(read)].contains(&GPIO_TRIGGER_RISING)
}

/// 13-reg distance window inside 0x15/0x14 brackets (read_registers
/// 0x11f50 + read_reg 0x12510): big-endian reads, byte-swapped to host
/// order, concatenated into the 52-byte parse frame.
pub fn read_distance_regs(spi: &Spi) -> Result<[u8; FIFO_FRAME_LEN], String> {
    let mut out = [0u8; FIFO_FRAME_LEN];
    ft4222::spi_write(spi, &[0x15])?;
    let mut off = 0usize;
    for reg in DIST_REGS.iter() {
        let mut rx = [0u8; 4];
        if let Err(e) = ft4222::spi_exchange(spi, &pack_read(u32::from(*reg)), &mut rx) {
            // Best-effort bracket close before reporting the failure.
            let _ = ft4222::spi_write(spi, &[0x14]);
            return Err(e);
        }
        // Chip delivers big-endian; read_reg (0x12510) byte-swaps to host
        // order, so each 4-byte read is reversed before concatenation.
        for j in (0..4).rev() {
            if off < FIFO_FRAME_LEN {
                out[off] = rx[j];
                off += 1;
            }
        }
    }
    ft4222::spi_write(spi, &[0x14])?;
    Ok(out)
}

/// FIFO read at 0x010000 — the read itself clears the DETOUT latch.
pub fn read_fifo_frame(spi: &Spi, out: &mut [u8]) -> Result<(), String> {
    ft4222::spi_exchange(spi, &pack_read(FIFO_FRAME_ADDR), out)
}

/// Nearest B location to a SPI location (spi+1, spi-1, else first).
#[must_use]
pub fn pick_gpio_loc(spi_loc: u32, b_locs: &[u32]) -> i32 {
    for &loc in b_locs {
        if loc == spi_loc.wrapping_add(1) || loc == spi_loc.wrapping_sub(1) {
            return loc as i32;
        }
    }
    b_locs.first().map_or(-1, |&first| first as i32)
}

/// Status register read used by the CLI consumers (1-byte tail).
pub fn read_status_byte(spi: &Spi) -> Result<u8, String> {
    let mut rx = [0u8; 1];
    ft4222::spi_exchange(spi, &pack_read(STATUS_REG), &mut rx)?;
    Ok(rx[0])
}
