// SPDX-License-Identifier: GPL-3.0-only
//! Pure-Rust JNI entry library (`libjni_latinime.so`) for BiancaBoard.
//!
//! Replaces 100% of `app/src/main/jni/` by implementing `JNI_OnLoad` and registering all 31
//! native methods across:
//! - `com/android/inputmethod/keyboard/ProximityInfo` (2)
//! - `com/android/inputmethod/latin/DicTraverseSession` (3)
//! - `com/android/inputmethod/latin/utils/BinaryDictionaryUtils` (3)
//! - `com/android/inputmethod/latin/BinaryDictionary` (23)
//!
//! Production code is strictly panic-free (zero unwrap/expect calls), validates all JNI
//! references/lengths/exceptions, and cleans up every local JNI reference created in loops.

mod jni_helpers;

use std::ffi::c_void;
use std::path::Path;
use std::ptr;

use biancaboard_core::defines::{
    CODE_POINT_BEGINNING_OF_SENTENCE, MAX_RESULTS, MAX_WORD_LENGTH, NOT_A_PROBABILITY,
};
use biancaboard_core::dictionary::{NativeSuggestOptions, RustDicTraverseSession, RustDictionary};
use biancaboard_core::edit_distance::calc_normalized_score;
use biancaboard_core::forgetting_curve::BbHistoricalInfo;
use biancaboard_core::os_utils::TimeKeeper;
use biancaboard_core::proximity::BbProximityInfo;
use biancaboard_core::ver4_dict::{
    NgramContext, NgramProperty, ShortcutProperty, UnigramProperty, Ver4DictPolicy,
};
use jni::sys::{
    jboolean, jbooleanArray, jclass, jfloat, jfloatArray, jint, jintArray, jlong, jobject,
    jobjectArray, jstring, jvalue, JNIEnv, JNINativeMethod, JavaVM, JNI_ERR, JNI_FALSE, JNI_OK,
    JNI_TRUE, JNI_VERSION_1_6,
};

use crate::jni_helpers::{
    box_into_handle, handle_as_mut, handle_as_ref, handle_take_box, jni_method, RawJni,
};

#[inline]
fn to_jbool(v: bool) -> jboolean {
    if v {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

// ============================================================================
// 1. com/android/inputmethod/keyboard/ProximityInfo (2 native methods)
// ============================================================================

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn jni_set_proximity_info(
    env: *mut JNIEnv,
    _clazz: jclass,
    display_width: jint,
    display_height: jint,
    grid_width: jint,
    grid_height: jint,
    most_common_key_width: jint,
    most_common_key_height: jint,
    proximity_chars: jintArray,
    key_count: jint,
    key_x_coordinates: jintArray,
    key_y_coordinates: jintArray,
    key_widths: jintArray,
    key_heights: jintArray,
    key_char_codes: jintArray,
    sweet_spot_center_xs: jfloatArray,
    sweet_spot_center_ys: jfloatArray,
    sweet_spot_radii: jfloatArray,
) -> jlong {
    let Some(jni) = RawJni::new(env) else {
        return 0;
    };
    let prox_vec = jni.get_int_array_vec(proximity_chars).unwrap_or_default();
    let xs_vec = jni.get_int_array_vec(key_x_coordinates);
    let ys_vec = jni.get_int_array_vec(key_y_coordinates);
    let ws_vec = jni.get_int_array_vec(key_widths);
    let hs_vec = jni.get_int_array_vec(key_heights);
    let codes_vec = jni.get_int_array_vec(key_char_codes);
    let sxs_vec = jni.get_float_array_vec(sweet_spot_center_xs);
    let sys_vec = jni.get_float_array_vec(sweet_spot_center_ys);
    let sr_vec = jni.get_float_array_vec(sweet_spot_radii);

    let pinfo = BbProximityInfo::new(
        display_width,
        display_height,
        grid_width,
        grid_height,
        most_common_key_width,
        most_common_key_height,
        &prox_vec,
        key_count,
        xs_vec.as_deref(),
        ys_vec.as_deref(),
        ws_vec.as_deref(),
        hs_vec.as_deref(),
        codes_vec.as_deref(),
        sxs_vec.as_deref(),
        sys_vec.as_deref(),
        sr_vec.as_deref(),
    );
    box_into_handle(pinfo)
}

unsafe extern "system" fn jni_release_proximity_info(
    _env: *mut JNIEnv,
    _clazz: jclass,
    proximity_info: jlong,
) {
    let _ = handle_take_box::<BbProximityInfo>(proximity_info);
}

fn proximity_info_methods() -> [JNINativeMethod; 2] {
    [
        jni_method(
            c"setProximityInfoNative",
            c"(IIIIII[II[I[I[I[I[I[F[F[F)J",
            jni_set_proximity_info as *mut c_void,
        ),
        jni_method(
            c"releaseProximityInfoNative",
            c"(J)V",
            jni_release_proximity_info as *mut c_void,
        ),
    ]
}

// ============================================================================
// 2. com/android/inputmethod/latin/DicTraverseSession (3 native methods)
// ============================================================================

unsafe extern "system" fn jni_set_dic_traverse_session(
    env: *mut JNIEnv,
    _clazz: jclass,
    locale_jstr: jstring,
    dict_size: jlong,
) -> jlong {
    let Some(jni) = RawJni::new(env) else {
        return 0;
    };
    let locale = jni.get_string(locale_jstr).unwrap_or_default();
    let size = dict_size.max(0) as usize;
    let session = RustDicTraverseSession::new(&locale, size);
    box_into_handle(session)
}

unsafe extern "system" fn jni_init_dic_traverse_session(
    env: *mut JNIEnv,
    _clazz: jclass,
    traverse_session: jlong,
    dictionary: jlong,
    previous_word: jintArray,
    previous_word_length: jint,
) {
    let Some(jni) = RawJni::new(env) else {
        return;
    };
    let Some(sess) = handle_as_mut::<RustDicTraverseSession>(traverse_session) else {
        return;
    };
    let dict = handle_as_ref::<RustDictionary>(dictionary);
    if previous_word.is_null() || previous_word_length <= 0 {
        let empty = NgramContext::empty();
        sess.init(dict, &empty);
        return;
    }
    let prev_cps = jni
        .get_int_array_prefix(previous_word, (previous_word_length as usize).min(MAX_WORD_LENGTH))
        .unwrap_or_default();
    let ctx = NgramContext::single(&prev_cps, false);
    sess.init(dict, &ctx);
}

unsafe extern "system" fn jni_release_dic_traverse_session(
    _env: *mut JNIEnv,
    _clazz: jclass,
    traverse_session: jlong,
) {
    let _ = handle_take_box::<RustDicTraverseSession>(traverse_session);
}

fn dic_traverse_session_methods() -> [JNINativeMethod; 3] {
    [
        jni_method(
            c"setDicTraverseSessionNative",
            c"(Ljava/lang/String;J)J",
            jni_set_dic_traverse_session as *mut c_void,
        ),
        jni_method(
            c"initDicTraverseSessionNative",
            c"(JJ[II)V",
            jni_init_dic_traverse_session as *mut c_void,
        ),
        jni_method(
            c"releaseDicTraverseSessionNative",
            c"(J)V",
            jni_release_dic_traverse_session as *mut c_void,
        ),
    ]
}

// ============================================================================
// 3. com/android/inputmethod/latin/utils/BinaryDictionaryUtils (3 native methods)
// ============================================================================

unsafe extern "system" fn jni_create_empty_dict_file(
    env: *mut JNIEnv,
    _clazz: jclass,
    file_path: jstring,
    dict_version: jlong,
    locale: jstring,
    attribute_key_string_array: jobjectArray,
    attribute_value_string_array: jobjectArray,
) -> jboolean {
    let Some(jni) = RawJni::new(env) else {
        return JNI_FALSE;
    };
    let Some(path_str) = jni.get_string(file_path) else {
        return JNI_FALSE;
    };
    if path_str.is_empty() {
        return JNI_FALSE;
    }
    let Some(locale_str) = jni.get_string(locale) else {
        return JNI_FALSE;
    };
    let Some(attrs) =
        jni.construct_attribute_map(attribute_key_string_array, attribute_value_string_array)
    else {
        return JNI_FALSE;
    };
    let locale_cps: Vec<i32> = locale_str.chars().map(|c| c as i32).collect();
    to_jbool(Ver4DictPolicy::create_empty_dict_file(
        Path::new(&path_str),
        dict_version as i32,
        locale_cps,
        attrs,
    ))
}

unsafe extern "system" fn jni_calc_normalized_score(
    env: *mut JNIEnv,
    _clazz: jclass,
    before: jintArray,
    after: jintArray,
    score: jint,
) -> jfloat {
    let Some(jni) = RawJni::new(env) else {
        return 0.0;
    };
    let before_cps = jni.get_int_array_vec(before).unwrap_or_default();
    let after_cps = jni.get_int_array_vec(after).unwrap_or_default();
    calc_normalized_score(&before_cps, &after_cps, score)
}

unsafe extern "system" fn jni_set_current_time_for_test(
    _env: *mut JNIEnv,
    _clazz: jclass,
    current_time: jint,
) -> jint {
    if current_time >= 0 {
        TimeKeeper::start_test_mode_with_force_current_time(current_time);
    } else {
        TimeKeeper::stop_test_mode();
    }
    TimeKeeper::set_current_time();
    TimeKeeper::peek_current_time()
}

fn binary_dictionary_utils_methods() -> [JNINativeMethod; 3] {
    [
        jni_method(
            c"createEmptyDictFileNative",
            c"(Ljava/lang/String;JLjava/lang/String;[Ljava/lang/String;[Ljava/lang/String;)Z",
            jni_create_empty_dict_file as *mut c_void,
        ),
        jni_method(
            c"calcNormalizedScoreNative",
            c"([I[II)F",
            jni_calc_normalized_score as *mut c_void,
        ),
        jni_method(
            c"setCurrentTimeForTestNative",
            c"(I)I",
            jni_set_current_time_for_test as *mut c_void,
        ),
    ]
}

// ============================================================================
// 4. com/android/inputmethod/latin/BinaryDictionary (23 native methods)
// ============================================================================

unsafe extern "system" fn jni_open(
    env: *mut JNIEnv,
    _clazz: jclass,
    source_dir: jstring,
    dict_offset: jlong,
    dict_size: jlong,
    is_updatable: jboolean,
) -> jlong {
    let Some(jni) = RawJni::new(env) else {
        return 0;
    };
    let Some(dir_str) = jni.get_string(source_dir) else {
        return 0;
    };
    if dir_str.is_empty() || dict_offset < 0 || dict_size < 0 {
        return 0;
    }
    match RustDictionary::open(
        Path::new(&dir_str),
        dict_offset as usize,
        dict_size as usize,
        is_updatable != JNI_FALSE,
    ) {
        Some(dict) => box_into_handle(dict),
        None => 0,
    }
}

unsafe extern "system" fn jni_create_on_memory(
    env: *mut JNIEnv,
    _clazz: jclass,
    format_version: jlong,
    locale: jstring,
    attribute_key_string_array: jobjectArray,
    attribute_value_string_array: jobjectArray,
) -> jlong {
    let Some(jni) = RawJni::new(env) else {
        return 0;
    };
    let Some(locale_str) = jni.get_string(locale) else {
        return 0;
    };
    let Some(attrs) =
        jni.construct_attribute_map(attribute_key_string_array, attribute_value_string_array)
    else {
        return 0;
    };
    let locale_cps: Vec<i32> = locale_str.chars().map(|c| c as i32).collect();
    match RustDictionary::create_on_memory(format_version as i32, locale_cps, attrs) {
        Some(dict) => box_into_handle(dict),
        None => 0,
    }
}

unsafe extern "system" fn jni_close(_env: *mut JNIEnv, _clazz: jclass, dict: jlong) {
    let _ = handle_take_box::<RustDictionary>(dict);
}

unsafe extern "system" fn jni_get_format_version(
    _env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
) -> jint {
    match handle_as_ref::<RustDictionary>(dict) {
        Some(d) => d.format_version(),
        None => 0,
    }
}

unsafe extern "system" fn jni_get_header_info(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    out_header_size: jintArray,
    out_format_version: jintArray,
    out_attribute_keys: jobject,
    out_attribute_values: jobject,
) {
    let Some(jni) = RawJni::new(env) else {
        return;
    };
    let Some(d) = handle_as_ref::<RustDictionary>(dict) else {
        return;
    };
    let header = d.header();
    let _ = jni.put_int(out_header_size, 0, header.size as i32);
    let _ = jni.put_int(out_format_version, 0, header.format_version);

    let Some(array_list_cls) = jni.find_class(c"java/util/ArrayList") else {
        return;
    };
    let Some(add_mid) = jni.get_method_id(array_list_cls, c"add", c"(Ljava/lang/Object;)Z") else {
        jni.delete_local_ref(array_list_cls);
        return;
    };
    for (k, v) in &header.attributes {
        let k_arr = jni.new_int_array(k.len());
        if !k_arr.is_null() {
            jni.output_code_points(k_arr, 0, k.len(), k, false);
            let _ = jni.call_boolean_method_1(out_attribute_keys, add_mid, jvalue { l: k_arr });
            jni.delete_local_ref(k_arr);
        }
        let v_arr = jni.new_int_array(v.len());
        if !v_arr.is_null() {
            jni.output_code_points(v_arr, 0, v.len(), v, false);
            let _ = jni.call_boolean_method_1(out_attribute_values, add_mid, jvalue { l: v_arr });
            jni.delete_local_ref(v_arr);
        }
    }
    jni.delete_local_ref(array_list_cls);
}

unsafe extern "system" fn jni_flush(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    file_path: jstring,
) -> jboolean {
    let Some(jni) = RawJni::new(env) else {
        return JNI_FALSE;
    };
    let Some(d) = handle_as_mut::<RustDictionary>(dict) else {
        return JNI_FALSE;
    };
    let Some(path_str) = jni.get_string(file_path) else {
        return JNI_FALSE;
    };
    if path_str.is_empty() {
        return JNI_FALSE;
    }
    to_jbool(d.flush(Path::new(&path_str)))
}

unsafe extern "system" fn jni_needs_to_run_gc(
    _env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    minds_block_by_gc: jboolean,
) -> jboolean {
    let Some(d) = handle_as_ref::<RustDictionary>(dict) else {
        return JNI_FALSE;
    };
    to_jbool(d.needs_to_run_gc(minds_block_by_gc != JNI_FALSE))
}

unsafe extern "system" fn jni_flush_with_gc(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    file_path: jstring,
) -> jboolean {
    let Some(jni) = RawJni::new(env) else {
        return JNI_FALSE;
    };
    let Some(d) = handle_as_mut::<RustDictionary>(dict) else {
        return JNI_FALSE;
    };
    let Some(path_str) = jni.get_string(file_path) else {
        return JNI_FALSE;
    };
    if path_str.is_empty() {
        return JNI_FALSE;
    }
    to_jbool(d.flush_with_gc(Path::new(&path_str)))
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn jni_get_suggestions(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    proximity_info: jlong,
    dic_traverse_session: jlong,
    x_coordinates_array: jintArray,
    y_coordinates_array: jintArray,
    _times_array: jintArray,
    _pointer_ids_array: jintArray,
    input_code_points_array: jintArray,
    input_size: jint,
    suggest_options: jintArray,
    prev_word_code_point_arrays: jobjectArray,
    is_beginning_of_sentence_array: jbooleanArray,
    prev_word_count: jint,
    out_suggestion_count: jintArray,
    out_code_points_array: jintArray,
    out_scores_array: jintArray,
    out_space_indices_array: jintArray,
    out_types_array: jintArray,
    out_auto_commit_first_word_confidence_array: jintArray,
    in_out_weight_of_lang_model_vs_spatial_model: jfloatArray,
) {
    let Some(jni) = RawJni::new(env) else {
        return;
    };
    let _ = jni.put_int(out_suggestion_count, 0, 0);

    let Some(d) = handle_as_ref::<RustDictionary>(dict) else {
        return;
    };
    let Some(sess) = handle_as_mut::<RustDicTraverseSession>(dic_traverse_session) else {
        return;
    };
    if input_size < 0 {
        return;
    }
    let out_cp_len = jni.get_array_len(out_code_points_array).unwrap_or(0);
    let out_scores_len = jni.get_array_len(out_scores_array).unwrap_or(0);
    let out_conf_len = jni
        .get_array_len(out_auto_commit_first_word_confidence_array)
        .unwrap_or(0);
    if out_cp_len != MAX_WORD_LENGTH * MAX_RESULTS
        || out_scores_len != MAX_RESULTS
        || out_conf_len != 1
    {
        return;
    }

    let in_len = (input_size as usize).min(MAX_WORD_LENGTH);
    let xs = if in_len > 0 {
        jni.get_int_array_prefix(x_coordinates_array, in_len)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let ys = if in_len > 0 {
        jni.get_int_array_prefix(y_coordinates_array, in_len)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let input_cps = jni
        .get_int_array_vec(input_code_points_array)
        .unwrap_or_default();
    let opts_raw = jni.get_int_array_vec(suggest_options).unwrap_or_default();
    let opts = NativeSuggestOptions::from_raw(&opts_raw);
    let weight = jni
        .get_float_at(in_out_weight_of_lang_model_vs_spatial_model, 0)
        .unwrap_or(-1.0);
    let ngram_ctx = jni.construct_ngram_context(
        prev_word_code_point_arrays,
        is_beginning_of_sentence_array,
        prev_word_count,
    );
    let pinfo = handle_as_ref::<BbProximityInfo>(proximity_info);

    let mut results = if opts.is_gesture || in_len > 0 {
        d.get_suggestions(
            pinfo,
            Some(sess),
            &xs,
            &ys,
            &input_cps,
            in_len,
            &ngram_ctx,
            &opts,
            weight,
            MAX_RESULTS,
        )
    } else {
        d.get_predictions(&ngram_ctx, MAX_RESULTS)
    };

    // Output suggestions matching C++ SuggestionResults::outputSuggestions (worst-first pop,
    // autoCommitFirstWordConfidence populated from the final/best suggestion).
    let mut output_index = 0usize;
    while let Some(entry) = results.pop_worst() {
        if output_index >= MAX_RESULTS {
            break;
        }
        let start = output_index * MAX_WORD_LENGTH;
        jni.output_code_points(
            out_code_points_array,
            start,
            MAX_WORD_LENGTH,
            &entry.code_points,
            true,
        );
        let _ = jni.put_int(out_scores_array, output_index, entry.score);
        let _ = jni.put_int(
            out_space_indices_array,
            output_index,
            entry.index_to_partial_commit,
        );
        let _ = jni.put_int(out_types_array, output_index, entry.kind);
        if results.is_empty() {
            let _ = jni.put_int(
                out_auto_commit_first_word_confidence_array,
                0,
                entry.auto_commit_first_word_confidence,
            );
        }
        output_index += 1;
    }
    let _ = jni.put_int(out_suggestion_count, 0, output_index as i32);
    let _ = jni.put_float(
        in_out_weight_of_lang_model_vs_spatial_model,
        0,
        results.get_weight(),
    );
}

unsafe extern "system" fn jni_get_probability(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    word: jintArray,
) -> jint {
    let Some(jni) = RawJni::new(env) else {
        return NOT_A_PROBABILITY;
    };
    let Some(d) = handle_as_ref::<RustDictionary>(dict) else {
        return NOT_A_PROBABILITY;
    };
    let Some(cps) = jni.get_int_array_vec(word) else {
        return NOT_A_PROBABILITY;
    };
    d.get_probability(&cps)
}

unsafe extern "system" fn jni_get_max_probability_of_exact_matches(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    word: jintArray,
) -> jint {
    let Some(jni) = RawJni::new(env) else {
        return NOT_A_PROBABILITY;
    };
    let Some(d) = handle_as_ref::<RustDictionary>(dict) else {
        return NOT_A_PROBABILITY;
    };
    let Some(cps) = jni.get_int_array_vec(word) else {
        return NOT_A_PROBABILITY;
    };
    d.get_max_probability_of_exact_matches(&cps)
}

unsafe extern "system" fn jni_get_ngram_probability(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    prev_word_code_point_arrays: jobjectArray,
    is_beginning_of_sentence_array: jbooleanArray,
    word: jintArray,
) -> jint {
    let Some(jni) = RawJni::new(env) else {
        return NOT_A_PROBABILITY;
    };
    let Some(d) = handle_as_ref::<RustDictionary>(dict) else {
        return NOT_A_PROBABILITY;
    };
    let Some(word_cps) = jni.get_int_array_vec(word) else {
        return NOT_A_PROBABILITY;
    };
    let prev_len = jni.get_array_len(prev_word_code_point_arrays).unwrap_or(0) as jint;
    let ctx = jni.construct_ngram_context(
        prev_word_code_point_arrays,
        is_beginning_of_sentence_array,
        prev_len,
    );
    d.get_ngram_probability(Some(&ctx), &word_cps)
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn jni_get_word_property(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    word: jintArray,
    is_beginning_of_sentence: jboolean,
    out_code_points: jintArray,
    out_flags: jbooleanArray,
    out_probability_info: jintArray,
    out_ngram_prev_words_array: jobject,
    out_ngram_prev_word_is_bos_array: jobject,
    out_ngram_targets: jobject,
    out_ngram_probability_info: jobject,
    out_shortcut_targets: jobject,
    out_shortcut_probabilities: jobject,
) {
    let Some(jni) = RawJni::new(env) else {
        return;
    };
    let Some(d) = handle_as_ref::<RustDictionary>(dict) else {
        return;
    };
    let Some(mut word_cps) = jni.get_int_array_vec(word) else {
        return;
    };
    if word_cps.len() > MAX_WORD_LENGTH {
        return;
    }
    if is_beginning_of_sentence != JNI_FALSE {
        if word_cps.len() >= MAX_WORD_LENGTH {
            return;
        }
        word_cps.insert(0, CODE_POINT_BEGINNING_OF_SENTENCE);
    }
    let prop = d.get_word_property(&word_cps);
    jni.output_word_property(
        &prop,
        out_code_points,
        out_flags,
        out_probability_info,
        out_ngram_prev_words_array,
        out_ngram_prev_word_is_bos_array,
        out_ngram_targets,
        out_ngram_probability_info,
        out_shortcut_targets,
        out_shortcut_probabilities,
    );
}

unsafe extern "system" fn jni_get_next_word(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    token: jint,
    out_code_points: jintArray,
    out_is_beginning_of_sentence: jbooleanArray,
) -> jint {
    let Some(jni) = RawJni::new(env) else {
        return 0;
    };
    let Some(d) = handle_as_mut::<RustDictionary>(dict) else {
        return 0;
    };
    if jni.get_array_len(out_code_points).unwrap_or(0) != MAX_WORD_LENGTH {
        return 0;
    }
    let mut buf = [0i32; MAX_WORD_LENGTH];
    let (next_token, count) = d.get_next_word_and_next_token(token, &mut buf);
    jni.output_code_points(out_code_points, 0, MAX_WORD_LENGTH, &buf[..count], false);
    let is_bos = count > 0 && buf[0] == CODE_POINT_BEGINNING_OF_SENTENCE;
    let _ = jni.put_boolean(out_is_beginning_of_sentence, 0, is_bos);
    next_token
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn jni_add_unigram_entry(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    word: jintArray,
    probability: jint,
    shortcut_target: jintArray,
    shortcut_probability: jint,
    is_beginning_of_sentence: jboolean,
    is_not_a_word: jboolean,
    is_possibly_offensive: jboolean,
    timestamp: jint,
) -> jboolean {
    let Some(jni) = RawJni::new(env) else {
        return JNI_FALSE;
    };
    let Some(d) = handle_as_mut::<RustDictionary>(dict) else {
        return JNI_FALSE;
    };
    let Some(word_cps) = jni.get_int_array_vec(word) else {
        return JNI_FALSE;
    };
    let mut shortcuts = Vec::new();
    if let Some(sc_cps) = jni.get_int_array_vec(shortcut_target) {
        if !sc_cps.is_empty() {
            shortcuts.push(ShortcutProperty {
                target_code_points: sc_cps,
                probability: shortcut_probability,
            });
        }
    }
    let prop = UnigramProperty {
        represents_beginning_of_sentence: is_beginning_of_sentence != JNI_FALSE,
        is_not_a_word: is_not_a_word != JNI_FALSE,
        is_blacklisted: false,
        is_possibly_offensive: is_possibly_offensive != JNI_FALSE,
        probability,
        historical_info: BbHistoricalInfo {
            timestamp,
            level: 0,
            count: 1,
        },
        shortcuts,
    };
    to_jbool(d.add_unigram_entry(&word_cps, &prop))
}

unsafe extern "system" fn jni_remove_unigram_entry(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    word: jintArray,
) -> jboolean {
    let Some(jni) = RawJni::new(env) else {
        return JNI_FALSE;
    };
    let Some(d) = handle_as_mut::<RustDictionary>(dict) else {
        return JNI_FALSE;
    };
    let Some(word_cps) = jni.get_int_array_vec(word) else {
        return JNI_FALSE;
    };
    to_jbool(d.remove_unigram_entry(&word_cps))
}

unsafe extern "system" fn jni_add_ngram_entry(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    prev_word_code_point_arrays: jobjectArray,
    is_beginning_of_sentence_array: jbooleanArray,
    word: jintArray,
    probability: jint,
    timestamp: jint,
) -> jboolean {
    let Some(jni) = RawJni::new(env) else {
        return JNI_FALSE;
    };
    let Some(d) = handle_as_mut::<RustDictionary>(dict) else {
        return JNI_FALSE;
    };
    let Some(word_cps) = jni.get_int_array_vec(word) else {
        return JNI_FALSE;
    };
    let prev_len = jni.get_array_len(prev_word_code_point_arrays).unwrap_or(0) as jint;
    let ctx = jni.construct_ngram_context(
        prev_word_code_point_arrays,
        is_beginning_of_sentence_array,
        prev_len,
    );
    let prop = NgramProperty {
        ngram_context: ctx,
        target_code_points: word_cps,
        probability,
        historical_info: BbHistoricalInfo {
            timestamp,
            level: 0,
            count: 1,
        },
    };
    to_jbool(d.add_ngram_entry(&prop))
}

unsafe extern "system" fn jni_remove_ngram_entry(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    prev_word_code_point_arrays: jobjectArray,
    is_beginning_of_sentence_array: jbooleanArray,
    word: jintArray,
) -> jboolean {
    let Some(jni) = RawJni::new(env) else {
        return JNI_FALSE;
    };
    let Some(d) = handle_as_mut::<RustDictionary>(dict) else {
        return JNI_FALSE;
    };
    let Some(word_cps) = jni.get_int_array_vec(word) else {
        return JNI_FALSE;
    };
    let prev_len = jni.get_array_len(prev_word_code_point_arrays).unwrap_or(0) as jint;
    let ctx = jni.construct_ngram_context(
        prev_word_code_point_arrays,
        is_beginning_of_sentence_array,
        prev_len,
    );
    to_jbool(d.remove_ngram_entry(&ctx, &word_cps))
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn jni_update_entries_for_word_with_ngram_context(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    prev_word_code_point_arrays: jobjectArray,
    is_beginning_of_sentence_array: jbooleanArray,
    word: jintArray,
    is_valid_word: jboolean,
    count: jint,
    timestamp: jint,
) -> jboolean {
    let Some(jni) = RawJni::new(env) else {
        return JNI_FALSE;
    };
    let Some(d) = handle_as_mut::<RustDictionary>(dict) else {
        return JNI_FALSE;
    };
    let Some(word_cps) = jni.get_int_array_vec(word) else {
        return JNI_FALSE;
    };
    let prev_len = jni.get_array_len(prev_word_code_point_arrays).unwrap_or(0) as jint;
    let ctx = jni.construct_ngram_context(
        prev_word_code_point_arrays,
        is_beginning_of_sentence_array,
        prev_len,
    );
    let hi = BbHistoricalInfo {
        timestamp,
        level: 0,
        count,
    };
    to_jbool(d.update_entries_for_word_with_ngram_context(
        &ctx,
        &word_cps,
        is_valid_word != JNI_FALSE,
        hi,
    ))
}

unsafe extern "system" fn jni_update_entries_for_input_events(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    input_events: jobjectArray,
    start_index: jint,
) -> jint {
    let Some(jni) = RawJni::new(env) else {
        return 0;
    };
    let Some(d) = handle_as_mut::<RustDictionary>(dict) else {
        return 0;
    };
    let Some(event_count) = jni.get_array_len(input_events) else {
        return 0;
    };
    if event_count == 0 || start_index < 0 || (start_index as usize) >= event_count {
        return 0;
    }

    // Locate first non-null event to look up field IDs safely.
    let mut sample_obj: jobject = ptr::null_mut();
    for i in (start_index as usize)..event_count {
        let obj = jni.get_object_array_element(input_events, i);
        if !obj.is_null() {
            sample_obj = obj;
            break;
        }
    }
    if sample_obj.is_null() {
        return event_count as jint;
    }
    let Some(event_cls) = jni.get_object_class(sample_obj) else {
        jni.delete_local_ref(sample_obj);
        return 0;
    };
    jni.delete_local_ref(sample_obj);

    let target_word_fid = jni.get_field_id(event_cls, c"mTargetWord", c"[I");
    let prev_count_fid = jni.get_field_id(event_cls, c"mPrevWordsCount", c"I");
    let prev_array_fid = jni.get_field_id(event_cls, c"mPrevWordArray", c"[[I");
    let prev_bos_fid = jni.get_field_id(
        event_cls,
        c"mIsPrevWordBeginningOfSentenceArray",
        c"[Z",
    );
    // Note: WordInputEventForPersonalization in HeliBoard does not declare `mIsValid`;
    // `get_field_id` clears any NoSuchFieldError cleanly and defaults `is_valid = true`.
    let is_valid_fid = jni.get_field_id(event_cls, c"mIsValid", c"Z");
    let timestamp_fid = jni.get_field_id(event_cls, c"mTimestamp", c"I");
    jni.delete_local_ref(event_cls);

    let (Some(tw_fid), Some(pc_fid), Some(pa_fid), Some(pb_fid), Some(ts_fid)) = (
        target_word_fid,
        prev_count_fid,
        prev_array_fid,
        prev_bos_fid,
        timestamp_fid,
    ) else {
        return 0;
    };

    for i in (start_index as usize)..event_count {
        let ev = jni.get_object_array_element(input_events, i);
        if ev.is_null() {
            continue;
        }
        let target_arr = jni.get_object_field(ev, tw_fid) as jintArray;
        let word_cps = jni.get_int_array_vec(target_arr).unwrap_or_default();
        jni.delete_local_ref(target_arr);

        let prev_word_count = jni.get_int_field(ev, pc_fid);
        let prev_word_arr = jni.get_object_field(ev, pa_fid) as jobjectArray;
        let prev_bos_arr = jni.get_object_field(ev, pb_fid) as jbooleanArray;
        let is_valid = match is_valid_fid {
            Some(fid) => jni.get_boolean_field(ev, fid),
            None => true,
        };
        let timestamp = jni.get_int_field(ev, ts_fid);

        let ctx = jni.construct_ngram_context(prev_word_arr, prev_bos_arr, prev_word_count);
        jni.delete_local_ref(prev_word_arr);
        jni.delete_local_ref(prev_bos_arr);
        jni.delete_local_ref(ev);

        let hi = BbHistoricalInfo {
            timestamp,
            level: 0,
            count: 1,
        };
        let _ = d.update_entries_for_word_with_ngram_context(&ctx, &word_cps, is_valid, hi);
        if d.needs_to_run_gc(true) {
            return (i + 1) as jint;
        }
    }
    event_count as jint
}

unsafe extern "system" fn jni_get_property(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    query: jstring,
) -> jstring {
    let Some(jni) = RawJni::new(env) else {
        return ptr::null_mut();
    };
    let Some(d) = handle_as_ref::<RustDictionary>(dict) else {
        return jni.new_string("");
    };
    let query_str = jni.get_string(query).unwrap_or_default();
    let result = d.get_property(&query_str);
    jni.new_string(&result)
}

unsafe extern "system" fn jni_is_corrupted(
    _env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
) -> jboolean {
    let Some(d) = handle_as_ref::<RustDictionary>(dict) else {
        return JNI_FALSE;
    };
    to_jbool(d.is_corrupted())
}

unsafe extern "system" fn jni_migrate(
    env: *mut JNIEnv,
    _clazz: jclass,
    dict: jlong,
    dict_file_path: jstring,
    new_format_version: jlong,
) -> jboolean {
    let Some(jni) = RawJni::new(env) else {
        return JNI_FALSE;
    };
    let Some(d) = handle_as_mut::<RustDictionary>(dict) else {
        return JNI_FALSE;
    };
    let Some(path_str) = jni.get_string(dict_file_path) else {
        return JNI_FALSE;
    };
    if path_str.is_empty() {
        return JNI_FALSE;
    }
    to_jbool(d.migrate(Path::new(&path_str), new_format_version as i32))
}

fn binary_dictionary_methods() -> [JNINativeMethod; 23] {
    [
        jni_method(
            c"openNative",
            c"(Ljava/lang/String;JJZ)J",
            jni_open as *mut c_void,
        ),
        jni_method(
            c"createOnMemoryNative",
            c"(JLjava/lang/String;[Ljava/lang/String;[Ljava/lang/String;)J",
            jni_create_on_memory as *mut c_void,
        ),
        jni_method(c"closeNative", c"(J)V", jni_close as *mut c_void),
        jni_method(
            c"getFormatVersionNative",
            c"(J)I",
            jni_get_format_version as *mut c_void,
        ),
        jni_method(
            c"getHeaderInfoNative",
            c"(J[I[ILjava/util/ArrayList;Ljava/util/ArrayList;)V",
            jni_get_header_info as *mut c_void,
        ),
        jni_method(
            c"flushNative",
            c"(JLjava/lang/String;)Z",
            jni_flush as *mut c_void,
        ),
        jni_method(
            c"needsToRunGCNative",
            c"(JZ)Z",
            jni_needs_to_run_gc as *mut c_void,
        ),
        jni_method(
            c"flushWithGCNative",
            c"(JLjava/lang/String;)Z",
            jni_flush_with_gc as *mut c_void,
        ),
        jni_method(
            c"getSuggestionsNative",
            c"(JJJ[I[I[I[I[II[I[[I[ZI[I[I[I[I[I[I[F)V",
            jni_get_suggestions as *mut c_void,
        ),
        jni_method(
            c"getProbabilityNative",
            c"(J[I)I",
            jni_get_probability as *mut c_void,
        ),
        jni_method(
            c"getMaxProbabilityOfExactMatchesNative",
            c"(J[I)I",
            jni_get_max_probability_of_exact_matches as *mut c_void,
        ),
        jni_method(
            c"getNgramProbabilityNative",
            c"(J[[I[Z[I)I",
            jni_get_ngram_probability as *mut c_void,
        ),
        jni_method(
            c"getWordPropertyNative",
            c"(J[IZ[I[Z[ILjava/util/ArrayList;Ljava/util/ArrayList;Ljava/util/ArrayList;Ljava/util/ArrayList;Ljava/util/ArrayList;Ljava/util/ArrayList;)V",
            jni_get_word_property as *mut c_void,
        ),
        jni_method(
            c"getNextWordNative",
            c"(JI[I[Z)I",
            jni_get_next_word as *mut c_void,
        ),
        jni_method(
            c"addUnigramEntryNative",
            c"(J[II[IIZZZI)Z",
            jni_add_unigram_entry as *mut c_void,
        ),
        jni_method(
            c"removeUnigramEntryNative",
            c"(J[I)Z",
            jni_remove_unigram_entry as *mut c_void,
        ),
        jni_method(
            c"addNgramEntryNative",
            c"(J[[I[Z[III)Z",
            jni_add_ngram_entry as *mut c_void,
        ),
        jni_method(
            c"removeNgramEntryNative",
            c"(J[[I[Z[I)Z",
            jni_remove_ngram_entry as *mut c_void,
        ),
        jni_method(
            c"updateEntriesForWordWithNgramContextNative",
            c"(J[[I[Z[IZII)Z",
            jni_update_entries_for_word_with_ngram_context as *mut c_void,
        ),
        jni_method(
            c"updateEntriesForInputEventsNative",
            c"(J[Lcom/android/inputmethod/latin/utils/WordInputEventForPersonalization;I)I",
            jni_update_entries_for_input_events as *mut c_void,
        ),
        jni_method(
            c"getPropertyNative",
            c"(JLjava/lang/String;)Ljava/lang/String;",
            jni_get_property as *mut c_void,
        ),
        jni_method(
            c"isCorruptedNative",
            c"(J)Z",
            jni_is_corrupted as *mut c_void,
        ),
        jni_method(
            c"migrateNative",
            c"(JLjava/lang/String;J)Z",
            jni_migrate as *mut c_void,
        ),
    ]
}

// ============================================================================
// JNI_OnLoad — registers all 31 native methods across all 4 Java classes
// ============================================================================

#[no_mangle]
pub unsafe extern "system" fn JNI_OnLoad(vm: *mut JavaVM, _reserved: *mut c_void) -> jint {
    if vm.is_null() {
        return JNI_ERR;
    }
    let Some(invoke_vt) = (*vm).as_ref() else {
        return JNI_ERR;
    };
    let Some(get_env) = invoke_vt.GetEnv else {
        return JNI_ERR;
    };
    let mut env_ptr: *mut c_void = ptr::null_mut();
    if get_env(vm, &mut env_ptr, JNI_VERSION_1_6) != JNI_OK || env_ptr.is_null() {
        return JNI_ERR;
    }
    let Some(jni) = RawJni::new(env_ptr as *mut JNIEnv) else {
        return JNI_ERR;
    };

    if !jni.register_natives(
        c"com/android/inputmethod/keyboard/ProximityInfo",
        &proximity_info_methods(),
    ) {
        return JNI_ERR;
    }
    if !jni.register_natives(
        c"com/android/inputmethod/latin/DicTraverseSession",
        &dic_traverse_session_methods(),
    ) {
        return JNI_ERR;
    }
    if !jni.register_natives(
        c"com/android/inputmethod/latin/utils/BinaryDictionaryUtils",
        &binary_dictionary_utils_methods(),
    ) {
        return JNI_ERR;
    }
    if !jni.register_natives(
        c"com/android/inputmethod/latin/BinaryDictionary",
        &binary_dictionary_methods(),
    ) {
        return JNI_ERR;
    }

    JNI_VERSION_1_6
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jni_helpers::{sanitize_code_points_for_jni, CODE_POINT_REPLACEMENT_CHARACTER};
    use std::ffi::CStr;

    #[test]
    fn registers_exact_31_native_methods_with_non_null_fn_ptrs() {
        let p = proximity_info_methods();
        let s = dic_traverse_session_methods();
        let u = binary_dictionary_utils_methods();
        let b = binary_dictionary_methods();
        assert_eq!(p.len() + s.len() + u.len() + b.len(), 31);

        let all = p
            .iter()
            .chain(s.iter())
            .chain(u.iter())
            .chain(b.iter());
        for m in all {
            assert!(!m.name.is_null());
            assert!(!m.signature.is_null());
            assert!(!m.fnPtr.is_null());
            let name = unsafe { CStr::from_ptr(m.name) }.to_str().unwrap();
            let sig = unsafe { CStr::from_ptr(m.signature) }.to_str().unwrap();
            assert!(name.ends_with("Native"), "unexpected native name: {name}");
            assert!(sig.starts_with('('), "invalid JNI signature for {name}: {sig}");
        }
    }

    #[test]
    fn sanitize_code_points_strips_bos_and_replaces_control_and_invalid() {
        let input = [
            CODE_POINT_BEGINNING_OF_SENTENCE,
            'h' as i32,
            0x01,
            0x1F,
            'i' as i32,
            -5,
            0x110001,
            0x1F600,
        ];
        let out = sanitize_code_points_for_jni(&input, 16);
        assert_eq!(
            out,
            vec![
                'h' as i32,
                CODE_POINT_REPLACEMENT_CHARACTER,
                CODE_POINT_REPLACEMENT_CHARACTER,
                'i' as i32,
                CODE_POINT_REPLACEMENT_CHARACTER,
                CODE_POINT_REPLACEMENT_CHARACTER,
                0x1F600,
            ]
        );
    }

    #[test]
    fn null_env_and_zero_handles_are_safe() {
        unsafe {
            assert_eq!(JNI_OnLoad(ptr::null_mut(), ptr::null_mut()), JNI_ERR);
            assert_eq!(
                jni_get_format_version(ptr::null_mut(), ptr::null_mut(), 0),
                0
            );
            assert_eq!(
                jni_is_corrupted(ptr::null_mut(), ptr::null_mut(), 0),
                JNI_FALSE
            );
            assert_eq!(
                jni_needs_to_run_gc(ptr::null_mut(), ptr::null_mut(), 0, JNI_TRUE),
                JNI_FALSE
            );
            jni_close(ptr::null_mut(), ptr::null_mut(), 0);
            jni_release_proximity_info(ptr::null_mut(), ptr::null_mut(), 0);
            jni_release_dic_traverse_session(ptr::null_mut(), ptr::null_mut(), 0);
        }
    }
}
