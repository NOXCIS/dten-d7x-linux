#include "dten_serial.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <termios.h>
#include <unistd.h>

static int read_hex_sysfs(const char *path, unsigned *value)
{
	FILE *f;
	char buf[16];

	f = fopen(path, "r");
	if (!f)
		return -1;
	if (!fgets(buf, sizeof(buf), f)) {
		fclose(f);
		return -1;
	}
	fclose(f);
	if (sscanf(buf, "%x", value) != 1)
		return -1;
	return 0;
}

int tty_usb_ids(const char *tty_name, unsigned *vid, unsigned *pid)
{
	char path[320];
	char resolved[512];

	snprintf(path, sizeof(path), "/sys/class/tty/%s/device", tty_name);
	for (int depth = 0; depth < 12; depth++) {
		if (realpath(path, resolved) == NULL)
			break;
		snprintf(path, sizeof(path), "%s/idVendor", resolved);
		if (read_hex_sysfs(path, vid) == 0) {
			snprintf(path, sizeof(path), "%s/idProduct", resolved);
			if (read_hex_sysfs(path, pid) == 0)
				return 0;
		}
		snprintf(path, sizeof(path), "%s/..", resolved);
	}
	return -1;
}

static int is_tty_candidate(const char *name)
{
	/* ch343 uses ttyCH343USB*; ch341/others fall back to ttyUSB*. */
	return strncmp(name, "ttyUSB", 6) == 0 ||
	       strncmp(name, "ttyCH343USB", 11) == 0 ||
	       strncmp(name, "ttyACM", 6) == 0;
}

static int match_kind(dten_port_kind kind, unsigned vid, unsigned pid)
{
	switch (kind) {
	case DTEN_PORT_BUZZER:
		return vid == DTEN_VID_CP210X && pid == DTEN_PID_CP210X;
	case DTEN_PORT_USBPORT:
		return vid == DTEN_VID_USBPORT && pid == DTEN_PID_USBPORT;
	case DTEN_PORT_COM1:
		return 0; /* resolved directly, not by USB IDs */
	case DTEN_PORT_ANY:
		return !(vid == DTEN_VID_CP210X && pid == DTEN_PID_CP210X);
	default:
		return 0;
	}
}

int dten_find_tty(dten_port_kind kind, char *path, size_t path_cap)
{
	DIR *d;
	struct dirent *ent;
	unsigned vid, pid;
	char dev[64];
	char best[64];
	int found = 0;

	/* OPS JAE COM1: a real PNP0501 UART, but not a USB peer. */
	if (kind == DTEN_PORT_COM1) {
		if (access("/dev/ttyS0", F_OK) != 0)
			return -ENOENT;
		snprintf(path, path_cap, "%s", "/dev/ttyS0");
		return 0;
	}

	d = opendir("/dev");
	if (!d)
		return -errno;
	best[0] = '\0';
	while ((ent = readdir(d)) != NULL) {
		if (!is_tty_candidate(ent->d_name))
			continue;
		if (tty_usb_ids(ent->d_name, &vid, &pid) != 0)
			continue;
		if (!match_kind(kind, vid, pid))
			continue;
		snprintf(dev, sizeof(dev), "/dev/%s", ent->d_name);
		if (!found || strcmp(dev, best) < 0) {
			strncpy(best, dev, sizeof(best) - 1);
			best[sizeof(best) - 1] = '\0';
			found = 1;
		}
	}
	closedir(d);
	if (!found)
		return -ENOENT;
	snprintf(path, path_cap, "%s", best);
	return 0;
}

static speed_t baud_flag(int baud)
{
	switch (baud) {
	case 9600: return B9600;
	case 19200: return B19200;
	case 38400: return B38400;
	case 57600: return B57600;
	case 115200: return B115200;
	default: return B0;
	}
}

int dten_serial_tx(const char *path, int baud, const uint8_t *tx, size_t tx_len,
                   uint8_t *rx, size_t rx_cap, size_t *rx_len)
{
	int fd;
	struct termios tio;
	speed_t spd;
	ssize_t n;
	size_t total = 0;

	if (rx_len)
		*rx_len = 0;
	spd = baud_flag(baud);
	if (spd == B0)
		return -EINVAL;

	fd = open(path, O_RDWR | O_NOCTTY | O_NONBLOCK);
	if (fd < 0)
		return -errno;

	if (tcgetattr(fd, &tio) != 0) {
		close(fd);
		return -errno;
	}
	cfmakeraw(&tio);
	tio.c_cflag |= (CLOCAL | CREAD);
	tio.c_cflag &= ~CSIZE;
	tio.c_cflag |= CS8;
	tio.c_cflag &= ~PARENB;
	tio.c_cflag &= ~CSTOPB;
	cfsetispeed(&tio, spd);
	cfsetospeed(&tio, spd);
	tio.c_cc[VMIN] = 0;
	tio.c_cc[VTIME] = 0;
	if (tcsetattr(fd, TCSANOW, &tio) != 0) {
		close(fd);
		return -errno;
	}
	tcflush(fd, TCIOFLUSH);

	n = write(fd, tx, tx_len);
	if (n < 0 || (size_t)n != tx_len) {
		close(fd);
		return n < 0 ? -errno : -EIO;
	}
	tcdrain(fd);
	usleep(150000);

	if (rx && rx_cap > 0) {
		/* ~500 ms window: a real MCU may answer BLGET after the write. */
		for (int i = 0; i < 25; i++) {
			n = read(fd, rx + total, rx_cap - total);
			if (n > 0)
				total += (size_t)n;
			else if (n < 0 && errno != EAGAIN && errno != EWOULDBLOCK)
				break;
			usleep(20000);
		}
		if (rx_len)
			*rx_len = total;
	}
	close(fd);
	return 0;
}

int dten_list_tty_usb(void)
{
	DIR *d;
	struct dirent *ent;

	d = opendir("/dev");
	if (!d)
		return -errno;
	printf("USB serial tty:\n");
	while ((ent = readdir(d)) != NULL) {
		unsigned vid = 0, pid = 0;

		if (!is_tty_candidate(ent->d_name))
			continue;
		if (tty_usb_ids(ent->d_name, &vid, &pid) == 0)
			printf("  /dev/%s  %04x:%04x\n", ent->d_name, vid, pid);
		else
			printf("  /dev/%s  ??:??\n", ent->d_name);
	}
	closedir(d);
	if (access("/dev/ttyS0", F_OK) == 0)
		printf("OPS COM1 (PNP0501, diagnostic):\n  /dev/ttyS0\n");
	return 0;
}
