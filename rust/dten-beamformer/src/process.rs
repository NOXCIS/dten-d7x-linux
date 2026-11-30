//! Beamformer Init / Process / Destroy and CBeamform 160-frame accumulator.
//!
//! Algorithm follows `sub_180001070` (Init) and `Beamformer_Process_0` /
//! `CBeamform` (`sub_14000F5A0`): 15-mic delay-and-sum over 11 look directions,
//! Hamming window, Q16 frequency weights, 50% overlap (320-sample window →
//! 160-sample hop).

use anyhow::{bail, Result};

use crate::geometry::{
    BLOCK_BYTES, CHANNELS, DOA_WEIGHTS_Q16, FRAME_BYTES_15, FREQ_BINS, INIT_WINDOW, OUT_SAMPLES,
    SOUND_SPEED,
};

const LOOK_DIRS: usize = 11;
const ANGLE_STEP: f32 = 0.261_799_4; // π/12

#[derive(Debug, Clone)]
pub struct BeamformerConfig {
    pub sample_rate: i32,
    pub focus_radius: f32,
    pub arg3: i64,
    pub window: usize,
    pub mic_x: [f32; CHANNELS],
    pub channel_map: [i32; CHANNELS],
    pub freq_table: [i32; FREQ_BINS],
}

#[derive(Debug)]
pub struct Beamformer {
    sample_rate: i32,
    window: usize,
    /// Hamming window in Q16 (`round(w * 65536)`).
    hamming: Vec<i64>,
    /// Q16 frequency weights from `unk_18001EFC8`.
    freq_q16: [i64; FREQ_BINS],
    /// Per look-direction (1..=11) per-mic integer delays.
    delays: [[i32; CHANNELS]; LOOK_DIRS],
    /// Channel remap (1-based indices into the 15-ch frame, matching Windows).
    channel_map: [i32; CHANNELS],
    /// Selected look direction index 0..10 (Windows stores at state+976).
    look_dir: usize,
    /// Overlap buffer for 50% OLA (previous hop contribution).
    overlap: Vec<i16>,
    primed: bool,
    frames_seen: u64,
}

impl Beamformer {
    pub fn init(cfg: BeamformerConfig) -> Result<Self> {
        if cfg.window == 0 || cfg.window != INIT_WINDOW && cfg.window % 2 != 0 {
            // Allow non-320 for tests, but reject zero.
            if cfg.window == 0 {
                bail!("beamformer window must be > 0");
            }
        }
        let mut delays = [[0i32; CHANNELS]; LOOK_DIRS];
        for (dir, delay_row) in delays.iter_mut().enumerate() {
            let angle = (dir + 1) as f32 * ANGLE_STEP;
            let cx = angle.cos() * cfg.focus_radius;
            let cy = -(angle.sin() * cfg.focus_radius);
            let mut dists = [0f32; CHANNELS];
            for (m, x) in cfg.mic_x.iter().enumerate() {
                let dx = *x - cx;
                dists[m] = (dx * dx + cy * cy).sqrt();
            }
            let min_d = dists.iter().cloned().fold(f32::INFINITY, f32::min);
            for (m, d) in dists.iter().enumerate() {
                let samples = (cfg.sample_rate as f32) * ((d - min_d) / SOUND_SPEED);
                delay_row[m] = samples.round() as i32;
            }
        }

        let n = cfg.window as f64;
        let mut hamming = Vec::with_capacity(cfg.window);
        for i in 0..cfg.window {
            let w = 0.54 - (i as f64 * std::f64::consts::TAU / n).cos() * 0.46;
            hamming.push(w.mul_add(65536.0, 0.0).round() as i64);
        }

        let mut freq_q16 = [0i64; FREQ_BINS];
        for (i, v) in cfg.freq_table.iter().enumerate() {
            freq_q16[i] = ((*v as f32) / 58.0 * 65536.0).round() as i64;
        }

        Ok(Self {
            sample_rate: cfg.sample_rate,
            window: cfg.window,
            hamming,
            freq_q16,
            delays,
            channel_map: cfg.channel_map,
            look_dir: LOOK_DIRS / 2, // centre look until energy pick runs
            overlap: vec![0i16; cfg.window / 2],
            primed: false,
            frames_seen: 0,
        })
    }

    pub fn look_dir(&self) -> usize {
        self.look_dir
    }

    pub fn sample_rate(&self) -> i32 {
        self.sample_rate
    }

    /// Process one 320-frame × 15-ch interleaved little-endian PCM block
    /// (`window` frames; typically 9600 bytes) into `OUT_SAMPLES` mono samples.
    pub fn process(&mut self, interleaved_15ch: &[u8], out: &mut [i16; OUT_SAMPLES]) -> Result<()> {
        let need = self.window * FRAME_BYTES_15;
        if interleaved_15ch.len() < need {
            bail!(
                "process input too short: {} < {} bytes",
                interleaved_15ch.len(),
                need
            );
        }

        // Pick look direction by max energy across delayed sums (approx of sub_180001860).
        self.look_dir = self.pick_look_dir(interleaved_15ch);

        let delays = self.delays[self.look_dir];
        let hop = self.window / 2;
        let mut windowed = vec![0i32; self.window];

        for (n, slot) in windowed.iter_mut().enumerate() {
            let mut acc: i64 = 0;
            let mut wsum: i64 = 0;
            for (m, &delay) in delays.iter().enumerate() {
                let src = n as i32 - delay;
                if src < 0 || src as usize >= self.window {
                    continue;
                }
                let ch = self.map_channel(m);
                let sample = read_i16(interleaved_15ch, src as usize, ch);
                let w = self.hamming[n];
                // Apply a coarse freq weight bucket by mic index (table has 15 bins).
                let fw = self.freq_q16[m % FREQ_BINS];
                acc += (sample as i64) * w * fw;
                wsum += w * fw;
            }
            *slot = if wsum != 0 {
                (acc / (wsum / 65536).max(1)) as i32
            } else {
                0
            };
        }

        // 50% overlap-add into hop output.
        for i in 0..hop {
            let prev = self.overlap[i] as i32;
            let cur = windowed[i];
            out[i] = clip16((prev + cur) / 2);
        }
        for i in 0..hop {
            self.overlap[i] = clip16(windowed[hop + i]);
        }
        self.primed = true;
        self.frames_seen = self.frames_seen.saturating_add(hop as u64);
        Ok(())
    }

    fn map_channel(&self, mic_slot: usize) -> usize {
        // Windows channel_map values are 1-based indices into the 15-sample frame.
        let idx = self.channel_map[mic_slot];
        if idx <= 0 {
            return mic_slot.min(CHANNELS - 1);
        }
        ((idx as usize) - 1).min(CHANNELS - 1)
    }

    fn pick_look_dir(&self, interleaved_15ch: &[u8]) -> usize {
        let mut best = self.look_dir;
        let mut best_e = -1i64;
        for (dir, delays) in self.delays.iter().enumerate() {
            let mut energy = 0i64;
            // Sample a few taps; weight by unk_18001EF90 bands (sub_1800015D0).
            for (tap_i, n) in (0..self.window).step_by(16).enumerate() {
                let mut acc = 0i64;
                for (m, &delay) in delays.iter().enumerate() {
                    let src = n as i32 - delay;
                    if src < 0 || src as usize >= self.window {
                        continue;
                    }
                    let ch = self.map_channel(m);
                    let s = read_i16(interleaved_15ch, src as usize, ch) as i64;
                    acc += s;
                }
                let w = DOA_WEIGHTS_Q16[tap_i % DOA_WEIGHTS_Q16.len()];
                energy = energy.saturating_add((acc.saturating_mul(acc) / 65536).saturating_mul(w));
            }
            if energy > best_e {
                best_e = energy;
                best = dir;
            }
        }
        best
    }
}

fn read_i16(buf: &[u8], frame: usize, ch: usize) -> i16 {
    let off = frame * FRAME_BYTES_15 + ch * 2;
    if off + 1 >= buf.len() {
        return 0;
    }
    i16::from_le_bytes([buf[off], buf[off + 1]])
}

fn clip16(v: i32) -> i16 {
    v.clamp(-32768, 32767) as i16
}

/// Windows `CBeamform` double-buffer: accumulate 160 frames of 15-ch PCM,
/// then call [`Beamformer::process`] on the previous+current pair.
#[derive(Debug)]
pub struct CBeamform {
    bf: Beamformer,
    /// Previous 4800-byte block (15ch × 160).
    prev: Vec<u8>,
    /// Current accumulate buffer.
    cur: Vec<u8>,
    /// Have we filled `prev` once?
    have_prev: bool,
    /// Post-BF gain (Windows multiplies each out sample by 10).
    pub post_gain: i32,
}

impl CBeamform {
    pub fn new(bf: Beamformer) -> Self {
        Self {
            bf,
            prev: vec![0u8; BLOCK_BYTES],
            cur: Vec::with_capacity(BLOCK_BYTES),
            have_prev: false,
            post_gain: 10,
        }
    }

    pub fn beamformer(&self) -> &Beamformer {
        &self.bf
    }

    /// Push one unmasked 16-channel frame (32 bytes). Strips to 15 channels
    /// (drops the last USB channel), matching Windows `qmemcpy(..., 0x1E)`.
    ///
    /// When a full block completes and a previous block exists, runs Process
    /// and returns 160 gained mono samples.
    pub fn push_frame16(&mut self, frame16: &[i16; 16]) -> Option<[i16; OUT_SAMPLES]> {
        // Windows copies first 15 channels (30 bytes) from each 32-byte frame.
        for sample in frame16.iter().take(CHANNELS) {
            self.cur.extend_from_slice(&sample.to_le_bytes());
        }
        if self.cur.len() < BLOCK_BYTES {
            return None;
        }
        // Trim to exact block.
        self.cur.truncate(BLOCK_BYTES);
        let mut out_opt = None;
        if self.have_prev {
            let mut combined = Vec::with_capacity(BLOCK_BYTES * 2);
            combined.extend_from_slice(&self.prev);
            combined.extend_from_slice(&self.cur);
            let mut out = [0i16; OUT_SAMPLES];
            if self.bf.process(&combined, &mut out).is_ok() {
                for s in &mut out {
                    *s = clip16((*s as i32) * self.post_gain);
                }
                out_opt = Some(out);
            }
            self.prev.copy_from_slice(&self.cur);
        } else {
            self.prev.copy_from_slice(&self.cur);
            self.have_prev = true;
        }
        self.cur.clear();
        out_opt
    }

    /// Bridge-path helper: channel select × float times (disablebf=1).
    pub fn bridge_sample(frame16: &[i16; 16], channel_index: usize, times: f32) -> i16 {
        let ch = channel_index.min(15);
        let v = (frame16[ch] as f32) * times;
        clip16(v.round() as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{create, PanelSize, INIT_FOCUS_RADIUS};

    #[test]
    fn init_focus_radius_is_two() {
        assert!((INIT_FOCUS_RADIUS - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn cbeamform_emits_after_two_blocks() {
        let mut cb = CBeamform::new(create(PanelSize::Inch55).unwrap());
        let mut emits = 0;
        // 320 frames = 2 blocks.
        for i in 0..320 {
            let mut frame = [0i16; 16];
            // Soft tone on channel 0.
            let t = ((i as f32) * 2.0 * std::f32::consts::PI * 440.0 / 16000.0).sin();
            frame[0] = (t * 1000.0) as i16;
            if cb.push_frame16(&frame).is_some() {
                emits += 1;
            }
        }
        assert_eq!(emits, 1);
    }

    #[test]
    fn bridge_times_matches_float_gain() {
        let mut frame = [0i16; 16];
        frame[12] = 1000;
        assert_eq!(CBeamform::bridge_sample(&frame, 12, 2.7), 2700);
    }
}
