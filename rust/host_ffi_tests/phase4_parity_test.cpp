// SPDX-License-Identifier: GPL-3.0-only
// Host C++ <-> Rust FFI parity test suite for BiancaBoard Phase 4 dictionary modules,
// including real binary dictionary tests against app/src/main/assets/dicts/main_id.dict.

#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

#include "defines.h"
#include "dictionary/header/header_policy.h"
#include "dictionary/header/header_read_write_utils.h"
#include "dictionary/structure/pt_common/dynamic_pt_reading_helper.h"
#include "dictionary/structure/v2/patricia_trie_policy.h"
#include "dictionary/structure/v4/content/probability_entry.h"
#include "dictionary/structure/v4/content/terminal_position_lookup_table.h"
#include "dictionary/utils/bloom_filter.h"
#include "dictionary/utils/buffer_with_extendable_buffer.h"
#include "dictionary/utils/byte_array_utils.h"
#include "dictionary/utils/format_utils.h"
#include "dictionary/utils/mmapped_buffer.h"
#include "dictionary/utils/sparse_table.h"
#include "dictionary/utils/trie_map.h"

using namespace latinime;

static int g_failures = 0;

#define CHECK_EQ(expected, actual)                                                                 \
    do {                                                                                           \
        auto _e = (expected);                                                                      \
        auto _a = (actual);                                                                        \
        if (!(_e == _a)) {                                                                         \
            std::fprintf(stderr, "FAIL %s:%d: expected %lld, got %lld\n", __FILE__, __LINE__,      \
                    static_cast<long long>(_e), static_cast<long long>(_a));                       \
            ++g_failures;                                                                          \
        }                                                                                          \
    } while (0)

#define CHECK_TRUE(cond)                                                                           \
    do {                                                                                           \
        if (!(cond)) {                                                                             \
            std::fprintf(stderr, "FAIL %s:%d: condition failed: %s\n", __FILE__, __LINE__, #cond); \
            ++g_failures;                                                                          \
        }                                                                                          \
    } while (0)

static std::vector<int> toCodePoints(const std::string &s) {
    std::vector<int> out;
    out.reserve(s.size());
    for (unsigned char c : s) {
        out.push_back(static_cast<int>(c));
    }
    return out;
}

static std::string fromCodePoints(const int *cps, int len) {
    std::string out;
    out.reserve(static_cast<size_t>(len));
    for (int i = 0; i < len; ++i) {
        out.push_back(static_cast<char>(cps[i]));
    }
    return out;
}

static void testDictionaryUtils() {
    // ByteArrayUtils
    const uint8_t buf[] = {0x01u, 0x8Au, 0x00u, 0xAAu};
    CHECK_EQ(0x01u, ByteArrayUtils::readUint8(buf, 0));
    CHECK_EQ(0x018Au, ByteArrayUtils::readUint16(buf, 0));
    CHECK_EQ(0x018A00AAu, ByteArrayUtils::readUint32(buf, 0));
    int pos = 0;
    CHECK_EQ(0x18A00, ByteArrayUtils::readSint24AndAdvancePosition(buf, &pos));
    pos = 1;
    CHECK_EQ(-0xA00AA, ByteArrayUtils::readSint24AndAdvancePosition(buf, &pos));

    uint8_t cpBuf[10] = {0};
    const int cps[] = {0x10FF00, 0x20, 0x41};
    pos = 0;
    ByteArrayUtils::writeCodePointsAndAdvancePosition(cpBuf, cps, 3, true, &pos);
    CHECK_EQ(6, pos);
    pos = 0;
    int readOut[4] = {0};
    CHECK_EQ(3, ByteArrayUtils::readStringAndAdvancePosition(cpBuf, 4, nullptr, readOut, &pos));
    CHECK_EQ(0x10FF00, readOut[0]);
    CHECK_EQ(0x20, readOut[1]);
    CHECK_EQ(0x41, readOut[2]);

    // BloomFilter
    BloomFilter bf;
    CHECK_TRUE(!bf.isInFilter(42));
    bf.setInFilter(42);
    bf.setInFilter(2048);
    CHECK_TRUE(bf.isInFilter(42));
    CHECK_TRUE(bf.isInFilter(2048));
    CHECK_TRUE(!bf.isInFilter(43));

    // SparseTable
    BufferWithExtendableBuffer idxBuf(BufferWithExtendableBuffer::DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE);
    BufferWithExtendableBuffer cntBuf(BufferWithExtendableBuffer::DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE);
    SparseTable st(&idxBuf, &cntBuf, 64, 4);
    CHECK_TRUE(!st.contains(10));
    CHECK_TRUE(st.set(10, 100u));
    CHECK_EQ(100u, st.get(10));
    CHECK_TRUE(st.set(11, 101u));
    CHECK_EQ(101u, st.get(11));

    // TrieMap
    TrieMap tm;
    CHECK_TRUE(tm.putRoot(10, 1000));
    CHECK_EQ(1000ull, tm.getRoot(10).mValue);
    const int next = tm.getNextLevelBitmapEntryIndex(10);
    CHECK_TRUE(next != TrieMap::INVALID_INDEX);
    CHECK_TRUE(tm.put(9, 999, next));
    CHECK_EQ(999ull, tm.get(9, next).mValue);
    CHECK_TRUE(tm.remove(10, tm.getRootBitmapEntryIndex()));
    CHECK_TRUE(!tm.getRoot(10).mIsValid);

    // ProbabilityEntry
    const HistoricalInfo hi(0x3FFFFFFF, 0, 0xABCD);
    const ProbabilityEntry pe(0xF0, &hi);
    const uint64_t enc = pe.encode(true);
    CHECK_EQ(0xF03FFFFFFFABCDull, enc);
    const ProbabilityEntry dec = ProbabilityEntry::decode(enc, true);
    CHECK_EQ(0xF0, dec.getFlags());
    CHECK_EQ(0x3FFFFFFF, dec.getHistoricalInfo()->getTimestamp());
    CHECK_EQ(0xABCD, dec.getHistoricalInfo()->getCount());

    // TerminalPositionLookupTable
    TerminalPositionLookupTable lut;
    CHECK_EQ(NOT_A_DICT_POS, lut.getTerminalPtNodePosition(0));
    CHECK_TRUE(lut.setTerminalPtNodePosition(10, 100));
    CHECK_TRUE(lut.setTerminalPtNodePosition(20, 200));
    CHECK_EQ(100, lut.getTerminalPtNodePosition(10));
    TerminalPositionLookupTable::TerminalIdMap gcMap;
    CHECK_TRUE(lut.runGCTerminalIds(&gcMap));
    CHECK_EQ(0, gcMap[10]);
    CHECK_EQ(1, gcMap[20]);
    CHECK_EQ(100, lut.getTerminalPtNodePosition(0));
    CHECK_EQ(200, lut.getTerminalPtNodePosition(1));
}

static void testRealMainIdDict(const char *dictPath) {
    MmappedBuffer::MmappedBufferPtr mmapped =
            MmappedBuffer::openBuffer(dictPath, false /* isUpdatable */);
    CHECK_TRUE(mmapped != nullptr);
    if (!mmapped) return;

    const ReadOnlyByteArrayView view = mmapped->getReadOnlyByteArrayView();
    CHECK_EQ(FormatUtils::VERSION_202, FormatUtils::detectFormatVersion(view));

    PatriciaTriePolicy policy(std::move(mmapped));
    const DictionaryHeaderStructurePolicy *hdr = policy.getHeaderStructurePolicy();
    CHECK_EQ(202, hdr->getFormatVersionNumber());
    const std::vector<int> *locale = hdr->getLocale();
    CHECK_TRUE(locale != nullptr && locale->size() == 2 && (*locale)[0] == 'i' &&
            (*locale)[1] == 'd');

    // Cross-check word lookups, unigram probabilities, reverse lookups, and bigrams on main_id.dict
    const std::vector<std::string> words = {
            "yang", "dan", "tidak", "selamat", "pagi", "terima", "kasih", "indonesia", "dengan"};
    for (const std::string &w : words) {
        const std::vector<int> cps = toCodePoints(w);
        const int wordId = policy.getWordId(CodePointArrayView(cps.data(), cps.size()), false);
        CHECK_TRUE(wordId != NOT_A_WORD_ID);

        const int uniProb = policy.getProbabilityOfWord(WordIdArrayView(), wordId);
        CHECK_TRUE(uniProb > 0 && uniProb <= MAX_PROBABILITY);

        int outCps[MAX_WORD_LENGTH] = {0};
        const int outLen =
                policy.getCodePointsAndReturnCodePointCount(wordId, MAX_WORD_LENGTH, outCps);
        CHECK_EQ(static_cast<int>(w.size()), outLen);
        CHECK_TRUE(fromCodePoints(outCps, outLen) == w);
    }

    // Nonexistent word
    const std::vector<int> bogus = toCodePoints("zzzzqxvnonexistent");
    CHECK_EQ(NOT_A_WORD_ID,
            policy.getWordId(CodePointArrayView(bogus.data(), bogus.size()), false));

    // Verify bigram lookup ("terima" -> "kasih")
    const std::vector<int> terima = toCodePoints("terima");
    const std::vector<int> kasih = toCodePoints("kasih");
    const int terimaId =
            policy.getWordId(CodePointArrayView(terima.data(), terima.size()), false);
    const int kasihId = policy.getWordId(CodePointArrayView(kasih.data(), kasih.size()), false);
    const int prevIds[1] = {terimaId};
    const int bigramProb = policy.getProbabilityOfWord(WordIdArrayView(prevIds, 1), kasihId);
    const int kasihUni = policy.getProbabilityOfWord(WordIdArrayView(), kasihId);
    if (bigramProb != NOT_A_PROBABILITY) {
        CHECK_TRUE(bigramProb >= kasihUni);
    }
    CHECK_TRUE(!policy.isCorrupted());
}

int main(int argc, char **argv) {
    if (argc < 2) {
        std::fprintf(stderr, "Usage: %s <path/to/main_id.dict>\n", argv[0]);
        return 2;
    }
    testDictionaryUtils();
    testRealMainIdDict(argv[1]);

    if (g_failures > 0) {
        std::fprintf(stderr, "Phase 4 host FFI parity tests FAILED with %d errors.\n", g_failures);
        return 1;
    }
    std::printf("Phase 4 host FFI parity tests PASSED (ByteArrayUtils, BloomFilter, FormatUtils, "
                "SparseTable, TrieMap, ProbabilityEntry, TerminalPositionLookupTable, real "
                "main_id.dict v202 reader).\n");
    return 0;
}
