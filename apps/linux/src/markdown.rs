//! Formatted previews using the optional GTK 4 WebKit runtime.
use crate::preview_renderer::{self, Status};
use anyhow::{Context, Result, bail, ensure};
use futures_channel::mpsc;
use futures_util::StreamExt;
use glib::translate::{FromGlib, ToGlibPtr, from_glib_full, from_glib_none};
use gtk::{gio, glib, prelude::*};
use jam_core::file_preview::PreviewFile;
use libloading::Library;
use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, CString, c_char, c_void},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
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
type CallAsync = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    isize,
    *mut glib::ffi::GVariant,
    *const c_char,
    *const c_char,
    *mut gio::ffi::GCancellable,
    gio::ffi::GAsyncReadyCallback,
    *mut c_void,
);
type FinishCall = unsafe extern "C" fn(
    *mut c_void,
    *mut gio::ffi::GAsyncResult,
    *mut *mut glib::ffi::GError,
) -> *mut glib::gobject_ffi::GObject;
type ScriptResult = Box<dyn FnOnce(Result<glib::Object, glib::Error>)>;
type Rendered = Rc<dyn Fn(Result<(), glib::Error>)>;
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
    call_async: CallAsync,
    finish_call: FinishCall,
    ignore: Ignore,
    context: NewSession,
    register: Register,
    sandbox_path: unsafe extern "C" fn(*mut c_void, *const c_char, glib::ffi::gboolean),
    to_string: unsafe extern "C" fn(*mut c_void) -> *mut c_char,
    settings: GetPointer,
    find_controller: GetPointer,
    search: unsafe extern "C" fn(*mut c_void, *const c_char, u32, u32),
    search_finish: unsafe extern "C" fn(*mut c_void),
    cancel_file_chooser: unsafe extern "C" fn(*mut c_void),
    request_view: GetPointer,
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
                        call_async: *lib
                            .get(b"webkit_web_view_call_async_javascript_function\0")?,
                        finish_call: *lib
                            .get(b"webkit_web_view_call_async_javascript_function_finish\0")?,
                        ignore: *lib.get(b"webkit_policy_decision_ignore\0")?,
                        context: *lib.get(b"webkit_web_context_new\0")?,
                        sandbox_path: *lib.get(b"webkit_web_context_add_path_to_sandbox\0")?,
                        to_string: *lib.get(b"jsc_value_to_string\0")?,
                        settings: *lib.get(b"webkit_web_view_get_settings\0")?,
                        find_controller: *lib.get(b"webkit_web_view_get_find_controller\0")?,
                        search: *lib.get(b"webkit_find_controller_search\0")?,
                        search_finish: *lib.get(b"webkit_find_controller_search_finish\0")?,
                        cancel_file_chooser: *lib.get(b"webkit_file_chooser_request_cancel\0")?,
                        request_view: *lib.get(b"webkit_uri_scheme_request_get_web_view\0")?,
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
            .map_err(|e| anyhow::anyhow!("Formatted previews require WebKitGTK 6.0: {e}"))
    }
}

pub(super) fn initialize_on_main_thread() {
    // WebKit and the source tokenizer share JavaScriptCore. Initialize WebKit's
    // main run loop before the tokenizer can claim it on a worker thread.
    debug_assert!(gtk::is_initialized_main_thread());
    if let Ok(kit) = WebKit::get() {
        drop(unsafe { from_glib_full::<_, glib::Object>((kit.session)()) });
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

pub fn availability(renderer: Status) -> (Status, Status, Status, Status) {
    let dir = assets().ok();
    let installed = |name| dir.as_ref().is_some_and(|p| p.join(name).is_file());
    let document = [
        "preview.html",
        "preview.css",
        "preview.js",
        "markdown-it.min.js",
    ]
    .into_iter()
    .all(installed);
    let markdown = if document {
        renderer
    } else {
        Err("Markdown renderer missing")
    };
    let mermaid = markdown.and_then(|()| {
        installed("mermaid.min.js")
            .then_some(())
            .ok_or("Diagram renderer missing")
    });
    let pdf = if [
        "pdf.html",
        "pdf.js",
        "pdf.css",
        "pdf.min.js",
        "pdf-resources.js",
    ]
    .into_iter()
    .all(installed)
    {
        renderer
    } else {
        Err("PDF renderer missing")
    };
    let html = if document && installed("interactive.html") {
        renderer
    } else {
        Err("HTML renderer missing")
    };
    (markdown, mermaid, pdf, html)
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
fn document_context(
    kit: &'static WebKit,
    path: Option<&Path>,
    pane: &str,
    closed: Arc<AtomicBool>,
) -> Result<glib::Object> {
    let context = unsafe { from_glib_full::<_, glib::Object>((kit.context)()) };
    if let Some(appdir) = crate::bundled_prefix() {
        let path = CString::new(appdir.as_os_str().as_encoded_bytes())?;
        unsafe { (kit.sandbox_path)(context.as_ptr().cast(), path.as_ptr(), 1) };
    }
    let Some(path) = path else { return Ok(context) };
    let directory = path
        .parent()
        .context("Missing document directory")?
        .to_owned();
    let pane = pane.to_owned();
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
        let closed = closed.clone();
        let pane = pane.clone();
        let directory = directory.clone();
        async move {
            if closed.load(Ordering::Relaxed) {
                fail(&request, "Preview closed");
                return;
            }
            let (sized, size) = futures_channel::oneshot::channel();
            let url = uri.clone();
            let view = unsafe {
                from_glib_none::<_, Option<gtk::Widget>>(
                    (kit.request_view)(request.as_ptr().cast()).cast(),
                )
            }
            .map(|v| v.downgrade());
            let sizing_view = view.clone();
            glib::spawn_future_local(async move {
                if let Ok((w, h)) = size.await
                    && let Some(view) = sizing_view.and_then(|v| v.upgrade())
                    && let Some(url) = url
                {
                    evaluate(
                        kit,
                        &view,
                        &format!(
                            "previewImageSize({}, {w}, {h})",
                            serde_json::to_string(&url).unwrap()
                        ),
                    );
                }
            });
            let original_url = uri.clone();
            let result = gio::spawn_blocking(move || -> Result<_> {
                let (variant, query) = uri
                    .as_deref()
                    .and_then(|s| s.strip_prefix("jam-image://preview/"))
                    .and_then(|s| s.split_once("?path="))
                    .context("Invalid image URL")?;
                let width = if variant.is_empty() {
                    None
                } else {
                    Some(
                        variant
                            .strip_prefix("scaled/")
                            .and_then(|w| w.parse::<i32>().ok())
                            .filter(|w| (1..=4096).contains(w))
                            .context("Invalid image width")?,
                    )
                };
                let path = glib::Uri::unescape_string(&query.replace('+', " "), None)
                    .context("Invalid image path")?;
                let resource = crate::markdown_image::load(
                    &pane,
                    &directory,
                    &path,
                    width,
                    &closed,
                    |size| {
                        if width.is_none() {
                            let _ = sized.send(size);
                        }
                    },
                )?;
                let size = if width.is_none() {
                    resource.responsive_size()
                } else {
                    None
                };
                Ok((resource, size))
            })
            .await;
            if let Ok(Ok((resource, size))) = result {
                if let Some((w, _)) = size
                    && let Some(view) = view.and_then(|v| v.upgrade())
                    && let Some(url) = original_url
                {
                    evaluate(
                        kit,
                        &view,
                        &format!(
                            "previewImageSources({}, {w})",
                            serde_json::to_string(&url).unwrap()
                        ),
                    );
                }
                let len = resource.bytes.len() as i64;
                let stream = gio::MemoryInputStream::from_bytes(&resource.bytes);
                let mime = CString::new(resource.mime).expect("validated MIME type");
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

// The parent page cannot inspect the sandboxed document. Let WebKit search
// across frames without exposing Jam's search field to document scripts.
type FindReply = Rc<RefCell<Option<Box<dyn Fn(&str)>>>>;

struct FrameFind {
    controller: glib::Object,
    pending: FindReply,
}

impl FrameFind {
    fn new(kit: &WebKit, web: &gtk::Widget) -> Self {
        let controller: glib::Object = unsafe {
            from_glib_none(
                (kit.find_controller)(web.as_ptr().cast()).cast::<glib::gobject_ffi::GObject>(),
            )
        };
        let pending: FindReply = Default::default();
        for (signal, status) in [("found-text", "Found"), ("failed-to-find-text", "No match")] {
            let pending = pending.clone();
            controller.connect_local(signal, false, move |_| {
                if let Some(reply) = pending.take() {
                    reply(status);
                }
                None
            });
        }
        Self {
            controller,
            pending,
        }
    }

    fn find(&self, kit: &WebKit, query: &str, step: i32, reply: impl Fn(&str) + 'static) {
        let controller = self.controller.as_ptr().cast();
        if query.is_empty() {
            self.pending.take();
            unsafe { (kit.search_finish)(controller) };
            return reply("");
        }
        let Ok(text) = CString::new(query) else {
            return reply("No match");
        };
        const CASE_INSENSITIVE: u32 = 1;
        const BACKWARDS: u32 = 8;
        const WRAP_AROUND: u32 = 16;
        let flags = CASE_INSENSITIVE | WRAP_AROUND | if step < 0 { BACKWARDS } else { 0 };
        self.pending.replace(Some(Box::new(reply)));
        unsafe { (kit.search)(controller, text.as_ptr(), flags, 0) };
    }
}

pub struct Document {
    pub view: gtk::Widget,
    web: gtk::Widget,
    ready: Rc<Cell<bool>>,
    theme: Rc<Cell<crate::theme::Theme>>,
    markdown: bool,
    frame_find: Option<FrameFind>,
    diff: bool,
    dark: Cell<bool>,
    script: Rc<str>,
    rendered: Rendered,
    closed: Arc<AtomicBool>,
}
impl Drop for Document {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

fn evaluate(kit: &WebKit, web: &gtk::Widget, script: &str) {
    // All document-supplied values are JSON encoded before entering a script.
    let code = CString::new(script).expect("JSON script contains no NUL");
    unsafe {
        (kit.evaluate)(
            web.as_ptr().cast(),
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

impl Document {
    /// Keep zoom on this WebKit view so Back restores it and an expanded
    /// document can reflow independently of the drawer.
    pub fn zoom_button(&self) -> gtk::MenuButton {
        const LEVELS: [u32; 12] = [25, 50, 67, 75, 90, 100, 110, 125, 150, 175, 200, 300];
        let menu = gio::Menu::new();
        for percent in LEVELS {
            let item = gio::MenuItem::new(Some(&format!("{percent}%")), None);
            item.set_action_and_target_value(
                Some("html.zoom"),
                Some(&(f64::from(percent) / 100.).to_variant()),
            );
            menu.append_item(&item);
        }
        let group = gio::SimpleActionGroup::new();
        group.add_action(&gio::PropertyAction::new("zoom", &self.web, "zoom-level"));
        let label = gtk::Label::new(None);
        self.web
            .bind_property("zoom-level", &label, "label")
            .transform_to(|_, zoom: f64| Some(format!("{:.0}%", zoom * 100.)))
            .sync_create()
            .build();
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_has_arrow(false);
        popover.connect_map(|p| crate::menu::configure_menu_items(p.upcast_ref()));
        let button = gtk::MenuButton::builder()
            .child(&label)
            .valign(gtk::Align::Center)
            .css_classes(["jam-preview-zoom"])
            .tooltip_text("Page zoom")
            .popover(&popover)
            .build();
        button.insert_action_group("html", Some(&group));
        button.update_property(&[gtk::accessible::Property::Label("Page zoom")]);

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to=web)]
            self.web,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                use gtk::gdk::{Key, ModifierType};
                let mut mods = state & gtk::accelerator_get_default_mod_mask();
                if key == Key::plus {
                    mods.remove(ModifierType::SHIFT_MASK);
                }
                if mods != ModifierType::CONTROL_MASK {
                    return glib::Propagation::Proceed;
                }
                let current = (web.property::<f64>("zoom-level") * 100.).round() as u32;
                let next = match key {
                    Key::plus | Key::equal | Key::KP_Add => {
                        LEVELS.into_iter().find(|&v| v > current)
                    }
                    Key::minus | Key::KP_Subtract => {
                        LEVELS.into_iter().rev().find(|&v| v < current)
                    }
                    Key::_0 | Key::KP_0 => Some(100),
                    _ => return glib::Propagation::Proceed,
                };
                if let Some(percent) = next {
                    web.set_property("zoom-level", f64::from(percent) / 100.);
                }
                glib::Propagation::Stop
            }
        ));
        self.view.add_controller(keys);
        button
    }

    pub fn find(&self, query: &str, step: i32, reply: impl Fn(&str) + 'static) {
        let Ok(kit) = WebKit::get() else { return };
        if let Some(find) = &self.frame_find {
            return find.find(kit, query, step, reply);
        }
        let script = format!(
            "findPreview({}, {step})",
            serde_json::to_string(query).unwrap()
        );
        call(
            kit,
            &self.web,
            &script,
            Box::new(move |result| {
                let Ok(value) = result else {
                    return reply("Find failed");
                };
                let status: glib::GString =
                    unsafe { from_glib_full((kit.to_string)(value.as_ptr().cast())) };
                reply(&status);
            }),
        );
    }

    pub fn apply_theme(&self, theme: crate::theme::Theme) {
        self.theme.set(theme);
        if self.ready.get()
            && let Ok(kit) = WebKit::get()
        {
            let dark = adw::StyleManager::default().is_dark();
            let scheme_changed = self.dark.replace(dark) != dark;
            evaluate(kit, &self.web, &appearance(&self.web, theme, self.diff));
            if scheme_changed && self.markdown {
                render(kit, &self.web, &self.script, self.rendered.clone());
            }
        }
    }
}

fn render(kit: &WebKit, web: &gtk::Widget, script: &str, rendered: Rendered) {
    call(
        kit,
        web,
        script,
        Box::new(move |value| rendered(value.map(drop))),
    );
}

fn call(kit: &WebKit, web: &gtk::Widget, script: &str, rendered: ScriptResult) {
    unsafe extern "C" fn complete(
        web: *mut glib::gobject_ffi::GObject,
        result: *mut gio::ffi::GAsyncResult,
        data: *mut c_void,
    ) {
        let (finish, notify) = *unsafe { Box::from_raw(data.cast::<(FinishCall, ScriptResult)>()) };
        let mut error = std::ptr::null_mut();
        let value = unsafe { finish(web.cast(), result, &mut error) };
        notify(if error.is_null() {
            Ok(unsafe { from_glib_full(value) })
        } else {
            Err(unsafe { from_glib_full(error) })
        });
    }
    let js = CString::new(format!("return (await {script}) ?? true;"))
        .expect("JSON script contains no NUL");
    unsafe {
        (kit.call_async)(
            web.as_ptr().cast(),
            js.as_ptr(),
            -1,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            Some(complete),
            Box::into_raw(Box::new((kit.finish_call, rendered))).cast(),
        );
    }
}

fn appearance(web: &gtk::Widget, theme: crate::theme::Theme, diff: bool) -> String {
    let dark = adw::StyleManager::default().is_dark();
    let palette = theme.palette(dark);
    #[allow(deprecated)]
    let background = web
        .style_context()
        .lookup_color("jam_bg")
        .map(|rgba| rgba.to_string())
        .unwrap_or_else(|| format!("#{:06x}", palette.surface));
    if !diff {
        format!(
            "document.body.style.color='#{:06x}';document.body.style.backgroundColor='{background}';document.body.style.setProperty('--jam-surface','{background}');document.body.style.setProperty('--jam-link','#{:06x}');document.documentElement.style.colorScheme='{}';",
            palette.foreground,
            palette.accent,
            if dark { "dark" } else { "light" }
        )
    } else {
        format!(
            "applyAppearance({dark},{},'{background}');",
            serde_json::to_string(&theme.syntax(dark)).unwrap()
        )
    }
}

pub fn view(
    source: &str,
    info: &PreviewFile,
    pane: &str,
    theme: crate::theme::Theme,
    interactive: bool,
) -> Result<Document> {
    let path = &info.path;
    let stream = (source.len() as u64 != info.size).then(|| info.clone());
    let source = if stream.is_some() {
        "window.jamHtml".to_owned()
    } else {
        serde_json::to_string(source)?
    };
    if interactive {
        // This document has no Jam schemes or script message handlers. Pass only
        // the source, never the path, to the sandboxed frame.
        let script = format!("renderInteractive({source})");
        return page(path, pane, "interactive.html", script, theme, stream);
    }
    let script = format!(
        "renderDocument({source},document.documentElement.style.colorScheme==='dark',{})",
        serde_json::to_string(path)?
    );
    page(path, pane, "preview.html", script, theme, stream)
}

// Push large HTML into the trusted top frame one chunk at a time. This keeps
// IPC messages bounded without exposing a file reader to sandboxed scripts.
async fn load_html(
    kit: &WebKit,
    web: &gtk::Widget,
    pane: &str,
    info: &PreviewFile,
    closed: &AtomicBool,
) -> Result<()> {
    let mut offset = 0;
    while offset < info.size {
        ensure!(!closed.load(Ordering::Relaxed), "Preview closed");
        let (pane, info) = (pane.to_owned(), info.clone());
        let (next, script) = gio::spawn_blocking(move || -> Result<_> {
            let length = crate::preview::CHUNK.min(info.size - offset);
            let bytes = crate::preview::chunk(&pane, &info, offset, length)?;
            // Read any partial UTF-8 character again at the start of the next chunk.
            let (start, text) = crate::source::decode(offset, &bytes, info.size)?;
            ensure!(
                start == offset && !text.is_empty(),
                "The file is not UTF-8 text."
            );
            let part = serde_json::to_string(&text)?;
            Ok((
                offset + text.len() as u64,
                format!("(window.jamHtml = (window.jamHtml ?? '') + {part}, true)"),
            ))
        })
        .await
        .map_err(|_| anyhow::anyhow!("File reader stopped"))??;
        let (send, receive) = futures_channel::oneshot::channel();
        call(
            kit,
            web,
            &script,
            Box::new(move |result| {
                let _ = send.send(result.map(drop));
            }),
        );
        receive.await??;
        offset = next;
    }
    Ok(())
}

pub fn comparison(
    path: &Path,
    original: &str,
    working: &str,
    line: u64,
    theme: crate::theme::Theme,
) -> Result<Document> {
    let script = format!(
        "renderDiff({},{},{},{line})",
        serde_json::to_string(original)?,
        serde_json::to_string(working)?,
        serde_json::to_string(crate::source::language(path))?
    );
    page(path, "", "diff.html", script, theme, None)
}

pub fn pdf(info: PreviewFile, pane: &str, theme: crate::theme::Theme) -> Result<Document> {
    let path = info.path.clone();
    let script = format!("renderPdf({}, {}, 8)", info.size, crate::preview::CHUNK);
    page(&path, pane, "pdf.html", script, theme, Some(info))
}

pub fn table(
    info: PreviewFile,
    pane: &str,
    theme: crate::theme::Theme,
    format: &str,
) -> Result<Document> {
    let path = info.path.clone();
    let script = format!(
        "renderTable({}, {}, {})",
        info.size,
        crate::preview::PAGE,
        serde_json::to_string(format)?
    );
    page(&path, pane, "table.html", script, theme, Some(info))
}

// The same WebView is mapped again when it moves between the drawer and dialog.
fn set_pdf_host(kit: &WebKit, web: &gtk::Widget) {
    let expanded = web.ancestor(adw::Dialog::static_type()).is_some();
    evaluate(kit, web, &format!("setPdfExpanded({expanded})"));
}

// Only an offset crosses the bridge. The pane, resolved path and version
// stay bound to the file the user opened, even when it lives on another host.
fn chunk_reader(
    kit: &'static WebKit,
    web: &gtk::Widget,
    pane: String,
    info: PreviewFile,
    chunk_size: u64,
    closed: Arc<AtomicBool>,
) -> Result<()> {
    type RegisterMessage =
        unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> glib::ffi::gboolean;
    type Offset = unsafe extern "C" fn(*mut c_void) -> f64;
    let manager = web.property::<glib::Object>("user-content-manager");
    let offset = unsafe {
        let register = kit._library.get::<RegisterMessage>(
            b"webkit_user_content_manager_register_script_message_handler\0",
        )?;
        if register(
            manager.as_ptr().cast(),
            c"previewRead".as_ptr(),
            std::ptr::null(),
        ) == 0
        {
            bail!("Cannot start the file reader.");
        }
        *kit._library.get::<Offset>(b"jsc_value_to_double\0")?
    };
    let (send, receive) = mpsc::channel::<u64>(8);
    let send = RefCell::new(send);
    let view = web.downgrade();
    let size = info.size;
    manager.connect_local("script-message-received::previewRead", false, move |args| {
        let value = args[1].get::<glib::Object>().ok()?;
        // Table previews can seek past 2 GiB. Keep JS offsets exact.
        let number = unsafe { offset(value.as_ptr().cast()) };
        let start = number as u64;
        if number != start as f64 {
            return None;
        }
        if (start >= size || send.borrow_mut().try_send(start).is_err())
            && let Some(view) = view.upgrade()
        {
            evaluate(kit, &view, &format!("previewChunk({start},null)"));
        }
        None
    });
    let view = web.downgrade();
    glib::spawn_future_local(receive.for_each_concurrent(2, move |start| {
        let (pane, info, view, closed) = (pane.clone(), info.clone(), view.clone(), closed.clone());
        async move {
            if closed.load(Ordering::Relaxed) {
                return;
            }
            let data = gio::spawn_blocking(move || {
                let length = chunk_size.min(info.size - start);
                crate::preview::chunk(&pane, &info, start, length)
                    .map(|bytes| glib::base64_encode(&bytes))
            })
            .await;
            if let Some(web) = view.upgrade() {
                let encoded = match data {
                    Ok(Ok(value)) => format!("'{value}'"),
                    _ => "null".into(),
                };
                evaluate(kit, &web, &format!("previewChunk({start},{encoded})"));
            }
        }
    }));
    Ok(())
}

fn web_view(
    kit: &'static WebKit,
    path: Option<&Path>,
    pane: &str,
    closed: Arc<AtomicBool>,
) -> Result<gtk::Widget> {
    // Both pointers are created by the loaded WebKit runtime on GTK's main thread.
    let (ty, session) = unsafe {
        (
            glib::Type::from_glib((kit.view_type)()),
            from_glib_full::<_, glib::Object>((kit.session)()),
        )
    };
    glib::Object::builder_with_type(ty)
        .property("network-session", session)
        .property("web-context", document_context(kit, path, pane, closed)?)
        .build()
        .downcast::<gtk::Widget>()
        .map_err(|_| anyhow::anyhow!("Invalid WebKitGTK widget"))
}

// Exercise a real web process without opening a window, reading a user file or
// contacting the daemon. A failed sandbox launch can abort the calling process.
pub(super) fn probe() -> Result<()> {
    let kit = WebKit::get()?;
    let web = web_view(kit, Some(Path::new("/probe")), "", Arc::default())?;
    let (send, receive) = futures_channel::oneshot::channel();
    let reply = RefCell::new(Some(send));
    let done: Rendered = Rc::new(move |result| {
        if let Some(send) = reply.borrow_mut().take() {
            let _ = send.send(result);
        }
    });
    let failed = done.clone();
    web.connect_local("load-failed", false, move |args| {
        if let Ok(error) = args[3].get::<glib::Error>() {
            failed(Err(error));
        }
        Some(true.to_value())
    });
    web.connect_local("load-changed", false, move |args| {
        if glib::EnumValue::from_value(&args[1]).is_some_and(|(_, v)| v.nick() == "finished") {
            let web = args[0].get::<gtk::Widget>().unwrap();
            render(kit, &web, "document.readyState", done.clone());
        }
        None
    });
    unsafe { (kit.load)(web.as_ptr().cast(), c"about:blank".as_ptr()) };
    glib::MainContext::default().block_on(receive)??;
    Ok(())
}

fn page(
    path: &Path,
    pane: &str,
    resource: &str,
    script: String,
    theme: crate::theme::Theme,
    mut stream: Option<PreviewFile>,
) -> Result<Document> {
    let status = preview_renderer::current();
    if resource == "preview.html" {
        availability(status).0
    } else if resource == "pdf.html" {
        availability(status).2
    } else {
        status
    }
    .map_err(anyhow::Error::msg)?;
    let kit = WebKit::get()?;
    let file = assets()?.join(resource);
    if !file.is_file() {
        bail!("The preview resources are missing.");
    }
    let url = CString::new(gio::File::for_path(file).uri().as_str())?;
    let markdown = resource == "preview.html";
    let interactive = resource == "interactive.html";
    let theme = Rc::new(Cell::new(theme));
    let closed = Arc::new(AtomicBool::new(false));
    let diff = resource == "diff.html";
    let is_pdf = resource == "pdf.html";
    let widget = web_view(kit, markdown.then_some(path), pane, closed.clone())?;
    // High-resolution wheels already supply incremental deltas. Animating
    // them a second time keeps the document moving after the wheel stops.
    let settings: glib::Object = unsafe {
        from_glib_none((kit.settings)(widget.as_ptr().cast()).cast::<glib::gobject_ffi::GObject>())
    };
    settings.set_property("enable-smooth-scrolling", false);
    if interactive {
        // A file input can also be created dynamically by a script.
        widget.connect_local("run-file-chooser", false, move |args| {
            let request = args[1].get::<glib::Object>().ok()?;
            unsafe { (kit.cancel_file_chooser)(request.as_ptr().cast()) };
            Some(true.to_value())
        });
        settings.set_property("enable-webrtc", false);
    }
    let large_html = if markdown || interactive {
        stream.take()
    } else {
        None
    };
    if let Some(info) = stream {
        let chunk_size = if is_pdf {
            crate::preview::CHUNK
        } else {
            crate::preview::PAGE
        };
        chunk_reader(
            kit,
            &widget,
            pane.to_owned(),
            info,
            chunk_size,
            closed.clone(),
        )?;
    }
    let loaded = Rc::new(Cell::new(false));
    let ready = Rc::new(Cell::new(false));
    let flag = loaded.clone();
    let colors = theme.clone();
    let body = gtk::Stack::new();
    let overlay = gtk::Overlay::builder().child(&widget).build();
    let loading = gtk::Box::builder()
        .css_classes(["jam-file-preview"])
        .build();
    loading.append(&crate::preview::loading_spinner());
    overlay.add_overlay(&loading);
    body.add_named(&overlay, Some("web"));
    let error = gtk::ScrolledWindow::builder().vexpand(true).build();
    body.add_named(&error, Some("error"));
    let failed = glib::clone!(
        #[weak]
        body,
        #[weak]
        error,
        move |message: &str| {
            crate::preview::show_error(&error, message, None);
            body.set_visible_child_name("error");
        }
    );
    widget.connect_local("load-failed", false, {
        let failed = failed.clone();
        move |args| {
            if let Ok(error) = args[3].get::<glib::Error>() {
                failed(error.message());
            }
            Some(true.to_value())
        }
    });
    let rendered: Rendered = Rc::new({
        let failed = failed.clone();
        glib::clone!(
            #[weak]
            loading,
            move |result: Result<(), glib::Error>| {
                if let Err(error) = result {
                    failed(error.message());
                } else {
                    loading.set_visible(false);
                }
            }
        )
    });
    widget.connect_local("web-process-terminated", false, move |_| {
        failed("The preview renderer stopped.");
        None
    });
    let script: Rc<str> = script.into();
    widget.connect_local("load-changed", false, {
        let script = script.clone();
        let rendered = rendered.clone();
        let ready = ready.clone();
        let closed = closed.clone();
        let pane = pane.to_owned();
        move |args| {
            let finished =
                glib::EnumValue::from_value(&args[1]).is_some_and(|(_, v)| v.nick() == "finished");
            if finished && !flag.replace(true) {
                let web = args[0].get::<gtk::Widget>().unwrap();
                evaluate(kit, &web, &appearance(&web, colors.get(), diff));
                if is_pdf {
                    set_pdf_host(kit, &web);
                }
                if let Some(info) = large_html.clone() {
                    let (closed, pane, ready) = (closed.clone(), pane.clone(), ready.clone());
                    let colors = colors.clone();
                    let (script, rendered) = (script.clone(), rendered.clone());
                    glib::spawn_future_local(async move {
                        let result = load_html(kit, &web, &pane, &info, &closed).await;
                        if closed.load(Ordering::Relaxed) {
                            return;
                        }
                        if let Err(error) = result {
                            return rendered(Err(glib::Error::new(
                                gio::IOErrorEnum::Failed,
                                &error.to_string(),
                            )));
                        }
                        evaluate(kit, &web, &appearance(&web, colors.get(), false));
                        ready.set(true);
                        render(kit, &web, &script, rendered);
                    });
                } else {
                    ready.set(true);
                    render(kit, &web, &script, rendered.clone());
                }
            }
            None
        }
    });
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
        if interactive && loaded.get() && uri.as_deref() == Some("about:srcdoc") {
            return Some(false.to_value());
        }
        let block = loaded.get() || uri.as_deref().map(str::as_bytes) != Some(initial.as_bytes());
        if block {
            unsafe { (kit.ignore)(policy.as_ptr().cast()) };
            if !interactive
                && unsafe { (kit.gesture)(action) } != 0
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
                        let _ = widget
                            .activate_action("preview.open", Some(&parsed.path().to_variant()));
                    }
                    _ => {}
                }
            }
        }
        Some(block.to_value())
    });
    // GTK 4.14 embeds WebKit's accessibility socket only if its parent has
    // been realized when the child connects. Enabling keyboard focus after
    // mapping registers that parent without moving focus out of the terminal.
    widget.set_focusable(false);
    let started = Cell::new(false);
    let mapped_ready = ready.clone();
    widget.connect_map(move |web| {
        if !started.replace(true) {
            web.set_focusable(true);
            unsafe { (kit.load)(web.as_ptr().cast(), url.as_ptr()) };
        } else if is_pdf && mapped_ready.get() {
            set_pdf_host(kit, web);
        }
    });
    Ok(Document {
        view: body.upcast(),
        frame_find: interactive.then(|| FrameFind::new(kit, &widget)),
        web: widget,
        ready,
        theme,
        markdown,
        diff,
        script,
        rendered,
        dark: Cell::new(adw::StyleManager::default().is_dark()),
        closed,
    })
}
