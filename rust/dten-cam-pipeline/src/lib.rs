//! Camera ISP pipeline: NV12 → optional autoframe → crop/resize.
//!
//! Built only from IDA-derived contracts + clean-room crates. Never loads
//! `PeopleRegionDetect.dll`, `NV12_CROP_RESIZE.dll`, or OpenVINO.

use anyhow::Result;
use dten_autoframe::{AutoframeConfig, Autoframer};
use dten_nv12_prep::{nv12_crop_resize, nv12_len, CropRect, D7xFov, VideoBoundary};

#[derive(Debug, Clone)]
pub struct CamPipelineConfig {
    pub autoframe: bool,
    pub out_w: i32,
    pub out_h: i32,
    pub boundary: Option<VideoBoundary>,
    pub fov: Option<D7xFov>,
    pub autoframe_cfg: AutoframeConfig,
}

impl Default for CamPipelineConfig {
    fn default() -> Self {
        Self {
            autoframe: false,
            out_w: 640,
            out_h: 360,
            boundary: None,
            fov: Some(D7xFov::WIDE_10),
            autoframe_cfg: AutoframeConfig::default(),
        }
    }
}

#[derive(Debug)]
pub struct CamPipeline {
    cfg: CamPipelineConfig,
    autoframer: Autoframer,
}

impl CamPipeline {
    pub fn new(cfg: CamPipelineConfig) -> Self {
        let autoframer = Autoframer::new(cfg.autoframe_cfg.clone());
        Self { cfg, autoframer }
    }

    pub fn config(&self) -> &CamPipelineConfig {
        &self.cfg
    }

    /// Process one NV12 frame into an output NV12 buffer sized `out_w`×`out_h`.
    pub fn process_nv12(
        &self,
        src: &[u8],
        src_w: i32,
        src_h: i32,
        dst: &mut Vec<u8>,
    ) -> Result<CropRect> {
        let crop = if self.cfg.autoframe {
            let regions = self.autoframer.detect_regions(src, src_w, src_h)?;
            self.autoframer
                .framing_crop(&regions, src_w, src_h, self.cfg.boundary)
        } else {
            CropRect {
                x: 0,
                y: 0,
                w: src_w,
                h: src_h,
            }
        };

        let need = nv12_len(self.cfg.out_w as usize, self.cfg.out_h as usize);
        dst.resize(need, 0);
        nv12_crop_resize(
            src,
            dst,
            src_w,
            src_h,
            self.cfg.out_w,
            self.cfg.out_h,
            crop.x,
            crop.y,
            crop.w,
            crop.h,
        )?;
        Ok(crop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_resize() {
        let w = 16;
        let h = 16;
        let src = vec![16u8; nv12_len(w, h)];
        let pipe = CamPipeline::new(CamPipelineConfig {
            autoframe: false,
            out_w: 8,
            out_h: 8,
            ..Default::default()
        });
        let mut dst = Vec::new();
        let crop = pipe
            .process_nv12(&src, w as i32, h as i32, &mut dst)
            .unwrap();
        assert_eq!(crop.w, 16);
        assert_eq!(dst.len(), nv12_len(8, 8));
    }
}
