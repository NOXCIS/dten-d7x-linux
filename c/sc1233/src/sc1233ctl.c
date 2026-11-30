/* sc1233ctl — bring up and exercise the SC1233 presence radar over FT4222.
 *
 * Subcommands:
 *   ls             list FT4222 A (SPI) / B (GPIO) interface locations
 *   init           chipReset → chipboot → setup_seq → rs_start_kick, then close
 *   watch-detout   full bring-up, then stream DETOUT P3 rising edges + frames
 *   read-distance  full bring-up, one status/reg/FIFO read, print parsed frame
 *
 * Transport only: no presence policy, no panel, no blank/wake decisions.
 */

#include <getopt.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "sc1233.h"

static volatile sig_atomic_t g_stop = 0;

static void on_sigint(int sig) {
    (void)sig;
    g_stop = 1;
}

static double now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1000.0 + (double)ts.tv_nsec / 1e6;
}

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

static const char *clock_str(void) {
    static char buf[32];
    time_t t = time(NULL);
    struct tm tm;
    localtime_r(&t, &tm);
    strftime(buf, sizeof(buf), "%H:%M:%S", &tm);
    return buf;
}

typedef struct {
    const char *recipe;
    uint32_t spi_loc;
    uint32_t gpio_loc;
    const char *order;
    double ab_ms;
    sc1233_boot_result boot;
    sc1233_seq_result seq;
    sc1233_start_result start;
} bringup_info;

/* One full DTENMotion bring-up on the first usable FT4222 A/B pair.
 * On success returns 0 and leaves the SPI and GPIO outputs OPEN (caller
 * closes them). */
static int bring_up(const char *recipe_name, const char *assets_dir,
                    int do_reset, sc1233_spi **spi_out, sc1233_gpio **gpio_out,
                    bringup_info *info, char *err, size_t err_len) {
    char aerr[180]; /* keeps "cannot list FT4222 B: %s" within err[256] */

    sc1233_assets assets;
    if (sc1233_assets_load(assets_dir, &assets, err, err_len) != 0) {
        return -1;
    }
    sc1233_recipe recipe = sc1233_host_recipe(recipe_name);

    if (do_reset) {
        sc1233_heal_reset();
    }

    size_t n = 0;
    if (sc1233_list_locations(1, NULL, 0, &n, err, err_len) != 0) {
        sc1233_assets_free(&assets);
        return -1;
    }
    uint32_t *a_locs = (uint32_t *)calloc(n ? n : 1, sizeof(uint32_t));
    if (a_locs == NULL ||
        sc1233_list_locations(1, a_locs, n, &n, err, err_len) != 0) {
        free(a_locs);
        sc1233_assets_free(&assets);
        return -1;
    }
    size_t bn = 0;
    uint32_t *b_locs = NULL;
    if (sc1233_list_locations(0, NULL, 0, &bn, aerr, sizeof(aerr)) != 0) {
        snprintf(err, err_len, "cannot list FT4222 B: %s", aerr);
        free(a_locs);
        sc1233_assets_free(&assets);
        return -1;
    }
    if (bn != 0) {
        b_locs = (uint32_t *)calloc(bn, sizeof(uint32_t));
        if (b_locs == NULL ||
            sc1233_list_locations(0, b_locs, bn, &bn, aerr, sizeof(aerr)) != 0) {
            free(b_locs);
            free(a_locs);
            sc1233_assets_free(&assets);
            return -1;
        }
    }

    if (n == 0) {
        snprintf(err, err_len,
                 "no FT4222 A interface found — is another process holding it?");
        free(b_locs);
        free(a_locs);
        sc1233_assets_free(&assets);
        return -1;
    }

    for (size_t i = 0; i < n; i++) {
        int gpio_loc = sc1233_pick_gpio_loc(a_locs[i], b_locs, bn);
        if (gpio_loc < 0) {
            continue;
        }
        sc1233_spi *spi = NULL;
        sc1233_gpio *gpio = NULL;
        spi = sc1233_open_spi(a_locs[i], aerr, sizeof(aerr));
        if (spi == NULL) {
            fprintf(stderr, "SC1233: open_spi loc=%u failed: %s\n",
                    (unsigned)a_locs[i], aerr);
            continue;
        }
        gpio = sc1233_open_gpio((uint32_t)gpio_loc, aerr, sizeof(aerr));
        if (gpio == NULL) {
            fprintf(stderr, "SC1233: open_gpio loc=%u failed: %s\n",
                    (unsigned)gpio_loc, aerr);
            sc1233_close_quiet(spi, NULL);
            continue;
        }
        if (sc1233_chipboot(spi, gpio, &recipe, 1.0, &info->boot, aerr,
                            sizeof(aerr)) != 0) {
            fprintf(stderr, "SC1233: chipboot spi=%u gpio=%u failed: %s\n",
                    (unsigned)a_locs[i], (unsigned)gpio_loc, aerr);
            sc1233_close_quiet(spi, gpio);
            continue;
        }
        if (!info->boot.ok) {
            fprintf(stderr, "SC1233: chipboot spi=%u failed: %s\n",
                    (unsigned)a_locs[i], info->boot.chip_status);
            sc1233_close_quiet(spi, gpio);
            continue;
        }
        if (sc1233_setup_seq(spi, &assets, &info->seq, aerr, sizeof(aerr)) != 0) {
            fprintf(stderr, "SC1233: setup_seq spi=%u failed: %s\n",
                    (unsigned)a_locs[i], aerr);
            sc1233_close_quiet(spi, gpio);
            continue;
        }
        if (!info->seq.ok) {
            fprintf(stderr, "SC1233: setup_seq spi=%u failed: %s\n",
                    (unsigned)a_locs[i], info->seq.fail);
            sc1233_close_quiet(spi, gpio);
            continue;
        }
        if (sc1233_rs_start_kick(spi, &info->start, aerr, sizeof(aerr)) != 0) {
            fprintf(stderr, "SC1233: rs_start spi=%u failed: %s\n",
                    (unsigned)a_locs[i], aerr);
            sc1233_close_quiet(spi, gpio);
            continue;
        }
        if (!info->start.ok) {
            fprintf(stderr, "SC1233: rs_start spi=%u failed: %s\n",
                    (unsigned)a_locs[i], info->start.fail);
            sc1233_close_quiet(spi, gpio);
            continue;
        }
        if (!sc1233_arm_detout_trigger(gpio, 3)) {
            fprintf(stderr, "SC1233: continuing without GPIO trigger arm\n");
        }
        info->recipe = recipe_name;
        info->spi_loc = a_locs[i];
        info->gpio_loc = (uint32_t)gpio_loc;
        info->order = recipe.order;
        info->ab_ms = recipe.ab_ms;
        *spi_out = spi;
        *gpio_out = gpio;
        free(b_locs);
        free(a_locs);
        sc1233_assets_free(&assets);
        return 0;
    }

    snprintf(err, err_len, "SC1233 bring-up failed on all pairs");
    free(b_locs);
    free(a_locs);
    sc1233_assets_free(&assets);
    return -1;
}

static void print_bringup(const bringup_info *info) {
    printf("recipe:      %s (gpio_order=%s ab_ms=%.1f)\n", info->recipe,
           info->order, info->ab_ms);
    printf("spi_loc:     %u\n", (unsigned)info->spi_loc);
    printf("gpio_loc:    %u\n", (unsigned)info->gpio_loc);
    printf("chipboot:    ok=%d chip_status=%s chip_id_byte=0x%02x f6=",
           info->boot.ok, info->boot.chip_status, info->boot.chip_id_byte);
    for (size_t i = 0; i < info->boot.f6_len; i++) {
        printf("%02x", info->boot.f6[i]);
    }
    printf("\n");
    printf("crc_20000:   got=%#06x expect=%#06x ok=%d\n",
           (unsigned)info->seq.crc20000_got, (unsigned)info->seq.crc20000_expect,
           info->seq.crc20000_ok);
    printf("crc_30000:   got=%#06x expect=%#06x ok=%d\n",
           (unsigned)info->seq.crc30000_got, (unsigned)info->seq.crc30000_expect,
           info->seq.crc30000_ok);
    printf("rs_start:    ok=%d", info->start.ok);
    if (info->start.fail != NULL) {
        printf(" fail=%s", info->start.fail);
    }
    printf(" status_05=");
    for (size_t i = 0; i < info->start.status_05_len; i++) {
        printf("%02x", info->start.status_05[i]);
    }
    printf("\n");
}

static int cmd_ls(void) {
    char err[256];
    size_t n = 0;
    if (sc1233_list_locations(1, NULL, 0, &n, err, sizeof(err)) != 0) {
        fprintf(stderr, "ls failed: %s\n", err);
        return 1;
    }
    uint32_t *a_locs = (uint32_t *)calloc(n ? n : 1, sizeof(uint32_t));
    size_t an = n;
    if (a_locs == NULL ||
        sc1233_list_locations(1, a_locs, n, &an, err, sizeof(err)) != 0) {
        free(a_locs);
        fprintf(stderr, "ls failed: %s\n", err);
        return 1;
    }
    size_t bn = 0;
    sc1233_list_locations(0, NULL, 0, &bn, err, sizeof(err));
    uint32_t *b_locs = (uint32_t *)calloc(bn ? bn : 1, sizeof(uint32_t));
    if (b_locs == NULL || bn == 0) {
        free(b_locs);
        b_locs = NULL;
    } else if (sc1233_list_locations(0, b_locs, bn, &bn, err, sizeof(err)) !=
               0) {
        free(b_locs);
        b_locs = NULL;
        bn = 0;
    }

    printf("FT4222 A (SPI):  ");
    if (an == 0) {
        printf("none");
    }
    for (size_t i = 0; i < an; i++) {
        printf("%s%u", i ? ", " : "", (unsigned)a_locs[i]);
    }
    printf("\nFT4222 B (GPIO): ");
    if (bn == 0) {
        printf("none");
    }
    for (size_t i = 0; i < bn; i++) {
        printf("%s%u", i ? ", " : "", (unsigned)b_locs[i]);
    }
    printf("\npresent: %s\n", an ? "true" : "false");
    free(a_locs);
    free(b_locs);
    return an ? 0 : 1;
}

static int cmd_init(const char *recipe, const char *assets_dir, int no_reset) {
    char err[256];
    bringup_info info;
    memset(&info, 0, sizeof(info));
    sc1233_spi *spi = NULL;
    sc1233_gpio *gpio = NULL;
    int rc = bring_up(recipe, assets_dir, !no_reset, &spi, &gpio, &info, err,
                      sizeof(err));
    sc1233_close_quiet(spi, gpio);
    if (rc != 0) {
        fprintf(stderr, "init failed: %s\n", err);
        return 1;
    }
    print_bringup(&info);
    printf("init: ok (handles closed)\n");
    return 0;
}

static void consume_frame(sc1233_spi *spi, const char *label, int edge_no) {
    char err[256];
    uint8_t rd[4];
    uint8_t rx = 0;
    sc1233_pack_read(SC1233_STATUS_REG, rd);
    if (sc1233_spi_exchange(spi, rd, sizeof(rd), &rx, 1, err, sizeof(err)) !=
        0) {
        fprintf(stderr, "[%s] status read failed: %s\n", clock_str(), err);
        return;
    }
    uint8_t regs[SC1233_FIFO_FRAME_LEN];
    if (sc1233_read_distance_regs(spi, regs, err, sizeof(err)) != 0) {
        fprintf(stderr, "[%s] register window failed: %s\n", clock_str(), err);
        return;
    }
    uint8_t fifo[SC1233_FIFO_FRAME_LEN];
    if (sc1233_read_fifo_frame(spi, fifo, sizeof(fifo), err, sizeof(err)) !=
        0) {
        fprintf(stderr, "[%s] FIFO read failed: %s\n", clock_str(), err);
        return;
    }
    sc1233_frame frame;
    sc1233_parse_distance_frame(regs, sizeof(regs), SC1233_DEFAULT_PEAK_MIN,
                                &frame);
    printf("[%s] %s edge=%d person=%s distance=%u peak=%u valid_slots=%d",
           clock_str(), label, edge_no, frame.person ? "true" : "false",
           (unsigned)frame.distance, (unsigned)frame.peak, frame.valid_slots);
    printf(" dists=[%u,%u,%u,%u,%u]", (unsigned)frame.dists[0],
           (unsigned)frame.dists[1], (unsigned)frame.dists[2],
           (unsigned)frame.dists[3], (unsigned)frame.dists[4]);
    printf(" peaks=[%u,%u,%u,%u,%u]\n", (unsigned)frame.peaks[0],
           (unsigned)frame.peaks[1], (unsigned)frame.peaks[2],
           (unsigned)frame.peaks[3], (unsigned)frame.peaks[4]);
}

static int cmd_watch_detout(const char *recipe, const char *assets_dir,
                            double seconds, double poll_hz) {
    char err[256];
    bringup_info info;
    memset(&info, 0, sizeof(info));
    sc1233_spi *spi = NULL;
    sc1233_gpio *gpio = NULL;
    if (bring_up(recipe, assets_dir, 1, &spi, &gpio, &info, err,
                 sizeof(err)) != 0) {
        fprintf(stderr, "watch-detout failed: %s\n", err);
        return 1;
    }
    printf("armed spi=%u gpio=%u recipe=%s order=%s ab_ms=%.1f\n",
           (unsigned)info.spi_loc, (unsigned)info.gpio_loc, info.recipe,
           info.order, info.ab_ms);

    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_handler = on_sigint;
    sigaction(SIGINT, &sa, NULL);

    double period = 1000.0 / (poll_hz < 5.0 ? 5.0 : poll_hz);
    double deadline = (seconds > 0) ? now_ms() + seconds * 1000.0 : 0.0;
    long samples = 0, edges = 0;
    int last_p3 = -1;
    double last_beat = now_ms();
    int rc = 0;

    while (!g_stop) {
        if (deadline > 0 && now_ms() >= deadline) {
            break;
        }
        uint8_t p3 = 0;
        if (sc1233_gpio_read(gpio, 3, &p3, err, sizeof(err)) != 0) {
            fprintf(stderr, "gpio read failed: %s\n", err);
            rc = 1;
            break;
        }
        samples++;
        int rising = (last_p3 >= 0 && p3 != last_p3 && p3 == 1);
        if (rising) {
            edges++;
            consume_frame(spi, "rising", (int)edges);
            if (sc1233_gpio_read(gpio, 3, &p3, err, sizeof(err)) != 0) {
                p3 = 1; /* frame read cleared the latch; keep watching */
            }
        } else if (sc1233_detout_trigger_rising(gpio, 3)) {
            edges++;
            consume_frame(spi, "queue", (int)edges);
            if (sc1233_gpio_read(gpio, 3, &p3, err, sizeof(err)) != 0) {
                p3 = 1;
            }
        }
        last_p3 = p3;
        double now = now_ms();
        if (now - last_beat >= 5000.0) {
            last_beat = now;
            printf("[%s] heartbeat samples=%ld edges=%ld p3=%u\n", clock_str(),
                   samples, edges, (unsigned)p3);
        }
        ms_sleep(period);
    }
    printf("stopped: samples=%ld edges=%ld\n", samples, edges);
    sc1233_close_quiet(spi, gpio);
    return rc;
}

static int cmd_read_distance(const char *recipe, const char *assets_dir) {
    char err[256];
    bringup_info info;
    memset(&info, 0, sizeof(info));
    sc1233_spi *spi = NULL;
    sc1233_gpio *gpio = NULL;
    if (bring_up(recipe, assets_dir, 1, &spi, &gpio, &info, err,
                 sizeof(err)) != 0) {
        fprintf(stderr, "read-distance failed: %s\n", err);
        return 1;
    }
    uint8_t rd[4];
    uint8_t rx = 0;
    sc1233_pack_read(SC1233_STATUS_REG, rd);
    int rc = 0;
    if (sc1233_spi_exchange(spi, rd, sizeof(rd), &rx, 1, err, sizeof(err)) !=
        0) {
        fprintf(stderr, "status read failed: %s\n", err);
        rc = 1;
        goto done;
    }
    uint8_t regs[SC1233_FIFO_FRAME_LEN];
    if (sc1233_read_distance_regs(spi, regs, err, sizeof(err)) != 0) {
        fprintf(stderr, "register window failed: %s\n", err);
        rc = 1;
        goto done;
    }
    uint8_t fifo[SC1233_FIFO_FRAME_LEN];
    if (sc1233_read_fifo_frame(spi, fifo, sizeof(fifo), err, sizeof(err)) !=
        0) {
        fprintf(stderr, "FIFO read failed: %s\n", err);
        rc = 1;
        goto done;
    }
    sc1233_frame frame;
    sc1233_parse_distance_frame(regs, sizeof(regs), SC1233_DEFAULT_PEAK_MIN,
                                &frame);
    printf("spi_loc:     %u\n", (unsigned)info.spi_loc);
    printf("gpio_loc:    %u\n", (unsigned)info.gpio_loc);
    printf("recipe:      %s (gpio_order=%s ab_ms=%.1f)\n", info.recipe,
           info.order, info.ab_ms);
    printf("person:      %s\n", frame.person ? "true" : "false");
    printf("valid_slots: %d\n", frame.valid_slots);
    printf("distance:    %u\n", (unsigned)frame.distance);
    printf("peak:        %u\n", (unsigned)frame.peak);
    printf("dists:       [%u,%u,%u,%u,%u]\n", (unsigned)frame.dists[0],
           (unsigned)frame.dists[1], (unsigned)frame.dists[2],
           (unsigned)frame.dists[3], (unsigned)frame.dists[4]);
    printf("peaks:       [%u,%u,%u,%u,%u]\n", (unsigned)frame.peaks[0],
           (unsigned)frame.peaks[1], (unsigned)frame.peaks[2],
           (unsigned)frame.peaks[3], (unsigned)frame.peaks[4]);
    printf("regs_len:    %d\n", SC1233_FIFO_FRAME_LEN);
    printf("fifo_len:    %d\n", SC1233_FIFO_FRAME_LEN);

done:
    sc1233_close_quiet(spi, gpio);
    return rc;
}

static void usage(const char *prog) {
    printf(
        "usage: %s [-v] <command> [options]\n"
        "\n"
        "commands:\n"
        "  ls                        list FT4222 A (SPI) / B (GPIO) locations\n"
        "  init [--recipe R]         chipboot + setup_seq + rs_start, then close\n"
        "  watch-detout [--seconds N]  stream DETOUT P3 rising edges + frames\n"
        "  read-distance             one parsed distance frame\n"
        "\n"
        "options:\n"
        "  --recipe p0_p1_5|board_a|board_b   host recipe (default: board_a)\n"
        "  --assets DIR                 A02 asset directory (default: ./assets)\n"
        "  --no-reset                   skip heal_reset() (init only)\n"
        "  --poll-hz HZ                 watch-detout poll rate (default: 200)\n",
        prog);
}

int main(int argc, char **argv) {
    static struct option long_opts[] = {
        {"recipe", required_argument, 0, 'r'},
        {"assets", required_argument, 0, 'a'},
        {"no-reset", no_argument, 0, 'n'},
        {"seconds", required_argument, 0, 's'},
        {"poll-hz", required_argument, 0, 'p'},
        {"help", no_argument, 0, 'h'},
        {0, 0, 0, 0},
    };

    const char *recipe = "board_a";
    const char *assets_dir = "assets";
    int no_reset = 0;
    double seconds = 0.0;
    double poll_hz = 200.0;

    const char *cmd = NULL;
    int opt;
    while ((opt = getopt_long(argc, argv, "r:a:ns:p:h", long_opts, NULL)) !=
           -1) {
        switch (opt) {
            case 'r':
                recipe = optarg;
                break;
            case 'a':
                assets_dir = optarg;
                break;
            case 'n':
                no_reset = 1;
                break;
            case 's':
                seconds = atof(optarg);
                break;
            case 'p':
                poll_hz = atof(optarg);
                break;
            case 'h':
                usage(argv[0]);
                return 0;
            default:
                usage(argv[0]);
                return 2;
        }
    }
    if (optind < argc) {
        cmd = argv[optind++];
    }
    if (cmd == NULL) {
        usage(argv[0]);
        return 2;
    }
    if (strcmp(cmd, "ls") == 0) {
        return cmd_ls();
    }
    if (strcmp(cmd, "init") == 0) {
        return cmd_init(recipe, assets_dir, no_reset);
    }
    if (strcmp(cmd, "watch-detout") == 0) {
        return cmd_watch_detout(recipe, assets_dir, seconds, poll_hz);
    }
    if (strcmp(cmd, "read-distance") == 0) {
        return cmd_read_distance(recipe, assets_dir);
    }
    fprintf(stderr, "unknown command: %s\n", cmd);
    usage(argv[0]);
    return 2;
}
