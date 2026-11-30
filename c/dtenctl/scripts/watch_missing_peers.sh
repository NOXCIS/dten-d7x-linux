#!/bin/sh
# After AC cycle: poll until missing BLSET/HID peers appear (or 10 min).
# Needles: CH567/569 HID 351e:0259/025a/0264, USBPORT 1a86:55d3, Prolific 067b.
set -eu
LOG="${LOG:-$HOME/ac_cycle_usb.log}"
deadline=$(( $(date +%s) + 600 ))
{
  echo "=== $(date -Iseconds) start ==="
  lsusb
  echo "--- needles ---"
} >>"$LOG"

while [ "$(date +%s)" -lt "$deadline" ]; do
  found=""
  lsusb -d 351e:0259 >/dev/null 2>&1 && found="${found} 351e:0259"
  lsusb -d 351e:025a >/dev/null 2>&1 && found="${found} 351e:025a"
  lsusb -d 351e:0264 >/dev/null 2>&1 && found="${found} 351e:0264"
  lsusb -d 1a86:55d3 >/dev/null 2>&1 && found="${found} 1a86:55d3"
  lsusb | grep -qi '067b:' && found="${found} 067b"
  if [ -n "$found" ]; then
    echo "$(date -Iseconds) HIT:$found" | tee -a "$LOG"
    lsusb | tee -a "$LOG"
    dtenctl ls 2>/dev/null | tee -a "$LOG" || true
    exit 0
  fi
  echo "$(date -Iseconds) still absent" >>"$LOG"
  sleep 5
done
echo "$(date -Iseconds) timeout — peers still absent" | tee -a "$LOG"
lsusb >>"$LOG"
exit 1
