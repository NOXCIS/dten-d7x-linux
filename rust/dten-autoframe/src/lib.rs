//! Clean-room auto-framing based on IDA of `PeopleRegionDetect.dll`.
//!
//! Windows exports (DTAIAF = DTEN AI AutoFrame):
//! - `DTAIAF_Init(…, width?, …)` loads `c:\dten\dtenserver\net.{cfg,wts,nms}`
//! - `DTAIAF_Start` / `DTAIAF_Run` / `DTAIAF_Stop` — threaded inference
//!
//! **TOS:** never load OpenVINO / `PeopleRegionDetect.dll` / those `.wts`
//! blobs. Open-model path only; until wired, [`detect_regions`] returns a
//! full-frame fallback so crop/resize can be golden-tested.

use anyhow::Result;
use dten_nv12_prep::{CropRect, VideoBoundary};

/// One detected person / head region in source pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersonRegion {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub score: i32,
}

impl PersonRegion {
    pub fn as_crop(&self) -> CropRect {
        CropRect {
            x: self.x,
            y: self.y,
            w: self.w.max(1),
            h: self.h.max(1),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AutoframeConfig {
    /// Pad detected box by this fraction before crop.
    pub pad_frac: f32,
    /// Minimum crop width/height.
    pub min_size: i32,
    /// Optional open-model path (ONNX); never a Windows DLL.
    pub model_path: Option<String>,
}

impl Default for AutoframeConfig {
    fn default() -> Self {
        Self {
            pad_frac: 0.15,
            min_size: 64,
            model_path: None,
        }
    }
}

#[derive(Debug)]
pub struct Autoframer {
    cfg: AutoframeConfig,
}

impl Autoframer {
    pub fn new(cfg: AutoframeConfig) -> Self {
        Self { cfg }
    }

    /// Detect person regions in an NV12 frame.
    ///
    /// Current behavior (pre–PeopleRegionDetect IDA completion): return one
    /// full-frame region so callers can exercise crop/resize wiring.
    pub fn detect_regions(
        &self,
        _nv12: &[u8],
        width: i32,
        height: i32,
    ) -> Result<Vec<PersonRegion>> {
        Ok(vec![PersonRegion {
            x: 0,
            y: 0,
            w: width,
            h: height,
            score: 0,
        }])
    }

    /// Union of regions → padded crop clamped to frame, optionally limited
    /// by a [`VideoBoundary`].
    pub fn framing_crop(
        &self,
        regions: &[PersonRegion],
        width: i32,
        height: i32,
        boundary: Option<VideoBoundary>,
    ) -> CropRect {
        let mut crop = if regions.is_empty() {
            CropRect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            }
        } else {
            let mut left = i32::MAX;
            let mut top = i32::MAX;
            let mut right = 0;
            let mut bottom = 0;
            for r in regions {
                left = left.min(r.x);
                top = top.min(r.y);
                right = right.max(r.x + r.w);
                bottom = bottom.max(r.y + r.h);
            }
            let pad_x = ((right - left) as f32 * self.cfg.pad_frac) as i32;
            let pad_y = ((bottom - top) as f32 * self.cfg.pad_frac) as i32;
            CropRect {
                x: (left - pad_x).max(0),
                y: (top - pad_y).max(0),
                w: (right - left + 2 * pad_x).max(self.cfg.min_size),
                h: (bottom - top + 2 * pad_y).max(self.cfg.min_size),
            }
        };
        crop.w = crop.w.max(self.cfg.min_size).min(width - crop.x);
        crop.h = crop.h.max(self.cfg.min_size).min(height - crop.y);
        if let Some(b) = boundary {
            let b = b.as_crop();
            let x2 = (crop.x + crop.w).min(b.x + b.w);
            let y2 = (crop.y + crop.h).min(b.y + b.h);
            crop.x = crop.x.max(b.x);
            crop.y = crop.y.max(b.y);
            crop.w = (x2 - crop.x).max(1);
            crop.h = (y2 - crop.y).max(1);
        }
        crop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_frame_fallback() {
        let af = Autoframer::new(AutoframeConfig::default());
        let regions = af.detect_regions(&[], 640, 360).unwrap();
        assert_eq!(regions.len(), 1);
        let crop = af.framing_crop(&regions, 640, 360, None);
        assert_eq!(crop.w, 640);
        assert_eq!(crop.h, 360);
    }
}
