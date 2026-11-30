//! Typed parse of Windows DTEN `audiocfg.ini` DTAP chain (`process_0`…`process_5`).
//!
//! Mirrors `CAudioProcesser` / `GetPrivateProfile*` loads in DTENServices.exe.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// Top-level `[dtap]` section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DtapHeader {
    /// `processernum` — Windows ships 5 (stages 0..=5 inclusive still exist).
    pub processer_num: u32,
    pub enable_audio_log: bool,
}

/// One DSP stage in the chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ProcessStage {
    Beamform(BeamformConfig),
    SbkfAec(SbkfAecConfig),
    WebRtcAgc(WebRtcAgcConfig),
    AiNs(AiNsConfig),
    WebRtcNs(WebRtcNsConfig),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeamformConfig {
    /// `disablebf` — when true, pick a single channel × times (Windows default).
    pub disable_bf: bool,
    pub channel_index: usize,
    pub times: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SbkfAecConfig {
    pub res_mode: u32,
    pub slow_suppress_factor: u32,
    pub low_suppress_factor: u32,
    pub medium_suppress_factor: u32,
    pub high_suppress_factor: u32,
    pub noiselevel: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebRtcAgcConfig {
    pub limiter_enable: bool,
    pub target_level_dbfs: i32,
    pub compression_gain_db: i32,
    pub enable_vad: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiNsConfig {
    pub level: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebRtcNsConfig {
    pub level: u32,
}

/// Ordered process chain as Windows loads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessChain {
    pub header: DtapHeader,
    pub stages: Vec<ProcessStage>,
}

impl Default for ProcessChain {
    fn default() -> Self {
        // Matches shipped `dten_re/mic_sw/audiocfg.ini`.
        Self {
            header: DtapHeader {
                processer_num: 5,
                enable_audio_log: false,
            },
            stages: vec![
                ProcessStage::Beamform(BeamformConfig {
                    disable_bf: true,
                    channel_index: 12,
                    times: 2.7,
                }),
                ProcessStage::SbkfAec(SbkfAecConfig {
                    res_mode: 2,
                    slow_suppress_factor: 30,
                    low_suppress_factor: 30,
                    medium_suppress_factor: 30,
                    high_suppress_factor: 35,
                    noiselevel: 1,
                }),
                ProcessStage::WebRtcAgc(WebRtcAgcConfig {
                    limiter_enable: true,
                    target_level_dbfs: 1,
                    compression_gain_db: 28,
                    enable_vad: false,
                }),
                ProcessStage::AiNs(AiNsConfig { level: 100 }),
                ProcessStage::WebRtcNs(WebRtcNsConfig { level: 2 }),
                ProcessStage::WebRtcAgc(WebRtcAgcConfig {
                    limiter_enable: true,
                    target_level_dbfs: 6,
                    compression_gain_db: 15,
                    enable_vad: true,
                }),
            ],
        }
    }
}

impl ProcessChain {
    pub fn from_ini_str(text: &str) -> Result<Self> {
        let sections = parse_ini(text);
        let dtap = sections.get("dtap").cloned().unwrap_or_default();
        let header = DtapHeader {
            processer_num: get_u32(&dtap, "processernum", 5),
            enable_audio_log: get_u32(&dtap, "enableaudiolog", 0) != 0,
        };

        let mut stages = Vec::new();
        for i in 0..=header.processer_num.max(5) {
            let key = format!("process_{i}");
            let Some(sec) = sections.get(&key) else {
                continue;
            };
            let mode = sec
                .get("mode_name")
                .map(|s| s.as_str())
                .unwrap_or("")
                .trim();
            let stage = match mode {
                "beamforme" | "beamformer" | "beamform" => ProcessStage::Beamform(BeamformConfig {
                    disable_bf: get_u32(sec, "disablebf", 0) != 0,
                    channel_index: get_u32(sec, "channel_index", 12) as usize,
                    times: get_f32(sec, "times", 2.7),
                }),
                "sbkf_aec" => ProcessStage::SbkfAec(SbkfAecConfig {
                    res_mode: get_u32(sec, "ResMode", 2),
                    slow_suppress_factor: get_u32(sec, "slow_suppress_factor", 30),
                    low_suppress_factor: get_u32(sec, "low_suppress_factor", 30),
                    medium_suppress_factor: get_u32(sec, "medium_suppress_factor", 30),
                    high_suppress_factor: get_u32(sec, "high_suppress_factor", 35),
                    noiselevel: get_u32(sec, "noiselevel", 1),
                }),
                "webrtc_agc" => ProcessStage::WebRtcAgc(WebRtcAgcConfig {
                    limiter_enable: get_u32(sec, "limiterEnable", 1) != 0,
                    target_level_dbfs: get_i32(sec, "targetLevelDbfs", 1),
                    compression_gain_db: get_i32(sec, "compressionGaindB", 28),
                    enable_vad: get_u32(sec, "enable_vad", 0) != 0,
                }),
                "ai_ns" => ProcessStage::AiNs(AiNsConfig {
                    level: get_u32(sec, "level", 100),
                }),
                "webrtc_ns" => ProcessStage::WebRtcNs(WebRtcNsConfig {
                    level: get_u32(sec, "level", 2),
                }),
                "" => continue,
                other => bail!("unknown mode_name `{other}` in [{key}]"),
            };
            stages.push(stage);
        }

        if stages.is_empty() {
            bail!("no process_* stages found in audiocfg");
        }
        Ok(ProcessChain { header, stages })
    }

    pub fn from_path(path: impl AsRef<Path>) -> Result<Self> {
        let text = std::fs::read_to_string(path.as_ref())
            .with_context(|| format!("read {}", path.as_ref().display()))?;
        Self::from_ini_str(&text)
    }

    pub fn beamform(&self) -> Option<&BeamformConfig> {
        self.stages.iter().find_map(|s| match s {
            ProcessStage::Beamform(c) => Some(c),
            _ => None,
        })
    }
}

type Section = BTreeMap<String, String>;

fn parse_ini(text: &str) -> BTreeMap<String, Section> {
    let mut out: BTreeMap<String, Section> = BTreeMap::new();
    let mut current = String::new();
    for raw in text.lines() {
        let line = raw.split("//").next().unwrap_or(raw).trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            current = name.trim().to_ascii_lowercase();
            out.entry(current.clone()).or_default();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_string();
        let val = v.trim().to_string();
        out.entry(current.clone()).or_default().insert(key, val);
    }
    out
}

fn get_u32(sec: &Section, key: &str, default: u32) -> u32 {
    sec.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(default)
}

fn get_i32(sec: &Section, key: &str, default: i32) -> i32 {
    sec.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(default)
}

fn get_f32(sec: &Section, key: &str, default: f32) -> f32 {
    sec.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIPPED: &str = r#"
[dtap]
processernum=5
enableaudiolog=0

[process_0]
mode_name=beamforme
disablebf =1
channel_index=12
times=2.7

[process_1]
mode_name=sbkf_aec
ResMode=2
slow_suppress_factor=30
low_suppress_factor=30
medium_suppress_factor=30
high_suppress_factor=35
noiselevel=1

[process_2]
mode_name=webrtc_agc
limiterEnable = 1
targetLevelDbfs =1
compressionGaindB = 28
enable_vad=0

[process_3]
mode_name=ai_ns
level=100

[process_4]
mode_name=webrtc_ns
level=2

[process_5]
mode_name=webrtc_agc
limiterEnable=1
targetLevelDbfs=6
compressionGaindB=15
enable_vad=1
"#;

    #[test]
    fn parses_shipped_audiocfg() {
        let chain = ProcessChain::from_ini_str(SHIPPED).unwrap();
        assert_eq!(chain.header.processer_num, 5);
        assert_eq!(chain.stages.len(), 6);
        let bf = chain.beamform().unwrap();
        assert!(bf.disable_bf);
        assert_eq!(bf.channel_index, 12);
        assert!((bf.times - 2.7).abs() < 1e-6);
        assert_eq!(chain, ProcessChain::default());
    }
}
