/* 52-byte distance/peak frame parse — exact port of the Python
 * parse_distance_frame, itself a port of DTENMotion 0xdfd0 (verified by
 * Ghidra): five (distance, peak) slots; a slot is valid when distance
 * <= 0x15e0 and peak >= peak_min; peak = u8(trunc(log10(u32) * 10)).
 * The consumer loop (RadarSensor::implDistanceMode @0xa4c0) reports the
 * first max-peak slot's (distance, peak). */

#include <math.h>

#include "sc1233.h"

const uint16_t sc1233_dist_regs[SC1233_NUM_DIST_REGS] = {
    0x1BC, 0x1BD, 0x1BE,
    0x19B, 0x19C, 0x19D, 0x19E, 0x19F,
    0x1A0, 0x1A1, 0x1A2, 0x1A3, 0x1A4,
};

const uint8_t sc1233_slot_byte_offsets[5] = {2, 0, 6, 4, 8};

static uint16_t le_u16(const uint8_t *b) {
    return (uint16_t)(b[0] | ((uint16_t)b[1] << 8));
}

static uint32_t le_u32(const uint8_t *b) {
    return (uint32_t)b[0] | ((uint32_t)b[1] << 8) | ((uint32_t)b[2] << 16) |
           ((uint32_t)b[3] << 24);
}

void sc1233_parse_distance_frame(const uint8_t *blob, size_t len,
                                 int peak_min, sc1233_frame *out) {
    uint16_t dists[5];
    uint8_t peaks[5];

    for (int slot = 0; slot < 5; slot++) {
        size_t off = sc1233_slot_byte_offsets[slot];
        uint16_t dist =
            (len >= off + 2) ? le_u16(&blob[off]) : SC1233_INVALID_DISTANCE;
        size_t poff = SC1233_PEAK_OFFSET + 4u * (size_t)slot;
        uint32_t raw_peak = (len >= poff + 4) ? le_u32(&blob[poff]) : 0u;
        uint8_t peak = 0;
        if (raw_peak != 0) {
            peak = (uint8_t)((int)(log10((double)raw_peak) *
                                   SC1233_PEAK_LOG10_SCALE) &
                             0xFF);
        }
        if (dist > SC1233_DIST_CLAMP) {
            dist = SC1233_INVALID_DISTANCE;
            peak = 0;
        } else if (peak < (uint8_t)peak_min) {
            dist = SC1233_INVALID_DISTANCE;
        }
        dists[slot] = dist;
        peaks[slot] = peak;
    }

    int best = -1;
    for (int slot = 0; slot < 5; slot++) {
        if (dists[slot] == SC1233_INVALID_DISTANCE) {
            continue;
        }
        if (best < 0 || peaks[best] < peaks[slot]) {
            best = slot;
        }
    }

    size_t extra = 0;
    for (size_t off = 32; off + 2 <= len && extra < 10; off += 2) {
        out->raw_extra[extra++] = le_u16(&blob[off]);
    }

    out->person = (best >= 0);
    out->valid_slots = 0;
    for (int slot = 0; slot < 5; slot++) {
        if (dists[slot] != SC1233_INVALID_DISTANCE) {
            out->valid_slots++;
        }
    }
    for (int slot = 0; slot < 5; slot++) {
        out->dists[slot] = dists[slot];
        out->peaks[slot] = peaks[slot];
    }
    out->best_slot = best;
    out->distance = (best >= 0) ? dists[best] : 0;
    out->peak = (best >= 0) ? peaks[best] : 0;
    out->raw_extra_len = extra;
}
