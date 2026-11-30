//! dten-mic - userspace UAC1 capture bridge for the DTEN Mic Array 7.
//!
//! CLI and orchestration port of `dten-mic.c`'s `main`:
//! `--playback hw:Loopback,1,0`, `--mix ch12|first|loudest|avg`,
//! `--dsp bridge|full`, `--beamform`, `--audiocfg PATH`, `--panel 55|75`,
//! `--record FILE --seconds N`, `--help`.

use std::io::{BufWriter, Write};
use std::process::ExitCode;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dten_audio_pipeline::{default_panel, load_chain, mode_from_flags, DspMode, DtapPipeline};
use dten_beamformer::PanelSize;
use dten_mic::alsa_out;
use dten_mic::dsp::parse_mix;
use dten_mic::usb;
use dten_mic::{log, Shared, STOP};

extern "C" fn stop_signal(_sig: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

/// C `atoi` semantics: optional whitespace, optional sign, leading digits,
/// junk stops the parse.
fn atoi(s: &str) -> i32 {
    let s = s.trim_start();
    let (negative, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end]
        .parse::<i64>()
        .map(|v| if negative { -(v as i32) } else { v as i32 })
        .unwrap_or(0)
}

fn usage(argv0: &str) {
    eprintln!(
        "usage: {} [--playback hw:Loopback,1,0] [--mix ch12|first|loudest|avg]\n          [--dsp bridge|full] [--beamform] [--audiocfg PATH] [--panel 55|75]\n          [--record FILE --seconds N]",
        argv0
    );
}

struct Options {
    playback: String,
    mix: dten_mic::dsp::MixMode,
    dsp: DspMode,
    audiocfg: Option<String>,
    panel: PanelSize,
    record: Option<String>,
    seconds: i32,
}

/// Parse the CLI. On error, prints usage like the C parser and returns the
/// exit code (0 for `--help`, 2 for a malformed argument).
fn parse_args(argv0: &str) -> Result<Options, i32> {
    let args: Vec<String> = std::env::args().collect();
    let mut opts = Options {
        playback: String::from("hw:Loopback,1,0"),
        mix: parse_mix("ch12"),
        dsp: DspMode::Bridge,
        audiocfg: None,
        panel: default_panel(),
        record: None,
        seconds: 0,
    };
    let mut beamform = false;
    let mut dsp_flag: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        let arg = args[i].as_str();
        let value = args.get(i + 1).map(String::as_str);
        match (arg, value) {
            ("--playback", Some(v)) => {
                opts.playback = v.to_string();
                i += 1;
            }
            ("--mix", Some(m)) => {
                opts.mix = parse_mix(m);
                i += 1;
            }
            ("--dsp", Some(d)) => {
                dsp_flag = Some(d.to_string());
                i += 1;
            }
            ("--beamform", _) => {
                beamform = true;
            }
            ("--audiocfg", Some(p)) => {
                opts.audiocfg = Some(p.to_string());
                i += 1;
            }
            ("--panel", Some(p)) => {
                opts.panel = match p {
                    "75" | "75in" | "inch75" => PanelSize::Inch75,
                    _ => PanelSize::Inch55,
                };
                i += 1;
            }
            ("--record", Some(f)) => {
                opts.record = Some(f.to_string());
                i += 1;
            }
            ("--seconds", Some(s)) => {
                opts.seconds = atoi(s);
                i += 1;
            }
            ("--help", _) | ("-h", _) => {
                usage(argv0);
                return Err(0);
            }
            _ => {
                usage(argv0);
                return Err(2);
            }
        }
        i += 1;
    }
    opts.dsp = mode_from_flags(dsp_flag.as_deref(), beamform);
    Ok(opts)
}

fn flush_raw(shared: &Shared) {
    let mut raw = shared.raw.lock().unwrap();
    if let Some(file) = raw.as_mut() {
        let _ = file.flush();
    }
    *raw = None;
}

fn run(opts: &Options) -> i32 {
    // Raw mode is for diagnosing channel layout on a panel. It writes the
    // original 16-channel 16 kHz stream, no resampling.
    let record_mode = opts.record.is_some();
    let seconds = if record_mode && opts.seconds <= 0 {
        3
    } else {
        opts.seconds
    };

    unsafe {
        libc::signal(libc::SIGINT, stop_signal as *const () as libc::sighandler_t);
        libc::signal(
            libc::SIGTERM,
            stop_signal as *const () as libc::sighandler_t,
        );
    }

    let Ok(ctx) = rusb::Context::new() else {
        log!("libusb_init failed");
        return 1;
    };

    let chain = match load_chain(opts.audiocfg.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            log!("audiocfg: {e}");
            return 1;
        }
    };
    let pipeline = if opts.dsp == DspMode::Full {
        match DtapPipeline::new(DspMode::Full, chain, opts.panel) {
            Ok(p) => Some(p),
            Err(e) => {
                log!("dtap pipeline: {e}");
                return 1;
            }
        }
    } else {
        None
    };
    if opts.dsp == DspMode::Full {
        log!(
            "dsp=full panel={:?} (default remains bridge on fleet)",
            opts.panel
        );
    }
    let shared = Arc::new(Shared::with_dsp(opts.mix, opts.dsp, pipeline));

    let mut writer: Option<JoinHandle<Result<alsa::PCM, ()>>> = None;
    if !record_mode {
        match alsa_out::open_playback(&opts.playback) {
            Ok(opened) => {
                let writer_shared = Arc::clone(&shared);
                writer = Some(
                    thread::Builder::new()
                        .name(String::from("dten-writer"))
                        .spawn(move || alsa_out::run_writer(&writer_shared, opened))
                        .expect("cannot start writer thread"),
                );
            }
            Err(message) => {
                log!("{}", message);
                return 1;
            }
        }
    }

    if let Some(record) = &opts.record {
        match std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(record)
        {
            Ok(file) => {
                *shared.raw.lock().unwrap() = Some(BufWriter::with_capacity(1 << 20, file));
            }
            Err(e) => {
                log!("cannot open {}: {}", record, e);
                STOP.store(true, Ordering::Relaxed);
                if let Some(writer) = writer.take() {
                    let _ = writer.join();
                }
                return 1;
            }
        }
    }

    let started = Instant::now();
    let mut attempt = 0;
    let mut active: Option<(rusb::DeviceHandle<rusb::Context>, String)> = None;
    while !dten_mic::stop_requested() {
        let Some((handle, _device, path)) = usb::open_dten(&ctx) else {
            if record_mode && started.elapsed() > Duration::from_secs(30) {
                break;
            }
            thread::sleep(Duration::from_secs(2));
            continue;
        };

        attempt += 1;
        match usb::start_usb_stream(&handle, &shared) {
            Ok(()) => {
                log!("capturing from DTEN Mic Array 7");
                active = Some((handle, path));
                break;
            }
            Err(message) => {
                log!("{}", message);
                drop(handle);
            }
        }

        if record_mode && attempt >= 6 {
            break;
        }

        if attempt == 1 || attempt % 5 == 0 {
            usb::reset_usb_branch(&path);
        } else {
            thread::sleep(Duration::from_secs(1));
        }
    }

    let Some((handle, _path)) = active else {
        log!("DTEN Mic Array 7 not available");
        STOP.store(true, Ordering::Relaxed);
        flush_raw(&shared);
        if let Some(writer) = writer.take() {
            let _ = writer.join();
        }
        return 1;
    };

    let capture_start = Instant::now();
    let mut last_raw_log = Instant::now();
    while !dten_mic::stop_requested() && !shared.usb_error() {
        usb::handle_events_once(&ctx, 200);

        if record_mode {
            if capture_start.elapsed() >= Duration::from_secs(seconds.max(0) as u64) {
                break;
            }
            if last_raw_log.elapsed() >= Duration::from_secs(1) {
                log!(
                    "raw: usb_packets={} bytes={}",
                    shared.usb_packets(),
                    shared.usb_bytes()
                );
                last_raw_log = Instant::now();
            }
        }
    }

    STOP.store(true, Ordering::Relaxed);
    // Cancel the URB ring and pump events until every transfer is freed
    // (the C daemon relied on libusb_close; draining explicitly keeps the
    // Rust side free of use-after-free on the same teardown).
    usb::cancel_and_drain(&shared, &ctx);
    let _ = handle.release_interface(usb::DTEN_IFACE);
    let _ = handle.release_interface(0);
    drop(handle);

    if let Some(writer) = writer.take() {
        // The writer thread hands the PCM back; C drained it after joining
        // the writer too.
        if let Ok(Ok(pcm)) = writer.join() {
            let _ = pcm.drain();
            drop(pcm);
        }
    }
    flush_raw(&shared);

    if shared.usb_error() {
        log!("USB stream failed; exiting for systemd restart");
        1
    } else {
        0
    }
}

fn main() -> ExitCode {
    let argv0 = std::env::args().next().unwrap_or_default();
    match parse_args(&argv0) {
        Err(0) => ExitCode::SUCCESS,
        Err(code) => ExitCode::from(code as u8),
        Ok(opts) => ExitCode::from(run(&opts) as u8),
    }
}
