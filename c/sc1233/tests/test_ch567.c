/* test_ch567.c — offline tests for the CH567 report builders/parsers. */

#include <stdio.h>
#include <string.h>

#include "ch567.h"

static int failures = 0;

#define CHECK(cond, msg)                                                       \
    do {                                                                       \
        if (!(cond)) {                                                         \
            printf("FAIL: %s\n", msg);                                         \
            failures++;                                                        \
        } else {                                                               \
            printf("ok:   %s\n", msg);                                         \
        }                                                                      \
    } while (0)

static void test_power_report_levels(void) {
    uint8_t off[CH567_POWER_REPORT_LEN];
    uint8_t on[CH567_POWER_REPORT_LEN];
    ch567_build_power_report(0, off);
    ch567_build_power_report(1, on);

    static const uint8_t expect_off[CH567_POWER_REPORT_LEN] = {0xF5, 0x04, 0x0B, 0x0C, 0x00, 0x5F};
    static const uint8_t expect_on[CH567_POWER_REPORT_LEN] = {0xF5, 0x04, 0x0B, 0x0C, 0x01, 0x5F};
    CHECK(memcmp(off, expect_off, CH567_POWER_REPORT_LEN) == 0, "power-off report bytes");
    CHECK(memcmp(on, expect_on, CH567_POWER_REPORT_LEN) == 0, "power-on report bytes");
}

static void test_power_report7_levels(void) {
    uint8_t off[CH567_POWER_REPORT7_LEN];
    uint8_t on[CH567_POWER_REPORT7_LEN];
    ch567_build_power_report7(0, off);
    ch567_build_power_report7(1, on);

    static const uint8_t expect_off[CH567_POWER_REPORT7_LEN] = {0x00, 0xF5, 0x04, 0x0B, 0x0C, 0x00, 0x5F};
    static const uint8_t expect_on[CH567_POWER_REPORT7_LEN] = {0x00, 0xF5, 0x04, 0x0B, 0x0C, 0x01, 0x5F};
    CHECK(memcmp(off, expect_off, CH567_POWER_REPORT7_LEN) == 0, "7-byte power-off report");
    CHECK(memcmp(on, expect_on, CH567_POWER_REPORT7_LEN) == 0, "7-byte power-on report");
}

static void test_nonzero_level_is_on(void) {
    /* DTENShare treats any non-zero level as "up". */
    uint8_t r[CH567_POWER_REPORT_LEN];
    ch567_build_power_report(0xFF, r);
    CHECK(r[4] == 1, "level 0xFF maps to on (1)");
    ch567_build_power_report(2, r);
    CHECK(r[4] == 1, "level 2 maps to on (1)");
}

static void test_status_poll(void) {
    uint8_t r[CH567_CMD_REPORT_LEN];
    ch567_build_status_poll(r);
    static const uint8_t expect[CH567_CMD_REPORT_LEN] = {0xF5, 0x02, 0, 0, 0, 0x5F};
    CHECK(memcmp(r, expect, CH567_CMD_REPORT_LEN) == 0, "status poll F5 02 .. 5F");
}

static void test_switch_source(void) {
    /* SendCmdSwitchSource: F5 03 <src> 0A 00 5F, 10 = HDMI, 11 = TYPE-C. */
    uint8_t r[CH567_CMD_REPORT_LEN];
    ch567_build_switch_source_report(CH567_SOURCE_HDMI, r);
    static const uint8_t expect_hdmi[CH567_CMD_REPORT_LEN] = {0xF5, 0x03, 10, 0x0A, 0, 0x5F};
    CHECK(memcmp(r, expect_hdmi, CH567_CMD_REPORT_LEN) == 0, "switch hdmi = F5 03 0A 0A 00 5F");
    ch567_build_switch_source_report(CH567_SOURCE_TYPEC, r);
    static const uint8_t expect_typec[CH567_CMD_REPORT_LEN] = {0xF5, 0x03, 11, 0x0A, 0, 0x5F};
    CHECK(memcmp(r, expect_typec, CH567_CMD_REPORT_LEN) == 0, "switch typec = F5 03 0B 0A 00 5F");
}

static void test_fw_version_request(void) {
    uint8_t r[CH567_CMD_REPORT_LEN];
    ch567_build_fw_version_request(r);
    static const uint8_t expect[CH567_CMD_REPORT_LEN] = {0xF5, 0x05, 0, 0, 0, 0x5F};
    CHECK(memcmp(r, expect, CH567_CMD_REPORT_LEN) == 0, "fw version request F5 05 .. 5F");

    unsigned maj = 0, min = 0, pat = 0;
    static const uint8_t resp[CH567_CMD_REPORT_LEN] = {0xF5, 0x05, 0x01, 0x0C, 0x2A, 0x5F};
    CHECK(ch567_parse_fw_version(resp, &maj, &min, &pat) == 0, "fw version parse ok");
    CHECK(maj == 0x01 && min == 0x0C && pat == 0x2A, "fw version bytes [2].[3].[4]");
    static const uint8_t bad[CH567_CMD_REPORT_LEN] = {0x00, 0x05, 1, 2, 3, 0x5F};
    CHECK(ch567_parse_fw_version(bad, &maj, &min, &pat) == -1, "fw version rejects non-SOP");
}

static void test_ite9323_power(void) {
    uint8_t r[CH567_CMD_REPORT_LEN];
    ch567_build_ite9323_power_report(1, r);
    static const uint8_t expect_on[CH567_CMD_REPORT_LEN] = {0xF5, 0x0C, 0x01, 0, 0, 0x5F};
    CHECK(memcmp(r, expect_on, CH567_CMD_REPORT_LEN) == 0, "ite9323 on = F5 0C 01 00 00 5F");
    ch567_build_ite9323_power_report(0, r);
    CHECK(r[2] == 0x00, "ite9323 off level byte");
}

static void test_camera_switch(void) {
    /* SendCmdMainCameraSwitch = build_IO_Individually(0x0B, 0x02, cam). */
    uint8_t r[CH567_CMD_REPORT_LEN];
    ch567_build_io_report(CH567_IO_569_POWER, CH567_CMD_CAMERA_SWITCH, 1, r);
    static const uint8_t expect_d7[CH567_CMD_REPORT_LEN] = {0xF5, 0x04, 0x0B, 0x02, 0x01, 0x5F};
    CHECK(memcmp(r, expect_d7, CH567_CMD_REPORT_LEN) == 0, "camera d7 = F5 04 0B 02 01 5F");
    ch567_build_io_report(CH567_IO_569_POWER, CH567_CMD_CAMERA_SWITCH, 0, r);
    CHECK(r[4] == 0x00, "camera laptop level byte");
}

static void test_set_edid(void) {
    uint8_t r[CH567_CMD_REPORT_LEN];
    ch567_build_set_edid_report(0x2A, r);
    static const uint8_t expect[CH567_CMD_REPORT_LEN] = {0xF5, 0x10, 0x2A, 0, 0, 0x5F};
    CHECK(memcmp(r, expect, CH567_CMD_REPORT_LEN) == 0, "edid = F5 10 <res> 00 00 5F");
}

static void test_touch_mouse_mic(void) {
    uint8_t payload[56];
    memset(payload, 0xAB, sizeof(payload));
    uint8_t r[CH567_TOUCH_REPORT_LEN];
    ch567_build_touch_report(payload, r);
    CHECK(r[0] == 0xF5 && r[1] == 0x0A && r[2] == 0 && r[3] == 0,
          "touch header F5 0A 00 00");
    CHECK(r[4] == 0xAB && r[59] == 0xAB, "touch payload copied after header");

    uint8_t m[CH567_MOUSE_REPORT_LEN];
    uint8_t mp[6] = {1, 2, 3, 4, 5, 6};
    ch567_build_mouse_report(mp, m);
    CHECK(m[0] == 0xF5 && m[1] == 0x0B && m[4] == 1 && m[9] == 6 && m[10] == 0 && m[11] == 0,
          "mouse header F5 0B 00 00 + 6 bytes");

    uint8_t pcm[320];
    memset(pcm, 0x5A, sizeof(pcm));
    uint8_t mic[CH567_MIC_REPORT_LEN];
    ch567_build_mic_report(pcm, 1, mic);
    CHECK(mic[0] == 0xF5 && mic[1] == 0x06 && (mic[2] & 0x04) != 0 && mic[3] == 1,
          "mic first-packet frame F5 06 .. 01");
    CHECK(mic[4] == 0x5A && mic[323] == 0x5A, "mic payload copied");
    ch567_build_mic_report(pcm, 0, mic);
    CHECK((mic[2] & 0x04) != 0 && mic[3] == 0,
          "mic stop frame keeps 0x04 marker, b3 = 0 (StopTransferMicData)");
}

static void test_status_parse(void) {
    static const uint8_t resp[CH567_CMD_REPORT_LEN] = {0xF5, 0x02, 0xC1, 0xF0, 0x01, 0x5F};
    struct ch567_status st;
    CHECK(ch567_parse_status(resp, &st) == 0, "status parse ok");
    CHECK(st.io_state == 0x01, "io_state = byte2 & 0x3F");
    CHECK(st.mic_slow == 1, "mic_slow = byte2 & 0x40");
    CHECK(st.mic_fast == 1, "mic_fast = byte2 & 0x80");
    CHECK(st.byte3_30 == 0x30, "byte3_30 = byte3 & 0x30");
    CHECK(st.byte3_c0 == 0xC0, "byte3_c0 = byte3 & 0xC0");
    CHECK(st.byte4_01 == 1, "byte4_01 = byte4 & 0x01");
    static const uint8_t bad[CH567_CMD_REPORT_LEN] = {0, 0, 0, 0, 0, 0};
    CHECK(ch567_parse_status(bad, &st) == -1, "status rejects non-SOP");
}

int main(void) {
    test_power_report_levels();
    test_power_report7_levels();
    test_nonzero_level_is_on();
    test_status_poll();
    test_switch_source();
    test_fw_version_request();
    test_ite9323_power();
    test_camera_switch();
    test_set_edid();
    test_touch_mouse_mic();
    test_status_parse();
    if (failures != 0) {
        printf("%d test(s) failed\n", failures);
        return 1;
    }
    printf("all ch567 tests passed\n");
    return 0;
}
