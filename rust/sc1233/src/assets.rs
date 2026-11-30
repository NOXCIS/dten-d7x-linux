//! A02 asset loading — mirror of the Python `load_assets()`:
//! - `A02_addrs.bin`: 54 x u16 LE (108 B)
//! - `A02_vals.bin`:  54 x u32 LE (216 B)
//! - `A02_fw_20000.bin`: exactly 0xB20 B
//! - `A02_fw_30000.bin`: exactly 0x80 B
//! - `crc_20000 = window_crc(0x20000, fw)`, `crc_30000 = window_crc(0x30000, extra)`

use std::path::Path;

use crate::crc::window_crc;

/// Register setup table length (entries).
pub const TABLE_LEN: usize = 54;
/// FW window at 0x20000 length in bytes.
pub const FW_20000_LEN: usize = 0xB20;
/// FW window at 0x30000 length in bytes.
pub const FW_30000_LEN: usize = 0x80;

/// A02 asset bundle for the setup sequence.
#[derive(Debug, Clone)]
pub struct Assets {
    pub addrs: [u16; TABLE_LEN],
    pub vals: [u32; TABLE_LEN],
    pub fw_20000: Vec<u8>,
    pub fw_30000: Vec<u8>,
    pub crc_20000: u16,
    pub crc_30000: u16,
}

fn read_file(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    let path = dir.join(name);
    std::fs::read(&path).map_err(|_| format!("cannot open asset {}", path.display()))
}

fn le_u16_at(b: &[u8], i: usize) -> u16 {
    u16::from(b[i]) | u16::from(b[i + 1]) << 8
}

fn le_u32_at(b: &[u8], i: usize) -> u32 {
    u32::from(b[i])
        | u32::from(b[i + 1]) << 8
        | u32::from(b[i + 2]) << 16
        | u32::from(b[i + 3]) << 24
}

impl Assets {
    /// Load and validate the A02 assets under `dir`.
    pub fn load(dir: &Path) -> Result<Assets, String> {
        let dir_text = dir.display().to_string();
        let addrs = read_file(dir, "A02_addrs.bin")?;
        let vals = read_file(dir, "A02_vals.bin")?;
        if addrs.len() != TABLE_LEN * 2 || vals.len() != TABLE_LEN * 4 {
            return Err(format!("unexpected A02 table sizes under {dir_text}"));
        }
        let mut parsed = Assets {
            addrs: [0; TABLE_LEN],
            vals: [0; TABLE_LEN],
            fw_20000: Vec::new(),
            fw_30000: Vec::new(),
            crc_20000: 0,
            crc_30000: 0,
        };
        for i in 0..TABLE_LEN {
            parsed.addrs[i] = le_u16_at(&addrs, i * 2);
            parsed.vals[i] = le_u32_at(&vals, i * 4);
        }

        parsed.fw_20000 = read_file(dir, "A02_fw_20000.bin")?;
        parsed.fw_30000 = read_file(dir, "A02_fw_30000.bin")?;
        if parsed.fw_20000.len() != FW_20000_LEN || parsed.fw_30000.len() != FW_30000_LEN {
            return Err(format!("unexpected SC1233 FW sizes under {dir_text}"));
        }
        // C: (uint16_t)(0x20000 & 0xFFFF) — the window address truncated
        // to u16 is 0x0000 for both FW windows.
        parsed.crc_20000 = window_crc(0x0000, &parsed.fw_20000);
        parsed.crc_30000 = window_crc(0x0000, &parsed.fw_30000);
        Ok(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assets_dir() -> std::path::PathBuf {
        // The C reference checkout lives next to the repo tree.
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    #[test]
    fn load_real_assets_and_crcs() {
        let assets = Assets::load(&assets_dir()).expect("assets load");
        assert_eq!(assets.addrs.len(), TABLE_LEN);
        assert_eq!(assets.fw_20000.len(), FW_20000_LEN);
        assert_eq!(assets.fw_30000.len(), FW_30000_LEN);
        // Known-windows values from the DTENMotion RE.
        assert_eq!(assets.crc_20000, 0xCCFD);
        assert_eq!(assets.crc_30000, 0x10A7);
        assert_eq!(window_crc(0x0000, &assets.fw_20000), assets.crc_20000);
        assert_eq!(window_crc(0x0000, &assets.fw_30000), assets.crc_30000);
    }

    #[test]
    fn missing_dir_is_an_error() {
        assert!(Assets::load(Path::new("/nonexistent/sc1233-assets")).is_err());
    }
}
