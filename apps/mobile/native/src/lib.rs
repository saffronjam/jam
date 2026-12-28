//! The phone owns a local mirror. No PTY writer or window-size callback is installed.
use libghostty_vt::{Terminal, terminal::ScrollViewport};
use std::{
    ffi::{CStr, CString},
    os::raw::c_char,
    ptr, slice,
};

// Flutter forwards the formatted line to the device log via debugPrint.
#[unsafe(no_mangle)]
unsafe extern "C" fn jam_mobile_log_warning(message: *const c_char) -> *mut c_char {
    let message = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    let line = jam_log::record(jam_log::Level::Warn, "jam-mobile", message);
    CString::new(line).unwrap().into_raw()
}

struct Mirror {
    term: Terminal<'static, 'static>,
    hold: jam_vt::HeldFrame,
}

// Dart retains a handle on one isolate and frees it before replacing the pane.
#[unsafe(no_mangle)]
unsafe extern "C" fn jam_mobile_snapshot(data: *const u8, len: usize) -> *mut Mirror {
    let bytes = unsafe { slice::from_raw_parts(data, len) };
    let Ok(mut term) = jam_vt::restore(bytes) else {
        return ptr::null_mut();
    };
    let Ok(hold) = jam_vt::observe_render_hold(&mut term, std::sync::Arc::new(true.into())) else {
        return ptr::null_mut();
    };
    Box::into_raw(Box::new(Mirror { term, hold }))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jam_mobile_output(term: &mut Mirror, data: *const u8, len: usize) {
    term.term
        .vt_write(unsafe { slice::from_raw_parts(data, len) });
}

#[unsafe(no_mangle)]
extern "C" fn jam_mobile_geometry(term: &mut Mirror, cols: u16, rows: u16) -> bool {
    cols > 0 && rows > 0 && term.term.resize(cols, rows, 0, 0).is_ok()
}

#[unsafe(no_mangle)]
extern "C" fn jam_mobile_scroll(term: &mut Mirror, delta: i32) {
    term.term
        .scroll_viewport(ScrollViewport::Delta(delta as isize));
}

#[unsafe(no_mangle)]
extern "C" fn jam_mobile_frame(mirror: &mut Mirror) -> *mut c_char {
    let Ok(frame) = jam_vt::complete_frame(&mut mirror.term, &mirror.hold, true) else {
        return ptr::null_mut();
    };
    // Empty string means a synchronized redraw is still in progress.
    let bytes = frame
        .and_then(|f| {
            let mut runs: Vec<(usize, &jam_vt::Cell)> = Vec::new();
            for cell in &f.cells {
                if let Some((count, previous)) = runs.last_mut()
                    && *previous == cell
                {
                    *count += 1;
                } else {
                    runs.push((1, cell));
                }
            }
            serde_json::to_vec(&serde_json::json!({
                "cols": f.cols, "rows": f.rows, "runs": runs, "cursor": f.cursor,
                "cursor_visible": f.cursor_visible, "cursor_style": f.cursor_style,
                "wrapped_rows": f.wrapped_rows
            }))
            .ok()
        })
        .unwrap_or_default();
    CString::new(bytes).map_or(ptr::null_mut(), CString::into_raw)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jam_mobile_free_string(text: *mut c_char) {
    drop(unsafe { CString::from_raw(text) });
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jam_mobile_free(term: *mut Mirror) {
    drop(unsafe { Box::from_raw(term) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    #[test]
    fn mobile_frame_restores_the_host_parser_and_geometry() {
        let mut source = jam_vt::terminal(27, 8).unwrap();
        source.vt_write("desktop 界\x1b[?1049h\x1b[H\x1b[38;2;1;2;".as_bytes());
        let snapshot = source.encode_snapshot_alloc(None).unwrap().unwrap();
        unsafe {
            let handle = jam_mobile_snapshot(snapshot.as_ptr(), snapshot.len());
            assert!(!handle.is_null());
            let bytes = b"3mX";
            jam_mobile_output(&mut *handle, bytes.as_ptr(), bytes.len());
            let raw = jam_mobile_frame(&mut *handle);
            assert!(!raw.is_null());
            let frame: serde_json::Value =
                serde_json::from_slice(CStr::from_ptr(raw).to_bytes()).unwrap();
            assert_eq!(frame["cols"], 27);
            assert_eq!(frame["rows"], 8);
            assert_eq!(frame["runs"][0][1]["text"], "X");
            assert_eq!(frame["runs"][0][1]["fg"], serde_json::json!([1, 2, 3]));
            assert!(jam_mobile_geometry(&mut *handle, 32, 12));
            assert_eq!(source.cols().unwrap(), 27);
            jam_mobile_free_string(raw);
            jam_mobile_free(handle);
        }
    }
}
