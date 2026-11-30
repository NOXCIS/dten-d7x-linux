//! Hardware gate for the SC1233 radar (DTEN D7X with the FT4222 pair).
//!
//! Ignored unless DTEN_SC1233_HW=1 is set (run with
//! `cargo test -- --include-ignored` or scripts/test-sc1233.sh
//! --hardware/--soak). Skips itself when no FT4222 A interface is present,
//! exactly like the CLI without hardware.
//!
//! - `hardware_bringup`: full DTENMotion bring-up + one parsed frame.
//! - `hardware_soak`: watch-detout stream for DTEN_SC1233_SOAK_SECONDS
//!   (default 86400 = the 24-hour soak from the migration plan).

use std::time::{Duration, Instant};

use sc1233::assets::Assets;
use sc1233::ft4222;
use sc1233::parse::{parse_distance_frame, DEFAULT_PEAK_MIN, FIFO_FRAME_LEN};
use sc1233::recipe::host_recipe;
use sc1233::transport::{
    arm_detout_trigger, chipboot, pick_gpio_loc, read_distance_regs, read_fifo_frame,
    rs_start_kick, setup_seq,
};

fn assets_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../dten_re/assets")
}

fn hardware_enabled() -> bool {
    matches!(
        std::env::var("DTEN_SC1233_HW").as_deref(),
        Ok("1") | Ok("yes") | Ok("true")
    )
}

fn ft_present() -> bool {
    ft4222::list_locations(true)
        .map(|l| !l.is_empty())
        .unwrap_or(false)
}

fn bring_up() -> Option<(ft4222::Spi, ft4222::Gpio)> {
    let assets = Assets::load(&assets_dir()).expect("assets load");
    let recipe = host_recipe("p0_p1_5");
    ft4222::heal_reset();
    let a_locs = ft4222::list_locations(true).expect("list A");
    let b_locs = ft4222::list_locations(false).unwrap_or_default();
    for &spi_loc in &a_locs {
        let gpio_loc = pick_gpio_loc(spi_loc, &b_locs);
        if gpio_loc < 0 {
            continue;
        }
        let spi = match ft4222::open_spi(spi_loc) {
            Ok(spi) => spi,
            Err(_) => continue,
        };
        let gpio = match ft4222::open_gpio(gpio_loc as u32) {
            Ok(gpio) => gpio,
            Err(_) => {
                ft4222::close_quiet(Some(spi), None);
                continue;
            }
        };
        let boot = chipboot(&spi, &gpio, Some(&recipe), 1.0);
        let Ok(boot) = boot else {
            ft4222::close_quiet(Some(spi), Some(gpio));
            continue;
        };
        if !boot.ok {
            eprintln!("chipboot: {}", boot.chip_status);
            ft4222::close_quiet(Some(spi), Some(gpio));
            continue;
        }
        if !setup_seq(&spi, &assets).map(|s| s.ok).unwrap_or(false) {
            ft4222::close_quiet(Some(spi), Some(gpio));
            continue;
        }
        if !rs_start_kick(&spi).map(|s| s.ok).unwrap_or(false) {
            ft4222::close_quiet(Some(spi), Some(gpio));
            continue;
        }
        if !arm_detout_trigger(&gpio, 3) {
            eprintln!("continuing without GPIO trigger arm");
        }
        println!(
            "bringup ok spi={spi_loc} gpio={gpio_loc} chip={}",
            boot.chip_status
        );
        return Some((spi, gpio));
    }
    None
}

#[test]
#[ignore = "hardware: DTEN_SC1233_HW=1 with a D7X panel attached"]
fn hardware_bringup() {
    if !hardware_enabled() {
        eprintln!("DTEN_SC1233_HW not set; skipping");
        return;
    }
    if !ft_present() {
        eprintln!("no FT4222 A interface; skipping");
        return;
    }
    let Some((spi, gpio)) = bring_up() else {
        panic!("SC1233 bring-up failed on all pairs");
    };
    let regs = read_distance_regs(&spi).expect("register window");
    let mut fifo = [0u8; FIFO_FRAME_LEN];
    read_fifo_frame(&spi, &mut fifo).expect("FIFO read");
    let frame = parse_distance_frame(&regs, DEFAULT_PEAK_MIN);
    println!(
        "frame: person={} distance={} peak={} valid_slots={} dists={:?} peaks={:?}",
        frame.person, frame.distance, frame.peak, frame.valid_slots, frame.dists, frame.peaks
    );
    ft4222::close_quiet(Some(spi), Some(gpio));
}

#[test]
#[ignore = "hardware soak: DTEN_SC1233_HW=1 + DTEN_SC1233_SOAK_SECONDS (default 86400)"]
fn hardware_soak() {
    if !hardware_enabled() {
        eprintln!("DTEN_SC1233_HW not set; skipping");
        return;
    }
    if !ft_present() {
        eprintln!("no FT4222 A interface; skipping");
        return;
    }
    let soak_secs: u64 = std::env::var("DTEN_SC1233_SOAK_SECONDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(86_400);
    let Some((spi, gpio)) = bring_up() else {
        panic!("SC1233 bring-up failed on all pairs");
    };

    let start = Instant::now();
    let deadline = start + Duration::from_secs(soak_secs);
    let mut samples: u64 = 0;
    let mut edges: u64 = 0;
    let mut last_p3: i32 = -1;
    let mut last_beat = Instant::now();
    while Instant::now() < deadline {
        let p3 = ft4222::gpio_read(&gpio, 3).expect("gpio read");
        samples += 1;
        let rising = last_p3 >= 0 && i32::from(p3) != last_p3 && p3 == 1;
        if rising {
            edges += 1;
            let regs = read_distance_regs(&spi).expect("register window");
            let mut fifo = [0u8; FIFO_FRAME_LEN];
            read_fifo_frame(&spi, &mut fifo).expect("FIFO read");
            let frame = parse_distance_frame(&regs, DEFAULT_PEAK_MIN);
            println!(
                "frame: person={} distance={} peak={} valid_slots={}",
                frame.person, frame.distance, frame.peak, frame.valid_slots
            );
        }
        last_p3 = i32::from(p3);
        if last_beat.elapsed() >= Duration::from_secs(60) {
            last_beat = Instant::now();
            eprintln!("soak: samples={samples} edges={edges}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!("soak complete: samples={samples} edges={edges}");
    ft4222::close_quiet(Some(spi), Some(gpio));
}
