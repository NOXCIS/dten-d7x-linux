#ifndef DTEN_HID_H
#define DTEN_HID_H

#include <stddef.h>
#include <stdint.h>

#define DTEN_VID_WCH 0x351e

/* CH569 power report: F5 04 0B 0C <on> 5F (A43 / DTENShare decompile). */
int dten_ch569_power(int on);

/* Find first hidraw node under WCH VID 351e (0264/025a/0259). */
int dten_find_hidraw_wch(char *path, size_t path_cap);

#endif
