//! sc1233 — userspace FT4222/SC1233 presence-radar transport plus the
//! CH567 board-MCU HID control.
//!
//! Rust port of `dten_re/src` (behavior-identical port of the DTENMotion.exe
//! RE findings: chipboot → setup_seq → rs_start_kick; DETOUT P3 trigger;
//! 13-reg distance window; 52-byte parse frame). Transport only: no presence
//! policy, no panel, no blank/wake decisions.
//!
//! Conventions:
//!   - fallible functions return `Result<T, String>` with the C `err` text
//!   - handles ([`ft4222::Spi`]/[`ft4222::Gpio`]) are opaque; open with the
//!     `open_*` functions, release with [`ft4222::close_quiet`]
//!   - the vendor `libft4222.so` is dlopen()ed at runtime via `libloading`
//!     (the only non-in-house binary); everything else is plain Linux APIs

pub mod assets;
pub mod ch567;
pub mod ch567_hidraw;
pub mod crc;
pub mod ft4222;
pub mod pack;
pub mod parse;
pub mod recipe;
pub mod transport;
