// SPDX-License-Identifier: GPL-3.0-only
//! Memory-safe binary dictionary utilities and data structures.
//!
//! Migrated from `dictionary/utils/{byte_array_utils.*, bloom_filter.h, format_utils.*,
//! buffer_with_extendable_buffer.*, sparse_table.*, trie_map.*}` and
//! `dictionary/structure/v4/content/{probability_entry.h, terminal_position_lookup_table.*}`.

use crate::defines::{NOT_A_CODE_POINT, NOT_A_DICT_POS, NOT_A_PROBABILITY};
use crate::forgetting_curve::BbHistoricalInfo;

// ---------- ByteArrayUtils ----------

pub const MINIMUM_ONE_BYTE_CHARACTER_VALUE: u8 = 0x20;
pub const MAXIMUM_ONE_BYTE_CHARACTER_VALUE: u8 = 0xFF;
pub const CHARACTER_ARRAY_TERMINATOR: u8 = 0x1F;

#[inline]
pub fn read_uint8(buf: &[u8], pos: usize) -> Option<u8> {
    buf.get(pos).copied()
}

#[inline]
pub fn read_uint16(buf: &[u8], pos: usize) -> Option<u16> {
    let b0 = *buf.get(pos)? as u16;
    let b1 = *buf.get(pos.checked_add(1)?)? as u16;
    Some((b0 << 8) | b1)
}

#[inline]
pub fn read_uint24(buf: &[u8], pos: usize) -> Option<u32> {
    let b0 = *buf.get(pos)? as u32;
    let b1 = *buf.get(pos.checked_add(1)?)? as u32;
    let b2 = *buf.get(pos.checked_add(2)?)? as u32;
    Some((b0 << 16) | (b1 << 8) | b2)
}

#[inline]
pub fn read_uint32(buf: &[u8], pos: usize) -> Option<u32> {
    let b0 = *buf.get(pos)? as u32;
    let b1 = *buf.get(pos.checked_add(1)?)? as u32;
    let b2 = *buf.get(pos.checked_add(2)?)? as u32;
    let b3 = *buf.get(pos.checked_add(3)?)? as u32;
    Some((b0 << 24) | (b1 << 16) | (b2 << 8) | b3)
}

#[inline]
pub fn read_uint(buf: &[u8], size: usize, pos: usize) -> Option<u32> {
    match size {
        1 => read_uint8(buf, pos).map(|v| v as u32),
        2 => read_uint16(buf, pos).map(|v| v as u32),
        3 => read_uint24(buf, pos),
        4 => read_uint32(buf, pos),
        _ => None,
    }
}

#[inline]
pub fn read_sint24_and_advance(buf: &[u8], pos: &mut usize) -> Option<i32> {
    let first = read_uint8(buf, *pos)?;
    if first < 0x80 {
        let v = read_uint24(buf, *pos)?;
        *pos += 3;
        Some(v as i32)
    } else {
        *pos += 1;
        let lo = read_uint16(buf, *pos)? as u32;
        *pos += 2;
        let mag = (((first & 0x7F) as u32) << 16) | lo;
        Some(-(mag as i32))
    }
}

#[inline]
pub fn write_uint_and_advance(buf: &mut [u8], data: u32, size: usize, pos: &mut usize) -> bool {
    let end = match pos.checked_add(size) {
        Some(e) if e <= buf.len() && (1..=4).contains(&size) => e,
        _ => return false,
    };
    let p = *pos;
    match size {
        1 => buf[p] = (data & 0xFF) as u8,
        2 => {
            buf[p] = ((data >> 8) & 0xFF) as u8;
            buf[p + 1] = (data & 0xFF) as u8;
        }
        3 => {
            buf[p] = ((data >> 16) & 0xFF) as u8;
            buf[p + 1] = ((data >> 8) & 0xFF) as u8;
            buf[p + 2] = (data & 0xFF) as u8;
        }
        4 => {
            buf[p] = ((data >> 24) & 0xFF) as u8;
            buf[p + 1] = ((data >> 16) & 0xFF) as u8;
            buf[p + 2] = ((data >> 8) & 0xFF) as u8;
            buf[p + 3] = (data & 0xFF) as u8;
        }
        _ => return false,
    }
    *pos = end;
    true
}

#[inline]
pub fn read_code_point_and_advance(
    buf: &[u8],
    code_point_table: Option<&[i32]>,
    pos: &mut usize,
) -> Option<i32> {
    let first_byte = read_uint8(buf, *pos)?;
    if first_byte < MINIMUM_ONE_BYTE_CHARACTER_VALUE {
        if first_byte == CHARACTER_ARRAY_TERMINATOR {
            *pos += 1;
            Some(NOT_A_CODE_POINT)
        } else {
            let v = read_uint24(buf, *pos)?;
            *pos += 3;
            Some(v as i32)
        }
    } else {
        *pos += 1;
        if let Some(table) = code_point_table {
            let idx = (first_byte - MINIMUM_ONE_BYTE_CHARACTER_VALUE) as usize;
            Some(table.get(idx).copied().unwrap_or(first_byte as i32))
        } else {
            Some(first_byte as i32)
        }
    }
}

pub fn read_string_and_advance(
    buf: &[u8],
    code_point_table: Option<&[i32]>,
    out: &mut [i32],
    pos: &mut usize,
) -> usize {
    let mut len = 0usize;
    let max_len = out.len();
    while let Some(cp) = read_code_point_and_advance(buf, code_point_table, pos) {
        if cp == NOT_A_CODE_POINT {
            break;
        }
        if len < max_len {
            out[len] = cp;
            len += 1;
        }
        if len >= max_len {
            // Match upstream: read_string stops after maxLength elements once next char checked
            // Wait: in upstream loop condition is `while (NOT_A_CODE_POINT != cp && length < maxLength)`
            // which reads one trailing codePoint (usually terminator) after writing the maxLength-th item.
            if let Some(next_cp) = read_code_point_and_advance(buf, code_point_table, pos) {
                let _ = next_cp;
            }
            break;
        }
    }
    len
}

pub fn advance_position_to_behind_string(buf: &[u8], max_length: usize, pos: &mut usize) -> usize {
    let mut len = 0usize;
    let mut cp = match read_code_point_and_advance(buf, None, pos) {
        Some(v) => v,
        None => return 0,
    };
    while cp != NOT_A_CODE_POINT && len < max_length {
        len += 1;
        cp = match read_code_point_and_advance(buf, None, pos) {
            Some(v) => v,
            None => break,
        };
    }
    len
}

pub fn calculate_required_byte_count_to_store_code_points(
    code_points: &[i32],
    writes_terminator: bool,
) -> usize {
    let mut byte_count = 0usize;
    for &cp in code_points {
        if cp == NOT_A_CODE_POINT || cp == CHARACTER_ARRAY_TERMINATOR as i32 {
            break;
        } else if cp < MINIMUM_ONE_BYTE_CHARACTER_VALUE as i32
            || cp > MAXIMUM_ONE_BYTE_CHARACTER_VALUE as i32
        {
            byte_count += 3;
        } else {
            byte_count += 1;
        }
    }
    if writes_terminator {
        byte_count += 1;
    }
    byte_count
}

pub fn write_code_points_and_advance(
    buf: &mut [u8],
    code_points: &[i32],
    writes_terminator: bool,
    pos: &mut usize,
) -> bool {
    for &cp in code_points {
        if cp == NOT_A_CODE_POINT || cp == CHARACTER_ARRAY_TERMINATOR as i32 {
            break;
        } else if cp < MINIMUM_ONE_BYTE_CHARACTER_VALUE as i32
            || cp > MAXIMUM_ONE_BYTE_CHARACTER_VALUE as i32
        {
            if !write_uint_and_advance(buf, cp as u32, 3, pos) {
                return false;
            }
        } else if !write_uint_and_advance(buf, cp as u32, 1, pos) {
            return false;
        }
    }
    if writes_terminator {
        return write_uint_and_advance(buf, CHARACTER_ARRAY_TERMINATOR as u32, 1, pos);
    }
    true
}

// ---------- BloomFilter ----------

pub const BIGRAM_FILTER_MODULO: usize = 1021;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BbBloomFilter {
    pub bits: [u64; 16], // 1024 bits >= 1021
}

impl BbBloomFilter {
    #[inline]
    pub const fn new() -> Self {
        Self { bits: [0u64; 16] }
    }

    #[inline]
    fn index(position: i32) -> usize {
        (position as u32 as usize) % BIGRAM_FILTER_MODULO
    }

    #[inline]
    pub fn set_in_filter(&mut self, position: i32) {
        let idx = Self::index(position);
        self.bits[idx / 64] |= 1u64 << (idx % 64);
    }

    #[inline]
    pub fn is_in_filter(&self, position: i32) -> bool {
        let idx = Self::index(position);
        (self.bits[idx / 64] & (1u64 << (idx % 64))) != 0
    }
}

// ---------- FormatUtils ----------

pub const MAGIC_NUMBER: u32 = 0x9BC13AFE;
pub const DICTIONARY_MINIMUM_SIZE: usize = 12;

pub const FORMAT_VERSION_2: i32 = 2;
pub const FORMAT_VERSION_201: i32 = 201;
pub const FORMAT_VERSION_202: i32 = 202;
pub const FORMAT_VERSION_4_ONLY_FOR_TESTING: i32 = 399;
pub const FORMAT_VERSION_402: i32 = 402;
pub const FORMAT_VERSION_403: i32 = 403;
pub const FORMAT_UNKNOWN_VERSION: i32 = -1;

#[inline]
pub fn get_format_version(format_version: i32) -> i32 {
    match format_version {
        FORMAT_VERSION_202 => FORMAT_VERSION_202,
        FORMAT_VERSION_4_ONLY_FOR_TESTING => FORMAT_VERSION_4_ONLY_FOR_TESTING,
        FORMAT_VERSION_402 => FORMAT_VERSION_402,
        FORMAT_VERSION_403 => FORMAT_VERSION_403,
        _ => FORMAT_UNKNOWN_VERSION,
    }
}

#[inline]
pub fn detect_format_version(buf: &[u8]) -> i32 {
    if buf.len() < DICTIONARY_MINIMUM_SIZE {
        return FORMAT_UNKNOWN_VERSION;
    }
    let magic = match read_uint32(buf, 0) {
        Some(v) => v,
        None => return FORMAT_UNKNOWN_VERSION,
    };
    if magic != MAGIC_NUMBER {
        return FORMAT_UNKNOWN_VERSION;
    }
    match read_uint16(buf, 4) {
        Some(ver) => get_format_version(ver as i32),
        None => FORMAT_UNKNOWN_VERSION,
    }
}

// ---------- BufferWithExtendableBuffer ----------

pub const DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE: usize = 1024 * 1024;
const NEAR_BUFFER_LIMIT_THRESHOLD_PERCENTILE: usize = 90;
const EXTEND_ADDITIONAL_BUFFER_SIZE_STEP: usize = 128 * 1024;

#[derive(Debug, Clone)]
pub struct ExtendableBuffer {
    original: Vec<u8>,
    additional: Vec<u8>,
    used_additional: usize,
    max_additional_size: usize,
}

impl ExtendableBuffer {
    pub fn new(max_additional_size: usize) -> Self {
        Self {
            original: Vec::new(),
            additional: Vec::new(),
            used_additional: 0,
            max_additional_size,
        }
    }

    pub fn from_original(original: Vec<u8>, max_additional_size: usize) -> Self {
        Self {
            original,
            additional: Vec::new(),
            used_additional: 0,
            max_additional_size,
        }
    }

    #[inline]
    pub fn tail_position(&self) -> usize {
        self.original.len() + self.used_additional
    }

    #[inline]
    pub fn original_size(&self) -> usize {
        self.original.len()
    }

    #[inline]
    pub fn used_additional_size(&self) -> usize {
        self.used_additional
    }

    #[inline]
    pub fn is_in_additional(&self, pos: usize) -> bool {
        pos >= self.original.len()
    }

    #[inline]
    pub fn is_near_size_limit(&self) -> bool {
        self.used_additional * 100
            >= self.max_additional_size * NEAR_BUFFER_LIMIT_THRESHOLD_PERCENTILE
    }

    pub fn read_uint(&self, size: usize, pos: usize) -> Option<u32> {
        if self.is_in_additional(pos) {
            let rel = pos - self.original.len();
            read_uint(&self.additional[..self.used_additional], size, rel)
        } else {
            read_uint(&self.original, size, pos)
        }
    }

    pub fn read_uint_and_advance(&self, size: usize, pos: &mut usize) -> Option<u32> {
        let v = self.read_uint(size, *pos)?;
        *pos = pos.checked_add(size)?;
        Some(v)
    }

    pub fn read_sint24_and_advance(&self, pos: &mut usize) -> Option<i32> {
        if self.is_in_additional(*pos) {
            let mut rel = *pos - self.original.len();
            let v = read_sint24_and_advance(&self.additional[..self.used_additional], &mut rel)?;
            *pos = rel + self.original.len();
            Some(v)
        } else {
            read_sint24_and_advance(&self.original, pos)
        }
    }

    pub fn slice_for_pos(&self, pos: usize) -> Option<(&[u8], usize, usize)> {
        if self.is_in_additional(pos) {
            let rel = pos - self.original.len();
            if rel > self.used_additional {
                return None;
            }
            Some((&self.additional[..self.used_additional], rel, self.original.len()))
        } else {
            Some((&self.original, pos, 0))
        }
    }

    pub fn to_vec(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.tail_position());
        out.extend_from_slice(&self.original);
        out.extend_from_slice(&self.additional[..self.used_additional]);
        out
    }

    pub fn extend(&mut self, size: usize) -> bool {
        let tail = self.tail_position();
        self.check_and_prepare_writing(tail, size)
    }

    fn extend_buffer(&mut self, size: usize) -> bool {
        let step = EXTEND_ADDITIONAL_BUFFER_SIZE_STEP.max(size);
        let new_size = (self.additional.len().saturating_add(step)).min(self.max_additional_size);
        if new_size < self.additional.len().saturating_add(size) {
            return false;
        }
        self.additional.resize(new_size, 0);
        true
    }

    pub fn check_and_prepare_writing(&mut self, pos: usize, size: usize) -> bool {
        let total_req = match pos.checked_add(size) {
            Some(v) => v,
            None => return false,
        };
        if !self.is_in_additional(pos) {
            return self.original.len() >= total_req;
        }
        let tail = self.tail_position();
        if total_req <= tail {
            return true;
        }
        if pos != tail {
            return false;
        }
        let cur_cap = self.original.len() + self.additional.len();
        let need = total_req.saturating_sub(cur_cap);
        if need > 0 && !self.extend_buffer(need) {
            return false;
        }
        self.used_additional += size;
        true
    }

    pub fn write_uint_and_advance(&mut self, data: u32, size: usize, pos: &mut usize) -> bool {
        if !(1..=4).contains(&size) {
            return false;
        }
        let p = *pos;
        if !self.check_and_prepare_writing(p, size) {
            return false;
        }
        if self.is_in_additional(p) {
            let mut rel = p - self.original.len();
            if !write_uint_and_advance(&mut self.additional, data, size, &mut rel) {
                return false;
            }
            *pos = rel + self.original.len();
        } else if !write_uint_and_advance(&mut self.original, data, size, pos) {
            return false;
        }
        true
    }

    pub fn write_uint(&mut self, data: u32, size: usize, pos: usize) -> bool {
        let mut p = pos;
        self.write_uint_and_advance(data, size, &mut p)
    }

    pub fn read_code_points_and_advance(
        &self,
        out: &mut [i32],
        pos: &mut usize,
    ) -> usize {
        if self.is_in_additional(*pos) {
            let mut rel = *pos - self.original.len();
            let n = read_string_and_advance(&self.additional[..self.used_additional], None, out, &mut rel);
            *pos = rel + self.original.len();
            n
        } else {
            read_string_and_advance(&self.original, None, out, pos)
        }
    }

    pub fn write_code_points_and_advance(
        &mut self,
        code_points: &[i32],
        writes_terminator: bool,
        pos: &mut usize,
    ) -> bool {
        let req = calculate_required_byte_count_to_store_code_points(code_points, writes_terminator);
        let p = *pos;
        if !self.check_and_prepare_writing(p, req) {
            return false;
        }
        if self.is_in_additional(p) {
            let mut rel = p - self.original.len();
            if !write_code_points_and_advance(&mut self.additional, code_points, writes_terminator, &mut rel) {
                return false;
            }
            *pos = rel + self.original.len();
        } else if !write_code_points_and_advance(&mut self.original, code_points, writes_terminator, pos) {
            return false;
        }
        true
    }

    pub fn as_slices(&self) -> (&[u8], &[u8]) {
        (&self.original, &self.additional[..self.used_additional])
    }
}

// ---------- SparseTable ----------

const SPARSE_TABLE_NOT_EXIST: u32 = u32::MAX; // -1 as i32
const SPARSE_TABLE_INDEX_SIZE: usize = 4;

pub struct SparseTable {
    pub index_buf: ExtendableBuffer,
    pub content_buf: ExtendableBuffer,
    pub block_size: usize,
    pub data_size: usize,
}

impl SparseTable {
    pub fn new(
        index_buf: ExtendableBuffer,
        content_buf: ExtendableBuffer,
        block_size: usize,
        data_size: usize,
    ) -> Self {
        Self {
            index_buf,
            content_buf,
            block_size: block_size.max(1),
            data_size: data_size.clamp(1, 4),
        }
    }

    #[inline]
    pub fn pos_in_index_table(&self, id: i32) -> Option<usize> {
        if id < 0 {
            return None;
        }
        ((id as usize) / self.block_size).checked_mul(SPARSE_TABLE_INDEX_SIZE)
    }

    #[inline]
    pub fn pos_in_content_table(&self, id: i32, index: i32) -> Option<usize> {
        if id < 0 || index < 0 {
            return None;
        }
        let offset = (id as usize) % self.block_size;
        (index as usize)
            .checked_mul(self.block_size)?
            .checked_add(offset)?
            .checked_mul(self.data_size)
    }

    #[inline]
    pub fn index_from_content_pos(&self, content_pos: usize) -> i32 {
        (content_pos / self.data_size / self.block_size) as i32
    }

    pub fn contains(&self, id: i32) -> bool {
        let Some(pos) = self.pos_in_index_table(id) else {
            return false;
        };
        if self.index_buf.tail_position() <= pos {
            return false;
        }
        let Some(idx) = self.index_buf.read_uint(SPARSE_TABLE_INDEX_SIZE, pos) else {
            return false;
        };
        idx != SPARSE_TABLE_NOT_EXIST
    }

    pub fn get(&self, id: i32) -> u32 {
        let Some(idx_pos) = self.pos_in_index_table(id) else {
            return NOT_A_DICT_POS as u32;
        };
        let Some(idx) = self.index_buf.read_uint(SPARSE_TABLE_INDEX_SIZE, idx_pos) else {
            return NOT_A_DICT_POS as u32;
        };
        let Some(content_pos) = self.pos_in_content_table(id, idx as i32) else {
            return NOT_A_DICT_POS as u32;
        };
        if content_pos >= self.content_buf.tail_position() {
            return NOT_A_DICT_POS as u32;
        }
        match self.content_buf.read_uint(self.data_size, content_pos) {
            Some(v) if v != SPARSE_TABLE_NOT_EXIST => v,
            _ => NOT_A_DICT_POS as u32,
        }
    }

    pub fn is_near_size_limit(&self) -> bool {
        self.index_buf.is_near_size_limit() || self.content_buf.is_near_size_limit()
    }

    pub fn set(&mut self, id: i32, value: u32) -> bool {
        let Some(pos_in_index) = self.pos_in_index_table(id) else {
            return false;
        };
        let mut tail_pos = self.index_buf.tail_position();
        while tail_pos <= pos_in_index {
            if !self.index_buf.write_uint_and_advance(
                SPARSE_TABLE_NOT_EXIST,
                SPARSE_TABLE_INDEX_SIZE,
                &mut tail_pos,
            ) {
                return false;
            }
        }
        if self.contains(id) {
            let Some(idx) = self.index_buf.read_uint(SPARSE_TABLE_INDEX_SIZE, pos_in_index) else {
                return false;
            };
            let Some(content_pos) = self.pos_in_content_table(id, idx as i32) else {
                return false;
            };
            return self.content_buf.write_uint(value, self.data_size, content_pos);
        }
        let idx = self.index_from_content_pos(self.content_buf.tail_position());
        if !self
            .index_buf
            .write_uint(idx as u32, SPARSE_TABLE_INDEX_SIZE, pos_in_index)
        {
            return false;
        }
        let Some(mut writing_pos) = self.pos_in_content_table(0, idx) else {
            return false;
        };
        for _ in 0..self.block_size {
            if !self.content_buf.write_uint_and_advance(
                SPARSE_TABLE_NOT_EXIST,
                self.data_size,
                &mut writing_pos,
            ) {
                return false;
            }
        }
        let Some(content_pos) = self.pos_in_content_table(id, idx) else {
            return false;
        };
        self.content_buf.write_uint(value, self.data_size, content_pos)
    }
}

// ---------- TrieMap (HAMT) ----------

pub const TRIE_MAP_INVALID_INDEX: i32 = -1;
const TRIE_FIELD0_SIZE: usize = 4;
const TRIE_FIELD1_SIZE: usize = 3;
const TRIE_ENTRY_SIZE: usize = TRIE_FIELD0_SIZE + TRIE_FIELD1_SIZE;
const TRIE_VALUE_FLAG: u32 = 0x400000;
const TRIE_VALUE_MASK: u32 = 0x3FFFFF;
const TRIE_INVALID_VALUE_IN_KV: u32 = TRIE_VALUE_MASK;
const TRIE_TERMINAL_LINK_FLAG: u32 = 0x800000;
const TRIE_TERMINAL_LINK_MASK: u32 = 0x7FFFFF;
const TRIE_BITS_PER_LEVEL: u32 = 5;
const TRIE_LABEL_MASK: u32 = 0x1F;
const TRIE_MAX_ENTRIES_IN_ONE_LEVEL: usize = 1 << TRIE_BITS_PER_LEVEL;
pub const TRIE_ROOT_BITMAP_ENTRY_INDEX: i32 = 0;
const TRIE_ROOT_BITMAP_ENTRY_POS: usize = TRIE_MAX_ENTRIES_IN_ONE_LEVEL * TRIE_FIELD0_SIZE;
const TRIE_TERMINAL_LINKED_ENTRY_COUNT: usize = 2;
pub const TRIE_MAP_MAX_VALUE: u64 = (1u64 << ((TRIE_FIELD0_SIZE + TRIE_FIELD1_SIZE) * 8)) - 1;
const TRIE_MAX_BUFFER_SIZE: usize = (TRIE_TERMINAL_LINK_MASK as usize) * TRIE_ENTRY_SIZE;

#[inline]
pub const fn trie_map_bit_shuffled_key(key: u32) -> u32 {
    let mut shuffled = 0u32;
    let mut i = 0u32;
    while i < 4 {
        let piece = (key >> (i * 8)) & 0xFF;
        shuffled ^=
            ((piece ^ (piece << 7) ^ (piece << 14) ^ (piece << 21)) & 0x11111111) << i;
        i += 1;
    }
    shuffled
}

#[derive(Debug, Clone, Copy)]
struct TrieEntry {
    data0: u32,
    data1: u32,
}

impl TrieEntry {
    const EMPTY_BITMAP: Self = Self { data0: 0, data1: 0 };

    #[inline]
    fn is_bitmap(&self) -> bool {
        (self.data1 & TRIE_VALUE_FLAG) == 0 && (self.data1 & TRIE_TERMINAL_LINK_FLAG) == 0
    }

    #[inline]
    fn has_terminal_link(&self) -> bool {
        (self.data1 & TRIE_TERMINAL_LINK_FLAG) != 0
    }

    #[inline]
    fn key(&self) -> u32 {
        self.data0
    }

    #[inline]
    fn value(&self) -> u32 {
        self.data1 & TRIE_VALUE_MASK
    }

    #[inline]
    fn is_valid_terminal(&self) -> bool {
        self.has_terminal_link() || ((self.data1 & TRIE_VALUE_MASK) != TRIE_INVALID_VALUE_IN_KV)
    }

    #[inline]
    fn value_entry_index(&self) -> i32 {
        (self.data1 & TRIE_TERMINAL_LINK_MASK) as i32
    }

    #[inline]
    fn bitmap(&self) -> u32 {
        self.data0
    }

    #[inline]
    fn table_index(&self) -> i32 {
        self.data1 as i32
    }

    #[inline]
    fn value_of_value_entry(&self) -> u64 {
        ((self.data0 as u64) << (TRIE_FIELD1_SIZE * 8)) ^ (self.data1 as u64)
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BbTrieMapResult {
    pub value: u64,
    pub is_valid: bool,
    pub next_level_bitmap_entry_index: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct TrieIterationState {
    pub table_size: i32,
    pub table_index: i32,
    pub current_index: i32,
}

pub struct BbTrieMap {
    buf: ExtendableBuffer,
}

impl Default for BbTrieMap {
    fn default() -> Self {
        Self::new()
    }
}

impl BbTrieMap {
    pub fn new() -> Self {
        let mut buf = ExtendableBuffer::new(TRIE_MAX_BUFFER_SIZE);
        let _ = buf.extend(TRIE_ROOT_BITMAP_ENTRY_POS);
        let mut map = Self { buf };
        let _ = map.write_entry(TrieEntry::EMPTY_BITMAP, TRIE_ROOT_BITMAP_ENTRY_INDEX);
        map
    }

    pub fn from_bytes(data: Vec<u8>) -> Self {
        Self {
            buf: ExtendableBuffer::from_original(data, DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE),
        }
    }

    #[inline]
    pub fn is_near_size_limit(&self) -> bool {
        self.buf.is_near_size_limit()
    }

    #[inline]
    pub fn as_buffer(&self) -> &ExtendableBuffer {
        &self.buf
    }

    #[inline]
    fn exists(bitmap: u32, label: u32) -> bool {
        (bitmap & (1u32 << label)) != 0
    }

    #[inline]
    fn set_exist(bitmap: u32, label: u32) -> u32 {
        bitmap | (1u32 << label)
    }

    #[inline]
    fn pop_count_before(bitmap: u32, label: u32) -> i32 {
        let mask = (1u32 << label).wrapping_sub(1);
        (bitmap & mask).count_ones() as i32
    }

    #[inline]
    fn get_label(hashed_key: u32, level: u32) -> u32 {
        let shift = level.saturating_mul(TRIE_BITS_PER_LEVEL);
        if shift >= 32 {
            0
        } else {
            (hashed_key >> shift) & TRIE_LABEL_MASK
        }
    }

    fn read_field0(&self, entry_index: i32) -> Option<u32> {
        if entry_index < 0 {
            return None;
        }
        let pos = TRIE_ROOT_BITMAP_ENTRY_POS + (entry_index as usize) * TRIE_ENTRY_SIZE;
        self.buf.read_uint(TRIE_FIELD0_SIZE, pos)
    }

    fn read_field1(&self, entry_index: i32) -> Option<u32> {
        if entry_index < 0 {
            return None;
        }
        let pos = TRIE_ROOT_BITMAP_ENTRY_POS
            + (entry_index as usize) * TRIE_ENTRY_SIZE
            + TRIE_FIELD0_SIZE;
        self.buf.read_uint(TRIE_FIELD1_SIZE, pos)
    }

    fn read_entry(&self, entry_index: i32) -> Option<TrieEntry> {
        Some(TrieEntry {
            data0: self.read_field0(entry_index)?,
            data1: self.read_field1(entry_index)?,
        })
    }

    fn write_field0(&mut self, data: u32, entry_index: i32) -> bool {
        if entry_index < 0 {
            return false;
        }
        let pos = TRIE_ROOT_BITMAP_ENTRY_POS + (entry_index as usize) * TRIE_ENTRY_SIZE;
        self.buf.write_uint(data, TRIE_FIELD0_SIZE, pos)
    }

    fn write_field1(&mut self, data: u32, entry_index: i32) -> bool {
        if entry_index < 0 {
            return false;
        }
        let pos = TRIE_ROOT_BITMAP_ENTRY_POS
            + (entry_index as usize) * TRIE_ENTRY_SIZE
            + TRIE_FIELD0_SIZE;
        self.buf.write_uint(data, TRIE_FIELD1_SIZE, pos)
    }

    fn write_entry(&mut self, entry: TrieEntry, entry_index: i32) -> bool {
        self.write_field0(entry.data0, entry_index) && self.write_field1(entry.data1, entry_index)
    }

    fn read_empty_table_link(&self, entry_count: usize) -> i32 {
        if entry_count == 0 {
            return 0;
        }
        self.buf
            .read_uint(TRIE_FIELD1_SIZE, (entry_count - 1) * TRIE_FIELD1_SIZE)
            .unwrap_or(0) as i32
    }

    fn write_empty_table_link(&mut self, table_index: i32, entry_count: usize) -> bool {
        if entry_count == 0 {
            return false;
        }
        self.buf.write_uint(
            table_index as u32,
            TRIE_FIELD1_SIZE,
            (entry_count - 1) * TRIE_FIELD1_SIZE,
        )
    }

    fn free_table(&mut self, table_index: i32, entry_count: usize) -> bool {
        let prev_link = self.read_empty_table_link(entry_count);
        if !self.write_field0(prev_link as u32, table_index) {
            return false;
        }
        self.write_empty_table_link(table_index, entry_count)
    }

    fn allocate_table(&mut self, entry_count: usize) -> i32 {
        if entry_count > 0 && entry_count <= TRIE_MAX_ENTRIES_IN_ONE_LEVEL {
            let table_idx = self.read_empty_table_link(entry_count);
            if table_idx > 0 {
                let next_link = match self.read_field0(table_idx) {
                    Some(v) => v as i32,
                    None => return TRIE_MAP_INVALID_INDEX,
                };
                if !self.write_empty_table_link(next_link, entry_count) {
                    return TRIE_MAP_INVALID_INDEX;
                }
                return table_idx;
            }
        }
        let tail = self.buf.tail_position();
        if tail < TRIE_ROOT_BITMAP_ENTRY_POS {
            return TRIE_MAP_INVALID_INDEX;
        }
        let map_index = ((tail - TRIE_ROOT_BITMAP_ENTRY_POS) / TRIE_ENTRY_SIZE) as i32;
        if !self.buf.extend(entry_count * TRIE_ENTRY_SIZE) {
            return TRIE_MAP_INVALID_INDEX;
        }
        map_index
    }

    fn write_value(&mut self, value: u64, terminal_entry_index: i32) -> bool {
        if value < TRIE_VALUE_MASK as u64 {
            return self.write_field1((value as u32) | TRIE_VALUE_FLAG, terminal_entry_index);
        }
        let value_entry_index = self.allocate_table(TRIE_TERMINAL_LINKED_ENTRY_COUNT);
        if value_entry_index == TRIE_MAP_INVALID_INDEX {
            return false;
        }
        let val_entry = TrieEntry {
            data0: (value >> (TRIE_FIELD1_SIZE * 8)) as u32,
            data1: (value & 0xFFFFFF) as u32,
        };
        if !self.write_entry(val_entry, value_entry_index) {
            return false;
        }
        if !self.write_entry(TrieEntry::EMPTY_BITMAP, value_entry_index + 1) {
            return false;
        }
        self.write_field1(
            (value_entry_index as u32) | TRIE_TERMINAL_LINK_FLAG,
            terminal_entry_index,
        )
    }

    fn update_value(
        &mut self,
        terminal_entry: TrieEntry,
        value: u64,
        terminal_entry_index: i32,
    ) -> bool {
        if !terminal_entry.has_terminal_link() {
            return self.write_value(value, terminal_entry_index);
        }
        let value_entry_index = terminal_entry.value_entry_index();
        self.write_entry(
            TrieEntry {
                data0: (value >> (TRIE_FIELD1_SIZE * 8)) as u32,
                data1: (value & 0xFFFFFF) as u32,
            },
            value_entry_index,
        )
    }

    fn write_terminal_entry(&mut self, key: u32, value: u64, entry_index: i32) -> bool {
        self.write_field0(key, entry_index) && self.write_value(value, entry_index)
    }

    fn get_terminal_entry_index(
        &self,
        key: u32,
        hashed_key: u32,
        bitmap_entry: TrieEntry,
        level: u32,
    ) -> i32 {
        if level > 8 {
            return TRIE_MAP_INVALID_INDEX;
        }
        let label = Self::get_label(hashed_key, level);
        if !Self::exists(bitmap_entry.bitmap(), label) {
            return TRIE_MAP_INVALID_INDEX;
        }
        let entry_index =
            bitmap_entry.table_index() + Self::pop_count_before(bitmap_entry.bitmap(), label);
        let Some(entry) = self.read_entry(entry_index) else {
            return TRIE_MAP_INVALID_INDEX;
        };
        if entry.is_bitmap() {
            return self.get_terminal_entry_index(key, hashed_key, entry, level + 1);
        }
        if !entry.is_valid_terminal() {
            return TRIE_MAP_INVALID_INDEX;
        }
        if entry.key() == key {
            entry_index
        } else {
            TRIE_MAP_INVALID_INDEX
        }
    }

    pub fn get(&self, key: i32, bitmap_entry_index: i32) -> BbTrieMapResult {
        let ukey = key as u32;
        let Some(bitmap_entry) = self.read_entry(bitmap_entry_index) else {
            return BbTrieMapResult {
                value: 0,
                is_valid: false,
                next_level_bitmap_entry_index: TRIE_MAP_INVALID_INDEX,
            };
        };
        let term_idx =
            self.get_terminal_entry_index(ukey, trie_map_bit_shuffled_key(ukey), bitmap_entry, 0);
        if term_idx == TRIE_MAP_INVALID_INDEX {
            return BbTrieMapResult {
                value: 0,
                is_valid: false,
                next_level_bitmap_entry_index: TRIE_MAP_INVALID_INDEX,
            };
        }
        let Some(term) = self.read_entry(term_idx) else {
            return BbTrieMapResult {
                value: 0,
                is_valid: false,
                next_level_bitmap_entry_index: TRIE_MAP_INVALID_INDEX,
            };
        };
        if !term.has_terminal_link() {
            return BbTrieMapResult {
                value: term.value() as u64,
                is_valid: true,
                next_level_bitmap_entry_index: TRIE_MAP_INVALID_INDEX,
            };
        }
        let val_idx = term.value_entry_index();
        match self.read_entry(val_idx) {
            Some(val_entry) => BbTrieMapResult {
                value: val_entry.value_of_value_entry(),
                is_valid: true,
                next_level_bitmap_entry_index: val_idx + 1,
            },
            None => BbTrieMapResult {
                value: 0,
                is_valid: false,
                next_level_bitmap_entry_index: TRIE_MAP_INVALID_INDEX,
            },
        }
    }

    pub fn get_root(&self, key: i32) -> BbTrieMapResult {
        self.get(key, TRIE_ROOT_BITMAP_ENTRY_INDEX)
    }

    pub fn get_next_level_bitmap_entry_index(
        &mut self,
        key: i32,
        bitmap_entry_index: i32,
    ) -> i32 {
        let Some(bitmap_entry) = self.read_entry(bitmap_entry_index) else {
            return TRIE_MAP_INVALID_INDEX;
        };
        let ukey = key as u32;
        let term_idx =
            self.get_terminal_entry_index(ukey, trie_map_bit_shuffled_key(ukey), bitmap_entry, 0);
        if term_idx == TRIE_MAP_INVALID_INDEX {
            return TRIE_MAP_INVALID_INDEX;
        }
        let Some(term) = self.read_entry(term_idx) else {
            return TRIE_MAP_INVALID_INDEX;
        };
        if term.has_terminal_link() {
            return term.value_entry_index() + 1;
        }
        let val_idx = self.allocate_table(TRIE_TERMINAL_LINKED_ENTRY_COUNT);
        if val_idx == TRIE_MAP_INVALID_INDEX {
            return TRIE_MAP_INVALID_INDEX;
        }
        if !self.write_entry(
            TrieEntry {
                data0: 0,
                data1: term.value(),
            },
            val_idx,
        ) {
            return TRIE_MAP_INVALID_INDEX;
        }
        if !self.write_entry(TrieEntry::EMPTY_BITMAP, val_idx + 1) {
            return TRIE_MAP_INVALID_INDEX;
        }
        if !self.write_field1((val_idx as u32) | TRIE_TERMINAL_LINK_FLAG, term_idx) {
            return TRIE_MAP_INVALID_INDEX;
        }
        val_idx + 1
    }

    pub fn put(&mut self, key: i32, value: u64, bitmap_entry_index: i32) -> bool {
        if value > TRIE_MAP_MAX_VALUE {
            return false;
        }
        let Some(bitmap_entry) = self.read_entry(bitmap_entry_index) else {
            return false;
        };
        let ukey = key as u32;
        self.put_internal(
            ukey,
            value,
            trie_map_bit_shuffled_key(ukey),
            bitmap_entry_index,
            bitmap_entry,
            0,
        )
    }

    pub fn put_root(&mut self, key: i32, value: u64) -> bool {
        self.put(key, value, TRIE_ROOT_BITMAP_ENTRY_INDEX)
    }

    fn put_internal(
        &mut self,
        key: u32,
        value: u64,
        hashed_key: u32,
        bitmap_entry_index: i32,
        bitmap_entry: TrieEntry,
        level: u32,
    ) -> bool {
        if level > 8 {
            return false;
        }
        let label = Self::get_label(hashed_key, level);
        let bitmap = bitmap_entry.bitmap();
        let map_index = bitmap_entry.table_index();
        if !Self::exists(bitmap, label) {
            return self.add_new_entry_by_expanding_table(
                key,
                value,
                map_index,
                bitmap,
                bitmap_entry_index,
                label,
            );
        }
        let entry_index = map_index + Self::pop_count_before(bitmap, label);
        let Some(entry) = self.read_entry(entry_index) else {
            return false;
        };
        if entry.is_bitmap() {
            return self.put_internal(key, value, hashed_key, entry_index, entry, level + 1);
        }
        if !entry.is_valid_terminal() {
            return self.write_terminal_entry(key, value, entry_index);
        }
        if entry.key() == key {
            return self.update_value(entry, value, entry_index);
        }
        self.add_new_entry_by_resolving_conflict(key, value, hashed_key, entry, entry_index, level)
    }

    fn add_new_entry_by_resolving_conflict(
        &mut self,
        key: u32,
        value: u64,
        hashed_key: u32,
        conflicted: TrieEntry,
        conflicted_idx: i32,
        level: u32,
    ) -> bool {
        let conflicted_next_label =
            Self::get_label(trie_map_bit_shuffled_key(conflicted.key()), level + 1);
        let next_label = Self::get_label(hashed_key, level + 1);
        if conflicted_next_label == next_label {
            let new_table_idx = self.allocate_table(1);
            if new_table_idx == TRIE_MAP_INVALID_INDEX {
                return false;
            }
            if !self.write_entry(conflicted, new_table_idx) {
                return false;
            }
            let new_bitmap = TrieEntry {
                data0: Self::set_exist(0, next_label),
                data1: new_table_idx as u32,
            };
            if !self.write_entry(new_bitmap, conflicted_idx) {
                return false;
            }
            return self.put_internal(key, value, hashed_key, conflicted_idx, new_bitmap, level + 1);
        }
        let new_table_idx = self.allocate_table(2);
        if new_table_idx == TRIE_MAP_INVALID_INDEX {
            return false;
        }
        if next_label < conflicted_next_label {
            if !self.write_terminal_entry(key, value, new_table_idx) {
                return false;
            }
            if !self.write_entry(conflicted, new_table_idx + 1) {
                return false;
            }
        } else {
            if !self.write_entry(conflicted, new_table_idx) {
                return false;
            }
            if !self.write_terminal_entry(key, value, new_table_idx + 1) {
                return false;
            }
        }
        let updated_bitmap = Self::set_exist(Self::set_exist(0, next_label), conflicted_next_label);
        self.write_entry(
            TrieEntry {
                data0: updated_bitmap,
                data1: new_table_idx as u32,
            },
            conflicted_idx,
        )
    }

    fn add_new_entry_by_expanding_table(
        &mut self,
        key: u32,
        value: u64,
        table_index: i32,
        bitmap: u32,
        bitmap_entry_index: i32,
        label: u32,
    ) -> bool {
        let entry_count = bitmap.count_ones() as usize;
        let new_table_idx = self.allocate_table(entry_count + 1);
        if new_table_idx == TRIE_MAP_INVALID_INDEX {
            return false;
        }
        let new_entry_idx = Self::pop_count_before(bitmap, label) as usize;
        for i in 0..entry_count {
            let Some(e) = self.read_entry(table_index + i as i32) else {
                return false;
            };
            let dst = new_table_idx + i as i32 + if i >= new_entry_idx { 1 } else { 0 };
            if !self.write_entry(e, dst) {
                return false;
            }
        }
        if !self.write_terminal_entry(key, value, new_table_idx + new_entry_idx as i32) {
            return false;
        }
        if !self.write_entry(
            TrieEntry {
                data0: Self::set_exist(bitmap, label),
                data1: new_table_idx as u32,
            },
            bitmap_entry_index,
        ) {
            return false;
        }
        if entry_count > 0 {
            return self.free_table(table_index, entry_count);
        }
        true
    }

    pub fn remove(&mut self, key: i32, bitmap_entry_index: i32) -> bool {
        let Some(bitmap_entry) = self.read_entry(bitmap_entry_index) else {
            return false;
        };
        let ukey = key as u32;
        let term_idx =
            self.get_terminal_entry_index(ukey, trie_map_bit_shuffled_key(ukey), bitmap_entry, 0);
        if term_idx == TRIE_MAP_INVALID_INDEX {
            return false;
        }
        let Some(term) = self.read_entry(term_idx) else {
            return false;
        };
        if !self.write_field1(TRIE_VALUE_FLAG ^ TRIE_INVALID_VALUE_IN_KV, term_idx) {
            return false;
        }
        if term.has_terminal_link() {
            let val_idx = term.value_entry_index();
            let Some(next_bitmap) = self.read_entry(val_idx + 1) else {
                return false;
            };
            if !self.free_table(val_idx, TRIE_TERMINAL_LINKED_ENTRY_COUNT) {
                return false;
            }
            if !self.remove_inner(next_bitmap) {
                return false;
            }
        }
        true
    }

    fn remove_inner(&mut self, bitmap_entry: TrieEntry) -> bool {
        let table_size = bitmap_entry.bitmap().count_ones() as i32;
        if table_size <= 0 {
            return true;
        }
        for i in 0..table_size {
            let entry_idx = bitmap_entry.table_index() + i;
            let Some(entry) = self.read_entry(entry_idx) else {
                return false;
            };
            if entry.is_bitmap() {
                if !self.remove_inner(entry) {
                    return false;
                }
            } else {
                if !self.write_field1(TRIE_VALUE_FLAG ^ TRIE_INVALID_VALUE_IN_KV, entry_idx) {
                    return false;
                }
                if entry.has_terminal_link() {
                    let val_idx = entry.value_entry_index();
                    let Some(next_bitmap) = self.read_entry(val_idx + 1) else {
                        return false;
                    };
                    if !self.free_table(val_idx, TRIE_TERMINAL_LINKED_ENTRY_COUNT) {
                        return false;
                    }
                    if !self.remove_inner(next_bitmap) {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub fn collect_entries_in_level(&self, bitmap_entry_index: i32) -> Vec<(i32, BbTrieMapResult)> {
        let mut results = Vec::new();
        let Some(root_bitmap) = self.read_entry(bitmap_entry_index) else {
            return results;
        };
        let mut stack = vec![TrieIterationState {
            table_size: root_bitmap.bitmap().count_ones() as i32,
            table_index: root_bitmap.table_index(),
            current_index: 0,
        }];
        while let Some(state) = stack.last_mut() {
            if state.table_size <= state.current_index {
                stack.pop();
                continue;
            }
            let entry_idx = state.table_index + state.current_index;
            state.current_index += 1;
            let Some(entry) = self.read_entry(entry_idx) else {
                continue;
            };
            if entry.is_bitmap() {
                stack.push(TrieIterationState {
                    table_size: entry.bitmap().count_ones() as i32,
                    table_index: entry.table_index(),
                    current_index: 0,
                });
            } else if entry.is_valid_terminal() {
                let key = entry.key() as i32;
                let res = if !entry.has_terminal_link() {
                    BbTrieMapResult {
                        value: entry.value() as u64,
                        is_valid: true,
                        next_level_bitmap_entry_index: TRIE_MAP_INVALID_INDEX,
                    }
                } else {
                    let val_idx = entry.value_entry_index();
                    match self.read_entry(val_idx) {
                        Some(ve) => BbTrieMapResult {
                            value: ve.value_of_value_entry(),
                            is_valid: true,
                            next_level_bitmap_entry_index: val_idx + 1,
                        },
                        None => continue,
                    }
                };
                results.push((key, res));
            }
        }
        results
    }
}

// ---------- V4 ProbabilityEntry ----------

pub const V4_FLAGS_SIZE: u32 = 1;
pub const V4_PROBABILITY_SIZE: u32 = 1;
pub const V4_TIMESTAMP_SIZE: u32 = 4;
pub const V4_WORD_LEVEL_SIZE: u32 = 0;
pub const V4_WORD_COUNT_SIZE: u32 = 2;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BbDecodedProbabilityEntry {
    pub flags: u8,
    pub probability: i32,
    pub historical_info: BbHistoricalInfo,
}

#[inline]
pub fn encode_probability_entry(
    flags: u8,
    probability: i32,
    historical_info: BbHistoricalInfo,
    has_historical_info: bool,
) -> u64 {
    let mut encoded = flags as u64;
    if has_historical_info {
        encoded = (encoded << (V4_TIMESTAMP_SIZE * 8)) | (historical_info.timestamp as u32 as u64);
        if V4_WORD_LEVEL_SIZE > 0 {
            encoded =
                (encoded << (V4_WORD_LEVEL_SIZE * 8)) | (historical_info.level as u8 as u64);
        }
        encoded = (encoded << (V4_WORD_COUNT_SIZE * 8)) | (historical_info.count as u16 as u64);
    } else {
        encoded = (encoded << (V4_PROBABILITY_SIZE * 8)) | (probability as u8 as u64);
    }
    encoded
}

#[inline]
fn read_bits(encoded: u64, size_bytes: u32, pos_bytes: u32) -> i32 {
    if size_bytes == 0 {
        return 0;
    }
    let mask = if size_bytes >= 8 {
        u64::MAX
    } else {
        (1u64 << (size_bytes * 8)) - 1
    };
    ((encoded >> (pos_bytes * 8)) & mask) as i32
}

#[inline]
pub fn decode_probability_entry(
    encoded: u64,
    has_historical_info: bool,
) -> BbDecodedProbabilityEntry {
    if has_historical_info {
        let flags = read_bits(
            encoded,
            V4_FLAGS_SIZE,
            V4_TIMESTAMP_SIZE + V4_WORD_LEVEL_SIZE + V4_WORD_COUNT_SIZE,
        ) as u8;
        let timestamp = read_bits(
            encoded,
            V4_TIMESTAMP_SIZE,
            V4_WORD_LEVEL_SIZE + V4_WORD_COUNT_SIZE,
        );
        let level = read_bits(encoded, V4_WORD_LEVEL_SIZE, V4_WORD_COUNT_SIZE);
        let count = read_bits(encoded, V4_WORD_COUNT_SIZE, 0);
        BbDecodedProbabilityEntry {
            flags,
            probability: NOT_A_PROBABILITY,
            historical_info: BbHistoricalInfo {
                timestamp,
                level,
                count,
            },
        }
    } else {
        let flags = read_bits(encoded, V4_FLAGS_SIZE, V4_PROBABILITY_SIZE) as u8;
        let probability = read_bits(encoded, V4_PROBABILITY_SIZE, 0);
        BbDecodedProbabilityEntry {
            flags,
            probability,
            historical_info: BbHistoricalInfo::invalid(),
        }
    }
}

// ---------- V4 TerminalPositionLookupTable ----------

pub const V4_NOT_A_TERMINAL_ID: i32 = -1;
pub const V4_TERMINAL_ADDRESS_SIZE: usize = 3;
pub const V4_NOT_A_TERMINAL_ADDRESS: u32 = 0;

pub struct TerminalPositionLookupTable {
    buf: ExtendableBuffer,
    size: usize,
}

impl Default for TerminalPositionLookupTable {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalPositionLookupTable {
    pub fn new() -> Self {
        Self {
            buf: ExtendableBuffer::new(DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE),
            size: 0,
        }
    }

    pub fn from_bytes(data: Vec<u8>) -> Self {
        let size = data.len() / V4_TERMINAL_ADDRESS_SIZE;
        Self {
            buf: ExtendableBuffer::from_original(data, DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE),
            size,
        }
    }

    #[inline]
    pub fn is_near_size_limit(&self) -> bool {
        self.buf.is_near_size_limit()
    }

    #[inline]
    pub fn next_terminal_id(&self) -> i32 {
        self.size as i32
    }

    #[inline]
    pub fn as_buffer(&self) -> &ExtendableBuffer {
        &self.buf
    }

    pub fn compact_to_vec(&self) -> Option<Vec<u8>> {
        let used_bytes = self.size.checked_mul(V4_TERMINAL_ADDRESS_SIZE)?;
        if used_bytes < self.buf.tail_position() {
            let mut compacted = TerminalPositionLookupTable::new();
            for i in 0..self.size {
                let pos = self.get_terminal_pt_node_position(i as i32);
                if !compacted.set_terminal_pt_node_position(i as i32, pos) {
                    return None;
                }
            }
            Some(compacted.buf.to_vec())
        } else {
            Some(self.buf.to_vec())
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.size
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    pub fn get_terminal_pt_node_position(&self, terminal_id: i32) -> i32 {
        if terminal_id < 0 || (terminal_id as usize) >= self.size {
            return NOT_A_DICT_POS;
        }
        let pos = (terminal_id as usize) * V4_TERMINAL_ADDRESS_SIZE;
        match self.buf.read_uint(V4_TERMINAL_ADDRESS_SIZE, pos) {
            Some(v) if v != V4_NOT_A_TERMINAL_ADDRESS => v as i32,
            _ => NOT_A_DICT_POS,
        }
    }

    pub fn set_terminal_pt_node_position(&mut self, terminal_id: i32, terminal_pos: i32) -> bool {
        if terminal_id < 0 {
            return false;
        }
        let tid = terminal_id as usize;
        while tid >= self.size {
            if !self.buf.write_uint(
                V4_NOT_A_TERMINAL_ADDRESS,
                V4_TERMINAL_ADDRESS_SIZE,
                self.size * V4_TERMINAL_ADDRESS_SIZE,
            ) {
                return false;
            }
            self.size += 1;
        }
        let encoded = if terminal_pos != NOT_A_DICT_POS {
            terminal_pos as u32
        } else {
            V4_NOT_A_TERMINAL_ADDRESS
        };
        self.buf
            .write_uint(encoded, V4_TERMINAL_ADDRESS_SIZE, tid * V4_TERMINAL_ADDRESS_SIZE)
    }

    pub fn run_gc_terminal_ids(&mut self) -> Option<Vec<(i32, i32)>> {
        let mut mapping = Vec::new();
        let mut next_new_id = 0usize;
        for old_id in 0..self.size {
            let pos = self
                .buf
                .read_uint(V4_TERMINAL_ADDRESS_SIZE, old_id * V4_TERMINAL_ADDRESS_SIZE)?;
            if pos != V4_NOT_A_TERMINAL_ADDRESS {
                if !self.buf.write_uint(
                    pos,
                    V4_TERMINAL_ADDRESS_SIZE,
                    next_new_id * V4_TERMINAL_ADDRESS_SIZE,
                ) {
                    return None;
                }
                mapping.push((old_id as i32, next_new_id as i32));
                next_new_id += 1;
            }
        }
        self.size = next_new_id;
        Some(mapping)
    }
}

// ---------- Panic-free C ABI FFI ----------

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_byte_read_uint(
    buffer: *const u8,
    size: i32,
    pos: i32,
) -> u32 {
    if buffer.is_null() || pos < 0 || !(1..=4).contains(&size) {
        return 0;
    }
    let slice = unsafe { core::slice::from_raw_parts(buffer.add(pos as usize), size as usize) };
    read_uint(slice, size as usize, 0).unwrap_or(0)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_byte_read_sint24_and_advance(buffer: *const u8, pos: *mut i32) -> i32 {
    if buffer.is_null() || pos.is_null() {
        return 0;
    }
    let p = unsafe { *pos };
    if p < 0 {
        return 0;
    }
    let slice = unsafe { core::slice::from_raw_parts(buffer.add(p as usize), 3) };
    let mut local_pos = 0usize;
    let val = read_sint24_and_advance(slice, &mut local_pos).unwrap_or(0);
    unsafe {
        *pos = p.saturating_add(local_pos as i32);
    }
    val
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_byte_write_uint_and_advance(
    buffer: *mut u8,
    data: u32,
    size: i32,
    pos: *mut i32,
) {
    if buffer.is_null() || pos.is_null() || !(1..=4).contains(&size) {
        return;
    }
    let p = unsafe { *pos };
    if p < 0 {
        return;
    }
    let slice = unsafe { core::slice::from_raw_parts_mut(buffer.add(p as usize), size as usize) };
    let mut local_pos = 0usize;
    if write_uint_and_advance(slice, data, size as usize, &mut local_pos) {
        unsafe {
            *pos = p.saturating_add(local_pos as i32);
        }
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_byte_read_code_point_and_advance(
    buffer: *const u8,
    code_point_table: *const i32,
    pos: *mut i32,
) -> i32 {
    if buffer.is_null() || pos.is_null() {
        return NOT_A_CODE_POINT;
    }
    let p = unsafe { *pos };
    if p < 0 {
        return NOT_A_CODE_POINT;
    }
    let base = unsafe { buffer.add(p as usize) };
    let first = unsafe { *base };
    let (cp, step) = if first < MINIMUM_ONE_BYTE_CHARACTER_VALUE {
        if first == CHARACTER_ARRAY_TERMINATOR {
            (NOT_A_CODE_POINT, 1usize)
        } else {
            let b = unsafe { core::slice::from_raw_parts(base, 3) };
            let v = read_uint24(b, 0).unwrap_or(0) as i32;
            (v, 3usize)
        }
    } else {
        let cp = if !code_point_table.is_null() {
            let idx = (first - MINIMUM_ONE_BYTE_CHARACTER_VALUE) as usize;
            unsafe { *code_point_table.add(idx) }
        } else {
            first as i32
        };
        (cp, 1usize)
    };
    unsafe {
        *pos = p.saturating_add(step as i32);
    }
    cp
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_byte_read_string_and_advance(
    buffer: *const u8,
    max_length: i32,
    code_point_table: *const i32,
    out_buffer: *mut i32,
    pos: *mut i32,
) -> i32 {
    if buffer.is_null() || out_buffer.is_null() || pos.is_null() || max_length <= 0 {
        return 0;
    }
    let mut len = 0i32;
    let mut cp = bb_byte_read_code_point_and_advance(buffer, code_point_table, pos);
    while cp != NOT_A_CODE_POINT && len < max_length {
        unsafe {
            *out_buffer.add(len as usize) = cp;
        }
        len += 1;
        cp = bb_byte_read_code_point_and_advance(buffer, code_point_table, pos);
    }
    len
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_byte_advance_behind_string(
    buffer: *const u8,
    max_length: i32,
    pos: *mut i32,
) -> i32 {
    if buffer.is_null() || pos.is_null() || max_length <= 0 {
        return 0;
    }
    let mut len = 0i32;
    let mut cp = bb_byte_read_code_point_and_advance(buffer, core::ptr::null(), pos);
    while cp != NOT_A_CODE_POINT && len < max_length {
        cp = bb_byte_read_code_point_and_advance(buffer, core::ptr::null(), pos);
        len += 1;
    }
    len
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_byte_calculate_required_bytes_for_code_points(
    code_points: *const i32,
    code_point_count: i32,
    writes_terminator: bool,
) -> i32 {
    if code_points.is_null() || code_point_count <= 0 {
        return if writes_terminator { 1 } else { 0 };
    }
    let slice = unsafe { core::slice::from_raw_parts(code_points, code_point_count as usize) };
    calculate_required_byte_count_to_store_code_points(slice, writes_terminator) as i32
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_byte_write_code_points_and_advance(
    buffer: *mut u8,
    code_points: *const i32,
    code_point_count: i32,
    writes_terminator: bool,
    pos: *mut i32,
) {
    if buffer.is_null() || pos.is_null() {
        return;
    }
    let slice = if !code_points.is_null() && code_point_count > 0 {
        unsafe { core::slice::from_raw_parts(code_points, code_point_count as usize) }
    } else {
        &[]
    };
    let req = calculate_required_byte_count_to_store_code_points(slice, writes_terminator);
    let p = unsafe { *pos };
    if p < 0 || req == 0 {
        return;
    }
    let out = unsafe { core::slice::from_raw_parts_mut(buffer.add(p as usize), req) };
    let mut local_pos = 0usize;
    if write_code_points_and_advance(out, slice, writes_terminator, &mut local_pos) {
        unsafe {
            *pos = p.saturating_add(local_pos as i32);
        }
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_bloom_filter_set(filter: *mut BbBloomFilter, position: i32) {
    if let Some(f) = unsafe { filter.as_mut() } {
        f.set_in_filter(position);
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_bloom_filter_is_in(filter: *const BbBloomFilter, position: i32) -> bool {
    match unsafe { filter.as_ref() } {
        Some(f) => f.is_in_filter(position),
        None => false,
    }
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_format_get_version(format_version: i32) -> i32 {
    get_format_version(format_version)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_format_detect_version(buffer: *const u8, len: usize) -> i32 {
    if buffer.is_null() || len < DICTIONARY_MINIMUM_SIZE {
        return FORMAT_UNKNOWN_VERSION;
    }
    let slice = unsafe { core::slice::from_raw_parts(buffer, len) };
    detect_format_version(slice)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_trie_map_bit_shuffled_key(key: u32) -> u32 {
    trie_map_bit_shuffled_key(key)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_prob_entry_encode(
    flags: u8,
    probability: i32,
    historical_info: BbHistoricalInfo,
    has_historical_info: bool,
) -> u64 {
    encode_probability_entry(flags, probability, historical_info, has_historical_info)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_prob_entry_decode(
    encoded: u64,
    has_historical_info: bool,
) -> BbDecodedProbabilityEntry {
    decode_probability_entry(encoded, has_historical_info)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_sparse_table_pos_in_index(id: i32, block_size: i32) -> i32 {
    if block_size <= 0 {
        return -1;
    }
    (id / block_size) * (SPARSE_TABLE_INDEX_SIZE as i32)
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_sparse_table_pos_in_content(
    id: i32,
    index: i32,
    block_size: i32,
    data_size: i32,
) -> i32 {
    if block_size <= 0 || data_size <= 0 {
        return -1;
    }
    let offset = id % block_size;
    (index * block_size + offset) * data_size
}

#[cfg_attr(feature = "c_ffi", no_mangle)]
pub extern "C" fn bb_sparse_table_index_from_content_pos(
    content_pos: i32,
    block_size: i32,
    data_size: i32,
) -> i32 {
    if block_size <= 0 || data_size <= 0 {
        return 0;
    }
    content_pos / data_size / block_size
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_byte_array_utils_vectors() {
        let code_point_table = [0x6F, 0x6B];
        let buf = [0x20u8, 0x21u8, 0x00u8, 0x01u8, 0x00u8];
        let mut pos = 0usize;
        assert_eq!(Some(0x6F), read_code_point_and_advance(&buf, Some(&code_point_table), &mut pos));
        assert_eq!(Some(0x6B), read_code_point_and_advance(&buf, Some(&code_point_table), &mut pos));
        assert_eq!(Some(0x100), read_code_point_and_advance(&buf, Some(&code_point_table), &mut pos));

        let int_buf = [0x01u8, 0x8Au8, 0x00u8, 0xAAu8];
        assert_eq!(Some(0x01), read_uint8(&int_buf, 0));
        assert_eq!(Some(0x018A), read_uint16(&int_buf, 0));
        assert_eq!(Some(0x8A00), read_uint16(&int_buf, 1));
        assert_eq!(Some(0x018A00AA), read_uint32(&int_buf, 0));

        let mut p = 0;
        assert_eq!(Some(0x18A00), read_sint24_and_advance(&int_buf, &mut p));
        p = 1;
        assert_eq!(Some(-0xA00AA), read_sint24_and_advance(&int_buf, &mut p));

        let mut wbuf = [0u8; 10];
        let mut wp = 0;
        assert!(write_code_points_and_advance(&mut wbuf, &[0x10FF00, 0x20, 0x41], true, &mut wp));
        let mut rp = 0;
        let mut out = [0i32; 4];
        assert_eq!(3, read_string_and_advance(&wbuf, None, &mut out, &mut rp));
        assert_eq!([0x10FF00, 0x20, 0x41], out[..3]);
        assert_eq!(6, rp);
    }

    #[test]
    fn upstream_bloom_filter_vectors() {
        let mut filter = BbBloomFilter::new();
        for i in 0..2000 {
            assert!(!filter.is_in_filter(i));
        }
        let inserted: Vec<i32> = (0..100).map(|i| i * 37 + 13).collect();
        for &v in &inserted {
            filter.set_in_filter(v);
        }
        for &v in &inserted {
            assert!(filter.is_in_filter(v));
        }
    }

    #[test]
    fn upstream_format_utils_vectors() {
        assert_eq!(0x9BC13AFE, MAGIC_NUMBER);
        assert_eq!(FORMAT_UNKNOWN_VERSION, detect_format_version(&[]));

        let make_hdr = |magic: u32, ver: u16| -> [u8; 12] {
            let mut b = [0u8; 12];
            b[0..4].copy_from_slice(&magic.to_be_bytes());
            b[4..6].copy_from_slice(&ver.to_be_bytes());
            b
        };
        assert_eq!(FORMAT_VERSION_202, detect_format_version(&make_hdr(MAGIC_NUMBER, 202)));
        assert_eq!(FORMAT_VERSION_402, detect_format_version(&make_hdr(MAGIC_NUMBER, 402)));
        assert_eq!(FORMAT_VERSION_403, detect_format_version(&make_hdr(MAGIC_NUMBER, 403)));
        assert_eq!(FORMAT_UNKNOWN_VERSION, detect_format_version(&make_hdr(MAGIC_NUMBER, 2)));
        assert_eq!(FORMAT_UNKNOWN_VERSION, detect_format_version(&make_hdr(MAGIC_NUMBER - 1, 202)));
        assert_eq!(FORMAT_UNKNOWN_VERSION, detect_format_version(&make_hdr(MAGIC_NUMBER, 202)[..11]));
    }

    #[test]
    fn upstream_sparse_table_vectors() {
        let mut st = SparseTable::new(
            ExtendableBuffer::new(DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE),
            ExtendableBuffer::new(DEFAULT_MAX_ADDITIONAL_BUFFER_SIZE),
            64,
            4,
        );
        assert!(!st.contains(10));
        assert!(st.set(10, 100));
        assert_eq!(100, st.get(10));
        assert!(st.contains(10));
        assert!(st.contains(63));
        assert!(!st.contains(64));
        assert!(st.set(11, 101));
        assert_eq!(100, st.get(10));
        assert_eq!(101, st.get(11));
    }

    #[test]
    fn upstream_trie_map_vectors() {
        let mut tm = BbTrieMap::new();
        assert!(tm.put_root(10, 10));
        assert_eq!(10, tm.get_root(10).value);
        assert!(tm.put_root(0x10A, 10));
        assert_eq!(10, tm.get_root(10).value);
        assert_eq!(10, tm.get_root(0x10A).value);
        assert!(tm.put_root(10, 1000));
        assert_eq!(1000, tm.get_root(10).value);
        assert!(tm.put_root(11, 1000));
        assert_eq!(1000, tm.get_root(11).value);

        let next = tm.get_next_level_bitmap_entry_index(10, TRIE_ROOT_BITMAP_ENTRY_INDEX);
        assert_ne!(TRIE_MAP_INVALID_INDEX, next);
        assert_eq!(1000, tm.get_root(10).value);
        assert!(tm.put(9, 9, next));
        assert_eq!(9, tm.get(9, next).value);
        assert!(!tm.get(11, next).is_valid);

        assert!(tm.put_root(0, 0xFFFFFFFFF));
        assert_eq!(0xFFFFFFFFF, tm.get_root(0).value);

        // Remove and iterate
        assert!(tm.remove(10, TRIE_ROOT_BITMAP_ENTRY_INDEX));
        assert!(!tm.get_root(10).is_valid);
        assert_eq!(1000, tm.get_root(11).value);

        // Multi-key stress test
        let mut tm2 = BbTrieMap::new();
        for i in 0..2000 {
            assert!(tm2.put_root(i, (i as u64) * 3 + 7));
        }
        for i in 0..2000 {
            let r = tm2.get_root(i);
            assert!(r.is_valid);
            assert_eq!((i as u64) * 3 + 7, r.value);
        }
        let entries = tm2.collect_entries_in_level(TRIE_ROOT_BITMAP_ENTRY_INDEX);
        assert_eq!(2000, entries.len());
    }

    #[test]
    fn upstream_probability_entry_and_terminal_lookup_table_vectors() {
        let enc = encode_probability_entry(0xFF, 10, BbHistoricalInfo::invalid(), false);
        assert_eq!(0xFF0A, enc);
        let dec = decode_probability_entry(enc, false);
        assert_eq!(0xFF, dec.flags);
        assert_eq!(10, dec.probability);

        let hi = BbHistoricalInfo {
            timestamp: 0x3FFFFFFF,
            level: 0,
            count: 0xABCD,
        };
        let enc_hi = encode_probability_entry(0xF0, NOT_A_PROBABILITY, hi, true);
        assert_eq!(0xF03FFFFFFFABCD, enc_hi);
        let dec_hi = decode_probability_entry(enc_hi, true);
        assert_eq!(0xF0, dec_hi.flags);
        assert_eq!(0x3FFFFFFF, dec_hi.historical_info.timestamp);
        assert_eq!(0xABCD, dec_hi.historical_info.count);

        let mut lut = TerminalPositionLookupTable::new();
        assert_eq!(NOT_A_DICT_POS, lut.get_terminal_pt_node_position(0));
        assert!(lut.set_terminal_pt_node_position(10, 100));
        assert_eq!(100, lut.get_terminal_pt_node_position(10));
        assert_eq!(NOT_A_DICT_POS, lut.get_terminal_pt_node_position(9));
        assert!(lut.set_terminal_pt_node_position(20, 200));
        assert!(lut.set_terminal_pt_node_position(30, 300));
        assert!(!lut.set_terminal_pt_node_position(-1, 400));

        let gc = lut.run_gc_terminal_ids();
        assert!(gc.is_some());
        let map = gc.unwrap_or_default();
        assert_eq!(vec![(10, 0), (20, 1), (30, 2)], map);
        assert_eq!(100, lut.get_terminal_pt_node_position(0));
        assert_eq!(200, lut.get_terminal_pt_node_position(1));
        assert_eq!(300, lut.get_terminal_pt_node_position(2));
        assert_eq!(crate::defines::MAX_WORD_LENGTH, 48);
    }
}
