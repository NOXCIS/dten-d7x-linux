/* ch567.h — CH567 board-MCU HID control, Linux-native.
 *
 * Protocol recovered from DTENShare.exe (CH567Control.cpp /
 * ch567_transmit.cpp / DTENUpgrade.cpp), see out/ida_ch567/ and
 * SYMBOL_MAP.md. All values below are decompiler-verified.
 *
 * Device identities (USB VID 0x351E, DTEN):
 *
 *     PID 0x0264  CH567 application mode — two HID interfaces:
 *                 mi_00 (iface 0) = 324-byte bulk channel (mic PCM),
 *                 mi_01 (iface 1) = command channel (6-byte reports)
 *     PID 0x0259  CH567 bootloader/update mode (UpdateCH567)
 *     PID 0x025A  CH569 board (WinUSB path on Windows; 7-byte framing)
 *
 * Command channel framing (mi_01, ch567_transmit_hid::SendRecvCmd):
 * the 6-byte payload is written as a 65-byte hidapi buffer on Windows
 * (leading 0x00 report-id slot); hidraw sends just the payload (plus a
 * 0x00 report-number byte only if the descriptor uses numbered reports).
 * The device answers 6 bytes whose payload[1] echoes the command's
 * payload[1]; DTENShare retries the read up to 3 times with a 10 ms
 * timeout and fails if no matching frame arrives.
 *
 *     F5 02 00 00 00 5F   status poll (check_laptop_status, 1 Hz thread)
 *     F5 03 <src> 0A 00 5F  switch GSV source: src 10 = HDMI, 11 = TYPE-C
 *     F5 04 <io> <cmd> <lvl> 5F  "IO Individually"
 *         io 0x0B cmd 0x0C: 569 power rail, lvl 0 = down 1 = up
 *         io 0x0B cmd 0x02: main camera switch, lvl 1 = D7, 0 = laptop
 *     F5 05 00 00 00 5F   request firmware version
 *                         (response bytes [2].[3].[4] = "%x.%x.%x")
 *     F5 0C <lvl> 00 00 5F  ITE9323 scaler power, lvl 0 = down 1 = up
 *     F5 10 <res> 00 00 5F  set EDID resolution code (SetEDID)
 *
 * Bulk channels (write-only, no response):
 *
 *     mi_01 60-byte touch   F5 0A 00 00 <56 bytes touch data>
 *     mi_01 12-byte mouse   F5 0B 00 00 <6 bytes mouse data>
 *     mi_00 324-byte mic    F5 06 <b2> <b3> <320 bytes PCM>
 *                           b2 |= 0x04 data marker, upper nibble per-chunk;
 *                           b3: 1 = first packet after start, 2 = streaming,
 *                           0 = stop (StopTransferMicData frame)
 *
 * Status poll response bit layout (check_laptop_status +
 * deal_check_plug_status): byte[2] & 0x3F = plug/IO state bits (bit0 and
 * bit1 feed the type-c/hdmi plug counters), & 0x40 = switch mic transfer
 * to slow rate, & 0x80 = switch mic transfer to fast rate; byte[3] & 0x30
 * and & 0xC0 = source-detect groups (consumed by sub_140077FD0 /
 * sub_140078110 state machines); byte[4] & 0x01 = plug flag.
 *
 * Firmware update paths (DTENUpgrade): CH567 update.bin / CH569
 * upgrade_569.bin, waiting up to 30 s for the device to (re)enumerate,
 * then 7-byte writes `00 | F5 04 0B <cmd> <lvl> 5F` on the WinUSB handle
 * and 64-byte version reads. The 7-byte power variants are provided for
 * completeness.
 *
 * Transport: hidraw(4). No libraries required.
 */
#ifndef CH567_H
#define CH567_H

#include <stddef.h>
#include <stdint.h>

#define CH567_VID 0x351Eu /* DTEN */
#define CH567_PID 0x0264u /* CH567 board MCU, application mode (HID) */
#define CH567_PID_BOOTLOADER 0x0259u /* CH567 update mode */
#define CH569_PID 0x025Au /* CH569 board */

/* GSV input source ids (SendCmdSwitchSource). */
#define CH567_SOURCE_HDMI 10u
#define CH567_SOURCE_TYPEC 11u

/* "IO Individually" io/cmd selectors (build_IO_Individually). */
#define CH567_IO_569_POWER 0x0Bu
#define CH567_CMD_IO_LEVEL 0x0Cu
#define CH567_CMD_CAMERA_SWITCH 0x02u

#define CH567_SOP 0xF5u /* every report starts with it, ends with 0x5F */
#define CH567_EOP 0x5Fu

#define CH567_POWER_REPORT_LEN 6u
#define CH567_POWER_REPORT7_LEN 7u
#define CH567_CMD_REPORT_LEN 6u
#define CH567_TOUCH_REPORT_LEN 60u /* 4-byte header + 56-byte touch */
#define CH567_MOUSE_REPORT_LEN 12u /* 4-byte header + 6-byte mouse */
#define CH567_MIC_REPORT_LEN 324u  /* 4-byte header + 320-byte PCM */

/* Fill out[6]/out[7] with the 569 power-rail report. level: 0 = down,
 * any non-zero level = up (matching DTENShare). */
void ch567_build_power_report(uint8_t level, uint8_t out[CH567_POWER_REPORT_LEN]);
void ch567_build_power_report7(uint8_t level, uint8_t out[CH567_POWER_REPORT7_LEN]);

/* Generic "IO Individually" report F5 04 <io> <cmd> <level> 5F. */
void ch567_build_io_report(unsigned io, unsigned cmd, unsigned level,
                           uint8_t out[CH567_CMD_REPORT_LEN]);

/* F5 02 00 00 00 5F — the 1 Hz status poll. */
void ch567_build_status_poll(uint8_t out[CH567_CMD_REPORT_LEN]);

/* F5 03 <src> 0A 00 5F — switch GSV source (10 = HDMI, 11 = TYPE-C). */
void ch567_build_switch_source_report(unsigned src, uint8_t out[CH567_CMD_REPORT_LEN]);

/* F5 05 00 00 00 5F — firmware version request. */
void ch567_build_fw_version_request(uint8_t out[CH567_CMD_REPORT_LEN]);

/* F5 0C <level> 00 00 5F — ITE9323 scaler power. */
void ch567_build_ite9323_power_report(unsigned level, uint8_t out[CH567_CMD_REPORT_LEN]);

/* F5 10 <res> 00 00 5F — EDID resolution select. */
void ch567_build_set_edid_report(unsigned res, uint8_t out[CH567_CMD_REPORT_LEN]);

/* Bulk-channel headers. touch56/mouse6/pcm320 are copied verbatim after
 * the 4-byte header; unused tail stays zeroed. */
void ch567_build_touch_report(const uint8_t *touch56, uint8_t out[CH567_TOUCH_REPORT_LEN]);
void ch567_build_mouse_report(const uint8_t *mouse6, uint8_t out[CH567_MOUSE_REPORT_LEN]);
/* b3: 1 = first packet after start, 2 = streaming, 0 = stop frame. */
void ch567_build_mic_report(const uint8_t *pcm320, unsigned b3, uint8_t out[CH567_MIC_REPORT_LEN]);

/* Decoded status-poll response (see bit layout above). */
struct ch567_status {
    uint8_t raw[CH567_CMD_REPORT_LEN];
    unsigned io_state; /* raw[2] & 0x3F */
    int mic_slow;      /* raw[2] & 0x40 */
    int mic_fast;      /* raw[2] & 0x80 */
    unsigned byte3_30; /* raw[3] & 0x30 (source-detect group A) */
    unsigned byte3_c0; /* raw[3] & 0xC0 (source-detect group B) */
    int byte4_01;      /* raw[4] & 0x01 */
};

/* Parse a 6-byte status response. Returns 0, or -1 if resp[0] != 0xF5. */
int ch567_parse_status(const uint8_t resp[CH567_CMD_REPORT_LEN], struct ch567_status *st);

/* Firmware version from a RequestFirmwareVersion response: DTENUpgrade
 * formats bytes [2].[3].[4] as "%x.%x.%x". Returns 0, or -1 if
 * resp[0] != 0xF5. */
int ch567_parse_fw_version(const uint8_t resp[CH567_CMD_REPORT_LEN],
                           unsigned *maj, unsigned *min, unsigned *pat);

struct ch567_dev {
    char node[64]; /* /dev/hidrawN */
    int iface;     /* USB interface number, -1 if unknown */
    unsigned vid;
    unsigned pid;
    char name[128];
    char uniq[64];
};

/* Enumerate hidraw nodes whose HID_ID matches vid/pid.
 * Writes up to cap entries into out, sets *count. Returns 0 or -1 + err. */
int ch567_list_devices(unsigned vid, unsigned pid, struct ch567_dev *out,
                       size_t cap, size_t *count, char *err, size_t err_len);

/* Open a hidraw node and verify vid/pid via HIDIOCGRAWINFO.
 * Returns fd or -1 + err. */
int ch567_open(const struct ch567_dev *dev, char *err, size_t err_len);

/* Check whether the device's report descriptor uses numbered reports
 * (0x85 Report ID tags). Writes 1/0 to *used. Returns 0 or -1 + err. */
int ch567_report_id_used(const char *node, int *used, char *err, size_t err_len);

/* Write one report. If prepend_zero, a 0x00 report-number byte is sent
 * first (required by hidraw when the device uses numbered reports).
 * Returns 0 or -1 + err. */
int ch567_write_report(int fd, const uint8_t *report, size_t len,
                       int prepend_zero, char *err, size_t err_len);

/* Write cmd then wait for the 6-byte echo response, DTENShare
 * SendRecvCmd style: up to 3 reads with a 10 ms timeout each; success
 * requires resp payload[1] == cmd[1]. Fills resp (rlen bytes, 6 for all
 * known commands) on success. Returns 0 or -1 + err. */
int ch567_transact(int fd, const uint8_t *cmd, size_t clen,
                   uint8_t *resp, size_t rlen,
                   int prepend_zero, char *err, size_t err_len);

#endif /* CH567_H */
