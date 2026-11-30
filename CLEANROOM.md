# DTEN → Linux clean-room policy

Goal: run a **custom Linux OS** on owned DTEN D7X panels with working
equivalents of Windows DTEN mic/camera/presence/backlight behavior — not by
redistributing or loading vendor binaries.

## Allowed

- Reverse-engineer Windows DTEN binaries already present on hardware you own
  (device/OTA images).
- Document wire formats, USB/HID/serial protocols, DSP stage order, and table
  sizes from those dumps.
- Write **new** C/Rust code that implements the same external behavior on Linux
  (ALSA/PipeWire, V4L2/UVC, hidraw, OPS serial).
- Use open libraries/models with compatible licenses (e.g. WebRTC APM sources,
  DeepFilterNet open weights) configured to match observed `audiocfg.ini`
  parameters — never the Windows `deepfilter.dll` / OpenVINO plugin tree.

## Not allowed

- Shipping or dynamically loading `Beamformer.dll`, `deepfilter.dll`,
  `PeopleRegionDetect.dll`, `DTEN.Camera.dll`, OpenVINO/`clDNN*`, or other
  proprietary Windows blobs.
- Wine/Proton wrappers that execute those DLLs as the product path.
- Redistributing full OTA payloads, Zoom/DTEN client binaries, or model blobs
  of unclear license.
- Circumventing cloud licensing, DRM, or third-party meeting-client ToS.

## Workflow

1. Analyze the binary → exports, strings, call graph, decompile Init/Process.
2. Record I/O sizes, tables, and stage order.
3. Port a Linux crate/tool that matches the observed contract.
4. Golden-test with synthetic / consented empty-room captures — no room audio
   or faces committed to git.
5. Gate production defaults on proven bridge/UVC/serial paths until a port is
   validated on a D7X.
