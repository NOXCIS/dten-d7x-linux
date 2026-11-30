//! CLI contract: exit codes and usage output, preserved from the C parser
//! (`--help`/`-h` -> 0, anything malformed -> 2 after usage on stderr).
//!
//! Every case here must exit before the daemon reaches the USB retry loop,
//! which is unbounded without a DTEN device attached.

use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_dten-mic")
}

fn run(args: &[&str]) -> (i32, String) {
    let output = Command::new(binary())
        .args(args)
        .output()
        .expect("spawn binary");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    match output.status.code() {
        Some(code) => (code, stderr),
        None => panic!("binary was killed by a signal: {stderr}"),
    }
}

#[test]
fn help_exits_zero_with_usage() {
    for flag in ["--help", "-h"] {
        let (code, stderr) = run(&[flag]);
        assert_eq!(code, 0, "{flag} must exit 0");
        assert!(stderr.contains("usage:"), "{flag} must print usage");
        assert!(
            stderr.contains("--playback"),
            "usage must document --playback"
        );
        assert!(stderr.contains("--mix"), "usage must document --mix");
        assert!(stderr.contains("--record"), "usage must document --record");
        assert!(
            stderr.contains("--seconds"),
            "usage must document --seconds"
        );
    }
}

#[test]
fn unknown_flag_exits_two() {
    let (code, stderr) = run(&["--bogus"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("usage:"), "bad flag must print usage");
}

#[test]
fn missing_value_exits_two() {
    // C: `strcmp(argv[i],"--playback")==0 && i+1<argc` — a trailing option
    // with no value falls through to the usage branch.
    for flag in ["--playback", "--mix", "--record", "--seconds"] {
        let (code, stderr) = run(&[flag]);
        assert_eq!(code, 2, "{flag} without a value must exit 2");
        assert!(stderr.contains("usage:"));
    }
}

#[test]
fn unknown_mix_value_is_accepted_like_c() {
    // The C parser maps any unrecognized --mix value to mode 0, so the daemon
    // proceeds (here: into the no-device retry loop) instead of exiting 2.
    // Kill it after a few seconds; the contract is "did not exit 2".
    let raw = std::env::temp_dir().join("dten-mic-cli-test.raw");
    let mut child = Command::new(binary())
        .args(["--mix", "bogus", "--record"])
        .arg(&raw)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn binary");
    sleep(Duration::from_secs(3));
    let exited_two = matches!(child.try_wait(), Ok(Some(status)) if status.code() == Some(2));
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_file(&raw);
    assert!(
        !exited_two,
        "unknown --mix value must be accepted (mode 0), not rejected"
    );
}
