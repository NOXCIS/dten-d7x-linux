//! USB transport: rusb for enumeration and handle management, `libusb1-sys`
//! for the isochronous URB ring that rusb does not expose. The claim
//! sequence, alt-setting dance, sysfs path derivation, and parent-hub reset
//! are line-for-line ports of the C daemon.

use std::ffi::{c_int, c_void, CStr};
use std::fs::OpenOptions;
use std::io::Write;
use std::slice;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use libusb1_sys::constants::LIBUSB_TRANSFER_COMPLETED;
use libusb1_sys::{libusb_error_name, libusb_transfer};
use rusb::{Device, DeviceHandle, UsbContext};

use crate::dsp;
use crate::log;
use crate::Shared;

pub const DTEN_VID: u16 = 0x351e;
pub const DTEN_PID: u16 = 0x0001;
pub const DTEN_EP: u8 = 0x81;
pub const DTEN_IFACE: u8 = 1;
pub const DTEN_ALT: u8 = 1;
pub const DTEN_MAX_PACKET: usize = 512;
pub const DTEN_PACKETS: usize = 10;
pub const DTEN_TRANSFERS: usize = 8;
pub const DTEN_TRANSFER_TIMEOUT_MS: u64 = 2000;

/// libusb's own error/status names, so failure logs read exactly like C's
/// `libusb_error_name()` output.
pub fn error_name(code: c_int) -> String {
    unsafe {
        let ptr = libusb_error_name(code);
        if ptr.is_null() {
            return String::from("UNKNOWN");
        }
        CStr::from_ptr(ptr).to_string_lossy().into_owned()
    }
}

/// Find the DTEN Mic Array 7 on any bus and return its sysfs path (e.g.
/// `3-7.1.2.3`). Matches the C `open_dten` enumeration, including the
/// `libusb_open` failure logging that keeps scanning.
pub fn open_dten(
    ctx: &rusb::Context,
) -> Option<(DeviceHandle<rusb::Context>, Device<rusb::Context>, String)> {
    let list = ctx.devices().ok()?;
    for device in list.iter() {
        let Ok(desc) = device.device_descriptor() else {
            continue;
        };
        if desc.vendor_id() != DTEN_VID || desc.product_id() != DTEN_PID {
            continue;
        }

        let path = sysfs_path(&device).unwrap_or_else(|| String::from("unknown"));
        log!("found DTEN Mic Array 7 at {}", path);

        match device.open() {
            Ok(handle) => {
                // C ignores this result; if it fails the claims below will
                // surface the real problem.
                let _ = handle.set_auto_detach_kernel_driver(true);
                return Some((handle, device, path));
            }
            Err(e) => {
                log!("libusb_open: {}", e);
                continue;
            }
        }
    }
    None
}

/// C `usb_sysfs_path`: `bus-port.port.port` from the port number chain.
pub fn sysfs_path(device: &Device<impl UsbContext>) -> Option<String> {
    let ports = device.port_numbers().ok()?;
    if ports.is_empty() {
        return None;
    }
    let bus = device.bus_number();
    let mut path = format!("{}-{}", bus, ports[0]);
    for port in &ports[1..] {
        path.push('.');
        path.push_str(&port.to_string());
    }
    Some(path)
}

/// Parse the leading `bus-port` pair out of a sysfs path. C's
/// `sscanf("%d-%d")` grabs the first port component only: `3-7.1.2` parses
/// as bus 3, port 7.
pub fn parse_usb_path(path: &str) -> Option<(u8, u8)> {
    let (bus, rest) = path.split_once('-')?;
    let bus = bus.parse().ok()?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let port = digits.parse().ok()?;
    Some((bus, port))
}

fn write_sysfs(path: &str, value: &str) -> bool {
    let result = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .and_then(|mut f| writeln!(f, "{}", value).and_then(|()| f.flush()));
    match result {
        Ok(()) => true,
        Err(e) => {
            log!("cannot write {}: {}", path, e);
            false
        }
    }
}

/// Power-cycle the whole internal-hub branch the mic hangs off. A USB reset
/// of the mic alone leaves its firmware in the -71 state; this mirrors the
/// panel's own boot behaviour. It also power-cycles the camera and the two
/// FTDI/CH341 devices on that branch, so it is only used after a failed
/// stream start.
pub fn reset_usb_branch(sysfs_path: &str) {
    let Some((bus, port)) = parse_usb_path(sysfs_path) else {
        log!("cannot parse USB path {}", sysfs_path);
        return;
    };

    let disable = format!("/sys/bus/usb/devices/usb{bus}/{bus}-0:1.0/usb{bus}-port{port}/disable");

    log!("power-cycling USB branch {}-{}", bus, port);
    if !write_sysfs(&disable, "1") {
        return;
    }
    thread::sleep(Duration::from_millis(1500));
    write_sysfs(&disable, "0");

    // The hub, camera and mic re-enumerate at their own pace. Wait for the
    // mic rather than racing the next open.
    thread::sleep(Duration::from_secs(7));
}

/// C `process_packet`, with the record sink taken from `shared.raw`.
fn process_packet(shared: &Shared, data: &[u8]) {
    if data.is_empty() {
        return;
    }

    let frames = data.len() / dsp::FRAME_BYTES;
    if frames == 0 {
        return;
    }

    let mut raw = shared.raw.lock().unwrap();
    if raw.is_some() {
        // Raw mode writes the original 16-channel stream, truncated to whole
        // frames, no resampling.
        if let Some(file) = raw.as_mut() {
            let _ = file.write_all(&data[..frames * dsp::FRAME_BYTES]);
        }
        shared.usb_packets.fetch_add(1, Ordering::Relaxed);
        shared
            .usb_bytes
            .fetch_add(data.len() as u64, Ordering::Relaxed);
        return;
    }
    drop(raw);

    if shared.dsp_mode == dten_audio_pipeline::DspMode::Full {
        let mut pipeline = shared.pipeline.lock().unwrap();
        if let Some(pipe) = pipeline.as_mut() {
            let mut speaker = dten_audio_pipeline::SilentSpeakerRef;
            let frames = data.len() / dsp::FRAME_BYTES;
            for i in 0..frames {
                let frame = &data[i * dsp::FRAME_BYTES..(i + 1) * dsp::FRAME_BYTES];
                let mut samples = [0i16; dsp::CHANNELS];
                for (c, pair) in frame.chunks_exact(2).take(dsp::CHANNELS).enumerate() {
                    samples[c] = i16::from_le_bytes([pair[0], pair[1]]);
                }
                let pcm = dsp::unmask_frame(&samples);
                match pipe.push_frame16(&pcm, &mut speaker) {
                    Ok(pairs) => {
                        for (l, r) in pairs {
                            shared.ring.push(l, r);
                        }
                    }
                    Err(e) => log!("dtap pipeline: {e}"),
                }
            }
        }
    } else {
        dsp::decode_packet(data, shared.mix, |l, r| shared.ring.push(l, r));
    }
    shared.usb_packets.fetch_add(1, Ordering::Relaxed);
    shared
        .usb_bytes
        .fetch_add(data.len() as u64, Ordering::Relaxed);
}

unsafe fn free_transfer(shared: &Shared, transfer: *mut libusb_transfer) {
    let buffer = (*transfer).buffer;
    libusb1_sys::libusb_free_transfer(transfer);
    libc::free(buffer.cast::<c_void>());
    shared
        .transfers
        .lock()
        .unwrap()
        .retain(|t| t.as_ptr() != transfer);
}

/// C `usb_callback`: resubmit while healthy, free everything on stop or
/// error. Runs on the single libusb event thread. The outer function only
/// satisfies the safe fn-pointer type libusb1-sys expects.
extern "system" fn usb_callback(transfer: *mut libusb_transfer) {
    unsafe { usb_callback_impl(transfer) }
}

unsafe fn usb_callback_impl(transfer: *mut libusb_transfer) {
    let shared = &*((*transfer).user_data as *const Shared);

    if crate::stop_requested() {
        free_transfer(shared, transfer);
        return;
    }

    if (*transfer).status != LIBUSB_TRANSFER_COMPLETED {
        log!(
            "isochronous transfer failed: {} ({})",
            error_name((*transfer).status),
            (*transfer).status
        );
        shared.usb_error.store(true, Ordering::Relaxed);
        free_transfer(shared, transfer);
        return;
    }

    for i in 0..(*transfer).num_iso_packets {
        let pkt = &(*transfer).iso_packet_desc[i as usize];
        if pkt.status != LIBUSB_TRANSFER_COMPLETED {
            continue;
        }
        let buf = libusb1_sys::libusb_get_iso_packet_buffer_simple(transfer, i as u32);
        let data = slice::from_raw_parts(buf, pkt.actual_length as usize);
        process_packet(shared, data);
    }

    if libusb1_sys::libusb_submit_transfer(transfer) != 0 {
        shared.usb_error.store(true, Ordering::Relaxed);
        free_transfer(shared, transfer);
    }
}

/// C `submit_transfers`: eight in-flight URBs of ten 512-byte iso packets.
unsafe fn submit_transfers(
    handle: &DeviceHandle<rusb::Context>,
    shared: &Arc<Shared>,
) -> Result<(), String> {
    for _ in 0..DTEN_TRANSFERS {
        let transfer = libusb1_sys::libusb_alloc_transfer(DTEN_PACKETS as c_int);
        if transfer.is_null() {
            return Err(String::from("libusb_alloc_transfer failed"));
        }
        let buffer = libc::calloc(DTEN_PACKETS * DTEN_MAX_PACKET, 1).cast::<u8>();
        if buffer.is_null() {
            libusb1_sys::libusb_free_transfer(transfer);
            return Err(String::from("transfer buffer allocation failed"));
        }
        libusb1_sys::libusb_fill_iso_transfer(
            transfer,
            handle.as_raw(),
            DTEN_EP,
            buffer,
            (DTEN_PACKETS * DTEN_MAX_PACKET) as c_int,
            DTEN_PACKETS as c_int,
            usb_callback,
            Arc::as_ptr(shared) as *mut c_void,
            DTEN_TRANSFER_TIMEOUT_MS as u32,
        );
        libusb1_sys::libusb_set_iso_packet_lengths(transfer, DTEN_MAX_PACKET as u32);

        shared
            .transfers
            .lock()
            .unwrap()
            .push(std::ptr::NonNull::new(transfer).expect("non-null transfer"));

        let rc = libusb1_sys::libusb_submit_transfer(transfer);
        if rc != 0 {
            let message = format!("submit_transfer: {}", error_name(rc));
            shared
                .transfers
                .lock()
                .unwrap()
                .retain(|t| t.as_ptr() != transfer);
            libusb1_sys::libusb_free_transfer(transfer);
            libc::free(buffer.cast::<c_void>());
            return Err(message);
        }
    }
    Ok(())
}

/// C `start_usb_stream`, including the exact SET_CONFIGURATION /
/// SET_INTERFACE order dtenmic.sys uses. No vendor requests and no UAC class
/// requests: SET_CUR mute/volume/sampling stalls the firmware and poisons
/// `SET_INTERFACE(1,1)`.
///
/// On failure everything claimed so far is released (C's `goto fail_*`) and
/// the message matching the C `logmsg` is returned.
pub fn start_usb_stream(
    handle: &DeviceHandle<rusb::Context>,
    shared: &Arc<Shared>,
) -> Result<(), String> {
    let fail_ac = |handle: &DeviceHandle<rusb::Context>| {
        let _ = handle.release_interface(0);
    };
    let fail_stream = |handle: &DeviceHandle<rusb::Context>| {
        let _ = handle.release_interface(DTEN_IFACE);
        let _ = handle.release_interface(0);
    };

    handle
        .active_configuration()
        .map_err(|e| format!("get_configuration: {}", e))?;
    match handle.set_active_configuration(1) {
        Ok(()) | Err(rusb::Error::Busy) => {}
        Err(e) => return Err(format!("set_configuration(1): {}", e)),
    }

    handle
        .claim_interface(0)
        .map_err(|e| format!("claim_interface(0): {}", e))?;
    if let Err(e) = handle.set_alternate_setting(0, 0) {
        fail_ac(handle);
        return Err(format!("set_interface(0,0): {}", e));
    }

    if let Err(e) = handle.claim_interface(DTEN_IFACE) {
        fail_ac(handle);
        return Err(format!("claim_interface({}): {}", DTEN_IFACE, e));
    }
    if let Err(e) = handle.set_alternate_setting(DTEN_IFACE, 0) {
        fail_stream(handle);
        return Err(format!("set_interface({},0): {}", DTEN_IFACE, e));
    }
    if let Err(e) = handle.set_alternate_setting(DTEN_IFACE, DTEN_ALT) {
        fail_stream(handle);
        return Err(format!("set_interface({},{}): {}", DTEN_IFACE, DTEN_ALT, e));
    }

    if let Err(e) = unsafe { submit_transfers(handle, shared) } {
        fail_stream(handle);
        return Err(e);
    }
    Ok(())
}

/// One `libusb_handle_events_timeout` iteration with the C 200 ms budget.
pub fn handle_events_once(ctx: &rusb::Context, timeout_ms: u64) {
    let tv = libc::timeval {
        tv_sec: (timeout_ms / 1000) as libc::time_t,
        tv_usec: ((timeout_ms % 1000) * 1000) as libc::suseconds_t,
    };
    unsafe {
        libusb1_sys::libusb_handle_events_timeout(ctx.as_raw(), &tv);
    }
}

/// Stop path: cancel every in-flight transfer, then pump events until the
/// callbacks have freed them all (bounded, since completion events for
/// cancelled transfers are guaranteed). This is where the C daemon relied on
/// `libusb_close` cleaning up; draining explicitly keeps the Rust side free
/// of use-after-free on the same teardown.
pub fn cancel_and_drain(shared: &Shared, ctx: &rusb::Context) {
    {
        let transfers = shared.transfers.lock().unwrap();
        for t in transfers.iter() {
            unsafe {
                libusb1_sys::libusb_cancel_transfer(t.as_ptr());
            }
        }
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !shared.transfers.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        handle_events_once(ctx, 100);
    }
}
