//! hidraw(4) discovery/open/write for the CH567 HID device.
//!
//! No external libraries: sysfs for enumeration, HIDIOCGRAWINFO for the
//! vid/pid cross-check, plain write(2) for output reports.

use std::ffi::{c_int, c_ulong, c_void};
use std::fs;
use std::io::Read;
use std::path::Path;

use crate::ch567::SOP;

const SYS_HIDRAW: &str = "/sys/class/hidraw";

/// strerror(3) text for an errno, byte-matching the C tool's messages
/// (Rust's io::Error Display appends a " (os error N)" suffix).
fn strerror(err: &std::io::Error) -> String {
    match err.raw_os_error() {
        Some(no) => unsafe {
            std::ffi::CStr::from_ptr(libc::strerror(no))
                .to_string_lossy()
                .into_owned()
        },
        None => err.to_string(),
    }
}

#[repr(C)]
struct HidrawDevInfo {
    bustype: u16,
    vendor: i16,
    product: i16,
}

const fn _ior(kind: u8, nr: u8, size: usize) -> c_ulong {
    ((2u64 << 30) | ((size as u64) << 16) | ((kind as u64) << 8) | (nr as u64)) as c_ulong
}

/// HIDIOCGRAWINFO — hidraw device info read.
const HIDIOCGRAWINFO: c_ulong = _ior(b'H', 0x03, std::mem::size_of::<HidrawDevInfo>());

/// O_RDWR | O_NONBLOCK | O_CLOEXEC
const OPEN_FLAGS: c_int = libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC;

/// One matching hidraw device.
#[derive(Debug, Clone, Default)]
pub struct Dev {
    pub node: String, // /dev/hidrawN
    pub iface: i32,   // USB interface number, -1 if unknown
    pub vid: u16,
    pub pid: u16,
    pub name: String,
    pub uniq: String,
}

/// Parse "HID_ID=0003:0000351E:00000264" into bus/vid/pid.
fn parse_hid_id(line: &str) -> Option<(u16, u16)> {
    let rest = line.strip_prefix("HID_ID=")?;
    let mut parts = rest.split(':');
    let _bus = parts.next()?;
    let vid = u16::from_str_radix(parts.next()?, 16).ok()?;
    let pid = u16::from_str_radix(parts.next()?, 16).ok()?;
    Some((vid, pid))
}

/// Interface number from the resolved sysfs device path, e.g.
/// /sys/devices/.../3-6.1:1.0/0003:351E:0194.0004 -> 0. The USB interface
/// component is the one containing ":1.".
fn iface_of(sysdir: &Path) -> Option<i32> {
    let abs = fs::canonicalize(sysdir).ok()?;
    let display = abs.display().to_string();
    let colon = display.find(":1.")?;
    let digits = &display[colon + 3..];
    // atoi semantics: leading digits, trailing '.0' stops the parse.
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse::<i32>().ok()
}

fn read_uevent(devdir: &Path) -> Option<(u16, u16, String, String)> {
    let text = fs::read_to_string(devdir.join("uevent")).ok()?;
    let mut vid = None;
    let mut pid = None;
    let mut name = String::new();
    let mut uniq = String::new();
    for line in text.lines() {
        if let Some((v, p)) = parse_hid_id(line) {
            vid = Some(v);
            pid = Some(p);
        } else if let Some(n) = line.strip_prefix("HID_NAME=") {
            name = n.to_string();
        } else if let Some(u) = line.strip_prefix("HID_UNIQ=") {
            uniq = u.to_string();
        }
    }
    Some((vid?, pid?, name, uniq))
}

/// Enumerate hidraw nodes whose HID_ID matches vid/pid (cap 16 like the
/// C callers' fixed buffer).
pub fn list_devices(vid: u16, pid: u16) -> Result<Vec<Dev>, String> {
    const CAP: usize = 16;
    let mut devs = Vec::new();
    let mut total = 0usize;
    let entries = match fs::read_dir(SYS_HIDRAW) {
        Ok(entries) => entries,
        Err(e) => return Err(format!("opendir {SYS_HIDRAW}: {}", strerror(&e))),
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("hidraw"))
        .collect();
    names.sort();
    for name in names {
        let devdir = Path::new(SYS_HIDRAW).join(&name).join("device");
        let Some((d_vid, d_pid, dev_name, uniq)) = read_uevent(&devdir) else {
            continue;
        };
        if d_vid != vid || d_pid != pid {
            continue;
        }
        total += 1;
        if devs.len() < CAP {
            devs.push(Dev {
                node: format!("/dev/{name}"),
                iface: iface_of(&devdir).unwrap_or(-1),
                vid: d_vid,
                pid: d_pid,
                name: dev_name,
                uniq,
            });
        }
    }
    if total == 0 {
        return Err(format!("no hidraw device with {vid:04x}:{pid:04x}"));
    }
    if total > CAP {
        return Err(format!("{total} devices matched (buffer holds {CAP})"));
    }
    Ok(devs)
}

/// Raw hidraw fd (O_RDWR|O_NONBLOCK) with the vid/pid cross-check done.
pub struct RawFd {
    fd: c_int,
}

impl Drop for RawFd {
    fn drop(&mut self) {
        if self.fd >= 0 {
            unsafe { libc::close(self.fd) };
        }
    }
}

/// Open a hidraw node and verify vid/pid via HIDIOCGRAWINFO.
pub fn open(dev: &Dev) -> Result<RawFd, String> {
    let path = std::ffi::CString::new(dev.node.clone())
        .map_err(|_| format!("bad node path {}", dev.node))?;
    let fd = unsafe { libc::open(path.as_ptr(), OPEN_FLAGS) };
    if fd < 0 {
        let err = std::io::Error::last_os_error();
        return Err(format!("open {}: {}", dev.node, strerror(&err)));
    }
    let mut info = HidrawDevInfo {
        bustype: 0,
        vendor: 0,
        product: 0,
    };
    if unsafe {
        libc::ioctl(
            fd,
            HIDIOCGRAWINFO,
            &mut info as *mut HidrawDevInfo as *mut c_void,
        )
    } < 0
    {
        let err = std::io::Error::last_os_error();
        unsafe { libc::close(fd) };
        return Err(format!("HIDIOCGRAWINFO {}: {}", dev.node, strerror(&err)));
    }
    let vendor = info.vendor as u16;
    let product = info.product as u16;
    if vendor != dev.vid || product != dev.pid {
        unsafe { libc::close(fd) };
        return Err(format!(
            "{}: vid:pid {vendor:04x}:{product:04x} != expected {:04x}:{:04x}",
            dev.node, dev.vid, dev.pid
        ));
    }
    Ok(RawFd { fd })
}

impl RawFd {
    /// Underlying descriptor.
    #[must_use]
    pub fn fd(&self) -> c_int {
        self.fd
    }
}

/// Check whether the device's report descriptor uses numbered reports
/// (0x85 Report ID tags).
pub fn report_id_used(node: &str) -> Result<bool, String> {
    let name = node.rsplit('/').next().unwrap_or(node);
    let path = Path::new(SYS_HIDRAW)
        .join(name)
        .join("device/report_descriptor");
    let mut f =
        fs::File::open(&path).map_err(|e| format!("open {}: {}", path.display(), strerror(&e)))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)
        .map_err(|e| format!("read {}: {}", path.display(), strerror(&e)))?;
    Ok(buf.contains(&0x85))
}

/// Write one report. If `prepend_zero`, a 0x00 report-number byte is sent
/// first (required by hidraw when the device uses numbered reports).
pub fn write_report(fd: c_int, report: &[u8], prepend_zero: bool) -> Result<(), String> {
    let mut buf = Vec::with_capacity(report.len() + 1);
    if prepend_zero {
        buf.push(0x00); // report number; 0 for non-numbered devices
    }
    if report.len() > 64 - buf.len() {
        return Err(format!(
            "report too long: {} + {} > 64",
            report.len(),
            usize::from(prepend_zero)
        ));
    }
    buf.extend_from_slice(report);
    let written = unsafe { libc::write(fd, buf.as_ptr().cast(), buf.len()) };
    if written < 0 {
        let err = std::io::Error::last_os_error();
        return Err(format!("write: {}", strerror(&err)));
    }
    if written as usize != buf.len() {
        return Err(format!("short write: {}/{} bytes", written, buf.len()));
    }
    Ok(())
}

/// One timed read of a full report. fd is O_NONBLOCK; poll then read,
/// retrying EAGAIN within the deadline. Returns bytes read, 0 on timeout.
fn timed_read(fd: c_int, buf: &mut [u8], timeout_ms: i32) -> usize {
    let remaining = timeout_ms;
    loop {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let pr = unsafe { libc::poll(&mut pfd, 1, remaining) };
        if pr < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return 0;
        }
        if pr == 0 {
            return 0; // timed out
        }
        let r = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if r < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::WouldBlock
                || err.kind() == std::io::ErrorKind::Interrupted
            {
                continue;
            }
            return 0;
        }
        return r as usize;
    }
}

/// Write cmd then wait for the echo response, DTENShare SendRecvCmd
/// style: up to 3 reads with a 10 ms timeout each; success requires resp
/// payload[1] == cmd[1]. Fills `resp` on success.
pub fn transact(fd: c_int, cmd: &[u8], resp: &mut [u8], prepend_zero: bool) -> Result<(), String> {
    let rlen = resp.len();
    if rlen > 64 || cmd.is_empty() {
        return Err(format!("bad transact sizes clen={} rlen={rlen}", cmd.len()));
    }
    write_report(fd, cmd, prepend_zero)?;
    // ch567_transmit_hid::SendRecvCmd: 3 x hid_read_timeout(10 ms),
    // accept the first frame whose payload[1] echoes cmd[1].
    for _ in 0..3 {
        let mut buf = [0u8; 64];
        let n = timed_read(fd, &mut buf[..rlen + 1], 10);
        if n < rlen {
            continue;
        }
        // hidraw returns the report id first on numbered-report devices;
        // locate the 0xF5 payload start either way.
        let off = if buf[0] == SOP {
            0
        } else if n >= 2 && buf[1] == SOP {
            1
        } else {
            0
        };
        if buf[off] == SOP && buf[off + 1] == cmd[1] {
            resp.copy_from_slice(&buf[off..off + rlen]);
            return Ok(());
        }
    }
    Err("no echo response (3 x 10 ms)".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hid_id() {
        assert_eq!(
            parse_hid_id("HID_ID=0003:0000351E:00000264"),
            Some((0x351E, 0x0264))
        );
        assert_eq!(parse_hid_id("HID_ID=0003:00000000:00000001"), Some((0, 1)));
        assert_eq!(parse_hid_id("HID_NAME=x"), None);
    }
}
