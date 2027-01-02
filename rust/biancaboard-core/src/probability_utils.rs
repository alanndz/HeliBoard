// SPDX-License-Identifier: GPL-3.0-only
//! Probability encoding and bigram probability math.
//!
//! Migrated from `dictionary/utils/probability_utils.{h,cpp}`.

use crate::defines::{MAX_BIGRAM_ENCODED_PROBABILITY, MAX_PROBABILITY};

pub const PROBABILITY_ENCODING_SCALER: f32 = 8.58923700372_f32;

/// Backoff probability (currently identity, matching upstream `ProbabilityUtils::backoff`).
#[inline]
pub fn backoff(unigram_probability: i32) -> i32 {
    unigram_probability
}

/// Computes combined probability from a unigram probability and an encoded bigram delta [0..=15].
#[inline]
pub fn compute_probability_for_bigram(unigram_probability: i32, bigram_probability: i32) -> i32 {
    let step_size = (MAX_PROBABILITY - unigram_probability) as f32
        / (1.5_f32 + MAX_BIGRAM_ENCODED_PROBABILITY as f32);
    unigram_probability + ((bigram_probability + 1) as f32 * step_size) as i32
}

/// Encodes a raw probability in `[0.0, 1.0]` into the dictionary byte scale `[0, 255]`.
#[inline]
pub fn encode_raw_probability(raw_probability: f32) -> i32 {
    if !raw_probability.is_finite() || raw_probability <= 0.0_f32 {
        return 0;
    }
    let probability = MAX_PROBABILITY as f32 + raw_probability.log2() * PROBABILITY_ENCODING_SCALER;
    if !probability.is_finite() || probability < 0.0_f32 {
        return 0;
    }
    ((probability + 0.5_f32) as i32).min(MAX_PROBABILITY)
}

// ---------- Panic-free C ABI FFI ----------

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_probability_backoff(unigram_probability: i32) -> i32 {
    backoff(unigram_probability)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_probability_compute_for_bigram(
    unigram_probability: i32,
    bigram_probability: i32,
) -> i32 {
    compute_probability_for_bigram(unigram_probability, bigram_probability)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_probability_encode_raw(raw_probability: f32) -> i32 {
    encode_raw_probability(raw_probability)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_raw_probability_matches_upstream_vectors() {
        assert_eq!(MAX_PROBABILITY, encode_raw_probability(1.0));
        assert_eq!(MAX_PROBABILITY - 9, encode_raw_probability(0.5));
        assert_eq!(0, encode_raw_probability(0.0));
        assert_eq!(0, encode_raw_probability(-1.0));
        assert_eq!(0, encode_raw_probability(f32::NAN));
    }

    #[test]
    fn compute_bigram_probability_monotonic() {
        let low = compute_probability_for_bigram(100, 0);
        let mid = compute_probability_for_bigram(100, 7);
        let high = compute_probability_for_bigram(100, 15);
        assert!(low >= 100);
        assert!(mid > low);
        assert!(high > mid);
        assert!(high <= MAX_PROBABILITY);
        assert_eq!(123, backoff(123));
    }
}
