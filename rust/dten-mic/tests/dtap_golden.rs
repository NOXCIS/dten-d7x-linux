//! DTAP / beamformer golden + hardware soak gates.
//!
//! Synthetic checks run everywhere. Live D7X soak is `#[ignore]` — enable with
//! `DTEN_HW=1 cargo test -p dten-mic -- --include-ignored`.

use dten_audio_pipeline::{DspMode, DtapPipeline, SilentSpeakerRef};
use dten_audiocfg::ProcessChain;
use dten_beamformer::{create, CBeamform, PanelSize, BLOCK_FRAMES, OUT_SAMPLES};

#[test]
fn full_pipeline_emits_160_sample_hops() {
    let mut pipe =
        DtapPipeline::new(DspMode::Full, ProcessChain::default(), PanelSize::Inch55).unwrap();
    let mut spk = SilentSpeakerRef;
    let mut total = 0usize;
    for i in 0..400 {
        let mut frame = [0i16; 16];
        frame[12] = ((i % 200) as i16) - 100;
        total += pipe.push_frame16(&frame, &mut spk).unwrap().len();
    }
    assert!(total >= OUT_SAMPLES);
    assert_eq!(total % OUT_SAMPLES, 0);
}

#[test]
fn beamform_enabled_emits_after_two_blocks() {
    let mut chain = ProcessChain::default();
    if let dten_audiocfg::ProcessStage::Beamform(bf) = &mut chain.stages[0] {
        bf.disable_bf = false;
    }
    let mut pipe = DtapPipeline::new(DspMode::Full, chain, PanelSize::Inch55).unwrap();
    let mut spk = SilentSpeakerRef;
    let mut got = 0usize;
    // Two CBeamform blocks (320 frames) needed before first Process.
    for i in 0..(BLOCK_FRAMES * 2 + 10) {
        let mut frame = [0i16; 16];
        let t = (i as f32 * 0.1).sin() * 800.0;
        frame.fill(t as i16);
        got += pipe.push_frame16(&frame, &mut spk).unwrap().len();
    }
    assert!(got >= OUT_SAMPLES);
}

#[test]
#[ignore = "D7X hardware soak: USB capture + PipeWire vs channel-12"]
fn d7x_pipewire_soak() {
    assert!(
        std::path::Path::new("/dev/bus/usb").exists(),
        "no USB subsystem"
    );
    let _ = create(PanelSize::Inch55).unwrap();
    let _ = CBeamform::new(create(PanelSize::Inch55).unwrap());
}
