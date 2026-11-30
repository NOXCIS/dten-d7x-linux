/* Internal declarations shared by ft4222_shim.c and transport.c.
 * Not installed — include/sc1233.h is the public surface. */

#ifndef SC1233_INTERNAL_H
#define SC1233_INTERNAL_H

#include <stdint.h>

#include "sc1233.h"

/* FT4222 handle wrappers (opaque in the public header). */
struct sc1233_spi {
    void *ft; /* FT_HANDLE */
};

struct sc1233_gpio {
    void *ft; /* FT_HANDLE */
};

/* ------------------------------------------------------------------ */
/* libft4222 + libftd2xx ABI (widths per ft4222 1.13.0 Cython pxd:    */
/* DWORD/ULONG/BOOL are 32-bit even on LP64)                          */
/* ------------------------------------------------------------------ */

typedef uint32_t ft_status; /* FT_STATUS / FT4222_STATUS */
typedef uint32_t ft_bool;   /* BOOL (4 bytes, unsigned int) */

/* FT4222 enum values used here (LibFT4222.h / ft4222 package). */
enum {
    FT_OK = 0,
    FT_OPEN_BY_LOCATION = 4,
    SYS_CLK_60 = 0,
    SPI_IO_SINGLE = 1,
    CLK_DIV_2 = 1,
    CLK_IDLE_LOW = 0,
    CLK_LEADING = 0,
    SPI_SS0 = 1,
    DS_12MA = 2,
    GPIO_OUTPUT = 0,
    GPIO_INPUT = 1,
    GPIO_OUTPUT_LOW = 0,
    GPIO_OUTPUT_HIGH = 1,
    GPIO_TRIGGER_RISING = 1,
};

struct sc1233_ft_api {
    ft_status (*create_device_info_list)(uint32_t *num_devs);
    ft_status (*get_device_info_detail)(uint32_t index, uint32_t *flags,
                                        uint32_t *type, uint32_t *id,
                                        uint32_t *loc_id, void *serial,
                                        void *description, void **handle);
    ft_status (*open_ex)(void *arg, uint32_t flags, void **handle);
    ft_status (*close)(void *handle);
    ft_status (*set_timeouts)(void *handle, uint32_t read_ms,
                              uint32_t write_ms);
    ft_status (*set_clock)(void *handle, uint32_t clk);
    ft_status (*set_suspend_out)(void *handle, ft_bool enable);
    ft_status (*set_wakeup_interrupt)(void *handle, ft_bool enable);
    ft_status (*chip_reset)(void *handle);
    ft_status (*spimaster_init)(void *handle, uint32_t io_line,
                                uint32_t clock, uint32_t cpol, uint32_t cpha,
                                uint8_t sso_map);
    ft_status (*spimaster_set_lines)(void *handle, uint32_t spi_mode);
    ft_status (*spimaster_single_write)(void *handle, uint8_t *buffer,
                                        uint16_t size, uint16_t *transferred,
                                        ft_bool is_end);
    ft_status (*spimaster_single_readwrite)(void *handle, uint8_t *read_buf,
                                            uint8_t *write_buf, uint16_t size,
                                            uint16_t *transferred,
                                            ft_bool is_end);
    ft_status (*spi_set_driving_strength)(void *handle, uint32_t clk_strength,
                                          uint32_t io_strength,
                                          uint32_t sso_strength);
    ft_status (*gpio_init)(void *handle, uint32_t dirs[4]);
    ft_status (*gpio_read)(void *handle, uint32_t port, ft_bool *value);
    ft_status (*gpio_write)(void *handle, uint32_t port, ft_bool value);
    ft_status (*gpio_set_input_trigger)(void *handle, uint32_t port,
                                        uint32_t trigger);
    ft_status (*gpio_get_trigger_status)(void *handle, uint32_t port,
                                         uint16_t *queue_size);
    ft_status (*gpio_read_trigger_queue)(void *handle, uint32_t port,
                                         uint32_t *events, uint16_t read_size,
                                         uint16_t *size_read);
};

/* Loaded lazily by sc1233_ft4222_load(); NULL before/on failure. */
extern struct sc1233_ft_api *sc1233_ft;

void sc1233_set_err(char *err, size_t err_len, const char *fmt, ...)
#if defined(__GNUC__)
    __attribute__((format(printf, 3, 4)))
#endif
    ;

#endif /* SC1233_INTERNAL_H */
