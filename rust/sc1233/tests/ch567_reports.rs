//! Offline tests for the CH567 report builders/parsers — a port of
//! dten_re/tests/test_ch567.c.

use sc1233::ch567::{
    build_fw_version_request, build_io_report, build_ite9323_power_report, build_mic_report,
    build_mouse_report, build_power_report, build_power_report7, build_set_edid_report,
    build_status_poll, build_switch_source_report, build_touch_report, parse_fw_version,
    parse_status, CMD_CAMERA_SWITCH, CMD_REPORT_LEN, IO_569_POWER, MIC_REPORT_LEN,
    MOUSE_REPORT_LEN, SOURCE_HDMI, SOURCE_TYPEC, TOUCH_REPORT_LEN,
};

#[test]
fn power_report_levels() {
    let off = build_power_report(0);
    let on = build_power_report(1);
    assert_eq!(off, [0xF5, 0x04, 0x0B, 0x0C, 0x00, 0x5F]);
    assert_eq!(on, [0xF5, 0x04, 0x0B, 0x0C, 0x01, 0x5F]);
}

#[test]
fn power_report7_levels() {
    let off = build_power_report7(0);
    let on = build_power_report7(1);
    assert_eq!(off, [0x00, 0xF5, 0x04, 0x0B, 0x0C, 0x00, 0x5F]);
    assert_eq!(on, [0x00, 0xF5, 0x04, 0x0B, 0x0C, 0x01, 0x5F]);
}

#[test]
fn nonzero_level_is_on() {
    // DTENShare treats any non-zero level as "up".
    assert_eq!(build_power_report(0xFF)[4], 1, "level 0xFF maps to on (1)");
    assert_eq!(build_power_report(2)[4], 1, "level 2 maps to on (1)");
}

#[test]
fn status_poll() {
    assert_eq!(build_status_poll(), [0xF5, 0x02, 0, 0, 0, 0x5F]);
}

#[test]
fn switch_source() {
    // SendCmdSwitchSource: F5 03 <src> 0A 00 5F, 10 = HDMI, 11 = TYPE-C.
    assert_eq!(
        build_switch_source_report(SOURCE_HDMI),
        [0xF5, 0x03, 10, 0x0A, 0, 0x5F],
        "switch hdmi = F5 03 0A 0A 00 5F"
    );
    assert_eq!(
        build_switch_source_report(SOURCE_TYPEC),
        [0xF5, 0x03, 11, 0x0A, 0, 0x5F],
        "switch typec = F5 03 0B 0A 00 5F"
    );
}

#[test]
fn fw_version_request() {
    assert_eq!(build_fw_version_request(), [0xF5, 0x05, 0, 0, 0, 0x5F]);
    let resp = [0xF5u8, 0x05, 0x01, 0x0C, 0x2A, 0x5F];
    let (maj, min, pat) = parse_fw_version(&resp).expect("fw version parse ok");
    assert_eq!(
        (maj, min, pat),
        (0x01, 0x0C, 0x2A),
        "fw version bytes [2].[3].[4]"
    );
    let bad = [0x00u8, 0x05, 1, 2, 3, 0x5F];
    assert!(
        parse_fw_version(&bad).is_none(),
        "fw version rejects non-SOP"
    );
}

#[test]
fn ite9323_power() {
    let on = build_ite9323_power_report(1);
    assert_eq!(
        on,
        [0xF5, 0x0C, 0x01, 0, 0, 0x5F],
        "ite9323 on = F5 0C 01 00 00 5F"
    );
    let off = build_ite9323_power_report(0);
    assert_eq!(off[2], 0x00, "ite9323 off level byte");
}

#[test]
fn camera_switch() {
    // SendCmdMainCameraSwitch = build_IO_Individually(0x0B, 0x02, cam).
    let d7 = build_io_report(IO_569_POWER, CMD_CAMERA_SWITCH, 1);
    assert_eq!(
        d7,
        [0xF5, 0x04, 0x0B, 0x02, 0x01, 0x5F],
        "camera d7 = F5 04 0B 02 01 5F"
    );
    let laptop = build_io_report(IO_569_POWER, CMD_CAMERA_SWITCH, 0);
    assert_eq!(laptop[4], 0x00, "camera laptop level byte");
}

#[test]
fn set_edid() {
    let r = build_set_edid_report(0x2A);
    assert_eq!(
        r,
        [0xF5, 0x10, 0x2A, 0, 0, 0x5F],
        "edid = F5 10 <res> 00 00 5F"
    );
}

#[test]
fn touch_mouse_mic() {
    let payload = [0xABu8; 56];
    let r = build_touch_report(&payload);
    assert_eq!(
        &r[..4],
        &[0xF5, 0x0A, 0x00, 0x00],
        "touch header F5 0A 00 00"
    );
    assert_eq!(r[4], 0xAB, "touch payload copied after header");
    assert_eq!(r[59], 0xAB, "touch payload copied after header");
    assert_eq!(r.len(), TOUCH_REPORT_LEN);

    let m = build_mouse_report(&[1, 2, 3, 4, 5, 6]);
    assert_eq!(m[0], 0xF5, "mouse header F5 0B 00 00 + 6 bytes");
    assert_eq!(m[1], 0x0B, "mouse header F5 0B 00 00 + 6 bytes");
    assert_eq!(m[4], 1, "mouse header F5 0B 00 00 + 6 bytes");
    assert_eq!(m[9], 6, "mouse header F5 0B 00 00 + 6 bytes");
    assert_eq!(m[10], 0, "mouse header F5 0B 00 00 + 6 bytes");
    assert_eq!(m[11], 0, "mouse header F5 0B 00 00 + 6 bytes");
    assert_eq!(m.len(), MOUSE_REPORT_LEN);

    let pcm = [0x5Au8; 320];
    let mic = build_mic_report(Some(&pcm), 1);
    assert_eq!(mic[0], 0xF5, "mic first-packet frame F5 06 .. 01");
    assert_eq!(mic[1], 0x06, "mic first-packet frame F5 06 .. 01");
    assert_ne!(mic[2] & 0x04, 0, "mic first-packet frame F5 06 .. 01");
    assert_eq!(mic[3], 1, "mic first-packet frame F5 06 .. 01");
    assert_eq!(mic[4], 0x5A, "mic payload copied");
    assert_eq!(mic[323], 0x5A, "mic payload copied");
    assert_eq!(mic.len(), MIC_REPORT_LEN);
    let mic = build_mic_report(Some(&pcm), 0);
    assert_ne!(
        mic[2] & 0x04,
        0,
        "mic stop frame keeps 0x04 marker, b3 = 0 (StopTransferMicData)"
    );
    assert_eq!(
        mic[3], 0,
        "mic stop frame keeps 0x04 marker, b3 = 0 (StopTransferMicData)"
    );
    let _ = CMD_REPORT_LEN; // echoed by the typed arrays above
}

#[test]
fn status_parse() {
    let resp = [0xF5u8, 0x02, 0xC1, 0xF0, 0x01, 0x5F];
    let st = parse_status(&resp).expect("status parse ok");
    assert_eq!(st.io_state, 0x01, "io_state = byte2 & 0x3F");
    assert!(st.mic_slow, "mic_slow = byte2 & 0x40");
    assert!(st.mic_fast, "mic_fast = byte2 & 0x80");
    assert_eq!(st.byte3_30, 0x30, "byte3_30 = byte3 & 0x30");
    assert_eq!(st.byte3_c0, 0xC0, "byte3_c0 = byte3 & 0xC0");
    assert!(st.byte4_01, "byte4_01 = byte4 & 0x01");
    let bad = [0u8; 6];
    assert!(parse_status(&bad).is_none(), "status rejects non-SOP");
}
