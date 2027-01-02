/*
 * Copyright (C) 2013 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#include "utils/autocorrection_threshold_utils.h"

#include "biancaboard_rust_ffi.h"
#include "defines.h"

namespace latinime {

const int AutocorrectionThresholdUtils::MAX_INITIAL_SCORE = 255;
const int AutocorrectionThresholdUtils::TYPED_LETTER_MULTIPLIER = 2;
const int AutocorrectionThresholdUtils::FULL_WORD_MULTIPLIER = 2;

/* static */ int AutocorrectionThresholdUtils::editDistance(const int *before,
        const int beforeLength, const int *after, const int afterLength) {
    static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
    return static_cast<int>(bb_autocorrection_edit_distance(
            reinterpret_cast<const int32_t *>(before), static_cast<int32_t>(beforeLength),
            reinterpret_cast<const int32_t *>(after), static_cast<int32_t>(afterLength)));
}

/* static */ float AutocorrectionThresholdUtils::calcNormalizedScore(const int *before,
        const int beforeLength, const int *after, const int afterLength, const int score) {
    static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
    return bb_autocorrection_calc_normalized_score(
            reinterpret_cast<const int32_t *>(before), static_cast<int32_t>(beforeLength),
            reinterpret_cast<const int32_t *>(after), static_cast<int32_t>(afterLength),
            static_cast<int32_t>(score));
}

} // namespace latinime
