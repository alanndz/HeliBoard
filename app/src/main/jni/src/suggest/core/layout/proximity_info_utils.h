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

#ifndef LATINIME_PROXIMITY_INFO_UTILS_H
#define LATINIME_PROXIMITY_INFO_UTILS_H

#include "biancaboard_rust_ffi.h"
#include "defines.h"

namespace latinime {
class ProximityInfoUtils {
 public:
    static AK_FORCE_INLINE int getStartIndexFromCoordinates(const int x, const int y,
            const int cellHeight, const int cellWidth, const int gridWidth) {
        if (cellHeight <= 0 || cellWidth <= 0) {
            return -1;
        }
        return ((y / cellHeight) * gridWidth + (x / cellWidth)) * MAX_PROXIMITY_CHARS_SIZE;
    }

    static inline float getSquaredDistanceFloat(const float x1, const float y1, const float x2,
            const float y2) {
        return bb_geom_squared_distance_float(x1, y1, x2, y2);
    }

    static inline float pointToLineSegSquaredDistanceFloat(const float x, const float y,
            const float x1, const float y1, const float x2, const float y2, const bool extend) {
        return bb_geom_point_to_line_seg_squared_distance_float(x, y, x1, y1, x2, y2, extend);
    }

    static AK_FORCE_INLINE bool isMatchOrProximityChar(const ProximityType type) {
        return type == MATCH_CHAR || type == PROXIMITY_CHAR || type == ADDITIONAL_PROXIMITY_CHAR;
    }

 private:
    DISALLOW_IMPLICIT_CONSTRUCTORS(ProximityInfoUtils);
};
} // namespace latinime
#endif // LATINIME_PROXIMITY_INFO_UTILS_H
