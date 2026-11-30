/*
 * generate-vectors.c - golden DSP vectors for the Rust dten-mic port.
 *
 * This harness compiles the REAL C implementation by including
 * dten-mic.c with `main` renamed, then drives the untouched
 * process_packet/ring_pop paths with synthetic packets. The only transcribed
 * math is the writer_thread interpolation snippet (marked below), which C
 * keeps inline in its thread body.
 *
 * Build (from anywhere):
 *   gcc -O2 -Wall -o generate-vectors generate-vectors.c \
 *       -lasound -lusb-1.0 -lpthread
 * Run:
 *   ./generate-vectors > synthetic-vectors.json
 *
 * The output must byte-match the committed synthetic-vectors.json; the
 * test-dten-mic.sh gate regenerates and diffs it to prove the fixture stays
 * reproducible from a clean checkout.
 */
#define main dten_mic_original_main
/* C reference removed; vectors pre-generated */
#undef main

#include <inttypes.h>

#define PKTS 8
#define FRAMES_PER_PKT 7

static uint32_t lcg_state = 0x12345678u;

/* Deterministic LCG spread across the interesting ranges: mid-scale
 * positives/negatives (linear interpolation cases), near-clip values. */
static uint16_t
next_sample(void)
{
	lcg_state = lcg_state * 1664525u + 1013904223u;
	int32_t v = (int32_t)(lcg_state % 40001u) - 20000;
	return (uint16_t)(int16_t)v;
}

int
main(void)
{
	static struct context ctx;
	static uint8_t packets[PKTS][FRAMES_PER_PKT * DTEN_FRAME_BYTES];

	for (int p = 0; p < PKTS; p++) {
		for (int f = 0; f < FRAMES_PER_PKT; f++) {
			for (int c = 0; c < DTEN_CHANNELS; c++) {
				int16_t v;
				/* Silence: decodes to the XOR key itself. */
				if (p == 0 && f == 0) {
					v = 0;
				/* Clipping after the 16x gain. The planted
				 * wire value must be the XOR complement of
				 * the intended decoded sample, so unmask
				 * recovers +2100 / -2100. */
				} else if (p == 0 && f == 1 &&
					   c == DTEN_MIX_CHANNEL) {
					v = (int16_t)(0xABCD ^
						      (uint16_t)2100);
				} else if (p == 0 && f == 2 &&
					   c == DTEN_MIX_CHANNEL) {
					v = (int16_t)(0xABCD ^
						      (uint16_t)-2100);
				/* Loudest-mode tie: after unmask every
				 * channel is +/-12345 (equal magnitude), so
				 * the strict-greater loop must pick ch 0. */
				} else if (p == 1 && f == 3) {
					uint16_t decoded =
					    (c % 2 == 0) ? (uint16_t)12345
							 : (uint16_t)-12345;
					v = (int16_t)(decoded ^
						      dten_xor_key[c % 3]);
				/* Negative-average truncation toward zero:
				 * after unmask every channel is -7. */
				} else if (p == 2 && f == 4) {
					v = (int16_t)((uint16_t)-7 ^
						      dten_xor_key[c % 3]);
				} else {
					v = (int16_t)next_sample();
				}
				uint16_t u = (uint16_t)v;
				packets[p][f * DTEN_FRAME_BYTES + c * 2 + 0] =
				    u & 0xff;
				packets[p][f * DTEN_FRAME_BYTES + c * 2 + 1] =
				    u >> 8;
			}
		}
	}

	printf("{\n");
	printf("  \"sample_rate\": %d,\n", DTEN_RATE);
	printf("  \"channels\": %d,\n", DTEN_CHANNELS);
	printf("  \"frame_bytes\": %d,\n", DTEN_FRAME_BYTES);
	printf("  \"gain\": %d,\n", DTEN_GAIN);
	printf("  \"packets\": [");
	for (int p = 0; p < PKTS; p++) {
		printf("%s", p ? ", \"" : "\"");
		for (size_t b = 0; b < sizeof(packets[p]); b++) {
			printf("%02x", packets[p][b]);
		}
		printf("\"");
	}
	printf("],\n");

	/* Decoded stereo pairs per mix mode: push every packet through the
	 * real process_packet, then drain the real ring. */
	printf("  \"mix\": {\n");
	for (int mix = 0; mix <= 3; mix++) {
		memset(&ctx, 0, sizeof(ctx));
		ctx.mix = mix;
		for (int p = 0; p < PKTS; p++) {
			process_packet(&ctx, packets[p], sizeof(packets[p]));
		}
		printf("    \"%d\": [", mix);
		int16_t l, r;
		int first = 1;
		while (ring_pop(&ctx, &l, &r)) {
			printf("%s[%d, %d]", first ? "" : ", ", l, r);
			first = 0;
		}
		printf("]%s\n", mix < 3 ? "," : "");
	}
	printf("  },\n");

	/* Resampled 48 kHz stream for mix 0 (the daemon default). The three
	 * samples per frame below are the writer_thread interpolation copied
	 * verbatim; everything upstream is the real implementation. */
	memset(&ctx, 0, sizeof(ctx));
	for (int p = 0; p < PKTS; p++) {
		process_packet(&ctx, packets[p], sizeof(packets[p]));
	}
	printf("  \"resampled_mix0\": [");
	int16_t l, r, prev_l = 0, prev_r = 0;
	int have_prev = 0;
	int first = 1;
	while (ring_pop(&ctx, &l, &r)) {
		int16_t p_l = have_prev ? prev_l : l;
		int16_t p_r = have_prev ? prev_r : r;
		int16_t o0l = (int16_t)(p_l + (l - p_l) / 3);
		int16_t o0r = (int16_t)(p_r + (r - p_r) / 3);
		int16_t o1l = (int16_t)(p_l + 2 * (l - p_l) / 3);
		int16_t o1r = (int16_t)(p_r + 2 * (r - p_r) / 3);
		printf("%s[%d, %d], [%d, %d], [%d, %d]",
		       first ? "" : ", ", o0l, o0r, o1l, o1r, l, r);
		prev_l = l;
		prev_r = r;
		have_prev = 1;
		first = 0;
	}
	printf("]\n}\n");
	return 0;
}
