#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <string>
#include <vector>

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
#include "utils/int_array_view.h"
#include "utils/time_keeper.h"

extern "C" {
struct BbVer4Dict;
void bb_time_set_current_time();
int32_t bb_time_peek_current_time();
void bb_time_start_test_mode(int32_t current_time);
void bb_time_stop_test_mode();
bool bb_ver4_create_empty_dict_file(
        const char *dir_path, int32_t format_version, const char *locale,
        bool is_decaying, bool has_historical_info);
BbVer4Dict *bb_ver4_open(const char *dir_path, bool is_updatable);
void bb_ver4_close(BbVer4Dict *dict);
bool bb_ver4_add_unigram(
        BbVer4Dict *dict, const int32_t *word, int32_t word_len, int32_t probability,
        const int32_t *shortcut_target, int32_t shortcut_len, int32_t shortcut_prob,
        bool is_bos, bool is_not_a_word, bool is_possibly_offensive,
        int32_t timestamp, int32_t count);
bool bb_ver4_remove_unigram(BbVer4Dict *dict, const int32_t *word, int32_t word_len);
bool bb_ver4_add_bigram(
        BbVer4Dict *dict, const int32_t *prev_word, int32_t prev_len, bool prev_is_bos,
        const int32_t *word, int32_t word_len, int32_t probability,
        int32_t timestamp, int32_t count);
bool bb_ver4_remove_bigram(
        BbVer4Dict *dict, const int32_t *prev_word, int32_t prev_len, bool prev_is_bos,
        const int32_t *word, int32_t word_len);
int32_t bb_ver4_get_probability(const BbVer4Dict *dict, const int32_t *word, int32_t word_len);
int32_t bb_ver4_get_bigram_probability(
        const BbVer4Dict *dict, const int32_t *prev_word, int32_t prev_len, bool prev_is_bos,
        const int32_t *word, int32_t word_len);
bool bb_ver4_flush(BbVer4Dict *dict, const char *dir_path);
bool bb_ver4_flush_with_gc(BbVer4Dict *dict, const char *dir_path);
bool bb_ver4_needs_to_run_gc(const BbVer4Dict *dict, bool minds_block_by_gc);
bool bb_ver4_is_corrupted(const BbVer4Dict *dict);
}

using namespace latinime;

static std::vector<int> toCodePoints(const std::string &s) {
    std::vector<int> out;
    for (unsigned char c : s) {
        out.push_back(static_cast<int>(c));
    }
    return out;
}

static int cppGetProb(const DictionaryStructureWithBufferPolicy *policy, const std::string &word) {
    const auto cps = toCodePoints(word);
    const int id = policy->getWordId(CodePointArrayView(cps), false);
    return policy->getProbabilityOfWord(WordIdArrayView(), id);
}

static int cppGetBigramProb(const DictionaryStructureWithBufferPolicy *policy,
        const std::string &prev, const std::string &word) {
    const auto pCps = toCodePoints(prev);
    const auto wCps = toCodePoints(word);
    const int prevId = policy->getWordId(CodePointArrayView(pCps), false);
    const int wordId = policy->getWordId(CodePointArrayView(wCps), false);
    const int prevIds[1] = { prevId };
    return policy->getProbabilityOfWord(WordIdArrayView(prevIds, 1), wordId);
}

int main(int argc, char **argv) {
    if (argc < 2) {
        std::cerr << "Usage: phase6_parity_test <tmp_dir>\n";
        return 1;
    }
    const std::string baseDir = argv[1];
    const std::string dictDir = baseDir + "/ver4_roundtrip_dict";
    const int t0 = 1700000000;

    TimeKeeper::startTestModeWithForceCurrentTime(t0);
    bb_time_start_test_mode(t0);

    // 1. Rust creates Ver4 (v403) dictionary, adds unigrams, shortcuts, bigrams, deletes one, flushes.
    assert(bb_ver4_create_empty_dict_file(dictDir.c_str(), FormatUtils::VERSION_403, "en_US", false, false));
    BbVer4Dict *rDict = bb_ver4_open(dictDir.c_str(), true);
    assert(rDict != nullptr);

    auto rustAdd = [&](const std::string &w, int prob, const std::string &sc = "", int scProb = 0) {
        auto cps = toCodePoints(w);
        auto scCps = toCodePoints(sc);
        assert(bb_ver4_add_unigram(
                rDict, cps.data(), static_cast<int32_t>(cps.size()), prob,
                scCps.empty() ? nullptr : scCps.data(), static_cast<int32_t>(scCps.size()), scProb,
                false, false, false, NOT_A_TIMESTAMP, 0));
    };

    rustAdd("apple", 120);
    rustAdd("application", 110);
    rustAdd("app", 155, "application", 15);
    rustAdd("banana", 90);
    rustAdd("band", 80);
    rustAdd("bandana", 70);

    {
        auto p = toCodePoints("apple");
        auto w = toCodePoints("banana");
        assert(bb_ver4_add_bigram(rDict, p.data(), p.size(), false, w.data(), w.size(), 180, NOT_A_TIMESTAMP, 0));
    }
    {
        auto w = toCodePoints("bandana");
        assert(bb_ver4_remove_unigram(rDict, w.data(), w.size()));
    }
    assert(bb_ver4_flush(rDict, dictDir.c_str()));
    bb_ver4_close(rDict);

    // 2. C++ opens Rust-written Ver4 dictionary and verifies binary parity.
    {
        auto cppDict = DictionaryStructureWithBufferPolicyFactory::newPolicyForExistingDictFile(
                dictDir.c_str(), 0, 0, true);
        assert(cppDict != nullptr);
        assert(!cppDict->isCorrupted());
        assert(cppDict->getHeaderStructurePolicy()->getFormatVersionNumber() == FormatUtils::VERSION_403);
        assert(cppGetProb(cppDict.get(), "app") == 155);
        assert(cppGetProb(cppDict.get(), "apple") == 120);
        assert(cppGetProb(cppDict.get(), "application") == 110);
        assert(cppGetProb(cppDict.get(), "banana") == 90);
        assert(cppGetProb(cppDict.get(), "band") == 80);
        assert(cppGetProb(cppDict.get(), "bandana") == NOT_A_PROBABILITY);
        assert(cppGetBigramProb(cppDict.get(), "apple", "banana") == 180);

        const WordProperty appProp = cppDict->getWordProperty(CodePointArrayView(toCodePoints("app")));
        assert(appProp.getUnigramProperty().getShortcuts().size() == 1);
        assert(*appProp.getUnigramProperty().getShortcuts()[0].getTargetCodePoints() == toCodePoints("application"));
        assert(appProp.getUnigramProperty().getShortcuts()[0].getProbability() == 15);

        // 3. C++ mutates ("zebra", removes "band", adds bigram "banana"->"zebra") and runs C++ flushWithGC.
        const UnigramProperty zebraProp(false, false, false, 140, HistoricalInfo());
        assert(cppDict->addUnigramEntry(CodePointArrayView(toCodePoints("zebra")), &zebraProp));
        assert(cppDict->removeUnigramEntry(CodePointArrayView(toCodePoints("band"))));
        const auto bananaCps = toCodePoints("banana");
        const NgramContext bananaCtx(bananaCps.data(), bananaCps.size(), false);
        const NgramProperty bgProp(bananaCtx, toCodePoints("zebra"), 195, HistoricalInfo());
        assert(cppDict->addNgramEntry(&bgProp));
        assert(cppDict->flushWithGC(dictDir.c_str()));
    }

    // 4. Rust opens C++-GC'd Ver4 dictionary, verifies all entries, mutates, and runs Rust flushWithGC.
    {
        BbVer4Dict *rDict2 = bb_ver4_open(dictDir.c_str(), true);
        assert(rDict2 != nullptr);
        assert(!bb_ver4_is_corrupted(rDict2));
        auto rProb = [&](const std::string &w) {
            auto cps = toCodePoints(w);
            return bb_ver4_get_probability(rDict2, cps.data(), cps.size());
        };
        auto rBgProb = [&](const std::string &p, const std::string &w) {
            auto pc = toCodePoints(p);
            auto wc = toCodePoints(w);
            return bb_ver4_get_bigram_probability(rDict2, pc.data(), pc.size(), false, wc.data(), wc.size());
        };

        assert(rProb("app") == 155);
        assert(rProb("apple") == 120);
        assert(rProb("application") == 110);
        assert(rProb("banana") == 90);
        assert(rProb("zebra") == 140);
        assert(rProb("band") == NOT_A_PROBABILITY);
        assert(rProb("bandana") == NOT_A_PROBABILITY);
        assert(rBgProb("apple", "banana") == 180);
        assert(rBgProb("banana", "zebra") == 195);

        // Mutate in Rust: add "delta", remove "banana", flushWithGC in Rust.
        auto deltaCps = toCodePoints("delta");
        assert(bb_ver4_add_unigram(rDict2, deltaCps.data(), deltaCps.size(), 130,
                nullptr, 0, 0, false, false, false, NOT_A_TIMESTAMP, 0));
        auto bananaCps = toCodePoints("banana");
        assert(bb_ver4_remove_unigram(rDict2, bananaCps.data(), bananaCps.size()));
        assert(bb_ver4_flush_with_gc(rDict2, dictDir.c_str()));
        bb_ver4_close(rDict2);
    }

    // 5. C++ opens Rust-GC'd Ver4 dictionary and verifies compaction & stale bigram purge.
    {
        auto cppDict2 = DictionaryStructureWithBufferPolicyFactory::newPolicyForExistingDictFile(
                dictDir.c_str(), 0, 0, true);
        assert(cppDict2 != nullptr);
        assert(!cppDict2->isCorrupted());
        assert(cppGetProb(cppDict2.get(), "app") == 155);
        assert(cppGetProb(cppDict2.get(), "apple") == 120);
        assert(cppGetProb(cppDict2.get(), "application") == 110);
        assert(cppGetProb(cppDict2.get(), "zebra") == 140);
        assert(cppGetProb(cppDict2.get(), "delta") == 130);
        assert(cppGetProb(cppDict2.get(), "banana") == NOT_A_PROBABILITY);
        assert(cppGetBigramProb(cppDict2.get(), "apple", "banana") == NOT_A_PROBABILITY);
        const WordProperty appProp = cppDict2->getWordProperty(CodePointArrayView(toCodePoints("app")));
        assert(appProp.getUnigramProperty().getShortcuts().size() == 1);
        assert(*appProp.getUnigramProperty().getShortcuts()[0].getTargetCodePoints() == toCodePoints("application"));
    }

    // 6. Decaying dictionary C++ <-> Rust parity test
    const std::string decayDir = baseDir + "/ver4_decay_dict";
    assert(bb_ver4_create_empty_dict_file(decayDir.c_str(), FormatUtils::VERSION_403, "id", true, true));
    {
        auto cppDecay = DictionaryStructureWithBufferPolicyFactory::newPolicyForExistingDictFile(
                decayDir.c_str(), 0, 0, true);
        assert(cppDecay != nullptr);
        const auto *decayAttrs = cppDecay->getHeaderStructurePolicy()->getAttributeMap();
        assert(HeaderReadWriteUtils::readBoolAttributeValue(decayAttrs, "USES_FORGETTING_CURVE", false));
        assert(HeaderReadWriteUtils::readBoolAttributeValue(decayAttrs, "HAS_HISTORICAL_INFO", false));
        const NgramContext emptyCtx;
        assert(cppDecay->updateEntriesForWordWithNgramContext(
                &emptyCtx, CodePointArrayView(toCodePoints("terima")), true, HistoricalInfo(t0, 0, 2)));
        const auto terimaCps = toCodePoints("terima");
        const NgramContext terimaCtx(terimaCps.data(), terimaCps.size(), false);
        assert(cppDecay->updateEntriesForWordWithNgramContext(
                &terimaCtx, CodePointArrayView(toCodePoints("kasih")), true, HistoricalInfo(t0, 0, 2)));
        assert(cppDecay->flush(decayDir.c_str()));

        const int cppUnigramProb = cppGetProb(cppDecay.get(), "terima");
        const int cppBigramProb = cppGetBigramProb(cppDecay.get(), "terima", "kasih");
        assert(cppUnigramProb > 0);
        assert(cppBigramProb > 0);

        BbVer4Dict *rDecay = bb_ver4_open(decayDir.c_str(), true);
        assert(rDecay != nullptr);
        auto tc = toCodePoints("terima");
        auto kc = toCodePoints("kasih");
        const int rustUnigramProb = bb_ver4_get_probability(rDecay, tc.data(), tc.size());
        const int rustBigramProb = bb_ver4_get_bigram_probability(
                rDecay, tc.data(), tc.size(), false, kc.data(), kc.size());
        assert(rustUnigramProb == cppUnigramProb);
        assert(rustBigramProb == cppBigramProb);
        bb_ver4_close(rDecay);
    }

    FileUtils::removeDirAndFiles(dictDir.c_str());
    FileUtils::removeDirAndFiles(decayDir.c_str());
    std::cout << "Phase 6 C++ <-> Rust Ver4 binary round-trip & GC parity tests PASSED!\n";
    return 0;
}
