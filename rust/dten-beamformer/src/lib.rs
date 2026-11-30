//! Clean-room port of DTEN `Beamformer.dll` + `CBeamform` block buffering.
//!
//! Init signature (from DTENServices call site):
//! `Beamformer_Init(16000, 2.0, 32000, 320, mic_x[15], chan_map[15])`.
//!
//! Process consumes a **320-frame** (two × 160-frame) 15-channel PCM block
//! (9600 bytes) and emits 160 mono int16 samples. Windows then applies ×10.

mod geometry;
mod process;

pub use geometry::{
    channel_map_55, channel_map_75, freq_weights, mic_positions_55, mic_positions_75, PanelSize,
    BLOCK_BYTES, BLOCK_FRAMES, CHANNELS, DOA_WEIGHTS_Q16, FRAME_BYTES_15, FREQ_BINS,
    INIT_FOCUS_RADIUS, INIT_SAMPLE_RATE, INIT_WINDOW, OUT_SAMPLES, SOUND_SPEED,
};
pub use process::{Beamformer, BeamformerConfig, CBeamform};

use anyhow::Result;

/// Convenience: build a beamformer for a 55″ or 75″ panel geometry.
pub fn create(panel: PanelSize) -> Result<Beamformer> {
    let (mics, map) = match panel {
        PanelSize::Inch55 => (mic_positions_55(), channel_map_55()),
        PanelSize::Inch75 => (mic_positions_75(), channel_map_75()),
    };
    Beamformer::init(BeamformerConfig {
        sample_rate: INIT_SAMPLE_RATE,
        focus_radius: INIT_FOCUS_RADIUS,
        arg3: 32_000,
        window: INIT_WINDOW,
        mic_x: mics,
        channel_map: map,
        freq_table: freq_weights(),
    })
}
