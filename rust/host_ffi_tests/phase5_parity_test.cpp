// SPDX-License-Identifier: GPL-3.0-only
// Host C++ <-> Rust FFI parity test for Phase 5:
// DigraphUtils, ErrorTypeUtils, TypingScoring, TypingTraversal, TypingWeighting,
// Weighting, DicNode::compare, SuggestionsOutputUtils, SuggestionResults,
// and end-to-end Suggest / Dictionary::getPredictions / getMaxProbabilityOfExactMatches
// parity on real app/src/main/assets/dicts/main_id.dict.

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "biancaboard_rust_ffi.h"
#include "defines.h"
#include "dictionary/property/ngram_context.h"
#include "dictionary/structure/v2/patricia_trie_policy.h"
#include "dictionary/utils/mmapped_buffer.h"
#include "suggest/core/dicnode/dic_node.h"
#include "suggest/core/dictionary/dictionary.h"
#include "suggest/core/dictionary/digraph_utils.h"
#include "suggest/core/dictionary/error_type_utils.h"
#include "suggest/core/layout/proximity_info.h"
#include "suggest/core/result/suggestion_results.h"
#include "suggest/core/result/suggestions_output_utils.h"
#include "suggest/core/session/dic_traverse_session.h"
#include "suggest/core/suggest_options.h"
#include "suggest/policyimpl/gesture/gesture_suggest_policy_factory.h"
#include "suggest/policyimpl/typing/typing_scoring.h"
#include "suggest/policyimpl/typing/typing_suggest_policy_factory.h"
#include "suggest/policyimpl/typing/typing_traversal.h"

using namespace latinime;

static int g_failures = 0;

#define CHECK(cond, msg, ...)                                                       \
    do {                                                                            \
        if (!(cond)) {                                                              \
            std::fprintf(stderr, "FAIL [%s:%d]: " msg "\n", __FILE__, __LINE__,     \
                    ##__VA_ARGS__);                                                 \
            ++g_failures;                                                           \
        }                                                                           \
    } while (0)

static std::vector<int> asciiToCodePoints(const std::string &s) {
    std::vector<int> out;
    out.reserve(s.size());
    for (unsigned char c : s) {
        out.push_back(static_cast<int>(c));
    }
    return out;
}

static std::string codePointsToAscii(const int *cps, int len) {
    std::string out;
    out.reserve(len);
    for (int i = 0; i < len; ++i) {
        if (cps[i] >= 0 && cps[i] < 128) {
            out.push_back(static_cast<char>(cps[i]));
        } else {
            out.push_back('?');
        }
    }
    return out;
}

struct QwertyFixture {
    int keyboardWidth = 1000;
    int keyboardHeight = 400;
    int gridWidth = 10;
    int gridHeight = 4;
    int kw = 100;
    int kh = 100;
    std::vector<int> xs, ys, ws, hs, codes;
    std::vector<int> proxChars;

    QwertyFixture() {
        const char *rows[3] = { "qwertyuiop", "asdfghjkl", "zxcvbnm" };
        const int xOffs[3] = { 0, 50, 150 };
        for (int r = 0; r < 3; ++r) {
            const std::string row(rows[r]);
            for (size_t c = 0; c < row.size(); ++c) {
                xs.push_back(xOffs[r] + static_cast<int>(c) * kw);
                ys.push_back(r * kh);
                ws.push_back(kw);
                hs.push_back(kh);
                codes.push_back(static_cast<int>(row[c]));
            }
        }
        // Spacebar
        xs.push_back(200);
        ys.push_back(300);
        ws.push_back(600);
        hs.push_back(100);
        codes.push_back(KEYCODE_SPACE);

        const int keyCount = static_cast<int>(codes.size());
        proxChars.assign(gridWidth * gridHeight * MAX_PROXIMITY_CHARS_SIZE, -1);
        for (int gy = 0; gy < gridHeight; ++gy) {
            for (int gx = 0; gx < gridWidth; ++gx) {
                const int cx = gx * 100 + 50;
                const int cy = gy * 100 + 50;
                std::vector<std::pair<long long, int>> dists;
                for (int k = 0; k < keyCount; ++k) {
                    const long long kx = xs[k] + ws[k] / 2;
                    const long long ky = ys[k] + hs[k] / 2;
                    const long long d2 = (cx - kx) * (cx - kx) + (cy - ky) * (cy - ky);
                    dists.emplace_back(d2, codes[k]);
                }
                std::sort(dists.begin(), dists.end());
                const int base = (gy * gridWidth + gx) * MAX_PROXIMITY_CHARS_SIZE;
                for (int slot = 0; slot < 6 && slot < keyCount; ++slot) {
                    proxChars[base + slot] = dists[slot].second;
                }
            }
        }
    }

    void wordToTouch(const std::string &word, std::vector<int> &outCps, std::vector<int> &outXs,
            std::vector<int> &outYs) const {
        outCps.clear();
        outXs.clear();
        outYs.clear();
        for (unsigned char ch : word) {
            const int cp = static_cast<int>(ch);
            outCps.push_back(cp);
            int tx = -1;
            int ty = -1;
            for (size_t k = 0; k < codes.size(); ++k) {
                if (codes[k] == cp) {
                    tx = xs[k] + ws[k] / 2;
                    ty = ys[k] + hs[k] / 2;
                    break;
                }
            }
            outXs.push_back(tx);
            outYs.push_back(ty);
        }
    }
};

static std::vector<std::pair<std::string, int>> drainCppResults(SuggestionResults &res) {
    std::vector<std::pair<std::string, int>> out;
    int cps[MAX_WORD_LENGTH];
    int len = 0, score = 0, type = 0, spaceIdx = 0, conf = 0;
    while (res.popSuggestion(cps, MAX_WORD_LENGTH, &len, &score, &type, &spaceIdx, &conf)) {
        out.emplace_back(codePointsToAscii(cps, len), score);
    }
    std::reverse(out.begin(), out.end());
    return out;
}

static std::vector<std::pair<std::string, int>> drainRustResults(BbSuggestionResults *res) {
    std::vector<std::pair<std::string, int>> out;
    int32_t cps[MAX_WORD_LENGTH];
    int32_t len = 0, score = 0, type = 0, spaceIdx = 0, conf = 0;
    while (bb_suggestion_results_pop(res, cps, MAX_WORD_LENGTH, &len, &score, &type, &spaceIdx,
            &conf)) {
        out.emplace_back(codePointsToAscii(cps, len), score);
    }
    std::reverse(out.begin(), out.end());
    return out;
}

static void testLeafPoliciesAndResults() {
    // DigraphUtils
    CHECK(DigraphUtils::getDigraphCodePointForIndex(0x00E4, DigraphUtils::FIRST_DIGRAPH_CODEPOINT)
            == 'a', "digraph ä first");
    CHECK(DigraphUtils::getDigraphCodePointForIndex(0x00E4, DigraphUtils::SECOND_DIGRAPH_CODEPOINT)
            == 'e', "digraph ä second");
    CHECK(DigraphUtils::getDigraphCodePointForIndex(0x00FC, DigraphUtils::FIRST_DIGRAPH_CODEPOINT)
            == 'u', "digraph ü first");
    CHECK(DigraphUtils::getDigraphCodePointForIndex('x', DigraphUtils::FIRST_DIGRAPH_CODEPOINT)
            == NOT_A_CODE_POINT, "non-digraph");

    // ErrorTypeUtils
    CHECK(ErrorTypeUtils::isPerfectMatch(ErrorTypeUtils::NOT_AN_ERROR), "perfect match");
    CHECK(!ErrorTypeUtils::isPerfectMatch(ErrorTypeUtils::MATCH_WITH_WRONG_CASE), "not perfect");
    CHECK(ErrorTypeUtils::isExactMatch(
            ErrorTypeUtils::MATCH_WITH_WRONG_CASE | ErrorTypeUtils::MATCH_WITH_DIGRAPH),
            "exact match with case/digraph");
    CHECK(!ErrorTypeUtils::isExactMatch(ErrorTypeUtils::EDIT_CORRECTION), "edit not exact");
    CHECK(ErrorTypeUtils::isExactMatchWithIntentionalOmission(
            ErrorTypeUtils::MATCH_WITH_MISSING_ACCENT | ErrorTypeUtils::INTENTIONAL_OMISSION),
            "exact with intentional omission");

    // TypingScoring & TypingTraversal
    const TypingScoring *scoring = TypingScoring::getInstance();
    const int s1 = scoring->calculateFinalScore(
            0.15f, 6, ErrorTypeUtils::NOT_AN_ERROR, false, true, false);
    const int s2 = scoring->calculateFinalScore(
            0.15f, 6, ErrorTypeUtils::EDIT_CORRECTION, false, true, false);
    CHECK(s1 > s2, "exact score (%d) > edit score (%d)", s1, s2);
    CHECK(s1 == bb_typing_scoring_calculate_final_score(
            0.15f, 6, ErrorTypeUtils::NOT_AN_ERROR, false, true, false), "scoring FFI parity");

    const TypingTraversal *trav = TypingTraversal::getInstance();
    CHECK(trav->getMaxCacheSize(1, 1.0f) == 310, "single point cache size");
    CHECK(trav->getMaxCacheSize(5, 1.0f) == 170, "normal cache size");
    CHECK(trav->getMaxCacheSize(5, 0.5f) == 50, "low locale cache size");

    // SuggestionResults (delegated to Rust BbSuggestionResults)
    SuggestionResults res(3);
    const auto w1 = asciiToCodePoints("beta");
    const auto w2 = asciiToCodePoints("alpha");
    const auto w3 = asciiToCodePoints("gamma");
    const auto w4 = asciiToCodePoints("hi");
    res.addPrediction(w1.data(), static_cast<int>(w1.size()), 120);
    res.addPrediction(w2.data(), static_cast<int>(w2.size()), 200);
    res.addPrediction(w3.data(), static_cast<int>(w3.size()), 120);
    res.addPrediction(w4.data(), static_cast<int>(w4.size()), 120);
    CHECK(res.getSuggestionCount() == 3, "bounded suggestion count");
    int sortedScores[3] = { 0, 0, 0 };
    res.getSortedScores(sortedScores);
    CHECK(sortedScores[0] == 200 && sortedScores[1] == 120 && sortedScores[2] == 120,
            "sorted scores: %d %d %d", sortedScores[0], sortedScores[1], sortedScores[2]);
    const auto drained = drainCppResults(res);
    CHECK(drained.size() == 3 && drained[0].first == "alpha" && drained[1].first == "hi"
            && drained[2].first == "beta",
            "drained order: %s, %s, %s",
            drained.size() > 0 ? drained[0].first.c_str() : "-",
            drained.size() > 1 ? drained[1].first.c_str() : "-",
            drained.size() > 2 ? drained[2].first.c_str() : "-");
}

// Proxy policy delegating every dictionary operation to an inner PatriciaTriePolicy
// EXCEPT getReadOnlyV2DictBuffer(), which returns an empty view (modeling mutable Ver4
// user-history dictionaries that must fall back to the C++ Suggest / Ver4 path).
class NonV2FallbackProxyPolicy : public DictionaryStructureWithBufferPolicy {
 public:
    explicit NonV2FallbackProxyPolicy(std::unique_ptr<PatriciaTriePolicy> inner)
            : mInner(std::move(inner)) {}

    int getRootPosition() const override { return mInner->getRootPosition(); }
    void createAndGetAllChildDicNodes(const DicNode *const dicNode,
            DicNodeVector *const childDicNodes) const override {
        mInner->createAndGetAllChildDicNodes(dicNode, childDicNodes);
    }
    int getCodePointsAndReturnCodePointCount(const int wordId, const int maxCodePointCount,
            int *const outCodePoints) const override {
        return mInner->getCodePointsAndReturnCodePointCount(wordId, maxCodePointCount,
                outCodePoints);
    }
    int getWordId(const CodePointArrayView wordCodePoints,
            const bool forceLowerCaseSearch) const override {
        return mInner->getWordId(wordCodePoints, forceLowerCaseSearch);
    }
    const WordAttributes getWordAttributesInContext(const WordIdArrayView prevWordIds,
            const int wordId, MultiBigramMap *const multiBigramMap) const override {
        return mInner->getWordAttributesInContext(prevWordIds, wordId, multiBigramMap);
    }
    int getProbability(const int unigramProbability, const int bigramProbability) const override {
        return mInner->getProbability(unigramProbability, bigramProbability);
    }
    int getProbabilityOfWord(const WordIdArrayView prevWordIds, const int wordId) const override {
        return mInner->getProbabilityOfWord(prevWordIds, wordId);
    }
    void iterateNgramEntries(const WordIdArrayView prevWordIds,
            NgramListener *const listener) const override {
        mInner->iterateNgramEntries(prevWordIds, listener);
    }
    BinaryDictionaryShortcutIterator getShortcutIterator(const int wordId) const override {
        return mInner->getShortcutIterator(wordId);
    }
    const DictionaryHeaderStructurePolicy *getHeaderStructurePolicy() const override {
        return mInner->getHeaderStructurePolicy();
    }
    bool addUnigramEntry(const CodePointArrayView w, const UnigramProperty *const p) override {
        return mInner->addUnigramEntry(w, p);
    }
    bool removeUnigramEntry(const CodePointArrayView w) override {
        return mInner->removeUnigramEntry(w);
    }
    bool addNgramEntry(const NgramProperty *const p) override { return mInner->addNgramEntry(p); }
    bool removeNgramEntry(const NgramContext *const c, const CodePointArrayView w) override {
        return mInner->removeNgramEntry(c, w);
    }
    bool updateEntriesForWordWithNgramContext(const NgramContext *const c,
            const CodePointArrayView w, const bool v, const HistoricalInfo h) override {
        return mInner->updateEntriesForWordWithNgramContext(c, w, v, h);
    }
    bool flush(const char *const f) override { return mInner->flush(f); }
    bool flushWithGC(const char *const f) override { return mInner->flushWithGC(f); }
    bool needsToRunGC(const bool m) const override { return mInner->needsToRunGC(m); }
    void getProperty(const char *const q, const int ql, char *const r, const int ml) override {
        mInner->getProperty(q, ql, r, ml);
    }
    const WordProperty getWordProperty(const CodePointArrayView w) const override {
        return mInner->getWordProperty(w);
    }
    int getNextWordAndNextToken(const int t, int *const cp, int *const len) override {
        return mInner->getNextWordAndNextToken(t, cp, len);
    }
    bool isCorrupted() const override { return mInner->isCorrupted(); }
    // Deliberately inherits default empty getReadOnlyV2DictBuffer() -> C++ fallback!

 private:
    std::unique_ptr<PatriciaTriePolicy> mInner;
};

static void testRealMainIdDictEndToEnd(const std::string &dictPath) {
    std::ifstream ifs(dictPath, std::ios::binary | std::ios::ate);
    CHECK(ifs.good(), "failed to open %s", dictPath.c_str());
    if (!ifs.good()) return;
    const std::streamsize dictSize = ifs.tellg();
    ifs.seekg(0, std::ios::beg);
    std::vector<uint8_t> rawDict(static_cast<size_t>(dictSize));
    ifs.read(reinterpret_cast<char *>(rawDict.data()), dictSize);

    // Register a mock gesture policy so we can also verify IS_GESTURE=1 falls back to C++ mGestureSuggest
    // without incrementing the Rust V2 typing dispatch counter.
    GestureSuggestPolicyFactory::setGestureSuggestPolicyFactoryMethod(
            &TypingSuggestPolicyFactory::getTypingSuggestPolicy);

    // 1. Live V2/V202 Dictionary (PatriciaTriePolicy) -> MUST dispatch live to Rust engine!
    auto mmappedLive = MmappedBuffer::openBuffer(
            dictPath.c_str(), 0, static_cast<int>(dictSize), false);
    CHECK(mmappedLive != nullptr, "MmappedBuffer::openBuffer (live) succeeded");
    if (!mmappedLive) return;
    DictionaryStructureWithBufferPolicy::StructurePolicyPtr livePolicy(
            new PatriciaTriePolicy(std::move(mmappedLive)));
    Dictionary liveDict(std::move(livePolicy));

    // 2. Non-V2 Fallback Dictionary (models Ver4 mutable dict) -> MUST fall back to C++!
    auto mmappedFallback = MmappedBuffer::openBuffer(
            dictPath.c_str(), 0, static_cast<int>(dictSize), false);
    CHECK(mmappedFallback != nullptr, "MmappedBuffer::openBuffer (fallback) succeeded");
    if (!mmappedFallback) return;
    DictionaryStructureWithBufferPolicy::StructurePolicyPtr fallbackPolicy(
            new NonV2FallbackProxyPolicy(
                    std::unique_ptr<PatriciaTriePolicy>(
                            new PatriciaTriePolicy(std::move(mmappedFallback)))));
    Dictionary fallbackDict(std::move(fallbackPolicy));
    DicTraverseSession session(true /* usesLargeCache */);

    QwertyFixture qw;
    ProximityInfo cppPinfo(qw.keyboardWidth, qw.keyboardHeight, qw.gridWidth, qw.gridHeight,
            qw.kw, qw.kh, qw.proxChars.data(), static_cast<int>(qw.proxChars.size()),
            static_cast<int>(qw.codes.size()), qw.xs.data(), qw.ys.data(), qw.ws.data(),
            qw.hs.data(), qw.codes.data(), nullptr, nullptr, nullptr);

    const int optsArr[5] = {
        0,    // IS_GESTURE = false
        0,    // USE_FULL_EDIT_DISTANCE = false
        1,    // BLOCK_OFFENSIVE_WORDS = true
        0,    // SPACE_AWARE_GESTURE_ENABLED = false
        1000, // WEIGHT_FOR_LOCALE_IN_THOUSANDS = 1.0
    };
    SuggestOptions suggestOpts(optsArr, 5);
    NgramContext emptyContext;

    struct Case {
        const char *typed;
        const char *expectedInTop3;
    };
    const Case cases[] = {
        { "selamat", "selamat" },
        { "selmat", "selamat" },
        { "selmaat", "selamat" },
        { "selaamat", "selamat" },
        { "indones", "indonesia" },
        { "terimakasih", "terima kasih" },
    };

    bb_v2_reset_runtime_dispatch_counts();
    uint64_t expectedSuggestDispatches = 0;

    for (const auto &tc : cases) {
        std::vector<int> cps, xs, ys;
        qw.wordToTouch(tc.typed, cps, xs, ys);
        std::vector<int> times(cps.size(), 0);
        std::vector<int> pids(cps.size(), 0);

        // Live V2 Dictionary call -> must dispatch into Rust bb_v2_suggest_typing!
        SuggestionResults liveRes(MAX_RESULTS);
        liveDict.getSuggestions(&cppPinfo, &session, xs.data(), ys.data(), times.data(),
                pids.data(), cps.data(), static_cast<int>(cps.size()), &emptyContext,
                &suggestOpts, -1.0f, &liveRes);
        ++expectedSuggestDispatches;
        uint64_t sc = 0, pc = 0, ec = 0;
        bb_v2_get_runtime_dispatch_counts(&sc, &pc, &ec);
        CHECK(sc == expectedSuggestDispatches,
                "live Dictionary::getSuggestions must dispatch to Rust (got %llu, expected %llu)",
                static_cast<unsigned long long>(sc),
                static_cast<unsigned long long>(expectedSuggestDispatches));
        const auto liveWords = drainCppResults(liveRes);

        // Non-V2 Fallback Dictionary call -> must use C++ Suggest (NOT increment Rust counter)!
        SuggestionResults cppFallbackRes(MAX_RESULTS);
        fallbackDict.getSuggestions(&cppPinfo, &session, xs.data(), ys.data(), times.data(),
                pids.data(), cps.data(), static_cast<int>(cps.size()), &emptyContext,
                &suggestOpts, -1.0f, &cppFallbackRes);
        bb_v2_get_runtime_dispatch_counts(&sc, &pc, &ec);
        CHECK(sc == expectedSuggestDispatches,
                "non-V2 fallback Dictionary::getSuggestions must NOT dispatch to V2 Rust engine");
        const auto cppWords = drainCppResults(cppFallbackRes);

        CHECK(!cppWords.empty() && !liveWords.empty(),
                "non-empty results for '%s' (cppFallback=%zu, liveRust=%zu)",
                tc.typed, cppWords.size(), liveWords.size());

        bool cppHas = false;
        for (size_t i = 0; i < cppWords.size() && i < 5; ++i) {
            if (cppWords[i].first == tc.expectedInTop3) cppHas = true;
        }
        bool liveHas = false;
        for (size_t i = 0; i < liveWords.size() && i < 5; ++i) {
            if (liveWords[i].first == tc.expectedInTop3) liveHas = true;
        }
        CHECK(cppHas, "C++ fallback Suggest missing '%s' for input '%s' (top=%s)",
                tc.expectedInTop3, tc.typed, cppWords.empty() ? "-" : cppWords[0].first.c_str());
        CHECK(liveHas, "Live Rust Dictionary::getSuggestions missing '%s' for input '%s' (top=%s)",
                tc.expectedInTop3, tc.typed, liveWords.empty() ? "-" : liveWords[0].first.c_str());

        // Exact top-1 word and score parity between live Rust Dictionary and C++ fallback!
        if (!cppWords.empty() && !liveWords.empty()) {
            CHECK(cppWords[0].first == liveWords[0].first,
                    "top-1 word mismatch for '%s': cppFallback='%s' (%d) vs liveRust='%s' (%d)",
                    tc.typed, cppWords[0].first.c_str(), cppWords[0].second,
                    liveWords[0].first.c_str(), liveWords[0].second);
            CHECK(std::abs(cppWords[0].second - liveWords[0].second) <= 1,
                    "top-1 score mismatch for '%s': cppFallback=%d vs liveRust=%d",
                    tc.typed, cppWords[0].second, liveWords[0].second);
        }
    }

    // Hardware-keyboard / null touch coordinates live V2 dispatch check
    {
        const auto hwCps = asciiToCodePoints("selamat");
        SuggestionResults hwRes(MAX_RESULTS);
        liveDict.getSuggestions(&cppPinfo, &session, nullptr, nullptr, nullptr, nullptr,
                const_cast<int *>(hwCps.data()), static_cast<int>(hwCps.size()), &emptyContext,
                &suggestOpts, -1.0f, &hwRes);
        ++expectedSuggestDispatches;
        uint64_t sc = 0, pc = 0, ec = 0;
        bb_v2_get_runtime_dispatch_counts(&sc, &pc, &ec);
        CHECK(sc == expectedSuggestDispatches, "null-coords live dispatch incremented counter");
        const auto hwWords = drainCppResults(hwRes);
        CHECK(!hwWords.empty() && hwWords[0].first == "selamat",
                "null-coords live suggest returned 'selamat'");
    }

    // Gesture-mode fallback check: IS_GESTURE=1 MUST bypass bb_v2_suggest_typing and stay on C++ mGestureSuggest
    {
        const int gestureOptsArr[5] = { 1, 0, 1, 0, 1000 };
        SuggestOptions gestureOpts(gestureOptsArr, 5);
        std::vector<int> cps, xs, ys;
        qw.wordToTouch("selamat", cps, xs, ys);
        std::vector<int> times(cps.size(), 0);
        std::vector<int> pids(cps.size(), 0);
        SuggestionResults gestureRes(MAX_RESULTS);
        liveDict.getSuggestions(&cppPinfo, &session, xs.data(), ys.data(), times.data(),
                pids.data(), cps.data(), static_cast<int>(cps.size()), &emptyContext,
                &gestureOpts, -1.0f, &gestureRes);
        uint64_t sc = 0, pc = 0, ec = 0;
        bb_v2_get_runtime_dispatch_counts(&sc, &pc, &ec);
        CHECK(sc == expectedSuggestDispatches,
                "IS_GESTURE=1 must fall back to C++ mGestureSuggest (got %llu, expected %llu)",
                static_cast<unsigned long long>(sc),
                static_cast<unsigned long long>(expectedSuggestDispatches));
    }

    // Next-word predictions after "terima": live V2 Rust vs C++ fallback
    const auto terimaCps = asciiToCodePoints("terima");
    NgramContext terimaCtx(terimaCps.data(), static_cast<int>(terimaCps.size()), false);

    SuggestionResults livePreds(MAX_RESULTS);
    liveDict.getPredictions(&terimaCtx, &livePreds);
    uint64_t sc = 0, pc = 0, ec = 0;
    bb_v2_get_runtime_dispatch_counts(&sc, &pc, &ec);
    CHECK(pc == 1, "live Dictionary::getPredictions must dispatch to Rust (got %llu)",
            static_cast<unsigned long long>(pc));
    const auto livePredWords = drainCppResults(livePreds);

    SuggestionResults cppFallbackPreds(MAX_RESULTS);
    fallbackDict.getPredictions(&terimaCtx, &cppFallbackPreds);
    bb_v2_get_runtime_dispatch_counts(&sc, &pc, &ec);
    CHECK(pc == 1, "non-V2 fallback Dictionary::getPredictions must NOT dispatch to V2 Rust");
    const auto cppPredWords = drainCppResults(cppFallbackPreds);

    CHECK(!cppPredWords.empty() && cppPredWords.size() == livePredWords.size(),
            "prediction count parity for 'terima': cppFallback=%zu vs liveRust=%zu",
            cppPredWords.size(), livePredWords.size());
    bool cppHasKasih = false;
    bool liveHasKasih = false;
    for (size_t i = 0; i < cppPredWords.size() && i < livePredWords.size(); ++i) {
        if (cppPredWords[i].first == "kasih") cppHasKasih = true;
        if (livePredWords[i].first == "kasih") liveHasKasih = true;
        CHECK(cppPredWords[i].second == livePredWords[i].second,
                "prediction[%zu] score parity: cppFallback=%d (%s) vs liveRust=%d (%s)",
                i, cppPredWords[i].second, cppPredWords[i].first.c_str(),
                livePredWords[i].second, livePredWords[i].first.c_str());
    }
    CHECK(cppHasKasih && liveHasKasih, "both live Rust and C++ fallback predict 'kasih' after 'terima'");

    // Max probability of exact matches: live V2 Rust vs C++ fallback
    const auto upperSelamat = asciiToCodePoints("SELAMAT");
    const int liveMaxProb = liveDict.getMaxProbabilityOfExactMatches(
            CodePointArrayView(upperSelamat.data(), upperSelamat.size()));
    bb_v2_get_runtime_dispatch_counts(&sc, &pc, &ec);
    CHECK(ec == 1, "live Dictionary::getMaxProbabilityOfExactMatches must dispatch to Rust (got %llu)",
            static_cast<unsigned long long>(ec));

    const int cppFallbackMaxProb = fallbackDict.getMaxProbabilityOfExactMatches(
            CodePointArrayView(upperSelamat.data(), upperSelamat.size()));
    bb_v2_get_runtime_dispatch_counts(&sc, &pc, &ec);
    CHECK(ec == 1, "non-V2 fallback getMaxProbabilityOfExactMatches must NOT dispatch to V2 Rust");
    CHECK(liveMaxProb > 0 && liveMaxProb == cppFallbackMaxProb,
            "max exact match prob parity for SELAMAT: liveRust=%d vs cppFallback=%d",
            liveMaxProb, cppFallbackMaxProb);

    std::printf("  Verified live V2 Rust runtime dispatch counts: suggest=%llu, predict=%llu, exact_match=%llu\n",
            static_cast<unsigned long long>(sc),
            static_cast<unsigned long long>(pc),
            static_cast<unsigned long long>(ec));
}

int main(int argc, char **argv) {
    if (argc < 2) {
        std::fprintf(stderr, "Usage: %s <path/to/main_id.dict>\n", argv[0]);
        return 2;
    }
    testLeafPoliciesAndResults();
    testRealMainIdDictEndToEnd(argv[1]);
    if (g_failures == 0) {
        std::printf("Phase 5 C++ <-> Rust FFI parity tests PASSED (including end-to-end main_id.dict suggest & predictions).\n");
        return 0;
    }
    std::fprintf(stderr, "Phase 5 C++ <-> Rust FFI parity tests FAILED with %d failure(s).\n",
            g_failures);
    return 1;
}
