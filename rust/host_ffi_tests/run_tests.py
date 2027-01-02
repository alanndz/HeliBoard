#!/usr/bin/env python3
"""Build and run BiancaBoard host C++ <-> Rust FFI parity tests."""

import os
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
JNI_SRC = ROOT / "app" / "src" / "main" / "jni" / "src"
RUST_LIB = ROOT / "rust" / "biancaboard-core" / "target" / "release" / "libbiancaboard_core.a"


def run_cmd(cmd, **kwargs):
    print("+", " ".join(str(c) for c in cmd), flush=True)
    subprocess.run(cmd, check=True, **kwargs)


def main() -> int:
    if not RUST_LIB.exists():
        print(f"ERROR: {RUST_LIB} not found. Run `cargo build --release --manifest-path rust/biancaboard-core/Cargo.toml` first.", file=sys.stderr)
        return 1

    with tempfile.TemporaryDirectory(prefix="bb_ffi_tests_") as tmpdir:
        tmp = pathlib.Path(tmpdir)

        # Phase 2 C++ <-> Rust FFI parity test
        phase2_bin = tmp / "phase2_parity_test"
        phase2_sources = [
            ROOT / "rust" / "host_ffi_tests" / "phase2_parity_test.cpp",
            JNI_SRC / "utils" / "char_utils.cpp",
            JNI_SRC / "utils" / "autocorrection_threshold_utils.cpp",
            JNI_SRC / "utils" / "time_keeper.cpp",
            JNI_SRC / "dictionary" / "utils" / "probability_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "forgetting_curve_utils.cpp",
            JNI_SRC / "dictionary" / "header" / "header_policy.cpp",
            JNI_SRC / "dictionary" / "header" / "header_read_write_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "byte_array_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "buffer_with_extendable_buffer.cpp",
            JNI_SRC / "dictionary" / "utils" / "format_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "file_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "mmapped_buffer.cpp",
        ]
        run_cmd([
            "g++",
            "-std=c++17",
            "-O2",
            "-Wall",
            "-Wextra",
            "-Wno-unused-parameter",
            "-Wno-unused-function",
            f"-I{JNI_SRC}",
            *[str(s) for s in phase2_sources],
            str(RUST_LIB),
            "-lpthread",
            "-ldl",
            "-lm",
            "-o",
            str(phase2_bin),
        ])
        run_cmd([str(phase2_bin)])

        # Phase 3 C++ <-> Rust FFI parity test (geometry + proximity layout engine)
        phase3_bin = tmp / "phase3_parity_test"
        phase3_sources = [
            ROOT / "rust" / "host_ffi_tests" / "phase3_parity_test.cpp",
            JNI_SRC / "utils" / "char_utils.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "additional_proximity_chars.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info_params.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info_state.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info_state_utils.cpp",
        ]
        run_cmd([
            "g++",
            "-std=c++17",
            "-O2",
            "-DBB_NO_JNI",
            "-Wall",
            "-Wextra",
            "-Wno-unused-parameter",
            "-Wno-unused-function",
            f"-I{JNI_SRC}",
            *[str(s) for s in phase3_sources],
            str(RUST_LIB),
            "-lpthread",
            "-ldl",
            "-lm",
            "-o",
            str(phase3_bin),
        ])
        run_cmd([str(phase3_bin)])

        # Phase 4 C++ <-> Rust FFI parity test (binary dict utils + real main_id.dict)
        phase4_bin = tmp / "phase4_parity_test"
        phase4_sources = [
            ROOT / "rust" / "host_ffi_tests" / "phase4_parity_test.cpp",
            JNI_SRC / "utils" / "char_utils.cpp",
            JNI_SRC / "utils" / "time_keeper.cpp",
            JNI_SRC / "dictionary" / "header" / "header_policy.cpp",
            JNI_SRC / "dictionary" / "header" / "header_read_write_utils.cpp",
            JNI_SRC / "dictionary" / "property" / "ngram_context.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "bigram" / "bigram_list_read_write_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "dynamic_pt_reading_helper.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "dynamic_pt_reading_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "patricia_trie_reading_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "shortcut" / "shortcut_list_reading_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "v2" / "patricia_trie_policy.cpp",
            JNI_SRC / "dictionary" / "structure" / "v2" / "ver2_patricia_trie_node_reader.cpp",
            JNI_SRC / "dictionary" / "structure" / "v2" / "ver2_pt_node_array_reader.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "ver4_dict_constants.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "content" / "terminal_position_lookup_table.cpp",
            JNI_SRC / "dictionary" / "utils" / "buffer_with_extendable_buffer.cpp",
            JNI_SRC / "dictionary" / "utils" / "byte_array_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "dict_file_writing_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "file_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "format_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "mmapped_buffer.cpp",
            JNI_SRC / "dictionary" / "utils" / "multi_bigram_map.cpp",
            JNI_SRC / "dictionary" / "utils" / "probability_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "sparse_table.cpp",
            JNI_SRC / "dictionary" / "utils" / "trie_map.cpp",
            JNI_SRC / "suggest" / "core" / "dicnode" / "dic_node.cpp",
            JNI_SRC / "suggest" / "core" / "dicnode" / "dic_node_utils.cpp",
            JNI_SRC / "suggest" / "core" / "dictionary" / "error_type_utils.cpp",
        ]
        run_cmd([
            "g++",
            "-std=c++17",
            "-O2",
            "-ffunction-sections",
            "-fdata-sections",
            "-DBB_NO_JNI",
            "-Wall",
            "-Wextra",
            "-Wno-unused-parameter",
            "-Wno-unused-function",
            f"-I{JNI_SRC}",
            *[str(s) for s in phase4_sources],
            str(RUST_LIB),
            "-Wl,--gc-sections",
            "-lpthread",
            "-ldl",
            "-lm",
            "-o",
            str(phase4_bin),
        ])
        run_cmd([str(phase4_bin), str(ROOT / "app" / "src" / "main" / "assets" / "dicts" / "main_id.dict")])

        # Phase 5 C++ <-> Rust FFI parity test (suggest policy, traversal, scoring, results & end-to-end main_id.dict)
        phase5_bin = tmp / "phase5_parity_test"
        phase5_sources = [
            ROOT / "rust" / "host_ffi_tests" / "phase5_parity_test.cpp",
            JNI_SRC / "utils" / "char_utils.cpp",
            JNI_SRC / "utils" / "time_keeper.cpp",
            JNI_SRC / "dictionary" / "header" / "header_policy.cpp",
            JNI_SRC / "dictionary" / "header" / "header_read_write_utils.cpp",
            JNI_SRC / "dictionary" / "property" / "ngram_context.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "bigram" / "bigram_list_read_write_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "dynamic_pt_reading_helper.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "dynamic_pt_reading_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "patricia_trie_reading_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "shortcut" / "shortcut_list_reading_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "v2" / "patricia_trie_policy.cpp",
            JNI_SRC / "dictionary" / "structure" / "v2" / "ver2_patricia_trie_node_reader.cpp",
            JNI_SRC / "dictionary" / "structure" / "v2" / "ver2_pt_node_array_reader.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "ver4_dict_constants.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "content" / "terminal_position_lookup_table.cpp",
            JNI_SRC / "dictionary" / "utils" / "buffer_with_extendable_buffer.cpp",
            JNI_SRC / "dictionary" / "utils" / "byte_array_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "dict_file_writing_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "file_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "format_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "mmapped_buffer.cpp",
            JNI_SRC / "dictionary" / "utils" / "multi_bigram_map.cpp",
            JNI_SRC / "dictionary" / "utils" / "probability_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "sparse_table.cpp",
            JNI_SRC / "dictionary" / "utils" / "trie_map.cpp",
            JNI_SRC / "suggest" / "core" / "dicnode" / "dic_node.cpp",
            JNI_SRC / "suggest" / "core" / "dicnode" / "dic_node_utils.cpp",
            JNI_SRC / "suggest" / "core" / "dicnode" / "dic_nodes_cache.cpp",
            JNI_SRC / "suggest" / "core" / "dictionary" / "dictionary.cpp",
            JNI_SRC / "suggest" / "core" / "dictionary" / "dictionary_utils.cpp",
            JNI_SRC / "suggest" / "core" / "dictionary" / "digraph_utils.cpp",
            JNI_SRC / "suggest" / "core" / "dictionary" / "error_type_utils.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "additional_proximity_chars.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info_params.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info_state.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info_state_utils.cpp",
            JNI_SRC / "suggest" / "core" / "policy" / "weighting.cpp",
            JNI_SRC / "suggest" / "core" / "result" / "suggestion_results.cpp",
            JNI_SRC / "suggest" / "core" / "result" / "suggestions_output_utils.cpp",
            JNI_SRC / "suggest" / "core" / "session" / "dic_traverse_session.cpp",
            JNI_SRC / "suggest" / "core" / "suggest.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "gesture" / "gesture_suggest_policy_factory.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "typing" / "scoring_params.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "typing" / "typing_scoring.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "typing" / "typing_suggest_policy.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "typing" / "typing_traversal.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "typing" / "typing_weighting.cpp",
        ]
        run_cmd([
            "g++",
            "-std=c++17",
            "-O2",
            "-ffunction-sections",
            "-fdata-sections",
            "-DBB_NO_JNI",
            "-Wall",
            "-Wextra",
            "-Wno-unused-parameter",
            "-Wno-unused-function",
            f"-I{JNI_SRC}",
            *[str(s) for s in phase5_sources],
            str(RUST_LIB),
            "-Wl,--gc-sections",
            "-lpthread",
            "-ldl",
            "-lm",
            "-o",
            str(phase5_bin),
        ])
        run_cmd([str(phase5_bin), str(ROOT / "app" / "src" / "main" / "assets" / "dicts" / "main_id.dict")])

        # Phase 6 C++ <-> Rust FFI parity test (mutable Ver4 v403 read/write/flush/GC/decay round-trip)
        phase6_bin = tmp / "phase6_parity_test"
        phase6_sources = [
            ROOT / "rust" / "host_ffi_tests" / "phase6_parity_test.cpp",
            JNI_SRC / "utils" / "char_utils.cpp",
            JNI_SRC / "utils" / "time_keeper.cpp",
            JNI_SRC / "dictionary" / "header" / "header_policy.cpp",
            JNI_SRC / "dictionary" / "header" / "header_read_write_utils.cpp",
            JNI_SRC / "dictionary" / "property" / "ngram_context.cpp",
            JNI_SRC / "dictionary" / "structure" / "dictionary_structure_with_buffer_policy_factory.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "bigram" / "bigram_list_read_write_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "dynamic_pt_gc_event_listeners.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "dynamic_pt_reading_helper.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "dynamic_pt_reading_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "dynamic_pt_updating_helper.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "dynamic_pt_writing_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "patricia_trie_reading_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "pt_common" / "shortcut" / "shortcut_list_reading_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "v2" / "patricia_trie_policy.cpp",
            JNI_SRC / "dictionary" / "structure" / "v2" / "ver2_patricia_trie_node_reader.cpp",
            JNI_SRC / "dictionary" / "structure" / "v2" / "ver2_pt_node_array_reader.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "ver4_dict_buffers.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "ver4_dict_constants.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "ver4_patricia_trie_node_reader.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "ver4_patricia_trie_node_writer.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "ver4_patricia_trie_policy.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "ver4_patricia_trie_reading_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "ver4_patricia_trie_writing_helper.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "ver4_pt_node_array_reader.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "content" / "dynamic_language_model_probability_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "content" / "language_model_dict_content.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "content" / "language_model_dict_content_global_counters.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "content" / "shortcut_dict_content.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "content" / "sparse_table_dict_content.cpp",
            JNI_SRC / "dictionary" / "structure" / "v4" / "content" / "terminal_position_lookup_table.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "ver4_dict_buffers.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "ver4_dict_constants.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "ver4_patricia_trie_node_reader.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "ver4_patricia_trie_node_writer.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "ver4_patricia_trie_policy.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "ver4_patricia_trie_reading_utils.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "ver4_patricia_trie_writing_helper.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "ver4_pt_node_array_reader.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "content" / "bigram_dict_content.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "content" / "probability_dict_content.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "content" / "shortcut_dict_content.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "content" / "sparse_table_dict_content.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "content" / "terminal_position_lookup_table.cpp",
            JNI_SRC / "dictionary" / "structure" / "backward" / "v402" / "bigram" / "ver4_bigram_list_policy.cpp",
            JNI_SRC / "dictionary" / "utils" / "buffer_with_extendable_buffer.cpp",
            JNI_SRC / "dictionary" / "utils" / "byte_array_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "dict_file_writing_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "file_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "forgetting_curve_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "format_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "mmapped_buffer.cpp",
            JNI_SRC / "dictionary" / "utils" / "multi_bigram_map.cpp",
            JNI_SRC / "dictionary" / "utils" / "probability_utils.cpp",
            JNI_SRC / "dictionary" / "utils" / "sparse_table.cpp",
            JNI_SRC / "dictionary" / "utils" / "trie_map.cpp",
            JNI_SRC / "suggest" / "core" / "dicnode" / "dic_node.cpp",
            JNI_SRC / "suggest" / "core" / "dicnode" / "dic_node_utils.cpp",
            JNI_SRC / "suggest" / "core" / "dictionary" / "error_type_utils.cpp",
        ]
        run_cmd([
            "g++",
            "-std=c++17",
            "-O2",
            "-ffunction-sections",
            "-fdata-sections",
            "-DBB_NO_JNI",
            "-Wall",
            "-Wextra",
            "-Wno-unused-parameter",
            "-Wno-unused-function",
            f"-I{JNI_SRC}",
            *[str(s) for s in phase6_sources],
            str(RUST_LIB),
            "-Wl,--gc-sections",
            "-lpthread",
            "-ldl",
            "-lm",
            "-o",
            str(phase6_bin),
        ])
        run_cmd([str(phase6_bin), str(tmp)])

        # Phase 7 C++ <-> Rust FFI parity test (live Ver4 suggest/predict + v402->v403 migration)
        phase7_bin = tmp / "phase7_parity_test"
        phase7_extra = [
            JNI_SRC / "suggest" / "core" / "dicnode" / "dic_nodes_cache.cpp",
            JNI_SRC / "suggest" / "core" / "dictionary" / "dictionary.cpp",
            JNI_SRC / "suggest" / "core" / "dictionary" / "dictionary_utils.cpp",
            JNI_SRC / "suggest" / "core" / "dictionary" / "digraph_utils.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "additional_proximity_chars.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info_params.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info_state.cpp",
            JNI_SRC / "suggest" / "core" / "layout" / "proximity_info_state_utils.cpp",
            JNI_SRC / "suggest" / "core" / "policy" / "weighting.cpp",
            JNI_SRC / "suggest" / "core" / "result" / "suggestion_results.cpp",
            JNI_SRC / "suggest" / "core" / "result" / "suggestions_output_utils.cpp",
            JNI_SRC / "suggest" / "core" / "session" / "dic_traverse_session.cpp",
            JNI_SRC / "suggest" / "core" / "suggest.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "gesture" / "gesture_suggest_policy_factory.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "typing" / "scoring_params.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "typing" / "typing_scoring.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "typing" / "typing_suggest_policy.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "typing" / "typing_traversal.cpp",
            JNI_SRC / "suggest" / "policyimpl" / "typing" / "typing_weighting.cpp",
        ]
        phase7_sources = [
            ROOT / "rust" / "host_ffi_tests" / "phase7_parity_test.cpp",
            *phase6_sources[1:],
            *phase7_extra,
        ]
        run_cmd([
            "g++",
            "-std=c++17",
            "-O2",
            "-ffunction-sections",
            "-fdata-sections",
            "-DBB_NO_JNI",
            "-Wall",
            "-Wextra",
            "-Wno-unused-parameter",
            "-Wno-unused-function",
            f"-I{JNI_SRC}",
            *[str(s) for s in phase7_sources],
            str(RUST_LIB),
            "-Wl,--gc-sections",
            "-lpthread",
            "-ldl",
            "-lm",
            "-o",
            str(phase7_bin),
        ])
        run_cmd([str(phase7_bin), str(tmp)])

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
