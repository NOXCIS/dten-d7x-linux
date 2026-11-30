//! Per-board bring-up recipes (host_recipe):
//!   P0_P1_5  -> GPIO0→1 (p0_p1), ab_ms = 5   (unified DTEN recipe)
//!   BOARD_B -> GPIO0→1 (p0_p1), ab_ms = 20  (legacy)
//!   else     -> GPIO1→0 (p1_p0), ab_ms = 5   (legacy, incl. BOARD_A)

/// Bring-up GPIO order and A→B wait.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recipe {
    /// "p0_p1" (BOARD_B/P0_P1) or "p1_p0" (default).
    pub order: &'static str,
    /// 20.0 (BOARD_B) or 5.0 (default).
    pub ab_ms: f64,
}

/// Resolve the per-board recipe for `room_name` (Python `strip().upper()`
/// normalization, 63-char cap).
#[must_use]
pub fn host_recipe(room_name: &str) -> Recipe {
    let mut name = [0u8; 64];
    let mut out = 0usize;
    let mut seen = false; // strip() semantics: skip leading blanks
    for &c in room_name.as_bytes() {
        if !seen && (c == b' ' || c == b'\t' || c == b'\n' || c == b'\r') {
            continue;
        }
        seen = true;
        let c = if c.is_ascii_lowercase() {
            c - b'a' + b'A'
        } else {
            c
        };
        if out < name.len() - 1 {
            name[out] = c;
            out += 1;
        }
    }
    // Trim trailing space/tab (Python: strip().upper()).
    let mut len = out;
    while len > 0 && (name[len - 1] == b' ' || name[len - 1] == b'\t') {
        len -= 1;
    }
    let name = std::str::from_utf8(&name[..len]).unwrap_or("");

    match name {
        "P0_P1_5" => Recipe {
            order: "p0_p1",
            ab_ms: 5.0,
        },
        "BOARD_B" => Recipe {
            order: "p0_p1",
            ab_ms: 20.0,
        },
        _ => Recipe {
            order: "p1_p0",
            ab_ms: 5.0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_hosts() {
        let r = host_recipe("BOARD_B");
        assert_eq!(r.order, "p0_p1");
        assert_eq!(r.ab_ms, 20.0);
        let r = host_recipe("BOARD_A");
        assert_eq!(r.order, "p1_p0");
        assert_eq!(r.ab_ms, 5.0);
        let r = host_recipe("p0_p1_5");
        assert_eq!(r.order, "p0_p1");
        assert_eq!(r.ab_ms, 5.0);
        let r = host_recipe("");
        assert_eq!(r.order, "p1_p0");
        assert_eq!(r.ab_ms, 5.0);
    }

    #[test]
    fn padded_board_b_matches_board_b() {
        let r = host_recipe("  board_b ");
        assert_eq!(r.order, "p0_p1");
        assert_eq!(r.ab_ms, 20.0);
    }
}
