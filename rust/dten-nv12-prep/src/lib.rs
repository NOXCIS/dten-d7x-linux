//! Clean-room port of `NV12_CROP_RESIZE.dll` + helpers for
//! `D7XRECTVIDEOBOUNDARY.dll` geometry.
//!
//! IDA (`dten_re/out/ida_camera/NV12_CROP_RESIZE/`): one export
//! `NV12_CROP_RESIZE(src, dst, src_w, src_h, dst_w, dst_h, crop_x, crop_y, crop_w, crop_h)`.
//! Windows uses AVX Q12 bilinear; this crate matches the **I/O contract** with
//! scalar bilinear so Linux never loads the DLL.

use anyhow::{bail, Result};

/// Crop rectangle in source pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Soft video boundary used by D7XRECTVIDEOBOUNDARY (filled from IDA later).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoBoundary {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl VideoBoundary {
    pub fn as_crop(&self) -> CropRect {
        CropRect {
            x: self.left,
            y: self.top,
            w: (self.right - self.left).max(1),
            h: (self.bottom - self.top).max(1),
        }
    }
}

/// D7X optical FOV triple recognized by `fnD7Xrectvideoboundary`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct D7xFov {
    pub h_deg: f64,
    pub v_deg: f64,
    pub lens: f64,
}

impl D7xFov {
    pub const WIDE_10: Self = Self {
        h_deg: 89.0,
        v_deg: 120.0,
        lens: 10.0,
    };
    pub const WIDE_8: Self = Self {
        h_deg: 89.0,
        v_deg: 120.0,
        lens: 8.0,
    };
    pub const NARROW_14: Self = Self {
        h_deg: 60.0,
        v_deg: 90.0,
        lens: 14.0,
    };

    pub fn is_known_d7x(self) -> bool {
        matches!(
            (self.h_deg, self.v_deg, self.lens),
            (89.0, 120.0, 8.0) | (89.0, 120.0, 10.0) | (60.0, 90.0, 14.0)
        )
    }
}

/// Clean-room geometric gate from `fnD7Xrectvideoboundary`.
///
/// `face_width_px` is measured in the active image space (1080p values are
/// scaled ×2 internally like Windows). `depth` / `width` are the doubles
/// Windows compares against the trig model (`a7` / `a8`).
pub fn d7x_rect_video_boundary(
    face_width_px: i32,
    img_w: i32,
    img_h: i32,
    depth: f64,
    width: f64,
    fov: D7xFov,
) -> bool {
    let (mut face_w, mut w) = (face_width_px, img_w);
    if w == 1920 && img_h == 1080 {
        face_w *= 2;
        w = 3840;
    } else if !(w == 3840 && img_h == 2160) && !(w == 1920 && img_h == 1080) {
        // Windows still falls through after logging; we reject clearly bad sizes.
        if w != 3840 && w != 1920 {
            return false;
        }
    }
    if !fov.is_known_d7x() {
        return false;
    }

    // Piecewise depth scale tables (IDA LABEL_56 path) for the common FOV.
    let face = face_w as f64;
    let scale = match (fov.h_deg, fov.v_deg, fov.lens) {
        (89.0, 120.0, 10.0) => piecewise_89_120_10(face),
        (89.0, 120.0, 8.0) => piecewise_89_120_8(face),
        (60.0, 90.0, 14.0) => piecewise_60_90_14(face),
        _ => {
            let base = if w <= 1920 { 180.0 } else { 360.0 };
            base / face.max(1.0)
        }
    };

    let half_v = fov.v_deg * 0.5;
    let rad = std::f64::consts::PI;
    let phi = (half_v).to_radians(); // simplified stand-in for sub_180001EC0 offset
    let cos_phi = phi.cos();
    let tan_term = ((fov.h_deg * 0.5 + fov.lens).to_radians()).tan() * cos_phi;
    let theta = tan_term.atan();
    let cos_theta = (theta / rad * 180.0).abs().to_radians().cos();
    let depth_gate = (half_v.to_radians().sin().abs()) * scale * cos_theta;

    depth > cos_theta * scale * cos_phi && width > depth_gate
}

fn piecewise_89_120_10(a3: f64) -> f64 {
    let (m, b) = if a3 <= 36.0 {
        (0.31782, 17.7821)
    } else if a3 <= 41.0 {
        (0.187322, 13.0841)
    } else if a3 <= 58.0 {
        (0.0534832, 7.59675)
    } else if a3 <= 67.0 {
        (0.0504003, 7.41793)
    } else if a3 <= 80.0 {
        (0.0313533, 6.14179)
    } else if a3 <= 88.0 {
        (0.0723647, 9.4227)
    } else if a3 <= 130.0 {
        (0.00453825, 3.45397)
    } else if a3 <= 230.0 {
        (0.0171047, 5.08762)
    } else {
        return 360.0 / a3.max(1.0);
    };
    b - a3 * m
}

fn piecewise_89_120_8(a3: f64) -> f64 {
    if a3 > 168.0 {
        return 360.0 / a3.max(1.0);
    }
    let (m, b) = if a3 <= 64.0 {
        (0.0453547, 5.9115)
    } else if a3 <= 83.0 {
        (0.0524012, 6.36248)
    } else {
        (0.0116126, 2.97703)
    };
    b - a3 * m
}

fn piecewise_60_90_14(a3: f64) -> f64 {
    if a3 > 255.0 {
        return 360.0 / a3.max(1.0);
    }
    let (m, b) = if a3 <= 75.0 {
        (0.0699557, 10.8397)
    } else if a3 <= 98.0 {
        (0.037941, 8.43864)
    } else if a3 <= 125.0 {
        (0.0300427, 7.66461)
    } else if a3 <= 167.0 {
        (0.0416118, 9.11075)
    } else {
        (0.0130171, 4.33543)
    };
    b - a3 * m
}

/// NV12 plane sizes for `width`×`height` (height even).
pub fn nv12_len(width: usize, height: usize) -> usize {
    width * height + width * height / 2
}

/// Clean-room equivalent of `NV12_CROP_RESIZE`.
///
/// Arguments match the Windows export order exactly.
#[allow(clippy::too_many_arguments)] // mirrors Windows DLL arity
pub fn nv12_crop_resize(
    src: &[u8],
    dst: &mut [u8],
    src_w: i32,
    src_h: i32,
    dst_w: i32,
    dst_h: i32,
    crop_x: i32,
    crop_y: i32,
    crop_w: i32,
    crop_h: i32,
) -> Result<()> {
    if src_w <= 0 || src_h <= 0 || dst_w <= 0 || dst_h <= 0 || crop_w <= 0 || crop_h <= 0 {
        bail!("invalid NV12 dimensions");
    }
    // Windows early-out when scale factor is extreme.
    if crop_w > 8 * dst_w {
        return Ok(());
    }
    let src_need = nv12_len(src_w as usize, src_h as usize);
    let dst_need = nv12_len(dst_w as usize, dst_h as usize);
    if src.len() < src_need {
        bail!("src NV12 too short: {} < {}", src.len(), src_need);
    }
    if dst.len() < dst_need {
        bail!("dst NV12 too short: {} < {}", dst.len(), dst_need);
    }

    let src_y = &src[..(src_w * src_h) as usize];
    let src_uv = &src[(src_w * src_h) as usize..src_need];
    let (dst_y, dst_uv) = dst.split_at_mut((dst_w * dst_h) as usize);

    // Q12 steps matching `((crop << 12) - 4096) / dst`.
    let step_x = (((crop_w as i64) << 12) - 4096) / dst_w as i64;
    let step_y = (((crop_h as i64) << 12) - 4096) / dst_h as i64;

    // Y plane
    let mut fy = 0i64;
    for dy in 0..dst_h {
        let sy = crop_y as i64 + (fy >> 12);
        let y_frac = (fy & 0xfff) as i32;
        let mut fx = 0i64;
        for dx in 0..dst_w {
            let sx = crop_x as i64 + (fx >> 12);
            let x_frac = (fx & 0xfff) as i32;
            dst_y[(dy * dst_w + dx) as usize] =
                sample_y(src_y, src_w, src_h, sx, sy, x_frac, y_frac);
            fx += step_x;
        }
        fy += step_y;
    }

    // UV plane (NV12 interleaved, half resolution)
    let src_uv_w = src_w;
    let src_uv_h = src_h / 2;
    let dst_uv_w = dst_w;
    let dst_uv_h = dst_h / 2;
    let step_uv_x = step_x; // Windows rebuilds UV steps at half grid; approximate with Y step
    let step_uv_y = (((crop_h as i64 / 2) << 12) - 4096) / (dst_uv_h.max(1) as i64);

    let mut fy = 0i64;
    for dy in 0..dst_uv_h {
        let sy = (crop_y as i64 / 2) + (fy >> 12);
        let y_frac = (fy & 0xfff) as i32;
        let mut fx = 0i64;
        for dx in 0..dst_uv_w {
            let sx = (crop_x as i64) + (fx >> 12);
            // Pair-align
            let sx = sx & !1;
            let x_frac = (fx & 0xfff) as i32;
            let (u, v) = sample_uv(src_uv, src_uv_w, src_uv_h, sx, sy, x_frac, y_frac);
            let off = (dy * dst_uv_w + dx) as usize;
            if off + 1 < dst_uv.len() && dx % 2 == 0 {
                dst_uv[off] = u;
                dst_uv[off + 1] = v;
            }
            fx += step_uv_x;
        }
        fy += step_uv_y;
    }

    Ok(())
}

fn sample_y(plane: &[u8], w: i32, h: i32, sx: i64, sy: i64, x_frac: i32, y_frac: i32) -> u8 {
    let x0 = sx.clamp(0, (w - 1) as i64) as i32;
    let y0 = sy.clamp(0, (h - 1) as i64) as i32;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let p00 = plane[(y0 * w + x0) as usize] as i64;
    let p10 = plane[(y0 * w + x1) as usize] as i64;
    let p01 = plane[(y1 * w + x0) as usize] as i64;
    let p11 = plane[(y1 * w + x1) as usize] as i64;
    let xf = x_frac as i64;
    let yf = y_frac as i64;
    let top = p00 * (4096 - xf) + p10 * xf;
    let bot = p01 * (4096 - xf) + p11 * xf;
    let v = (top * (4096 - yf) + bot * yf) >> 24;
    v.clamp(0, 255) as u8
}

fn sample_uv(plane: &[u8], w: i32, h: i32, sx: i64, sy: i64, x_frac: i32, y_frac: i32) -> (u8, u8) {
    let x0 = (sx.clamp(0, (w - 2) as i64) as i32) & !1;
    let y0 = sy.clamp(0, (h - 1) as i64) as i32;
    let x1 = (x0 + 2).min(w - 2);
    let y1 = (y0 + 1).min(h - 1);
    let i00 = (y0 * w + x0) as usize;
    let i10 = (y0 * w + x1) as usize;
    let i01 = (y1 * w + x0) as usize;
    let i11 = (y1 * w + x1) as usize;
    let blend = |a: u8, b: u8, c: u8, d: u8| -> u8 {
        let xf = x_frac as i64;
        let yf = y_frac as i64;
        let top = a as i64 * (4096 - xf) + b as i64 * xf;
        let bot = c as i64 * (4096 - xf) + d as i64 * xf;
        let v = (top * (4096 - yf) + bot * yf) >> 24;
        v.clamp(0, 255) as u8
    };
    (
        blend(plane[i00], plane[i10], plane[i01], plane[i11]),
        blend(
            plane.get(i00 + 1).copied().unwrap_or(128),
            plane.get(i10 + 1).copied().unwrap_or(128),
            plane.get(i01 + 1).copied().unwrap_or(128),
            plane.get(i11 + 1).copied().unwrap_or(128),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_crop_copies_dimensions() {
        let w = 8;
        let h = 8;
        let mut src = vec![0u8; nv12_len(w, h)];
        for (i, b) in src.iter_mut().take(w * h).enumerate() {
            *b = (i % 200) as u8;
        }
        // Fill UV with mid gray
        for b in src.iter_mut().skip(w * h) {
            *b = 128;
        }
        let mut dst = vec![0u8; nv12_len(4, 4)];
        nv12_crop_resize(&src, &mut dst, 8, 8, 4, 4, 0, 0, 8, 8).unwrap();
        assert_eq!(dst.len(), nv12_len(4, 4));
        // First pixel should be near src[0]
        assert!(dst[0] < 50);
    }
}
