/*
 * Copyright (C) 2013, The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#include "dictionary/utils/forgetting_curve_utils.h"

#include "biancaboard_rust_ffi.h"
#include "dictionary/header/header_policy.h"
#include "utils/time_keeper.h"

namespace latinime {

const int ForgettingCurveUtils::MULTIPLIER_TWO_IN_PROBABILITY_SCALE = 8;
const int ForgettingCurveUtils::DECAY_INTERVAL_SECONDS = 2 * 60 * 60;

const int ForgettingCurveUtils::MAX_LEVEL = 15;
const int ForgettingCurveUtils::MIN_VISIBLE_LEVEL = 2;
const int ForgettingCurveUtils::MAX_ELAPSED_TIME_STEP_COUNT = 31;
const int ForgettingCurveUtils::DISCARD_LEVEL_ZERO_ENTRY_TIME_STEP_COUNT_THRESHOLD = 30;
const int ForgettingCurveUtils::OCCURRENCES_TO_RAISE_THE_LEVEL = 1;
const int ForgettingCurveUtils::DURATION_TO_LOWER_THE_LEVEL_IN_SECONDS = 15 * 24 * 60 * 60;

const float ForgettingCurveUtils::ENTRY_COUNT_HARD_LIMIT_WEIGHT = 1.2f;

namespace {
inline BbHistoricalInfo toBbHistoricalInfo(const HistoricalInfo *const info) {
    if (!info) {
        return BbHistoricalInfo{NOT_A_TIMESTAMP, 0, 0};
    }
    return BbHistoricalInfo{
            static_cast<int32_t>(info->getTimestamp()),
            static_cast<int32_t>(info->getLevel()),
            static_cast<int32_t>(info->getCount())};
}

inline HistoricalInfo fromBbHistoricalInfo(const BbHistoricalInfo info) {
    return HistoricalInfo(
            static_cast<int>(info.timestamp),
            static_cast<int>(info.level),
            static_cast<int>(info.count));
}
} // namespace

/* static */ const HistoricalInfo ForgettingCurveUtils::createUpdatedHistoricalInfo(
        const HistoricalInfo *const originalHistoricalInfo, const int newProbability,
        const HistoricalInfo *const newHistoricalInfo, const HeaderPolicy *const /* headerPolicy */) {
    const BbHistoricalInfo updated = bb_forgetting_curve_create_updated_historical_info(
            toBbHistoricalInfo(originalHistoricalInfo),
            static_cast<int32_t>(newProbability),
            toBbHistoricalInfo(newHistoricalInfo));
    return fromBbHistoricalInfo(updated);
}

/* static */ int ForgettingCurveUtils::decodeProbability(
        const HistoricalInfo *const historicalInfo, const HeaderPolicy *const headerPolicy) {
    if (!headerPolicy) {
        return NOT_A_PROBABILITY;
    }
    return static_cast<int>(bb_forgetting_curve_decode_probability(
            toBbHistoricalInfo(historicalInfo),
            static_cast<int32_t>(headerPolicy->getForgettingCurveProbabilityValuesTableId()),
            static_cast<int32_t>(TimeKeeper::peekCurrentTime())));
}

/* static */ bool ForgettingCurveUtils::needsToKeep(const HistoricalInfo *const historicalInfo,
        const HeaderPolicy *const /* headerPolicy */) {
    return bb_forgetting_curve_needs_to_keep(
            toBbHistoricalInfo(historicalInfo),
            static_cast<int32_t>(TimeKeeper::peekCurrentTime()));
}

/* static */ const HistoricalInfo ForgettingCurveUtils::createHistoricalInfoToSave(
        const HistoricalInfo *const originalHistoricalInfo,
        const HeaderPolicy *const /* headerPolicy */) {
    const BbHistoricalInfo toSave = bb_forgetting_curve_create_historical_info_to_save(
            toBbHistoricalInfo(originalHistoricalInfo),
            static_cast<int32_t>(TimeKeeper::peekCurrentTime()));
    return fromBbHistoricalInfo(toSave);
}

/* static */ bool ForgettingCurveUtils::needsToDecay(const bool mindsBlockByDecay,
        const EntryCounts &entryCounts, const HeaderPolicy *const headerPolicy) {
    if (!headerPolicy) {
        return false;
    }
    static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
    const EntryCounts maxNgramCounts = headerPolicy->getMaxNgramCounts();
    const auto &ec = entryCounts.getCountArray();
    const auto &mc = maxNgramCounts.getCountArray();
    return bb_forgetting_curve_needs_to_decay(
            mindsBlockByDecay,
            reinterpret_cast<const int32_t *>(ec.data()),
            reinterpret_cast<const int32_t *>(mc.data()),
            static_cast<int32_t>(ec.size()),
            static_cast<int32_t>(headerPolicy->getLastDecayedTime()),
            static_cast<int32_t>(TimeKeeper::peekCurrentTime()));
}

/* static */ int ForgettingCurveUtils::backoff(const int unigramProbability) {
    return unigramProbability;
}

} // namespace latinime
