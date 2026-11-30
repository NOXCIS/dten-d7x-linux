/* A02 asset loading — mirror of the Python load_assets():
 *   A02_addrs.bin: 54 x u16 LE (108 B)
 *   A02_vals.bin:  54 x u32 LE (216 B)
 *   A02_fw_20000.bin: exactly 0xB20 B
 *   A02_fw_30000.bin: exactly 0x80 B
 *   crc_20000 = window_crc(0x20000, fw), crc_30000 = window_crc(0x30000, extra)
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "sc1233.h"

static int read_file(const char *dir, const char *name, uint8_t **out,
                     size_t *out_len, char *err, size_t err_len) {
    char path[1024];
    if (snprintf(path, sizeof(path), "%s/%s", dir, name) >= (int)sizeof(path)) {
        snprintf(err, err_len, "asset path too long: %s/%s", dir, name);
        return -1;
    }
    FILE *f = fopen(path, "rb");
    if (f == NULL) {
        snprintf(err, err_len, "cannot open asset %s", path);
        return -1;
    }
    if (fseek(f, 0, SEEK_END) != 0) {
        snprintf(err, err_len, "cannot seek asset %s", path);
        fclose(f);
        return -1;
    }
    long size = ftell(f);
    if (size < 0) {
        snprintf(err, err_len, "cannot size asset %s", path);
        fclose(f);
        return -1;
    }
    rewind(f);
    uint8_t *buf = (uint8_t *)malloc((size_t)size ? (size_t)size : 1);
    if (buf == NULL) {
        snprintf(err, err_len, "out of memory reading %s", path);
        fclose(f);
        return -1;
    }
    size_t got = fread(buf, 1, (size_t)size, f);
    fclose(f);
    if (got != (size_t)size) {
        free(buf);
        snprintf(err, err_len, "short read on asset %s", path);
        return -1;
    }
    *out = buf;
    *out_len = (size_t)size;
    return 0;
}

static uint16_t le_u16_at(const uint8_t *b, size_t i) {
    return (uint16_t)(b[i] | ((uint16_t)b[i + 1] << 8));
}

static uint32_t le_u32_at(const uint8_t *b, size_t i) {
    return (uint32_t)b[i] | ((uint32_t)b[i + 1] << 8) |
           ((uint32_t)b[i + 2] << 16) | ((uint32_t)b[i + 3] << 24);
}

int sc1233_assets_load(const char *dir, sc1233_assets *out, char *err,
                       size_t err_len) {
    uint8_t *addrs = NULL, *vals = NULL;
    size_t addrs_len = 0, vals_len = 0;

    memset(out, 0, sizeof(*out));

    if (read_file(dir, "A02_addrs.bin", &addrs, &addrs_len, err, err_len) != 0 ||
        read_file(dir, "A02_vals.bin", &vals, &vals_len, err, err_len) != 0) {
        free(addrs);
        free(vals);
        return -1;
    }
    if (addrs_len != SC1233_TABLE_LEN * 2 || vals_len != SC1233_TABLE_LEN * 4) {
        free(addrs);
        free(vals);
        snprintf(err, err_len, "unexpected A02 table sizes under %s", dir);
        return -1;
    }
    for (size_t i = 0; i < SC1233_TABLE_LEN; i++) {
        out->addrs[i] = le_u16_at(addrs, i * 2);
        out->vals[i] = le_u32_at(vals, i * 4);
    }
    out->table_len = SC1233_TABLE_LEN;
    free(addrs);
    free(vals);

    if (read_file(dir, "A02_fw_20000.bin", &out->fw_20000, &out->fw_20000_len,
                  err, err_len) != 0 ||
        read_file(dir, "A02_fw_30000.bin", &out->fw_30000, &out->fw_30000_len,
                  err, err_len) != 0) {
        sc1233_assets_free(out);
        return -1;
    }
    if (out->fw_20000_len != SC1233_FW_20000_LEN ||
        out->fw_30000_len != SC1233_FW_30000_LEN) {
        sc1233_assets_free(out);
        snprintf(err, err_len, "unexpected SC1233 FW sizes under %s", dir);
        return -1;
    }
    out->crc_20000 = sc1233_window_crc((uint16_t)(0x20000 & 0xFFFF),
                                       out->fw_20000, out->fw_20000_len);
    out->crc_30000 = sc1233_window_crc((uint16_t)(0x30000 & 0xFFFF),
                                       out->fw_30000, out->fw_30000_len);
    return 0;
}

void sc1233_assets_free(sc1233_assets *a) {
    free(a->fw_20000);
    free(a->fw_30000);
    a->fw_20000 = NULL;
    a->fw_30000 = NULL;
}
