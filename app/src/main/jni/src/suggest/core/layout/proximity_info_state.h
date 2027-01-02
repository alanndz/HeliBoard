/*
 * Copyright (C) 2012 The Android Open Source Project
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

#ifndef LATINIME_PROXIMITY_INFO_STATE_H
#define LATINIME_PROXIMITY_INFO_STATE_H

#include <vector>

#include "biancaboard_rust_ffi.h"
#include "defines.h"
#include "suggest/core/layout/proximity_info_params.h"

namespace latinime {

class ProximityInfo;

class ProximityInfoState {
 public:
    void initInputParams(const int pointerId, const float maxPointToKeyLength,
            const ProximityInfo *proximityInfo, const int *const inputCodes,
            const int inputSize, const int *xCoordinates, const int *yCoordinates,
            const int *const times, const int *const pointerIds, const bool isGeometric,
            const std::vector<int> *locale);

    AK_FORCE_INLINE ProximityInfoState()
            : mProximityInfo(nullptr), mRustHandle(bb_proximity_state_create()) {}

    AK_FORCE_INLINE ~ProximityInfoState() {
        bb_proximity_state_destroy(mRustHandle);
        mRustHandle = nullptr;
    }

    const BbProximityInfoState *rustHandle() const { return mRustHandle; }

    inline int getPrimaryCodePointAt(const int index) const {
        return static_cast<int>(bb_proximity_state_get_primary_code_point_at(
                mRustHandle, static_cast<int32_t>(index)));
    }

    int getPrimaryOriginalCodePointAt(const int index) const;

    inline bool sameAsTyped(const int *word, int length) const {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return bb_proximity_state_same_as_typed(
                mRustHandle, reinterpret_cast<const int32_t *>(word),
                static_cast<int32_t>(length));
    }

    AK_FORCE_INLINE bool existsCodePointInProximityAt(const int index, const int c) const {
        return bb_proximity_state_exists_code_point_in_proximity_at(
                mRustHandle, static_cast<int32_t>(index), static_cast<int32_t>(c));
    }

    AK_FORCE_INLINE bool existsAdjacentProximityChars(const int index) const {
        return bb_proximity_state_exists_adjacent_proximity_chars(
                mRustHandle, static_cast<int32_t>(index));
    }

    inline bool touchPositionCorrectionEnabled() const {
        return bb_proximity_state_touch_position_correction_enabled(mRustHandle);
    }

    bool isUsed() const {
        return size() > 0;
    }

    int size() const {
        return static_cast<int>(bb_proximity_state_size(mRustHandle));
    }

    int getInputX(const int index) const {
        return static_cast<int>(
                bb_proximity_state_get_input_x(mRustHandle, static_cast<int32_t>(index)));
    }

    int getInputY(const int index) const {
        return static_cast<int>(
                bb_proximity_state_get_input_y(mRustHandle, static_cast<int32_t>(index)));
    }

    int getInputIndexOfSampledPoint(const int sampledIndex) const {
        return static_cast<int>(bb_proximity_state_get_input_index_of_sampled_point(
                mRustHandle, static_cast<int32_t>(sampledIndex)));
    }

    bool hasSpaceProximity(const int index) const;

    int getLengthCache(const int index) const {
        return static_cast<int>(
                bb_proximity_state_get_length_cache(mRustHandle, static_cast<int32_t>(index)));
    }

    bool isContinuousSuggestionPossible() const {
        return bb_proximity_state_is_continuous_suggestion_possible(mRustHandle);
    }

    float getPointToKeyByIdLength(const int inputIndex, const int keyId) const;
    float getPointToKeyLength(const int inputIndex, const int codePoint) const;

    ProximityType getProximityType(const int index, const int codePoint,
            const bool checkProximityChars, int *proximityIndex = 0) const;

    ProximityType getProximityTypeG(const int index, const int codePoint) const;

    float getSpeedRate(const int index) const {
        return bb_proximity_state_get_speed_rate(mRustHandle, static_cast<int32_t>(index));
    }

    AK_FORCE_INLINE int getBeelineSpeedPercentile(const int id) const {
        return static_cast<int>(bb_proximity_state_get_beeline_speed_percentile(
                mRustHandle, static_cast<int32_t>(id)));
    }

    AK_FORCE_INLINE DoubleLetterLevel getDoubleLetterLevel(const int id) const {
        return static_cast<DoubleLetterLevel>(bb_proximity_state_get_double_letter_level(
                mRustHandle, static_cast<int32_t>(id)));
    }

    float getDirection(const int index) const {
        return bb_proximity_state_get_direction_at(mRustHandle, static_cast<int32_t>(index));
    }

    float getDirection(const int x, const int y) const;

    float getMostProbableString(int *const codePointBuf) const;

    float getProbability(const int index, const int charCode) const;

    bool isKeyInSerchKeysAfterIndex(const int index, const int keyId) const;

 private:
    DISALLOW_COPY_AND_ASSIGN(ProximityInfoState);

    const ProximityInfo *mProximityInfo;
    BbProximityInfoState *mRustHandle;
};
} // namespace latinime
#endif // LATINIME_PROXIMITY_INFO_STATE_H
