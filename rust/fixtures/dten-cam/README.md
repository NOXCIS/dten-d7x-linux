# DTEN camera fixtures (clean-room)

Synthetic NV12 / crop vectors only — no faces or room video in git.

IDA notes live under [`dten_re/out/ida_camera/`](../../../dten_re/out/ida_camera/).
Policy: [`dten_re/CLEANROOM.md`](../../../dten_re/CLEANROOM.md).

| Windows binary | Linux crate |
|----------------|-------------|
| `NV12_CROP_RESIZE.dll` | `dten-nv12-prep` |
| `D7XRECTVIDEOBOUNDARY.dll` | `dten-nv12-prep::d7x_rect_video_boundary` |
| `PeopleRegionDetect.dll` (DTAIAF_*) | `dten-autoframe` (open model / fallback) |
| `UVCDll.dll` (569 gadget) | `dten-uvc-569` stub — capture stays kernel UVC |
| `DTEN.Camera.dll` (.NET DirectShow) | not ported; Linux uses V4L2 + GStreamer |
