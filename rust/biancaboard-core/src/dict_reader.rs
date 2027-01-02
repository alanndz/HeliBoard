// SPDX-License-Identifier: GPL-3.0-only
//! Memory-safe dictionary header parser, Patricia Trie reading primitives, and V2/V202 reader.
//!
//! Migrated from `dictionary/header/{header_read_write_utils.*, header_policy.*}`,
//! `dictionary/structure/pt_common/{patricia_trie_reading_utils.*, dynamic_pt_reading_utils.*,
//! bigram/bigram_list_read_write_utils.*, shortcut/shortcut_list_reading_utils.*}`, and
//! `dictionary/structure/v2/{ver2_patricia_trie_node_reader.*, ver2_pt_node_array_reader.*,
//! patricia_trie_policy.*}`.

use std::collections::BTreeMap;

use crate::char_utils::to_lower_case;
use crate::defines::{
    MAX_VALUE_FOR_WEIGHTING, MAX_WORD_LENGTH, NOT_A_CODE_POINT, NOT_A_DICT_POS, NOT_A_PROBABILITY,
    NOT_A_WORD_ID,
};
use crate::dict_utils::{
    advance_position_to_behind_string, detect_format_version, read_code_point_and_advance,
    read_sint24_and_advance, read_string_and_advance, read_uint16, read_uint24, read_uint32,
    read_uint8, ExtendableBuffer, DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE, FORMAT_UNKNOWN_VERSION,
    FORMAT_VERSION_402, FORMAT_VERSION_403, FORMAT_VERSION_4_ONLY_FOR_TESTING, MAGIC_NUMBER,
};
use crate::os_utils::TimeKeeper;
use crate::probability_utils::{backoff, compute_probability_for_bigram};

// ---------- Header constants ----------
pub const HEADER_MAGIC_NUMBER_SIZE: usize = 4;
pub const HEADER_DICTIONARY_VERSION_SIZE: usize = 2;
pub const HEADER_FLAG_SIZE: usize = 2;
pub const HEADER_SIZE_FIELD_SIZE: usize = 4;
pub const HEADER_OPTIONS_POS: usize = HEADER_MAGIC_NUMBER_SIZE
    + HEADER_DICTIONARY_VERSION_SIZE
    + HEADER_FLAG_SIZE
    + HEADER_SIZE_FIELD_SIZE;

const MAX_ATTRIBUTE_KEY_LENGTH: usize = 256;
const MAX_ATTRIBUTE_VALUE_LENGTH: usize = 2048;

// ---------- PatriciaTrieReadingUtils flags ----------
pub const MASK_CHILDREN_POSITION_TYPE: u8 = 0xC0;
pub const FLAG_CHILDREN_POSITION_TYPE_NOPOSITION: u8 = 0x00;
pub const FLAG_CHILDREN_POSITION_TYPE_ONEBYTE: u8 = 0x40;
pub const FLAG_CHILDREN_POSITION_TYPE_TWOBYTES: u8 = 0x80;
pub const FLAG_CHILDREN_POSITION_TYPE_THREEBYTES: u8 = 0xC0;

pub const FLAG_HAS_MULTIPLE_CHARS: u8 = 0x20;
pub const FLAG_IS_TERMINAL: u8 = 0x10;
pub const FLAG_HAS_SHORTCUT_TARGETS: u8 = 0x08;
pub const FLAG_HAS_BIGRAMS: u8 = 0x04;
pub const FLAG_IS_NOT_A_WORD: u8 = 0x02;
pub const FLAG_IS_POSSIBLY_OFFENSIVE: u8 = 0x01;

// ---------- DynamicPtReadingUtils constants ----------
pub const DICT_OFFSET_INVALID: i32 = 0;
pub const DICT_OFFSET_ZERO_OFFSET: i32 = 0x7FFFFF;

// ---------- BigramListReadWriteUtils flags ----------
pub const BIGRAM_MASK_ADDRESS_TYPE: u8 = 0x30;
pub const BIGRAM_FLAG_ADDRESS_ONEBYTE: u8 = 0x10;
pub const BIGRAM_FLAG_ADDRESS_TWOBYTES: u8 = 0x20;
pub const BIGRAM_FLAG_ADDRESS_THREEBYTES: u8 = 0x30;
pub const BIGRAM_FLAG_OFFSET_NEGATIVE: u8 = 0x40;
pub const BIGRAM_FLAG_HAS_NEXT: u8 = 0x80;
pub const BIGRAM_MASK_PROBABILITY: u8 = 0x0F;

// ---------- ShortcutListReadingUtils flags ----------
pub const SHORTCUT_FLAG_HAS_NEXT: u8 = 0x80;
pub const SHORTCUT_MASK_PROBABILITY: u8 = 0x0F;
pub const SHORTCUT_LIST_SIZE_FIELD_SIZE: usize = 2;

#[inline]
pub const fn pt_is_possibly_offensive(flags: u8) -> bool {
    (flags & FLAG_IS_POSSIBLY_OFFENSIVE) != 0
}
#[inline]
pub const fn pt_is_not_a_word(flags: u8) -> bool {
    (flags & FLAG_IS_NOT_A_WORD) != 0
}
#[inline]
pub const fn pt_is_terminal(flags: u8) -> bool {
    (flags & FLAG_IS_TERMINAL) != 0
}
#[inline]
pub const fn pt_has_shortcut_targets(flags: u8) -> bool {
    (flags & FLAG_HAS_SHORTCUT_TARGETS) != 0
}
#[inline]
pub const fn pt_has_bigrams(flags: u8) -> bool {
    (flags & FLAG_HAS_BIGRAMS) != 0
}
#[inline]
pub const fn pt_has_multiple_chars(flags: u8) -> bool {
    (flags & FLAG_HAS_MULTIPLE_CHARS) != 0
}
#[inline]
pub const fn pt_has_children(flags: u8) -> bool {
    (flags & MASK_CHILDREN_POSITION_TYPE) != FLAG_CHILDREN_POSITION_TYPE_NOPOSITION
}

#[inline]
pub fn read_pt_node_array_size_and_advance(buf: &[u8], pos: &mut usize) -> Option<usize> {
    let first = read_uint8(buf, *pos)?;
    *pos += 1;
    if first < 0x80 {
        Some(first as usize)
    } else {
        let second = read_uint8(buf, *pos)?;
        *pos += 1;
        Some((((first & 0x7F) as usize) << 8) ^ (second as usize))
    }
}

#[inline]
pub fn read_pt_chars_and_advance(
    buf: &[u8],
    flags: u8,
    code_point_table: Option<&[i32]>,
    out: &mut [i32],
    pos: &mut usize,
) -> usize {
    if pt_has_multiple_chars(flags) {
        read_string_and_advance(buf, code_point_table, out, pos)
    } else {
        match read_code_point_and_advance(buf, code_point_table, pos) {
            Some(cp) if cp != NOT_A_CODE_POINT && !out.is_empty() => {
                out[0] = cp;
                1
            }
            _ => 0,
        }
    }
}

#[inline]
pub fn skip_pt_characters(
    buf: &[u8],
    flags: u8,
    max_length: usize,
    code_point_table: Option<&[i32]>,
    pos: &mut usize,
) -> usize {
    if pt_has_multiple_chars(flags) {
        advance_position_to_behind_string(buf, max_length, pos)
    } else if max_length > 0 {
        let _ = read_code_point_and_advance(buf, code_point_table, pos);
        1
    } else {
        0
    }
}

#[inline]
pub fn read_v2_children_pos_and_advance(buf: &[u8], flags: u8, pos: &mut usize) -> i32 {
    let base = *pos as i32;
    let offset = match flags & MASK_CHILDREN_POSITION_TYPE {
        FLAG_CHILDREN_POSITION_TYPE_ONEBYTE => {
            let Some(v) = read_uint8(buf, *pos) else {
                return NOT_A_DICT_POS;
            };
            *pos += 1;
            v as i32
        }
        FLAG_CHILDREN_POSITION_TYPE_TWOBYTES => {
            let Some(v) = read_uint16(buf, *pos) else {
                return NOT_A_DICT_POS;
            };
            *pos += 2;
            v as i32
        }
        FLAG_CHILDREN_POSITION_TYPE_THREEBYTES => {
            let Some(v) = read_uint24(buf, *pos) else {
                return NOT_A_DICT_POS;
            };
            *pos += 3;
            v as i32
        }
        _ => return NOT_A_DICT_POS,
    };
    base.saturating_add(offset)
}

#[inline]
pub fn read_v4_parent_pt_node_pos(parent_offset: i32, pt_node_pos: i32) -> i32 {
    if parent_offset == DICT_OFFSET_INVALID {
        NOT_A_DICT_POS
    } else if parent_offset == DICT_OFFSET_ZERO_OFFSET {
        pt_node_pos
    } else {
        parent_offset.saturating_add(pt_node_pos)
    }
}

#[inline]
pub fn read_v4_children_pos_and_advance(buf: &[u8], pos: &mut usize) -> i32 {
    let base = *pos as i32;
    let Some(offset) = read_sint24_and_advance(buf, pos) else {
        return NOT_A_DICT_POS;
    };
    if offset == DICT_OFFSET_INVALID {
        NOT_A_DICT_POS
    } else if offset == DICT_OFFSET_ZERO_OFFSET {
        base
    } else {
        base.saturating_add(offset)
    }
}

#[inline]
pub fn read_bigram_address_and_advance(buf: &[u8], flags: u8, pos: &mut usize) -> Option<i32> {
    let origin = *pos as i32;
    let offset = match flags & BIGRAM_MASK_ADDRESS_TYPE {
        BIGRAM_FLAG_ADDRESS_ONEBYTE => {
            let v = read_uint8(buf, *pos)? as i32;
            *pos += 1;
            v
        }
        BIGRAM_FLAG_ADDRESS_TWOBYTES => {
            let v = read_uint16(buf, *pos)? as i32;
            *pos += 2;
            v
        }
        BIGRAM_FLAG_ADDRESS_THREEBYTES => {
            let v = read_uint24(buf, *pos)? as i32;
            *pos += 3;
            v
        }
        _ => 0,
    };
    if (flags & BIGRAM_FLAG_OFFSET_NEGATIVE) != 0 {
        Some(origin.saturating_sub(offset))
    } else {
        Some(origin.saturating_add(offset))
    }
}

pub fn read_bigram_entry_and_advance(buf: &[u8], pos: &mut usize) -> Option<(u8, i32)> {
    let flags = read_uint8(buf, *pos)?;
    *pos += 1;
    let target_pos = read_bigram_address_and_advance(buf, flags, pos)?;
    Some((flags, target_pos))
}

pub fn skip_existing_bigrams(buf: &[u8], pos: &mut usize) -> bool {
    loop {
        let Some((flags, _)) = read_bigram_entry_and_advance(buf, pos) else {
            return false;
        };
        if (flags & BIGRAM_FLAG_HAS_NEXT) == 0 {
            return true;
        }
    }
}

pub fn skip_all_shortcuts(buf: &[u8], pos: &mut usize) -> bool {
    let Some(list_size) = read_uint16(buf, *pos) else {
        return false;
    };
    let end = match pos.checked_add(list_size as usize) {
        Some(e) if e <= buf.len() => e,
        _ => return false,
    };
    *pos = end;
    true
}

// ---------- Dictionary Header ----------

pub const MULTIPLE_WORDS_DEMOTION_RATE_KEY: &str = "MULTIPLE_WORDS_DEMOTION_RATE";
pub const REQUIRES_GERMAN_UMLAUT_PROCESSING_KEY: &str = "REQUIRES_GERMAN_UMLAUT_PROCESSING";
pub const IS_DECAYING_DICT_KEY: &str = "USES_FORGETTING_CURVE";
pub const DATE_KEY: &str = "date";
pub const LAST_DECAYED_TIME_KEY: &str = "LAST_DECAYED_TIME";
pub const NGRAM_COUNT_KEYS: [&str; 4] = [
    "UNIGRAM_COUNT",
    "BIGRAM_COUNT",
    "TRIGRAM_COUNT",
    "QUADGRAM_COUNT",
];
pub const MAX_NGRAM_COUNT_KEYS: [&str; 4] = [
    "MAX_UNIGRAM_ENTRY_COUNT",
    "MAX_BIGRAM_ENTRY_COUNT",
    "MAX_TRIGRAM_ENTRY_COUNT",
    "MAX_QUADGRAM_ENTRY_COUNT",
];
pub const DEFAULT_MAX_NGRAM_COUNTS: [i32; 4] = [10000, 30000, 30000, 30000];
pub const EXTENDED_REGION_SIZE_KEY: &str = "EXTENDED_REGION_SIZE";
pub const HAS_HISTORICAL_INFO_KEY: &str = "HAS_HISTORICAL_INFO";
pub const LOCALE_KEY: &str = "locale";
pub const FORGETTING_CURVE_PROBABILITY_VALUES_TABLE_ID_KEY: &str =
    "FORGETTING_CURVE_PROBABILITY_VALUES_TABLE_ID";
pub const DEFAULT_FORGETTING_CURVE_PROBABILITY_VALUES_TABLE_ID: i32 = 3;

#[derive(Debug, Clone)]
pub struct DictHeader {
    pub format_version: i32,
    pub flags: u16,
    pub size: usize,
    pub attributes: BTreeMap<Vec<i32>, Vec<i32>>,
    pub locale: Vec<i32>,
    pub code_point_table: Option<Vec<i32>>,
    pub multiple_word_cost_multiplier: f32,
    pub requires_german_umlaut_processing: bool,
    pub is_decaying_dict: bool,
    pub date: i32,
    pub last_decayed_time: i32,
    pub ngram_counts: [i32; 4],
    pub max_ngram_counts: [i32; 4],
    pub extended_region_size: i32,
    pub has_historical_info_of_words: bool,
    pub forgetting_curve_probability_values_table_id: i32,
}

pub fn ascii_key(s: &str) -> Vec<i32> {
    s.bytes().map(|b| b as i32).collect()
}

pub fn int_to_code_points(val: i32) -> Vec<i32> {
    val.to_string().bytes().map(|b| b as i32).collect()
}

pub fn set_int_attribute(attrs: &mut BTreeMap<Vec<i32>, Vec<i32>>, key: &str, value: i32) {
    attrs.insert(ascii_key(key), int_to_code_points(value));
}

pub fn set_code_point_vector_attribute(
    attrs: &mut BTreeMap<Vec<i32>, Vec<i32>>,
    key: &str,
    value: &[i32],
) {
    attrs.insert(ascii_key(key), value.to_vec());
}

pub fn parse_int_code_points(cps: &[i32], default_value: i32) -> i32 {
    if cps.is_empty() {
        return default_value;
    }
    let mut val: i32 = 0;
    let mut is_neg = false;
    for (i, &cp) in cps.iter().enumerate() {
        if i == 0 && cp == b'-' as i32 {
            is_neg = true;
        } else if (b'0' as i32..=b'9' as i32).contains(&cp) {
            val = val.saturating_mul(10).saturating_add(cp - b'0' as i32);
        } else {
            return default_value;
        }
    }
    if is_neg {
        val.saturating_neg()
    } else {
        val
    }
}

fn read_int_from_map(attrs: &BTreeMap<Vec<i32>, Vec<i32>>, key: &str, default_value: i32) -> i32 {
    attrs
        .get(&ascii_key(key))
        .map(|v| parse_int_code_points(v, default_value))
        .unwrap_or(default_value)
}

fn read_bool_from_map(attrs: &BTreeMap<Vec<i32>, Vec<i32>>, key: &str, default_value: bool) -> bool {
    let default_int = if default_value { 1 } else { 0 };
    read_int_from_map(attrs, key, default_int) != 0
}

fn read_ngram_counts_from_map(attrs: &BTreeMap<Vec<i32>, Vec<i32>>) -> [i32; 4] {
    let mut counts = [0i32; 4];
    for i in 0..4 {
        counts[i] = read_int_from_map(attrs, NGRAM_COUNT_KEYS[i], 0);
    }
    counts
}

fn read_max_ngram_counts_from_map(attrs: &BTreeMap<Vec<i32>, Vec<i32>>) -> [i32; 4] {
    let mut counts = [0i32; 4];
    for i in 0..4 {
        counts[i] = read_int_from_map(attrs, MAX_NGRAM_COUNT_KEYS[i], DEFAULT_MAX_NGRAM_COUNTS[i]);
    }
    counts
}

impl DictHeader {
    pub fn parse(buf: &[u8]) -> Option<Self> {
        let format_version = detect_format_version(buf);
        if format_version == FORMAT_UNKNOWN_VERSION {
            return None;
        }
        let flags = read_uint16(buf, HEADER_MAGIC_NUMBER_SIZE + HEADER_DICTIONARY_VERSION_SIZE)?;
        let size = read_uint32(
            buf,
            HEADER_MAGIC_NUMBER_SIZE + HEADER_DICTIONARY_VERSION_SIZE + HEADER_FLAG_SIZE,
        )? as usize;
        if size < HEADER_OPTIONS_POS || size > buf.len() {
            return None;
        }

        let header_slice = &buf[..size];
        let mut attributes = BTreeMap::new();
        let mut pos = HEADER_OPTIONS_POS;
        let mut key_buf = [0i32; MAX_ATTRIBUTE_KEY_LENGTH];
        let mut val_buf = vec![0i32; MAX_ATTRIBUTE_VALUE_LENGTH];

        while pos < size {
            let prev_pos = pos;
            let key_len = read_string_and_advance(header_slice, None, &mut key_buf, &mut pos);
            let val_len = read_string_and_advance(header_slice, None, &mut val_buf, &mut pos);
            if pos == prev_pos {
                break;
            }
            attributes.insert(key_buf[..key_len].to_vec(), val_buf[..val_len].to_vec());
        }

        let locale = attributes
            .get(&ascii_key(LOCALE_KEY))
            .cloned()
            .unwrap_or_default();
        let code_point_table = attributes.get(&ascii_key("codePointTable")).cloned();

        let demotion_rate = read_int_from_map(&attributes, MULTIPLE_WORDS_DEMOTION_RATE_KEY, 100);
        let multiple_word_cost_multiplier = if demotion_rate <= 0 {
            MAX_VALUE_FOR_WEIGHTING as f32
        } else {
            100.0_f32 / (demotion_rate as f32)
        };

        let requires_german_umlaut_processing =
            read_bool_from_map(&attributes, REQUIRES_GERMAN_UMLAUT_PROCESSING_KEY, false);
        let now = TimeKeeper::peek_current_time();
        let is_decaying_dict = read_bool_from_map(&attributes, IS_DECAYING_DICT_KEY, false);
        let date = read_int_from_map(&attributes, DATE_KEY, now);
        let last_decayed_time = read_int_from_map(&attributes, LAST_DECAYED_TIME_KEY, now);
        let ngram_counts = read_ngram_counts_from_map(&attributes);
        let max_ngram_counts = read_max_ngram_counts_from_map(&attributes);
        let extended_region_size = read_int_from_map(&attributes, EXTENDED_REGION_SIZE_KEY, 0);
        let has_historical_info_of_words =
            read_bool_from_map(&attributes, HAS_HISTORICAL_INFO_KEY, false);
        let forgetting_curve_probability_values_table_id = read_int_from_map(
            &attributes,
            FORGETTING_CURVE_PROBABILITY_VALUES_TABLE_ID_KEY,
            DEFAULT_FORGETTING_CURVE_PROBABILITY_VALUES_TABLE_ID,
        );

        Some(Self {
            format_version,
            flags,
            size,
            attributes,
            locale,
            code_point_table,
            multiple_word_cost_multiplier,
            requires_german_umlaut_processing,
            is_decaying_dict,
            date,
            last_decayed_time,
            ngram_counts,
            max_ngram_counts,
            extended_region_size,
            has_historical_info_of_words,
            forgetting_curve_probability_values_table_id,
        })
    }

    pub fn new_for_creation(
        format_version: i32,
        locale: Vec<i32>,
        attributes: BTreeMap<Vec<i32>, Vec<i32>>,
    ) -> Self {
        let code_point_table = attributes.get(&ascii_key("codePointTable")).cloned();
        let demotion_rate = read_int_from_map(&attributes, MULTIPLE_WORDS_DEMOTION_RATE_KEY, 100);
        let multiple_word_cost_multiplier = if demotion_rate <= 0 {
            MAX_VALUE_FOR_WEIGHTING as f32
        } else {
            100.0_f32 / (demotion_rate as f32)
        };
        let requires_german_umlaut_processing =
            read_bool_from_map(&attributes, REQUIRES_GERMAN_UMLAUT_PROCESSING_KEY, false);
        let now = TimeKeeper::peek_current_time();
        let is_decaying_dict = read_bool_from_map(&attributes, IS_DECAYING_DICT_KEY, false);
        let date = read_int_from_map(&attributes, DATE_KEY, now);
        // Matches HeaderPolicy constructor: mLastDecayedTime reads DATE_KEY
        let last_decayed_time = read_int_from_map(&attributes, DATE_KEY, now);
        let ngram_counts = read_ngram_counts_from_map(&attributes);
        let max_ngram_counts = read_max_ngram_counts_from_map(&attributes);
        let has_historical_info_of_words =
            read_bool_from_map(&attributes, HAS_HISTORICAL_INFO_KEY, false);
        let forgetting_curve_probability_values_table_id = read_int_from_map(
            &attributes,
            FORGETTING_CURVE_PROBABILITY_VALUES_TABLE_ID_KEY,
            DEFAULT_FORGETTING_CURVE_PROBABILITY_VALUES_TABLE_ID,
        );

        Self {
            format_version,
            flags: 0,
            size: 0,
            attributes,
            locale,
            code_point_table,
            multiple_word_cost_multiplier,
            requires_german_umlaut_processing,
            is_decaying_dict,
            date,
            last_decayed_time,
            ngram_counts,
            max_ngram_counts,
            extended_region_size: 0,
            has_historical_info_of_words,
            forgetting_curve_probability_values_table_id,
        }
    }

    #[inline]
    pub fn is_valid(&self) -> bool {
        !self.is_decaying_dict || self.has_historical_info_of_words
    }

    #[inline]
    pub fn supports_beginning_of_sentence(&self) -> bool {
        self.format_version >= FORMAT_VERSION_402
    }

    #[inline]
    pub fn should_boost_exact_matches(&self) -> bool {
        !self.is_decaying_dict
    }

    pub fn fill_in_header(
        &self,
        updates_last_decayed_time: bool,
        entry_counts: &[i32; 4],
        extended_region_size: i32,
        out_attrs: &mut BTreeMap<Vec<i32>, Vec<i32>>,
    ) {
        // Matches AllNgramTypes::ASCENDING = { Unigram, Bigram, Trigram }
        for i in 0..3 {
            set_int_attribute(out_attrs, NGRAM_COUNT_KEYS[i], entry_counts[i]);
        }
        set_int_attribute(out_attrs, EXTENDED_REGION_SIZE_KEY, extended_region_size);
        let now = TimeKeeper::peek_current_time();
        set_int_attribute(out_attrs, DATE_KEY, now);
        set_code_point_vector_attribute(out_attrs, LOCALE_KEY, &self.locale);
        if updates_last_decayed_time {
            set_int_attribute(out_attrs, LAST_DECAYED_TIME_KEY, now);
        }
    }

    pub fn fill_in_and_write_to_buffer(
        &self,
        updates_last_decayed_time: bool,
        entry_counts: &[i32; 4],
        extended_region_size: i32,
    ) -> Option<ExtendableBuffer> {
        if !matches!(
            self.format_version,
            FORMAT_VERSION_4_ONLY_FOR_TESTING | FORMAT_VERSION_402 | FORMAT_VERSION_403
        ) {
            return None;
        }
        let mut attrs_to_write = self.attributes.clone();
        self.fill_in_header(
            updates_last_decayed_time,
            entry_counts,
            extended_region_size,
            &mut attrs_to_write,
        );

        let mut buf = ExtendableBuffer::new(DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE);
        let mut pos = 0usize;
        if !buf.write_uint_and_advance(MAGIC_NUMBER, HEADER_MAGIC_NUMBER_SIZE, &mut pos) {
            return None;
        }
        if !buf.write_uint_and_advance(
            self.format_version as u32,
            HEADER_DICTIONARY_VERSION_SIZE,
            &mut pos,
        ) {
            return None;
        }
        if !buf.write_uint_and_advance(self.flags as u32, HEADER_FLAG_SIZE, &mut pos) {
            return None;
        }
        let mut header_size_field_pos = pos;
        if !buf.write_uint_and_advance(0, HEADER_SIZE_FIELD_SIZE, &mut pos) {
            return None;
        }
        for (k, v) in &attrs_to_write {
            if k.is_empty() || v.is_empty() {
                continue;
            }
            if !buf.write_code_points_and_advance(k, true, &mut pos) {
                return None;
            }
            if !buf.write_code_points_and_advance(v, true, &mut pos) {
                return None;
            }
        }
        let final_size = u32::try_from(pos).ok()?;
        if !buf.write_uint_and_advance(
            final_size,
            HEADER_SIZE_FIELD_SIZE,
            &mut header_size_field_pos,
        ) {
            return None;
        }
        Some(buf)
    }

    pub fn get_attribute_ascii(&self, key: &str) -> Option<String> {
        let v = self.attributes.get(&ascii_key(key))?;
        Some(
            v.iter()
                .filter_map(|&cp| u32::try_from(cp).ok().and_then(char::from_u32))
                .collect(),
        )
    }

    pub fn get_int_attribute(&self, key: &str, default_value: i32) -> i32 {
        read_int_from_map(&self.attributes, key, default_value)
    }
}

// ---------- V2/V202 Patricia Trie Node & Zero-Copy Dictionary Reader ----------

#[derive(Debug, Clone)]
pub struct V2PtNode {
    pub head_pos: i32,
    pub flags: u8,
    pub code_points: [i32; MAX_WORD_LENGTH],
    pub code_point_count: usize,
    pub probability: i32,
    pub children_pos: i32,
    pub shortcut_pos: i32,
    pub bigram_pos: i32,
    pub sibling_pos: i32,
}

impl V2PtNode {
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
    pub fn code_points_slice(&self) -> &[i32] {
        &self.code_points[..self.code_point_count]
    }
}

/// Safe, bounds-checked, zero-copy reader for Version 202 binary dictionaries (`main_*.dict`).
pub struct V2DictReader<'a> {
    pub header: DictHeader,
    pub body: &'a [u8],
}

impl<'a> V2DictReader<'a> {
    pub fn from_bytes(buf: &'a [u8]) -> Option<Self> {
        let header = DictHeader::parse(buf)?;
        if header.size > buf.len() {
            return None;
        }
        Some(Self {
            body: &buf[header.size..],
            header,
        })
    }

    pub fn code_point_table(&self) -> Option<&[i32]> {
        self.header.code_point_table.as_deref()
    }

    pub fn read_pt_node(&self, pt_node_pos: i32) -> Option<V2PtNode> {
        read_v2_pt_node_info(self.body, pt_node_pos, self.code_point_table())
    }

    pub fn read_children_nodes(&self, pt_node_array_pos: i32) -> Vec<V2PtNode> {
        let mut nodes = Vec::new();
        if pt_node_array_pos < 0 || (pt_node_array_pos as usize) >= self.body.len() {
            return nodes;
        }
        let mut pos = pt_node_array_pos as usize;
        let Some(count) = read_pt_node_array_size_and_advance(self.body, &mut pos) else {
            return nodes;
        };
        nodes.reserve(count.min(256));
        for _ in 0..count {
            let Some(node) = self.read_pt_node(pos as i32) else {
                break;
            };
            let next = node.sibling_pos;
            nodes.push(node);
            if next <= pos as i32 || (next as usize) > self.body.len() {
                break;
            }
            pos = next as usize;
        }
        nodes
    }

    /// Exact word lookup returning terminal PtNode offset (`word_id`) or `NOT_A_WORD_ID`.
    pub fn get_word_id(&self, word: &[i32], force_lower_case_search: bool) -> i32 {
        v2_get_word_id(self.body, self.code_point_table(), word, force_lower_case_search)
    }

    /// Reverse lookup from `word_id` (terminal PtNode offset) to `(code_points, unigram_probability)`.
    pub fn get_code_points_and_probability(&self, word_id: i32) -> Option<(Vec<i32>, i32)> {
        let mut out = [0i32; MAX_WORD_LENGTH];
        let mut prob = NOT_A_PROBABILITY;
        let len = v2_get_code_points_and_probability(
            self.body,
            self.code_point_table(),
            word_id,
            &mut out,
            Some(&mut prob),
        );
        if len == 0 {
            None
        } else {
            Some((out[..len].to_vec(), prob))
        }
    }

    /// Returns unigram probability for `word_id` (respecting `is_not_a_word`).
    pub fn get_unigram_probability(&self, word_id: i32) -> i32 {
        if word_id == NOT_A_WORD_ID {
            return NOT_A_PROBABILITY;
        }
        let Some(node) = self.read_pt_node(word_id) else {
            return NOT_A_PROBABILITY;
        };
        if node.is_not_a_word() || node.probability == NOT_A_PROBABILITY {
            NOT_A_PROBABILITY
        } else {
            backoff(node.probability)
        }
    }

    /// Returns all `(target_word_id, encoded_bigram_prob)` entries for `prev_word_id`.
    pub fn iterate_bigrams(&self, prev_word_id: i32) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        if prev_word_id == NOT_A_WORD_ID {
            return out;
        }
        let Some(prev_node) = self.read_pt_node(prev_word_id) else {
            return out;
        };
        if prev_node.bigram_pos == NOT_A_DICT_POS || prev_node.bigram_pos < 0 {
            return out;
        }
        let mut pos = prev_node.bigram_pos as usize;
        let mut guard = 0usize;
        while guard < 10_000 {
            guard += 1;
            let Some((flags, target_pos)) = read_bigram_entry_and_advance(self.body, &mut pos)
            else {
                break;
            };
            let prob = (flags & BIGRAM_MASK_PROBABILITY) as i32;
            out.push((target_pos, prob));
            if (flags & BIGRAM_FLAG_HAS_NEXT) == 0 {
                break;
            }
        }
        out
    }

    /// Returns combined bigram probability for `(prev_word_id, word_id)` or `NOT_A_PROBABILITY`.
    pub fn get_bigram_probability(&self, prev_word_id: i32, word_id: i32) -> i32 {
        if word_id == NOT_A_WORD_ID {
            return NOT_A_PROBABILITY;
        }
        let Some(node) = self.read_pt_node(word_id) else {
            return NOT_A_PROBABILITY;
        };
        if node.is_not_a_word() || node.probability == NOT_A_PROBABILITY {
            return NOT_A_PROBABILITY;
        }
        for (target_id, encoded_bigram_prob) in self.iterate_bigrams(prev_word_id) {
            if target_id == word_id && encoded_bigram_prob != NOT_A_PROBABILITY {
                return compute_probability_for_bigram(node.probability, encoded_bigram_prob);
            }
        }
        NOT_A_PROBABILITY
    }

    /// Returns all `(target_code_points, shortcut_prob)` entries for `word_id`.
    pub fn get_shortcuts(&self, word_id: i32) -> Vec<(Vec<i32>, i32)> {
        let mut out = Vec::new();
        if word_id == NOT_A_WORD_ID {
            return out;
        }
        let Some(node) = self.read_pt_node(word_id) else {
            return out;
        };
        if node.shortcut_pos == NOT_A_DICT_POS || node.shortcut_pos < 0 {
            return out;
        }
        let mut pos = node.shortcut_pos as usize;
        if read_uint16(self.body, pos).is_none() {
            return out;
        }
        pos += SHORTCUT_LIST_SIZE_FIELD_SIZE;
        let mut buf = [0i32; MAX_WORD_LENGTH];
        let mut guard = 0usize;
        while guard < 1000 {
            guard += 1;
            let Some(flags) = read_uint8(self.body, pos) else {
                break;
            };
            pos += 1;
            let len = read_string_and_advance(self.body, None, &mut buf, &mut pos);
            let prob = (flags & SHORTCUT_MASK_PROBABILITY) as i32;
            out.push((buf[..len].to_vec(), prob));
            if (flags & SHORTCUT_FLAG_HAS_NEXT) == 0 {
                break;
            }
        }
        out
    }
}

pub fn read_v2_pt_node_info(
    body: &[u8],
    pt_node_pos: i32,
    code_point_table: Option<&[i32]>,
) -> Option<V2PtNode> {
    if pt_node_pos < 0 || (pt_node_pos as usize) >= body.len() {
        return None;
    }
    let mut pos = pt_node_pos as usize;
    let flags = read_uint8(body, pos)?;
    pos += 1;

    let mut code_points = [0i32; MAX_WORD_LENGTH];
    let code_point_count =
        read_pt_chars_and_advance(body, flags, code_point_table, &mut code_points, &mut pos);

    let probability = if pt_is_terminal(flags) {
        let p = read_uint8(body, pos)? as i32;
        pos += 1;
        p
    } else {
        NOT_A_PROBABILITY
    };

    let children_pos = if pt_has_children(flags) {
        read_v2_children_pos_and_advance(body, flags, &mut pos)
    } else {
        NOT_A_DICT_POS
    };

    let shortcut_pos = if pt_has_shortcut_targets(flags) {
        let sp = pos as i32;
        if !skip_all_shortcuts(body, &mut pos) {
            return None;
        }
        sp
    } else {
        NOT_A_DICT_POS
    };

    let bigram_pos = if pt_has_bigrams(flags) {
        let bp = pos as i32;
        if !skip_existing_bigrams(body, &mut pos) {
            return None;
        }
        bp
    } else {
        NOT_A_DICT_POS
    };

    Some(V2PtNode {
        head_pos: pt_node_pos,
        flags,
        code_points,
        code_point_count,
        probability,
        children_pos,
        shortcut_pos,
        bigram_pos,
        sibling_pos: pos as i32,
    })
}

pub fn v2_get_word_id(
    body: &[u8],
    code_point_table: Option<&[i32]>,
    word: &[i32],
    force_lower_case_search: bool,
) -> i32 {
    if word.is_empty() || body.is_empty() {
        return NOT_A_WORD_ID;
    }
    let search: Vec<i32> = if force_lower_case_search {
        word.iter().map(|&c| to_lower_case(c)).collect()
    } else {
        word.to_vec()
    };

    let mut matched = 0usize;
    let mut array_pos = 0usize;

    for _depth in 0..=word.len() {
        if array_pos >= body.len() {
            return NOT_A_WORD_ID;
        }
        let mut pos = array_pos;
        let Some(node_count) = read_pt_node_array_size_and_advance(body, &mut pos) else {
            return NOT_A_WORD_ID;
        };

        let mut descended = false;
        for _ in 0..node_count {
            let Some(node) = read_v2_pt_node_info(body, pos as i32, code_point_table) else {
                return NOT_A_WORD_ID;
            };
            let next_sibling = node.sibling_pos as usize;

            if node.code_point_count > 0
                && matched + node.code_point_count <= search.len()
                && node.code_points[0] == search[matched]
            {
                for j in 1..node.code_point_count {
                    if node.code_points[j] != search[matched + j] {
                        return NOT_A_WORD_ID;
                    }
                }
                matched += node.code_point_count;
                if matched == search.len() {
                    return if node.is_terminal() {
                        node.head_pos
                    } else {
                        NOT_A_WORD_ID
                    };
                }
                if !node.has_children() || node.children_pos < 0 {
                    return NOT_A_WORD_ID;
                }
                array_pos = node.children_pos as usize;
                descended = true;
                break;
            }
            if next_sibling <= pos {
                return NOT_A_WORD_ID;
            }
            pos = next_sibling;
        }
        if !descended {
            return NOT_A_WORD_ID;
        }
    }
    NOT_A_WORD_ID
}

pub fn v2_get_code_points_and_probability(
    body: &[u8],
    code_point_table: Option<&[i32]>,
    word_id: i32,
    out_code_points: &mut [i32],
    mut out_unigram_prob: Option<&mut i32>,
) -> usize {
    if let Some(p) = out_unigram_prob.as_deref_mut() {
        *p = NOT_A_PROBABILITY;
    }
    if word_id < 0 || (word_id as usize) >= body.len() || out_code_points.is_empty() {
        return 0;
    }
    let pt_node_pos = word_id;
    let max_len = out_code_points.len();
    let mut pos: usize = 0;
    let mut word_pos: usize = 0;

    for _ in 0..max_len {
        if pos >= body.len() {
            return 0;
        }
        let mut last_candidate_pos: Option<usize> = None;
        let Some(mut pt_node_count) = read_pt_node_array_size_and_advance(body, &mut pos) else {
            return 0;
        };

        while pt_node_count > 0 {
            let start_pos = pos;
            if pos >= body.len() {
                return 0;
            }
            let Some(flags) = read_uint8(body, pos) else {
                return 0;
            };
            pos += 1;
            let Some(first_ch) = read_code_point_and_advance(body, code_point_table, &mut pos)
            else {
                return 0;
            };

            if pt_node_pos == start_pos as i32 {
                if word_pos >= max_len {
                    return 0;
                }
                out_code_points[word_pos] = first_ch;
                word_pos += 1;
                if pt_has_multiple_chars(flags) {
                    let mut guard = max_len;
                    while guard > 0 {
                        guard -= 1;
                        match read_code_point_and_advance(body, code_point_table, &mut pos) {
                            Some(nc) if nc != NOT_A_CODE_POINT => {
                                if word_pos < max_len {
                                    out_code_points[word_pos] = nc;
                                    word_pos += 1;
                                }
                            }
                            _ => break,
                        }
                    }
                }
                if let Some(prob_out) = out_unigram_prob.as_deref_mut() {
                    if let Some(p) = read_uint8(body, pos) {
                        *prob_out = p as i32;
                    }
                }
                return word_pos;
            }

            if pt_has_multiple_chars(flags) {
                skip_pt_characters(body, flags, MAX_WORD_LENGTH, code_point_table, &mut pos);
            }
            if pt_is_terminal(flags) {
                pos += 1;
            }
            let has_children = pt_has_children(flags);
            let found = if has_children {
                let mut cur_pos = pos;
                let children_pos = read_v2_children_pos_and_advance(body, flags, &mut cur_pos);
                if children_pos > pt_node_pos {
                    true
                } else if pt_node_count <= 1 {
                    last_candidate_pos = Some(start_pos);
                    true
                } else {
                    false
                }
            } else {
                pt_node_count <= 1
            };

            if found {
                if let Some(mut cand_pos) = last_candidate_pos {
                    let Some(last_flags) = read_uint8(body, cand_pos) else {
                        return 0;
                    };
                    cand_pos += 1;
                    let Some(last_ch) =
                        read_code_point_and_advance(body, code_point_table, &mut cand_pos)
                    else {
                        return 0;
                    };
                    if word_pos >= max_len {
                        return 0;
                    }
                    out_code_points[word_pos] = last_ch;
                    word_pos += 1;
                    if pt_has_multiple_chars(last_flags) {
                        let mut guard = max_len;
                        while guard > 0 {
                            guard -= 1;
                            match read_code_point_and_advance(body, code_point_table, &mut cand_pos)
                            {
                                Some(nc) if nc != NOT_A_CODE_POINT => {
                                    if word_pos < max_len {
                                        out_code_points[word_pos] = nc;
                                        word_pos += 1;
                                    }
                                }
                                _ => break,
                            }
                        }
                    }
                    if pt_is_terminal(last_flags) {
                        cand_pos += 1;
                    }
                    let next_pos =
                        read_v2_children_pos_and_advance(body, last_flags, &mut cand_pos);
                    if next_pos < 0 {
                        return 0;
                    }
                    pos = next_pos as usize;
                    break;
                } else {
                    if has_children {
                        let _ = read_v2_children_pos_and_advance(body, flags, &mut pos);
                    }
                    if pt_has_shortcut_targets(flags) && !skip_all_shortcuts(body, &mut pos) {
                        return 0;
                    }
                    if pt_has_bigrams(flags) && !skip_existing_bigrams(body, &mut pos) {
                        return 0;
                    }
                }
            } else {
                if has_children {
                    last_candidate_pos = Some(start_pos);
                }
                if has_children {
                    let _ = read_v2_children_pos_and_advance(body, flags, &mut pos);
                }
                if pt_has_shortcut_targets(flags) && !skip_all_shortcuts(body, &mut pos) {
                    return 0;
                }
                if pt_has_bigrams(flags) && !skip_existing_bigrams(body, &mut pos) {
                    return 0;
                }
            }
            pt_node_count -= 1;
        }
    }
    0
}

// ---------- Panic-free C ABI FFI ----------

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_header_get_size(dict_buf: *const u8) -> i32 {
    if dict_buf.is_null() {
        return 0;
    }
    let slice = unsafe { core::slice::from_raw_parts(dict_buf, HEADER_OPTIONS_POS) };
    read_uint32(
        slice,
        HEADER_MAGIC_NUMBER_SIZE + HEADER_DICTIONARY_VERSION_SIZE + HEADER_FLAG_SIZE,
    )
    .unwrap_or(0) as i32
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_header_get_flags(dict_buf: *const u8) -> u16 {
    if dict_buf.is_null() {
        return 0;
    }
    let slice = unsafe { core::slice::from_raw_parts(dict_buf, HEADER_OPTIONS_POS) };
    read_uint16(slice, HEADER_MAGIC_NUMBER_SIZE + HEADER_DICTIONARY_VERSION_SIZE).unwrap_or(0)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_header_parse_int_code_points(
    code_points: *const i32,
    len: i32,
    default_value: i32,
) -> i32 {
    if code_points.is_null() || len <= 0 {
        return default_value;
    }
    let slice = unsafe { core::slice::from_raw_parts(code_points, len as usize) };
    parse_int_code_points(slice, default_value)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_pt_get_node_array_size_and_advance(
    buffer: *const u8,
    pos: *mut i32,
) -> i32 {
    if buffer.is_null() || pos.is_null() {
        return 0;
    }
    let p = unsafe { *pos };
    if p < 0 {
        return 0;
    }
    let base = unsafe { buffer.add(p as usize) };
    let first = unsafe { *base };
    if first < 0x80 {
        unsafe {
            *pos = p.saturating_add(1);
        }
        first as i32
    } else {
        let second = unsafe { *base.add(1) };
        unsafe {
            *pos = p.saturating_add(2);
        }
        (((first & 0x7F) as i32) << 8) ^ (second as i32)
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_pt_read_children_pos_and_advance(
    buffer: *const u8,
    flags: u8,
    pos: *mut i32,
) -> i32 {
    if buffer.is_null() || pos.is_null() {
        return NOT_A_DICT_POS;
    }
    let p = unsafe { *pos };
    if p < 0 {
        return NOT_A_DICT_POS;
    }
    let base = unsafe { buffer.add(p as usize) };
    let (offset, step) = match flags & MASK_CHILDREN_POSITION_TYPE {
        FLAG_CHILDREN_POSITION_TYPE_ONEBYTE => (unsafe { *base } as i32, 1i32),
        FLAG_CHILDREN_POSITION_TYPE_TWOBYTES => {
            let s = unsafe { core::slice::from_raw_parts(base, 2) };
            (read_uint16(s, 0).unwrap_or(0) as i32, 2i32)
        }
        FLAG_CHILDREN_POSITION_TYPE_THREEBYTES => {
            let s = unsafe { core::slice::from_raw_parts(base, 3) };
            (read_uint24(s, 0).unwrap_or(0) as i32, 3i32)
        }
        _ => return NOT_A_DICT_POS,
    };
    unsafe {
        *pos = p.saturating_add(step);
    }
    p.saturating_add(offset)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_dyn_pt_get_parent_pos(parent_offset: i32, pt_node_pos: i32) -> i32 {
    read_v4_parent_pt_node_pos(parent_offset, pt_node_pos)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_dyn_pt_read_children_pos_and_advance(
    buffer: *const u8,
    pos: *mut i32,
) -> i32 {
    if buffer.is_null() || pos.is_null() {
        return NOT_A_DICT_POS;
    }
    let p = unsafe { *pos };
    if p < 0 {
        return NOT_A_DICT_POS;
    }
    let slice = unsafe { core::slice::from_raw_parts(buffer.add(p as usize), 3) };
    let mut local = 0usize;
    let res = read_v4_children_pos_and_advance(slice, &mut local);
    unsafe {
        *pos = p.saturating_add(local as i32);
    }
    if res == NOT_A_DICT_POS {
        NOT_A_DICT_POS
    } else {
        p.saturating_add(res)
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_bigram_get_entry_and_advance(
    buffer: *const u8,
    buf_len: usize,
    out_flags: *mut u8,
    out_target_pos: *mut i32,
    pos: *mut i32,
) -> bool {
    if buffer.is_null() || pos.is_null() {
        return false;
    }
    let p = unsafe { *pos };
    if p < 0 || (p as usize) >= buf_len {
        return false;
    }
    let slice = unsafe { core::slice::from_raw_parts(buffer, buf_len) };
    let mut local = p as usize;
    let Some((flags, target_pos)) = read_bigram_entry_and_advance(slice, &mut local) else {
        return false;
    };
    if let Some(f) = unsafe { out_flags.as_mut() } {
        *f = flags;
    }
    if let Some(t) = unsafe { out_target_pos.as_mut() } {
        *t = target_pos;
    }
    unsafe {
        *pos = local as i32;
    }
    true
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_bigram_skip_all(buffer: *const u8, buf_len: usize, pos: *mut i32) -> bool {
    if buffer.is_null() || pos.is_null() {
        return false;
    }
    let p = unsafe { *pos };
    if p < 0 || (p as usize) >= buf_len {
        return false;
    }
    let slice = unsafe { core::slice::from_raw_parts(buffer, buf_len) };
    let mut local = p as usize;
    if skip_existing_bigrams(slice, &mut local) {
        unsafe {
            *pos = local as i32;
        }
        true
    } else {
        false
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn bb_v2_read_pt_node_info(
    body: *const u8,
    body_len: usize,
    pt_node_pos: i32,
    code_point_table: *const i32,
    code_point_table_len: i32,
    out_flags: *mut u8,
    out_code_point_count: *mut i32,
    out_code_points: *mut i32,
    out_probability: *mut i32,
    out_children_pos: *mut i32,
    out_shortcut_pos: *mut i32,
    out_bigram_pos: *mut i32,
    out_sibling_pos: *mut i32,
) -> bool {
    if body.is_null() || body_len == 0 {
        return false;
    }
    let slice = unsafe { core::slice::from_raw_parts(body, body_len) };
    let cpt = if !code_point_table.is_null() && code_point_table_len > 0 {
        Some(unsafe { core::slice::from_raw_parts(code_point_table, code_point_table_len as usize) })
    } else {
        None
    };
    let Some(node) = read_v2_pt_node_info(slice, pt_node_pos, cpt) else {
        return false;
    };
    if let Some(v) = unsafe { out_flags.as_mut() } {
        *v = node.flags;
    }
    if let Some(v) = unsafe { out_code_point_count.as_mut() } {
        *v = node.code_point_count as i32;
    }
    if !out_code_points.is_null() && node.code_point_count > 0 {
        let dst = unsafe { core::slice::from_raw_parts_mut(out_code_points, node.code_point_count) };
        dst.copy_from_slice(&node.code_points[..node.code_point_count]);
    }
    if let Some(v) = unsafe { out_probability.as_mut() } {
        *v = node.probability;
    }
    if let Some(v) = unsafe { out_children_pos.as_mut() } {
        *v = node.children_pos;
    }
    if let Some(v) = unsafe { out_shortcut_pos.as_mut() } {
        *v = node.shortcut_pos;
    }
    if let Some(v) = unsafe { out_bigram_pos.as_mut() } {
        *v = node.bigram_pos;
    }
    if let Some(v) = unsafe { out_sibling_pos.as_mut() } {
        *v = node.sibling_pos;
    }
    true
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_v2_dict_get_word_id(
    body: *const u8,
    body_len: usize,
    code_point_table: *const i32,
    code_point_table_len: i32,
    word: *const i32,
    word_len: i32,
    force_lower_case: bool,
) -> i32 {
    if body.is_null() || body_len == 0 || word.is_null() || word_len <= 0 {
        return NOT_A_WORD_ID;
    }
    let slice = unsafe { core::slice::from_raw_parts(body, body_len) };
    let cpt = if !code_point_table.is_null() && code_point_table_len > 0 {
        Some(unsafe { core::slice::from_raw_parts(code_point_table, code_point_table_len as usize) })
    } else {
        None
    };
    let word_slice = unsafe { core::slice::from_raw_parts(word, word_len as usize) };
    v2_get_word_id(slice, cpt, word_slice, force_lower_case)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_v2_dict_get_code_points_and_prob(
    body: *const u8,
    body_len: usize,
    code_point_table: *const i32,
    code_point_table_len: i32,
    word_id: i32,
    max_code_point_count: i32,
    out_code_points: *mut i32,
    out_unigram_prob: *mut i32,
) -> i32 {
    if body.is_null()
        || body_len == 0
        || out_code_points.is_null()
        || max_code_point_count <= 0
    {
        if let Some(p) = unsafe { out_unigram_prob.as_mut() } {
            *p = NOT_A_PROBABILITY;
        }
        return 0;
    }
    let slice = unsafe { core::slice::from_raw_parts(body, body_len) };
    let cpt = if !code_point_table.is_null() && code_point_table_len > 0 {
        Some(unsafe { core::slice::from_raw_parts(code_point_table, code_point_table_len as usize) })
    } else {
        None
    };
    let out = unsafe {
        core::slice::from_raw_parts_mut(out_code_points, max_code_point_count as usize)
    };
    let prob_opt = unsafe { out_unigram_prob.as_mut() };
    v2_get_code_points_and_probability(slice, cpt, word_id, out, prob_opt) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn to_cps(s: &str) -> Vec<i32> {
        s.chars().map(|c| c as i32).collect()
    }

    fn from_cps(cps: &[i32]) -> String {
        cps.iter()
            .filter_map(|&c| u32::try_from(c).ok().and_then(char::from_u32))
            .collect()
    }

    fn main_id_dict_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../app/src/main/assets/dicts/main_id.dict")
    }

    #[test]
    fn parse_int_code_points_matches_header_utils() {
        assert_eq!(-1, parse_int_code_points(&[], -1));
        assert_eq!(10, parse_int_code_points(&to_cps("10"), 100));
        assert_eq!(-42, parse_int_code_points(&to_cps("-42"), 100));
        assert_eq!(100, parse_int_code_points(&to_cps("12x"), 100));
    }

    #[test]
    fn real_main_id_dict_header_lookup_reverse_and_bigrams() {
        let bytes = std::fs::read(main_id_dict_path())
            .expect("bundled main_id.dict must exist for integration tests");
        let reader = V2DictReader::from_bytes(&bytes).expect("valid v202 main_id.dict header");
        assert_eq!(202, reader.header.format_version);
        assert_eq!(Some("id".to_string()), reader.header.get_attribute_ascii("locale"));
        assert!(reader.header.size >= HEADER_OPTIONS_POS);

        // Verify common Indonesian words exist with positive probabilities and round-trip word_id -> word.
        let indonesian_words = [
            "yang",
            "dan",
            "tidak",
            "selamat",
            "pagi",
            "terima",
            "kasih",
            "indonesia",
            "dengan",
            "untuk",
        ];
        for word in indonesian_words {
            let cps = to_cps(word);
            let word_id = reader.get_word_id(&cps, false);
            assert_ne!(NOT_A_WORD_ID, word_id, "expected Indonesian word '{word}' in main_id.dict");

            let uni_prob = reader.get_unigram_probability(word_id);
            assert!(
                uni_prob > 0 && uni_prob <= 255,
                "invalid unigram prob {uni_prob} for '{word}'"
            );

            let (roundtrip_cps, roundtrip_prob) = reader
                .get_code_points_and_probability(word_id)
                .expect("round-trip lookup by word_id must succeed");
            assert_eq!(word, from_cps(&roundtrip_cps));
            assert_eq!(uni_prob, roundtrip_prob);

            // Force-lowercase lookup of capitalized input must find the same word_id
            let upper_cps = to_cps(&word.to_uppercase());
            assert_eq!(word_id, reader.get_word_id(&upper_cps, true));
        }

        // Non-existent word returns NOT_A_WORD_ID
        assert_eq!(
            NOT_A_WORD_ID,
            reader.get_word_id(&to_cps("zzzzqxvnonexistent"), false)
        );

        // Check bigrams (e.g., "terima" -> "kasih" or "selamat" -> "pagi")
        let terima_id = reader.get_word_id(&to_cps("terima"), false);
        let kasih_id = reader.get_word_id(&to_cps("kasih"), false);
        let bigrams = reader.iterate_bigrams(terima_id);
        assert!(
            !bigrams.is_empty(),
            "expected bigrams for 'terima' in main_id.dict"
        );
        let bigram_prob = reader.get_bigram_probability(terima_id, kasih_id);
        let kasih_unigram = reader.get_unigram_probability(kasih_id);
        if bigram_prob != NOT_A_PROBABILITY {
            assert!(bigram_prob >= kasih_unigram);
        }
    }

    #[test]
    fn truncated_or_corrupted_dict_never_panics() {
        assert!(V2DictReader::from_bytes(&[]).is_none());
        assert!(V2DictReader::from_bytes(&[0x9B, 0xC1, 0x3A, 0xFE, 0x00, 0xCA]).is_none());

        let bytes = std::fs::read(main_id_dict_path()).expect("main_id.dict exists");
        let truncated = &bytes[..256];
        if let Some(reader) = V2DictReader::from_bytes(truncated) {
            let _ = reader.get_word_id(&to_cps("yang"), false);
            let _ = reader.get_code_points_and_probability(999999);
            let _ = reader.iterate_bigrams(999999);
        }
    }
}
