//! ch567ctl — talk to the CH567 board MCU over hidraw (no libraries).
//!
//! Commands (bytes recovered from DTENShare's CH567Control.cpp):
//!   list                    list hidraw nodes matching --vid/--pid (351e:0264)
//!   power-on | power-off    569 power rail: F5 04 0B 0C <lvl> 5F (--7: WinUSB
//!                           7-byte UpdateCH569 framing)
//!   status                  poll F5 02 .. 5F, decode the response bits
//!   fw-version              request F5 05 .. 5F, print "maj.min.pat"
//!   switch hdmi|typec|N     GSV source: F5 03 <src> 0A 00 5F (10/11)
//!   ite9323 on|off          scaler power: F5 0C <lvl> 00 00 5F
//!   camera d7|laptop        main camera: F5 04 0B 02 <lvl> 5F
//!   edid <hex>              EDID select: F5 10 <res> 00 00 5F
//!   send <hex bytes>        send an arbitrary report (--recv waits for the
//!                           6-byte echo like SendCmdToCH567)
//!
//! Selection: --node /dev/hidrawN and/or --iface I narrow the target;
//! --all sends to every match. When several nodes match and none of these
//! is given, ch567ctl refuses and lists them. Commands live on mi_01
//! (iface 1); the mic bulk channel is mi_00 (iface 0).
//!
//! Report numbering: by default the report descriptor is scanned for 0x85
//! Report ID tags; if numbered reports are used a 0x00 report-number byte
//! is prepended (hidraw requirement). --report-id forces it, --no-report-id
//! suppresses it. Read/write commands wait for the 6-byte echo response
//! (3 x 10 ms) and fail if the payload does not echo, like DTENShare.
//!
//! --dry-run prints exactly what would be sent, without writing.

use sc1233::ch567::{
    build_fw_version_request, build_io_report, build_ite9323_power_report, build_power_report,
    build_power_report7, build_set_edid_report, build_status_poll, build_switch_source_report,
    parse_fw_version, parse_status, CMD_CAMERA_SWITCH, CMD_REPORT_LEN, IO_569_POWER, PID,
    SOURCE_HDMI, SOURCE_TYPEC, VID,
};
use sc1233::ch567_hidraw as hidraw;

/// Parse hex like "F5 04 0B 0C 01 5F" or "F5040B0C015F" (cap 64).
/// Returns None on bad/odd input.
fn parse_hex(s: &str, cap: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut hi: Option<u8> = None;
    for c in s.chars() {
        let d = match c {
            '0'..='9' => c as u8 - b'0',
            'a'..='f' => c as u8 - b'a' + 10,
            'A'..='F' => c as u8 - b'A' + 10,
            ' ' | ',' | '-' | 'x' | 'X' => continue,
            _ => return None,
        };
        match hi {
            None => hi = Some(d),
            Some(h) => {
                if out.len() >= cap {
                    return None;
                }
                out.push((h << 4) | d);
                hi = None;
            }
        }
    }
    if hi.is_some() {
        return None; // odd nibble count
    }
    Some(out)
}

fn print_report(report: &[u8]) {
    let text: Vec<String> = report.iter().map(|b| format!("{b:02X}")).collect();
    println!("{}", text.join(" "));
}

fn parse_onoff(s: &str, on: &str, off: &str) -> Option<u8> {
    if s == on {
        Some(1)
    } else if s == off {
        Some(0)
    } else {
        None
    }
}

/// C %#x: no 0x prefix for zero.
fn hash_hex(v: u8) -> String {
    if v == 0 {
        "0".to_string()
    } else {
        format!("{v:#x}")
    }
}

fn usage() -> ! {
    eprint!(
        "usage:\n\
         \x20 ch567ctl list [--vid V] [--pid P]\n\
         \x20 ch567ctl power-on|power-off    [--node N] [--iface I] [--all] [--7]\n\
         \x20 ch567ctl status | fw-version   [--node N] [--iface I] [--all]\n\
         \x20 ch567ctl switch hdmi|typec|N   [--node N] [--iface I] [--all]\n\
         \x20 ch567ctl ite9323 on|off        [--node N] [--iface I] [--all]\n\
         \x20 ch567ctl camera d7|laptop      [--node N] [--iface I] [--all]\n\
         \x20 ch567ctl edid <hex>            [--node N] [--iface I] [--all]\n\
         \x20 ch567ctl send <hex bytes>      [--node N] [--iface I] [--all] [--recv]\n\
         options: [--vid V] [--pid P] [--report-id | --no-report-id] [--dry-run]\n"
    );
    std::process::exit(2);
}

struct Opts {
    vid: u16,
    pid: u16,
    node: Option<String>,
    iface: Option<i32>,
    all: bool,
    use7: bool,
    want_recv: bool,
    dry_run: bool,
    report_id: Option<bool>, // None auto, Some(false) force-off, Some(true) force-on
}

/// C strtoul(s, NULL, 16) — --vid/--pid/--edid.
fn strtoul_hex(s: &str) -> u32 {
    let s = s.trim();
    let s = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    u32::from_str_radix(s, 16).unwrap_or(u32::MAX)
}

/// C strtoul(s, NULL, 0) — switch source N accepts 0x hex, 0 octal, decimal.
fn strtoul0(s: &str) -> u32 {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(rest, 16).unwrap_or(u32::MAX)
    } else if s.len() > 1 && s.starts_with('0') {
        u32::from_str_radix(&s[1..], 8).unwrap_or(u32::MAX)
    } else {
        s.parse().unwrap_or(u32::MAX)
    }
}

fn atoi(s: &str) -> i32 {
    let trimmed = s.trim_start();
    let (neg, digits) = if let Some(rest) = trimmed.strip_prefix('-') {
        (true, rest)
    } else {
        (false, trimmed)
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    let value: i32 = digits[..end].parse().unwrap_or(0);
    if neg {
        -value
    } else {
        value
    }
}

fn main() {
    // getopt_long prints its diagnostics with argv[0] verbatim; byte-match.
    let argv0 = std::env::args()
        .next()
        .unwrap_or_else(|| "ch567ctl".to_string());
    let mut opts = Opts {
        vid: VID,
        pid: PID,
        node: None,
        iface: None,
        all: false,
        use7: false,
        want_recv: false,
        dry_run: false,
        report_id: None,
    };

    let mut args = std::env::args().skip(1);
    let mut positional: Vec<String> = Vec::new();
    while let Some(arg) = args.next() {
        // getopt_long parity: long options with a required argument, the
        // single-char shorts, and glibc's exact diagnostic lines. getopt's
        // abbreviation matching (e.g. --dr) is not reproduced.
        macro_rules! getopt_val {
            () => {
                match args.next() {
                    Some(v) => v,
                    None => {
                        if arg.starts_with("--") {
                            eprintln!("{argv0}: option '{arg}' requires an argument");
                        } else {
                            eprintln!(
                                "{argv0}: option requires an argument -- '{}'",
                                arg.chars().nth(1).unwrap_or('?')
                            );
                        }
                        usage();
                    }
                }
            };
        }
        match arg.as_str() {
            "--vid" | "-v" => {
                let v = getopt_val!();
                opts.vid = u16::try_from(strtoul_hex(&v)).unwrap_or(0xFFFF);
            }
            "--pid" | "-p" => {
                let v = getopt_val!();
                opts.pid = u16::try_from(strtoul_hex(&v)).unwrap_or(0xFFFF);
            }
            "--node" | "-n" => {
                let v = getopt_val!();
                opts.node = Some(v);
            }
            "--iface" | "-i" => {
                let v = getopt_val!();
                opts.iface = Some(atoi(&v));
            }
            "--all" | "-a" => opts.all = true,
            "--7" | "-7" => opts.use7 = true,
            "--recv" | "-e" => opts.want_recv = true,
            "--dry-run" | "-D" => opts.dry_run = true,
            "--report-id" | "-R" => opts.report_id = Some(true),
            "--no-report-id" | "-r" => opts.report_id = Some(false),
            "--help" => {
                // getopt_long: not a declared long option.
                eprintln!("{argv0}: unrecognized option '{arg}'");
                usage();
            }
            "-h" => {
                // getopt: not in the optstring.
                eprintln!("{argv0}: invalid option -- 'h'");
                usage();
            }
            _ if arg.starts_with("--") => {
                eprintln!("{argv0}: unrecognized option '{arg}'");
                usage();
            }
            _ if arg.starts_with('-') && arg.len() > 1 => {
                let bad = arg.chars().nth(1).unwrap_or('?');
                eprintln!("{argv0}: invalid option -- '{bad}'");
                usage();
            }
            _ => positional.push(arg),
        }
    }

    let mut pos = positional.into_iter();
    let Some(cmd) = pos.next() else { usage() };

    if cmd == "list" {
        let devs = match hidraw::list_devices(opts.vid, opts.pid) {
            Ok(devs) => devs,
            Err(e) => {
                eprintln!("ch567ctl: {e}");
                std::process::exit(1);
            }
        };
        for d in &devs {
            println!("{:<16} iface={} {} {}", d.node, d.iface, d.name, d.uniq);
        }
        std::process::exit(0);
    }

    // Build the report for the command (argument validation happens here,
    // before any device enumeration, exactly like ch567ctl.c).
    let report: Vec<u8>;
    let mut expect_recv = true; // all SendCmdToCH567 commands read the 6-byte echo

    match cmd.as_str() {
        "power-on" | "power-off" => {
            let level = if cmd == "power-on" { 1u8 } else { 0 };
            if opts.use7 {
                let r = build_power_report7(level);
                report = r.to_vec();
                expect_recv = false; // WinUSB 7-byte framing has no echo dance here
            } else {
                let r = build_power_report(level);
                report = r.to_vec();
            }
        }
        "status" => {
            report = build_status_poll().to_vec();
        }
        "fw-version" => {
            report = build_fw_version_request().to_vec();
        }
        "switch" => {
            let Some(src) = pos.next() else {
                eprintln!("ch567ctl: switch needs hdmi|typec|N");
                std::process::exit(2);
            };
            let val: u8 = if src == "hdmi" {
                SOURCE_HDMI
            } else if src == "typec" {
                SOURCE_TYPEC
            } else {
                strtoul0(&src).min(0xFF) as u8
            };
            report = build_switch_source_report(val).to_vec();
        }
        "ite9323" => {
            let Some(arg) = pos.next() else {
                eprintln!("ch567ctl: ite9323 needs on|off");
                std::process::exit(2);
            };
            let Some(lvl) = parse_onoff(&arg, "on", "off") else {
                eprintln!("ch567ctl: ite9323 needs on|off");
                std::process::exit(2);
            };
            report = build_ite9323_power_report(lvl).to_vec();
        }
        "camera" => {
            let Some(which) = pos.next() else {
                eprintln!("ch567ctl: camera needs d7|laptop");
                std::process::exit(2);
            };
            let lvl: u8 = if which == "d7" || which == "1" {
                1
            } else if which == "laptop" || which == "0" {
                0
            } else {
                eprintln!("ch567ctl: camera needs d7|laptop");
                std::process::exit(2);
            };
            report = build_io_report(IO_569_POWER, CMD_CAMERA_SWITCH, lvl).to_vec();
        }
        "edid" => {
            let Some(arg) = pos.next() else {
                eprintln!("ch567ctl: edid needs a hex resolution code");
                std::process::exit(2);
            };
            report = build_set_edid_report(strtoul_hex(&arg).min(0xFF) as u8).to_vec();
        }
        "send" => {
            let Some(arg) = pos.next() else {
                eprintln!("ch567ctl: send needs hex bytes");
                std::process::exit(2);
            };
            let Some(bytes) = parse_hex(&arg, 64) else {
                eprintln!("ch567ctl: bad hex '{arg}'");
                std::process::exit(2);
            };
            if bytes.is_empty() {
                eprintln!("ch567ctl: bad hex '{arg}'");
                std::process::exit(2);
            }
            expect_recv = opts.want_recv;
            report = bytes;
        }
        _ => {
            eprintln!("ch567ctl: unknown command '{cmd}'");
            usage();
        }
    }
    let rlen = report.len();

    let devs = match hidraw::list_devices(opts.vid, opts.pid) {
        Ok(devs) => devs,
        Err(e) => {
            eprintln!("ch567ctl: {e}");
            std::process::exit(1);
        }
    };

    // Select targets.
    let mut sel: Vec<&sc1233::ch567_hidraw::Dev> = Vec::new();
    for d in &devs {
        if let Some(node) = &opts.node {
            if &d.node != node {
                continue;
            }
        }
        if let Some(iface) = opts.iface {
            if d.iface != iface {
                continue;
            }
        }
        sel.push(d);
    }
    if sel.is_empty() {
        eprintln!(
            "ch567ctl: no match for node={} iface={} among {} device(s)",
            opts.node.as_deref().unwrap_or("-"),
            opts.iface.unwrap_or(-1),
            devs.len()
        );
        std::process::exit(1);
    }
    if sel.len() > 1 && !opts.all {
        eprintln!(
            "ch567ctl: {} devices match; pick --node/--iface or --all:",
            sel.len()
        );
        for d in &sel {
            eprintln!("  {:<16} iface={} {}", d.node, d.iface, d.name);
        }
        std::process::exit(1);
    }

    let mut rc = 0;
    for d in sel {
        let mut prepend = opts.report_id;
        if prepend.is_none() {
            match hidraw::report_id_used(&d.node) {
                Ok(used) => prepend = Some(used),
                Err(e) => {
                    eprintln!("ch567ctl: {e}");
                    rc = 1;
                    continue;
                }
            }
        }
        let prepend = prepend.unwrap_or(false);
        print!(
            "{}{} {} -> {} ({} bytes{}): ",
            if opts.dry_run {
                "would send to "
            } else {
                "send to "
            },
            d.node,
            d.name,
            cmd,
            rlen,
            if prepend { " +0x00 report-id" } else { "" }
        );
        print_report(&report);
        if opts.dry_run {
            continue;
        }
        let fd = match hidraw::open(d) {
            Ok(fd) => fd,
            Err(e) => {
                eprintln!("ch567ctl: {e}");
                rc = 1;
                continue;
            }
        };
        if !expect_recv {
            match hidraw::write_report(fd.fd(), &report, prepend) {
                Ok(()) => println!("  written"),
                Err(e) => {
                    eprintln!("ch567ctl: {}: {e}", d.node);
                    rc = 1;
                }
            }
            continue;
        }
        let mut resp = [0u8; CMD_REPORT_LEN];
        match hidraw::transact(fd.fd(), &report, &mut resp, prepend) {
            Ok(()) => {
                print!("  recv: ");
                print_report(&resp);
                if cmd == "fw-version" {
                    if let Some((maj, min, pat)) = parse_fw_version(&resp) {
                        println!("  version: {maj:x}.{min:x}.{pat:x}");
                    }
                } else if cmd == "status" {
                    if let Some(st) = parse_status(&resp) {
                        println!(
                            "  io_state={} mic_slow={} mic_fast={} byte3_30={} byte3_c0={} byte4_01={}",
                            hash_hex(st.io_state),
                            i32::from(st.mic_slow),
                            i32::from(st.mic_fast),
                            hash_hex(st.byte3_30),
                            hash_hex(st.byte3_c0),
                            i32::from(st.byte4_01)
                        );
                    }
                }
            }
            Err(e) => {
                eprintln!("ch567ctl: {}: {e}", d.node);
                rc = 1;
            }
        }
    }

    // Keep constant-set lint quiet for C-parity constants only used in
    // some build paths.
    std::process::exit(rc);
}
