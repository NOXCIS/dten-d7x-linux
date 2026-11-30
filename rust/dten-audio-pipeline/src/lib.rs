//! DTAP pipeline: `process_0`…`process_5` chained like Windows `CProcesser`.
//!
//! Modes:
//! - [`DspMode::Bridge`] — XOR-unmasked channel select (disablebf=1 semantics).
//! - [`DspMode::Full`] — beamformer (or bridge BF stage) → SBKF → AGC → AI-NS
//!   → NS → AGC, with optional speaker reference for AEC.

use anyhow::Result;
use dten_ains::AiNs;
use dten_audiocfg::{BeamformConfig, ProcessChain, ProcessStage};
use dten_beamformer::{create, CBeamform, PanelSize};
use dten_sbkf::{SbkfAec, FRAME_SAMPLES as AEC_SAMPLES};
use dten_webrtc_apm::{WebRtcAgc, WebRtcNs, FRAME_SAMPLES};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DspMode {
    /// Fleet default: channel-12 style bridge (no AEC/NS chain).
    Bridge,
    /// Full audiocfg.ini chain.
    Full,
}

impl DspMode {
    pub fn parse(s: &str) -> Self {
        match s {
            "full" | "dtap" | "beamform" => Self::Full,
            _ => Self::Bridge,
        }
    }
}

/// Speaker-reference provider for SBKF (PipeWire/ALSA loopback).
pub trait SpeakerRef {
    /// Fill 160 int16 samples of far-end reference; return false if unavailable.
    fn pull(&mut self, out: &mut [i16; FRAME_SAMPLES]) -> bool;
}

/// Silent reference (AEC becomes residual gate only).
#[derive(Debug, Default)]
pub struct SilentSpeakerRef;

impl SpeakerRef for SilentSpeakerRef {
    fn pull(&mut self, out: &mut [i16; FRAME_SAMPLES]) -> bool {
        out.fill(0);
        false
    }
}

#[derive(Debug)]
pub struct DtapPipeline {
    mode: DspMode,
    chain: ProcessChain,
    bf_cfg: BeamformConfig,
    beamform: Option<CBeamform>,
    aec: Option<SbkfAec>,
    agc1: Option<WebRtcAgc>,
    ains: Option<AiNs>,
    ns: Option<WebRtcNs>,
    agc2: Option<WebRtcAgc>,
    /// Pending mono samples from BF waiting to fill a 160-sample AEC frame.
    pending: Vec<i16>,
}

impl DtapPipeline {
    pub fn new(mode: DspMode, chain: ProcessChain, panel: PanelSize) -> Result<Self> {
        let bf_cfg = chain.beamform().cloned().unwrap_or(BeamformConfig {
            disable_bf: true,
            channel_index: 12,
            times: 2.7,
        });

        let mut beamform = None;
        let mut aec = None;
        let mut agc1 = None;
        let mut ains = None;
        let mut ns = None;
        let mut agc2 = None;

        if mode == DspMode::Full {
            if !bf_cfg.disable_bf {
                beamform = Some(CBeamform::new(create(panel)?));
            }
            for stage in &chain.stages {
                match stage {
                    ProcessStage::Beamform(_) => {}
                    ProcessStage::SbkfAec(c) => aec = Some(SbkfAec::new(c.clone())),
                    ProcessStage::WebRtcAgc(c) => {
                        if agc1.is_none() {
                            agc1 = Some(WebRtcAgc::new(c.clone()));
                        } else {
                            agc2 = Some(WebRtcAgc::new(c.clone()));
                        }
                    }
                    ProcessStage::AiNs(c) => ains = Some(AiNs::new(c.clone())),
                    ProcessStage::WebRtcNs(c) => ns = Some(WebRtcNs::new(c.clone())),
                }
            }
        }

        Ok(Self {
            mode,
            chain,
            bf_cfg,
            beamform,
            aec,
            agc1,
            ains,
            ns,
            agc2,
            pending: Vec::with_capacity(FRAME_SAMPLES),
        })
    }

    pub fn mode(&self) -> DspMode {
        self.mode
    }

    pub fn chain(&self) -> &ProcessChain {
        &self.chain
    }

    /// Process one unmasked 16-channel frame.
    ///
    /// Returns zero or more stereo pairs (L=R mono) ready for the 16→48 kHz
    /// resampler / ring. In bridge mode always returns one pair; in full mode
    /// returns batches when a 160-sample hop completes.
    pub fn push_frame16(
        &mut self,
        frame: &[i16; 16],
        speaker: &mut dyn SpeakerRef,
    ) -> Result<Vec<(i16, i16)>> {
        match self.mode {
            DspMode::Bridge => {
                // Fleet parity with dten-mic `GAIN=16` + channel_index.
                let ch = self.bf_cfg.channel_index.min(15);
                let v = (frame[ch] as i32) * 16;
                let s = v.clamp(-32768, 32767) as i16;
                Ok(vec![(s, s)])
            }
            DspMode::Full => self.push_full(frame, speaker),
        }
    }

    fn push_full(
        &mut self,
        frame: &[i16; 16],
        speaker: &mut dyn SpeakerRef,
    ) -> Result<Vec<(i16, i16)>> {
        // Stage 0: beamform or channel bridge.
        if let Some(bf) = self.beamform.as_mut() {
            if let Some(block) = bf.push_frame16(frame) {
                for s in block {
                    self.pending.push(s);
                }
            }
        } else {
            let s = CBeamform::bridge_sample(frame, self.bf_cfg.channel_index, self.bf_cfg.times);
            self.pending.push(s);
        }

        let mut pairs = Vec::new();
        while self.pending.len() >= FRAME_SAMPLES {
            let mut mono = [0i16; FRAME_SAMPLES];
            for (i, s) in self.pending.drain(..FRAME_SAMPLES).enumerate() {
                mono[i] = s;
            }
            self.run_tail(&mut mono, speaker)?;
            for s in mono {
                pairs.push((s, s));
            }
        }
        Ok(pairs)
    }

    fn run_tail(
        &mut self,
        mono: &mut [i16; FRAME_SAMPLES],
        speaker: &mut dyn SpeakerRef,
    ) -> Result<()> {
        if let Some(aec) = self.aec.as_mut() {
            let mut reference = [0i16; AEC_SAMPLES];
            let _ = speaker.pull(&mut reference);
            let mut out = [0i16; AEC_SAMPLES];
            aec.process(mono, &reference, &mut out);
            *mono = out;
        }
        if let Some(agc) = self.agc1.as_mut() {
            agc.process(mono);
        }
        if let Some(ains) = self.ains.as_mut() {
            ains.process(mono)?;
        }
        if let Some(ns) = self.ns.as_mut() {
            ns.process(mono);
        }
        if let Some(agc) = self.agc2.as_mut() {
            agc.process(mono);
        }
        Ok(())
    }
}

/// Parse `--dsp` / legacy `--beamform` flags into a mode.
pub fn mode_from_flags(dsp: Option<&str>, beamform_flag: bool) -> DspMode {
    if beamform_flag {
        return DspMode::Full;
    }
    match dsp {
        Some(s) => DspMode::parse(s),
        None => DspMode::Bridge,
    }
}

pub fn default_panel() -> PanelSize {
    PanelSize::Inch55
}

pub fn load_chain(path: Option<&str>) -> Result<ProcessChain> {
    match path {
        Some(p) => ProcessChain::from_path(p),
        None => Ok(ProcessChain::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_emits_one_pair_per_frame() {
        let mut p =
            DtapPipeline::new(DspMode::Bridge, ProcessChain::default(), PanelSize::Inch55).unwrap();
        let mut frame = [0i16; 16];
        frame[12] = 100;
        let mut spk = SilentSpeakerRef;
        let out = p.push_frame16(&frame, &mut spk).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0], (1600, 1600));
    }

    #[test]
    fn full_disablebf_eventually_emits() {
        // Keep disablebf=1 so we don't need two BF blocks.
        let mut p =
            DtapPipeline::new(DspMode::Full, ProcessChain::default(), PanelSize::Inch55).unwrap();
        let mut spk = SilentSpeakerRef;
        let mut total = 0;
        for _ in 0..200 {
            let mut frame = [0i16; 16];
            frame[12] = 200;
            total += p.push_frame16(&frame, &mut spk).unwrap().len();
        }
        assert!(total >= FRAME_SAMPLES);
    }

    #[test]
    fn mode_parse() {
        assert_eq!(DspMode::parse("full"), DspMode::Full);
        assert_eq!(DspMode::parse("bridge"), DspMode::Bridge);
        assert_eq!(mode_from_flags(None, true), DspMode::Full);
    }
}
