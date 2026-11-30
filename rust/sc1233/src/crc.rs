//! CRC-16/CCITT-FALSE (poly 0x1021, init 0xFFFF) — DTENMotion rs24g
//! window CRC helper (0xe410): over BE(u16(addr&0xFFFF)) || payload.

/// CRC-16/CCITT-FALSE over `data` starting from `init`.
#[must_use]
pub fn crc16_ccitt_false(data: &[u8], init: u16) -> u16 {
    let mut crc = init;
    for &b in data {
        for bit in (0..8).rev() {
            let mix = ((crc >> 15) & 1) ^ (u16::from(b >> bit & 1));
            crc <<= 1;
            if mix != 0 {
                crc ^= 0x1021;
            }
        }
    }
    crc
}

/// Window CRC: CRC-16/CCITT-FALSE over `BE(u16(addr)) || payload`.
#[must_use]
pub fn window_crc(addr: u16, payload: &[u8]) -> u16 {
    let head = [(addr >> 8) as u8, (addr & 0xFF) as u8];
    let crc = crc16_ccitt_false(&head, 0xFFFF);
    crc16_ccitt_false(payload, crc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ccitt_false_check_value() {
        assert_eq!(crc16_ccitt_false(b"123456789", 0xFFFF), 0x29B1);
    }

    #[test]
    fn window_crc_composes_addr_be() {
        let data = [0x00u8, 0x01, 0x02];
        let joined = [0x12u8, 0x34, 0x00, 0x01, 0x02];
        assert_eq!(
            window_crc(0x1234, &data),
            crc16_ccitt_false(&joined, 0xFFFF)
        );
    }
}
