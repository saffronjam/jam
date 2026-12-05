//! Load the optional GTK 4 WebKit runtime only when a formatted preview is used.
use anyhow::{Context, Result, bail};
use futures_channel::mpsc;
use futures_util::StreamExt;
use glib::translate::{FromGlib, ToGlibPtr, from_glib_full, from_glib_none};
use gtk::{gio, glib, prelude::*};
use libloading::Library;
use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, CString, c_char, c_void},
    path::{Path, PathBuf},
    rc::Rc,
    sync::OnceLock,
};

type ViewType = unsafe extern "C" fn() -> glib::ffi::GType;
type NewSession = unsafe extern "C" fn() -> *mut glib::gobject_ffi::GObject;
type Load = unsafe extern "C" fn(*mut c_void, *const c_char);
type Evaluate = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    isize,
    *const c_char,
    *const c_char,
    *mut c_void,
    *mut c_void,
    *mut c_void,
);
type Ignore = unsafe extern "C" fn(*mut c_void);
type GetPointer = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type Uri = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type Register = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    unsafe extern "C" fn(*mut glib::gobject_ffi::GObject, *mut c_void),
    *mut c_void,
    unsafe extern "C" fn(*mut c_void),
);
type Finish = unsafe extern "C" fn(*mut c_void, *mut c_void, i64, *const c_char);

struct WebKit {
    _library: Library,
    view_type: ViewType,
    session: NewSession,
    load: Load,
    evaluate: Evaluate,
    ignore: Ignore,
    context: NewSession,
    register: Register,
    scheme_uri: Uri,
    finish: Finish,
    finish_error: unsafe extern "C" fn(*mut c_void, *mut glib::ffi::GError),
    action: GetPointer,
    request: GetPointer,
    uri: Uri,
    gesture: unsafe extern "C" fn(*mut c_void) -> glib::ffi::gboolean,
}

impl WebKit {
    fn get() -> Result<&'static Self> {
        static LIBRARY: OnceLock<Result<WebKit, String>> = OnceLock::new();
        LIBRARY
            .get_or_init(|| -> Result<WebKit, String> {
                // The versioned GTK 4 ABI exports these signatures. Keep the library
                // mapped for the lifetime of the registered GObject types.
                let load = || unsafe {
                    let lib = Library::new("libwebkitgtk-6.0.so.4")?;
                    Ok::<_, libloading::Error>(WebKit {
                        view_type: *lib.get(b"webkit_web_view_get_type\0")?,
                        session: *lib.get(b"webkit_network_session_new_ephemeral\0")?,
                        load: *lib.get(b"webkit_web_view_load_uri\0")?,
                        evaluate: *lib.get(b"webkit_web_view_evaluate_javascript\0")?,
                        ignore: *lib.get(b"webkit_policy_decision_ignore\0")?,
                        context: *lib.get(b"webkit_web_context_new\0")?,
                        register: *lib.get(b"webkit_web_context_register_uri_scheme\0")?,
                        scheme_uri: *lib.get(b"webkit_uri_scheme_request_get_uri\0")?,
                        finish: *lib.get(b"webkit_uri_scheme_request_finish\0")?,
                        finish_error: *lib.get(b"webkit_uri_scheme_request_finish_error\0")?,
                        action: *lib
                            .get(b"webkit_navigation_policy_decision_get_navigation_action\0")?,
                        request: *lib.get(b"webkit_navigation_action_get_request\0")?,
                        uri: *lib.get(b"webkit_uri_request_get_uri\0")?,
                        gesture: *lib.get(b"webkit_navigation_action_is_user_gesture\0")?,
                        _library: lib,
                    })
                };
                load().map_err(|e| e.to_string())
            })
            .as_ref()
            .map_err(|e| anyhow::anyhow!("Formatted Markdown requires WebKitGTK 6.0: {e}"))
    }
}

pub(super) fn assets() -> Result<PathBuf> {
    let path = std::env::current_exe()?
        .parent()
        .and_then(|p| p.parent())
        .context("Missing installation prefix")?
        .join("share/jam/file-preview");
    Ok(path)
}

pub fn availability() -> (bool, bool) {
    let Ok(dir) = assets() else {
        return (false, false);
    };
    let markdown = WebKit::get().is_ok()
        && [
            "preview.html",
            "preview.css",
            "preview.js",
            "markdown-it.min.js",
        ]
        .iter()
        .all(|p| dir.join(p).is_file());
    (markdown, markdown && dir.join("mermaid.min.js").is_file())
}

type Requests = RefCell<mpsc::Sender<glib::Object>>;

unsafe extern "C" fn enqueue(request: *mut glib::gobject_ffi::GObject, data: *mut c_void) {
    // WebKit owns the queue until it calls destroy, and invokes both on the GTK thread.
    let queue = unsafe { &*data.cast::<Requests>() };
    let request = unsafe { from_glib_none::<_, glib::Object>(request) };
    if let Err(e) = queue.borrow_mut().try_send(request) {
        fail(&e.into_inner(), "Image queue is full");
    }
}
unsafe extern "C" fn destroy(data: *mut c_void) {
    drop(unsafe { Box::from_raw(data.cast::<Requests>()) });
}
fn fail(request: &glib::Object, message: &str) {
    let err = glib::Error::new(gio::IOErrorEnum::Failed, message);
    if let Ok(kit) = WebKit::get() {
        unsafe { (kit.finish_error)(request.as_ptr().cast(), err.to_glib_none().0) };
    }
}
fn image_context(kit: &'static WebKit, path: &Path, pane: &str) -> Result<glib::Object> {
    let directory = path
        .parent()
        .context("Missing document directory")?
        .to_owned();
    let pane = pane.to_owned();
    let context = unsafe { from_glib_full::<_, glib::Object>((kit.context)()) };
    let (send, receive) = mpsc::channel::<glib::Object>(24);
    let queue = Box::into_raw(Box::new(RefCell::new(send)));
    unsafe {
        (kit.register)(
            context.as_ptr().cast(),
            c"jam-image".as_ptr(),
            enqueue,
            queue.cast(),
            destroy,
        )
    };
    glib::spawn_future_local(receive.for_each_concurrent(2, move |request| {
        let ptr = unsafe { (kit.scheme_uri)(request.as_ptr().cast()) };
        let uri = (!ptr.is_null()).then(|| {
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned()
        });
        let pane = pane.clone();
        let directory = directory.clone();
        async move {
            let result = gio::spawn_blocking(move || {
                let query = uri
                    .as_deref()
                    .and_then(|s| s.strip_prefix("jam-image://preview/?path="))
                    .context("Invalid image URL")?;
                let path = glib::Uri::unescape_string(&query.replace('+', " "), None)
                    .context("Invalid image path")?;
                crate::preview::markdown_image(&pane, &directory, &path)
            })
            .await;
            if let Ok(Ok((bytes, mime))) = result {
                let len = bytes.len() as i64;
                let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(bytes));
                let mime = CString::new(mime).expect("validated MIME type");
                unsafe {
                    (kit.finish)(
                        request.as_ptr().cast(),
                        stream.as_ptr().cast(),
                        len,
                        mime.as_ptr(),
                    )
                };
            } else {
                fail(&request, "Image unavailable");
            }
        }
    }));
    Ok(context)
}

pub fn view(source: &str, path: &Path, pane: &str) -> Result<gtk::Widget> {
    page(
        path,
        pane,
        "preview.html",
        format!(
            "renderMarkdown({}, {}, {})",
            serde_json::to_string(source)?,
            adw::StyleManager::default().is_dark(),
            serde_json::to_string(path)?
        ),
    )
}

pub fn comparison(
    path: &Path,
    pane: &str,
    original: &str,
    working: &str,
    line: u64,
    theme: crate::theme::Theme,
) -> Result<gtk::Widget> {
    let dark = adw::StyleManager::default().is_dark();
    let palette = theme.palette(dark);
    let background = if palette.background.starts_with('#') {
        palette.background.into()
    } else {
        format!("#{:06x}", palette.surface)
    };
    let code = format!(
        "applyAppearance({dark},{},{});renderDiff({},{},{},{line})",
        serde_json::to_string(&theme.syntax(dark))?,
        serde_json::to_string(&background)?,
        serde_json::to_string(original)?,
        serde_json::to_string(working)?,
        serde_json::to_string(crate::source::language(path))?
    );
    page(path, pane, "diff.html", code)
}

fn page(path: &Path, pane: &str, resource: &str, script: String) -> Result<gtk::Widget> {
    let kit = WebKit::get()?;
    let file = assets()?.join(resource);
    if !file.is_file() {
        bail!("The preview resources are missing.");
    }
    let url = CString::new(gio::File::for_path(file).uri().as_str())?;
    let code = CString::new(script)?;
    // Both pointers are created by the loaded WebKit runtime on GTK's main thread.
    let (ty, session) = unsafe {
        (
            glib::Type::from_glib((kit.view_type)()),
            from_glib_full::<_, glib::Object>((kit.session)()),
        )
    };
    let widget = glib::Object::builder_with_type(ty)
        .property("network-session", session)
        .property("web-context", image_context(kit, path, pane)?)
        .build()
        .downcast::<gtk::Widget>()
        .map_err(|_| anyhow::anyhow!("Invalid WebKitGTK widget"))?;
    let loaded = Rc::new(Cell::new(false));
    let flag = loaded.clone();
    widget.connect_local("load-changed", false, move |args| {
        if glib::EnumValue::from_value(&args[1]).is_some_and(|(_, v)| v.nick() == "finished")
            && !flag.replace(true)
        {
            let view = args[0].get::<gtk::Widget>().unwrap();
            // Evaluate only our function call. The document is a JSON string
            // argument in the isolated, bundled page and has no script privileges.
            unsafe {
                (kit.evaluate)(
                    view.as_ptr().cast(),
                    code.as_ptr(),
                    -1,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
        }
        None
    });
    let pane = pane.to_owned();
    let initial = url.clone();
    widget.connect_local("decide-policy", false, move |args| {
        let navigation = glib::EnumValue::from_value(&args[2])
            .is_some_and(|(_, v)| matches!(v.nick(), "navigation-action" | "new-window-action"));
        if !navigation {
            return Some(false.to_value());
        }
        let policy = args[1].get::<glib::Object>().ok()?;
        let action = unsafe { (kit.action)(policy.as_ptr().cast()) };
        let uri = unsafe { (kit.uri)((kit.request)(action)) };
        let uri = (!uri.is_null()).then(|| unsafe { CStr::from_ptr(uri) }.to_string_lossy());
        let block = loaded.get() || uri.as_deref().map(str::as_bytes) != Some(initial.as_bytes());
        if block {
            unsafe { (kit.ignore)(policy.as_ptr().cast()) };
            if unsafe { (kit.gesture)(action) } != 0
                && let Some(uri) = uri.as_deref()
                && let Ok(parsed) = glib::Uri::parse(uri, glib::UriFlags::NONE)
                && let Ok(widget) = args[0].get::<gtk::Widget>()
            {
                match parsed.scheme().as_str() {
                    "http" | "https" if parsed.host().is_some() => {
                        gtk::UriLauncher::new(uri).launch(
                            widget.root().and_downcast::<gtk::Window>().as_ref(),
                            None::<&gio::Cancellable>,
                            |_| {},
                        );
                    }
                    "jam-file"
                        if parsed.host().as_deref() == Some("preview")
                            && parsed.path().starts_with('/') =>
                    {
                        let _ = widget.activate_action(
                            "win.preview-file",
                            Some(&(pane.as_str(), parsed.path().as_str(), 0u64, 0u64).to_variant()),
                        );
                    }
                    _ => {}
                }
            }
        }
        Some(block.to_value())
    });
    unsafe { (kit.load)(widget.as_ptr().cast(), url.as_ptr()) };
    Ok(widget)
}
