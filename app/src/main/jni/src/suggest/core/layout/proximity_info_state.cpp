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

#define LOG_TAG "LatinIME: proximity_info_state.cpp"

#include "suggest/core/layout/proximity_info_state.h"

#include "biancaboard_rust_ffi.h"
#include "defines.h"
#include "suggest/core/layout/proximity_info.h"

namespace latinime {

int ProximityInfoState::getPrimaryOriginalCodePointAt(const int index) const {
    if (!mProximityInfo) {
        return NOT_A_CODE_POINT;
    }
    return static_cast<int>(bb_proximity_state_get_primary_original_code_point_at(
            mRustHandle, mProximityInfo->rustHandle(), static_cast<int32_t>(index)));
}

void ProximityInfoState::initInputParams(const int pointerId, const float maxPointToKeyLength,
        const ProximityInfo *proximityInfo, const int *const inputCodes, const int inputSize,
        const int *const xCoordinates, const int *const yCoordinates, const int *const times,
        const int *const pointerIds, const bool isGeometric, const std::vector<int> *locale) {
    static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
    mProximityInfo = proximityInfo;
    if (!proximityInfo) {
        return;
    }
    const int32_t *locPtr = (locale && !locale->empty())
            ? reinterpret_cast<const int32_t *>(locale->data()) : nullptr;
    const int32_t locLen = locale ? static_cast<int32_t>(locale->size()) : 0;
    bb_proximity_state_init_input_params(
            mRustHandle,
            static_cast<int32_t>(pointerId),
            maxPointToKeyLength,
            proximityInfo->rustHandle(),
            reinterpret_cast<const int32_t *>(inputCodes),
            static_cast<int32_t>(inputSize),
            reinterpret_cast<const int32_t *>(xCoordinates),
            reinterpret_cast<const int32_t *>(yCoordinates),
            reinterpret_cast<const int32_t *>(times),
            reinterpret_cast<const int32_t *>(pointerIds),
            isGeometric,
            locPtr,
            locLen);
}

float ProximityInfoState::getPointToKeyLength(
        const int inputIndex, const int codePoint) const {
    if (!mProximityInfo) {
        return static_cast<float>(MAX_VALUE_FOR_WEIGHTING);
    }
    return bb_proximity_state_get_point_to_key_length(
            mRustHandle, mProximityInfo->rustHandle(),
            static_cast<int32_t>(inputIndex), static_cast<int32_t>(codePoint));
}

float ProximityInfoState::getPointToKeyByIdLength(
        const int inputIndex, const int keyId) const {
    if (!mProximityInfo) {
        return static_cast<float>(MAX_VALUE_FOR_WEIGHTING);
    }
    return bb_proximity_state_get_point_to_key_by_id_length(
            mRustHandle, mProximityInfo->rustHandle(),
            static_cast<int32_t>(inputIndex), static_cast<int32_t>(keyId));
}

ProximityType ProximityInfoState::getProximityType(const int index, const int codePoint,
        const bool checkProximityChars, int *proximityIndex) const {
    static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
    return static_cast<ProximityType>(bb_proximity_state_get_proximity_type(
            mRustHandle, static_cast<int32_t>(index), static_cast<int32_t>(codePoint),
            checkProximityChars, reinterpret_cast<int32_t *>(proximityIndex)));
}

ProximityType ProximityInfoState::getProximityTypeG(const int index, const int codePoint) const {
    return static_cast<ProximityType>(bb_proximity_state_get_proximity_type_g(
            mRustHandle, static_cast<int32_t>(index), static_cast<int32_t>(codePoint)));
}

bool ProximityInfoState::isKeyInSerchKeysAfterIndex(const int index, const int keyId) const {
    return bb_proximity_state_is_key_in_search_keys_after_index(
            mRustHandle, static_cast<int32_t>(index), static_cast<int32_t>(keyId));
}

float ProximityInfoState::getDirection(const int index0, const int index1) const {
    return bb_proximity_state_get_direction_between(
            mRustHandle, static_cast<int32_t>(index0), static_cast<int32_t>(index1));
}

float ProximityInfoState::getMostProbableString(int *const codePointBuf) const {
    static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
    return bb_proximity_state_get_most_probable_string(
            mRustHandle, reinterpret_cast<int32_t *>(codePointBuf),
            static_cast<int32_t>(MAX_WORD_LENGTH));
}

bool ProximityInfoState::hasSpaceProximity(const int index) const {
    if (!mProximityInfo) {
        return false;
    }
    return bb_proximity_state_has_space_proximity(
            mRustHandle, mProximityInfo->rustHandle(), static_cast<int32_t>(index));
}

float ProximityInfoState::getProbability(const int index, const int keyIndex) const {
    return bb_proximity_state_get_probability(
            mRustHandle, static_cast<int32_t>(index), static_cast<int32_t>(keyIndex));
}
} // namespace latinime
