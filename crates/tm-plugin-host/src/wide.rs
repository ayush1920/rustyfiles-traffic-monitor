/// Maximum UTF-16 code units scanned when copying a raw `*const u16` returned by a plugin.
pub const MAX_PLUGIN_WIDE_LEN: usize = 4096;

/// Copies a null-terminated UTF-16 pointer returned by a plugin into an owned `String`,
/// scanning at most `MAX_PLUGIN_WIDE_LEN` code units. Null pointers map to `""`.
///
/// # Safety
/// If `ptr` is non-null, it must point to valid readable UTF-16 memory up to the
/// first null terminator or `MAX_PLUGIN_WIDE_LEN` code units.
pub unsafe fn read_wide_ptr(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while len < MAX_PLUGIN_WIDE_LEN {
        let ch = unsafe { *ptr.add(len) };
        if ch == 0 {
            break;
        }
        len += 1;
    }
    if len == 0 {
        return String::new();
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf16_lossy(slice)
}

/// Encodes a Rust `&str` as a null-terminated UTF-16 `Vec<u16>`.
pub fn to_wide_null(s: &str) -> Vec<u16> {
    let mut out: Vec<u16> = s.encode_utf16().collect();
    out.push(0);
    out
}

/// Writes a Rust `&str` into a reusable null-terminated UTF-16 scratch buffer and returns
/// the pointer to its start.
pub fn write_wide_scratch(buf: &mut Vec<u16>, s: &str) -> *const u16 {
    buf.clear();
    buf.extend(s.encode_utf16());
    buf.push(0);
    buf.as_ptr()
}
