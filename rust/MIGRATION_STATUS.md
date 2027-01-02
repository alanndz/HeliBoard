# BiancaBoard Native Core Rust Migration Status (Phases 1–5)

- **Branch:** `feat/rust-core-migration` (branched from `9e9f6e84`; `main` at `a77e4b21` and `feat/bb10-theme` at `6032fa13` untouched)
- **Crate:** `rust/biancaboard-core` (`crate-type = ["cdylib", "staticlib", "rlib"]`)
- **C ABI Header:** `app/src/main/jni/src/biancaboard_rust_ffi.h` (156 `extern "C"` functions)
- **Native Build Integration:** `app/src/main/jni/Android.mk` links `libbiancaboard_core.a` (`PREBUILT_STATIC_LIBRARY`) directly into `libjni_latinime.so` with `-ffunction-sections -fdata-sections -Wl,--gc-sections -Wl,--exclude-libs,libbiancaboard_core.a -Wl,--strip-all`
- **Rust Codebase:** 12 source modules, 11,628 lines of safe Rust, **0** `.unwrap()` or `.expect()` calls outside `#[cfg(test)]`, `panic = "abort"` enabled in release profile
- **Toolchain Verified:** `rustc 1.101.0` / `cargo 1.101.0`, `cargo-ndk` + Android NDK 28 across all 4 ABIs (`arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`)

---

## Executive Summary by Phase

| Phase | Scope | Commit | Rust Module(s) | C ABI Exports | Status |
| --- | --- | --- | --- | ---: | --- |
| **Phase 1** | Clipboard privacy detector (`cdylib` JNI + `cargo-ndk` CI) | `9e9f6e84` | `lib.rs` | 1 JNI (`Java_…_nativeIsSensitiveText`) | Live in Runtime |
| **Phase 2** | `staticlib` FFI foundation, `Android.mk` + CI wiring, leaf utilities | `463e5605` | `defines.rs`, `char_utils.rs`, `edit_distance.rs`, `probability_utils.rs`, `forgetting_curve.rs` | 25 | Live in Runtime |
| **Phase 3** | Geometry, 1D/2D normal distributions, sweet-spot correction, full proximity layout engine, `.so` linker size optimization | `64496db2` | `geometry.rs`, `proximity.rs` | 53 | Live in Runtime |
| **Phase 4** | Bounds-checked dictionary binary utilities, header parser, Patricia trie v2/v4 readers, real `main_id.dict` (v202) reader | `7f382e9c` | `dict_utils.rs`, `dict_reader.rs` | 30 | Live in Runtime |
| **Phase 5** | Digraph & error-type rules, typing scoring/traversal/weighting, `DicNode` comparison & bigram improbability, output filtering/confidence, bounded `SuggestionResults`, and complete pure-Rust V2 typing suggest/autocorrection/prediction engine | `0145a0b2` | `suggest_policy.rs`, `suggest_engine.rs` | 48 | Live in Runtime (V2/V202) |
| **Phase 5 Live Wiring** | Live runtime dispatch in `Dictionary::getSuggestions`, `Dictionary::getPredictions`, and `Dictionary::getMaxProbabilityOfExactMatches` for V2/V202 read-only dictionaries + runtime dispatch & fallback verification tests | `108d9237` | `suggest_engine.rs`, `dictionary.cpp`, `patricia_trie_policy.h`, `suggestion_results.h` | (+2 counter symbols) | Live in Runtime & Verified |

Total exported C ABI functions in `app/src/main/jni/src/biancaboard_rust_ffi.h`: **156** (exact 1:1 match with Rust `pub extern "C" fn` exports, plus 1 Android JNI symbol in `libbiancaboard_core.so`).

---

## Live Runtime Paths vs. C++ Fallbacks

| Runtime Operation | Active Live Path (V2/V202 Read-Only Dictionaries, e.g. `main_id.dict`) | Fallback Path (Gesture / Swipe & Mutable Ver4 User-History Dictionaries) |
| --- | --- | --- |
| **Tap Typing Suggestions & Autocorrection** (`Dictionary::getSuggestions`, `!isGesture()`) | **Live Rust Engine** — `Dictionary::getSuggestions` obtains `getReadOnlyV2DictBuffer()` from `PatriciaTriePolicy` and dispatches directly to `bb_v2_suggest_typing(...)` in `suggest_engine.rs`, swapping the resulting `BbSuggestionResults` zero-copy into `SuggestionResults::replaceRustResults()`. | **C++ Fallback** — Mutable `Ver4DictStructurePolicy` returns an empty `getReadOnlyV2DictBuffer()` and runs C++ `mTypingSuggest` (which itself delegates scoring, weighting, traversal predicates, `DicNode::compare`, output filtering, and `SuggestionResults` to Rust `suggest_policy.rs`). |
| **Gesture / Swipe Input** (`Dictionary::getSuggestions`, `isGesture()`) | **C++ Gesture Fallback** — Explicitly bypasses `bb_v2_suggest_typing` and routes to `mGestureSuggest` (`GestureSuggestPolicyFactory`), preserving compatibility with optional external swipe libraries. | **C++ Gesture Fallback** (`mGestureSuggest`, backed by Rust `BbProximityInfoState` geometric scoring). |
| **Next-Word Predictions** (`Dictionary::getPredictions`) | **Live Rust Engine** — Dispatches directly to `bb_v2_predict_next_words(...)` in `suggest_engine.rs` (handling case fallback and BOS markers identically to `NgramContext::getWordId`). | **C++ Fallback** — `Ver4DictStructurePolicy` falls back to `iterateNgramEntries` + `NgramListenerForPrediction` (writing into Rust-backed `SuggestionResults`). |
| **Exact-Match Max Probability** (`Dictionary::getMaxProbabilityOfExactMatches`) | **Live Rust Engine** — Dispatches directly to `bb_v2_max_probability_of_exact_matches(...)` in `suggest_engine.rs`. | **C++ Fallback** — `Ver4DictStructurePolicy` falls back to `DictionaryUtils::getMaxProbabilityOfExactMatches`. |
| **V2 Binary Dictionary Lookup & Reverse Lookup** (`PatriciaTriePolicy`) | **Live Rust Reader** — `getWordId`, `getCodePointsAndReturnCodePointCount`, `Ver2ParticiaTrieNodeReader`, `PatriciaTrieReadingUtils`, `BigramListReadWriteUtils`, and `HeaderReadWriteUtils` delegate to `dict_reader.rs` / `dict_utils.rs`. | **Hybrid** — Mutable Ver4 user-history dictionaries keep C++ in-place write/GC orchestration (`Ver4DictStructurePolicy`, `DynamicPtUpdatingHelper`) while delegating binary encoding, Bloom filter, sparse table, trie-map hashing, `ProbabilityEntry`, and `ForgettingCurveUtils` to Rust. |
| **Keyboard Layout & Touch Proximity** (`ProximityInfo`, `ProximityInfoState`) | **Live Rust Engine** — All layout geometry, sweet-spot correction, additional proximity chars, key lookup, and typing/geometric touch-state scoring execute in Rust (`geometry.rs`, `proximity.rs`). | Same Rust engine (`BbProximityInfo` / `BbProximityInfoState`) used for both typing and gesture. |
| **Leaf Utilities & Clipboard Privacy** | **Live Rust** — `CharUtils`, `EditDistance`, `AutocorrectionThresholdUtils`, `ProbabilityUtils`, `ForgettingCurveUtils` (`libjni_latinime.so`), and `ClipboardPrivacyNative` (`libbiancaboard_core.so`). | None (100% Rust). |

---

## Detailed Rust Module Inventory (`rust/biancaboard-core/src/`)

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
| `suggest_engine.rs` | 1,897 | `suggest/core/suggest.cpp`, `suggest/core/dicnode/{dic_node_priority_queue.h, dic_nodes_cache.*}`, `suggest/core/dictionary/{dictionary.cpp, dictionary_utils.cpp}` | Live V2/V202 typing suggest, autocorrection, prefix completion, multi-word space correction, next-word prediction, and exact-match max-probability engine called directly from `Dictionary` -> `bb_v2_suggest_typing`, `bb_v2_predict_next_words`, `bb_v2_max_probability_of_exact_matches`, `bb_v2_reset_runtime_dispatch_counts`, `bb_v2_get_runtime_dispatch_counts` (5 symbols) |

---

### Retained Thin C++ Shims & Rationale

1. **JNI Boundary Glue (`app/src/main/jni/jni_common.cpp`, `com_android_inputmethod_latin_{BinaryDictionary,BinaryDictionaryUtils,DicTraverseSession}.cpp`, `com_android_inputmethod_keyboard_ProximityInfo.cpp`, `utils/jni_data_utils.h`, `utils/log_utils.h`):**
   - Preserves `JNI_OnLoad` registration and exact Java/Kotlin native method signatures (`BinaryDictionary`, `BinaryDictionaryUtils`, `DicTraverseSession`, `ProximityInfo`) without modifying Kotlin/Java callers or ProGuard keep rules.
2. **OS Memory Mapping & File/Time Wrappers (`dictionary/utils/{mmapped_buffer.*, file_utils.*}`, `utils/time_keeper.cpp`):**
   - Thin POSIX `mmap`/`munmap`/`open`/`fstat` and wall-clock wrappers interfacing with Android `AssetFileDescriptor` file descriptors passed from Java.
3. **Mutable Dynamic Dictionary Writing & Legacy Ver4 User-History Formats (`dictionary/structure/v4/**`, `dictionary/structure/pt_common/dynamic_pt_updating_helper.*`, `dictionary/utils/dict_file_writing_utils.*`, `dictionary/header/header_policy.cpp`):**
   - Strictly retained as fallback for in-place mutable v402/v403 personal/user-history dictionaries (`addUnigramEntry`, `addNgramEntry`, `flushWithGC`), while their underlying binary encoding, Bloom filters, sparse tables, trie-map hashing, probability entries, and forgetting-curve decay delegate into Rust.
4. **Gesture / Swipe & Ver4 Fallback Orchestration (`suggest/core/suggest.cpp`, `suggest/core/session/dic_traverse_session.*`, `suggest/policyimpl/gesture/gesture_suggest_policy_factory.*`):**
   - Strictly retained as fallback for gesture/swipe (`IS_GESTURE = 1`, supporting optional external gesture libraries) and non-V2 (Ver4) dictionaries; read-only V2/V202 typing dictionaries bypass C++ `Suggest` and execute live in Rust `suggest_engine.rs`.

---

## Verification & Test Summary

### 1. Rust Unit Tests (`cargo test --manifest-path rust/biancaboard-core/Cargo.toml`)
- **37 / 37 passed** (0 failed, 0 ignored)
- Covers:
  - Phase 1 clipboard privacy detection (6 tests: OTP, Luhn cards, JWT, PEM/SSH/PGP keys, Bearer/API secrets, safe text)
  - Phase 2 `char_utils`, `edit_distance`, `probability_utils`, `forgetting_curve` (13 tests)
  - Phase 3 `geometry`, `proximity` info & state (5 tests)
  - Phase 4 `dict_utils`, `dict_reader`, truncated/corrupted binary fuzz resilience, and real `app/src/main/assets/dicts/main_id.dict` (1,730,052 bytes, format v202) header, exact lookup, reverse lookup, and bigram verification (9 tests)
  - Phase 5 `suggest_policy`, `BbSuggestionResults`, real `main_id.dict` end-to-end typing suggestions, omission/transposition/insertion autocorrection, prefix completion, multi-word space omission (`terimakasih` -> `terima kasih`), next-word prediction (`terima` -> `kasih`), case-insensitive exact-match probability, null touch-coordinate resilience, and FFI runtime dispatch counters (4 tests)

### 2. Host C++ ↔ Rust FFI Parity & Live Runtime Dispatch Suites (`python3 rust/host_ffi_tests/run_tests.py`)
All 4 compiled native C++ host test binaries linking against `rust/biancaboard-core/target/release/libbiancaboard_core.a` pass with zero failures:
- `rust/host_ffi_tests/phase2_parity_test.cpp`: `CharUtils`, `EditDistance`, `AutocorrectionThresholdUtils`, `ProbabilityUtils`, `ForgettingCurveUtils` (full 2048-entry table parity)
- `rust/host_ffi_tests/phase3_parity_test.cpp`: `GeometryUtils`, `NormalDistribution2D`, `TouchPositionCorrectionUtils`, `AdditionalProximityChars`, `ProximityInfo`, `ProximityInfoState`
- `rust/host_ffi_tests/phase4_parity_test.cpp`: `ByteArrayUtils`, `BloomFilter`, `FormatUtils`, `SparseTable`, `TrieMap`, `ProbabilityEntry`, `TerminalPositionLookupTable`, and real `main_id.dict` via C++ `MmappedBuffer` + `PatriciaTriePolicy` vs Rust `V2DictReader`
- `rust/host_ffi_tests/phase5_parity_test.cpp`:
  - Unit parity for `DigraphUtils`, `ErrorTypeUtils`, `TypingScoring`, `TypingTraversal`, and `SuggestionResults`
  - **Live Runtime Dispatch Verification:** Uses atomic Rust counters (`bb_v2_reset_runtime_dispatch_counts` / `bb_v2_get_runtime_dispatch_counts`) to prove that a real `Dictionary` backed by `PatriciaTriePolicy` (`app/src/main/assets/dicts/main_id.dict`) dispatches live to `bb_v2_suggest_typing` (7/7 calls, including hardware-keyboard null coordinates), `bb_v2_predict_next_words` (1/1), and `bb_v2_max_probability_of_exact_matches` (1/1)
  - **Fallback & Parity Verification:** Proves that a non-V2 `NonV2FallbackProxyPolicy` (modeling Ver4 mutable dicts) and `IS_GESTURE = 1` bypass the V2 Rust dispatch with **0** counter increments, while live V2 Rust `Dictionary` and C++ fallback `Dictionary` produce exact top-1 word, score, prediction, and exact-match probability parity on `main_id.dict`

### 3. Panic-Free FFI & Static Safety Audit
- Automated audit across all 12 files in `rust/biancaboard-core/src/*.rs`: **0** `.unwrap()` and **0** `.expect()` occurrences outside `#[cfg(test)]`.
- Every `extern "C"` entry point validates raw pointers for null, clamps/checks lengths before forming slices, and returns safe sentinel defaults on invalid inputs.
- Offline XML (`app/src/main/res`, `app/src/debug/res`, `app/src/debugNoMinify/res`, `AndroidManifest.xml`) and YAML (`.github/workflows/*.yml`) validation: **OK**.

---

## 4-ABI Native Library & APK Size Report

Measured from the final live-wired GitHub Actions 4-ABI debug build (`BiancaBoard-debug`, run `53303623076`, commit `108d9237`):

- **Zipped GitHub Actions Debug APK Artifact (`BiancaBoard-debug`):** **25,753,774 bytes (24.56 MB)** — **strictly under 25.0 MB budget**
- **Unzipped Debug APK (`BiancaBoard_4.3-beta2-debug.apk`):** 28,064,887 bytes (26.76 MB)

| ABI | `libbiancaboard_core.so` (Raw / Compressed) | `libjni_latinime.so` (Raw / Compressed) |
| --- | ---: | ---: |
| `arm64-v8a` | 457.2 KB / 239.0 KB | 1,548.4 KB / 604.9 KB |
| `armeabi-v7a` | 310.4 KB / 199.0 KB | 980.7 KB / 476.2 KB |
| `x86` | 499.2 KB / 272.1 KB | 1,586.4 KB / 663.5 KB |
| `x86_64` | 493.9 KB / 251.5 KB | 1,573.1 KB / 622.7 KB |

*Linker & ELF note:* Adding `-ffunction-sections -fdata-sections` and `-Wl,--gc-sections -Wl,--exclude-libs,libbiancaboard_core.a -Wl,--strip-all` in `app/src/main/jni/Android.mk` reduced the zipped 4-ABI debug APK from 26.87 MB (Phase 2 initial link) down to **24.56 MB** with the full live V2 Rust suggestion/prediction engine linked into `libjni_latinime.so` (a ~15–21 KB compressed delta per ABI over `0145a0b2` confirming `bb_v2_suggest_typing`, `bb_v2_predict_next_words`, and `bb_v2_max_probability_of_exact_matches` are live in the shipped `.so` call graph).

---

## GitHub Actions CI Run History (`feat/rust-core-migration`)

| Phase | Commit | `build-test-auto.yml` (Test build) | `build-debug-apk.yml` (4-ABI Debug APK) | Zipped Debug APK Size |
| --- | --- | --- | --- | ---: |
| Phase 2 | `463e5605` | [53296540718](https://github.com/alanndz/HeliBoard/actions/runs/53296540718) (`success`) | [53296543911](https://github.com/alanndz/HeliBoard/actions/runs/53296543911) (`success`) | 26.87 MB (pre-strip) |
| Phase 3 | `64496db2` | [53297789217](https://github.com/alanndz/HeliBoard/actions/runs/53297789217) (`success`) | [53297793005](https://github.com/alanndz/HeliBoard/actions/runs/53297793005) (`success`) | 24.40 MB |
| Phase 4 | `7f382e9c` | [53299188893](https://github.com/alanndz/HeliBoard/actions/runs/53299188893) (`success`) | [53299191929](https://github.com/alanndz/HeliBoard/actions/runs/53299191929) (`success`) | 24.43 MB |
| Phase 5 | `0145a0b2` | [53300368862](https://github.com/alanndz/HeliBoard/actions/runs/53300368862) (`success`) | [53300371493](https://github.com/alanndz/HeliBoard/actions/runs/53300371493) (`success`) | 24.49 MB |
| **Phase 5 Live Wiring** | `108d9237` | [53303620263](https://github.com/alanndz/HeliBoard/actions/runs/53303620263) (`success`) | [53303623076](https://github.com/alanndz/HeliBoard/actions/runs/53303623076) (`success`) | **24.56 MB (25,753,774 bytes)** |
