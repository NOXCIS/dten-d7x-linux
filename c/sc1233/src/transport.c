/* SC1233 bring-up and frame transport — behavior-identical port of
 * display_agent/sc1233_radar.py (chipboot → setup_seq → rs_start_kick;
 * DETOUT P3 trigger; 13-reg distance window; FIFO latch clear). */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "sc1233_internal.h"

static void ms_sleep(double ms) {
    if (ms <= 0.0) {
        return;
    }
    struct timespec ts;
    ts.tv_sec = (time_t)(ms / 1000.0);
    ts.tv_nsec = (long)((ms - (double)ts.tv_sec * 1000.0) * 1e6);
    if (ts.tv_nsec >= 1000000000L) {
        ts.tv_sec += 1;
        ts.tv_nsec -= 1000000000L;
    }
    nanosleep(&ts, NULL);
}

int sc1233_chipboot(sc1233_spi *spi, sc1233_gpio *gpio,
                    const sc1233_recipe *recipe, double settle_ms,
                    sc1233_boot_result *out, char *err, size_t err_len) {
    memset(out, 0, sizeof(*out));
    out->chip_id_byte = -1;
    out->chip_status = "unexpected";

    uint8_t first, second;
    if (recipe != NULL && strcmp(recipe->order, "p0_p1") == 0) {
        first = 0;
        second = 1;
    } else {
        first = 1;
        second = 0;
    }
    double ab_ms = (recipe != NULL) ? recipe->ab_ms : 5.0;

    if (sc1233_gpio_set(gpio, first, 1, err, err_len) != 0) {
        return -1;
    }
    ms_sleep(settle_ms);
    if (sc1233_gpio_set(gpio, second, 1, err, err_len) != 0) {
        return -1;
    }
    uint8_t ab = 0xAB;
    if (sc1233_spi_write(spi, &ab, 1, err, err_len) != 0) {
        return -1;
    }
    ms_sleep(ab_ms);
    uint8_t be1[8];
    sc1233_pack_write(0xBE, 1, be1);
    if (sc1233_spi_write(spi, be1, sizeof(be1), err, err_len) != 0) {
        return -1;
    }
    ms_sleep(0.001);
    uint8_t g9b[8];
    sc1233_pack_write(0x9B, 0x1FFC44, g9b);
    if (sc1233_spi_write(spi, g9b, sizeof(g9b), err, err_len) != 0) {
        return -1;
    }
    uint8_t rd[4], rx[4];
    sc1233_pack_read(0xF6, rd);
    if (sc1233_spi_exchange(spi, rd, sizeof(rd), rx, sizeof(rx), err,
                            err_len) != 0) {
        return -1;
    }
    memcpy(out->f6, rx, sizeof(rx));
    out->f6_len = sizeof(rx);
    uint8_t mid = rx[2];
    out->chip_id_byte = mid;

    if (mid == 0x03) {
        uint8_t w40[8];
        sc1233_pack_write(0x40, 0, w40);
        if (sc1233_spi_write(spi, w40, sizeof(w40), err, err_len) != 0) {
            return -1;
        }
        out->ok = 1;
        out->chip_status = "id_0x03";
    } else if (mid == 0x02) {
        out->ok = 1;
        out->chip_status = "id_0x02_ok";
    } else {
        out->ok = 0;
        out->chip_status = "unexpected";
    }
    return 0;
}

int sc1233_setup_seq(sc1233_spi *spi, const sc1233_assets *assets,
                     sc1233_seq_result *out, char *err, size_t err_len) {
    memset(out, 0, sizeof(*out));
    out->crc20000_expect = assets->crc_20000;
    out->crc30000_expect = assets->crc_30000;
    out->writes = assets->table_len;

    uint8_t frame[8];
    for (size_t i = 0; i < assets->table_len; i++) {
        sc1233_pack_write(assets->addrs[i], assets->vals[i], frame);
        if (sc1233_spi_write(spi, frame, sizeof(frame), err, err_len) != 0) {
            return -1;
        }
    }
    ms_sleep(0.005);
    sc1233_pack_write(0xBF, 0, frame);
    if (sc1233_spi_write(spi, frame, sizeof(frame), err, err_len) != 0) {
        return -1;
    }
    sc1233_pack_write(0x9B, 0x1FFC44, frame);
    if (sc1233_spi_write(spi, frame, sizeof(frame), err, err_len) != 0) {
        return -1;
    }

    uint8_t *bulk = (uint8_t *)malloc(4 + assets->fw_20000_len);
    if (bulk == NULL) {
        sc1233_set_err(err, err_len, "out of memory");
        return -1;
    }
    sc1233_pack_bulk(0x20000, assets->fw_20000, assets->fw_20000_len, bulk);
    int rc = sc1233_spi_write(spi, bulk, 4 + assets->fw_20000_len, err,
                              err_len);
    free(bulk);
    if (rc != 0) {
        return -1;
    }
    uint8_t rd[4], rx[4];
    sc1233_pack_read(0xCC, rd);
    if (sc1233_spi_exchange(spi, rd, sizeof(rd), rx, sizeof(rx), err,
                            err_len) != 0) {
        return -1;
    }
    out->crc20000_got = (uint16_t)((rx[0] << 8) | rx[1]);
    out->crc20000_ok = (out->crc20000_got == out->crc20000_expect);
    if (!out->crc20000_ok) {
        out->fail = "crc_20000";
        return 0;
    }

    bulk = (uint8_t *)malloc(4 + assets->fw_30000_len);
    if (bulk == NULL) {
        sc1233_set_err(err, err_len, "out of memory");
        return -1;
    }
    sc1233_pack_bulk(0x30000, assets->fw_30000, assets->fw_30000_len, bulk);
    rc = sc1233_spi_write(spi, bulk, 4 + assets->fw_30000_len, err, err_len);
    free(bulk);
    if (rc != 0) {
        return -1;
    }
    sc1233_pack_read(0xCC, rd);
    if (sc1233_spi_exchange(spi, rd, sizeof(rd), rx, sizeof(rx), err,
                            err_len) != 0) {
        return -1;
    }
    out->crc30000_got = (uint16_t)((rx[2] << 8) | rx[3]);
    out->crc30000_ok = (out->crc30000_got == out->crc30000_expect);
    if (!out->crc30000_ok) {
        out->fail = "crc_30000";
        return 0;
    }

    sc1233_pack_write(0x9B, 0x1FFC77, frame);
    if (sc1233_spi_write(spi, frame, sizeof(frame), err, err_len) != 0) {
        return -1;
    }
    uint8_t ab = 0xAB;
    if (sc1233_spi_write(spi, &ab, 1, err, err_len) != 0) {
        return -1;
    }
    sc1233_pack_write(0xBF, 1, frame);
    if (sc1233_spi_write(spi, frame, sizeof(frame), err, err_len) != 0) {
        return -1;
    }
    if (sc1233_spi_write(spi, &ab, 1, err, err_len) != 0) {
        return -1;
    }
    out->ok = 1;
    return 0;
}

int sc1233_rs_start_kick(sc1233_spi *spi, sc1233_start_result *out,
                         char *err, size_t err_len) {
    memset(out, 0, sizeof(*out));
    uint8_t ab = 0xAB;
    if (sc1233_spi_write(spi, &ab, 1, err, err_len) != 0) {
        return -1;
    }
    ms_sleep(0.005);
    uint8_t b0a[8];
    sc1233_pack_write(0xB0, 0x9F0, b0a);
    if (sc1233_spi_write(spi, b0a, sizeof(b0a), err, err_len) != 0) {
        return -1;
    }
    uint8_t b0b[8];
    sc1233_pack_write(0xB0, 0, b0b);
    if (sc1233_spi_write(spi, b0b, sizeof(b0b), err, err_len) != 0) {
        return -1;
    }
    /* Python: raw = SingleReadWrite(b"\x05" + b"\x00\x00"); st = raw[-1]. */
    uint8_t buf[3] = {0x05, 0x00, 0x00};
    uint16_t transferred = 0;
    ft_status st = sc1233_ft->spimaster_single_readwrite(
        spi->ft, buf, buf, sizeof(buf), &transferred, 1);
    if (st != FT_OK || transferred != sizeof(buf)) {
        sc1233_set_err(err, err_len,
                       "rs_start status read failed: status=%u got=%u",
                       (unsigned)st, (unsigned)transferred);
        return -1;
    }
    memcpy(out->status_05, buf, sizeof(buf));
    out->status_05_len = sizeof(buf);
    if (buf[2] & 1) {
        out->ok = 0;
        out->fail = "status_busy";
        return 0;
    }
    uint8_t g9b[8];
    sc1233_pack_write(0x9B, 0x101FFC77, g9b);
    if (sc1233_spi_write(spi, g9b, sizeof(g9b), err, err_len) != 0) {
        return -1;
    }
    const uint8_t kicks[3] = {0xB9, 0x11, 0x13};
    for (size_t i = 0; i < 3; i++) {
        if (sc1233_spi_write(spi, &kicks[i], 1, err, err_len) != 0) {
            return -1;
        }
    }
    out->ok = 1;
    return 0;
}

int sc1233_arm_detout_trigger(sc1233_gpio *gpio, uint8_t port) {
    uint16_t pending = 0;
    ft_status st = sc1233_ft->gpio_get_trigger_status(gpio->ft, port,
                                                      &pending);
    if (st != FT_OK) {
        fprintf(stderr, "SC1233: arm DETOUT trigger: GetTriggerStatus status=%u\n",
                (unsigned)st);
        return 0;
    }
    if (pending != 0) {
        uint32_t *events =
            (uint32_t *)calloc((size_t)pending ? (size_t)pending : 1,
                               sizeof(uint32_t));
        if (events == NULL) {
            fprintf(stderr, "SC1233: arm DETOUT trigger: out of memory\n");
            return 0;
        }
        uint16_t read = 0;
        st = sc1233_ft->gpio_read_trigger_queue(gpio->ft, port, events,
                                                pending, &read);
        free(events);
        if (st != FT_OK) {
            fprintf(stderr,
                    "SC1233: arm DETOUT trigger: ReadTriggerQueue status=%u\n",
                    (unsigned)st);
            return 0;
        }
    }
    st = sc1233_ft->gpio_set_input_trigger(gpio->ft, port,
                                           GPIO_TRIGGER_RISING);
    if (st != FT_OK) {
        fprintf(stderr,
                "SC1233: arm DETOUT trigger: SetInputTrigger status=%u\n",
                (unsigned)st);
        return 0;
    }
    return 1;
}

int sc1233_detout_trigger_rising(sc1233_gpio *gpio, uint8_t port) {
    uint16_t pending = 0;
    ft_status st = sc1233_ft->gpio_get_trigger_status(gpio->ft, port,
                                                      &pending);
    if (st != FT_OK) {
        return 0;
    }
    if (pending == 0) {
        return 0;
    }
    uint32_t *events =
        (uint32_t *)calloc((size_t)pending ? (size_t)pending : 1,
                           sizeof(uint32_t));
    if (events == NULL) {
        return 0;
    }
    uint16_t read = 0;
    st = sc1233_ft->gpio_read_trigger_queue(gpio->ft, port, events, pending,
                                            &read);
    int rising = 0;
    if (st == FT_OK) {
        for (uint16_t i = 0; i < read; i++) {
            if (events[i] == GPIO_TRIGGER_RISING) {
                rising = 1;
                break;
            }
        }
    }
    free(events);
    return rising;
}

int sc1233_read_distance_regs(sc1233_spi *spi,
                              uint8_t out[SC1233_FIFO_FRAME_LEN], char *err,
                              size_t err_len) {
    uint8_t open = 0x15;
    if (sc1233_spi_write(spi, &open, 1, err, err_len) != 0) {
        return -1;
    }
    size_t off = 0;
    for (size_t i = 0; i < SC1233_NUM_DIST_REGS; i++) {
        uint8_t rd[4], rx[4];
        sc1233_pack_read(sc1233_dist_regs[i], rd);
        if (sc1233_spi_exchange(spi, rd, sizeof(rd), rx, sizeof(rx), err,
                                err_len) != 0) {
            (void)sc1233_spi_write(spi, (const uint8_t *)"\x14", 1, NULL, 0);
            return -1;
        }
        /* Chip delivers big-endian; read_reg (0x12510) byte-swaps to host
         * order, so each 4-byte read is reversed before concatenation. */
        for (int j = 3; j >= 0 && off < SC1233_FIFO_FRAME_LEN; j--) {
            out[off++] = rx[j];
        }
    }
    uint8_t close = 0x14;
    if (sc1233_spi_write(spi, &close, 1, err, err_len) != 0) {
        return -1;
    }
    return 0;
}

int sc1233_read_fifo_frame(sc1233_spi *spi, uint8_t *out, size_t len,
                           char *err, size_t err_len) {
    uint8_t rd[4];
    sc1233_pack_read(SC1233_FIFO_FRAME_ADDR, rd);
    return sc1233_spi_exchange(spi, rd, sizeof(rd), out, len, err, err_len);
}

int sc1233_pick_gpio_loc(uint32_t spi_loc, const uint32_t *b_locs, size_t n) {
    for (size_t i = 0; i < n; i++) {
        if (b_locs[i] == spi_loc + 1 || b_locs[i] == spi_loc - 1) {
            return (int)b_locs[i];
        }
    }
    return (n > 0) ? (int)b_locs[0] : -1;
}
