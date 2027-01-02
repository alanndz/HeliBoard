// SPDX-License-Identifier: GPL-3.0-only
//! Geometry, 1D/2D normal distributions, touch position correction, and additional proximity chars.
//!
//! Migrated from `suggest/core/layout/{geometry_utils.h, normal_distribution.h,
//! normal_distribution_2d.h, touch_position_correction_utils.h, additional_proximity_chars.{h,cpp},
//! proximity_info_utils.h}`.

use crate::defines::{MAX_PROXIMITY_CHARS_SIZE, M_PI_F};

pub const M_2PI_F: f32 = (core::f64::consts::PI * 2.0_f64) as f32;

#[inline]
pub fn square_float(x: f32) -> f32 {
    x * x
}

#[inline]
pub fn round_float_10000(f: f32) -> f32 {
    if f < 1000.0_f32 && f > 0.001_f32 {
        (f * 10000.0_f32).floor() / 10000.0_f32
    } else {
        f
    }
}

#[inline]
pub fn get_angle(x1: i32, y1: i32, x2: i32, y2: i32) -> f32 {
    let dx = x1.wrapping_sub(x2);
    let dy = y1.wrapping_sub(y2);
    if dx == 0 && dy == 0 {
        return 0.0_f32;
    }
    (dy as f32).atan2(dx as f32)
}

#[inline]
pub fn get_angle_diff(a1: f32, a2: f32) -> f32 {
    let mut delta = (a1 - a2).abs();
    if delta > M_2PI_F {
        delta -= M_2PI_F * ((delta / M_2PI_F) as i32) as f32;
    }
    if delta > M_PI_F {
        delta = M_2PI_F - delta;
    }
    round_float_10000(delta)
}

#[inline]
pub fn get_distance_int(x1: i32, y1: i32, x2: i32, y2: i32) -> i32 {
    ((x1.wrapping_sub(x2)) as f32).hypot((y1.wrapping_sub(y2)) as f32) as i32
}

#[inline]
pub fn get_squared_distance_float(x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    square_float(x1 - x2) + square_float(y1 - y2)
}

#[inline]
pub fn point_to_line_seg_squared_distance_float(
    x: f32,
    y: f32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    extend: bool,
) -> f32 {
    let ray1x = x - x1;
    let ray1y = y - y1;
    let ray2x = x2 - x1;
    let ray2y = y2 - y1;

    let dot_product = ray1x * ray2x + ray1y * ray2y;
    let line_length_sqr = square_float(ray2x) + square_float(ray2y);
    if line_length_sqr <= 0.0_f32 {
        return get_squared_distance_float(x, y, x1, y1);
    }
    let projection_length_sqr = dot_product / line_length_sqr;
    let (proj_x, proj_y) = if !extend && projection_length_sqr < 0.0_f32 {
        (x1, y1)
    } else if !extend && projection_length_sqr > 1.0_f32 {
        (x2, y2)
    } else {
        (
            x1 + projection_length_sqr * ray2x,
            y1 + projection_length_sqr * ray2y,
        )
    };
    get_squared_distance_float(x, y, proj_x, proj_y)
}

#[inline]
pub fn get_start_index_from_coordinates(
    x: i32,
    y: i32,
    cell_height: i32,
    cell_width: i32,
    grid_width: i32,
) -> i32 {
    if cell_height <= 0 || cell_width <= 0 {
        return -1;
    }
    ((y / cell_height) * grid_width + (x / cell_width)) * (MAX_PROXIMITY_CHARS_SIZE as i32)
}

/// 1D Normal distribution N(u, sigma^2).
#[derive(Debug, Clone, Copy)]
pub struct NormalDistribution {
    u: f32,
    precomputed_non_exp_part: f32,
    precomputed_exponent_part: f32,
}

impl NormalDistribution {
    #[inline]
    pub fn new(u: f32, sigma: f32) -> Self {
        let sigma_sq = square_float(sigma);
        if sigma_sq <= 0.0_f32 || !sigma_sq.is_finite() {
            return Self {
                u,
                precomputed_non_exp_part: 0.0_f32,
                precomputed_exponent_part: 0.0_f32,
            };
        }
        Self {
            u,
            precomputed_non_exp_part: 1.0_f32 / (2.0_f32 * M_PI_F * sigma_sq).sqrt(),
            precomputed_exponent_part: -1.0_f32 / (2.0_f32 * sigma_sq),
        }
    }

    #[inline]
    pub fn probability_density(&self, x: f32) -> f32 {
        let shifted = x - self.u;
        self.precomputed_non_exp_part * (self.precomputed_exponent_part * square_float(shifted)).exp()
    }
}

/// 2D rotated normal distribution with zero covariance.
#[derive(Debug, Clone, Copy)]
pub struct NormalDistribution2D {
    x_dist: NormalDistribution,
    y_dist: NormalDistribution,
    u_x: f32,
    u_y: f32,
    sin_theta: f32,
    cos_theta: f32,
}

impl NormalDistribution2D {
    #[inline]
    pub fn new(u_x: f32, sigma_x: f32, u_y: f32, sigma_y: f32, theta: f32) -> Self {
        Self {
            x_dist: NormalDistribution::new(0.0_f32, sigma_x),
            y_dist: NormalDistribution::new(0.0_f32, sigma_y),
            u_x,
            u_y,
            sin_theta: theta.sin(),
            cos_theta: theta.cos(),
        }
    }

    #[inline]
    pub fn probability_density(&self, x: f32, y: f32) -> f32 {
        let shifted_x = x - self.u_x;
        let shifted_y = y - self.u_y;
        let rotated_x = self.cos_theta * shifted_x + self.sin_theta * shifted_y;
        let rotated_y = -self.sin_theta * shifted_x + self.cos_theta * shifted_y;
        self.x_dist.probability_density(rotated_x) * self.y_dist.probability_density(rotated_y)
    }
}

/// Piecewise-linear sweet spot factor (`TouchPositionCorrectionUtils::getSweetSpotFactor`).
#[inline]
pub fn get_sweet_spot_factor(
    is_touch_position_correction_enabled: bool,
    normalized_squared_distance: f32,
) -> f32 {
    const A: f32 = 0.0_f32;
    const B: f32 = 0.24_f32;
    const C: f32 = 1.20_f32;
    const R0: f32 = 0.0_f32;
    const R1: f32 = 0.25_f32;
    const R2: f32 = 1.0_f32;

    let x = normalized_squared_distance;
    if !is_touch_position_correction_enabled {
        return C.min(x);
    }
    if x < R0 {
        A
    } else if x < R1 {
        (A * (R1 - x) + B * (x - R0)) / (R1 - R0)
    } else if x < R2 {
        (B * (R2 - x) + C * (x - R1)) / (R2 - R1)
    } else {
        C
    }
}

// Additional proximity characters for English vowels (`AdditionalProximityChars`).
static EN_US_ADDITIONAL_A: [i32; 4] = [b'e' as i32, b'i' as i32, b'o' as i32, b'u' as i32];
static EN_US_ADDITIONAL_E: [i32; 4] = [b'a' as i32, b'i' as i32, b'o' as i32, b'u' as i32];
static EN_US_ADDITIONAL_I: [i32; 4] = [b'a' as i32, b'e' as i32, b'o' as i32, b'u' as i32];
static EN_US_ADDITIONAL_O: [i32; 4] = [b'a' as i32, b'e' as i32, b'i' as i32, b'u' as i32];
static EN_US_ADDITIONAL_U: [i32; 4] = [b'a' as i32, b'e' as i32, b'i' as i32, b'o' as i32];

#[inline]
pub fn is_en_locale(locale: &[i32]) -> bool {
    locale.len() >= 2 && locale[0] == b'e' as i32 && locale[1] == b'n' as i32
}

#[inline]
pub fn get_additional_proximity_chars(locale: &[i32], c: i32) -> &'static [i32] {
    if !is_en_locale(locale) {
        return &[];
    }
    match c {
        x if x == b'a' as i32 => &EN_US_ADDITIONAL_A,
        x if x == b'e' as i32 => &EN_US_ADDITIONAL_E,
        x if x == b'i' as i32 => &EN_US_ADDITIONAL_I,
        x if x == b'o' as i32 => &EN_US_ADDITIONAL_O,
        x if x == b'u' as i32 => &EN_US_ADDITIONAL_U,
        _ => &[],
    }
}

// ---------- Panic-free C ABI FFI ----------

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_geom_get_angle(x1: i32, y1: i32, x2: i32, y2: i32) -> f32 {
    get_angle(x1, y1, x2, y2)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_geom_get_angle_diff(a1: f32, a2: f32) -> f32 {
    get_angle_diff(a1, a2)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_geom_get_distance_int(x1: i32, y1: i32, x2: i32, y2: i32) -> i32 {
    get_distance_int(x1, y1, x2, y2)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_geom_squared_distance_float(x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    get_squared_distance_float(x1, y1, x2, y2)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_geom_point_to_line_seg_squared_distance_float(
    x: f32,
    y: f32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    extend: bool,
) -> f32 {
    point_to_line_seg_squared_distance_float(x, y, x1, y1, x2, y2, extend)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_normal_dist_1d_pdf(u: f32, sigma: f32, x: f32) -> f32 {
    NormalDistribution::new(u, sigma).probability_density(x)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_normal_dist_2d_pdf(
    u_x: f32,
    sigma_x: f32,
    u_y: f32,
    sigma_y: f32,
    theta: f32,
    x: f32,
    y: f32,
) -> f32 {
    NormalDistribution2D::new(u_x, sigma_x, u_y, sigma_y, theta).probability_density(x, y)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_touch_sweet_spot_factor(
    is_touch_position_correction_enabled: bool,
    normalized_squared_distance: f32,
) -> f32 {
    get_sweet_spot_factor(is_touch_position_correction_enabled, normalized_squared_distance)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_additional_proximity_chars_size(
    locale: *const i32,
    locale_len: i32,
    c: i32,
) -> i32 {
    if locale.is_null() || locale_len <= 0 {
        return 0;
    }
    let slice = unsafe { core::slice::from_raw_parts(locale, locale_len as usize) };
    get_additional_proximity_chars(slice, c).len() as i32
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_additional_proximity_chars_ptr(
    locale: *const i32,
    locale_len: i32,
    c: i32,
) -> *const i32 {
    if locale.is_null() || locale_len <= 0 {
        return core::ptr::null();
    }
    let slice = unsafe { core::slice::from_raw_parts(locale, locale_len as usize) };
    let chars = get_additional_proximity_chars(slice, c);
    if chars.is_empty() {
        core::ptr::null()
    } else {
        chars.as_ptr()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_geometry_utils_vectors() {
        for v in [0.0_f32, 1.0, 123.456, -1.0, -9876.543] {
            assert!((v * v - square_float(v)).abs() < 1e-3);
        }

        assert_eq!(0.0, get_angle(0, 0, 0, 0));
        assert_eq!(0.0, get_angle(100, -10, 100, -10));
        assert!((M_PI_F / 4.0 - get_angle(1, 1, 0, 0)).abs() < 1e-6);
        assert!((M_PI_F - get_angle(-1, 0, 0, 0)).abs() < 1e-6);
        assert_eq!(get_angle(0, 0, -1, 0), get_angle(1, 0, 0, 0));
        assert_eq!(get_angle(1, 2, 3, 4), get_angle(100, 200, 300, 400));

        assert_eq!(0.0, get_angle_diff(0.0, 0.0));
        assert_eq!(0.0, get_angle_diff(10000.0, 10000.0));
        assert!((round_float_10000(M_PI_F) - get_angle_diff(0.0, M_PI_F)).abs() < 1e-6);
        assert!(
            (round_float_10000(M_PI_F / 6.0) - get_angle_diff(M_PI_F / 3.0, M_PI_F / 2.0)).abs()
                < 1e-6
        );
        assert!(
            (round_float_10000(M_PI_F / 2.0) - get_angle_diff(0.0, M_PI_F * 1.5)).abs() < 1e-6
        );
        assert!(get_angle_diff(0.0, M_PI_F * 1024.0).abs() < 1e-3);
        assert!(get_angle_diff(-M_PI_F, M_PI_F).abs() < 1e-5);

        assert_eq!(0, get_distance_int(0, 0, 0, 0));
        assert_eq!(5, get_distance_int(0, 0, 5, 0));
        assert_eq!(5, get_distance_int(0, 0, 3, 4));
        assert_eq!(5, get_distance_int(0, -4, 3, 0));
        assert_eq!(5, get_distance_int(0, 0, -3, -4));
        assert_eq!(500, get_distance_int(0, 0, 300, -400));
    }

    #[test]
    fn upstream_normal_distribution_2d_vectors() {
        let dist = NormalDistribution2D::new(0.0, 100.0, 0.0, 10.0, 0.0);
        assert!(dist.probability_density(10.0, 10.0) >= dist.probability_density(20.0, 20.0));
        assert!(dist.probability_density(20.0, 10.0) >= dist.probability_density(10.0, 20.0));

        let rotated = NormalDistribution2D::new(
            0.0,
            100.0,
            0.0,
            10.0,
            core::f32::consts::FRAC_PI_2,
        );
        for x in [0.0_f32, 10.0, 100.0, -20.0] {
            for y in [0.0_f32, 10.0, 100.0, -20.0] {
                let p0 = dist.probability_density(x, y);
                let p1 = rotated.probability_density(-y, x);
                assert!((p0 - p1).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn sweet_spot_and_additional_proximity_chars() {
        assert_eq!(0.0, get_sweet_spot_factor(true, -0.5));
        assert!((0.24 - get_sweet_spot_factor(true, 0.25)).abs() < 1e-6);
        assert!((1.20 - get_sweet_spot_factor(true, 1.0)).abs() < 1e-6);
        assert!((1.20 - get_sweet_spot_factor(true, 5.0)).abs() < 1e-6);
        assert!((0.5 - get_sweet_spot_factor(false, 0.5)).abs() < 1e-6);
        assert!((1.20 - get_sweet_spot_factor(false, 2.0)).abs() < 1e-6);

        let en = [b'e' as i32, b'n' as i32, b'_' as i32, b'U' as i32, b'S' as i32];
        let id = [b'i' as i32, b'd' as i32];
        assert_eq!(4, get_additional_proximity_chars(&en, b'a' as i32).len());
        assert_eq!(0, get_additional_proximity_chars(&en, b'b' as i32).len());
        assert_eq!(0, get_additional_proximity_chars(&id, b'a' as i32).len());
    }
}
