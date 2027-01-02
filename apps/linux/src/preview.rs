pub(super) mod changes;
mod find;
use crate::{
    pane_card::{self, CardFrame, Item},
    window::Desktop,
};
use adw::prelude::*;
use anyhow::{Context, Result, bail, ensure};
use gtk::{Orientation, gio, glib};
use jam_client::{endpoint, links::Location};
use jam_core::{
    Message, Request,
    file_preview::{PreviewFile, PreviewRead},
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) const PAGE: u64 = 64 * 1024;
pub(super) const CHUNK: u64 = 512 * 1024;
const DOCUMENT_LIMIT: u64 = 2 * 1024 * 1024;
const HTML_LIMIT: u64 = 100 * 1024 * 1024;

fn size_warning_message(ext: &str, size: u64) -> Option<&'static str> {
    match ext {
        "htm" | "html" if size > HTML_LIMIT => Some("HTML over 100 MiB opens in Raw view."),
        "svg" if size > DOCUMENT_LIMIT => Some("SVG over 2 MiB opens in Raw view."),
        "md" | "markdown" if size > DOCUMENT_LIMIT => {
            Some("Markdown over 2 MiB opens in Raw view.")
        }
        _ => None,
    }
}

#[test]
fn formatted_html_has_its_own_inclusive_limit() {
    for (ext, mib) in [
        ("html", 100),
        ("htm", 100),
        ("md", 2),
        ("markdown", 2),
        ("svg", 2),
    ] {
        let boundary = mib * 1024 * 1024;
        assert!(size_warning_message(ext, boundary).is_none());
        assert!(size_warning_message(ext, boundary + 1).is_some());
    }
}

pub(super) fn read(pane: &str, path: &str, op: PreviewRead) -> Result<PreviewFile> {
    match endpoint::call(
        endpoint::of(pane),
        Request::FilePreview {
            pane: pane.into(),
            path: path.into(),
            read: op,
        },
    )? {
        Message::FilePreview(v) => Ok(v),
        _ => bail!("Could not read file"),
    }
}

pub(super) fn chunk(pane: &str, info: &PreviewFile, offset: u64, length: u64) -> Result<Vec<u8>> {
    let data = read(
        pane,
        info.path.to_str().context("Invalid file path")?,
        PreviewRead::Chunk {
            version: info.version.clone(),
            offset,
            length: length.max(1) as usize,
        },
    )?;
    let bytes = glib::base64_decode(data.data.as_deref().context("Missing file data")?);
    ensure!(
        bytes.len() as u64 == length.min(info.size - offset),
        "Incomplete file transfer"
    );
    Ok(bytes)
}

#[derive(Clone)]
enum Document {
    Html,
    Markdown,
    Table(&'static str),
    Svg(Result<crate::preview_image::Image, String>),
    TooLarge(&'static str),
}

#[derive(Clone)]
enum Content {
    Unsupported,
    Pdf(PreviewFile),
    Text {
        source: Arc<str>,
        path: PathBuf,
        document: Option<Document>,
        offset: u64,
        info: PreviewFile,
        target: Option<i32>,
    },
    Image(crate::preview_image::Image),
    Movie(PreviewFile),
}

fn fetch(pane: &str, location: &Location, cancel: &AtomicBool) -> Result<(PathBuf, Content)> {
    let machine = endpoint::of(pane);
    let git = match endpoint::call(machine, Request::Capabilities)? {
        Message::Capabilities(caps) if caps.iter().any(|c| c == "file_preview") => {
            caps.iter().any(|c| c == "file_preview_git")
        }
        _ => bail!("Update this machine’s Jam server to preview files."),
    };
    let mut f = read(pane, &location.path, PreviewRead::Inspect)?;
    let path = f.path.to_str().context("Invalid file path")?;
    let ext = f
        .path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if matches!(ext.as_str(), "mov" | "mp4" | "webm") {
        return Ok((f.path.clone(), Content::Movie(f)));
    }
    let sample = chunk(pane, &f, 0, f.size.min(8192))?;
    if ext == "pdf" || sample.starts_with(b"%PDF-") {
        ensure!(f.size > 0, "This PDF is empty.");
        ensure!(
            f.size <= 128 * 1024 * 1024,
            "PDFs up to 128 MiB can be previewed."
        );
        crate::preview_renderer::check(false).map_err(anyhow::Error::msg)?;
        return Ok((f.path.clone(), Content::Pdf(f)));
    }
    let mime = crate::preview_image::raster_mime(&sample, &f.path);
    let image = mime.is_some();
    if image {
        ensure!(
            f.size <= 32 * 1024 * 1024,
            "Images up to 32 MiB can be previewed."
        );
    } else {
        if sample.iter().any(|b| *b < 8 || (14..=26).contains(b)) {
            return Ok((f.path.clone(), Content::Unsupported));
        }
    }
    let document = matches!(ext.as_str(), "md" | "markdown" | "htm" | "html" | "svg");
    // Keep Raw paged for large HTML. Only the formatted view needs the entire file.
    let complete = image || (document && f.size <= DOCUMENT_LIMIT);
    let target = if !image && let Some(line) = location.line {
        read(
            pane,
            path,
            PreviewRead::Line {
                version: f.version.clone(),
                number: line,
            },
        )?
        .offset
    } else {
        None
    };
    let filename = f.path.file_name().unwrap_or_default().to_string_lossy();
    let tail = location.line.is_none()
        && (ext == "log"
            || filename
                .rsplit_once(".log.")
                .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));
    let offset = if complete {
        0
    } else if tail {
        f.size.saturating_sub(PAGE)
    } else {
        target.unwrap_or(0).min(f.size).saturating_sub(PAGE / 4)
    };
    let length = if complete {
        f.size
    } else {
        (f.size - offset).min(PAGE)
    };
    let mut bytes = if offset == 0 { sample } else { Vec::new() };
    bytes.truncate(length as usize);
    while (bytes.len() as u64) < length {
        ensure!(!cancel.load(Ordering::Relaxed), "Preview closed");
        let n = bytes.len() as u64;
        bytes.extend(chunk(pane, &f, offset + n, CHUNK.min(length - n))?);
    }
    if let Some(mime) = mime {
        return Ok((
            f.path,
            Content::Image(crate::preview_image::Image::decode(bytes, mime)?),
        ));
    }
    if git {
        f.git = read(
            pane,
            path,
            PreviewRead::GitStatus {
                version: f.version.clone(),
            },
        )
        .ok()
        .and_then(|v| v.git);
    }
    let (offset, source) = crate::source::decode(offset, &bytes, f.size)?;
    let selection = if tail {
        Some(source.chars().count() as i32)
    } else {
        target.and_then(|pos| {
            let at = usize::try_from(pos.checked_sub(offset)?).ok()?;
            let start = source.get(..at)?.chars().count();
            let column = location.column.unwrap_or(1).saturating_sub(1) as usize;
            let mut used = 0;
            let advance = source[at..]
                .chars()
                .take_while(|c| {
                    used += c.len_utf16();
                    *c != '\n' && used <= column
                })
                .count();
            Some((start + advance) as i32)
        })
    };
    // Tables use paged reads in both modes, independent of the rich text limit.
    let table = match ext.as_str() {
        "csv" => Some("CSV"),
        "tsv" | "tab" => Some("TSV"),
        "psv" => Some("PSV"),
        _ => None,
    };
    let document = if let Some(format) = table {
        let _ = crate::preview_renderer::check(false);
        Some(Document::Table(format))
    } else if !document {
        None
    } else if let Some(message) = size_warning_message(&ext, f.size) {
        Some(Document::TooLarge(message))
    } else if ext == "svg" {
        // Decode bytes from the owning machine as a static image. No web
        // document, scripts or local base path are needed to view an SVG.
        Some(Document::Svg(
            crate::preview_image::Image::decode(bytes, "image/svg+xml".into())
                .map_err(|e| e.to_string()),
        ))
    } else {
        // Warm the cache off the GTK thread before presenting the drawer.
        let _ = crate::preview_renderer::check(false);
        Some(match ext.as_str() {
            "htm" | "html" => Document::Html,
            _ => Document::Markdown,
        })
    };
    Ok((
        f.path.clone(),
        Content::Text {
            source: source.into(),
            path: f.path.clone(),
            document,
            offset,
            info: f,
            target: selection,
        },
    ))
}

// A drawer and its expanded dialog each own a separate navigation stack.
// Keep the document widget alive while covered so Back restores its scroll
// position, filter and any other state held by WebKit.
pub(super) struct Navigation {
    pub view: adw::NavigationView,
    pages: RefCell<Vec<Rc<Drawer>>>,
}

impl Navigation {
    pub fn new(root: Rc<Drawer>) -> Rc<Self> {
        let view = adw::NavigationView::builder().pop_on_escape(false).build();
        view.add(&root.page());
        let navigation = Rc::new(Self {
            view,
            pages: RefCell::new(vec![root]),
        });
        let actions = gio::SimpleActionGroup::new();
        let open = gio::SimpleAction::new("open", Some(glib::VariantTy::STRING));
        open.connect_activate(glib::clone!(
            #[weak]
            navigation,
            move |_, param| {
                if let Some(path) = param.and_then(|v| v.str()) {
                    navigation.open(path);
                }
            }
        ));
        actions.add_action(&open);
        navigation
            .view
            .insert_action_group("preview", Some(&actions));
        navigation.view.connect_popped(glib::clone!(
            #[weak]
            navigation,
            move |_, _| {
                navigation.pages.borrow_mut().pop();
            }
        ));
        navigation
    }

    pub fn current(&self) -> Rc<Drawer> {
        self.pages.borrow().last().unwrap().clone()
    }

    pub fn apply_theme(&self, theme: crate::theme::Theme) {
        for page in self.pages.borrow().iter() {
            page.apply_theme(theme);
        }
    }

    pub fn refresh_html(&self) {
        // Include covered history entries and expanded previews. Discard the
        // old WebView when switching policy, even if it is currently hidden.
        for page in self.pages.borrow().iter() {
            if let Some(child) = page.child.borrow().upgrade() {
                child.refresh_html();
            }
            let Some(content) = page.content.borrow().clone() else {
                continue;
            };
            if matches!(
                content.as_ref(),
                Content::Text {
                    document: Some(Document::Html),
                    ..
                }
            ) {
                let snapshot = page
                    .surface
                    .source
                    .borrow()
                    .as_ref()
                    .and_then(|s| s.snapshot());
                page.reset_content();
                if let Err(error) = page.show((*content).clone(), snapshot) {
                    page.body.append(&error_page(&error.to_string()));
                }
            }
        }
    }

    fn open(&self, path: &str) {
        let current = self.current();
        let Some(desktop) = current.desktop.upgrade() else {
            return;
        };
        let location = Location {
            path: path.into(),
            line: None,
            column: None,
        };
        let next = Drawer::surface(
            &desktop,
            current.tab.clone(),
            current.pane.clone(),
            location,
            true,
        );
        if let Some(dialog) = current.owner_dialog.upgrade() {
            next.owner_dialog.set(Some(&dialog));
            next.expand.set_visible(false);
        } else if let Some(frame) = self
            .view
            .ancestor(CardFrame::static_type())
            .and_downcast::<CardFrame>()
        {
            pane_card::install_drag(
                &next.handle,
                &frame,
                Item::Preview(next.tab.clone()),
                &desktop,
            );
        }
        next.load(false);
        self.pages.borrow_mut().push(next.clone());
        self.view.push(&next.page());
    }
}

pub struct Drawer {
    view: adw::BreakpointBin,
    back: gtk::Button,
    desktop: Weak<Desktop>,
    tab: String,
    pub(super) pane: String,
    location: Location,
    body: gtk::Box,
    pub(super) surface: Rc<find::Surface>,
    expand: gtk::Button,
    actions: gtk::Box,
    modes: gtk::Box,
    image: RefCell<Option<crate::preview_image::Canvas>>,
    movie: RefCell<Option<crate::movie_stream::Registration>>,
    mode: Rc<RefCell<String>>,
    initial_changes: Cell<bool>,
    owner_dialog: glib::WeakRef<adw::Dialog>,
    browser: gtk::Button,
    edit: gtk::Button,
    resolved: RefCell<Option<String>>,
    expanded: RefCell<Option<adw::Dialog>>,
    pub(super) handle: gtk::Box,
    content: RefCell<Option<Rc<Content>>>,
    loading: Cell<bool>,
    child: RefCell<Weak<Navigation>>,
    refresh_after_edit: Cell<bool>,
    expand_on_load: Cell<bool>,
    cancel: RefCell<Arc<AtomicBool>>,
}

impl Drawer {
    pub fn new(desktop: &Rc<Desktop>, tab: String, pane: String, location: Location) -> Rc<Self> {
        let drawer = Self::surface(desktop, tab, pane, location, false);
        drawer.load(false);
        drawer
    }
    fn page(&self) -> adw::NavigationPage {
        adw::NavigationPage::new(&self.view, &self.location.path)
    }
    fn surface(
        desktop: &Rc<Desktop>,
        tab: String,
        pane: String,
        location: Location,
        linked: bool,
    ) -> Rc<Self> {
        let view = adw::BreakpointBin::new();
        view.set_size_request(150, 96);
        view.set_focusable(true);
        // Clicks on non-focusable content (including the header) still select this pane.
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_pressed(glib::clone!(
            #[weak]
            view,
            move |_, _, _, _| {
                if !view
                    .root()
                    .and_then(|root| root.focus())
                    .is_some_and(|w| w.is_ancestor(&view))
                {
                    view.grab_focus();
                }
            }
        ));
        view.add_controller(click);
        view.add_css_class("jam-file-preview");
        let content = gtk::Box::new(Orientation::Vertical, 0);
        view.set_child(Some(&content));
        let header = gtk::Grid::new();
        header.set_column_spacing(4);
        header.add_css_class("jam-pane-header");
        let handle = gtk::Box::new(Orientation::Horizontal, 8);
        handle.set_margin_start(12);
        handle.set_height_request(32);
        let file = gtk::Image::from_icon_name("text-x-generic-symbolic");
        file.set_pixel_size(13);
        let back = icon("go-previous-symbolic", "Back");
        back.set_action_name(Some("navigation.pop"));
        back.set_visible(linked);
        if linked {
            header.attach(&back, -1, 0, 1, 1);
            back.set_margin_start(6);
            handle.set_margin_start(0);
        } else {
            handle.append(&file);
        }
        let title = gtk::Label::builder()
            .label(
                Path::new(&location.path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy(),
            )
            .hexpand(true)
            .xalign(0.)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        title.set_tooltip_text(Some(&location.path));
        let edit = icon("document-edit-symbolic", "Edit in terminal");
        edit.set_sensitive(false);
        let expand = icon("view-fullscreen-symbolic", "Expand preview");
        let close = preview_close("Close preview");
        let actions = gtk::Box::new(Orientation::Horizontal, 4);
        let browser = icon("web-browser-symbolic", "Open in browser");
        browser.set_visible(false);
        let button_content = gtk::Box::new(Orientation::Horizontal, 0);
        button_content.append(&gtk::Image::from_icon_name("web-browser-symbolic"));
        let label = gtk::Label::new(Some("Open in browser"));
        // The caption can still be sliding out when the drawer shrinks.
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_margin_start(5);
        let caption = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideRight)
            .transition_duration(180)
            .child(&label)
            .reveal_child(true)
            .build();
        button_content.append(&caption);
        browser.set_child(Some(&button_content));
        actions.append(&browser);
        actions.append(&edit);
        actions.append(&expand);
        actions.append(&close);
        let modes = gtk::Box::new(Orientation::Horizontal, 0);
        modes.set_halign(gtk::Align::Center);
        handle.append(&title);
        header.attach(&handle, 0, 0, 1, 1);
        header.attach(&modes, 1, 0, 1, 1);
        header.attach(&actions, 2, 0, 1, 1);

        // Keep the controls alive and move the mode selector below the
        // filename when it would push the actions outside the drawer.
        let layout = header.layout_manager().unwrap();
        let selector = layout.layout_child(&modes);
        for width in [460, 324, 190] {
            let narrow = adw::Breakpoint::new(
                adw::BreakpointCondition::parse(&format!("max-width: {width}sp")).unwrap(),
            );
            narrow.add_setter(&caption, "reveal-child", Some(&false.to_value()));
            if width == 460 {
                view.add_breakpoint(narrow);
                continue;
            }
            narrow.add_setter(&selector, "row", Some(&1i32.to_value()));
            narrow.add_setter(&selector, "column", Some(&0i32.to_value()));
            narrow.add_setter(&selector, "column-span", Some(&3i32.to_value()));
            narrow.add_setter(
                &layout.layout_child(&handle),
                "column-span",
                Some(&2i32.to_value()),
            );
            if width == 190 {
                narrow.add_setter(&file, "visible", Some(&false.to_value()));
                narrow.add_setter(&handle, "margin-start", Some(&6i32.to_value()));
                narrow.add_setter(&actions, "spacing", Some(&0i32.to_value()));
            }
            view.add_breakpoint(narrow);
        }
        content.append(&header);
        let body = gtk::Box::new(Orientation::Vertical, 6);
        body.set_vexpand(true);
        let surface = gtk::Overlay::builder().child(&body).build();

        content.append(&surface);
        expand.set_sensitive(false);
        let surface = find::Surface::new(&view, &surface);
        let drawer = Rc::new(Self {
            view,
            back,
            desktop: Rc::downgrade(desktop),
            tab,
            pane,
            location,
            body,
            surface,
            expand: expand.clone(),
            actions,
            modes,
            image: Default::default(),
            movie: Default::default(),
            mode: Default::default(),
            initial_changes: Default::default(),
            owner_dialog: Default::default(),
            browser: browser.clone(),
            edit: edit.clone(),
            resolved: Default::default(),
            expanded: Default::default(),
            handle,
            content: Default::default(),
            loading: Cell::new(false),
            child: Default::default(),
            refresh_after_edit: Default::default(),
            expand_on_load: Default::default(),
            cancel: Default::default(),
        });
        browser.connect_clicked(glib::clone!(
            #[weak]
            drawer,
            move |button| {
                let Some(path) = drawer.resolved.borrow().clone() else {
                    return;
                };
                let context = gtk::prelude::WidgetExt::display(button).app_launch_context();
                let desktop = drawer.desktop.clone();
                glib::spawn_future_local(async move {
                    if let Err(error) = open_in_browser(Path::new(&path), context).await
                        && let Some(desktop) = desktop.upgrade()
                    {
                        desktop.error(&format!("Could not open the file in your browser. {error}"));
                    }
                });
            }
        ));
        close.connect_clicked(glib::clone!(
            #[weak]
            drawer,
            move |_| {
                let expanded = drawer
                    .owner_dialog
                    .upgrade()
                    .or_else(|| drawer.expanded.borrow().clone());
                if let Some(d) = expanded {
                    d.close();
                } else if let Some(d) = drawer.desktop.upgrade() {
                    d.close_preview(&drawer.tab);
                }
            }
        ));
        expand.connect_clicked(glib::clone!(
            #[weak]
            drawer,
            move |_| drawer.expand(false)
        ));
        edit.connect_clicked(glib::clone!(
            #[weak]
            drawer,
            move |_| {
                if let (Some(d), Some(path)) =
                    (drawer.desktop.upgrade(), drawer.resolved.borrow().clone())
                {
                    if let Some(parent) = d.drawer_for(&drawer.tab) {
                        parent.refresh_after_edit.set(true);
                        let dialog = parent.expanded.borrow().clone();
                        if let Some(dialog) = dialog {
                            dialog.close();
                        }
                    }
                    d.request(Request::EditPreviewFile {
                        pane: drawer.pane.clone(),
                        path,
                    });
                }
            }
        ));
        drawer.view.connect_map(glib::clone!(
            #[weak]
            drawer,
            move |_| {
                if drawer.refresh_after_edit.replace(false) {
                    drawer.load(true);
                }
            }
        ));
        drawer
    }
    pub fn is_expanded(&self) -> bool {
        self.expanded.borrow().is_some()
    }
    pub fn is_loading(&self) -> bool {
        self.loading.get()
    }
    pub(super) fn resize_expanded(&self, width: i32, height: i32) {
        if let Some(dialog) = self.expanded.borrow().as_ref() {
            dialog.set_content_width((width * 86 / 100).max(300));
            dialog.set_content_height((height * 85 / 100).max(220));
        }
    }
    pub fn follow_expanded(&self) {
        self.expand_on_load.set(true);
    }
    pub fn dismiss_expanded(&self) {
        let dialog = self.expanded.borrow().clone();
        if let Some(d) = dialog {
            d.close();
        }
    }
    pub fn apply_theme(&self, theme: crate::theme::Theme) {
        if let Some(source) = self.surface.source.borrow().as_ref() {
            source.apply_theme(theme);
        }
        for document in self.surface.web.borrow().iter() {
            document.apply_theme(theme);
        }
        if let Some(child) = self.child.borrow().upgrade() {
            child.apply_theme(theme);
        }
    }
    fn expand(self: &Rc<Self>, changes: bool) {
        let Some(desktop) = self.desktop.upgrade() else {
            return;
        };
        let parent = self.view.parent().and_downcast::<adw::NavigationPage>();
        let dialog = adw::Dialog::builder()
            .title("File preview")
            .css_classes(["jam-expanded-preview"])
            .build();
        let expanded = if self.movie.borrow().is_some()
            || matches!(self.content.borrow().as_deref(), Some(Content::Pdf(_)))
            || (!changes
                && matches!(
                    self.content.borrow().as_deref(),
                    Some(Content::Text {
                        document: Some(Document::Table(_)),
                        ..
                    })
                )) {
            // Keep the live player or streamed document and its position on expansion.
            let Some(page) = &parent else { return };
            page.set_child(None::<&gtk::Widget>);
            self.back.set_visible(false);
            self.expand.set_visible(false);
            None
        } else {
            let child = Self::surface(
                &desktop,
                self.tab.clone(),
                self.pane.clone(),
                self.location.clone(),
                false,
            );
            child.owner_dialog.set(Some(&dialog));
            child.expand.set_visible(false);
            child.mode.replace(self.mode.borrow().clone());
            child.initial_changes.set(changes);
            let Some(content) = self.content.borrow().clone() else {
                return;
            };
            child.content.replace(Some(content.clone()));
            child.resolved.replace(self.resolved.borrow().clone());
            let snapshot = self
                .surface
                .source
                .borrow()
                .as_ref()
                .and_then(|s| s.snapshot());
            if let Err(e) = child.show((*content).clone(), snapshot) {
                child.body.append(&error_page(&e.to_string()));
            }
            let navigation = Navigation::new(child);
            self.child.replace(Rc::downgrade(&navigation));
            Some(navigation)
        };
        if let Some(navigation) = &expanded {
            dialog.set_child(Some(&navigation.view));
        } else {
            dialog.set_child(Some(&self.view));
        }
        // An open AdwDialog owns keyboard input. Target the visible page,
        // including linked previews in the sheet's own navigation stack.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to=d)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                let current = d.child.borrow().upgrade().map(|n| n.current());
                current
                    .as_ref()
                    .unwrap_or(&d)
                    .surface
                    .find_key(key, state)
                    .into()
            }
        ));
        dialog.add_controller(keys);
        let parent = parent.map(|page| page.downgrade());
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to=d)]
            self,
            move |dialog| {
                dialog.set_child(None::<&gtk::Widget>);
                d.expanded.take();
                if let Some(image) = d.image.borrow().as_ref() {
                    image.set_covered(false);
                }
                if expanded.is_some() {
                    return;
                }
                d.expand.set_visible(true);
                if let Some(page) = parent.as_ref().and_then(|w| w.upgrade()) {
                    page.set_child(Some(&d.view));
                    d.back.set_visible(d.back.parent().is_some());
                }
            }
        ));
        if let Some(image) = self.image.borrow().as_ref() {
            image.set_covered(true);
        }
        self.expanded.replace(Some(dialog.clone()));
        self.resize_expanded(desktop.view.width(), desktop.view.height());
        dialog.present(Some(&desktop.view));
    }
    fn compare(self: &Rc<Self>, pages: &gtk::Stack, info: &PreviewFile) {
        use jam_core::file_preview::Change;
        let Some(Change::Modified { blob }) = info.git.clone() else {
            return;
        };
        let container = gtk::Box::new(Orientation::Vertical, 4);
        pages.add_named(&container, Some("changes"));
        let loading = loading_spinner();
        container.append(&loading);
        let info = info.clone();
        let pane = self.pane.clone();
        let complete = match self.content.borrow().as_deref() {
            Some(Content::Text {
                source, offset: 0, ..
            }) if source.len() as u64 == info.size => Some(source.clone()),
            _ => None,
        };
        let cancel = self.cancel.borrow().clone();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to=d)]
            self,
            async move {
                let path = info.path.clone();
                let read_pane = pane.clone();
                let result = gio::spawn_blocking(move || -> Result<_> {
                    crate::preview_renderer::check(false).map_err(anyhow::Error::msg)?;
                    ensure!(
                        info.size <= 16 * 1024 * 1024,
                        "Split comparisons support files up to 16 MiB per side."
                    );
                    let base = read(
                        &read_pane,
                        info.path.to_str().context("Invalid file path")?,
                        PreviewRead::GitBase {
                            version: info.version.clone(),
                            blob,
                        },
                    )?;
                    let original = String::from_utf8(glib::base64_decode(
                        base.data.as_deref().context("Missing committed file")?,
                    ))
                    .context("The committed version is not UTF-8 text.")?;
                    if let Some(working) = complete {
                        return Ok((original, working));
                    }
                    let mut bytes = Vec::new();
                    while (bytes.len() as u64) < info.size {
                        ensure!(!cancel.load(Ordering::Relaxed), "Preview closed");
                        bytes.extend(chunk(
                            &read_pane,
                            &info,
                            bytes.len() as u64,
                            CHUNK.min(info.size - bytes.len() as u64),
                        )?);
                    }
                    Ok((
                        original,
                        String::from_utf8(bytes)
                            .context("The working file is not UTF-8 text.")?
                            .into(),
                    ))
                })
                .await;
                container.remove(&loading);
                let doc = result
                    .map_err(|_| anyhow::anyhow!("Comparison stopped"))
                    .and_then(|r| r)
                    .and_then(|(original, working)| {
                        crate::markdown::comparison(
                            &path,
                            &original,
                            &working,
                            d.location.line.unwrap_or(0),
                            d.desktop
                                .upgrade()
                                .map(|d| d.current_theme())
                                .unwrap_or_default(),
                        )
                        .map(|document| {
                            let widget = document.view.clone();
                            d.surface.web.borrow_mut().push(document);
                            widget
                        })
                    });
                match doc {
                    Ok(widget) => {
                        widget.set_vexpand(true);
                        container.append(&widget);
                    }
                    Err(e) => container.append(&error_page(&e.to_string())),
                }
            }
        ));
    }
    fn clear(&self) {
        self.surface.find.close(&self.surface);
        while let Some(c) = self.body.first_child() {
            self.body.remove(&c);
        }
    }
    fn reset_content(&self) {
        self.clear();
        if let Some(picker) = self.modes.first_child() {
            self.modes.remove(&picker);
        }
        while let Some(control) = self.browser.prev_sibling() {
            self.actions.remove(&control);
        }
        self.browser.set_visible(false);
        self.image.take();
        self.movie.take();
        self.surface.source.take();
        self.surface.web.borrow_mut().clear();
    }
    fn load(self: &Rc<Self>, if_changed: bool) {
        let old = if if_changed {
            self.content.borrow().clone()
        } else {
            None
        };
        let version = old.as_deref().and_then(|content| match content {
            Content::Text { info, .. } => Some((info.path.clone(), info.version.clone())),
            _ => None,
        });
        self.cancel.borrow().store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel.replace(cancel.clone());
        let pane = self.pane.clone();
        let location = self.location.clone();
        if !if_changed {
            self.loading.set(true);
            self.clear();
            self.body.append(&loading_spinner());
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let token = cancel.clone();
            let result = gio::spawn_blocking(move || {
                if let Some((path, version)) = version
                    && read(
                        &pane,
                        path.to_str().context("Invalid file path")?,
                        PreviewRead::Inspect,
                    )?
                    .version
                        == version
                {
                    return Ok(None);
                }
                fetch(&pane, &location, &token).map(Some)
            })
            .await;
            if matches!(result, Ok(Ok(None))) {
                return;
            }
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let Some(d) = weak.upgrade() else {
                return;
            };
            d.loading.set(false);
            d.reset_content();
            d.content.take();
            d.expand.set_sensitive(false);
            d.edit.set_sensitive(false);
            if let Err(e) = result
                .map_err(|_| anyhow::anyhow!("File reader stopped"))
                .and_then(|r| r)
                .and_then(|loaded| {
                    let Some((path, content)) = loaded else {
                        return Ok(());
                    };
                    d.resolved.replace(path.to_str().map(str::to_owned));
                    d.edit.set_sensitive(d.resolved.borrow().is_some());
                    d.content.replace(Some(Rc::new(content.clone())));
                    d.show(content, None)?;
                    d.expand.set_sensitive(!matches!(
                        d.content.borrow().as_deref(),
                        Some(Content::Unsupported)
                    ));
                    if d.expand_on_load.replace(false) {
                        d.expand(false);
                    }
                    Ok(())
                })
            {
                let scroll = gtk::ScrolledWindow::builder().vexpand(true).build();
                show_error(&scroll, &e.to_string(), Some(&d));
                d.body.append(&scroll);
            }
        });
    }
    fn reload_button(self: &Rc<Self>) -> gtk::Button {
        let retry = gtk::Button::with_label("Reload");
        retry.connect_clicked(glib::clone!(
            #[weak(rename_to=d)]
            self,
            move |_| d.load(false)
        ));
        retry
    }

    fn image_view(&self, image: crate::preview_image::Image) -> (gtk::ScrolledWindow, gtk::Button) {
        let (scroll, canvas, zoom) = image.canvas();
        self.image.replace(Some(canvas));
        (scroll, zoom)
    }

    fn show(
        self: &Rc<Self>,
        content: Content,
        snapshot: Option<crate::source::Snapshot>,
    ) -> Result<()> {
        match content {
            Content::Unsupported => {
                self.edit.set_sensitive(false);
                let label = gtk::Label::new(Some("This binary file has no preview."));
                label.add_css_class("dim-label");
                label.set_vexpand(true);
                self.body.append(&label);
            }
            Content::Pdf(info) => {
                self.edit.set_visible(false);
                let theme = self
                    .desktop
                    .upgrade()
                    .map(|d| d.current_theme())
                    .unwrap_or_default();
                let document = crate::markdown::pdf(info, &self.pane, theme)?;
                document.view.set_vexpand(true);
                self.body.append(&document.view);
                self.surface.web.borrow_mut().push(document);
            }
            Content::Movie(info) => {
                self.edit.set_visible(false);
                let (stream, registration) = crate::movie_stream::open(
                    self.pane.clone(),
                    info,
                    self.cancel.borrow().clone(),
                )?;
                let speed = registration.speed_button(&stream);
                self.movie.replace(Some(registration));
                let picture = gtk::Picture::for_paintable(&stream);
                picture.set_vexpand(true);
                picture.set_content_fit(gtk::ContentFit::Contain);
                let surface = Rc::new(RefCell::new(None));
                picture.connect_realize(glib::clone!(
                    #[strong]
                    stream,
                    #[strong]
                    surface,
                    move |widget| {
                        if let Some(native) = widget.native().and_then(|n| n.surface()) {
                            stream.realize(&native);
                            surface.replace(Some(native));
                        }
                    }
                ));
                picture.connect_unrealize(glib::clone!(
                    #[strong]
                    stream,
                    move |_| {
                        if let Some(native) = surface.take() {
                            stream.unrealize(&native);
                        }
                    }
                ));
                picture.connect_unmap(glib::clone!(
                    #[weak]
                    stream,
                    #[weak]
                    picture,
                    move |_| {
                        glib::idle_add_local_once(glib::clone!(
                            #[weak]
                            stream,
                            #[weak]
                            picture,
                            move || {
                                // Moving the player into the sheet can unmap it
                                // until the dialog's first frame.
                                if picture.ancestor(adw::Dialog::static_type()).is_some() {
                                    return;
                                }
                                // A collapsed drag source is temporarily unmapped
                                // while its split remains in the active tab.
                                let in_active_split = picture
                                    .ancestor(crate::pane_card::CardFrame::static_type())
                                    .and_then(|frame| frame.parent())
                                    .is_some_and(|split| split.is_mapped());
                                if !picture.is_mapped() && !in_active_split {
                                    stream.pause();
                                }
                            }
                        ));
                    }
                ));
                let movie = gtk::Overlay::builder()
                    .child(&picture)
                    .css_classes(["jam-video"])
                    .vexpand(true)
                    .build();
                let spinner = loading_spinner();
                movie.add_overlay(&spinner);
                stream
                    .bind_property("prepared", &spinner, "visible")
                    .invert_boolean()
                    .sync_create()
                    .build();
                let controls = gtk::MediaControls::new(Some(&stream));
                controls.set_hexpand(true);
                let transport = gtk::Box::builder()
                    .valign(gtk::Align::End)
                    .margin_start(8)
                    .margin_end(8)
                    .margin_bottom(8)
                    .css_classes(["jam-transport"])
                    .build();
                transport.append(&controls);
                for (symbol, label, seconds) in [
                    ("media-seek-backward-symbolic", "Back 10 seconds", -10),
                    ("media-seek-forward-symbolic", "Forward 10 seconds", 10),
                ] {
                    let skip = icon(symbol, label);
                    stream
                        .bind_property("seekable", &skip, "sensitive")
                        .sync_create()
                        .build();
                    skip.connect_clicked(glib::clone!(
                        #[weak]
                        stream,
                        move |_| {
                            let end = stream.duration();
                            if stream.is_seekable() && end > 0 {
                                stream
                                    .seek((stream.timestamp() + seconds * 1_000_000).clamp(0, end));
                            }
                        }
                    ));
                    transport.append(&skip);
                }
                transport.append(&speed);
                self.body.append(&movie);
                self.body.append(&transport);
                let show_error = glib::clone!(
                    #[weak(rename_to = drawer)]
                    self,
                    move |stream: &gtk::MediaFile| {
                        if let Some(error) = stream.error() {
                            drawer.clear();
                            drawer.body.append(&error_page(&error.to_string()));
                        }
                    }
                );
                stream.connect_error_notify(show_error.clone());
                show_error(&stream);
            }
            Content::Image(image) => {
                self.edit.set_visible(false);
                let (scroll, zoom) = self.image_view(image);
                self.actions.prepend(&zoom);
                self.body.append(&scroll);
            }
            Content::Text {
                source,
                path,
                document,
                offset,
                info,
                target,
            } => {
                let view = gtk::TextView::builder()
                    .editable(false)
                    .monospace(true)
                    .top_margin(12)
                    .bottom_margin(12)
                    .pixels_above_lines(1)
                    .pixels_below_lines(2)
                    .css_classes(["jam-source"])
                    .left_margin(
                        if self.owner_dialog.upgrade().is_some() || info.size >= 100_000 {
                            64
                        } else {
                            52
                        },
                    )
                    .right_margin(12)
                    .wrap_mode(gtk::WrapMode::WordChar)
                    .build();
                view.update_property(&[gtk::accessible::Property::Label("File source")]);
                view.buffer().set_text(&source);
                let scroll = gtk::ScrolledWindow::builder()
                    .child(&view)
                    .vexpand(true)
                    .build();
                let pages = gtk::Stack::builder().vexpand(true).hexpand(true).build();
                let raw = gtk::Overlay::builder().child(&scroll).build();
                pages.add_named(&raw, Some("raw"));
                let theme = self
                    .desktop
                    .upgrade()
                    .map(|d| d.current_theme())
                    .unwrap_or_default();
                self.edit.set_visible(true);
                self.edit.set_sensitive(true);
                self.browser.set_visible(
                    endpoint::of(&self.pane).is_empty()
                        && path.extension().is_some_and(|ext| {
                            ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm")
                        }),
                );
                let has_snapshot = snapshot.is_some();
                let source_view = crate::source::attach(
                    &view,
                    Rc::downgrade(self),
                    &info,
                    offset,
                    &source,
                    theme,
                    snapshot,
                );
                if !has_snapshot && let (Some(line), Some(anchor)) = (self.location.line, target) {
                    source_view.set_reference_line(line, anchor);
                }
                raw.add_overlay(&source_view.marks);
                raw.add_overlay(&source_view.loading);
                // Keep one toolbar slot when switching between page zoom and
                // source text size. Collapse it for modes with neither control.
                let sizes = gtk::Stack::builder()
                    .transition_type(gtk::StackTransitionType::Crossfade)
                    .transition_duration(140)
                    .build();
                sizes.add_named(&source_view.size_button(), Some("raw"));
                let slot = gtk::Revealer::builder()
                    .child(&sizes)
                    .transition_type(gtk::RevealerTransitionType::SlideLeft)
                    .transition_duration(180)
                    .reveal_child(true)
                    .build();
                self.actions.prepend(&slot);
                pages.connect_visible_child_name_notify(glib::clone!(
                    #[strong]
                    sizes,
                    move |stack| {
                        let name = stack.visible_child_name().unwrap_or_default();
                        let show = sizes.child_by_name(&name).is_some();
                        if show {
                            sizes.set_visible_child_name(&name);
                        }
                        slot.set_reveal_child(show);
                    }
                ));
                self.surface.source.replace(Some(source_view));

                let changes = Rc::new(Cell::new(false));
                let modified = matches!(
                    info.git,
                    Some(jam_core::file_preview::Change::Modified { .. })
                );
                let formatted = |label, result: Result<crate::markdown::Document>| {
                    let result = result
                        .map(|document| {
                            pages.add_named(&document.view, Some("formatted"));
                            self.surface.web.borrow_mut().push(document);
                        })
                        .map_err(|reason| reason.to_string());
                    Some((label, "Formatted", result.err()))
                };
                let html = matches!(document, Some(Document::Html));
                let modes = match document {
                    Some(Document::Html | Document::Markdown) => {
                        let interactive = html
                            && self
                                .desktop
                                .upgrade()
                                .is_some_and(|d| d.session.config.borrow().html_preview_javascript);
                        let web =
                            crate::markdown::view(&source, &info, &self.pane, theme, interactive);
                        if html && let Ok(page) = &web {
                            sizes.add_named(&page.zoom_button(), Some("formatted"));
                        }
                        formatted(if html { "HTML view" } else { "Markdown view" }, web)
                    }
                    Some(Document::Table(format)) => formatted(
                        "Table view",
                        crate::markdown::table(info.clone(), &self.pane, theme, format),
                    ),
                    Some(Document::Svg(image)) => {
                        let result = image.map(|image| {
                            let (scroll, zoom) = self.image_view(image);
                            pages.add_named(&scroll, Some("formatted"));
                            sizes.add_named(&zoom, Some("formatted"));
                        });
                        Some(("SVG view", "Preview", result.err()))
                    }
                    Some(Document::TooLarge(message)) => {
                        raw.add_overlay(&size_warning(message));
                        None
                    }
                    None => None,
                };
                if let Some((label, rendered, unavailable)) = modes {
                    let picker = gtk::Box::new(Orientation::Horizontal, 0);
                    picker.set_valign(gtk::Align::Center);
                    picker.add_css_class("jam-preview-modes");
                    picker.set_accessible_role(gtk::AccessibleRole::TabList);
                    picker.update_property(&[gtk::accessible::Property::Label(label)]);
                    let mut group = None;
                    for (name, key) in [("Raw", "raw"), (rendered, "formatted")] {
                        let button = gtk::ToggleButton::builder()
                            .label(name)
                            .accessible_role(gtk::AccessibleRole::Tab)
                            .build();
                        if key == "formatted"
                            && let Some(reason) = unavailable.as_deref()
                        {
                            button.set_sensitive(false);
                            button.set_tooltip_text(Some(reason));
                            button
                                .update_property(&[gtk::accessible::Property::Description(reason)]);
                        }
                        button.set_group(group.as_ref());
                        if group.is_none() {
                            group = Some(button.clone());
                        }
                        let mode = self.mode.clone();
                        button.connect_toggled(glib::clone!(
                            #[weak]
                            pages,
                            #[strong]
                            changes,
                            move |b| {
                                if b.is_active() {
                                    mode.replace(key.into());
                                    pages.set_visible_child_name(
                                        if key == "raw" && modified && changes.get() {
                                            "changes"
                                        } else {
                                            key
                                        },
                                    );
                                }
                            }
                        ));
                        let chosen = self.mode.borrow().clone();
                        button.set_active(if unavailable.is_some() {
                            key == "raw"
                        } else if chosen.is_empty() {
                            (key == "raw") == self.location.line.is_some()
                        } else {
                            key == chosen
                        });
                        picker.append(&button);
                    }
                    self.modes.append(&picker);
                }
                pages.connect_visible_child_name_notify(glib::clone!(
                    #[weak(rename_to=d)]
                    self,
                    move |_| d.surface.find.close(&d.surface)
                ));
                self.body.append(&pages);
                if info.git.is_some() {
                    let new = info.git == Some(jam_core::file_preview::Change::New);
                    let new_label = crate::usage::text("New file");
                    new_label.set_visible(false);
                    if new {
                        self.body
                            .insert_child_after(&new_label, None::<&gtk::Widget>);
                    }
                    let toggle = icon("view-dual-symbolic", "Show Git changes");
                    self.actions.prepend(&toggle);
                    let update = glib::clone!(
                        #[weak]
                        toggle,
                        #[strong]
                        changes,
                        move |pages: &gtk::Stack| {
                            let raw = pages.visible_child_name().as_deref() != Some("formatted");
                            toggle.set_visible(raw);
                            new_label.set_visible(new && raw && changes.get());
                            let label = if changes.get() {
                                "Show file"
                            } else {
                                "Show Git changes"
                            };
                            toggle.update_property(&[gtk::accessible::Property::Label(label)]);
                            toggle.set_tooltip_text(Some(label));
                        }
                    );
                    update(&pages);
                    pages.connect_visible_child_name_notify(update.clone());
                    toggle.connect_clicked(glib::clone!(
                        #[weak(rename_to=d)]
                        self,
                        #[weak]
                        pages,
                        move |_| {
                            if d.owner_dialog.upgrade().is_none() && !d.is_expanded() {
                                d.expand(true);
                                return;
                            }
                            let show = !changes.get();
                            changes.set(show);
                            if modified && show && pages.child_by_name("changes").is_none() {
                                d.compare(&pages, &info);
                            }
                            pages.set_visible_child_name(if modified && show {
                                "changes"
                            } else {
                                "raw"
                            });
                            update(&pages);
                        }
                    ));
                    if self.initial_changes.replace(false) {
                        toggle.emit_clicked();
                    }
                }
                if !has_snapshot && let Some(anchor) = target {
                    let mark = view.buffer().create_mark(
                        None,
                        &view.buffer().iter_at_offset(anchor),
                        true,
                    );
                    view.buffer()
                        .place_cursor(&view.buffer().iter_at_mark(&mark));
                    view.scroll_to_mark(&mark, 0.1, true, 0., 0.25);
                    view.buffer().delete_mark(&mark);
                }
            }
        }
        Ok(())
    }
}
impl Drop for Drawer {
    fn drop(&mut self) {
        self.cancel.get_mut().store(true, Ordering::Relaxed);
    }
}

async fn open_in_browser(path: &Path, context: gtk::gdk::AppLaunchContext) -> Result<()> {
    // The default HTML file handler can be a text editor. Ask for the browser.
    let browser = gio::AppInfo::default_for_uri_scheme("https")
        .or_else(|| gio::AppInfo::default_for_uri_scheme("http"))
        .context("No default web browser is configured.")?;
    browser
        .launch_uris_future(&[&gio::File::for_path(path).uri()], Some(&context))
        .await?;
    Ok(())
}

fn size_warning(message: &str) -> gtk::Revealer {
    let close = icon("jam-close-symbolic", "Dismiss warning");
    close.add_css_class("jam-status-close");
    let summary = crate::usage::text(message);
    summary.set_hexpand(true);
    summary.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    let card = crate::notifications::warning_card(&summary, &close);
    let notice = gtk::Revealer::builder()
        .child(&card)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Start)
        .margin_start(8)
        .margin_end(8)
        .transition_type(gtk::RevealerTransitionType::SlideDown)
        .transition_duration(200)
        .css_classes(["jam-status-transition"])
        .build();
    notice.connect_map(|notice| {
        notice.add_css_class("open");
        notice.set_reveal_child(true);
    });
    close.connect_clicked(glib::clone!(
        #[weak]
        notice,
        move |_| {
            notice.remove_css_class("open");
            notice.set_reveal_child(false);
        }
    ));
    notice.connect_child_revealed_notify(|notice| {
        if !notice.reveals_child() {
            notice.set_visible(false);
        }
    });
    notice
}

fn preview_close(label: &str) -> gtk::Button {
    let close = icon("jam-close-symbolic", label);
    close.add_css_class("jam-preview-close");
    close.set_margin_end(6);
    close
}

fn icon(name: &str, label: &str) -> gtk::Button {
    let b = gtk::Button::builder()
        .icon_name(name)
        .tooltip_text(label)
        .css_classes(["flat", "jam-toolbar-icon"])
        .valign(gtk::Align::Center)
        .has_frame(false)
        .build();
    b.update_property(&[gtk::accessible::Property::Label(label)]);
    b
}

pub(super) fn loading_spinner() -> gtk::Spinner {
    let spinner = gtk::Spinner::builder()
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .vexpand(true)
        .can_target(false)
        .width_request(24)
        .height_request(24)
        .spinning(true)
        .build();
    spinner.update_property(&[gtk::accessible::Property::Label("Loading preview")]);
    spinner
}

fn error_page(message: &str) -> gtk::ScrolledWindow {
    let scroll = gtk::ScrolledWindow::builder().vexpand(true).build();
    show_error(&scroll, message, None);
    scroll
}

pub(super) fn show_error(scroll: &gtk::ScrolledWindow, message: &str, owner: Option<&Rc<Drawer>>) {
    // The daemon sends a text diagnostic. Canonicalization can also fail for
    // other reasons, so only shorten the known missing-file diagnostic.
    let missing = message
        .strip_prefix("Cannot find ")
        .and_then(|rest| rest.strip_suffix(": No such file or directory (os error 2)"));
    let (heading, detail) = match missing {
        Some(path) => {
            let home = owner.and_then(|d| d.desktop.upgrade()?.sidebar.home(endpoint::of(&d.pane)));
            (
                "File not found",
                crate::removal::display_path(path, home.as_deref()),
            )
        }
        None => ("Preview unavailable", message.to_owned()),
    };
    let content = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(6)
        .valign(gtk::Align::Center)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    if missing.is_none() {
        content.append(
            &gtk::Image::builder()
                .icon_name("dialog-warning-symbolic")
                .pixel_size(32)
                .margin_bottom(6)
                .css_classes(["dim-label"])
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build(),
        );
    }
    content.append(
        &gtk::Label::builder()
            .label(heading)
            .css_classes(["heading"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build(),
    );
    let detail = gtk::Label::builder()
        .label(detail)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .justify(gtk::Justification::Center)
        .selectable(true)
        .css_classes(["dim-label"])
        .build();
    if missing.is_some() {
        detail.set_wrap(false);
        detail.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        detail.set_max_width_chars(40);
        detail.set_tooltip_text(missing);
        detail.add_css_class("caption");
    }
    content.append(&detail);
    if let Some(drawer) = owner {
        let retry = drawer.reload_button();
        retry.set_halign(gtk::Align::Center);
        content.append(&retry);
    }
    let clamp = adw::Clamp::builder()
        .maximum_size(520)
        .child(&content)
        .build();
    let had_focus = scroll.focus_child().is_some();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_child(Some(&clamp));
    if had_focus {
        detail.grab_focus();
    }
}
