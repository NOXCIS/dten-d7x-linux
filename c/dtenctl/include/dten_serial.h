#ifndef DTEN_SERIAL_H
#define DTEN_SERIAL_H

#include <stddef.h>
#include <stdint.h>

#define DTEN_BAUD_DEFAULT 115200

/* USB VID:PID needles (DTENOTA config.xml / A28). */
#define DTEN_VID_CP210X 0x10c4
#define DTEN_PID_CP210X 0xea60
#define DTEN_VID_CH341  0x1a86
#define DTEN_PID_CH341  0x5523
#define DTEN_VID_USBPORT 0x1a86
#define DTEN_PID_USBPORT 0x55d3

typedef enum {
	DTEN_PORT_BUZZER = 0,   /* CP210x — dir=1 POWERON/WHO */
	DTEN_PORT_USBPORT,      /* 55d3 — dir=5 BLSET */
	DTEN_PORT_COM1,         /* /dev/ttyS0 — OPS JAE COM1 diagnostic */
	DTEN_PORT_ANY,
} dten_port_kind;

/* Resolve /dev/ttyUSB* by sysfs idVendor/idProduct. Returns 0 on success. */
int dten_find_tty(dten_port_kind kind, char *path, size_t path_cap);

/* Open 8N1 @ baud, write frame, optional short read into rx (may be empty). */
int dten_serial_tx(const char *path, int baud, const uint8_t *tx, size_t tx_len,
                   uint8_t *rx, size_t rx_cap, size_t *rx_len);

/* Print ttyUSB nodes with USB IDs (for `dtenctl ls`). */
int dten_list_tty_usb(void);

#endif
