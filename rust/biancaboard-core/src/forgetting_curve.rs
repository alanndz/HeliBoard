// SPDX-License-Identifier: GPL-3.0-only
//! Forgetting curve probability decay & historical info updates.
//!
//! Migrated from `dictionary/utils/forgetting_curve_utils.{h,cpp}`.

use std::sync::OnceLock;

use crate::defines::{
    MAX_PREV_WORD_COUNT_FOR_N_GRAM, MAX_PROBABILITY, NOT_A_PROBABILITY, NOT_A_TIMESTAMP,
};

pub const MULTIPLIER_TWO_IN_PROBABILITY_SCALE: i32 = 8;
pub const DECAY_INTERVAL_SECONDS: i32 = 2 * 60 * 60;

pub const MAX_LEVEL: i32 = 15;
pub const MIN_VISIBLE_LEVEL: i32 = 2;
pub const MAX_ELAPSED_TIME_STEP_COUNT: i32 = 31;
pub const DISCARD_LEVEL_ZERO_ENTRY_TIME_STEP_COUNT_THRESHOLD: i32 = 30;
pub const OCCURRENCES_TO_RAISE_THE_LEVEL: i32 = 1;
pub const DURATION_TO_LOWER_THE_LEVEL_IN_SECONDS: i32 = 15 * 24 * 60 * 60;
pub const ENTRY_COUNT_HARD_LIMIT_WEIGHT: f32 = 1.2_f32;

const PROBABILITY_TABLE_COUNT: usize = 4;
const WEAK_PROBABILITY_TABLE_ID: i32 = 0;
const MODEST_PROBABILITY_TABLE_ID: i32 = 1;
const STRONG_PROBABILITY_TABLE_ID: i32 = 2;
const AGGRESSIVE_PROBABILITY_TABLE_ID: i32 = 3;

const WEAK_MAX_PROBABILITY: i32 = 127;
const MODEST_BASE_PROBABILITY: i32 = 8;
const STRONG_BASE_PROBABILITY: i32 = 9;
const AGGRESSIVE_BASE_PROBABILITY: i32 = 10;

/// C-compatible representation of `latinime::HistoricalInfo`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BbHistoricalInfo {
    pub timestamp: i32,
    pub level: i32,
    pub count: i32,
}

impl BbHistoricalInfo {
    #[inline]
    pub const fn invalid() -> Self {
        Self {
            timestamp: NOT_A_TIMESTAMP,
            level: 0,
            count: 0,
        }
    }

    #[inline]
    pub const fn is_valid(&self) -> bool {
        self.timestamp != NOT_A_TIMESTAMP
    }
}

type ProbTables = [[[i32; (MAX_ELAPSED_TIME_STEP_COUNT as usize) + 1]; (MAX_LEVEL as usize) + 1];
    PROBABILITY_TABLE_COUNT];

static PROBABILITY_TABLES: OnceLock<ProbTables> = OnceLock::new();

fn get_base_probability_for_level(table_id: i32, level: i32) -> i32 {
    if table_id == WEAK_PROBABILITY_TABLE_ID {
        let shift = MAX_LEVEL - level;
        if !(0..31).contains(&shift) {
            return 0;
        }
        WEAK_MAX_PROBABILITY / (1_i32 << shift)
    } else if table_id == MODEST_PROBABILITY_TABLE_ID {
        MODEST_BASE_PROBABILITY * (level + 1)
    } else if table_id == STRONG_PROBABILITY_TABLE_ID {
        STRONG_BASE_PROBABILITY * (level + 1)
    } else if table_id == AGGRESSIVE_PROBABILITY_TABLE_ID {
        AGGRESSIVE_BASE_PROBABILITY * (level + 1)
    } else {
        NOT_A_PROBABILITY
    }
}

fn init_probability_tables() -> ProbTables {
    let mut tables =
        [[[NOT_A_PROBABILITY; (MAX_ELAPSED_TIME_STEP_COUNT as usize) + 1]; (MAX_LEVEL as usize) + 1];
            PROBABILITY_TABLE_COUNT];

    for table_id in 0..PROBABILITY_TABLE_COUNT {
        for level in 0..=(MAX_LEVEL as usize) {
            let initial_probability = get_base_probability_for_level(table_id as i32, level as i32) as f32;
            let end_probability = get_base_probability_for_level(table_id as i32, level as i32 - 1) as f32;
            for time_step_count in 0..=(MAX_ELAPSED_TIME_STEP_COUNT as usize) {
                if (level as i32) < MIN_VISIBLE_LEVEL {
                    tables[table_id][level][time_step_count] = NOT_A_PROBABILITY;
                    continue;
                }
                let ratio = initial_probability / end_probability;
                let exp = -1.0_f32 * (time_step_count as f32)
                    / ((MAX_ELAPSED_TIME_STEP_COUNT + 1) as f32);
                let probability = initial_probability * ratio.powf(exp);
                let int_prob = if probability.is_nan() {
                    1
                } else {
                    (probability as i32).clamp(1, MAX_PROBABILITY)
                };
                tables[table_id][level][time_step_count] = int_prob;
            }
        }
    }
    tables
}

fn get_table_probability(table_id: i32, level: i32, elapsed_time_step_count: i32) -> i32 {
    if table_id < 0 || (table_id as usize) >= PROBABILITY_TABLE_COUNT {
        return NOT_A_PROBABILITY;
    }
    let lvl = clamp_to_valid_level_range(level) as usize;
    let step = clamp_to_valid_time_step_count_range(elapsed_time_step_count) as usize;
    let tables = PROBABILITY_TABLES.get_or_init(init_probability_tables);
    tables[table_id as usize][lvl][step]
}

#[inline]
pub fn clamp_to_visible_entry_level_range(level: i32) -> i32 {
    level.clamp(MIN_VISIBLE_LEVEL, MAX_LEVEL)
}

#[inline]
pub fn clamp_to_valid_count_range(count: i32) -> i32 {
    count.clamp(0, OCCURRENCES_TO_RAISE_THE_LEVEL - 1)
}

#[inline]
pub fn clamp_to_valid_level_range(level: i32) -> i32 {
    level.clamp(0, MAX_LEVEL)
}

#[inline]
pub fn clamp_to_valid_time_step_count_range(time_step_count: i32) -> i32 {
    time_step_count.clamp(0, MAX_ELAPSED_TIME_STEP_COUNT)
}

#[inline]
pub fn get_elapsed_time_step_count(
    current_time: i32,
    timestamp: i32,
    duration_to_level_down_in_seconds: i32,
) -> i32 {
    let elapsed_time_in_seconds = current_time.wrapping_sub(timestamp);
    let time_step_duration_in_seconds =
        duration_to_level_down_in_seconds / (MAX_ELAPSED_TIME_STEP_COUNT + 1);
    if time_step_duration_in_seconds == 0 {
        return 0;
    }
    elapsed_time_in_seconds / time_step_duration_in_seconds
}

#[inline]
pub fn get_probability_bias_for_ngram(n: i32) -> i32 {
    (n - 1) * MULTIPLIER_TWO_IN_PROBABILITY_SCALE
}

#[inline]
pub fn get_entry_count_hard_limit(max_entry_count: i32) -> i32 {
    (max_entry_count as f32 * ENTRY_COUNT_HARD_LIMIT_WEIGHT) as i32
}

pub fn create_updated_historical_info(
    original: BbHistoricalInfo,
    new_probability: i32,
    new_info: BbHistoricalInfo,
) -> BbHistoricalInfo {
    let timestamp = new_info.timestamp;
    if new_probability != NOT_A_PROBABILITY && original.level == 0 {
        let level = clamp_to_visible_entry_level_range(new_info.level);
        let count = clamp_to_valid_count_range(new_info.count);
        BbHistoricalInfo {
            timestamp,
            level,
            count,
        }
    } else if !original.is_valid()
        || original.level < new_info.level
        || (original.level == new_info.level && original.count < new_info.count)
    {
        let count = new_info.count;
        if count >= OCCURRENCES_TO_RAISE_THE_LEVEL {
            let level = clamp_to_valid_level_range(new_info.level + 1);
            return BbHistoricalInfo {
                timestamp,
                level,
                count: 0,
            };
        }
        let level = clamp_to_valid_level_range(new_info.level);
        BbHistoricalInfo {
            timestamp,
            level,
            count: clamp_to_valid_count_range(count),
        }
    } else {
        let updated_count = original.count.saturating_add(1);
        if updated_count >= OCCURRENCES_TO_RAISE_THE_LEVEL {
            if original.level >= MAX_LEVEL {
                BbHistoricalInfo {
                    timestamp,
                    level: original.level,
                    count: original.count,
                }
            } else {
                BbHistoricalInfo {
                    timestamp,
                    level: original.level + 1,
                    count: 0,
                }
            }
        } else {
            BbHistoricalInfo {
                timestamp,
                level: original.level,
                count: updated_count,
            }
        }
    }
}

pub fn decode_probability(
    info: BbHistoricalInfo,
    table_id: i32,
    current_time: i32,
) -> i32 {
    let elapsed_time_step_count = get_elapsed_time_step_count(
        current_time,
        info.timestamp,
        DURATION_TO_LOWER_THE_LEVEL_IN_SECONDS,
    );
    get_table_probability(table_id, info.level, elapsed_time_step_count)
}

pub fn needs_to_keep(info: BbHistoricalInfo, current_time: i32) -> bool {
    info.level > 0
        || get_elapsed_time_step_count(
            current_time,
            info.timestamp,
            DURATION_TO_LOWER_THE_LEVEL_IN_SECONDS,
        ) < DISCARD_LEVEL_ZERO_ENTRY_TIME_STEP_COUNT_THRESHOLD
}

pub fn create_historical_info_to_save(
    original: BbHistoricalInfo,
    current_time: i32,
) -> BbHistoricalInfo {
    if original.timestamp == NOT_A_TIMESTAMP {
        return BbHistoricalInfo::invalid();
    }
    let duration = DURATION_TO_LOWER_THE_LEVEL_IN_SECONDS;
    let elapsed_time_step = get_elapsed_time_step_count(current_time, original.timestamp, duration);
    if elapsed_time_step <= MAX_ELAPSED_TIME_STEP_COUNT {
        return original;
    }
    let max_level_down_amount = elapsed_time_step / (MAX_ELAPSED_TIME_STEP_COUNT + 1);
    let level_down_amount = if max_level_down_amount >= original.level {
        original.level
    } else {
        max_level_down_amount
    };
    let adjusted_timestamp = original
        .timestamp
        .wrapping_add(level_down_amount.wrapping_mul(duration));
    BbHistoricalInfo {
        timestamp: adjusted_timestamp,
        level: original.level - level_down_amount,
        count: 0,
    }
}

pub fn needs_to_decay(
    minds_block_by_decay: bool,
    entry_counts: &[i32; MAX_PREV_WORD_COUNT_FOR_N_GRAM + 1],
    max_ngram_counts: &[i32; MAX_PREV_WORD_COUNT_FOR_N_GRAM + 1],
    last_decayed_time: i32,
    current_time: i32,
) -> bool {
    for i in 0..=MAX_PREV_WORD_COUNT_FOR_N_GRAM {
        if entry_counts[i] >= get_entry_count_hard_limit(max_ngram_counts[i]) {
            return true;
        }
    }
    if minds_block_by_decay {
        return false;
    }
    last_decayed_time.wrapping_add(DECAY_INTERVAL_SECONDS) < current_time
}

// ---------- Panic-free C ABI FFI ----------

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_forgetting_curve_create_updated_historical_info(
    original: BbHistoricalInfo,
    new_probability: i32,
    new_info: BbHistoricalInfo,
) -> BbHistoricalInfo {
    create_updated_historical_info(original, new_probability, new_info)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_forgetting_curve_create_historical_info_to_save(
    original: BbHistoricalInfo,
    current_time: i32,
) -> BbHistoricalInfo {
    create_historical_info_to_save(original, current_time)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_forgetting_curve_decode_probability(
    info: BbHistoricalInfo,
    table_id: i32,
    current_time: i32,
) -> i32 {
    decode_probability(info, table_id, current_time)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_forgetting_curve_needs_to_keep(
    info: BbHistoricalInfo,
    current_time: i32,
) -> bool {
    needs_to_keep(info, current_time)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_forgetting_curve_needs_to_decay(
    minds_block_by_decay: bool,
    entry_counts: *const i32,
    max_ngram_counts: *const i32,
    count_len: i32,
    last_decayed_time: i32,
    current_time: i32,
) -> bool {
    let expected = MAX_PREV_WORD_COUNT_FOR_N_GRAM + 1;
    if entry_counts.is_null() || max_ngram_counts.is_null() || count_len < expected as i32 {
        return false;
    }
    let ec_slice = unsafe { core::slice::from_raw_parts(entry_counts, expected) };
    let mc_slice = unsafe { core::slice::from_raw_parts(max_ngram_counts, expected) };
    let ec = [ec_slice[0], ec_slice[1], ec_slice[2], ec_slice[3]];
    let mc = [mc_slice[0], mc_slice[1], mc_slice[2], mc_slice[3]];
    needs_to_decay(minds_block_by_decay, &ec, &mc, last_decayed_time, current_time)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_forgetting_curve_probability_bias_for_ngram(n: i32) -> i32 {
    get_probability_bias_for_ngram(n)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_forgetting_curve_entry_count_hard_limit(max_entry_count: i32) -> i32 {
    get_entry_count_hard_limit(max_entry_count)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_forgetting_curve_table_probability(
    table_id: i32,
    level: i32,
    elapsed_time_step_count: i32,
) -> i32 {
    get_table_probability(table_id, level, elapsed_time_step_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probability_table_respects_visibility_and_monotonic_decay() {
        for table_id in 0..4 {
            for step in 0..=MAX_ELAPSED_TIME_STEP_COUNT {
                assert_eq!(NOT_A_PROBABILITY, get_table_probability(table_id, 0, step));
                assert_eq!(NOT_A_PROBABILITY, get_table_probability(table_id, 1, step));
            }
            for level in MIN_VISIBLE_LEVEL..=MAX_LEVEL {
                let p0 = get_table_probability(table_id, level, 0);
                let p_last =
                    get_table_probability(table_id, level, MAX_ELAPSED_TIME_STEP_COUNT);
                assert!((1..=MAX_PROBABILITY).contains(&p0));
                assert!((1..=MAX_PROBABILITY).contains(&p_last));
                assert!(p0 >= p_last);
            }
        }
        // Out-of-range table ID safely returns NOT_A_PROBABILITY without panicking.
        assert_eq!(NOT_A_PROBABILITY, get_table_probability(99, 5, 0));
        assert_eq!(NOT_A_PROBABILITY, get_table_probability(-1, 5, 0));
    }

    #[test]
    fn historical_info_update_and_decay_behavior() {
        let invalid = BbHistoricalInfo::invalid();
        let new_entry = BbHistoricalInfo {
            timestamp: 1000,
            level: 0,
            count: 1,
        };
        // With valid new_probability and original.level == 0 -> visible entry level (>= 2)
        let updated = create_updated_historical_info(invalid, 100, new_entry);
        assert_eq!(updated.timestamp, 1000);
        assert_eq!(updated.level, MIN_VISIBLE_LEVEL);
        assert_eq!(updated.count, 0);

        // Next observation increments level from 2 to 3
        let next = create_updated_historical_info(
            updated,
            NOT_A_PROBABILITY,
            BbHistoricalInfo {
                timestamp: 2000,
                level: 0,
                count: 0,
            },
        );
        assert_eq!(next.level, 3);
        assert_eq!(next.count, 0);

        // After 15 days + 1 step, level drops by 1
        let after_15d = create_historical_info_to_save(
            next,
            2000 + DURATION_TO_LOWER_THE_LEVEL_IN_SECONDS,
        );
        assert_eq!(after_15d.level, 2);
        assert_eq!(
            after_15d.timestamp,
            2000 + DURATION_TO_LOWER_THE_LEVEL_IN_SECONDS
        );
    }

    #[test]
    fn needs_to_decay_and_keep_checks() {
        let lvl0 = BbHistoricalInfo {
            timestamp: 1000,
            level: 0,
            count: 0,
        };
        assert!(needs_to_keep(lvl0, 1000));
        assert!(!needs_to_keep(
            lvl0,
            1000 + DURATION_TO_LOWER_THE_LEVEL_IN_SECONDS
        ));

        let counts = [10, 5, 0, 0];
        let max_counts = [100, 100, 100, 100];
        assert!(!needs_to_decay(false, &counts, &max_counts, 1000, 1000 + 100));
        assert!(needs_to_decay(
            false,
            &counts,
            &max_counts,
            1000,
            1000 + DECAY_INTERVAL_SECONDS + 1
        ));
        assert!(!needs_to_decay(
            true,
            &counts,
            &max_counts,
            1000,
            1000 + DECAY_INTERVAL_SECONDS + 1
        ));

        let over_limit = [120, 0, 0, 0];
        assert!(needs_to_decay(true, &over_limit, &max_counts, 1000, 1000));
    }
}
