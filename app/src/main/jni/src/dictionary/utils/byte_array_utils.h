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

#ifndef LATINIME_BYTE_ARRAY_UTILS_H
#define LATINIME_BYTE_ARRAY_UTILS_H

#include <cstdint>

#include "biancaboard_rust_ffi.h"
#include "defines.h"

namespace latinime {

/**
 * Utility methods for reading/writing big-endian integers and UTF-32 code points,
 * delegated to panic-free Rust implementations in rust/biancaboard-core/src/dict_utils.rs.
 */
class ByteArrayUtils {
 public:
    static AK_FORCE_INLINE void writeUintAndAdvancePosition(uint8_t *const buffer,
            const uint32_t data, const int size, int *const pos) {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        bb_byte_write_uint_and_advance(buffer, data, static_cast<int32_t>(size),
                reinterpret_cast<int32_t *>(pos));
    }

    static AK_FORCE_INLINE uint32_t readUint32(const uint8_t *const buffer, const int pos) {
        return bb_byte_read_uint(buffer, 4, static_cast<int32_t>(pos));
    }

    static AK_FORCE_INLINE uint32_t readUint24(const uint8_t *const buffer, const int pos) {
        return bb_byte_read_uint(buffer, 3, static_cast<int32_t>(pos));
    }

    static AK_FORCE_INLINE uint16_t readUint16(const uint8_t *const buffer, const int pos) {
        return static_cast<uint16_t>(bb_byte_read_uint(buffer, 2, static_cast<int32_t>(pos)));
    }

    static AK_FORCE_INLINE uint8_t readUint8(const uint8_t *const buffer, const int pos) {
        return static_cast<uint8_t>(bb_byte_read_uint(buffer, 1, static_cast<int32_t>(pos)));
    }

    static AK_FORCE_INLINE uint32_t readUint32AndAdvancePosition(
            const uint8_t *const buffer, int *const pos) {
        const uint32_t value = readUint32(buffer, *pos);
        *pos += 4;
        return value;
    }

    static AK_FORCE_INLINE int readSint24AndAdvancePosition(
            const uint8_t *const buffer, int *const pos) {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return static_cast<int>(bb_byte_read_sint24_and_advance(
                buffer, reinterpret_cast<int32_t *>(pos)));
    }

    static AK_FORCE_INLINE uint32_t readUint24AndAdvancePosition(
            const uint8_t *const buffer, int *const pos) {
        const uint32_t value = readUint24(buffer, *pos);
        *pos += 3;
        return value;
    }

    static AK_FORCE_INLINE uint16_t readUint16AndAdvancePosition(
            const uint8_t *const buffer, int *const pos) {
        const uint16_t value = readUint16(buffer, *pos);
        *pos += 2;
        return value;
    }

    static AK_FORCE_INLINE uint8_t readUint8AndAdvancePosition(
            const uint8_t *const buffer, int *const pos) {
        const uint8_t value = readUint8(buffer, *pos);
        *pos += 1;
        return value;
    }

    static AK_FORCE_INLINE uint32_t readUint(const uint8_t *const buffer,
            const int size, const int pos) {
        return bb_byte_read_uint(buffer, static_cast<int32_t>(size), static_cast<int32_t>(pos));
    }

    static AK_FORCE_INLINE int readCodePoint(const uint8_t *const buffer, const int pos) {
        int p = pos;
        return readCodePointAndAdvancePosition(buffer, nullptr /* codePointTable */, &p);
    }

    static AK_FORCE_INLINE int readCodePointAndAdvancePosition(
            const uint8_t *const buffer, const int *const codePointTable, int *const pos) {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return static_cast<int>(bb_byte_read_code_point_and_advance(
                buffer,
                reinterpret_cast<const int32_t *>(codePointTable),
                reinterpret_cast<int32_t *>(pos)));
    }

    static int readStringAndAdvancePosition(const uint8_t *const buffer,
            const int maxLength, const int *const codePointTable, int *const outBuffer,
            int *const pos) {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return static_cast<int>(bb_byte_read_string_and_advance(
                buffer,
                static_cast<int32_t>(maxLength),
                reinterpret_cast<const int32_t *>(codePointTable),
                reinterpret_cast<int32_t *>(outBuffer),
                reinterpret_cast<int32_t *>(pos)));
    }

    static int advancePositionToBehindString(
            const uint8_t *const buffer, const int maxLength, int *const pos) {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return static_cast<int>(bb_byte_advance_behind_string(
                buffer,
                static_cast<int32_t>(maxLength),
                reinterpret_cast<int32_t *>(pos)));
    }

    static void writeCodePointsAndAdvancePosition(uint8_t *const buffer,
            const int *const codePoints, const int codePointCount, const bool writesTerminator,
            int *const pos) {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        bb_byte_write_code_points_and_advance(
                buffer,
                reinterpret_cast<const int32_t *>(codePoints),
                static_cast<int32_t>(codePointCount),
                writesTerminator,
                reinterpret_cast<int32_t *>(pos));
    }

    static int calculateRequiredByteCountToStoreCodePoints(const int *const codePoints,
            const int codePointCount, const bool writesTerminator) {
        static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
        return static_cast<int>(bb_byte_calculate_required_bytes_for_code_points(
                reinterpret_cast<const int32_t *>(codePoints),
                static_cast<int32_t>(codePointCount),
                writesTerminator));
    }

 private:
    DISALLOW_IMPLICIT_CONSTRUCTORS(ByteArrayUtils);

    static const uint8_t MINIMUM_ONE_BYTE_CHARACTER_VALUE;
    static const uint8_t MAXIMUM_ONE_BYTE_CHARACTER_VALUE;
    static const uint8_t CHARACTER_ARRAY_TERMINATOR;
};
} // namespace latinime
#endif /* LATINIME_BYTE_ARRAY_UTILS_H */
