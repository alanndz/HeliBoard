// SPDX-License-Identifier: GPL-3.0-only
// Host C++ <-> Rust FFI parity test suite for BiancaBoard Phase 3 geometry & proximity modules.

#include <cmath>
#include <cstdio>
#include <vector>

#include "defines.h"
#include "suggest/core/layout/additional_proximity_chars.h"
#include "suggest/core/layout/geometry_utils.h"
#include "suggest/core/layout/normal_distribution.h"
#include "suggest/core/layout/normal_distribution_2d.h"
#include "suggest/core/layout/proximity_info.h"
#include "suggest/core/layout/proximity_info_state.h"
#include "suggest/core/layout/proximity_info_utils.h"
#include "suggest/core/layout/touch_position_correction_utils.h"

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

#define CHECK_NEAR(expected, actual, eps)                                                          \
    do {                                                                                           \
        float _e = (expected);                                                                     \
        float _a = (actual);                                                                       \
        if (std::fabs(_e - _a) > (eps)) {                                                          \
            std::fprintf(stderr, "FAIL %s:%d: expected %.6f, got %.6f\n", __FILE__, __LINE__, _e,  \
                    _a);                                                                           \
            ++g_failures;                                                                          \
        }                                                                                          \
    } while (0)

static void testGeometryAndNormalDist() {
    CHECK_NEAR(0.0f, GeometryUtils::getAngle(0, 0, 0, 0), 1e-6f);
    CHECK_NEAR(M_PI_F / 4.0f, GeometryUtils::getAngle(1, 1, 0, 0), 1e-6f);
    CHECK_NEAR(M_PI_F, GeometryUtils::getAngle(-1, 0, 0, 0), 1e-6f);
    CHECK_NEAR(ROUND_FLOAT_10000(M_PI_F / 6.0f),
            GeometryUtils::getAngleDiff(M_PI_F / 3.0f, M_PI_F / 2.0f), 1e-5f);
    CHECK_EQ(5, GeometryUtils::getDistanceInt(0, 0, 3, 4));
    CHECK_EQ(500, GeometryUtils::getDistanceInt(0, 0, 300, -400));

    NormalDistribution2D dist(0.0f, 100.0f, 0.0f, 10.0f, 0.0f);
    CHECK_TRUE(dist.getProbabilityDensity(10.0f, 10.0f) >=
            dist.getProbabilityDensity(20.0f, 20.0f));
    CHECK_TRUE(dist.getProbabilityDensity(20.0f, 10.0f) >=
            dist.getProbabilityDensity(10.0f, 20.0f));

    NormalDistribution2D rotated(0.0f, 100.0f, 0.0f, 10.0f, static_cast<float>(M_PI_2));
    CHECK_NEAR(dist.getProbabilityDensity(10.0f, -20.0f),
            rotated.getProbabilityDensity(20.0f, 10.0f), 1e-4f);

    CHECK_NEAR(0.0f, TouchPositionCorrectionUtils::getSweetSpotFactor(true, -0.1f), 1e-6f);
    CHECK_NEAR(0.24f, TouchPositionCorrectionUtils::getSweetSpotFactor(true, 0.25f), 1e-6f);
    CHECK_NEAR(1.20f, TouchPositionCorrectionUtils::getSweetSpotFactor(true, 1.5f), 1e-6f);

    std::vector<int> enLocale = {'e', 'n', '_', 'U', 'S'};
    CHECK_EQ(4, AdditionalProximityChars::getAdditionalCharsSize(&enLocale, 'a'));
    const int *extra = AdditionalProximityChars::getAdditionalChars(&enLocale, 'a');
    CHECK_TRUE(extra != nullptr && extra[0] == 'e');
}

static void testProximityInfoAndState() {
    std::vector<int> prox(3 * 2 * MAX_PROXIMITY_CHARS_SIZE, NOT_A_CODE_POINT);
    prox[0] = 'a';
    prox[1] = 's';
    prox[MAX_PROXIMITY_CHARS_SIZE + 0] = 's';
    prox[MAX_PROXIMITY_CHARS_SIZE + 1] = 'a';
    prox[MAX_PROXIMITY_CHARS_SIZE + 2] = 'd';
    prox[2 * MAX_PROXIMITY_CHARS_SIZE + 0] = 'd';
    prox[2 * MAX_PROXIMITY_CHARS_SIZE + 1] = 's';
    for (int c = 0; c < 3; ++c) {
        prox[(3 + c) * MAX_PROXIMITY_CHARS_SIZE] = KEYCODE_SPACE;
    }
    const int keyXs[4] = {0, 100, 200, 0};
    const int keyYs[4] = {0, 0, 0, 100};
    const int keyWs[4] = {100, 100, 100, 300};
    const int keyHs[4] = {100, 100, 100, 100};
    const int keyCps[4] = {'A', 's', 'd', KEYCODE_SPACE};
    const float ssXs[4] = {50.0f, 150.0f, 250.0f, 150.0f};
    const float ssYs[4] = {50.0f, 50.0f, 50.0f, 150.0f};
    const float ssRs[4] = {40.0f, 40.0f, 40.0f, 40.0f};

    ProximityInfo info(300, 200, 3, 2, 100, 100, prox.data(), static_cast<int>(prox.size()), 4,
            keyXs, keyYs, keyWs, keyHs, keyCps, ssXs, ssYs, ssRs);

    CHECK_EQ(0, info.getKeyIndexOf('a'));
    CHECK_EQ(0, info.getKeyIndexOf('A'));
    CHECK_EQ('a', info.getCodePointOf(0));
    CHECK_EQ('A', info.getOriginalCodePointOf(0));
    CHECK_EQ(100, info.getKeyKeyDistanceG(0, 1));
    CHECK_TRUE(info.hasSpaceProximity(150, 150));
    CHECK_TRUE(!info.hasSpaceProximity(50, 50));

    ProximityInfoState state;
    std::vector<int> enLocale = {'e', 'n'};
    const int codes[2] = {'a', 's'};
    const int xs[2] = {55, 145};
    const int ys[2] = {50, 50};
    state.initInputParams(0, 2.0f, &info, codes, 2, xs, ys, nullptr, nullptr, false, &enLocale);

    CHECK_EQ(2, state.size());
    CHECK_TRUE(state.isUsed());
    CHECK_TRUE(state.touchPositionCorrectionEnabled());
    CHECK_TRUE(state.sameAsTyped(codes, 2));
    CHECK_EQ('A', state.getPrimaryOriginalCodePointAt(0));
    CHECK_EQ(MATCH_CHAR, state.getProximityType(0, 'a', true));
    int proxIdx = -1;
    CHECK_EQ(PROXIMITY_CHAR, state.getProximityType(0, 's', true, &proxIdx));
    CHECK_EQ(1, proxIdx);
    CHECK_EQ(ADDITIONAL_PROXIMITY_CHAR, state.getProximityType(0, 'e', true));
    CHECK_EQ(SUBSTITUTION_CHAR, state.getProximityType(0, 'z', true));

    // Geometric swipe mode across 'a' -> 's' -> 'd'
    const int gXs[5] = {50, 100, 150, 200, 250};
    const int gYs[5] = {50, 50, 50, 50, 50};
    const int gTs[5] = {0, 50, 100, 150, 200};
    state.initInputParams(0, 2.0f, &info, nullptr, 5, gXs, gYs, gTs, nullptr, true, &enLocale);
    CHECK_TRUE(state.size() >= 2);
    CHECK_EQ(MATCH_CHAR, state.getProximityTypeG(0, 'a'));
    int mps[MAX_WORD_LENGTH] = {0};
    const float mpsProb = state.getMostProbableString(mps);
    CHECK_TRUE(std::isfinite(mpsProb));
}

int main() {
    testGeometryAndNormalDist();
    testProximityInfoAndState();

    if (g_failures > 0) {
        std::fprintf(stderr, "Phase 3 host FFI parity tests FAILED with %d errors.\n", g_failures);
        return 1;
    }
    std::printf("Phase 3 host FFI parity tests PASSED (GeometryUtils, NormalDistribution2D, "
                "TouchPositionCorrection, AdditionalProximityChars, ProximityInfo, "
                "ProximityInfoState).\n");
    return 0;
}
