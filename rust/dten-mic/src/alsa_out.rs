//! snd-aloop playback side: device setup matching the C `open_alsa`, plus
//! the writer thread that pops the ring, resamples 16 kHz -> 48 kHz, and
//! feeds `snd_pcm_writei`.
//!
//! snd-aloop pairs playback on device 1 with capture on device 0. PipeWire's
//! ACP exposes only device 0 capture as
//! `alsa_input.platform-snd_aloop.0.analog-stereo`, so the bridge must feed
//! `hw:Loopback,1,0`; writing device 0 playback feeds the source no
//! application can see.

use std::ffi::CString;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use alsa::pcm::{Access, Format, HwParams};
use alsa::{Direction, ValueOr, PCM};

use crate::dsp::Resampler;
use crate::log;
use crate::Shared;

pub const OUT_RATE: u32 = 48000;
pub const OUT_CHANNELS: u32 = 2;
pub const OUT_PERIOD: usize = 480; // 10 ms
pub const OUT_BUFFER: usize = 4800; // 100 ms

const STATUS_LOG_INTERVAL: Duration = Duration::from_secs(30);

/// C `open_alsa`: interleaved S16_LE, 48 kHz stereo, 480-frame periods with
/// a 4800-frame buffer.
pub fn open_playback(name: &str) -> Result<PCM, String> {
    let device = CString::new(name).map_err(|e| format!("snd_pcm_open({}): {}", name, e))?;
    let pcm = PCM::open(&device, Direction::Playback, true)
        .map_err(|e| format!("snd_pcm_open({}): {}", name, e))?;

    let applied;
    let fail = |step: &str, e: alsa::Error| -> String {
        format!("ALSA setup failed at {}: {} (errno {})", step, e, e.errno())
    };

    {
        let hwp = HwParams::any(&pcm).map_err(|e| fail("hw_params_any", e))?;
        hwp.set_access(Access::RWInterleaved)
            .map_err(|e| fail("set_access", e))?;
        hwp.set_format(Format::S16LE)
            .map_err(|e| fail("set_format", e))?;
        let rate = hwp
            .set_rate_near(OUT_RATE, ValueOr::Nearest)
            .map_err(|e| fail("set_rate_near", e))?;
        if rate != OUT_RATE {
            log!("loopback does not support {} Hz (got {})", OUT_RATE, rate);
            return Err(format!("ALSA setup failed: rate {}", rate));
        }
        hwp.set_channels(OUT_CHANNELS)
            .map_err(|e| fail("set_channels", e))?;
        let period = hwp
            .set_period_size_near(OUT_PERIOD as alsa::pcm::Frames, ValueOr::Nearest)
            .map_err(|e| fail("set_period_size_near", e))?;
        let buffer = hwp
            .set_buffer_size_near(OUT_BUFFER as alsa::pcm::Frames)
            .map_err(|e| fail("set_buffer_size_near", e))?;
        pcm.hw_params(&hwp).map_err(|e| fail("hw_params", e))?;
        applied = (period, buffer);
    }
    pcm.prepare().map_err(|e| fail("prepare", e))?;

    log!(
        "ALSA loopback {}: {} Hz, {} ch, period {}, buffer {}",
        name,
        OUT_RATE,
        OUT_CHANNELS,
        applied.0,
        applied.1
    );
    Ok(pcm)
}

/// C `writer_thread`: drain the ring into the loopback, 10 ms at a time.
/// 16 kHz -> 48 kHz via three linearly interpolated samples per input frame;
/// voice band only, intentionally tiny and dependency-free. Returns the PCM
/// on exit so the caller can `drain()` it exactly where the C `main` did.
/// `Err(())` means the alsa crate could not set up the interleaved writer
/// (the daemon logs and keeps running in C; the writer thread simply stops).
#[allow(clippy::result_unit_err)]
pub fn run_writer(shared: &Arc<Shared>, pcm: PCM) -> Result<PCM, ()> {
    // The alsa crate's IO borrows the PCM; scope it so the PCM can be handed
    // back to the caller at the end.
    let io = match pcm.io_i16() {
        Ok(io) => io,
        Err(e) => {
            log!("snd_pcm io setup: {}", e);
            return Err(());
        }
    };
    {
        // The C stack buffer was OUT_PERIOD frames; the port never writes
        // past it (the C loop could spill two frames at the chunk boundary).
        let mut out = vec![0i16; OUT_PERIOD * OUT_CHANNELS as usize];
        let mut out_frames = 0usize;
        let mut resampler = Resampler::new();
        let mut last_log = Instant::now();

        while !crate::stop_requested() {
            // Pop only complete triplets so a chunk is never over-full.
            while out_frames + 3 <= OUT_PERIOD {
                let Some((l, r)) = shared.ring.pop() else {
                    break;
                };
                resampler.push_frame(l, r, |fl, fr| {
                    out[out_frames * 2] = fl;
                    out[out_frames * 2 + 1] = fr;
                    out_frames += 1;
                });
            }

            if out_frames > 0 {
                let mut off = 0usize;
                while off < out_frames && !crate::stop_requested() {
                    match io.writei(&out[off * 2..out_frames * 2]) {
                        Ok(wrote) => off += wrote,
                        Err(e) if e.errno() == libc::EAGAIN => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(e) if e.errno() == libc::EPIPE => {
                            let _ = pcm.prepare();
                        }
                        Err(e) => {
                            log!("snd_pcm_writei: {} (errno {})", e, e.errno());
                            thread::sleep(Duration::from_millis(10));
                            break;
                        }
                    }
                }
                out_frames = 0;
            } else {
                thread::sleep(Duration::from_millis(1));
            }

            if last_log.elapsed() >= STATUS_LOG_INTERVAL {
                log!(
                    "status: usb_packets={} bytes={} dropped={}",
                    shared.usb_packets(),
                    shared.usb_bytes(),
                    shared.ring.dropped()
                );
                last_log = Instant::now();
            }
        }
    }

    // End the IO borrow so the PCM can be handed back.
    drop(io);
    Ok(pcm)
}
