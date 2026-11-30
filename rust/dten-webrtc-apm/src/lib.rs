//! WebRTC-style AGC and NS stages matching DTEN `audiocfg.ini` knobs.
//!
//! Windows links the Chromium WebRTC APM inside DTENServices. This crate
//! provides equivalent stage boundaries (160-sample @ 16 kHz frames) with
//! parameter parity so the DTAP chain can be assembled without shipping
//! the Windows binary. Implementations are intentionally compact; they are
//! not a fork of `webrtc-audio-processing`.

use dten_audiocfg::{WebRtcAgcConfig, WebRtcNsConfig};

pub const FRAME_SAMPLES: usize = 160;
pub const SAMPLE_RATE: u32 = 16_000;

/// Automatic gain control (`webrtc_agc`).
#[derive(Debug)]
pub struct WebRtcAgc {
    cfg: WebRtcAgcConfig,
    /// Smoothed envelope (abs).
    level: f32,
    gain: f32,
}

impl WebRtcAgc {
    pub fn new(cfg: WebRtcAgcConfig) -> Self {
        Self {
            cfg,
            level: 1.0,
            gain: 1.0,
        }
    }

    pub fn process(&mut self, frame: &mut [i16; FRAME_SAMPLES]) -> bool {
        // Peak/RMS hybrid level estimate.
        let mut sum_sq = 0.0f32;
        let mut peak = 0.0f32;
        for s in frame.iter() {
            let a = (*s as f32).abs();
            peak = peak.max(a);
            sum_sq += a * a;
        }
        let rms = (sum_sq / FRAME_SAMPLES as f32).sqrt().max(1.0);
        self.level = 0.9 * self.level + 0.1 * rms;

        // Target level: -targetLevelDbfs relative to full scale.
        let target = 32768.0 * 10f32.powf(-self.cfg.target_level_dbfs as f32 / 20.0);
        let desired = (target / self.level).clamp(0.05, 20.0);

        // compressionGaindB caps the boost.
        let max_gain = 10f32.powf(self.cfg.compression_gain_db as f32 / 20.0);
        let desired = desired.min(max_gain);
        self.gain = 0.85 * self.gain + 0.15 * desired;

        let mut speech = false;
        for s in frame.iter_mut() {
            let mut v = (*s as f32) * self.gain;
            if self.cfg.limiter_enable {
                v = v.clamp(-32767.0, 32767.0);
            }
            if v.abs() > 500.0 {
                speech = true;
            }
            *s = v.round().clamp(-32768.0, 32767.0) as i16;
        }

        if self.cfg.enable_vad {
            speech
        } else {
            true
        }
    }
}

/// Noise suppression (`webrtc_ns`), level 0..=3.
#[derive(Debug)]
pub struct WebRtcNs {
    cfg: WebRtcNsConfig,
    noise_floor: f32,
}

impl WebRtcNs {
    pub fn new(cfg: WebRtcNsConfig) -> Self {
        Self {
            cfg,
            noise_floor: 200.0,
        }
    }

    pub fn process(&mut self, frame: &mut [i16; FRAME_SAMPLES]) {
        let strength = match self.cfg.level {
            0 => 0.0,
            1 => 0.3,
            2 => 0.55, // audiocfg default
            _ => 0.75,
        };
        let mut sum = 0.0f32;
        for s in frame.iter() {
            sum += (*s as f32).abs();
        }
        let mean = sum / FRAME_SAMPLES as f32;
        self.noise_floor =
            0.95 * self.noise_floor + 0.05 * mean.min(self.noise_floor.max(mean * 0.5));

        let gate = self.noise_floor * (1.0 + strength);
        for s in frame.iter_mut() {
            let a = (*s as f32).abs();
            if a < gate {
                let atten = 1.0 - strength;
                *s = ((*s as f32) * atten).round() as i16;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agc_raises_quiet_signal() {
        let mut agc = WebRtcAgc::new(WebRtcAgcConfig {
            limiter_enable: true,
            target_level_dbfs: 1,
            compression_gain_db: 28,
            enable_vad: false,
        });
        let mut frame = [100i16; FRAME_SAMPLES];
        agc.process(&mut frame);
        // After one frame gain should already move up.
        assert!(frame[0].abs() > 100);
    }

    #[test]
    fn ns_attenuates_near_floor() {
        let mut ns = WebRtcNs::new(WebRtcNsConfig { level: 2 });
        let mut frame = [50i16; FRAME_SAMPLES];
        ns.process(&mut frame);
        assert!(frame[0].abs() <= 50);
    }
}
