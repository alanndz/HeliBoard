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

#ifndef LATINIME_BLOOM_FILTER_H
#define LATINIME_BLOOM_FILTER_H

#include <cstring>

#include "biancaboard_rust_ffi.h"
#include "defines.h"

namespace latinime {

class BloomFilter {
 public:
    BloomFilter() : mFilter() {
        std::memset(&mFilter, 0, sizeof(mFilter));
    }

    AK_FORCE_INLINE void setInFilter(const int position) {
        bb_bloom_filter_set(&mFilter, static_cast<int32_t>(position));
    }

    AK_FORCE_INLINE bool isInFilter(const int position) const {
        return bb_bloom_filter_is_in(&mFilter, static_cast<int32_t>(position));
    }

 private:
    DISALLOW_ASSIGNMENT_OPERATOR(BloomFilter);

    BbBloomFilter mFilter;
};
} // namespace latinime
#endif // LATINIME_BLOOM_FILTER_H
