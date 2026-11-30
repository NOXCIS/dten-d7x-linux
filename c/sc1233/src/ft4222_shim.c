/* libft4222 access via dlopen — no link-time dependency, so the core
 * library and unit tests build on machines without FTDI hardware, and
 * runtime failures are explicit ("libft4222.so not found") instead of
 * loader crashes.
 *
 * The FTDI libft4222.so for Linux bundles the libftd2xx symbols it needs
 * (verified with nm on the 1.13.0 wheel), so a single dlopen suffices.
 */

#include <dlfcn.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "sc1233_internal.h"

struct sc1233_ft_api *sc1233_ft = NULL;

void sc1233_set_err(char *err, size_t err_len, const char *fmt, ...) {
    if (err == NULL || err_len == 0) {
        return;
    }
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(err, err_len, fmt, ap);
    va_end(ap);
}

static void *dl_handle = NULL;

static const char *search_paths[] = {
    /* env SC1233_LIBFT4222 is prepended dynamically first */
    "libft4222.so",
    "/usr/local/lib/libft4222.so",
    "/usr/lib/libft4222.so",
    /* agent venv / pip locations on fleet displays */
    "/usr/local/venv/lib/python3.13/site-packages/ft4222/libft4222.so",
    "/usr/local/venv/lib/python3.12/site-packages/ft4222/libft4222.so",
    "/usr/local/venv/lib/python3.11/site-packages/ft4222/libft4222.so",
    "/usr/local/venv/lib/python3.10/site-packages/ft4222/libft4222.so",
    "/usr/local/lib/python3.13/dist-packages/ft4222/libft4222.so",
    "/usr/local/lib/python3.12/dist-packages/ft4222/libft4222.so",
    "/usr/local/lib/python3.11/dist-packages/ft4222/libft4222.so",
    "/usr/lib/python3/dist-packages/ft4222/libft4222.so",
};

#define BIND(api, field, name)                                          \
    do {                                                                \
        *(void **)(&(api)->field) = dlsym(h, name);                     \
        if ((api)->field == NULL) {                                     \
            snprintf(err, err_len, "libft4222: missing symbol %s", name); \
            dlclose(h);                                                 \
            free(api);                                                  \
            return -1;                                                  \
        }                                                               \
    } while (0)

int sc1233_ft4222_load(char *err, size_t err_len) {
    if (sc1233_ft != NULL) {
        return 0;
    }
    const char *env = getenv("SC1233_LIBFT4222");
    void *h = NULL;
    if (env != NULL && env[0] != '\0') {
        h = dlopen(env, RTLD_NOW | RTLD_LOCAL);
    }
    for (size_t i = 0; h == NULL && i < sizeof(search_paths) / sizeof(search_paths[0]); i++) {
        h = dlopen(search_paths[i], RTLD_NOW | RTLD_LOCAL);
    }
    if (h == NULL) {
        const char *why = dlerror();
        sc1233_set_err(err, err_len,
                       "libft4222.so not found (tried env SC1233_LIBFT4222, "
                       "libft4222.so, /usr/local/lib, agent venv paths): %s",
                       why ? why : "no detail");
        return -1;
    }

    struct sc1233_ft_api *api = (struct sc1233_ft_api *)calloc(1, sizeof(*api));
    if (api == NULL) {
        dlclose(h);
        sc1233_set_err(err, err_len, "out of memory binding libft4222");
        return -1;
    }

    BIND(api, create_device_info_list, "FT_CreateDeviceInfoList");
    BIND(api, get_device_info_detail, "FT_GetDeviceInfoDetail");
    BIND(api, open_ex, "FT_OpenEx");
    BIND(api, close, "FT_Close");
    BIND(api, set_timeouts, "FT_SetTimeouts");
    BIND(api, set_clock, "FT4222_SetClock");
    BIND(api, set_suspend_out, "FT4222_SetSuspendOut");
    BIND(api, set_wakeup_interrupt, "FT4222_SetWakeUpInterrupt");
    BIND(api, chip_reset, "FT4222_ChipReset");
    BIND(api, spimaster_init, "FT4222_SPIMaster_Init");
    BIND(api, spimaster_set_lines, "FT4222_SPIMaster_SetLines");
    BIND(api, spimaster_single_write, "FT4222_SPIMaster_SingleWrite");
    BIND(api, spimaster_single_readwrite, "FT4222_SPIMaster_SingleReadWrite");
    BIND(api, spi_set_driving_strength, "FT4222_SPI_SetDrivingStrength");
    BIND(api, gpio_init, "FT4222_GPIO_Init");
    BIND(api, gpio_read, "FT4222_GPIO_Read");
    BIND(api, gpio_write, "FT4222_GPIO_Write");
    BIND(api, gpio_set_input_trigger, "FT4222_GPIO_SetInputTrigger");
    BIND(api, gpio_get_trigger_status, "FT4222_GPIO_GetTriggerStatus");
    BIND(api, gpio_read_trigger_queue, "FT4222_GPIO_ReadTriggerQueue");

    dl_handle = h;
    sc1233_ft = api;
    return 0;
}

static int ensure_loaded(char *err, size_t err_len) {
    return sc1233_ft != NULL ? 0 : sc1233_ft4222_load(err, err_len);
}

/* FT_OpenEx with FT_OPEN_BY_LOCATION — the ft4222 package casts the
 * location VALUE to the pointer arg (openByLocation). */
static int open_by_location(uint32_t loc, void **out_handle, char *err,
                            size_t err_len) {
    if (ensure_loaded(err, err_len) != 0) {
        return -1;
    }
    void *h = NULL;
    ft_status st = sc1233_ft->open_ex((void *)(uintptr_t)loc,
                                      FT_OPEN_BY_LOCATION, &h);
    if (st != FT_OK || h == NULL) {
        sc1233_set_err(err, err_len, "FT_OpenEx(loc=%u) status=%u", loc,
                       (unsigned)st);
        return -1;
    }
    *out_handle = h;
    return 0;
}

int sc1233_list_locations(int want_a, uint32_t *locs, size_t max, size_t *n,
                          char *err, size_t err_len) {
    if (ensure_loaded(err, err_len) != 0) {
        return -1;
    }
    uint32_t num_devs = 0;
    ft_status st = sc1233_ft->create_device_info_list(&num_devs);
    if (st != FT_OK) {
        sc1233_set_err(err, err_len, "FT_CreateDeviceInfoList status=%u",
                       (unsigned)st);
        return -1;
    }
    size_t count = 0;
    for (uint32_t i = 0; i < num_devs; i++) {
        uint32_t flags = 0, type = 0, id = 0, loc = 0;
        char serial[64] = {0};
        char desc[64] = {0};
        void *h = NULL;
        st = sc1233_ft->get_device_info_detail(i, &flags, &type, &id, &loc,
                                               serial, desc, &h);
        if (st != FT_OK) {
            continue;
        }
        const char *want = want_a ? "FT4222 A" : "FT4222 B";
        if (strncmp(desc, want, strlen(want)) != 0) {
            continue;
        }
        if (locs != NULL && count < max) {
            locs[count] = loc;
        }
        count++;
    }
    if (n != NULL) {
        *n = count;
    }
    return 0;
}

int sc1233_ft4222_present(void) {
    char err[256];
    size_t n = 0;
    if (sc1233_list_locations(1, NULL, 0, &n, err, sizeof(err)) != 0) {
        return 0;
    }
    return n > 0;
}

sc1233_spi *sc1233_open_spi(uint32_t loc, char *err, size_t err_len) {
    sc1233_spi *spi = (sc1233_spi *)calloc(1, sizeof(*spi));
    if (spi == NULL) {
        sc1233_set_err(err, err_len, "out of memory");
        return NULL;
    }
    if (open_by_location(loc, &spi->ft, err, err_len) != 0) {
        free(spi);
        return NULL;
    }
    sc1233_ft->set_timeouts(spi->ft, 5000, 5000);
    /* CLK_60 best-effort, exactly like the Python open_spi. */
    (void)sc1233_ft->set_clock(spi->ft, SYS_CLK_60);
    ft_status st = sc1233_ft->spimaster_init(
        spi->ft, SPI_IO_SINGLE, CLK_DIV_2, CLK_IDLE_LOW, CLK_LEADING,
        (uint8_t)SPI_SS0);
    if (st != FT_OK) {
        sc1233_set_err(err, err_len, "FT4222_SPIMaster_Init status=%u",
                       (unsigned)st);
        sc1233_ft->close(spi->ft);
        free(spi);
        return NULL;
    }
    (void)sc1233_ft->spimaster_set_lines(spi->ft, SPI_IO_SINGLE);
    st = sc1233_ft->spi_set_driving_strength(spi->ft, DS_12MA, DS_12MA,
                                             DS_12MA);
    if (st != FT_OK) {
        sc1233_set_err(err, err_len, "FT4222_SPI_SetDrivingStrength status=%u",
                       (unsigned)st);
        sc1233_ft->close(spi->ft);
        free(spi);
        return NULL;
    }
    return spi;
}

sc1233_gpio *sc1233_open_gpio(uint32_t loc, char *err, size_t err_len) {
    sc1233_gpio *gpio = (sc1233_gpio *)calloc(1, sizeof(*gpio));
    if (gpio == NULL) {
        sc1233_set_err(err, err_len, "out of memory");
        return NULL;
    }
    if (open_by_location(loc, &gpio->ft, err, err_len) != 0) {
        free(gpio);
        return NULL;
    }
    sc1233_ft->set_timeouts(gpio->ft, 2000, 2000);
    /* Best-effort, exactly like the Python open_gpio. */
    (void)sc1233_ft->set_suspend_out(gpio->ft, 0);
    (void)sc1233_ft->set_wakeup_interrupt(gpio->ft, 0);
    uint32_t dirs[4] = {GPIO_OUTPUT, GPIO_OUTPUT, GPIO_INPUT, GPIO_INPUT};
    ft_status st = sc1233_ft->gpio_init(gpio->ft, dirs);
    if (st != FT_OK) {
        sc1233_set_err(err, err_len, "FT4222_GPIO_Init status=%u",
                       (unsigned)st);
        sc1233_ft->close(gpio->ft);
        free(gpio);
        return NULL;
    }
    return gpio;
}

void sc1233_close_quiet(sc1233_spi *spi, sc1233_gpio *gpio) {
    if (sc1233_ft == NULL) {
        free(spi);
        free(gpio);
        return;
    }
    if (spi != NULL) {
        if (spi->ft != NULL) {
            sc1233_ft->close(spi->ft);
        }
        free(spi);
    }
    if (gpio != NULL) {
        if (gpio->ft != NULL) {
            sc1233_ft->close(gpio->ft);
        }
        free(gpio);
    }
}

int sc1233_spi_write(sc1233_spi *spi, const uint8_t *data, size_t len,
                     char *err, size_t err_len) {
    if (spi == NULL || spi->ft == NULL || (data == NULL && len != 0)) {
        sc1233_set_err(err, err_len, "invalid SPI handle");
        return -1;
    }
    uint16_t transferred = 0;
    ft_status st = sc1233_ft->spimaster_single_write(
        spi->ft, (uint8_t *)data, (uint16_t)len, &transferred, 1);
    if (st != FT_OK || transferred != len) {
        sc1233_set_err(err, err_len,
                       "FT4222_SPIMaster_SingleWrite status=%u sent=%u/%zu",
                       (unsigned)st, (unsigned)transferred, len);
        return -1;
    }
    return 0;
}

int sc1233_spi_exchange(sc1233_spi *spi, const uint8_t *tx, size_t tx_len,
                        uint8_t *rx, size_t rx_len, char *err,
                        size_t err_len) {
    if (spi == NULL || spi->ft == NULL || (tx == NULL && tx_len != 0) ||
        (rx == NULL && rx_len != 0)) {
        sc1233_set_err(err, err_len, "invalid SPI exchange arguments");
        return -1;
    }
    /* Python spi_exchange: SingleReadWrite(tx + zeros(1+rx_len)) and
     * slice raw[tx_len+1 : tx_len+1+rx_len]. */
    size_t total = tx_len + 1 + rx_len;
    if (total > 65535) {
        sc1233_set_err(err, err_len, "SPI exchange too large: %zu", total);
        return -1;
    }
    uint8_t *buf = (uint8_t *)malloc(total);
    if (buf == NULL) {
        sc1233_set_err(err, err_len, "out of memory");
        return -1;
    }
    if (tx_len != 0) {
        memcpy(buf, tx, tx_len);
    }
    memset(buf + tx_len, 0, 1 + rx_len);
    uint16_t transferred = 0;
    ft_status st = sc1233_ft->spimaster_single_readwrite(
        spi->ft, buf, buf, (uint16_t)total, &transferred, 1);
    if (st != FT_OK || transferred != total) {
        sc1233_set_err(err, err_len,
                       "FT4222_SPIMaster_SingleReadWrite status=%u got=%u/%zu",
                       (unsigned)st, (unsigned)transferred, total);
        free(buf);
        return -1;
    }
    if (rx_len != 0) {
        memcpy(rx, buf + tx_len + 1, rx_len);
    }
    free(buf);
    return 0;
}

int sc1233_gpio_set(sc1233_gpio *gpio, uint8_t port, int high, char *err,
                    size_t err_len) {
    if (gpio == NULL || gpio->ft == NULL) {
        sc1233_set_err(err, err_len, "invalid GPIO handle");
        return -1;
    }
    ft_status st = sc1233_ft->gpio_write(
        gpio->ft, port, high ? GPIO_OUTPUT_HIGH : GPIO_OUTPUT_LOW);
    if (st != FT_OK) {
        sc1233_set_err(err, err_len, "FT4222_GPIO_Write status=%u",
                       (unsigned)st);
        return -1;
    }
    return 0;
}

int sc1233_gpio_read(sc1233_gpio *gpio, uint8_t port, uint8_t *level,
                     char *err, size_t err_len) {
    if (gpio == NULL || gpio->ft == NULL || level == NULL) {
        sc1233_set_err(err, err_len, "invalid GPIO read arguments");
        return -1;
    }
    ft_bool value = 0;
    ft_status st = sc1233_ft->gpio_read(gpio->ft, port, &value);
    if (st != FT_OK) {
        sc1233_set_err(err, err_len, "FT4222_GPIO_Read status=%u",
                       (unsigned)st);
        return -1;
    }
    *level = value ? 1 : 0;
    return 0;
}

void sc1233_heal_reset(void) {
    char err[256];
    size_t n = 0;
    if (sc1233_list_locations(1, NULL, 0, &n, err, sizeof(err)) != 0) {
        fprintf(stderr, "SC1233: heal_reset cannot list FT4222 A: %s\n", err);
        return;
    }
    uint32_t *locs = (uint32_t *)calloc(n ? n : 1, sizeof(uint32_t));
    if (locs == NULL || sc1233_list_locations(1, locs, n, &n, err, sizeof(err)) != 0) {
        free(locs);
        return;
    }
    for (size_t i = 0; i < n; i++) {
        void *h = NULL;
        if (open_by_location(locs[i], &h, err, sizeof(err)) != 0) {
            fprintf(stderr, "SC1233: chipReset loc=%u open failed: %s\n",
                    (unsigned)locs[i], err);
            continue;
        }
        ft_status st = sc1233_ft->chip_reset(h);
        if (st == FT_OK) {
            fprintf(stderr, "SC1233: chipReset loc=%u ok\n", (unsigned)locs[i]);
        } else {
            fprintf(stderr, "SC1233: chipReset loc=%u failed: status=%u\n",
                    (unsigned)locs[i], (unsigned)st);
        }
        sc1233_ft->close(h);
    }
    free(locs);
    /* 1.5 s settle, exactly like the Python heal_reset. */
    {
        struct timespec ts = {1, 500000000L};
        nanosleep(&ts, NULL);
    }
}
