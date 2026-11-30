#include "dten_peer.h"

#include <string.h>

uint8_t dten_hdr_checksum(uint8_t value)
{
	uint8_t v = value & 0xff;
	uint8_t out = 0;

	out |= ((v >> 0) & 1u) << 7;
	out |= ((v >> 1) & 1u) << 6;
	out |= ((v >> 2) & 1u) << 5;
	out |= (v >> 3) & 0x1fu;
	return out;
}

int dten_build_peer_frame(uint8_t *out, size_t out_cap, size_t frame_len,
                          const uint8_t *payload, size_t payload_len)
{
	size_t n;
	uint8_t raw;

	if (frame_len < 2 || out_cap < frame_len)
		return -1;

	memset(out, 0, frame_len);
	out[0] = (uint8_t)frame_len;
	if (payload_len > frame_len - 2)
		payload_len = frame_len - 2;
	memcpy(out + 2, payload, payload_len);

	n = 0;
	while (n < frame_len - 2 && out[2 + n] != 0)
		n++;
	raw = (uint8_t)((n & 0x1fu) << 3);
	out[1] = dten_hdr_checksum(raw);
	return (int)frame_len;
}

int dten_frame_poweron(uint8_t *out, size_t out_cap, size_t *out_len)
{
	static const uint8_t payload[] = "POWERON";
	int n;

	n = dten_build_peer_frame(out, out_cap, 0x29, payload, sizeof(payload));
	if (n < 0)
		return n;
	if (out_len)
		*out_len = (size_t)n;
	return 0;
}

int dten_frame_who(uint8_t *out, size_t out_cap, size_t *out_len)
{
	static const uint8_t payload[] = { 0x01, 'W', 'H', 'O' };
	int n;

	n = dten_build_peer_frame(out, out_cap, 0x10, payload, sizeof(payload));
	if (n < 0)
		return n;
	if (out_len)
		*out_len = (size_t)n;
	return 0;
}

int dten_frame_blset(uint8_t *out, size_t out_cap, size_t *out_len, uint8_t level)
{
	uint8_t payload[8];
	int n;

	memcpy(payload, "BLSET:", 6);
	payload[6] = level;
	payload[7] = 0;
	n = dten_build_peer_frame(out, out_cap, 0x15, payload, 7);
	if (n < 0)
		return n;
	if (out_len)
		*out_len = (size_t)n;
	return 0;
}

int dten_frame_blget(uint8_t *out, size_t out_cap, size_t *out_len)
{
	static const uint8_t payload[] = "BLGET";
	int n;

	n = dten_build_peer_frame(out, out_cap, 0x15, payload, sizeof(payload) - 1);
	if (n < 0)
		return n;
	if (out_len)
		*out_len = (size_t)n;
	return 0;
}

int dten_wrap_serial_envelope(uint8_t *out, size_t out_cap,
                              const uint8_t *frame, size_t frame_len,
                              size_t *out_len)
{
	uint8_t sum = 0;

	if (!out || !frame || frame_len == 0 || frame_len > 26 || out_cap < 32)
		return -1;
	memset(out, 0, 32);
	out[0] = 0x02;
	out[1] = 0x05;
	out[2] = 0x20;
	out[3] = frame[0];
	memcpy(out + 4, frame, frame_len);
	out[30] = 0x7e;
	for (size_t i = 0; i < 31; i++)
		sum = (uint8_t)(sum + out[i]);
	out[31] = sum;
	if (out_len)
		*out_len = 32;
	return 0;
}
