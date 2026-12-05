//! Minimal safe wrapper over PDH (Performance Data Helper) counters.
//! Counter paths use English names (`PdhAddEnglishCounterW`) so they work on
//! any Windows display language.

use crate::win::{from_wide_ptr, wide};
use windows_sys::Win32::System::Performance::*;

const PDH_MORE_DATA: u32 = 0x8000_07D2;
const PDH_FMT_NOCAP100: u32 = 0x0000_8000;
const FMT: u32 = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdhError(pub u32);

impl std::fmt::Display for PdhError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self.0 {
            0xC000_0BB8 => "PDH_CSTATUS_NO_OBJECT (counter set not present)",
            0xC000_0BB9 => "PDH_CSTATUS_NO_COUNTER",
            0xC000_0BC0 => "PDH_CSTATUS_BAD_COUNTERNAME",
            0xC000_0BC6 => "PDH_INVALID_DATA (no sample yet)",
            0x8000_07D5 => "PDH_NO_DATA",
            0x800007D0 => "PDH_CSTATUS_NO_MACHINE",
            _ => "PDH error",
        };
        write!(f, "{name} 0x{:08X}", self.0)
    }
}
impl std::error::Error for PdhError {}

pub struct Query {
    handle: PDH_HQUERY,
    counters: Vec<PDH_HCOUNTER>,
    paths: Vec<String>,
}

// PDH handles are plain kernel-side handles; the query is only used from one
// thread at a time (the scheduler thread).
unsafe impl Send for Query {}

impl Query {
    pub fn new() -> Result<Self, PdhError> {
        let mut h: PDH_HQUERY = unsafe { std::mem::zeroed() };
        let rc = unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut h) };
        if rc != 0 {
            return Err(PdhError(rc));
        }
        Ok(Self { handle: h, counters: Vec::new(), paths: Vec::new() })
    }

    /// Adds a counter and returns its index.
    pub fn add(&mut self, path: &str) -> Result<usize, PdhError> {
        let w = wide(path);
        let mut c: PDH_HCOUNTER = unsafe { std::mem::zeroed() };
        let rc = unsafe { PdhAddEnglishCounterW(self.handle, w.as_ptr(), 0, &mut c) };
        if rc != 0 {
            return Err(PdhError(rc));
        }
        self.counters.push(c);
        self.paths.push(path.to_string());
        Ok(self.counters.len() - 1)
    }

    pub fn path(&self, idx: usize) -> &str {
        &self.paths[idx]
    }

    pub fn collect(&mut self) -> Result<(), PdhError> {
        let rc = unsafe { PdhCollectQueryData(self.handle) };
        if rc != 0 {
            return Err(PdhError(rc));
        }
        Ok(())
    }

    pub fn value(&self, idx: usize) -> Result<f64, PdhError> {
        let mut v: PDH_FMT_COUNTERVALUE = unsafe { std::mem::zeroed() };
        let rc = unsafe { PdhGetFormattedCounterValue(self.counters[idx], FMT, std::ptr::null_mut(), &mut v) };
        if rc != 0 {
            return Err(PdhError(rc));
        }
        if v.CStatus != PDH_CSTATUS_VALID_DATA && v.CStatus != PDH_CSTATUS_NEW_DATA {
            return Err(PdhError(v.CStatus));
        }
        Ok(unsafe { v.Anonymous.doubleValue })
    }

    /// All instances of a wildcard counter, e.g. `\GPU Engine(*)\Utilization Percentage`.
    pub fn array(&self, idx: usize) -> Result<Vec<(String, f64)>, PdhError> {
        let counter = self.counters[idx];
        let mut size: u32 = 0;
        let mut count: u32 = 0;
        let rc = unsafe { PdhGetFormattedCounterArrayW(counter, FMT, &mut size, &mut count, std::ptr::null_mut()) };
        if rc != PDH_MORE_DATA {
            if rc == 0 {
                return Ok(Vec::new());
            }
            return Err(PdhError(rc));
        }
        // Buffer holds the item array followed by the instance name strings.
        let mut buf: Vec<u64> = vec![0; (size as usize).div_ceil(8) + 1];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let rc = unsafe { PdhGetFormattedCounterArrayW(counter, FMT, &mut size, &mut count, items) };
        if rc != 0 {
            return Err(PdhError(rc));
        }
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            let item = unsafe { &*items.add(i) };
            let st = item.FmtValue.CStatus;
            if st != PDH_CSTATUS_VALID_DATA && st != PDH_CSTATUS_NEW_DATA {
                continue;
            }
            let name = unsafe { from_wide_ptr(item.szName) };
            out.push((name, unsafe { item.FmtValue.Anonymous.doubleValue }));
        }
        Ok(out)
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.handle);
        }
    }
}

/// A set of optional counters: each one that fails to add is recorded as
/// unsupported instead of failing the whole collector.
pub struct CounterSet {
    pub query: Query,
    slots: Vec<Option<usize>>,
    errors: Vec<Option<PdhError>>,
}

impl CounterSet {
    pub fn new(paths: &[&str]) -> Result<Self, PdhError> {
        let mut query = Query::new()?;
        let mut slots = Vec::new();
        let mut errors = Vec::new();
        for p in paths {
            match query.add(p) {
                Ok(i) => {
                    slots.push(Some(i));
                    errors.push(None);
                }
                Err(e) => {
                    tracing::debug!("PDH counter unavailable: {p}: {e}");
                    slots.push(None);
                    errors.push(Some(e));
                }
            }
        }
        // Prime rate counters: the first collect gives no rate.
        let _ = query.collect();
        Ok(Self { query, slots, errors })
    }

    pub fn collect(&mut self) -> Result<(), PdhError> {
        self.query.collect()
    }

    pub fn available(&self, slot: usize) -> bool {
        self.slots.get(slot).copied().flatten().is_some()
    }

    pub fn add_error(&self, slot: usize) -> Option<PdhError> {
        self.errors.get(slot).copied().flatten()
    }

    pub fn value(&self, slot: usize) -> Option<f64> {
        let i = self.slots.get(slot).copied().flatten()?;
        self.query.value(i).ok()
    }

    pub fn value_result(&self, slot: usize) -> Result<f64, PdhError> {
        match self.slots.get(slot).copied().flatten() {
            Some(i) => self.query.value(i),
            None => Err(self.add_error(slot).unwrap_or(PdhError(0xC000_0BB9))),
        }
    }

    pub fn array(&self, slot: usize) -> Option<Vec<(String, f64)>> {
        let i = self.slots.get(slot).copied().flatten()?;
        self.query.array(i).ok()
    }
}
