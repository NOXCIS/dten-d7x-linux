//! Geometry and coeff tables extracted from DTENServices.exe / Beamformer.dll.
//!
//! Source blobs: `dten/rust/fixtures/dten-mic/geom_*.bin`, `bf_freq_table.bin`.
//! Init float (focus radius) resolved from DTENServices `sub_14000F4D0` as **2.0**.

/// Mic channels fed to Beamformer (16 USB ch → drop one; Windows copies 30 B/frame).
pub const CHANNELS: usize = 15;
/// Hamming / Process window length (Init 4th arg).
pub const INIT_WINDOW: usize = 320;
/// Sample rate (Init 1st arg).
pub const INIT_SAMPLE_RATE: i32 = 16_000;
/// Focus radius (Init 2nd arg / xmm1 load @ `0x1400e2270`).
pub const INIT_FOCUS_RADIUS: f32 = 2.0;
/// Speed of sound written at state+968 (`0x43AB8000` → **343.0**).
pub const SOUND_SPEED: f32 = 343.0;
/// `unk_18001EF90` — 7 Q16 DOA energy weights used in `sub_1800015D0`.
pub const DOA_WEIGHTS_Q16: [i64; 7] = [65536, 58982, 52428, 45875, 39321, 32768, 26214];
/// One CBeamform accumulate block: 160 frames × 15 × i16.
pub const BLOCK_FRAMES: usize = 160;
pub const FRAME_BYTES_15: usize = CHANNELS * 2;
pub const BLOCK_BYTES: usize = BLOCK_FRAMES * FRAME_BYTES_15;
/// Mono samples per Process output (×2 bytes = 0x140).
pub const OUT_SAMPLES: usize = 160;
/// Frequency-weight table length (15 ints → Q16 gains).
pub const FREQ_BINS: usize = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelSize {
    /// `unk_1400E1B88` / `unk_1400E1BC8` (panel type 1).
    Inch55,
    /// `unk_1400E1C48` / `unk_1400E1C08` (panel type 2).
    Inch75,
}

/// 55″ linear mic X positions (meters), from `geom_55_a.bin`.
pub fn mic_positions_55() -> [f32; CHANNELS] {
    [
        -0.56, -0.42, -0.28, -0.14, -0.07, -0.035, 0.0, 0.035, 0.07, 0.105, 0.14, 0.21, 0.28, 0.42,
        0.56,
    ]
}

/// 55″ channel remap indices, from `geom_55_b.bin`.
pub fn channel_map_55() -> [i32; CHANNELS] {
    [6, 5, 4, 15, 11, 13, 14, 12, 10, 9, 8, 7, 3, 2, 1]
}

/// 75″ linear mic X positions, from `geom_75_a.bin`.
pub fn mic_positions_75() -> [f32; CHANNELS] {
    [
        -0.55, -0.43, -0.30, -0.16, -0.12, -0.06, -0.02, 0.0, 0.02, 0.04, 0.06, 0.12, 0.28, 0.43,
        0.59,
    ]
}

/// 75″ channel remap indices, from `geom_75_b.bin`.
pub fn channel_map_75() -> [i32; CHANNELS] {
    [2, 1, 3, 7, 9, 12, 11, 8, 14, 10, 15, 4, 6, 13, 5]
}

/// `unk_18001EFC8` — 15 ints used as `round((v/58.0)*65536)` Q16 weights.
pub fn freq_weights() -> [i32; FREQ_BINS] {
    [1, 1, 2, 4, 4, 6, 7, 8, 7, 6, 4, 4, 2, 1, 1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../fixtures/dten-mic")
            .join(name)
    }

    #[test]
    fn fixtures_match_embedded_tables() {
        let a = std::fs::read(fixture("geom_55_a.bin")).unwrap();
        let mut expected = Vec::new();
        for v in mic_positions_55() {
            expected.extend_from_slice(&v.to_le_bytes());
        }
        // Allow 1 ULP float rewrite differences by re-parsing.
        let parsed: Vec<f32> = a
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        for (i, (p, e)) in parsed.iter().zip(mic_positions_55().iter()).enumerate() {
            assert!((p - e).abs() < 1e-5, "mic[{i}] {p} vs {e}");
        }

        let b = std::fs::read(fixture("geom_55_b.bin")).unwrap();
        let map: Vec<i32> = b
            .chunks_exact(4)
            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        assert_eq!(map, channel_map_55());

        let f = std::fs::read(fixture("bf_freq_table.bin")).unwrap();
        let freq: Vec<i32> = f
            .chunks_exact(4)
            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        assert_eq!(freq, freq_weights());
    }
}
