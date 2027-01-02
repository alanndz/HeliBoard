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

#include "biancaboard_rust_ffi.h"
#include "suggest/policyimpl/typing/typing_weighting.h"

#include "suggest/core/dicnode/dic_node.h"
#include "suggest/core/layout/proximity_info.h"
#include "suggest/policyimpl/typing/scoring_params.h"

namespace latinime {

const TypingWeighting TypingWeighting::sInstance;

ErrorTypeUtils::ErrorType TypingWeighting::getErrorType(const CorrectionType correctionType,
        const DicTraverseSession *const traverseSession, const DicNode *const parentDicNode,
        const DicNode *const dicNode) const {
    const ProximityInfoState *const pInfoState = traverseSession->getProximityInfoState(0);
    const int primaryCodePoint = (correctionType == CT_MATCH)
            ? pInfoState->getPrimaryCodePointAt(dicNode->getInputIndex(0)) : NOT_A_CODE_POINT;
    const int nodeCodePoint = (correctionType == CT_MATCH)
            ? dicNode->getNodeCodePoint() : NOT_A_CODE_POINT;
    const int keyIndex = (correctionType == CT_MATCH)
            ? traverseSession->getProximityInfo()->getKeyIndexOf(primaryCodePoint) : NOT_AN_INDEX;
    const bool isProximity = (correctionType == CT_MATCH)
            ? isProximityDicNode(traverseSession, dicNode) : false;
    const bool parentIntentional = (correctionType == CT_OMISSION && parentDicNode)
            ? parentDicNode->canBeIntentionalOmission() : false;
    return bb_typing_weighting_error_type(static_cast<int32_t>(correctionType), isProximity,
            dicNode->isInDigraph(), primaryCodePoint, nodeCodePoint, keyIndex, parentIntentional);
}
}  // namespace latinime
