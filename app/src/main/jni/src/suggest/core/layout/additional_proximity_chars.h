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

#ifndef LATINIME_ADDITIONAL_PROXIMITY_CHARS_H
#define LATINIME_ADDITIONAL_PROXIMITY_CHARS_H

#include <vector>

#include "biancaboard_rust_ffi.h"
#include "defines.h"

namespace latinime {

class AdditionalProximityChars {
 private:
    DISALLOW_IMPLICIT_CONSTRUCTORS(AdditionalProximityChars);

 public:
    static int getAdditionalCharsSize(const std::vector<int> *locale, const int c) {
        if (!locale || locale->empty()) {
            return 0;
        }
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return static_cast<int>(bb_additional_proximity_chars_size(
                reinterpret_cast<const int32_t *>(locale->data()),
                static_cast<int32_t>(locale->size()), static_cast<int32_t>(c)));
    }

    static const int *getAdditionalChars(const std::vector<int> *locale, const int c) {
        if (!locale || locale->empty()) {
            return nullptr;
        }
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return reinterpret_cast<const int *>(bb_additional_proximity_chars_ptr(
                reinterpret_cast<const int32_t *>(locale->data()),
                static_cast<int32_t>(locale->size()), static_cast<int32_t>(c)));
    }
};
} // namespace latinime
#endif // LATINIME_ADDITIONAL_PROXIMITY_CHARS_H
