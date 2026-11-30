/* Offline unit tests for libsc1233: pure parts (CRC, packing, assets,
 * recipes, frame parse) plus the transport layer driven through a fake
 * FT4222 API table. No FTDI hardware or library needed — the pure parts
 * were lifted from the agent's test_sc1233_presence.py; the transport
 * tests pin the chipboot/setup_seq/rs_start/read_window behavior that
 * the FT4222-mocking agent tests used to cover. */

#include <stdio.h>
#include <string.h>

#include "sc1233.h"
#include "sc1233_internal.h"

static int g_failures = 0;

#define CHECK(cond)                                                     \
    do {                                                                \
        if (!(cond)) {                                                  \
            g_failures++;                                               \
            printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);      \
        }                                                               \
    } while (0)

static void test_host_recipe(void) {
    sc1233_recipe r = sc1233_host_recipe("BOARD_B");
    CHECK(strcmp(r.order, "p0_p1") == 0);
    CHECK(r.ab_ms == 20.0);
    r = sc1233_host_recipe("BOARD_A");
    CHECK(strcmp(r.order, "p1_p0") == 0);
    CHECK(r.ab_ms == 5.0);
    r = sc1233_host_recipe("p0_p1_5");
    CHECK(strcmp(r.order, "p0_p1") == 0);
    CHECK(r.ab_ms == 5.0);
    r = sc1233_host_recipe("");
    CHECK(strcmp(r.order, "p1_p0") == 0);
    CHECK(r.ab_ms == 5.0);
    r = sc1233_host_recipe("  board_b ");
    CHECK(strcmp(r.order, "p0_p1") == 0);
}

static void test_pack_layouts(void) {
    uint8_t out[8];
    static const uint8_t expect_write[8] = {0x02, 0x00, 0x00, 0x9B,
                                            0x00, 0x1F, 0xFC, 0x44};
    sc1233_pack_write(0x9B, 0x1FFC44, out);
    CHECK(memcmp(out, expect_write, sizeof(out)) == 0);

    uint8_t rd[4];
    static const uint8_t expect_read[4] = {0x0B, 0x00, 0x00, 0x0F};
    sc1233_pack_read(SC1233_STATUS_REG, rd);
    CHECK(memcmp(rd, expect_read, sizeof(rd)) == 0);

    static const uint8_t expect_fifo[4] = {0x0B, 0x01, 0x00, 0x00};
    sc1233_pack_read(SC1233_FIFO_FRAME_ADDR, rd);
    CHECK(memcmp(rd, expect_fifo, sizeof(rd)) == 0);

    static const uint8_t payload[3] = {0xAA, 0xBB, 0xCC};
    uint8_t bulk[7];
    static const uint8_t expect_bulk[7] = {0x02, 0x00, 0x00, 0x9B,
                                           0xAA, 0xBB, 0xCC};
    size_t bulk_len = sc1233_pack_bulk(0x9B, payload, 3, bulk);
    CHECK(bulk_len == sizeof(bulk));
    CHECK(memcmp(bulk, expect_bulk, sizeof(bulk)) == 0);
}

static void test_crc(void) {
    /* CRC-16/CCITT-FALSE standard check value. */
    static const uint8_t check[] = "123456789";
    CHECK(sc1233_crc16_ccitt_false(check, 9, 0xFFFF) == 0x29B1);

    /* window_crc composes addr (BE u16) with the payload. */
    static const uint8_t data[3] = {0x00, 0x01, 0x02};
    uint8_t joined[5] = {0x12, 0x34, 0x00, 0x01, 0x02};
    uint16_t expect = sc1233_crc16_ccitt_false(joined, 5, 0xFFFF);
    CHECK(sc1233_window_crc(0x1234, data, 3) == expect);
}

static void test_assets(void) {
    char err[256];
    sc1233_assets assets;
    CHECK(sc1233_assets_load("assets", &assets, err, sizeof(err)) == 0);
    CHECK(assets.table_len == 54);
    CHECK(assets.fw_20000_len == SC1233_FW_20000_LEN);
    CHECK(assets.fw_30000_len == SC1233_FW_30000_LEN);
    /* Known-windows values from the DTENMotion RE. */
    CHECK(assets.crc_20000 == 0xCCFD);
    CHECK(assets.crc_30000 == 0x10A7);
    CHECK(sc1233_window_crc((uint16_t)(0x20000 & 0xFFFF), assets.fw_20000,
                            assets.fw_20000_len) == assets.crc_20000);
    CHECK(sc1233_window_crc((uint16_t)(0x30000 & 0xFFFF), assets.fw_30000,
                            assets.fw_30000_len) == assets.crc_30000);
    sc1233_assets_free(&assets);
}

/* Build the 52-byte register window: dist slot j at byte offset
 * _SLOT_BYTE_OFFSETS[j], peak u32 i at byte 12+4i (layout from DTENMotion
 * 0xdfd0 disasm). */
static void make_frame(uint8_t blob[SC1233_FIFO_FRAME_LEN],
                       const uint16_t dists[5], const uint32_t peak_u32s[5]) {
    memset(blob, 0, SC1233_FIFO_FRAME_LEN);
    for (int slot = 0; slot < 5; slot++) {
        size_t off = sc1233_slot_byte_offsets[slot];
        blob[off] = (uint8_t)(dists[slot] & 0xFF);
        blob[off + 1] = (uint8_t)((dists[slot] >> 8) & 0xFF);
    }
    for (int i = 0; i < 5; i++) {
        size_t off = SC1233_PEAK_OFFSET + 4u * (size_t)i;
        blob[off] = (uint8_t)(peak_u32s[i] & 0xFF);
        blob[off + 1] = (uint8_t)((peak_u32s[i] >> 8) & 0xFF);
        blob[off + 2] = (uint8_t)((peak_u32s[i] >> 16) & 0xFF);
        blob[off + 3] = (uint8_t)((peak_u32s[i] >> 24) & 0xFF);
    }
}

static const uint16_t k_dists[5] = {0x0100, 0x0040, 0x0400, 0x0100, 0x0180};

static void test_parse_person_vs_empty(void) {
    uint8_t blob[SC1233_FIFO_FRAME_LEN];
    const uint32_t person_peaks[5] = {250000, 0, 0, 0, 0};
    const uint32_t empty_peaks[5] = {0, 0, 0, 0, 0};
    sc1233_frame frame;

    make_frame(blob, k_dists, person_peaks);
    sc1233_parse_distance_frame(blob, sizeof(blob), SC1233_DEFAULT_PEAK_MIN,
                                &frame);
    /* Slot 0: dist 0x0100 <= 0x15e0, peak trunc(log10(250000)*10) = 53. */
    CHECK(frame.person == 1);
    CHECK(frame.valid_slots == 1);
    CHECK(frame.distance == 0x0100);
    CHECK(frame.peak == 53);
    CHECK(frame.best_slot == 0);

    make_frame(blob, k_dists, empty_peaks);
    sc1233_parse_distance_frame(blob, sizeof(blob), SC1233_DEFAULT_PEAK_MIN,
                                &frame);
    CHECK(frame.person == 0);
    CHECK(frame.valid_slots == 0);
    CHECK(frame.distance == 0);
}

static void test_parse_log10_scaling(void) {
    uint8_t blob[SC1233_FIFO_FRAME_LEN];
    sc1233_frame frame;

    const uint32_t low[5] = {10, 0, 0, 0, 0};
    make_frame(blob, k_dists, low);
    sc1233_parse_distance_frame(blob, sizeof(blob), SC1233_DEFAULT_PEAK_MIN,
                                &frame);
    CHECK(frame.person == 0); /* log10(10)*10 = 10 < 15 */

    const uint32_t ok[5] = {100, 0, 0, 0, 0};
    make_frame(blob, k_dists, ok);
    sc1233_parse_distance_frame(blob, sizeof(blob), SC1233_DEFAULT_PEAK_MIN,
                                &frame);
    CHECK(frame.person == 1); /* log10(100)*10 = 20 >= 15 */
    CHECK(frame.peak == 20);
}

static void test_parse_clamp(void) {
    uint8_t blob[SC1233_FIFO_FRAME_LEN];
    sc1233_frame frame;
    const uint16_t far_dists[5] = {0x2000, 0, 0, 0, 0};
    const uint32_t peaks[5] = {1000000, 0, 0, 0, 0};
    make_frame(blob, far_dists, peaks);
    sc1233_parse_distance_frame(blob, sizeof(blob), SC1233_DEFAULT_PEAK_MIN,
                                &frame);
    CHECK(frame.person == 0); /* 0x2000 > 0x15e0 -> slot invalid */
}

static void test_parse_best_first_max_peak(void) {
    uint8_t blob[SC1233_FIFO_FRAME_LEN];
    sc1233_frame frame;
    const uint32_t peaks[5] = {100000, 1000000, 0, 0, 0};
    make_frame(blob, k_dists, peaks);
    sc1233_parse_distance_frame(blob, sizeof(blob), SC1233_DEFAULT_PEAK_MIN,
                                &frame);
    CHECK(frame.valid_slots == 2);
    /* log10(1e6)*10 = 60 beats log10(1e5)*10 = 50. */
    CHECK(frame.best_slot == 1);
    CHECK(frame.peak == 60);
}

static void test_parse_short_blob_empty(void) {
    const uint8_t short_blob[2] = {0x40, 0x00};
    sc1233_frame frame;
    sc1233_parse_distance_frame(short_blob, sizeof(short_blob),
                                SC1233_DEFAULT_PEAK_MIN, &frame);
    CHECK(frame.person == 0);
    CHECK(frame.valid_slots == 0);
}

static void test_parse_raw_extra(void) {
    uint8_t blob[SC1233_FIFO_FRAME_LEN];
    for (size_t i = 0; i < sizeof(blob); i++) {
        blob[i] = (uint8_t)i;
    }
    sc1233_frame frame;
    sc1233_parse_distance_frame(blob, sizeof(blob), SC1233_DEFAULT_PEAK_MIN,
                                &frame);
    /* Bytes 32..51 carry 10 raw u16 distances (offsets 32,34,...,50). */
    CHECK(frame.raw_extra_len == 10);
    CHECK(frame.raw_extra[0] == 0x2120); /* le u16 at 32 */
    CHECK(frame.raw_extra[9] == 0x3332); /* le u16 at 50 */
}

/* ------------------------------------------------------------------ */
/* Fake FT4222 API — drives the transport layer without hardware.     */
/* ------------------------------------------------------------------ */

#define MAX_FAKE_WRITES 512
#define MAX_FAKE_EXCHANGES 256

static struct {
    uint8_t buf[64];
    uint16_t len;
} g_writes[MAX_FAKE_WRITES];
static size_t g_writes_len = 0;

static struct {
    uint8_t in[64];
    uint16_t in_len;
} g_exchanges[MAX_FAKE_EXCHANGES];
static size_t g_exchanges_len = 0;

static int g_gpio_calls[16][2];
static size_t g_gpio_calls_len = 0;

static uint32_t fake_reg_value(uint32_t addr) {
    for (size_t i = 0; i < SC1233_NUM_DIST_REGS; i++) {
        if (sc1233_dist_regs[i] == addr) {
            return 0xAABBCC00u + (uint32_t)i;
        }
    }
    if (addr == 0xF6) {
        return 0x00000310u;
    }
    if (addr == 0xCC) {
        return 0xCCFD10A7u;
    }
    if (addr == SC1233_STATUS_REG) {
        return 0x00000000u;
    }
    return 0;
}

static ft_status fake_single_write(void *h, uint8_t *buf, uint16_t size,
                                   uint16_t *transferred, ft_bool is_end) {
    (void)h;
    (void)is_end;
    if (g_writes_len < MAX_FAKE_WRITES && size <= sizeof(g_writes[0].buf)) {
        memcpy(g_writes[g_writes_len].buf, buf, size);
        g_writes[g_writes_len].len = size;
        g_writes_len++;
    }
    *transferred = size;
    return FT_OK;
}

static int g_busy_status = 0;

static ft_status fake_single_readwrite(void *h, uint8_t *rbuf, uint8_t *wbuf,
                                       uint16_t size, uint16_t *transferred,
                                       ft_bool is_end) {
    (void)h;
    (void)is_end;
    if (g_exchanges_len < MAX_FAKE_EXCHANGES && size <= sizeof(g_exchanges[0].in)) {
        memcpy(g_exchanges[g_exchanges_len].in, wbuf, size);
        g_exchanges[g_exchanges_len].in_len = size;
        g_exchanges_len++;
    }
    if (size == 3) {
        /* Direct rs_start status read: whole buffer replaced. */
        rbuf[0] = rbuf[1] = 0x00;
        rbuf[2] = (uint8_t)(g_busy_status ? 0x01 : 0x00);
    } else {
        /* spi_exchange framing: [tx][pad 1][rx rx_len]; respond big-endian
         * into the tail window, like the chip does. */
        uint32_t addr = ((uint32_t)wbuf[1] << 16) | ((uint32_t)wbuf[2] << 8) |
                        wbuf[3];
        uint32_t value = fake_reg_value(addr);
        if (addr == SC1233_STATUS_REG) {
            rbuf[size - 1] = (uint8_t)value;
        } else {
            rbuf[size - 4] = (uint8_t)((value >> 24) & 0xFF);
            rbuf[size - 3] = (uint8_t)((value >> 16) & 0xFF);
            rbuf[size - 2] = (uint8_t)((value >> 8) & 0xFF);
            rbuf[size - 1] = (uint8_t)(value & 0xFF);
        }
    }
    *transferred = size;
    return FT_OK;
}

static ft_status fake_gpio_write(void *h, uint32_t port, ft_bool value) {
    (void)h;
    if (g_gpio_calls_len < 16) {
        g_gpio_calls[g_gpio_calls_len][0] = (int)port;
        g_gpio_calls[g_gpio_calls_len][1] = value ? 1 : 0;
        g_gpio_calls_len++;
    }
    return FT_OK;
}

static struct sc1233_ft_api fake_ft = {
    .spimaster_single_write = fake_single_write,
    .spimaster_single_readwrite = fake_single_readwrite,
    .gpio_write = fake_gpio_write,
};

static void fake_reset(void) {
    g_writes_len = 0;
    g_exchanges_len = 0;
    g_gpio_calls_len = 0;
    sc1233_ft = &fake_ft;
}

static int fake_wrote(const uint8_t *bytes, size_t len) {
    for (size_t i = 0; i < g_writes_len; i++) {
        if (g_writes[i].len == len &&
            memcmp(g_writes[i].buf, bytes, len) == 0) {
            return 1;
        }
    }
    return 0;
}

/* ------------------------------------------------------------------ */
/* Transport-layer tests (fake FT4222)                                */
/* ------------------------------------------------------------------ */

static void test_read_distance_regs_offline(void) {
    fake_reset();
    sc1233_spi spi = {(void *)0x1};
    uint8_t out[SC1233_FIFO_FRAME_LEN];
    char err[256];
    CHECK(sc1233_read_distance_regs(&spi, out, err, sizeof(err)) == 0);
    CHECK(g_exchanges_len == SC1233_NUM_DIST_REGS);
    /* Brackets: 0x15 opens, 0x14 closes. */
    static const uint8_t open = 0x15;
    static const uint8_t close = 0x14;
    CHECK(g_writes_len == 2);
    CHECK(g_writes[0].len == 1 && g_writes[0].buf[0] == open);
    CHECK(g_writes[1].len == 1 && g_writes[1].buf[0] == close);
    /* Each 4-byte chip reply is big-endian and reversed (read_reg
     * 0x12510 byte-swap), concatenated in DIST_REGS order. */
    uint8_t expect[SC1233_FIFO_FRAME_LEN];
    size_t off = 0;
    for (size_t i = 0; i < SC1233_NUM_DIST_REGS; i++) {
        uint32_t v = 0xAABBCC00u + (uint32_t)i;
        for (int j = 0; j < 4; j++) {
            expect[off++] = (uint8_t)((v >> (8 * j)) & 0xFF);
        }
    }
    CHECK(memcmp(out, expect, sizeof(expect)) == 0);
}

static void test_chipboot_offline(void) {
    fake_reset();
    sc1233_spi spi = {(void *)0x1};
    sc1233_gpio gpio = {(void *)0x2};
    sc1233_recipe recipe = {"p1_p0", 0.0};
    sc1233_boot_result boot;
    char err[256];
    CHECK(sc1233_chipboot(&spi, &gpio, &recipe, 0.0, &boot, err,
                          sizeof(err)) == 0);
    CHECK(boot.ok == 1);
    CHECK(strcmp(boot.chip_status, "id_0x03") == 0);
    CHECK(boot.chip_id_byte == 0x03);
    static const uint8_t expect_f6[4] = {0x00, 0x00, 0x03, 0x10};
    CHECK(boot.f6_len == 4 && memcmp(boot.f6, expect_f6, 4) == 0);
    /* p1_p0: GPIO1 first, then GPIO0 — both driven high. */
    CHECK(g_gpio_calls_len == 2);
    CHECK(g_gpio_calls[0][0] == 1 && g_gpio_calls[0][1] == 1);
    CHECK(g_gpio_calls[1][0] == 0 && g_gpio_calls[1][1] == 1);
    static const uint8_t ab = 0xAB;
    CHECK(fake_wrote(&ab, 1));
    uint8_t w[8];
    sc1233_pack_write(0xBE, 1, w);
    CHECK(fake_wrote(w, 8));
    sc1233_pack_write(0x9B, 0x1FFC44, w);
    CHECK(fake_wrote(w, 8));
    sc1233_pack_write(0x40, 0, w);
    CHECK(fake_wrote(w, 8)); /* id_0x03 follow-up */
}

static void test_setup_seq_offline(void) {
    fake_reset();
    char err[256];
    sc1233_assets assets;
    CHECK(sc1233_assets_load("assets", &assets, err, sizeof(err)) == 0);
    sc1233_spi spi = {(void *)0x1};
    sc1233_seq_result seq;
    CHECK(sc1233_setup_seq(&spi, &assets, &seq, err, sizeof(err)) == 0);
    CHECK(seq.ok == 1);
    CHECK(seq.fail == NULL);
    CHECK(seq.writes == 54);
    CHECK(seq.crc20000_ok && seq.crc20000_got == 0xCCFD);
    CHECK(seq.crc30000_ok && seq.crc30000_got == 0x10A7);
    /* Trailer: 0x9B/0x1FFC77 then 0xAB, 0xBF=1, 0xAB. */
    uint8_t w[8];
    sc1233_pack_write(0x9B, 0x1FFC77, w);
    CHECK(fake_wrote(w, 8));
    static const uint8_t ab = 0xAB;
    CHECK(fake_wrote(&ab, 1));
    sc1233_pack_write(0xBF, 1, w);
    CHECK(fake_wrote(w, 8));
    /* 2 CRC exchanges + 0 table writes to the chip in the fake. */
    CHECK(g_exchanges_len == 2);
    sc1233_assets_free(&assets);
}

static void test_rs_start_offline(void) {
    fake_reset();
    sc1233_spi spi = {(void *)0x1};
    sc1233_start_result start;
    char err[256];
    CHECK(sc1233_rs_start_kick(&spi, &start, err, sizeof(err)) == 0);
    CHECK(start.ok == 1);
    CHECK(start.fail == NULL);
    CHECK(start.status_05_len == 3);
    static const uint8_t expect_status[3] = {0x00, 0x00, 0x00};
    CHECK(memcmp(start.status_05, expect_status, 3) == 0);
    uint8_t w[8];
    sc1233_pack_write(0xB0, 0x9F0, w);
    CHECK(fake_wrote(w, 8));
    sc1233_pack_write(0xB0, 0, w);
    CHECK(fake_wrote(w, 8));
    sc1233_pack_write(0x9B, 0x101FFC77, w);
    CHECK(fake_wrote(w, 8));
    static const uint8_t b9 = 0xB9, b11 = 0x11, b13 = 0x13;
    CHECK(fake_wrote(&b9, 1));
    CHECK(fake_wrote(&b11, 1));
    CHECK(fake_wrote(&b13, 1));
}

static void test_rs_start_busy_offline(void) {
    fake_reset();
    sc1233_spi spi = {(void *)0x1};
    sc1233_start_result start;
    char err[256];
    /* st bit 0 set on the direct status read -> status_busy, no kicks. */
    g_busy_status = 1;
    int rc = sc1233_rs_start_kick(&spi, &start, err, sizeof(err));
    g_busy_status = 0;
    CHECK(rc == 0);
    CHECK(start.ok == 0);
    CHECK(start.fail != NULL && strcmp(start.fail, "status_busy") == 0);
    CHECK(start.status_05_len == 3 && start.status_05[2] == 0x01);
}

int main(void) {
    test_host_recipe();
    test_pack_layouts();
    test_crc();
    test_assets();
    test_parse_person_vs_empty();
    test_parse_log10_scaling();
    test_parse_clamp();
    test_parse_best_first_max_peak();
    test_parse_short_blob_empty();
    test_parse_raw_extra();
    test_read_distance_regs_offline();
    test_chipboot_offline();
    test_setup_seq_offline();
    test_rs_start_offline();
    test_rs_start_busy_offline();

    if (g_failures != 0) {
        printf("%d test(s) FAILED\n", g_failures);
        return 1;
    }
    printf("all tests passed\n");
    return 0;
}
