/* ch567_report.c — CH567 report builders and response parsers.
 *
 * Byte-for-byte from DTENShare.exe: CH567Control.cpp (build_IO_Individually,
 * SendCmdCh569Power, SendCmdSwitchSource, RequestFirmwareVersion,
 * SendCmdITE9323Power, SendCmdMainCameraSwitch, SetEDID,
 * check_laptop_status, TransferTouchData/MouseData/MicData) and
 * DTENUpgrade.cpp (UpdateCH567/UpdateCH569). Pure logic, no I/O.
 */

#include "ch567.h"

#include <string.h>

#define CH567_EOP 0x5Fu

static void cmd6(uint8_t type, uint8_t out[CH567_CMD_REPORT_LEN]) {
    memset(out, 0, CH567_CMD_REPORT_LEN);
    out[0] = CH567_SOP;
    out[1] = type;
    out[5] = CH567_EOP;
}

void ch567_build_power_report(uint8_t level, uint8_t out[CH567_POWER_REPORT_LEN]) {
    ch567_build_io_report(CH567_IO_569_POWER, CH567_CMD_IO_LEVEL, level, out);
}

void ch567_build_power_report7(uint8_t level, uint8_t out[CH567_POWER_REPORT7_LEN]) {
    out[0] = 0x00; /* report-id slot used by the UpdateCH569 WinUSB path */
    out[1] = CH567_SOP;
    out[2] = 0x04;
    out[3] = CH567_IO_569_POWER;
    out[4] = CH567_CMD_IO_LEVEL;
    out[5] = level != 0 ? 1 : 0;
    out[6] = CH567_EOP;
}

void ch567_build_io_report(unsigned io, unsigned cmd, unsigned level,
                           uint8_t out[CH567_CMD_REPORT_LEN]) {
    cmd6(0x04, out);
    out[2] = (uint8_t)io;
    out[3] = (uint8_t)cmd;
    out[4] = level != 0 ? 1 : 0;
}

void ch567_build_status_poll(uint8_t out[CH567_CMD_REPORT_LEN]) {
    cmd6(0x02, out);
}

void ch567_build_switch_source_report(unsigned src, uint8_t out[CH567_CMD_REPORT_LEN]) {
    cmd6(0x03, out);
    out[2] = (uint8_t)src;
    out[3] = 0x0A;
}

void ch567_build_fw_version_request(uint8_t out[CH567_CMD_REPORT_LEN]) {
    cmd6(0x05, out);
}

void ch567_build_ite9323_power_report(unsigned level, uint8_t out[CH567_CMD_REPORT_LEN]) {
    cmd6(0x0C, out);
    out[2] = level != 0 ? 1 : 0;
}

void ch567_build_set_edid_report(unsigned res, uint8_t out[CH567_CMD_REPORT_LEN]) {
    cmd6(0x10, out);
    out[2] = (uint8_t)res;
}

void ch567_build_touch_report(const uint8_t *touch56, uint8_t out[CH567_TOUCH_REPORT_LEN]) {
    memset(out, 0, CH567_TOUCH_REPORT_LEN);
    out[0] = CH567_SOP;
    out[1] = 0x0A;
    memcpy(&out[4], touch56, 56);
}

void ch567_build_mouse_report(const uint8_t *mouse6, uint8_t out[CH567_MOUSE_REPORT_LEN]) {
    memset(out, 0, CH567_MOUSE_REPORT_LEN);
    out[0] = CH567_SOP;
    out[1] = 0x0B;
    memcpy(&out[4], mouse6, 6);
}

void ch567_build_mic_report(const uint8_t *pcm320, unsigned b3, uint8_t out[CH567_MIC_REPORT_LEN]) {
    memset(out, 0, CH567_MIC_REPORT_LEN);
    out[0] = CH567_SOP;
    out[1] = 0x06;
    out[2] |= 0x04; /* data marker, set by TransferMicData/StopTransferMicData */
    out[3] = (uint8_t)b3;
    if (pcm320 != NULL) {
        memcpy(&out[4], pcm320, 320);
    }
}

int ch567_parse_status(const uint8_t resp[CH567_CMD_REPORT_LEN], struct ch567_status *st) {
    if (resp[0] != CH567_SOP) {
        return -1;
    }
    memset(st, 0, sizeof(*st));
    memcpy(st->raw, resp, CH567_CMD_REPORT_LEN);
    st->io_state = resp[2] & 0x3Fu;
    st->mic_slow = (resp[2] & 0x40u) != 0;
    st->mic_fast = (resp[2] & 0x80u) != 0;
    st->byte3_30 = resp[3] & 0x30u;
    st->byte3_c0 = resp[3] & 0xC0u;
    st->byte4_01 = (resp[4] & 0x01u) != 0;
    return 0;
}

int ch567_parse_fw_version(const uint8_t resp[CH567_CMD_REPORT_LEN],
                           unsigned *maj, unsigned *min, unsigned *pat) {
    if (resp[0] != CH567_SOP) {
        return -1;
    }
    *maj = resp[2];
    *min = resp[3];
    *pat = resp[4];
    return 0;
}
