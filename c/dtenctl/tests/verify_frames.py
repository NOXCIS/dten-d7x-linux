#!/usr/bin/env python3
"""Compare dtenctl C frames to display_agent/dten_panel.py (A05 catalog)."""
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "display_agent"))
from dten_panel import (  # noqa: E402
    build_blget,
    build_blset,
    build_peer_frame,
    build_serial_envelope,
)

CASES = [
    ("POWERON", build_peer_frame(b"POWERON", frame_len=0x29)),
    ("WHO", build_peer_frame(b"\x01WHO", frame_len=0x10)),
    ("BLSET:0", build_blset(0)),
    ("BLSET:100", build_blset(100)),
    ("BLGET", build_blget()),
    ("BLSET:0-env", build_serial_envelope(build_blset(0))),
    ("BLSET:80-env", build_serial_envelope(build_blset(80))),
    ("BLGET-env", build_serial_envelope(build_blget())),
]

C_SRC = r"""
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
"""

def main() -> int:
    dtenctl = ROOT / "dtenctl"
    c_file = dtenctl / "tests" / "_frame_gen.c"
    c_file.parent.mkdir(exist_ok=True)
    c_file.write_text(C_SRC)
    out_bin = dtenctl / "tests" / "_frame_gen"
    subprocess.run(
        ["cc", "-Iinclude", "-O2", "-o", str(out_bin), str(c_file), str(dtenctl / "src" / "peer_frame.c")],
        cwd=dtenctl,
        check=True,
    )
    proc = subprocess.run([str(out_bin)], check=True, capture_output=True, text=True)
    lines = proc.stdout.splitlines()
    ok = True
    for (name, py_bytes), c_line in zip(CASES, lines):
        py_hex = py_bytes.hex()
        if py_hex != c_line:
            print(f"FAIL {name}\n  py: {py_hex}\n  c:  {c_line}")
            ok = False
        else:
            print(f"OK   {name} ({len(py_bytes)} B)")
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
