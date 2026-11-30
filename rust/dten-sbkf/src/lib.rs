//! Clean-room `CSBKF_AEC` / `sbkf_aec` stage.
//!
//! IDA (`CSBKF_AEC::ProcessData` @ `sub_1400113F0`):
//! - Requires init; rejects `a5/2 > 160` ("AEC limit 160 sample!").
//! - Mic / speaker / out dumps are **0x140 bytes** (160 × i16) each.
//! - Core call `sub_140028F60(state, speaker, mic, out, 160)`.
//! - Source path in binary: `…/DTAP/audioprocess/sbkf_aec.cpp`.
//!
//! This crate matches that **I/O contract** with an NLMS canceller tuned by
//! `audiocfg.ini` knobs. It is **not** a line-by-line port of proprietary
//! `sub_140028F60` — further IDA of that core can tighten parity without
//! ever shipping Windows code.

use dten_audiocfg::SbkfAecConfig;

pub const FRAME_SAMPLES: usize = 160;
const FILTER_LEN: usize = 256;

#[derive(Debug)]
pub struct SbkfAec {
    cfg: SbkfAecConfig,
    /// Adaptive FIR weights.
    w: Vec<f32>,
    /// Speaker reference delay line.
    x: Vec<f32>,
    x_pos: usize,
    /// Running far-end power for NLMS.
    x_power: f32,
}

impl SbkfAec {
    pub fn new(cfg: SbkfAecConfig) -> Self {
        Self {
            cfg,
            w: vec![0.0; FILTER_LEN],
            x: vec![0.0; FILTER_LEN],
            x_pos: 0,
            x_power: 1e-6,
        }
    }

    pub fn config(&self) -> &SbkfAecConfig {
        &self.cfg
    }

    /// Process one 10 ms frame.
    ///
    /// `mic` / `ref_pcm` / `out` are all 160 int16 samples. `ref_pcm` is the
    /// speaker loopback (Windows passes 320 bytes).
    pub fn process(
        &mut self,
        mic: &[i16; FRAME_SAMPLES],
        ref_pcm: &[i16; FRAME_SAMPLES],
        out: &mut [i16; FRAME_SAMPLES],
    ) {
        let mu = step_size(self.cfg.res_mode);
        let suppress = suppress_gain(&self.cfg);

        for n in 0..FRAME_SAMPLES {
            let x_in = ref_pcm[n] as f32;
            self.x[self.x_pos] = x_in;
            self.x_power = 0.999 * self.x_power + 0.001 * (x_in * x_in);

            // y = w·x
            let mut y = 0.0f32;
            let mut idx = self.x_pos;
            for tap in 0..FILTER_LEN {
                y += self.w[tap] * self.x[idx];
                idx = if idx == 0 { FILTER_LEN - 1 } else { idx - 1 };
            }

            let d = mic[n] as f32;
            let mut e = d - y;

            // NLMS update.
            let norm = self.x_power * FILTER_LEN as f32 + 1e-3;
            let mut idx = self.x_pos;
            for tap in 0..FILTER_LEN {
                self.w[tap] += mu * e * self.x[idx] / norm;
                idx = if idx == 0 { FILTER_LEN - 1 } else { idx - 1 };
            }

            // Residual suppress when far-end is active.
            if self.x_power > noise_floor(self.cfg.noiselevel) {
                e *= suppress;
            }

            out[n] = e.round().clamp(-32768.0, 32767.0) as i16;
            self.x_pos = (self.x_pos + 1) % FILTER_LEN;
        }
    }
}

fn step_size(res_mode: u32) -> f32 {
    match res_mode {
        0 => 0.05,
        1 => 0.1,
        2 => 0.2, // audiocfg default
        _ => 0.3,
    }
}

fn suppress_gain(cfg: &SbkfAecConfig) -> f32 {
    // Map Windows "suppress_factor" (tens) to linear residual gain.
    let avg = (cfg.slow_suppress_factor
        + cfg.low_suppress_factor
        + cfg.medium_suppress_factor
        + cfg.high_suppress_factor) as f32
        / 4.0;
    (1.0 - (avg / 100.0)).clamp(0.05, 1.0)
}

fn noise_floor(level: u32) -> f32 {
    match level {
        0 => 1e3,
        1 => 5e2,
        _ => 1e2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dten_audiocfg::ProcessChain;

    #[test]
    fn cancels_correlated_echo() {
        let cfg = match &ProcessChain::default().stages[1] {
            dten_audiocfg::ProcessStage::SbkfAec(c) => c.clone(),
            _ => panic!("expected sbkf"),
        };
        let mut aec = SbkfAec::new(cfg);
        let mut ref_pcm = [0i16; FRAME_SAMPLES];
        let mut mic = [0i16; FRAME_SAMPLES];
        for i in 0..FRAME_SAMPLES {
            let s = ((i as f32) * 0.2).sin() * 5000.0;
            ref_pcm[i] = s as i16;
            mic[i] = (s * 0.5) as i16; // pure echo
        }
        let mut out = [0i16; FRAME_SAMPLES];
        // Warm up then measure.
        for _ in 0..40 {
            aec.process(&mic, &ref_pcm, &mut out);
        }
        let energy: i64 = out.iter().map(|s| (*s as i64).pow(2)).sum();
        let mic_energy: i64 = mic.iter().map(|s| (*s as i64).pow(2)).sum();
        assert!(
            energy < mic_energy / 4,
            "energy {energy} vs mic {mic_energy}"
        );
    }
}
