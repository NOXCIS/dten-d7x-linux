#include "dten_hid.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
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
	return sscanf(buf, "%x", value) == 1 ? 0 : -1;
}

static int hidraw_usb_ids(const char *hid_name, unsigned *vid, unsigned *pid)
{
	char path[384];
	char resolved[512];

	snprintf(path, sizeof(path), "/sys/class/hidraw/%s/device", hid_name);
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

int dten_find_hidraw_wch(char *path, size_t path_cap)
{
	DIR *d;
	struct dirent *ent;
	char best[64];
	int found = 0;

	d = opendir("/sys/class/hidraw");
	if (!d)
		return -errno;
	best[0] = '\0';
	while ((ent = readdir(d)) != NULL) {
		unsigned vid, pid;
		char dev[64];

		if (strncmp(ent->d_name, "hidraw", 6) != 0)
			continue;
		if (hidraw_usb_ids(ent->d_name, &vid, &pid) != 0)
			continue;
		if (vid != DTEN_VID_WCH)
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

int dten_ch569_power(int on)
{
	char path[64];
	uint8_t report[6] = { 0xf5, 0x04, 0x0b, 0x0c, (uint8_t)(on ? 1 : 0), 0x5f };
	int fd;
	ssize_t n;

	if (dten_find_hidraw_wch(path, sizeof(path)) != 0)
		return -ENOENT;

	fd = open(path, O_RDWR);
	if (fd < 0)
		return -errno;

	n = write(fd, report, sizeof(report));
	close(fd);
	if (n < 0)
		return -errno;
	if ((size_t)n != sizeof(report))
		return -EIO;
	return 0;
}
