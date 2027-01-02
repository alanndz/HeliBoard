// SPDX-License-Identifier: GPL-3.0-only
// Host C++ <-> Rust FFI parity test suite for BiancaBoard Phase 2 modules.

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <vector>

#include "biancaboard_rust_ffi.h"
#include "defines.h"
#include "dictionary/header/header_policy.h"
#include "dictionary/property/historical_info.h"
#include "dictionary/utils/entry_counters.h"
#include "dictionary/utils/forgetting_curve_utils.h"
#include "dictionary/utils/probability_utils.h"
#include "suggest/policyimpl/utils/damerau_levenshtein_edit_distance_policy.h"
#include "suggest/policyimpl/utils/edit_distance.h"
#include "utils/autocorrection_threshold_utils.h"
#include "utils/char_utils.h"
#include "utils/time_keeper.h"

using namespace latinime;

static int g_failures = 0;

#define CHECK_EQ(expected, actual)                                                                 \
    do {                                                                                           \
        auto _e = (expected);                                                                      \
        auto _a = (actual);                                                                        \
        if (!(_e == _a)) {                                                                         \
            std::fprintf(stderr, "FAIL %s:%d: expected %ld, got %ld\n", __FILE__, __LINE__,        \
                    static_cast<long>(_e), static_cast<long>(_a));                                 \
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

#define CHECK_FLOAT_NEAR(expected, actual, eps)                                                    \
    do {                                                                                           \
        float _e = (expected);                                                                     \
        float _a = (actual);                                                                       \
        if (std::fabs(_e - _a) > (eps)) {                                                          \
            std::fprintf(stderr, "FAIL %s:%d: expected %.6f, got %.6f\n", __FILE__, __LINE__, _e,  \
                    _a);                                                                           \
            ++g_failures;                                                                          \
        }                                                                                          \
    } while (0)

static float calcEditDistancePolicy(const std::vector<int> &a, const std::vector<int> &b) {
    DamerauLevenshteinEditDistancePolicy policy(a.data(), static_cast<int>(a.size()), b.data(),
            static_cast<int>(b.size()));
    return EditDistance::getEditDistance(&policy);
}

static void testCharUtils() {
    CHECK_TRUE(CharUtils::isAsciiUpper('A'));
    CHECK_TRUE(CharUtils::isAsciiUpper('Z'));
    CHECK_TRUE(!CharUtils::isAsciiUpper('a'));
    CHECK_TRUE(!CharUtils::isAsciiUpper(0x00C0));
    CHECK_TRUE(!CharUtils::isAsciiUpper(0x0410));

    CHECK_EQ('a', CharUtils::toLowerCase('A'));
    CHECK_EQ('z', CharUtils::toLowerCase('Z'));
    CHECK_EQ(0x00E0, CharUtils::toLowerCase(0x00C0));
    CHECK_EQ(0x0430, CharUtils::toLowerCase(0x0410));
    CHECK_EQ(0x1F36A, CharUtils::toLowerCase(0x1F36A));

    CHECK_EQ('a', CharUtils::toBaseLowerCase(0x00C0));
    CHECK_EQ('a', CharUtils::toBaseLowerCase(0x00E0));
    CHECK_EQ('s', CharUtils::toBaseCodePoint(0x00DF));
    CHECK_EQ('O', CharUtils::toBaseCodePoint(0x00D8));
    CHECK_EQ(NOT_A_CODE_POINT, CharUtils::toBaseCodePoint(NOT_A_CODE_POINT));
    CHECK_EQ(0x0430, CharUtils::toBaseLowerCase(0x0410));

    CHECK_TRUE(CharUtils::isIntentionalOmissionCodePoint('\''));
    CHECK_TRUE(CharUtils::isIntentionalOmissionCodePoint('-'));
    CHECK_TRUE(!CharUtils::isIntentionalOmissionCodePoint('a'));

    CHECK_EQ(0, CharUtils::isInUnicodeSpace(NOT_A_CODE_POINT));
    CHECK_EQ(0, CharUtils::isInUnicodeSpace(CODE_POINT_BEGINNING_OF_SENTENCE));
    CHECK_EQ(1, CharUtils::isInUnicodeSpace('a'));
    CHECK_EQ(1, CharUtils::isInUnicodeSpace(0x1F36A));

    int buf[5] = {'h', 'e', 'l', 0, 0};
    CHECK_EQ(3, CharUtils::getCodePointCount(5, buf));
    int withBos = CharUtils::attachBeginningOfSentenceMarker(buf, 3, 5);
    CHECK_EQ(4, withBos);
    CHECK_EQ(CODE_POINT_BEGINNING_OF_SENTENCE, buf[0]);
    CHECK_EQ('h', buf[1]);
    int removed = CharUtils::removeBeginningOfSentenceMarker(buf, withBos);
    CHECK_EQ(3, removed);
    CHECK_EQ('h', buf[0]);

    int spaces[4] = {'a', ' ', 'b', ' '};
    CHECK_EQ(2, CharUtils::getSpaceCount(spaces, 4));
}

static void testEditDistanceAndAutocorrection() {
    CHECK_FLOAT_NEAR(0.0f, calcEditDistancePolicy({}, {}), 1e-6f);
    CHECK_FLOAT_NEAR(0.0f, calcEditDistancePolicy({1, 2, 3}, {1, 2, 3}), 1e-6f);
    CHECK_FLOAT_NEAR(1.0f, calcEditDistancePolicy({1}, {}), 1e-6f);
    CHECK_FLOAT_NEAR(5.0f, calcEditDistancePolicy({}, {1, 2, 3, 4, 5}), 1e-6f);
    CHECK_FLOAT_NEAR(1.0f, calcEditDistancePolicy({1, 2}, {2, 1}), 1e-6f);
    CHECK_FLOAT_NEAR(2.0f, calcEditDistancePolicy({1, 2, 3, 4}, {2, 1, 4, 3}), 1e-6f);

    std::vector<int> a = {'t', 'e', 'h'};
    std::vector<int> b = {'t', 'h', 'e'};
    CHECK_EQ(1, AutocorrectionThresholdUtils::editDistance(a.data(), 3, b.data(), 3));

    std::vector<int> c = {'h', 'a', 'l', 'o'};
    CHECK_FLOAT_NEAR(1.0f,
            AutocorrectionThresholdUtils::calcNormalizedScore(c.data(), 4, c.data(), 4, 1000000),
            1e-6f);
    std::vector<int> d = {'a', 'h', 'l', 'o'};
    CHECK_FLOAT_NEAR(0.6f,
            AutocorrectionThresholdUtils::calcNormalizedScore(d.data(), 4, c.data(), 4, 800000),
            1e-6f);
    CHECK_FLOAT_NEAR(0.0f,
            AutocorrectionThresholdUtils::calcNormalizedScore(nullptr, 0, c.data(), 4, 800000),
            1e-6f);
}

static void testProbabilityUtils() {
    CHECK_EQ(MAX_PROBABILITY, ProbabilityUtils::encodeRawProbability(1.0f));
    CHECK_EQ(MAX_PROBABILITY - 9, ProbabilityUtils::encodeRawProbability(0.5f));
    CHECK_EQ(0, ProbabilityUtils::encodeRawProbability(0.0f));
    CHECK_EQ(42, ProbabilityUtils::backoff(42));
    CHECK_TRUE(ProbabilityUtils::computeProbabilityForBigram(100, 15) >
            ProbabilityUtils::computeProbabilityForBigram(100, 0));
}

static void testForgettingCurveParity() {
    // Exhaustive verification of all 4 x 16 x 32 = 2048 table entries against reference formula.
    for (int tableId = 0; tableId < 4; ++tableId) {
        for (int level = 0; level <= 15; ++level) {
            auto baseProb = [](int tid, int lvl) -> int {
                if (tid == 0) return 127 / (1 << (15 - lvl));
                if (tid == 1) return 8 * (lvl + 1);
                if (tid == 2) return 9 * (lvl + 1);
                if (tid == 3) return 10 * (lvl + 1);
                return NOT_A_PROBABILITY;
            };
            const float initP = static_cast<float>(baseProb(tableId, level));
            const float endP = static_cast<float>(baseProb(tableId, level - 1));
            for (int step = 0; step <= 31; ++step) {
                int expected = NOT_A_PROBABILITY;
                if (level >= 2) {
                    const float p = initP * std::pow(initP / endP, -1.0f * step / 32.0f);
                    expected = std::isnan(p) ? 1 : std::min(std::max(static_cast<int>(p), 1), 255);
                }
                const int actual = bb_forgetting_curve_table_probability(tableId, level, step);
                CHECK_EQ(expected, actual);
            }
        }
    }

    // Exercise C++ ForgettingCurveUtils delegating to Rust.
    TimeKeeper::startTestModeWithForceCurrentTime(100000);
    const HistoricalInfo orig;
    const HistoricalInfo added(100000, 0, 1);
    const HistoricalInfo updated =
            ForgettingCurveUtils::createUpdatedHistoricalInfo(&orig, 120, &added, nullptr);
    CHECK_EQ(100000, updated.getTimestamp());
    CHECK_EQ(2, updated.getLevel());
    CHECK_EQ(0, updated.getCount());
    CHECK_TRUE(ForgettingCurveUtils::needsToKeep(&updated, nullptr));

    TimeKeeper::startTestModeWithForceCurrentTime(100000 + 15 * 24 * 60 * 60);
    const HistoricalInfo saved = ForgettingCurveUtils::createHistoricalInfoToSave(&updated, nullptr);
    CHECK_EQ(1, saved.getLevel());

    CHECK_EQ(8, ForgettingCurveUtils::getProbabilityBiasForNgram(2));
    CHECK_EQ(120, ForgettingCurveUtils::getEntryCountHardLimit(100));
    TimeKeeper::stopTestMode();
}

int main() {
    testCharUtils();
    testEditDistanceAndAutocorrection();
    testProbabilityUtils();
    testForgettingCurveParity();

    if (g_failures > 0) {
        std::fprintf(stderr, "Phase 2 host FFI parity tests FAILED with %d errors.\n", g_failures);
        return 1;
    }
    std::printf("Phase 2 host FFI parity tests PASSED (CharUtils, EditDistance, Autocorrection, "
                "ProbabilityUtils, ForgettingCurveUtils [2048 table entries]).\n");
    return 0;
}
