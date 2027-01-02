// SPDX-License-Identifier: GPL-3.0-only
//! Typing suggestion policy, scoring, weighting, traversal rules, digraph/error-type utilities,
//! output filtering/confidence scoring, and bounded suggestion result ranking.
//!
//! Migrated from:
//! - `suggest/core/dictionary/{digraph_utils.*, error_type_utils.*}`
//! - `suggest/policyimpl/typing/{scoring_params.*, typing_scoring.*, typing_traversal.*, typing_weighting.*}`
//! - `suggest/core/policy/weighting.*`
//! - `suggest/core/dicnode/{dic_node.h, dic_node_utils.*}`
//! - `suggest/core/result/{suggested_word.h, suggestion_results.*, suggestions_output_utils.*}`

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::char_utils::{to_base_code_point, to_base_lower_case, to_lower_case};
use crate::defines::{
    DISTANCE_WEIGHT_FOR_AUTO_COMMIT, LENGTH_WEIGHT_FOR_AUTO_COMMIT, MAX_PROBABILITY, MAX_RESULTS,
    MAX_VALUE_FOR_WEIGHTING, MAX_WORD_LENGTH, NOT_AN_INDEX, NOT_A_CODE_POINT,
    NOT_A_FIRST_WORD_CONFIDENCE, NOT_A_PROBABILITY, NOT_A_WEIGHT_OF_LANG_MODEL_VS_SPATIAL_MODEL,
    SPACE_COUNT_WEIGHT_FOR_AUTO_COMMIT, SUGGEST_INTERFACE_OUTPUT_SCALE,
};
use crate::geometry::get_sweet_spot_factor;

// ---------- Dictionary suggestion kinds & flags (dictionary.h) ----------
pub const KIND_TYPED: i32 = 0;
pub const KIND_CORRECTION: i32 = 1;
pub const KIND_COMPLETION: i32 = 2;
pub const KIND_WHITELIST: i32 = 3;
pub const KIND_BLACKLIST: i32 = 4;
pub const KIND_HARDCODED: i32 = 5;
pub const KIND_APP_DEFINED: i32 = 6;
pub const KIND_SHORTCUT: i32 = 7;
pub const KIND_PREDICTION: i32 = 8;
pub const KIND_RESUMED: i32 = 9;
pub const KIND_OOV_CORRECTION: i32 = 10;

pub const KIND_FLAG_POSSIBLY_OFFENSIVE: i32 = 0x8000_0000_u32 as i32;
pub const KIND_FLAG_EXACT_MATCH: i32 = 0x4000_0000;
pub const KIND_FLAG_EXACT_MATCH_WITH_INTENTIONAL_OMISSION: i32 = 0x2000_0000;
pub const KIND_FLAG_APPROPRIATE_FOR_AUTOCORRECTION: i32 = 0x1000_0000;

// ---------- CorrectionType values matching `defines.h` ----------
pub const CT_MATCH: i32 = 0;
pub const CT_PROXIMITY: i32 = 1;
pub const CT_ADDITIONAL_PROXIMITY: i32 = 2;
pub const CT_SUBSTITUTION: i32 = 3;
pub const CT_OMISSION: i32 = 4;
pub const CT_INSERTION: i32 = 5;
pub const CT_TRANSPOSITION: i32 = 6;
pub const CT_COMPLETION: i32 = 7;
pub const CT_TERMINAL: i32 = 8;
pub const CT_TERMINAL_INSERTION: i32 = 9;
pub const CT_NEW_WORD_SPACE_OMISSION: i32 = 10;
pub const CT_NEW_WORD_SPACE_SUBSTITUTION: i32 = 11;

// ---------- DigraphUtils ----------
pub const NOT_A_DIGRAPH_INDEX: i32 = 0;
pub const FIRST_DIGRAPH_CODEPOINT: i32 = 1;
pub const SECOND_DIGRAPH_CODEPOINT: i32 = 2;

const GERMAN_UMLAUT_DIGRAPHS: [(i32, i32, i32); 3] = [
    (b'a' as i32, b'e' as i32, 0x00E4), // ä
    (b'o' as i32, b'e' as i32, 0x00F6), // ö
    (b'u' as i32, b'e' as i32, 0x00FC), // ü
];

#[inline]
pub fn find_german_umlaut_digraph(composite_glyph_cp: i32) -> Option<(i32, i32, i32)> {
    let lower = to_lower_case(composite_glyph_cp);
    for &entry in &GERMAN_UMLAUT_DIGRAPHS {
        if entry.2 == lower {
            return Some(entry);
        }
    }
    None
}

#[inline]
pub fn has_digraph_for_code_point(requires_german_umlaut: bool, composite_glyph_cp: i32) -> bool {
    requires_german_umlaut && find_german_umlaut_digraph(composite_glyph_cp).is_some()
}

#[inline]
pub fn get_digraph_code_point_for_index(composite_glyph_cp: i32, digraph_index: i32) -> i32 {
    if digraph_index == NOT_A_DIGRAPH_INDEX {
        return NOT_A_CODE_POINT;
    }
    let Some((first, second, _)) = find_german_umlaut_digraph(composite_glyph_cp) else {
        return NOT_A_CODE_POINT;
    };
    match digraph_index {
        FIRST_DIGRAPH_CODEPOINT => first,
        SECOND_DIGRAPH_CODEPOINT => second,
        _ => NOT_A_CODE_POINT,
    }
}

// ---------- ErrorTypeUtils ----------
pub type ErrorType = u32;

pub const ERR_NOT_AN_ERROR: ErrorType = 0x0;
pub const ERR_MATCH_WITH_WRONG_CASE: ErrorType = 0x1;
pub const ERR_MATCH_WITH_MISSING_ACCENT: ErrorType = 0x2;
pub const ERR_MATCH_WITH_MISSING_EXPLICIT_ACCENT: ErrorType = 0x4;
pub const ERR_MATCH_WITH_WRONG_ACCENT: ErrorType = 0x8;
pub const ERR_MATCH_WITH_DIGRAPH: ErrorType = 0x10;
pub const ERR_INTENTIONAL_OMISSION: ErrorType = 0x20;
pub const ERR_EDIT_CORRECTION: ErrorType = 0x40;
pub const ERR_PROXIMITY_CORRECTION: ErrorType = 0x80;
pub const ERR_COMPLETION: ErrorType = 0x100;
pub const ERR_NEW_WORD: ErrorType = 0x200;

pub const ERRORS_TREATED_AS_AN_EXACT_MATCH: ErrorType =
    ERR_NOT_AN_ERROR | ERR_MATCH_WITH_WRONG_CASE | ERR_MATCH_WITH_MISSING_ACCENT | ERR_MATCH_WITH_DIGRAPH;
pub const ERRORS_TREATED_AS_A_PERFECT_MATCH: ErrorType = ERR_NOT_AN_ERROR;
pub const ERRORS_TREATED_AS_AN_EXACT_MATCH_WITH_INTENTIONAL_OMISSION: ErrorType =
    ERRORS_TREATED_AS_AN_EXACT_MATCH | ERR_INTENTIONAL_OMISSION;

#[inline]
pub const fn is_exact_match(contained: ErrorType) -> bool {
    (contained & !ERRORS_TREATED_AS_AN_EXACT_MATCH) == 0
}

#[inline]
pub const fn is_perfect_match(contained: ErrorType) -> bool {
    (contained & !ERRORS_TREATED_AS_A_PERFECT_MATCH) == 0
}

#[inline]
pub const fn is_exact_match_with_intentional_omission(contained: ErrorType) -> bool {
    (contained & !ERRORS_TREATED_AS_AN_EXACT_MATCH_WITH_INTENTIONAL_OMISSION) == 0
}

#[inline]
pub const fn is_missing_explicit_accent(err: ErrorType) -> bool {
    (err & ERR_MATCH_WITH_MISSING_EXPLICIT_ACCENT) != 0
}

#[inline]
pub const fn is_edit_correction_error(err: ErrorType) -> bool {
    (err & ERR_EDIT_CORRECTION) != 0
}

#[inline]
pub const fn is_proximity_correction_error(err: ErrorType) -> bool {
    (err & ERR_PROXIMITY_CORRECTION) != 0
}

#[inline]
pub const fn is_completion_error(err: ErrorType) -> bool {
    (err & ERR_COMPLETION) != 0
}

// ---------- ScoringParams (exact values from scoring_params.cpp) ----------
pub const MAX_SPATIAL_DISTANCE: f32 = 1.0_f32;
pub const THRESHOLD_NEXT_WORD_PROBABILITY: i32 = 40;
pub const THRESHOLD_NEXT_WORD_PROBABILITY_FOR_CAPPED: i32 = 120;
pub const AUTOCORRECT_OUTPUT_THRESHOLD: f32 = 1.0_f32;

pub const EXACT_MATCH_PROMOTION: f32 = 1.1_f32;
pub const PERFECT_MATCH_PROMOTION: f32 = 1.1_f32;
pub const CASE_ERROR_PENALTY_FOR_EXACT_MATCH: f32 = 0.01_f32;
pub const ACCENT_ERROR_PENALTY_FOR_EXACT_MATCH: f32 = 0.02_f32;
pub const DIGRAPH_PENALTY_FOR_EXACT_MATCH: f32 = 0.03_f32;

pub const MAX_CACHE_DIC_NODE_SIZE: i32 = 170;
pub const MAX_CACHE_DIC_NODE_SIZE_FOR_SINGLE_POINT: i32 = 310;
pub const MAX_CACHE_DIC_NODE_SIZE_FOR_LOW_PROBABILITY_LOCALE: i32 = 50;
pub const THRESHOLD_SHORT_WORD_LENGTH: i32 = 4;

pub const DISTANCE_WEIGHT_LENGTH: f32 = 0.1524_f32;
pub const PROXIMITY_COST: f32 = 0.0694_f32;
pub const FIRST_CHAR_PROXIMITY_COST: f32 = 0.072_f32;
pub const FIRST_PROXIMITY_COST: f32 = 0.07788_f32;
pub const INTENTIONAL_OMISSION_COST: f32 = 0.1_f32;
pub const OMISSION_COST: f32 = 0.467_f32;
pub const OMISSION_COST_SAME_CHAR: f32 = 0.345_f32;
pub const OMISSION_COST_FIRST_CHAR: f32 = 0.5256_f32;
pub const INSERTION_COST: f32 = 0.7248_f32;
pub const TERMINAL_INSERTION_COST: f32 = 0.8128_f32;
pub const INSERTION_COST_SAME_CHAR: f32 = 0.5508_f32;
pub const INSERTION_COST_PROXIMITY_CHAR: f32 = 0.674_f32;
pub const INSERTION_COST_FIRST_CHAR: f32 = 0.639_f32;
pub const TRANSPOSITION_COST: f32 = 0.5608_f32;
pub const SPACE_SUBSTITUTION_COST: f32 = 0.33_f32;
pub const SPACE_OMISSION_COST: f32 = 0.1_f32;
pub const ADDITIONAL_PROXIMITY_COST: f32 = 0.37972_f32;
pub const SUBSTITUTION_COST: f32 = 0.3806_f32;
pub const COST_SECOND_OR_LATER_WORD_FIRST_CHAR_UPPERCASE: f32 = 0.3224_f32;
pub const DISTANCE_WEIGHT_LANGUAGE: f32 = 1.1214_f32;
pub const COST_FIRST_COMPLETION: f32 = 0.4836_f32;
pub const COST_COMPLETION: f32 = 0.00624_f32;
pub const HAS_PROXIMITY_TERMINAL_COST: f32 = 0.0683_f32;
pub const HAS_EDIT_CORRECTION_TERMINAL_COST: f32 = 0.0362_f32;
pub const HAS_MULTI_WORD_TERMINAL_COST: f32 = 0.3482_f32;
pub const TYPING_BASE_OUTPUT_SCORE: f32 = 1.0_f32;
pub const TYPING_MAX_OUTPUT_SCORE_PER_INPUT: f32 = 0.1_f32;
pub const NORMALIZED_SPATIAL_DISTANCE_THRESHOLD_FOR_EDIT: f32 = 0.095_f32;
pub const LOCALE_WEIGHT_THRESHOLD_FOR_SPACE_SUBSTITUTION: f32 = 0.99_f32;
pub const LOCALE_WEIGHT_THRESHOLD_FOR_SPACE_OMISSION: f32 = 0.99_f32;
pub const LOCALE_WEIGHT_THRESHOLD_FOR_SMALL_CACHE_SIZE: f32 = 0.99_f32;

pub const MIN_LEN_FOR_MULTI_WORD_AUTOCORRECT: i32 = 16;

// ---------- TypingScoring ----------

pub fn typing_calculate_final_score(
    compound_distance: f32,
    input_size: i32,
    contained_error_types: ErrorType,
    force_commit: bool,
    boost_exact_matches: bool,
    has_probability_zero: bool,
) -> i32 {
    let max_distance =
        DISTANCE_WEIGHT_LANGUAGE + (input_size as f32) * TYPING_MAX_OUTPUT_SCORE_PER_INPUT;
    let mut score = if max_distance == 0.0_f32 {
        TYPING_BASE_OUTPUT_SCORE
    } else {
        TYPING_BASE_OUTPUT_SCORE - compound_distance / max_distance
    };
    if force_commit {
        score += AUTOCORRECT_OUTPUT_THRESHOLD;
    }
    if has_probability_zero {
        if boost_exact_matches && is_perfect_match(contained_error_types) {
            score += PERFECT_MATCH_PROMOTION;
        }
    } else if boost_exact_matches && is_exact_match(contained_error_types) {
        score += EXACT_MATCH_PROMOTION;
        if (ERR_MATCH_WITH_WRONG_CASE & contained_error_types) != 0 {
            score -= CASE_ERROR_PENALTY_FOR_EXACT_MATCH;
        }
        if (ERR_MATCH_WITH_MISSING_ACCENT & contained_error_types) != 0 {
            score -= ACCENT_ERROR_PENALTY_FOR_EXACT_MATCH;
        }
        if (ERR_MATCH_WITH_DIGRAPH & contained_error_types) != 0 {
            score -= DIGRAPH_PENALTY_FOR_EXACT_MATCH;
        }
    }
    (score * SUGGEST_INTERFACE_OUTPUT_SCALE) as i32
}

// ---------- TypingTraversal ----------

#[inline]
pub fn typing_allows_error_corrections(normalized_spatial_distance: f32) -> bool {
    normalized_spatial_distance < NORMALIZED_SPATIAL_DISTANCE_THRESHOLD_FOR_EDIT
}

#[inline]
pub fn typing_is_omission(
    allows_error_corrections: bool,
    child_can_be_intentional_omission: bool,
    is_completion: bool,
    parent_can_be_intentional_omission: bool,
    child_node_cp: i32,
    typed_primary_cp: i32,
) -> bool {
    if !(allows_error_corrections || child_can_be_intentional_omission) {
        return false;
    }
    if is_completion {
        return false;
    }
    if parent_can_be_intentional_omission {
        return true;
    }
    to_base_lower_case(child_node_cp) != to_base_lower_case(typed_primary_cp)
}

#[inline]
pub fn typing_is_space_substitution_terminal(
    weight_for_locale: f32,
    can_do_look_ahead: bool,
    is_terminal: bool,
    has_space_proximity: bool,
) -> bool {
    if weight_for_locale < LOCALE_WEIGHT_THRESHOLD_FOR_SPACE_SUBSTITUTION {
        return false;
    }
    if !can_do_look_ahead {
        return false;
    }
    is_terminal && has_space_proximity
}

#[inline]
pub fn typing_is_space_omission_terminal(
    weight_for_locale: f32,
    is_completion: bool,
    is_terminal: bool,
    point_index: i32,
    input_size: i32,
    is_total_input_size_exceeding_limit: bool,
    should_be_filtered_by_safety_net: bool,
) -> bool {
    if weight_for_locale < LOCALE_WEIGHT_THRESHOLD_FOR_SPACE_OMISSION {
        return false;
    }
    if is_completion || !is_terminal {
        return false;
    }
    point_index <= input_size
        && !is_total_input_size_exceeding_limit
        && !should_be_filtered_by_safety_net
}

#[inline]
pub fn typing_get_max_cache_size(input_size: i32, weight_for_locale: f32) -> i32 {
    if input_size <= 1 {
        MAX_CACHE_DIC_NODE_SIZE_FOR_SINGLE_POINT
    } else if weight_for_locale < LOCALE_WEIGHT_THRESHOLD_FOR_SMALL_CACHE_SIZE {
        MAX_CACHE_DIC_NODE_SIZE_FOR_LOW_PROBABILITY_LOCALE
    } else {
        MAX_CACHE_DIC_NODE_SIZE
    }
}

#[inline]
pub fn typing_is_good_to_traverse_next_word(
    node_cp_count: i32,
    is_first_char_uppercase: bool,
    probability: i32,
) -> bool {
    if probability < THRESHOLD_NEXT_WORD_PROBABILITY {
        return false;
    }
    let short_capped_word = node_cp_count < THRESHOLD_SHORT_WORD_LENGTH && is_first_char_uppercase;
    !short_capped_word || probability >= THRESHOLD_NEXT_WORD_PROBABILITY_FOR_CAPPED
}

// ---------- Weighting & TypingWeighting ----------

#[inline]
pub const fn weighting_forward_input_count(correction_type: i32) -> i32 {
    match correction_type {
        CT_OMISSION | CT_NEW_WORD_SPACE_OMISSION | CT_TERMINAL => 0,
        CT_ADDITIONAL_PROXIMITY
        | CT_SUBSTITUTION
        | CT_MATCH
        | CT_COMPLETION
        | CT_TERMINAL_INSERTION
        | CT_NEW_WORD_SPACE_SUBSTITUTION => 1,
        CT_INSERTION | CT_TRANSPOSITION => 2,
        _ => 0,
    }
}

#[inline]
pub fn typing_terminal_spatial_cost(
    has_multiple_words: bool,
    proximity_correction_count: i32,
    edit_correction_count: i32,
) -> f32 {
    let mut cost = 0.0_f32;
    if has_multiple_words {
        cost += HAS_MULTI_WORD_TERMINAL_COST;
    }
    if proximity_correction_count > 0 {
        cost += HAS_PROXIMITY_TERMINAL_COST;
    }
    if edit_correction_count > 0 {
        cost += HAS_EDIT_CORRECTION_TERMINAL_COST;
    }
    cost
}

#[inline]
pub fn typing_omission_cost(
    is_zero_cost_omission: bool,
    is_intentional_omission: bool,
    same_code_point: bool,
    node_cp_count: i32,
) -> f32 {
    if is_zero_cost_omission {
        0.0_f32
    } else if is_intentional_omission {
        INTENTIONAL_OMISSION_COST
    } else if node_cp_count == 2 {
        OMISSION_COST_FIRST_CHAR
    } else if same_code_point {
        OMISSION_COST_SAME_CHAR
    } else {
        OMISSION_COST
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn typing_matched_cost(
    is_touch_position_correction_enabled: bool,
    normalized_squared_length: f32,
    point_index: i32,
    is_proximity: bool,
    proximity_correction_count: i32,
    node_cp_count: i32,
    has_multiple_words: bool,
    is_first_char_uppercase: bool,
) -> f32 {
    let normalized_distance = get_sweet_spot_factor(
        is_touch_position_correction_enabled,
        normalized_squared_length,
    );
    let weighted_distance = DISTANCE_WEIGHT_LENGTH * normalized_distance;
    let is_first_char = point_index == 0;
    let mut cost = if is_proximity {
        if is_first_char {
            FIRST_CHAR_PROXIMITY_COST
        } else {
            PROXIMITY_COST
        }
    } else {
        0.0_f32
    };
    if is_proximity && proximity_correction_count == 0 {
        cost += FIRST_PROXIMITY_COST;
    }
    if node_cp_count == 2 && has_multiple_words && is_first_char_uppercase {
        cost += COST_SECOND_OR_LATER_WORD_FIRST_CHAR_UPPERCASE;
    }
    weighted_distance + cost
}

#[inline]
pub fn typing_transposition_cost(distance1: f32, distance2: f32) -> f32 {
    TRANSPOSITION_COST + (distance1 + distance2) * DISTANCE_WEIGHT_LENGTH
}

#[inline]
pub fn typing_insertion_cost(
    same_code_point: bool,
    exists_adjacent_proximity_chars: bool,
    distance: f32,
    node_cp_count: i32,
) -> f32 {
    let weighted_distance = distance * DISTANCE_WEIGHT_LENGTH;
    let mut cost = if node_cp_count == 1 {
        INSERTION_COST_FIRST_CHAR
    } else {
        0.0_f32
    };
    if same_code_point {
        cost += INSERTION_COST_SAME_CHAR;
    } else if exists_adjacent_proximity_chars {
        cost += INSERTION_COST_PROXIMITY_CHAR;
    } else {
        cost += INSERTION_COST;
    }
    cost + weighted_distance
}

#[inline]
pub fn typing_space_omission_cost(multi_word_cost_multiplier: f32) -> f32 {
    SPACE_OMISSION_COST * multi_word_cost_multiplier
}

#[inline]
pub fn typing_space_substitution_cost(
    distance_to_space_key: f32,
    multi_word_cost_multiplier: f32,
) -> f32 {
    (SPACE_SUBSTITUTION_COST * distance_to_space_key) * multi_word_cost_multiplier
}

#[inline]
pub fn typing_completion_cost(input_index: i32, input_size: i32) -> f32 {
    if input_index == input_size {
        COST_FIRST_COMPLETION
    } else {
        COST_COMPLETION
    }
}

#[inline]
pub fn typing_terminal_language_cost(dic_node_language_improbability: f32) -> f32 {
    dic_node_language_improbability * DISTANCE_WEIGHT_LANGUAGE
}

#[inline]
pub fn typing_terminal_insertion_cost(input_index: i32, input_size: i32) -> f32 {
    TERMINAL_INSERTION_COST * ((input_size - input_index) as f32)
}

#[inline]
pub fn typing_error_type(
    correction_type: i32,
    is_proximity: bool,
    is_in_digraph: bool,
    primary_code_point: i32,
    node_code_point: i32,
    key_index: i32,
    parent_can_be_intentional_omission: bool,
) -> ErrorType {
    match correction_type {
        CT_MATCH => {
            if is_proximity {
                ERR_PROXIMITY_CORRECTION
            } else if is_in_digraph {
                ERR_MATCH_WITH_DIGRAPH
            } else if primary_code_point == node_code_point {
                ERR_NOT_AN_ERROR
            } else if to_lower_case(primary_code_point) == to_lower_case(node_code_point) {
                ERR_MATCH_WITH_WRONG_CASE
            } else if primary_code_point == to_base_code_point(node_code_point) {
                ERR_MATCH_WITH_MISSING_ACCENT
            } else if to_base_code_point(primary_code_point) == to_base_code_point(node_code_point)
            {
                if key_index == NOT_AN_INDEX {
                    ERR_MATCH_WITH_MISSING_EXPLICIT_ACCENT
                } else {
                    ERR_MATCH_WITH_WRONG_ACCENT
                }
            } else if to_lower_case(primary_code_point) == to_base_lower_case(node_code_point) {
                ERR_MATCH_WITH_MISSING_ACCENT | ERR_MATCH_WITH_WRONG_CASE
            } else if key_index == NOT_AN_INDEX {
                ERR_MATCH_WITH_MISSING_EXPLICIT_ACCENT | ERR_MATCH_WITH_WRONG_CASE
            } else {
                ERR_MATCH_WITH_WRONG_ACCENT | ERR_MATCH_WITH_WRONG_CASE
            }
        }
        CT_ADDITIONAL_PROXIMITY => ERR_PROXIMITY_CORRECTION,
        CT_OMISSION => {
            if parent_can_be_intentional_omission {
                ERR_INTENTIONAL_OMISSION
            } else {
                ERR_EDIT_CORRECTION
            }
        }
        CT_SUBSTITUTION => ERR_EDIT_CORRECTION | ERR_PROXIMITY_CORRECTION,
        CT_INSERTION | CT_TERMINAL_INSERTION | CT_TRANSPOSITION => ERR_EDIT_CORRECTION,
        CT_NEW_WORD_SPACE_OMISSION | CT_NEW_WORD_SPACE_SUBSTITUTION => ERR_NEW_WORD,
        CT_COMPLETION => ERR_COMPLETION,
        _ => ERR_NOT_AN_ERROR,
    }
}

#[inline]
pub fn bigram_node_improbability(
    has_multiple_words: bool,
    is_valid_multi_word: bool,
    probability: i32,
    is_blacklisted: bool,
    is_not_a_word: bool,
) -> f32 {
    if has_multiple_words && !is_valid_multi_word {
        return MAX_VALUE_FOR_WEIGHTING as f32;
    }
    if probability == NOT_A_PROBABILITY || (has_multiple_words && (is_blacklisted || is_not_a_word))
    {
        return MAX_VALUE_FOR_WEIGHTING as f32;
    }
    ((MAX_PROBABILITY - probability) as f32) / (MAX_PROBABILITY as f32)
}

// ---------- DicNode comparison ----------

/// Compares two DicNodes matching `DicNode::compare(right)`:
/// returns `1` if `left` is better than `right` (`true` in C++),
/// `-1` if `right` is better than `left` (`false` in C++),
/// `0` if completely equal up to code points (caller breaks ties).
pub fn dic_node_compare_values(
    left_errors: ErrorType,
    right_errors: ErrorType,
    left_norm_dist: f32,
    right_norm_dist: f32,
    left_cps: &[i32],
    right_cps: &[i32],
) -> i32 {
    let left_exact = is_exact_match(left_errors);
    let right_exact = is_exact_match(right_errors);
    if left_exact != right_exact {
        return if left_exact { 1 } else { -1 };
    }
    let diff = right_norm_dist - left_norm_dist;
    const MIN_DIFF: f32 = 0.000001_f32;
    if diff > MIN_DIFF {
        return 1;
    } else if diff < -MIN_DIFF {
        return -1;
    }
    let left_depth = left_cps.len();
    let right_depth = right_cps.len();
    if left_depth != right_depth {
        return if right_depth > left_depth { 1 } else { -1 };
    }
    for i in 0..left_depth {
        if left_cps[i] != right_cps[i] {
            return if right_cps[i] > left_cps[i] { 1 } else { -1 };
        }
    }
    0
}

// ---------- SuggestionsOutputUtils ----------

#[inline]
pub fn should_block_word(
    block_offensive_words: bool,
    is_possibly_offensive: bool,
    contained_error_types: ErrorType,
    is_last_word: bool,
) -> bool {
    let current_word_exact_match = is_exact_match(contained_error_types);
    let is_blocked_offensive_word = block_offensive_words && is_possibly_offensive;
    if is_last_word && current_word_exact_match {
        false
    } else {
        is_blocked_offensive_word
    }
}

pub fn compute_first_word_confidence(
    space_count: i32,
    total_length: i32,
    distance: f32,
) -> i32 {
    const MIN_EXPECTED_SPACE_COUNT: i32 = 1;
    const MAX_EXPECTED_SPACE_COUNT: i32 = 5;
    const MIN_EXPECTED_LENGTH: i32 = 4;
    const MAX_EXPECTED_LENGTH: i32 = 30;
    const MIN_EXPECTED_DISTANCE: f32 = 0.0_f32;
    const MAX_EXPECTED_DISTANCE: f32 = 2.0_f32;

    if space_count < 1 {
        return NOT_A_FIRST_WORD_CONFIDENCE;
    }
    let clamped_distance = if distance < MIN_EXPECTED_DISTANCE {
        MIN_EXPECTED_DISTANCE
    } else if distance > MAX_EXPECTED_DISTANCE {
        MAX_EXPECTED_DISTANCE
    } else {
        distance
    };
    let distance_contribution = ((DISTANCE_WEIGHT_FOR_AUTO_COMMIT as f32)
        * (MAX_EXPECTED_DISTANCE - clamped_distance)
        / (MAX_EXPECTED_DISTANCE - MIN_EXPECTED_DISTANCE)) as i32;
    let length_contribution = LENGTH_WEIGHT_FOR_AUTO_COMMIT * (total_length - MIN_EXPECTED_LENGTH)
        / (MAX_EXPECTED_LENGTH - MIN_EXPECTED_LENGTH);
    let space_contribution = SPACE_COUNT_WEIGHT_FOR_AUTO_COMMIT
        * (space_count - MIN_EXPECTED_SPACE_COUNT)
        / (MAX_EXPECTED_SPACE_COUNT - MIN_EXPECTED_SPACE_COUNT);
    distance_contribution
        .saturating_add(length_contribution)
        .saturating_add(space_contribution)
}

#[inline]
pub fn compute_output_type_flags(
    is_possibly_offensive: bool,
    contained_error_types: ErrorType,
    boost_exact_matches: bool,
) -> i32 {
    let exact = is_exact_match(contained_error_types);
    let exact_intentional = is_exact_match_with_intentional_omission(contained_error_types);
    let appropriate_ac = !is_missing_explicit_accent(contained_error_types);
    (if is_possibly_offensive {
        KIND_FLAG_POSSIBLY_OFFENSIVE
    } else {
        0
    }) | (if exact && boost_exact_matches {
        KIND_FLAG_EXACT_MATCH
    } else {
        0
    }) | (if exact_intentional {
        KIND_FLAG_EXACT_MATCH_WITH_INTENTIONAL_OMISSION
    } else {
        0
    }) | (if appropriate_ac {
        KIND_FLAG_APPROPRIATE_FOR_AUTOCORRECTION
    } else {
        0
    })
}

#[inline]
pub fn compute_shortcut_score_and_kind(
    final_score: i32,
    is_whitelist: bool,
    same_as_typed: bool,
) -> (i32, i32) {
    let (shortcut_score, kind) = if is_whitelist && same_as_typed {
        (i32::MAX, KIND_WHITELIST)
    } else {
        let base = final_score.max(i32::MIN + 1) - 1;
        (base, KIND_SHORTCUT)
    };
    let output_score = shortcut_score.max(i32::MIN + 1) - 1;
    (output_score, kind)
}

// ---------- SuggestionResults (bounded priority queue) ----------

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct SuggestedWordEntry {
    pub code_points: Vec<i32>,
    pub score: i32,
    pub kind: i32,
    pub index_to_partial_commit: i32,
    pub auto_commit_first_word_confidence: i32,
}

impl SuggestedWordEntry {
    /// Converts `code_points` to a UTF-8 `String` (useful for tests/diagnostics).
    pub fn as_string(&self) -> String {
        self.code_points
            .iter()
            .filter_map(|&cp| u32::try_from(cp).ok().and_then(char::from_u32))
            .collect()
    }
}

/// Min-heap wrapper matching `SuggestedWord::Comparator` in C++:
/// the *worst* suggestion sits at the top of `BinaryHeap` (smallest score; on tie, longest word).
#[derive(Debug, Clone, Eq, PartialEq)]
struct MinSuggestedWord(SuggestedWordEntry);

impl Ord for MinSuggestedWord {
    fn cmp(&self, other: &Self) -> Ordering {
        // BinaryHeap pops the GREATEST item, so reverse comparison to put worst at top.
        match other.0.score.cmp(&self.0.score) {
            Ordering::Equal => self.0.code_points.len().cmp(&other.0.code_points.len()),
            ord => ord,
        }
    }
}

impl PartialOrd for MinSuggestedWord {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub struct BbSuggestionResults {
    max_suggestion_count: usize,
    weight_of_lang_model_vs_spatial_model: f32,
    heap: BinaryHeap<MinSuggestedWord>,
}

impl BbSuggestionResults {
    pub fn new(max_suggestion_count: i32) -> Self {
        let cap = max_suggestion_count.max(0) as usize;
        Self {
            max_suggestion_count: cap,
            weight_of_lang_model_vs_spatial_model: NOT_A_WEIGHT_OF_LANG_MODEL_VS_SPATIAL_MODEL,
            heap: BinaryHeap::with_capacity(cap.min(MAX_RESULTS * 2)),
        }
    }

    pub fn len(&self) -> usize {
        self.heap.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }

    pub fn set_weight(&mut self, weight: f32) {
        self.weight_of_lang_model_vs_spatial_model = weight;
    }

    pub fn get_weight(&self) -> f32 {
        self.weight_of_lang_model_vs_spatial_model
    }

    pub fn add_prediction(&mut self, code_points: &[i32], probability: i32) {
        if probability == NOT_A_PROBABILITY {
            return;
        }
        self.add_suggestion(
            code_points,
            probability,
            KIND_PREDICTION,
            NOT_AN_INDEX,
            NOT_A_FIRST_WORD_CONFIDENCE,
        );
    }

    pub fn add_suggestion(
        &mut self,
        code_points: &[i32],
        score: i32,
        kind: i32,
        index_to_partial_commit: i32,
        auto_commit_first_word_confidence: i32,
    ) {
        if code_points.is_empty() || code_points.len() > MAX_WORD_LENGTH {
            return;
        }
        if self.max_suggestion_count == 0 {
            return;
        }
        if self.heap.len() >= self.max_suggestion_count {
            if let Some(worst) = self.heap.peek() {
                if score > worst.0.score
                    || (score == worst.0.score && code_points.len() < worst.0.code_points.len())
                {
                    let _ = self.heap.pop();
                } else {
                    return;
                }
            }
        }
        self.heap.push(MinSuggestedWord(SuggestedWordEntry {
            code_points: code_points.to_vec(),
            score,
            kind,
            index_to_partial_commit,
            auto_commit_first_word_confidence,
        }));
    }

    /// Pops the worst suggestion (matching `mSuggestedWords.top(); mSuggestedWords.pop();` in C++).
    pub fn pop_worst(&mut self) -> Option<SuggestedWordEntry> {
        self.heap.pop().map(|w| w.0)
    }

    /// Returns all entries sorted from best (highest score) to worst.
    pub fn into_sorted_best_first(mut self) -> Vec<SuggestedWordEntry> {
        let mut out = Vec::with_capacity(self.heap.len());
        while let Some(item) = self.heap.pop() {
            out.push(item.0);
        }
        out.reverse();
        out
    }

    /// Returns scores sorted from best (index 0) to worst (matching `SuggestionResults::getSortedScores`).
    pub fn sorted_scores(&self) -> Vec<i32> {
        let mut copy = self.heap.clone();
        let n = copy.len();
        let mut out = vec![0i32; n];
        while let Some(item) = copy.pop() {
            let idx = copy.len();
            if idx < out.len() {
                out[idx] = item.0.score;
            }
        }
        out
    }
}

// ---------- Panic-free C ABI FFI ----------

unsafe fn slice_i32<'a>(ptr: *const i32, len: i32) -> Option<&'a [i32]> {
    if ptr.is_null() || len < 0 {
        None
    } else if len == 0 {
        Some(&[])
    } else {
        Some(core::slice::from_raw_parts(ptr, len as usize))
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_digraph_has_for_code_point(
    requires_german_umlaut: bool,
    composite_glyph_cp: i32,
) -> bool {
    has_digraph_for_code_point(requires_german_umlaut, composite_glyph_cp)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_digraph_get_code_point_for_index(
    composite_glyph_cp: i32,
    digraph_index: i32,
) -> i32 {
    get_digraph_code_point_for_index(composite_glyph_cp, digraph_index)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_error_is_exact_match(contained: u32) -> bool {
    is_exact_match(contained)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_error_is_perfect_match(contained: u32) -> bool {
    is_perfect_match(contained)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_error_is_exact_match_with_intentional_omission(contained: u32) -> bool {
    is_exact_match_with_intentional_omission(contained)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_error_is_missing_explicit_accent(err: u32) -> bool {
    is_missing_explicit_accent(err)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_error_is_edit_correction(err: u32) -> bool {
    is_edit_correction_error(err)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_error_is_proximity_correction(err: u32) -> bool {
    is_proximity_correction_error(err)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_error_is_completion(err: u32) -> bool {
    is_completion_error(err)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_scoring_calculate_final_score(
    compound_distance: f32,
    input_size: i32,
    contained_error_types: u32,
    force_commit: bool,
    boost_exact_matches: bool,
    has_probability_zero: bool,
) -> i32 {
    typing_calculate_final_score(
        compound_distance,
        input_size,
        contained_error_types,
        force_commit,
        boost_exact_matches,
        has_probability_zero,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_traversal_allows_error_corrections(
    normalized_spatial_distance: f32,
) -> bool {
    typing_allows_error_corrections(normalized_spatial_distance)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_traversal_is_omission(
    allows_error_corrections: bool,
    child_can_be_intentional_omission: bool,
    is_completion: bool,
    parent_can_be_intentional_omission: bool,
    child_node_cp: i32,
    typed_primary_cp: i32,
) -> bool {
    typing_is_omission(
        allows_error_corrections,
        child_can_be_intentional_omission,
        is_completion,
        parent_can_be_intentional_omission,
        child_node_cp,
        typed_primary_cp,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_traversal_is_space_substitution_terminal(
    weight_for_locale: f32,
    can_do_look_ahead: bool,
    is_terminal: bool,
    has_space_proximity: bool,
) -> bool {
    typing_is_space_substitution_terminal(
        weight_for_locale,
        can_do_look_ahead,
        is_terminal,
        has_space_proximity,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_traversal_is_space_omission_terminal(
    weight_for_locale: f32,
    is_completion: bool,
    is_terminal: bool,
    point_index: i32,
    input_size: i32,
    is_total_input_size_exceeding_limit: bool,
    should_be_filtered_by_safety_net: bool,
) -> bool {
    typing_is_space_omission_terminal(
        weight_for_locale,
        is_completion,
        is_terminal,
        point_index,
        input_size,
        is_total_input_size_exceeding_limit,
        should_be_filtered_by_safety_net,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_traversal_get_max_cache_size(
    input_size: i32,
    weight_for_locale: f32,
) -> i32 {
    typing_get_max_cache_size(input_size, weight_for_locale)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_traversal_is_good_to_traverse_next_word(
    node_cp_count: i32,
    is_first_char_uppercase: bool,
    probability: i32,
) -> bool {
    typing_is_good_to_traverse_next_word(node_cp_count, is_first_char_uppercase, probability)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_weighting_forward_input_count(correction_type: i32) -> i32 {
    weighting_forward_input_count(correction_type)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_weighting_terminal_spatial_cost(
    has_multiple_words: bool,
    proximity_correction_count: i32,
    edit_correction_count: i32,
) -> f32 {
    typing_terminal_spatial_cost(
        has_multiple_words,
        proximity_correction_count,
        edit_correction_count,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_weighting_omission_cost(
    is_zero_cost_omission: bool,
    is_intentional_omission: bool,
    same_code_point: bool,
    node_cp_count: i32,
) -> f32 {
    typing_omission_cost(
        is_zero_cost_omission,
        is_intentional_omission,
        same_code_point,
        node_cp_count,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn bb_typing_weighting_matched_cost(
    is_touch_position_correction_enabled: bool,
    normalized_squared_length: f32,
    point_index: i32,
    is_proximity: bool,
    proximity_correction_count: i32,
    node_cp_count: i32,
    has_multiple_words: bool,
    is_first_char_uppercase: bool,
) -> f32 {
    typing_matched_cost(
        is_touch_position_correction_enabled,
        normalized_squared_length,
        point_index,
        is_proximity,
        proximity_correction_count,
        node_cp_count,
        has_multiple_words,
        is_first_char_uppercase,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_weighting_transposition_cost(distance1: f32, distance2: f32) -> f32 {
    typing_transposition_cost(distance1, distance2)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_weighting_insertion_cost(
    same_code_point: bool,
    exists_adjacent_proximity_chars: bool,
    distance: f32,
    node_cp_count: i32,
) -> f32 {
    typing_insertion_cost(
        same_code_point,
        exists_adjacent_proximity_chars,
        distance,
        node_cp_count,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_weighting_space_omission_cost(multi_word_cost_multiplier: f32) -> f32 {
    typing_space_omission_cost(multi_word_cost_multiplier)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_weighting_space_substitution_cost(
    distance_to_space_key: f32,
    multi_word_cost_multiplier: f32,
) -> f32 {
    typing_space_substitution_cost(distance_to_space_key, multi_word_cost_multiplier)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_weighting_completion_cost(input_index: i32, input_size: i32) -> f32 {
    typing_completion_cost(input_index, input_size)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_weighting_terminal_language_cost(
    dic_node_language_improbability: f32,
) -> f32 {
    typing_terminal_language_cost(dic_node_language_improbability)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_weighting_terminal_insertion_cost(
    input_index: i32,
    input_size: i32,
) -> f32 {
    typing_terminal_insertion_cost(input_index, input_size)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_typing_weighting_error_type(
    correction_type: i32,
    is_proximity: bool,
    is_in_digraph: bool,
    primary_code_point: i32,
    node_code_point: i32,
    key_index: i32,
    parent_can_be_intentional_omission: bool,
) -> u32 {
    typing_error_type(
        correction_type,
        is_proximity,
        is_in_digraph,
        primary_code_point,
        node_code_point,
        key_index,
        parent_can_be_intentional_omission,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_dic_node_bigram_improbability(
    has_multiple_words: bool,
    is_valid_multi_word: bool,
    probability: i32,
    is_blacklisted: bool,
    is_not_a_word: bool,
) -> f32 {
    bigram_node_improbability(
        has_multiple_words,
        is_valid_multi_word,
        probability,
        is_blacklisted,
        is_not_a_word,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn bb_dic_node_compare(
    left_errors: u32,
    right_errors: u32,
    left_norm_dist: f32,
    right_norm_dist: f32,
    left_cps: *const i32,
    left_depth: i32,
    right_cps: *const i32,
    right_depth: i32,
) -> i32 {
    let lc = unsafe { slice_i32(left_cps, left_depth) }.unwrap_or(&[]);
    let rc = unsafe { slice_i32(right_cps, right_depth) }.unwrap_or(&[]);
    dic_node_compare_values(
        left_errors,
        right_errors,
        left_norm_dist,
        right_norm_dist,
        lc,
        rc,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_output_should_block_word(
    block_offensive_words: bool,
    is_possibly_offensive: bool,
    contained_error_types: u32,
    is_last_word: bool,
) -> bool {
    should_block_word(
        block_offensive_words,
        is_possibly_offensive,
        contained_error_types,
        is_last_word,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_output_compute_first_word_confidence(
    space_count: i32,
    total_length: i32,
    distance: f32,
) -> i32 {
    compute_first_word_confidence(space_count, total_length, distance)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_output_type_flags(
    is_possibly_offensive: bool,
    contained_error_types: u32,
    boost_exact_matches: bool,
) -> i32 {
    compute_output_type_flags(
        is_possibly_offensive,
        contained_error_types,
        boost_exact_matches,
    )
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_output_shortcut_score_and_kind(
    final_score: i32,
    is_whitelist: bool,
    same_as_typed: bool,
    out_kind: *mut i32,
) -> i32 {
    let (score, kind) = compute_shortcut_score_and_kind(final_score, is_whitelist, same_as_typed);
    if let Some(k) = unsafe { out_kind.as_mut() } {
        *k = kind;
    }
    score
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_suggestion_results_create(max_count: i32) -> *mut BbSuggestionResults {
    Box::into_raw(Box::new(BbSuggestionResults::new(max_count)))
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_suggestion_results_destroy(ptr: *mut BbSuggestionResults) {
    if !ptr.is_null() {
        unsafe {
            drop(Box::from_raw(ptr));
        }
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_suggestion_results_add(
    ptr: *mut BbSuggestionResults,
    code_points: *const i32,
    code_point_count: i32,
    score: i32,
    kind: i32,
    index_to_partial_commit: i32,
    auto_commit_first_word_confidence: i32,
) {
    let Some(res) = (unsafe { ptr.as_mut() }) else {
        return;
    };
    let Some(cps) = (unsafe { slice_i32(code_points, code_point_count) }) else {
        return;
    };
    res.add_suggestion(
        cps,
        score,
        kind,
        index_to_partial_commit,
        auto_commit_first_word_confidence,
    );
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_suggestion_results_add_prediction(
    ptr: *mut BbSuggestionResults,
    code_points: *const i32,
    code_point_count: i32,
    probability: i32,
) {
    let Some(res) = (unsafe { ptr.as_mut() }) else {
        return;
    };
    let Some(cps) = (unsafe { slice_i32(code_points, code_point_count) }) else {
        return;
    };
    res.add_prediction(cps, probability);
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_suggestion_results_count(ptr: *const BbSuggestionResults) -> i32 {
    unsafe { ptr.as_ref() }
        .map(|r| r.len() as i32)
        .unwrap_or(0)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_suggestion_results_set_weight(ptr: *mut BbSuggestionResults, weight: f32) {
    if let Some(res) = unsafe { ptr.as_mut() } {
        res.set_weight(weight);
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_suggestion_results_get_weight(ptr: *const BbSuggestionResults) -> f32 {
    unsafe { ptr.as_ref() }
        .map(|r| r.get_weight())
        .unwrap_or(NOT_A_WEIGHT_OF_LANG_MODEL_VS_SPATIAL_MODEL)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn bb_suggestion_results_pop(
    ptr: *mut BbSuggestionResults,
    out_code_points: *mut i32,
    max_code_points: i32,
    out_code_point_count: *mut i32,
    out_score: *mut i32,
    out_kind: *mut i32,
    out_space_index: *mut i32,
    out_auto_commit_confidence: *mut i32,
) -> bool {
    let Some(res) = (unsafe { ptr.as_mut() }) else {
        return false;
    };
    let Some(entry) = res.pop_worst() else {
        return false;
    };
    let max_len = max_code_points.max(0) as usize;
    let copy_len = entry.code_points.len().min(max_len);
    if !out_code_points.is_null() && copy_len > 0 {
        let out_slice = unsafe { core::slice::from_raw_parts_mut(out_code_points, copy_len) };
        out_slice.copy_from_slice(&entry.code_points[..copy_len]);
    }
    if let Some(p) = unsafe { out_code_point_count.as_mut() } {
        *p = copy_len as i32;
    }
    if let Some(p) = unsafe { out_score.as_mut() } {
        *p = entry.score;
    }
    if let Some(p) = unsafe { out_kind.as_mut() } {
        *p = entry.kind;
    }
    if let Some(p) = unsafe { out_space_index.as_mut() } {
        *p = entry.index_to_partial_commit;
    }
    if let Some(p) = unsafe { out_auto_commit_confidence.as_mut() } {
        *p = entry.auto_commit_first_word_confidence;
    }
    true
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_suggestion_results_get_sorted_scores(
    ptr: *const BbSuggestionResults,
    out_scores: *mut i32,
    max_scores: i32,
) -> i32 {
    let Some(res) = (unsafe { ptr.as_ref() }) else {
        return 0;
    };
    let scores = res.sorted_scores();
    let max_len = max_scores.max(0) as usize;
    let copy_len = scores.len().min(max_len);
    if !out_scores.is_null() && copy_len > 0 {
        let dst = unsafe { core::slice::from_raw_parts_mut(out_scores, copy_len) };
        dst.copy_from_slice(&scores[..copy_len]);
    }
    copy_len as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digraph_and_error_type_behavior() {
        assert!(has_digraph_for_code_point(true, 0x00E4));
        assert!(has_digraph_for_code_point(true, 0x00C4)); // Ä -> lower ä
        assert!(!has_digraph_for_code_point(false, 0x00E4));
        assert!(!has_digraph_for_code_point(true, b'a' as i32));
        assert_eq!(
            get_digraph_code_point_for_index(0x00FC, FIRST_DIGRAPH_CODEPOINT),
            b'u' as i32
        );
        assert_eq!(
            get_digraph_code_point_for_index(0x00FC, SECOND_DIGRAPH_CODEPOINT),
            b'e' as i32
        );
        assert_eq!(
            get_digraph_code_point_for_index(0x00FC, NOT_A_DIGRAPH_INDEX),
            NOT_A_CODE_POINT
        );

        assert!(is_perfect_match(ERR_NOT_AN_ERROR));
        assert!(!is_perfect_match(ERR_MATCH_WITH_WRONG_CASE));
        assert!(is_exact_match(
            ERR_MATCH_WITH_WRONG_CASE | ERR_MATCH_WITH_MISSING_ACCENT | ERR_MATCH_WITH_DIGRAPH
        ));
        assert!(!is_exact_match(ERR_EDIT_CORRECTION));
        assert!(is_exact_match_with_intentional_omission(
            ERR_MATCH_WITH_WRONG_CASE | ERR_INTENTIONAL_OMISSION
        ));
        assert!(is_missing_explicit_accent(
            ERR_MATCH_WITH_MISSING_EXPLICIT_ACCENT
        ));
    }

    #[test]
    fn typing_scoring_and_output_utils_match_cpp() {
        let perfect = typing_calculate_final_score(0.2, 5, ERR_NOT_AN_ERROR, false, true, false);
        let wrong_case = typing_calculate_final_score(
            0.2,
            5,
            ERR_MATCH_WITH_WRONG_CASE,
            false,
            true,
            false,
        );
        let edit_err =
            typing_calculate_final_score(0.2, 5, ERR_EDIT_CORRECTION, false, true, false);
        assert!(perfect > wrong_case);
        assert!(wrong_case > edit_err);

        // Zero-probability distracter is only promoted on perfect match.
        let zero_perfect =
            typing_calculate_final_score(0.2, 2, ERR_NOT_AN_ERROR, false, true, true);
        let zero_wrong_case =
            typing_calculate_final_score(0.2, 2, ERR_MATCH_WITH_WRONG_CASE, false, true, true);
        assert!(zero_perfect - zero_wrong_case > 1_000_000);

        // Offensive word blocking rules.
        assert!(!should_block_word(true, true, ERR_NOT_AN_ERROR, true));
        assert!(should_block_word(true, true, ERR_NOT_AN_ERROR, false));
        assert!(should_block_word(true, true, ERR_EDIT_CORRECTION, true));
        assert!(!should_block_word(false, true, ERR_EDIT_CORRECTION, true));

        // First word confidence.
        assert_eq!(
            compute_first_word_confidence(0, 10, 0.2),
            NOT_A_FIRST_WORD_CONFIDENCE
        );
        assert!(compute_first_word_confidence(2, 16, 0.2) > 1_000_000);
    }

    #[test]
    fn suggestion_results_bounded_ranking_and_tie_break() {
        let mut results = BbSuggestionResults::new(3);
        results.add_prediction(&[b'a' as i32, b'b' as i32, b'c' as i32], 100);
        results.add_prediction(&[b'x' as i32, b'y' as i32], 100);
        results.add_prediction(&[b'm' as i32], 200);
        results.add_prediction(&[b'z' as i32, b'z' as i32, b'z' as i32, b'z' as i32], 50);
        assert_eq!(results.len(), 3);
        assert_eq!(results.sorted_scores(), vec![200, 100, 100]);

        // Adding score 100 with shorter length (1) evicts "abc" (length 3, score 100).
        results.add_prediction(&[b'q' as i32], 100);
        let sorted = results.into_sorted_best_first();
        assert_eq!(sorted.len(), 3);
        assert_eq!(sorted[0].as_string(), "m");
        assert_eq!(sorted[1].as_string(), "q");
        assert_eq!(sorted[2].as_string(), "xy");
    }
}
