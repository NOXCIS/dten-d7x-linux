/* SPI frame packing — mirrors the Python pack_write/pack_read/pack_bulk:
 *
 *   WRITE: 02 | A[23:16] | A[15:8] | A[7:0] | payload (u32 BE for regs)
 *   READ:  0B | A[23:16] | A[15:8] | A[7:0]
 */

#include "sc1233.h"

int sc1233_pack_write(uint32_t addr, uint32_t value, uint8_t out[8]) {
    if (out == NULL) {
        return -1;
    }
    out[0] = 0x02;
    out[1] = (uint8_t)((addr >> 16) & 0xFFu);
    out[2] = (uint8_t)((addr >> 8) & 0xFFu);
    out[3] = (uint8_t)(addr & 0xFFu);
    out[4] = (uint8_t)((value >> 24) & 0xFFu);
    out[5] = (uint8_t)((value >> 16) & 0xFFu);
    out[6] = (uint8_t)((value >> 8) & 0xFFu);
    out[7] = (uint8_t)(value & 0xFFu);
    return 0;
}

int sc1233_pack_read(uint32_t addr, uint8_t out[4]) {
    if (out == NULL) {
        return -1;
    }
    out[0] = 0x0B;
    out[1] = (uint8_t)((addr >> 16) & 0xFFu);
    out[2] = (uint8_t)((addr >> 8) & 0xFFu);
    out[3] = (uint8_t)(addr & 0xFFu);
    return 0;
}

size_t sc1233_pack_bulk(uint32_t addr, const uint8_t *payload, size_t len,
                        uint8_t *out) {
    if (out != NULL) {
        out[0] = 0x02;
        out[1] = (uint8_t)((addr >> 16) & 0xFFu);
        out[2] = (uint8_t)((addr >> 8) & 0xFFu);
        out[3] = (uint8_t)(addr & 0xFFu);
        for (size_t i = 0; i < len; i++) {
            out[4 + i] = payload[i];
        }
    }
    return 4 + len;
}
