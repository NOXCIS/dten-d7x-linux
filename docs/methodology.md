# Methodology and legal boundary

Work in this repository was done on **hardware the operator owns**, using
software already present on that hardware (factory image / OTA packages
delivered to the device). The goal is interoperability under a custom Linux
OS, not circumvention of DRM or cloud licensing.

## What was done

1. Inventory USB/serial peers on wiped D7X OPS hosts.  
2. Recover protocols from Windows services (`DTENMotion`, `DTENOTA`, …) via
   static analysis (Ghidra / IDA) and live probes.  
3. Reimplement transports in new C and Rust (see [CLEANROOM.md](../CLEANROOM.md)).  
4. Prove behavior with offline frame tests and on-device checks (radar init,
   `BLSET` power draw, mic capture).  

## What is not published

- Full OTA trees, `.exe` / `.dll` / `.sys`, IDA databases, Hex-Rays dumps  
- Room audio/video captures or personally identifying fleet data  
- Orbit account / private download URL material  

## How to extend safely

Prefer documenting wire formats and writing new code. If you extract setup
tables from your own `DTENMotion` / OTA image, verify CRC and SHA-256 against
`assets/SHA256SUMS.txt` before flashing the radar windows.
