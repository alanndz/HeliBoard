/*
 * SPDX-License-Identifier: GPL-3.0-only
 *
 * Panic-free C ABI bridge between BiancaBoard's C++ JNI layer (libjni_latinime.so)
 * and the Rust core static library (libbiancaboard_core.a).
 */

#ifndef BIANCABOARD_RUST_FFI_H
#define BIANCABOARD_RUST_FFI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ---------- Phase 2: CharUtils ---------- */
bool bb_char_is_ascii_upper(int32_t c);
int32_t bb_char_to_lower_case(int32_t c);
int32_t bb_char_to_base_code_point(int32_t c);
int32_t bb_char_to_base_lower_case(int32_t c);
int32_t bb_char_latin_to_lower(int32_t c);
bool bb_char_is_intentional_omission(int32_t code_point);
bool bb_char_is_in_unicode_space(int32_t code_point);
int32_t bb_char_get_code_point_count(int32_t array_size, const int32_t *code_points);
int32_t bb_char_get_space_count(const int32_t *code_points, int32_t length);
int32_t bb_char_attach_bos_marker(int32_t *code_points, int32_t code_point_count,
        int32_t max_code_point);
int32_t bb_char_remove_bos_marker(int32_t *code_points, int32_t code_point_count);

/* ---------- Phase 2: EditDistance & AutocorrectionThresholdUtils ---------- */
float bb_edit_distance_damerau_levenshtein_f32(const int32_t *before, int32_t before_len,
        const int32_t *after, int32_t after_len);
int32_t bb_autocorrection_edit_distance(const int32_t *before, int32_t before_len,
        const int32_t *after, int32_t after_len);
float bb_autocorrection_calc_normalized_score(const int32_t *before, int32_t before_len,
        const int32_t *after, int32_t after_len, int32_t score);

/* ---------- Phase 2: ProbabilityUtils ---------- */
int32_t bb_probability_backoff(int32_t unigram_probability);
int32_t bb_probability_compute_for_bigram(int32_t unigram_probability, int32_t bigram_probability);
int32_t bb_probability_encode_raw(float raw_probability);

/* ---------- Phase 2: ForgettingCurveUtils ---------- */
typedef struct BbHistoricalInfo {
    int32_t timestamp;
    int32_t level;
    int32_t count;
} BbHistoricalInfo;

BbHistoricalInfo bb_forgetting_curve_create_updated_historical_info(
        BbHistoricalInfo original, int32_t new_probability, BbHistoricalInfo new_info);
BbHistoricalInfo bb_forgetting_curve_create_historical_info_to_save(
        BbHistoricalInfo original, int32_t current_time);
int32_t bb_forgetting_curve_decode_probability(
        BbHistoricalInfo info, int32_t table_id, int32_t current_time);
bool bb_forgetting_curve_needs_to_keep(BbHistoricalInfo info, int32_t current_time);
bool bb_forgetting_curve_needs_to_decay(bool minds_block_by_decay,
        const int32_t *entry_counts, const int32_t *max_ngram_counts, int32_t count_len,
        int32_t last_decayed_time, int32_t current_time);
int32_t bb_forgetting_curve_probability_bias_for_ngram(int32_t n);
int32_t bb_forgetting_curve_entry_count_hard_limit(int32_t max_entry_count);
int32_t bb_forgetting_curve_table_probability(
        int32_t table_id, int32_t level, int32_t elapsed_time_step_count);

#ifdef __cplusplus
}
#endif

#endif /* BIANCABOARD_RUST_FFI_H */
