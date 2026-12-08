//! Minimal safe wrapper over the Windows Performance Data Helper (PDH) API.
//!
//! Counters are added with their English names so they work on any
//! Windows display language.

use std::ptr;

use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W,
};

// PDH handles are plain `isize` values in windows-sys.
#[allow(non_camel_case_types)]
type PDH_HQUERY = isize;
#[allow(non_camel_case_types)]
type PDH_HCOUNTER = isize;

const ERROR_SUCCESS: u32 = 0;
const PDH_MORE_DATA: u32 = 0x8000_07D2;
const PDH_CSTATUS_VALID_DATA: u32 = 0x0000_0000;
const PDH_CSTATUS_NEW_DATA: u32 = 0x0000_0001;
const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
const PDH_FMT_NOCAP100: u32 = 0x0000_8000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A PDH query. Not `Send`: create and use it on the sampler thread.
pub struct Query {
    handle: PDH_HQUERY,
}

/// A counter belonging to a [`Query`]. Freed together with the query.
pub struct Counter {
    handle: PDH_HCOUNTER,
}

impl Query {
    pub fn open() -> Option<Self> {
        // SAFETY: plain FFI call with valid out-pointer.
        unsafe {
            let mut handle: PDH_HQUERY = std::mem::zeroed();
            let status = PdhOpenQueryW(ptr::null(), 0, &mut handle);
            (status as u32 == ERROR_SUCCESS).then_some(Self { handle })
        }
    }

    /// Adds a counter such as `\PhysicalDisk(*)\% Idle Time`.
    pub fn add(&self, path: &str) -> Option<Counter> {
        let path = wide(path);
        // SAFETY: `path` is NUL-terminated and outlives the call.
        unsafe {
            let mut handle: PDH_HCOUNTER = std::mem::zeroed();
            let status = PdhAddEnglishCounterW(self.handle, path.as_ptr(), 0, &mut handle);
            (status as u32 == ERROR_SUCCESS).then_some(Counter { handle })
        }
    }

    /// Takes a new sample for every counter in the query.
    pub fn collect(&self) -> bool {
        // SAFETY: handle is a valid open query.
        unsafe { PdhCollectQueryData(self.handle) as u32 == ERROR_SUCCESS }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: handle is a valid open query; closing also frees counters.
        unsafe {
            PdhCloseQuery(self.handle);
        }
    }
}

impl Counter {
    /// Returns `(instance name, value)` for every instance of a wildcard
    /// counter. Rate counters need two collections before returning data.
    pub fn values(&self) -> Vec<(String, f64)> {
        let format = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
        // Instances can appear between the size query and the data query,
        // so retry a few times on PDH_MORE_DATA.
        for _ in 0..4 {
            // SAFETY: first call only queries the required buffer size; the
            // second call writes at most `size` bytes into an 8-byte aligned
            // buffer of that size.
            unsafe {
                let mut size: u32 = 0;
                let mut count: u32 = 0;
                let status = PdhGetFormattedCounterArrayW(
                    self.handle,
                    format,
                    &mut size,
                    &mut count,
                    ptr::null_mut(),
                );
                if status as u32 != PDH_MORE_DATA || size == 0 {
                    return Vec::new();
                }

                let mut buf: Vec<u64> = vec![0; (size as usize).div_ceil(8)];
                let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
                let status =
                    PdhGetFormattedCounterArrayW(self.handle, format, &mut size, &mut count, items);
                if status as u32 == PDH_MORE_DATA {
                    continue;
                }
                if status as u32 != ERROR_SUCCESS {
                    return Vec::new();
                }

                let items = std::slice::from_raw_parts(items, count as usize);
                return items
                    .iter()
                    .filter(|it| {
                        let st = it.FmtValue.CStatus;
                        st == PDH_CSTATUS_VALID_DATA || st == PDH_CSTATUS_NEW_DATA
                    })
                    .map(|it| (pwstr_to_string(it.szName), it.FmtValue.Anonymous.doubleValue))
                    .collect();
            }
        }
        Vec::new()
    }
}

/// # Safety
/// `p` must be null or point to a NUL-terminated UTF-16 string.
unsafe fn pwstr_to_string(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0;
    while *p.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
}
