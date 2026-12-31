use std::ffi::{CStr, c_char, c_void};

/// # Safety
/// Both strings must be NUL-terminated UTF-8. The callback and context must
/// remain valid for this synchronous call. No data crosses the service boundary.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_source_layout(
    language: *const c_char,
    source: *const c_char,
    context: *mut c_void,
    visit: extern "C" fn(*mut c_void, usize, u64, usize),
) {
    let language = unsafe { CStr::from_ptr(language) }.to_string_lossy();
    let source = unsafe { CStr::from_ptr(source) }.to_string_lossy();
    let layout = super::layout(&language, &source);
    for (offset, columns) in layout.guides {
        visit(context, offset, columns, 0);
    }
    for (offset, length) in layout.headings {
        visit(context, offset, 0, length);
    }
}
