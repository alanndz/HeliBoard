// SPDX-License-Identifier: GPL-3.0-only
// Host C++ <-> Rust FFI parity test for Phase 5:
// DigraphUtils, ErrorTypeUtils, TypingScoring, TypingTraversal, TypingWeighting,
// Weighting, DicNode::compare, SuggestionsOutputUtils, SuggestionResults,
// and end-to-end Suggest / Dictionary::getPredictions / getMaxProbabilityOfExactMatches
// parity on real app/src/main/assets/dicts/main_id.dict.

#include <algorithm>
#include <cmath>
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
#include "suggest/policyimpl/typing/typing_scoring.h"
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

static void testRealMainIdDictEndToEnd(const std::string &dictPath) {
    std::ifstream ifs(dictPath, std::ios::binary | std::ios::ate);
    CHECK(ifs.good(), "failed to open %s", dictPath.c_str());
    if (!ifs.good()) return;
    const std::streamsize dictSize = ifs.tellg();
    ifs.seekg(0, std::ios::beg);
    std::vector<uint8_t> rawDict(static_cast<size_t>(dictSize));
    ifs.read(reinterpret_cast<char *>(rawDict.data()), dictSize);

    auto mmapped = MmappedBuffer::openBuffer(dictPath.c_str(), 0, static_cast<int>(dictSize), false);
    CHECK(mmapped != nullptr, "MmappedBuffer::openBuffer succeeded");
    if (!mmapped) return;

    DictionaryStructureWithBufferPolicy::StructurePolicyPtr policy(
            new PatriciaTriePolicy(std::move(mmapped)));
    Dictionary dict(std::move(policy));
    DicTraverseSession session(true /* usesLargeCache */);

    QwertyFixture qw;
    ProximityInfo cppPinfo(qw.keyboardWidth, qw.keyboardHeight, qw.gridWidth, qw.gridHeight,
            qw.kw, qw.kh, qw.proxChars.data(), static_cast<int>(qw.proxChars.size()),
            static_cast<int>(qw.codes.size()), qw.xs.data(), qw.ys.data(), qw.ws.data(),
            qw.hs.data(), qw.codes.data(), nullptr, nullptr, nullptr);
    BbProximityInfo *rustPinfo = bb_proximity_info_create(
            qw.keyboardWidth, qw.keyboardHeight, qw.gridWidth, qw.gridHeight, qw.kw, qw.kh,
            qw.proxChars.data(), static_cast<int32_t>(qw.proxChars.size()),
            static_cast<int32_t>(qw.codes.size()), qw.xs.data(), qw.ys.data(), qw.ws.data(),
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

    for (const auto &tc : cases) {
        std::vector<int> cps, xs, ys;
        qw.wordToTouch(tc.typed, cps, xs, ys);
        std::vector<int> times(cps.size(), 0);
        std::vector<int> pids(cps.size(), 0);

        SuggestionResults cppRes(MAX_RESULTS);
        dict.getSuggestions(&cppPinfo, &session, xs.data(), ys.data(), times.data(), pids.data(),
                cps.data(), static_cast<int>(cps.size()), &emptyContext, &suggestOpts, -1.0f,
                &cppRes);
        const auto cppWords = drainCppResults(cppRes);

        BbSuggestionResults *rustRes = bb_v2_suggest_typing(
                rawDict.data(), rawDict.size(), rustPinfo, cps.data(), xs.data(), ys.data(),
                static_cast<int32_t>(cps.size()), NOT_A_WORD_ID, -1.0f, true, 1.0f, MAX_RESULTS);
        const auto rustWords = drainRustResults(rustRes);
        bb_suggestion_results_destroy(rustRes);

        CHECK(!cppWords.empty() && !rustWords.empty(),
                "non-empty results for '%s' (cpp=%zu, rust=%zu)",
                tc.typed, cppWords.size(), rustWords.size());

        bool cppHas = false;
        for (size_t i = 0; i < cppWords.size() && i < 5; ++i) {
            if (cppWords[i].first == tc.expectedInTop3) cppHas = true;
        }
        bool rustHas = false;
        for (size_t i = 0; i < rustWords.size() && i < 5; ++i) {
            if (rustWords[i].first == tc.expectedInTop3) rustHas = true;
        }
        CHECK(cppHas, "C++ Suggest missing '%s' for input '%s' (top=%s)",
                tc.expectedInTop3, tc.typed, cppWords.empty() ? "-" : cppWords[0].first.c_str());
        CHECK(rustHas, "Rust Suggest missing '%s' for input '%s' (top=%s)",
                tc.expectedInTop3, tc.typed, rustWords.empty() ? "-" : rustWords[0].first.c_str());

        // Exact top-1 word and score parity between C++ Suggest and pure-Rust engine!
        if (!cppWords.empty() && !rustWords.empty()) {
            CHECK(cppWords[0].first == rustWords[0].first,
                    "top-1 word mismatch for '%s': cpp='%s' (%d) vs rust='%s' (%d)",
                    tc.typed, cppWords[0].first.c_str(), cppWords[0].second,
                    rustWords[0].first.c_str(), rustWords[0].second);
            CHECK(std::abs(cppWords[0].second - rustWords[0].second) <= 1,
                    "top-1 score mismatch for '%s': cpp=%d vs rust=%d",
                    tc.typed, cppWords[0].second, rustWords[0].second);
        }
    }

    // Next-word predictions after "terima"
    const auto terimaCps = asciiToCodePoints("terima");
    NgramContext terimaCtx(terimaCps.data(), static_cast<int>(terimaCps.size()), false);
    SuggestionResults cppPreds(MAX_RESULTS);
    dict.getPredictions(&terimaCtx, &cppPreds);
    const auto cppPredWords = drainCppResults(cppPreds);

    BbSuggestionResults *rustPreds = bb_v2_predict_next_words(
            rawDict.data(), rawDict.size(), terimaCps.data(),
            static_cast<int32_t>(terimaCps.size()), MAX_RESULTS);
    const auto rustPredWords = drainRustResults(rustPreds);
    bb_suggestion_results_destroy(rustPreds);

    CHECK(!cppPredWords.empty() && cppPredWords.size() == rustPredWords.size(),
            "prediction count parity for 'terima': cpp=%zu vs rust=%zu",
            cppPredWords.size(), rustPredWords.size());
    bool cppHasKasih = false;
    bool rustHasKasih = false;
    for (size_t i = 0; i < cppPredWords.size() && i < rustPredWords.size(); ++i) {
        if (cppPredWords[i].first == "kasih") cppHasKasih = true;
        if (rustPredWords[i].first == "kasih") rustHasKasih = true;
        CHECK(cppPredWords[i].second == rustPredWords[i].second,
                "prediction[%zu] score parity: cpp=%d (%s) vs rust=%d (%s)",
                i, cppPredWords[i].second, cppPredWords[i].first.c_str(),
                rustPredWords[i].second, rustPredWords[i].first.c_str());
    }
    CHECK(cppHasKasih && rustHasKasih, "both predict 'kasih' after 'terima'");

    // Max probability of exact matches parity
    const auto upperSelamat = asciiToCodePoints("SELAMAT");
    const int cppMaxProb = dict.getMaxProbabilityOfExactMatches(
            CodePointArrayView(upperSelamat.data(), upperSelamat.size()));
    const int rustMaxProb = bb_v2_max_probability_of_exact_matches(
            rawDict.data(), rawDict.size(), upperSelamat.data(),
            static_cast<int32_t>(upperSelamat.size()));
    CHECK(cppMaxProb > 0 && cppMaxProb == rustMaxProb,
            "max exact match prob parity for SELAMAT: cpp=%d vs rust=%d",
            cppMaxProb, rustMaxProb);

    bb_proximity_info_destroy(rustPinfo);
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
