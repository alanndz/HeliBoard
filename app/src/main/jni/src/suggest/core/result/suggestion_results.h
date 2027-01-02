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

#ifndef LATINIME_SUGGESTION_RESULTS_H
#define LATINIME_SUGGESTION_RESULTS_H

#include <queue>
#include <vector>

#include "biancaboard_rust_ffi.h"
#include "defines.h"
#ifndef BB_NO_JNI
#include "jni.h"
#endif
#include "suggest/core/result/suggested_word.h"

namespace latinime {

class SuggestionResults {
 public:
    explicit SuggestionResults(const int maxSuggestionCount)
            : mMaxSuggestionCount(maxSuggestionCount),
              mRustResults(bb_suggestion_results_create(maxSuggestionCount)) {}

    ~SuggestionResults() {
        bb_suggestion_results_destroy(mRustResults);
    }

#ifndef BB_NO_JNI
    // Returns suggestion count.
    void outputSuggestions(JNIEnv *env, jintArray outSuggestionCount, jintArray outCodePointsArray,
            jintArray outScoresArray, jintArray outSpaceIndicesArray, jintArray outTypesArray,
            jintArray outAutoCommitFirstWordConfidenceArray,
            jfloatArray outWeightOfLangModelVsSpatialModel);
#endif
    void addPrediction(const int *const codePoints, const int codePointCount, const int score);
    void addSuggestion(const int *const codePoints, const int codePointCount,
            const int score, const int type, const int indexToPartialCommit,
            const int autocimmitFirstWordConfindence);
    void getSortedScores(int *const outScores) const;
    void dumpSuggestions() const;

    void setWeightOfLangModelVsSpatialModel(const float weightOfLangModelVsSpatialModel) {
        bb_suggestion_results_set_weight(mRustResults, weightOfLangModelVsSpatialModel);
    }

    float getWeightOfLangModelVsSpatialModel() const {
        return bb_suggestion_results_get_weight(mRustResults);
    }

    int getSuggestionCount() const {
        return bb_suggestion_results_count(mRustResults);
    }

    int getMaxSuggestionCount() const {
        return mMaxSuggestionCount;
    }

    void replaceRustResults(BbSuggestionResults *const newResults) {
        if (newResults && newResults != mRustResults) {
            bb_suggestion_results_destroy(mRustResults);
            mRustResults = newResults;
        }
    }

    bool popSuggestion(int *const outCodePoints, const int maxCodePoints,
            int *const outCodePointCount, int *const outScore, int *const outType,
            int *const outSpaceIndex, int *const outAutoCommitConfidence) {
        return bb_suggestion_results_pop(mRustResults, outCodePoints, maxCodePoints,
                outCodePointCount, outScore, outType, outSpaceIndex, outAutoCommitConfidence);
    }

 private:
    DISALLOW_IMPLICIT_CONSTRUCTORS(SuggestionResults);

    const int mMaxSuggestionCount;
    BbSuggestionResults *mRustResults;
};
} // namespace latinime
#endif // LATINIME_SUGGESTION_RESULTS_H
