/*
 * Copyright (C) 2011 The Android Open Source Project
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

#define LOG_TAG "LatinIME: proximity_info.cpp"

#include "suggest/core/layout/proximity_info.h"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <vector>

#include "biancaboard_rust_ffi.h"
#include "defines.h"
#ifndef BB_NO_JNI
#include "jni.h"
#endif
#include "suggest/core/layout/geometry_utils.h"

namespace latinime {

#ifndef BB_NO_JNI
static AK_FORCE_INLINE void safeGetOrFillZeroIntArrayRegion(JNIEnv *env, jintArray jArray,
        jsize len, jint *buffer) {
    if (jArray && buffer && len > 0) {
        env->GetIntArrayRegion(jArray, 0, len, buffer);
    } else if (buffer && len > 0) {
        memset(buffer, 0, static_cast<size_t>(len) * sizeof(buffer[0]));
    }
}

static AK_FORCE_INLINE void safeGetOrFillZeroFloatArrayRegion(JNIEnv *env, jfloatArray jArray,
        jsize len, jfloat *buffer) {
    if (jArray && buffer && len > 0) {
        env->GetFloatArrayRegion(jArray, 0, len, buffer);
    } else if (buffer && len > 0) {
        memset(buffer, 0, static_cast<size_t>(len) * sizeof(buffer[0]));
    }
}

ProximityInfo::ProximityInfo(JNIEnv *env, const int keyboardWidth, const int keyboardHeight,
        const int gridWidth, const int gridHeight, const int mostCommonKeyWidth,
        const int mostCommonKeyHeight, const jintArray proximityChars, const int keyCount,
        const jintArray keyXCoordinates, const jintArray keyYCoordinates,
        const jintArray keyWidths, const jintArray keyHeights, const jintArray keyCharCodes,
        const jfloatArray sweetSpotCenterXs, const jfloatArray sweetSpotCenterYs,
        const jfloatArray sweetSpotRadii)
        : GRID_WIDTH(gridWidth), GRID_HEIGHT(gridHeight), MOST_COMMON_KEY_WIDTH(mostCommonKeyWidth),
          MOST_COMMON_KEY_WIDTH_SQUARE(mostCommonKeyWidth * mostCommonKeyWidth),
          NORMALIZED_SQUARED_MOST_COMMON_KEY_HYPOTENUSE(1.0f +
                  GeometryUtils::SQUARE_FLOAT(static_cast<float>(mostCommonKeyHeight) /
                          static_cast<float>(mostCommonKeyWidth))),
          CELL_WIDTH((keyboardWidth + gridWidth - 1) / gridWidth),
          CELL_HEIGHT((keyboardHeight + gridHeight - 1) / gridHeight),
          KEY_COUNT(std::min(keyCount, MAX_KEY_COUNT_IN_A_KEYBOARD)),
          KEYBOARD_WIDTH(keyboardWidth), KEYBOARD_HEIGHT(keyboardHeight),
          KEYBOARD_HYPOTENUSE(hypotf(KEYBOARD_WIDTH, KEYBOARD_HEIGHT)),
          HAS_TOUCH_POSITION_CORRECTION_DATA(keyCount > 0 && keyXCoordinates && keyYCoordinates
                  && keyWidths && keyHeights && keyCharCodes && sweetSpotCenterXs
                  && sweetSpotCenterYs && sweetSpotRadii),
          mRustHandle(nullptr) {
    static_assert(sizeof(jint) == sizeof(int32_t), "jint must be 32-bit");
    const jsize expectedLen = GRID_WIDTH * GRID_HEIGHT * MAX_PROXIMITY_CHARS_SIZE;
    const jsize proximityCharsLength = proximityChars ? env->GetArrayLength(proximityChars) : 0;
    std::vector<jint> proxBuf(static_cast<size_t>(std::max<jsize>(expectedLen, 0)), 0);
    if (proximityCharsLength == expectedLen) {
        safeGetOrFillZeroIntArrayRegion(env, proximityChars, proximityCharsLength, proxBuf.data());
    } else {
        AKLOGE("Invalid proximityCharsLength: %d", proximityCharsLength);
        ASSERT(false);
    }

    jint keyXs[MAX_KEY_COUNT_IN_A_KEYBOARD] = {0};
    jint keyYs[MAX_KEY_COUNT_IN_A_KEYBOARD] = {0};
    jint keyWs[MAX_KEY_COUNT_IN_A_KEYBOARD] = {0};
    jint keyHs[MAX_KEY_COUNT_IN_A_KEYBOARD] = {0};
    jint keyCps[MAX_KEY_COUNT_IN_A_KEYBOARD] = {0};
    jfloat ssXs[MAX_KEY_COUNT_IN_A_KEYBOARD] = {0.0f};
    jfloat ssYs[MAX_KEY_COUNT_IN_A_KEYBOARD] = {0.0f};
    jfloat ssRs[MAX_KEY_COUNT_IN_A_KEYBOARD] = {0.0f};

    safeGetOrFillZeroIntArrayRegion(env, keyXCoordinates, KEY_COUNT, keyXs);
    safeGetOrFillZeroIntArrayRegion(env, keyYCoordinates, KEY_COUNT, keyYs);
    safeGetOrFillZeroIntArrayRegion(env, keyWidths, KEY_COUNT, keyWs);
    safeGetOrFillZeroIntArrayRegion(env, keyHeights, KEY_COUNT, keyHs);
    safeGetOrFillZeroIntArrayRegion(env, keyCharCodes, KEY_COUNT, keyCps);
    safeGetOrFillZeroFloatArrayRegion(env, sweetSpotCenterXs, KEY_COUNT, ssXs);
    safeGetOrFillZeroFloatArrayRegion(env, sweetSpotCenterYs, KEY_COUNT, ssYs);
    safeGetOrFillZeroFloatArrayRegion(env, sweetSpotRadii, KEY_COUNT, ssRs);

    mRustHandle = bb_proximity_info_create(
            static_cast<int32_t>(keyboardWidth), static_cast<int32_t>(keyboardHeight),
            static_cast<int32_t>(gridWidth), static_cast<int32_t>(gridHeight),
            static_cast<int32_t>(mostCommonKeyWidth), static_cast<int32_t>(mostCommonKeyHeight),
            reinterpret_cast<const int32_t *>(proxBuf.data()), static_cast<int32_t>(proxBuf.size()),
            static_cast<int32_t>(KEY_COUNT),
            keyXCoordinates ? reinterpret_cast<const int32_t *>(keyXs) : nullptr,
            keyYCoordinates ? reinterpret_cast<const int32_t *>(keyYs) : nullptr,
            keyWidths ? reinterpret_cast<const int32_t *>(keyWs) : nullptr,
            keyHeights ? reinterpret_cast<const int32_t *>(keyHs) : nullptr,
            keyCharCodes ? reinterpret_cast<const int32_t *>(keyCps) : nullptr,
            sweetSpotCenterXs ? ssXs : nullptr,
            sweetSpotCenterYs ? ssYs : nullptr,
            sweetSpotRadii ? ssRs : nullptr);
}
#endif

ProximityInfo::ProximityInfo(const int keyboardWidth, const int keyboardHeight,
        const int gridWidth, const int gridHeight, const int mostCommonKeyWidth,
        const int mostCommonKeyHeight, const int *proximityChars, const int proximityCharsLength,
        const int keyCount, const int *keyXCoordinates, const int *keyYCoordinates,
        const int *keyWidths, const int *keyHeights, const int *keyCharCodes,
        const float *sweetSpotCenterXs, const float *sweetSpotCenterYs,
        const float *sweetSpotRadii)
        : GRID_WIDTH(gridWidth), GRID_HEIGHT(gridHeight), MOST_COMMON_KEY_WIDTH(mostCommonKeyWidth),
          MOST_COMMON_KEY_WIDTH_SQUARE(mostCommonKeyWidth * mostCommonKeyWidth),
          NORMALIZED_SQUARED_MOST_COMMON_KEY_HYPOTENUSE(1.0f +
                  GeometryUtils::SQUARE_FLOAT(static_cast<float>(mostCommonKeyHeight) /
                          static_cast<float>(mostCommonKeyWidth))),
          CELL_WIDTH((keyboardWidth + gridWidth - 1) / gridWidth),
          CELL_HEIGHT((keyboardHeight + gridHeight - 1) / gridHeight),
          KEY_COUNT(std::min(keyCount, MAX_KEY_COUNT_IN_A_KEYBOARD)),
          KEYBOARD_WIDTH(keyboardWidth), KEYBOARD_HEIGHT(keyboardHeight),
          KEYBOARD_HYPOTENUSE(hypotf(KEYBOARD_WIDTH, KEYBOARD_HEIGHT)),
          HAS_TOUCH_POSITION_CORRECTION_DATA(keyCount > 0 && keyXCoordinates && keyYCoordinates
                  && keyWidths && keyHeights && keyCharCodes && sweetSpotCenterXs
                  && sweetSpotCenterYs && sweetSpotRadii),
          mRustHandle(nullptr) {
    static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
    mRustHandle = bb_proximity_info_create(
            static_cast<int32_t>(keyboardWidth), static_cast<int32_t>(keyboardHeight),
            static_cast<int32_t>(gridWidth), static_cast<int32_t>(gridHeight),
            static_cast<int32_t>(mostCommonKeyWidth), static_cast<int32_t>(mostCommonKeyHeight),
            reinterpret_cast<const int32_t *>(proximityChars),
            static_cast<int32_t>(proximityCharsLength),
            static_cast<int32_t>(KEY_COUNT),
            reinterpret_cast<const int32_t *>(keyXCoordinates),
            reinterpret_cast<const int32_t *>(keyYCoordinates),
            reinterpret_cast<const int32_t *>(keyWidths),
            reinterpret_cast<const int32_t *>(keyHeights),
            reinterpret_cast<const int32_t *>(keyCharCodes),
            sweetSpotCenterXs, sweetSpotCenterYs, sweetSpotRadii);
}

ProximityInfo::~ProximityInfo() {
    bb_proximity_info_destroy(mRustHandle);
    mRustHandle = nullptr;
}

bool ProximityInfo::hasSpaceProximity(const int x, const int y) const {
    return bb_proximity_info_has_space_proximity(
            mRustHandle, static_cast<int32_t>(x), static_cast<int32_t>(y));
}

float ProximityInfo::getNormalizedSquaredDistanceFromCenterFloatG(
        const int keyId, const int x, const int y, const bool isGeometric) const {
    return bb_proximity_info_get_normalized_sq_dist_g(mRustHandle, static_cast<int32_t>(keyId),
            static_cast<int32_t>(x), static_cast<int32_t>(y), isGeometric);
}

int ProximityInfo::getCodePointOf(const int keyIndex) const {
    return static_cast<int>(
            bb_proximity_info_get_code_point_of(mRustHandle, static_cast<int32_t>(keyIndex)));
}

int ProximityInfo::getOriginalCodePointOf(const int keyIndex) const {
    return static_cast<int>(bb_proximity_info_get_original_code_point_of(
            mRustHandle, static_cast<int32_t>(keyIndex)));
}

int ProximityInfo::getKeyCenterXOfKeyIdG(
        const int keyId, const int referencePointX, const bool isGeometric) const {
    return static_cast<int>(bb_proximity_info_get_key_center_x_g(
            mRustHandle, static_cast<int32_t>(keyId),
            static_cast<int32_t>(referencePointX), isGeometric));
}

int ProximityInfo::getKeyCenterYOfKeyIdG(
        const int keyId, const int referencePointY, const bool isGeometric) const {
    return static_cast<int>(bb_proximity_info_get_key_center_y_g(
            mRustHandle, static_cast<int32_t>(keyId),
            static_cast<int32_t>(referencePointY), isGeometric));
}

int ProximityInfo::getKeyKeyDistanceG(const int keyId0, const int keyId1) const {
    return static_cast<int>(bb_proximity_info_get_key_key_distance_g(
            mRustHandle, static_cast<int32_t>(keyId0), static_cast<int32_t>(keyId1)));
}
} // namespace latinime
