//! Notes + stubs from IDA of `UVCDll.dll`.
//!
//! **Finding:** exports are a **UVC gadget / inject** API, not capture:
//! `InitUVCDevice`, `UnInitUVCDevice`, `SendVideoDatatoUVCSync`, `GetHWStatus`,
//! `ShowFrameInfo`. Windows uses this to push frames into the inside-box 569
//! UVC path. Linux room capture stays on **kernel UVC** for `351e:00d0`.
//!
//! This crate documents the contract and provides a no-op Linux stub so we
//! never load the DLL. A real gadget port would use `v4l2loopback` / ConfigFS
//! UVC — only if product needs inside-box inject.

use anyhow::{bail, Result};

/// Windows export surface (ordinals 1..=5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UvcDllExport {
    GetHwStatus = 1,
    InitUvcDevice = 2,
    SendVideoDataToUvcSync = 3,
    ShowFrameInfo = 4,
    UnInitUvcDevice = 5,
}

#[derive(Debug, Default)]
pub struct UvcGadgetStub {
    initialized: bool,
}

impl UvcGadgetStub {
    pub fn init(&mut self) -> Result<()> {
        // Product path: kernel UVC capture. Gadget init is deferred.
        self.initialized = true;
        Ok(())
    }

    pub fn uninit(&mut self) {
        self.initialized = false;
    }

    pub fn send_frame_sync(&self, _nv12_or_mjpeg: &[u8]) -> Result<()> {
        if !self.initialized {
            bail!("UVC gadget stub not initialized");
        }
        // No-op: do not emulate Windows UVCDll on Linux yet.
        Ok(())
    }

    pub fn hw_status(&self) -> i32 {
        if self.initialized {
            1
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_lifecycle() {
        let mut g = UvcGadgetStub::default();
        assert_eq!(g.hw_status(), 0);
        g.init().unwrap();
        assert_eq!(g.hw_status(), 1);
        g.send_frame_sync(&[0u8; 16]).unwrap();
        g.uninit();
    }
}
