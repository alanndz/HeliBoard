/*
 * Copyright (C) 2014, The Android Open Source Project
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

#include "dictionary/structure/v2/ver2_patricia_trie_node_reader.h"

#include "biancaboard_rust_ffi.h"
#include "dictionary/structure/pt_common/patricia_trie_reading_utils.h"

namespace latinime {

const PtNodeParams Ver2ParticiaTrieNodeReader::fetchPtNodeParamsInBufferFromPtNodePos(
        const int ptNodePos) const {
    if (ptNodePos < 0 || ptNodePos >= static_cast<int>(mBuffer.size())) {
        // Reading invalid position because of bug or broken dictionary.
        AKLOGE("Fetching PtNode info from invalid dictionary position: %d, dictionary size: %zd",
                ptNodePos, mBuffer.size());
        ASSERT(false);
        return PtNodeParams();
    }
    PatriciaTrieReadingUtils::NodeFlags flags = 0;
    int32_t mergedNodeCodePointCount = 0;
    int32_t mergedNodeCodePoints[MAX_WORD_LENGTH];
    int32_t probability = NOT_A_PROBABILITY;
    int32_t childrenPos = NOT_A_DICT_POS;
    int32_t shortcutPos = NOT_A_DICT_POS;
    int32_t bigramPos = NOT_A_DICT_POS;
    int32_t siblingPos = NOT_A_DICT_POS;
    static_assert(sizeof(int) == sizeof(int32_t), "int must be 32-bit");
    if (!bb_v2_read_pt_node_info(mBuffer.data(), mBuffer.size(), static_cast<int32_t>(ptNodePos),
            reinterpret_cast<const int32_t *>(mCodePointTable), mCodePointTable ? 224 : 0,
            &flags, &mergedNodeCodePointCount, mergedNodeCodePoints,
            &probability, &childrenPos, &shortcutPos, &bigramPos, &siblingPos)
            || mergedNodeCodePointCount <= 0) {
        AKLOGE("Failed to read PtNode at pos: %d, count: %d", ptNodePos, mergedNodeCodePointCount);
        ASSERT(false);
        return PtNodeParams();
    }
    return PtNodeParams(ptNodePos, flags, static_cast<int>(mergedNodeCodePointCount),
            reinterpret_cast<const int *>(mergedNodeCodePoints),
            static_cast<int>(probability), static_cast<int>(childrenPos),
            static_cast<int>(shortcutPos), static_cast<int>(bigramPos),
            static_cast<int>(siblingPos));
}

}
