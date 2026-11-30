//! Pure DSP stage of the DTEN Mic Array 7 bridge.
//!
//! Every function here is a bit-exact port of the integer math in
//! `dten/src/dten-mic/dten-mic.c`. The USB reader, ALSA
//! writer, and the tests all drive this module; keeping it free of I/O makes
//! the recorded-frame replay tests possible.

/// Per-channel XOR mask recovered from `dtenmic.sys` (RVA 0xB4F0). The mask
/// repeats every three channels:
///
/// ```text
/// ch 0 4 7 ...   0xABCD
/// ch 1 5 8 ...   0xCDEF
/// ch 2 6 9 ...   0xEFAB
/// ```
///
/// Silence decodes to -1 LSB, which is why the raw stream looks like a fixed
/// square wave until the mask is removed.
pub const XOR_KEY: [u16; 3] = [0xABCD, 0xCDEF, 0xEFAB];

/// Windows applies AGC (audiocfg.ini: times=2.7 followed by +28 dB); the
/// array's raw level is around -45 dBFS, so the bridge applies a fixed 16x
/// gain with clipping.
pub const GAIN: i32 = 16;

/// `audiocfg.ini process_0 channel_index`: channel 12 is the centre of the
/// array.
pub const MIX_CHANNEL: usize = 12;

pub const CHANNELS: usize = 16;
pub const FRAME_BYTES: usize = CHANNELS * 2;

/// Channel selection modes, matching the C `--mix` argument:
/// `0` = channel 12 (centre), `1` = channel 0/1 stereo, `2` = loudest
/// channel by absolute amplitude, `3` = average across all 16 channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MixMode {
    /// DTEN's own configuration (disablebf=1) uses one raw channel.
    Channel12 = 0,
    /// Channel 0/1 as a stereo pair.
    First = 1,
    /// Loudest channel by absolute amplitude.
    Loudest = 2,
    /// Average across all 16 channels.
    Average = 3,
}

/// Parse the `--mix` CLI value. Unknown values fall back to `Channel12`,
/// matching the C parser.
pub fn parse_mix(value: &str) -> MixMode {
    match value {
        "first" => MixMode::First,
        "loudest" => MixMode::Loudest,
        "avg" => MixMode::Average,
        _ => MixMode::Channel12,
    }
}

/// C `clip16`: clamp an intermediate to int16 range.
pub fn clip16(v: i32) -> i16 {
    if v > 32767 {
        return 32767;
    }
    if v < -32768 {
        return -32768;
    }
    v as i16
}

/// Remove the per-channel XOR mask from one 16-channel frame.
///
/// C: `pcm[c] = (int16_t)((uint16_t)frame[c] ^ dten_xor_key[c % 3])`.
pub fn unmask_frame(frame: &[i16]) -> [i16; CHANNELS] {
    let mut pcm = [0i16; CHANNELS];
    for (c, sample) in frame.iter().take(CHANNELS).enumerate() {
        pcm[c] = ((*sample as u16) ^ XOR_KEY[c % 3]) as i16;
    }
    pcm
}

/// C `select_channel` step: pick left/right sources for one frame.
/// Returns the *ungained* left/right pair as C `int32_t l, r`.
pub fn select_channel(pcm: &[i16; CHANNELS], mix: MixMode) -> (i32, i32) {
    match mix {
        MixMode::First => (pcm[0] as i32, pcm[1] as i32),
        MixMode::Loudest => {
            // Strict `>` keeps the first channel on ties, like the C loop.
            let mut best = 0usize;
            let mut best_abs = 0i32;
            for (c, v) in pcm.iter().enumerate() {
                let v = *v as i32;
                let a = if v < 0 { -v } else { v };
                if a > best_abs {
                    best_abs = a;
                    best = c;
                }
            }
            (pcm[best] as i32, pcm[best] as i32)
        }
        MixMode::Average => {
            let mut sum = 0i32;
            for v in pcm {
                sum += *v as i32;
            }
            let avg = sum / CHANNELS as i32;
            (avg, avg)
        }
        MixMode::Channel12 => {
            let v = pcm[MIX_CHANNEL] as i32;
            (v, v)
        }
    }
}

/// C gain stage: `clip16(l * DTEN_GAIN)` on each side.
pub fn apply_gain(l: i32, r: i32) -> (i16, i16) {
    (clip16(l * GAIN), clip16(r * GAIN))
}

/// Full per-frame decode: unmask, select, gain. Returns the stereo pair that
/// `ring_push` would receive.
pub fn decode_frame(frame: &[i16], mix: MixMode) -> (i16, i16) {
    let pcm = unmask_frame(frame);
    let (l, r) = select_channel(&pcm, mix);
    apply_gain(l, r)
}

/// Decode one raw USB packet into stereo frames, invoking `out` per frame.
/// Packets are truncated to whole frames (`len / DTEN_FRAME_BYTES`), exactly
/// like C `process_packet`.
pub fn decode_packet(data: &[u8], mix: MixMode, mut out: impl FnMut(i16, i16)) {
    let frames = data.len() / FRAME_BYTES;
    for i in 0..frames {
        let frame = &data[i * FRAME_BYTES..(i + 1) * FRAME_BYTES];
        let (l, r) = decode_frame_le(frame, mix);
        out(l, r);
    }
}

/// Same as [`decode_frame`] but reading a little-endian byte frame straight
/// from the wire.
pub fn decode_frame_le(frame: &[u8], mix: MixMode) -> (i16, i16) {
    let mut samples = [0i16; CHANNELS];
    for (c, pair) in frame.chunks_exact(2).take(CHANNELS).enumerate() {
        samples[c] = i16::from_le_bytes([pair[0], pair[1]]);
    }
    decode_frame(&samples, mix)
}

/// 16 kHz -> 48 kHz three-sample linear interpolation, one input frame at a
/// time. Voice band only; intentionally tiny and dependency-free.
///
/// C emits, per input frame:
///
/// ```c
/// p    = have_prev ? prev : l
/// o[0] = (int16_t)(p + (l - p) / 3)
/// o[1] = (int16_t)(p + 2 * (l - p) / 3)
/// o[2] = l
/// ```
///
/// All intermediate math is `int` (i32) with C truncating division, then cast
/// to int16.
#[derive(Debug, Default, Clone)]
pub struct Resampler {
    prev_l: i16,
    prev_r: i16,
    have_prev: bool,
}

impl Resampler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Push one 16 kHz stereo frame; emits the three interpolated 48 kHz
    /// stereo frames through `out` in C order.
    pub fn push_frame(&mut self, l: i16, r: i16, mut out: impl FnMut(i16, i16)) {
        let p_l = if self.have_prev { self.prev_l } else { l };
        let p_r = if self.have_prev { self.prev_r } else { r };
        let dl = l as i32 - p_l as i32;
        let dr = r as i32 - p_r as i32;
        out((p_l as i32 + dl / 3) as i16, (p_r as i32 + dr / 3) as i16);
        out(
            (p_l as i32 + 2 * dl / 3) as i16,
            (p_r as i32 + 2 * dr / 3) as i16,
        );
        out(l, r);
        self.prev_l = l;
        self.prev_r = r;
        self.have_prev = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip16_bounds() {
        assert_eq!(clip16(0), 0);
        assert_eq!(clip16(32767), 32767);
        assert_eq!(clip16(32768), 32767);
        assert_eq!(clip16(-32768), -32768);
        assert_eq!(clip16(-32769), -32768);
        assert_eq!(clip16(2200 * 16), 32767);
        assert_eq!(clip16(-2200 * 16), -32768);
    }

    #[test]
    fn unmask_silence_is_the_key() {
        // Silence decodes to the key itself, not to zero.
        let pcm = unmask_frame(&[0i16; CHANNELS]);
        assert_eq!(pcm[0], XOR_KEY[0] as i16);
        assert_eq!(pcm[1], XOR_KEY[1] as i16);
        assert_eq!(pcm[2], XOR_KEY[2] as i16);
        // Key cycle repeats every three channels: 12 -> 0, 13 -> 1, 15 -> 0.
        assert_eq!(pcm[12], XOR_KEY[0] as i16);
        assert_eq!(pcm[13], XOR_KEY[1] as i16);
        assert_eq!(pcm[14], XOR_KEY[2] as i16);
        assert_eq!(pcm[15], XOR_KEY[0] as i16);
    }

    #[test]
    fn unmask_is_an_involution() {
        let frame: Vec<i16> = (0..CHANNELS as i16).map(|c| -300 * c).collect();
        let un = unmask_frame(&frame).map(|v| v as u16);
        // XOR with the same key restores the original.
        let back: Vec<i16> = un
            .iter()
            .enumerate()
            .map(|(c, v)| (v ^ XOR_KEY[c % 3]) as i16)
            .collect();
        assert_eq!(back, frame);
    }

    #[test]
    fn loudest_keeps_first_channel_on_ties() {
        let mut pcm = [0i16; CHANNELS];
        pcm[5] = -700;
        pcm[9] = 700;
        // Equal magnitude: the strict > keeps channel 5.
        let (l, r) = select_channel(&pcm, MixMode::Loudest);
        assert_eq!(l, -700);
        assert_eq!(r, -700);
    }

    #[test]
    fn average_truncates_toward_zero() {
        // Sum of -7 x 16 = -112; -112/16 = -7.
        let pcm = [-7i16; CHANNELS];
        assert_eq!(select_channel(&pcm, MixMode::Average), (-7, -7));
        // Non-divisible negative sum truncates toward zero, like C.
        let mut pcm = [0i16; CHANNELS];
        pcm[0] = -1;
        assert_eq!(select_channel(&pcm, MixMode::Average), (0, 0));
    }

    #[test]
    fn first_mode_is_a_stereo_pair() {
        let mut pcm = [0i16; CHANNELS];
        pcm[0] = 100;
        pcm[1] = -200;
        pcm[MIX_CHANNEL] = 5000;
        let (l, r) = select_channel(&pcm, MixMode::First);
        assert_eq!((l, r), (100, -200));
    }

    #[test]
    fn gain_applies_16x_with_clip() {
        assert_eq!(apply_gain(1000, 1000), (16000, 16000));
        assert_eq!(apply_gain(2100, -2100), (32767, -32768));
        assert_eq!(apply_gain(0, 0), (0, 0));
    }

    #[test]
    fn resampler_matches_c_interpolation() {
        // C writer_thread: on the FIRST frame have_prev is false, so p = l
        // and all three outputs equal the input.
        let mut r = Resampler::new();
        let mut got = Vec::new();
        r.push_frame(300, -300, |l, rr| got.push((l, rr)));
        assert_eq!(got, vec![(300, -300), (300, -300), (300, -300)]);
        // Second frame: left p=300 l=299 -> 300+(-1/3)=300 (truncates),
        // 300+2*(-1)/3=300, 299. Right p=-300 r=299 -> -300+599/3=-101,
        // -300+2*599/3=99, 299.
        let mut got = Vec::new();
        r.push_frame(299, 299, |l, rr| got.push((l, rr)));
        assert_eq!(got, vec![(300, -101), (300, 99), (299, 299)]);
        // C truncation toward zero on negatives: p=299, l=-100.
        // dl = -399: 299+(-399/3)=166; 299+(2*-399)/3=33; -100.
        let mut got = Vec::new();
        r.push_frame(-100, -100, |l, rr| got.push((l, rr)));
        assert_eq!(got, vec![(166, 166), (33, 33), (-100, -100)]);
    }

    #[test]
    fn parse_mix_matches_c_fallback() {
        assert_eq!(parse_mix("first"), MixMode::First);
        assert_eq!(parse_mix("loudest"), MixMode::Loudest);
        assert_eq!(parse_mix("avg"), MixMode::Average);
        assert_eq!(parse_mix("ch12"), MixMode::Channel12);
        assert_eq!(parse_mix("bogus"), MixMode::Channel12);
    }
}
