//! Replay tests: drive the Rust DSP with the same synthetic packets and
//! compare against golden vectors produced by the real C implementation.
//!
//! The fixture (`rust/fixtures/dten-mic/synthetic-vectors.json`) is generated
//! by `generate-vectors.c`, which compiles `dten-mic.c` itself and
//! exercises its `process_packet`/`ring_pop` paths — so any drift between the
//! Rust port and the C daemon fails here. The test gate also regenerates the
//! fixture and byte-compares it against the committed copy.

use dten_mic::dsp::{decode_packet, MixMode, Resampler};
use dten_mic::ring::Ring;
use serde::Deserialize;
use std::fs;

#[derive(Deserialize)]
struct Fixture {
    #[allow(dead_code)]
    sample_rate: u32,
    #[allow(dead_code)]
    channels: usize,
    frame_bytes: usize,
    #[allow(dead_code)]
    gain: i32,
    packets: Vec<String>,
    mix: std::collections::HashMap<String, Vec<(i16, i16)>>,
    resampled_mix0: Vec<(i16, i16)>,
}

fn fixture() -> Fixture {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fixtures/dten-mic/synthetic-vectors.json"
    );
    serde_json::from_str(&fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}")))
        .expect("parse synthetic-vectors.json")
}

fn packet_bytes(fixture: &Fixture) -> Vec<Vec<u8>> {
    fixture
        .packets
        .iter()
        .map(|hex| {
            (0..hex.len() / 2)
                .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16))
                .collect::<Result<Vec<u8>, _>>()
                .expect("fixture packet hex must parse")
        })
        .collect()
}

#[test]
fn replay_mix_modes_against_c_vectors() {
    let fixture = fixture();
    let packets = packet_bytes(&fixture);
    assert_eq!(packets.len(), 8, "fixture packet count");

    let modes = [
        ("0", MixMode::Channel12),
        ("1", MixMode::First),
        ("2", MixMode::Loudest),
        ("3", MixMode::Average),
    ];
    for (name, mode) in modes {
        let mut decoded = Vec::new();
        for packet in &packets {
            decode_packet(packet, mode, |l, r| decoded.push((l, r)));
        }
        let expected = &fixture.mix[name];
        assert_eq!(
            decoded.len(),
            expected.len(),
            "mix {name}: decoded frame count"
        );
        assert_eq!(
            decoded, *expected,
            "mix {name}: decoded stereo pairs differ from C golden vectors"
        );
    }
}

#[test]
fn replay_resampler_against_c_vectors() {
    let fixture = fixture();
    let mut resampled = Vec::new();
    let mut resampler = Resampler::new();
    for (l, r) in &fixture.mix["0"] {
        resampler.push_frame(*l, *r, |fl, fr| resampled.push((fl, fr)));
    }
    assert_eq!(
        resampled.len(),
        fixture.resampled_mix0.len(),
        "resampled frame count"
    );
    assert_eq!(
        resampled, fixture.resampled_mix0,
        "48 kHz interpolation differs from C writer_thread math"
    );
}

#[test]
fn partial_trailing_bytes_are_truncated() {
    // C process_packet truncates to whole frames (len / FRAME_BYTES).
    let fixture = fixture();
    let mut packet = packet_bytes(&fixture).remove(0);
    packet.extend_from_slice(&[0x99, 0xBB, 0x77, 0xEE, 0x55]); // 2.5 frames of junk

    let mut decoded = Vec::new();
    decode_packet(&packet, MixMode::Channel12, |l, r| decoded.push((l, r)));
    assert_eq!(
        decoded,
        fixture.mix["0"][..7],
        "junk tail must not change packet 0 output"
    );
}

#[test]
fn empty_and_oversized_slices_match_c_early_returns() {
    // len 0 or < 32 bytes: C returns without pushing frames.
    let mut count = 0;
    decode_packet(&[], MixMode::Channel12, |_, _| count += 1);
    decode_packet(&[0u8; 31], MixMode::Channel12, |_, _| count += 1);
    assert_eq!(count, 0);
}

#[test]
fn ring_pipe_matches_c_packet_flow() {
    // Full pipeline shape: decode_packet -> ring push (USB callback side),
    // ring pop (writer side), then resample. Must reproduce the golden
    // resampled stream exactly.
    let fixture = fixture();
    let packets = packet_bytes(&fixture);
    let ring = Ring::new();
    for packet in &packets {
        decode_packet(packet, MixMode::Channel12, |l, r| ring.push(l, r));
    }

    let mut resampled = Vec::new();
    let mut resampler = Resampler::new();
    while let Some((l, r)) = ring.pop() {
        resampler.push_frame(l, r, |fl, fr| resampled.push((fl, fr)));
    }
    assert_eq!(resampled, fixture.resampled_mix0);
    assert_eq!(ring.dropped(), 0);
}

#[test]
fn fixture_packet_geometry_is_realistic() {
    // Keep the fixture honest: 32-byte frames, one packet within the
    // microframe budget (max packet 512 bytes on the wire).
    let fixture = fixture();
    assert_eq!(fixture.frame_bytes, 32);
    for packet in packet_bytes(&fixture) {
        assert_eq!(packet.len() % 32, 0);
        assert!(packet.len() <= 512, "packet exceeds DTEN_MAX_PACKET");
    }
}
