//! Userspace UAC1 capture bridge for the DTEN Mic Array 7.
//!
//! Port of `dten/src/dten-mic/dten-mic.c`: the DTEN D7X
//! exposes a vendor-specific AudioControl interface (0xff/1) plus one UAC1
//! isochronous streaming interface. `snd-usb-audio` cannot parse the vendor
//! control interface: its mixer probe fails with -22 and the following
//! `SET_INTERFACE(1,1)` stalls with -71, poisoning the device until its
//! parent hub is reset. This daemon deliberately does not involve
//! `snd-usb-audio`: libusb claims the streaming interface, selects alt 1, and
//! receives the 16-channel/16 kHz stream directly. The samples are XOR-masked
//! by the array (see [`dsp`]); after unmasking, channel 12 (as in DTEN's
//! `audiocfg.ini`) is gained up and written into the snd-aloop card. PipeWire
//! exposes that loopback capture as the room microphone.

pub mod alsa_out;
pub mod dsp;
pub mod ring;
pub mod usb;

use std::fs::File;
use std::io::BufWriter;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use dten_audio_pipeline::{DspMode, DtapPipeline};

use crate::dsp::MixMode;
use crate::ring::Ring;

/// Set by the SIGINT/SIGTERM handler (the C `g_ctx->stop`).
pub static STOP: AtomicBool = AtomicBool::new(false);

pub fn stop_requested() -> bool {
    STOP.load(Ordering::Relaxed)
}

/// State shared between the USB event loop, the isochronous callbacks, and
/// the ALSA writer thread.
pub struct Shared {
    /// Channel selection mode (`--mix`), fixed before streaming starts.
    pub mix: MixMode,
    /// DTAP mode (`--dsp bridge|full`). Bridge keeps the historical mix path.
    pub dsp_mode: DspMode,
    /// Full DTAP pipeline when `dsp_mode == Full`; unused in bridge mode.
    pub pipeline: Mutex<Option<DtapPipeline>>,
    /// Set by the USB callback on any transfer failure; the daemon exits for
    /// a systemd restart, exactly like the C daemon.
    pub usb_error: AtomicBool,
    pub usb_packets: AtomicU64,
    pub usb_bytes: AtomicU64,
    pub ring: Ring,
    /// `--record` sink: the original 16-channel 16 kHz stream, no resampling.
    pub raw: Mutex<Option<BufWriter<File>>>,
    /// Live isochronous transfers. Raw pointers only because
    /// `libusb1-sys`'s transfer API is C; every dereference happens on the
    /// single libusb event thread, and the mutex protects the registry set.
    pub transfers: Mutex<Vec<ptr::NonNull<libusb1_sys::libusb_transfer>>>,
}

// The libusb transfer pointers are created, submitted, completed, and freed
// on the one thread that calls `libusb_handle_events_timeout`. Other threads
// only ever look at the vector length via the mutex.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    pub fn new(mix: MixMode) -> Self {
        Self::with_dsp(mix, DspMode::Bridge, None)
    }

    pub fn with_dsp(mix: MixMode, dsp_mode: DspMode, pipeline: Option<DtapPipeline>) -> Self {
        Self {
            mix,
            dsp_mode,
            pipeline: Mutex::new(pipeline),
            usb_error: AtomicBool::new(false),
            usb_packets: AtomicU64::new(0),
            usb_bytes: AtomicU64::new(0),
            ring: Ring::new(),
            raw: Mutex::new(None),
            transfers: Mutex::new(Vec::new()),
        }
    }

    pub fn usb_error(&self) -> bool {
        self.usb_error.load(Ordering::Relaxed)
    }

    pub fn usb_packets(&self) -> u64 {
        self.usb_packets.load(Ordering::Relaxed)
    }

    pub fn usb_bytes(&self) -> u64 {
        self.usb_bytes.load(Ordering::Relaxed)
    }
}

/// Log with the same `dten-mic: ` prefix the C daemon used, so the
/// journal greps keep working.
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => {
        eprintln!("dten-mic: {}", format_args!($($arg)*))
    };
}
