//! DTEN 3458 MCU serial frame builders for USB hub rail power.
//!
//! From research `A50_usbon_usboff_3458.md` / DTENOTA
//! `PowerOnOffDevicesBy3458`: 23-byte frames (`len=0x17`) with ASCII
//! `USBOFF:` / `USBON:` plus a 1-byte port index (0..=7).
//!
//! Port map used by Windows reset helpers:
//! - cam rail = **2** (`ResetPowerCam`)
//! - mic rail = **3** (`ResetPowerMic`)
//!
//! Live send requires the `1a86:55d3` USBPORT peer — absent on wiped D7X
//! fleets today. Builders are ready; transport is gated behind
//! [`Transport::available`].

pub const FRAME_LEN: usize = 0x17; // 23
pub const CAM_PORT: u8 = 2;
pub const MIC_PORT: u8 = 3;

/// USB IDs for the 3458 USBPORT peer (when present).
pub const VID: u16 = 0x1a86;
pub const PID_USBPORT: u16 = 0x55d3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailCmd {
    Off,
    On,
}

impl RailCmd {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Off => "USBOFF:",
            Self::On => "USBON:",
        }
    }
}

/// Build one 23-byte 3458 peer frame for a single port.
///
/// Layout (A05/A50): `[0x17][payload…][pad…]` where payload starts with the
/// ASCII command and appends the port byte. Exact peer/dir wrapping is the
/// caller's responsibility when talking to the real tty.
#[must_use]
pub fn build_usb_rail_frame(cmd: RailCmd, port: u8) -> [u8; FRAME_LEN] {
    let mut frame = [0u8; FRAME_LEN];
    frame[0] = FRAME_LEN as u8;
    let prefix = cmd.prefix().as_bytes();
    frame[1..1 + prefix.len()].copy_from_slice(prefix);
    frame[1 + prefix.len()] = port;
    frame
}

#[must_use]
pub fn build_cam_off() -> [u8; FRAME_LEN] {
    build_usb_rail_frame(RailCmd::Off, CAM_PORT)
}

#[must_use]
pub fn build_cam_on() -> [u8; FRAME_LEN] {
    build_usb_rail_frame(RailCmd::On, CAM_PORT)
}

#[must_use]
pub fn build_mic_off() -> [u8; FRAME_LEN] {
    build_usb_rail_frame(RailCmd::Off, MIC_PORT)
}

#[must_use]
pub fn build_mic_on() -> [u8; FRAME_LEN] {
    build_usb_rail_frame(RailCmd::On, MIC_PORT)
}

/// Optional serial transport. Returns `None` until a `55d3` peer is open.
pub trait Transport {
    fn available(&self) -> bool;
    fn send_frame(&mut self, frame: &[u8; FRAME_LEN]) -> anyhow::Result<()>;
}

/// No-op transport used when the USBPORT peer is missing.
#[derive(Debug, Default)]
pub struct NullTransport;

impl Transport for NullTransport {
    fn available(&self) -> bool {
        false
    }
    fn send_frame(&mut self, _frame: &[u8; FRAME_LEN]) -> anyhow::Result<()> {
        anyhow::bail!("3458 USBPORT peer (1a86:55d3) not available");
    }
}

/// Cycle cam rail: USBOFF → sleep → USBON (Windows `ResetPowerCam`).
pub fn reset_cam_power(tx: &mut dyn Transport, off_ms: u64) -> anyhow::Result<()> {
    if !tx.available() {
        anyhow::bail!("3458 USBPORT peer not available; cannot reset cam rail");
    }
    tx.send_frame(&build_cam_off())?;
    std::thread::sleep(std::time::Duration::from_millis(off_ms));
    tx.send_frame(&build_cam_on())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cam_off_frame_layout() {
        let f = build_cam_off();
        assert_eq!(f[0], 0x17);
        assert_eq!(&f[1..8], b"USBOFF:");
        assert_eq!(f[8], CAM_PORT);
    }

    #[test]
    fn cam_on_frame_layout() {
        let f = build_cam_on();
        assert_eq!(&f[1..7], b"USBON:");
        assert_eq!(f[7], CAM_PORT);
    }
}
