// SPDX-License-Identifier: GPL-3.0-only
//! Backward-compatibility reader for legacy Version 402 (`v402`) binary dictionaries.
//!
//! Migrated from `dictionary/structure/backward/v402/**` so existing user dictionaries on
//! older devices open cleanly and migrate to `v403` without data loss.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::char_utils::{is_in_unicode_space, to_lower_case};
use crate::defines::{
    CODE_POINT_BEGINNING_OF_SENTENCE, MAX_PROBABILITY, MAX_WORD_LENGTH, NOT_A_DICT_POS,
    NOT_A_PROBABILITY, NOT_A_WORD_ID,
};
use crate::dict_reader::{
    pt_is_not_a_word, pt_is_possibly_offensive, pt_is_terminal, read_pt_chars_and_advance,
    read_pt_node_array_size_and_advance, read_v4_parent_pt_node_pos, DictHeader,
    DICT_OFFSET_INVALID, DICT_OFFSET_ZERO_OFFSET,
};
use crate::dict_utils::{
    detect_format_version, read_sint24_and_advance, read_uint32, ExtendableBuffer, SparseTable,
    TerminalPositionLookupTable, DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE, FORMAT_VERSION_402,
    V4_NOT_A_TERMINAL_ID,
};
use crate::forgetting_curve::{
    decode_probability as fc_decode_probability, get_entry_count_hard_limit, BbHistoricalInfo,
};
use crate::os_utils::{dict_basename, MmappedBuffer, TimeKeeper};
use crate::probability_utils::backoff as v2_backoff;
use crate::ver4_dict::{
    dyn_is_deleted, dyn_is_moved, NgramContext, NgramProperty, NgramType, ShortcutDictContent,
    ShortcutProperty, UnigramProperty, WordAttributes, WordProperty, BIGRAM_COUNT_QUERY,
    MAX_BIGRAM_COUNT_QUERY, MAX_UNIGRAM_COUNT_QUERY, UNIGRAM_COUNT_QUERY,
    VER4_MAX_DICTIONARY_SIZE, VER4_TERMINAL_ID_FIELD_SIZE,
};

// ---------- v402 Constants ----------

pub const V402_HEADER_EXT: &str = ".header";
pub const V402_TRIE_EXT: &str = ".trie";
pub const V402_FREQ_EXT: &str = ".freq";
pub const V402_TAT_EXT: &str = ".tat";
pub const V402_BIGRAM_CONTENT_EXT: &str = ".bigram_freq";
pub const V402_BIGRAM_LOOKUP_EXT: &str = ".bigram_lookup";
pub const V402_BIGRAM_ADDRESS_EXT: &str = ".bigram_index_freq";
pub const V402_SHORTCUT_CONTENT_EXT: &str = ".shortcut_shortcut";
pub const V402_SHORTCUT_LOOKUP_EXT: &str = ".shortcut_lookup";
pub const V402_SHORTCUT_ADDRESS_EXT: &str = ".shortcut_index_shortcut";

const V402_PROB_FLAGS_SIZE: usize = 1;
const V402_PROB_SIZE: usize = 1;
const V402_TIMESTAMP_SIZE: usize = 4;
const V402_LEVEL_SIZE: usize = 1;
const V402_COUNT_SIZE: usize = 1;

const V402_BIGRAM_BLOCK_SIZE: usize = 16;
const V402_BIGRAM_DATA_SIZE: usize = 4;
const V402_BIGRAM_FLAGS_SIZE: usize = 1;
const V402_BIGRAM_HAS_NEXT_MASK: u32 = 0x80;
const V402_BIGRAM_TARGET_TID_SIZE: usize = 3;
const V402_INVALID_BIGRAM_TARGET_TID: u32 = (1 << (V402_BIGRAM_TARGET_TID_SIZE * 8)) - 1;

const MAX_MOVED_HOPS: usize = 1024;
const MAX_CHILD_LOOP: i32 = 100_000;

#[derive(Debug, Clone, Copy)]
pub struct V402ProbEntry {
    pub flags: u8,
    pub probability: i32,
    pub historical_info: BbHistoricalInfo,
}

impl V402ProbEntry {
    fn invalid() -> Self {
        Self {
            flags: 0,
            probability: NOT_A_PROBABILITY,
            historical_info: BbHistoricalInfo::invalid(),
        }
    }
}

pub struct V402ProbabilityDictContent {
    buf: ExtendableBuffer,
    size: usize,
    has_historical_info: bool,
}

impl V402ProbabilityDictContent {
    fn from_bytes(data: Vec<u8>, has_historical_info: bool) -> Self {
        let entry_size = Self::entry_size_for(has_historical_info);
        let size = if entry_size > 0 {
            data.len() / entry_size
        } else {
            0
        };
        Self {
            buf: ExtendableBuffer::from_original(data, DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE),
            size,
            has_historical_info,
        }
    }

    #[inline]
    fn entry_size_for(has_historical_info: bool) -> usize {
        if has_historical_info {
            V402_PROB_FLAGS_SIZE
                + V402_PROB_SIZE
                + V402_TIMESTAMP_SIZE
                + V402_LEVEL_SIZE
                + V402_COUNT_SIZE
        } else {
            V402_PROB_FLAGS_SIZE + V402_PROB_SIZE
        }
    }

    pub fn get_entry(&self, terminal_id: i32) -> V402ProbEntry {
        if terminal_id < 0 || (terminal_id as usize) >= self.size {
            return V402ProbEntry::invalid();
        }
        let mut pos = (terminal_id as usize) * Self::entry_size_for(self.has_historical_info);
        let Some(flags) = self.buf.read_uint_and_advance(V402_PROB_FLAGS_SIZE, &mut pos) else {
            return V402ProbEntry::invalid();
        };
        let Some(prob) = self.buf.read_uint_and_advance(V402_PROB_SIZE, &mut pos) else {
            return V402ProbEntry::invalid();
        };
        if self.has_historical_info {
            let Some(timestamp) = self.buf.read_uint_and_advance(V402_TIMESTAMP_SIZE, &mut pos) else {
                return V402ProbEntry::invalid();
            };
            let Some(level) = self.buf.read_uint_and_advance(V402_LEVEL_SIZE, &mut pos) else {
                return V402ProbEntry::invalid();
            };
            let Some(count) = self.buf.read_uint_and_advance(V402_COUNT_SIZE, &mut pos) else {
                return V402ProbEntry::invalid();
            };
            // Matches upstream v402 migration hack: count + level
            let hi = BbHistoricalInfo {
                timestamp: timestamp as i32,
                level: level as i32,
                count: (count as i32).saturating_add(level as i32),
            };
            V402ProbEntry {
                flags: flags as u8,
                probability: prob as i32,
                historical_info: hi,
            }
        } else {
            V402ProbEntry {
                flags: flags as u8,
                probability: prob as i32,
                historical_info: BbHistoricalInfo::invalid(),
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct V402BigramEntry {
    pub has_next: bool,
    pub probability: i32,
    pub historical_info: BbHistoricalInfo,
    pub target_terminal_id: i32,
}

pub struct V402BigramDictContent {
    address_table: SparseTable,
    content_buf: ExtendableBuffer,
    has_historical_info: bool,
}

impl V402BigramDictContent {
    fn from_buffers(
        lookup_bytes: Vec<u8>,
        addr_bytes: Vec<u8>,
        content_bytes: Vec<u8>,
        has_historical_info: bool,
    ) -> Self {
        Self {
            address_table: SparseTable::new(
                ExtendableBuffer::from_original(lookup_bytes, DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE),
                ExtendableBuffer::from_original(addr_bytes, DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE),
                V402_BIGRAM_BLOCK_SIZE,
                V402_BIGRAM_DATA_SIZE,
            ),
            content_buf: ExtendableBuffer::from_original(
                content_bytes,
                DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE,
            ),
            has_historical_info,
        }
    }

    #[inline]
    fn entry_size(&self) -> usize {
        if self.has_historical_info {
            V402_BIGRAM_FLAGS_SIZE
                + V402_TIMESTAMP_SIZE
                + V402_LEVEL_SIZE
                + V402_COUNT_SIZE
                + V402_BIGRAM_TARGET_TID_SIZE
        } else {
            V402_BIGRAM_FLAGS_SIZE + V402_PROB_SIZE + V402_BIGRAM_TARGET_TID_SIZE
        }
    }

    pub fn get_list_head_pos(&self, terminal_id: i32) -> i32 {
        if !self.address_table.contains(terminal_id) {
            return NOT_A_DICT_POS;
        }
        self.address_table.get(terminal_id) as i32
    }

    pub fn read_entry_and_advance(&self, pos: &mut usize) -> Option<V402BigramEntry> {
        let end = pos.checked_add(self.entry_size())?;
        if end > self.content_buf.tail_position() {
            return None;
        }
        let flags = self
            .content_buf
            .read_uint_and_advance(V402_BIGRAM_FLAGS_SIZE, pos)?;
        let has_next = (flags & V402_BIGRAM_HAS_NEXT_MASK) != 0;
        let (probability, historical_info) = if self.has_historical_info {
            let timestamp = self
                .content_buf
                .read_uint_and_advance(V402_TIMESTAMP_SIZE, pos)? as i32;
            let level = self
                .content_buf
                .read_uint_and_advance(V402_LEVEL_SIZE, pos)? as i32;
            let count = self
                .content_buf
                .read_uint_and_advance(V402_COUNT_SIZE, pos)? as i32;
            (
                NOT_A_PROBABILITY,
                BbHistoricalInfo {
                    timestamp,
                    level,
                    count: count.saturating_add(level),
                },
            )
        } else {
            let p = self.content_buf.read_uint_and_advance(V402_PROB_SIZE, pos)? as i32;
            (p, BbHistoricalInfo::invalid())
        };
        let enc_tid = self
            .content_buf
            .read_uint_and_advance(V402_BIGRAM_TARGET_TID_SIZE, pos)?;
        let target_terminal_id = if enc_tid == V402_INVALID_BIGRAM_TARGET_TID {
            V4_NOT_A_TERMINAL_ID
        } else {
            enc_tid as i32
        };
        Some(V402BigramEntry {
            has_next,
            probability,
            historical_info,
            target_terminal_id,
        })
    }
}

#[derive(Debug, Clone)]
pub struct V402PtNode {
    pub head_pos: i32,
    pub flags: u8,
    pub parent_pos: i32,
    pub code_points: [i32; MAX_WORD_LENGTH],
    pub code_point_count: usize,
    pub terminal_id: i32,
    pub probability: i32,
    pub children_pos: i32,
    pub sibling_pos: i32,
}

impl V402PtNode {
    #[inline]
    pub fn is_valid(&self) -> bool {
        self.code_point_count > 0
    }

    #[inline]
    pub fn is_deleted(&self) -> bool {
        dyn_is_deleted(self.flags)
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
    pub fn has_children(&self) -> bool {
        self.children_pos != NOT_A_DICT_POS
    }

    #[inline]
    pub fn represents_non_word_info(&self) -> bool {
        self.code_point_count > 0
            && !is_in_unicode_space(self.code_points[0])
            && self.is_not_a_word()
    }

    #[inline]
    pub fn represents_beginning_of_sentence(&self) -> bool {
        self.code_point_count > 0
            && self.code_points[0] == CODE_POINT_BEGINNING_OF_SENTENCE
            && self.is_not_a_word()
    }

    #[inline]
    pub fn code_points_slice(&self) -> &[i32] {
        &self.code_points[..self.code_point_count]
    }
}

/// Legacy v402 dictionary policy supporting full reading, suggestion traversal,
/// next-word prediction, word iteration, and migration to v403.
pub struct V402DictPolicy {
    pub header: DictHeader,
    pub trie_buf: ExtendableBuffer,
    pub terminal_lookup: TerminalPositionLookupTable,
    pub probability_content: V402ProbabilityDictContent,
    pub bigram_content: V402BigramDictContent,
    pub shortcuts: ShortcutDictContent,
    pub entry_counters: [i32; 4],
    terminal_positions_for_iter: Vec<i32>,
    is_corrupted: AtomicBool,
}

fn read_file_bytes_opt(dir: &Path, name: &str, ext: &str) -> Option<Vec<u8>> {
    let p = dir.join(format!("{name}{ext}"));
    MmappedBuffer::open_file(&p).map(|m| m.as_slice().to_vec())
}

impl V402DictPolicy {
    pub fn open(dir_path: &Path) -> Option<Self> {
        let name = dict_basename(dir_path)?;
        let header_bytes = read_file_bytes_opt(dir_path, &name, V402_HEADER_EXT)?;
        if detect_format_version(&header_bytes) != FORMAT_VERSION_402 {
            return None;
        }
        let header = DictHeader::parse(&header_bytes)?;
        if !header.is_valid() {
            return None;
        }
        let trie_bytes = read_file_bytes_opt(dir_path, &name, V402_TRIE_EXT)?;
        let tat_bytes = read_file_bytes_opt(dir_path, &name, V402_TAT_EXT)?;
        let freq_bytes = read_file_bytes_opt(dir_path, &name, V402_FREQ_EXT)?;
        let bg_lookup = read_file_bytes_opt(dir_path, &name, V402_BIGRAM_LOOKUP_EXT)?;
        let bg_addr = read_file_bytes_opt(dir_path, &name, V402_BIGRAM_ADDRESS_EXT)?;
        let bg_content = read_file_bytes_opt(dir_path, &name, V402_BIGRAM_CONTENT_EXT)?;
        let sc_lookup = read_file_bytes_opt(dir_path, &name, V402_SHORTCUT_LOOKUP_EXT)?;
        let sc_addr = read_file_bytes_opt(dir_path, &name, V402_SHORTCUT_ADDRESS_EXT)?;
        let sc_content = read_file_bytes_opt(dir_path, &name, V402_SHORTCUT_CONTENT_EXT)?;

        let has_hi = header.has_historical_info_of_words;
        let entry_counters = header.ngram_counts;
        Some(Self {
            header,
            trie_buf: ExtendableBuffer::from_original(
                trie_bytes,
                DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE,
            ),
            terminal_lookup: TerminalPositionLookupTable::from_bytes(tat_bytes),
            probability_content: V402ProbabilityDictContent::from_bytes(freq_bytes, has_hi),
            bigram_content: V402BigramDictContent::from_buffers(
                bg_lookup, bg_addr, bg_content, has_hi,
            ),
            shortcuts: ShortcutDictContent::from_buffers(sc_lookup, sc_addr, sc_content),
            entry_counters,
            terminal_positions_for_iter: Vec::new(),
            is_corrupted: AtomicBool::new(false),
        })
    }

    #[inline]
    pub fn is_corrupted(&self) -> bool {
        self.is_corrupted.load(Ordering::Relaxed)
    }

    fn mark_corrupted(&self) {
        self.is_corrupted.store(true, Ordering::Relaxed);
    }

    fn decode_prob_from_entry(&self, entry: &V402ProbEntry) -> i32 {
        if entry.historical_info.is_valid() {
            fc_decode_probability(
                entry.historical_info,
                self.header.forgetting_curve_probability_values_table_id,
                TimeKeeper::peek_current_time(),
            )
        } else {
            entry.probability
        }
    }

    pub fn fetch_node(&self, pt_node_pos: i32) -> Option<V402PtNode> {
        self.fetch_node_inner(pt_node_pos, NOT_A_DICT_POS, 0)
    }

    fn fetch_node_inner(
        &self,
        pt_node_pos: i32,
        sibling_node_pos: i32,
        depth: usize,
    ) -> Option<V402PtNode> {
        if depth >= MAX_MOVED_HOPS || pt_node_pos < 0 || (pt_node_pos as usize) >= self.trie_buf.tail_position() {
            return None;
        }
        let (slice, mut rel_pos, base_offset) = self.trie_buf.slice_for_pos(pt_node_pos as usize)?;
        let head_pos = pt_node_pos;
        if rel_pos >= slice.len() {
            return None;
        }
        let flags = slice[rel_pos];
        rel_pos += 1;

        let parent_offset = read_sint24_and_advance(slice, &mut rel_pos)?;
        let parent_pos = read_v4_parent_pt_node_pos(parent_offset, head_pos);

        let mut code_points = [0i32; MAX_WORD_LENGTH];
        let code_point_count = read_pt_chars_and_advance(
            slice,
            flags,
            self.header.code_point_table.as_deref(),
            &mut code_points,
            &mut rel_pos,
        );

        let mut terminal_id = V4_NOT_A_TERMINAL_ID;
        let mut probability = NOT_A_PROBABILITY;
        if pt_is_terminal(flags) {
            terminal_id = read_uint32(slice, rel_pos)? as i32;
            rel_pos += VER4_TERMINAL_ID_FIELD_SIZE;
            let entry = self.probability_content.get_entry(terminal_id);
            probability = self.decode_prob_from_entry(&entry);
        }

        let children_field_pos = (rel_pos + base_offset) as i32;
        let children_offset = read_sint24_and_advance(slice, &mut rel_pos)?;
        let children_pos = if children_offset == DICT_OFFSET_INVALID {
            NOT_A_DICT_POS
        } else if children_offset == DICT_OFFSET_ZERO_OFFSET {
            children_field_pos
        } else {
            children_field_pos.saturating_add(children_offset)
        };

        let tail_pos = (rel_pos + base_offset) as i32;
        let new_sibling_pos = if sibling_node_pos == NOT_A_DICT_POS {
            tail_pos
        } else {
            sibling_node_pos
        };

        if dyn_is_moved(flags) {
            self.fetch_node_inner(parent_pos, new_sibling_pos, depth + 1)
        } else {
            Some(V402PtNode {
                head_pos,
                flags,
                parent_pos,
                code_points,
                code_point_count,
                terminal_id,
                probability,
                children_pos,
                sibling_pos: new_sibling_pos,
            })
        }
    }

    fn read_array_info(&self, array_pos: i32) -> Option<(usize, i32)> {
        if array_pos < 0 || (array_pos as usize) >= self.trie_buf.tail_position() {
            return None;
        }
        let (slice, mut rel_pos, base_offset) = self.trie_buf.slice_for_pos(array_pos as usize)?;
        let count = read_pt_node_array_size_and_advance(slice, &mut rel_pos)?;
        Some((count, (rel_pos + base_offset) as i32))
    }

    fn read_forward_link(&self, pos: i32) -> Option<i32> {
        if pos < 0 || (pos as usize) >= self.trie_buf.tail_position() {
            return None;
        }
        let (slice, mut rel_pos, _) = self.trie_buf.slice_for_pos(pos as usize)?;
        let offset = read_sint24_and_advance(slice, &mut rel_pos)?;
        if offset != DICT_OFFSET_INVALID {
            Some(pos.saturating_add(offset))
        } else {
            Some(NOT_A_DICT_POS)
        }
    }

    pub fn read_children_nodes(&self, array_pos: i32) -> Vec<V402PtNode> {
        let mut out = Vec::new();
        if array_pos == NOT_A_DICT_POS {
            return out;
        }
        let mut cur_array = array_pos;
        let mut total_nodes = 0i32;
        let mut arrays = 0i32;
        while cur_array != NOT_A_DICT_POS {
            let Some((count, mut node_pos)) = self.read_array_info(cur_array) else {
                self.mark_corrupted();
                break;
            };
            total_nodes = total_nodes.saturating_add(count as i32);
            arrays = arrays.saturating_add(1);
            if total_nodes > MAX_CHILD_LOOP || arrays > MAX_CHILD_LOOP {
                self.mark_corrupted();
                break;
            }
            for _ in 0..count {
                let Some(node) = self.fetch_node(node_pos) else {
                    self.mark_corrupted();
                    return out;
                };
                if !node.is_valid() {
                    return out;
                }
                node_pos = node.sibling_pos;
                out.push(node);
            }
            match self.read_forward_link(node_pos) {
                Some(next) => cur_array = next,
                None => {
                    self.mark_corrupted();
                    break;
                }
            }
        }
        out
    }

    pub fn get_word_id(&self, word: &[i32], force_lower_case: bool) -> i32 {
        if word.is_empty() || word.len() > MAX_WORD_LENGTH {
            return NOT_A_WORD_ID;
        }
        let mut search = [0i32; MAX_WORD_LENGTH];
        for (i, &cp) in word.iter().enumerate() {
            search[i] = if force_lower_case {
                to_lower_case(cp)
            } else {
                cp
            };
        }
        let mut array_pos = 0i32;
        let mut matched = 0usize;
        while array_pos != NOT_A_DICT_POS {
            let children = self.read_children_nodes(array_pos);
            let mut found_child: Option<V402PtNode> = None;
            for node in children {
                let total = matched + node.code_point_count;
                let cp0 = if force_lower_case {
                    to_lower_case(node.code_points[0])
                } else {
                    node.code_points[0]
                };
                if total <= word.len() && cp0 == search[matched] {
                    found_child = Some(node);
                    break;
                }
            }
            let Some(node) = found_child else {
                return NOT_A_WORD_ID;
            };
            for j in 1..node.code_point_count {
                let cpj = if force_lower_case {
                    to_lower_case(node.code_points[j])
                } else {
                    node.code_points[j]
                };
                if cpj != search[matched + j] {
                    return NOT_A_WORD_ID;
                }
            }
            matched += node.code_point_count;
            if matched == word.len() {
                if !node.is_terminal() {
                    return NOT_A_WORD_ID;
                }
                return node.head_pos;
            }
            array_pos = node.children_pos;
        }
        NOT_A_WORD_ID
    }

    pub fn get_code_points(&self, word_id: i32, out: &mut [i32]) -> usize {
        if word_id == NOT_A_WORD_ID {
            return 0;
        }
        let Some(term) = self.fetch_node(word_id) else {
            return 0;
        };
        if !term.is_terminal() || term.is_deleted() {
            return 0;
        }
        let max_len = out.len().min(MAX_WORD_LENGTH);
        let mut reverse = [0i32; MAX_WORD_LENGTH];
        let mut total = 0usize;
        let mut cur_pos = word_id;
        let mut guard = 0usize;
        while cur_pos != NOT_A_DICT_POS && guard <= MAX_WORD_LENGTH {
            guard += 1;
            let Some(node) = self.fetch_node(cur_pos) else {
                self.mark_corrupted();
                return 0;
            };
            if total + node.code_point_count > max_len {
                return 0;
            }
            for j in 0..node.code_point_count {
                reverse[total + j] = node.code_points[node.code_point_count - 1 - j];
            }
            total += node.code_point_count;
            cur_pos = node.parent_pos;
        }
        if cur_pos != NOT_A_DICT_POS {
            return 0;
        }
        for i in 0..total {
            out[i] = reverse[total - 1 - i];
        }
        total
    }

    fn get_bigram_conditional_prob(
        &self,
        prev_unigram_prob: i32,
        prev_is_bos: bool,
        bigram_prob: i32,
    ) -> i32 {
        if self.header.has_historical_info_of_words {
            if prev_is_bos {
                bigram_prob
            } else {
                (MAX_PROBABILITY - prev_unigram_prob + bigram_prob).min(MAX_PROBABILITY)
            }
        } else {
            bigram_prob
        }
    }

    pub fn combine_v402_prob(unigram_prob: i32, bigram_prob: i32) -> i32 {
        if unigram_prob == NOT_A_PROBABILITY {
            return NOT_A_PROBABILITY;
        }
        if bigram_prob == NOT_A_PROBABILITY {
            return v2_backoff(unigram_prob);
        }
        bigram_prob
    }

    pub fn get_probability_of_word(&self, prev_word_ids: &[i32], word_id: i32) -> i32 {
        if word_id == NOT_A_WORD_ID {
            return NOT_A_PROBABILITY;
        }
        let Some(node) = self.fetch_node(word_id) else {
            return NOT_A_PROBABILITY;
        };
        if node.is_deleted() || node.is_not_a_word() {
            return NOT_A_PROBABILITY;
        }
        if prev_word_ids.is_empty() {
            return Self::combine_v402_prob(node.probability, NOT_A_PROBABILITY);
        }
        let prev_id = prev_word_ids[0];
        if prev_id == NOT_A_WORD_ID {
            return NOT_A_PROBABILITY;
        }
        let Some(prev_node) = self.fetch_node(prev_id) else {
            return NOT_A_PROBABILITY;
        };
        if prev_node.is_deleted() {
            return Self::combine_v402_prob(node.probability, NOT_A_PROBABILITY);
        }
        let bg_head = self.bigram_content.get_list_head_pos(prev_node.terminal_id);
        if bg_head < 0 {
            return NOT_A_PROBABILITY;
        }
        let mut pos = bg_head as usize;
        let mut guard = 0usize;
        while guard < 10_000 {
            guard += 1;
            let Some(entry) = self.bigram_content.read_entry_and_advance(&mut pos) else {
                break;
            };
            let target_pos = self
                .terminal_lookup
                .get_terminal_pt_node_position(entry.target_terminal_id);
            let raw_prob = if entry.historical_info.is_valid() {
                fc_decode_probability(
                    entry.historical_info,
                    self.header.forgetting_curve_probability_values_table_id,
                    TimeKeeper::peek_current_time(),
                )
            } else {
                entry.probability
            };
            if target_pos == word_id && raw_prob != NOT_A_PROBABILITY {
                let cond = self.get_bigram_conditional_prob(
                    prev_node.probability,
                    prev_node.represents_beginning_of_sentence(),
                    raw_prob,
                );
                return Self::combine_v402_prob(node.probability, cond);
            }
            if !entry.has_next {
                break;
            }
        }
        NOT_A_PROBABILITY
    }

    pub fn get_word_attributes_in_context(
        &self,
        prev_word_ids: &[i32],
        word_id: i32,
    ) -> WordAttributes {
        if word_id == NOT_A_WORD_ID {
            return WordAttributes::default();
        }
        let Some(node) = self.fetch_node(word_id) else {
            return WordAttributes::default();
        };
        let prob = if !prev_word_ids.is_empty() {
            let p = self.get_probability_of_word(prev_word_ids, word_id);
            if p != NOT_A_PROBABILITY {
                p
            } else {
                Self::combine_v402_prob(node.probability, NOT_A_PROBABILITY)
            }
        } else {
            Self::combine_v402_prob(node.probability, NOT_A_PROBABILITY)
        };
        WordAttributes {
            probability: prob,
            is_blacklisted: false,
            is_not_a_word: node.is_not_a_word(),
            is_possibly_offensive: node.probability == 0,
        }
    }

    pub fn iterate_ngram_entries<F>(&self, prev_word_ids: &[i32], mut visitor: F)
    where
        F: FnMut(i32, i32),
    {
        let Some(&prev_id) = prev_word_ids.first() else {
            return;
        };
        if prev_id == NOT_A_WORD_ID || prev_id == NOT_A_DICT_POS {
            return;
        }
        let Some(prev_node) = self.fetch_node(prev_id) else {
            return;
        };
        if prev_node.is_deleted() {
            return;
        }
        let bg_head = self.bigram_content.get_list_head_pos(prev_node.terminal_id);
        if bg_head < 0 {
            return;
        }
        let mut pos = bg_head as usize;
        let mut guard = 0usize;
        while guard < 10_000 {
            guard += 1;
            let Some(entry) = self.bigram_content.read_entry_and_advance(&mut pos) else {
                break;
            };
            let target_pos = self
                .terminal_lookup
                .get_terminal_pt_node_position(entry.target_terminal_id);
            if target_pos != NOT_A_DICT_POS {
                let raw_prob = if entry.historical_info.is_valid() {
                    fc_decode_probability(
                        entry.historical_info,
                        self.header.forgetting_curve_probability_values_table_id,
                        TimeKeeper::peek_current_time(),
                    )
                } else {
                    entry.probability
                };
                let cond = self.get_bigram_conditional_prob(
                    prev_node.probability,
                    prev_node.represents_beginning_of_sentence(),
                    raw_prob,
                );
                visitor(cond, target_pos);
            }
            if !entry.has_next {
                break;
            }
        }
    }

    pub fn get_shortcuts(&self, word_id: i32) -> Vec<ShortcutProperty> {
        if word_id == NOT_A_WORD_ID {
            return Vec::new();
        }
        let Some(node) = self.fetch_node(word_id) else {
            return Vec::new();
        };
        if node.is_deleted() {
            return Vec::new();
        }
        self.shortcuts.get_all_shortcuts(node.terminal_id)
    }

    pub fn get_word_property(&self, word: &[i32]) -> WordProperty {
        let word_id = self.get_word_id(word, false);
        if word_id == NOT_A_WORD_ID {
            return WordProperty::default();
        }
        let Some(node) = self.fetch_node(word_id) else {
            return WordProperty::default();
        };
        let prob_entry = self.probability_content.get_entry(node.terminal_id);

        let mut ngrams = Vec::new();
        let bg_head = self.bigram_content.get_list_head_pos(node.terminal_id);
        if bg_head >= 0 {
            let mut pos = bg_head as usize;
            let mut target_buf = [0i32; MAX_WORD_LENGTH];
            let mut guard = 0usize;
            while guard < 10_000 {
                guard += 1;
                let Some(entry) = self.bigram_content.read_entry_and_advance(&mut pos) else {
                    break;
                };
                let target_pos = self
                    .terminal_lookup
                    .get_terminal_pt_node_position(entry.target_terminal_id);
                if target_pos != NOT_A_DICT_POS {
                    let tlen = self.get_code_points(target_pos, &mut target_buf);
                    let raw_prob = if entry.historical_info.is_valid() {
                        fc_decode_probability(
                            entry.historical_info,
                            self.header.forgetting_curve_probability_values_table_id,
                            TimeKeeper::peek_current_time(),
                        )
                    } else {
                        entry.probability
                    };
                    let prob = self.get_bigram_conditional_prob(
                        node.probability,
                        node.represents_beginning_of_sentence(),
                        raw_prob,
                    );
                    ngrams.push(NgramProperty {
                        ngram_context: NgramContext::single(
                            word,
                            node.represents_beginning_of_sentence(),
                        ),
                        target_code_points: target_buf[..tlen].to_vec(),
                        probability: prob,
                        historical_info: entry.historical_info,
                    });
                }
                if !entry.has_next {
                    break;
                }
            }
        }

        let shortcuts = self.get_shortcuts(word_id);
        let unigram_property = UnigramProperty {
            represents_beginning_of_sentence: node.represents_beginning_of_sentence(),
            is_not_a_word: node.is_not_a_word(),
            is_blacklisted: false,
            is_possibly_offensive: node.is_possibly_offensive(),
            probability: node.probability,
            historical_info: prob_entry.historical_info,
            shortcuts,
        };
        WordProperty {
            code_points: word.to_vec(),
            unigram_property,
            ngram_properties: ngrams,
        }
    }

    fn collect_all_terminal_positions_postorder(&self, array_pos: i32, depth: usize, out: &mut Vec<i32>) {
        if array_pos == NOT_A_DICT_POS || depth > MAX_WORD_LENGTH {
            return;
        }
        for node in self.read_children_nodes(array_pos) {
            if node.has_children() {
                self.collect_all_terminal_positions_postorder(node.children_pos, depth + 1, out);
            }
            if node.is_terminal() && !node.is_deleted() {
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
            self.terminal_positions_for_iter.clear();
            let mut positions = Vec::new();
            self.collect_all_terminal_positions_postorder(0, 0, &mut positions);
            self.terminal_positions_for_iter = positions;
        }
        let total = self.terminal_positions_for_iter.len();
        if token < 0 || (token as usize) >= total {
            return (0, 0);
        }
        let pos = self.terminal_positions_for_iter[token as usize];
        let count = self.get_code_points(pos, out_code_points);
        let next = token + 1;
        if (next as usize) >= total {
            self.terminal_positions_for_iter.clear();
            (0, count)
        } else {
            (next, count)
        }
    }

    pub fn get_property(&self, query: &str) -> String {
        match query {
            UNIGRAM_COUNT_QUERY => self.entry_counters[NgramType::Unigram.index()].to_string(),
            BIGRAM_COUNT_QUERY => self.entry_counters[NgramType::Bigram.index()].to_string(),
            MAX_UNIGRAM_COUNT_QUERY => {
                let v = if self.header.is_decaying_dict {
                    get_entry_count_hard_limit(
                        self.header.max_ngram_counts[NgramType::Unigram.index()],
                    )
                } else {
                    VER4_MAX_DICTIONARY_SIZE as i32
                };
                v.to_string()
            }
            MAX_BIGRAM_COUNT_QUERY => {
                let v = if self.header.is_decaying_dict {
                    get_entry_count_hard_limit(
                        self.header.max_ngram_counts[NgramType::Bigram.index()],
                    )
                } else {
                    VER4_MAX_DICTIONARY_SIZE as i32
                };
                v.to_string()
            }
            _ => String::new(),
        }
    }
}
