// SPDX-License-Identifier: GPL-3.0-only
//! Panic-free, bounds-checked, exception-safe JNI helper layer built directly on `jni::sys`.
//!
//! Avoids C variadics by using `*MethodA` + `jvalue`, uses UTF-16 `GetStringChars`/`NewString`
//! for full Unicode (including astral code points / emoji) without Modified UTF-8 pitfalls,
//! explicitly deletes every local reference created in loops to respect Android's 512-entry
//! local reference table limit, and checks/clears pending JNI exceptions cleanly.

use std::collections::BTreeMap;
use std::ffi::CStr;
use std::os::raw::c_char;
use std::ptr;

use biancaboard_core::char_utils::is_in_unicode_space;
use biancaboard_core::defines::{
    CODE_POINT_BEGINNING_OF_SENTENCE, MAX_PREV_WORD_COUNT_FOR_N_GRAM, MAX_WORD_LENGTH,
};
use biancaboard_core::ver4_dict::{NgramContext, WordProperty};
use jni::sys::{
    jarray, jboolean, jbooleanArray, jchar, jclass, jfieldID, jfloat, jfloatArray, jint, jintArray,
    jlong, jmethodID, jobject, jobjectArray, jsize, jstring, jvalue, JNIEnv, JNINativeInterface_,
    JNI_FALSE, JNI_TRUE,
};

pub const CODE_POINT_REPLACEMENT_CHARACTER: i32 = 0xFFFD;
pub const CODE_POINT_NULL: i32 = 0;

/// Sanitizes code points matching `JniDataUtils::outputCodePoints`:
/// skips `CODE_POINT_BEGINNING_OF_SENTENCE`, replaces control chars (`0x01..=0x1F`) and
/// non-Unicode values with `U+FFFD` (`0xFFFD`), and clamps to `max_length`.
pub fn sanitize_code_points_for_jni(code_points: &[i32], max_length: usize) -> Vec<i32> {
    let limit = code_points.len().min(max_length);
    let mut out = Vec::with_capacity(limit);
    for &cp in &code_points[..limit] {
        if !is_in_unicode_space(cp) {
            if cp == CODE_POINT_BEGINNING_OF_SENTENCE {
                continue;
            }
            out.push(CODE_POINT_REPLACEMENT_CHARACTER);
        } else if (0x01..=0x1F).contains(&cp) {
            out.push(CODE_POINT_REPLACEMENT_CHARACTER);
        } else {
            out.push(cp);
        }
    }
    out
}

/// Converts a raw `jlong` native pointer back to an immutable reference, returning `None` for 0.
#[inline]
pub unsafe fn handle_as_ref<'a, T>(handle: jlong) -> Option<&'a T> {
    if handle == 0 {
        None
    } else {
        (handle as usize as *const T).as_ref()
    }
}

/// Converts a raw `jlong` native pointer back to a mutable reference, returning `None` for 0.
#[inline]
pub unsafe fn handle_as_mut<'a, T>(handle: jlong) -> Option<&'a mut T> {
    if handle == 0 {
        None
    } else {
        (handle as usize as *mut T).as_mut()
    }
}

/// Reclaims ownership of a `Box<T>` stored in a `jlong` native handle, returning `None` for 0.
#[inline]
pub unsafe fn handle_take_box<T>(handle: jlong) -> Option<Box<T>> {
    if handle == 0 {
        None
    } else {
        Some(Box::from_raw(handle as usize as *mut T))
    }
}

/// Converts a `Box<T>` into an opaque `jlong` handle for Java storage.
#[inline]
pub fn box_into_handle<T>(value: T) -> jlong {
    Box::into_raw(Box::new(value)) as usize as jlong
}

/// Thin wrapper around `*mut JNIEnv` providing panic-free, null-safe, exception-checked JNI ops.
#[derive(Clone, Copy)]
pub struct RawJni {
    pub env: *mut JNIEnv,
}

impl RawJni {
    #[inline]
    pub fn new(env: *mut JNIEnv) -> Option<Self> {
        if env.is_null() {
            return None;
        }
        unsafe {
            if (*env).is_null() {
                return None;
            }
        }
        Some(Self { env })
    }

    #[inline]
    unsafe fn vtable(&self) -> Option<&JNINativeInterface_> {
        let vt = *self.env;
        vt.as_ref()
    }

    #[inline]
    pub unsafe fn exception_check(&self) -> bool {
        let Some(vt) = self.vtable() else {
            return true;
        };
        let Some(f) = vt.ExceptionCheck else {
            return false;
        };
        f(self.env) != JNI_FALSE
    }

    #[inline]
    pub unsafe fn exception_clear(&self) {
        if let Some(vt) = self.vtable() {
            if let Some(f) = vt.ExceptionClear {
                f(self.env);
            }
        }
    }

    #[inline]
    pub unsafe fn clear_if_exception(&self) -> bool {
        if self.exception_check() {
            self.exception_clear();
            true
        } else {
            false
        }
    }

    #[inline]
    pub unsafe fn delete_local_ref(&self, obj: jobject) {
        if obj.is_null() {
            return;
        }
        if let Some(vt) = self.vtable() {
            if let Some(f) = vt.DeleteLocalRef {
                f(self.env, obj);
            }
        }
    }

    pub unsafe fn find_class(&self, name: &CStr) -> Option<jclass> {
        let vt = self.vtable()?;
        let f = vt.FindClass?;
        let cls = f(self.env, name.as_ptr());
        if self.clear_if_exception() || cls.is_null() {
            if !cls.is_null() {
                self.delete_local_ref(cls);
            }
            None
        } else {
            Some(cls)
        }
    }

    pub unsafe fn get_object_class(&self, obj: jobject) -> Option<jclass> {
        if obj.is_null() {
            return None;
        }
        let vt = self.vtable()?;
        let f = vt.GetObjectClass?;
        let cls = f(self.env, obj);
        if self.clear_if_exception() || cls.is_null() {
            if !cls.is_null() {
                self.delete_local_ref(cls);
            }
            None
        } else {
            Some(cls)
        }
    }

    pub unsafe fn get_method_id(
        &self,
        cls: jclass,
        name: &CStr,
        sig: &CStr,
    ) -> Option<jmethodID> {
        if cls.is_null() {
            return None;
        }
        let vt = self.vtable()?;
        let f = vt.GetMethodID?;
        let mid = f(self.env, cls, name.as_ptr(), sig.as_ptr());
        if self.clear_if_exception() || mid.is_null() {
            None
        } else {
            Some(mid)
        }
    }

    pub unsafe fn get_static_method_id(
        &self,
        cls: jclass,
        name: &CStr,
        sig: &CStr,
    ) -> Option<jmethodID> {
        if cls.is_null() {
            return None;
        }
        let vt = self.vtable()?;
        let f = vt.GetStaticMethodID?;
        let mid = f(self.env, cls, name.as_ptr(), sig.as_ptr());
        if self.clear_if_exception() || mid.is_null() {
            None
        } else {
            Some(mid)
        }
    }

    pub unsafe fn get_field_id(
        &self,
        cls: jclass,
        name: &CStr,
        sig: &CStr,
    ) -> Option<jfieldID> {
        if cls.is_null() {
            return None;
        }
        let vt = self.vtable()?;
        let f = vt.GetFieldID?;
        let fid = f(self.env, cls, name.as_ptr(), sig.as_ptr());
        if self.clear_if_exception() || fid.is_null() {
            None
        } else {
            Some(fid)
        }
    }

    pub unsafe fn get_object_field(&self, obj: jobject, fid: jfieldID) -> jobject {
        if obj.is_null() || fid.is_null() {
            return ptr::null_mut();
        }
        let Some(vt) = self.vtable() else {
            return ptr::null_mut();
        };
        let Some(f) = vt.GetObjectField else {
            return ptr::null_mut();
        };
        let val = f(self.env, obj, fid);
        if self.clear_if_exception() {
            if !val.is_null() {
                self.delete_local_ref(val);
            }
            ptr::null_mut()
        } else {
            val
        }
    }

    pub unsafe fn get_int_field(&self, obj: jobject, fid: jfieldID) -> jint {
        if obj.is_null() || fid.is_null() {
            return 0;
        }
        let Some(vt) = self.vtable() else {
            return 0;
        };
        let Some(f) = vt.GetIntField else {
            return 0;
        };
        let val = f(self.env, obj, fid);
        if self.clear_if_exception() {
            0
        } else {
            val
        }
    }

    pub unsafe fn get_boolean_field(&self, obj: jobject, fid: jfieldID) -> bool {
        if obj.is_null() || fid.is_null() {
            return false;
        }
        let Some(vt) = self.vtable() else {
            return false;
        };
        let Some(f) = vt.GetBooleanField else {
            return false;
        };
        let val = f(self.env, obj, fid);
        if self.clear_if_exception() {
            false
        } else {
            val != JNI_FALSE
        }
    }

    pub unsafe fn call_boolean_method_1(
        &self,
        obj: jobject,
        mid: jmethodID,
        arg0: jvalue,
    ) -> bool {
        if obj.is_null() || mid.is_null() {
            return false;
        }
        let Some(vt) = self.vtable() else {
            return false;
        };
        let Some(f) = vt.CallBooleanMethodA else {
            return false;
        };
        let args = [arg0];
        let res = f(self.env, obj, mid, args.as_ptr());
        if self.clear_if_exception() {
            false
        } else {
            res != JNI_FALSE
        }
    }

    pub unsafe fn call_static_object_method_1(
        &self,
        cls: jclass,
        mid: jmethodID,
        arg0: jvalue,
    ) -> jobject {
        if cls.is_null() || mid.is_null() {
            return ptr::null_mut();
        }
        let Some(vt) = self.vtable() else {
            return ptr::null_mut();
        };
        let Some(f) = vt.CallStaticObjectMethodA else {
            return ptr::null_mut();
        };
        let args = [arg0];
        let res = f(self.env, cls, mid, args.as_ptr());
        if self.clear_if_exception() {
            if !res.is_null() {
                self.delete_local_ref(res);
            }
            ptr::null_mut()
        } else {
            res
        }
    }

    /// Reads a Java `String` into a Rust `String` via UTF-16 (`GetStringChars`), handling
    /// null strings, empty strings, and full Unicode safely.
    pub unsafe fn get_string(&self, jstr: jstring) -> Option<String> {
        if jstr.is_null() {
            return None;
        }
        let vt = self.vtable()?;
        let get_len = vt.GetStringLength?;
        let len = get_len(self.env, jstr);
        if self.clear_if_exception() || len < 0 {
            return None;
        }
        if len == 0 {
            return Some(String::new());
        }
        let get_chars = vt.GetStringChars?;
        let rel_chars = vt.ReleaseStringChars?;
        let chars_ptr = get_chars(self.env, jstr, ptr::null_mut());
        if self.clear_if_exception() || chars_ptr.is_null() {
            return None;
        }
        let slice = std::slice::from_raw_parts(chars_ptr, len as usize);
        let decoded: String = char::decode_utf16(slice.iter().copied())
            .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        rel_chars(self.env, jstr, chars_ptr);
        Some(decoded)
    }

    /// Creates a new Java `String` from a Rust `&str` via UTF-16 (`NewString`).
    pub unsafe fn new_string(&self, text: &str) -> jstring {
        let Some(vt) = self.vtable() else {
            return ptr::null_mut();
        };
        let Some(new_str) = vt.NewString else {
            return ptr::null_mut();
        };
        let utf16: Vec<jchar> = text.encode_utf16().collect();
        let res = new_str(self.env, utf16.as_ptr(), utf16.len() as jsize);
        if self.clear_if_exception() {
            if !res.is_null() {
                self.delete_local_ref(res);
            }
            ptr::null_mut()
        } else {
            res
        }
    }

    pub unsafe fn get_array_len(&self, arr: jarray) -> Option<usize> {
        if arr.is_null() {
            return None;
        }
        let vt = self.vtable()?;
        let f = vt.GetArrayLength?;
        let len = f(self.env, arr);
        if self.clear_if_exception() || len < 0 {
            None
        } else {
            Some(len as usize)
        }
    }

    pub unsafe fn get_int_array_vec(&self, arr: jintArray) -> Option<Vec<i32>> {
        let len = self.get_array_len(arr)?;
        if len == 0 {
            return Some(Vec::new());
        }
        let vt = self.vtable()?;
        let f = vt.GetIntArrayRegion?;
        let mut out = vec![0i32; len];
        f(self.env, arr, 0, len as jsize, out.as_mut_ptr());
        if self.clear_if_exception() {
            None
        } else {
            Some(out)
        }
    }

    pub unsafe fn get_int_array_prefix(&self, arr: jintArray, count: usize) -> Option<Vec<i32>> {
        let total = self.get_array_len(arr)?;
        let n = count.min(total);
        if n == 0 {
            return Some(Vec::new());
        }
        let vt = self.vtable()?;
        let f = vt.GetIntArrayRegion?;
        let mut out = vec![0i32; n];
        f(self.env, arr, 0, n as jsize, out.as_mut_ptr());
        if self.clear_if_exception() {
            None
        } else {
            Some(out)
        }
    }

    pub unsafe fn get_float_array_vec(&self, arr: jfloatArray) -> Option<Vec<f32>> {
        let len = self.get_array_len(arr)?;
        if len == 0 {
            return Some(Vec::new());
        }
        let vt = self.vtable()?;
        let f = vt.GetFloatArrayRegion?;
        let mut out = vec![0.0_f32; len];
        f(self.env, arr, 0, len as jsize, out.as_mut_ptr());
        if self.clear_if_exception() {
            None
        } else {
            Some(out)
        }
    }

    pub unsafe fn get_boolean_array_vec(&self, arr: jbooleanArray) -> Option<Vec<bool>> {
        let len = self.get_array_len(arr)?;
        if len == 0 {
            return Some(Vec::new());
        }
        let vt = self.vtable()?;
        let f = vt.GetBooleanArrayRegion?;
        let mut raw = vec![JNI_FALSE; len];
        f(self.env, arr, 0, len as jsize, raw.as_mut_ptr());
        if self.clear_if_exception() {
            None
        } else {
            Some(raw.into_iter().map(|b| b != JNI_FALSE).collect())
        }
    }

    pub unsafe fn set_int_array_region(&self, arr: jintArray, start: usize, data: &[i32]) -> bool {
        if arr.is_null() {
            return false;
        }
        if data.is_empty() {
            return true;
        }
        let Some(total) = self.get_array_len(arr) else {
            return false;
        };
        let Some(end) = start.checked_add(data.len()) else {
            return false;
        };
        if end > total {
            return false;
        }
        let Some(vt) = self.vtable() else {
            return false;
        };
        let Some(f) = vt.SetIntArrayRegion else {
            return false;
        };
        f(
            self.env,
            arr,
            start as jsize,
            data.len() as jsize,
            data.as_ptr(),
        );
        !self.clear_if_exception()
    }

    pub unsafe fn put_int(&self, arr: jintArray, index: usize, value: i32) -> bool {
        self.set_int_array_region(arr, index, &[value])
    }

    pub unsafe fn set_boolean_array_region(
        &self,
        arr: jbooleanArray,
        start: usize,
        data: &[bool],
    ) -> bool {
        if arr.is_null() {
            return false;
        }
        if data.is_empty() {
            return true;
        }
        let Some(total) = self.get_array_len(arr) else {
            return false;
        };
        let Some(end) = start.checked_add(data.len()) else {
            return false;
        };
        if end > total {
            return false;
        }
        let Some(vt) = self.vtable() else {
            return false;
        };
        let Some(f) = vt.SetBooleanArrayRegion else {
            return false;
        };
        let raw: Vec<jboolean> = data
            .iter()
            .map(|&b| if b { JNI_TRUE } else { JNI_FALSE })
            .collect();
        f(
            self.env,
            arr,
            start as jsize,
            raw.len() as jsize,
            raw.as_ptr(),
        );
        !self.clear_if_exception()
    }

    pub unsafe fn put_boolean(&self, arr: jbooleanArray, index: usize, value: bool) -> bool {
        self.set_boolean_array_region(arr, index, &[value])
    }

    pub unsafe fn get_float_at(&self, arr: jfloatArray, index: usize) -> Option<f32> {
        let total = self.get_array_len(arr)?;
        if index >= total {
            return None;
        }
        let vt = self.vtable()?;
        let f = vt.GetFloatArrayRegion?;
        let mut val: jfloat = 0.0;
        f(self.env, arr, index as jsize, 1, &mut val);
        if self.clear_if_exception() {
            None
        } else {
            Some(val)
        }
    }

    pub unsafe fn put_float(&self, arr: jfloatArray, index: usize, value: f32) -> bool {
        let Some(total) = self.get_array_len(arr) else {
            return false;
        };
        if index >= total {
            return false;
        }
        let Some(vt) = self.vtable() else {
            return false;
        };
        let Some(f) = vt.SetFloatArrayRegion else {
            return false;
        };
        f(self.env, arr, index as jsize, 1, &value);
        !self.clear_if_exception()
    }

    pub unsafe fn new_int_array(&self, len: usize) -> jintArray {
        let Some(vt) = self.vtable() else {
            return ptr::null_mut();
        };
        let Some(f) = vt.NewIntArray else {
            return ptr::null_mut();
        };
        let arr = f(self.env, len as jsize);
        if self.clear_if_exception() {
            if !arr.is_null() {
                self.delete_local_ref(arr);
            }
            ptr::null_mut()
        } else {
            arr
        }
    }

    pub unsafe fn new_boolean_array(&self, len: usize) -> jbooleanArray {
        let Some(vt) = self.vtable() else {
            return ptr::null_mut();
        };
        let Some(f) = vt.NewBooleanArray else {
            return ptr::null_mut();
        };
        let arr = f(self.env, len as jsize);
        if self.clear_if_exception() {
            if !arr.is_null() {
                self.delete_local_ref(arr);
            }
            ptr::null_mut()
        } else {
            arr
        }
    }

    pub unsafe fn new_object_array(&self, len: usize, elem_cls: jclass) -> jobjectArray {
        if elem_cls.is_null() {
            return ptr::null_mut();
        }
        let Some(vt) = self.vtable() else {
            return ptr::null_mut();
        };
        let Some(f) = vt.NewObjectArray else {
            return ptr::null_mut();
        };
        let arr = f(self.env, len as jsize, elem_cls, ptr::null_mut());
        if self.clear_if_exception() {
            if !arr.is_null() {
                self.delete_local_ref(arr);
            }
            ptr::null_mut()
        } else {
            arr
        }
    }

    pub unsafe fn get_object_array_element(&self, arr: jobjectArray, index: usize) -> jobject {
        let Some(total) = self.get_array_len(arr) else {
            return ptr::null_mut();
        };
        if index >= total {
            return ptr::null_mut();
        }
        let Some(vt) = self.vtable() else {
            return ptr::null_mut();
        };
        let Some(f) = vt.GetObjectArrayElement else {
            return ptr::null_mut();
        };
        let elem = f(self.env, arr, index as jsize);
        if self.clear_if_exception() {
            if !elem.is_null() {
                self.delete_local_ref(elem);
            }
            ptr::null_mut()
        } else {
            elem
        }
    }

    pub unsafe fn set_object_array_element(
        &self,
        arr: jobjectArray,
        index: usize,
        val: jobject,
    ) -> bool {
        let Some(total) = self.get_array_len(arr) else {
            return false;
        };
        if index >= total {
            return false;
        }
        let Some(vt) = self.vtable() else {
            return false;
        };
        let Some(f) = vt.SetObjectArrayElement else {
            return false;
        };
        f(self.env, arr, index as jsize, val);
        !self.clear_if_exception()
    }

    /// Writes sanitized code points into `out_array` starting at `start` (matching `JniDataUtils::outputCodePoints`).
    pub unsafe fn output_code_points(
        &self,
        out_array: jintArray,
        start: usize,
        max_length: usize,
        code_points: &[i32],
        needs_null_termination: bool,
    ) {
        if out_array.is_null() {
            return;
        }
        let sanitized = sanitize_code_points_for_jni(code_points, max_length);
        let _ = self.set_int_array_region(out_array, start, &sanitized);
        if needs_null_termination && sanitized.len() < max_length {
            let _ = self.put_int(out_array, start + sanitized.len(), CODE_POINT_NULL);
        }
    }

    /// Constructs a `BTreeMap<Vec<i32>, Vec<i32>>` header attribute map from Java `String[]` arrays.
    pub unsafe fn construct_attribute_map(
        &self,
        keys_arr: jobjectArray,
        vals_arr: jobjectArray,
    ) -> Option<BTreeMap<Vec<i32>, Vec<i32>>> {
        let key_count = self.get_array_len(keys_arr)?;
        let val_count = self.get_array_len(vals_arr)?;
        if key_count != val_count {
            return None;
        }
        let mut map = BTreeMap::new();
        for i in 0..key_count {
            let k_obj = self.get_object_array_element(keys_arr, i);
            let k_str = self.get_string(k_obj);
            self.delete_local_ref(k_obj);

            let v_obj = self.get_object_array_element(vals_arr, i);
            let v_str = self.get_string(v_obj);
            self.delete_local_ref(v_obj);

            if let (Some(ks), Some(vs)) = (k_str, v_str) {
                let k_cps: Vec<i32> = ks.chars().map(|c| c as i32).collect();
                let v_cps: Vec<i32> = vs.chars().map(|c| c as i32).collect();
                map.insert(k_cps, v_cps);
            }
        }
        Some(map)
    }

    /// Constructs an `NgramContext` from Java `int[][] prevWords` and `boolean[] isBos`.
    pub unsafe fn construct_ngram_context(
        &self,
        prev_words_arr: jobjectArray,
        is_bos_arr: jbooleanArray,
        prev_word_count: jint,
    ) -> NgramContext {
        if prev_word_count <= 0 || prev_words_arr.is_null() {
            return NgramContext::empty();
        }
        let arr_len = self.get_array_len(prev_words_arr).unwrap_or(0);
        let count = (prev_word_count as usize)
            .min(arr_len)
            .min(MAX_PREV_WORD_COUNT_FOR_N_GRAM);
        let bos_vec = self.get_boolean_array_vec(is_bos_arr).unwrap_or_default();

        let mut words = Vec::with_capacity(count);
        let mut bos_flags = Vec::with_capacity(count);
        for i in 0..count {
            let elem = self.get_object_array_element(prev_words_arr, i);
            if elem.is_null() {
                words.push(Vec::new());
                bos_flags.push(false);
                continue;
            }
            let cps = self.get_int_array_vec(elem).unwrap_or_default();
            self.delete_local_ref(elem);
            if cps.len() > MAX_WORD_LENGTH {
                words.push(Vec::new());
                bos_flags.push(false);
            } else {
                words.push(cps);
                bos_flags.push(bos_vec.get(i).copied().unwrap_or(false));
            }
        }
        NgramContext::new(words, bos_flags)
    }

    /// Marshals `WordProperty` into Java output arrays and `ArrayList`s, matching
    /// `JniDataUtils::outputWordProperty` exactly and freeing every local reference.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn output_word_property(
        &self,
        prop: &WordProperty,
        out_code_points: jintArray,
        out_flags: jbooleanArray,
        out_probability_info: jintArray,
        out_ngram_prev_words: jobject,
        out_ngram_prev_bos: jobject,
        out_ngram_targets: jobject,
        out_ngram_probs: jobject,
        out_shortcut_targets: jobject,
        out_shortcut_probs: jobject,
    ) {
        self.output_code_points(
            out_code_points,
            0,
            MAX_WORD_LENGTH,
            &prop.code_points,
            false,
        );
        let u = &prop.unigram_property;
        let flags = [
            u.is_not_a_word,
            u.is_possibly_offensive,
            !prop.ngram_properties.is_empty(),
            !u.shortcuts.is_empty(),
            u.represents_beginning_of_sentence,
        ];
        let _ = self.set_boolean_array_region(out_flags, 0, &flags);

        let prob_info = [
            u.probability,
            u.historical_info.timestamp,
            u.historical_info.level,
            u.historical_info.count,
        ];
        let _ = self.set_int_array_region(out_probability_info, 0, &prob_info);

        let Some(array_list_cls) = self.find_class(c"java/util/ArrayList") else {
            return;
        };
        let Some(add_mid) =
            self.get_method_id(array_list_cls, c"add", c"(Ljava/lang/Object;)Z")
        else {
            self.delete_local_ref(array_list_cls);
            return;
        };
        let int_array_cls = self.find_class(c"[I");
        let integer_cls = self.find_class(c"java/lang/Integer");
        let integer_value_of_mid = integer_cls.and_then(|cls| {
            self.get_static_method_id(cls, c"valueOf", c"(I)Ljava/lang/Integer;")
        });

        // Output n-grams
        if let Some(ia_cls) = int_array_cls {
            for ng in &prop.ngram_properties {
                let prev_count = ng.ngram_context.prev_word_count();
                let prev_words_2d = self.new_object_array(prev_count, ia_cls);
                let prev_bos_arr = self.new_boolean_array(prev_count);
                if !prev_words_2d.is_null() && !prev_bos_arr.is_null() {
                    for i in 0..prev_count {
                        let nth = ng.ngram_context.nth_prev_word(i + 1);
                        let prev_cp_arr = self.new_int_array(nth.len());
                        if !prev_cp_arr.is_null() {
                            self.output_code_points(prev_cp_arr, 0, nth.len(), nth, false);
                            let _ = self.set_object_array_element(prev_words_2d, i, prev_cp_arr);
                            self.delete_local_ref(prev_cp_arr);
                        }
                        let _ = self.put_boolean(
                            prev_bos_arr,
                            i,
                            ng.ngram_context.is_nth_prev_word_bos(i + 1),
                        );
                    }
                    let _ = self.call_boolean_method_1(
                        out_ngram_prev_words,
                        add_mid,
                        jvalue { l: prev_words_2d },
                    );
                    let _ = self.call_boolean_method_1(
                        out_ngram_prev_bos,
                        add_mid,
                        jvalue { l: prev_bos_arr },
                    );
                }
                self.delete_local_ref(prev_words_2d);
                self.delete_local_ref(prev_bos_arr);

                let target_arr = self.new_int_array(ng.target_code_points.len());
                if !target_arr.is_null() {
                    self.output_code_points(
                        target_arr,
                        0,
                        ng.target_code_points.len(),
                        &ng.target_code_points,
                        false,
                    );
                    let _ = self.call_boolean_method_1(
                        out_ngram_targets,
                        add_mid,
                        jvalue { l: target_arr },
                    );
                    self.delete_local_ref(target_arr);
                }

                let ng_prob = [
                    ng.probability,
                    ng.historical_info.timestamp,
                    ng.historical_info.level,
                    ng.historical_info.count,
                ];
                let ng_prob_arr = self.new_int_array(ng_prob.len());
                if !ng_prob_arr.is_null() {
                    let _ = self.set_int_array_region(ng_prob_arr, 0, &ng_prob);
                    let _ = self.call_boolean_method_1(
                        out_ngram_probs,
                        add_mid,
                        jvalue { l: ng_prob_arr },
                    );
                    self.delete_local_ref(ng_prob_arr);
                }
            }
            self.delete_local_ref(ia_cls);
        }

        // Output shortcuts
        for sc in &u.shortcuts {
            let sc_arr = self.new_int_array(sc.target_code_points.len());
            if !sc_arr.is_null() {
                self.output_code_points(
                    sc_arr,
                    0,
                    sc.target_code_points.len(),
                    &sc.target_code_points,
                    false,
                );
                let _ = self.call_boolean_method_1(
                    out_shortcut_targets,
                    add_mid,
                    jvalue { l: sc_arr },
                );
                self.delete_local_ref(sc_arr);
            }
            if let (Some(int_cls), Some(val_of)) = (integer_cls, integer_value_of_mid) {
                let boxed = self.call_static_object_method_1(
                    int_cls,
                    val_of,
                    jvalue { i: sc.probability },
                );
                if !boxed.is_null() {
                    let _ = self.call_boolean_method_1(
                        out_shortcut_probs,
                        add_mid,
                        jvalue { l: boxed },
                    );
                    self.delete_local_ref(boxed);
                }
            }
        }

        if let Some(int_cls) = integer_cls {
            self.delete_local_ref(int_cls);
        }
        self.delete_local_ref(array_list_cls);
    }

    pub unsafe fn register_natives(
        &self,
        class_name: &CStr,
        methods: &[jni::sys::JNINativeMethod],
    ) -> bool {
        let Some(cls) = self.find_class(class_name) else {
            return false;
        };
        let Some(vt) = self.vtable() else {
            self.delete_local_ref(cls);
            return false;
        };
        let Some(reg) = vt.RegisterNatives else {
            self.delete_local_ref(cls);
            return false;
        };
        let rc = reg(self.env, cls, methods.as_ptr(), methods.len() as jint);
        let had_exc = self.clear_if_exception();
        self.delete_local_ref(cls);
        rc == 0 && !had_exc
    }
}

/// Helper to construct a `JNINativeMethod` from static C string literals and a function pointer.
#[inline]
pub fn jni_method(
    name: &'static CStr,
    sig: &'static CStr,
    fn_ptr: *mut std::os::raw::c_void,
) -> jni::sys::JNINativeMethod {
    jni::sys::JNINativeMethod {
        name: name.as_ptr() as *mut c_char,
        signature: sig.as_ptr() as *mut c_char,
        fnPtr: fn_ptr,
    }
}
