/*
 * Copyright (C) 2010 The Android Open Source Project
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

#ifndef LATINIME_CHAR_UTILS_H
#define LATINIME_CHAR_UTILS_H

#include <cstdint>
#include <vector>

#include "biancaboard_rust_ffi.h"
#include "defines.h"

namespace latinime {

class CharUtils {
 public:
    static const std::vector<int> EMPTY_STRING;

    static AK_FORCE_INLINE bool isAsciiUpper(int c) {
        return bb_char_is_ascii_upper(static_cast<int32_t>(c));
    }

    static AK_FORCE_INLINE int toLowerCase(const int c) {
        return static_cast<int>(bb_char_to_lower_case(static_cast<int32_t>(c)));
    }

    static AK_FORCE_INLINE int toBaseLowerCase(const int c) {
        return static_cast<int>(bb_char_to_base_lower_case(static_cast<int32_t>(c)));
    }

    static AK_FORCE_INLINE bool isIntentionalOmissionCodePoint(const int codePoint) {
        return bb_char_is_intentional_omission(static_cast<int32_t>(codePoint));
    }

    static AK_FORCE_INLINE int getCodePointCount(const int arraySize, const int *const codePoints) {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return static_cast<int>(bb_char_get_code_point_count(
                static_cast<int32_t>(arraySize),
                reinterpret_cast<const int32_t *>(codePoints)));
    }

    static AK_FORCE_INLINE int toBaseCodePoint(int c) {
        return static_cast<int>(bb_char_to_base_code_point(static_cast<int32_t>(c)));
    }

    static AK_FORCE_INLINE int getSpaceCount(const int *const codePointBuffer, const int length) {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return static_cast<int>(bb_char_get_space_count(
                reinterpret_cast<const int32_t *>(codePointBuffer),
                static_cast<int32_t>(length)));
    }

    static AK_FORCE_INLINE int isInUnicodeSpace(const int codePoint) {
        return bb_char_is_in_unicode_space(static_cast<int32_t>(codePoint)) ? 1 : 0;
    }

    // Returns updated code point count. Returns 0 when the code points cannot be marked as a
    // Beginning-of-Sentence.
    static AK_FORCE_INLINE int attachBeginningOfSentenceMarker(int *const codePoints,
            const int codePointCount, const int maxCodePoint) {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return static_cast<int>(bb_char_attach_bos_marker(
                reinterpret_cast<int32_t *>(codePoints),
                static_cast<int32_t>(codePointCount),
                static_cast<int32_t>(maxCodePoint)));
    }

    // Returns updated code point count.
    static AK_FORCE_INLINE int removeBeginningOfSentenceMarker(int *const codePoints,
            const int codePointCount) {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return static_cast<int>(bb_char_remove_bos_marker(
                reinterpret_cast<int32_t *>(codePoints),
                static_cast<int32_t>(codePointCount)));
    }

 private:
    DISALLOW_IMPLICIT_CONSTRUCTORS(CharUtils);

    static const int MIN_UNICODE_CODE_POINT;
    static const int MAX_UNICODE_CODE_POINT;

    static int latin_tolower(const int c);
};
} // namespace latinime
#endif // LATINIME_CHAR_UTILS_H
