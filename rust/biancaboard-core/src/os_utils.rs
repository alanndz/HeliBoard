// SPDX-License-Identifier: GPL-3.0-only
//! Safe OS wrappers for timekeeping, file/directory operations, and memory-mapped buffers.
//!
//! Migrated from `utils/time_keeper.cpp`, `dictionary/utils/file_utils.cpp`,
//! `dictionary/utils/mmapped_buffer.cpp`, and `dictionary/utils/dict_file_writing_utils.cpp`.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::dict_utils::{write_uint_and_advance, ExtendableBuffer};

// ---------- TimeKeeper ----------

static CURRENT_TIME: AtomicI32 = AtomicI32::new(0);
static SET_FOR_TESTING: AtomicBool = AtomicBool::new(false);

pub struct TimeKeeper;

impl TimeKeeper {
    pub fn set_current_time() {
        if !SET_FOR_TESTING.load(Ordering::Relaxed) {
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs().min(i32::MAX as u64) as i32)
                .unwrap_or(0);
            CURRENT_TIME.store(secs, Ordering::Relaxed);
        }
    }

    #[inline]
    pub fn peek_current_time() -> i32 {
        CURRENT_TIME.load(Ordering::Relaxed)
    }

    pub fn start_test_mode_with_force_current_time(current_time: i32) {
        CURRENT_TIME.store(current_time, Ordering::Relaxed);
        SET_FOR_TESTING.store(true, Ordering::Relaxed);
    }

    pub fn stop_test_mode() {
        SET_FOR_TESTING.store(false, Ordering::Relaxed);
    }
}

// ---------- FileUtils & DictFileWritingUtils ----------

pub const TEMP_FILE_SUFFIX_FOR_WRITING_DICT_FILE: &str = ".tmp";
pub const SIZE_OF_BUFFER_SIZE_FIELD: usize = 4;
pub const VER4_HEADER_FILE_EXTENSION: &str = ".header";
pub const VER4_BODY_FILE_EXTENSION: &str = ".body";

pub fn exists_dir(path: &Path) -> bool {
    fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
}

pub fn get_file_size(path: &Path) -> Option<usize> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    usize::try_from(meta.len()).ok()
}

pub fn remove_dir_and_files(dir_path: &Path) -> bool {
    remove_dir_and_files_retries(dir_path, 5)
}

fn remove_dir_and_files_retries(dir_path: &Path, max_tries: usize) -> bool {
    let entries = match fs::read_dir(dir_path) {
        Ok(e) => e,
        Err(_) => return true, // Matches C++ FileUtils::removeDirAndFiles when opendir fails
    };
    for entry_res in entries {
        let Ok(entry) = entry_res else {
            continue;
        };
        let path = entry.path();
        if path.is_dir() {
            continue;
        }
        if fs::remove_file(&path).is_err() {
            return false;
        }
    }
    if fs::remove_dir(dir_path).is_err() {
        if max_tries > 0 {
            return remove_dir_and_files_retries(dir_path, max_tries - 1);
        }
        return false;
    }
    true
}

pub fn dict_basename(path: &Path) -> Option<String> {
    path.file_name()?.to_str().map(|s| s.to_string())
}

pub fn path_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

pub fn header_file_path_in_dict_dir(dict_dir_path: &Path) -> Option<PathBuf> {
    let name = dict_basename(dict_dir_path)?;
    Some(dict_dir_path.join(format!("{name}{VER4_HEADER_FILE_EXTENSION}")))
}

pub fn body_file_path_in_dict_dir(dict_dir_path: &Path) -> Option<PathBuf> {
    let name = dict_basename(dict_dir_path)?;
    Some(dict_dir_path.join(format!("{name}{VER4_BODY_FILE_EXTENSION}")))
}

pub fn write_extendable_buffer_raw<W: Write>(writer: &mut W, buf: &ExtendableBuffer) -> bool {
    let (orig, add) = buf.as_slices();
    if !orig.is_empty() && writer.write_all(orig).is_err() {
        return false;
    }
    if !add.is_empty() && writer.write_all(add).is_err() {
        return false;
    }
    true
}

pub fn write_buffer_to_file_tail<W: Write>(writer: &mut W, buf: &ExtendableBuffer) -> bool {
    let Ok(len_u32) = u32::try_from(buf.tail_position()) else {
        return false;
    };
    let mut size_bytes = [0u8; SIZE_OF_BUFFER_SIZE_FIELD];
    let mut pos = 0usize;
    if !write_uint_and_advance(&mut size_bytes, len_u32, SIZE_OF_BUFFER_SIZE_FIELD, &mut pos) {
        return false;
    }
    if writer.write_all(&size_bytes).is_err() {
        return false;
    }
    write_extendable_buffer_raw(writer, buf)
}

pub fn write_bytes_to_file_tail<W: Write>(writer: &mut W, data: &[u8]) -> bool {
    let Ok(len_u32) = u32::try_from(data.len()) else {
        return false;
    };
    let mut size_bytes = [0u8; SIZE_OF_BUFFER_SIZE_FIELD];
    let mut pos = 0usize;
    if !write_uint_and_advance(&mut size_bytes, len_u32, SIZE_OF_BUFFER_SIZE_FIELD, &mut pos) {
        return false;
    }
    if writer.write_all(&size_bytes).is_err() {
        return false;
    }
    if !data.is_empty() && writer.write_all(data).is_err() {
        return false;
    }
    true
}

pub fn flush_buffer_to_new_file(file_path: &Path, buf: &ExtendableBuffer) -> bool {
    let mut file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file_path)
    {
        Ok(f) => f,
        Err(_) => return false,
    };
    if !write_extendable_buffer_raw(&mut file, buf) {
        drop(file);
        let _ = fs::remove_file(file_path);
        return false;
    }
    file.flush().is_ok()
}

// ---------- MmappedBuffer ----------

#[cfg(unix)]
mod unix_mmap {
    use std::ffi::c_void;
    use std::os::unix::io::AsRawFd;

    const PROT_READ: i32 = 1;
    const MAP_PRIVATE: i32 = 2;

    #[cfg(target_os = "android")]
    const SC_PAGESIZE: i32 = 39;
    #[cfg(not(target_os = "android"))]
    const SC_PAGESIZE: i32 = 30;

    extern "C" {
        fn mmap(
            addr: *mut c_void,
            length: usize,
            prot: i32,
            flags: i32,
            fd: i32,
            offset: isize,
        ) -> *mut c_void;
        fn munmap(addr: *mut c_void, length: usize) -> i32;
        fn sysconf(name: i32) -> isize;
    }

    pub struct MmapRegion {
        base_ptr: *mut c_void,
        aligned_size: usize,
        offset_in_page: usize,
        data_len: usize,
        _file: std::fs::File,
    }

    // SAFETY: MmapRegion maps read-only private pages and never mutates them.
    unsafe impl Send for MmapRegion {}
    unsafe impl Sync for MmapRegion {}

    impl MmapRegion {
        pub fn try_map(file: std::fs::File, offset: usize, size: usize) -> Result<Self, std::fs::File> {
            if size == 0 {
                return Err(file);
            }
            let raw_page = unsafe { sysconf(SC_PAGESIZE) };
            let page_size = if raw_page > 0 {
                raw_page as usize
            } else {
                4096usize
            };
            let offset_in_page = offset % page_size;
            let aligned_offset = offset - offset_in_page;
            let Some(aligned_size) = size.checked_add(offset_in_page) else {
                return Err(file);
            };
            let Ok(aligned_offset_isize) = isize::try_from(aligned_offset) else {
                return Err(file);
            };
            let ptr = unsafe {
                mmap(
                    std::ptr::null_mut(),
                    aligned_size,
                    PROT_READ,
                    MAP_PRIVATE,
                    file.as_raw_fd(),
                    aligned_offset_isize,
                )
            };
            let map_failed = (!0usize) as *mut c_void;
            if ptr.is_null() || ptr == map_failed {
                return Err(file);
            }
            Ok(Self {
                base_ptr: ptr,
                aligned_size,
                offset_in_page,
                data_len: size,
                _file: file,
            })
        }

        #[inline]
        pub fn as_slice(&self) -> &[u8] {
            unsafe {
                let start = (self.base_ptr as *const u8).add(self.offset_in_page);
                std::slice::from_raw_parts(start, self.data_len)
            }
        }
    }

    impl Drop for MmapRegion {
        fn drop(&mut self) {
            if self.aligned_size > 0 && !self.base_ptr.is_null() {
                unsafe {
                    let _ = munmap(self.base_ptr, self.aligned_size);
                }
            }
        }
    }
}

enum BufferBacking {
    Owned(Vec<u8>),
    #[cfg(unix)]
    Mapped(unix_mmap::MmapRegion),
}

/// Read-only memory-mapped (or owned fallback) file view supporting arbitrary file offsets.
pub struct MmappedBuffer {
    backing: BufferBacking,
}

impl MmappedBuffer {
    pub fn from_vec(data: Vec<u8>) -> Self {
        Self {
            backing: BufferBacking::Owned(data),
        }
    }

    pub fn open_file(path: &Path) -> Option<Self> {
        let size = get_file_size(path)?;
        if size == 0 {
            return Some(Self::from_vec(Vec::new()));
        }
        Self::open_slice(path, 0, size)
    }

    pub fn open_slice(path: &Path, offset: usize, size: usize) -> Option<Self> {
        let file = File::open(path).ok()?;
        let file_len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        let effective_size = if size == 0 {
            file_len.saturating_sub(offset)
        } else {
            size
        };
        if effective_size == 0 {
            return Some(Self::from_vec(Vec::new()));
        }
        let end = offset.checked_add(effective_size)?;
        if end > file_len {
            return None;
        }

        #[cfg(unix)]
        let mut file = match unix_mmap::MmapRegion::try_map(file, offset, effective_size) {
            Ok(region) => {
                return Some(Self {
                    backing: BufferBacking::Mapped(region),
                });
            }
            Err(f) => f,
        };
        #[cfg(not(unix))]
        let mut file = file;

        if offset > 0 && file.seek(SeekFrom::Start(offset as u64)).is_err() {
            return None;
        }
        let mut data = vec![0u8; effective_size];
        file.read_exact(&mut data).ok()?;
        Some(Self::from_vec(data))
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        match &self.backing {
            BufferBacking::Owned(v) => v.as_slice(),
            #[cfg(unix)]
            BufferBacking::Mapped(m) => m.as_slice(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.as_slice().len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
    }
}

#[cfg(test)]
pub static TEST_TIME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_keeper_test_mode_round_trip() {
        let _guard = TEST_TIME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        TimeKeeper::start_test_mode_with_force_current_time(1_700_000_000);
        TimeKeeper::set_current_time();
        assert_eq!(TimeKeeper::peek_current_time(), 1_700_000_000);
        TimeKeeper::stop_test_mode();
        TimeKeeper::set_current_time();
        assert!(TimeKeeper::peek_current_time() > 0);
    }

    #[test]
    fn mmapped_buffer_reads_full_and_sliced_file() {
        let dir = std::env::temp_dir().join(format!(
            "bb_os_utils_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("sample.bin");
        let payload: Vec<u8> = (0u8..=255u8).cycle().take(10_000).collect();
        fs::write(&file_path, &payload).unwrap();

        let full = MmappedBuffer::open_file(&file_path).unwrap();
        assert_eq!(full.as_slice(), payload.as_slice());

        let slice = MmappedBuffer::open_slice(&file_path, 4099, 1234).unwrap();
        assert_eq!(slice.as_slice(), &payload[4099..4099 + 1234]);

        assert!(remove_dir_and_files(&dir));
        assert!(!exists_dir(&dir));
    }
}
