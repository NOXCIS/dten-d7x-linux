#include "dten_hid.h"
#include "dten_peer.h"
#include "dten_serial.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static void hexdump(const uint8_t *buf, size_t len)
{
	for (size_t i = 0; i < len; i++)
		printf("%02x", buf[i]);
	printf("\n");
}

static int cmd_ls(void)
{
	char hid[64];

	dten_list_tty_usb();
	printf("hidraw (351e):\n");
	if (dten_find_hidraw_wch(hid, sizeof(hid)) == 0)
		printf("  %s\n", hid);
	else
		printf("  (none)\n");
	return 0;
}

static int send_peer_frame(dten_port_kind kind, const char *port_override,
                           const uint8_t *frame, size_t frame_len, const char *label)
{
	char port[64];
	uint8_t rx[256];
	size_t rx_len = 0;
	int rc;
	const char *needle =
		kind == DTEN_PORT_BUZZER ? "buzzer CP210x" :
		kind == DTEN_PORT_COM1 ? "OPS COM1 /dev/ttyS0" :
		"USBPORT 55d3";

	if (port_override) {
		snprintf(port, sizeof(port), "%s", port_override);
	} else if (dten_find_tty(kind, port, sizeof(port)) != 0) {
		fprintf(stderr, "dtenctl: no %s tty\n", needle);
		return 1;
	}

	rc = dten_serial_tx(port, DTEN_BAUD_DEFAULT, frame, frame_len, rx, sizeof(rx), &rx_len);
	if (rc != 0) {
		fprintf(stderr, "dtenctl: %s tx on %s failed: %d\n", label, port, rc);
		if (rc == -EACCES)
			fprintf(stderr, "  hint: add the user to the dialout group or run with sudo\n");
		return 1;
	}
	printf("%s → %s (%zu B) tx=", label, port, frame_len);
	hexdump(frame, frame_len);
	if (rx_len > 0) {
		printf("rx=");
		hexdump(rx, rx_len);
	} else {
		printf("rx=(none)\n");
	}
	return 0;
}

/* BLSET/BLGET are only accepted in DTENOTA's PC-serial envelope. */
static int send_panel_frame(dten_port_kind kind, const char *port_override,
                            const uint8_t *frame, size_t frame_len,
                            const char *label)
{
	uint8_t wire[64];
	size_t wire_len = 0;

	if (dten_wrap_serial_envelope(wire, sizeof(wire), frame, frame_len,
	                              &wire_len) != 0) {
		fprintf(stderr, "dtenctl: %s frame too large for 0x20 envelope\n",
		        label);
		return 1;
	}
	return send_peer_frame(kind, port_override, wire, wire_len, label);
}

static int usage(const char *argv0)
{
	fprintf(stderr,
	        "Usage: %s ls\n"
	        "       %s poweron [--port /dev/ttyUSBn]\n"
	        "       %s who [--port /dev/ttyUSBn]\n"
	        "       %s blget [--port /dev/ttyS0]\n"
	        "       %s blset <0-80> [--port /dev/ttyS0]\n"
	        "       %s ch569 <on|off>\n"
	        "       %s bringup   # poweron + who + ch569 on (A43 chain)\n",
	        argv0, argv0, argv0, argv0, argv0, argv0, argv0);
	return 1;
}

int main(int argc, char **argv)
{
	const char *port = NULL;
	uint8_t frame[64];
	size_t frame_len = 0;

	if (argc < 2)
		return usage(argv[0]);

	for (int i = 2; i < argc; i++) {
		if (strcmp(argv[i], "--port") == 0 && i + 1 < argc)
			port = argv[++i];
	}

	if (strcmp(argv[1], "ls") == 0)
		return cmd_ls();

	if (strcmp(argv[1], "poweron") == 0) {
		if (dten_frame_poweron(frame, sizeof(frame), &frame_len) != 0)
			return 1;
		return send_peer_frame(DTEN_PORT_BUZZER, port, frame, frame_len, "POWERON");
	}

	if (strcmp(argv[1], "who") == 0) {
		if (dten_frame_who(frame, sizeof(frame), &frame_len) != 0)
			return 1;
		return send_peer_frame(DTEN_PORT_BUZZER, port, frame, frame_len, "WHO");
	}

	if (strcmp(argv[1], "blget") == 0) {
		if (dten_frame_blget(frame, sizeof(frame), &frame_len) != 0)
			return 1;
		return send_panel_frame(DTEN_PORT_COM1, port, frame, frame_len, "BLGET");
	}

	if (strcmp(argv[1], "blset") == 0) {
		long level;
		char *end;

		if (argc < 3)
			return usage(argv[0]);
		level = strtol(argv[2], &end, 10);
		if (level < 0 || level > 80)
			return usage(argv[0]);
		if (dten_frame_blset(frame, sizeof(frame), &frame_len, (uint8_t)level) != 0)
			return 1;
		return send_panel_frame(DTEN_PORT_COM1, port, frame, frame_len, "BLSET");
	}

	if (strcmp(argv[1], "ch569") == 0) {
		int on = 1;
		if (argc >= 3 && strcmp(argv[2], "off") == 0)
			on = 0;
		else if (argc >= 3 && strcmp(argv[2], "on") != 0)
			return usage(argv[0]);
		if (dten_ch569_power(on) != 0) {
			fprintf(stderr, "dtenctl: ch569 power %s failed (no 351e hidraw?)\n",
			        on ? "on" : "off");
			return 1;
		}
		printf("ch569 power %s ok\n", on ? "on" : "off");
		return 0;
	}

	if (strcmp(argv[1], "bringup") == 0) {
		int rc = 0;
		if (dten_frame_poweron(frame, sizeof(frame), &frame_len) != 0)
			return 1;
		rc |= send_peer_frame(DTEN_PORT_BUZZER, port, frame, frame_len, "POWERON");
		usleep(500000);
		if (dten_frame_who(frame, sizeof(frame), &frame_len) != 0)
			return 1;
		rc |= send_peer_frame(DTEN_PORT_BUZZER, port, frame, frame_len, "WHO");
		usleep(500000);
		if (dten_ch569_power(1) != 0)
			fprintf(stderr, "dtenctl: ch569 on skipped (351e not enumerated)\n");
		else
			printf("ch569 power on ok\n");
		return rc;
	}

	return usage(argv[0]);
}
