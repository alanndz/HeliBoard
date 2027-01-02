// SPDX-License-Identifier: GPL-3.0-only
//! Mutable Version 4 (v403) Patricia Trie dictionary core:
//! dynamic trie mutation, language model (HAMT TrieMap + global counters),
//! shortcuts (SparseTable), terminal position lookup table, atomic file persistence,
//! forgetting-curve decay, and garbage collection.
//!
//! Migrated from `dictionary/structure/v4/**` and `dictionary/structure/pt_common/**`.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use crate::char_utils::{
    attach_beginning_of_sentence_marker, is_in_unicode_space, remove_beginning_of_sentence_marker,
    to_lower_case,
};
use crate::defines::{
    CODE_POINT_BEGINNING_OF_SENTENCE, MAX_PREV_WORD_COUNT_FOR_N_GRAM, MAX_PROBABILITY,
    MAX_WORD_LENGTH, NOT_A_DICT_POS, NOT_A_PROBABILITY, NOT_A_WORD_ID,
};
use crate::dict_reader::{
    pt_is_not_a_word, pt_is_possibly_offensive, pt_is_terminal,
    read_pt_chars_and_advance, read_pt_node_array_size_and_advance, read_v4_parent_pt_node_pos,
    DictHeader, DICT_OFFSET_INVALID, DICT_OFFSET_ZERO_OFFSET,
    FLAG_CHILDREN_POSITION_TYPE_NOPOSITION, FLAG_CHILDREN_POSITION_TYPE_ONEBYTE,
    FLAG_CHILDREN_POSITION_TYPE_THREEBYTES, FLAG_CHILDREN_POSITION_TYPE_TWOBYTES,
    FLAG_HAS_BIGRAMS, FLAG_HAS_MULTIPLE_CHARS, FLAG_HAS_SHORTCUT_TARGETS, FLAG_IS_NOT_A_WORD,
    FLAG_IS_POSSIBLY_OFFENSIVE, FLAG_IS_TERMINAL,
};
use crate::dict_utils::{
    decode_probability_entry, detect_format_version, encode_probability_entry, get_format_version,
    read_sint24_and_advance, read_uint32, BbTrieMap, ExtendableBuffer, SparseTable,
    TerminalPositionLookupTable, DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE, FORMAT_VERSION_403,
    FORMAT_VERSION_4_ONLY_FOR_TESTING, TRIE_MAP_INVALID_INDEX, TRIE_ROOT_BITMAP_ENTRY_INDEX,
    V4_NOT_A_TERMINAL_ID, V4_WORD_COUNT_SIZE,
};
use crate::forgetting_curve::{
    get_entry_count_hard_limit, needs_to_decay, BbHistoricalInfo,
};
use crate::os_utils::{
    body_file_path_in_dict_dir, dict_basename, exists_dir, flush_buffer_to_new_file,
    header_file_path_in_dict_dir, path_with_suffix, remove_dir_and_files,
    write_buffer_to_file_tail, write_bytes_to_file_tail, MmappedBuffer, TimeKeeper,
    TEMP_FILE_SUFFIX_FOR_WRITING_DICT_FILE, VER4_BODY_FILE_EXTENSION, VER4_HEADER_FILE_EXTENSION,
};
use crate::probability_utils::encode_raw_probability;

// ---------- Ver4DictConstants ----------

pub const VER4_MAX_DICTIONARY_SIZE: usize = 8 * 1024 * 1024;
pub const VER4_MAX_DICT_EXTENDED_REGION_SIZE: usize = 1024 * 1024;
pub const VER4_MARGIN_TO_REFUSE_DYNAMIC_OPERATIONS: usize = 1024;
pub const VER4_MIN_DICT_SIZE_TO_REFUSE_DYNAMIC_OPERATIONS: usize =
    VER4_MAX_DICTIONARY_SIZE - VER4_MARGIN_TO_REFUSE_DYNAMIC_OPERATIONS;

pub const VER4_NUM_CONTENT_BUFFERS_IN_BODY_FILE: usize = 7;
pub const VER4_TRIE_BUFFER_INDEX: usize = 0;
pub const VER4_TERMINAL_ADDRESS_LOOKUP_TABLE_BUFFER_INDEX: usize = 1;
pub const VER4_LANGUAGE_MODEL_BUFFER_INDEX: usize = 2; // 2 buffers: TrieMap + GlobalCounters
pub const VER4_SHORTCUT_BUFFERS_INDEX: usize = 4; // 3 buffers: SparseTable (2) + Content (1)

pub const VER4_TERMINAL_ID_FIELD_SIZE: usize = 4;
pub const VER4_CHILDREN_POSITION_FIELD_SIZE: usize = 3;

pub const VER4_FLAG_REPRESENTS_BEGINNING_OF_SENTENCE: u8 = 0x01;
pub const VER4_FLAG_NOT_A_VALID_ENTRY: u8 = 0x02;
pub const VER4_FLAG_NOT_A_WORD: u8 = 0x04;
pub const VER4_FLAG_BLACKLISTED: u8 = 0x08;
pub const VER4_FLAG_POSSIBLY_OFFENSIVE: u8 = 0x10;

pub const VER4_SHORTCUT_ADDRESS_TABLE_BLOCK_SIZE: usize = 64;
pub const VER4_SHORTCUT_ADDRESS_TABLE_DATA_SIZE: usize = 4;
pub const VER4_SHORTCUT_FLAGS_FIELD_SIZE: usize = 1;
pub const VER4_SHORTCUT_PROBABILITY_MASK: u32 = 0x0F;
pub const VER4_SHORTCUT_HAS_NEXT_MASK: u32 = 0x80;
pub const VER4_WHITELIST_SHORTCUT_PROBABILITY: i32 = 15;

// ---------- DynamicPtReadingUtils / DynamicPtWritingUtils constants ----------

pub const DYN_MASK_MOVED: u8 = 0xC0;
pub const DYN_FLAG_IS_NOT_MOVED: u8 = 0xC0;
pub const DYN_FLAG_IS_MOVED: u8 = 0x40;
pub const DYN_FLAG_IS_DELETED: u8 = 0x80;
pub const DYN_FLAG_WILL_BECOME_NON_TERMINAL: u8 = 0x00;

const MAX_PTNODE_ARRAY_SIZE: usize = 0x7FFF;
const LARGE_PTNODE_ARRAY_SIZE_FIELD_SIZE: usize = 2;
const LARGE_PTNODE_ARRAY_SIZE_FIELD_SIZE_FLAG: u32 = 0x8000;
const DICT_OFFSET_FIELD_SIZE: usize = 3;
const MAX_DICT_OFFSET_VALUE: i32 = 0x7FFFFF;
const MIN_DICT_OFFSET_VALUE: i32 = -0x7FFFFF;
const DICT_OFFSET_NEGATIVE_FLAG: u32 = 0x800000;
const NODE_FLAG_FIELD_SIZE: usize = 1;

const MAX_CHILD_COUNT_TO_AVOID_INFINITE_LOOP: i32 = 100_000;
const MAX_PT_NODE_ARRAY_COUNT_TO_AVOID_INFINITE_LOOP: i32 = 100_000;
const MAX_MOVED_NODE_HOPS: usize = 1024;

// ---------- DynamicLanguageModelProbabilityUtils constants ----------

const ASSUMED_MIN_COUNTS: [i32; 4] = [8192, 2, 2, 1];
const ENCODED_BACKOFF_WEIGHTS: [i32; 4] = [-32, -4, 2, 8];
const DURATION_TO_DISCARD_ENTRY_IN_SECONDS: i32 = 300 * 24 * 60 * 60;

const GLOBAL_COUNTER_VALUE_NEAR_LIMIT_THRESHOLD: i32 = (1 << (V4_WORD_COUNT_SIZE * 8)) - 64;
const GLOBAL_TOTAL_COUNT_VALUE_NEAR_LIMIT_THRESHOLD: i32 = 1 << 30;
const GLOBAL_COUNTER_SIZE_IN_BYTES: usize = 4;

// ---------- Helper functions for dynamic PT flags & writing ----------

#[inline]
pub const fn dyn_is_moved(flags: u8) -> bool {
    (flags & DYN_MASK_MOVED) == DYN_FLAG_IS_MOVED
}

#[inline]
pub const fn dyn_is_deleted(flags: u8) -> bool {
    (flags & DYN_MASK_MOVED) == DYN_FLAG_IS_DELETED
}

#[inline]
pub const fn dyn_will_become_non_terminal(flags: u8) -> bool {
    (flags & DYN_MASK_MOVED) == DYN_FLAG_WILL_BECOME_NON_TERMINAL
}

#[inline]
pub const fn dyn_update_and_get_flags(
    original_flags: u8,
    is_moved: bool,
    is_deleted: bool,
    will_become_non_terminal: bool,
) -> u8 {
    let mut flags = original_flags;
    if will_become_non_terminal {
        flags = (flags & !DYN_MASK_MOVED) | DYN_FLAG_WILL_BECOME_NON_TERMINAL;
    }
    if is_moved {
        flags = (flags & !DYN_MASK_MOVED) | DYN_FLAG_IS_MOVED;
    }
    if is_deleted {
        flags = (flags & !DYN_MASK_MOVED) | DYN_FLAG_IS_DELETED;
    }
    if !is_moved && !is_deleted && !will_become_non_terminal {
        flags = (flags & !DYN_MASK_MOVED) | DYN_FLAG_IS_NOT_MOVED;
    }
    flags
}

#[inline]
pub const fn create_pt_node_flags(
    is_possibly_offensive: bool,
    is_not_a_word: bool,
    is_terminal: bool,
    has_shortcut_targets: bool,
    has_bigrams: bool,
    has_multiple_chars: bool,
    children_position_field_size: usize,
) -> u8 {
    let mut flags = 0u8;
    if is_possibly_offensive {
        flags |= FLAG_IS_POSSIBLY_OFFENSIVE;
    }
    if is_not_a_word {
        flags |= FLAG_IS_NOT_A_WORD;
    }
    if is_terminal {
        flags |= FLAG_IS_TERMINAL;
    }
    if has_shortcut_targets {
        flags |= FLAG_HAS_SHORTCUT_TARGETS;
    }
    if has_bigrams {
        flags |= FLAG_HAS_BIGRAMS;
    }
    if has_multiple_chars {
        flags |= FLAG_HAS_MULTIPLE_CHARS;
    }
    flags |= match children_position_field_size {
        1 => FLAG_CHILDREN_POSITION_TYPE_ONEBYTE,
        2 => FLAG_CHILDREN_POSITION_TYPE_TWOBYTES,
        3 => FLAG_CHILDREN_POSITION_TYPE_THREEBYTES,
        _ => FLAG_CHILDREN_POSITION_TYPE_NOPOSITION,
    };
    flags
}

pub fn write_dict_offset(
    buf: &mut ExtendableBuffer,
    target_pos: i32,
    base_pos: i32,
    offset_field_pos: &mut usize,
) -> bool {
    let offset = if target_pos == NOT_A_DICT_POS {
        DICT_OFFSET_INVALID
    } else {
        let diff = target_pos.saturating_sub(base_pos);
        if diff == 0 {
            DICT_OFFSET_ZERO_OFFSET
        } else {
            diff
        }
    };
    if !(MIN_DICT_OFFSET_VALUE..=MAX_DICT_OFFSET_VALUE).contains(&offset) {
        return false;
    }
    let data = if offset >= 0 {
        offset as u32
    } else {
        offset.unsigned_abs() | DICT_OFFSET_NEGATIVE_FLAG
    };
    buf.write_uint_and_advance(data, DICT_OFFSET_FIELD_SIZE, offset_field_pos)
}

pub fn write_pt_node_array_size_and_advance(
    buf: &mut ExtendableBuffer,
    array_size: usize,
    pos: &mut usize,
) -> bool {
    if array_size > MAX_PTNODE_ARRAY_SIZE {
        return false;
    }
    let data = (array_size as u32) | LARGE_PTNODE_ARRAY_SIZE_FIELD_SIZE_FLAG;
    buf.write_uint_and_advance(data, LARGE_PTNODE_ARRAY_SIZE_FIELD_SIZE, pos)
}

pub fn write_forward_link_and_advance(
    buf: &mut ExtendableBuffer,
    forward_link_pos: i32,
    forward_link_field_pos: &mut usize,
) -> bool {
    let base = *forward_link_field_pos as i32;
    write_dict_offset(buf, forward_link_pos, base, forward_link_field_pos)
}

pub fn write_empty_dynamic_trie(buf: &mut ExtendableBuffer, root_pos: usize) -> bool {
    let mut pos = root_pos;
    if !write_pt_node_array_size_and_advance(buf, 0, &mut pos) {
        return false;
    }
    write_forward_link_and_advance(buf, NOT_A_DICT_POS, &mut pos)
}

// ---------- Property & Language Model Types ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NgramType {
    Unigram = 0,
    Bigram = 1,
    Trigram = 2,
    Quadgram = 3,
}

impl NgramType {
    pub fn from_word_count(word_count: usize) -> Option<Self> {
        match word_count {
            1 => Some(Self::Unigram),
            2 => Some(Self::Bigram),
            3 => Some(Self::Trigram),
            4 => Some(Self::Quadgram),
            _ => None,
        }
    }

    #[inline]
    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordAttributes {
    pub probability: i32,
    pub is_blacklisted: bool,
    pub is_not_a_word: bool,
    pub is_possibly_offensive: bool,
}

impl Default for WordAttributes {
    fn default() -> Self {
        Self {
            probability: NOT_A_PROBABILITY,
            is_blacklisted: false,
            is_not_a_word: false,
            is_possibly_offensive: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutProperty {
    pub target_code_points: Vec<i32>,
    pub probability: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnigramProperty {
    pub represents_beginning_of_sentence: bool,
    pub is_not_a_word: bool,
    pub is_blacklisted: bool,
    pub is_possibly_offensive: bool,
    pub probability: i32,
    pub historical_info: BbHistoricalInfo,
    pub shortcuts: Vec<ShortcutProperty>,
}

impl Default for UnigramProperty {
    fn default() -> Self {
        Self {
            represents_beginning_of_sentence: false,
            is_not_a_word: false,
            is_blacklisted: false,
            is_possibly_offensive: false,
            probability: NOT_A_PROBABILITY,
            historical_info: BbHistoricalInfo::invalid(),
            shortcuts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NgramContext {
    pub prev_words: Vec<Vec<i32>>,
    pub is_beginning_of_sentence: Vec<bool>,
}

impl NgramContext {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn new(prev_words: Vec<Vec<i32>>, is_bos: Vec<bool>) -> Self {
        let count = prev_words
            .len()
            .min(is_bos.len())
            .min(MAX_PREV_WORD_COUNT_FOR_N_GRAM);
        let mut words = Vec::with_capacity(count);
        let mut bos = Vec::with_capacity(count);
        for i in 0..count {
            if prev_words[i].len() > MAX_WORD_LENGTH {
                words.push(Vec::new());
                bos.push(false);
            } else {
                words.push(prev_words[i].clone());
                bos.push(is_bos[i]);
            }
        }
        Self {
            prev_words: words,
            is_beginning_of_sentence: bos,
        }
    }

    pub fn single(prev_word: &[i32], is_bos: bool) -> Self {
        if prev_word.len() > MAX_WORD_LENGTH {
            Self {
                prev_words: vec![Vec::new()],
                is_beginning_of_sentence: vec![false],
            }
        } else {
            Self {
                prev_words: vec![prev_word.to_vec()],
                is_beginning_of_sentence: vec![is_bos],
            }
        }
    }

    #[inline]
    pub fn prev_word_count(&self) -> usize {
        self.prev_words.len()
    }

    #[inline]
    pub fn is_valid(&self) -> bool {
        if self.prev_words.is_empty() {
            return false;
        }
        !self.prev_words[0].is_empty() || self.is_beginning_of_sentence.first().copied().unwrap_or(false)
    }

    /// 1-indexed matching C++ `NgramContext::getNthPrevWordCodePoints`.
    pub fn nth_prev_word(&self, n: usize) -> &[i32] {
        if n == 0 || n > self.prev_words.len() {
            &[]
        } else {
            &self.prev_words[n - 1]
        }
    }

    /// 1-indexed matching C++ `NgramContext::isNthPrevWordBeginningOfSentence`.
    pub fn is_nth_prev_word_bos(&self, n: usize) -> bool {
        if n == 0 || n > self.is_beginning_of_sentence.len() {
            false
        } else {
            self.is_beginning_of_sentence[n - 1]
        }
    }

    pub fn get_prev_word_ids<F>(&self, mut lookup: F, try_lower_case: bool) -> Vec<i32>
    where
        F: FnMut(&[i32], bool) -> i32,
    {
        let mut ids = Vec::with_capacity(self.prev_words.len());
        for i in 0..self.prev_words.len() {
            let word = &self.prev_words[i];
            let is_bos = self.is_beginning_of_sentence.get(i).copied().unwrap_or(false);
            let mut buf = [0i32; MAX_WORD_LENGTH];
            let mut len = word.len();
            if len > MAX_WORD_LENGTH {
                ids.push(NOT_A_WORD_ID);
                continue;
            }
            buf[..len].copy_from_slice(word);
            if is_bos {
                len = attach_beginning_of_sentence_marker(&mut buf, len);
                if len == 0 {
                    ids.push(NOT_A_WORD_ID);
                    continue;
                }
            }
            let slice = &buf[..len];
            let mut id = lookup(slice, false);
            if id == NOT_A_WORD_ID && try_lower_case {
                id = lookup(slice, true);
            }
            ids.push(id);
        }
        ids
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NgramProperty {
    pub ngram_context: NgramContext,
    pub target_code_points: Vec<i32>,
    pub probability: i32,
    pub historical_info: BbHistoricalInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WordProperty {
    pub code_points: Vec<i32>,
    pub unigram_property: UnigramProperty,
    pub ngram_properties: Vec<NgramProperty>,
}

// ---------- ProbabilityEntry ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbabilityEntry {
    pub flags: u8,
    pub probability: i32,
    pub historical_info: BbHistoricalInfo,
}

impl Default for ProbabilityEntry {
    fn default() -> Self {
        Self::invalid()
    }
}

impl ProbabilityEntry {
    pub const fn invalid() -> Self {
        Self {
            flags: VER4_FLAG_NOT_A_VALID_ENTRY,
            probability: NOT_A_PROBABILITY,
            historical_info: BbHistoricalInfo::invalid(),
        }
    }

    pub fn from_unigram_property(prop: &UnigramProperty) -> Self {
        let mut flags = 0u8;
        if prop.represents_beginning_of_sentence {
            flags |= VER4_FLAG_REPRESENTS_BEGINNING_OF_SENTENCE;
        }
        if prop.is_not_a_word {
            flags |= VER4_FLAG_NOT_A_WORD;
        }
        if prop.is_blacklisted {
            flags |= VER4_FLAG_BLACKLISTED;
        }
        if prop.is_possibly_offensive {
            flags |= VER4_FLAG_POSSIBLY_OFFENSIVE;
        }
        Self {
            flags,
            probability: prop.probability,
            historical_info: prop.historical_info,
        }
    }

    pub fn from_ngram_property(prop: &NgramProperty) -> Self {
        Self {
            flags: 0,
            probability: prop.probability,
            historical_info: prop.historical_info,
        }
    }

    #[inline]
    pub const fn is_valid(&self) -> bool {
        (self.flags & VER4_FLAG_NOT_A_VALID_ENTRY) == 0
    }

    #[inline]
    pub const fn has_historical_info(&self) -> bool {
        self.historical_info.is_valid()
    }

    #[inline]
    pub const fn represents_beginning_of_sentence(&self) -> bool {
        (self.flags & VER4_FLAG_REPRESENTS_BEGINNING_OF_SENTENCE) != 0
    }

    #[inline]
    pub const fn is_not_a_word(&self) -> bool {
        (self.flags & VER4_FLAG_NOT_A_WORD) != 0
    }

    #[inline]
    pub const fn is_blacklisted(&self) -> bool {
        (self.flags & VER4_FLAG_BLACKLISTED) != 0
    }

    #[inline]
    pub const fn is_possibly_offensive(&self) -> bool {
        (self.flags & VER4_FLAG_POSSIBLY_OFFENSIVE) != 0
    }

    #[inline]
    pub fn encode(&self, has_historical_info: bool) -> u64 {
        encode_probability_entry(
            self.flags,
            self.probability,
            self.historical_info,
            has_historical_info,
        )
    }

    #[inline]
    pub fn decode(encoded: u64, has_historical_info: bool) -> Self {
        let d = decode_probability_entry(encoded, has_historical_info);
        Self {
            flags: d.flags,
            probability: d.probability,
            historical_info: d.historical_info,
        }
    }
}

// ---------- DynamicLanguageModelProbabilityUtils ----------

#[inline]
pub fn dlm_compute_raw_probability_from_counts(
    count: i32,
    context_count: i32,
    ngram_type: NgramType,
) -> f32 {
    let min_count = ASSUMED_MIN_COUNTS[ngram_type.index()];
    (count as f32) / (context_count.max(min_count) as f32)
}

#[inline]
pub fn dlm_backoff(ngram_probability: i32, ngram_type: NgramType) -> i32 {
    let prob = ngram_probability.saturating_add(ENCODED_BACKOFF_WEIGHTS[ngram_type.index()]);
    prob.clamp(NOT_A_PROBABILITY, MAX_PROBABILITY)
}

#[inline]
pub fn dlm_get_decayed_probability(probability: i32, historical_info: BbHistoricalInfo) -> i32 {
    let elapsed = TimeKeeper::peek_current_time().wrapping_sub(historical_info.timestamp);
    if elapsed < 0 {
        return NOT_A_PROBABILITY;
    }
    probability
}

#[inline]
pub fn dlm_should_remove_entry_during_gc(historical_info: BbHistoricalInfo) -> bool {
    let elapsed = TimeKeeper::peek_current_time().wrapping_sub(historical_info.timestamp);
    elapsed > DURATION_TO_DISCARD_ENTRY_IN_SECONDS
}

#[inline]
pub fn dlm_priority_to_prevent_eviction(historical_info: BbHistoricalInfo) -> i32 {
    historical_info.timestamp
}

// ---------- LanguageModelDictContentGlobalCounters ----------

#[derive(Debug, Clone)]
pub struct GlobalCounters {
    pub total_count: i32,
    pub max_value_of_counters: i32,
}

impl Default for GlobalCounters {
    fn default() -> Self {
        Self {
            total_count: 0,
            max_value_of_counters: 0,
        }
    }
}

impl GlobalCounters {
    pub fn from_bytes(data: &[u8]) -> Self {
        let total_count = read_uint32(data, 0).map(|v| v as i32).unwrap_or(0);
        let max_value_of_counters = read_uint32(data, GLOBAL_COUNTER_SIZE_IN_BYTES)
            .map(|v| v as i32)
            .unwrap_or(0);
        Self {
            total_count,
            max_value_of_counters,
        }
    }

    #[inline]
    pub fn needs_to_halve_counters(&self) -> bool {
        self.max_value_of_counters >= GLOBAL_COUNTER_VALUE_NEAR_LIMIT_THRESHOLD
            || self.total_count >= GLOBAL_TOTAL_COUNT_VALUE_NEAR_LIMIT_THRESHOLD
    }

    #[inline]
    pub fn increment_total_count(&mut self) {
        self.total_count = self.total_count.saturating_add(1);
    }

    #[inline]
    pub fn add_to_total_count(&mut self, count: i32) {
        self.total_count = self.total_count.saturating_add(count);
    }

    #[inline]
    pub fn update_max_value_of_counters(&mut self, count: i32) {
        if count > self.max_value_of_counters {
            self.max_value_of_counters = count;
        }
    }

    #[inline]
    pub fn halve_counters(&mut self) {
        self.max_value_of_counters /= 2;
        self.total_count /= 2;
    }

    pub fn save_to_writer<W: Write>(&self, writer: &mut W) -> bool {
        let mut buf = ExtendableBuffer::new(DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE);
        if !buf.write_uint(self.total_count as u32, GLOBAL_COUNTER_SIZE_IN_BYTES, 0) {
            return false;
        }
        if !buf.write_uint(
            self.max_value_of_counters as u32,
            GLOBAL_COUNTER_SIZE_IN_BYTES,
            GLOBAL_COUNTER_SIZE_IN_BYTES,
        ) {
            return false;
        }
        write_buffer_to_file_tail(writer, &buf)
    }
}

// ---------- LanguageModelDictContent ----------

#[derive(Debug, Clone)]
pub struct DumpedFullEntryInfo {
    pub prev_word_ids: Vec<i32>,
    pub target_word_id: i32,
    pub word_attributes: WordAttributes,
    pub probability_entry: ProbabilityEntry,
}

#[derive(Debug, Clone)]
struct EntryInfoToTruncate {
    priority: i32,
    count: i32,
    key: i32,
    prev_word_ids: Vec<i32>,
}

pub struct LanguageModelDictContent {
    pub trie_map: BbTrieMap,
    pub global_counters: GlobalCounters,
    pub has_historical_info: bool,
}

impl LanguageModelDictContent {
    pub fn new(has_historical_info: bool) -> Self {
        Self {
            trie_map: BbTrieMap::new(),
            global_counters: GlobalCounters::default(),
            has_historical_info,
        }
    }

    pub fn from_buffers(
        trie_map_bytes: Vec<u8>,
        global_counters_bytes: &[u8],
        has_historical_info: bool,
    ) -> Self {
        Self {
            trie_map: BbTrieMap::from_bytes(trie_map_bytes),
            global_counters: GlobalCounters::from_bytes(global_counters_bytes),
            has_historical_info,
        }
    }

    #[inline]
    pub fn is_near_size_limit(&self) -> bool {
        self.trie_map.is_near_size_limit() || self.global_counters.needs_to_halve_counters()
    }

    pub fn save<W: Write>(&self, writer: &mut W) -> bool {
        write_buffer_to_file_tail(writer, self.trie_map.as_buffer())
            && self.global_counters.save_to_writer(writer)
    }

    pub fn get_probability_entry(&self, word_id: i32) -> ProbabilityEntry {
        self.get_ngram_probability_entry(&[], word_id)
    }

    pub fn set_probability_entry(&mut self, word_id: i32, entry: &ProbabilityEntry) -> bool {
        self.global_counters
            .add_to_total_count(entry.historical_info.count);
        self.set_ngram_probability_entry(&[], word_id, entry)
    }

    pub fn remove_probability_entry(&mut self, word_id: i32) -> bool {
        self.remove_ngram_probability_entry(&[], word_id)
    }

    fn get_bitmap_entry_index(&self, prev_word_ids: &[i32]) -> i32 {
        let mut bitmap_idx = TRIE_ROOT_BITMAP_ENTRY_INDEX;
        for &word_id in prev_word_ids {
            let res = self.trie_map.get(word_id, bitmap_idx);
            if !res.is_valid {
                return TRIE_MAP_INVALID_INDEX;
            }
            bitmap_idx = res.next_level_bitmap_entry_index;
            if bitmap_idx == TRIE_MAP_INVALID_INDEX {
                return TRIE_MAP_INVALID_INDEX;
            }
        }
        bitmap_idx
    }

    fn create_and_get_bitmap_entry_index(&mut self, prev_word_ids: &[i32]) -> i32 {
        let mut last_idx = TRIE_ROOT_BITMAP_ENTRY_INDEX;
        for &word_id in prev_word_ids {
            let res = self.trie_map.get(word_id, last_idx);
            if res.is_valid && res.next_level_bitmap_entry_index != TRIE_MAP_INVALID_INDEX {
                last_idx = res.next_level_bitmap_entry_index;
                continue;
            }
            if !res.is_valid {
                let dummy_encoded = ProbabilityEntry::invalid().encode(self.has_historical_info);
                if !self.trie_map.put(word_id, dummy_encoded, last_idx) {
                    return TRIE_MAP_INVALID_INDEX;
                }
            }
            last_idx = self.trie_map.get_next_level_bitmap_entry_index(word_id, last_idx);
            if last_idx == TRIE_MAP_INVALID_INDEX {
                return TRIE_MAP_INVALID_INDEX;
            }
        }
        last_idx
    }

    pub fn get_ngram_probability_entry(
        &self,
        prev_word_ids: &[i32],
        word_id: i32,
    ) -> ProbabilityEntry {
        let bitmap_idx = self.get_bitmap_entry_index(prev_word_ids);
        if bitmap_idx == TRIE_MAP_INVALID_INDEX {
            return ProbabilityEntry::invalid();
        }
        let res = self.trie_map.get(word_id, bitmap_idx);
        if !res.is_valid {
            return ProbabilityEntry::invalid();
        }
        ProbabilityEntry::decode(res.value, self.has_historical_info)
    }

    pub fn set_ngram_probability_entry(
        &mut self,
        prev_word_ids: &[i32],
        word_id: i32,
        entry: &ProbabilityEntry,
    ) -> bool {
        if word_id == V4_NOT_A_TERMINAL_ID {
            return false;
        }
        let bitmap_idx = self.create_and_get_bitmap_entry_index(prev_word_ids);
        if bitmap_idx == TRIE_MAP_INVALID_INDEX {
            return false;
        }
        self.trie_map
            .put(word_id, entry.encode(self.has_historical_info), bitmap_idx)
    }

    pub fn remove_ngram_probability_entry(
        &mut self,
        prev_word_ids: &[i32],
        word_id: i32,
    ) -> bool {
        let bitmap_idx = self.get_bitmap_entry_index(prev_word_ids);
        if bitmap_idx == TRIE_MAP_INVALID_INDEX {
            return false;
        }
        self.trie_map.remove(word_id, bitmap_idx)
    }

    pub fn get_probability_entries(
        &self,
        prev_word_ids: &[i32],
    ) -> Vec<(i32, ProbabilityEntry)> {
        let bitmap_idx = self.get_bitmap_entry_index(prev_word_ids);
        if bitmap_idx == TRIE_MAP_INVALID_INDEX {
            return Vec::new();
        }
        self.trie_map
            .collect_entries_in_level(bitmap_idx)
            .into_iter()
            .map(|(k, res)| (k, ProbabilityEntry::decode(res.value, self.has_historical_info)))
            .collect()
    }

    pub fn get_word_attributes(
        &self,
        prev_word_ids: &[i32],
        word_id: i32,
        must_match_all_prev_words: bool,
    ) -> WordAttributes {
        let mut bitmap_indices = [TRIE_MAP_INVALID_INDEX; MAX_PREV_WORD_COUNT_FOR_N_GRAM + 1];
        bitmap_indices[0] = TRIE_ROOT_BITMAP_ENTRY_INDEX;
        let clamped_prev_len = prev_word_ids.len().min(MAX_PREV_WORD_COUNT_FOR_N_GRAM);
        let mut max_prev_word_count = 0usize;
        for i in 0..clamped_prev_len {
            let next_idx = self
                .trie_map
                .get(prev_word_ids[i], bitmap_indices[i])
                .next_level_bitmap_entry_index;
            if next_idx == TRIE_MAP_INVALID_INDEX {
                break;
            }
            max_prev_word_count = i + 1;
            bitmap_indices[i + 1] = next_idx;
        }

        let unigram_entry = self.get_probability_entry(word_id);
        if self.has_historical_info && unigram_entry.historical_info.count == 0 {
            return WordAttributes::default();
        }

        for i in (0..=max_prev_word_count).rev() {
            if must_match_all_prev_words && prev_word_ids.len() > i {
                break;
            }
            let res = self.trie_map.get(word_id, bitmap_indices[i]);
            if !res.is_valid {
                continue;
            }
            let prob_entry = ProbabilityEntry::decode(res.value, self.has_historical_info);
            let probability = if self.has_historical_info {
                let hi = prob_entry.historical_info;
                let context_count = if i == 0 {
                    self.global_counters.total_count
                } else {
                    let prev_entry = self.get_ngram_probability_entry(
                        &prev_word_ids[1..i],
                        prev_word_ids[0],
                    );
                    if !prev_entry.is_valid() {
                        continue;
                    }
                    if prev_entry.represents_beginning_of_sentence() && hi.count == 1 {
                        continue;
                    }
                    prev_entry.historical_info.count
                };
                let Some(ngram_type) = NgramType::from_word_count(i + 1) else {
                    continue;
                };
                let raw_prob =
                    dlm_compute_raw_probability_from_counts(hi.count, context_count, ngram_type);
                let encoded_raw = encode_raw_probability(raw_prob);
                let decayed = dlm_get_decayed_probability(encoded_raw, hi);
                dlm_backoff(decayed, ngram_type)
            } else {
                prob_entry.probability
            };
            return WordAttributes {
                probability,
                is_blacklisted: unigram_entry.is_blacklisted(),
                is_not_a_word: unigram_entry.is_not_a_word(),
                is_possibly_offensive: unigram_entry.is_possibly_offensive(),
            };
        }
        WordAttributes::default()
    }

    pub fn export_all_ngram_entries_related_to_word(
        &self,
        word_id: i32,
    ) -> Vec<DumpedFullEntryInfo> {
        let root_res = self.trie_map.get(word_id, TRIE_ROOT_BITMAP_ENTRY_INDEX);
        if !root_res.is_valid || root_res.next_level_bitmap_entry_index == TRIE_MAP_INVALID_INDEX {
            return Vec::new();
        }
        let mut prev_word_ids = vec![word_id];
        let mut out = Vec::new();
        self.export_all_ngram_entries_inner(
            root_res.next_level_bitmap_entry_index,
            &mut prev_word_ids,
            &mut out,
        );
        out
    }

    fn export_all_ngram_entries_inner(
        &self,
        bitmap_idx: i32,
        prev_word_ids: &mut Vec<i32>,
        out: &mut Vec<DumpedFullEntryInfo>,
    ) {
        if prev_word_ids.len() > MAX_PREV_WORD_COUNT_FOR_N_GRAM {
            return;
        }
        let entries = self.trie_map.collect_entries_in_level(bitmap_idx);
        for (word_id, res) in entries {
            let prob_entry = ProbabilityEntry::decode(res.value, self.has_historical_info);
            if prob_entry.is_valid() {
                let attrs = self.get_word_attributes(prev_word_ids, word_id, true);
                out.push(DumpedFullEntryInfo {
                    prev_word_ids: prev_word_ids.clone(),
                    target_word_id: word_id,
                    word_attributes: attrs,
                    probability_entry: prob_entry,
                });
            }
            if res.next_level_bitmap_entry_index != TRIE_MAP_INVALID_INDEX {
                prev_word_ids.push(word_id);
                self.export_all_ngram_entries_inner(
                    res.next_level_bitmap_entry_index,
                    prev_word_ids,
                    out,
                );
                prev_word_ids.pop();
            }
        }
    }

    fn create_updated_entry_from(
        &self,
        original: &ProbabilityEntry,
        historical_info: BbHistoricalInfo,
    ) -> ProbabilityEntry {
        let updated_hi = BbHistoricalInfo {
            timestamp: historical_info.timestamp,
            level: 0,
            count: original.historical_info.count.saturating_add(historical_info.count),
        };
        let flags = if original.is_valid() {
            original.flags
        } else {
            0
        };
        ProbabilityEntry {
            flags,
            probability: NOT_A_PROBABILITY,
            historical_info: updated_hi,
        }
    }

    pub fn update_all_entries_on_input_word(
        &mut self,
        prev_word_ids: &[i32],
        word_id: i32,
        historical_info: BbHistoricalInfo,
        entry_counters: &mut [i32; 4],
    ) -> bool {
        if !self.has_historical_info {
            return false;
        }
        let orig_unigram = self.get_probability_entry(word_id);
        let updated_unigram = self.create_updated_entry_from(&orig_unigram, historical_info);
        if !self.set_probability_entry(word_id, &updated_unigram) {
            return false;
        }
        self.global_counters.increment_total_count();
        self.global_counters
            .update_max_value_of_counters(updated_unigram.historical_info.count);

        let limit = prev_word_ids.len().min(MAX_PREV_WORD_COUNT_FOR_N_GRAM);
        for i in 0..limit {
            if prev_word_ids[i] == NOT_A_WORD_ID {
                break;
            }
            let limited_prev = &prev_word_ids[..=i];
            let orig_ngram = self.get_ngram_probability_entry(limited_prev, word_id);
            let updated_ngram = self.create_updated_entry_from(&orig_ngram, historical_info);
            if !self.set_ngram_probability_entry(limited_prev, word_id, &updated_ngram) {
                return false;
            }
            self.global_counters
                .update_max_value_of_counters(updated_ngram.historical_info.count);
            if !orig_ngram.is_valid() {
                if let Some(nt) = NgramType::from_word_count(i + 2) {
                    entry_counters[nt.index()] = entry_counters[nt.index()].saturating_add(1);
                }
            }
        }
        true
    }

    pub fn update_all_probability_entries_for_gc(
        &mut self,
        out_entry_counters: &mut [i32; 4],
    ) -> bool {
        let needs_halve = self.global_counters.needs_to_halve_counters();
        if !self.update_all_probability_entries_for_gc_inner(
            TRIE_ROOT_BITMAP_ENTRY_INDEX,
            0,
            needs_halve,
            out_entry_counters,
        ) {
            return false;
        }
        if needs_halve {
            self.global_counters.halve_counters();
        }
        true
    }

    fn update_all_probability_entries_for_gc_inner(
        &mut self,
        bitmap_idx: i32,
        prev_word_count: usize,
        needs_to_halve_counters: bool,
        out_entry_counters: &mut [i32; 4],
    ) -> bool {
        let entries = self.trie_map.collect_entries_in_level(bitmap_idx);
        for (key, res) in entries {
            if prev_word_count > MAX_PREV_WORD_COUNT_FOR_N_GRAM {
                return false;
            }
            let prob_entry = ProbabilityEntry::decode(res.value, self.has_historical_info);
            if prev_word_count > 0
                && prob_entry.is_valid()
                && !self.trie_map.get(key, TRIE_ROOT_BITMAP_ENTRY_INDEX).is_valid
            {
                if !self.trie_map.remove(key, bitmap_idx) {
                    return false;
                }
                continue;
            }
            if self.has_historical_info && prob_entry.is_valid() {
                let hi = prob_entry.historical_info;
                if dlm_should_remove_entry_during_gc(hi) {
                    if !self.trie_map.remove(key, bitmap_idx) {
                        return false;
                    }
                    continue;
                }
                if needs_to_halve_counters {
                    let updated_count = hi.count / 2;
                    if updated_count == 0 {
                        if !self.trie_map.remove(key, bitmap_idx) {
                            return false;
                        }
                        continue;
                    }
                    let updated_entry = ProbabilityEntry {
                        flags: prob_entry.flags,
                        probability: NOT_A_PROBABILITY,
                        historical_info: BbHistoricalInfo {
                            timestamp: hi.timestamp,
                            level: hi.level,
                            count: updated_count,
                        },
                    };
                    if !self.trie_map.put(
                        key,
                        updated_entry.encode(self.has_historical_info),
                        bitmap_idx,
                    ) {
                        return false;
                    }
                }
            }
            if let Some(nt) = NgramType::from_word_count(prev_word_count + 1) {
                out_entry_counters[nt.index()] = out_entry_counters[nt.index()].saturating_add(1);
            }
            if res.next_level_bitmap_entry_index != TRIE_MAP_INVALID_INDEX
                && !self.update_all_probability_entries_for_gc_inner(
                    res.next_level_bitmap_entry_index,
                    prev_word_count + 1,
                    needs_to_halve_counters,
                    out_entry_counters,
                )
            {
                return false;
            }
        }
        true
    }

    pub fn truncate_entries(
        &mut self,
        current_counts: &[i32; 4],
        max_counts: &[i32; 4],
        out_entry_counters: &mut [i32; 4],
    ) -> bool {
        for prev_word_count in 0..=MAX_PREV_WORD_COUNT_FOR_N_GRAM {
            let Some(nt) = NgramType::from_word_count(prev_word_count + 1) else {
                continue;
            };
            let idx = nt.index();
            if current_counts[idx] <= max_counts[idx] {
                out_entry_counters[idx] = current_counts[idx];
                continue;
            }
            let Some(remaining) =
                self.truncate_entries_in_level(max_counts[idx].max(0) as usize, prev_word_count)
            else {
                return false;
            };
            out_entry_counters[idx] = remaining as i32;
        }
        true
    }

    fn truncate_entries_in_level(
        &mut self,
        max_entry_count: usize,
        target_level: usize,
    ) -> Option<usize> {
        let mut prev_ids = Vec::new();
        let mut infos = Vec::new();
        self.collect_entry_info_for_truncation(
            target_level,
            TRIE_ROOT_BITMAP_ENTRY_INDEX,
            &mut prev_ids,
            &mut infos,
        );
        if infos.len() <= max_entry_count {
            return Some(infos.len());
        }
        let remove_count = infos.len() - max_entry_count;
        infos.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| a.count.cmp(&b.count))
                .then_with(|| a.key.cmp(&b.key))
                .then_with(|| b.prev_word_ids.len().cmp(&a.prev_word_ids.len()))
                .then_with(|| a.prev_word_ids.cmp(&b.prev_word_ids))
        });
        for info in infos.iter().take(remove_count) {
            if !self.remove_ngram_probability_entry(&info.prev_word_ids, info.key) {
                return None;
            }
        }
        Some(max_entry_count)
    }

    fn collect_entry_info_for_truncation(
        &self,
        target_level: usize,
        bitmap_idx: i32,
        prev_ids: &mut Vec<i32>,
        out: &mut Vec<EntryInfoToTruncate>,
    ) {
        let prev_count = prev_ids.len();
        let entries = self.trie_map.collect_entries_in_level(bitmap_idx);
        for (key, res) in entries {
            if prev_count < target_level {
                if res.next_level_bitmap_entry_index == TRIE_MAP_INVALID_INDEX {
                    continue;
                }
                prev_ids.push(key);
                self.collect_entry_info_for_truncation(
                    target_level,
                    res.next_level_bitmap_entry_index,
                    prev_ids,
                    out,
                );
                prev_ids.pop();
                continue;
            }
            let prob_entry = ProbabilityEntry::decode(res.value, self.has_historical_info);
            let priority = if self.has_historical_info {
                dlm_priority_to_prevent_eviction(prob_entry.historical_info)
            } else {
                prob_entry.probability
            };
            out.push(EntryInfoToTruncate {
                priority,
                count: prob_entry.historical_info.count,
                key,
                prev_word_ids: prev_ids.clone(),
            });
        }
    }

    pub fn run_gc(
        &mut self,
        terminal_id_map: &HashMap<i32, i32>,
        original: &LanguageModelDictContent,
    ) -> bool {
        self.run_gc_inner(
            terminal_id_map,
            original,
            TRIE_ROOT_BITMAP_ENTRY_INDEX,
            TRIE_ROOT_BITMAP_ENTRY_INDEX,
        )
    }

    fn run_gc_inner(
        &mut self,
        terminal_id_map: &HashMap<i32, i32>,
        original: &LanguageModelDictContent,
        orig_bitmap_idx: i32,
        dest_bitmap_idx: i32,
    ) -> bool {
        let entries = original.trie_map.collect_entries_in_level(orig_bitmap_idx);
        for (old_key, res) in entries {
            let Some(&new_key) = terminal_id_map.get(&old_key) else {
                continue;
            };
            if new_key == V4_NOT_A_TERMINAL_ID {
                continue;
            }
            if !self.trie_map.put(new_key, res.value, dest_bitmap_idx) {
                return false;
            }
            if res.next_level_bitmap_entry_index != TRIE_MAP_INVALID_INDEX {
                let next_dest = self
                    .trie_map
                    .get_next_level_bitmap_entry_index(new_key, dest_bitmap_idx);
                if next_dest == TRIE_MAP_INVALID_INDEX {
                    return false;
                }
                if !self.run_gc_inner(
                    terminal_id_map,
                    original,
                    res.next_level_bitmap_entry_index,
                    next_dest,
                ) {
                    return false;
                }
            }
        }
        true
    }
}

// ---------- ShortcutDictContent ----------

pub struct ShortcutDictContent {
    pub address_table: SparseTable,
    pub content_buf: ExtendableBuffer,
}

impl Default for ShortcutDictContent {
    fn default() -> Self {
        Self::new()
    }
}

impl ShortcutDictContent {
    pub fn new() -> Self {
        Self {
            address_table: SparseTable::new(
                ExtendableBuffer::new(VER4_MAX_DICTIONARY_SIZE),
                ExtendableBuffer::new(VER4_MAX_DICTIONARY_SIZE),
                VER4_SHORTCUT_ADDRESS_TABLE_BLOCK_SIZE,
                VER4_SHORTCUT_ADDRESS_TABLE_DATA_SIZE,
            ),
            content_buf: ExtendableBuffer::new(VER4_MAX_DICTIONARY_SIZE),
        }
    }

    pub fn from_buffers(lookup_bytes: Vec<u8>, address_bytes: Vec<u8>, content_bytes: Vec<u8>) -> Self {
        Self {
            address_table: SparseTable::new(
                ExtendableBuffer::from_original(lookup_bytes, DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE),
                ExtendableBuffer::from_original(address_bytes, DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE),
                VER4_SHORTCUT_ADDRESS_TABLE_BLOCK_SIZE,
                VER4_SHORTCUT_ADDRESS_TABLE_DATA_SIZE,
            ),
            content_buf: ExtendableBuffer::from_original(
                content_bytes,
                DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE,
            ),
        }
    }

    #[inline]
    pub fn is_near_size_limit(&self) -> bool {
        self.address_table.is_near_size_limit() || self.content_buf.is_near_size_limit()
    }

    pub fn flush<W: Write>(&self, writer: &mut W) -> bool {
        write_buffer_to_file_tail(writer, &self.address_table.index_buf)
            && write_buffer_to_file_tail(writer, &self.address_table.content_buf)
            && write_buffer_to_file_tail(writer, &self.content_buf)
    }

    pub fn get_shortcut_list_head_pos(&self, terminal_id: i32) -> i32 {
        if !self.address_table.contains(terminal_id) {
            return NOT_A_DICT_POS;
        }
        self.address_table.get(terminal_id) as i32
    }

    pub fn get_shortcut_entry_and_advance(
        &self,
        out_code_points: Option<&mut [i32]>,
        pos: &mut usize,
    ) -> Option<(usize, i32, bool)> {
        if *pos >= self.content_buf.tail_position() {
            return None;
        }
        let flags = self
            .content_buf
            .read_uint_and_advance(VER4_SHORTCUT_FLAGS_FIELD_SIZE, pos)?;
        let probability = (flags & VER4_SHORTCUT_PROBABILITY_MASK) as i32;
        let has_next = (flags & VER4_SHORTCUT_HAS_NEXT_MASK) != 0;
        let count = if let Some(out) = out_code_points {
            self.content_buf.read_code_points_and_advance(out, pos)
        } else {
            0
        };
        Some((count, probability, has_next))
    }

    pub fn get_all_shortcuts(&self, terminal_id: i32) -> Vec<ShortcutProperty> {
        let head = self.get_shortcut_list_head_pos(terminal_id);
        if head < 0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut pos = head as usize;
        let mut has_next = true;
        let mut buf = [0i32; MAX_WORD_LENGTH];
        let mut guard = 0usize;
        while has_next && guard < 1024 {
            guard += 1;
            let Some((len, prob, next)) =
                self.get_shortcut_entry_and_advance(Some(&mut buf), &mut pos)
            else {
                break;
            };
            out.push(ShortcutProperty {
                target_code_points: buf[..len].to_vec(),
                probability: prob,
            });
            has_next = next;
        }
        out
    }

    fn create_shortcut_flags(probability: i32, has_next: bool) -> u32 {
        ((probability as u32) & VER4_SHORTCUT_PROBABILITY_MASK)
            | if has_next {
                VER4_SHORTCUT_HAS_NEXT_MASK
            } else {
                0
            }
    }

    pub fn write_shortcut_entry_and_advance(
        &mut self,
        code_points: &[i32],
        probability: i32,
        has_next: bool,
        pos: &mut usize,
    ) -> bool {
        let flags = Self::create_shortcut_flags(probability, has_next);
        if !self
            .content_buf
            .write_uint_and_advance(flags, VER4_SHORTCUT_FLAGS_FIELD_SIZE, pos)
        {
            return false;
        }
        self.content_buf
            .write_code_points_and_advance(code_points, true, pos)
    }

    fn copy_shortcut_list_from(
        &mut self,
        source_list_pos: usize,
        source: &ShortcutDictContent,
        to_pos: usize,
    ) -> bool {
        let mut read_pos = source_list_pos;
        let mut write_pos = to_pos;
        let mut has_next = true;
        let mut buf = [0i32; MAX_WORD_LENGTH];
        let mut guard = 0usize;
        while has_next && guard < 1024 {
            guard += 1;
            let Some((len, prob, next)) =
                source.get_shortcut_entry_and_advance(Some(&mut buf), &mut read_pos)
            else {
                return false;
            };
            if !self.write_shortcut_entry_and_advance(&buf[..len], prob, next, &mut write_pos) {
                return false;
            }
            has_next = next;
        }
        true
    }

    fn copy_shortcut_list_self(&mut self, source_list_pos: usize, to_pos: usize) -> bool {
        // Collect entries first to avoid overlapping mutable/immutable borrows.
        let mut entries = Vec::new();
        let mut read_pos = source_list_pos;
        let mut has_next = true;
        let mut buf = [0i32; MAX_WORD_LENGTH];
        let mut guard = 0usize;
        while has_next && guard < 1024 {
            guard += 1;
            let Some((len, prob, next)) =
                self.get_shortcut_entry_and_advance(Some(&mut buf), &mut read_pos)
            else {
                return false;
            };
            entries.push((buf[..len].to_vec(), prob, next));
            has_next = next;
        }
        let mut write_pos = to_pos;
        for (cps, prob, next) in entries {
            if !self.write_shortcut_entry_and_advance(&cps, prob, next, &mut write_pos) {
                return false;
            }
        }
        true
    }

    fn find_shortcut_entry_pos(&self, list_pos: usize, target: &[i32]) -> Option<usize> {
        let mut read_pos = list_pos;
        let mut has_next = true;
        let mut buf = [0i32; MAX_WORD_LENGTH];
        let mut guard = 0usize;
        while has_next && guard < 1024 {
            guard += 1;
            let entry_pos = read_pos;
            let (len, _prob, next) =
                self.get_shortcut_entry_and_advance(Some(&mut buf), &mut read_pos)?;
            if len == target.len() && &buf[..len] == target {
                return Some(entry_pos);
            }
            has_next = next;
        }
        None
    }

    pub fn add_new_shortcut(
        &mut self,
        terminal_id: i32,
        code_points: &[i32],
        probability: i32,
    ) -> bool {
        let list_pos = self.get_shortcut_list_head_pos(terminal_id);
        if list_pos == NOT_A_DICT_POS {
            let new_pos = self.content_buf.tail_position();
            if !self.address_table.set(terminal_id, new_pos as u32) {
                return false;
            }
            let mut wpos = new_pos;
            return self.write_shortcut_entry_and_advance(code_points, probability, false, &mut wpos);
        }
        if let Some(entry_pos) = self.find_shortcut_entry_pos(list_pos as usize, code_points) {
            let mut rpos = entry_pos;
            let Some((_, _, has_next)) = self.get_shortcut_entry_and_advance(None, &mut rpos) else {
                return false;
            };
            let mut wpos = entry_pos;
            return self.write_shortcut_entry_and_advance(
                code_points,
                probability,
                has_next,
                &mut wpos,
            );
        }
        let new_head = self.content_buf.tail_position();
        if !self.address_table.set(terminal_id, new_head as u32) {
            return false;
        }
        let mut wpos = new_head;
        if !self.write_shortcut_entry_and_advance(code_points, probability, true, &mut wpos) {
            return false;
        }
        self.copy_shortcut_list_self(list_pos as usize, wpos)
    }

    pub fn run_gc(
        &mut self,
        terminal_id_map: &[(i32, i32)],
        original: &ShortcutDictContent,
    ) -> bool {
        for &(old_id, new_id) in terminal_id_map {
            let orig_pos = original.get_shortcut_list_head_pos(old_id);
            if orig_pos == NOT_A_DICT_POS {
                continue;
            }
            let new_pos = self.content_buf.tail_position();
            if !self.copy_shortcut_list_from(orig_pos as usize, original, new_pos) {
                return false;
            }
            if !self.address_table.set(new_id, new_pos as u32) {
                return false;
            }
        }
        true
    }
}

// ---------- Ver4DictBuffers ----------

pub struct Ver4DictBuffers {
    pub header: DictHeader,
    pub trie_buf: ExtendableBuffer,
    pub terminal_lookup: TerminalPositionLookupTable,
    pub language_model: LanguageModelDictContent,
    pub shortcuts: ShortcutDictContent,
    pub is_updatable: bool,
}

impl Ver4DictBuffers {
    pub fn create_on_memory(header: DictHeader, max_trie_size: usize) -> Self {
        let has_historical_info = header.has_historical_info_of_words;
        Self {
            header,
            trie_buf: ExtendableBuffer::new(max_trie_size),
            terminal_lookup: TerminalPositionLookupTable::new(),
            language_model: LanguageModelDictContent::new(has_historical_info),
            shortcuts: ShortcutDictContent::new(),
            is_updatable: true,
        }
    }

    pub fn open_from_dir(dict_dir_path: &Path, is_updatable: bool) -> Option<Self> {
        let header_path = header_file_path_in_dict_dir(dict_dir_path)?;
        let header_mmap = MmappedBuffer::open_file(&header_path)?;
        let header_bytes = header_mmap.as_slice();
        let format_version = detect_format_version(header_bytes);
        if !matches!(
            format_version,
            FORMAT_VERSION_403 | FORMAT_VERSION_4_ONLY_FOR_TESTING
        ) {
            return None;
        }
        let header = DictHeader::parse(header_bytes)?;
        if !header.is_valid() {
            return None;
        }

        let body_path = body_file_path_in_dict_dir(dict_dir_path)?;
        let body_mmap = MmappedBuffer::open_file(&body_path)?;
        let body_bytes = body_mmap.as_slice();

        let mut parts: Vec<Vec<u8>> = Vec::with_capacity(VER4_NUM_CONTENT_BUFFERS_IN_BODY_FILE);
        let mut pos = 0usize;
        while pos < body_bytes.len() {
            let len = read_uint32(body_bytes, pos)? as usize;
            pos = pos.checked_add(4)?;
            let end = pos.checked_add(len)?;
            if end > body_bytes.len() {
                return None;
            }
            parts.push(body_bytes[pos..end].to_vec());
            pos = end;
        }
        if parts.len() != VER4_NUM_CONTENT_BUFFERS_IN_BODY_FILE {
            return None;
        }

        let mut iter = parts.into_iter();
        let trie_bytes = iter.next()?;
        let term_bytes = iter.next()?;
        let lm_trie_bytes = iter.next()?;
        let lm_counters_bytes = iter.next()?;
        let sc_lookup_bytes = iter.next()?;
        let sc_addr_bytes = iter.next()?;
        let sc_content_bytes = iter.next()?;

        let has_historical_info = header.has_historical_info_of_words;
        Some(Self {
            header,
            trie_buf: ExtendableBuffer::from_original(
                trie_bytes,
                DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE,
            ),
            terminal_lookup: TerminalPositionLookupTable::from_bytes(term_bytes),
            language_model: LanguageModelDictContent::from_buffers(
                lm_trie_bytes,
                &lm_counters_bytes,
                has_historical_info,
            ),
            shortcuts: ShortcutDictContent::from_buffers(
                sc_lookup_bytes,
                sc_addr_bytes,
                sc_content_bytes,
            ),
            is_updatable,
        })
    }

    #[inline]
    pub fn is_near_size_limit(&self) -> bool {
        self.trie_buf.is_near_size_limit()
            || self.terminal_lookup.is_near_size_limit()
            || self.language_model.is_near_size_limit()
            || self.shortcuts.is_near_size_limit()
    }

    pub fn flush_with_header(&self, dict_dir_path: &Path, header_buf: &ExtendableBuffer) -> bool {
        let tmp_dir = path_with_suffix(dict_dir_path, TEMP_FILE_SUFFIX_FOR_WRITING_DICT_FILE);
        if exists_dir(&tmp_dir) && !remove_dir_and_files(&tmp_dir) {
            return false;
        }
        if fs::create_dir(&tmp_dir).is_err() {
            return false;
        }
        let Some(dict_name) = dict_basename(dict_dir_path) else {
            let _ = remove_dir_and_files(&tmp_dir);
            return false;
        };
        let tmp_header_path = tmp_dir.join(format!("{dict_name}{VER4_HEADER_FILE_EXTENSION}"));
        if !flush_buffer_to_new_file(&tmp_header_path, header_buf) {
            let _ = remove_dir_and_files(&tmp_dir);
            return false;
        }
        let tmp_body_path = tmp_dir.join(format!("{dict_name}{VER4_BODY_FILE_EXTENSION}"));
        let write_body_ok = (|| -> bool {
            let mut file = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_body_path)
            {
                Ok(f) => f,
                Err(_) => return false,
            };
            if !self.flush_dict_buffers(&mut file) {
                return false;
            }
            file.flush().is_ok()
        })();
        if !write_body_ok {
            let _ = remove_dir_and_files(&tmp_dir);
            return false;
        }
        if !remove_dir_and_files(dict_dir_path) {
            let _ = remove_dir_and_files(&tmp_dir);
            return false;
        }
        fs::rename(&tmp_dir, dict_dir_path).is_ok()
    }

    fn flush_dict_buffers<W: Write>(&self, writer: &mut W) -> bool {
        if !write_buffer_to_file_tail(writer, &self.trie_buf) {
            return false;
        }
        let Some(term_bytes) = self.terminal_lookup.compact_to_vec() else {
            return false;
        };
        if !write_bytes_to_file_tail(writer, &term_bytes) {
            return false;
        }
        if !self.language_model.save(writer) {
            return false;
        }
        if !self.shortcuts.flush(writer) {
            return false;
        }
        true
    }
}

// ---------- Ver4PtNodeParams & Dynamic Trie Reading / Updating / GC ----------

#[derive(Debug, Clone)]
pub struct Ver4PtNodeParams {
    pub head_pos: i32,
    pub flags: u8,
    pub parent_pos: i32,
    pub code_points: [i32; MAX_WORD_LENGTH],
    pub code_point_count: usize,
    pub terminal_id_field_pos: i32,
    pub terminal_id: i32,
    pub children_pos_field_pos: i32,
    pub children_pos: i32,
    pub sibling_pos: i32,
}

impl Ver4PtNodeParams {
    pub fn invalid() -> Self {
        Self {
            head_pos: NOT_A_DICT_POS,
            flags: 0,
            parent_pos: NOT_A_DICT_POS,
            code_points: [0; MAX_WORD_LENGTH],
            code_point_count: 0,
            terminal_id_field_pos: NOT_A_DICT_POS,
            terminal_id: V4_NOT_A_TERMINAL_ID,
            children_pos_field_pos: NOT_A_DICT_POS,
            children_pos: NOT_A_DICT_POS,
            sibling_pos: NOT_A_DICT_POS,
        }
    }

    #[inline]
    pub fn is_valid(&self) -> bool {
        self.code_point_count > 0
    }

    #[inline]
    pub fn is_deleted(&self) -> bool {
        dyn_is_deleted(self.flags)
    }

    #[inline]
    pub fn will_become_non_terminal(&self) -> bool {
        dyn_will_become_non_terminal(self.flags)
    }

    #[inline]
    pub fn has_children(&self) -> bool {
        self.children_pos != NOT_A_DICT_POS
    }

    #[inline]
    pub fn is_terminal(&self) -> bool {
        pt_is_terminal(self.flags)
    }

    #[inline]
    pub fn is_not_a_word(&self) -> bool {
        pt_is_not_a_word(self.flags)
    }

    #[inline]
    pub fn is_possibly_offensive(&self) -> bool {
        pt_is_possibly_offensive(self.flags)
    }

    #[inline]
    pub fn represents_non_word_info(&self) -> bool {
        self.code_point_count > 0
            && !is_in_unicode_space(self.code_points[0])
            && self.is_not_a_word()
    }

    #[inline]
    pub fn code_points_slice(&self) -> &[i32] {
        &self.code_points[..self.code_point_count]
    }
}

pub fn read_ver4_pt_node_array_info(
    trie_buf: &ExtendableBuffer,
    array_pos: i32,
) -> Option<(usize, i32)> {
    if array_pos < 0 || (array_pos as usize) >= trie_buf.tail_position() {
        return None;
    }
    let (slice, mut rel_pos, base_offset) = trie_buf.slice_for_pos(array_pos as usize)?;
    let count = read_pt_node_array_size_and_advance(slice, &mut rel_pos)?;
    Some((count, (rel_pos + base_offset) as i32))
}

pub fn read_ver4_forward_link(
    trie_buf: &ExtendableBuffer,
    forward_link_pos: i32,
) -> Option<i32> {
    if forward_link_pos < 0 || (forward_link_pos as usize) >= trie_buf.tail_position() {
        return None;
    }
    let (slice, mut rel_pos, _) = trie_buf.slice_for_pos(forward_link_pos as usize)?;
    let offset = read_sint24_and_advance(slice, &mut rel_pos)?;
    if offset != DICT_OFFSET_INVALID {
        Some(forward_link_pos.saturating_add(offset))
    } else {
        Some(NOT_A_DICT_POS)
    }
}

pub fn fetch_ver4_pt_node(
    trie_buf: &ExtendableBuffer,
    pt_node_pos: i32,
) -> Option<Ver4PtNodeParams> {
    fetch_ver4_pt_node_inner(trie_buf, pt_node_pos, NOT_A_DICT_POS, 0)
}

fn fetch_ver4_pt_node_inner(
    trie_buf: &ExtendableBuffer,
    pt_node_pos: i32,
    sibling_node_pos: i32,
    depth: usize,
) -> Option<Ver4PtNodeParams> {
    if depth >= MAX_MOVED_NODE_HOPS {
        return None;
    }
    if pt_node_pos < 0 || (pt_node_pos as usize) >= trie_buf.tail_position() {
        return None;
    }
    let (slice, mut rel_pos, base_offset) = trie_buf.slice_for_pos(pt_node_pos as usize)?;
    let head_pos = pt_node_pos;
    if rel_pos >= slice.len() {
        return None;
    }
    let flags = slice[rel_pos];
    rel_pos += 1;

    let parent_offset = read_sint24_and_advance(slice, &mut rel_pos)?;
    let parent_pos = read_v4_parent_pt_node_pos(parent_offset, head_pos);

    let mut code_points = [0i32; MAX_WORD_LENGTH];
    let code_point_count =
        read_pt_chars_and_advance(slice, flags, None, &mut code_points, &mut rel_pos);

    let mut terminal_id_field_pos = NOT_A_DICT_POS;
    let mut terminal_id = V4_NOT_A_TERMINAL_ID;
    if pt_is_terminal(flags) {
        terminal_id_field_pos = (rel_pos + base_offset) as i32;
        terminal_id = read_uint32(slice, rel_pos)? as i32;
        rel_pos += VER4_TERMINAL_ID_FIELD_SIZE;
    }

    let children_pos_field_pos = (rel_pos + base_offset) as i32;
    let children_offset = read_sint24_and_advance(slice, &mut rel_pos)?;
    let children_pos = if children_offset == DICT_OFFSET_INVALID {
        NOT_A_DICT_POS
    } else if children_offset == DICT_OFFSET_ZERO_OFFSET {
        children_pos_field_pos
    } else {
        children_pos_field_pos.saturating_add(children_offset)
    };

    let tail_pos = (rel_pos + base_offset) as i32;
    let new_sibling_pos = if sibling_node_pos == NOT_A_DICT_POS {
        tail_pos
    } else {
        sibling_node_pos
    };

    if dyn_is_moved(flags) {
        fetch_ver4_pt_node_inner(trie_buf, parent_pos, new_sibling_pos, depth + 1)
    } else {
        Some(Ver4PtNodeParams {
            head_pos,
            flags,
            parent_pos,
            code_points,
            code_point_count,
            terminal_id_field_pos,
            terminal_id,
            children_pos_field_pos,
            children_pos,
            sibling_pos: new_sibling_pos,
        })
    }
}

// ---------- DynamicPtReadingHelper ----------

#[derive(Debug, Clone, Copy)]
struct ReadingState {
    pos: i32,
    pos_of_this_array_head: i32,
    pos_of_last_forward_link_field: i32,
    remaining_count_in_array: i32,
    total_node_index_in_chain: i32,
    array_index_in_chain: i32,
    prev_total_code_point_count: usize,
}

impl Default for ReadingState {
    fn default() -> Self {
        Self {
            pos: NOT_A_DICT_POS,
            pos_of_this_array_head: NOT_A_DICT_POS,
            pos_of_last_forward_link_field: NOT_A_DICT_POS,
            remaining_count_in_array: 0,
            total_node_index_in_chain: 0,
            array_index_in_chain: 0,
            prev_total_code_point_count: 0,
        }
    }
}

struct DynamicPtReader<'a> {
    trie_buf: &'a ExtendableBuffer,
    state: ReadingState,
    stack: Vec<ReadingState>,
    is_error: bool,
}

impl<'a> DynamicPtReader<'a> {
    fn new(trie_buf: &'a ExtendableBuffer) -> Self {
        Self {
            trie_buf,
            state: ReadingState::default(),
            stack: Vec::new(),
            is_error: false,
        }
    }

    fn init_with_array_pos(&mut self, array_pos: i32) {
        self.stack.clear();
        self.is_error = false;
        self.state = ReadingState {
            pos: array_pos,
            ..ReadingState::default()
        };
        if array_pos == NOT_A_DICT_POS {
            return;
        }
        self.next_pt_node_array();
    }

    fn init_with_node_pos(&mut self, node_pos: i32) {
        self.stack.clear();
        self.is_error = false;
        self.state = ReadingState {
            pos: node_pos,
            remaining_count_in_array: 1,
            ..ReadingState::default()
        };
    }

    #[inline]
    fn is_end(&self) -> bool {
        self.state.pos == NOT_A_DICT_POS
    }

    fn get_pt_node_params(&mut self) -> Option<Ver4PtNodeParams> {
        match fetch_ver4_pt_node(self.trie_buf, self.state.pos) {
            Some(p) if p.is_valid() => Some(p),
            _ => {
                self.is_error = true;
                self.state.pos = NOT_A_DICT_POS;
                None
            }
        }
    }

    fn read_next_sibling(&mut self, params: &Ver4PtNodeParams) {
        self.state.pos = params.sibling_pos;
        self.state.remaining_count_in_array -= 1;
        if self.state.remaining_count_in_array <= 0 {
            self.follow_forward_link();
        }
    }

    fn read_child(&mut self, params: &Ver4PtNodeParams) {
        self.state.prev_total_code_point_count += params.code_point_count;
        self.state.total_node_index_in_chain = 0;
        self.state.array_index_in_chain = 0;
        self.state.pos = params.children_pos;
        if self.state.pos != NOT_A_DICT_POS {
            self.next_pt_node_array();
        }
    }

    fn read_parent(&mut self, params: &Ver4PtNodeParams) {
        self.state.prev_total_code_point_count += params.code_point_count;
        self.state.pos = params.parent_pos;
    }

    fn next_pt_node_array(&mut self) {
        let Some((count, first_pos)) = read_ver4_pt_node_array_info(self.trie_buf, self.state.pos)
        else {
            self.is_error = true;
            self.state.pos = NOT_A_DICT_POS;
            return;
        };
        self.state.pos_of_this_array_head = self.state.pos;
        self.state.remaining_count_in_array = count as i32;
        self.state.pos = first_pos;
        self.state.total_node_index_in_chain = self
            .state
            .total_node_index_in_chain
            .saturating_add(count as i32);
        self.state.array_index_in_chain = self.state.array_index_in_chain.saturating_add(1);
        if self.state.remaining_count_in_array < 0
            || self.state.total_node_index_in_chain > MAX_CHILD_COUNT_TO_AVOID_INFINITE_LOOP
            || self.state.array_index_in_chain > MAX_PT_NODE_ARRAY_COUNT_TO_AVOID_INFINITE_LOOP
        {
            self.is_error = true;
            self.state.pos = NOT_A_DICT_POS;
            return;
        }
        if self.state.remaining_count_in_array == 0 {
            self.follow_forward_link();
        }
    }

    fn follow_forward_link(&mut self) {
        let Some(next_array_pos) = read_ver4_forward_link(self.trie_buf, self.state.pos) else {
            self.is_error = true;
            self.state.pos = NOT_A_DICT_POS;
            return;
        };
        self.state.pos_of_last_forward_link_field = self.state.pos;
        if next_array_pos != NOT_A_DICT_POS {
            self.state.pos = next_array_pos;
            self.next_pt_node_array();
        } else {
            self.state.pos = NOT_A_DICT_POS;
        }
    }

    fn push_state(&mut self) -> bool {
        if self.stack.len() >= MAX_WORD_LENGTH * 2 + 4 {
            self.is_error = true;
            self.state.pos = NOT_A_DICT_POS;
            return false;
        }
        self.stack.push(self.state);
        true
    }

    fn pop_state(&mut self) {
        if let Some(s) = self.stack.pop() {
            self.state = s;
        } else {
            self.state.pos = NOT_A_DICT_POS;
        }
    }

    fn get_terminal_pt_node_pos_of_word(
        &mut self,
        word: &[i32],
        force_lower_case: bool,
    ) -> i32 {
        if word.is_empty() || word.len() > MAX_WORD_LENGTH {
            return NOT_A_DICT_POS;
        }
        let mut search = [0i32; MAX_WORD_LENGTH];
        for (i, &cp) in word.iter().enumerate() {
            search[i] = if force_lower_case {
                to_lower_case(cp)
            } else {
                cp
            };
        }
        let len = word.len();
        while !self.is_end() {
            let Some(params) = self.get_pt_node_params() else {
                return NOT_A_DICT_POS;
            };
            let matched = self.state.prev_total_code_point_count;
            let total = matched + params.code_point_count;
            let cp0 = if force_lower_case {
                to_lower_case(params.code_points[0])
            } else {
                params.code_points[0]
            };
            if total > len || cp0 != search[matched] {
                self.read_next_sibling(&params);
                continue;
            }
            for j in 1..params.code_point_count {
                let cpj = if force_lower_case {
                    to_lower_case(params.code_points[j])
                } else {
                    params.code_points[j]
                };
                if cpj != search[matched + j] {
                    return NOT_A_DICT_POS;
                }
            }
            if len == total {
                if !params.is_terminal() {
                    return NOT_A_DICT_POS;
                }
                return params.head_pos;
            }
            if !params.has_children() {
                return NOT_A_DICT_POS;
            }
            self.read_child(&params);
        }
        NOT_A_DICT_POS
    }

    fn get_code_points_from_terminal(&mut self, out: &mut [i32]) -> usize {
        if self.is_end() {
            return 0;
        }
        let Some(term) = self.get_pt_node_params() else {
            return 0;
        };
        if !term.is_terminal() || term.is_deleted() {
            return 0;
        }
        let max_len = out.len().min(MAX_WORD_LENGTH);
        let mut reverse = [0i32; MAX_WORD_LENGTH];
        let mut total = 0usize;
        let mut guard = 0usize;
        while !self.is_end() && guard <= MAX_WORD_LENGTH {
            guard += 1;
            let Some(params) = self.get_pt_node_params() else {
                return 0;
            };
            let prev_total = self.state.prev_total_code_point_count;
            total = prev_total + params.code_point_count;
            if total > max_len {
                return 0;
            }
            for j in 0..params.code_point_count {
                reverse[prev_total + j] = params.code_points[params.code_point_count - 1 - j];
            }
            self.read_parent(&params);
        }
        if self.is_error || !self.is_end() {
            return 0;
        }
        for i in 0..total {
            out[i] = reverse[total - 1 - i];
        }
        total
    }
}

/// Traversal events for postorder and PtNodeArray-level preorder traversals.
trait PtTraversalListener {
    fn on_descend(&mut self, _pt_node_array_pos: i32) -> bool {
        true
    }
    fn on_reading_array_tail(&mut self) -> bool {
        true
    }
    fn on_visiting_pt_node(&mut self, _params: &Ver4PtNodeParams) -> bool {
        true
    }
    fn on_ascend(&mut self) -> bool {
        true
    }
}

fn traverse_postorder<L: PtTraversalListener>(
    trie_buf: &ExtendableBuffer,
    root_pos: i32,
    listener: &mut L,
) -> bool {
    let mut reader = DynamicPtReader::new(trie_buf);
    reader.init_with_array_pos(root_pos);
    let mut already_visited_children = false;
    if !listener.on_descend(reader.state.pos_of_this_array_head) {
        return false;
    }
    while !reader.is_end() {
        let Some(params) = reader.get_pt_node_params() else {
            break;
        };
        if !already_visited_children {
            if params.has_children() {
                if !listener.on_descend(params.children_pos) {
                    return false;
                }
                if !reader.push_state() {
                    return false;
                }
                reader.read_child(&params);
            } else {
                already_visited_children = true;
            }
        } else {
            if !listener.on_visiting_pt_node(&params) {
                return false;
            }
            reader.read_next_sibling(&params);
            if reader.is_end() {
                if !listener.on_reading_array_tail() {
                    return false;
                }
                if reader.stack.is_empty() {
                    break;
                }
                if !listener.on_ascend() {
                    return false;
                }
                reader.pop_state();
                already_visited_children = true;
            } else {
                already_visited_children = false;
            }
        }
    }
    if !listener.on_ascend() {
        return false;
    }
    !reader.is_error
}

fn traverse_array_level_preorder<L: PtTraversalListener>(
    trie_buf: &ExtendableBuffer,
    root_pos: i32,
    listener: &mut L,
) -> bool {
    let mut reader = DynamicPtReader::new(trie_buf);
    reader.init_with_array_pos(root_pos);
    let mut already_visited_all_in_array = false;
    let mut already_visited_children = false;
    if !listener.on_descend(reader.state.pos_of_this_array_head) {
        return false;
    }
    if reader.is_end() && !listener.on_reading_array_tail() {
        return false;
    }
    if !reader.push_state() {
        return false;
    }
    while !reader.is_end() {
        let Some(params) = reader.get_pt_node_params() else {
            break;
        };
        if already_visited_all_in_array {
            if already_visited_children {
                reader.read_next_sibling(&params);
                if reader.is_end() {
                    if !listener.on_ascend() {
                        return false;
                    }
                    if reader.stack.is_empty() {
                        break;
                    }
                    reader.pop_state();
                    already_visited_children = true;
                    already_visited_all_in_array = true;
                } else {
                    already_visited_children = false;
                }
            } else if params.has_children() {
                if !listener.on_descend(params.children_pos) {
                    return false;
                }
                if !reader.push_state() {
                    return false;
                }
                reader.read_child(&params);
                if !reader.push_state() {
                    return false;
                }
                already_visited_all_in_array = false;
                already_visited_children = false;
            } else {
                already_visited_children = true;
            }
        } else {
            if !listener.on_visiting_pt_node(&params) {
                return false;
            }
            reader.read_next_sibling(&params);
            if reader.is_end() {
                if !listener.on_reading_array_tail() {
                    return false;
                }
                reader.pop_state();
                already_visited_all_in_array = true;
            }
        }
    }
    reader.pop_state();
    if !listener.on_ascend() {
        return false;
    }
    !reader.is_error
}

fn traverse_array_level_preorder_mut<F>(
    trie_buf: &mut ExtendableBuffer,
    root_pos: i32,
    mut on_visit_node: F,
) -> bool
where
    F: FnMut(&mut ExtendableBuffer, &Ver4PtNodeParams) -> bool,
{
    let mut state = ReadingState {
        pos: root_pos,
        ..ReadingState::default()
    };
    let mut stack: Vec<ReadingState> = Vec::new();

    // Helper closures operating on (trie_buf, state)
    let init_array = |buf: &ExtendableBuffer, st: &mut ReadingState| -> bool {
        loop {
            let Some((count, first_pos)) = read_ver4_pt_node_array_info(buf, st.pos) else {
                st.pos = NOT_A_DICT_POS;
                return false;
            };
            st.pos_of_this_array_head = st.pos;
            st.remaining_count_in_array = count as i32;
            st.pos = first_pos;
            st.total_node_index_in_chain = st.total_node_index_in_chain.saturating_add(count as i32);
            st.array_index_in_chain = st.array_index_in_chain.saturating_add(1);
            if st.remaining_count_in_array < 0
                || st.total_node_index_in_chain > MAX_CHILD_COUNT_TO_AVOID_INFINITE_LOOP
                || st.array_index_in_chain > MAX_PT_NODE_ARRAY_COUNT_TO_AVOID_INFINITE_LOOP
            {
                st.pos = NOT_A_DICT_POS;
                return false;
            }
            if st.remaining_count_in_array > 0 {
                return true;
            }
            let Some(next_arr) = read_ver4_forward_link(buf, st.pos) else {
                st.pos = NOT_A_DICT_POS;
                return false;
            };
            st.pos_of_last_forward_link_field = st.pos;
            if next_arr == NOT_A_DICT_POS {
                st.pos = NOT_A_DICT_POS;
                return true;
            }
            st.pos = next_arr;
        }
    };

    let read_next_sibling =
        |buf: &ExtendableBuffer, st: &mut ReadingState, params: &Ver4PtNodeParams| -> bool {
            st.pos = params.sibling_pos;
            st.remaining_count_in_array -= 1;
            if st.remaining_count_in_array > 0 {
                return true;
            }
            let Some(next_arr) = read_ver4_forward_link(buf, st.pos) else {
                st.pos = NOT_A_DICT_POS;
                return false;
            };
            st.pos_of_last_forward_link_field = st.pos;
            if next_arr == NOT_A_DICT_POS {
                st.pos = NOT_A_DICT_POS;
                return true;
            }
            st.pos = next_arr;
            init_array(buf, st)
        };

    if root_pos != NOT_A_DICT_POS && !init_array(trie_buf, &mut state) {
        return false;
    }

    let mut already_visited_all_in_array = false;
    let mut already_visited_children = false;
    stack.push(state);
    while state.pos != NOT_A_DICT_POS {
        let Some(params) = fetch_ver4_pt_node(trie_buf, state.pos) else {
            return false;
        };
        if !params.is_valid() {
            break;
        }
        if already_visited_all_in_array {
            if already_visited_children {
                if !read_next_sibling(trie_buf, &mut state, &params) {
                    return false;
                }
                if state.pos == NOT_A_DICT_POS {
                    let Some(prev) = stack.pop() else {
                        break;
                    };
                    state = prev;
                    already_visited_children = true;
                    already_visited_all_in_array = true;
                } else {
                    already_visited_children = false;
                }
            } else if params.has_children() {
                if stack.len() >= MAX_WORD_LENGTH * 2 + 4 {
                    return false;
                }
                stack.push(state);
                state.prev_total_code_point_count += params.code_point_count;
                state.total_node_index_in_chain = 0;
                state.array_index_in_chain = 0;
                state.pos = params.children_pos;
                if state.pos != NOT_A_DICT_POS && !init_array(trie_buf, &mut state) {
                    return false;
                }
                stack.push(state);
                already_visited_all_in_array = false;
                already_visited_children = false;
            } else {
                already_visited_children = true;
            }
        } else {
            if !on_visit_node(trie_buf, &params) {
                return false;
            }
            if !read_next_sibling(trie_buf, &mut state, &params) {
                return false;
            }
            if state.pos == NOT_A_DICT_POS {
                if let Some(prev) = stack.pop() {
                    state = prev;
                }
                already_visited_all_in_array = true;
            }
        }
    }
    true
}

// ---------- Low-level Node Writer helpers on Ver4DictBuffers ----------

fn write_pt_node_flags(
    trie_buf: &mut ExtendableBuffer,
    node_pos: usize,
    is_terminal: bool,
    has_multiple_chars: bool,
) -> bool {
    let flags = create_pt_node_flags(
        false,
        false,
        is_terminal,
        false,
        false,
        has_multiple_chars,
        VER4_CHILDREN_POSITION_FIELD_SIZE,
    );
    trie_buf.write_uint(flags as u32, NODE_FLAG_FIELD_SIZE, node_pos)
}

fn update_children_position(
    trie_buf: &mut ExtendableBuffer,
    params: &Ver4PtNodeParams,
    new_children_pos: i32,
) -> bool {
    if params.children_pos_field_pos < 0 {
        return false;
    }
    let mut field_pos = params.children_pos_field_pos as usize;
    let base = params.children_pos_field_pos;
    write_dict_offset(trie_buf, new_children_pos, base, &mut field_pos)
}

fn update_terminal_id(
    trie_buf: &mut ExtendableBuffer,
    params: &Ver4PtNodeParams,
    new_terminal_id: i32,
) -> bool {
    if params.terminal_id_field_pos < 0 {
        return false;
    }
    trie_buf.write_uint(
        new_terminal_id as u32,
        VER4_TERMINAL_ID_FIELD_SIZE,
        params.terminal_id_field_pos as usize,
    )
}

fn mark_pt_node_as_deleted(buffers: &mut Ver4DictBuffers, params: &Ver4PtNodeParams) -> bool {
    if params.head_pos < 0 {
        return false;
    }
    let head = params.head_pos as usize;
    let Some(orig_flags) = buffers.trie_buf.read_uint(NODE_FLAG_FIELD_SIZE, head) else {
        return false;
    };
    let updated = dyn_update_and_get_flags(orig_flags as u8, false, true, false);
    if !buffers
        .trie_buf
        .write_uint(updated as u32, NODE_FLAG_FIELD_SIZE, head)
    {
        return false;
    }
    if params.is_terminal() {
        buffers
            .terminal_lookup
            .set_terminal_pt_node_position(params.terminal_id, NOT_A_DICT_POS)
    } else {
        true
    }
}

fn mark_pt_node_as_will_become_non_terminal(
    buffers: &mut Ver4DictBuffers,
    params: &Ver4PtNodeParams,
) -> bool {
    if params.head_pos < 0 {
        return false;
    }
    let head = params.head_pos as usize;
    let Some(orig_flags) = buffers.trie_buf.read_uint(NODE_FLAG_FIELD_SIZE, head) else {
        return false;
    };
    let updated = dyn_update_and_get_flags(orig_flags as u8, false, false, true);
    if !buffers
        .terminal_lookup
        .set_terminal_pt_node_position(params.terminal_id, NOT_A_DICT_POS)
    {
        return false;
    }
    buffers
        .trie_buf
        .write_uint(updated as u32, NODE_FLAG_FIELD_SIZE, head)
}

fn mark_pt_node_as_moved(
    trie_buf: &mut ExtendableBuffer,
    params: &Ver4PtNodeParams,
    moved_pos: i32,
    new_parent_for_children: i32,
) -> bool {
    if params.head_pos < 0 {
        return false;
    }
    let head = params.head_pos as usize;
    let Some(orig_flags) = trie_buf.read_uint(NODE_FLAG_FIELD_SIZE, head) else {
        return false;
    };
    let updated = dyn_update_and_get_flags(orig_flags as u8, true, false, false);
    let mut wpos = head;
    if !trie_buf.write_uint_and_advance(updated as u32, NODE_FLAG_FIELD_SIZE, &mut wpos) {
        return false;
    }
    if !write_dict_offset(trie_buf, moved_pos, params.head_pos, &mut wpos) {
        return false;
    }
    if params.has_children() {
        // Collect child head positions first, then update their parent offsets.
        let mut child_heads = Vec::new();
        {
            let mut reader = DynamicPtReader::new(trie_buf);
            reader.init_with_array_pos(params.children_pos);
            while !reader.is_end() {
                let Some(child) = reader.get_pt_node_params() else {
                    return false;
                };
                child_heads.push(child.head_pos);
                reader.read_next_sibling(&child);
            }
            if reader.is_error {
                return false;
            }
        }
        for child_head in child_heads {
            if child_head < 0 {
                return false;
            }
            let mut field_pos = (child_head as usize) + NODE_FLAG_FIELD_SIZE;
            if !write_dict_offset(trie_buf, new_parent_for_children, child_head, &mut field_pos) {
                return false;
            }
        }
    }
    true
}

fn write_pt_node_and_get_terminal_id(
    buffers: &mut Ver4DictBuffers,
    parent_pos: i32,
    code_points: &[i32],
    is_terminal_flag: bool,
    will_become_non_terminal: bool,
    existing_terminal_id: i32,
    children_pos: i32,
    writing_pos: &mut usize,
) -> Option<i32> {
    if code_points.is_empty() {
        return None;
    }
    let node_pos = *writing_pos;
    if !buffers
        .trie_buf
        .write_uint_and_advance(0, NODE_FLAG_FIELD_SIZE, writing_pos)
    {
        return None;
    }
    if !write_dict_offset(&mut buffers.trie_buf, parent_pos, node_pos as i32, writing_pos) {
        return None;
    }
    let has_multiple_chars = code_points.len() > 1;
    if !buffers
        .trie_buf
        .write_code_points_and_advance(code_points, has_multiple_chars, writing_pos)
    {
        return None;
    }

    let terminal_id = if !will_become_non_terminal {
        if existing_terminal_id != V4_NOT_A_TERMINAL_ID {
            existing_terminal_id
        } else if is_terminal_flag {
            buffers.terminal_lookup.next_terminal_id()
        } else {
            V4_NOT_A_TERMINAL_ID
        }
    } else {
        V4_NOT_A_TERMINAL_ID
    };

    let is_terminal = terminal_id != V4_NOT_A_TERMINAL_ID;
    if is_terminal {
        if !buffers
            .terminal_lookup
            .set_terminal_pt_node_position(terminal_id, node_pos as i32)
        {
            return None;
        }
        if !buffers.trie_buf.write_uint_and_advance(
            terminal_id as u32,
            VER4_TERMINAL_ID_FIELD_SIZE,
            writing_pos,
        ) {
            return None;
        }
    }

    let children_field_base = *writing_pos as i32;
    if !write_dict_offset(
        &mut buffers.trie_buf,
        children_pos,
        children_field_base,
        writing_pos,
    ) {
        return None;
    }
    if !write_pt_node_flags(
        &mut buffers.trie_buf,
        node_pos,
        is_terminal,
        has_multiple_chars,
    ) {
        return None;
    }
    Some(terminal_id)
}

fn write_new_terminal_pt_node(
    buffers: &mut Ver4DictBuffers,
    parent_pos: i32,
    code_points: &[i32],
    existing_terminal_id: i32,
    children_pos: i32,
    unigram_property: &UnigramProperty,
    writing_pos: &mut usize,
) -> bool {
    let Some(tid) = write_pt_node_and_get_terminal_id(
        buffers,
        parent_pos,
        code_points,
        true,
        false,
        existing_terminal_id,
        children_pos,
        writing_pos,
    ) else {
        return false;
    };
    if tid == V4_NOT_A_TERMINAL_ID {
        return false;
    }
    let entry = ProbabilityEntry::from_unigram_property(unigram_property);
    buffers.language_model.set_probability_entry(tid, &entry)
}

fn create_new_pt_node_array_with_child(
    buffers: &mut Ver4DictBuffers,
    parent_pos: i32,
    code_points: &[i32],
    unigram_property: &UnigramProperty,
) -> bool {
    let mut wpos = buffers.trie_buf.tail_position();
    if !write_pt_node_array_size_and_advance(&mut buffers.trie_buf, 1, &mut wpos) {
        return false;
    }
    if !write_new_terminal_pt_node(
        buffers,
        parent_pos,
        code_points,
        V4_NOT_A_TERMINAL_ID,
        NOT_A_DICT_POS,
        unigram_property,
        &mut wpos,
    ) {
        return false;
    }
    write_forward_link_and_advance(&mut buffers.trie_buf, NOT_A_DICT_POS, &mut wpos)
}

fn reallocate_pt_node_and_add_new_nodes(
    buffers: &mut Ver4DictBuffers,
    realloc_params: &Ver4PtNodeParams,
    overlapping_count: usize,
    unigram_property: &UnigramProperty,
    new_code_points: &[i32],
) -> bool {
    let adds_extra_child = new_code_points.len() > overlapping_count;
    let first_part_pos = buffers.trie_buf.tail_position();
    let mut wpos = first_part_pos;
    let first_cps = &realloc_params.code_points[..overlapping_count];

    if adds_extra_child {
        if write_pt_node_and_get_terminal_id(
            buffers,
            realloc_params.parent_pos,
            first_cps,
            false,
            false,
            V4_NOT_A_TERMINAL_ID,
            NOT_A_DICT_POS,
            &mut wpos,
        )
        .is_none()
        {
            return false;
        }
    } else if !write_new_terminal_pt_node(
        buffers,
        realloc_params.parent_pos,
        first_cps,
        V4_NOT_A_TERMINAL_ID,
        NOT_A_DICT_POS,
        unigram_property,
        &mut wpos,
    ) {
        return false;
    }

    let actual_children_pos = wpos as i32;
    let new_node_count = if adds_extra_child { 2 } else { 1 };
    if !write_pt_node_array_size_and_advance(&mut buffers.trie_buf, new_node_count, &mut wpos) {
        return false;
    }

    let second_part_pos = wpos as i32;
    let second_cps = &realloc_params.code_points[overlapping_count..realloc_params.code_point_count];
    if write_pt_node_and_get_terminal_id(
        buffers,
        first_part_pos as i32,
        second_cps,
        realloc_params.is_terminal(),
        false,
        realloc_params.terminal_id,
        realloc_params.children_pos,
        &mut wpos,
    )
    .is_none()
    {
        return false;
    }

    if adds_extra_child {
        let extra_cps = &new_code_points[overlapping_count..];
        if !write_new_terminal_pt_node(
            buffers,
            first_part_pos as i32,
            extra_cps,
            V4_NOT_A_TERMINAL_ID,
            NOT_A_DICT_POS,
            unigram_property,
            &mut wpos,
        ) {
            return false;
        }
    }

    if !write_forward_link_and_advance(&mut buffers.trie_buf, NOT_A_DICT_POS, &mut wpos) {
        return false;
    }

    if !mark_pt_node_as_moved(
        &mut buffers.trie_buf,
        realloc_params,
        first_part_pos as i32,
        second_part_pos,
    ) {
        return false;
    }

    let Some(first_params) = fetch_ver4_pt_node(&buffers.trie_buf, first_part_pos as i32) else {
        return false;
    };
    update_children_position(&mut buffers.trie_buf, &first_params, actual_children_pos)
}

// ---------- Ver4DictPolicy (Full Mutable Ver4 v403 Dictionary) ----------

pub const UNIGRAM_COUNT_QUERY: &str = "UNIGRAM_COUNT";
pub const BIGRAM_COUNT_QUERY: &str = "BIGRAM_COUNT";
pub const MAX_UNIGRAM_COUNT_QUERY: &str = "MAX_UNIGRAM_COUNT";
pub const MAX_BIGRAM_COUNT_QUERY: &str = "MAX_BIGRAM_COUNT";

pub struct Ver4DictPolicy {
    pub buffers: Ver4DictBuffers,
    pub entry_counters: [i32; 4],
    terminal_pt_node_positions_for_iter: Vec<i32>,
    is_corrupted: std::sync::atomic::AtomicBool,
}

impl Ver4DictPolicy {
    pub fn create_on_memory(
        format_version: i32,
        locale: Vec<i32>,
        attributes: BTreeMap<Vec<i32>, Vec<i32>>,
    ) -> Option<Self> {
        let fv = get_format_version(format_version);
        if !matches!(fv, FORMAT_VERSION_403 | FORMAT_VERSION_4_ONLY_FOR_TESTING) {
            return None;
        }
        let header = DictHeader::new_for_creation(fv, locale, attributes);
        let mut buffers =
            Ver4DictBuffers::create_on_memory(header, VER4_MAX_DICT_EXTENDED_REGION_SIZE);
        if !write_empty_dynamic_trie(&mut buffers.trie_buf, 0) {
            return None;
        }
        let entry_counters = buffers.header.ngram_counts;
        Some(Self {
            buffers,
            entry_counters,
            terminal_pt_node_positions_for_iter: Vec::new(),
            is_corrupted: std::sync::atomic::AtomicBool::new(false),
        })
    }

    pub fn create_empty_dict_file(
        dir_path: &Path,
        dict_version: i32,
        locale: Vec<i32>,
        attributes: BTreeMap<Vec<i32>, Vec<i32>>,
    ) -> bool {
        TimeKeeper::set_current_time();
        let fv = get_format_version(dict_version);
        if !matches!(fv, FORMAT_VERSION_403 | FORMAT_VERSION_4_ONLY_FOR_TESTING) {
            return false;
        }
        let header = DictHeader::new_for_creation(fv, locale, attributes);
        let mut buffers =
            Ver4DictBuffers::create_on_memory(header, VER4_MAX_DICT_EXTENDED_REGION_SIZE);
        let Some(header_buf) =
            buffers
                .header
                .fill_in_and_write_to_buffer(true, &[0, 0, 0, 0], 0)
        else {
            return false;
        };
        if !write_empty_dynamic_trie(&mut buffers.trie_buf, 0) {
            return false;
        }
        buffers.flush_with_header(dir_path, &header_buf)
    }

    pub fn open(dir_path: &Path, is_updatable: bool) -> Option<Self> {
        let buffers = Ver4DictBuffers::open_from_dir(dir_path, is_updatable)?;
        let entry_counters = buffers.header.ngram_counts;
        Some(Self {
            buffers,
            entry_counters,
            terminal_pt_node_positions_for_iter: Vec::new(),
            is_corrupted: std::sync::atomic::AtomicBool::new(false),
        })
    }

    #[inline]
    pub fn header(&self) -> &DictHeader {
        &self.buffers.header
    }

    #[inline]
    pub fn is_corrupted(&self) -> bool {
        self.is_corrupted.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn mark_corrupted(&self) {
        self.is_corrupted
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    #[inline]
    pub fn root_position(&self) -> i32 {
        0
    }

    pub fn read_children_nodes(&self, pt_node_array_pos: i32) -> Vec<Ver4PtNodeParams> {
        let mut children = Vec::new();
        if pt_node_array_pos == NOT_A_DICT_POS {
            return children;
        }
        let mut reader = DynamicPtReader::new(&self.buffers.trie_buf);
        reader.init_with_array_pos(pt_node_array_pos);
        while !reader.is_end() {
            let Some(params) = reader.get_pt_node_params() else {
                break;
            };
            children.push(params.clone());
            reader.read_next_sibling(&params);
        }
        if reader.is_error {
            self.mark_corrupted();
        }
        children
    }

    pub fn get_word_id(&self, word: &[i32], force_lower_case: bool) -> i32 {
        let mut reader = DynamicPtReader::new(&self.buffers.trie_buf);
        reader.init_with_array_pos(self.root_position());
        let pt_node_pos = reader.get_terminal_pt_node_pos_of_word(word, force_lower_case);
        if reader.is_error {
            self.mark_corrupted();
        }
        if pt_node_pos == NOT_A_DICT_POS {
            return NOT_A_WORD_ID;
        }
        let Some(params) = fetch_ver4_pt_node(&self.buffers.trie_buf, pt_node_pos) else {
            return NOT_A_WORD_ID;
        };
        if params.is_deleted() {
            return NOT_A_WORD_ID;
        }
        params.terminal_id
    }

    pub fn get_code_points(&self, word_id: i32, out: &mut [i32]) -> usize {
        let pt_node_pos = self
            .buffers
            .terminal_lookup
            .get_terminal_pt_node_position(word_id);
        if pt_node_pos == NOT_A_DICT_POS {
            return 0;
        }
        let mut reader = DynamicPtReader::new(&self.buffers.trie_buf);
        reader.init_with_node_pos(pt_node_pos);
        let count = reader.get_code_points_from_terminal(out);
        if reader.is_error {
            self.mark_corrupted();
        }
        count
    }

    pub fn get_word_attributes_in_context(
        &self,
        prev_word_ids: &[i32],
        word_id: i32,
    ) -> WordAttributes {
        if word_id == NOT_A_WORD_ID {
            return WordAttributes::default();
        }
        self.buffers
            .language_model
            .get_word_attributes(prev_word_ids, word_id, false)
    }

    pub fn get_probability_of_word(&self, prev_word_ids: &[i32], word_id: i32) -> i32 {
        if word_id == NOT_A_WORD_ID || prev_word_ids.contains(&NOT_A_WORD_ID) {
            return NOT_A_PROBABILITY;
        }
        let attrs = self
            .buffers
            .language_model
            .get_word_attributes(prev_word_ids, word_id, true);
        if attrs.is_blacklisted || attrs.is_not_a_word {
            return NOT_A_PROBABILITY;
        }
        attrs.probability
    }

    pub fn get_probability(&self, word: &[i32]) -> i32 {
        let word_id = self.get_word_id(word, false);
        self.get_probability_of_word(&[], word_id)
    }

    pub fn get_ngram_probability(&self, ngram_context: &NgramContext, word: &[i32]) -> i32 {
        let word_id = self.get_word_id(word, false);
        let prev_ids = ngram_context.get_prev_word_ids(|w, lower| self.get_word_id(w, lower), false);
        self.get_probability_of_word(&prev_ids, word_id)
    }

    pub fn get_shortcuts(&self, word_id: i32) -> Vec<ShortcutProperty> {
        if word_id == NOT_A_WORD_ID {
            return Vec::new();
        }
        let pt_node_pos = self
            .buffers
            .terminal_lookup
            .get_terminal_pt_node_position(word_id);
        let Some(params) = fetch_ver4_pt_node(&self.buffers.trie_buf, pt_node_pos) else {
            return Vec::new();
        };
        if params.is_deleted() {
            return Vec::new();
        }
        self.buffers.shortcuts.get_all_shortcuts(params.terminal_id)
    }

    /// Calls `visitor(probability, word_id)` for every ngram entry matching prefixes of `prev_word_ids`.
    pub fn iterate_ngram_entries<F>(&self, prev_word_ids: &[i32], mut visitor: F)
    where
        F: FnMut(i32, i32),
    {
        if prev_word_ids.is_empty() {
            return;
        }
        for i in 1..=prev_word_ids.len() {
            let entries = self
                .buffers
                .language_model
                .get_probability_entries(&prev_word_ids[..i]);
            for (word_id, prob_entry) in entries {
                if !prob_entry.is_valid() {
                    continue;
                }
                let probability = if prob_entry.has_historical_info() {
                    if prob_entry.historical_info.count <= 1 {
                        NOT_A_PROBABILITY
                    } else {
                        0
                    }
                } else {
                    prob_entry.probability
                };
                visitor(probability, word_id);
            }
        }
    }

    pub fn add_unigram_entry(&mut self, word: &[i32], unigram_property: &UnigramProperty) -> bool {
        if !self.buffers.is_updatable {
            return false;
        }
        if self.buffers.trie_buf.tail_position() >= VER4_MIN_DICT_SIZE_TO_REFUSE_DYNAMIC_OPERATIONS
        {
            return false;
        }
        if word.len() > MAX_WORD_LENGTH {
            return false;
        }
        for sc in &unigram_property.shortcuts {
            if sc.target_code_points.len() > MAX_WORD_LENGTH {
                return false;
            }
        }

        let mut cps = [0i32; MAX_WORD_LENGTH];
        let mut len = word.len();
        cps[..len].copy_from_slice(word);
        if unigram_property.represents_beginning_of_sentence {
            len = attach_beginning_of_sentence_marker(&mut cps, len);
        }
        if len == 0 {
            return false;
        }
        let target_word = &cps[..len];

        let Some(added_new) = self.add_unigram_word_internal(target_word, unigram_property) else {
            return false;
        };
        if added_new && !unigram_property.represents_beginning_of_sentence {
            self.entry_counters[NgramType::Unigram.index()] += 1;
        }
        if !unigram_property.shortcuts.is_empty() {
            let word_id = self.get_word_id(target_word, false);
            if word_id == NOT_A_WORD_ID {
                return false;
            }
            let word_pos = self
                .buffers
                .terminal_lookup
                .get_terminal_pt_node_position(word_id);
            let Some(params) = fetch_ver4_pt_node(&self.buffers.trie_buf, word_pos) else {
                return false;
            };
            for sc in &unigram_property.shortcuts {
                if !self.buffers.shortcuts.add_new_shortcut(
                    params.terminal_id,
                    &sc.target_code_points,
                    sc.probability,
                ) {
                    return false;
                }
            }
        }
        true
    }

    fn add_unigram_word_internal(
        &mut self,
        word: &[i32],
        unigram_property: &UnigramProperty,
    ) -> Option<bool> {
        // Walk the trie to locate either an exact match, a split point, a child extension,
        // or the end of a sibling array chain.
        enum Action {
            ExactMatch(Ver4PtNodeParams),
            Split(Ver4PtNodeParams, usize, usize), // node, overlap_in_node, matched_before_node
            AddChildArray(Ver4PtNodeParams, usize), // parent_node, suffix_start
            AppendToArray(i32, usize, i32),        // parent_pos, suffix_start, last_forward_link_pos
        }

        let action = {
            let mut reader = DynamicPtReader::new(&self.buffers.trie_buf);
            reader.init_with_array_pos(self.root_position());
            let mut parent_pos = NOT_A_DICT_POS;
            let mut decided: Option<Action> = None;
            while !reader.is_end() {
                let Some(params) = reader.get_pt_node_params() else {
                    break;
                };
                let matched = reader.state.prev_total_code_point_count;
                if matched >= word.len() || params.code_points[0] != word[matched] {
                    reader.read_next_sibling(&params);
                    continue;
                }
                let mut split_idx = None;
                for j in 1..params.code_point_count {
                    let next_idx = matched + j;
                    if next_idx >= word.len() || params.code_points[j] != word[next_idx] {
                        split_idx = Some(j);
                        break;
                    }
                }
                if let Some(j) = split_idx {
                    decided = Some(Action::Split(params, j, matched));
                    break;
                }
                let total = matched + params.code_point_count;
                if word.len() == total {
                    decided = Some(Action::ExactMatch(params));
                    break;
                }
                if !params.has_children() {
                    decided = Some(Action::AddChildArray(params, total));
                    break;
                }
                parent_pos = params.head_pos;
                reader.read_child(&params);
            }
            if reader.is_error {
                return None;
            }
            match decided {
                Some(a) => a,
                None => Action::AppendToArray(
                    parent_pos,
                    reader.state.prev_total_code_point_count,
                    reader.state.pos_of_last_forward_link_field,
                ),
            }
        };

        match action {
            Action::ExactMatch(params) => {
                if params.is_terminal() && !params.is_deleted() {
                    let entry = ProbabilityEntry::from_unigram_property(unigram_property);
                    if !self
                        .buffers
                        .language_model
                        .set_probability_entry(params.terminal_id, &entry)
                    {
                        return None;
                    }
                    Some(false)
                } else {
                    let moved_pos = self.buffers.trie_buf.tail_position();
                    let mut wpos = moved_pos;
                    if !write_new_terminal_pt_node(
                        &mut self.buffers,
                        params.parent_pos,
                        params.code_points_slice(),
                        params.terminal_id,
                        params.children_pos,
                        unigram_property,
                        &mut wpos,
                    ) {
                        return None;
                    }
                    if !mark_pt_node_as_moved(
                        &mut self.buffers.trie_buf,
                        &params,
                        moved_pos as i32,
                        moved_pos as i32,
                    ) {
                        return None;
                    }
                    Some(true)
                }
            }
            Action::Split(params, overlap, matched_before) => {
                if reallocate_pt_node_and_add_new_nodes(
                    &mut self.buffers,
                    &params,
                    overlap,
                    unigram_property,
                    &word[matched_before..],
                ) {
                    Some(true)
                } else {
                    None
                }
            }
            Action::AddChildArray(parent_params, suffix_start) => {
                let new_array_pos = self.buffers.trie_buf.tail_position() as i32;
                if !update_children_position(&mut self.buffers.trie_buf, &parent_params, new_array_pos)
                {
                    return None;
                }
                if create_new_pt_node_array_with_child(
                    &mut self.buffers,
                    parent_params.head_pos,
                    &word[suffix_start..],
                    unigram_property,
                ) {
                    Some(true)
                } else {
                    None
                }
            }
            Action::AppendToArray(parent_pos, suffix_start, last_fl_pos) => {
                if last_fl_pos < 0 {
                    return None;
                }
                let new_array_pos = self.buffers.trie_buf.tail_position() as i32;
                let mut fl_pos = last_fl_pos as usize;
                if !write_forward_link_and_advance(
                    &mut self.buffers.trie_buf,
                    new_array_pos,
                    &mut fl_pos,
                ) {
                    return None;
                }
                if create_new_pt_node_array_with_child(
                    &mut self.buffers,
                    parent_pos,
                    &word[suffix_start..],
                    unigram_property,
                ) {
                    Some(true)
                } else {
                    None
                }
            }
        }
    }

    pub fn remove_unigram_entry(&mut self, word: &[i32]) -> bool {
        if !self.buffers.is_updatable {
            return false;
        }
        let word_id = self.get_word_id(word, false);
        if word_id == NOT_A_WORD_ID {
            return false;
        }
        let pt_node_pos = self
            .buffers
            .terminal_lookup
            .get_terminal_pt_node_position(word_id);
        let Some(params) = fetch_ver4_pt_node(&self.buffers.trie_buf, pt_node_pos) else {
            return false;
        };
        if !mark_pt_node_as_deleted(&mut self.buffers, &params) {
            return false;
        }
        if !self.buffers.language_model.remove_probability_entry(word_id) {
            return false;
        }
        if !params.represents_non_word_info() {
            self.entry_counters[NgramType::Unigram.index()] -= 1;
        }
        true
    }

    pub fn add_ngram_entry(&mut self, ngram_property: &NgramProperty) -> bool {
        if !self.buffers.is_updatable {
            return false;
        }
        if self.buffers.trie_buf.tail_position() >= VER4_MIN_DICT_SIZE_TO_REFUSE_DYNAMIC_OPERATIONS
        {
            return false;
        }
        let ctx = &ngram_property.ngram_context;
        if !ctx.is_valid() || ngram_property.target_code_points.len() > MAX_WORD_LENGTH {
            return false;
        }
        let mut prev_ids = ctx.get_prev_word_ids(|w, lower| self.get_word_id(w, lower), false);
        if prev_ids.is_empty() {
            return false;
        }
        for i in 0..prev_ids.len() {
            if prev_ids[i] != NOT_A_WORD_ID {
                continue;
            }
            if !ctx.is_nth_prev_word_bos(i + 1) {
                return false;
            }
            let bos_prop = UnigramProperty {
                represents_beginning_of_sentence: true,
                is_not_a_word: true,
                is_blacklisted: false,
                is_possibly_offensive: false,
                probability: MAX_PROBABILITY,
                historical_info: BbHistoricalInfo::invalid(),
                shortcuts: Vec::new(),
            };
            if !self.add_unigram_entry(ctx.nth_prev_word(1), &bos_prop) {
                return false;
            }
            prev_ids = ctx.get_prev_word_ids(|w, lower| self.get_word_id(w, lower), false);
        }
        let word_id = self.get_word_id(&ngram_property.target_code_points, false);
        if word_id == NOT_A_WORD_ID {
            return false;
        }
        let existing = self
            .buffers
            .language_model
            .get_ngram_probability_entry(&prev_ids, word_id);
        let new_entry = ProbabilityEntry::from_ngram_property(ngram_property);
        if !self
            .buffers
            .language_model
            .set_ngram_probability_entry(&prev_ids, word_id, &new_entry)
        {
            return false;
        }
        if !existing.is_valid() {
            if let Some(nt) = NgramType::from_word_count(prev_ids.len() + 1) {
                self.entry_counters[nt.index()] += 1;
            }
        }
        true
    }

    pub fn remove_ngram_entry(&mut self, ngram_context: &NgramContext, word: &[i32]) -> bool {
        if !self.buffers.is_updatable {
            return false;
        }
        if self.buffers.trie_buf.tail_position() >= VER4_MIN_DICT_SIZE_TO_REFUSE_DYNAMIC_OPERATIONS
        {
            return false;
        }
        if !ngram_context.is_valid() {
            return false;
        }
        let prev_ids =
            ngram_context.get_prev_word_ids(|w, lower| self.get_word_id(w, lower), false);
        if prev_ids.is_empty() || prev_ids.contains(&NOT_A_WORD_ID) {
            return false;
        }
        let word_id = self.get_word_id(word, false);
        if word_id == NOT_A_WORD_ID {
            return false;
        }
        if self
            .buffers
            .language_model
            .remove_ngram_probability_entry(&prev_ids, word_id)
        {
            if let Some(nt) = NgramType::from_word_count(prev_ids.len() + 1) {
                self.entry_counters[nt.index()] -= 1;
            }
            true
        } else {
            false
        }
    }

    pub fn update_entries_for_word_with_ngram_context(
        &mut self,
        ngram_context: &NgramContext,
        word: &[i32],
        is_valid_word: bool,
        historical_info: BbHistoricalInfo,
    ) -> bool {
        if !self.buffers.is_updatable {
            return false;
        }
        let mut word_id = self.get_word_id(word, false);
        if word_id == NOT_A_WORD_ID {
            let unigram_prop = UnigramProperty {
                represents_beginning_of_sentence: false,
                is_not_a_word: false,
                is_blacklisted: false,
                is_possibly_offensive: false,
                probability: NOT_A_PROBABILITY,
                historical_info: BbHistoricalInfo {
                    timestamp: historical_info.timestamp,
                    level: 0,
                    count: 0,
                },
                shortcuts: Vec::new(),
            };
            if !self.add_unigram_entry(word, &unigram_prop) {
                return false;
            }
            if !is_valid_word {
                return true;
            }
            word_id = self.get_word_id(word, false);
            if word_id == NOT_A_WORD_ID {
                return false;
            }
        }

        let mut prev_ids =
            ngram_context.get_prev_word_ids(|w, lower| self.get_word_id(w, lower), false);
        if ngram_context.is_nth_prev_word_bos(1) {
            if prev_ids.first().copied().unwrap_or(NOT_A_WORD_ID) == NOT_A_WORD_ID {
                let bos_prop = UnigramProperty {
                    represents_beginning_of_sentence: true,
                    is_not_a_word: true,
                    is_blacklisted: false,
                    is_possibly_offensive: false,
                    probability: NOT_A_PROBABILITY,
                    historical_info: BbHistoricalInfo {
                        timestamp: historical_info.timestamp,
                        level: 0,
                        count: 0,
                    },
                    shortcuts: Vec::new(),
                };
                if !self.add_unigram_entry(ngram_context.nth_prev_word(1), &bos_prop) {
                    return false;
                }
                prev_ids =
                    ngram_context.get_prev_word_ids(|w, lower| self.get_word_id(w, lower), false);
            }
            if let Some(&first_prev) = prev_ids.first() {
                if !self.buffers.language_model.update_all_entries_on_input_word(
                    &prev_ids[1..],
                    first_prev,
                    historical_info,
                    &mut self.entry_counters,
                ) {
                    return false;
                }
            }
        }
        self.buffers.language_model.update_all_entries_on_input_word(
            &prev_ids,
            word_id,
            historical_info,
            &mut self.entry_counters,
        )
    }

    pub fn needs_to_run_gc(&self, minds_block_by_gc: bool) -> bool {
        if !self.buffers.is_updatable {
            return false;
        }
        if self.buffers.is_near_size_limit() {
            return true;
        }
        let extended = self
            .buffers
            .header
            .extended_region_size
            .saturating_add(self.buffers.trie_buf.used_additional_size() as i32);
        if extended > VER4_MAX_DICT_EXTENDED_REGION_SIZE as i32 {
            return true;
        }
        if self.buffers.trie_buf.tail_position() >= VER4_MIN_DICT_SIZE_TO_REFUSE_DYNAMIC_OPERATIONS
            && self.buffers.trie_buf.used_additional_size() > 0
        {
            return true;
        }
        if self.buffers.header.is_decaying_dict {
            return needs_to_decay(
                minds_block_by_gc,
                &self.entry_counters,
                &self.buffers.header.max_ngram_counts,
                self.buffers.header.last_decayed_time,
                TimeKeeper::peek_current_time(),
            );
        }
        false
    }

    pub fn flush(&mut self, dir_path: &Path) -> bool {
        if !self.buffers.is_updatable {
            return false;
        }
        let extended = self
            .buffers
            .header
            .extended_region_size
            .saturating_add(self.buffers.trie_buf.used_additional_size() as i32);
        let Some(header_buf) = self.buffers.header.fill_in_and_write_to_buffer(
            false,
            &self.entry_counters,
            extended,
        ) else {
            self.mark_corrupted();
            return false;
        };
        if !self.buffers.flush_with_header(dir_path, &header_buf) {
            self.mark_corrupted();
            return false;
        }
        true
    }

    pub fn flush_with_gc(&mut self, dir_path: &Path) -> bool {
        if !self.buffers.is_updatable {
            return false;
        }
        let header_clone = self.buffers.header.clone();
        let mut new_buffers =
            Ver4DictBuffers::create_on_memory(header_clone.clone(), VER4_MAX_DICTIONARY_SIZE);
        let mut new_entry_counters = [0i32; 4];
        if !self.run_gc_into(&mut new_buffers, &mut new_entry_counters) {
            self.mark_corrupted();
            return false;
        }
        let Some(header_buf) =
            header_clone.fill_in_and_write_to_buffer(true, &new_entry_counters, 0)
        else {
            self.mark_corrupted();
            return false;
        };
        if !new_buffers.flush_with_header(dir_path, &header_buf) {
            self.mark_corrupted();
            return false;
        }
        true
    }

    fn run_gc_into(
        &mut self,
        dest: &mut Ver4DictBuffers,
        out_entry_counters: &mut [i32; 4],
    ) -> bool {
        // Step 1: Update & decay probability entries, then truncate if decaying dict.
        if !self
            .buffers
            .language_model
            .update_all_probability_entries_for_gc(out_entry_counters)
        {
            return false;
        }
        if self.buffers.header.is_decaying_dict {
            let cur = *out_entry_counters;
            let max_counts = self.buffers.header.max_ngram_counts;
            if !self
                .buffers
                .language_model
                .truncate_entries(&cur, &max_counts, out_entry_counters)
            {
                return false;
            }
        }

        // Step 2: Post-order DFS to mark useless PtNodes as deleted / will-become-non-terminal.
        // We collect events cleanly by walking the trie buffer snapshot via post-order traversal.
        {
            // Since mutating flags/children_pos does not change node offsets or sizes,
            // we collect nodes in post-order with their subtree-active counts.
            #[derive(Clone)]
            enum Step2Op {
                MarkWillBecomeNonTerminal(Ver4PtNodeParams),
                ClearChildren(Ver4PtNodeParams),
                MarkDeleted(Ver4PtNodeParams),
            }
            struct Step2Collector<'a> {
                lm: &'a LanguageModelDictContent,
                value_stack: Vec<i32>,
                children_value: i32,
                ops: Vec<Step2Op>,
            }
            impl<'a> PtTraversalListener for Step2Collector<'a> {
                fn on_descend(&mut self, _pos: i32) -> bool {
                    self.value_stack.push(0);
                    self.children_value = 0;
                    true
                }
                fn on_ascend(&mut self) -> bool {
                    self.children_value = self.value_stack.pop().unwrap_or(0);
                    true
                }
                fn on_visiting_pt_node(&mut self, params: &Ver4PtNodeParams) -> bool {
                    let has_valid_children = params.has_children() && self.children_value > 0;
                    self.children_value = 0;
                    let mut is_useless = !params.is_terminal();
                    if params.is_terminal() && !params.represents_non_word_info() {
                        let prob_entry = self.lm.get_probability_entry(params.terminal_id);
                        if !prob_entry.is_valid() {
                            self.ops.push(Step2Op::MarkWillBecomeNonTerminal(params.clone()));
                            is_useless = true;
                        }
                    }
                    if has_valid_children {
                        is_useless = false;
                    } else if params.is_terminal() {
                        self.ops.push(Step2Op::ClearChildren(params.clone()));
                    }
                    if is_useless {
                        self.ops.push(Step2Op::MarkDeleted(params.clone()));
                    } else if let Some(top) = self.value_stack.last_mut() {
                        *top += 1;
                    }
                    true
                }
            }
            let mut collector = Step2Collector {
                lm: &self.buffers.language_model,
                value_stack: Vec::new(),
                children_value: 0,
                ops: Vec::new(),
            };
            if !traverse_postorder(&self.buffers.trie_buf, self.root_position(), &mut collector) {
                return false;
            }
            for op in collector.ops {
                match op {
                    Step2Op::MarkWillBecomeNonTerminal(p) => {
                        if !mark_pt_node_as_will_become_non_terminal(&mut self.buffers, &p) {
                            return false;
                        }
                    }
                    Step2Op::ClearChildren(p) => {
                        if !update_children_position(&mut self.buffers.trie_buf, &p, NOT_A_DICT_POS)
                        {
                            return false;
                        }
                    }
                    Step2Op::MarkDeleted(p) => {
                        if !mark_pt_node_as_deleted(&mut self.buffers, &p) {
                            return false;
                        }
                    }
                }
            }
        }

        // Step 3: Array-level pre-order DFS to copy surviving PtNodes into `dest`.
        let mut pt_node_reloc: HashMap<i32, i32> = HashMap::new();
        let mut array_reloc: HashMap<i32, i32> = HashMap::new();
        {
            struct PlaceListener<'a> {
                dest: &'a mut Ver4DictBuffers,
                pt_node_reloc: &'a mut HashMap<i32, i32>,
                array_reloc: &'a mut HashMap<i32, i32>,
                valid_count: usize,
                array_size_field_pos: usize,
            }
            impl<'a> PtTraversalListener for PlaceListener<'a> {
                fn on_descend(&mut self, orig_array_pos: i32) -> bool {
                    self.valid_count = 0;
                    let mut wpos = self.dest.trie_buf.tail_position();
                    self.array_reloc.insert(orig_array_pos, wpos as i32);
                    self.array_size_field_pos = wpos;
                    write_pt_node_array_size_and_advance(&mut self.dest.trie_buf, 0, &mut wpos)
                }
                fn on_reading_array_tail(&mut self) -> bool {
                    let mut wpos = self.dest.trie_buf.tail_position();
                    if !write_forward_link_and_advance(
                        &mut self.dest.trie_buf,
                        NOT_A_DICT_POS,
                        &mut wpos,
                    ) {
                        return false;
                    }
                    let mut size_pos = self.array_size_field_pos;
                    write_pt_node_array_size_and_advance(
                        &mut self.dest.trie_buf,
                        self.valid_count,
                        &mut size_pos,
                    )
                }
                fn on_visiting_pt_node(&mut self, params: &Ver4PtNodeParams) -> bool {
                    if params.is_deleted() {
                        self.pt_node_reloc.insert(params.head_pos, NOT_A_DICT_POS);
                        return true;
                    }
                    let mut wpos = self.dest.trie_buf.tail_position();
                    self.pt_node_reloc.insert(params.head_pos, wpos as i32);
                    self.valid_count += 1;
                    write_pt_node_and_get_terminal_id(
                        self.dest,
                        params.parent_pos,
                        params.code_points_slice(),
                        params.is_terminal(),
                        params.will_become_non_terminal(),
                        params.terminal_id,
                        params.children_pos,
                        &mut wpos,
                    )
                    .is_some()
                }
            }
            let mut placer = PlaceListener {
                dest,
                pt_node_reloc: &mut pt_node_reloc,
                array_reloc: &mut array_reloc,
                valid_count: 0,
                array_size_field_pos: 0,
            };
            if !traverse_array_level_preorder(
                &self.buffers.trie_buf,
                self.root_position(),
                &mut placer,
            ) {
                return false;
            }
        }

        // Step 4: Compact terminal IDs and run GC on language model & shortcuts.
        let Some(tid_pairs) = dest.terminal_lookup.run_gc_terminal_ids() else {
            return false;
        };
        let tid_map: HashMap<i32, i32> = tid_pairs.iter().copied().collect();
        if !dest
            .language_model
            .run_gc(&tid_map, &self.buffers.language_model)
        {
            return false;
        }
        if !dest.shortcuts.run_gc(&tid_pairs, &self.buffers.shortcuts) {
            return false;
        }

        // Step 5: Update parent & children offsets in-place in `dest.trie_buf` during
        // array-level preorder traversal so children positions are relocated before descending.
        let root_pos = self.root_position();
        if !traverse_array_level_preorder_mut(&mut dest.trie_buf, root_pos, |trie_buf, p| {
            let new_parent = if p.parent_pos != NOT_A_DICT_POS {
                pt_node_reloc.get(&p.parent_pos).copied().unwrap_or(p.parent_pos)
            } else {
                NOT_A_DICT_POS
            };
            if p.head_pos < 0 {
                return false;
            }
            let mut wpos = (p.head_pos as usize) + NODE_FLAG_FIELD_SIZE;
            if !write_dict_offset(trie_buf, new_parent, p.head_pos, &mut wpos) {
                return false;
            }
            let new_children = if p.children_pos != NOT_A_DICT_POS {
                array_reloc.get(&p.children_pos).copied().unwrap_or(p.children_pos)
            } else {
                NOT_A_DICT_POS
            };
            update_children_position(trie_buf, p, new_children)
        }) {
            return false;
        }

        // Step 6: Update terminal IDs in `dest.trie_buf`.
        let mut nodes_for_tid_update = Vec::new();
        {
            struct CollectNodes<'a>(&'a mut Vec<Ver4PtNodeParams>);
            impl<'a> PtTraversalListener for CollectNodes<'a> {
                fn on_visiting_pt_node(&mut self, params: &Ver4PtNodeParams) -> bool {
                    if params.is_terminal() {
                        self.0.push(params.clone());
                    }
                    true
                }
            }
            let mut collector = CollectNodes(&mut nodes_for_tid_update);
            if !traverse_postorder(&dest.trie_buf, self.root_position(), &mut collector) {
                return false;
            }
        }
        for p in &nodes_for_tid_update {
            let Some(&new_tid) = tid_map.get(&p.terminal_id) else {
                return false;
            };
            if !update_terminal_id(&mut dest.trie_buf, p, new_tid) {
                return false;
            }
        }
        true
    }

    pub fn get_property(&self, query: &str) -> String {
        match query {
            UNIGRAM_COUNT_QUERY => self.entry_counters[NgramType::Unigram.index()].to_string(),
            BIGRAM_COUNT_QUERY => self.entry_counters[NgramType::Bigram.index()].to_string(),
            MAX_UNIGRAM_COUNT_QUERY => {
                let v = if self.buffers.header.is_decaying_dict {
                    get_entry_count_hard_limit(
                        self.buffers.header.max_ngram_counts[NgramType::Unigram.index()],
                    )
                } else {
                    VER4_MAX_DICTIONARY_SIZE as i32
                };
                v.to_string()
            }
            MAX_BIGRAM_COUNT_QUERY => {
                let v = if self.buffers.header.is_decaying_dict {
                    get_entry_count_hard_limit(
                        self.buffers.header.max_ngram_counts[NgramType::Bigram.index()],
                    )
                } else {
                    VER4_MAX_DICTIONARY_SIZE as i32
                };
                v.to_string()
            }
            _ => String::new(),
        }
    }

    pub fn get_word_property(&self, word: &[i32]) -> WordProperty {
        let word_id = self.get_word_id(word, false);
        if word_id == NOT_A_WORD_ID {
            return WordProperty::default();
        }
        let lm = &self.buffers.language_model;
        let mut ngrams = Vec::new();
        let mut target_buf = [0i32; MAX_WORD_LENGTH];
        for entry in lm.export_all_ngram_entries_related_to_word(word_id) {
            let target_len = self.get_code_points(entry.target_word_id, &mut target_buf);
            let mut prev_words = Vec::with_capacity(entry.prev_word_ids.len());
            let mut prev_bos = Vec::with_capacity(entry.prev_word_ids.len());
            for &prev_id in &entry.prev_word_ids {
                let mut prev_buf = [0i32; MAX_WORD_LENGTH];
                let mut prev_len = self.get_code_points(prev_id, &mut prev_buf);
                let is_bos = lm
                    .get_probability_entry(prev_id)
                    .represents_beginning_of_sentence();
                if is_bos {
                    prev_len = remove_beginning_of_sentence_marker(&mut prev_buf, prev_len);
                }
                prev_words.push(prev_buf[..prev_len].to_vec());
                prev_bos.push(is_bos);
            }
            ngrams.push(NgramProperty {
                ngram_context: NgramContext::new(prev_words, prev_bos),
                target_code_points: target_buf[..target_len].to_vec(),
                probability: entry.word_attributes.probability,
                historical_info: entry.probability_entry.historical_info,
            });
        }

        let shortcuts = self.get_shortcuts(word_id);
        let attrs = lm.get_word_attributes(&[], word_id, true);
        let prob_entry = lm.get_probability_entry(word_id);
        let unigram_property = UnigramProperty {
            represents_beginning_of_sentence: prob_entry.represents_beginning_of_sentence(),
            is_not_a_word: attrs.is_not_a_word,
            is_blacklisted: attrs.is_blacklisted,
            is_possibly_offensive: attrs.is_possibly_offensive,
            probability: attrs.probability,
            historical_info: prob_entry.historical_info,
            shortcuts,
        };
        WordProperty {
            code_points: word.to_vec(),
            unigram_property,
            ngram_properties: ngrams,
        }
    }

    pub fn get_next_word_and_next_token(
        &mut self,
        token: i32,
        out_code_points: &mut [i32],
    ) -> (i32, usize) {
        if token == 0 {
            self.terminal_pt_node_positions_for_iter.clear();
            struct TermCollector<'a>(&'a mut Vec<i32>);
            impl<'a> PtTraversalListener for TermCollector<'a> {
                fn on_visiting_pt_node(&mut self, params: &Ver4PtNodeParams) -> bool {
                    if params.is_terminal() && !params.is_deleted() {
                        self.0.push(params.head_pos);
                    }
                    true
                }
            }
            let root_pos = self.root_position();
            let mut collector = TermCollector(&mut self.terminal_pt_node_positions_for_iter);
            let _ = traverse_postorder(&self.buffers.trie_buf, root_pos, &mut collector);
        }
        let total = self.terminal_pt_node_positions_for_iter.len();
        if token < 0 || (token as usize) >= total {
            return (0, 0);
        }
        let pos = self.terminal_pt_node_positions_for_iter[token as usize];
        let Some(params) = fetch_ver4_pt_node(&self.buffers.trie_buf, pos) else {
            return (0, 0);
        };
        let count = self.get_code_points(params.terminal_id, out_code_points);
        let next_token = token + 1;
        if (next_token as usize) >= total {
            self.terminal_pt_node_positions_for_iter.clear();
            (0, count)
        } else {
            (next_token, count)
        }
    }

    pub fn is_bos_code_points(code_points: &[i32]) -> bool {
        code_points
            .first()
            .copied()
            .map(|c| c == CODE_POINT_BEGINNING_OF_SENTENCE)
            .unwrap_or(false)
    }
}

// ---------- Panic-free C ABI FFI for Phase 6 Host C++ <-> Rust Parity Tests ----------

fn c_str_to_string(ptr: *const std::os::raw::c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let cstr = unsafe { std::ffi::CStr::from_ptr(ptr) };
    cstr.to_str().ok().map(|s| s.to_string())
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_time_set_current_time() {
    TimeKeeper::set_current_time();
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_time_peek_current_time() -> i32 {
    TimeKeeper::peek_current_time()
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_time_start_test_mode(current_time: i32) {
    TimeKeeper::start_test_mode_with_force_current_time(current_time);
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_time_stop_test_mode() {
    TimeKeeper::stop_test_mode();
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_create_empty_dict_file(
    dir_path: *const std::os::raw::c_char,
    format_version: i32,
    locale: *const std::os::raw::c_char,
    is_decaying: bool,
    has_historical_info: bool,
) -> bool {
    let Some(path_str) = c_str_to_string(dir_path) else {
        return false;
    };
    let Some(locale_str) = c_str_to_string(locale) else {
        return false;
    };
    let locale_cps: Vec<i32> = locale_str.chars().map(|c| c as i32).collect();
    let mut attrs = BTreeMap::new();
    if is_decaying {
        crate::dict_reader::set_int_attribute(&mut attrs, crate::dict_reader::IS_DECAYING_DICT_KEY, 1);
    }
    if has_historical_info {
        crate::dict_reader::set_int_attribute(&mut attrs, crate::dict_reader::HAS_HISTORICAL_INFO_KEY, 1);
    }
    Ver4DictPolicy::create_empty_dict_file(Path::new(&path_str), format_version, locale_cps, attrs)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_open(
    dir_path: *const std::os::raw::c_char,
    is_updatable: bool,
) -> *mut Ver4DictPolicy {
    let Some(path_str) = c_str_to_string(dir_path) else {
        return std::ptr::null_mut();
    };
    match Ver4DictPolicy::open(Path::new(&path_str), is_updatable) {
        Some(policy) => Box::into_raw(Box::new(policy)),
        None => std::ptr::null_mut(),
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_close(dict: *mut Ver4DictPolicy) {
    if !dict.is_null() {
        unsafe {
            drop(Box::from_raw(dict));
        }
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_add_unigram(
    dict: *mut Ver4DictPolicy,
    word: *const i32,
    word_len: i32,
    probability: i32,
    shortcut_target: *const i32,
    shortcut_len: i32,
    shortcut_prob: i32,
    is_bos: bool,
    is_not_a_word: bool,
    is_possibly_offensive: bool,
    timestamp: i32,
    count: i32,
) -> bool {
    if dict.is_null() || word_len < 0 || (word_len > 0 && word.is_null()) {
        return false;
    }
    let policy = unsafe { &mut *dict };
    let word_slice = if word_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(word, word_len as usize) }
    };
    let mut shortcuts = Vec::new();
    if !shortcut_target.is_null() && shortcut_len > 0 {
        let sc_slice = unsafe { std::slice::from_raw_parts(shortcut_target, shortcut_len as usize) };
        shortcuts.push(ShortcutProperty {
            target_code_points: sc_slice.to_vec(),
            probability: shortcut_prob,
        });
    }
    let prop = UnigramProperty {
        represents_beginning_of_sentence: is_bos,
        is_not_a_word,
        is_blacklisted: false,
        is_possibly_offensive,
        probability,
        historical_info: BbHistoricalInfo {
            timestamp,
            level: 0,
            count,
        },
        shortcuts,
    };
    policy.add_unigram_entry(word_slice, &prop)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_remove_unigram(
    dict: *mut Ver4DictPolicy,
    word: *const i32,
    word_len: i32,
) -> bool {
    if dict.is_null() || word.is_null() || word_len <= 0 {
        return false;
    }
    let policy = unsafe { &mut *dict };
    let slice = unsafe { std::slice::from_raw_parts(word, word_len as usize) };
    policy.remove_unigram_entry(slice)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_add_bigram(
    dict: *mut Ver4DictPolicy,
    prev_word: *const i32,
    prev_len: i32,
    prev_is_bos: bool,
    word: *const i32,
    word_len: i32,
    probability: i32,
    timestamp: i32,
    count: i32,
) -> bool {
    if dict.is_null() || word.is_null() || word_len <= 0 || prev_len < 0 || (prev_len > 0 && prev_word.is_null()) {
        return false;
    }
    let policy = unsafe { &mut *dict };
    let prev_slice = if prev_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(prev_word, prev_len as usize) }
    };
    let word_slice = unsafe { std::slice::from_raw_parts(word, word_len as usize) };
    let prop = NgramProperty {
        ngram_context: NgramContext::single(prev_slice, prev_is_bos),
        target_code_points: word_slice.to_vec(),
        probability,
        historical_info: BbHistoricalInfo {
            timestamp,
            level: 0,
            count,
        },
    };
    policy.add_ngram_entry(&prop)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_remove_bigram(
    dict: *mut Ver4DictPolicy,
    prev_word: *const i32,
    prev_len: i32,
    prev_is_bos: bool,
    word: *const i32,
    word_len: i32,
) -> bool {
    if dict.is_null() || word.is_null() || word_len <= 0 || prev_len < 0 || (prev_len > 0 && prev_word.is_null()) {
        return false;
    }
    let policy = unsafe { &mut *dict };
    let prev_slice = if prev_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(prev_word, prev_len as usize) }
    };
    let word_slice = unsafe { std::slice::from_raw_parts(word, word_len as usize) };
    policy.remove_ngram_entry(&NgramContext::single(prev_slice, prev_is_bos), word_slice)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_get_probability(
    dict: *const Ver4DictPolicy,
    word: *const i32,
    word_len: i32,
) -> i32 {
    if dict.is_null() || word.is_null() || word_len <= 0 {
        return NOT_A_PROBABILITY;
    }
    let policy = unsafe { &*dict };
    let slice = unsafe { std::slice::from_raw_parts(word, word_len as usize) };
    policy.get_probability(slice)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_get_bigram_probability(
    dict: *const Ver4DictPolicy,
    prev_word: *const i32,
    prev_len: i32,
    prev_is_bos: bool,
    word: *const i32,
    word_len: i32,
) -> i32 {
    if dict.is_null() || word.is_null() || word_len <= 0 || prev_len < 0 || (prev_len > 0 && prev_word.is_null()) {
        return NOT_A_PROBABILITY;
    }
    let policy = unsafe { &*dict };
    let prev_slice = if prev_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(prev_word, prev_len as usize) }
    };
    let word_slice = unsafe { std::slice::from_raw_parts(word, word_len as usize) };
    policy.get_ngram_probability(&NgramContext::single(prev_slice, prev_is_bos), word_slice)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_flush(
    dict: *mut Ver4DictPolicy,
    dir_path: *const std::os::raw::c_char,
) -> bool {
    if dict.is_null() {
        return false;
    }
    let Some(path_str) = c_str_to_string(dir_path) else {
        return false;
    };
    let policy = unsafe { &mut *dict };
    policy.flush(Path::new(&path_str))
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_flush_with_gc(
    dict: *mut Ver4DictPolicy,
    dir_path: *const std::os::raw::c_char,
) -> bool {
    if dict.is_null() {
        return false;
    }
    let Some(path_str) = c_str_to_string(dir_path) else {
        return false;
    };
    let policy = unsafe { &mut *dict };
    policy.flush_with_gc(Path::new(&path_str))
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_needs_to_run_gc(
    dict: *const Ver4DictPolicy,
    minds_block_by_gc: bool,
) -> bool {
    if dict.is_null() {
        return false;
    }
    let policy = unsafe { &*dict };
    policy.needs_to_run_gc(minds_block_by_gc)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_ver4_is_corrupted(dict: *const Ver4DictPolicy) -> bool {
    if dict.is_null() {
        return false;
    }
    let policy = unsafe { &*dict };
    policy.is_corrupted()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dict_reader::{set_int_attribute, HAS_HISTORICAL_INFO_KEY, IS_DECAYING_DICT_KEY};

    fn cps(s: &str) -> Vec<i32> {
        s.chars().map(|c| c as i32).collect()
    }

    fn cps_to_string(s: &[i32]) -> String {
        s.iter()
            .filter_map(|&c| u32::try_from(c).ok().and_then(char::from_u32))
            .collect()
    }

    fn temp_dict_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("bb_ver4_test_{}_{}", name, std::process::id()));
        let _ = remove_dir_and_files(&dir);
        dir
    }

    #[test]
    fn ver4_lifecycle_unigrams_ngrams_shortcuts_flush_reopen_and_gc() {
        let _guard = crate::os_utils::TEST_TIME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        TimeKeeper::start_test_mode_with_force_current_time(1_700_000_000);
        let dir = temp_dict_dir("lifecycle");

        assert!(Ver4DictPolicy::create_empty_dict_file(
            &dir,
            FORMAT_VERSION_403,
            cps("en_US"),
            BTreeMap::new(),
        ));

        let mut dict = Ver4DictPolicy::open(&dir, true).unwrap();
        assert_eq!(dict.header().format_version, FORMAT_VERSION_403);
        assert!(!dict.is_corrupted());

        let words = [
            ("apple", 120),
            ("application", 110),
            ("app", 150),
            ("banana", 90),
            ("band", 80),
            ("bandana", 70),
        ];
        for &(w, prob) in &words {
            let prop = UnigramProperty {
                probability: prob,
                ..Default::default()
            };
            assert!(dict.add_unigram_entry(&cps(w), &prop));
        }

        // Shortcut on "app" -> "application"
        let sc_prop = UnigramProperty {
            probability: 155,
            shortcuts: vec![ShortcutProperty {
                target_code_points: cps("application"),
                probability: 15,
            }],
            ..Default::default()
        };
        assert!(dict.add_unigram_entry(&cps("app"), &sc_prop));

        // Bigram "apple" -> "banana" and trigram ("app", "apple") -> "band"
        assert!(dict.add_ngram_entry(&NgramProperty {
            ngram_context: NgramContext::single(&cps("apple"), false),
            target_code_points: cps("banana"),
            probability: 180,
            historical_info: BbHistoricalInfo::invalid(),
        }));
        assert!(dict.add_ngram_entry(&NgramProperty {
            ngram_context: NgramContext::new(vec![cps("apple"), cps("app")], vec![false, false]),
            target_code_points: cps("band"),
            probability: 200,
            historical_info: BbHistoricalInfo::invalid(),
        }));

        // Remove "bandana"
        assert!(dict.remove_unigram_entry(&cps("bandana")));
        assert_eq!(dict.get_probability(&cps("bandana")), NOT_A_PROBABILITY);
        assert_eq!(dict.get_probability(&cps("app")), 155);
        assert_eq!(dict.get_probability(&cps("apple")), 120);
        assert_eq!(
            dict.get_ngram_probability(&NgramContext::single(&cps("apple"), false), &cps("banana")),
            180
        );
        assert_eq!(
            dict.get_ngram_probability(
                &NgramContext::new(vec![cps("apple"), cps("app")], vec![false, false]),
                &cps("band")
            ),
            200
        );
        assert_eq!(dict.get_property(UNIGRAM_COUNT_QUERY), "5");
        assert_eq!(dict.get_property(BIGRAM_COUNT_QUERY), "1");

        // Flush, reopen, verify all entries survived
        assert!(dict.flush(&dir));
        drop(dict);

        let mut reopened = Ver4DictPolicy::open(&dir, true).unwrap();
        assert_eq!(reopened.get_probability(&cps("app")), 155);
        assert_eq!(reopened.get_probability(&cps("apple")), 120);
        assert_eq!(reopened.get_probability(&cps("application")), 110);
        assert_eq!(reopened.get_probability(&cps("banana")), 90);
        assert_eq!(reopened.get_probability(&cps("band")), 80);
        assert_eq!(reopened.get_probability(&cps("bandana")), NOT_A_PROBABILITY);
        let wp = reopened.get_word_property(&cps("app"));
        assert_eq!(wp.unigram_property.probability, 155);
        assert_eq!(wp.unigram_property.shortcuts.len(), 1);
        assert_eq!(
            cps_to_string(&wp.unigram_property.shortcuts[0].target_code_points),
            "application"
        );
        assert_eq!(wp.unigram_property.shortcuts[0].probability, 15);

        // Iterate all words via get_next_word_and_next_token
        let mut iterated = Vec::new();
        let mut token = 0;
        let mut buf = [0i32; MAX_WORD_LENGTH];
        loop {
            let (next, len) = reopened.get_next_word_and_next_token(token, &mut buf);
            if len > 0 {
                iterated.push(cps_to_string(&buf[..len]));
            }
            token = next;
            if token == 0 {
                break;
            }
        }
        iterated.sort();
        assert_eq!(
            iterated,
            vec!["app", "apple", "application", "banana", "band"]
        );

        // Flush with GC, reopen, verify compaction kept everything valid
        assert!(reopened.flush_with_gc(&dir));
        drop(reopened);

        let after_gc = Ver4DictPolicy::open(&dir, true).unwrap();
        assert!(!after_gc.is_corrupted());
        assert_eq!(after_gc.get_probability(&cps("app")), 155);
        assert_eq!(after_gc.get_probability(&cps("apple")), 120);
        assert_eq!(after_gc.get_probability(&cps("bandana")), NOT_A_PROBABILITY);
        assert_eq!(
            after_gc.get_ngram_probability(
                &NgramContext::single(&cps("apple"), false),
                &cps("banana")
            ),
            180
        );
        let scs = after_gc.get_shortcuts(after_gc.get_word_id(&cps("app"), false));
        assert_eq!(scs.len(), 1);
        assert_eq!(cps_to_string(&scs[0].target_code_points), "application");

        let _ = remove_dir_and_files(&dir);
    }

    #[test]
    fn ver4_decaying_dict_personalization_and_gc_expiration() {
        let _guard = crate::os_utils::TEST_TIME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let t0 = 1_700_000_000;
        TimeKeeper::start_test_mode_with_force_current_time(t0);
        let dir = temp_dict_dir("decaying");

        let mut attrs = BTreeMap::new();
        set_int_attribute(&mut attrs, IS_DECAYING_DICT_KEY, 1);
        set_int_attribute(&mut attrs, HAS_HISTORICAL_INFO_KEY, 1);
        assert!(Ver4DictPolicy::create_empty_dict_file(
            &dir,
            FORMAT_VERSION_403,
            cps("id"),
            attrs,
        ));

        let mut dict = Ver4DictPolicy::open(&dir, true).unwrap();
        assert!(dict.header().is_decaying_dict);
        assert!(dict.header().has_historical_info_of_words);

        // Insert "terima" then "kasih" with bigram context at t0
        let hi0 = BbHistoricalInfo {
            timestamp: t0,
            level: 0,
            count: 3,
        };
        assert!(dict.update_entries_for_word_with_ngram_context(
            &NgramContext::empty(),
            &cps("terima"),
            true,
            hi0,
        ));
        assert!(dict.update_entries_for_word_with_ngram_context(
            &NgramContext::single(&cps("terima"), false),
            &cps("kasih"),
            true,
            hi0,
        ));
        assert!(dict.get_probability(&cps("terima")) > 0);
        assert!(
            dict.get_ngram_probability(&NgramContext::single(&cps("terima"), false), &cps("kasih"))
                > 0
        );

        // Advance time by 350 days (> 300-day GC discard threshold) and add a fresh word "halo"
        let t1 = t0 + 350 * 24 * 60 * 60;
        TimeKeeper::start_test_mode_with_force_current_time(t1);
        assert!(dict.needs_to_run_gc(false));
        let hi1 = BbHistoricalInfo {
            timestamp: t1,
            level: 0,
            count: 2,
        };
        assert!(dict.update_entries_for_word_with_ngram_context(
            &NgramContext::empty(),
            &cps("halo"),
            true,
            hi1,
        ));
        assert!(dict.flush_with_gc(&dir));
        drop(dict);

        let after_gc = Ver4DictPolicy::open(&dir, true).unwrap();
        assert_eq!(after_gc.get_probability(&cps("terima")), NOT_A_PROBABILITY);
        assert_eq!(after_gc.get_probability(&cps("kasih")), NOT_A_PROBABILITY);
        assert!(after_gc.get_probability(&cps("halo")) > 0);

        let _ = remove_dir_and_files(&dir);
    }
}
