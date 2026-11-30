//! libft4222 access via dlopen — no link-time dependency, so the core
//! library and unit tests build on machines without FTDI hardware, and
//! runtime failures are explicit ("libft4222.so not found") instead of
//! loader crashes.
//!
//! The FTDI libft4222.so for Linux bundles the libftd2xx symbols it needs
//! (verified with nm on the 1.13.0 wheel), so a single dlopen suffices.

use std::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex, RwLock};

use libloading::Library;

/// FT_STATUS / FT4222_STATUS (32-bit even on LP64).
pub type FtStatus = u32;
/// BOOL (4 bytes, unsigned int).
pub type FtBool = u32;

pub const FT_OK: FtStatus = 0;
const FT_OPEN_BY_LOCATION: u32 = 4;

/// FT4222 enum values used here (LibFT4222.h / ft4222 package).
mod consts {
    use super::FtBool;

    pub const SYS_CLK_60: u32 = 0;
    pub const SPI_IO_SINGLE: u32 = 1;
    pub const CLK_DIV_2: u32 = 1;
    pub const CLK_IDLE_LOW: u32 = 0;
    pub const CLK_LEADING: u32 = 0;
    pub const SPI_SS0: u8 = 1;
    pub const DS_12MA: u32 = 2;
    pub const GPIO_OUTPUT: u32 = 0;
    pub const GPIO_INPUT: u32 = 1;
    pub const GPIO_OUTPUT_LOW: FtBool = 0;
    pub const GPIO_OUTPUT_HIGH: FtBool = 1;
    pub const GPIO_TRIGGER_RISING: u32 = 1;
}

pub use consts::GPIO_TRIGGER_RISING;

/// Function table bound from libft4222 (widths per ft4222 1.13.0 Cython
/// pxd: DWORD/ULONG/BOOL are 32-bit even on LP64).
pub struct FtApi {
    pub create_device_info_list: unsafe extern "C" fn(num_devs: *mut u32) -> FtStatus,
    pub get_device_info_detail: unsafe extern "C" fn(
        index: u32,
        flags: *mut u32,
        kind: *mut u32,
        id: *mut u32,
        loc_id: *mut u32,
        serial: *mut c_void,
        description: *mut c_void,
        handle: *mut *mut c_void,
    ) -> FtStatus,
    pub open_ex:
        unsafe extern "C" fn(arg: *mut c_void, flags: u32, handle: *mut *mut c_void) -> FtStatus,
    pub close: unsafe extern "C" fn(handle: *mut c_void) -> FtStatus,
    pub set_timeouts:
        unsafe extern "C" fn(handle: *mut c_void, read_ms: u32, write_ms: u32) -> FtStatus,
    pub set_clock: unsafe extern "C" fn(handle: *mut c_void, clk: u32) -> FtStatus,
    pub set_suspend_out: unsafe extern "C" fn(handle: *mut c_void, enable: FtBool) -> FtStatus,
    pub set_wakeup_interrupt: unsafe extern "C" fn(handle: *mut c_void, enable: FtBool) -> FtStatus,
    pub chip_reset: unsafe extern "C" fn(handle: *mut c_void) -> FtStatus,
    pub spimaster_init: unsafe extern "C" fn(
        handle: *mut c_void,
        io_line: u32,
        clock: u32,
        cpol: u32,
        cpha: u32,
        sso_map: u8,
    ) -> FtStatus,
    pub spimaster_set_lines: unsafe extern "C" fn(handle: *mut c_void, spi_mode: u32) -> FtStatus,
    pub spimaster_single_write: unsafe extern "C" fn(
        handle: *mut c_void,
        buffer: *mut u8,
        size: u16,
        transferred: *mut u16,
        is_end: FtBool,
    ) -> FtStatus,
    pub spimaster_single_readwrite: unsafe extern "C" fn(
        handle: *mut c_void,
        read_buf: *mut u8,
        write_buf: *mut u8,
        size: u16,
        transferred: *mut u16,
        is_end: FtBool,
    ) -> FtStatus,
    pub spi_set_driving_strength: unsafe extern "C" fn(
        handle: *mut c_void,
        clk_strength: u32,
        io_strength: u32,
        sso_strength: u32,
    ) -> FtStatus,
    pub gpio_init: unsafe extern "C" fn(handle: *mut c_void, dirs: *mut u32) -> FtStatus,
    pub gpio_read:
        unsafe extern "C" fn(handle: *mut c_void, port: u32, value: *mut FtBool) -> FtStatus,
    pub gpio_write: unsafe extern "C" fn(handle: *mut c_void, port: u32, value: FtBool) -> FtStatus,
    pub gpio_set_input_trigger:
        unsafe extern "C" fn(handle: *mut c_void, port: u32, trigger: u32) -> FtStatus,
    pub gpio_get_trigger_status:
        unsafe extern "C" fn(handle: *mut c_void, port: u32, queue_size: *mut u16) -> FtStatus,
    pub gpio_read_trigger_queue: unsafe extern "C" fn(
        handle: *mut c_void,
        port: u32,
        events: *mut u32,
        read_size: u16,
        size_read: *mut u16,
    ) -> FtStatus,
}

struct Loaded {
    /// Kept alive while the API is installed (None for test fakes).
    _lib: Option<Library>,
    api: Arc<FtApi>,
}

static FT: RwLock<Option<Loaded>> = RwLock::new(None);
static LOAD_LOCK: Mutex<()> = Mutex::new(());

/// Install a test double for the FT4222 API (offline unit tests).
pub fn set_api_for_tests(api: Arc<FtApi>) {
    let mut guard = FT.write().expect("ft api lock");
    *guard = Some(Loaded { _lib: None, api });
}

/// Remove any installed API (real or fake).
pub fn clear_api() {
    let mut guard = FT.write().expect("ft api lock");
    *guard = None;
}

/// True when an API table (real or fake) is installed.
#[must_use]
pub fn api_installed() -> bool {
    FT.read().expect("ft api lock").is_some()
}

pub(crate) fn ft_api() -> Result<Arc<FtApi>, String> {
    if let Some(loaded) = FT.read().expect("ft api lock").as_ref() {
        return Ok(Arc::clone(&loaded.api));
    }
    ft4222_load()?;
    FT.read()
        .expect("ft api lock")
        .as_ref()
        .map(|l| Arc::clone(&l.api))
        .ok_or_else(|| "libft4222.so not found".to_string())
}

/// dlopen search paths (agent venv / pip locations on fleet displays).
const SEARCH_PATHS: &[&str] = &[
    "libft4222.so",
    "/usr/local/lib/libft4222.so",
    "/usr/lib/libft4222.so",
    "/usr/local/venv/lib/python3.13/site-packages/ft4222/libft4222.so",
    "/usr/local/venv/lib/python3.12/site-packages/ft4222/libft4222.so",
    "/usr/local/venv/lib/python3.11/site-packages/ft4222/libft4222.so",
    "/usr/local/venv/lib/python3.10/site-packages/ft4222/libft4222.so",
    "/usr/local/lib/python3.13/dist-packages/ft4222/libft4222.so",
    "/usr/local/lib/python3.12/dist-packages/ft4222/libft4222.so",
    "/usr/local/lib/python3.11/dist-packages/ft4222/libft4222.so",
    "/usr/lib/python3/dist-packages/ft4222/libft4222.so",
];

/// Lazily dlopens libft4222 and binds every symbol; idempotent.
pub fn ft4222_load() -> Result<(), String> {
    let _load_guard = LOAD_LOCK.lock().expect("load lock");
    if FT.read().expect("ft api lock").is_some() {
        return Ok(());
    }
    let mut lib = None;
    if let Ok(env) = std::env::var("SC1233_LIBFT4222") {
        if !env.is_empty() {
            lib = unsafe { Library::new(&env) }.ok();
        }
    }
    let mut last_err: Option<String> = None;
    for path in SEARCH_PATHS {
        if lib.is_none() {
            match unsafe { Library::new(*path) } {
                Ok(handle) => lib = Some(handle),
                Err(e) => last_err = Some(e.to_string()),
            }
        }
    }
    let lib = lib.ok_or_else(|| {
        format!(
            "libft4222.so not found (tried env SC1233_LIBFT4222, \
             libft4222.so, /usr/local/lib, agent venv paths): {}",
            last_err.as_deref().unwrap_or("no detail")
        )
    })?;

    // Bind a symbol to its typed fn pointer; the pointer value is Copy and
    // independent of the borrow, the Library itself stays alive in Loaded.
    macro_rules! bind {
        ($lib:expr, $name:literal, $ty:ty) => {{
            let sym: libloading::Symbol<'_, $ty> = $lib
                .get($name)
                .map_err(|_| format!("libft4222: missing symbol {}", stringify!($name)))?;
            *sym
        }};
    }

    unsafe {
        let create_device_info_list: unsafe extern "C" fn(*mut u32) -> FtStatus = bind!(
            lib,
            b"FT_CreateDeviceInfoList\0",
            unsafe extern "C" fn(*mut u32) -> FtStatus
        );
        let get_device_info_detail: unsafe extern "C" fn(
            u32,
            *mut u32,
            *mut u32,
            *mut u32,
            *mut u32,
            *mut c_void,
            *mut c_void,
            *mut *mut c_void,
        ) -> FtStatus = bind!(
            lib,
            b"FT_GetDeviceInfoDetail\0",
            unsafe extern "C" fn(
                u32,
                *mut u32,
                *mut u32,
                *mut u32,
                *mut u32,
                *mut c_void,
                *mut c_void,
                *mut *mut c_void,
            ) -> FtStatus
        );
        let open_ex: unsafe extern "C" fn(*mut c_void, u32, *mut *mut c_void) -> FtStatus = bind!(
            lib,
            b"FT_OpenEx\0",
            unsafe extern "C" fn(*mut c_void, u32, *mut *mut c_void) -> FtStatus
        );
        let close: unsafe extern "C" fn(*mut c_void) -> FtStatus = bind!(
            lib,
            b"FT_Close\0",
            unsafe extern "C" fn(*mut c_void) -> FtStatus
        );
        let set_timeouts: unsafe extern "C" fn(*mut c_void, u32, u32) -> FtStatus = bind!(
            lib,
            b"FT_SetTimeouts\0",
            unsafe extern "C" fn(*mut c_void, u32, u32) -> FtStatus
        );
        let set_clock: unsafe extern "C" fn(*mut c_void, u32) -> FtStatus = bind!(
            lib,
            b"FT4222_SetClock\0",
            unsafe extern "C" fn(*mut c_void, u32) -> FtStatus
        );
        let set_suspend_out: unsafe extern "C" fn(*mut c_void, FtBool) -> FtStatus = bind!(
            lib,
            b"FT4222_SetSuspendOut\0",
            unsafe extern "C" fn(*mut c_void, FtBool) -> FtStatus
        );
        let set_wakeup_interrupt: unsafe extern "C" fn(*mut c_void, FtBool) -> FtStatus = bind!(
            lib,
            b"FT4222_SetWakeUpInterrupt\0",
            unsafe extern "C" fn(*mut c_void, FtBool) -> FtStatus
        );
        let chip_reset: unsafe extern "C" fn(*mut c_void) -> FtStatus = bind!(
            lib,
            b"FT4222_ChipReset\0",
            unsafe extern "C" fn(*mut c_void) -> FtStatus
        );
        let spimaster_init: unsafe extern "C" fn(*mut c_void, u32, u32, u32, u32, u8) -> FtStatus = bind!(
            lib,
            b"FT4222_SPIMaster_Init\0",
            unsafe extern "C" fn(*mut c_void, u32, u32, u32, u32, u8) -> FtStatus
        );
        let spimaster_set_lines: unsafe extern "C" fn(*mut c_void, u32) -> FtStatus = bind!(
            lib,
            b"FT4222_SPIMaster_SetLines\0",
            unsafe extern "C" fn(*mut c_void, u32) -> FtStatus
        );
        let spimaster_single_write: unsafe extern "C" fn(
            *mut c_void,
            *mut u8,
            u16,
            *mut u16,
            FtBool,
        ) -> FtStatus = bind!(
            lib,
            b"FT4222_SPIMaster_SingleWrite\0",
            unsafe extern "C" fn(*mut c_void, *mut u8, u16, *mut u16, FtBool) -> FtStatus
        );
        let spimaster_single_readwrite: unsafe extern "C" fn(
            *mut c_void,
            *mut u8,
            *mut u8,
            u16,
            *mut u16,
            FtBool,
        ) -> FtStatus = bind!(
            lib,
            b"FT4222_SPIMaster_SingleReadWrite\0",
            unsafe extern "C" fn(*mut c_void, *mut u8, *mut u8, u16, *mut u16, FtBool) -> FtStatus
        );
        let spi_set_driving_strength: unsafe extern "C" fn(*mut c_void, u32, u32, u32) -> FtStatus = bind!(
            lib,
            b"FT4222_SPI_SetDrivingStrength\0",
            unsafe extern "C" fn(*mut c_void, u32, u32, u32) -> FtStatus
        );
        let gpio_init: unsafe extern "C" fn(*mut c_void, *mut u32) -> FtStatus = bind!(
            lib,
            b"FT4222_GPIO_Init\0",
            unsafe extern "C" fn(*mut c_void, *mut u32) -> FtStatus
        );
        let gpio_read: unsafe extern "C" fn(*mut c_void, u32, *mut FtBool) -> FtStatus = bind!(
            lib,
            b"FT4222_GPIO_Read\0",
            unsafe extern "C" fn(*mut c_void, u32, *mut FtBool) -> FtStatus
        );
        let gpio_write: unsafe extern "C" fn(*mut c_void, u32, FtBool) -> FtStatus = bind!(
            lib,
            b"FT4222_GPIO_Write\0",
            unsafe extern "C" fn(*mut c_void, u32, FtBool) -> FtStatus
        );
        let gpio_set_input_trigger: unsafe extern "C" fn(*mut c_void, u32, u32) -> FtStatus = bind!(
            lib,
            b"FT4222_GPIO_SetInputTrigger\0",
            unsafe extern "C" fn(*mut c_void, u32, u32) -> FtStatus
        );
        let gpio_get_trigger_status: unsafe extern "C" fn(*mut c_void, u32, *mut u16) -> FtStatus = bind!(
            lib,
            b"FT4222_GPIO_GetTriggerStatus\0",
            unsafe extern "C" fn(*mut c_void, u32, *mut u16) -> FtStatus
        );
        let gpio_read_trigger_queue: unsafe extern "C" fn(
            *mut c_void,
            u32,
            *mut u32,
            u16,
            *mut u16,
        ) -> FtStatus = bind!(
            lib,
            b"FT4222_GPIO_ReadTriggerQueue\0",
            unsafe extern "C" fn(*mut c_void, u32, *mut u32, u16, *mut u16) -> FtStatus
        );

        let api = FtApi {
            create_device_info_list,
            get_device_info_detail,
            open_ex,
            close,
            set_timeouts,
            set_clock,
            set_suspend_out,
            set_wakeup_interrupt,
            chip_reset,
            spimaster_init,
            spimaster_set_lines,
            spimaster_single_write,
            spimaster_single_readwrite,
            spi_set_driving_strength,
            gpio_init,
            gpio_read,
            gpio_write,
            gpio_set_input_trigger,
            gpio_get_trigger_status,
            gpio_read_trigger_queue,
        };
        let mut guard = FT.write().expect("ft api lock");
        if guard.is_some() {
            return Ok(()); // raced with another loader; keep the winner
        }
        *guard = Some(Loaded {
            _lib: Some(lib),
            api: Arc::new(api),
        });
    }
    Ok(())
}

/// SPI handle from [`open_spi`].
pub struct Spi {
    pub ft: *mut c_void,
}

/// GPIO handle from [`open_gpio`].
pub struct Gpio {
    pub ft: *mut c_void,
}

/// FT_OpenEx with FT_OPEN_BY_LOCATION — the ft4222 package casts the
/// location VALUE to the pointer arg (openByLocation).
fn open_by_location(loc: u32) -> Result<*mut c_void, String> {
    let api = ft_api()?;
    let mut h: *mut c_void = std::ptr::null_mut();
    let st = unsafe { (api.open_ex)(loc as usize as *mut c_void, FT_OPEN_BY_LOCATION, &mut h) };
    if st != FT_OK || h.is_null() {
        return Err(format!("FT_OpenEx(loc={loc}) status={st}"));
    }
    Ok(h)
}

/// Fill with FT4222 A (`want_a`) or B interface locations.
pub fn list_locations(want_a: bool) -> Result<Vec<u32>, String> {
    let api = ft_api()?;
    let mut num_devs: u32 = 0;
    let st = unsafe { (api.create_device_info_list)(&mut num_devs) };
    if st != FT_OK {
        return Err(format!("FT_CreateDeviceInfoList status={st}"));
    }
    let want = if want_a { "FT4222 A" } else { "FT4222 B" };
    let mut locs = Vec::new();
    for i in 0..num_devs {
        let mut flags: u32 = 0;
        let mut kind: u32 = 0;
        let mut id: u32 = 0;
        let mut loc: u32 = 0;
        let mut serial = [0u8; 64];
        let mut desc = [0u8; 64];
        let mut h: *mut c_void = std::ptr::null_mut();
        let st = unsafe {
            (api.get_device_info_detail)(
                i,
                &mut flags,
                &mut kind,
                &mut id,
                &mut loc,
                serial.as_mut_ptr().cast(),
                desc.as_mut_ptr().cast(),
                &mut h,
            )
        };
        if st != FT_OK {
            continue;
        }
        let desc = unsafe { CStr::from_ptr(desc.as_ptr().cast()) };
        if !desc.to_string_lossy().starts_with(want) {
            continue;
        }
        locs.push(loc);
    }
    Ok(locs)
}

/// 1 when any "FT4222 A" interface is present (never panics).
#[must_use]
pub fn ft4222_present() -> bool {
    match list_locations(true) {
        Ok(locs) => !locs.is_empty(),
        Err(_) => false,
    }
}

/// Open the SPI interface on an FT4222 A location (CLK_60, single line).
pub fn open_spi(loc: u32) -> Result<Spi, String> {
    let api = ft_api()?;
    let ft = open_by_location(loc)?;
    unsafe {
        (api.set_timeouts)(ft, 5000, 5000);
        // CLK_60 best-effort, exactly like the Python open_spi.
        let _ = (api.set_clock)(ft, consts::SYS_CLK_60);
        let st = (api.spimaster_init)(
            ft,
            consts::SPI_IO_SINGLE,
            consts::CLK_DIV_2,
            consts::CLK_IDLE_LOW,
            consts::CLK_LEADING,
            consts::SPI_SS0,
        );
        if st != FT_OK {
            let _ = (api.close)(ft);
            return Err(format!("FT4222_SPIMaster_Init status={st}"));
        }
        let _ = (api.spimaster_set_lines)(ft, consts::SPI_IO_SINGLE);
        let st =
            (api.spi_set_driving_strength)(ft, consts::DS_12MA, consts::DS_12MA, consts::DS_12MA);
        if st != FT_OK {
            let _ = (api.close)(ft);
            return Err(format!("FT4222_SPI_SetDrivingStrength status={st}"));
        }
    }
    Ok(Spi { ft })
}

/// Open the GPIO interface on an FT4222 B location (P0/P1 out, P2/P3 in).
pub fn open_gpio(loc: u32) -> Result<Gpio, String> {
    let api = ft_api()?;
    let ft = open_by_location(loc)?;
    unsafe {
        (api.set_timeouts)(ft, 2000, 2000);
        // Best-effort, exactly like the Python open_gpio.
        let _ = (api.set_suspend_out)(ft, 0);
        let _ = (api.set_wakeup_interrupt)(ft, 0);
        let mut dirs: [u32; 4] = [
            consts::GPIO_OUTPUT,
            consts::GPIO_OUTPUT,
            consts::GPIO_INPUT,
            consts::GPIO_INPUT,
        ];
        let st = (api.gpio_init)(ft, dirs.as_mut_ptr());
        if st != FT_OK {
            let _ = (api.close)(ft);
            return Err(format!("FT4222_GPIO_Init status={st}"));
        }
    }
    Ok(Gpio { ft })
}

/// Close the SPI/GPIO handles quietly (best-effort FT_Close).
pub fn close_quiet(spi: Option<Spi>, gpio: Option<Gpio>) {
    let api = FT
        .read()
        .expect("ft api lock")
        .as_ref()
        .map(|l| Arc::clone(&l.api));
    if let (Some(api), Some(spi)) = (api.as_ref(), &spi) {
        unsafe { (api.close)(spi.ft) };
    }
    if let (Some(api), Some(gpio)) = (api.as_ref(), &gpio) {
        unsafe { (api.close)(gpio.ft) };
    }
    // Handles are plain pointers; letting them fall out of scope frees
    // nothing further.
}

/// Write `data` over SPI (SingleWrite, is_end = 1).
pub fn spi_write(spi: &Spi, data: &[u8]) -> Result<(), String> {
    let api = ft_api()?;
    let mut transferred: u16 = 0;
    let len = data.len().min(u16::MAX as usize) as u16;
    let st = unsafe {
        (api.spimaster_single_write)(spi.ft, data.as_ptr() as *mut u8, len, &mut transferred, 1)
    };
    if st != FT_OK || transferred != len {
        return Err(format!(
            "FT4222_SPIMaster_SingleWrite status={st} sent={transferred}/{len}"
        ));
    }
    Ok(())
}

/// Full-duplex exchange: sends `tx + 1 + rx_len` zero tail, receives
/// `rx` from the exchange tail (tx_len+1..+rx_len), exactly like the
/// Python spi_exchange.
pub fn spi_exchange(spi: &Spi, tx: &[u8], rx: &mut [u8]) -> Result<(), String> {
    let api = ft_api()?;
    let tx_len = tx.len();
    let rx_len = rx.len();
    let total = tx_len + 1 + rx_len;
    if total > 65535 {
        return Err(format!("SPI exchange too large: {total}"));
    }
    let mut buf = vec![0u8; total];
    buf[..tx_len].copy_from_slice(tx);
    let mut transferred: u16 = 0;
    let size = total as u16;
    let st = unsafe {
        (api.spimaster_single_readwrite)(
            spi.ft,
            buf.as_mut_ptr(),
            buf.as_mut_ptr(),
            size,
            &mut transferred,
            1,
        )
    };
    if st != FT_OK || transferred != size {
        return Err(format!(
            "FT4222_SPIMaster_SingleReadWrite status={st} got={transferred}/{size}"
        ));
    }
    if rx_len != 0 {
        rx.copy_from_slice(&buf[tx_len + 1..tx_len + 1 + rx_len]);
    }
    Ok(())
}

/// Drive a GPIO port high/low.
pub fn gpio_set(gpio: &Gpio, port: u8, high: bool) -> Result<(), String> {
    let api = ft_api()?;
    let value = if high {
        consts::GPIO_OUTPUT_HIGH
    } else {
        consts::GPIO_OUTPUT_LOW
    };
    let st = unsafe { (api.gpio_write)(gpio.ft, u32::from(port), value) };
    if st != FT_OK {
        return Err(format!("FT4222_GPIO_Write status={st}"));
    }
    Ok(())
}

/// Read a GPIO port level (0/1).
pub fn gpio_read(gpio: &Gpio, port: u8) -> Result<u8, String> {
    let api = ft_api()?;
    let mut value: FtBool = 0;
    let st = unsafe { (api.gpio_read)(gpio.ft, u32::from(port), &mut value) };
    if st != FT_OK {
        return Err(format!("FT4222_GPIO_Read status={st}"));
    }
    Ok(u8::from(value != 0))
}

/// chipReset on every FT4222 A, then 1.5 s settle (mirrors heal_reset).
pub fn heal_reset() {
    let locs = match list_locations(true) {
        Ok(locs) => locs,
        Err(e) => {
            eprintln!("SC1233: heal_reset cannot list FT4222 A: {e}");
            return;
        }
    };
    let Ok(api) = ft_api() else {
        return;
    };
    for loc in &locs {
        match open_by_location(*loc) {
            Ok(h) => {
                let st = unsafe { (api.chip_reset)(h) };
                if st == FT_OK {
                    eprintln!("SC1233: chipReset loc={loc} ok");
                } else {
                    eprintln!("SC1233: chipReset loc={loc} failed: status={st}");
                }
                unsafe { (api.close)(h) };
            }
            Err(e) => {
                eprintln!("SC1233: chipReset loc={loc} open failed: {e}");
            }
        }
    }
    // 1.5 s settle, exactly like the Python heal_reset.
    std::thread::sleep(std::time::Duration::from_millis(1500));
}
