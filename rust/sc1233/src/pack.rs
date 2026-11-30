//! SPI frame packing — mirrors the Python pack_write/pack_read/pack_bulk:
//!
//! ```text
//! WRITE: 02 | A[23:16] | A[15:8] | A[7:0] | payload (u32 BE for regs)
//! READ:  0B | A[23:16] | A[15:8] | A[7:0]
//! ```

/// SC1233 FIFO frame window (the read clears the DETOUT latch).
pub const FIFO_FRAME_ADDR: u32 = 0x010000;
/// Chip status register (bit 0 = busy after rs_start).
pub const STATUS_REG: u32 = 0x0F;

/// Build an 8-byte register write frame: `02 | addr[23:0] | value[31:0]`.
#[must_use]
pub fn pack_write(addr: u32, value: u32) -> [u8; 8] {
    [
        0x02,
        ((addr >> 16) & 0xFF) as u8,
        ((addr >> 8) & 0xFF) as u8,
        (addr & 0xFF) as u8,
        ((value >> 24) & 0xFF) as u8,
        ((value >> 16) & 0xFF) as u8,
        ((value >> 8) & 0xFF) as u8,
        (value & 0xFF) as u8,
    ]
}

/// Build a 4-byte register read frame: `0B | addr[23:0]`.
#[must_use]
pub fn pack_read(addr: u32) -> [u8; 4] {
    [
        0x0B,
        ((addr >> 16) & 0xFF) as u8,
        ((addr >> 8) & 0xFF) as u8,
        (addr & 0xFF) as u8,
    ]
}

/// Build a bulk write frame: `02 | addr[23:0] | payload` (4 + len bytes).
#[must_use]
pub fn pack_bulk(addr: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + payload.len());
    out.push(0x02);
    out.push(((addr >> 16) & 0xFF) as u8);
    out.push(((addr >> 8) & 0xFF) as u8);
    out.push((addr & 0xFF) as u8);
    out.extend_from_slice(payload);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_layout() {
        assert_eq!(
            pack_write(0x9B, 0x1FFC44),
            [0x02, 0x00, 0x00, 0x9B, 0x00, 0x1F, 0xFC, 0x44]
        );
    }

    #[test]
    fn read_layout() {
        assert_eq!(pack_read(STATUS_REG), [0x0B, 0x00, 0x00, 0x0F]);
        assert_eq!(pack_read(FIFO_FRAME_ADDR), [0x0B, 0x01, 0x00, 0x00]);
    }

    #[test]
    fn bulk_layout() {
        assert_eq!(
            pack_bulk(0x9B, &[0xAA, 0xBB, 0xCC]),
            [0x02, 0x00, 0x00, 0x9B, 0xAA, 0xBB, 0xCC]
        );
    }
}
