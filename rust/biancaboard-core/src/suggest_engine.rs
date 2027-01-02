// SPDX-License-Identifier: GPL-3.0-only
//! Complete pure-Rust typing suggestion, autocorrection, prefix completion,
//! multi-word space correction, and next-word prediction engine over V2/V202 dictionaries.
//!
//! Migrated from `suggest/core/{suggest.*, dicnode/*, dictionary/dictionary.cpp,
//! dictionary/dictionary_utils.cpp, result/suggestions_output_utils.cpp}`.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

use crate::char_utils::{
    get_space_count, is_ascii_upper, is_intentional_omission_code_point, to_base_lower_case,
};
use crate::defines::{
    KEYCODE_SINGLE_QUOTE, KEYCODE_SPACE, MAX_PREV_WORD_COUNT_FOR_N_GRAM, MAX_RESULTS,
    MAX_VALUE_FOR_WEIGHTING, MAX_WORD_LENGTH, NOT_AN_INDEX, NOT_A_COORDINATE, NOT_A_PROBABILITY,
    NOT_A_WORD_ID,
};
use crate::dict_reader::{DictHeader, V2DictReader};
use crate::probability_utils::compute_probability_for_bigram;
use crate::proximity::{
    BbProximityInfo, BbProximityInfoState, PROX_ADDITIONAL_PROXIMITY_CHAR, PROX_MATCH_CHAR,
    PROX_PROXIMITY_CHAR, PROX_SUBSTITUTION_CHAR,
};
use crate::suggest_policy::{
    bigram_node_improbability, compute_first_word_confidence, compute_output_type_flags,
    compute_shortcut_score_and_kind, dic_node_compare_values, get_digraph_code_point_for_index,
    has_digraph_for_code_point, is_completion_error, is_edit_correction_error,
    is_proximity_correction_error, should_block_word, typing_allows_error_corrections,
    typing_calculate_final_score, typing_completion_cost, typing_error_type,
    typing_get_max_cache_size, typing_insertion_cost, typing_is_good_to_traverse_next_word,
    typing_is_omission, typing_is_space_omission_terminal, typing_is_space_substitution_terminal,
    typing_matched_cost, typing_omission_cost, typing_space_omission_cost,
    typing_space_substitution_cost, typing_terminal_insertion_cost, typing_terminal_language_cost,
    typing_terminal_spatial_cost, typing_transposition_cost, weighting_forward_input_count,
    BbSuggestionResults, ErrorType, ADDITIONAL_PROXIMITY_COST, CT_ADDITIONAL_PROXIMITY,
    CT_COMPLETION, CT_INSERTION, CT_MATCH, CT_NEW_WORD_SPACE_OMISSION,
    CT_NEW_WORD_SPACE_SUBSTITUTION, CT_OMISSION, CT_SUBSTITUTION, CT_TERMINAL,
    CT_TERMINAL_INSERTION, CT_TRANSPOSITION, DISTANCE_WEIGHT_LANGUAGE, ERR_NOT_AN_ERROR,
    FIRST_DIGRAPH_CODEPOINT, KIND_CORRECTION, MAX_SPATIAL_DISTANCE,
    MIN_LEN_FOR_MULTI_WORD_AUTOCORRECT, NOT_A_DIGRAPH_INDEX, SECOND_DIGRAPH_CODEPOINT,
    SUBSTITUTION_COST,
};
use crate::v402_dict::V402DictPolicy;
use crate::ver4_dict::{NgramContext, Ver4DictPolicy, WordAttributes};

const MAX_BIGRAM_MAP_SIZE: usize = 500;
const DICT_LARGE_CACHE_THRESHOLD: usize = 256 * 1024;
const LARGE_PRIORITY_QUEUE_CAPACITY: usize = 310;
const SMALL_PRIORITY_QUEUE_CAPACITY: usize = 100;

/// Uniform child node representation shared across V2/V202, Ver4 (v403), and legacy v402 tries.
#[derive(Debug, Clone)]
pub struct PtChildInfo {
    pub children_pos: i32,
    pub word_id: i32,
    pub is_terminal: bool,
    pub code_points: [i32; MAX_WORD_LENGTH],
    pub code_point_count: usize,
}

impl PtChildInfo {
    #[inline]
    pub fn code_points_slice(&self) -> &[i32] {
        &self.code_points[..self.code_point_count]
    }
}

/// Multi-word bigram cache matching C++ `MultiBigramMap` semantics for V2/v402 dictionaries.
#[derive(Default)]
pub struct MultiBigramCache {
    map: HashMap<i32, HashMap<i32, i32>>,
}

impl MultiBigramCache {
    pub fn new() -> Self {
        Self {
            map: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }
}

/// Unified dictionary backend trait for live typing suggestions, predictions, and exact-match scoring.
pub trait SuggestDict {
    fn header(&self) -> &DictHeader;
    fn dict_size_bytes(&self) -> usize;
    fn read_children(&self, pt_node_array_pos: i32) -> Vec<PtChildInfo>;
    fn get_word_id(&self, word: &[i32], force_lower_case: bool) -> i32;
    fn get_code_points(&self, word_id: i32, out: &mut [i32]) -> usize;
    fn get_word_attributes_in_context(
        &self,
        prev_word_ids: &[i32],
        word_id: i32,
        bigram_cache: &mut MultiBigramCache,
    ) -> WordAttributes;
    fn get_shortcuts(&self, word_id: i32) -> Vec<(Vec<i32>, i32)>;
    fn iterate_ngram_entries(&self, prev_word_ids: &[i32], visitor: &mut dyn FnMut(i32, i32));
}

impl SuggestDict for V2DictReader<'_> {
    fn header(&self) -> &DictHeader {
        &self.header
    }

    fn dict_size_bytes(&self) -> usize {
        self.body.len()
    }

    fn read_children(&self, pt_node_array_pos: i32) -> Vec<PtChildInfo> {
        let nodes = self.read_children_nodes(pt_node_array_pos);
        let mut out = Vec::with_capacity(nodes.len());
        for pt in nodes {
            if pt.code_point_count == 0 || !crate::char_utils::is_in_unicode_space(pt.code_points[0]) {
                continue;
            }
            out.push(PtChildInfo {
                children_pos: pt.children_pos,
                word_id: if pt.is_terminal() {
                    pt.head_pos
                } else {
                    NOT_A_WORD_ID
                },
                is_terminal: pt.is_terminal(),
                code_points: pt.code_points,
                code_point_count: pt.code_point_count,
            });
        }
        out
    }

    fn get_word_id(&self, word: &[i32], force_lower_case: bool) -> i32 {
        V2DictReader::get_word_id(self, word, force_lower_case)
    }

    fn get_code_points(&self, word_id: i32, out: &mut [i32]) -> usize {
        match self.get_code_points_and_probability(word_id) {
            Some((cps, _)) => {
                let n = cps.len().min(out.len());
                out[..n].copy_from_slice(&cps[..n]);
                n
            }
            None => 0,
        }
    }

    fn get_word_attributes_in_context(
        &self,
        prev_word_ids: &[i32],
        word_id: i32,
        bigram_cache: &mut MultiBigramCache,
    ) -> WordAttributes {
        let Some(node) = self.read_pt_node(word_id) else {
            return WordAttributes::default();
        };
        let prob = if node.is_not_a_word() || node.probability == NOT_A_PROBABILITY {
            NOT_A_PROBABILITY
        } else if let Some(&prev_word_id) = prev_word_ids.first() {
            if prev_word_id == NOT_A_WORD_ID {
                crate::probability_utils::backoff(node.probability)
            } else {
                let entry = bigram_cache.map.entry(prev_word_id).or_insert_with(|| {
                    let mut m = HashMap::new();
                    for (target_id, encoded_prob) in
                        self.iterate_bigrams(prev_word_id).into_iter().take(MAX_BIGRAM_MAP_SIZE)
                    {
                        m.insert(target_id, encoded_prob);
                    }
                    m
                });
                if let Some(&encoded_bigram_prob) = entry.get(&word_id) {
                    if encoded_bigram_prob != NOT_A_PROBABILITY {
                        compute_probability_for_bigram(node.probability, encoded_bigram_prob)
                    } else {
                        crate::probability_utils::backoff(node.probability)
                    }
                } else {
                    crate::probability_utils::backoff(node.probability)
                }
            }
        } else {
            crate::probability_utils::backoff(node.probability)
        };
        WordAttributes {
            probability: prob,
            is_blacklisted: false,
            is_not_a_word: node.is_not_a_word(),
            is_possibly_offensive: node.is_possibly_offensive(),
        }
    }

    fn get_shortcuts(&self, word_id: i32) -> Vec<(Vec<i32>, i32)> {
        V2DictReader::get_shortcuts(self, word_id)
    }

    fn iterate_ngram_entries(&self, prev_word_ids: &[i32], visitor: &mut dyn FnMut(i32, i32)) {
        let Some(&prev_id) = prev_word_ids.first() else {
            return;
        };
        if prev_id == NOT_A_WORD_ID {
            return;
        }
        for (target_id, encoded_prob) in self.iterate_bigrams(prev_id) {
            visitor(encoded_prob, target_id);
        }
    }
}

impl SuggestDict for Ver4DictPolicy {
    fn header(&self) -> &DictHeader {
        Ver4DictPolicy::header(self)
    }

    fn dict_size_bytes(&self) -> usize {
        self.buffers.trie_buf.tail_position()
    }

    fn read_children(&self, pt_node_array_pos: i32) -> Vec<PtChildInfo> {
        let nodes = self.read_children_nodes(pt_node_array_pos);
        let mut out = Vec::with_capacity(nodes.len());
        for pt in nodes {
            let is_term = pt.is_terminal() && !pt.is_deleted();
            out.push(PtChildInfo {
                children_pos: pt.children_pos,
                word_id: if is_term {
                    pt.terminal_id
                } else {
                    NOT_A_WORD_ID
                },
                is_terminal: is_term,
                code_points: pt.code_points,
                code_point_count: pt.code_point_count,
            });
        }
        out
    }

    fn get_word_id(&self, word: &[i32], force_lower_case: bool) -> i32 {
        Ver4DictPolicy::get_word_id(self, word, force_lower_case)
    }

    fn get_code_points(&self, word_id: i32, out: &mut [i32]) -> usize {
        Ver4DictPolicy::get_code_points(self, word_id, out)
    }

    fn get_word_attributes_in_context(
        &self,
        prev_word_ids: &[i32],
        word_id: i32,
        _bigram_cache: &mut MultiBigramCache,
    ) -> WordAttributes {
        Ver4DictPolicy::get_word_attributes_in_context(self, prev_word_ids, word_id)
    }

    fn get_shortcuts(&self, word_id: i32) -> Vec<(Vec<i32>, i32)> {
        Ver4DictPolicy::get_shortcuts(self, word_id)
            .into_iter()
            .map(|sc| (sc.target_code_points, sc.probability))
            .collect()
    }

    fn iterate_ngram_entries(&self, prev_word_ids: &[i32], visitor: &mut dyn FnMut(i32, i32)) {
        Ver4DictPolicy::iterate_ngram_entries(self, prev_word_ids, |prob, tid| visitor(prob, tid));
    }
}

impl SuggestDict for V402DictPolicy {
    fn header(&self) -> &DictHeader {
        &self.header
    }

    fn dict_size_bytes(&self) -> usize {
        self.trie_buf.tail_position()
    }

    fn read_children(&self, pt_node_array_pos: i32) -> Vec<PtChildInfo> {
        let nodes = self.read_children_nodes(pt_node_array_pos);
        let mut out = Vec::with_capacity(nodes.len());
        for pt in nodes {
            if pt.represents_non_word_info() {
                continue;
            }
            let mut is_term = pt.is_terminal() && !pt.is_deleted();
            if is_term && self.header.is_decaying_dict {
                is_term = pt.probability != NOT_A_PROBABILITY;
            }
            out.push(PtChildInfo {
                children_pos: pt.children_pos,
                word_id: if is_term { pt.head_pos } else { NOT_A_WORD_ID },
                is_terminal: is_term,
                code_points: pt.code_points,
                code_point_count: pt.code_point_count,
            });
        }
        out
    }

    fn get_word_id(&self, word: &[i32], force_lower_case: bool) -> i32 {
        V402DictPolicy::get_word_id(self, word, force_lower_case)
    }

    fn get_code_points(&self, word_id: i32, out: &mut [i32]) -> usize {
        V402DictPolicy::get_code_points(self, word_id, out)
    }

    fn get_word_attributes_in_context(
        &self,
        prev_word_ids: &[i32],
        word_id: i32,
        _bigram_cache: &mut MultiBigramCache,
    ) -> WordAttributes {
        V402DictPolicy::get_word_attributes_in_context(self, prev_word_ids, word_id)
    }

    fn get_shortcuts(&self, word_id: i32) -> Vec<(Vec<i32>, i32)> {
        V402DictPolicy::get_shortcuts(self, word_id)
            .into_iter()
            .map(|sc| (sc.target_code_points, sc.probability))
            .collect()
    }

    fn iterate_ngram_entries(&self, prev_word_ids: &[i32], visitor: &mut dyn FnMut(i32, i32)) {
        V402DictPolicy::iterate_ngram_entries(self, prev_word_ids, |prob, wid| visitor(prob, wid));
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RustSuggestOptions {
    pub block_offensive_words: bool,
    pub weight_for_locale: f32,
    pub max_results: usize,
}

impl Default for RustSuggestOptions {
    fn default() -> Self {
        Self {
            block_offensive_words: true,
            weight_for_locale: 1.0_f32,
            max_results: MAX_RESULTS,
        }
    }
}

#[derive(Debug, Clone)]
struct RustDicNode {
    // Properties
    children_pos: i32,
    word_id: i32,
    is_terminal_pt: bool,
    node_cp: i32,
    depth: u16,
    leaving_depth: u16,
    prev_word_ids: [i32; MAX_PREV_WORD_COUNT_FOR_N_GRAM],
    prev_word_id_count: u8,
    // Output state
    output_cps: [i32; MAX_WORD_LENGTH],
    output_len: u16,
    current_word_start: u16,
    prev_word_count: u16,
    prev_words_len: u16,
    prev_word_start: u16,
    second_word_first_input_index: i32,
    // Input state (typing uses pointer 0)
    input_index: i32,
    // Scoring state
    digraph_index: i32,
    edit_correction_count: i32,
    proximity_correction_count: i32,
    completion_count: i32,
    normalized_compound_distance: f32,
    spatial_distance: f32,
    language_distance: f32,
    contained_error_types: ErrorType,
    normalized_compound_distance_after_first_word: f32,
    // Deterministic tie-breaker sequence id
    seq_id: u64,
}

impl RustDicNode {
    fn new_root(prev_word_ids_in: &[i32], seq_id: u64) -> Self {
        let mut prev_word_ids = [NOT_A_WORD_ID; MAX_PREV_WORD_COUNT_FOR_N_GRAM];
        let count = prev_word_ids_in.len().min(MAX_PREV_WORD_COUNT_FOR_N_GRAM);
        prev_word_ids[..count].copy_from_slice(&prev_word_ids_in[..count]);
        Self {
            children_pos: 0,
            word_id: NOT_A_WORD_ID,
            is_terminal_pt: false,
            node_cp: 0,
            depth: 0,
            leaving_depth: 0,
            prev_word_ids,
            prev_word_id_count: count as u8,
            output_cps: [0; MAX_WORD_LENGTH],
            output_len: 0,
            current_word_start: 0,
            prev_word_count: 0,
            prev_words_len: 0,
            prev_word_start: 0,
            second_word_first_input_index: NOT_AN_INDEX,
            input_index: 0,
            digraph_index: NOT_A_DIGRAPH_INDEX,
            edit_correction_count: 0,
            proximity_correction_count: 0,
            completion_count: 0,
            normalized_compound_distance: 0.0_f32,
            spatial_distance: 0.0_f32,
            language_distance: 0.0_f32,
            contained_error_types: ERR_NOT_AN_ERROR,
            normalized_compound_distance_after_first_word: MAX_VALUE_FOR_WEIGHTING as f32,
            seq_id,
        }
    }

    fn new_root_with_prev_word(prev: &Self, seq_id: u64) -> Self {
        let mut next = prev.clone();
        next.seq_id = seq_id;
        next.children_pos = 0;
        // Shift previous word IDs right and place prev.word_id at index 0.
        let mut shifted = [NOT_A_WORD_ID; MAX_PREV_WORD_COUNT_FOR_N_GRAM];
        shifted[0] = prev.word_id;
        let keep = (prev.prev_word_id_count as usize).min(MAX_PREV_WORD_COUNT_FOR_N_GRAM - 1);
        for i in 0..keep {
            shifted[i + 1] = prev.prev_word_ids[i];
        }
        next.prev_word_ids = shifted;
        next.prev_word_id_count = (keep + 1) as u8;
        next.word_id = NOT_A_WORD_ID;
        next.is_terminal_pt = false;
        next.node_cp = 0;
        next.depth = 0;
        next.leaving_depth = 0;
        next.digraph_index = NOT_A_DIGRAPH_INDEX;
        let out_len = prev.output_len as usize;
        if out_len < MAX_WORD_LENGTH {
            next.output_cps[out_len] = KEYCODE_SPACE;
            next.output_len = (out_len + 1) as u16;
            next.current_word_start = (out_len + 1) as u16;
            next.prev_words_len = (out_len + 1) as u16;
        }
        next.prev_word_start = prev.current_word_start;
        next.prev_word_count = prev.prev_word_count.saturating_add(1).min(MAX_RESULTS as u16);
        next
    }

    #[inline]
    fn prev_word_ids_slice(&self) -> &[i32] {
        &self.prev_word_ids[..(self.prev_word_id_count as usize).min(MAX_PREV_WORD_COUNT_FOR_N_GRAM)]
    }

    fn passing_child(&self, seq_id: u64) -> Self {
        let mut next = self.clone();
        next.seq_id = seq_id;
        let cp = self.current_word_cp_at(self.depth as usize);
        next.node_cp = cp;
        next.depth = self.depth.saturating_add(1);
        next
    }

    fn pt_child(&self, pt_node: &PtChildInfo, seq_id: u64) -> Self {
        let mut next = self.clone();
        next.seq_id = seq_id;
        let merged = pt_node.code_points_slice();
        next.children_pos = pt_node.children_pos;
        next.word_id = if pt_node.is_terminal {
            pt_node.word_id
        } else {
            NOT_A_WORD_ID
        };
        next.is_terminal_pt = pt_node.is_terminal;
        next.node_cp = merged.first().copied().unwrap_or(0);
        next.depth = self.depth.saturating_add(1);
        next.leaving_depth = self.leaving_depth.saturating_add(merged.len() as u16);
        let cur_out = next.output_len as usize;
        let avail = MAX_WORD_LENGTH.saturating_sub(cur_out);
        let add_len = merged.len().min(avail);
        if add_len > 0 {
            next.output_cps[cur_out..cur_out + add_len].copy_from_slice(&merged[..add_len]);
            next.output_len = (cur_out + add_len) as u16;
        }
        next
    }

    #[inline]
    fn current_word_cp_at(&self, idx: usize) -> i32 {
        let pos = (self.current_word_start as usize).saturating_add(idx);
        if pos < MAX_WORD_LENGTH {
            self.output_cps[pos]
        } else {
            0
        }
    }

    #[inline]
    fn current_word_slice(&self) -> &[i32] {
        let start = (self.current_word_start as usize).min(MAX_WORD_LENGTH);
        let end = start
            .saturating_add(self.depth as usize)
            .min(MAX_WORD_LENGTH);
        &self.output_cps[start..end]
    }

    #[inline]
    fn total_cp_count(&self) -> usize {
        (self.depth as usize).saturating_add(self.prev_words_len as usize)
    }

    #[inline]
    fn is_leaving_node(&self) -> bool {
        self.depth == self.leaving_depth
    }

    #[inline]
    fn has_children(&self) -> bool {
        self.children_pos >= 0 || !self.is_leaving_node()
    }

    #[inline]
    fn is_terminal(&self) -> bool {
        self.is_terminal_pt && self.depth > 0 && self.depth == self.leaving_depth
    }

    #[inline]
    fn has_multiple_words(&self) -> bool {
        self.prev_word_count > 0
    }

    #[inline]
    fn is_valid_multiple_word(&self) -> bool {
        let prev_len = (self.prev_words_len as i32) - (self.prev_word_start as i32) - 1;
        prev_len != 1 || self.depth != 1
    }

    #[inline]
    fn should_be_filtered_by_safety_net_for_bigram(&self) -> bool {
        let prev_len = (self.prev_words_len as i32) - (self.prev_word_start as i32) - 1;
        !(self.depth > 0 && (self.depth != 1 || prev_len != 1))
    }

    #[inline]
    fn is_first_char_uppercase(&self) -> bool {
        is_ascii_upper(self.current_word_cp_at(0))
    }

    #[inline]
    fn is_completion(&self, input_size: i32) -> bool {
        self.input_index >= input_size
    }

    #[inline]
    fn can_do_look_ahead_correction(&self, input_size: i32) -> bool {
        self.input_index < input_size - 1
    }

    #[inline]
    fn is_total_input_size_exceeding_limit(&self) -> bool {
        self.total_cp_count() > MAX_WORD_LENGTH - 3
    }

    #[inline]
    fn has_matched_or_proximity_code_points(&self) -> bool {
        (self.edit_correction_count + self.completion_count) < (self.depth as i32)
    }

    #[inline]
    fn normalized_spatial_distance(&self) -> f32 {
        self.spatial_distance / ((self.input_index + 1) as f32)
    }

    #[inline]
    fn compound_distance(&self, weight: f32) -> f32 {
        self.spatial_distance + self.language_distance * weight
    }

    #[inline]
    fn is_in_digraph(&self) -> bool {
        self.digraph_index != NOT_A_DIGRAPH_INDEX
    }

    #[inline]
    fn advance_digraph_index(&mut self) {
        self.digraph_index = match self.digraph_index {
            NOT_A_DIGRAPH_INDEX => FIRST_DIGRAPH_CODEPOINT,
            FIRST_DIGRAPH_CODEPOINT => SECOND_DIGRAPH_CODEPOINT,
            _ => NOT_A_DIGRAPH_INDEX,
        };
    }

    #[inline]
    fn get_node_code_point(&self) -> i32 {
        if self.digraph_index == NOT_A_DIGRAPH_INDEX {
            self.node_cp
        } else {
            get_digraph_code_point_for_index(self.node_cp, self.digraph_index)
        }
    }

    #[inline]
    fn can_be_intentional_omission(&self) -> bool {
        is_intentional_omission_code_point(self.get_node_code_point())
    }

    #[inline]
    fn is_zero_cost_omission(&self) -> bool {
        self.get_node_code_point() == KEYCODE_SINGLE_QUOTE
    }

    #[inline]
    fn total_space_count(&self) -> i32 {
        if !self.has_multiple_words() {
            0
        } else {
            let n = (self.prev_words_len as usize).min(MAX_WORD_LENGTH);
            get_space_count(&self.output_cps[..n]) as i32
        }
    }

    #[inline]
    fn add_cost(&mut self, spatial_cost: f32, lang_cost: f32, error_type: ErrorType) {
        self.spatial_distance += spatial_cost;
        self.language_distance += lang_cost;
        self.normalized_compound_distance = self.spatial_distance + self.language_distance;
        self.contained_error_types |= error_type;
        if is_edit_correction_error(error_type) {
            self.edit_correction_count += 1;
        }
        if is_proximity_correction_error(error_type) {
            self.proximity_correction_count += 1;
        }
        if is_completion_error(error_type) {
            self.completion_count += 1;
        }
    }
}

/// Bounded priority queue keeping the best `max_size` `RustDicNode`s (worst at top for eviction).
struct WorstFirstDicNode(RustDicNode);

impl PartialEq for WorstFirstDicNode {
    fn eq(&self, other: &Self) -> bool {
        self.0.seq_id == other.0.seq_id
    }
}

impl Eq for WorstFirstDicNode {}

impl Ord for WorstFirstDicNode {
    fn cmp(&self, other: &Self) -> Ordering {
        // BinaryHeap puts GREATEST at top. We want WORST node at top (matching C++ DicNodePriorityQueue).
        let c = dic_node_compare_values(
            self.0.contained_error_types,
            other.0.contained_error_types,
            self.0.normalized_compound_distance,
            other.0.normalized_compound_distance,
            self.0.current_word_slice(),
            other.0.current_word_slice(),
        );
        if c > 0 {
            // self is BETTER than other -> self should be LOWER priority in max-heap so worst is popped first
            Ordering::Less
        } else if c < 0 {
            Ordering::Greater
        } else {
            // Deterministic tie break
            other.0.seq_id.cmp(&self.0.seq_id)
        }
    }
}

impl PartialOrd for WorstFirstDicNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct BoundedDicNodeQueue {
    max_size: usize,
    heap: BinaryHeap<WorstFirstDicNode>,
}

impl BoundedDicNodeQueue {
    fn new(max_size: usize) -> Self {
        Self {
            max_size,
            heap: BinaryHeap::with_capacity(max_size.min(512)),
        }
    }

    fn len(&self) -> usize {
        self.heap.len()
    }

    fn push(&mut self, node: RustDicNode) {
        if self.max_size == 0 {
            return;
        }
        let wrapped = WorstFirstDicNode(node);
        if self.heap.len() < self.max_size {
            self.heap.push(wrapped);
        } else if let Some(worst) = self.heap.peek() {
            if wrapped < *worst {
                let _ = self.heap.pop();
                self.heap.push(wrapped);
            }
        }
    }

    fn pop(&mut self) -> Option<RustDicNode> {
        self.heap.pop().map(|w| w.0)
    }

    fn clear_and_resize(&mut self, new_max: usize) {
        self.max_size = new_max;
        self.heap.clear();
    }
}

/// Complete pure-Rust typing suggestion pass over any `SuggestDict` (V2/V202, Ver4 v403, legacy v402).
#[allow(clippy::too_many_arguments)]
pub fn suggest_typing<D: SuggestDict>(
    dict: &D,
    proximity_info: &BbProximityInfo,
    input_code_points: &[i32],
    input_xs: &[i32],
    input_ys: &[i32],
    prev_word_ids: &[i32],
    weight_of_lang_vs_spatial: f32,
    options: RustSuggestOptions,
) -> BbSuggestionResults {
    let mut results = BbSuggestionResults::new(options.max_results as i32);
    let mut prox_state = BbProximityInfoState::new();
    let input_len = input_code_points.len().min(MAX_WORD_LENGTH);
    let fallback_coords = [NOT_A_COORDINATE; MAX_WORD_LENGTH];
    let xs_slice = if input_xs.len() >= input_len {
        &input_xs[..input_len]
    } else {
        &fallback_coords[..input_len]
    };
    let ys_slice = if input_ys.len() >= input_len {
        &input_ys[..input_len]
    } else {
        &fallback_coords[..input_len]
    };
    prox_state.init_input_params(
        0,
        MAX_SPATIAL_DISTANCE,
        proximity_info,
        Some(&input_code_points[..input_len]),
        input_len,
        Some(xs_slice),
        Some(ys_slice),
        None,
        None,
        false,
        &dict.header().locale,
    );
    let input_size = prox_state.sampled_input_size as i32;
    if input_size <= 0 {
        return results;
    }

    let cache_cap = if dict.dict_size_bytes() >= DICT_LARGE_CACHE_THRESHOLD {
        LARGE_PRIORITY_QUEUE_CAPACITY
    } else {
        SMALL_PRIORITY_QUEUE_CAPACITY
    };
    let max_active = (typing_get_max_cache_size(input_size, options.weight_for_locale) as usize)
        .min(cache_cap);
    let mut active = BoundedDicNodeQueue::new(cache_cap);
    let mut next_active = BoundedDicNodeQueue::new(max_active);
    let mut terminals = BoundedDicNodeQueue::new(options.max_results.max(MAX_RESULTS));
    let mut bigram_cache = MultiBigramCache::new();
    let mut seq_counter: u64 = 1;
    let mut cur_input_index: i32 = 0;

    let root = RustDicNode::new_root(prev_word_ids, seq_counter);
    seq_counter += 1;
    active.push(root);

    while active.len() > 0 {
        while let Some(dic_node) = active.pop() {
            if dic_node.is_total_input_size_exceeding_limit() {
                break;
            }
            let point0_index = dic_node.input_index;
            let can_look_ahead = dic_node.can_do_look_ahead_correction(input_size);
            let is_look_ahead = can_look_ahead && (point0_index == cur_input_index - 1);
            let is_completion = dic_node.is_completion(input_size);

            if dic_node.is_in_digraph() {
                let mut child = dic_node;
                weight_child_node(
                    dict,
                    proximity_info,
                    &prox_state,
                    input_size,
                    &mut child,
                    &mut bigram_cache,
                );
                child.advance_digraph_index();
                process_expanded_node(
                    dict,
                    proximity_info,
                    &prox_state,
                    input_size,
                    options,
                    &mut child,
                    &mut next_active,
                    &mut terminals,
                    &mut bigram_cache,
                    &mut seq_counter,
                );
            } else if is_look_ahead {
                process_transposition(
                    dict,
                    proximity_info,
                    &prox_state,
                    input_size,
                    options,
                    &dic_node,
                    &mut next_active,
                    &mut terminals,
                    &mut bigram_cache,
                    &mut seq_counter,
                );
                process_insertion(
                    dict,
                    proximity_info,
                    &prox_state,
                    input_size,
                    options,
                    &dic_node,
                    &mut next_active,
                    &mut terminals,
                    &mut bigram_cache,
                    &mut seq_counter,
                );
            } else {
                let allows_edits =
                    typing_allows_error_corrections(dic_node.normalized_spatial_distance());
                if typing_is_space_substitution_terminal(
                    options.weight_for_locale,
                    can_look_ahead,
                    dic_node.is_terminal(),
                    has_space_proximity(&prox_state, proximity_info, point0_index),
                ) {
                    create_next_word_node(
                        dict,
                        proximity_info,
                        &prox_state,
                        options,
                        &dic_node,
                        true,
                        &mut next_active,
                        &mut bigram_cache,
                        &mut seq_counter,
                    );
                }

                let children = get_all_child_nodes(dict, &dic_node, &mut seq_counter);
                for mut child in children {
                    if is_completion {
                        weight_child_node(
                            dict,
                            proximity_info,
                            &prox_state,
                            input_size,
                            &mut child,
                            &mut bigram_cache,
                        );
                        process_expanded_node(
                            dict,
                            proximity_info,
                            &prox_state,
                            input_size,
                            options,
                            &mut child,
                            &mut next_active,
                            &mut terminals,
                            &mut bigram_cache,
                            &mut seq_counter,
                        );
                        continue;
                    }
                    if has_digraph_for_code_point(
                        dict.header().requires_german_umlaut_processing,
                        child.get_node_code_point(),
                    ) {
                        let mut digraph_node = child.clone();
                        seq_counter += 1;
                        digraph_node.seq_id = seq_counter;
                        digraph_node.advance_digraph_index();
                        weight_child_node(
                            dict,
                            proximity_info,
                            &prox_state,
                            input_size,
                            &mut digraph_node,
                            &mut bigram_cache,
                        );
                        digraph_node.advance_digraph_index();
                        process_expanded_node(
                            dict,
                            proximity_info,
                            &prox_state,
                            input_size,
                            options,
                            &mut digraph_node,
                            &mut next_active,
                            &mut terminals,
                            &mut bigram_cache,
                            &mut seq_counter,
                        );
                    }
                    let typed_primary = if point0_index >= 0 {
                        prox_state.get_primary_code_point_at(point0_index as usize)
                    } else {
                        -1
                    };
                    if typing_is_omission(
                        allows_edits,
                        child.can_be_intentional_omission(),
                        is_completion,
                        dic_node.can_be_intentional_omission(),
                        child.get_node_code_point(),
                        typed_primary,
                    ) {
                        let omission_parent = child.clone();
                        process_omission(
                            dict,
                            proximity_info,
                            &prox_state,
                            input_size,
                            options,
                            &omission_parent,
                            &mut next_active,
                            &mut terminals,
                            &mut bigram_cache,
                            &mut seq_counter,
                        );
                    }
                    let prox_type = prox_state
                        .get_proximity_type(point0_index, child.get_node_code_point(), true)
                        .0;
                    match prox_type {
                        PROX_MATCH_CHAR | PROX_PROXIMITY_CHAR => {
                            weight_child_node(
                                dict,
                                proximity_info,
                                &prox_state,
                                input_size,
                                &mut child,
                                &mut bigram_cache,
                            );
                            process_expanded_node(
                                dict,
                                proximity_info,
                                &prox_state,
                                input_size,
                                options,
                                &mut child,
                                &mut next_active,
                                &mut terminals,
                                &mut bigram_cache,
                                &mut seq_counter,
                            );
                        }
                        PROX_ADDITIONAL_PROXIMITY_CHAR if allows_edits => {
                            add_cost_and_forward(
                                dict,
                                proximity_info,
                                &prox_state,
                                input_size,
                                CT_ADDITIONAL_PROXIMITY,
                                Some(&dic_node),
                                &mut child,
                                &mut bigram_cache,
                            );
                            process_expanded_node(
                                dict,
                                proximity_info,
                                &prox_state,
                                input_size,
                                options,
                                &mut child,
                                &mut next_active,
                                &mut terminals,
                                &mut bigram_cache,
                                &mut seq_counter,
                            );
                        }
                        PROX_SUBSTITUTION_CHAR if allows_edits => {
                            add_cost_and_forward(
                                dict,
                                proximity_info,
                                &prox_state,
                                input_size,
                                CT_SUBSTITUTION,
                                Some(&dic_node),
                                &mut child,
                                &mut bigram_cache,
                            );
                            process_expanded_node(
                                dict,
                                proximity_info,
                                &prox_state,
                                input_size,
                                options,
                                &mut child,
                                &mut next_active,
                                &mut terminals,
                                &mut bigram_cache,
                                &mut seq_counter,
                            );
                        }
                        _ => {}
                    }
                }

                if allows_edits && can_look_ahead {
                    next_active.push(dic_node);
                }
            }
        }

        core::mem::swap(&mut active, &mut next_active);
        next_active.clear_and_resize(max_active);
        if cur_input_index < input_size {
            cur_input_index += 1;
        }
    }

    // Drain terminals in best-first order (matching SuggestionsOutputUtils::outputSuggestions)
    let mut term_vec = Vec::with_capacity(terminals.len());
    while let Some(t) = terminals.pop() {
        term_vec.push(t);
    }
    term_vec.reverse();

    let weight_to_use = if weight_of_lang_vs_spatial < 0.0_f32 {
        1.0_f32
    } else {
        weight_of_lang_vs_spatial
    };
    results.set_weight(weight_to_use);

    let force_commit_multi_words = input_size >= MIN_LEN_FOR_MULTI_WORD_AUTOCORRECT
        && term_vec.first().map(|t| t.has_multiple_words()).unwrap_or(false);
    let boost_exact_matches = dict.header().should_boost_exact_matches()
        && dict.header().get_int_attribute("boostExactMatches", 1) != 0;

    for term in &term_vec {
        let compound_distance = term.compound_distance(weight_to_use);
        let attrs = dict.get_word_attributes_in_context(
            term.prev_word_ids_slice(),
            term.word_id,
            &mut bigram_cache,
        );
        let output_flags = compute_output_type_flags(
            attrs.is_possibly_offensive,
            term.contained_error_types,
            boost_exact_matches,
        );
        let is_valid = !attrs.is_not_a_word && !attrs.is_blacklisted && attrs.probability != NOT_A_PROBABILITY;
        let blocked = should_block_word(
            options.block_offensive_words,
            attrs.is_possibly_offensive,
            term.contained_error_types,
            true,
        );
        let final_score = typing_calculate_final_score(
            compound_distance,
            input_size,
            term.contained_error_types,
            force_commit_multi_words && term.has_multiple_words(),
            boost_exact_matches,
            attrs.probability == 0,
        );
        let total_len = term.total_cp_count().min(MAX_WORD_LENGTH);
        if is_valid && !blocked {
            let space_idx = if term.second_word_first_input_index == NOT_AN_INDEX {
                NOT_AN_INDEX
            } else {
                prox_state
                    .sampled_input_indices
                    .get(term.second_word_first_input_index as usize)
                    .copied()
                    .unwrap_or(0)
            };
            let confidence = compute_first_word_confidence(
                term.total_space_count(),
                total_len as i32,
                term.normalized_compound_distance_after_first_word,
            );
            results.add_suggestion(
                &term.output_cps[..total_len],
                final_score,
                KIND_CORRECTION | output_flags,
                space_idx,
                confidence,
            );
        }
        if !term.has_multiple_words() {
            let same_as_typed = prox_state.same_as_typed(&term.output_cps[..term.depth as usize]);
            for (target_cps, shortcut_prob) in dict.get_shortcuts(term.word_id) {
                let is_whitelist = shortcut_prob == 15;
                let (sc_score, sc_kind) =
                    compute_shortcut_score_and_kind(final_score, is_whitelist, same_as_typed);
                results.add_suggestion(
                    &target_cps,
                    sc_score,
                    sc_kind,
                    NOT_AN_INDEX,
                    crate::defines::NOT_A_FIRST_WORD_CONFIDENCE,
                );
            }
        }
    }

    results
}

/// Complete pure-Rust typing suggestion pass over `V2DictReader` + `BbProximityInfo`.
#[allow(clippy::too_many_arguments)]
pub fn v2_suggest_typing(
    dict: &V2DictReader<'_>,
    proximity_info: &BbProximityInfo,
    input_code_points: &[i32],
    input_xs: &[i32],
    input_ys: &[i32],
    prev_word_id: i32,
    weight_of_lang_vs_spatial: f32,
    options: RustSuggestOptions,
) -> BbSuggestionResults {
    let prev_slice = if prev_word_id != NOT_A_WORD_ID {
        std::slice::from_ref(&prev_word_id)
    } else {
        &[]
    };
    suggest_typing(
        dict,
        proximity_info,
        input_code_points,
        input_xs,
        input_ys,
        prev_slice,
        weight_of_lang_vs_spatial,
        options,
    )
}

/// Pure-Rust next-word prediction over any `SuggestDict` (matching `Dictionary::getPredictions`).
pub fn predict_next_words<D: SuggestDict>(
    dict: &D,
    ngram_context: &NgramContext,
    max_results: usize,
) -> BbSuggestionResults {
    let mut results = BbSuggestionResults::new(max_results as i32);
    let prev_word_ids =
        ngram_context.get_prev_word_ids(|w, lower| dict.get_word_id(w, lower), true);
    if prev_word_ids.is_empty() {
        return results;
    }
    let first_is_bos = ngram_context.is_nth_prev_word_bos(1);
    let mut cache = MultiBigramCache::new();
    let mut buf = [0i32; MAX_WORD_LENGTH];
    dict.iterate_ngram_entries(&prev_word_ids, &mut |ngram_prob, target_word_id| {
        if target_word_id == NOT_A_WORD_ID {
            return;
        }
        if first_is_bos && ngram_prob == NOT_A_PROBABILITY {
            return;
        }
        let len = dict.get_code_points(target_word_id, &mut buf);
        if len == 0 {
            return;
        }
        let attrs = dict.get_word_attributes_in_context(&prev_word_ids, target_word_id, &mut cache);
        if attrs.probability == NOT_A_PROBABILITY {
            return;
        }
        results.add_prediction(&buf[..len], attrs.probability);
    });
    results
}

/// Pure-Rust next-word prediction over `V2DictReader` (matching `Dictionary::getPredictions`).
pub fn v2_predict_next_words(
    dict: &V2DictReader<'_>,
    prev_word: &[i32],
    max_results: usize,
) -> BbSuggestionResults {
    let mut results = BbSuggestionResults::new(max_results as i32);
    if prev_word.is_empty() {
        return results;
    }
    let mut prev_word_id = dict.get_word_id(prev_word, false);
    if prev_word_id == NOT_A_WORD_ID {
        prev_word_id = dict.get_word_id(prev_word, true);
    }
    if prev_word_id == NOT_A_WORD_ID {
        return results;
    }
    for (target_id, encoded_prob) in dict.iterate_bigrams(prev_word_id) {
        if target_id == NOT_A_WORD_ID || encoded_prob == NOT_A_PROBABILITY {
            continue;
        }
        let Some((cps, unigram_prob)) = dict.get_code_points_and_probability(target_id) else {
            continue;
        };
        if unigram_prob == NOT_A_PROBABILITY {
            continue;
        }
        let combined = compute_probability_for_bigram(unigram_prob, encoded_prob);
        if combined != NOT_A_PROBABILITY {
            results.add_prediction(&cps, combined);
        }
    }
    results
}

/// Pure-Rust `DictionaryUtils::getMaxProbabilityOfExactMatches` over any `SuggestDict`.
pub fn max_probability_of_exact_matches<D: SuggestDict>(dict: &D, word: &[i32]) -> i32 {
    if word.is_empty() {
        return NOT_A_PROBABILITY;
    }
    let mut seq = 1u64;
    let mut current = vec![RustDicNode::new_root(&[], seq)];
    let mut next = Vec::new();

    for &cp in word {
        let base_lower = to_base_lower_case(cp);
        for node in &current {
            if node.is_in_digraph() && node.get_node_code_point() == base_lower {
                let mut cloned = node.clone();
                cloned.advance_digraph_index();
                next.push(cloned);
                continue;
            }
            exact_match_expand_children(dict, base_lower, node, &mut next, &mut seq);
        }
        current.clear();
        core::mem::swap(&mut current, &mut next);
    }

    let mut cache = MultiBigramCache::new();
    let mut max_prob = NOT_A_PROBABILITY;
    for node in &current {
        if !node.is_terminal() {
            continue;
        }
        let attrs = dict.get_word_attributes_in_context(&[], node.word_id, &mut cache);
        if !attrs.is_not_a_word && !attrs.is_blacklisted && attrs.probability > max_prob {
            max_prob = attrs.probability;
        }
    }
    max_prob
}

/// Pure-Rust `DictionaryUtils::getMaxProbabilityOfExactMatches` over `V2DictReader`.
pub fn v2_max_probability_of_exact_matches(dict: &V2DictReader<'_>, word: &[i32]) -> i32 {
    max_probability_of_exact_matches(dict, word)
}

fn exact_match_expand_children<D: SuggestDict>(
    dict: &D,
    input_base_lower: i32,
    parent: &RustDicNode,
    out: &mut Vec<RustDicNode>,
    seq: &mut u64,
) {
    let children = get_all_child_nodes(dict, parent, seq);
    for mut child in children {
        let code_point = to_base_lower_case(child.get_node_code_point());
        if input_base_lower == code_point {
            out.push(child.clone());
        }
        if child.can_be_intentional_omission() {
            exact_match_expand_children(dict, input_base_lower, &child, out, seq);
        }
        if has_digraph_for_code_point(
            dict.header().requires_german_umlaut_processing,
            child.get_node_code_point(),
        ) {
            child.advance_digraph_index();
            if child.get_node_code_point() == input_base_lower {
                child.advance_digraph_index();
                out.push(child);
            }
        }
    }
}

fn has_space_proximity(
    prox_state: &BbProximityInfoState,
    proximity_info: &BbProximityInfo,
    index: i32,
) -> bool {
    if index < 0 {
        return false;
    }
    let idx = index as usize;
    let (Some(&x), Some(&y)) = (
        prox_state.sampled_input_xs.get(idx),
        prox_state.sampled_input_ys.get(idx),
    ) else {
        return false;
    };
    proximity_info.has_space_proximity(x, y)
}

fn get_all_child_nodes<D: SuggestDict>(
    dict: &D,
    dic_node: &RustDicNode,
    seq_counter: &mut u64,
) -> Vec<RustDicNode> {
    if dic_node.is_total_input_size_exceeding_limit() {
        return Vec::new();
    }
    if !dic_node.is_leaving_node() {
        *seq_counter += 1;
        return vec![dic_node.passing_child(*seq_counter)];
    }
    let pt_nodes = dict.read_children(dic_node.children_pos);
    let mut out = Vec::with_capacity(pt_nodes.len());
    for pt in &pt_nodes {
        *seq_counter += 1;
        out.push(dic_node.pt_child(pt, *seq_counter));
    }
    out
}

fn is_proximity_dic_node(prox_state: &BbProximityInfoState, node: &RustDicNode) -> bool {
    let idx = node.input_index;
    if idx < 0 {
        return true;
    }
    let primary = to_base_lower_case(prox_state.get_primary_code_point_at(idx as usize));
    let node_char = to_base_lower_case(node.get_node_code_point());
    primary != node_char
}

#[allow(clippy::too_many_arguments)]
fn add_cost_and_forward<D: SuggestDict>(
    dict: &D,
    proximity_info: &BbProximityInfo,
    prox_state: &BbProximityInfoState,
    input_size: i32,
    correction_type: i32,
    parent: Option<&RustDicNode>,
    node: &mut RustDicNode,
    bigram_cache: &mut MultiBigramCache,
) {
    let spatial_cost = match correction_type {
        CT_OMISSION => {
            if let Some(p) = parent {
                typing_omission_cost(
                    p.is_zero_cost_omission(),
                    p.can_be_intentional_omission(),
                    node.node_cp == p.node_cp,
                    node.depth as i32,
                )
            } else {
                0.0_f32
            }
        }
        CT_ADDITIONAL_PROXIMITY => {
            ADDITIONAL_PROXIMITY_COST + compute_matched_cost(proximity_info, prox_state, node)
        }
        CT_SUBSTITUTION => {
            SUBSTITUTION_COST + compute_matched_cost(proximity_info, prox_state, node)
        }
        CT_NEW_WORD_SPACE_OMISSION => {
            typing_space_omission_cost(dict.header().multiple_word_cost_multiplier)
        }
        CT_MATCH => compute_matched_cost(proximity_info, prox_state, node),
        CT_COMPLETION => typing_completion_cost(node.input_index, input_size),
        CT_TERMINAL => typing_terminal_spatial_cost(
            node.has_multiple_words(),
            node.proximity_correction_count,
            node.edit_correction_count,
        ),
        CT_TERMINAL_INSERTION => typing_terminal_insertion_cost(node.input_index, input_size),
        CT_NEW_WORD_SPACE_SUBSTITUTION => {
            let dist = if node.input_index >= 0 {
                prox_state.get_point_to_key_length(
                    proximity_info,
                    node.input_index,
                    KEYCODE_SPACE,
                )
            } else {
                MAX_VALUE_FOR_WEIGHTING as f32
            };
            typing_space_substitution_cost(dist, dict.header().multiple_word_cost_multiplier)
        }
        CT_INSERTION => {
            if let Some(p) = parent {
                let inserted_idx = p.input_index;
                let prev_cp = if inserted_idx >= 0 {
                    prox_state.get_primary_code_point_at(inserted_idx as usize)
                } else {
                    -1
                };
                let same_cp = prev_cp == node.get_node_code_point();
                let adj = prox_state.exists_adjacent_proximity_chars(inserted_idx);
                let dist = if inserted_idx + 1 >= 0 {
                    prox_state.get_point_to_key_length(
                        proximity_info,
                        inserted_idx + 1,
                        to_base_lower_case(node.get_node_code_point()),
                    )
                } else {
                    0.0_f32
                };
                typing_insertion_cost(same_cp, adj, dist, node.depth as i32)
            } else {
                0.0_f32
            }
        }
        CT_TRANSPOSITION => {
            if let Some(p) = parent {
                let p_idx = p.input_index;
                let dist1 = if p_idx + 1 >= 0 {
                    prox_state.get_point_to_key_length(
                        proximity_info,
                        p_idx + 1,
                        to_base_lower_case(p.get_node_code_point()),
                    )
                } else {
                    0.0_f32
                };
                let dist2 = if p_idx >= 0 {
                    prox_state.get_point_to_key_length(
                        proximity_info,
                        p_idx,
                        to_base_lower_case(node.get_node_code_point()),
                    )
                } else {
                    0.0_f32
                };
                typing_transposition_cost(dist1, dist2)
            } else {
                0.0_f32
            }
        }
        _ => 0.0_f32,
    };

    let lang_cost = match correction_type {
        CT_NEW_WORD_SPACE_OMISSION | CT_NEW_WORD_SPACE_SUBSTITUTION => {
            if let Some(p) = parent {
                compute_bigram_improbability(dict, p, bigram_cache) * DISTANCE_WEIGHT_LANGUAGE
            } else {
                0.0_f32
            }
        }
        CT_TERMINAL => {
            let improb = compute_bigram_improbability(dict, node, bigram_cache);
            typing_terminal_language_cost(improb)
        }
        _ => 0.0_f32,
    };

    let primary_cp = if node.input_index >= 0 {
        prox_state.get_primary_code_point_at(node.input_index as usize)
    } else {
        -1
    };
    let key_idx = proximity_info.get_key_index_of(primary_cp);
    let err_type = typing_error_type(
        correction_type,
        is_proximity_dic_node(prox_state, node),
        node.is_in_digraph(),
        primary_cp,
        node.get_node_code_point(),
        key_idx,
        parent.map(|p| p.can_be_intentional_omission()).unwrap_or(false),
    );

    node.input_index += weighting_forward_input_count(correction_type);
    node.add_cost(spatial_cost, lang_cost, err_type);
    if correction_type == CT_NEW_WORD_SPACE_OMISSION
        && node.normalized_compound_distance_after_first_word >= MAX_VALUE_FOR_WEIGHTING as f32
    {
        node.normalized_compound_distance_after_first_word = node.normalized_compound_distance;
    }
}

fn compute_matched_cost(
    proximity_info: &BbProximityInfo,
    prox_state: &BbProximityInfoState,
    node: &RustDicNode,
) -> f32 {
    let point_idx = node.input_index;
    let norm_sq_len = if point_idx >= 0 {
        prox_state.get_point_to_key_length(
            proximity_info,
            point_idx,
            to_base_lower_case(node.get_node_code_point()),
        )
    } else {
        0.0_f32
    };
    typing_matched_cost(
        prox_state.touch_position_correction_enabled,
        norm_sq_len,
        point_idx,
        is_proximity_dic_node(prox_state, node),
        node.proximity_correction_count,
        node.depth as i32,
        node.has_multiple_words(),
        node.is_first_char_uppercase(),
    )
}

fn compute_bigram_improbability<D: SuggestDict>(
    dict: &D,
    node: &RustDicNode,
    bigram_cache: &mut MultiBigramCache,
) -> f32 {
    let attrs =
        dict.get_word_attributes_in_context(node.prev_word_ids_slice(), node.word_id, bigram_cache);
    bigram_node_improbability(
        node.has_multiple_words(),
        node.is_valid_multiple_word(),
        attrs.probability,
        attrs.is_blacklisted,
        attrs.is_not_a_word,
    )
}

fn weight_child_node<D: SuggestDict>(
    dict: &D,
    proximity_info: &BbProximityInfo,
    prox_state: &BbProximityInfoState,
    input_size: i32,
    node: &mut RustDicNode,
    bigram_cache: &mut MultiBigramCache,
) {
    let ct = if node.is_completion(input_size) {
        CT_COMPLETION
    } else {
        CT_MATCH
    };
    add_cost_and_forward(
        dict,
        proximity_info,
        prox_state,
        input_size,
        ct,
        None,
        node,
        bigram_cache,
    );
}

#[allow(clippy::too_many_arguments)]
fn process_terminal_node<D: SuggestDict>(
    dict: &D,
    proximity_info: &BbProximityInfo,
    prox_state: &BbProximityInfoState,
    input_size: i32,
    node: &RustDicNode,
    terminals: &mut BoundedDicNodeQueue,
    bigram_cache: &mut MultiBigramCache,
) {
    if node.compound_distance(1.0_f32) >= MAX_VALUE_FOR_WEIGHTING as f32 {
        return;
    }
    if !node.is_terminal()
        || node.should_be_filtered_by_safety_net_for_bigram()
        || !node.has_matched_or_proximity_code_points()
    {
        return;
    }
    let mut term = node.clone();
    if term.input_index < input_size {
        add_cost_and_forward(
            dict,
            proximity_info,
            prox_state,
            input_size,
            CT_TERMINAL_INSERTION,
            None,
            &mut term,
            bigram_cache,
        );
    }
    add_cost_and_forward(
        dict,
        proximity_info,
        prox_state,
        input_size,
        CT_TERMINAL,
        None,
        &mut term,
        bigram_cache,
    );
    terminals.push(term);
}

#[allow(clippy::too_many_arguments)]
fn process_expanded_node<D: SuggestDict>(
    dict: &D,
    proximity_info: &BbProximityInfo,
    prox_state: &BbProximityInfoState,
    input_size: i32,
    options: RustSuggestOptions,
    node: &mut RustDicNode,
    next_active: &mut BoundedDicNodeQueue,
    terminals: &mut BoundedDicNodeQueue,
    bigram_cache: &mut MultiBigramCache,
    seq_counter: &mut u64,
) {
    process_terminal_node(
        dict,
        proximity_info,
        prox_state,
        input_size,
        node,
        terminals,
        bigram_cache,
    );
    if node.compound_distance(1.0_f32) < MAX_VALUE_FOR_WEIGHTING as f32 {
        if typing_is_space_omission_terminal(
            options.weight_for_locale,
            node.is_completion(input_size),
            node.is_terminal(),
            node.input_index,
            input_size,
            node.is_total_input_size_exceeding_limit(),
            node.should_be_filtered_by_safety_net_for_bigram(),
        ) {
            create_next_word_node(
                dict,
                proximity_info,
                prox_state,
                options,
                node,
                false,
                next_active,
                bigram_cache,
                seq_counter,
            );
        }
        let allows_look_ahead = !(node.has_multiple_words() && node.is_completion(input_size));
        if node.has_children() && allows_look_ahead {
            next_active.push(node.clone());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn process_omission<D: SuggestDict>(
    dict: &D,
    proximity_info: &BbProximityInfo,
    prox_state: &BbProximityInfoState,
    input_size: i32,
    options: RustSuggestOptions,
    parent: &RustDicNode,
    next_active: &mut BoundedDicNodeQueue,
    terminals: &mut BoundedDicNodeQueue,
    bigram_cache: &mut MultiBigramCache,
    seq_counter: &mut u64,
) {
    let children = get_all_child_nodes(dict, parent, seq_counter);
    for mut child in children {
        add_cost_and_forward(
            dict,
            proximity_info,
            prox_state,
            input_size,
            CT_OMISSION,
            Some(parent),
            &mut child,
            bigram_cache,
        );
        weight_child_node(
            dict,
            proximity_info,
            prox_state,
            input_size,
            &mut child,
            bigram_cache,
        );
        let prox_type = prox_state
            .get_proximity_type(parent.input_index, child.get_node_code_point(), true)
            .0;
        if prox_type != PROX_MATCH_CHAR && prox_type != PROX_PROXIMITY_CHAR {
            continue;
        }
        process_expanded_node(
            dict,
            proximity_info,
            prox_state,
            input_size,
            options,
            &mut child,
            next_active,
            terminals,
            bigram_cache,
            seq_counter,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn process_insertion<D: SuggestDict>(
    dict: &D,
    proximity_info: &BbProximityInfo,
    prox_state: &BbProximityInfoState,
    input_size: i32,
    options: RustSuggestOptions,
    parent: &RustDicNode,
    next_active: &mut BoundedDicNodeQueue,
    terminals: &mut BoundedDicNodeQueue,
    bigram_cache: &mut MultiBigramCache,
    seq_counter: &mut u64,
) {
    let point_idx = parent.input_index;
    if point_idx + 1 < 0 {
        return;
    }
    let next_primary = prox_state.get_primary_code_point_at((point_idx + 1) as usize);
    let children = get_all_child_nodes(dict, parent, seq_counter);
    for mut child in children {
        if next_primary != child.get_node_code_point() {
            continue;
        }
        add_cost_and_forward(
            dict,
            proximity_info,
            prox_state,
            input_size,
            CT_INSERTION,
            Some(parent),
            &mut child,
            bigram_cache,
        );
        process_expanded_node(
            dict,
            proximity_info,
            prox_state,
            input_size,
            options,
            &mut child,
            next_active,
            terminals,
            bigram_cache,
            seq_counter,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn process_transposition<D: SuggestDict>(
    dict: &D,
    proximity_info: &BbProximityInfo,
    prox_state: &BbProximityInfoState,
    input_size: i32,
    options: RustSuggestOptions,
    parent: &RustDicNode,
    next_active: &mut BoundedDicNodeQueue,
    terminals: &mut BoundedDicNodeQueue,
    bigram_cache: &mut MultiBigramCache,
    seq_counter: &mut u64,
) {
    let point_idx = parent.input_index;
    if point_idx < 0 {
        return;
    }
    let children1 = get_all_child_nodes(dict, parent, seq_counter);
    for child1 in &children1 {
        let matched1 = prox_state
            .get_proximity_type(point_idx + 1, child1.get_node_code_point(), true)
            .0;
        if matched1 != PROX_MATCH_CHAR && matched1 != PROX_PROXIMITY_CHAR {
            continue;
        }
        if !child1.has_children() {
            continue;
        }
        let children2 = get_all_child_nodes(dict, child1, seq_counter);
        for mut child2 in children2 {
            let matched2 = prox_state
                .get_proximity_type(point_idx, child2.get_node_code_point(), true)
                .0;
            if matched2 != PROX_MATCH_CHAR && matched2 != PROX_PROXIMITY_CHAR {
                continue;
            }
            add_cost_and_forward(
                dict,
                proximity_info,
                prox_state,
                input_size,
                CT_TRANSPOSITION,
                Some(child1),
                &mut child2,
                bigram_cache,
            );
            process_expanded_node(
                dict,
                proximity_info,
                prox_state,
                input_size,
                options,
                &mut child2,
                next_active,
                terminals,
                bigram_cache,
                seq_counter,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn create_next_word_node<D: SuggestDict>(
    dict: &D,
    proximity_info: &BbProximityInfo,
    prox_state: &BbProximityInfoState,
    options: RustSuggestOptions,
    node: &RustDicNode,
    space_substitution: bool,
    next_active: &mut BoundedDicNodeQueue,
    bigram_cache: &mut MultiBigramCache,
    seq_counter: &mut u64,
) {
    let attrs =
        dict.get_word_attributes_in_context(node.prev_word_ids_slice(), node.word_id, bigram_cache);
    if attrs.probability == NOT_A_PROBABILITY {
        return;
    }
    if should_block_word(
        options.block_offensive_words,
        attrs.is_possibly_offensive,
        node.contained_error_types,
        false,
    ) {
        return;
    }
    if !typing_is_good_to_traverse_next_word(
        node.depth as i32,
        node.is_first_char_uppercase(),
        attrs.probability,
    ) {
        return;
    }
    *seq_counter += 1;
    let mut new_node = RustDicNode::new_root_with_prev_word(node, *seq_counter);
    let ct = if space_substitution {
        CT_NEW_WORD_SPACE_SUBSTITUTION
    } else {
        CT_NEW_WORD_SPACE_OMISSION
    };
    add_cost_and_forward(
        dict,
        proximity_info,
        prox_state,
        prox_state.sampled_input_size as i32,
        ct,
        Some(node),
        &mut new_node,
        bigram_cache,
    );
    if new_node.compound_distance(1.0_f32) < MAX_VALUE_FOR_WEIGHTING as f32 {
        next_active.push(new_node);
    }
}

// ---------- Panic-free C ABI FFI ----------

static RUNTIME_DISPATCH_SUGGEST_COUNT: AtomicU64 = AtomicU64::new(0);
static RUNTIME_DISPATCH_PREDICT_COUNT: AtomicU64 = AtomicU64::new(0);
static RUNTIME_DISPATCH_EXACT_MATCH_COUNT: AtomicU64 = AtomicU64::new(0);

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_v2_reset_runtime_dispatch_counts() {
    RUNTIME_DISPATCH_SUGGEST_COUNT.store(0, AtomicOrdering::Relaxed);
    RUNTIME_DISPATCH_PREDICT_COUNT.store(0, AtomicOrdering::Relaxed);
    RUNTIME_DISPATCH_EXACT_MATCH_COUNT.store(0, AtomicOrdering::Relaxed);
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_v2_get_runtime_dispatch_counts(
    out_suggest: *mut u64,
    out_predict: *mut u64,
    out_exact_match: *mut u64,
) {
    if let Some(p) = unsafe { out_suggest.as_mut() } {
        *p = RUNTIME_DISPATCH_SUGGEST_COUNT.load(AtomicOrdering::Relaxed);
    }
    if let Some(p) = unsafe { out_predict.as_mut() } {
        *p = RUNTIME_DISPATCH_PREDICT_COUNT.load(AtomicOrdering::Relaxed);
    }
    if let Some(p) = unsafe { out_exact_match.as_mut() } {
        *p = RUNTIME_DISPATCH_EXACT_MATCH_COUNT.load(AtomicOrdering::Relaxed);
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn bb_v2_suggest_typing(
    dict_bytes: *const u8,
    dict_len: usize,
    proximity_info: *const BbProximityInfo,
    input_code_points: *const i32,
    input_xs: *const i32,
    input_ys: *const i32,
    input_size: i32,
    prev_word_id: i32,
    weight_of_lang_vs_spatial: f32,
    block_offensive_words: bool,
    weight_for_locale: f32,
    max_results: i32,
) -> *mut BbSuggestionResults {
    RUNTIME_DISPATCH_SUGGEST_COUNT.fetch_add(1, AtomicOrdering::Relaxed);
    let cap = max_results.max(0);
    if dict_bytes.is_null() || dict_len == 0 || input_size <= 0 || input_code_points.is_null() {
        return Box::into_raw(Box::new(BbSuggestionResults::new(cap)));
    }
    let Some(pinfo) = (unsafe { proximity_info.as_ref() }) else {
        return Box::into_raw(Box::new(BbSuggestionResults::new(cap)));
    };
    let bytes = unsafe { core::slice::from_raw_parts(dict_bytes, dict_len) };
    let Some(dict) = V2DictReader::from_bytes(bytes) else {
        return Box::into_raw(Box::new(BbSuggestionResults::new(cap)));
    };
    let n = (input_size as usize).min(MAX_WORD_LENGTH);
    let cps = unsafe { core::slice::from_raw_parts(input_code_points, n) };
    let fallback_coords;
    let xs = if input_xs.is_null() {
        fallback_coords = [NOT_A_COORDINATE; MAX_WORD_LENGTH];
        &fallback_coords[..n]
    } else {
        unsafe { core::slice::from_raw_parts(input_xs, n) }
    };
    let fallback_ys;
    let ys = if input_ys.is_null() {
        fallback_ys = [NOT_A_COORDINATE; MAX_WORD_LENGTH];
        &fallback_ys[..n]
    } else {
        unsafe { core::slice::from_raw_parts(input_ys, n) }
    };
    let opts = RustSuggestOptions {
        block_offensive_words,
        weight_for_locale,
        max_results: cap as usize,
    };
    let res = v2_suggest_typing(
        &dict,
        pinfo,
        cps,
        xs,
        ys,
        prev_word_id,
        weight_of_lang_vs_spatial,
        opts,
    );
    Box::into_raw(Box::new(res))
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_v2_predict_next_words(
    dict_bytes: *const u8,
    dict_len: usize,
    prev_word: *const i32,
    prev_word_len: i32,
    max_results: i32,
) -> *mut BbSuggestionResults {
    RUNTIME_DISPATCH_PREDICT_COUNT.fetch_add(1, AtomicOrdering::Relaxed);
    let cap = max_results.max(0);
    if dict_bytes.is_null() || dict_len == 0 || prev_word.is_null() || prev_word_len <= 0 {
        return Box::into_raw(Box::new(BbSuggestionResults::new(cap)));
    }
    let bytes = unsafe { core::slice::from_raw_parts(dict_bytes, dict_len) };
    let Some(dict) = V2DictReader::from_bytes(bytes) else {
        return Box::into_raw(Box::new(BbSuggestionResults::new(cap)));
    };
    let word = unsafe { core::slice::from_raw_parts(prev_word, prev_word_len as usize) };
    let res = v2_predict_next_words(&dict, word, cap as usize);
    Box::into_raw(Box::new(res))
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_v2_max_probability_of_exact_matches(
    dict_bytes: *const u8,
    dict_len: usize,
    word: *const i32,
    word_len: i32,
) -> i32 {
    RUNTIME_DISPATCH_EXACT_MATCH_COUNT.fetch_add(1, AtomicOrdering::Relaxed);
    if dict_bytes.is_null() || dict_len == 0 || word.is_null() || word_len <= 0 {
        return NOT_A_PROBABILITY;
    }
    let bytes = unsafe { core::slice::from_raw_parts(dict_bytes, dict_len) };
    let Some(dict) = V2DictReader::from_bytes(bytes) else {
        return NOT_A_PROBABILITY;
    };
    let cps = unsafe { core::slice::from_raw_parts(word, word_len as usize) };
    v2_max_probability_of_exact_matches(&dict, cps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defines::MAX_PROXIMITY_CHARS_SIZE;

    fn build_qwerty_proximity() -> BbProximityInfo {
        let rows: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
        let kw = 100;
        let kh = 100;
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        let mut ws = Vec::new();
        let mut hs = Vec::new();
        let mut codes = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            let x_off = match r {
                0 => 0,
                1 => 50,
                _ => 150,
            };
            for (c, ch) in row.chars().enumerate() {
                xs.push(x_off + (c as i32) * kw);
                ys.push((r as i32) * kh);
                ws.push(kw);
                hs.push(kh);
                codes.push(ch as i32);
            }
        }
        // Add space key at bottom
        xs.push(200);
        ys.push(300);
        ws.push(600);
        hs.push(100);
        codes.push(KEYCODE_SPACE);

        let key_count = codes.len();
        let grid_w = 10;
        let grid_h = 4;
        let mut prox_chars = vec![-1i32; grid_w * grid_h * MAX_PROXIMITY_CHARS_SIZE];
        for gy in 0..grid_h {
            for gx in 0..grid_w {
                let cx = gx as i32 * 100 + 50;
                let cy = gy as i32 * 100 + 50;
                let mut dists: Vec<(i64, i32)> = (0..key_count)
                    .map(|k| {
                        let kx = xs[k] + ws[k] / 2;
                        let ky = ys[k] + hs[k] / 2;
                        let d2 = ((cx - kx) as i64).pow(2) + ((cy - ky) as i64).pow(2);
                        (d2, codes[k])
                    })
                    .collect();
                dists.sort_by_key(|&(d, _)| d);
                let base = (gy * grid_w + gx) * MAX_PROXIMITY_CHARS_SIZE;
                for (slot, &(_, cp)) in dists.iter().take(6).enumerate() {
                    prox_chars[base + slot] = cp;
                }
            }
        }

        BbProximityInfo::new(
            1000,
            400,
            grid_w as i32,
            grid_h as i32,
            kw,
            kh,
            &prox_chars,
            key_count as i32,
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

    fn key_coords_for_word(info: &BbProximityInfo, word: &str) -> (Vec<i32>, Vec<i32>, Vec<i32>) {
        let mut cps = Vec::new();
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for ch in word.chars() {
            let cp = ch as i32;
            cps.push(cp);
            let k = info.get_key_index_of(cp);
            if k >= 0 {
                let idx = k as usize;
                xs.push(info.key_x_coords[idx] + info.key_widths[idx] / 2);
                ys.push(info.key_y_coords[idx] + info.key_heights[idx] / 2);
            } else {
                xs.push(-1);
                ys.push(-1);
            }
        }
        (cps, xs, ys)
    }

    #[test]
    fn real_main_id_dict_typing_suggestions_autocorrect_and_predictions() {
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let dict_path = manifest_dir.join("../../app/src/main/assets/dicts/main_id.dict");
        let bytes = std::fs::read(&dict_path).expect("main_id.dict must exist");
        let dict = V2DictReader::from_bytes(&bytes).expect("valid v202 dict");
        let pinfo = build_qwerty_proximity();
        let opts = RustSuggestOptions::default();

        // 1. Exact word "selamat"
        let (cps, xs, ys) = key_coords_for_word(&pinfo, "selamat");
        let res = v2_suggest_typing(&dict, &pinfo, &cps, &xs, &ys, NOT_A_WORD_ID, -1.0, opts)
            .into_sorted_best_first();
        assert!(!res.is_empty());
        assert_eq!(res[0].as_string(), "selamat");

        // 2. Omission typo "selmat" -> should autocorrect to "selamat"
        let (cps, xs, ys) = key_coords_for_word(&pinfo, "selmat");
        let res = v2_suggest_typing(&dict, &pinfo, &cps, &xs, &ys, NOT_A_WORD_ID, -1.0, opts)
            .into_sorted_best_first();
        assert!(
            res.iter().take(3).any(|w| w.as_string() == "selamat"),
            "expected 'selamat' in top 3 for 'selmat', got {:?}",
            res.iter().take(5).map(|w| w.as_string()).collect::<Vec<_>>()
        );

        // 3. Transposition typo "selmaat" -> should suggest "selamat"
        let (cps, xs, ys) = key_coords_for_word(&pinfo, "selmaat");
        let res = v2_suggest_typing(&dict, &pinfo, &cps, &xs, &ys, NOT_A_WORD_ID, -1.0, opts)
            .into_sorted_best_first();
        assert!(
            res.iter().take(3).any(|w| w.as_string() == "selamat"),
            "expected 'selamat' in top 3 for 'selmaat', got {:?}",
            res.iter().take(5).map(|w| w.as_string()).collect::<Vec<_>>()
        );

        // 4. Insertion typo "selaamat" -> should suggest "selamat"
        let (cps, xs, ys) = key_coords_for_word(&pinfo, "selaamat");
        let res = v2_suggest_typing(&dict, &pinfo, &cps, &xs, &ys, NOT_A_WORD_ID, -1.0, opts)
            .into_sorted_best_first();
        assert!(
            res.iter().take(3).any(|w| w.as_string() == "selamat"),
            "expected 'selamat' in top 3 for 'selaamat', got {:?}",
            res.iter().take(5).map(|w| w.as_string()).collect::<Vec<_>>()
        );

        // 5. Prefix completion "indones" -> should suggest "indonesia"
        let (cps, xs, ys) = key_coords_for_word(&pinfo, "indones");
        let res = v2_suggest_typing(&dict, &pinfo, &cps, &xs, &ys, NOT_A_WORD_ID, -1.0, opts)
            .into_sorted_best_first();
        assert!(
            res.iter().take(5).any(|w| w.as_string().to_lowercase() == "indonesia"),
            "expected 'indonesia' for prefix 'indones', got {:?}",
            res.iter().take(5).map(|w| w.as_string()).collect::<Vec<_>>()
        );

        // 6. Multi-word space omission "terimakasih" -> should suggest "terima kasih"
        let (cps, xs, ys) = key_coords_for_word(&pinfo, "terimakasih");
        let res = v2_suggest_typing(&dict, &pinfo, &cps, &xs, &ys, NOT_A_WORD_ID, -1.0, opts)
            .into_sorted_best_first();
        assert!(
            res.iter().take(5).any(|w| w.as_string() == "terima kasih"),
            "expected 'terima kasih' for 'terimakasih', got {:?}",
            res.iter().take(5).map(|w| w.as_string()).collect::<Vec<_>>()
        );

        // 7. Next-word prediction after "terima" -> "kasih"
        let terima_cps: Vec<i32> = "terima".chars().map(|c| c as i32).collect();
        let preds = v2_predict_next_words(&dict, &terima_cps, MAX_RESULTS).into_sorted_best_first();
        assert!(
            preds.iter().take(5).any(|w| w.as_string() == "kasih"),
            "expected 'kasih' after 'terima', got {:?}",
            preds.iter().take(5).map(|w| w.as_string()).collect::<Vec<_>>()
        );

        // 8. Max probability of exact matches (case-insensitive)
        let id_upper: Vec<i32> = "SELAMAT".chars().map(|c| c as i32).collect();
        let p_exact = v2_max_probability_of_exact_matches(&dict, &id_upper);
        assert!(p_exact > 0, "expected positive exact match probability for SELAMAT");

        // 9. FFI runtime dispatch counters + null coordinate safety
        bb_v2_reset_runtime_dispatch_counts();
        let (cps, _, _) = key_coords_for_word(&pinfo, "selamat");
        let ffi_res = bb_v2_suggest_typing(
            bytes.as_ptr(),
            bytes.len(),
            &pinfo as *const BbProximityInfo,
            cps.as_ptr(),
            core::ptr::null(),
            core::ptr::null(),
            cps.len() as i32,
            NOT_A_WORD_ID,
            -1.0,
            true,
            1.0,
            MAX_RESULTS as i32,
        );
        assert!(!ffi_res.is_null());
        let ffi_count = crate::suggest_policy::bb_suggestion_results_count(ffi_res);
        assert!(ffi_count > 0, "expected suggestions even with null touch coordinates");
        crate::suggest_policy::bb_suggestion_results_destroy(ffi_res);

        let ffi_preds = bb_v2_predict_next_words(
            bytes.as_ptr(),
            bytes.len(),
            terima_cps.as_ptr(),
            terima_cps.len() as i32,
            MAX_RESULTS as i32,
        );
        assert!(!ffi_preds.is_null());
        assert!(crate::suggest_policy::bb_suggestion_results_count(ffi_preds) > 0);
        crate::suggest_policy::bb_suggestion_results_destroy(ffi_preds);

        let ffi_exact = bb_v2_max_probability_of_exact_matches(
            bytes.as_ptr(),
            bytes.len(),
            id_upper.as_ptr(),
            id_upper.len() as i32,
        );
        assert_eq!(ffi_exact, p_exact);

        let (mut sc, mut pc, mut ec) = (0u64, 0u64, 0u64);
        bb_v2_get_runtime_dispatch_counts(&mut sc, &mut pc, &mut ec);
        assert_eq!((sc, pc, ec), (1, 1, 1));
    }
}
