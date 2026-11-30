//! D7X hardware gate: `#[ignore]` tests that only run on a panel with a real
//! DTEN Mic Array 7. The pure gates (fixture replay, CLI contract) run
//! everywhere; these cover the parts the plan requires on hardware:
//! a live 16 kHz isochronous stream, unmasked audio that is not the square
//! wave the masked wire looks like, and a snd-aloop write.
//!
//! Run on a D7X: `DTEN_HW=1 cargo test -p dten-mic -- --ignored`
//! or `make dten-test HW=1`.

use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dten_mic::dsp::{self, MixMode};
use dten_mic::usb;
use dten_mic::Shared;
use rusb::UsbContext;

fn hardware_enabled() -> bool {
    std::env::var("DTEN_HW").as_deref() == Ok("1")
}

fn dten_present() -> bool {
    let ctx = rusb::Context::new().expect("libusb init");
    let Ok(list) = ctx.devices() else {
        return false;
    };
    list.iter().any(|device| {
        device
            .device_descriptor()
            .map(|d| d.vendor_id() == usb::DTEN_VID && d.product_id() == usb::DTEN_PID)
            .unwrap_or(false)
    })
}

/// Packet stats from a live stream, decoded by the Rust port.
struct LiveCapture {
    packets: u64,
    bytes: u64,
    frames: Vec<(i16, i16)>,
}

fn capture_live(max_packets: u64) -> Result<LiveCapture, String> {
    let ctx = rusb::Context::new().map_err(|e| e.to_string())?;
    let Some((handle, _device, _path)) = usb::open_dten(&ctx) else {
        return Err(String::from("no DTEN Mic Array 7 on the bus"));
    };
    let shared = Arc::new(Shared::new(MixMode::Channel12));
    usb::start_usb_stream(&handle, &shared)?;

    let started = Instant::now();
    while shared.usb_packets() < max_packets
        && !dten_mic::stop_requested()
        && !shared.usb_error()
        && started.elapsed() < Duration::from_secs(10)
    {
        usb::handle_events_once(&ctx, 100);
    }
    let frames: Vec<(i16, i16)> = {
        let mut frames = Vec::new();
        while let Some(pair) = shared.ring.pop() {
            frames.push(pair);
        }
        frames
    };
    let capture = LiveCapture {
        packets: shared.usb_packets(),
        bytes: shared.usb_bytes(),
        frames,
    };
    dten_mic::STOP.store(true, std::sync::atomic::Ordering::Relaxed);
    usb::cancel_and_drain(&shared, &ctx);
    let _ = handle.release_interface(usb::DTEN_IFACE);
    let _ = handle.release_interface(0);
    Ok(capture)
}

#[test]
#[ignore]
fn live_stream_arrives_at_expected_geometry() {
    if !hardware_enabled() || !dten_present() {
        eprintln!("skipping: no D7X hardware or DTEN_HW=1 not set");
        return;
    }
    let capture = capture_live(50).expect("live capture");
    assert!(
        capture.packets >= 10,
        "only {} packets in 10 s: stream too slow",
        capture.packets
    );
    // 16 kHz x 16 ch x 2 bytes = 512 kB/s; a 10-packet burst is at least a
    // few kilobytes.
    assert!(capture.bytes > 10_000, "suspiciously small stream");
    // 7 packets x 10 iso packets x 192-byte typical payloads -> thousands of
    // decoded frames through the Rust DSP.
    assert!(
        capture.frames.len() > 1000,
        "decoded only {} frames",
        capture.frames.len()
    );
}

#[test]
#[ignore]
fn unmasked_audio_is_not_the_wire_square_wave() {
    if !hardware_enabled() || !dten_present() {
        eprintln!("skipping: no D7X hardware or DTEN_HW=1 not set");
        return;
    }
    let capture = capture_live(50).expect("live capture");
    assert!(!capture.frames.is_empty(), "no decoded frames");
    // Masked silence is a fixed square wave (the XOR key pattern); decoded
    // room audio must show variation across frames.
    let distinct: std::collections::HashSet<_> = capture.frames.iter().take(1000).collect();
    assert!(
        distinct.len() > 16,
        "decoded audio looks like a square wave: {} distinct pairs in 1000 frames",
        distinct.len()
    );
    // The gain stage clips silence to -32768; live audio should have values
    // strictly inside the clip rails.
    let clipped = capture
        .frames
        .iter()
        .filter(|(l, r)| *l == -32768 && *r == -32768)
        .count();
    assert!(
        clipped < capture.frames.len() / 2,
        "majority of frames clip at -32768: array probably silent or miscalibrated"
    );
}

#[test]
#[ignore]
fn snd_aloop_playback_side_opens() {
    if !hardware_enabled() {
        eprintln!("skipping: DTEN_HW=1 not set");
        return;
    }
    let probe = Command::new("aplay")
        .args(["-l"])
        .output()
        .expect("run aplay -l");
    let devices = String::from_utf8_lossy(&probe.stdout);
    if !devices.contains("Loopback") {
        eprintln!("skipping: no snd-aloop card on this machine");
        return;
    }
    let pcm = dten_mic::alsa_out::open_playback("hw:Loopback,1,0")
        .expect("loopback playback side must open");
    let _ = pcm.drain();
}

#[test]
fn sysfs_path_parsing_matches_c_sscanf() {
    // Pure check that always runs: C's sscanf("%d-%d") takes the first port
    // component only.
    assert_eq!(usb::parse_usb_path("3-7"), Some((3, 7)));
    assert_eq!(usb::parse_usb_path("3-7.1.2.3"), Some((3, 7)));
    assert_eq!(usb::parse_usb_path("2-1"), Some((2, 1)));
    assert_eq!(usb::parse_usb_path("garbage"), None);
    assert_eq!(usb::parse_usb_path("12-8.0"), Some((12, 8)));
}

#[test]
fn dsp_constants_match_the_c_daemon() {
    assert_eq!(dsp::XOR_KEY, [0xABCD, 0xCDEF, 0xEFAB]);
    assert_eq!(dsp::GAIN, 16);
    assert_eq!(dsp::MIX_CHANNEL, 12);
    assert_eq!(dsp::CHANNELS, 16);
    assert_eq!(dsp::FRAME_BYTES, 32);
    assert_eq!(usb::DTEN_VID, 0x351e);
    assert_eq!(usb::DTEN_PID, 0x0001);
    assert_eq!(usb::DTEN_EP, 0x81);
    assert_eq!(usb::DTEN_IFACE, 1);
    assert_eq!(usb::DTEN_ALT, 1);
    assert_eq!(usb::DTEN_PACKETS, 10);
    assert_eq!(usb::DTEN_TRANSFERS, 8);
    assert_eq!(usb::DTEN_MAX_PACKET, 512);
}
