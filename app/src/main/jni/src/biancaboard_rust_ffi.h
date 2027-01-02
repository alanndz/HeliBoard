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

/* ---------- Phase 3: Geometry, Normal Distributions & Proximity Layout Engine ---------- */
float bb_geom_get_angle(int32_t x1, int32_t y1, int32_t x2, int32_t y2);
float bb_geom_get_angle_diff(float a1, float a2);
int32_t bb_geom_get_distance_int(int32_t x1, int32_t y1, int32_t x2, int32_t y2);
float bb_geom_squared_distance_float(float x1, float y1, float x2, float y2);
float bb_geom_point_to_line_seg_squared_distance_float(
        float x, float y, float x1, float y1, float x2, float y2, bool extend);
float bb_normal_dist_1d_pdf(float u, float sigma, float x);
float bb_normal_dist_2d_pdf(
        float u_x, float sigma_x, float u_y, float sigma_y, float theta, float x, float y);
float bb_touch_sweet_spot_factor(
        bool is_touch_position_correction_enabled, float normalized_squared_distance);
int32_t bb_additional_proximity_chars_size(const int32_t *locale, int32_t locale_len, int32_t c);
const int32_t *bb_additional_proximity_chars_ptr(
        const int32_t *locale, int32_t locale_len, int32_t c);

typedef struct BbProximityInfo BbProximityInfo;
typedef struct BbProximityInfoState BbProximityInfoState;

BbProximityInfo *bb_proximity_info_create(
        int32_t keyboard_width, int32_t keyboard_height, int32_t grid_width, int32_t grid_height,
        int32_t most_common_key_width, int32_t most_common_key_height,
        const int32_t *proximity_chars, int32_t proximity_chars_len, int32_t key_count,
        const int32_t *key_x_coords, const int32_t *key_y_coords,
        const int32_t *key_widths, const int32_t *key_heights, const int32_t *key_char_codes,
        const float *sweet_spot_center_xs, const float *sweet_spot_center_ys,
        const float *sweet_spot_radii);
void bb_proximity_info_destroy(BbProximityInfo *ptr);
bool bb_proximity_info_has_space_proximity(const BbProximityInfo *ptr, int32_t x, int32_t y);
float bb_proximity_info_get_normalized_sq_dist_g(
        const BbProximityInfo *ptr, int32_t key_id, int32_t x, int32_t y, bool is_geometric);
int32_t bb_proximity_info_get_code_point_of(const BbProximityInfo *ptr, int32_t key_index);
int32_t bb_proximity_info_get_original_code_point_of(
        const BbProximityInfo *ptr, int32_t key_index);
bool bb_proximity_info_has_sweet_spot_data(const BbProximityInfo *ptr, int32_t key_index);
float bb_proximity_info_get_sweet_spot_radii_at(const BbProximityInfo *ptr, int32_t key_index);
float bb_proximity_info_get_sweet_spot_center_x_at(const BbProximityInfo *ptr, int32_t key_index);
float bb_proximity_info_get_sweet_spot_center_y_at(const BbProximityInfo *ptr, int32_t key_index);
int32_t bb_proximity_info_get_key_center_x_g(
        const BbProximityInfo *ptr, int32_t key_id, int32_t reference_point_x, bool is_geometric);
int32_t bb_proximity_info_get_key_center_y_g(
        const BbProximityInfo *ptr, int32_t key_id, int32_t reference_point_y, bool is_geometric);
int32_t bb_proximity_info_get_key_key_distance_g(
        const BbProximityInfo *ptr, int32_t key_id0, int32_t key_id1);
int32_t bb_proximity_info_get_key_index_of(const BbProximityInfo *ptr, int32_t code_point);
void bb_proximity_info_initialize_proximities(
        const BbProximityInfo *ptr, const int32_t *input_codes, const int32_t *input_xs,
        const int32_t *input_ys, int32_t input_size, int32_t *all_input_codes,
        const int32_t *locale, int32_t locale_len);

BbProximityInfoState *bb_proximity_state_create(void);
void bb_proximity_state_destroy(BbProximityInfoState *ptr);
void bb_proximity_state_init_input_params(
        BbProximityInfoState *state_ptr, int32_t pointer_id, float max_point_to_key_length,
        const BbProximityInfo *info_ptr, const int32_t *input_codes, int32_t input_size,
        const int32_t *x_coordinates, const int32_t *y_coordinates, const int32_t *times,
        const int32_t *pointer_ids, bool is_geometric, const int32_t *locale, int32_t locale_len);
int32_t bb_proximity_state_get_primary_code_point_at(
        const BbProximityInfoState *ptr, int32_t index);
int32_t bb_proximity_state_get_primary_original_code_point_at(
        const BbProximityInfoState *state_ptr, const BbProximityInfo *info_ptr, int32_t index);
bool bb_proximity_state_same_as_typed(
        const BbProximityInfoState *ptr, const int32_t *word, int32_t length);
bool bb_proximity_state_exists_code_point_in_proximity_at(
        const BbProximityInfoState *ptr, int32_t index, int32_t c);
bool bb_proximity_state_exists_adjacent_proximity_chars(
        const BbProximityInfoState *ptr, int32_t index);
bool bb_proximity_state_touch_position_correction_enabled(const BbProximityInfoState *ptr);
int32_t bb_proximity_state_size(const BbProximityInfoState *ptr);
int32_t bb_proximity_state_get_input_x(const BbProximityInfoState *ptr, int32_t index);
int32_t bb_proximity_state_get_input_y(const BbProximityInfoState *ptr, int32_t index);
int32_t bb_proximity_state_get_input_index_of_sampled_point(
        const BbProximityInfoState *ptr, int32_t sampled_index);
bool bb_proximity_state_has_space_proximity(
        const BbProximityInfoState *state_ptr, const BbProximityInfo *info_ptr, int32_t index);
int32_t bb_proximity_state_get_length_cache(const BbProximityInfoState *ptr, int32_t index);
bool bb_proximity_state_is_continuous_suggestion_possible(const BbProximityInfoState *ptr);
float bb_proximity_state_get_point_to_key_by_id_length(
        const BbProximityInfoState *state_ptr, const BbProximityInfo *info_ptr,
        int32_t input_index, int32_t key_id);
float bb_proximity_state_get_point_to_key_length(
        const BbProximityInfoState *state_ptr, const BbProximityInfo *info_ptr,
        int32_t input_index, int32_t code_point);
int32_t bb_proximity_state_get_proximity_type(
        const BbProximityInfoState *ptr, int32_t index, int32_t code_point,
        bool check_proximity_chars, int32_t *out_proximity_index);
int32_t bb_proximity_state_get_proximity_type_g(
        const BbProximityInfoState *ptr, int32_t index, int32_t code_point);
float bb_proximity_state_get_speed_rate(const BbProximityInfoState *ptr, int32_t index);
int32_t bb_proximity_state_get_beeline_speed_percentile(
        const BbProximityInfoState *ptr, int32_t id);
int32_t bb_proximity_state_get_double_letter_level(const BbProximityInfoState *ptr, int32_t id);
float bb_proximity_state_get_direction_at(const BbProximityInfoState *ptr, int32_t index);
float bb_proximity_state_get_direction_between(
        const BbProximityInfoState *ptr, int32_t index0, int32_t index1);
float bb_proximity_state_get_most_probable_string(
        const BbProximityInfoState *ptr, int32_t *code_point_buf, int32_t buf_len);
float bb_proximity_state_get_probability(
        const BbProximityInfoState *ptr, int32_t index, int32_t key_index);
bool bb_proximity_state_is_key_in_search_keys_after_index(
        const BbProximityInfoState *ptr, int32_t index, int32_t key_id);

#ifdef __cplusplus
}
#endif

#endif /* BIANCABOARD_RUST_FFI_H */
