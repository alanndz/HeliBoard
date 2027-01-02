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

/* ---------- Phase 4: Dictionary Binary Utils, Header & Patricia Trie Readers ---------- */
uint32_t bb_byte_read_uint(const uint8_t *buffer, int32_t size, int32_t pos);
int32_t bb_byte_read_sint24_and_advance(const uint8_t *buffer, int32_t *pos);
void bb_byte_write_uint_and_advance(uint8_t *buffer, uint32_t data, int32_t size, int32_t *pos);
int32_t bb_byte_read_code_point_and_advance(
        const uint8_t *buffer, const int32_t *code_point_table, int32_t *pos);
int32_t bb_byte_read_string_and_advance(const uint8_t *buffer, int32_t max_length,
        const int32_t *code_point_table, int32_t *out_buffer, int32_t *pos);
int32_t bb_byte_advance_behind_string(const uint8_t *buffer, int32_t max_length, int32_t *pos);
int32_t bb_byte_calculate_required_bytes_for_code_points(
        const int32_t *code_points, int32_t code_point_count, bool writes_terminator);
void bb_byte_write_code_points_and_advance(uint8_t *buffer, const int32_t *code_points,
        int32_t code_point_count, bool writes_terminator, int32_t *pos);

typedef struct BbBloomFilter {
    uint64_t bits[16];
} BbBloomFilter;
void bb_bloom_filter_set(BbBloomFilter *filter, int32_t position);
bool bb_bloom_filter_is_in(const BbBloomFilter *filter, int32_t position);

int32_t bb_format_get_version(int32_t format_version);
int32_t bb_format_detect_version(const uint8_t *buffer, size_t len);
uint32_t bb_trie_map_bit_shuffled_key(uint32_t key);

typedef struct BbDecodedProbabilityEntry {
    uint8_t flags;
    int32_t probability;
    BbHistoricalInfo historical_info;
} BbDecodedProbabilityEntry;
uint64_t bb_prob_entry_encode(uint8_t flags, int32_t probability,
        BbHistoricalInfo historical_info, bool has_historical_info);
BbDecodedProbabilityEntry bb_prob_entry_decode(uint64_t encoded, bool has_historical_info);

int32_t bb_sparse_table_pos_in_index(int32_t id, int32_t block_size);
int32_t bb_sparse_table_pos_in_content(
        int32_t id, int32_t index, int32_t block_size, int32_t data_size);
int32_t bb_sparse_table_index_from_content_pos(
        int32_t content_pos, int32_t block_size, int32_t data_size);

int32_t bb_header_get_size(const uint8_t *dict_buf);
uint16_t bb_header_get_flags(const uint8_t *dict_buf);
int32_t bb_header_parse_int_code_points(
        const int32_t *code_points, int32_t len, int32_t default_value);

int32_t bb_pt_get_node_array_size_and_advance(const uint8_t *buffer, int32_t *pos);
int32_t bb_pt_read_children_pos_and_advance(
        const uint8_t *buffer, uint8_t flags, int32_t *pos);
int32_t bb_dyn_pt_get_parent_pos(int32_t parent_offset, int32_t pt_node_pos);
int32_t bb_dyn_pt_read_children_pos_and_advance(const uint8_t *buffer, int32_t *pos);
bool bb_bigram_get_entry_and_advance(const uint8_t *buffer, size_t buf_len,
        uint8_t *out_flags, int32_t *out_target_pos, int32_t *pos);
bool bb_bigram_skip_all(const uint8_t *buffer, size_t buf_len, int32_t *pos);
bool bb_v2_read_pt_node_info(const uint8_t *body, size_t body_len, int32_t pt_node_pos,
        const int32_t *code_point_table, int32_t code_point_table_len,
        uint8_t *out_flags, int32_t *out_code_point_count, int32_t *out_code_points,
        int32_t *out_probability, int32_t *out_children_pos, int32_t *out_shortcut_pos,
        int32_t *out_bigram_pos, int32_t *out_sibling_pos);
int32_t bb_v2_dict_get_word_id(const uint8_t *body, size_t body_len,
        const int32_t *code_point_table, int32_t code_point_table_len,
        const int32_t *word, int32_t word_len, bool force_lower_case);
int32_t bb_v2_dict_get_code_points_and_prob(const uint8_t *body, size_t body_len,
        const int32_t *code_point_table, int32_t code_point_table_len,
        int32_t word_id, int32_t max_code_point_count, int32_t *out_code_points,
        int32_t *out_unigram_prob);

/* ---------- Phase 5: Suggestion Policy, Traversal, Scoring, Results & Typing Engine ---------- */
bool bb_digraph_has_for_code_point(bool requires_german_umlaut, int32_t composite_glyph_cp);
int32_t bb_digraph_get_code_point_for_index(int32_t composite_glyph_cp, int32_t digraph_index);

bool bb_error_is_exact_match(uint32_t contained);
bool bb_error_is_perfect_match(uint32_t contained);
bool bb_error_is_exact_match_with_intentional_omission(uint32_t contained);
bool bb_error_is_missing_explicit_accent(uint32_t err);
bool bb_error_is_edit_correction(uint32_t err);
bool bb_error_is_proximity_correction(uint32_t err);
bool bb_error_is_completion(uint32_t err);

int32_t bb_typing_scoring_calculate_final_score(float compound_distance, int32_t input_size,
        uint32_t contained_error_types, bool force_commit, bool boost_exact_matches,
        bool has_probability_zero);

bool bb_typing_traversal_allows_error_corrections(float normalized_spatial_distance);
bool bb_typing_traversal_is_omission(bool allows_error_corrections,
        bool child_can_be_intentional_omission, bool is_completion,
        bool parent_can_be_intentional_omission, int32_t child_node_cp, int32_t typed_primary_cp);
bool bb_typing_traversal_is_space_substitution_terminal(float weight_for_locale,
        bool can_do_look_ahead, bool is_terminal, bool has_space_proximity);
bool bb_typing_traversal_is_space_omission_terminal(float weight_for_locale, bool is_completion,
        bool is_terminal, int32_t point_index, int32_t input_size,
        bool is_total_input_size_exceeding_limit, bool should_be_filtered_by_safety_net);
int32_t bb_typing_traversal_get_max_cache_size(int32_t input_size, float weight_for_locale);
bool bb_typing_traversal_is_good_to_traverse_next_word(
        int32_t node_cp_count, bool is_first_char_uppercase, int32_t probability);

int32_t bb_weighting_forward_input_count(int32_t correction_type);
float bb_typing_weighting_terminal_spatial_cost(
        bool has_multiple_words, int32_t proximity_correction_count, int32_t edit_correction_count);
float bb_typing_weighting_omission_cost(bool is_zero_cost_omission, bool is_intentional_omission,
        bool same_code_point, int32_t node_cp_count);
float bb_typing_weighting_matched_cost(bool is_touch_position_correction_enabled,
        float normalized_squared_length, int32_t point_index, bool is_proximity,
        int32_t proximity_correction_count, int32_t node_cp_count, bool has_multiple_words,
        bool is_first_char_uppercase);
float bb_typing_weighting_transposition_cost(float distance1, float distance2);
float bb_typing_weighting_insertion_cost(bool same_code_point,
        bool exists_adjacent_proximity_chars, float distance, int32_t node_cp_count);
float bb_typing_weighting_space_omission_cost(float multi_word_cost_multiplier);
float bb_typing_weighting_space_substitution_cost(
        float distance_to_space_key, float multi_word_cost_multiplier);
float bb_typing_weighting_completion_cost(int32_t input_index, int32_t input_size);
float bb_typing_weighting_terminal_language_cost(float dic_node_language_improbability);
float bb_typing_weighting_terminal_insertion_cost(int32_t input_index, int32_t input_size);
uint32_t bb_typing_weighting_error_type(int32_t correction_type, bool is_proximity,
        bool is_in_digraph, int32_t primary_code_point, int32_t node_code_point,
        int32_t key_index, bool parent_can_be_intentional_omission);

float bb_dic_node_bigram_improbability(bool has_multiple_words, bool is_valid_multi_word,
        int32_t probability, bool is_blacklisted, bool is_not_a_word);
int32_t bb_dic_node_compare(uint32_t left_errors, uint32_t right_errors,
        float left_norm_dist, float right_norm_dist,
        const int32_t *left_cps, int32_t left_depth,
        const int32_t *right_cps, int32_t right_depth);

bool bb_output_should_block_word(bool block_offensive_words, bool is_possibly_offensive,
        uint32_t contained_error_types, bool is_last_word);
int32_t bb_output_compute_first_word_confidence(
        int32_t space_count, int32_t total_length, float distance);
int32_t bb_output_type_flags(
        bool is_possibly_offensive, uint32_t contained_error_types, bool boost_exact_matches);
int32_t bb_output_shortcut_score_and_kind(
        int32_t final_score, bool is_whitelist, bool same_as_typed, int32_t *out_kind);

typedef struct BbSuggestionResults BbSuggestionResults;
BbSuggestionResults *bb_suggestion_results_create(int32_t max_count);
void bb_suggestion_results_destroy(BbSuggestionResults *ptr);
void bb_suggestion_results_add(BbSuggestionResults *ptr, const int32_t *code_points,
        int32_t code_point_count, int32_t score, int32_t kind, int32_t index_to_partial_commit,
        int32_t auto_commit_first_word_confidence);
void bb_suggestion_results_add_prediction(BbSuggestionResults *ptr, const int32_t *code_points,
        int32_t code_point_count, int32_t probability);
int32_t bb_suggestion_results_count(const BbSuggestionResults *ptr);
void bb_suggestion_results_set_weight(BbSuggestionResults *ptr, float weight);
float bb_suggestion_results_get_weight(const BbSuggestionResults *ptr);
bool bb_suggestion_results_pop(BbSuggestionResults *ptr, int32_t *out_code_points,
        int32_t max_code_points, int32_t *out_code_point_count, int32_t *out_score,
        int32_t *out_kind, int32_t *out_space_index, int32_t *out_auto_commit_confidence);
int32_t bb_suggestion_results_get_sorted_scores(
        const BbSuggestionResults *ptr, int32_t *out_scores, int32_t max_scores);

BbSuggestionResults *bb_v2_suggest_typing(const uint8_t *dict_bytes, size_t dict_len,
        const BbProximityInfo *proximity_info, const int32_t *input_code_points,
        const int32_t *input_xs, const int32_t *input_ys, int32_t input_size,
        int32_t prev_word_id, float weight_of_lang_vs_spatial, bool block_offensive_words,
        float weight_for_locale, int32_t max_results);
BbSuggestionResults *bb_v2_predict_next_words(const uint8_t *dict_bytes, size_t dict_len,
        const int32_t *prev_word, int32_t prev_word_len, int32_t max_results);
int32_t bb_v2_max_probability_of_exact_matches(const uint8_t *dict_bytes, size_t dict_len,
        const int32_t *word, int32_t word_len);
void bb_v2_reset_runtime_dispatch_counts(void);
void bb_v2_get_runtime_dispatch_counts(
        uint64_t *out_suggest, uint64_t *out_predict, uint64_t *out_exact_match);

#ifdef __cplusplus
}
#endif

#endif /* BIANCABOARD_RUST_FFI_H */
