#ifndef DTEN_PEER_H
#define DTEN_PEER_H

#include <stddef.h>
#include <stdint.h>

/* DTENOTA 0x140116e30 header checksum (matches display_agent/dten_panel.py). */
uint8_t dten_hdr_checksum(uint8_t raw);

/* Build fixed-length 3458 peer frame: [len][hdr][payload…][zero pad]. */
int dten_build_peer_frame(uint8_t *out, size_t out_cap, size_t frame_len,
                          const uint8_t *payload, size_t payload_len);

/* Catalog frames from A05 / A43 (verified hex prefixes). */
int dten_frame_poweron(uint8_t *out, size_t out_cap, size_t *out_len);
int dten_frame_who(uint8_t *out, size_t out_cap, size_t *out_len);
int dten_frame_blset(uint8_t *out, size_t out_cap, size_t *out_len, uint8_t level);
int dten_frame_blget(uint8_t *out, size_t out_cap, size_t *out_len);

/* Wrap a <=26-byte 3458 frame in DTENOTA's 32-byte PC-serial envelope:
 * 02 05 20 <frame_len> <frame padded to 26> 7e <sum8(first 31)>. */
int dten_wrap_serial_envelope(uint8_t *out, size_t out_cap,
                              const uint8_t *frame, size_t frame_len,
                              size_t *out_len);

#endif
