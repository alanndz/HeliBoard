// SPDX-License-Identifier: GPL-3.0-only
//! Damerau-Levenshtein edit distance and autocorrection threshold scoring.
//!
//! Migrated from `suggest/policyimpl/utils/damerau_levenshtein_edit_distance_policy.h`,
//! `suggest/policyimpl/utils/edit_distance.h`, and `utils/autocorrection_threshold_utils.cpp`.

use crate::char_utils::to_base_lower_case;
use crate::defines::{KEYCODE_SPACE, SUGGEST_INTERFACE_OUTPUT_SCALE};

/// Maximum code-point length accepted over FFI for edit-distance DP allocation safety.
const MAX_SAFE_EDIT_DISTANCE_LEN: usize = 1024;

/// Computes optimal string alignment (Damerau-Levenshtein) distance using base-lowercase
/// character comparison, matching `DamerauLevenshteinEditDistancePolicy` + `EditDistance::getEditDistance`.
pub fn damerau_levenshtein_distance(before: &[i32], after: &[i32]) -> f32 {
    let m = before.len();
    let n = after.len();
    if m == 0 {
        return n as f32;
    }
    if n == 0 {
        return m as f32;
    }
    let rows = match m.checked_add(1) {
        Some(v) => v,
        None => return (m.max(n)) as f32,
    };
    let cols = match n.checked_add(1) {
        Some(v) => v,
        None => return (m.max(n)) as f32,
    };
    let total = match rows.checked_mul(cols) {
        Some(v) if m <= MAX_SAFE_EDIT_DISTANCE_LEN && n <= MAX_SAFE_EDIT_DISTANCE_LEN => v,
        _ => return (m.max(n)) as f32,
    };

    let mut dp = vec![0.0_f32; total];
    for i in 0..=m {
        if let Some(cell) = dp.get_mut(cols * i) {
            *cell = i as f32;
        }
    }
    for j in 0..=n {
        if let Some(cell) = dp.get_mut(j) {
            *cell = j as f32;
        }
    }

    for i in 0..m {
        let c0 = to_base_lower_case(before[i]);
        let prev_c0 = if i > 0 {
            to_base_lower_case(before[i - 1])
        } else {
            0
        };
        for j in 0..n {
            let c1 = to_base_lower_case(after[j]);
            let sub_cost = if c0 == c1 { 0.0_f32 } else { 1.0_f32 };

            let ins = dp.get(cols * i + (j + 1)).copied().unwrap_or(0.0) + 1.0_f32;
            let del = dp.get(cols * (i + 1) + j).copied().unwrap_or(0.0) + 1.0_f32;
            let sub = dp.get(cols * i + j).copied().unwrap_or(0.0) + sub_cost;
            let mut best = ins.min(del.min(sub));

            if i > 0 && j > 0 {
                let prev_c1 = to_base_lower_case(after[j - 1]);
                if c0 == prev_c1 && c1 == prev_c0 {
                    let trans = dp.get(cols * (i - 1) + (j - 1)).copied().unwrap_or(0.0) + sub_cost;
                    best = best.min(trans);
                }
            }

            if let Some(cell) = dp.get_mut(cols * (i + 1) + (j + 1)) {
                *cell = best;
            }
        }
    }

    dp.last().copied().unwrap_or(0.0_f32)
}

/// Computes integer Damerau-Levenshtein edit distance.
#[inline]
pub fn edit_distance(before: &[i32], after: &[i32]) -> i32 {
    damerau_levenshtein_distance(before, after) as i32
}

/// Computes normalized autocorrection score matching `AutocorrectionThresholdUtils::calcNormalizedScore`.
pub fn calc_normalized_score(before: &[i32], after: &[i32], score: i32) -> f32 {
    if before.is_empty() || after.is_empty() {
        return 0.0_f32;
    }
    let distance = edit_distance(before, after);
    let space_count = after.iter().filter(|&&c| c == KEYCODE_SPACE).count();
    if space_count == after.len() {
        return 0.0_f32;
    }
    if score <= 0 || distance >= after.len() as i32 {
        return 0.0_f32;
    }
    let weight = 1.0_f32 - (distance as f32) / (after.len() as f32);
    (score as f32 / SUGGEST_INTERFACE_OUTPUT_SCALE) * weight
}

// ---------- Panic-free C ABI FFI ----------

#[inline]
unsafe fn slice_from_raw_i32<'a>(ptr: *const i32, len: i32) -> Option<&'a [i32]> {
    if len <= 0 {
        return Some(&[]);
    }
    if ptr.is_null() {
        return None;
    }
    Some(core::slice::from_raw_parts(ptr, len as usize))
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_edit_distance_damerau_levenshtein_f32(
    before: *const i32,
    before_len: i32,
    after: *const i32,
    after_len: i32,
) -> f32 {
    let s0 = match unsafe { slice_from_raw_i32(before, before_len) } {
        Some(s) => s,
        None => return 0.0_f32,
    };
    let s1 = match unsafe { slice_from_raw_i32(after, after_len) } {
        Some(s) => s,
        None => return 0.0_f32,
    };
    damerau_levenshtein_distance(s0, s1)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_autocorrection_edit_distance(
    before: *const i32,
    before_len: i32,
    after: *const i32,
    after_len: i32,
) -> i32 {
    bb_edit_distance_damerau_levenshtein_f32(before, before_len, after, after_len) as i32
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_autocorrection_calc_normalized_score(
    before: *const i32,
    before_len: i32,
    after: *const i32,
    after_len: i32,
    score: i32,
) -> f32 {
    let s0 = match unsafe { slice_from_raw_i32(before, before_len) } {
        Some(s) => s,
        None => return 0.0_f32,
    };
    let s1 = match unsafe { slice_from_raw_i32(after, after_len) } {
        Some(s) => s,
        None => return 0.0_f32,
    };
    calc_normalized_score(s0, s1, score)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_cps(s: &str) -> Vec<i32> {
        s.chars().map(|c| c as i32).collect()
    }

    #[test]
    fn damerau_levenshtein_matches_upstream_vectors() {
        assert_eq!(0.0, damerau_levenshtein_distance(&[], &[]));
        assert_eq!(0.0, damerau_levenshtein_distance(&[1], &[1]));
        assert_eq!(0.0, damerau_levenshtein_distance(&[1, 2, 3], &[1, 2, 3]));

        assert_eq!(1.0, damerau_levenshtein_distance(&[1], &[]));
        assert_eq!(1.0, damerau_levenshtein_distance(&[], &[100]));
        assert_eq!(5.0, damerau_levenshtein_distance(&[], &[1, 2, 3, 4, 5]));

        assert_eq!(1.0, damerau_levenshtein_distance(&[0], &[100]));
        assert_eq!(
            5.0,
            damerau_levenshtein_distance(&[1, 2, 3, 4, 5], &[11, 12, 13, 14, 15])
        );

        assert_eq!(1.0, damerau_levenshtein_distance(&[1], &[1, 2]));
        assert_eq!(2.0, damerau_levenshtein_distance(&[1, 2], &[0, 1, 2, 3]));
        assert_eq!(2.0, damerau_levenshtein_distance(&[0, 1, 2, 3], &[1, 2]));

        assert_eq!(1.0, damerau_levenshtein_distance(&[1, 2], &[2, 1]));
        assert_eq!(
            2.0,
            damerau_levenshtein_distance(&[1, 2, 3, 4], &[2, 1, 4, 3])
        );
    }

    #[test]
    fn damerau_levenshtein_ignores_case_and_accents() {
        assert_eq!(0, edit_distance(&to_cps("Café"), &to_cps("cafe")));
        assert_eq!(1, edit_distance(&to_cps("teh"), &to_cps("the")));
        assert_eq!(1, edit_distance(&to_cps("selamat"), &to_cps("selmat")));
    }

    #[test]
    fn normalized_score_edge_cases_and_weights() {
        assert_eq!(0.0, calc_normalized_score(&[], &to_cps("abc"), 500_000));
        assert_eq!(0.0, calc_normalized_score(&to_cps("abc"), &[], 500_000));
        assert_eq!(
            0.0,
            calc_normalized_score(&to_cps("a"), &to_cps("   "), 500_000)
        );
        assert_eq!(
            0.0,
            calc_normalized_score(&to_cps("abc"), &to_cps("abc"), 0)
        );
        assert_eq!(
            0.0,
            calc_normalized_score(&to_cps("xyz"), &to_cps("abc"), 500_000)
        );

        // Exact match -> weight 1.0
        let exact = calc_normalized_score(&to_cps("halo"), &to_cps("halo"), 1_000_000);
        assert!((exact - 1.0).abs() < 1e-6);

        // 1 edit in length-4 word -> weight 0.75
        let one_edit = calc_normalized_score(&to_cps("hloa"), &to_cps("halo"), 800_000);
        assert!((one_edit - 0.4).abs() < 1e-6); // distance("hloa","halo") = 2 (weight 0.5 * 0.8 = 0.4)
        let trans = calc_normalized_score(&to_cps("ahlo"), &to_cps("halo"), 800_000);
        assert!((trans - 0.6).abs() < 1e-6); // distance 1 -> weight 0.75 * 0.8 = 0.6
    }

    #[test]
    fn ffi_handles_null_and_negative_lengths() {
        assert_eq!(
            0.0,
            bb_edit_distance_damerau_levenshtein_f32(core::ptr::null(), 3, core::ptr::null(), 3)
        );
        assert_eq!(
            0.0,
            bb_edit_distance_damerau_levenshtein_f32(core::ptr::null(), -5, core::ptr::null(), 0)
        );
        assert_eq!(
            0.0,
            bb_autocorrection_calc_normalized_score(
                core::ptr::null(),
                2,
                core::ptr::null(),
                2,
                1000
            )
        );
    }
}
