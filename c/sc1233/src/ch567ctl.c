/* ch567ctl — talk to the CH567 board MCU over hidraw (no libraries).
 *
 * Commands (bytes recovered from DTENShare's CH567Control.cpp):
 *   list                    list hidraw nodes matching --vid/--pid (351e:0264)
 *   power-on | power-off    569 power rail: F5 04 0B 0C <lvl> 5F (--7: WinUSB
 *                           7-byte UpdateCH569 framing)
 *   status                  poll F5 02 .. 5F, decode the response bits
 *   fw-version              request F5 05 .. 5F, print "maj.min.pat"
 *   switch hdmi|typec|N     GSV source: F5 03 <src> 0A 00 5F (10/11)
 *   ite9323 on|off          scaler power: F5 0C <lvl> 00 00 5F
 *   camera d7|laptop        main camera: F5 04 0B 02 <lvl> 5F
 *   edid <hex>              EDID select: F5 10 <res> 00 00 5F
 *   send <hex bytes>        send an arbitrary report (--recv waits for the
 *                           6-byte echo like SendCmdToCH567)
 *
 * Selection: --node /dev/hidrawN and/or --iface I narrow the target;
 * --all sends to every match. When several nodes match and none of these
 * is given, ch567ctl refuses and lists them. Commands live on mi_01
 * (iface 1); the mic bulk channel is mi_00 (iface 0).
 *
 * Report numbering: by default the report descriptor is scanned for 0x85
 * Report ID tags; if numbered reports are used a 0x00 report-number byte
 * is prepended (hidraw requirement). --report-id forces it, --no-report-id
 * suppresses it. Read/write commands wait for the 6-byte echo response
 * (3 x 10 ms) and fail if the payload does not echo, like DTENShare.
 *
 * --dry-run prints exactly what would be sent, without writing.
 */

#include <getopt.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "ch567.h"

static void usage(FILE *out) {
    fprintf(out,
            "usage:\n"
            "  ch567ctl list [--vid V] [--pid P]\n"
            "  ch567ctl power-on|power-off    [--node N] [--iface I] [--all] [--7]\n"
            "  ch567ctl status | fw-version   [--node N] [--iface I] [--all]\n"
            "  ch567ctl switch hdmi|typec|N   [--node N] [--iface I] [--all]\n"
            "  ch567ctl ite9323 on|off        [--node N] [--iface I] [--all]\n"
            "  ch567ctl camera d7|laptop      [--node N] [--iface I] [--all]\n"
            "  ch567ctl edid <hex>            [--node N] [--iface I] [--all]\n"
            "  ch567ctl send <hex bytes>      [--node N] [--iface I] [--all] [--recv]\n"
            "options: [--vid V] [--pid P] [--report-id | --no-report-id] [--dry-run]\n");
}

/* Parse hex like "F5 04 0B 0C 01 5F" or "F5040B0C015F" into out (cap 64).
 * Returns byte count or -1. */
static int parse_hex(const char *s, uint8_t *out, size_t cap) {
    size_t n = 0;
    int hi = -1;
    for (const char *p = s; *p != '\0'; p++) {
        int d;
        if (*p >= '0' && *p <= '9') {
            d = *p - '0';
        } else if (*p >= 'a' && *p <= 'f') {
            d = *p - 'a' + 10;
        } else if (*p >= 'A' && *p <= 'F') {
            d = *p - 'A' + 10;
        } else if (*p == ' ' || *p == ',' || *p == '-' || *p == 'x' || *p == 'X') {
            continue;
        } else {
            return -1;
        }
        if (hi < 0) {
            hi = d;
        } else {
            if (n >= cap) {
                return -1;
            }
            out[n++] = (uint8_t)((hi << 4) | d);
            hi = -1;
        }
    }
    if (hi >= 0) {
        return -1; /* odd nibble count */
    }
    return (int)n;
}

static void print_report(const uint8_t *r, size_t n) {
    for (size_t i = 0; i < n; i++) {
        printf("%02X%s", r[i], i + 1 < n ? " " : "\n");
    }
}

static unsigned parse_onoff(const char *s, const char *on, const char *off) {
    if (strcmp(s, on) == 0) {
        return 1;
    }
    if (strcmp(s, off) == 0) {
        return 0;
    }
    return (unsigned)-1;
}

int main(int argc, char **argv) {
    unsigned vid = CH567_VID, pid = CH567_PID;
    const char *node = NULL;
    int iface = -1;
    int all = 0, dry_run = 0, use7 = 0, want_recv = 0;
    int report_id = -1; /* -1 auto, 0 force-off, 1 force-on */

    static const struct option opts[] = {
        {"vid", required_argument, NULL, 'v'},
        {"pid", required_argument, NULL, 'p'},
        {"node", required_argument, NULL, 'n'},
        {"iface", required_argument, NULL, 'i'},
        {"all", no_argument, NULL, 'a'},
        {"7", no_argument, NULL, '7'},
        {"recv", no_argument, NULL, 'e'},
        {"dry-run", no_argument, NULL, 'D'},
        {"report-id", no_argument, NULL, 'R'},
        {"no-report-id", no_argument, NULL, 'r'},
        {NULL, 0, NULL, 0},
    };

    int c;
    while ((c = getopt_long(argc, argv, "v:p:n:i:a7eDRr", opts, NULL)) != -1) {
        switch (c) {
        case 'v': vid = (unsigned)strtoul(optarg, NULL, 16); break;
        case 'p': pid = (unsigned)strtoul(optarg, NULL, 16); break;
        case 'n': node = optarg; break;
        case 'i': iface = atoi(optarg); break;
        case 'a': all = 1; break;
        case '7': use7 = 1; break;
        case 'e': want_recv = 1; break;
        case 'D': dry_run = 1; break;
        case 'R': report_id = 1; break;
        case 'r': report_id = 0; break;
        default: usage(stderr); return 2;
        }
    }

    if (optind >= argc) {
        usage(stderr);
        return 2;
    }
    const char *cmd = argv[optind++];

    char err[256];
    struct ch567_dev devs[16];
    size_t count = 0;

    if (strcmp(cmd, "list") == 0) {
        if (ch567_list_devices(vid, pid, devs, 16, &count, err, sizeof(err)) != 0) {
            fprintf(stderr, "ch567ctl: %s\n", err);
            return 1;
        }
        for (size_t i = 0; i < count; i++) {
            printf("%-16s iface=%d %s %s\n", devs[i].node, devs[i].iface,
                   devs[i].name, devs[i].uniq);
        }
        return 0;
    }

    /* Build the report for the command. */
    uint8_t report[64];
    size_t rlen = 0;
    int expect_recv = 1; /* all SendCmdToCH567 commands read the 6-byte echo */

    if (strcmp(cmd, "power-on") == 0 || strcmp(cmd, "power-off") == 0) {
        uint8_t level = strcmp(cmd, "power-on") == 0 ? 1 : 0;
        if (use7) {
            ch567_build_power_report7(level, report);
            rlen = CH567_POWER_REPORT7_LEN;
            expect_recv = 0; /* WinUSB 7-byte framing has no echo dance here */
        } else {
            ch567_build_power_report(level, report);
            rlen = CH567_POWER_REPORT_LEN;
        }
    } else if (strcmp(cmd, "status") == 0) {
        ch567_build_status_poll(report);
        rlen = CH567_CMD_REPORT_LEN;
    } else if (strcmp(cmd, "fw-version") == 0) {
        ch567_build_fw_version_request(report);
        rlen = CH567_CMD_REPORT_LEN;
    } else if (strcmp(cmd, "switch") == 0) {
        if (optind >= argc) {
            fprintf(stderr, "ch567ctl: switch needs hdmi|typec|N\n");
            return 2;
        }
        const char *src = argv[optind++];
        unsigned val;
        if (strcmp(src, "hdmi") == 0) {
            val = CH567_SOURCE_HDMI;
        } else if (strcmp(src, "typec") == 0) {
            val = CH567_SOURCE_TYPEC;
        } else {
            val = (unsigned)strtoul(src, NULL, 0);
        }
        ch567_build_switch_source_report(val, report);
        rlen = CH567_CMD_REPORT_LEN;
    } else if (strcmp(cmd, "ite9323") == 0) {
        if (optind >= argc) {
            fprintf(stderr, "ch567ctl: ite9323 needs on|off\n");
            return 2;
        }
        unsigned lvl = parse_onoff(argv[optind++], "on", "off");
        if (lvl == (unsigned)-1) {
            fprintf(stderr, "ch567ctl: ite9323 needs on|off\n");
            return 2;
        }
        ch567_build_ite9323_power_report(lvl, report);
        rlen = CH567_CMD_REPORT_LEN;
    } else if (strcmp(cmd, "camera") == 0) {
        if (optind >= argc) {
            fprintf(stderr, "ch567ctl: camera needs d7|laptop\n");
            return 2;
        }
        const char *which = argv[optind++];
        unsigned lvl;
        if (strcmp(which, "d7") == 0 || strcmp(which, "1") == 0) {
            lvl = 1;
        } else if (strcmp(which, "laptop") == 0 || strcmp(which, "0") == 0) {
            lvl = 0;
        } else {
            fprintf(stderr, "ch567ctl: camera needs d7|laptop\n");
            return 2;
        }
        ch567_build_io_report(CH567_IO_569_POWER, CH567_CMD_CAMERA_SWITCH, lvl, report);
        rlen = CH567_CMD_REPORT_LEN;
    } else if (strcmp(cmd, "edid") == 0) {
        if (optind >= argc) {
            fprintf(stderr, "ch567ctl: edid needs a hex resolution code\n");
            return 2;
        }
        ch567_build_set_edid_report((unsigned)strtoul(argv[optind++], NULL, 16), report);
        rlen = CH567_CMD_REPORT_LEN;
    } else if (strcmp(cmd, "send") == 0) {
        if (optind >= argc) {
            fprintf(stderr, "ch567ctl: send needs hex bytes\n");
            return 2;
        }
        int n = parse_hex(argv[optind], report, sizeof(report));
        if (n <= 0) {
            fprintf(stderr, "ch567ctl: bad hex '%s'\n", argv[optind]);
            return 2;
        }
        rlen = (size_t)n;
        expect_recv = want_recv;
    } else {
        fprintf(stderr, "ch567ctl: unknown command '%s'\n", cmd);
        usage(stderr);
        return 2;
    }

    if (ch567_list_devices(vid, pid, devs, 16, &count, err, sizeof(err)) != 0) {
        fprintf(stderr, "ch567ctl: %s\n", err);
        return 1;
    }

    /* Select targets. */
    struct ch567_dev *sel[16];
    size_t nsel = 0;
    for (size_t i = 0; i < count; i++) {
        if (node != NULL && strcmp(devs[i].node, node) != 0) {
            continue;
        }
        if (iface >= 0 && devs[i].iface != iface) {
            continue;
        }
        sel[nsel++] = &devs[i];
    }
    if (nsel == 0) {
        fprintf(stderr, "ch567ctl: no match for node=%s iface=%d among %zu device(s)\n",
                node ? node : "-", iface, count);
        return 1;
    }
    if (nsel > 1 && !all) {
        fprintf(stderr, "ch567ctl: %zu devices match; pick --node/--iface or --all:\n", nsel);
        for (size_t i = 0; i < nsel; i++) {
            fprintf(stderr, "  %-16s iface=%d %s\n", sel[i]->node, sel[i]->iface,
                    sel[i]->name);
        }
        return 1;
    }

    int rc = 0;
    for (size_t i = 0; i < nsel; i++) {
        const struct ch567_dev *d = sel[i];
        int prepend = report_id;
        if (prepend < 0 &&
            ch567_report_id_used(d->node, &prepend, err, sizeof(err)) != 0) {
            fprintf(stderr, "ch567ctl: %s\n", err);
            rc = 1;
            continue;
        }
        printf("%s%s %s -> %s (%zu bytes%s): ",
               dry_run ? "would send to " : "send to ", d->node,
               d->name, cmd, rlen, prepend ? " +0x00 report-id" : "");
        print_report(report, rlen);
        if (dry_run) {
            continue;
        }
        int fd = ch567_open(d, err, sizeof(err));
        if (fd < 0) {
            fprintf(stderr, "ch567ctl: %s\n", err);
            rc = 1;
            continue;
        }
        if (!expect_recv) {
            if (ch567_write_report(fd, report, rlen, prepend, err, sizeof(err)) != 0) {
                fprintf(stderr, "ch567ctl: %s: %s\n", d->node, err);
                rc = 1;
            } else {
                printf("  written\n");
            }
            close(fd);
            continue;
        }
        uint8_t resp[CH567_CMD_REPORT_LEN];
        if (ch567_transact(fd, report, rlen, resp, sizeof(resp), prepend,
                           err, sizeof(err)) != 0) {
            fprintf(stderr, "ch567ctl: %s: %s\n", d->node, err);
            rc = 1;
        } else {
            printf("  recv: ");
            print_report(resp, sizeof(resp));
            if (strcmp(cmd, "fw-version") == 0) {
                unsigned maj, min, pat;
                if (ch567_parse_fw_version(resp, &maj, &min, &pat) == 0) {
                    printf("  version: %x.%x.%x\n", maj, min, pat);
                }
            } else if (strcmp(cmd, "status") == 0) {
                struct ch567_status st;
                if (ch567_parse_status(resp, &st) == 0) {
                    printf("  io_state=%#x mic_slow=%d mic_fast=%d "
                           "byte3_30=%#x byte3_c0=%#x byte4_01=%d\n",
                           st.io_state, st.mic_slow, st.mic_fast,
                           st.byte3_30, st.byte3_c0, st.byte4_01);
                }
            }
        }
        close(fd);
    }
    return rc;
}
