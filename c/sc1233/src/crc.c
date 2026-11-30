/* CRC-16/CCITT-FALSE (poly 0x1021, init 0xFFFF) — DTENMotion rs24g
 * window CRC helper (0xe410): over BE(u16(addr&0xFFFF)) || payload. */

#include "sc1233.h"

uint16_t sc1233_crc16_ccitt_false(const uint8_t *data, size_t len,
                                  uint16_t init) {
    uint16_t crc = init & 0xFFFFu;
    for (size_t i = 0; i < len; i++) {
        uint8_t b = data[i];
        for (int bit = 7; bit >= 0; bit--) {
            int mix = ((crc >> 15) & 1) ^ ((b >> bit) & 1);
            crc = (uint16_t)((crc << 1) & 0xFFFFu);
            if (mix) {
                crc ^= 0x1021u;
            }
        }
    }
    return crc;
}

uint16_t sc1233_window_crc(uint16_t addr, const uint8_t *payload,
                           size_t payload_len) {
    uint8_t head[2] = {(uint8_t)((addr >> 8) & 0xFFu), (uint8_t)(addr & 0xFFu)};
    uint16_t crc = sc1233_crc16_ccitt_false(head, sizeof(head), 0xFFFFu);
    return sc1233_crc16_ccitt_false(payload, payload_len, crc);
}
