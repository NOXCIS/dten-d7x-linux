/* ch567_hidraw.c — hidraw(4) discovery/open/write for the CH567 HID device.
 *
 * No external libraries: sysfs for enumeration, HIDIOCGRAWINFO for the
 * vid/pid cross-check, plain write(2) for output reports.
 */

#include "ch567.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>

#include <linux/hidraw.h>

#define SYS_HIDRAW "/sys/class/hidraw"

/* Parse "HID_ID=0003:0000351E:00000264" into bus/vid/pid. */
static int parse_hid_id(const char *line, unsigned *vid, unsigned *pid) {
    unsigned bus = 0, v = 0, p = 0;
    if (sscanf(line, "HID_ID=%x:%x:%x", &bus, &v, &p) != 3) {
        return -1;
    }
    *vid = v;
    *pid = p;
    return 0;
}

/* Interface number from the resolved sysfs device path, e.g.
 * /sys/devices/.../usb3/3-6/3-6.1/3-6.1:1.0/0003:351E:0194.0004 -> 0. */
static int iface_of(const char *sysdir) {
    char abs[PATH_MAX];
    if (realpath(sysdir, abs) == NULL) {
        return -1;
    }
    /* The USB interface component is the one containing ":1.". */
    char *colon = strstr(abs, ":1.");
    if (colon == NULL) {
        return -1;
    }
    return atoi(colon + 3); /* digits after "1."; trailing '.0' stops atoi */
}

static int read_uevent(const char *devdir, struct ch567_dev *dev) {
    char path[PATH_MAX];
    snprintf(path, sizeof(path), "%.*s/uevent", (int)sizeof(path) - 8, devdir);
    FILE *f = fopen(path, "r");
    if (f == NULL) {
        return -1;
    }
    char line[512];
    int have_id = 0;
    while (fgets(line, sizeof(line), f) != NULL) {
        line[strcspn(line, "\n")] = '\0';
        if (strncmp(line, "HID_ID=", 7) == 0) {
            have_id = parse_hid_id(line, &dev->vid, &dev->pid) == 0;
        } else if (strncmp(line, "HID_NAME=", 9) == 0) {
            snprintf(dev->name, sizeof(dev->name), "%.*s",
                     (int)sizeof(dev->name) - 1, line + 9);
        } else if (strncmp(line, "HID_UNIQ=", 9) == 0) {
            snprintf(dev->uniq, sizeof(dev->uniq), "%.*s",
                     (int)sizeof(dev->uniq) - 1, line + 9);
        }
    }
    fclose(f);
    return have_id ? 0 : -1;
}

int ch567_list_devices(unsigned vid, unsigned pid, struct ch567_dev *out,
                       size_t cap, size_t *count, char *err, size_t err_len) {
    size_t n = 0;
    DIR *dir = opendir(SYS_HIDRAW);
    if (dir == NULL) {
        snprintf(err, err_len, "opendir %s: %s", SYS_HIDRAW, strerror(errno));
        return -1;
    }
    struct dirent *ent;
    while ((ent = readdir(dir)) != NULL) {
        if (strncmp(ent->d_name, "hidraw", 6) != 0) {
            continue;
        }
        struct ch567_dev dev;
        memset(&dev, 0, sizeof(dev));
        snprintf(dev.node, sizeof(dev.node), "/dev/%.*s",
                 (int)sizeof(dev.node) - 6, ent->d_name);
        char devdir[PATH_MAX];
        snprintf(devdir, sizeof(devdir), "%s/%s/device", SYS_HIDRAW, ent->d_name);
        if (read_uevent(devdir, &dev) != 0) {
            continue;
        }
        if (dev.vid != vid || dev.pid != pid) {
            continue;
        }
        dev.iface = iface_of(devdir);
        if (n < cap) {
            out[n] = dev;
        }
        n++;
    }
    closedir(dir);
    *count = n;
    if (n == 0) {
        snprintf(err, err_len, "no hidraw device with %04x:%04x", vid, pid);
        return -1;
    }
    if (n > cap) {
        snprintf(err, err_len, "%zu devices matched (buffer holds %zu)", n, cap);
        return -1;
    }
    return 0;
}

int ch567_open(const struct ch567_dev *dev, char *err, size_t err_len) {
    int fd = open(dev->node, O_RDWR | O_NONBLOCK);
    if (fd < 0) {
        snprintf(err, err_len, "open %s: %s", dev->node, strerror(errno));
        return -1;
    }
    struct hidraw_devinfo info;
    if (ioctl(fd, HIDIOCGRAWINFO, &info) < 0) {
        snprintf(err, err_len, "HIDIOCGRAWINFO %s: %s", dev->node, strerror(errno));
        close(fd);
        return -1;
    }
    if ((unsigned)info.vendor != dev->vid || (unsigned)info.product != dev->pid) {
        snprintf(err, err_len, "%s: vid:pid %04x:%04x != expected %04x:%04x",
                 dev->node, (unsigned)info.vendor, (unsigned)info.product,
                 dev->vid, dev->pid);
        close(fd);
        return -1;
    }
    return fd;
}

int ch567_report_id_used(const char *node, int *used, char *err, size_t err_len) {
    char path[PATH_MAX];
    /* node "/dev/hidrawN" -> sysfs dir name */
    const char *name = strrchr(node, '/');
    name = name ? name + 1 : node;
    snprintf(path, sizeof(path), "%.*s/%.*s/device/report_descriptor",
             (int)(sizeof(path) - 32) / 2, SYS_HIDRAW,
             (int)(sizeof(path) - 32) / 2, name);
    FILE *f = fopen(path, "rb");
    if (f == NULL) {
        snprintf(err, err_len, "open %s: %s", path, strerror(errno));
        return -1;
    }
    *used = 0;
    int c;
    while ((c = fgetc(f)) != EOF) {
        if (c == 0x85) { /* Report ID global tag */
            *used = 1;
            break;
        }
    }
    fclose(f);
    return 0;
}

int ch567_write_report(int fd, const uint8_t *report, size_t len,
                       int prepend_zero, char *err, size_t err_len) {
    uint8_t buf[64];
    size_t n = 0;
    if (prepend_zero) {
        buf[n++] = 0x00; /* report number; 0 for non-numbered devices */
    }
    if (len > sizeof(buf) - n) {
        snprintf(err, err_len, "report too long: %zu + %d > %zu", len,
                 prepend_zero ? 1 : 0, sizeof(buf));
        return -1;
    }
    memcpy(buf + n, report, len);
    n += len;
    ssize_t w = write(fd, buf, n);
    if (w < 0) {
        snprintf(err, err_len, "write: %s", strerror(errno));
        return -1;
    }
    if ((size_t)w != n) {
        snprintf(err, err_len, "short write: %zd/%zu bytes", w, n);
        return -1;
    }
    return 0;
}

/* One timed read of a full report. fd is O_NONBLOCK (ch567_open); poll
 * then read, retrying EAGAIN within the deadline. Returns bytes read,
 * 0 on timeout. */
static size_t timed_read(int fd, uint8_t *buf, size_t len, int timeout_ms) {
    int remaining = timeout_ms;
    for (;;) {
        struct pollfd pfd = {.fd = fd, .events = POLLIN, .revents = 0};
        int pr = poll(&pfd, 1, remaining);
        if (pr < 0) {
            if (errno == EINTR) {
                continue;
            }
            return 0;
        }
        if (pr == 0) {
            return 0; /* timed out */
        }
        ssize_t r = read(fd, buf, len);
        if (r < 0) {
            if (errno == EAGAIN || errno == EINTR) {
                continue;
            }
            return 0;
        }
        return (size_t)r;
    }
}

int ch567_transact(int fd, const uint8_t *cmd, size_t clen,
                   uint8_t *resp, size_t rlen,
                   int prepend_zero, char *err, size_t err_len) {
    if (rlen > 64 || clen == 0) {
        snprintf(err, err_len, "bad transact sizes clen=%zu rlen=%zu", clen, rlen);
        return -1;
    }
    if (ch567_write_report(fd, cmd, clen, prepend_zero, err, err_len) != 0) {
        return -1;
    }
    /* ch567_transmit_hid::SendRecvCmd: 3 x hid_read_timeout(10 ms),
     * accept the first frame whose payload[1] echoes cmd[1]. */
    for (int attempt = 0; attempt < 3; attempt++) {
        uint8_t buf[64];
        size_t n = timed_read(fd, buf, rlen + 1, 10);
        if (n < rlen) {
            continue;
        }
        /* hidraw returns the report id first on numbered-report devices;
         * locate the 0xF5 payload start either way. */
        size_t off = buf[0] == CH567_SOP ? 0 : (n >= 2 && buf[1] == CH567_SOP ? 1 : 0);
        if (buf[off] == CH567_SOP && buf[off + 1] == cmd[1]) {
            memcpy(resp, buf + off, rlen);
            return 0;
        }
    }
    snprintf(err, err_len, "no echo response (3 x 10 ms)");
    return -1;
}
