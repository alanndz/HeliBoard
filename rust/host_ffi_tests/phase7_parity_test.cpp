// SPDX-License-Identifier: GPL-3.0-only
// Host C++ <-> Rust FFI parity test for Phase 7:
// Live Ver4 (v403) suggestions/predictions/exact-match/gesture parity +
// legacy v402 C++ creation -> Rust open/read/suggest -> Rust v402->v403 migrate -> C++ & Rust v403 parity.

#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

#include "biancaboard_rust_ffi.h"
#include "defines.h"
#include "dictionary/header/header_read_write_utils.h"
#include "dictionary/property/historical_info.h"
#include "dictionary/property/ngram_context.h"
#include "dictionary/property/ngram_property.h"
#include "dictionary/property/unigram_property.h"
#include "dictionary/property/word_property.h"
#include "dictionary/structure/dictionary_structure_with_buffer_policy_factory.h"
#include "dictionary/utils/dict_file_writing_utils.h"
#include "dictionary/utils/file_utils.h"
#include "dictionary/utils/format_utils.h"
#include "suggest/core/dictionary/dictionary.h"
#include "suggest/core/layout/proximity_info.h"
#include "suggest/core/result/suggestion_results.h"
#include "suggest/core/session/dic_traverse_session.h"
#include "suggest/core/suggest_options.h"
#include "utils/int_array_view.h"
#include "utils/time_keeper.h"

extern "C" {
struct RustDictionary;
void bb_time_start_test_mode(int32_t current_time);
void bb_time_stop_test_mode();
RustDictionary *bb_dict_open(const char *path, int64_t offset, int64_t size, bool is_updatable);
void bb_dict_close(RustDictionary *dict);
int32_t bb_dict_get_format_version(const RustDictionary *dict);
BbSuggestionResults *bb_dict_suggest_typing(
        const RustDictionary *dict,
        const BbProximityInfo *proximity_info,
        const int32_t *input_code_points,
        const int32_t *input_xs,
        const int32_t *input_ys,
        int32_t input_size,
        const int32_t *prev_word,
        int32_t prev_word_len,
        bool is_gesture,
        float weight_of_lang_vs_spatial,
        bool block_offensive,
        float weight_for_locale,
        int32_t max_results);
int32_t bb_dict_max_prob_exact(const RustDictionary *dict, const int32_t *word, int32_t word_len);
bool bb_dict_migrate(RustDictionary *dict, const char *new_dict_path, int32_t new_format_version);
}

using namespace latinime;

static std::vector<int> toCodePoints(const std::string &s) {
    std::vector<int> out;
    out.reserve(s.size());
    for (unsigned char c : s) {
        out.push_back(static_cast<int>(c));
    }
    return out;
}

static std::string toAscii(const int *cps, int len) {
    std::string out;
    out.reserve(len);
    for (int i = 0; i < len; ++i) {
        out.push_back((cps[i] >= 0 && cps[i] < 128) ? static_cast<char>(cps[i]) : '?');
    }
    return out;
}

static std::vector<std::string> drainRustResults(BbSuggestionResults *res) {
    std::vector<std::string> words;
    if (!res) return words;
    int32_t cps[MAX_WORD_LENGTH];
    int32_t len = 0, score = 0, kind = 0, spaceIdx = 0, conf = 0;
    while (bb_suggestion_results_pop(res, cps, MAX_WORD_LENGTH, &len, &score, &kind, &spaceIdx, &conf)) {
        words.push_back(toAscii(cps, len));
    }
    std::reverse(words.begin(), words.end());
    bb_suggestion_results_destroy(res);
    return words;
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
        xs.push_back(200); ys.push_back(300); ws.push_back(600); hs.push_back(100);
        codes.push_back(' ');
        proxChars.assign(gridWidth * gridHeight * MAX_PROXIMITY_CHARS_SIZE, NOT_A_CODE_POINT);
        for (int gy = 0; gy < gridHeight; ++gy) {
            for (int gx = 0; gx < gridWidth; ++gx) {
                const int cx = gx * kw + kw / 2;
                const int cy = gy * kh + kh / 2;
                const int base = (gy * gridWidth + gx) * MAX_PROXIMITY_CHARS_SIZE;
                int slot = 0;
                for (size_t k = 0; k < codes.size() && slot < MAX_PROXIMITY_CHARS_SIZE; ++k) {
                    const int kcx = xs[k] + ws[k] / 2;
                    const int kcy = ys[k] + hs[k] / 2;
                    if (std::abs(kcx - cx) <= kw && std::abs(kcy - cy) <= kh) {
                        proxChars[base + slot++] = codes[k];
                    }
                }
            }
        }
    }

    void coordsFor(const std::string &word, std::vector<int> &outCps,
            std::vector<int> &outXs, std::vector<int> &outYs) const {
        outCps.clear(); outXs.clear(); outYs.clear();
        for (unsigned char ch : word) {
            outCps.push_back(static_cast<int>(ch));
            int foundX = NOT_A_COORDINATE, foundY = NOT_A_COORDINATE;
            for (size_t k = 0; k < codes.size(); ++k) {
                if (codes[k] == static_cast<int>(ch)) {
                    foundX = xs[k] + ws[k] / 2;
                    foundY = ys[k] + hs[k] / 2;
                    break;
                }
            }
            outXs.push_back(foundX);
            outYs.push_back(foundY);
        }
    }
};

int main(int argc, char **argv) {
    if (argc < 2) {
        std::cerr << "Usage: phase7_parity_test <tmp_dir>\n";
        return 1;
    }
    const std::string baseDir = argv[1];
    const std::string v403Dir = baseDir + "/p7_v403";
    const std::string v402Dir = baseDir + "/p7_v402";
    const std::string migratedDir = baseDir + "/p7_migrated_v403";
    const int t0 = 1700000000;

    TimeKeeper::startTestModeWithForceCurrentTime(t0);
    bb_time_start_test_mode(t0);

    QwertyFixture q;
    ProximityInfo cppPinfo(
            q.keyboardWidth, q.keyboardHeight, q.gridWidth, q.gridHeight,
            q.kw, q.kh, q.proxChars.data(), static_cast<int>(q.proxChars.size()),
            static_cast<int>(q.codes.size()),
            q.xs.data(), q.ys.data(), q.ws.data(), q.hs.data(), q.codes.data(),
            nullptr, nullptr, nullptr);
    BbProximityInfo *rustPinfo = bb_proximity_info_create(
            q.keyboardWidth, q.keyboardHeight, q.gridWidth, q.gridHeight,
            q.kw, q.kh, q.proxChars.data(), static_cast<int32_t>(q.proxChars.size()),
            static_cast<int32_t>(q.codes.size()),
            q.xs.data(), q.ys.data(), q.ws.data(), q.hs.data(), q.codes.data(),
            nullptr, nullptr, nullptr);
    assert(rustPinfo != nullptr);

    // 1. Create Ver4 (v403) dictionary in C++, populate unigrams/bigrams/shortcuts, flush.
    {
        DictionaryHeaderStructurePolicy::AttributeMap attrMap;
        assert(DictFileWritingUtils::createEmptyDictFile(
                v403Dir.c_str(), FormatUtils::VERSION_403, toCodePoints("en_US"), &attrMap));
        auto policy = DictionaryStructureWithBufferPolicyFactory::newPolicyForExistingDictFile(
                v403Dir.c_str(), 0, 0, true);
        assert(policy != nullptr);
        Dictionary cppDict(std::move(policy));

        UnigramProperty p1(false, false, false, 180, HistoricalInfo());
        assert(cppDict.addUnigramEntry(CodePointArrayView(toCodePoints("biancaboard")), &p1));
        UnigramProperty p2(false, false, false, 160, HistoricalInfo());
        assert(cppDict.addUnigramEntry(CodePointArrayView(toCodePoints("keyboard")), &p2));
        UnigramProperty p3(false, false, false, 150, HistoricalInfo());
        assert(cppDict.addUnigramEntry(CodePointArrayView(toCodePoints("awesome")), &p3));

        std::vector<UnigramProperty::ShortcutProperty> shortcuts;
        shortcuts.emplace_back(toCodePoints("biancaboard"), 15);
        UnigramProperty p4(false, false, false, 140, HistoricalInfo(), std::move(shortcuts));
        assert(cppDict.addUnigramEntry(CodePointArrayView(toCodePoints("bb")), &p4));

        const auto bbWord = toCodePoints("biancaboard");
        const NgramContext bbCtx(bbWord.data(), bbWord.size(), false);
        const NgramProperty bg(bbCtx, toCodePoints("awesome"), 200, HistoricalInfo());
        assert(cppDict.addNgramEntry(&bg));
        assert(cppDict.flush(v403Dir.c_str()));

        // Run live typing suggestions in Rust on the C++-written v403 dictionary
        RustDictionary *rDict = bb_dict_open(v403Dir.c_str(), 0, 0, true);
        assert(rDict != nullptr);
        assert(bb_dict_get_format_version(rDict) == FormatUtils::VERSION_403);

        // 1a. Prefix completion "bianca" -> "biancaboard"
        std::vector<int> cps, xs, ys;
        q.coordsFor("bianca", cps, xs, ys);
        auto rWords = drainRustResults(bb_dict_suggest_typing(
                rDict, rustPinfo, cps.data(), xs.data(), ys.data(),
                static_cast<int32_t>(cps.size()), nullptr, 0, false, 1.0f, true, 1.0f, 10));
        assert(!rWords.empty());
        assert(rWords[0] == "biancaboard");

        // 1b. Typo autocorrect "keybaord" -> "keyboard"
        q.coordsFor("keybaord", cps, xs, ys);
        auto rCorr = drainRustResults(bb_dict_suggest_typing(
                rDict, rustPinfo, cps.data(), xs.data(), ys.data(),
                static_cast<int32_t>(cps.size()), nullptr, 0, false, 1.0f, true, 1.0f, 10));
        assert(!rCorr.empty());
        assert(rCorr[0] == "keyboard");

        // 1c. Next-word prediction after "biancaboard" -> "awesome"
        auto rPred = drainRustResults(bb_dict_suggest_typing(
                rDict, rustPinfo, nullptr, nullptr, nullptr, 0,
                bbWord.data(), static_cast<int32_t>(bbWord.size()), false, 1.0f, true, 1.0f, 10));
        assert(!rPred.empty());
        assert(rPred[0] == "awesome");

        // 1d. Exact match max probability parity (case-insensitive)
        const auto upperWord = toCodePoints("BIANCAboard");
        const int cppExact = cppDict.getMaxProbabilityOfExactMatches(CodePointArrayView(upperWord));
        const int rustExact = bb_dict_max_prob_exact(rDict, upperWord.data(), upperWord.size());
        assert(cppExact == 180);
        assert(rustExact == cppExact);

        // 1e. Gesture mode returns clean empty results
        auto rGesture = drainRustResults(bb_dict_suggest_typing(
                rDict, rustPinfo, cps.data(), xs.data(), ys.data(),
                static_cast<int32_t>(cps.size()), nullptr, 0, true, 1.0f, true, 1.0f, 10));
        assert(rGesture.empty());

        bb_dict_close(rDict);
    }

    // 2. Create legacy v402 dictionary in C++, populate unigrams, bigrams, and shortcuts, flush.
    {
        DictionaryHeaderStructurePolicy::AttributeMap attrMap;
        assert(DictFileWritingUtils::createEmptyDictFile(
                v402Dir.c_str(), FormatUtils::VERSION_402, toCodePoints("id"), &attrMap));
        auto v402Policy = DictionaryStructureWithBufferPolicyFactory::newPolicyForExistingDictFile(
                v402Dir.c_str(), 0, 0, true);
        assert(v402Policy != nullptr);
        assert(v402Policy->getHeaderStructurePolicy()->getFormatVersionNumber() == FormatUtils::VERSION_402);

        UnigramProperty pTerima(false, false, false, 175, HistoricalInfo());
        assert(v402Policy->addUnigramEntry(CodePointArrayView(toCodePoints("terima")), &pTerima));
        UnigramProperty pKasih(false, false, false, 165, HistoricalInfo());
        assert(v402Policy->addUnigramEntry(CodePointArrayView(toCodePoints("kasih")), &pKasih));
        std::vector<UnigramProperty::ShortcutProperty> sc;
        sc.emplace_back(toCodePoints("terima"), 15);
        UnigramProperty pThx(false, false, false, 120, HistoricalInfo(), std::move(sc));
        assert(v402Policy->addUnigramEntry(CodePointArrayView(toCodePoints("trm")), &pThx));

        const auto terimaCps = toCodePoints("terima");
        const NgramContext terimaCtx(terimaCps.data(), terimaCps.size(), false);
        const NgramProperty bg(terimaCtx, toCodePoints("kasih"), 190, HistoricalInfo());
        assert(v402Policy->addNgramEntry(&bg));
        assert(v402Policy->flush(v402Dir.c_str()));
    }

    // 3. Open C++-written v402 dictionary in Rust, verify read/suggest/predict, then migrate v402 -> v403 in Rust!
    {
        RustDictionary *r402 = bb_dict_open(v402Dir.c_str(), 0, 0, false);
        assert(r402 != nullptr);
        assert(bb_dict_get_format_version(r402) == FormatUtils::VERSION_402);

        const auto terimaCps = toCodePoints("terima");
        assert(bb_dict_max_prob_exact(r402, terimaCps.data(), terimaCps.size()) == 175);

        std::vector<int> cps, xs, ys;
        q.coordsFor("teri", cps, xs, ys);
        auto rV402Sug = drainRustResults(bb_dict_suggest_typing(
                r402, rustPinfo, cps.data(), xs.data(), ys.data(),
                static_cast<int32_t>(cps.size()), nullptr, 0, false, 1.0f, true, 1.0f, 10));
        assert(!rV402Sug.empty());
        assert(rV402Sug[0] == "terima");

        auto rV402Pred = drainRustResults(bb_dict_suggest_typing(
                r402, rustPinfo, nullptr, nullptr, nullptr, 0,
                terimaCps.data(), static_cast<int32_t>(terimaCps.size()), false, 1.0f, true, 1.0f, 10));
        assert(!rV402Pred.empty());
        assert(rV402Pred[0] == "kasih");

        assert(bb_dict_migrate(r402, migratedDir.c_str(), FormatUtils::VERSION_403));
        bb_dict_close(r402);
    }

    // 4. Reopen Rust-migrated v403 directory in BOTH C++ and Rust and verify lossless migration!
    {
        auto cppMigrated = DictionaryStructureWithBufferPolicyFactory::newPolicyForExistingDictFile(
                migratedDir.c_str(), 0, 0, true);
        assert(cppMigrated != nullptr);
        assert(!cppMigrated->isCorrupted());
        assert(cppMigrated->getHeaderStructurePolicy()->getFormatVersionNumber() == FormatUtils::VERSION_403);

        const auto terimaCps = toCodePoints("terima");
        const auto kasihCps = toCodePoints("kasih");
        const auto trmCps = toCodePoints("trm");
        const int terimaId = cppMigrated->getWordId(CodePointArrayView(terimaCps), false);
        const int kasihId = cppMigrated->getWordId(CodePointArrayView(kasihCps), false);
        assert(terimaId != NOT_A_WORD_ID);
        assert(kasihId != NOT_A_WORD_ID);
        assert(cppMigrated->getProbabilityOfWord(WordIdArrayView(), terimaId) == 175);
        assert(cppMigrated->getProbabilityOfWord(WordIdArrayView(), kasihId) == 165);
        const int prevIds[1] = { terimaId };
        assert(cppMigrated->getProbabilityOfWord(WordIdArrayView(prevIds, 1), kasihId) == 190);

        const WordProperty trmProp = cppMigrated->getWordProperty(CodePointArrayView(trmCps));
        assert(trmProp.getUnigramProperty().getShortcuts().size() == 1);
        assert(*trmProp.getUnigramProperty().getShortcuts()[0].getTargetCodePoints() == terimaCps);

        RustDictionary *rMigrated = bb_dict_open(migratedDir.c_str(), 0, 0, true);
        assert(rMigrated != nullptr);
        assert(bb_dict_get_format_version(rMigrated) == FormatUtils::VERSION_403);
        assert(bb_dict_max_prob_exact(rMigrated, terimaCps.data(), terimaCps.size()) == 175);
        auto rPred = drainRustResults(bb_dict_suggest_typing(
                rMigrated, rustPinfo, nullptr, nullptr, nullptr, 0,
                terimaCps.data(), static_cast<int32_t>(terimaCps.size()), false, 1.0f, true, 1.0f, 10));
        assert(!rPred.empty());
        assert(rPred[0] == "kasih");
        bb_dict_close(rMigrated);
    }

    bb_proximity_info_destroy(rustPinfo);
    FileUtils::removeDirAndFiles(v403Dir.c_str());
    FileUtils::removeDirAndFiles(v402Dir.c_str());
    FileUtils::removeDirAndFiles(migratedDir.c_str());
    bb_time_stop_test_mode();
    std::cout << "Phase 7 C++ <-> Rust live Ver4 suggest/predict & v402->v403 migration parity tests PASSED!\n";
    return 0;
}
