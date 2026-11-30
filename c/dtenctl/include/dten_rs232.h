#ifndef DTEN_RS232_H
#define DTEN_RS232_H

#include <stddef.h>
#include <stdint.h>

#define DTEN_RS232_FRAME_LEN 7

extern const uint8_t DTEN_RS232_SLEEP[DTEN_RS232_FRAME_LEN];
extern const uint8_t DTEN_RS232_WAKE[DTEN_RS232_FRAME_LEN];
extern const uint8_t DTEN_RS232_STATUS[5];

#endif
