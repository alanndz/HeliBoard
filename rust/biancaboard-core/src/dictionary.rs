// SPDX-License-Identifier: GPL-3.0-only
//! Unified pure-Rust `RustDictionary` and `RustDicTraverseSession` facade supporting
//! V2/V202 read-only main dictionaries, Ver4 (v403) mutable/decaying user-history dictionaries,
//! legacy v402 dictionaries, personalization updates, and v402 -> v403 migration.
//!
//! Migrated from `suggest/core/dictionary/dictionary.cpp`,
//! `suggest/core/session/dic_traverse_session.cpp`,
//! `dictionary/structure/dictionary_structure_with_buffer_policy_factory.cpp`,
//! and `com_android_inputmethod_latin_BinaryDictionary.cpp` migration logic.

use std::collections::BTreeMap;
use std::path::Path;

use crate::defines::{
    CODE_POINT_BEGINNING_OF_SENTENCE, MAX_PREV_WORD_COUNT_FOR_N_GRAM, MAX_RESULTS, MAX_WORD_LENGTH,
    NOT_A_PROBABILITY, NOT_A_WORD_ID,
};
use crate::dict_reader::{DictHeader, V2DictReader};
use crate::dict_utils::{
    detect_format_version, FORMAT_VERSION_202, FORMAT_VERSION_402, FORMAT_VERSION_403,
    FORMAT_VERSION_4_ONLY_FOR_TESTING,
};
use crate::forgetting_curve::BbHistoricalInfo;
use crate::os_utils::{exists_dir, header_file_path_in_dict_dir, MmappedBuffer, TimeKeeper};
use crate::probability_utils::{backoff as v2_backoff, compute_probability_for_bigram};
use crate::proximity::BbProximityInfo;
use crate::suggest_engine::{
    max_probability_of_exact_matches, predict_next_words, suggest_typing, RustSuggestOptions,
    SuggestDict,
};
use crate::suggest_policy::BbSuggestionResults;
use crate::v402_dict::V402DictPolicy;
use crate::ver4_dict::{
    NgramContext, NgramProperty, ShortcutProperty, UnigramProperty, Ver4DictPolicy, WordProperty,
};

// ---------- SuggestOptions (matching suggest_options.h) ----------

const OPT_IS_GESTURE: usize = 0;
const OPT_USE_FULL_EDIT_DISTANCE: usize = 1;
const OPT_BLOCK_OFFENSIVE_WORDS: usize = 2;
const OPT_SPACE_AWARE_GESTURE_ENABLED: usize = 3;
const OPT_WEIGHT_FOR_LOCALE_IN_THOUSANDS: usize = 4;

#[derive(Debug, Clone, Copy)]
pub struct NativeSuggestOptions {
    pub is_gesture: bool,
    pub use_full_edit_distance: bool,
    pub block_offensive_words: bool,
    pub space_aware_gesture: bool,
    pub weight_for_locale: f32,
}

impl Default for NativeSuggestOptions {
    fn default() -> Self {
        Self {
            is_gesture: false,
            use_full_edit_distance: false,
            block_offensive_words: true,
            space_aware_gesture: false,
            weight_for_locale: 1.0_f32,
        }
    }
}

impl NativeSuggestOptions {
    pub fn from_raw(options: &[i32]) -> Self {
        let get_bool = |idx: usize| options.get(idx).copied().unwrap_or(0) != 0;
        let get_int = |idx: usize| options.get(idx).copied().unwrap_or(0);
        let weight = if options.len() > OPT_WEIGHT_FOR_LOCALE_IN_THOUSANDS {
            (get_int(OPT_WEIGHT_FOR_LOCALE_IN_THOUSANDS) as f32) / 1000.0_f32
        } else {
            1.0_f32
        };
        Self {
            is_gesture: get_bool(OPT_IS_GESTURE),
            use_full_edit_distance: get_bool(OPT_USE_FULL_EDIT_DISTANCE),
            block_offensive_words: get_bool(OPT_BLOCK_OFFENSIVE_WORDS),
            space_aware_gesture: get_bool(OPT_SPACE_AWARE_GESTURE_ENABLED),
            weight_for_locale: weight,
        }
    }
}

// ---------- DicTraverseSession ----------

#[derive(Debug, Clone)]
pub struct RustDicTraverseSession {
    pub locale: Vec<i32>,
    pub dict_size: usize,
    pub multi_word_cost_multiplier: f32,
    pub prev_word_ids: [i32; MAX_PREV_WORD_COUNT_FOR_N_GRAM],
    pub prev_word_id_count: usize,
}

impl RustDicTraverseSession {
    pub fn new(locale_str: &str, dict_size: usize) -> Self {
        Self {
            locale: locale_str.chars().map(|c| c as i32).collect(),
            dict_size,
            multi_word_cost_multiplier: 1.0_f32,
            prev_word_ids: [NOT_A_WORD_ID; MAX_PREV_WORD_COUNT_FOR_N_GRAM],
            prev_word_id_count: 0,
        }
    }

    pub fn init(&mut self, dict: Option<&RustDictionary>, ngram_context: &NgramContext) {
        self.prev_word_id_count = 0;
        self.prev_word_ids = [NOT_A_WORD_ID; MAX_PREV_WORD_COUNT_FOR_N_GRAM];
        if let Some(d) = dict {
            self.multi_word_cost_multiplier = d.header().multiple_word_cost_multiplier;
            let ids = ngram_context.get_prev_word_ids(|w, lower| d.get_word_id(w, lower), true);
            let count = ids.len().min(MAX_PREV_WORD_COUNT_FOR_N_GRAM);
            self.prev_word_ids[..count].copy_from_slice(&ids[..count]);
            self.prev_word_id_count = count;
        }
    }
}

// ---------- WordInputEventForPersonalization ----------

#[derive(Debug, Clone)]
pub struct WordInputEvent {
    pub target_word: Vec<i32>,
    pub ngram_context: NgramContext,
    pub is_valid: bool,
    pub timestamp: i32,
}

// ---------- Owned V2/V202 Dictionary ----------

pub struct OwnedV2Dict {
    mmap: MmappedBuffer,
    header: DictHeader,
    terminal_positions_for_iter: Vec<i32>,
}

impl OwnedV2Dict {
    pub fn open(path: &Path, offset: usize, size: usize) -> Option<Self> {
        let mmap = MmappedBuffer::open_slice(path, offset, size)?;
        let bytes = mmap.as_slice();
        if detect_format_version(bytes) != FORMAT_VERSION_202 {
            return None;
        }
        let header = DictHeader::parse(bytes)?;
        if header.size > bytes.len() {
            return None;
        }
        Some(Self {
            mmap,
            header,
            terminal_positions_for_iter: Vec::new(),
        })
    }

    pub fn as_reader(&self) -> V2DictReader<'_> {
        let slice = self.mmap.as_slice();
        let body = if self.header.size <= slice.len() {
            &slice[self.header.size..]
        } else {
            &[]
        };
        V2DictReader {
            header: self.header.clone(),
            body,
        }
    }

    pub fn get_probability_of_word(&self, prev_word_ids: &[i32], word_id: i32) -> i32 {
        if word_id == NOT_A_WORD_ID {
            return NOT_A_PROBABILITY;
        }
        let reader = self.as_reader();
        let Some(node) = reader.read_pt_node(word_id) else {
            return NOT_A_PROBABILITY;
        };
        if node.is_not_a_word() || node.probability == NOT_A_PROBABILITY {
            return NOT_A_PROBABILITY;
        }
        if let Some(&prev_id) = prev_word_ids.first() {
            if prev_id == NOT_A_WORD_ID {
                return NOT_A_PROBABILITY;
            }
            for (target_id, encoded_prob) in reader.iterate_bigrams(prev_id) {
                if target_id == word_id && encoded_prob != NOT_A_PROBABILITY {
                    return compute_probability_for_bigram(node.probability, encoded_prob);
                }
            }
            return NOT_A_PROBABILITY;
        }
        v2_backoff(node.probability)
    }

    pub fn get_word_property(&self, word: &[i32]) -> WordProperty {
        let reader = self.as_reader();
        let word_id = reader.get_word_id(word, false);
        if word_id == NOT_A_WORD_ID {
            return WordProperty::default();
        }
        let Some(node) = reader.read_pt_node(word_id) else {
            return WordProperty::default();
        };
        let is_bos = node.code_point_count > 0
            && node.code_points[0] == CODE_POINT_BEGINNING_OF_SENTENCE
            && node.is_not_a_word();

        let mut ngrams = Vec::new();
        for (target_id, encoded_prob) in reader.iterate_bigrams(word_id) {
            if let Some((target_cps, target_prob)) = reader.get_code_points_and_probability(target_id)
            {
                let prob = compute_probability_for_bigram(target_prob, encoded_prob);
                ngrams.push(NgramProperty {
                    ngram_context: NgramContext::single(word, is_bos),
                    target_code_points: target_cps,
                    probability: prob,
                    historical_info: BbHistoricalInfo::invalid(),
                });
            }
        }
        let shortcuts = reader
            .get_shortcuts(word_id)
            .into_iter()
            .map(|(cps, prob)| ShortcutProperty {
                target_code_points: cps,
                probability: prob,
            })
            .collect();

        let unigram_property = UnigramProperty {
            represents_beginning_of_sentence: is_bos,
            is_not_a_word: node.is_not_a_word(),
            is_blacklisted: false,
            is_possibly_offensive: node.is_possibly_offensive(),
            probability: node.probability,
            historical_info: BbHistoricalInfo::invalid(),
            shortcuts,
        };
        WordProperty {
            code_points: word.to_vec(),
            unigram_property,
            ngram_properties: ngrams,
        }
    }

    fn collect_terminals_postorder(reader: &V2DictReader<'_>, array_pos: i32, depth: usize, out: &mut Vec<i32>) {
        if array_pos < 0 || depth > MAX_WORD_LENGTH {
            return;
        }
        for node in reader.read_children_nodes(array_pos) {
            if node.has_children() {
                Self::collect_terminals_postorder(reader, node.children_pos, depth + 1, out);
            }
            if node.is_terminal() {
                out.push(node.head_pos);
            }
        }
    }

    pub fn get_next_word_and_next_token(
        &mut self,
        token: i32,
        out_code_points: &mut [i32],
    ) -> (i32, usize) {
        if token == 0 {
            let mut positions = Vec::new();
            let reader = self.as_reader();
            Self::collect_terminals_postorder(&reader, 0, 0, &mut positions);
            self.terminal_positions_for_iter = positions;
        }
        let total = self.terminal_positions_for_iter.len();
        if token < 0 || (token as usize) >= total {
            return (0, 0);
        }
        let pos = self.terminal_positions_for_iter[token as usize];
        let reader = self.as_reader();
        let len = reader.get_code_points(pos, out_code_points);
        let next = token + 1;
        if (next as usize) >= total {
            self.terminal_positions_for_iter.clear();
            (0, len)
        } else {
            (next, len)
        }
    }
}

// ---------- Unified RustDictionary ----------

pub enum DictBackend {
    V2(OwnedV2Dict),
    V403(Ver4DictPolicy),
    V402(V402DictPolicy),
}

pub struct RustDictionary {
    pub backend: DictBackend,
}

impl RustDictionary {
    pub fn open(path: &Path, offset: usize, size: usize, is_updatable: bool) -> Option<Self> {
        TimeKeeper::set_current_time();
        if exists_dir(path) {
            let header_path = header_file_path_in_dict_dir(path)?;
            let header_mmap = MmappedBuffer::open_file(&header_path)?;
            let fv = detect_format_version(header_mmap.as_slice());
            match fv {
                FORMAT_VERSION_403 | FORMAT_VERSION_4_ONLY_FOR_TESTING => {
                    let policy = Ver4DictPolicy::open(path, is_updatable)?;
                    Some(Self {
                        backend: DictBackend::V403(policy),
                    })
                }
                FORMAT_VERSION_402 => {
                    let policy = V402DictPolicy::open(path)?;
                    Some(Self {
                        backend: DictBackend::V402(policy),
                    })
                }
                _ => None,
            }
        } else {
            if is_updatable {
                return None;
            }
            let owned = OwnedV2Dict::open(path, offset, size)?;
            Some(Self {
                backend: DictBackend::V2(owned),
            })
        }
    }

    pub fn create_on_memory(
        format_version: i32,
        locale: Vec<i32>,
        attributes: BTreeMap<Vec<i32>, Vec<i32>>,
    ) -> Option<Self> {
        TimeKeeper::set_current_time();
        let policy = Ver4DictPolicy::create_on_memory(format_version, locale, attributes)?;
        Some(Self {
            backend: DictBackend::V403(policy),
        })
    }

    pub fn header(&self) -> &DictHeader {
        match &self.backend {
            DictBackend::V2(d) => &d.header,
            DictBackend::V403(d) => d.header(),
            DictBackend::V402(d) => &d.header,
        }
    }

    pub fn format_version(&self) -> i32 {
        self.header().format_version
    }

    pub fn is_corrupted(&self) -> bool {
        match &self.backend {
            DictBackend::V2(_) => false,
            DictBackend::V403(d) => d.is_corrupted(),
            DictBackend::V402(d) => d.is_corrupted(),
        }
    }

    pub fn get_word_id(&self, word: &[i32], force_lower_case: bool) -> i32 {
        match &self.backend {
            DictBackend::V2(d) => d.as_reader().get_word_id(word, force_lower_case),
            DictBackend::V403(d) => d.get_word_id(word, force_lower_case),
            DictBackend::V402(d) => d.get_word_id(word, force_lower_case),
        }
    }

    pub fn get_probability(&self, word: &[i32]) -> i32 {
        self.get_ngram_probability(None, word)
    }

    pub fn get_ngram_probability(&self, ngram_context: Option<&NgramContext>, word: &[i32]) -> i32 {
        TimeKeeper::set_current_time();
        let word_id = self.get_word_id(word, false);
        if word_id == NOT_A_WORD_ID {
            return NOT_A_PROBABILITY;
        }
        let prev_ids = match ngram_context {
            Some(ctx) => ctx.get_prev_word_ids(|w, lower| self.get_word_id(w, lower), true),
            None => Vec::new(),
        };
        match &self.backend {
            DictBackend::V2(d) => d.get_probability_of_word(&prev_ids, word_id),
            DictBackend::V403(d) => d.get_probability_of_word(&prev_ids, word_id),
            DictBackend::V402(d) => d.get_probability_of_word(&prev_ids, word_id),
        }
    }

    pub fn get_max_probability_of_exact_matches(&self, word: &[i32]) -> i32 {
        TimeKeeper::set_current_time();
        match &self.backend {
            DictBackend::V2(d) => max_probability_of_exact_matches(&d.as_reader(), word),
            DictBackend::V403(d) => max_probability_of_exact_matches(d, word),
            DictBackend::V402(d) => max_probability_of_exact_matches(d, word),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn get_suggestions(
        &self,
        proximity_info: Option<&BbProximityInfo>,
        traverse_session: Option<&mut RustDicTraverseSession>,
        x_coords: &[i32],
        y_coords: &[i32],
        input_code_points: &[i32],
        input_size: usize,
        ngram_context: &NgramContext,
        suggest_options: &NativeSuggestOptions,
        weight_of_lang_vs_spatial: f32,
        max_results: usize,
    ) -> BbSuggestionResults {
        TimeKeeper::set_current_time();
        let cap = max_results.clamp(1, MAX_RESULTS);
        if suggest_options.is_gesture {
            // Built-in open-source library has no proprietary gesture/swipe engine
            // (GestureSuggestPolicyFactory returns null). Return empty results cleanly.
            let mut empty = BbSuggestionResults::new(cap as i32);
            empty.set_weight(weight_of_lang_vs_spatial);
            return empty;
        }
        if input_size == 0 {
            return self.get_predictions(ngram_context, cap);
        }
        let Some(pinfo) = proximity_info else {
            return BbSuggestionResults::new(cap as i32);
        };
        if let Some(sess) = traverse_session {
            sess.init(Some(self), ngram_context);
        }
        let prev_word_ids =
            ngram_context.get_prev_word_ids(|w, lower| self.get_word_id(w, lower), true);
        let clamped_input_len = input_size.min(input_code_points.len());
        let opts = RustSuggestOptions {
            block_offensive_words: suggest_options.block_offensive_words,
            weight_for_locale: suggest_options.weight_for_locale,
            max_results: cap,
        };
        match &self.backend {
            DictBackend::V2(d) => suggest_typing(
                &d.as_reader(),
                pinfo,
                &input_code_points[..clamped_input_len],
                x_coords,
                y_coords,
                &prev_word_ids,
                weight_of_lang_vs_spatial,
                opts,
            ),
            DictBackend::V403(d) => suggest_typing(
                d,
                pinfo,
                &input_code_points[..clamped_input_len],
                x_coords,
                y_coords,
                &prev_word_ids,
                weight_of_lang_vs_spatial,
                opts,
            ),
            DictBackend::V402(d) => suggest_typing(
                d,
                pinfo,
                &input_code_points[..clamped_input_len],
                x_coords,
                y_coords,
                &prev_word_ids,
                weight_of_lang_vs_spatial,
                opts,
            ),
        }
    }

    pub fn get_predictions(
        &self,
        ngram_context: &NgramContext,
        max_results: usize,
    ) -> BbSuggestionResults {
        TimeKeeper::set_current_time();
        let cap = max_results.clamp(1, MAX_RESULTS);
        match &self.backend {
            DictBackend::V2(d) => predict_next_words(&d.as_reader(), ngram_context, cap),
            DictBackend::V403(d) => predict_next_words(d, ngram_context, cap),
            DictBackend::V402(d) => predict_next_words(d, ngram_context, cap),
        }
    }

    pub fn get_word_property(&self, word: &[i32]) -> WordProperty {
        TimeKeeper::set_current_time();
        match &self.backend {
            DictBackend::V2(d) => d.get_word_property(word),
            DictBackend::V403(d) => d.get_word_property(word),
            DictBackend::V402(d) => d.get_word_property(word),
        }
    }

    pub fn get_next_word_and_next_token(
        &mut self,
        token: i32,
        out_code_points: &mut [i32],
    ) -> (i32, usize) {
        TimeKeeper::set_current_time();
        match &mut self.backend {
            DictBackend::V2(d) => d.get_next_word_and_next_token(token, out_code_points),
            DictBackend::V403(d) => d.get_next_word_and_next_token(token, out_code_points),
            DictBackend::V402(d) => d.get_next_word_and_next_token(token, out_code_points),
        }
    }

    pub fn get_property(&self, query: &str) -> String {
        TimeKeeper::set_current_time();
        match &self.backend {
            DictBackend::V2(_) => String::new(),
            DictBackend::V403(d) => d.get_property(query),
            DictBackend::V402(d) => d.get_property(query),
        }
    }

    pub fn add_unigram_entry(&mut self, word: &[i32], prop: &UnigramProperty) -> bool {
        if prop.represents_beginning_of_sentence && !self.header().supports_beginning_of_sentence() {
            return false;
        }
        TimeKeeper::set_current_time();
        match &mut self.backend {
            DictBackend::V403(d) => d.add_unigram_entry(word, prop),
            _ => false,
        }
    }

    pub fn remove_unigram_entry(&mut self, word: &[i32]) -> bool {
        TimeKeeper::set_current_time();
        match &mut self.backend {
            DictBackend::V403(d) => d.remove_unigram_entry(word),
            _ => false,
        }
    }

    pub fn add_ngram_entry(&mut self, prop: &NgramProperty) -> bool {
        TimeKeeper::set_current_time();
        match &mut self.backend {
            DictBackend::V403(d) => d.add_ngram_entry(prop),
            _ => false,
        }
    }

    pub fn remove_ngram_entry(&mut self, ngram_context: &NgramContext, word: &[i32]) -> bool {
        TimeKeeper::set_current_time();
        match &mut self.backend {
            DictBackend::V403(d) => d.remove_ngram_entry(ngram_context, word),
            _ => false,
        }
    }

    pub fn update_entries_for_word_with_ngram_context(
        &mut self,
        ngram_context: &NgramContext,
        word: &[i32],
        is_valid_word: bool,
        historical_info: BbHistoricalInfo,
    ) -> bool {
        TimeKeeper::set_current_time();
        match &mut self.backend {
            DictBackend::V403(d) => {
                d.update_entries_for_word_with_ngram_context(
                    ngram_context,
                    word,
                    is_valid_word,
                    historical_info,
                )
            }
            _ => false,
        }
    }

    /// Processes personalization input events starting from `start_index` until all events are
    /// processed or `needs_to_run_gc(true)` becomes true (returning the next unprocessed index).
    pub fn update_entries_for_input_events(
        &mut self,
        events: &[WordInputEvent],
        start_index: usize,
    ) -> usize {
        if events.is_empty() || start_index >= events.len() {
            return 0;
        }
        for (i, ev) in events.iter().enumerate().skip(start_index) {
            let hi = BbHistoricalInfo {
                timestamp: ev.timestamp,
                level: 0,
                count: 1,
            };
            let _ = self.update_entries_for_word_with_ngram_context(
                &ev.ngram_context,
                &ev.target_word,
                ev.is_valid,
                hi,
            );
            if self.needs_to_run_gc(true) {
                return i + 1;
            }
        }
        events.len()
    }

    pub fn flush(&mut self, dir_path: &Path) -> bool {
        TimeKeeper::set_current_time();
        match &mut self.backend {
            DictBackend::V403(d) => d.flush(dir_path),
            _ => false,
        }
    }

    pub fn flush_with_gc(&mut self, dir_path: &Path) -> bool {
        TimeKeeper::set_current_time();
        match &mut self.backend {
            DictBackend::V403(d) => d.flush_with_gc(dir_path),
            _ => false,
        }
    }

    pub fn needs_to_run_gc(&self, minds_block_by_gc: bool) -> bool {
        TimeKeeper::set_current_time();
        match &self.backend {
            DictBackend::V403(d) => d.needs_to_run_gc(minds_block_by_gc),
            _ => false,
        }
    }

    /// Migrates this dictionary (e.g. legacy v402 or v403) to `new_format_version` at `new_dict_path`,
    /// preserving all unigrams, shortcuts, n-grams, historical metadata, and header attributes.
    pub fn migrate(&mut self, new_dict_path: &Path, new_format_version: i32) -> bool {
        TimeKeeper::set_current_time();
        let locale = self.header().locale.clone();
        let attrs = self.header().attributes.clone();
        let Some(mut target) =
            Ver4DictPolicy::create_on_memory(new_format_version, locale, attrs)
        else {
            return false;
        };

        // Pass 1: Add all non-BoS unigrams (with shortcuts).
        let mut token = 0i32;
        let mut word_buf = [0i32; MAX_WORD_LENGTH];
        loop {
            let (next_token, len) = self.get_next_word_and_next_token(token, &mut word_buf);
            token = next_token;
            if len > 0 {
                if word_buf[0] != CODE_POINT_BEGINNING_OF_SENTENCE {
                    let wp = self.get_word_property(&word_buf[..len]);
                    if target.needs_to_run_gc(true) {
                        if !target.flush_with_gc(new_dict_path) {
                            return false;
                        }
                        let Some(reopened) = Ver4DictPolicy::open(new_dict_path, true) else {
                            return false;
                        };
                        target = reopened;
                    }
                    if !target.add_unigram_entry(&word_buf[..len], &wp.unigram_property) {
                        return false;
                    }
                }
            }
            if token == 0 {
                break;
            }
        }

        // Pass 2: Add all n-grams.
        token = 0;
        loop {
            let (next_token, len) = self.get_next_word_and_next_token(token, &mut word_buf);
            token = next_token;
            if len > 0 {
                let wp = self.get_word_property(&word_buf[..len]);
                if target.needs_to_run_gc(true) {
                    if !target.flush_with_gc(new_dict_path) {
                        return false;
                    }
                    let Some(reopened) = Ver4DictPolicy::open(new_dict_path, true) else {
                        return false;
                    };
                    target = reopened;
                }
                for ngram_prop in &wp.ngram_properties {
                    if !target.add_ngram_entry(ngram_prop) {
                        return false;
                    }
                }
            }
            if token == 0 {
                break;
            }
        }

        target.flush_with_gc(new_dict_path)
    }
}

// ---------- Panic-free C ABI FFI for Phase 7 Host C++ <-> Rust Parity Tests ----------

fn c_str_to_string(ptr: *const std::os::raw::c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let cstr = unsafe { std::ffi::CStr::from_ptr(ptr) };
    cstr.to_str().ok().map(|s| s.to_string())
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_dict_open(
    path: *const std::os::raw::c_char,
    offset: i64,
    size: i64,
    is_updatable: bool,
) -> *mut RustDictionary {
    let Some(path_str) = c_str_to_string(path) else {
        return std::ptr::null_mut();
    };
    if offset < 0 || size < 0 {
        return std::ptr::null_mut();
    }
    match RustDictionary::open(Path::new(&path_str), offset as usize, size as usize, is_updatable) {
        Some(d) => Box::into_raw(Box::new(d)),
        None => std::ptr::null_mut(),
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_dict_close(dict: *mut RustDictionary) {
    if !dict.is_null() {
        unsafe {
            drop(Box::from_raw(dict));
        }
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_dict_get_format_version(dict: *const RustDictionary) -> i32 {
    if dict.is_null() {
        return 0;
    }
    unsafe { (&*dict).format_version() }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_dict_suggest_typing(
    dict: *const RustDictionary,
    proximity_info: *const BbProximityInfo,
    input_code_points: *const i32,
    input_xs: *const i32,
    input_ys: *const i32,
    input_size: i32,
    prev_word: *const i32,
    prev_word_len: i32,
    is_gesture: bool,
    weight_of_lang_vs_spatial: f32,
    block_offensive: bool,
    weight_for_locale: f32,
    max_results: i32,
) -> *mut BbSuggestionResults {
    let cap = max_results.clamp(1, MAX_RESULTS as i32) as usize;
    if dict.is_null() || input_size < 0 {
        return Box::into_raw(Box::new(BbSuggestionResults::new(cap as i32)));
    }
    let d = unsafe { &*dict };
    let pinfo = if proximity_info.is_null() {
        None
    } else {
        Some(unsafe { &*proximity_info })
    };
    let in_len = (input_size as usize).min(MAX_WORD_LENGTH);
    let cps = if !input_code_points.is_null() && in_len > 0 {
        unsafe { std::slice::from_raw_parts(input_code_points, in_len) }
    } else {
        &[]
    };
    let xs = if !input_xs.is_null() && in_len > 0 {
        unsafe { std::slice::from_raw_parts(input_xs, in_len) }
    } else {
        &[]
    };
    let ys = if !input_ys.is_null() && in_len > 0 {
        unsafe { std::slice::from_raw_parts(input_ys, in_len) }
    } else {
        &[]
    };
    let ngram_ctx = if !prev_word.is_null() && prev_word_len > 0 {
        let p = unsafe { std::slice::from_raw_parts(prev_word, (prev_word_len as usize).min(MAX_WORD_LENGTH)) };
        NgramContext::single(p, false)
    } else {
        NgramContext::empty()
    };
    let opts = NativeSuggestOptions {
        is_gesture,
        use_full_edit_distance: false,
        block_offensive_words: block_offensive,
        space_aware_gesture: false,
        weight_for_locale,
    };
    let res = d.get_suggestions(
        pinfo,
        None,
        xs,
        ys,
        cps,
        in_len,
        &ngram_ctx,
        &opts,
        weight_of_lang_vs_spatial,
        cap,
    );
    Box::into_raw(Box::new(res))
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_dict_max_prob_exact(
    dict: *const RustDictionary,
    word: *const i32,
    word_len: i32,
) -> i32 {
    if dict.is_null() || word.is_null() || word_len <= 0 {
        return NOT_A_PROBABILITY;
    }
    let d = unsafe { &*dict };
    let slice = unsafe { std::slice::from_raw_parts(word, (word_len as usize).min(MAX_WORD_LENGTH)) };
    d.get_max_probability_of_exact_matches(slice)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_dict_migrate(
    dict: *mut RustDictionary,
    new_dict_path: *const std::os::raw::c_char,
    new_format_version: i32,
) -> bool {
    if dict.is_null() {
        return false;
    }
    let Some(path_str) = c_str_to_string(new_dict_path) else {
        return false;
    };
    let d = unsafe { &mut *dict };
    d.migrate(Path::new(&path_str), new_format_version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dict_reader::{set_int_attribute, HAS_HISTORICAL_INFO_KEY, IS_DECAYING_DICT_KEY};
    use crate::os_utils::remove_dir_and_files;

    fn cps(s: &str) -> Vec<i32> {
        s.chars().map(|c| c as i32).collect()
    }

    fn make_qwerty_proximity() -> BbProximityInfo {
        let rows = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        let mut ws = Vec::new();
        let mut hs = Vec::new();
        let mut codes = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (c, ch) in row.chars().enumerate() {
                xs.push((c as i32) * 100);
                ys.push((r as i32) * 100);
                ws.push(100);
                hs.push(100);
                codes.push(ch as i32);
            }
        }
        // Space key
        xs.push(200);
        ys.push(300);
        ws.push(600);
        hs.push(100);
        codes.push(b' ' as i32);

        let prox_grid = vec![-1i32; 32 * 16 * 16];
        BbProximityInfo::new(
            1000,
            400,
            32,
            16,
            100,
            100,
            &prox_grid,
            codes.len() as i32,
            Some(&xs),
            Some(&ys),
            Some(&ws),
            Some(&hs),
            Some(&codes),
            None,
            None,
            None,
        )
    }

    fn words_of_result(res: BbSuggestionResults) -> Vec<String> {
        res.into_sorted_best_first()
            .into_iter()
            .map(|w| w.as_string())
            .collect()
    }

    #[test]
    fn ver4_live_suggestions_predictions_exact_match_and_personalization() {
        let _guard = crate::os_utils::TEST_TIME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let t0 = 1_700_000_000;
        TimeKeeper::start_test_mode_with_force_current_time(t0);
        let dir = std::env::temp_dir().join(format!("bb_dict_p7_test_{}", std::process::id()));
        let _ = remove_dir_and_files(&dir);

        let mut attrs = BTreeMap::new();
        set_int_attribute(&mut attrs, IS_DECAYING_DICT_KEY, 1);
        set_int_attribute(&mut attrs, HAS_HISTORICAL_INFO_KEY, 1);
        assert!(Ver4DictPolicy::create_empty_dict_file(
            &dir,
            FORMAT_VERSION_403,
            cps("id"),
            attrs,
        ));

        let mut dict = RustDictionary::open(&dir, 0, 0, true).unwrap();
        let events = vec![
            WordInputEvent {
                target_word: cps("biancaboard"),
                ngram_context: NgramContext::empty(),
                is_valid: true,
                timestamp: t0 - 3,
            },
            WordInputEvent {
                target_word: cps("biancaboard"),
                ngram_context: NgramContext::empty(),
                is_valid: true,
                timestamp: t0 - 2,
            },
            WordInputEvent {
                target_word: cps("keren"),
                ngram_context: NgramContext::single(&cps("biancaboard"), false),
                is_valid: true,
                timestamp: t0 - 1,
            },
            WordInputEvent {
                target_word: cps("keren"),
                ngram_context: NgramContext::single(&cps("biancaboard"), false),
                is_valid: true,
                timestamp: t0,
            },
        ];
        assert_eq!(dict.update_entries_for_input_events(&events, 0), 4);

        // Prefix completion on Ver4 mutable dict
        let pinfo = make_qwerty_proximity();
        let mut sess = RustDicTraverseSession::new("id", 0);
        let input = cps("bianca");
        let res = dict.get_suggestions(
            Some(&pinfo),
            Some(&mut sess),
            &[],
            &[],
            &input,
            input.len(),
            &NgramContext::empty(),
            &NativeSuggestOptions::default(),
            1.0,
            MAX_RESULTS,
        );
        let res_words = words_of_result(res);
        assert!(!res_words.is_empty());
        assert_eq!(res_words[0], "biancaboard");

        // Next-word prediction on Ver4 mutable dict ("biancaboard" -> "keren")
        let pred = dict.get_predictions(&NgramContext::single(&cps("biancaboard"), false), MAX_RESULTS);
        let pred_words = words_of_result(pred);
        assert!(!pred_words.is_empty());
        assert_eq!(pred_words[0], "keren");

        // Exact-match max probability (case-insensitive)
        assert!(dict.get_max_probability_of_exact_matches(&cps("BiancaBoard")) > 0);

        // Gesture mode returns clean empty results on built-in library
        let gesture_opts = NativeSuggestOptions {
            is_gesture: true,
            ..Default::default()
        };
        let g_res = dict.get_suggestions(
            Some(&pinfo),
            Some(&mut sess),
            &[],
            &[],
            &input,
            input.len(),
            &NgramContext::empty(),
            &gesture_opts,
            1.0,
            MAX_RESULTS,
        );
        assert!(g_res.is_empty());

        TimeKeeper::stop_test_mode();
        let _ = remove_dir_and_files(&dir);
    }
}
