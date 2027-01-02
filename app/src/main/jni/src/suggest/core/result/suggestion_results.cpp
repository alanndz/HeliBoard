/*
 * Copyright (C) 2014 The Android Open Source Project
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

#include "suggest/core/result/suggestion_results.h"

#ifndef BB_NO_JNI
#include "utils/jni_data_utils.h"
#endif

namespace latinime {

#ifndef BB_NO_JNI
void SuggestionResults::outputSuggestions(JNIEnv *env, jintArray outSuggestionCount,
        jintArray outputCodePointsArray, jintArray outScoresArray, jintArray outSpaceIndicesArray,
        jintArray outTypesArray, jintArray outAutoCommitFirstWordConfidenceArray,
        jfloatArray outWeightOfLangModelVsSpatialModel) {
    int outputIndex = 0;
    int32_t codePoints[MAX_WORD_LENGTH];
    int32_t codePointCount = 0;
    int32_t score = 0;
    int32_t kind = 0;
    int32_t spaceIndex = NOT_AN_INDEX;
    int32_t autoCommitConfidence = NOT_A_FIRST_WORD_CONFIDENCE;
    while (bb_suggestion_results_pop(mRustResults, codePoints, MAX_WORD_LENGTH, &codePointCount,
            &score, &kind, &spaceIndex, &autoCommitConfidence)) {
        const int start = outputIndex * MAX_WORD_LENGTH;
        JniDataUtils::outputCodePoints(env, outputCodePointsArray, start,
                MAX_WORD_LENGTH /* maxLength */, codePoints,
                codePointCount, true /* needsNullTermination */);
        JniDataUtils::putIntToArray(env, outScoresArray, outputIndex, score);
        JniDataUtils::putIntToArray(env, outSpaceIndicesArray, outputIndex, spaceIndex);
        JniDataUtils::putIntToArray(env, outTypesArray, outputIndex, kind);
        if (bb_suggestion_results_count(mRustResults) == 0) {
            JniDataUtils::putIntToArray(env, outAutoCommitFirstWordConfidenceArray, 0 /* index */,
                    autoCommitConfidence);
        }
        ++outputIndex;
    }
    JniDataUtils::putIntToArray(env, outSuggestionCount, 0 /* index */, outputIndex);
    JniDataUtils::putFloatToArray(env, outWeightOfLangModelVsSpatialModel, 0 /* index */,
            bb_suggestion_results_get_weight(mRustResults));
}
#endif

void SuggestionResults::addPrediction(const int *const codePoints, const int codePointCount,
        const int probability) {
    bb_suggestion_results_add_prediction(mRustResults, codePoints, codePointCount, probability);
}

void SuggestionResults::addSuggestion(const int *const codePoints, const int codePointCount,
        const int score, const int type, const int indexToPartialCommit,
        const int autocimmitFirstWordConfindence) {
    if (codePointCount <= 0 || codePointCount > MAX_WORD_LENGTH) {
        AKLOGE("Invalid word is added to the suggestion results. codePointCount: %d",
                codePointCount);
        return;
    }
    bb_suggestion_results_add(mRustResults, codePoints, codePointCount, score, type,
            indexToPartialCommit, autocimmitFirstWordConfindence);
}

void SuggestionResults::getSortedScores(int *const outScores) const {
    bb_suggestion_results_get_sorted_scores(mRustResults, outScores, mMaxSuggestionCount);
}

void SuggestionResults::dumpSuggestions() const {
    AKLOGE("weight of language model vs spatial model: %f",
            bb_suggestion_results_get_weight(mRustResults));
}

} // namespace latinime
