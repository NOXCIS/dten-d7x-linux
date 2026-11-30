//! 52-byte distance/peak frame parse — exact port of the Python
//! `parse_distance_frame`, itself a port of DTENMotion 0xdfd0 (verified by
//! Ghidra): five (distance, peak) slots; a slot is valid when distance
//! <= 0x15e0 and peak >= peak_min; peak = u8(trunc(log10(u32) * 10)).
//! The consumer loop (RadarSensor::implDistanceMode @0xa4c0) reports the
//! first max-peak slot's (distance, peak).

/// FIFO frame register list (`rs_get_distance` @0xe150): dists from
/// 0x1BC/0x1BD/0x1BE halves, peaks from 0x19B-0x19F, 0x1A0-0x1A4.
pub const DIST_REGS: [u16; NUM_DIST_REGS] = [
    0x1BC, 0x1BD, 0x1BE, //
    0x19B, 0x19C, 0x19D, 0x19E, 0x19F, //
    0x1A0, 0x1A1, 0x1A2, 0x1A3, 0x1A4,
];

/// Number of registers in the distance window.
pub const NUM_DIST_REGS: usize = 13;
/// Frame byte offset of distance slot j (out slot order 0..4) — 0xdfd0.
pub const SLOT_BYTE_OFFSETS: [usize; 5] = [2, 0, 6, 4, 8];
/// Frame byte offset of the first slot's u32 LE peak.
pub const PEAK_OFFSET: usize = 12;
/// Parsed frame length in bytes.
pub const FIFO_FRAME_LEN: usize = 52;
/// Distance value reported when no target occupies a slot.
pub const INVALID_DISTANCE: u16 = 0x7FFF;
/// 5600 chip units; above = far/none.
pub const DIST_CLAMP: u16 = 0x15E0;
/// xmm6 const at rdata 0xb63f0.
pub const PEAK_LOG10_SCALE: f64 = 10.0;
/// Default peak floor (log10*10 scale).
pub const DEFAULT_PEAK_MIN: u8 = 15;

/// Parsed 52-byte distance frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub person: bool,
    pub valid_slots: i32,
    pub dists: [u16; 5],
    pub peaks: [u8; 5],
    /// Index of the best slot, or -1 when no slot is valid.
    pub best_slot: i32,
    pub distance: u16,
    pub peak: u8,
    /// Bytes 32..51 carry 10 raw u16 LE distances (offsets 32,34,...,50).
    pub raw_extra: [u16; 10],
    pub raw_extra_len: usize,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            person: false,
            valid_slots: 0,
            dists: [0; 5],
            peaks: [0; 5],
            best_slot: -1,
            distance: 0,
            peak: 0,
            raw_extra: [0; 10],
            raw_extra_len: 0,
        }
    }
}

#[must_use]
fn le_u16(b: &[u8]) -> u16 {
    u16::from(b[0]) | (u16::from(b[1]) << 8)
}

#[must_use]
fn le_u32(b: &[u8]) -> u32 {
    u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16 | u32::from(b[3]) << 24
}

/// Parse a distance frame from `blob` (short blobs degrade to empty).
pub fn parse_distance_frame(blob: &[u8], peak_min: u8) -> Frame {
    let len = blob.len();
    let mut dists = [0u16; 5];
    let mut peaks = [0u8; 5];

    for (slot, off) in SLOT_BYTE_OFFSETS.iter().enumerate() {
        let off = *off;
        let mut dist = if len >= off + 2 {
            le_u16(&blob[off..])
        } else {
            INVALID_DISTANCE
        };
        let poff = PEAK_OFFSET + 4 * slot;
        let raw_peak = if len >= poff + 4 {
            le_u32(&blob[poff..])
        } else {
            0
        };
        let mut peak = 0u8;
        if raw_peak != 0 {
            // C: (uint8_t)((int)(log10(raw) * 10.0) & 0xFF)
            peak = ((raw_peak as f64).log10() * PEAK_LOG10_SCALE) as i32 as u8;
        }
        if dist > DIST_CLAMP {
            dist = INVALID_DISTANCE;
            peak = 0;
        } else if peak < peak_min {
            dist = INVALID_DISTANCE;
        }
        dists[slot] = dist;
        peaks[slot] = peak;
    }

    let mut best: i32 = -1;
    for (slot, &d) in dists.iter().enumerate() {
        if d == INVALID_DISTANCE {
            continue;
        }
        let slot = slot as i32;
        if best < 0 || peaks[best as usize] < peaks[slot as usize] {
            best = slot;
        }
    }

    let mut out = Frame {
        person: best >= 0,
        best_slot: best,
        distance: if best >= 0 { dists[best as usize] } else { 0 },
        peak: if best >= 0 { peaks[best as usize] } else { 0 },
        ..Frame::default()
    };
    let mut extra = 0usize;
    let mut off = 32usize;
    while off + 2 <= len && extra < 10 {
        out.raw_extra[extra] = le_u16(&blob[off..]);
        extra += 1;
        off += 2;
    }
    out.raw_extra_len = extra;
    out.valid_slots = dists.iter().filter(|&&d| d != INVALID_DISTANCE).count() as i32;
    out.dists = dists;
    out.peaks = peaks;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build the 52-byte register window like the C tests' make_frame.
    fn make_frame(dists: &[u16; 5], peak_u32s: &[u32; 5]) -> [u8; FIFO_FRAME_LEN] {
        let mut blob = [0u8; FIFO_FRAME_LEN];
        for (slot, &off) in SLOT_BYTE_OFFSETS.iter().enumerate() {
            blob[off] = (dists[slot] & 0xFF) as u8;
            blob[off + 1] = (dists[slot] >> 8) as u8;
        }
        for (i, &p) in peak_u32s.iter().enumerate() {
            let off = PEAK_OFFSET + 4 * i;
            blob[off..off + 4].copy_from_slice(&p.to_le_bytes());
        }
        blob
    }

    const DISTS: [u16; 5] = [0x0100, 0x0040, 0x0400, 0x0100, 0x0180];

    #[test]
    fn person_vs_empty() {
        let blob = make_frame(&DISTS, &[250_000, 0, 0, 0, 0]);
        let f = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
        assert!(f.person);
        assert_eq!(f.valid_slots, 1);
        assert_eq!(f.distance, 0x0100);
        assert_eq!(f.peak, 53);
        assert_eq!(f.best_slot, 0);

        let blob = make_frame(&DISTS, &[0, 0, 0, 0, 0]);
        let f = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
        assert!(!f.person);
        assert_eq!(f.valid_slots, 0);
        assert_eq!(f.distance, 0);
    }

    #[test]
    fn log10_scaling() {
        let blob = make_frame(&DISTS, &[10, 0, 0, 0, 0]);
        let f = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
        assert!(!f.person); // log10(10)*10 = 10 < 15

        let blob = make_frame(&DISTS, &[100, 0, 0, 0, 0]);
        let f = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
        assert!(f.person); // log10(100)*10 = 20 >= 15
        assert_eq!(f.peak, 20);
    }

    #[test]
    fn far_slot_invalid() {
        let far = [0x2000u16, 0, 0, 0, 0];
        let blob = make_frame(&far, &[1_000_000, 0, 0, 0, 0]);
        let f = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
        assert!(!f.person); // 0x2000 > 0x15e0 -> slot invalid
    }

    #[test]
    fn best_first_max_peak() {
        let blob = make_frame(&DISTS, &[100_000, 1_000_000, 0, 0, 0]);
        let f = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
        assert_eq!(f.valid_slots, 2);
        // log10(1e6)*10 = 60 beats log10(1e5)*10 = 50.
        assert_eq!(f.best_slot, 1);
        assert_eq!(f.peak, 60);
    }

    #[test]
    fn short_blob_empty() {
        let f = parse_distance_frame(&[0x40, 0x00], DEFAULT_PEAK_MIN);
        assert!(!f.person);
        assert_eq!(f.valid_slots, 0);
    }

    #[test]
    fn raw_extra() {
        let blob: Vec<u8> = (0..FIFO_FRAME_LEN as u8).collect();
        let f = parse_distance_frame(&blob, DEFAULT_PEAK_MIN);
        assert_eq!(f.raw_extra_len, 10);
        assert_eq!(f.raw_extra[0], 0x2120); // le u16 at 32
        assert_eq!(f.raw_extra[9], 0x3332); // le u16 at 50
    }
}
