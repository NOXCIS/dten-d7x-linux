/* Per-board bring-up recipes (host_recipe):
 *   P0_P1_5  -> GPIO0→1 (p0_p1), ab_ms = 5   (unified DTEN recipe)
 *   BOARD_B -> GPIO0→1 (p0_p1), ab_ms = 20  (legacy)
 *   else     -> GPIO1→0 (p1_p0), ab_ms = 5   (legacy, incl. BOARD_A)
 */

#include <string.h>

#include "sc1233.h"

sc1233_recipe sc1233_host_recipe(const char *room_name) {
    char name[64] = {0};
    if (room_name != NULL) {
        size_t out = 0;
        int seen = 0; /* strip() semantics: skip leading blanks */
        for (size_t i = 0; room_name[i] != '\0'; i++) {
            char c = room_name[i];
            if (!seen && (c == ' ' || c == '\t' || c == '\n' || c == '\r')) {
                continue;
            }
            seen = 1;
            if (c >= 'a' && c <= 'z') {
                c = (char)(c - 'a' + 'A');
            }
            if (out < sizeof(name) - 1) {
                name[out++] = c;
            }
        }
        name[out] = '\0';
    }
    /* Trim trailing whitespace (Python: strip().upper()). */
    size_t len = strlen(name);
    while (len > 0 && (name[len - 1] == ' ' || name[len - 1] == '\t')) {
        name[--len] = '\0';
    }

    sc1233_recipe r;
    if (strcmp(name, "P0_P1_5") == 0) {
        r.order = "p0_p1";
        r.ab_ms = 5.0;
    } else if (strcmp(name, "BOARD_B") == 0) {
        r.order = "p0_p1";
        r.ab_ms = 20.0;
    } else {
        r.order = "p1_p0";
        r.ab_ms = 5.0;
    }
    return r;
}
