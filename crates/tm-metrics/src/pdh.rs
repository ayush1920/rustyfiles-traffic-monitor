use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::core::PCWSTR;

#[derive(Clone, Debug)]
pub struct CounterValueItem {
    pub name: String,
    pub value: f64,
}

/// Locale-invariant Win32 PDH counter wrapper (`PdhAddEnglishCounterW`).
pub struct PdhQuery {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    warmed_up: bool,
}

// PDH_HQUERY and PDH_HCOUNTER are opaque handles safe to move between threads when protected by &mut self.
unsafe impl Send for PdhQuery {}

impl PdhQuery {
    pub fn open_english(counter_path: &str) -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if status != ERROR_SUCCESS.0 {
            return None;
        }

        let wide: Vec<u16> = OsStr::new(counter_path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut counter = PDH_HCOUNTER::default();
        let status = unsafe {
            PdhAddEnglishCounterW(query, PCWSTR::from_raw(wide.as_ptr()), 0, &mut counter)
        };
        if status != ERROR_SUCCESS.0 {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return None;
        }

        // Initial collection warms up rate/delta counters.
        let _ = unsafe { PdhCollectQueryData(query) };

        Some(Self {
            query,
            counter,
            warmed_up: false,
        })
    }

    pub fn collect_scalar(&mut self) -> Option<f64> {
        let status = unsafe { PdhCollectQueryData(self.query) };
        if status != ERROR_SUCCESS.0 {
            return None;
        }
        self.warmed_up = true;

        let mut value_type = 0u32;
        let mut fmt_value = PDH_FMT_COUNTERVALUE::default();
        let status = unsafe {
            PdhGetFormattedCounterValue(
                self.counter,
                PDH_FMT_DOUBLE,
                Some(&mut value_type),
                &mut fmt_value,
            )
        };
        if status != ERROR_SUCCESS.0 {
            return None;
        }
        let v = unsafe { fmt_value.Anonymous.doubleValue };
        if v.is_finite() { Some(v) } else { None }
    }

    pub fn collect_array(&mut self) -> Option<Vec<CounterValueItem>> {
        let status = unsafe { PdhCollectQueryData(self.query) };
        if status != ERROR_SUCCESS.0 {
            return None;
        }
        self.warmed_up = true;

        let mut buffer_size = 0u32;
        let mut item_count = 0u32;
        let status = unsafe {
            PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut buffer_size,
                &mut item_count,
                None,
            )
        };

        if status != PDH_MORE_DATA || buffer_size == 0 {
            return if status == ERROR_SUCCESS.0 {
                Some(Vec::new())
            } else {
                None
            };
        }

        const _: () = assert!(
            std::mem::align_of::<PDH_FMT_COUNTERVALUE_ITEM_W>() <= std::mem::align_of::<u64>()
        );
        let item_size = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let cap_items = (buffer_size as usize).div_ceil(item_size).max(1);
        let mut buffer: Vec<u64> =
            vec![0u64; (cap_items * item_size + 64).div_ceil(std::mem::size_of::<u64>())];
        let mut actual_size = (buffer.len() * std::mem::size_of::<u64>()) as u32;
        let status = unsafe {
            PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut actual_size,
                &mut item_count,
                Some(buffer.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W),
            )
        };
        if status != ERROR_SUCCESS.0 {
            return None;
        }
        if (item_count as usize).saturating_mul(item_size)
            > buffer.len() * std::mem::size_of::<u64>()
        {
            return None;
        }

        let items_ptr = buffer.as_ptr() as *const PDH_FMT_COUNTERVALUE_ITEM_W;
        let slice = unsafe { std::slice::from_raw_parts(items_ptr, item_count as usize) };
        let mut out = Vec::with_capacity(slice.len());
        for item in slice {
            let name = if item.szName.is_null() {
                String::new()
            } else {
                unsafe { pwstr_to_string(item.szName.0) }
            };
            let val = unsafe { item.FmtValue.Anonymous.doubleValue };
            if val.is_finite() {
                out.push(CounterValueItem { name, value: val });
            }
        }
        Some(out)
    }

    pub fn is_warmed_up(&self) -> bool {
        self.warmed_up
    }
}

impl Drop for PdhQuery {
    fn drop(&mut self) {
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

pub(crate) unsafe fn pwstr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while len < 4096 {
        let ch = unsafe { *ptr.add(len) };
        if ch == 0 {
            break;
        }
        len += 1;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf16_lossy(slice)
}
