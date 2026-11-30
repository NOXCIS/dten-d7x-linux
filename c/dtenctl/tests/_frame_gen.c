
#include "dten_peer.h"
#include <stdio.h>
static void dump(const uint8_t *f, size_t n) { for (size_t i=0;i<n;i++) printf("%02x", f[i]); printf("\n"); }
int main(void) {
  uint8_t f[64], w[64]; size_t n, wn;
  dten_frame_poweron(f, sizeof f, &n); dump(f, n);
  dten_frame_who(f, sizeof f, &n); dump(f, n);
  dten_frame_blset(f, sizeof f, &n, 0); dump(f, n);
  dten_frame_blset(f, sizeof f, &n, 100); dump(f, n);
  dten_frame_blget(f, sizeof f, &n); dump(f, n);
  dten_frame_blset(f, sizeof f, &n, 0); dten_wrap_serial_envelope(w, sizeof w, f, n, &wn); dump(w, wn);
  dten_frame_blset(f, sizeof f, &n, 80); dten_wrap_serial_envelope(w, sizeof w, f, n, &wn); dump(w, wn);
  dten_frame_blget(f, sizeof f, &n); dten_wrap_serial_envelope(w, sizeof w, f, n, &wn); dump(w, wn);
  return 0;
}
