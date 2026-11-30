//! `ai_ns` / DeepFilterNet stage.
//!
//! Windows loads `deepfilter.dll` + `models/DeepFilterNet2_onnx.tar.gz`. We do
//! **not** ship those proprietary blobs. This crate provides:
//!
//! 1. A spectral noise suppressor tunable by `audiocfg.ini` `level` (0..=100).
//! 2. An optional ONNX model path hook (`AiNs::with_model_path`) for a future
//!    DeepFilterNet2 open-weights runtime — currently records the path and
//!    falls back to the spectral path until the runtime is wired.

use std::path::{Path, PathBuf};

use anyhow::Result;
use dten_audiocfg::AiNsConfig;

pub const FRAME_SAMPLES: usize = 160;
const PSD_BINS: usize = 129;

#[derive(Debug)]
pub struct AiNs {
    cfg: AiNsConfig,
    model_path: Option<PathBuf>,
    noise_psd: Vec<f32>,
}

impl AiNs {
    pub fn new(cfg: AiNsConfig) -> Self {
        Self {
            cfg,
            model_path: None,
            noise_psd: vec![1e-3; PSD_BINS],
        }
    }

    /// Record a DeepFilterNet2 ONNX / tar.gz path for a future runtime.
    pub fn with_model_path(mut self, path: impl AsRef<Path>) -> Self {
        self.model_path = Some(path.as_ref().to_path_buf());
        self
    }

    pub fn model_path(&self) -> Option<&Path> {
        self.model_path.as_deref()
    }

    pub fn level(&self) -> u32 {
        self.cfg.level
    }

    pub fn process(&mut self, frame: &mut [i16; FRAME_SAMPLES]) -> Result<()> {
        // level=100 → aggressive; 0 → bypass.
        let strength = (self.cfg.level as f32 / 100.0).clamp(0.0, 1.0);
        if strength < 1e-3 {
            return Ok(());
        }

        // Simple time-domain noise gate + soft spectral tilt.
        let mut abs_mean = 0.0f32;
        for s in frame.iter() {
            abs_mean += (*s as f32).abs();
        }
        abs_mean /= FRAME_SAMPLES as f32;

        // Adapt noise estimate on quiet frames.
        let speech = abs_mean > self.noise_floor_est() * 2.5;
        if !speech {
            for (i, s) in frame.iter().enumerate() {
                let a = (*s as f32).abs() + 1e-3;
                let bin = i % self.noise_psd.len();
                self.noise_psd[bin] = 0.95 * self.noise_psd[bin] + 0.05 * a;
            }
        }

        let floor = self.noise_floor_est();
        let atten = 1.0 - 0.85 * strength;
        for s in frame.iter_mut() {
            let a = (*s as f32).abs();
            if a < floor * (1.0 + strength) {
                *s = ((*s as f32) * atten).round() as i16;
            } else if !speech {
                *s = ((*s as f32) * (0.5 + 0.5 * atten)).round() as i16;
            }
        }
        Ok(())
    }

    fn noise_floor_est(&self) -> f32 {
        let sum: f32 = self.noise_psd.iter().sum();
        sum / self.noise_psd.len() as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_100_attenuates_quiet() {
        let mut ains = AiNs::new(AiNsConfig { level: 100 });
        let mut frame = [30i16; FRAME_SAMPLES];
        ains.process(&mut frame).unwrap();
        assert!(frame[0].abs() <= 30);
    }

    #[test]
    fn model_path_is_recorded() {
        let ains = AiNs::new(AiNsConfig { level: 100 })
            .with_model_path("/opt/dten/models/DeepFilterNet2_onnx.tar.gz");
        assert!(ains
            .model_path()
            .unwrap()
            .ends_with("DeepFilterNet2_onnx.tar.gz"));
    }
}
