# BiancaBoard Native Core Rust Migration Status (Phases 1–8 — 100% Pure Rust, 0% C++)

- **Branch:** `feat/rust-core-pure` (branched from `feat/rust-core` `72a7f2b9`; `main` at `a77e4b21` and `feat/bb10-theme` untouched by this migration)
- **Workspace:** `rust/Cargo.toml` (`members = ["biancaboard-core", "jni-latinime"]`, release profile: `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`)
- **Shipped Native Libraries (4 ABIs: `arm64-v8a`, `armeabi-v7a`, `x86`, `x86_64`):**
  - `libbiancaboard_core.so` (`rust/biancaboard-core`, `cdylib` + `rlib`): exports `Java_helium314_keyboard_latin_utils_ClipboardPrivacyNative_nativeIsSensitiveText` (kept isolated from `libjni_latinime.so` so optional side-loaded third-party swipe libraries cannot override or break clipboard privacy)
  - `libjni_latinime.so` (`rust/jni-latinime`, `cdylib` + `rlib`): exports `JNI_OnLoad` (`JNI_VERSION_1_6`) registering all **31** native methods across `ProximityInfo` (2), `DicTraverseSession` (3), `BinaryDictionaryUtils` (3), and `BinaryDictionary` (23)
- **C++ Footprint:** **0%** — `app/src/main/jni/`, `ndkBuild`, `Android.mk`, and `rust/host_ffi_tests/` completely removed (0 `.c`/`.cc`/`.cpp`/`.h` files in `app/src/main`)
- **Rust Codebase:** 18 source modules across 2 crates, **21,355** lines of Rust, **0** `.unwrap()` or `.expect()` calls outside `#[cfg(test)]`
- **Toolchain Verified:** `rustc 1.101.0` / `cargo 1.101.0`, `cargo-ndk` v4.1.2 + Android NDK 28 (`28.0.13004108`, API 21+)

---

## Executive Summary by Phase

| Phase | Scope | Commit | Rust Module(s) | Status |
| --- | --- | --- | --- | --- |
| **Phase 1** | Clipboard privacy detector (`cdylib` JNI + `cargo-ndk` CI) | `9e9f6e84` | `biancaboard-core/src/lib.rs` | Complete & Live |
| **Phase 2** | `staticlib` FFI foundation, leaf utilities (`CharUtils`, `EditDistance`, `ProbabilityUtils`, `ForgettingCurveUtils`) | `463e5605` | `defines.rs`, `char_utils.rs`, `edit_distance.rs`, `probability_utils.rs`, `forgetting_curve.rs` | Complete & Live |
| **Phase 3** | Geometry, 1D/2D normal distributions, sweet-spot correction, proximity layout engine | `64496db2` | `geometry.rs`, `proximity.rs` | Complete & Live |
| **Phase 4** | Bounds-checked dictionary binary utilities, header parser, Patricia trie v2/v4 readers, real `main_id.dict` (v202) reader | `7f382e9c` | `dict_utils.rs`, `dict_reader.rs` | Complete & Live |
| **Phase 5** | Digraph & error-type rules, typing scoring/traversal/weighting, `DicNode`, `SuggestionResults`, live V2/V202 typing suggest & prediction engine | `0145a0b2`, `108d9237` | `suggest_policy.rs`, `suggest_engine.rs` | Complete & Live |
| **Phase 6** | Mutable Ver4 (v403) dictionary core (`Ver4DictBuffers`, `LanguageModelDictContent`, `GlobalCounters`, `ShortcutDictContent`, `DynamicPtReader`, in-place node split/move/delete/add, 6-step GC & forgetting-curve expiration, OS `MmappedBuffer`/`FileUtils`/`TimeKeeper`) | `1bf45b2f` | `os_utils.rs`, `dict_utils.rs`, `dict_reader.rs`, `ver4_dict.rs` | Complete & Live |
| **Phase 7** | Unified `RustDictionary` (`V2` / `V403` / `V402`), generic `SuggestDict` wiring Ver4 into live typing suggest/predict/exact-match/personalization, legacy v402 reader + lossless v402→v403 migration (`migrateNative`) | `59466b58` | `v402_dict.rs`, `dictionary.rs`, `suggest_engine.rs` | Complete & Live |
| **Phase 8** | Cargo workspace (`rust/Cargo.toml`), pure-Rust `jni-latinime` (`JNI_OnLoad` + all 31 JNI methods), deletion of `app/src/main/jni` + `ndkBuild` + `host_ffi_tests`, updated Gradle/ProGuard/CI | `45fbca97` | `jni-latinime/src/{lib.rs,jni_helpers.rs}`, `rust/Cargo.toml` | Complete & Live (0% C++) |

---

## Live Runtime Architecture (100% Pure Rust)

| Runtime Operation | Active Pure-Rust Path | Notes & Compatibility |
| --- | --- | --- |
| **Tap Typing Suggestions & Autocorrection** (`BinaryDictionary.getSuggestionsNative`, `!isGesture`) | `jni_latinime::jni_get_suggestions` → `RustDictionary::get_suggestions` → `suggest_engine::suggest_typing` | Live for **all** dictionary backends: V2/V202 read-only (`main_id.dict`), mutable Ver4 v403 (user history / personalization), and legacy v402. Handles hardware-keyboard / missing coordinates cleanly via `NOT_A_COORDINATE` fallback. |
| **Gesture / Swipe Input** (`BinaryDictionary.getSuggestionsNative`, `isGesture == true`) | Clean empty `SuggestionResults` (preserves weight) | Matches upstream open-source HeliBoard/AOSP behavior (`GestureSuggestPolicyFactory` returned `nullptr`; open-source `libjni_latinime.so` contains no proprietary gesture engine). Preserves `JniUtils` compatibility with optional user-provided external gesture `.so` libraries. |
| **Next-Word Predictions** (`BinaryDictionary.getSuggestionsNative`, `inputSize == 0`) | `RustDictionary::get_predictions` → `suggest_engine::predict_next_words` | Live across V2/V202 bigrams, Ver4 v403 n-grams (up to quadgrams with BOS context), and legacy v402 bigrams. |
| **Mutable User-History & Personalization** (`addUnigramEntryNative`, `addNgramEntryNative`, `updateEntriesForWordWithNgramContextNative`, `updateEntriesForInputEventsNative`, `flushNative`, `flushWithGCNative`, `needsToRunGCNative`) | `Ver4DictPolicy` (`ver4_dict.rs`) + `os_utils.rs` | Full on-disk atomic temp-file flush, 6-step GC compaction with terminal-ID remapping and stale n-gram purging, dynamic language model probability decay, and safe `WordInputEventForPersonalization` JNI field access (gracefully handles absent `mIsValid` field by clearing `NoSuchFieldError` and defaulting to `true`). |
| **Legacy v402 Read & Migration** (`openNative`, `migrateNative`) | `V402DictPolicy` (`v402_dict.rs`) → `RustDictionary::migrate` | Reads legacy v402 `.header`/`.trie`/`.tat`/`.freq`/`.bigram_*`/`.shortcut_*` files and migrates unigrams, shortcuts, and n-grams losslessly into v403 with GC compaction. |
| **Keyboard Layout & Touch Proximity** (`ProximityInfo`, `DicTraverseSession`) | `BbProximityInfo` / `BbProximityInfoState` (`geometry.rs`, `proximity.rs`) + `RustDicTraverseSession` (`dictionary.rs`) | Owned via opaque `jlong` handles with null-safe dereference and drop on `release*Native`. |
| **Clipboard Privacy Detection** (`ClipboardPrivacyNative.nativeIsSensitiveText`) | `biancaboard_core::is_sensitive_text` in `libbiancaboard_core.so` | Kept in a separate `.so` (`libbiancaboard_core.so`) with legacy C-ABI `bb_*` `#[no_mangle]` symbols gated behind `feature = "c_ffi"` so LTO strips dictionary/suggest code out of `libbiancaboard_core.so`. |

---

## Pure-Rust JNI Registration Surface (`libjni_latinime.so` + `libbiancaboard_core.so`)

Total JNI entry points verified against Java declarations: **33** (`JNI_OnLoad` + 31 registered native methods in `libjni_latinime.so` + 1 static JNI symbol in `libbiancaboard_core.so`).

| Library | Java Class | Count | Registered Methods / Exported Symbols |
| --- | --- | ---: | --- |
| `libjni_latinime.so` | *(Loader entry)* | 1 | `JNI_OnLoad` (`JNI_VERSION_1_6`) |
| `libjni_latinime.so` | `com/android/inputmethod/keyboard/ProximityInfo` | 2 | `setProximityInfoNative`, `releaseProximityInfoNative` |
| `libjni_latinime.so` | `com/android/inputmethod/latin/DicTraverseSession` | 3 | `setDicTraverseSessionNative`, `initDicTraverseSessionNative`, `releaseDicTraverseSessionNative` |
| `libjni_latinime.so` | `com/android/inputmethod/latin/utils/BinaryDictionaryUtils` | 3 | `createEmptyDictFileNative`, `calcNormalizedScoreNative`, `setCurrentTimeForTestNative` |
| `libjni_latinime.so` | `com/android/inputmethod/latin/BinaryDictionary` | 23 | `openNative`, `createOnMemoryNative`, `closeNative`, `getFormatVersionNative`, `getHeaderInfoNative`, `flushNative`, `needsToRunGCNative`, `flushWithGCNative`, `getSuggestionsNative`, `getProbabilityNative`, `getMaxProbabilityOfExactMatchesNative`, `getNgramProbabilityNative`, `getWordPropertyNative`, `getNextWordNative`, `addUnigramEntryNative`, `removeUnigramEntryNative`, `addNgramEntryNative`, `removeNgramEntryNative`, `updateEntriesForWordWithNgramContextNative`, `updateEntriesForInputEventsNative`, `getPropertyNative`, `isCorruptedNative`, `migrateNative` |
| `libbiancaboard_core.so` | `helium314/keyboard/latin/utils/ClipboardPrivacyNative` | 1 | `Java_helium314_keyboard_latin_utils_ClipboardPrivacyNative_nativeIsSensitiveText` |

---

## Detailed Rust Module Inventory (18 Modules, 21,355 Lines)

### Crate 1: `rust/biancaboard-core/src/` (16 modules, 19,071 lines)

| Module | Lines | Responsibility |
| --- | ---: | --- |
| `lib.rs` | 491 | Crate root, clipboard privacy detector, `ClipboardPrivacyNative` Android JNI export |
| `defines.rs` | 42 | Shared dictionary & suggestion engine constants (`MAX_WORD_LENGTH`, `MAX_RESULTS`, `NOT_A_*`, `CODE_POINT_BEGINNING_OF_SENTENCE`) |
| `os_utils.rs` | 401 | `TimeKeeper` (wall clock + test mode), `FileUtils` (directory creation/cleanup, atomic temp-file flush, path helpers), `MmappedBuffer` (`mmap` + `File::read_exact` fallback) |
| `char_utils.rs` | 692 | Exact 972-entry `SORTED_CHAR_MAP`, 1280-entry `BASE_CHARS`, case folding, accent stripping, Unicode bounds |
| `edit_distance.rs` | 256 | Damerau-Levenshtein edit distance & autocorrection normalized score calculation |
| `probability_utils.rs` | 81 | Raw probability encoding and bigram probability computation |
| `forgetting_curve.rs` | 467 | Full 2048-entry forgetting-curve probability tables, historical info level/count updates, decay checks |
| `geometry.rs` | 395 | 1D/2D normal distributions, sweet-spot correction, additional proximity character tables |
| `proximity.rs` | 2,627 | `BbProximityInfo` and `BbProximityInfoState` layout geometry, key grid lookup, typing & geometric touch scoring |
| `dict_utils.rs` | 2,015 | Bounds-checked byte I/O, Bloom filter, format detection, `ExtendableBuffer`, `SparseTable`, `BbTrieMap`, `ProbabilityEntry`, `TerminalPositionLookupTable` |
| `dict_reader.rs` | 1,535 | `DictHeader` parsing & mutable Ver4 header serialization, Patricia trie reading utilities, V2/V202 reader (`V2DictReader`) |
| `ver4_dict.rs` | 4,413 | Full mutable Ver4 (v403) dictionary engine (`Ver4DictBuffers`, `LanguageModelDictContent`, `GlobalCounters`, `ShortcutDictContent`, `DynamicPtReader`, in-place node split/move/delete/add, 6-step GC pipeline, forgetting-curve & DLM expiration) |
| `v402_dict.rs` | 963 | Legacy v402 read-only dictionary reader (`.header`, `.trie`, `.tat`, `.freq`, `.bigram_*`, `.shortcut_*`) for backward-compatible reading & v402→v403 migration |
| `suggest_policy.rs` | 1,456 | Digraph & error-type rules, typing scoring/traversal/weighting, `DicNode` ranking, output flags/confidence, bounded `BbSuggestionResults` |
| `suggest_engine.rs` | 2,231 | Generic `SuggestDict` typing suggestion, autocorrection, prefix completion, multi-word space correction, next-word prediction, and exact-match max-probability engine |
| `dictionary.rs` | 1,006 | Unified `RustDictionary` (`V2` / `V403` / `V402`), `RustDicTraverseSession`, `NativeSuggestOptions`, `WordInputEvent` batch personalization, and lossless `migrate` (v402/v403 → v403) |

### Crate 2: `rust/jni-latinime/src/` (2 modules, 2,284 lines)

| Module | Lines | Responsibility |
| --- | ---: | --- |
| `jni_helpers.rs` | 985 | Panic-free, null/bounds/exception-checked `RawJni` wrapper over `jni::sys` (`*MethodA` + `jvalue`, UTF-16 `GetStringChars`/`NewString`, explicit `DeleteLocalRef` cleanup in loops, `output_code_points` sanitization, `construct_attribute_map`, `construct_ngram_context`, `output_word_property` with `ArrayList` & `Integer.valueOf` boxing) |
| `lib.rs` | 1,299 | `JNI_OnLoad` + all 31 native JNI method implementations (`ProximityInfo`, `DicTraverseSession`, `BinaryDictionaryUtils`, `BinaryDictionary`) and unit tests |

---

## Verification & Parity Summary

1. **Workspace Unit Tests (`cargo test --manifest-path rust/Cargo.toml --workspace`):** **45 / 45 passed** (`42` in `biancaboard_core` + `3` in `jni_latinime`, 0 failed, 0 ignored):
   - Covers clipboard privacy, leaf utilities, geometry/proximity, binary dictionary structures, real `main_id.dict` (v202) typing/autocorrect/predictions, mutable Ver4 lifecycle + flush + GC + forgetting-curve decay, unified `RustDictionary` Ver4 live suggestions/predictions/personalization/gesture no-op, and `jni_latinime` 31-method registration table, code-point sanitization, and null-handle safety.
2. **Pre-Removal Host C++ ↔ Rust Parity Verification (Phases 2–7, archived in git history at `1bf45b2f` & `59466b58`):**
   - Before removing `app/src/main/jni/` in Phase 8, all 6 native C++ ↔ Rust parity test binaries (`phase2_parity_test` through `phase7_parity_test`) passed both locally and on GitHub Actions, proving:
     - Bidirectional binary format compatibility between C++ and Rust Ver4 (v403) dictionaries (Rust write → C++ read/mutate/GC → Rust read/mutate/GC → C++ read) and decaying-dictionary probability equality (`1bf45b2f`).
     - Live Ver4 typing suggestion, autocorrection, next-word prediction, and exact-match probability parity, plus C++-created legacy v402 → Rust open/suggest/predict → Rust `migrate` (v402→v403) → C++ & Rust v403 reopening parity (`59466b58`).
3. **Static & Build Safety Audits:**
   - **Zero C++:** `app/src/main/jni` does not exist; `find app/src/main` reports 0 `.c`/`.cc`/`.cpp`/`.h` files; `app/build.gradle.kts` has no `ndkBuild` or `Android.mk` references.
   - **Panic-Free Production Rust:** 0 `.unwrap()` and 0 `.expect()` calls outside `#[cfg(test)]` across all 18 `.rs` files.
   - **XML & Android Unit Tests:** All XML files under `app/src/main/AndroidManifest.xml` and `app/src/main/res/**` parse cleanly; `./gradlew testDebugUnitTest --console=plain` passes on CI.
   - **4-ABI ELF Dynamic Symbol Audit (on downloaded Phase 8 APK, run `53319929397`):** Verified via `readelf --dyn-syms -W` across all 4 ABIs (`arm64-v8a`, `armeabi-v7a`, `x86`, `x86_64`) that `JNI_OnLoad` is exported in `libjni_latinime.so`, `Java_helium314_keyboard_latin_utils_ClipboardPrivacyNative_nativeIsSensitiveText` is exported in `libbiancaboard_core.so`, and zero legacy `bb_*` C-ABI symbols leak into either `.so`.

---

## 4-ABI Native Library & APK Size Report

Measured from the pure-Rust 0% C++ Phase 8 GitHub Actions 4-ABI Debug APK (`BiancaBoard-debug`, run `53319929397`, commit `45fbca97`):

- **Zipped GitHub Actions Debug APK Artifact (`BiancaBoard-debug`):** **24,304,486 bytes (23.18 MB)** — **1.82 MB under the 25.0 MB budget** and **1.38 MB (-5.6%) smaller** than Phase 5's hybrid C++/Rust build (24.56 MB)!
- **Unzipped Debug APK (`BiancaBoard_4.3-beta2-debug.apk`):** **26,591,806 bytes (25.36 MB)** (down from 26.76 MB in Phase 5)

| ABI | `libbiancaboard_core.so` (Raw / Compressed) | `libjni_latinime.so` (Raw / Compressed) | `libjni_latinime.so` Raw Reduction vs. Phase 5 C++ |
| --- | ---: | ---: | ---: |
| `arm64-v8a` | 327.6 KB / 174.5 KB | 571.2 KB / 296.8 KB | -63.1% (1,548.4 KB → 571.2 KB) |
| `armeabi-v7a` | 223.0 KB / 146.6 KB | 373.9 KB / 240.1 KB | -61.9% (980.7 KB → 373.9 KB) |
| `x86` | 348.0 KB / 196.4 KB | 647.8 KB / 338.8 KB | -59.2% (1,586.4 KB → 647.8 KB) |
| `x86_64` | 351.2 KB / 182.7 KB | 633.1 KB / 313.9 KB | -59.8% (1,573.1 KB → 633.1 KB) |

---

## GitHub Actions CI Run History

| Phase | Branch | Commit | `build-test-auto.yml` (Test build) | `build-debug-apk.yml` (4-ABI Debug APK) | Zipped Debug APK Size |
| --- | --- | --- | --- | --- | ---: |
| Phase 2 | `feat/rust-core-migration` | `463e5605` | [53296540718](https://github.com/alanndz/HeliBoard/actions/runs/53296540718) (`success`) | [53296543911](https://github.com/alanndz/HeliBoard/actions/runs/53296543911) (`success`) | 26.87 MB (pre-strip) |
| Phase 3 | `feat/rust-core-migration` | `64496db2` | [53297789217](https://github.com/alanndz/HeliBoard/actions/runs/53297789217) (`success`) | [53297793005](https://github.com/alanndz/HeliBoard/actions/runs/53297793005) (`success`) | 24.40 MB |
| Phase 4 | `feat/rust-core-migration` | `7f382e9c` | [53299188893](https://github.com/alanndz/HeliBoard/actions/runs/53299188893) (`success`) | [53299191929](https://github.com/alanndz/HeliBoard/actions/runs/53299191929) (`success`) | 24.43 MB |
| Phase 5 | `feat/rust-core-migration` | `0145a0b2` | [53300368862](https://github.com/alanndz/HeliBoard/actions/runs/53300368862) (`success`) | [53300371493](https://github.com/alanndz/HeliBoard/actions/runs/53300371493) (`success`) | 24.49 MB |
| Phase 5 Live Wiring | `feat/rust-core-migration` | `108d9237` | [53303620263](https://github.com/alanndz/HeliBoard/actions/runs/53303620263) (`success`) | [53303623076](https://github.com/alanndz/HeliBoard/actions/runs/53303623076) (`success`) | 24.56 MB (25,753,774 B) |
| **Phase 6** | `feat/rust-core-pure` | `1bf45b2f` | [53317301335](https://github.com/alanndz/HeliBoard/actions/runs/53317301335) (`success`) | [53317304057](https://github.com/alanndz/HeliBoard/actions/runs/53317304057) (`success`) | 24.71 MB (25,912,092 B) |
| **Phase 7** | `feat/rust-core-pure` | `59466b58` | [53319281455](https://github.com/alanndz/HeliBoard/actions/runs/53319281455) (`success`) | [53319284706](https://github.com/alanndz/HeliBoard/actions/runs/53319284706) (`success`) | 24.80 MB (26,002,691 B) |
| **Phase 8 (0% C++)** | `feat/rust-core-pure` | `45fbca97` | [53319926177](https://github.com/alanndz/HeliBoard/actions/runs/53319926177) (`success`) | [53319929397](https://github.com/alanndz/HeliBoard/actions/runs/53319929397) (`success`) | **23.18 MB (24,304,486 B)** |
