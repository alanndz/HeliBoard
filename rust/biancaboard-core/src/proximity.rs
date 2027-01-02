// SPDX-License-Identifier: GPL-3.0-only
//! Stateful keyboard layout proximity engine (`ProximityInfo`, `ProximityInfoState`,
//! `ProximityInfoStateUtils`, and `ProximityInfoParams`).
//!
//! Migrated from `app/src/main/jni/src/suggest/core/layout/{proximity_info_params.*,
//! proximity_info.*, proximity_info_state.*, proximity_info_state_utils.*}`.

use std::collections::HashMap;

use crate::char_utils::{
    is_intentional_omission_code_point, to_base_code_point, to_base_lower_case, to_lower_case,
};
use crate::defines::{
    ADDITIONAL_PROXIMITY_CHAR_DELIMITER_CODE, KEYCODE_SPACE, MAX_KEY_COUNT_IN_A_KEYBOARD,
    MAX_PERCENTILE, MAX_PROXIMITY_CHARS_SIZE, MAX_VALUE_FOR_WEIGHTING, MAX_WORD_LENGTH, M_PI_F,
    NOT_AN_INDEX, NOT_A_CODE_POINT, NOT_A_COORDINATE,
};
use crate::geometry::{
    get_additional_proximity_chars, get_angle, get_angle_diff, get_distance_int,
    get_squared_distance_float, get_start_index_from_coordinates, square_float,
    NormalDistribution2D,
};

// ---------- ProximityInfoParams constants ----------
pub const NOT_A_DISTANCE_FLOAT: f32 = -1.0_f32;
pub const MIN_DOUBLE_LETTER_BEELINE_SPEED_PERCENTILE: i32 = 5;
pub const VERTICAL_SWEET_SPOT_SCALE: f32 = 1.0_f32;
pub const VERTICAL_SWEET_SPOT_SCALE_G: f32 = 0.5_f32;

const NEAR_KEY_THRESHOLD_FOR_DISTANCE: f32 = 2.0_f32;
const MARGIN_FOR_PREV_LOCAL_MIN: f32 = 0.01_f32;

const DISTANCE_BASE_SCALE: i32 = 100;
const NEAR_KEY_THRESHOLD_FOR_POINT_SCORE: f32 = 0.6_f32;
const CORNER_CHECK_DISTANCE_THRESHOLD_SCALE: i32 = 25;
const NOT_LOCALMIN_DISTANCE_SCORE: f32 = -1.0_f32;
const LOCALMIN_DISTANCE_AND_NEAR_TO_KEY_SCORE: f32 = 1.0_f32;
const CORNER_ANGLE_THRESHOLD_FOR_POINT_SCORE: f32 = M_PI_F * 2.0_f32 / 3.0_f32;
const CORNER_SUM_ANGLE_THRESHOLD: f32 = M_PI_F / 4.0_f32;
const CORNER_SCORE: f32 = 1.0_f32;

const NUM_POINTS_FOR_SPEED_CALCULATION: i32 = 2;
const LAST_POINT_SKIP_DISTANCE_SCALE: i32 = 4;

const MIN_PROBABILITY: f32 = 0.000005_f32;
const MAX_SKIP_PROBABILITY: f32 = 0.95_f32;
const SKIP_FIRST_POINT_PROBABILITY: f32 = 0.01_f32;
const SKIP_LAST_POINT_PROBABILITY: f32 = 0.1_f32;
const MIN_SPEED_RATE_FOR_SKIP_PROBABILITY: f32 = 0.15_f32;
const SPEED_WEIGHT_FOR_SKIP_PROBABILITY: f32 = 0.9_f32;
const SLOW_STRAIGHT_WEIGHT_FOR_SKIP_PROBABILITY: f32 = 0.6_f32;
const NEAREST_DISTANCE_WEIGHT: f32 = 0.5_f32;
const NEAREST_DISTANCE_BIAS: f32 = 0.5_f32;
const NEAREST_DISTANCE_WEIGHT_FOR_LAST: f32 = 0.6_f32;
const NEAREST_DISTANCE_BIAS_FOR_LAST: f32 = 0.4_f32;
const ANGLE_WEIGHT: f32 = 0.90_f32;
const DEEP_CORNER_ANGLE_THRESHOLD: f32 = M_PI_F * 60.0_f32 / 180.0_f32;
const SKIP_DEEP_CORNER_PROBABILITY: f32 = 0.1_f32;
const CORNER_ANGLE_THRESHOLD: f32 = M_PI_F * 30.0_f32 / 180.0_f32;
const STRAIGHT_ANGLE_THRESHOLD: f32 = M_PI_F * 15.0_f32 / 180.0_f32;
const SKIP_CORNER_PROBABILITY: f32 = 0.4_f32;
const SPEED_MARGIN: f32 = 0.1_f32;
const SPEED_X_ANGLE_WEIGHT_FOR_STANDARD_DEVIATION: f32 = 0.3_f32;
const MAX_SPEED_X_ANGLE_RATE_FOR_STANDARD_DEVIATION: f32 = 0.25_f32;
const SPEED_X_NEAREST_WEIGHT_FOR_STANDARD_DEVIATION: f32 = 0.5_f32;
const MAX_SPEED_X_NEAREST_RATE_FOR_STANDARD_DEVIATION: f32 = 0.15_f32;
const MIN_STANDARD_DEVIATION: f32 = 0.37_f32;
const STANDARD_DEVIATION_X_WEIGHT_FOR_FIRST: f32 = 1.25_f32;
const STANDARD_DEVIATION_Y_WEIGHT_FOR_FIRST: f32 = 0.85_f32;
const STANDARD_DEVIATION_X_WEIGHT_FOR_LAST: f32 = 1.4_f32;
const STANDARD_DEVIATION_Y_WEIGHT_FOR_LAST: f32 = 0.95_f32;
const STANDARD_DEVIATION_X_WEIGHT: f32 = 1.1_f32;
const STANDARD_DEVIATION_Y_WEIGHT: f32 = 0.95_f32;

const SUPPRESSION_LENGTH_WEIGHT: f32 = 1.5_f32;
const MIN_SUPPRESSION_RATE: f32 = 0.1_f32;
const SUPPRESSION_WEIGHT: f32 = 0.5_f32;
const SUPPRESSION_WEIGHT_FOR_PROBABILITY_GAIN: f32 = 0.1_f32;
const SKIP_PROBABILITY_WEIGHT_FOR_PROBABILITY_GAIN: f32 = 0.3_f32;

const DEMOTION_LOG_PROBABILITY: f32 = 0.3_f32;
const SEARCH_KEY_RADIUS_RATIO: f32 = 0.95_f32;

const LOOKUP_RADIUS_PERCENTILE: i32 = 50;
const FIRST_POINT_TIME_OFFSET_MILLIS: i32 = 150;
const STRONG_DOUBLE_LETTER_TIME_MILLIS: i32 = 600;

// ProximityType values matching `defines.h` enum order.
pub const PROX_MATCH_CHAR: i32 = 0;
pub const PROX_PROXIMITY_CHAR: i32 = 1;
pub const PROX_ADDITIONAL_PROXIMITY_CHAR: i32 = 2;
pub const PROX_SUBSTITUTION_CHAR: i32 = 3;
pub const PROX_UNRELATED_CHAR: i32 = 4;

// DoubleLetterLevel values matching `defines.h` enum order.
pub const DOUBLE_LETTER_NOT: i32 = 0;
pub const DOUBLE_LETTER_A: i32 = 1;
pub const DOUBLE_LETTER_STRONG: i32 = 2;

/// Immutable keyboard layout geometry and proximity grid (`latinime::ProximityInfo`).
pub struct BbProximityInfo {
    pub grid_width: i32,
    pub grid_height: i32,
    pub most_common_key_width: i32,
    pub most_common_key_width_square: i32,
    pub normalized_squared_most_common_key_hypotenuse: f32,
    pub cell_width: i32,
    pub cell_height: i32,
    pub key_count: usize,
    pub keyboard_width: i32,
    pub keyboard_height: i32,
    pub keyboard_hypotenuse: f32,
    pub has_touch_position_correction_data: bool,
    pub proximity_chars: Vec<i32>,
    pub key_x_coords: [i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub key_y_coords: [i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub key_widths: [i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub key_heights: [i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub key_code_points: [i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub sweet_spot_center_xs: [f32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub sweet_spot_center_ys: [f32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub sweet_spot_center_ys_g: [f32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub sweet_spot_radii: [f32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub lower_code_point_to_key_map: HashMap<i32, i32>,
    pub key_index_to_original_code_point: [i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub key_index_to_lower_code_point_g: [i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub center_xs_g: [i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub center_ys_g: [i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
    pub key_key_distances_g: [[i32; MAX_KEY_COUNT_IN_A_KEYBOARD]; MAX_KEY_COUNT_IN_A_KEYBOARD],
}

impl BbProximityInfo {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        keyboard_width: i32,
        keyboard_height: i32,
        grid_width: i32,
        grid_height: i32,
        most_common_key_width: i32,
        most_common_key_height: i32,
        proximity_chars: &[i32],
        key_count_in: i32,
        key_x_coords_in: Option<&[i32]>,
        key_y_coords_in: Option<&[i32]>,
        key_widths_in: Option<&[i32]>,
        key_heights_in: Option<&[i32]>,
        key_char_codes_in: Option<&[i32]>,
        sweet_spot_center_xs_in: Option<&[f32]>,
        sweet_spot_center_ys_in: Option<&[f32]>,
        sweet_spot_radii_in: Option<&[f32]>,
    ) -> Self {
        let gw = grid_width.max(1);
        let gh = grid_height.max(1);
        let mckw = most_common_key_width;
        let mckw_sq = mckw.wrapping_mul(mckw);
        let norm_hyp = if mckw != 0 {
            1.0_f32 + square_float(most_common_key_height as f32 / mckw as f32)
        } else {
            1.0_f32
        };
        let cell_width = ((keyboard_width + gw - 1) / gw).max(1);
        let cell_height = ((keyboard_height + gh - 1) / gh).max(1);
        let key_count = key_count_in.clamp(0, MAX_KEY_COUNT_IN_A_KEYBOARD as i32) as usize;
        let keyboard_hypotenuse = (keyboard_width as f32).hypot(keyboard_height as f32);
        let has_touch_position_correction_data = key_count > 0
            && key_x_coords_in.is_some()
            && key_y_coords_in.is_some()
            && key_widths_in.is_some()
            && key_heights_in.is_some()
            && key_char_codes_in.is_some()
            && sweet_spot_center_xs_in.is_some()
            && sweet_spot_center_ys_in.is_some()
            && sweet_spot_radii_in.is_some();

        let expected_prox_len = (gw as usize)
            .saturating_mul(gh as usize)
            .saturating_mul(MAX_PROXIMITY_CHARS_SIZE);
        let mut prox_vec = vec![0_i32; expected_prox_len];
        let copy_len = proximity_chars.len().min(expected_prox_len);
        if copy_len > 0 {
            prox_vec[..copy_len].copy_from_slice(&proximity_chars[..copy_len]);
        }

        let mut key_x_coords = [0_i32; MAX_KEY_COUNT_IN_A_KEYBOARD];
        let mut key_y_coords = [0_i32; MAX_KEY_COUNT_IN_A_KEYBOARD];
        let mut key_widths = [0_i32; MAX_KEY_COUNT_IN_A_KEYBOARD];
        let mut key_heights = [0_i32; MAX_KEY_COUNT_IN_A_KEYBOARD];
        let mut key_code_points = [0_i32; MAX_KEY_COUNT_IN_A_KEYBOARD];
        let mut sweet_spot_center_xs = [0.0_f32; MAX_KEY_COUNT_IN_A_KEYBOARD];
        let mut sweet_spot_center_ys = [0.0_f32; MAX_KEY_COUNT_IN_A_KEYBOARD];
        let mut sweet_spot_radii = [0.0_f32; MAX_KEY_COUNT_IN_A_KEYBOARD];

        copy_prefix_i32(key_x_coords_in, key_count, &mut key_x_coords);
        copy_prefix_i32(key_y_coords_in, key_count, &mut key_y_coords);
        copy_prefix_i32(key_widths_in, key_count, &mut key_widths);
        copy_prefix_i32(key_heights_in, key_count, &mut key_heights);
        copy_prefix_i32(key_char_codes_in, key_count, &mut key_code_points);
        copy_prefix_f32(sweet_spot_center_xs_in, key_count, &mut sweet_spot_center_xs);
        copy_prefix_f32(sweet_spot_center_ys_in, key_count, &mut sweet_spot_center_ys);
        copy_prefix_f32(sweet_spot_radii_in, key_count, &mut sweet_spot_radii);

        let mut info = Self {
            grid_width: gw,
            grid_height: gh,
            most_common_key_width: mckw,
            most_common_key_width_square: mckw_sq,
            normalized_squared_most_common_key_hypotenuse: norm_hyp,
            cell_width,
            cell_height,
            key_count,
            keyboard_width,
            keyboard_height,
            keyboard_hypotenuse,
            has_touch_position_correction_data,
            proximity_chars: prox_vec,
            key_x_coords,
            key_y_coords,
            key_widths,
            key_heights,
            key_code_points,
            sweet_spot_center_xs,
            sweet_spot_center_ys,
            sweet_spot_center_ys_g: [0.0_f32; MAX_KEY_COUNT_IN_A_KEYBOARD],
            sweet_spot_radii,
            lower_code_point_to_key_map: HashMap::with_capacity(key_count),
            key_index_to_original_code_point: [0_i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
            key_index_to_lower_code_point_g: [0_i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
            center_xs_g: [0_i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
            center_ys_g: [0_i32; MAX_KEY_COUNT_IN_A_KEYBOARD],
            key_key_distances_g: [[0_i32; MAX_KEY_COUNT_IN_A_KEYBOARD];
                MAX_KEY_COUNT_IN_A_KEYBOARD],
        };
        info.initialize_g();
        info
    }

    fn initialize_g(&mut self) {
        for i in 0..self.key_count {
            let code = self.key_code_points[i];
            let lower_code = to_lower_case(code);
            self.center_xs_g[i] = self.key_x_coords[i] + self.key_widths[i] / 2;
            self.center_ys_g[i] = self.key_y_coords[i] + self.key_heights[i] / 2;
            if self.has_touch_position_correction_data {
                let sweet_spot_y = self.sweet_spot_center_ys[i];
                let gap_y = sweet_spot_y - self.center_ys_g[i] as f32;
                self.sweet_spot_center_ys_g[i] =
                    ((self.center_ys_g[i] as f32 + gap_y * VERTICAL_SWEET_SPOT_SCALE_G) as i32)
                        as f32;
            }
            self.lower_code_point_to_key_map.insert(lower_code, i as i32);
            self.key_index_to_original_code_point[i] = code;
            self.key_index_to_lower_code_point_g[i] = lower_code;
        }
        for i in 0..self.key_count {
            self.key_key_distances_g[i][i] = 0;
            for j in (i + 1)..self.key_count {
                let d = if self.has_touch_position_correction_data {
                    get_distance_int(
                        self.sweet_spot_center_xs[i] as i32,
                        self.sweet_spot_center_ys_g[i] as i32,
                        self.sweet_spot_center_xs[j] as i32,
                        self.sweet_spot_center_ys_g[j] as i32,
                    )
                } else {
                    get_distance_int(
                        self.center_xs_g[i],
                        self.center_ys_g[i],
                        self.center_xs_g[j],
                        self.center_ys_g[j],
                    )
                };
                self.key_key_distances_g[i][j] = d;
                self.key_key_distances_g[j][i] = d;
            }
        }
    }

    pub fn has_space_proximity(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 {
            return false;
        }
        let start = get_start_index_from_coordinates(
            x,
            y,
            self.cell_height,
            self.cell_width,
            self.grid_width,
        );
        if start < 0 {
            return false;
        }
        let start_usize = start as usize;
        let end_usize = match start_usize.checked_add(MAX_PROXIMITY_CHARS_SIZE) {
            Some(e) if e <= self.proximity_chars.len() => e,
            _ => return false,
        };
        self.proximity_chars[start_usize..end_usize]
            .iter()
            .any(|&c| c == KEYCODE_SPACE)
    }

    pub fn get_key_index_of(&self, c: i32) -> i32 {
        if self.key_count == 0 || c == NOT_A_CODE_POINT {
            return NOT_AN_INDEX;
        }
        let lower_code = to_lower_case(c);
        self.lower_code_point_to_key_map
            .get(&lower_code)
            .copied()
            .unwrap_or(NOT_AN_INDEX)
    }

    pub fn get_code_point_of(&self, key_index: i32) -> i32 {
        if key_index < 0 || (key_index as usize) >= self.key_count {
            return NOT_A_CODE_POINT;
        }
        self.key_index_to_lower_code_point_g[key_index as usize]
    }

    pub fn get_original_code_point_of(&self, key_index: i32) -> i32 {
        if key_index < 0 || (key_index as usize) >= self.key_count {
            return NOT_A_CODE_POINT;
        }
        self.key_index_to_original_code_point[key_index as usize]
    }

    pub fn has_sweet_spot_data(&self, key_index: i32) -> bool {
        if key_index < 0 || (key_index as usize) >= self.key_count {
            return false;
        }
        self.sweet_spot_radii[key_index as usize] > 0.0_f32
    }

    pub fn get_sweet_spot_radii_at(&self, key_index: i32) -> f32 {
        if key_index < 0 || (key_index as usize) >= self.key_count {
            return 0.0_f32;
        }
        self.sweet_spot_radii[key_index as usize]
    }

    pub fn get_sweet_spot_center_x_at(&self, key_index: i32) -> f32 {
        if key_index < 0 || (key_index as usize) >= self.key_count {
            return 0.0_f32;
        }
        self.sweet_spot_center_xs[key_index as usize]
    }

    pub fn get_sweet_spot_center_y_at(&self, key_index: i32) -> f32 {
        if key_index < 0 || (key_index as usize) >= self.key_count {
            return 0.0_f32;
        }
        self.sweet_spot_center_ys[key_index as usize]
    }

    pub fn get_key_center_x_of_key_id_g(
        &self,
        key_id: i32,
        reference_point_x: i32,
        _is_geometric: bool,
    ) -> i32 {
        if key_id < 0 || (key_id as usize) >= self.key_count {
            return 0;
        }
        let idx = key_id as usize;
        let mut center_x = if self.has_touch_position_correction_data {
            self.sweet_spot_center_xs[idx] as i32
        } else {
            self.center_xs_g[idx]
        };
        let key_width = self.key_widths[idx];
        if reference_point_x != NOT_A_COORDINATE && key_width > self.most_common_key_width {
            let key_width_half_diff = (key_width - self.most_common_key_width) / 2;
            if reference_point_x < center_x - key_width_half_diff {
                center_x -= key_width_half_diff;
            } else if reference_point_x > center_x + key_width_half_diff {
                center_x += key_width_half_diff;
            } else {
                center_x = reference_point_x;
            }
        }
        center_x
    }

    pub fn get_key_center_y_of_key_id_g(
        &self,
        key_id: i32,
        reference_point_y: i32,
        is_geometric: bool,
    ) -> i32 {
        if key_id < 0 || (key_id as usize) >= self.key_count {
            return 0;
        }
        let idx = key_id as usize;
        let center_y = if !self.has_touch_position_correction_data {
            self.center_ys_g[idx]
        } else if is_geometric {
            self.sweet_spot_center_ys_g[idx] as i32
        } else {
            self.sweet_spot_center_ys[idx] as i32
        };
        if reference_point_y != NOT_A_COORDINATE
            && center_y + self.key_heights[idx] > self.keyboard_height
            && center_y < reference_point_y
        {
            return reference_point_y;
        }
        center_y
    }

    pub fn get_normalized_squared_distance_from_center_float_g(
        &self,
        key_id: i32,
        x: i32,
        y: i32,
        is_geometric: bool,
    ) -> f32 {
        if self.most_common_key_width == 0 {
            return MAX_VALUE_FOR_WEIGHTING as f32;
        }
        let center_x = self.get_key_center_x_of_key_id_g(key_id, x, is_geometric) as f32;
        let center_y = self.get_key_center_y_of_key_id_g(key_id, y, is_geometric) as f32;
        get_squared_distance_float(center_x, center_y, x as f32, y as f32)
            / square_float(self.most_common_key_width as f32)
    }

    pub fn get_key_key_distance_g(&self, key_id0: i32, key_id1: i32) -> i32 {
        if key_id0 >= 0
            && key_id1 >= 0
            && (key_id0 as usize) < self.key_count
            && (key_id1 as usize) < self.key_count
        {
            self.key_key_distances_g[key_id0 as usize][key_id1 as usize]
        } else {
            MAX_VALUE_FOR_WEIGHTING
        }
    }

    fn is_on_key(&self, key_id: i32, x: i32, y: i32) -> bool {
        if key_id < 0 {
            return true;
        }
        let idx = key_id as usize;
        if idx >= self.key_count {
            return false;
        }
        let left = self.key_x_coords[idx];
        let top = self.key_y_coords[idx];
        let right = left + self.key_widths[idx] + 1;
        let bottom = top + self.key_heights[idx];
        left < right && top < bottom && x >= left && x < right && y >= top && y < bottom
    }

    fn squared_length_to_edge(&self, key_id: i32, x: i32, y: i32) -> i32 {
        if key_id < 0 || (key_id as usize) >= self.key_count {
            return MAX_VALUE_FOR_WEIGHTING;
        }
        let idx = key_id as usize;
        let left = self.key_x_coords[idx];
        let top = self.key_y_coords[idx];
        let right = left + self.key_widths[idx];
        let bottom = top + self.key_heights[idx];
        let edge_x = x.clamp(left, right);
        let edge_y = y.clamp(top, bottom);
        let dx = x - edge_x;
        let dy = y - edge_y;
        dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
    }

    pub fn calculate_proximities(
        &self,
        x: i32,
        y: i32,
        primary_key: i32,
        locale: &[i32],
        out: &mut [i32],
    ) {
        if out.len() < MAX_PROXIMITY_CHARS_SIZE {
            return;
        }
        let mut insert_pos = 0usize;
        out[insert_pos] = primary_key;
        insert_pos += 1;
        if x == NOT_A_COORDINATE || y == NOT_A_COORDINATE {
            for slot in &mut out[insert_pos..MAX_PROXIMITY_CHARS_SIZE] {
                *slot = NOT_A_CODE_POINT;
            }
            return;
        }
        let start_index = get_start_index_from_coordinates(
            x,
            y,
            self.cell_height,
            self.cell_width,
            self.grid_width,
        );
        if start_index >= 0 {
            let start_usize = start_index as usize;
            if start_usize + MAX_PROXIMITY_CHARS_SIZE <= self.proximity_chars.len() {
                for i in 0..MAX_PROXIMITY_CHARS_SIZE {
                    let c = self.proximity_chars[start_usize + i];
                    if c < KEYCODE_SPACE || c == primary_key {
                        continue;
                    }
                    let key_index = self.get_key_index_of(c);
                    let on_key = self.is_on_key(key_index, x, y);
                    let dist = self.squared_length_to_edge(key_index, x, y);
                    if on_key || dist < self.most_common_key_width_square {
                        out[insert_pos] = c;
                        insert_pos += 1;
                        if insert_pos >= MAX_PROXIMITY_CHARS_SIZE {
                            return;
                        }
                    }
                }
            }
            let additional = get_additional_proximity_chars(locale, primary_key);
            if !additional.is_empty() {
                out[insert_pos] = ADDITIONAL_PROXIMITY_CHAR_DELIMITER_CODE;
                insert_pos += 1;
                if insert_pos >= MAX_PROXIMITY_CHARS_SIZE {
                    return;
                }
                for &ac in additional {
                    if out[..insert_pos].contains(&ac) {
                        continue;
                    }
                    out[insert_pos] = ac;
                    insert_pos += 1;
                    if insert_pos >= MAX_PROXIMITY_CHARS_SIZE {
                        return;
                    }
                }
            }
        }
        for slot in &mut out[insert_pos..MAX_PROXIMITY_CHARS_SIZE] {
            *slot = NOT_A_CODE_POINT;
        }
    }

    pub fn initialize_proximities(
        &self,
        input_codes: &[i32],
        input_xs: &[i32],
        input_ys: &[i32],
        locale: &[i32],
        out_proximities: &mut [i32],
    ) {
        let n = input_codes
            .len()
            .min(input_xs.len())
            .min(input_ys.len())
            .min(out_proximities.len() / MAX_PROXIMITY_CHARS_SIZE);
        for i in 0..n {
            let offset = i * MAX_PROXIMITY_CHARS_SIZE;
            self.calculate_proximities(
                input_xs[i],
                input_ys[i],
                input_codes[i],
                locale,
                &mut out_proximities[offset..offset + MAX_PROXIMITY_CHARS_SIZE],
            );
        }
    }
}

fn copy_prefix_i32(src: Option<&[i32]>, count: usize, dst: &mut [i32]) {
    if let Some(s) = src {
        let n = count.min(s.len()).min(dst.len());
        dst[..n].copy_from_slice(&s[..n]);
    }
}

fn copy_prefix_f32(src: Option<&[f32]>, count: usize, dst: &mut [f32]) {
    if let Some(s) = src {
        let n = count.min(s.len()).min(dst.len());
        dst[..n].copy_from_slice(&s[..n]);
    }
}

/// Per-word / per-gesture mutable proximity evaluation state (`latinime::ProximityInfoState`).
pub struct BbProximityInfoState {
    pub max_point_to_key_length: f32,
    pub average_speed: f32,
    pub has_touch_position_correction_data: bool,
    pub most_common_key_width_square: i32,
    pub key_count: usize,
    pub cell_height: i32,
    pub cell_width: i32,
    pub grid_height: i32,
    pub grid_width: i32,
    pub is_continuous_suggestion_possible: bool,
    pub has_been_updated_by_geometric_input: bool,
    pub sampled_input_xs: Vec<i32>,
    pub sampled_input_ys: Vec<i32>,
    pub sampled_times: Vec<i32>,
    pub sampled_input_indices: Vec<i32>,
    pub sampled_length_cache: Vec<i32>,
    pub beeline_speed_percentiles: Vec<i32>,
    pub sampled_normalized_squared_length_cache: Vec<f32>,
    pub speed_rates: Vec<f32>,
    pub directions: Vec<f32>,
    pub char_probabilities: Vec<HashMap<i32, f32>>,
    pub sampled_search_key_sets: Vec<u64>,
    pub sampled_search_key_vectors: Vec<Vec<i32>>,
    pub touch_position_correction_enabled: bool,
    pub input_proximities: [i32; MAX_PROXIMITY_CHARS_SIZE * MAX_WORD_LENGTH],
    pub sampled_input_size: usize,
    pub primary_input_word: [i32; MAX_WORD_LENGTH],
    pub most_probable_string_probability: f32,
    pub most_probable_string: [i32; MAX_WORD_LENGTH],
}

impl Default for BbProximityInfoState {
    fn default() -> Self {
        Self::new()
    }
}

impl BbProximityInfoState {
    pub fn new() -> Self {
        Self {
            max_point_to_key_length: 0.0,
            average_speed: 0.0,
            has_touch_position_correction_data: false,
            most_common_key_width_square: 0,
            key_count: 0,
            cell_height: 0,
            cell_width: 0,
            grid_height: 0,
            grid_width: 0,
            is_continuous_suggestion_possible: false,
            has_been_updated_by_geometric_input: false,
            sampled_input_xs: Vec::new(),
            sampled_input_ys: Vec::new(),
            sampled_times: Vec::new(),
            sampled_input_indices: Vec::new(),
            sampled_length_cache: Vec::new(),
            beeline_speed_percentiles: Vec::new(),
            sampled_normalized_squared_length_cache: Vec::new(),
            speed_rates: Vec::new(),
            directions: Vec::new(),
            char_probabilities: Vec::new(),
            sampled_search_key_sets: Vec::new(),
            sampled_search_key_vectors: Vec::new(),
            touch_position_correction_enabled: false,
            input_proximities: [0_i32; MAX_PROXIMITY_CHARS_SIZE * MAX_WORD_LENGTH],
            sampled_input_size: 0,
            primary_input_word: [0_i32; MAX_WORD_LENGTH],
            most_probable_string_probability: 0.0,
            most_probable_string: [0_i32; MAX_WORD_LENGTH],
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn init_input_params(
        &mut self,
        pointer_id: i32,
        max_point_to_key_length: f32,
        proximity_info: &BbProximityInfo,
        input_codes: Option<&[i32]>,
        input_size: usize,
        x_coordinates: Option<&[i32]>,
        y_coordinates: Option<&[i32]>,
        times: Option<&[i32]>,
        pointer_ids: Option<&[i32]>,
        is_geometric: bool,
        locale: &[i32],
    ) {
        self.is_continuous_suggestion_possible =
            if self.has_been_updated_by_geometric_input != is_geometric {
                false
            } else {
                self.check_continuous_suggestion(input_size, x_coordinates, y_coordinates, times)
            };

        self.has_touch_position_correction_data = proximity_info.has_touch_position_correction_data;
        self.most_common_key_width_square = proximity_info.most_common_key_width_square;
        self.key_count = proximity_info.key_count;
        self.cell_height = proximity_info.cell_height;
        self.cell_width = proximity_info.cell_width;
        self.grid_height = proximity_info.grid_width; // matches upstream assignment
        self.grid_width = proximity_info.grid_height;

        self.input_proximities.fill(0);

        if !is_geometric && pointer_id == 0 {
            if let (Some(codes), Some(xs), Some(ys)) = (input_codes, x_coordinates, y_coordinates) {
                let n = input_size.min(MAX_WORD_LENGTH).min(codes.len()).min(xs.len()).min(ys.len());
                proximity_info.initialize_proximities(
                    &codes[..n],
                    &xs[..n],
                    &ys[..n],
                    locale,
                    &mut self.input_proximities,
                );
            }
        }

        let mut push_start_index = 0usize;
        let mut last_saved_input_size = 0usize;
        self.max_point_to_key_length = max_point_to_key_length;
        self.sampled_input_size = 0;
        self.most_probable_string_probability = 0.0;

        if self.is_continuous_suggestion_possible && self.sampled_input_indices.len() > 1 {
            let len = self.sampled_input_indices.len();
            push_start_index = self.sampled_input_indices[len - 2].max(0) as usize;
            self.pop_input_data();
            self.pop_input_data();
            last_saved_input_size = self.sampled_input_xs.len();
        } else {
            self.sampled_input_xs.clear();
            self.sampled_input_ys.clear();
            self.sampled_times.clear();
            self.sampled_input_indices.clear();
            self.sampled_length_cache.clear();
            self.sampled_normalized_squared_length_cache.clear();
            self.sampled_search_key_sets.clear();
            self.speed_rates.clear();
            self.beeline_speed_percentiles.clear();
            self.char_probabilities.clear();
            self.directions.clear();
        }

        if let (Some(xs), Some(ys)) = (x_coordinates, y_coordinates) {
            let n = input_size.min(xs.len()).min(ys.len());
            if n > 0 {
                self.sampled_input_size = self.update_touch_points(
                    proximity_info,
                    max_point_to_key_length,
                    &xs[..n],
                    &ys[..n],
                    times,
                    pointer_ids,
                    is_geometric,
                    pointer_id,
                    push_start_index,
                );
            }
        }

        if self.sampled_input_size > 0 && is_geometric {
            if let (Some(xs), Some(ys), Some(ts)) = (x_coordinates, y_coordinates, times) {
                let n = input_size.min(xs.len()).min(ys.len()).min(ts.len());
                self.average_speed = self.refresh_speed_rates(
                    &xs[..n],
                    &ys[..n],
                    &ts[..n],
                    last_saved_input_size,
                );
                self.refresh_beeline_speed_rates(
                    proximity_info.most_common_key_width,
                    &xs[..n],
                    &ys[..n],
                    &ts[..n],
                );
            }
        }

        if self.sampled_input_size > 0 {
            self.init_geometric_distance_infos(
                proximity_info,
                last_saved_input_size,
                is_geometric,
            );
            if is_geometric {
                self.update_align_point_probabilities(
                    proximity_info,
                    last_saved_input_size,
                );
                self.update_sampled_search_key_sets(proximity_info, last_saved_input_size);
                self.most_probable_string_probability =
                    self.compute_most_probable_string(proximity_info);
            }
        }

        self.touch_position_correction_enabled = self.sampled_input_size > 0
            && self.has_touch_position_correction_data
            && x_coordinates.is_some()
            && y_coordinates.is_some();

        if !is_geometric && pointer_id == 0 {
            self.primary_input_word.fill(0);
            let n = input_size.min(MAX_WORD_LENGTH);
            for i in 0..n {
                self.primary_input_word[i] = self.get_primary_code_point_at(i);
            }
        }

        self.has_been_updated_by_geometric_input = is_geometric;
    }

    fn pop_input_data(&mut self) {
        self.sampled_input_xs.pop();
        self.sampled_input_ys.pop();
        self.sampled_times.pop();
        self.sampled_length_cache.pop();
        self.sampled_input_indices.pop();
    }

    fn check_continuous_suggestion(
        &self,
        input_size: usize,
        x_coordinates: Option<&[i32]>,
        y_coordinates: Option<&[i32]>,
        times: Option<&[i32]>,
    ) -> bool {
        let (Some(xs), Some(ys)) = (x_coordinates, y_coordinates) else {
            return false;
        };
        if input_size < self.sampled_input_size {
            return false;
        }
        for i in 0..self.sampled_input_size {
            let idx = match self.sampled_input_indices.get(i).copied() {
                Some(v) if v >= 0 => v as usize,
                _ => return false,
            };
            if idx >= input_size || idx >= xs.len() || idx >= ys.len() {
                return false;
            }
            if xs[idx] != self.sampled_input_xs[i] || ys[idx] != self.sampled_input_ys[i] {
                return false;
            }
            if let Some(ts) = times {
                if idx >= ts.len() || ts[idx] != self.sampled_times[i] {
                    return false;
                }
            }
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn update_touch_points(
        &mut self,
        proximity_info: &BbProximityInfo,
        max_point_to_key_length: f32,
        input_xs: &[i32],
        input_ys: &[i32],
        times: Option<&[i32]>,
        pointer_ids: Option<&[i32]>,
        is_geometric: bool,
        pointer_id: i32,
        push_start_index: usize,
    ) -> usize {
        let input_size = input_xs.len().min(input_ys.len());
        if input_size == 0 || push_start_index >= input_size {
            return self.sampled_input_xs.len();
        }
        let proximity_only = !is_geometric && (input_xs[0] < 0 || input_ys[0] < 0);
        let mut last_input_index = push_start_index;
        for i in push_start_index..input_size {
            let pid = pointer_ids.and_then(|p| p.get(i).copied()).unwrap_or(0);
            if pointer_id == pid {
                last_input_index = i;
            }
        }

        let mut near_keys_maps: [HashMap<i32, f32>; 3] =
            [HashMap::new(), HashMap::new(), HashMap::new()];
        let mut cur_idx = 0usize;
        let mut prev_idx = 1usize;
        let mut prev_prev_idx = 2usize;
        let mut sum_angle = 0.0_f32;

        for i in push_start_index..=last_input_index {
            let pid = pointer_ids.and_then(|p| p.get(i).copied()).unwrap_or(0);
            if pointer_id != pid {
                continue;
            }
            let c = if is_geometric {
                NOT_A_COORDINATE
            } else {
                self.get_primary_code_point_at(i)
            };
            let x = if proximity_only {
                NOT_A_COORDINATE
            } else {
                input_xs[i]
            };
            let y = if proximity_only {
                NOT_A_COORDINATE
            } else {
                input_ys[i]
            };
            let time = times.and_then(|t| t.get(i).copied()).unwrap_or(-1);

            if i > 1 {
                let prev_angle = get_angle(
                    input_xs[i - 2],
                    input_ys[i - 2],
                    input_xs[i - 1],
                    input_ys[i - 1],
                );
                let cur_angle = get_angle(input_xs[i - 1], input_ys[i - 1], x, y);
                sum_angle += get_angle_diff(prev_angle, cur_angle);
            }

            let popped = self.push_touch_point(
                proximity_info,
                max_point_to_key_length,
                i as i32,
                c,
                x,
                y,
                time,
                is_geometric,
                is_geometric,
                i == last_input_index,
                sum_angle,
                &mut near_keys_maps,
                cur_idx,
                prev_idx,
                prev_prev_idx,
            );

            if popped {
                core::mem::swap(&mut prev_idx, &mut cur_idx);
            } else {
                let tmp = prev_prev_idx;
                prev_prev_idx = prev_idx;
                prev_idx = cur_idx;
                cur_idx = tmp;
                sum_angle = 0.0_f32;
            }
        }
        self.sampled_input_xs.len()
    }

    #[allow(clippy::too_many_arguments)]
    fn push_touch_point(
        &mut self,
        proximity_info: &BbProximityInfo,
        max_point_to_key_length: f32,
        input_index: i32,
        node_code_point: i32,
        mut x: i32,
        mut y: i32,
        time: i32,
        is_geometric: bool,
        do_sampling: bool,
        is_last_point: bool,
        sum_angle: f32,
        near_keys_maps: &mut [HashMap<i32, f32>; 3],
        cur_idx: usize,
        prev_idx: usize,
        prev_prev_idx: usize,
    ) -> bool {
        let most_common_key_width = proximity_info.most_common_key_width;
        let mut size = self.sampled_input_xs.len();
        let mut popped = false;

        if node_code_point < 0 && do_sampling {
            let nearest = update_near_keys_distances(
                proximity_info,
                max_point_to_key_length,
                x,
                y,
                is_geometric,
                &mut near_keys_maps[cur_idx],
            );
            let score = get_point_score(
                most_common_key_width,
                x,
                y,
                nearest,
                sum_angle,
                &near_keys_maps[cur_idx],
                &near_keys_maps[prev_idx],
                &near_keys_maps[prev_prev_idx],
                &self.sampled_input_xs,
                &self.sampled_input_ys,
            );
            if score < 0.0_f32 {
                self.pop_input_data();
                size = self.sampled_input_xs.len();
                popped = true;
            }
            if is_last_point && size > 0 {
                let last_x = self.sampled_input_xs[size - 1];
                let last_y = self.sampled_input_ys[size - 1];
                if get_distance_int(x, y, last_x, last_y) * LAST_POINT_SKIP_DISTANCE_SCALE
                    < most_common_key_width
                {
                    return popped;
                }
            }
        }

        if node_code_point >= 0 && (x < 0 || y < 0) {
            let key_id = proximity_info.get_key_index_of(node_code_point);
            if key_id >= 0 {
                x = proximity_info.get_key_center_x_of_key_id_g(key_id, NOT_AN_INDEX, is_geometric);
                y = proximity_info.get_key_center_y_of_key_id_g(key_id, NOT_AN_INDEX, is_geometric);
            }
        }

        if size > 0 {
            let prev_len = self.sampled_length_cache[size - 1];
            let prev_x = self.sampled_input_xs[size - 1];
            let prev_y = self.sampled_input_ys[size - 1];
            self.sampled_length_cache
                .push(prev_len + get_distance_int(x, y, prev_x, prev_y));
        } else {
            self.sampled_length_cache.push(0);
        }
        self.sampled_input_xs.push(x);
        self.sampled_input_ys.push(y);
        self.sampled_times.push(time);
        self.sampled_input_indices.push(input_index);
        popped
    }

    fn refresh_speed_rates(
        &mut self,
        x_coords: &[i32],
        y_coords: &[i32],
        times: &[i32],
        last_saved_input_size: usize,
    ) -> f32 {
        let sampled_size = self.sampled_input_size;
        if sampled_size == 0 || self.sampled_times.is_empty() || self.sampled_length_cache.is_empty()
        {
            return 0.0_f32;
        }
        let sum_duration = self.sampled_times[sampled_size - 1] - self.sampled_times[0];
        let sum_length = self.sampled_length_cache[sampled_size - 1] - self.sampled_length_cache[0];
        let average_speed = if sum_duration != 0 {
            sum_length as f32 / sum_duration as f32
        } else {
            0.0_f32
        };

        let input_size = x_coords.len().min(y_coords.len()).min(times.len());
        self.speed_rates.resize(sampled_size, 1.0_f32);
        for i in last_saved_input_size..sampled_size {
            let index = self.sampled_input_indices[i].max(0) as usize;
            let mut length = 0_i32;
            let mut duration = 0_i32;

            let forward_limit = input_size
                .saturating_sub(1)
                .min(index + NUM_POINTS_FOR_SPEED_CALCULATION as usize);
            for j in index..forward_limit {
                if i + 1 < sampled_size && (j as i32) >= self.sampled_input_indices[i + 1] {
                    break;
                }
                length += get_distance_int(
                    x_coords[j],
                    y_coords[j],
                    x_coords[j + 1],
                    y_coords[j + 1],
                );
                duration += times[j + 1] - times[j];
            }

            let backward_limit = index.saturating_sub(NUM_POINTS_FOR_SPEED_CALCULATION as usize);
            if index > 0 {
                let mut j = index - 1;
                loop {
                    if i > 0 && (j as i32) < self.sampled_input_indices[i - 1] {
                        break;
                    }
                    if j + 1 < input_size {
                        length += get_distance_int(
                            x_coords[j],
                            y_coords[j],
                            x_coords[j + 1],
                            y_coords[j + 1],
                        );
                        duration += times[j + 1] - times[j];
                    }
                    if j == backward_limit {
                        break;
                    }
                    j -= 1;
                }
            }

            if duration == 0 || sum_duration == 0 || average_speed == 0.0_f32 {
                self.speed_rates[i] = 1.0_f32;
            } else {
                let speed = length as f32 / duration as f32;
                self.speed_rates[i] = speed / average_speed;
            }
        }

        self.directions
            .resize(sampled_size.saturating_sub(1), 0.0_f32);
        let dir_start = last_saved_input_size.saturating_sub(1);
        for i in dir_start..sampled_size.saturating_sub(1) {
            self.directions[i] = self.get_direction_between(i as i32, (i + 1) as i32);
        }
        average_speed
    }

    fn refresh_beeline_speed_rates(
        &mut self,
        most_common_key_width: i32,
        x_coords: &[i32],
        y_coords: &[i32],
        times: &[i32],
    ) {
        self.beeline_speed_percentiles
            .resize(self.sampled_input_size, 0);
        for i in 0..self.sampled_input_size {
            let rate = self.calculate_beeline_speed_rate(
                most_common_key_width,
                i,
                x_coords,
                y_coords,
                times,
            );
            self.beeline_speed_percentiles[i] = (rate * MAX_PERCENTILE as f32) as i32;
        }
    }

    fn calculate_beeline_speed_rate(
        &self,
        most_common_key_width: i32,
        id: usize,
        x_coords: &[i32],
        y_coords: &[i32],
        times: &[i32],
    ) -> f32 {
        let input_size = x_coords.len().min(y_coords.len()).min(times.len());
        if self.sampled_input_size == 0 || self.average_speed < 0.001_f32 || input_size == 0 {
            return 1.0_f32;
        }
        let lookup_radius = most_common_key_width * LOOKUP_RADIUS_PERCENTILE / MAX_PERCENTILE;
        let x0 = self.sampled_input_xs[id];
        let y0 = self.sampled_input_ys[id];
        let actual_idx = (self.sampled_input_indices[id].max(0) as usize).min(input_size - 1);

        let mut start = actual_idx;
        let mut temp_dist = 0_i32;
        while start > 0 && temp_dist < lookup_radius {
            start -= 1;
            temp_dist = get_distance_int(x0, y0, x_coords[start], y_coords[start]);
        }
        if start > 0 && start < actual_idx {
            start += 1;
        }

        let mut end = actual_idx;
        temp_dist = 0;
        while end + 1 < input_size && temp_dist < lookup_radius {
            end += 1;
            temp_dist = get_distance_int(x0, y0, x_coords[end], y_coords[end]);
        }
        if end > actual_idx && end + 1 < input_size {
            end -= 1;
        }

        if start >= end {
            return 1.0_f32;
        }

        let beeline_dist = get_distance_int(
            x_coords[start],
            y_coords[start],
            x_coords[end],
            y_coords[end],
        );
        let mut adjusted_start_time = times[start];
        if start == 0 && actual_idx == 0 && input_size > 1 {
            adjusted_start_time += FIRST_POINT_TIME_OFFSET_MILLIS;
        }
        let mut adjusted_end_time = times[end];
        if end == input_size - 1 && input_size > 1 {
            adjusted_end_time -= FIRST_POINT_TIME_OFFSET_MILLIS;
        }
        let time = adjusted_end_time - adjusted_start_time;
        if time <= 0 {
            return 1.0_f32;
        }
        if time >= STRONG_DOUBLE_LETTER_TIME_MILLIS {
            return 0.0_f32;
        }
        0.01_f32 + (beeline_dist as f32) / (time as f32) / self.average_speed
    }

    fn init_geometric_distance_infos(
        &mut self,
        proximity_info: &BbProximityInfo,
        last_saved_input_size: usize,
        is_geometric: bool,
    ) {
        let key_count = proximity_info.key_count;
        self.sampled_normalized_squared_length_cache
            .resize(self.sampled_input_size * key_count, 0.0_f32);
        for i in last_saved_input_size..self.sampled_input_size {
            let x = self.sampled_input_xs[i];
            let y = self.sampled_input_ys[i];
            for k in 0..key_count {
                let idx = i * key_count + k;
                self.sampled_normalized_squared_length_cache[idx] =
                    proximity_info.get_normalized_squared_distance_from_center_float_g(
                        k as i32,
                        x,
                        y,
                        is_geometric,
                    );
            }
        }
    }

    fn update_align_point_probabilities(
        &mut self,
        proximity_info: &BbProximityInfo,
        start: usize,
    ) {
        let sampled_size = self.sampled_input_size;
        let key_count = proximity_info.key_count;
        let most_common_key_width = proximity_info.most_common_key_width;
        self.char_probabilities
            .resize_with(sampled_size, HashMap::new);

        for i in start..sampled_size {
            self.char_probabilities[i].clear();
            let mut skip_prob = MAX_SKIP_PROBABILITY;
            let current_angle = get_point_angle(&self.sampled_input_xs, &self.sampled_input_ys, i);
            let speed_rate = self.speed_rates.get(i).copied().unwrap_or(1.0_f32);

            let mut nearest_key_distance = MAX_VALUE_FOR_WEIGHTING as f32;
            for j in 0..key_count {
                let d = self.get_point_to_key_by_id_length(key_count, i as i32, j as i32);
                if d < nearest_key_distance {
                    nearest_key_distance = d;
                }
            }

            if i == 0 {
                skip_prob *= 1.0_f32.min(
                    nearest_key_distance * NEAREST_DISTANCE_WEIGHT + NEAREST_DISTANCE_BIAS,
                );
                skip_prob *= SKIP_FIRST_POINT_PROBABILITY;
            } else if i == sampled_size - 1 {
                skip_prob *= 1.0_f32.min(
                    nearest_key_distance * NEAREST_DISTANCE_WEIGHT_FOR_LAST
                        + NEAREST_DISTANCE_BIAS_FOR_LAST,
                );
                skip_prob *= SKIP_LAST_POINT_PROBABILITY;
            } else {
                let prev_speed = self.speed_rates.get(i - 1).copied().unwrap_or(1.0_f32);
                let next_speed = self.speed_rates.get(i + 1).copied().unwrap_or(1.0_f32);
                if prev_speed - SPEED_MARGIN > speed_rate && speed_rate < next_speed - SPEED_MARGIN
                {
                    if current_angle < CORNER_ANGLE_THRESHOLD {
                        skip_prob *= 1.0_f32.min(
                            speed_rate * SLOW_STRAIGHT_WEIGHT_FOR_SKIP_PROBABILITY,
                        );
                    } else {
                        skip_prob *= 1.0_f32.min(
                            speed_rate * SPEED_WEIGHT_FOR_SKIP_PROBABILITY
                                + MIN_SPEED_RATE_FOR_SKIP_PROBABILITY,
                        );
                    }
                }
                skip_prob *= 1.0_f32.min(
                    speed_rate * nearest_key_distance * NEAREST_DISTANCE_WEIGHT
                        + NEAREST_DISTANCE_BIAS,
                );
                skip_prob *= (M_PI_F - current_angle) / M_PI_F * ANGLE_WEIGHT
                    + (1.0_f32 - ANGLE_WEIGHT);
                if current_angle > DEEP_CORNER_ANGLE_THRESHOLD {
                    skip_prob *= SKIP_DEEP_CORNER_PROBABILITY;
                }
                if i >= 3 {
                    let prev_angle = get_points_angle(
                        &self.sampled_input_xs,
                        &self.sampled_input_ys,
                        i,
                        i - 2,
                        i - 3,
                    );
                    if prev_angle < STRAIGHT_ANGLE_THRESHOLD
                        && current_angle > CORNER_ANGLE_THRESHOLD
                    {
                        skip_prob *= SKIP_CORNER_PROBABILITY;
                    }
                }
            }

            skip_prob = skip_prob.clamp(0.0_f32, MAX_SKIP_PROBABILITY);
            self.char_probabilities[i].insert(NOT_AN_INDEX, skip_prob);

            let input_char_prob = 1.0_f32 - skip_prob;
            let speed_x_angle = (speed_rate * current_angle / M_PI_F
                * SPEED_X_ANGLE_WEIGHT_FOR_STANDARD_DEVIATION)
                .min(MAX_SPEED_X_ANGLE_RATE_FOR_STANDARD_DEVIATION);
            let speed_x_nearest = (speed_rate
                * nearest_key_distance
                * SPEED_X_NEAREST_WEIGHT_FOR_STANDARD_DEVIATION)
                .min(MAX_SPEED_X_NEAREST_RATE_FOR_STANDARD_DEVIATION);
            let sigma = (speed_x_angle + speed_x_nearest + MIN_STANDARD_DEVIATION)
                * most_common_key_width as f32;

            let mut sigma_x = sigma;
            let mut sigma_y = sigma;
            let theta = if i == 0 && i + 1 < sampled_size {
                sigma_x *= STANDARD_DEVIATION_X_WEIGHT_FOR_FIRST;
                sigma_y *= STANDARD_DEVIATION_Y_WEIGHT_FOR_FIRST;
                self.get_direction_between((i + 1) as i32, i as i32)
            } else {
                if i + 1 == sampled_size {
                    sigma_x *= STANDARD_DEVIATION_X_WEIGHT_FOR_LAST;
                    sigma_y *= STANDARD_DEVIATION_Y_WEIGHT_FOR_LAST;
                } else {
                    sigma_x *= STANDARD_DEVIATION_X_WEIGHT;
                    sigma_y *= STANDARD_DEVIATION_Y_WEIGHT;
                }
                if i > 0 {
                    self.get_direction_between(i as i32, (i - 1) as i32)
                } else {
                    0.0_f32
                }
            };

            let dist = NormalDistribution2D::new(
                self.sampled_input_xs[i] as f32,
                sigma_x,
                self.sampled_input_ys[i] as f32,
                sigma_y,
                theta,
            );

            let mut densities = [0.0_f32; MAX_KEY_COUNT_IN_A_KEYBOARD];
            let mut sum_densities = 0.0_f32;
            for j in 0..key_count {
                let kx =
                    proximity_info.get_key_center_x_of_key_id_g(j as i32, NOT_A_COORDINATE, true);
                let ky =
                    proximity_info.get_key_center_y_of_key_id_g(j as i32, NOT_A_COORDINATE, true);
                let d = dist.probability_density(kx as f32, ky as f32);
                densities[j] = d;
                sum_densities += d;
            }
            if sum_densities > 0.0_f32 {
                for j in 0..key_count {
                    let p = input_char_prob * densities[j] / sum_densities;
                    self.char_probabilities[i].insert(j as i32, p);
                }
            }
        }

        // Suppress char probabilities of points that don't have the highest probability nearby.
        for i in start.max(1)..sampled_size {
            for j in (i + 1)..sampled_size {
                if !self.suppress_char_probabilities(most_common_key_width, key_count, i, j) {
                    break;
                }
            }
            if i > start {
                let mut j = i - 1;
                loop {
                    if !self.suppress_char_probabilities(most_common_key_width, key_count, i, j) {
                        break;
                    }
                    if j == start {
                        break;
                    }
                    j -= 1;
                }
            }
        }

        // Convert raw probabilities to negative log probabilities.
        for i in start..sampled_size {
            for j in 0..key_count {
                let key = j as i32;
                if let Some(&prob) = self.char_probabilities[i].get(&key) {
                    if prob < MIN_PROBABILITY {
                        self.char_probabilities[i].remove(&key);
                    } else {
                        self.char_probabilities[i].insert(key, -prob.ln());
                    }
                }
            }
            if let Some(&skip_p) = self.char_probabilities[i].get(&NOT_AN_INDEX) {
                let neg_log = if skip_p > 0.0_f32 {
                    -skip_p.ln()
                } else {
                    MAX_VALUE_FOR_WEIGHTING as f32
                };
                self.char_probabilities[i].insert(NOT_AN_INDEX, neg_log);
            }
        }
    }

    fn suppress_char_probabilities(
        &mut self,
        most_common_key_width: i32,
        key_count: usize,
        index0: usize,
        index1: usize,
    ) -> bool {
        if index0 == index1
            || index0 >= self.sampled_input_size
            || index1 >= self.sampled_input_size
            || most_common_key_width <= 0
        {
            return false;
        }
        let key_width_f = most_common_key_width as f32;
        let diff = (self.sampled_length_cache[index0] - self.sampled_length_cache[index1]).abs()
            as f32;
        if diff > key_width_f * SUPPRESSION_LENGTH_WEIGHT {
            return false;
        }
        let suppression_rate = MIN_SUPPRESSION_RATE
            + diff / key_width_f / SUPPRESSION_LENGTH_WEIGHT * SUPPRESSION_WEIGHT;

        for key_id in 0..key_count {
            let k = key_id as i32;
            let p0 = match self.char_probabilities[index0].get(&k).copied() {
                Some(v) => v,
                None => continue,
            };
            let p1 = match self.char_probabilities[index1].get(&k).copied() {
                Some(v) => v,
                None => continue,
            };
            if p0 < p1 {
                let new_p0 = p0 * suppression_rate;
                let suppression = p0 - new_p0;
                self.char_probabilities[index0].insert(k, new_p0);
                *self.char_probabilities[index0]
                    .entry(NOT_AN_INDEX)
                    .or_insert(0.0_f32) += suppression;

                let skip1 = self.char_probabilities[index1]
                    .get(&NOT_AN_INDEX)
                    .copied()
                    .unwrap_or(0.0_f32);
                let gain = (suppression * SUPPRESSION_WEIGHT_FOR_PROBABILITY_GAIN)
                    .min(skip1 * SKIP_PROBABILITY_WEIGHT_FOR_PROBABILITY_GAIN);
                self.char_probabilities[index1].insert(k, p1 + gain);
                *self.char_probabilities[index1]
                    .entry(NOT_AN_INDEX)
                    .or_insert(0.0_f32) -= gain;
            }
        }
        true
    }

    fn update_sampled_search_key_sets(
        &mut self,
        proximity_info: &BbProximityInfo,
        last_saved_input_size: usize,
    ) {
        let sampled_size = self.sampled_input_size;
        self.sampled_search_key_sets.resize(sampled_size, 0_u64);
        self.sampled_search_key_vectors
            .resize_with(sampled_size, Vec::new);

        let read_forward_len = ((proximity_info.keyboard_width as f32)
            .hypot(proximity_info.keyboard_height as f32)
            * SEARCH_KEY_RADIUS_RATIO) as i32;

        for i in 0..sampled_size {
            if i >= last_saved_input_size {
                self.sampled_search_key_sets[i] = 0_u64;
            }
            for j in i.max(last_saved_input_size)..sampled_size {
                if self.sampled_length_cache[j] - self.sampled_length_cache[i] >= read_forward_len {
                    break;
                }
                for (&key_id, _) in &self.char_probabilities[j] {
                    if key_id >= 0 && (key_id as usize) < MAX_KEY_COUNT_IN_A_KEYBOARD {
                        self.sampled_search_key_sets[i] |= 1_u64 << (key_id as u32);
                    }
                }
            }
        }

        let key_count = proximity_info.key_count;
        for i in 0..sampled_size {
            let vec = &mut self.sampled_search_key_vectors[i];
            vec.clear();
            let bits = self.sampled_search_key_sets[i];
            for j in 0..key_count {
                if (bits & (1_u64 << (j as u32))) != 0 {
                    let cp = proximity_info.get_code_point_of(j as i32);
                    if !vec.contains(&cp) {
                        vec.push(cp);
                    }
                }
            }
        }
    }

    fn compute_most_probable_string(&mut self, proximity_info: &BbProximityInfo) -> f32 {
        self.most_probable_string.fill(0);
        let mut index = 0usize;
        let mut sum_log_prob = 0.0_f32;
        let key_count = proximity_info.key_count;

        for i in 0..self.sampled_input_size {
            if index >= MAX_WORD_LENGTH - 1 {
                break;
            }
            let mut min_log_prob = MAX_VALUE_FOR_WEIGHTING as f32;
            let mut best_char = NOT_AN_INDEX;

            if let Some(&skip_log) = self.char_probabilities[i].get(&NOT_AN_INDEX) {
                if skip_log < min_log_prob {
                    min_log_prob = skip_log;
                    best_char = NOT_AN_INDEX;
                }
            }
            for k in 0..key_count {
                let key = k as i32;
                if let Some(&p) = self.char_probabilities[i].get(&key) {
                    let log_p = p + DEMOTION_LOG_PROBABILITY;
                    if log_p < min_log_prob {
                        min_log_prob = log_p;
                        best_char = key;
                    }
                }
            }

            if best_char != NOT_AN_INDEX {
                let cp = proximity_info.get_code_point_of(best_char);
                if cp == NOT_A_CODE_POINT {
                    index = 0;
                    break;
                }
                self.most_probable_string[index] = cp;
                index += 1;
            }
            sum_log_prob += min_log_prob;
        }
        self.most_probable_string[index] = 0;
        sum_log_prob
    }

    #[inline]
    pub fn get_proximity_code_points_at(&self, index: usize) -> Option<&[i32]> {
        let start = index.checked_mul(MAX_PROXIMITY_CHARS_SIZE)?;
        let end = start.checked_add(MAX_PROXIMITY_CHARS_SIZE)?;
        self.input_proximities.get(start..end)
    }

    #[inline]
    pub fn get_primary_code_point_at(&self, index: usize) -> i32 {
        self.get_proximity_code_points_at(index)
            .and_then(|s| s.first().copied())
            .unwrap_or(NOT_A_CODE_POINT)
    }

    pub fn same_as_typed(&self, word: &[i32]) -> bool {
        if word.len() != self.sampled_input_size {
            return false;
        }
        for (i, &w) in word.iter().enumerate() {
            if self.get_primary_code_point_at(i) != w {
                return false;
            }
        }
        true
    }

    pub fn exists_code_point_in_proximity_at(&self, index: usize, c: i32) -> bool {
        let Some(cps) = self.get_proximity_code_points_at(index) else {
            return false;
        };
        for &cp in cps {
            if cp <= 0 {
                break;
            }
            if cp == c {
                return true;
            }
        }
        false
    }

    pub fn exists_adjacent_proximity_chars(&self, index: i32) -> bool {
        if index < 0 || (index as usize) >= self.sampled_input_size {
            return false;
        }
        let idx = index as usize;
        let cur = self.get_primary_code_point_at(idx);
        if idx > 0 && self.exists_code_point_in_proximity_at(idx - 1, cur) {
            return true;
        }
        if idx + 1 < self.sampled_input_size
            && self.exists_code_point_in_proximity_at(idx + 1, cur)
        {
            return true;
        }
        false
    }

    pub fn get_point_to_key_by_id_length(
        &self,
        key_count: usize,
        input_index: i32,
        key_id: i32,
    ) -> f32 {
        if key_id != NOT_AN_INDEX && key_id >= 0 && input_index >= 0 {
            let idx = (input_index as usize)
                .saturating_mul(key_count)
                .saturating_add(key_id as usize);
            if let Some(&val) = self.sampled_normalized_squared_length_cache.get(idx) {
                return val.min(self.max_point_to_key_length);
            }
        }
        MAX_VALUE_FOR_WEIGHTING as f32
    }

    pub fn get_point_to_key_length(
        &self,
        proximity_info: &BbProximityInfo,
        input_index: i32,
        code_point: i32,
    ) -> f32 {
        let key_id = proximity_info.get_key_index_of(code_point);
        if key_id != NOT_AN_INDEX {
            return self.get_point_to_key_by_id_length(
                proximity_info.key_count,
                input_index,
                key_id,
            );
        }
        if is_intentional_omission_code_point(code_point) {
            return 0.0_f32;
        }
        MAX_VALUE_FOR_WEIGHTING as f32
    }

    pub fn get_proximity_type(
        &self,
        index: i32,
        code_point: i32,
        check_proximity_chars: bool,
    ) -> (i32, Option<i32>) {
        if index < 0 {
            return (PROX_SUBSTITUTION_CHAR, None);
        }
        let Some(cps) = self.get_proximity_code_points_at(index as usize) else {
            return (PROX_SUBSTITUTION_CHAR, None);
        };
        let first_cp = cps[0];
        let base_lower_c = to_base_lower_case(code_point);

        if first_cp == base_lower_c || first_cp == code_point {
            return (PROX_MATCH_CHAR, None);
        }
        if !check_proximity_chars {
            return (PROX_SUBSTITUTION_CHAR, None);
        }
        if to_base_lower_case(first_cp) == base_lower_c {
            return (PROX_PROXIMITY_CHAR, None);
        }

        let mut j = 1usize;
        while j < MAX_PROXIMITY_CHARS_SIZE && cps[j] > ADDITIONAL_PROXIMITY_CHAR_DELIMITER_CODE {
            if cps[j] == base_lower_c || cps[j] == code_point {
                return (PROX_PROXIMITY_CHAR, Some(j as i32));
            }
            j += 1;
        }
        if j < MAX_PROXIMITY_CHARS_SIZE && cps[j] == ADDITIONAL_PROXIMITY_CHAR_DELIMITER_CODE {
            j += 1;
            while j < MAX_PROXIMITY_CHARS_SIZE && cps[j] > ADDITIONAL_PROXIMITY_CHAR_DELIMITER_CODE
            {
                if cps[j] == base_lower_c || cps[j] == code_point {
                    return (PROX_ADDITIONAL_PROXIMITY_CHAR, Some(j as i32));
                }
                j += 1;
            }
        }
        (PROX_SUBSTITUTION_CHAR, None)
    }

    pub fn get_proximity_type_g(&self, index: i32, code_point: i32) -> i32 {
        if self.sampled_input_size == 0 || index < 0 {
            return PROX_UNRELATED_CHAR;
        }
        let Some(vec) = self.sampled_search_key_vectors.get(index as usize) else {
            return PROX_UNRELATED_CHAR;
        };
        let lower_cp = to_lower_case(code_point);
        let base_lower_cp = to_base_code_point(lower_cp);
        if vec.iter().any(|&c| c == lower_cp || c == base_lower_cp) {
            PROX_MATCH_CHAR
        } else {
            PROX_UNRELATED_CHAR
        }
    }

    pub fn is_key_in_search_keys_after_index(&self, index: i32, key_id: i32) -> bool {
        if index < 0 || key_id < 0 || (key_id as usize) >= MAX_KEY_COUNT_IN_A_KEYBOARD {
            return false;
        }
        self.sampled_search_key_sets
            .get(index as usize)
            .map(|&bits| (bits & (1_u64 << (key_id as u32))) != 0)
            .unwrap_or(false)
    }

    pub fn get_direction_between(&self, index0: i32, index1: i32) -> f32 {
        if index0 < 0 || index1 < 0 {
            return 0.0_f32;
        }
        let (Some(&x1), Some(&y1), Some(&x2), Some(&y2)) = (
            self.sampled_input_xs.get(index0 as usize),
            self.sampled_input_ys.get(index0 as usize),
            self.sampled_input_xs.get(index1 as usize),
            self.sampled_input_ys.get(index1 as usize),
        ) else {
            return 0.0_f32;
        };
        get_angle(x1, y1, x2, y2)
    }

    pub fn get_probability(&self, index: i32, key_index: i32) -> f32 {
        if index < 0 {
            return MAX_VALUE_FOR_WEIGHTING as f32;
        }
        self.char_probabilities
            .get(index as usize)
            .and_then(|m| m.get(&key_index).copied())
            .unwrap_or(MAX_VALUE_FOR_WEIGHTING as f32)
    }
}

fn update_near_keys_distances(
    proximity_info: &BbProximityInfo,
    max_point_to_key_length: f32,
    x: i32,
    y: i32,
    is_geometric: bool,
    out_map: &mut HashMap<i32, f32>,
) -> f32 {
    out_map.clear();
    let mut nearest = max_point_to_key_length;
    for k in 0..proximity_info.key_count {
        let dist = proximity_info.get_normalized_squared_distance_from_center_float_g(
            k as i32,
            x,
            y,
            is_geometric,
        );
        if dist < NEAR_KEY_THRESHOLD_FOR_DISTANCE {
            out_map.insert(k as i32, dist);
        }
        if nearest > dist {
            nearest = dist;
        }
    }
    nearest
}

fn is_prev_local_min(
    current: &HashMap<i32, f32>,
    prev: &HashMap<i32, f32>,
    prev_prev: &HashMap<i32, f32>,
) -> bool {
    for (&k, &prev_dist) in prev {
        let is_pp_near = prev_prev
            .get(&k)
            .map(|&d| d > prev_dist + MARGIN_FOR_PREV_LOCAL_MIN)
            .unwrap_or(true);
        let is_cur_near = current
            .get(&k)
            .map(|&d| d > prev_dist + MARGIN_FOR_PREV_LOCAL_MIN)
            .unwrap_or(true);
        if is_pp_near && is_cur_near {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn get_point_score(
    most_common_key_width: i32,
    x: i32,
    y: i32,
    nearest: f32,
    sum_angle: f32,
    current: &HashMap<i32, f32>,
    prev: &HashMap<i32, f32>,
    prev_prev: &HashMap<i32, f32>,
    sampled_xs: &[i32],
    sampled_ys: &[i32],
) -> f32 {
    let size = sampled_xs.len().min(sampled_ys.len());
    if size <= 1 || prev.is_empty() {
        return 0.0_f32;
    }
    let last_x = sampled_xs[size - 1];
    let last_y = sampled_ys[size - 1];
    let prev2_x = sampled_xs[size - 2];
    let prev2_y = sampled_ys[size - 2];

    let dist_prev = get_distance_int(last_x, last_y, prev2_x, prev2_y) * DISTANCE_BASE_SCALE;
    let mut score = 0.0_f32;

    if !is_prev_local_min(current, prev, prev_prev) {
        score += NOT_LOCALMIN_DISTANCE_SCORE;
    } else if nearest < NEAR_KEY_THRESHOLD_FOR_POINT_SCORE {
        score += LOCALMIN_DISTANCE_AND_NEAR_TO_KEY_SCORE;
    }

    let angle1 = get_angle(x, y, last_x, last_y);
    let angle2 = get_angle(last_x, last_y, prev2_x, prev2_y);
    let angle_diff = get_angle_diff(angle1, angle2);

    if dist_prev > most_common_key_width * CORNER_CHECK_DISTANCE_THRESHOLD_SCALE
        && (sum_angle > CORNER_SUM_ANGLE_THRESHOLD
            || angle_diff > CORNER_ANGLE_THRESHOLD_FOR_POINT_SCORE)
    {
        score += CORNER_SCORE;
    }
    score
}

fn get_point_angle(xs: &[i32], ys: &[i32], index: usize) -> f32 {
    let n = xs.len().min(ys.len());
    if index == 0 || index + 1 >= n {
        return 0.0_f32;
    }
    let prev_dir = get_angle(xs[index - 1], ys[index - 1], xs[index], ys[index]);
    let next_dir = get_angle(xs[index], ys[index], xs[index + 1], ys[index + 1]);
    get_angle_diff(prev_dir, next_dir)
}

fn get_points_angle(xs: &[i32], ys: &[i32], i0: usize, i1: usize, i2: usize) -> f32 {
    let n = xs.len().min(ys.len());
    if i0 >= n || i1 >= n || i2 >= n {
        return 0.0_f32;
    }
    let prev_dir = get_angle(xs[i0], ys[i0], xs[i1], ys[i1]);
    let next_dir = get_angle(xs[i1], ys[i1], xs[i2], ys[i2]);
    get_angle_diff(prev_dir, next_dir)
}

// ---------- Panic-free C ABI FFI for BbProximityInfo ----------

unsafe fn opt_slice_i32<'a>(ptr: *const i32, len: i32) -> Option<&'a [i32]> {
    if ptr.is_null() || len < 0 {
        None
    } else if len == 0 {
        Some(&[])
    } else {
        Some(core::slice::from_raw_parts(ptr, len as usize))
    }
}

unsafe fn opt_slice_f32<'a>(ptr: *const f32, len: i32) -> Option<&'a [f32]> {
    if ptr.is_null() || len < 0 {
        None
    } else if len == 0 {
        Some(&[])
    } else {
        Some(core::slice::from_raw_parts(ptr, len as usize))
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn bb_proximity_info_create(
    keyboard_width: i32,
    keyboard_height: i32,
    grid_width: i32,
    grid_height: i32,
    most_common_key_width: i32,
    most_common_key_height: i32,
    proximity_chars: *const i32,
    proximity_chars_len: i32,
    key_count: i32,
    key_x_coords: *const i32,
    key_y_coords: *const i32,
    key_widths: *const i32,
    key_heights: *const i32,
    key_char_codes: *const i32,
    sweet_spot_center_xs: *const f32,
    sweet_spot_center_ys: *const f32,
    sweet_spot_radii: *const f32,
) -> *mut BbProximityInfo {
    let prox = unsafe { opt_slice_i32(proximity_chars, proximity_chars_len) }.unwrap_or(&[]);
    let kc = key_count.clamp(0, MAX_KEY_COUNT_IN_A_KEYBOARD as i32);
    let info = BbProximityInfo::new(
        keyboard_width,
        keyboard_height,
        grid_width,
        grid_height,
        most_common_key_width,
        most_common_key_height,
        prox,
        kc,
        unsafe { opt_slice_i32(key_x_coords, kc) },
        unsafe { opt_slice_i32(key_y_coords, kc) },
        unsafe { opt_slice_i32(key_widths, kc) },
        unsafe { opt_slice_i32(key_heights, kc) },
        unsafe { opt_slice_i32(key_char_codes, kc) },
        unsafe { opt_slice_f32(sweet_spot_center_xs, kc) },
        unsafe { opt_slice_f32(sweet_spot_center_ys, kc) },
        unsafe { opt_slice_f32(sweet_spot_radii, kc) },
    );
    Box::into_raw(Box::new(info))
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_destroy(ptr: *mut BbProximityInfo) {
    if !ptr.is_null() {
        unsafe {
            drop(Box::from_raw(ptr));
        }
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_has_space_proximity(
    ptr: *const BbProximityInfo,
    x: i32,
    y: i32,
) -> bool {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.has_space_proximity(x, y),
        None => false,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_get_normalized_sq_dist_g(
    ptr: *const BbProximityInfo,
    key_id: i32,
    x: i32,
    y: i32,
    is_geometric: bool,
) -> f32 {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.get_normalized_squared_distance_from_center_float_g(
            key_id,
            x,
            y,
            is_geometric,
        ),
        None => MAX_VALUE_FOR_WEIGHTING as f32,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_get_code_point_of(
    ptr: *const BbProximityInfo,
    key_index: i32,
) -> i32 {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.get_code_point_of(key_index),
        None => NOT_A_CODE_POINT,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_get_original_code_point_of(
    ptr: *const BbProximityInfo,
    key_index: i32,
) -> i32 {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.get_original_code_point_of(key_index),
        None => NOT_A_CODE_POINT,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_has_sweet_spot_data(
    ptr: *const BbProximityInfo,
    key_index: i32,
) -> bool {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.has_sweet_spot_data(key_index),
        None => false,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_get_sweet_spot_radii_at(
    ptr: *const BbProximityInfo,
    key_index: i32,
) -> f32 {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.get_sweet_spot_radii_at(key_index),
        None => 0.0_f32,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_get_sweet_spot_center_x_at(
    ptr: *const BbProximityInfo,
    key_index: i32,
) -> f32 {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.get_sweet_spot_center_x_at(key_index),
        None => 0.0_f32,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_get_sweet_spot_center_y_at(
    ptr: *const BbProximityInfo,
    key_index: i32,
) -> f32 {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.get_sweet_spot_center_y_at(key_index),
        None => 0.0_f32,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_get_key_center_x_g(
    ptr: *const BbProximityInfo,
    key_id: i32,
    reference_point_x: i32,
    is_geometric: bool,
) -> i32 {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.get_key_center_x_of_key_id_g(key_id, reference_point_x, is_geometric),
        None => 0,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_get_key_center_y_g(
    ptr: *const BbProximityInfo,
    key_id: i32,
    reference_point_y: i32,
    is_geometric: bool,
) -> i32 {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.get_key_center_y_of_key_id_g(key_id, reference_point_y, is_geometric),
        None => 0,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_get_key_key_distance_g(
    ptr: *const BbProximityInfo,
    key_id0: i32,
    key_id1: i32,
) -> i32 {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.get_key_key_distance_g(key_id0, key_id1),
        None => MAX_VALUE_FOR_WEIGHTING,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_info_get_key_index_of(
    ptr: *const BbProximityInfo,
    code_point: i32,
) -> i32 {
    match unsafe { ptr.as_ref() } {
        Some(info) => info.get_key_index_of(code_point),
        None => NOT_AN_INDEX,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn bb_proximity_info_initialize_proximities(
    ptr: *const BbProximityInfo,
    input_codes: *const i32,
    input_xs: *const i32,
    input_ys: *const i32,
    input_size: i32,
    all_input_codes: *mut i32,
    locale: *const i32,
    locale_len: i32,
) {
    let Some(info) = (unsafe { ptr.as_ref() }) else {
        return;
    };
    if input_size <= 0 || all_input_codes.is_null() {
        return;
    }
    let Some(codes) = (unsafe { opt_slice_i32(input_codes, input_size) }) else {
        return;
    };
    let Some(xs) = (unsafe { opt_slice_i32(input_xs, input_size) }) else {
        return;
    };
    let Some(ys) = (unsafe { opt_slice_i32(input_ys, input_size) }) else {
        return;
    };
    let loc = unsafe { opt_slice_i32(locale, locale_len) }.unwrap_or(&[]);
    let out_len = (input_size as usize).saturating_mul(MAX_PROXIMITY_CHARS_SIZE);
    let out = unsafe { core::slice::from_raw_parts_mut(all_input_codes, out_len) };
    info.initialize_proximities(codes, xs, ys, loc, out);
}

// ---------- Panic-free C ABI FFI for BbProximityInfoState ----------

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_create() -> *mut BbProximityInfoState {
    Box::into_raw(Box::new(BbProximityInfoState::new()))
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_destroy(ptr: *mut BbProximityInfoState) {
    if !ptr.is_null() {
        unsafe {
            drop(Box::from_raw(ptr));
        }
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn bb_proximity_state_init_input_params(
    state_ptr: *mut BbProximityInfoState,
    pointer_id: i32,
    max_point_to_key_length: f32,
    info_ptr: *const BbProximityInfo,
    input_codes: *const i32,
    input_size: i32,
    x_coordinates: *const i32,
    y_coordinates: *const i32,
    times: *const i32,
    pointer_ids: *const i32,
    is_geometric: bool,
    locale: *const i32,
    locale_len: i32,
) {
    let (Some(state), Some(info)) = (unsafe { state_ptr.as_mut() }, unsafe { info_ptr.as_ref() })
    else {
        return;
    };
    let n = input_size.max(0);
    let codes = unsafe { opt_slice_i32(input_codes, n) };
    let xs = unsafe { opt_slice_i32(x_coordinates, n) };
    let ys = unsafe { opt_slice_i32(y_coordinates, n) };
    let ts = unsafe { opt_slice_i32(times, n) };
    let pids = unsafe { opt_slice_i32(pointer_ids, n) };
    let loc = unsafe { opt_slice_i32(locale, locale_len) }.unwrap_or(&[]);
    state.init_input_params(
        pointer_id,
        max_point_to_key_length,
        info,
        codes,
        n as usize,
        xs,
        ys,
        ts,
        pids,
        is_geometric,
        loc,
    );
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_primary_code_point_at(
    ptr: *const BbProximityInfoState,
    index: i32,
) -> i32 {
    match unsafe { ptr.as_ref() } {
        Some(s) if index >= 0 => s.get_primary_code_point_at(index as usize),
        _ => NOT_A_CODE_POINT,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_primary_original_code_point_at(
    state_ptr: *const BbProximityInfoState,
    info_ptr: *const BbProximityInfo,
    index: i32,
) -> i32 {
    let (Some(s), Some(info)) = (unsafe { state_ptr.as_ref() }, unsafe { info_ptr.as_ref() })
    else {
        return NOT_A_CODE_POINT;
    };
    if index < 0 {
        return NOT_A_CODE_POINT;
    }
    let primary = s.get_primary_code_point_at(index as usize);
    let key_idx = info.get_key_index_of(primary);
    info.get_original_code_point_of(key_idx)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_same_as_typed(
    ptr: *const BbProximityInfoState,
    word: *const i32,
    length: i32,
) -> bool {
    let Some(s) = (unsafe { ptr.as_ref() }) else {
        return false;
    };
    let Some(w) = (unsafe { opt_slice_i32(word, length) }) else {
        return length == 0 && s.sampled_input_size == 0;
    };
    s.same_as_typed(w)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_exists_code_point_in_proximity_at(
    ptr: *const BbProximityInfoState,
    index: i32,
    c: i32,
) -> bool {
    match unsafe { ptr.as_ref() } {
        Some(s) if index >= 0 => s.exists_code_point_in_proximity_at(index as usize, c),
        _ => false,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_exists_adjacent_proximity_chars(
    ptr: *const BbProximityInfoState,
    index: i32,
) -> bool {
    match unsafe { ptr.as_ref() } {
        Some(s) => s.exists_adjacent_proximity_chars(index),
        None => false,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_touch_position_correction_enabled(
    ptr: *const BbProximityInfoState,
) -> bool {
    unsafe { ptr.as_ref() }
        .map(|s| s.touch_position_correction_enabled)
        .unwrap_or(false)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_size(ptr: *const BbProximityInfoState) -> i32 {
    unsafe { ptr.as_ref() }
        .map(|s| s.sampled_input_size as i32)
        .unwrap_or(0)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_input_x(
    ptr: *const BbProximityInfoState,
    index: i32,
) -> i32 {
    unsafe { ptr.as_ref() }
        .and_then(|s| {
            if index >= 0 {
                s.sampled_input_xs.get(index as usize).copied()
            } else {
                None
            }
        })
        .unwrap_or(NOT_A_COORDINATE)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_input_y(
    ptr: *const BbProximityInfoState,
    index: i32,
) -> i32 {
    unsafe { ptr.as_ref() }
        .and_then(|s| {
            if index >= 0 {
                s.sampled_input_ys.get(index as usize).copied()
            } else {
                None
            }
        })
        .unwrap_or(NOT_A_COORDINATE)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_input_index_of_sampled_point(
    ptr: *const BbProximityInfoState,
    sampled_index: i32,
) -> i32 {
    unsafe { ptr.as_ref() }
        .and_then(|s| {
            if sampled_index >= 0 {
                s.sampled_input_indices.get(sampled_index as usize).copied()
            } else {
                None
            }
        })
        .unwrap_or(0)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_has_space_proximity(
    state_ptr: *const BbProximityInfoState,
    info_ptr: *const BbProximityInfo,
    index: i32,
) -> bool {
    let (Some(s), Some(info)) = (unsafe { state_ptr.as_ref() }, unsafe { info_ptr.as_ref() })
    else {
        return false;
    };
    if index < 0 {
        return false;
    }
    let idx = index as usize;
    let (Some(&x), Some(&y)) = (s.sampled_input_xs.get(idx), s.sampled_input_ys.get(idx)) else {
        return false;
    };
    info.has_space_proximity(x, y)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_length_cache(
    ptr: *const BbProximityInfoState,
    index: i32,
) -> i32 {
    unsafe { ptr.as_ref() }
        .and_then(|s| {
            if index >= 0 {
                s.sampled_length_cache.get(index as usize).copied()
            } else {
                None
            }
        })
        .unwrap_or(0)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_is_continuous_suggestion_possible(
    ptr: *const BbProximityInfoState,
) -> bool {
    unsafe { ptr.as_ref() }
        .map(|s| s.is_continuous_suggestion_possible)
        .unwrap_or(false)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_point_to_key_by_id_length(
    state_ptr: *const BbProximityInfoState,
    info_ptr: *const BbProximityInfo,
    input_index: i32,
    key_id: i32,
) -> f32 {
    let (Some(s), Some(info)) = (unsafe { state_ptr.as_ref() }, unsafe { info_ptr.as_ref() })
    else {
        return MAX_VALUE_FOR_WEIGHTING as f32;
    };
    s.get_point_to_key_by_id_length(info.key_count, input_index, key_id)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_point_to_key_length(
    state_ptr: *const BbProximityInfoState,
    info_ptr: *const BbProximityInfo,
    input_index: i32,
    code_point: i32,
) -> f32 {
    let (Some(s), Some(info)) = (unsafe { state_ptr.as_ref() }, unsafe { info_ptr.as_ref() })
    else {
        return MAX_VALUE_FOR_WEIGHTING as f32;
    };
    s.get_point_to_key_length(info, input_index, code_point)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_proximity_type(
    ptr: *const BbProximityInfoState,
    index: i32,
    code_point: i32,
    check_proximity_chars: bool,
    out_proximity_index: *mut i32,
) -> i32 {
    let Some(s) = (unsafe { ptr.as_ref() }) else {
        return PROX_SUBSTITUTION_CHAR;
    };
    let (ptype, pidx) = s.get_proximity_type(index, code_point, check_proximity_chars);
    if let (Some(idx), Some(out)) = (pidx, unsafe { out_proximity_index.as_mut() }) {
        *out = idx;
    }
    ptype
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_proximity_type_g(
    ptr: *const BbProximityInfoState,
    index: i32,
    code_point: i32,
) -> i32 {
    match unsafe { ptr.as_ref() } {
        Some(s) => s.get_proximity_type_g(index, code_point),
        None => PROX_UNRELATED_CHAR,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_speed_rate(
    ptr: *const BbProximityInfoState,
    index: i32,
) -> f32 {
    unsafe { ptr.as_ref() }
        .and_then(|s| {
            if index >= 0 {
                s.speed_rates.get(index as usize).copied()
            } else {
                None
            }
        })
        .unwrap_or(1.0_f32)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_beeline_speed_percentile(
    ptr: *const BbProximityInfoState,
    id: i32,
) -> i32 {
    unsafe { ptr.as_ref() }
        .and_then(|s| {
            if id >= 0 {
                s.beeline_speed_percentiles.get(id as usize).copied()
            } else {
                None
            }
        })
        .unwrap_or(MAX_PERCENTILE)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_double_letter_level(
    ptr: *const BbProximityInfoState,
    id: i32,
) -> i32 {
    let pct = bb_proximity_state_get_beeline_speed_percentile(ptr, id);
    if pct == 0 {
        DOUBLE_LETTER_STRONG
    } else if pct < MIN_DOUBLE_LETTER_BEELINE_SPEED_PERCENTILE {
        DOUBLE_LETTER_A
    } else {
        DOUBLE_LETTER_NOT
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_direction_at(
    ptr: *const BbProximityInfoState,
    index: i32,
) -> f32 {
    unsafe { ptr.as_ref() }
        .and_then(|s| {
            if index >= 0 {
                s.directions.get(index as usize).copied()
            } else {
                None
            }
        })
        .unwrap_or(0.0_f32)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_direction_between(
    ptr: *const BbProximityInfoState,
    index0: i32,
    index1: i32,
) -> f32 {
    match unsafe { ptr.as_ref() } {
        Some(s) => s.get_direction_between(index0, index1),
        None => 0.0_f32,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_most_probable_string(
    ptr: *const BbProximityInfoState,
    code_point_buf: *mut i32,
    buf_len: i32,
) -> f32 {
    let Some(s) = (unsafe { ptr.as_ref() }) else {
        return 0.0_f32;
    };
    if !code_point_buf.is_null() && buf_len > 0 {
        let n = (buf_len as usize).min(MAX_WORD_LENGTH);
        let dst = unsafe { core::slice::from_raw_parts_mut(code_point_buf, n) };
        dst.copy_from_slice(&s.most_probable_string[..n]);
    }
    s.most_probable_string_probability
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_get_probability(
    ptr: *const BbProximityInfoState,
    index: i32,
    key_index: i32,
) -> f32 {
    match unsafe { ptr.as_ref() } {
        Some(s) => s.get_probability(index, key_index),
        None => MAX_VALUE_FOR_WEIGHTING as f32,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_proximity_state_is_key_in_search_keys_after_index(
    ptr: *const BbProximityInfoState,
    index: i32,
    key_id: i32,
) -> bool {
    match unsafe { ptr.as_ref() } {
        Some(s) => s.is_key_in_search_keys_after_index(index, key_id),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_mini_qwerty() -> BbProximityInfo {
        // Simple 4-key layout: 'a' at (0,0)-(100,100), 's' at (100,0)-(200,100),
        // 'd' at (200,0)-(300,100), ' ' at (0,100)-(300,200). Grid 3x2.
        let mut prox = vec![NOT_A_CODE_POINT; 3 * 2 * MAX_PROXIMITY_CHARS_SIZE];
        // Cell (0,0): a, s
        prox[0] = b'a' as i32;
        prox[1] = b's' as i32;
        // Cell (1,0): s, a, d
        prox[MAX_PROXIMITY_CHARS_SIZE] = b's' as i32;
        prox[MAX_PROXIMITY_CHARS_SIZE + 1] = b'a' as i32;
        prox[MAX_PROXIMITY_CHARS_SIZE + 2] = b'd' as i32;
        // Cell (2,0): d, s
        prox[2 * MAX_PROXIMITY_CHARS_SIZE] = b'd' as i32;
        prox[2 * MAX_PROXIMITY_CHARS_SIZE + 1] = b's' as i32;
        // Bottom row: space
        for col in 0..3 {
            prox[(3 + col) * MAX_PROXIMITY_CHARS_SIZE] = KEYCODE_SPACE;
        }

        BbProximityInfo::new(
            300,
            200,
            3,
            2,
            100,
            100,
            &prox,
            4,
            Some(&[0, 100, 200, 0]),
            Some(&[0, 0, 0, 100]),
            Some(&[100, 100, 100, 300]),
            Some(&[100, 100, 100, 100]),
            Some(&[b'A' as i32, b's' as i32, b'd' as i32, KEYCODE_SPACE]),
            Some(&[50.0, 150.0, 250.0, 150.0]),
            Some(&[50.0, 50.0, 50.0, 150.0]),
            Some(&[40.0, 40.0, 40.0, 40.0]),
        )
    }

    #[test]
    fn proximity_info_geometry_and_key_lookup() {
        let info = make_mini_qwerty();
        assert_eq!(0, info.get_key_index_of(b'a' as i32));
        assert_eq!(0, info.get_key_index_of(b'A' as i32));
        assert_eq!(b'a' as i32, info.get_code_point_of(0));
        assert_eq!(b'A' as i32, info.get_original_code_point_of(0));
        assert_eq!(100, info.get_key_key_distance_g(0, 1));
        assert_eq!(200, info.get_key_key_distance_g(0, 2));
        assert!(info.has_space_proximity(150, 150));
        assert!(!info.has_space_proximity(50, 50));
        assert!(!info.has_space_proximity(-10, -10));
        assert!(!info.has_space_proximity(9999, 9999));

        // Distance from center of 'a' (50,50) to (50,50) is 0.0
        assert!((info.get_normalized_squared_distance_from_center_float_g(0, 50, 50, false)).abs() < 1e-6);
        // Wide spacebar center X adapts to reference_point_x
        assert_eq!(150, info.get_key_center_x_of_key_id_g(3, NOT_A_COORDINATE, false));
        assert_eq!(50, info.get_key_center_x_of_key_id_g(3, 20, false));
        assert_eq!(250, info.get_key_center_x_of_key_id_g(3, 280, false));
    }

    #[test]
    fn proximity_state_typing_and_geometric_scoring() {
        let info = make_mini_qwerty();
        let mut state = BbProximityInfoState::new();
        let en = [b'e' as i32, b'n' as i32];

        // Typing mode: "as"
        state.init_input_params(
            0,
            2.0,
            &info,
            Some(&[b'a' as i32, b's' as i32]),
            2,
            Some(&[55, 145]),
            Some(&[50, 50]),
            None,
            None,
            false,
            &en,
        );
        assert_eq!(2, state.sampled_input_size);
        assert!(state.touch_position_correction_enabled);
        assert!(state.same_as_typed(&[b'a' as i32, b's' as i32]));
        assert_eq!((PROX_MATCH_CHAR, None), state.get_proximity_type(0, b'a' as i32, true));
        assert_eq!(PROX_PROXIMITY_CHAR, state.get_proximity_type(0, b's' as i32, true).0);
        assert_eq!(
            PROX_ADDITIONAL_PROXIMITY_CHAR,
            state.get_proximity_type(0, b'e' as i32, true).0
        );
        assert_eq!(
            PROX_SUBSTITUTION_CHAR,
            state.get_proximity_type(0, b'z' as i32, true).0
        );
        assert!(state.exists_adjacent_proximity_chars(0));

        // Geometric swipe mode: drag from 'a' (50,50) through 's' (150,50) to 'd' (250,50)
        let xs = [50, 100, 150, 200, 250];
        let ys = [50, 50, 50, 50, 50];
        let ts = [0, 50, 100, 150, 200];
        state.init_input_params(
            0,
            2.0,
            &info,
            None,
            xs.len(),
            Some(&xs),
            Some(&ys),
            Some(&ts),
            None,
            true,
            &en,
        );
        assert!(state.sampled_input_size >= 2);
        assert_eq!(PROX_MATCH_CHAR, state.get_proximity_type_g(0, b'a' as i32));
        assert!(state.get_probability(0, 0) < MAX_VALUE_FOR_WEIGHTING as f32);
    }
}
