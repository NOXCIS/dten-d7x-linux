//! CH567 report builders and response parsers.
//!
//! Byte-for-byte from DTENShare.exe: CH567Control.cpp (build_IO_Individually,
//! SendCmdCh569Power, SendCmdSwitchSource, RequestFirmwareVersion,
//! SendCmdITE9323Power, SendCmdMainCameraSwitch, SetEDID,
//! check_laptop_status, TransferTouchData/MouseData/MicData) and
//! DTENUpgrade.cpp (UpdateCH567/UpdateCH569). Pure logic, no I/O.

/// DTEN USB vendor id.
pub const VID: u16 = 0x351E;
/// CH567 board MCU, application mode (HID).
pub const PID: u16 = 0x0264;
/// CH567 update mode.
pub const PID_BOOTLOADER: u16 = 0x0259;
/// CH569 board.
pub const PID_569: u16 = 0x025A;

/// GSV input source ids (SendCmdSwitchSource).
pub const SOURCE_HDMI: u8 = 10;
pub const SOURCE_TYPEC: u8 = 11;

/// "IO Individually" io/cmd selectors (build_IO_Individually).
pub const IO_569_POWER: u8 = 0x0B;
pub const CMD_IO_LEVEL: u8 = 0x0C;
pub const CMD_CAMERA_SWITCH: u8 = 0x02;

/// Every report starts with it, ends with 0x5F.
pub const SOP: u8 = 0xF5;
pub const EOP: u8 = 0x5F;

pub const POWER_REPORT_LEN: usize = 6;
pub const POWER_REPORT7_LEN: usize = 7;
pub const CMD_REPORT_LEN: usize = 6;
pub const TOUCH_REPORT_LEN: usize = 60; // 4-byte header + 56-byte touch
pub const MOUSE_REPORT_LEN: usize = 12; // 4-byte header + 6-byte mouse
pub const MIC_REPORT_LEN: usize = 324; // 4-byte header + 320-byte PCM

fn cmd6(kind: u8) -> [u8; CMD_REPORT_LEN] {
    let mut out = [0u8; CMD_REPORT_LEN];
    out[0] = SOP;
    out[1] = kind;
    out[5] = EOP;
    out
}

/// 569 power-rail report: F5 04 0B 0C <lvl> 5F. level: 0 = down, any
/// non-zero level = up (matching DTENShare).
#[must_use]
pub fn build_power_report(level: u8) -> [u8; POWER_REPORT_LEN] {
    build_io_report(IO_569_POWER, CMD_IO_LEVEL, level)
}

/// WinUSB 7-byte UpdateCH569 framing: 00 | F5 04 0B 0C <lvl> 5F.
#[must_use]
pub fn build_power_report7(level: u8) -> [u8; POWER_REPORT7_LEN] {
    [
        0x00, // report-id slot used by the UpdateCH569 WinUSB path
        SOP,
        0x04,
        IO_569_POWER,
        CMD_IO_LEVEL,
        u8::from(level != 0),
        EOP,
    ]
}

/// Generic "IO Individually" report F5 04 <io> <cmd> <level> 5F.
#[must_use]
pub fn build_io_report(io: u8, cmd: u8, level: u8) -> [u8; CMD_REPORT_LEN] {
    let mut out = cmd6(0x04);
    out[2] = io;
    out[3] = cmd;
    out[4] = u8::from(level != 0);
    out
}

/// F5 02 00 00 00 5F — the 1 Hz status poll.
#[must_use]
pub fn build_status_poll() -> [u8; CMD_REPORT_LEN] {
    cmd6(0x02)
}

/// F5 03 <src> 0A 00 5F — switch GSV source (10 = HDMI, 11 = TYPE-C).
#[must_use]
pub fn build_switch_source_report(src: u8) -> [u8; CMD_REPORT_LEN] {
    let mut out = cmd6(0x03);
    out[2] = src;
    out[3] = 0x0A;
    out
}

/// F5 05 00 00 00 5F — firmware version request.
#[must_use]
pub fn build_fw_version_request() -> [u8; CMD_REPORT_LEN] {
    cmd6(0x05)
}

/// F5 0C <level> 00 00 5F — ITE9323 scaler power.
#[must_use]
pub fn build_ite9323_power_report(level: u8) -> [u8; CMD_REPORT_LEN] {
    let mut out = cmd6(0x0C);
    out[2] = u8::from(level != 0);
    out
}

/// F5 04 0B 02 \<cam\> 5F — `SendCmdMainCameraSwitch`.
///
/// `cam != 0` selects the main/room camera path; `0` selects the alternate
/// (laptop) path. Live send: `ch567ctl camera d7|laptop` (needs HID `351e:0264`).
#[must_use]
pub fn build_camera_switch_report(cam: u8) -> [u8; CMD_REPORT_LEN] {
    build_io_report(IO_569_POWER, CMD_CAMERA_SWITCH, cam)
}

/// Alias used by board-control docs / callers.
#[must_use]
pub fn build_camera_switch(sel: u8) -> [u8; CMD_REPORT_LEN] {
    build_camera_switch_report(sel)
}

/// F5 10 <res> 00 00 5F — EDID resolution select.
#[must_use]
pub fn build_set_edid_report(res: u8) -> [u8; CMD_REPORT_LEN] {
    let mut out = cmd6(0x10);
    out[2] = res;
    out
}

/// Bulk-channel header: touch56 is copied verbatim after the 4-byte
/// header; unused tail stays zeroed (F5 0A 00 00 <56 bytes>).
#[must_use]
pub fn build_touch_report(touch56: &[u8; 56]) -> [u8; TOUCH_REPORT_LEN] {
    let mut out = [0u8; TOUCH_REPORT_LEN];
    out[0] = SOP;
    out[1] = 0x0A;
    out[4..60].copy_from_slice(touch56);
    out
}

/// 12-byte mouse report: F5 0B 00 00 <6 bytes>.
#[must_use]
pub fn build_mouse_report(mouse6: &[u8; 6]) -> [u8; MOUSE_REPORT_LEN] {
    let mut out = [0u8; MOUSE_REPORT_LEN];
    out[0] = SOP;
    out[1] = 0x0B;
    out[4..10].copy_from_slice(mouse6);
    out
}

/// 324-byte mic report: F5 06 <b2|0x04> <b3> <320 bytes PCM>.
/// b3: 1 = first packet after start, 2 = streaming, 0 = stop frame.
#[must_use]
pub fn build_mic_report(pcm320: Option<&[u8; 320]>, b3: u8) -> [u8; MIC_REPORT_LEN] {
    let mut out = [0u8; MIC_REPORT_LEN];
    out[0] = SOP;
    out[1] = 0x06;
    out[2] |= 0x04; // data marker, set by TransferMicData/StopTransferMicData
    out[3] = b3;
    if let Some(pcm) = pcm320 {
        out[4..324].copy_from_slice(pcm);
    }
    out
}

/// Decoded status-poll response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub raw: [u8; CMD_REPORT_LEN],
    /// raw[2] & 0x3F (plug/IO state bits)
    pub io_state: u8,
    /// raw[2] & 0x40 — switch mic transfer to slow rate
    pub mic_slow: bool,
    /// raw[2] & 0x80 — switch mic transfer to fast rate
    pub mic_fast: bool,
    /// raw[3] & 0x30 (source-detect group A)
    pub byte3_30: u8,
    /// raw[3] & 0xC0 (source-detect group B)
    pub byte3_c0: u8,
    /// raw[4] & 0x01 (plug flag)
    pub byte4_01: bool,
}

/// Parse a 6-byte status response (None when resp[0] != 0xF5).
#[must_use]
pub fn parse_status(resp: &[u8; CMD_REPORT_LEN]) -> Option<Status> {
    if resp[0] != SOP {
        return None;
    }
    Some(Status {
        io_state: resp[2] & 0x3F,
        mic_slow: resp[2] & 0x40 != 0,
        mic_fast: resp[2] & 0x80 != 0,
        byte3_30: resp[3] & 0x30,
        byte3_c0: resp[3] & 0xC0,
        byte4_01: resp[4] & 0x01 != 0,
        raw: *resp,
    })
}

/// Firmware version from a RequestFirmwareVersion response: DTENUpgrade
/// formats bytes [2].[3].[4] as "%x.%x.%x" (None when resp[0] != 0xF5).
#[must_use]
pub fn parse_fw_version(resp: &[u8; CMD_REPORT_LEN]) -> Option<(u32, u32, u32)> {
    if resp[0] != SOP {
        return None;
    }
    Some((u32::from(resp[2]), u32::from(resp[3]), u32::from(resp[4])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_report_levels() {
        assert_eq!(build_power_report(0), [0xF5, 0x04, 0x0B, 0x0C, 0x00, 0x5F]);
        assert_eq!(build_power_report(1), [0xF5, 0x04, 0x0B, 0x0C, 0x01, 0x5F]);
    }

    #[test]
    fn power_report7_levels() {
        assert_eq!(
            build_power_report7(0),
            [0x00, 0xF5, 0x04, 0x0B, 0x0C, 0x00, 0x5F]
        );
        assert_eq!(
            build_power_report7(1),
            [0x00, 0xF5, 0x04, 0x0B, 0x0C, 0x01, 0x5F]
        );
    }

    #[test]
    fn nonzero_level_is_on() {
        // DTENShare treats any non-zero level as "up".
        assert_eq!(build_power_report(0xFF)[4], 1);
        assert_eq!(build_power_report(2)[4], 1);
    }

    #[test]
    fn status_poll() {
        assert_eq!(build_status_poll(), [0xF5, 0x02, 0, 0, 0, 0x5F]);
    }

    #[test]
    fn switch_source() {
        assert_eq!(
            build_switch_source_report(SOURCE_HDMI),
            [0xF5, 0x03, 10, 0x0A, 0, 0x5F]
        );
        assert_eq!(
            build_switch_source_report(SOURCE_TYPEC),
            [0xF5, 0x03, 11, 0x0A, 0, 0x5F]
        );
    }

    #[test]
    fn fw_version_roundtrip() {
        assert_eq!(build_fw_version_request(), [0xF5, 0x05, 0, 0, 0, 0x5F]);
        let resp = [0xF5u8, 0x05, 0x01, 0x0C, 0x2A, 0x5F];
        assert_eq!(parse_fw_version(&resp), Some((0x01, 0x0C, 0x2A)));
        let bad = [0x00u8, 0x05, 1, 2, 3, 0x5F];
        assert_eq!(parse_fw_version(&bad), None);
    }

    #[test]
    fn ite9323_power() {
        assert_eq!(
            build_ite9323_power_report(1),
            [0xF5, 0x0C, 0x01, 0, 0, 0x5F]
        );
        assert_eq!(build_ite9323_power_report(0)[2], 0x00);
    }

    #[test]
    fn camera_switch() {
        assert_eq!(
            build_camera_switch_report(1),
            [0xF5, 0x04, 0x0B, 0x02, 0x01, 0x5F]
        );
        assert_eq!(build_camera_switch_report(0)[4], 0x00);
    }

    #[test]
    fn set_edid() {
        assert_eq!(build_set_edid_report(0x2A), [0xF5, 0x10, 0x2A, 0, 0, 0x5F]);
    }

    #[test]
    fn touch_mouse_mic() {
        let payload = [0xABu8; 56];
        let r = build_touch_report(&payload);
        assert_eq!(&r[..4], &[0xF5, 0x0A, 0x00, 0x00]);
        assert_eq!(r[4], 0xAB);
        assert_eq!(r[59], 0xAB);

        let m = build_mouse_report(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(m[0], 0xF5);
        assert_eq!(m[1], 0x0B);
        assert_eq!(m[4], 1);
        assert_eq!(m[9], 6);
        assert_eq!(m[10], 0);
        assert_eq!(m[11], 0);

        let pcm = [0x5Au8; 320];
        let mic = build_mic_report(Some(&pcm), 1);
        assert_eq!(mic[0], 0xF5);
        assert_eq!(mic[1], 0x06);
        assert_ne!(mic[2] & 0x04, 0);
        assert_eq!(mic[3], 1);
        assert_eq!(mic[4], 0x5A);
        assert_eq!(mic[323], 0x5A);
        let mic = build_mic_report(Some(&pcm), 0);
        assert_ne!(mic[2] & 0x04, 0);
        assert_eq!(mic[3], 0);
    }

    #[test]
    fn status_parse() {
        let resp = [0xF5u8, 0x02, 0xC1, 0xF0, 0x01, 0x5F];
        let st = parse_status(&resp).expect("status parse ok");
        assert_eq!(st.io_state, 0x01);
        assert!(st.mic_slow);
        assert!(st.mic_fast);
        assert_eq!(st.byte3_30, 0x30);
        assert_eq!(st.byte3_c0, 0xC0);
        assert!(st.byte4_01);
        let bad = [0u8; 6];
        assert!(parse_status(&bad).is_none());
    }
}
