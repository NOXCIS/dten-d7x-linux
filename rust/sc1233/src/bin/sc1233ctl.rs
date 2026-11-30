//! sc1233ctl — bring up and exercise the SC1233 presence radar over FT4222.
//!
//! Subcommands:
//!   ls             list FT4222 A (SPI) / B (GPIO) interface locations
//!   init           chipReset → chipboot → setup_seq → rs_start_kick, then close
//!   watch-detout   full bring-up, then stream DETOUT P3 rising edges + frames
//!   read-distance  full bring-up, one status/reg/FIFO read, print parsed frame
//!
//! Transport only: no presence policy, no panel, no blank/wake decisions.
//! The DETOUT frame/heartbeat lines and the `ls` output/exit code are the
//! contract parsed by radar-daemon / presence-policy / presence-policy.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use clap::{Parser, Subcommand};

use sc1233::assets::Assets;
use sc1233::ft4222::{self, Gpio, Spi};
use sc1233::parse::{parse_distance_frame, DEFAULT_PEAK_MIN, FIFO_FRAME_LEN};
use sc1233::recipe::host_recipe;
use sc1233::transport::{
    arm_detout_trigger, chipboot, detout_trigger_rising, pick_gpio_loc, read_distance_regs,
    read_fifo_frame, rs_start_kick, setup_seq, BootResult, SeqResult, StartResult,
};

static G_STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_sigint(_sig: i32) {
    G_STOP.store(true, Ordering::SeqCst);
}

fn clock_str() -> String {
    let t = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    let mut buf = [0u8; 32];
    let fmt = b"%H:%M:%S\0";
    let n = unsafe { libc::strftime(buf.as_mut_ptr().cast(), buf.len(), fmt.as_ptr().cast(), &tm) };
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[derive(Parser)]
#[command(
    name = "sc1233ctl",
    about = "bring up and exercise the SC1233 presence radar over FT4222",
    disable_version_flag = true
)]
struct Cli {
    /// host recipe (default: board_a)
    #[arg(long, global = true, value_name = "R")]
    recipe: Option<String>,
    /// A02 asset directory (default: ./assets)
    #[arg(long, global = true, value_name = "DIR")]
    assets: Option<String>,
    /// skip heal_reset() (init only)
    #[arg(long, global = true)]
    no_reset: bool,
    /// watch-detout duration in seconds (0 = until SIGINT)
    #[arg(long, global = true, value_name = "N")]
    seconds: Option<f64>,
    /// watch-detout poll rate (default: 200)
    #[arg(long, global = true, value_name = "HZ")]
    poll_hz: Option<f64>,

    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// list FT4222 A (SPI) / B (GPIO) locations
    Ls,
    /// chipboot + setup_seq + rs_start, then close
    Init,
    /// stream DETOUT P3 rising edges + frames
    WatchDetout,
    /// one parsed distance frame
    ReadDistance,
}

struct BringupInfo {
    recipe: String,
    spi_loc: u32,
    gpio_loc: u32,
    order: &'static str,
    ab_ms: f64,
    boot: BootResult,
    seq: SeqResult,
    start: StartResult,
}

/// One full DTENMotion bring-up on the first usable FT4222 A/B pair.
/// On success the SPI and GPIO handles are left OPEN (caller closes).
fn bring_up(
    recipe_name: &str,
    assets_dir: &str,
    do_reset: bool,
) -> Result<(Spi, Gpio, BringupInfo), String> {
    let assets = Assets::load(std::path::Path::new(assets_dir))?;
    let recipe = host_recipe(recipe_name);

    if do_reset {
        ft4222::heal_reset();
    }

    let a_locs = ft4222::list_locations(true)?;
    let b_locs = match ft4222::list_locations(false) {
        Ok(locs) => locs,
        Err(e) => return Err(format!("cannot list FT4222 B: {e}")),
    };

    if a_locs.is_empty() {
        return Err("no FT4222 A interface found — is another process holding it?".to_string());
    }

    for &spi_loc in &a_locs {
        let gpio_loc = pick_gpio_loc(spi_loc, &b_locs);
        if gpio_loc < 0 {
            continue;
        }
        let gpio_loc = gpio_loc as u32;
        let spi = match ft4222::open_spi(spi_loc) {
            Ok(spi) => spi,
            Err(e) => {
                eprintln!("SC1233: open_spi loc={spi_loc} failed: {e}");
                continue;
            }
        };
        let gpio = match ft4222::open_gpio(gpio_loc) {
            Ok(gpio) => gpio,
            Err(e) => {
                eprintln!("SC1233: open_gpio loc={gpio_loc} failed: {e}");
                ft4222::close_quiet(Some(spi), None);
                continue;
            }
        };
        let boot = match chipboot(&spi, &gpio, Some(&recipe), 1.0) {
            Ok(boot) => boot,
            Err(e) => {
                eprintln!("SC1233: chipboot spi={spi_loc} gpio={gpio_loc} failed: {e}");
                ft4222::close_quiet(Some(spi), Some(gpio));
                continue;
            }
        };
        if !boot.ok {
            eprintln!(
                "SC1233: chipboot spi={spi_loc} failed: {}",
                boot.chip_status
            );
            ft4222::close_quiet(Some(spi), Some(gpio));
            continue;
        }
        let seq = match setup_seq(&spi, &assets) {
            Ok(seq) => seq,
            Err(e) => {
                eprintln!("SC1233: setup_seq spi={spi_loc} failed: {e}");
                ft4222::close_quiet(Some(spi), Some(gpio));
                continue;
            }
        };
        if !seq.ok {
            eprintln!(
                "SC1233: setup_seq spi={spi_loc} failed: {}",
                seq.fail.unwrap_or("?")
            );
            ft4222::close_quiet(Some(spi), Some(gpio));
            continue;
        }
        let start = match rs_start_kick(&spi) {
            Ok(start) => start,
            Err(e) => {
                eprintln!("SC1233: rs_start spi={spi_loc} failed: {e}");
                ft4222::close_quiet(Some(spi), Some(gpio));
                continue;
            }
        };
        if !start.ok {
            eprintln!(
                "SC1233: rs_start spi={spi_loc} failed: {}",
                start.fail.unwrap_or("?")
            );
            ft4222::close_quiet(Some(spi), Some(gpio));
            continue;
        }
        if !arm_detout_trigger(&gpio, 3) {
            eprintln!("SC1233: continuing without GPIO trigger arm");
        }
        let info = BringupInfo {
            recipe: recipe_name.to_string(),
            spi_loc,
            gpio_loc,
            order: recipe.order,
            ab_ms: recipe.ab_ms,
            boot,
            seq,
            start,
        };
        return Ok((spi, gpio, info));
    }

    Err("SC1233 bring-up failed on all pairs".to_string())
}

fn print_bringup(info: &BringupInfo) {
    println!(
        "recipe:      {} (gpio_order={} ab_ms={:.1})",
        info.recipe, info.order, info.ab_ms
    );
    println!("spi_loc:     {}", info.spi_loc);
    println!("gpio_loc:    {}", info.gpio_loc);
    print!(
        "chipboot:    ok={} chip_status={} chip_id_byte=0x{:02x} f6=",
        i32::from(info.boot.ok),
        info.boot.chip_status,
        info.boot.chip_id_byte
    );
    for &b in &info.boot.f6[..info.boot.f6_len] {
        print!("{b:02x}");
    }
    println!();
    println!(
        "crc_20000:   got={:#06x} expect={:#06x} ok={}",
        info.seq.crc20000_got,
        info.seq.crc20000_expect,
        i32::from(info.seq.crc20000_ok)
    );
    println!(
        "crc_30000:   got={:#06x} expect={:#06x} ok={}",
        info.seq.crc30000_got,
        info.seq.crc30000_expect,
        i32::from(info.seq.crc30000_ok)
    );
    print!("rs_start:    ok={}", i32::from(info.start.ok));
    if let Some(fail) = info.start.fail {
        print!(" fail={fail}");
    }
    print!(" status_05=");
    for &b in &info.start.status_05[..info.start.status_05_len] {
        print!("{b:02x}");
    }
    println!();
}

fn cmd_ls() -> i32 {
    let a_locs = match ft4222::list_locations(true) {
        Ok(locs) => locs,
        Err(e) => {
            eprintln!("ls failed: {e}");
            return 1;
        }
    };
    let b_locs = ft4222::list_locations(false).unwrap_or_default();

    print!("FT4222 A (SPI):  ");
    if a_locs.is_empty() {
        print!("none");
    }
    for (i, loc) in a_locs.iter().enumerate() {
        print!("{}{loc}", if i == 0 { "" } else { ", " });
    }
    println!();
    print!("FT4222 B (GPIO): ");
    if b_locs.is_empty() {
        print!("none");
    }
    for (i, loc) in b_locs.iter().enumerate() {
        print!("{}{loc}", if i == 0 { "" } else { ", " });
    }
    println!();
    println!(
        "present: {}",
        if a_locs.is_empty() { "false" } else { "true" }
    );
    if a_locs.is_empty() {
        1
    } else {
        0
    }
}

fn cmd_init(recipe: &str, assets_dir: &str, no_reset: bool) -> i32 {
    match bring_up(recipe, assets_dir, !no_reset) {
        Ok((spi, gpio, info)) => {
            ft4222::close_quiet(Some(spi), Some(gpio));
            print_bringup(&info);
            println!("init: ok (handles closed)");
            0
        }
        Err(e) => {
            eprintln!("init failed: {e}");
            1
        }
    }
}

fn consume_frame(spi: &Spi, label: &str, edge_no: i32) {
    let now = clock_str();
    if let Err(e) = sc1233::transport::read_status_byte(spi) {
        eprintln!("[{now}] status read failed: {e}");
        return;
    }
    let regs = match read_distance_regs(spi) {
        Ok(regs) => regs,
        Err(e) => {
            eprintln!("[{now}] register window failed: {e}");
            return;
        }
    };
    let mut fifo = [0u8; FIFO_FRAME_LEN];
    if let Err(e) = read_fifo_frame(spi, &mut fifo) {
        eprintln!("[{now}] FIFO read failed: {e}");
        return;
    }
    let frame = parse_distance_frame(&regs, DEFAULT_PEAK_MIN);
    println!(
        "[{now}] {label} edge={edge_no} person={} distance={} peak={} valid_slots={} \
         dists=[{},{},{},{},{}] peaks=[{},{},{},{},{}]",
        if frame.person { "true" } else { "false" },
        frame.distance,
        frame.peak,
        frame.valid_slots,
        frame.dists[0],
        frame.dists[1],
        frame.dists[2],
        frame.dists[3],
        frame.dists[4],
        frame.peaks[0],
        frame.peaks[1],
        frame.peaks[2],
        frame.peaks[3],
        frame.peaks[4]
    );
}

fn cmd_watch_detout(recipe: &str, assets_dir: &str, seconds: f64, poll_hz: f64) -> i32 {
    let (spi, gpio, info) = match bring_up(recipe, assets_dir, true) {
        Ok(handles) => handles,
        Err(e) => {
            eprintln!("watch-detout failed: {e}");
            return 1;
        }
    };
    println!(
        "armed spi={} gpio={} recipe={} order={} ab_ms={:.1}",
        info.spi_loc, info.gpio_loc, info.recipe, info.order, info.ab_ms
    );

    unsafe {
        libc::signal(libc::SIGINT, on_sigint as *const () as libc::sighandler_t);
    }

    let period_ms = 1000.0 / f64::max(poll_hz, 5.0);
    let period = std::time::Duration::from_secs_f64(period_ms / 1000.0);
    let start = Instant::now();
    let deadline = if seconds > 0.0 {
        Some(start + std::time::Duration::from_secs_f64(seconds))
    } else {
        None
    };
    let mut samples: i64 = 0;
    let mut edges: i64 = 0;
    let mut last_p3: i32 = -1;
    let mut last_beat = Instant::now();
    let mut rc = 0;

    while !G_STOP.load(Ordering::SeqCst) {
        if let Some(deadline) = deadline {
            if Instant::now() >= deadline {
                break;
            }
        }
        let mut p3 = match ft4222::gpio_read(&gpio, 3) {
            Ok(p3) => i32::from(p3),
            Err(e) => {
                eprintln!("gpio read failed: {e}");
                rc = 1;
                break;
            }
        };
        samples += 1;
        let rising = last_p3 >= 0 && p3 != last_p3 && p3 == 1;
        if rising {
            edges += 1;
            consume_frame(&spi, "rising", edges as i32);
            match ft4222::gpio_read(&gpio, 3) {
                Ok(v) => p3 = i32::from(v),
                Err(_) => p3 = 1, // frame read cleared the latch; keep watching
            }
        } else if detout_trigger_rising(&gpio, 3) {
            edges += 1;
            consume_frame(&spi, "queue", edges as i32);
            match ft4222::gpio_read(&gpio, 3) {
                Ok(v) => p3 = i32::from(v),
                Err(_) => p3 = 1,
            }
        }
        last_p3 = p3;
        if last_beat.elapsed().as_secs_f64() * 1000.0 >= 5000.0 {
            last_beat = Instant::now();
            println!(
                "[{}] heartbeat samples={samples} edges={edges} p3={}",
                clock_str(),
                p3
            );
        }
        std::thread::sleep(period);
    }
    println!("stopped: samples={samples} edges={edges}");
    ft4222::close_quiet(Some(spi), Some(gpio));
    rc
}

fn cmd_read_distance(recipe: &str, assets_dir: &str) -> i32 {
    let (spi, gpio, info) = match bring_up(recipe, assets_dir, true) {
        Ok(handles) => handles,
        Err(e) => {
            eprintln!("read-distance failed: {e}");
            return 1;
        }
    };
    let rc = (|| -> Result<(), String> {
        sc1233::transport::read_status_byte(&spi)
            .map_err(|e| format!("status read failed: {e}"))?;
        let regs = read_distance_regs(&spi).map_err(|e| format!("register window failed: {e}"))?;
        let mut fifo = [0u8; FIFO_FRAME_LEN];
        read_fifo_frame(&spi, &mut fifo).map_err(|e| format!("FIFO read failed: {e}"))?;
        let frame = parse_distance_frame(&regs, DEFAULT_PEAK_MIN);
        println!("spi_loc:     {}", info.spi_loc);
        println!("gpio_loc:    {}", info.gpio_loc);
        println!(
            "recipe:      {} (gpio_order={} ab_ms={:.1})",
            info.recipe, info.order, info.ab_ms
        );
        println!(
            "person:      {}",
            if frame.person { "true" } else { "false" }
        );
        println!("valid_slots: {}", frame.valid_slots);
        println!("distance:    {}", frame.distance);
        println!("peak:        {}", frame.peak);
        println!(
            "dists:       [{},{},{},{},{}]",
            frame.dists[0], frame.dists[1], frame.dists[2], frame.dists[3], frame.dists[4]
        );
        println!(
            "peaks:       [{},{},{},{},{}]",
            frame.peaks[0], frame.peaks[1], frame.peaks[2], frame.peaks[3], frame.peaks[4]
        );
        println!("regs_len:    {FIFO_FRAME_LEN}");
        println!("fifo_len:    {FIFO_FRAME_LEN}");
        Ok(())
    })();
    ft4222::close_quiet(Some(spi), Some(gpio));
    if let Err(e) = rc {
        eprintln!("{e}");
        return 1;
    }
    0
}

fn usage(cli: &Cli) {
    let _ = cli;
    print!(
        "usage: sc1233ctl [-v] <command> [options]\n\
         \n\
         commands:\n\
         \x20 ls                        list FT4222 A (SPI) / B (GPIO) locations\n\
         \x20 init [--recipe R]         chipboot + setup_seq + rs_start, then close\n\
         \x20 watch-detout [--seconds N]  stream DETOUT P3 rising edges + frames\n\
         \x20 read-distance             one parsed distance frame\n\
         \n\
         options:\n\
         \x20 --recipe p0_p1_5|board_a|board_b   host recipe (default: board_a)\n\
         \x20 --assets DIR                 A02 asset directory (default: ./assets)\n\
         \x20 --no-reset                   skip heal_reset() (init only)\n\
         \x20 --poll-hz HZ                 watch-detout poll rate (default: 200)\n"
    );
}

fn main() {
    let cli = Cli::parse();
    let recipe = cli.recipe.as_deref().unwrap_or("board_a");
    let assets_dir = cli.assets.as_deref().unwrap_or("assets");
    let seconds = cli.seconds.unwrap_or(0.0);
    let poll_hz = cli.poll_hz.unwrap_or(200.0);

    let code = match cli.command {
        Some(Cmd::Ls) => cmd_ls(),
        Some(Cmd::Init) => cmd_init(recipe, assets_dir, cli.no_reset),
        Some(Cmd::WatchDetout) => cmd_watch_detout(recipe, assets_dir, seconds, poll_hz),
        Some(Cmd::ReadDistance) => cmd_read_distance(recipe, assets_dir),
        None => {
            usage(&cli);
            2
        }
    };
    std::process::exit(code);
}
