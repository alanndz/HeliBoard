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

#include "dictionary/utils/format_utils.h"

#include "biancaboard_rust_ffi.h"

namespace latinime {

const uint32_t FormatUtils::MAGIC_NUMBER = 0x9BC13AFE;

// Magic number (4 bytes), version (2 bytes), flags (2 bytes), header size (4 bytes) = 12
const size_t FormatUtils::DICTIONARY_MINIMUM_SIZE = 12;

/* static */ FormatUtils::FORMAT_VERSION FormatUtils::getFormatVersion(const int formatVersion) {
    return static_cast<FORMAT_VERSION>(bb_format_get_version(static_cast<int32_t>(formatVersion)));
}

/* static */ FormatUtils::FORMAT_VERSION FormatUtils::detectFormatVersion(
        const ReadOnlyByteArrayView dictBuffer) {
    return static_cast<FORMAT_VERSION>(
            bb_format_detect_version(dictBuffer.data(), dictBuffer.size()));
}

} // namespace latinime
