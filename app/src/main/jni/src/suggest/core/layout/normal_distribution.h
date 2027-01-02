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

#ifndef LATINIME_NORMAL_DISTRIBUTION_H
#define LATINIME_NORMAL_DISTRIBUTION_H

#include "biancaboard_rust_ffi.h"
#include "defines.h"

namespace latinime {

// Normal distribution N(u, sigma^2).
class NormalDistribution {
 public:
    NormalDistribution(const float u, const float sigma) : mU(u), mSigma(sigma) {}

    float getProbabilityDensity(const float x) const {
        return bb_normal_dist_1d_pdf(mU, mSigma, x);
    }

 private:
    DISALLOW_IMPLICIT_CONSTRUCTORS(NormalDistribution);

    const float mU;
    const float mSigma;
};
} // namespace latinime
#endif // LATINIME_NORMAL_DISTRIBUTION_H
