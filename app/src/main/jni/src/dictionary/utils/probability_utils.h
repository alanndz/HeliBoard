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

#ifndef LATINIME_PROBABILITY_UTILS_H
#define LATINIME_PROBABILITY_UTILS_H

#include "biancaboard_rust_ffi.h"
#include "defines.h"

namespace latinime {

class ProbabilityUtils {
 public:
    static AK_FORCE_INLINE int backoff(const int unigramProbability) {
        return static_cast<int>(bb_probability_backoff(static_cast<int32_t>(unigramProbability)));
    }

    static AK_FORCE_INLINE int computeProbabilityForBigram(
            const int unigramProbability, const int bigramProbability) {
        return static_cast<int>(bb_probability_compute_for_bigram(
                static_cast<int32_t>(unigramProbability),
                static_cast<int32_t>(bigramProbability)));
    }

    // Encode probability using the same way as we are doing for main dictionaries.
    static AK_FORCE_INLINE int encodeRawProbability(const float rawProbability) {
        return static_cast<int>(bb_probability_encode_raw(rawProbability));
    }

 private:
    DISALLOW_IMPLICIT_CONSTRUCTORS(ProbabilityUtils);

    static const float PROBABILITY_ENCODING_SCALER;
};
}
#endif /* LATINIME_PROBABILITY_UTILS_H */
