/*
 * sc1233.h — userspace FT4222/SC1233 presence-radar transport.
 *
 * C port of the DTENMotion.exe RE findings (chipboot, setup_seq, rs_start,
 * DETOUT P3 trigger, 13-reg distance window, 52-byte parse frame) that were
 * previously implemented in display_agent/sc1233_radar.py. Transport only:
 * no presence policy, no panel, no blank/wake decisions.
 *
 * Conventions:
 *   - functions returning int: 0 = success, -1 = failure (err filled when
 *     an err buffer is provided)
 *   - bool-like functions return 1/0
 *   - handles (sc1233_spi/sc1233_gpio) are opaque; open with the *_open_*
 *     functions, release with sc1233_close_quiet
 */
#ifndef SC1233_H
#define SC1233_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ------------------------------------------------------------------ */
/* Protocol constants (DTENMotion.rs24g RE)                           */
/* ------------------------------------------------------------------ */

#define SC1233_FIFO_FRAME_ADDR 0x010000u
#define SC1233_FIFO_FRAME_LEN 52u
#define SC1233_STATUS_REG 0x0Fu
#define SC1233_NUM_DIST_REGS 13u
#define SC1233_INVALID_DISTANCE 0x7FFFu
#define SC1233_DIST_CLAMP 0x15E0u      /* 5600 chip units; above = far/none */
#define SC1233_PEAK_LOG10_SCALE 10.0   /* xmm6 const at rdata 0xb63f0 */
#define SC1233_DEFAULT_PEAK_MIN 15

/* rs_get_distance (0xe150) register list: dists from 0x1BC/0x1BD/0x1BE
 * halves, peaks from 0x19B-0x19F, 0x1A0-0x1A4 raw telemetry. */
extern const uint16_t sc1233_dist_regs[SC1233_NUM_DIST_REGS];

/* Frame byte offset of distance slot j (out slot order 0..4) — 0xdfd0. */
extern const uint8_t sc1233_slot_byte_offsets[5];
#define SC1233_PEAK_OFFSET 12u

/* ------------------------------------------------------------------ */
/* Recipes (host_recipe)                                              */
/* ------------------------------------------------------------------ */

typedef struct {
    const char *order;  /* "p0_p1" (BOARD_B) or "p1_p0" (default) */
    double ab_ms;       /* 20.0 (BOARD_B) or 5.0 (default) */
} sc1233_recipe;

sc1233_recipe sc1233_host_recipe(const char *room_name);

/* ------------------------------------------------------------------ */
/* CRC (DTENMotion 0xe410: CRC-16/CCITT-FALSE)                        */
/* ------------------------------------------------------------------ */

uint16_t sc1233_crc16_ccitt_false(const uint8_t *data, size_t len,
                                  uint16_t init);
uint16_t sc1233_window_crc(uint16_t addr, const uint8_t *payload,
                           size_t payload_len);

/* ------------------------------------------------------------------ */
/* SPI framing (rs_write_reg 0x12460 / bulk 0x12960 / read 0x10950)   */
/* ------------------------------------------------------------------ */

int sc1233_pack_write(uint32_t addr, uint32_t value, uint8_t out[8]);
int sc1233_pack_read(uint32_t addr, uint8_t out[4]);
/* Returns required buffer size; on out != NULL writes the 4+len frame. */
size_t sc1233_pack_bulk(uint32_t addr, const uint8_t *payload, size_t len,
                        uint8_t *out);

/* ------------------------------------------------------------------ */
/* A02 assets                                                         */
/* ------------------------------------------------------------------ */

#define SC1233_TABLE_LEN 54u
#define SC1233_FW_20000_LEN 0xB20u
#define SC1233_FW_30000_LEN 0x80u

typedef struct {
    uint16_t addrs[SC1233_TABLE_LEN];
    uint32_t vals[SC1233_TABLE_LEN];
    size_t table_len;
    uint8_t *fw_20000;
    size_t fw_20000_len;
    uint8_t *fw_30000;
    size_t fw_30000_len;
    uint16_t crc_20000;
    uint16_t crc_30000;
} sc1233_assets;

int sc1233_assets_load(const char *dir, sc1233_assets *out, char *err,
                       size_t err_len);
void sc1233_assets_free(sc1233_assets *a);

/* ------------------------------------------------------------------ */
/* FT4222 discovery / handles                                         */
/* ------------------------------------------------------------------ */

typedef struct sc1233_spi sc1233_spi;
typedef struct sc1233_gpio sc1233_gpio;

/* Lazily dlopens libft4222; idempotent. 0 = ok, -1 = error in err. */
int sc1233_ft4222_load(char *err, size_t err_len);

/* 1 when any "FT4222 A" interface is present (never throws). */
int sc1233_ft4222_present(void);

/* Fill locs[] with FT4222 A (want_a=1) or B (want_a=0) locations.
 * Returns -1 on error (err filled); *n receives the count (may exceed
 * max, callers size by the return of a first pass with locs=NULL). */
int sc1233_list_locations(int want_a, uint32_t *locs, size_t max,
                          size_t *n, char *err, size_t err_len);

sc1233_spi *sc1233_open_spi(uint32_t loc, char *err, size_t err_len);
sc1233_gpio *sc1233_open_gpio(uint32_t loc, char *err, size_t err_len);
void sc1233_close_quiet(sc1233_spi *spi, sc1233_gpio *gpio);

/* chipReset on every FT4222 A, then 1.5 s settle (mirrors heal_reset). */
void sc1233_heal_reset(void);

int sc1233_spi_write(sc1233_spi *spi, const uint8_t *data, size_t len,
                     char *err, size_t err_len);
/* rx receives rx_len bytes from the exchange tail (tx_len+1..+rx_len),
 * exactly like the Python spi_exchange. */
int sc1233_spi_exchange(sc1233_spi *spi, const uint8_t *tx, size_t tx_len,
                        uint8_t *rx, size_t rx_len, char *err, size_t err_len);
int sc1233_gpio_set(sc1233_gpio *gpio, uint8_t port, int high, char *err,
                    size_t err_len);
int sc1233_gpio_read(sc1233_gpio *gpio, uint8_t port, uint8_t *level,
                     char *err, size_t err_len);

/* ------------------------------------------------------------------ */
/* Bring-up: chipboot -> setup_seq -> rs_start_kick                   */
/* ------------------------------------------------------------------ */

typedef struct {
    int ok;
    uint8_t f6[4];
    size_t f6_len;
    int chip_id_byte;        /* rx[2], or -1 when the read was short */
    const char *chip_status; /* "id_0x03" | "id_0x02_ok" | "unexpected" */
} sc1233_boot_result;

int sc1233_chipboot(sc1233_spi *spi, sc1233_gpio *gpio,
                    const sc1233_recipe *recipe, double settle_ms,
                    sc1233_boot_result *out, char *err, size_t err_len);

typedef struct {
    int ok;
    size_t writes;
    uint16_t crc20000_got;
    uint16_t crc20000_expect;
    int crc20000_ok;
    uint16_t crc30000_got;
    uint16_t crc30000_expect;
    int crc30000_ok;
    const char *fail; /* NULL, "crc_20000", or "crc_30000" */
} sc1233_seq_result;

int sc1233_setup_seq(sc1233_spi *spi, const sc1233_assets *assets,
                     sc1233_seq_result *out, char *err, size_t err_len);

typedef struct {
    int ok;
    uint8_t status_05[3];
    size_t status_05_len;
    const char *fail; /* NULL or "status_busy" */
} sc1233_start_result;

int sc1233_rs_start_kick(sc1233_spi *spi, sc1233_start_result *out,
                         char *err, size_t err_len);

/* ------------------------------------------------------------------ */
/* DETOUT (GPIO P3) trigger + distance frame                          */
/* ------------------------------------------------------------------ */

/* 1 when the P3 rising trigger was armed; 0 otherwise (logs why). */
int sc1233_arm_detout_trigger(sc1233_gpio *gpio, uint8_t port);
/* 1 when the FT4222 trigger queue reports a rising edge on port. */
int sc1233_detout_trigger_rising(sc1233_gpio *gpio, uint8_t port);

/* 13-reg distance window inside 0x15/0x14 brackets (read_registers
 * 0x11f50 + read_reg 0x12510): big-endian reads, byte-swapped to host
 * order, concatenated into the 52-byte parse frame. */
int sc1233_read_distance_regs(sc1233_spi *spi, uint8_t out[SC1233_FIFO_FRAME_LEN],
                              char *err, size_t err_len);
/* FIFO read at 0x010000 — the read itself clears the DETOUT latch. */
int sc1233_read_fifo_frame(sc1233_spi *spi, uint8_t *out, size_t len,
                           char *err, size_t err_len);

typedef struct {
    int person;
    int valid_slots;
    uint16_t dists[5];
    uint8_t peaks[5];
    int best_slot; /* -1 when no valid slot */
    uint16_t distance;
    uint16_t peak;
    uint16_t raw_extra[10];
    size_t raw_extra_len;
} sc1233_frame;

void sc1233_parse_distance_frame(const uint8_t *blob, size_t len,
                                 int peak_min, sc1233_frame *out);

/* Nearest B location to a SPI location (spi+1, spi-1, else first). */
int sc1233_pick_gpio_loc(uint32_t spi_loc, const uint32_t *b_locs, size_t n);

#ifdef __cplusplus
}
#endif

#endif /* SC1233_H */
