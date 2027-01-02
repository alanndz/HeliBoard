# BiancaBoard Native Core Rust Migration Status (Phases 1–5)

- **Branch:** `feat/rust-core-migration` (branched from `9e9f6e84`; `main` at `a77e4b21` and `feat/bb10-theme` at `6032fa13` untouched)
- **Crate:** `rust/biancaboard-core` (`crate-type = ["cdylib", "staticlib", "rlib"]`)
- **C ABI Header:** `app/src/main/jni/src/biancaboard_rust_ffi.h` (154 `extern "C"` functions)
- **Native Build Integration:** `app/src/main/jni/Android.mk` links `libbiancaboard_core.a` (`PREBUILT_STATIC_LIBRARY`) directly into `libjni_latinime.so` with `-ffunction-sections -fdata-sections -Wl,--gc-sections -Wl,--exclude-libs,libbiancaboard_core.a -Wl,--strip-all`
- **Rust Codebase:** 12 source modules, 11,547 lines of safe Rust, **0** `.unwrap()` or `.expect()` calls outside `#[cfg(test)]`, `panic = "abort"` enabled in release profile
- **Toolchain Verified:** `rustc 1.101.0` / `cargo 1.101.0`, `cargo-ndk` + Android NDK 28 across all 4 ABIs (`arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`)

---

## Executive Summary by Phase

| Phase | Scope | Commit | Rust Module(s) | C ABI Exports | Status |
| --- | --- | --- | --- | ---: | --- |
| **Phase 1** | Clipboard privacy detector (`cdylib` JNI + `cargo-ndk` CI) | `9e9f6e84` | `lib.rs` | 1 JNI (`Java_…_nativeIsSensitiveText`) | Completed |
| **Phase 2** | `staticlib` FFI foundation, `Android.mk` + CI wiring, leaf utilities | `463e5605` | `defines.rs`, `char_utils.rs`, `edit_distance.rs`, `probability_utils.rs`, `forgetting_curve.rs` | 25 | Completed & Verified |
| **Phase 3** | Geometry, 1D/2D normal distributions, sweet-spot correction, full proximity layout engine, `.so` linker size optimization | `64496db2` | `geometry.rs`, `proximity.rs` | 53 | Completed & Verified |
| **Phase 4** | Bounds-checked dictionary binary utilities, header parser, Patricia trie v2/v4 readers, real `main_id.dict` (v202) reader | `7f382e9c` | `dict_utils.rs`, `dict_reader.rs` | 30 | Completed & Verified |
| **Phase 5** | Digraph & error-type rules, typing scoring/traversal/weighting, `DicNode` comparison & bigram improbability, output filtering/confidence, bounded `SuggestionResults`, and complete pure-Rust V2 typing suggest/autocorrection/prediction engine | `0145a0b2` | `suggest_policy.rs`, `suggest_engine.rs` | 46 | Completed & Verified |

Total exported C ABI functions in `app/src/main/jni/src/biancaboard_rust_ffi.h`: **154** (plus 1 Android JNI symbol in `libbiancaboard_core.so`).

---

## Detailed Module Inventory

### Migrated to Safe Rust (`rust/biancaboard-core/src/`)

| Rust Module | Lines | Migrated C++ Origin(s) | C++ Delegation Surface |
| --- | ---: | --- | --- |
| `lib.rs` | 487 | `ClipboardPrivacyUtils.kt` (Phase 1) | Direct Kotlin JNI (`ClipboardPrivacyNative.kt`) |
| `defines.rs` | 42 | `defines.h` | Shared numeric constants |
| `char_utils.rs` | 692 | `utils/char_utils.{h,cpp}` (exact 972-entry `SORTED_CHAR_MAP` & 1280-entry `BASE_CHARS` tables) | `char_utils.h`, `char_utils.cpp` -> `bb_char_*` (11 symbols) |
| `edit_distance.rs` | 256 | `suggest/policyimpl/utils/{edit_distance.h, damerau_levenshtein_edit_distance_policy.h}`, `utils/autocorrection_threshold_utils.cpp` | `damerau_levenshtein_edit_distance_policy.h`, `autocorrection_threshold_utils.cpp` -> `bb_edit_distance_*`, `bb_autocorrection_*` (3 symbols) |
| `probability_utils.rs` | 81 | `dictionary/utils/probability_utils.{h,cpp}` | `probability_utils.h` -> `bb_probability_*` (3 symbols) |
| `forgetting_curve.rs` | 467 | `dictionary/utils/forgetting_curve_utils.{h,cpp}` (full 2048-entry table + historical info decay) | `forgetting_curve_utils.h`, `forgetting_curve_utils.cpp` -> `bb_forgetting_curve_*` (8 symbols) |
| `geometry.rs` | 395 | `suggest/core/layout/{geometry_utils.h, normal_distribution.h, normal_distribution_2d.h, touch_position_correction_utils.h, additional_proximity_chars.{h,cpp}}` | All 5 headers + `additional_proximity_chars.cpp` -> `bb_geom_*`, `bb_normal_dist_*`, `bb_touch_*`, `bb_additional_proximity_chars_*` (10 symbols) |
| `proximity.rs` | 2,627 | `suggest/core/layout/{proximity_info_params.*, proximity_info.*, proximity_info_state.*, proximity_info_state_utils.*, proximity_info_utils.h}` | Opaque `BbProximityInfo` & `BbProximityInfoState` handles owned by C++ RAII wrappers -> `bb_proximity_info_*`, `bb_proximity_state_*` (43 symbols) |
| `dict_utils.rs` | 1,931 | `dictionary/utils/{byte_array_utils.*, bloom_filter.h, format_utils.*, buffer_with_extendable_buffer.*, sparse_table.*, trie_map.*}`, `dictionary/structure/v4/content/{probability_entry.h, terminal_position_lookup_table.*}` | `byte_array_utils.h`, `bloom_filter.h`, `format_utils.cpp`, `sparse_table.cpp`, `trie_map.cpp`, `probability_entry.h` -> `bb_byte_*`, `bb_bloom_*`, `bb_format_*`, `bb_sparse_table_*`, `bb_trie_map_*`, `bb_prob_entry_*` (18 symbols) |
| `dict_reader.rs` | 1,297 | `dictionary/header/{header_read_write_utils.*, header_policy.*}`, `dictionary/structure/pt_common/{patricia_trie_reading_utils.*, dynamic_pt_reading_utils.*, bigram/bigram_list_read_write_utils.*, shortcut/shortcut_list_reading_utils.*}`, `dictionary/structure/v2/{ver2_patricia_trie_node_reader.*, ver2_pt_node_array_reader.*, patricia_trie_policy.*}` | `header_read_write_utils.cpp`, `patricia_trie_reading_utils.cpp`, `dynamic_pt_reading_utils.cpp`, `bigram_list_read_write_utils.cpp`, `ver2_patricia_trie_node_reader.cpp`, `patricia_trie_policy.cpp` -> `bb_header_*`, `bb_pt_*`, `bb_dyn_pt_*`, `bb_bigram_*`, `bb_v2_*` (12 symbols) |
| `suggest_policy.rs` | 1,456 | `suggest/core/dictionary/{digraph_utils.*, error_type_utils.*}`, `suggest/policyimpl/typing/{scoring_params.*, typing_scoring.*, typing_traversal.*, typing_weighting.*}`, `suggest/core/policy/weighting.*`, `suggest/core/dicnode/{dic_node.h, dic_node_utils.*}`, `suggest/core/result/{suggested_word.h, suggestion_results.*, suggestions_output_utils.*}` | `digraph_utils.cpp`, `error_type_utils.h`, `typing_scoring.h`, `typing_traversal.h`, `typing_weighting.{h,cpp}`, `weighting.cpp`, `dic_node.h`, `dic_node_utils.cpp`, `suggestions_output_utils.cpp`, `suggestion_results.{h,cpp}` -> `bb_digraph_*`, `bb_error_*`, `bb_typing_*`, `bb_weighting_*`, `bb_dic_node_*`, `bb_output_*`, `bb_suggestion_results_*` (43 symbols) |
| `suggest_engine.rs` | 1,816 | `suggest/core/suggest.cpp`, `suggest/core/dicnode/{dic_node_priority_queue.h, dic_nodes_cache.*}`, `suggest/core/dictionary/{dictionary.cpp, dictionary_utils.cpp}` | Standalone panic-free V2 typing suggest, autocorrection, prefix completion, multi-word space correction, next-word prediction, and exact-match max-probability engine -> `bb_v2_suggest_typing`, `bb_v2_predict_next_words`, `bb_v2_max_probability_of_exact_matches` (3 symbols) |

---

### Retained Thin C++ Shims & Rationale

To preserve 100% ABI compatibility with existing Kotlin/Java JNI signatures, optional external gesture libraries, and dynamic user-history dictionary writes, the following thin C++ shims are intentionally retained in `libjni_latinime.so`:

1. **JNI Boundary Glue (`app/src/main/jni/jni_common.cpp`, `com_android_inputmethod_latin_{BinaryDictionary,BinaryDictionaryUtils,DicTraverseSession}.cpp`, `com_android_inputmethod_keyboard_ProximityInfo.cpp`, `utils/jni_data_utils.h`, `utils/log_utils.h`):**
   - Required to preserve exact `JNI_OnLoad` registration and Java/Kotlin native method signatures (`BinaryDictionary`, `BinaryDictionaryUtils`, `DicTraverseSession`, `ProximityInfo`) without breaking any Java/Kotlin callers or ProGuard keep rules.
2. **OS Memory Mapping & File Descriptors (`dictionary/utils/{mmapped_buffer.*, file_utils.*}`, `utils/time_keeper.cpp`):**
   - Thin POSIX `mmap`/`munmap`/`open`/`fstat` and wall-clock wrappers interfacing with Android asset file descriptors passed from Java (`AssetFileDescriptor`).
3. **Mutable Dynamic Dictionary Writing & Legacy v402 User-History Formats (`dictionary/structure/v4/**`, `dictionary/structure/pt_common/dynamic_pt_updating_helper.*`, `dictionary/utils/dict_file_writing_utils.*`, `dictionary/header/header_policy.cpp`):**
   - Android dynamic personal/user-history dictionaries mutate v402/v403 files in-place (`addUnigramEntry`, `addNgramEntry`, `flushWithGC`). Core binary primitives (`ByteArrayUtils`, `BloomFilter`, `FormatUtils`, `SparseTable`, `TrieMap`, `ProbabilityEntry`, `ForgettingCurveUtils`, `DynamicPtReadingUtils`, `HeaderReadWriteUtils`) all delegate into Rust while retaining C++ file-flushing orchestration for full compatibility with existing user history files.
4. **C++ Session & Optional Gesture Policy Hook (`suggest/core/suggest.cpp`, `suggest/core/session/dic_traverse_session.*`, `suggest/policyimpl/gesture/gesture_suggest_policy_factory.*`):**
   - Preserves the optional external swipe/gesture library factory hook (`GestureSuggestPolicyFactory`) and continuous-suggestion session lifecycle while delegating all typing scoring, traversal predicates, weighting, `DicNode` comparison, output filtering, and bounded `SuggestionResults` storage to Rust.

---

## Verification & Test Summary

### 1. Rust Unit Tests (`cargo test --manifest-path rust/biancaboard-core/Cargo.toml`)
- **37 / 37 passed** (0 failed, 0 ignored)
- Covers:
  - Phase 1 clipboard privacy detection (6 tests: OTP, Luhn cards, JWT, PEM/SSH/PGP keys, Bearer/API secrets, safe text)
  - Phase 2 `char_utils`, `edit_distance`, `probability_utils`, `forgetting_curve` (13 tests)
  - Phase 3 `geometry`, `proximity` info & state (5 tests)
  - Phase 4 `dict_utils`, `dict_reader`, truncated/corrupted binary fuzz resilience, and real `app/src/main/assets/dicts/main_id.dict` (1,730,052 bytes, format v202) header, exact lookup, reverse lookup, and bigram verification (9 tests)
  - Phase 5 `suggest_policy`, `BbSuggestionResults`, and real `app/src/main/assets/dicts/main_id.dict` end-to-end typing suggestions, omission/transposition/insertion autocorrection, prefix completion, multi-word space omission (`terimakasih` -> `terima kasih`), next-word prediction (`terima` -> `kasih`), and case-insensitive exact-match probability (4 tests)

### 2. Host C++ ↔ Rust FFI Parity Suites (`python3 rust/host_ffi_tests/run_tests.py`)
All 4 compiled native C++ host test binaries linking against `rust/biancaboard-core/target/release/libbiancaboard_core.a` pass with zero failures:
- `rust/host_ffi_tests/phase2_parity_test.cpp`: `CharUtils`, `EditDistance`, `AutocorrectionThresholdUtils`, `ProbabilityUtils`, `ForgettingCurveUtils` (full 2048-entry table parity)
- `rust/host_ffi_tests/phase3_parity_test.cpp`: `GeometryUtils`, `NormalDistribution2D`, `TouchPositionCorrectionUtils`, `AdditionalProximityChars`, `ProximityInfo`, `ProximityInfoState`
- `rust/host_ffi_tests/phase4_parity_test.cpp`: `ByteArrayUtils`, `BloomFilter`, `FormatUtils`, `SparseTable`, `TrieMap`, `ProbabilityEntry`, `TerminalPositionLookupTable`, and real `main_id.dict` via C++ `MmappedBuffer` + `PatriciaTriePolicy` vs Rust `V2DictReader`
- `rust/host_ffi_tests/phase5_parity_test.cpp`: `DigraphUtils`, `ErrorTypeUtils`, `TypingScoring`, `TypingTraversal`, `SuggestionResults`, and end-to-end C++ `Dictionary::getSuggestions` / `Dictionary::getPredictions` / `Dictionary::getMaxProbabilityOfExactMatches` vs pure-Rust `bb_v2_suggest_typing` / `bb_v2_predict_next_words` / `bb_v2_max_probability_of_exact_matches` on real `main_id.dict` (exact top-1 word and score parity verified)

### 3. Panic-Free FFI & Static Safety Audit
- Automated audit across all 12 files in `rust/biancaboard-core/src/*.rs`: **0** `.unwrap()` and **0** `.expect()` occurrences outside `#[cfg(test)]`.
- Every `extern "C"` entry point validates raw pointers for null, clamps/checks lengths before forming slices, and returns safe sentinel defaults on invalid inputs.
- Offline XML (`app/src/main/res`, `app/src/debug/res`, `app/src/debugNoMinify/res`, `AndroidManifest.xml`) and YAML (`.github/workflows/*.yml`) validation: **OK**.

---

## 4-ABI Native Library & APK Size Report

Measured from Phase 5 GitHub Actions 4-ABI debug build (`BiancaBoard-debug`, run `53300371493`, commit `0145a0b2`):

- **Zipped GitHub Actions Debug APK Artifact (`BiancaBoard-debug`):** **25,684,320 bytes (24.49 MB)** — **under 25.0 MB budget**
- **Unzipped Debug APK (`BiancaBoard_4.3-beta2-debug.apk`):** 27,994,353 bytes (26.70 MB)

| ABI | `libbiancaboard_core.so` (Raw / Compressed) | `libjni_latinime.so` (Raw / Compressed) |
| --- | ---: | ---: |
| `arm64-v8a` | 456.6 KB / 238.9 KB | 1,518.3 KB / 589.2 KB |
| `armeabi-v7a` | 309.9 KB / 198.7 KB | 962.5 KB / 463.8 KB |
| `x86` | 498.5 KB / 271.7 KB | 1,546.6 KB / 642.5 KB |
| `x86_64` | 493.4 KB / 251.2 KB | 1,535.4 KB / 604.1 KB |

*Note:* Adding `-ffunction-sections -fdata-sections` and `-Wl,--gc-sections -Wl,--exclude-libs,libbiancaboard_core.a -Wl,--strip-all` in `app/src/main/jni/Android.mk` reduced the zipped 4-ABI debug APK from 26.87 MB (Phase 2 initial link) to **24.40–24.49 MB** across Phases 3–5 while keeping `JNI_OnLoad` cleanly exported.

---

## GitHub Actions CI Run History (`feat/rust-core-migration`)

| Phase | Commit | `build-test-auto.yml` (Test build) | `build-debug-apk.yml` (4-ABI Debug APK) | Zipped Debug APK Size |
| --- | --- | --- | --- | ---: |
| Phase 2 | `463e5605` | [53296540718](https://github.com/alanndz/HeliBoard/actions/runs/53296540718) (success) | [53296543911](https://github.com/alanndz/HeliBoard/actions/runs/53296543911) (success) | 26.87 MB (pre-strip) |
| Phase 3 | `64496db2` | [53297789217](https://github.com/alanndz/HeliBoard/actions/runs/53297789217) (success) | [53297793005](https://github.com/alanndz/HeliBoard/actions/runs/53297793005) (success) | 24.40 MB |
| Phase 4 | `7f382e9c` | [53299188893](https://github.com/alanndz/HeliBoard/actions/runs/53299188893) (success) | [53299191929](https://github.com/alanndz/HeliBoard/actions/runs/53299191929) (success) | 24.43 MB |
| Phase 5 | `0145a0b2` | [53300368862](https://github.com/alanndz/HeliBoard/actions/runs/53300368862) (success) | [53300371493](https://github.com/alanndz/HeliBoard/actions/runs/53300371493) (success) | **24.49 MB** |
