use crate::window::Desktop;
use adw::prelude::*;
use anyhow::{Context, Result, bail, ensure};
use gtk::{Orientation, gdk, gio, glib};
use jam_client::{endpoint, links::Location};
use jam_core::{
    Message, Request,
    file_preview::{PreviewFile, PreviewRead},
};
use std::{
    cell::{Cell, RefCell},
    io::Write,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) const PAGE: u64 = 64 * 1024;
const CHUNK: u64 = 512 * 1024;
const MARKDOWN_LIMIT: u64 = 2 * 1024 * 1024;

fn read(pane: &str, path: &str, op: PreviewRead) -> Result<PreviewFile> {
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

pub(super) fn markdown_image(
    pane: &str,
    directory: &Path,
    relative: &str,
) -> Result<(Vec<u8>, String)> {
    let relative = Path::new(relative);
    ensure!(
        relative.is_relative() && !relative.as_os_str().is_empty(),
        "Expected a relative image path"
    );
    let candidate = directory.join(relative);
    let info = read(
        pane,
        candidate.to_str().context("Invalid image path")?,
        PreviewRead::Inspect,
    )?;
    // Inspect returns the canonical path on the pane's machine, including resolved symlinks.
    ensure!(
        info.path.starts_with(directory) && (1..=8 * 1024 * 1024).contains(&info.size),
        "Image unavailable"
    );
    let sample = chunk(pane, &info, 0, info.size.min(8192))?;
    let (kind, _) = gio::content_type_guess(None::<&Path>, sample.as_slice());
    let mime = gio::content_type_get_mime_type(&kind).context("Unknown image format")?;
    ensure!(
        matches!(
            mime.as_str(),
            "image/png"
                | "image/jpeg"
                | "image/gif"
                | "image/webp"
                | "image/tiff"
                | "image/bmp"
                | "image/heif"
                | "image/heic"
                | "image/avif"
        ),
        "Unsupported image format"
    );
    let mut bytes = sample;
    while (bytes.len() as u64) < info.size {
        let offset = bytes.len() as u64;
        bytes.extend(chunk(pane, &info, offset, CHUNK.min(info.size - offset))?);
    }
    Ok((bytes, mime.into()))
}

enum Content {
    Text {
        source: String,
        path: PathBuf,
        markdown: bool,
        offset: u64,
        info: PreviewFile,
        target: Option<(usize, u64)>,
    },
    Image(Vec<u8>),
    Movie(PathBuf, Option<tempfile::NamedTempFile>),
}

fn fetch(
    pane: &str,
    location: &Location,
    page: Option<u64>,
    cancel: &AtomicBool,
) -> Result<(PathBuf, Content)> {
    let machine = endpoint::of(pane);
    let git = match endpoint::call(machine, Request::Capabilities) {
        Ok(Message::Capabilities(caps)) if caps.iter().any(|c| c == "file_preview") => {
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
    if matches!(ext.as_str(), "mov" | "mp4") {
        if machine.is_empty() {
            return Ok((f.path.clone(), Content::Movie(f.path, None)));
        }
        let mut file = tempfile::Builder::new()
            .suffix(&format!(".{ext}"))
            .tempfile()?;
        let mut at = 0;
        while at < f.size {
            ensure!(!cancel.load(Ordering::Relaxed), "Preview closed");
            let bytes = chunk(pane, &f, at, CHUNK.min(f.size - at))?;
            file.write_all(&bytes)?;
            at += bytes.len() as u64;
        }
        file.flush()?;
        return Ok((f.path, Content::Movie(file.path().into(), Some(file))));
    }
    let sample = chunk(pane, &f, 0, f.size.min(8192))?;
    let image = matches!(
        ext.as_str(),
        "png" | "jpeg" | "jpg" | "gif" | "webp" | "avif" | "tif" | "tiff" | "bmp" | "heif" | "heic"
    ) || sample.starts_with(b"\x89PNG\r\n\x1a\n")
        || sample.starts_with(&[255, 216, 255]);
    if image {
        ensure!(
            f.size <= 32 * 1024 * 1024,
            "Images up to 32 MiB can be previewed."
        );
    } else {
        ensure!(
            !sample.iter().any(|b| *b < 8 || (14..=26).contains(b)),
            "This binary file has no preview."
        );
    }
    let markdown = matches!(ext.as_str(), "md" | "markdown");
    let complete = image || (markdown && f.size <= MARKDOWN_LIMIT);
    let target = if page.is_none()
        && !image
        && let Some(line) = location.line
    {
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
    let offset = if complete {
        0
    } else {
        page.unwrap_or_else(|| target.unwrap_or(0).saturating_sub(PAGE / 4))
            .min(f.size)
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
    if image {
        return Ok((f.path, Content::Image(bytes)));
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
    let selection = target
        .and_then(|position| bytes.get(..usize::try_from(position.checked_sub(offset)?).ok()?))
        .map(|prefix| {
            let line = String::from_utf8_lossy(prefix)
                .chars()
                .filter(|c| *c == '\n')
                .count();
            (line, location.column.unwrap_or(1).saturating_sub(1))
        });
    Ok((
        f.path.clone(),
        Content::Text {
            source,
            path: f.path.clone(),
            markdown,
            offset,
            info: f,
            target: selection,
        },
    ))
}

pub struct Drawer {
    pub view: gtk::Box,
    desktop: Weak<Desktop>,
    tab: String,
    pane: String,
    location: Location,
    body: gtk::Box,
    expand: gtk::Button,
    header: gtk::Box,
    is_movie: Cell<bool>,
    mode: Rc<RefCell<String>>,
    initial_changes: Cell<bool>,
    owner_dialog: glib::WeakRef<adw::Dialog>,
    edit: gtk::Button,
    resolved: RefCell<Option<String>>,
    expanded: RefCell<Option<adw::Dialog>>,
    dialog_parent: RefCell<glib::WeakRef<gtk::Paned>>,
    media: RefCell<Option<tempfile::NamedTempFile>>,
    cancel: RefCell<Arc<AtomicBool>>,
}

impl Drawer {
    pub fn new(desktop: &Rc<Desktop>, tab: String, pane: String, location: Location) -> Rc<Self> {
        let view = gtk::Box::new(Orientation::Vertical, 4);
        view.set_size_request(190, -1);
        view.add_css_class("view");
        let header = gtk::Box::new(Orientation::Horizontal, 4);
        header.set_margin_start(8);
        header.set_margin_end(6);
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
        let close = icon("window-close-symbolic", "Close preview");
        for b in [&edit, &expand, &close] {
            b.set_valign(gtk::Align::Center);
        }
        header.append(&title);
        header.append(&edit);
        header.append(&expand);
        header.append(&close);
        view.append(&header);
        let body = gtk::Box::new(Orientation::Vertical, 6);
        body.set_vexpand(true);
        view.append(&body);
        let drawer = Rc::new(Self {
            view,
            desktop: Rc::downgrade(desktop),
            tab,
            pane,
            location,
            body,
            expand: expand.clone(),
            header,
            is_movie: Default::default(),
            mode: Default::default(),
            initial_changes: Default::default(),
            owner_dialog: Default::default(),
            edit: edit.clone(),
            resolved: Default::default(),
            expanded: Default::default(),
            dialog_parent: Default::default(),
            media: Default::default(),
            cancel: Default::default(),
        });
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
                    d.request(Request::EditPreviewFile {
                        pane: drawer.pane.clone(),
                        path,
                    });
                }
            }
        ));
        drawer.load(None);
        drawer
    }
    pub fn attach(&self, split: &gtk::Paned) {
        self.dialog_parent.replace(split.downgrade());
        if !self.is_movie.get() || self.expanded.borrow().is_none() {
            if let Some(parent) = self.view.parent().and_downcast::<gtk::Paned>() {
                parent.set_end_child(None::<&gtk::Widget>);
            }
            split.set_end_child(Some(&self.view));
        }
    }
    fn expand(self: &Rc<Self>, changes: bool) {
        let Some(desktop) = self.desktop.upgrade() else {
            return;
        };
        if self.is_movie.get()
            && let Some(split) = self.dialog_parent.borrow().upgrade()
        {
            split.set_end_child(None::<&gtk::Widget>);
        }
        let dialog = adw::Dialog::builder()
            .title("File preview")
            .content_width(800)
            .content_height(550)
            .build();
        let expanded = if self.is_movie.get() {
            self.expand.set_visible(false);
            None
        } else {
            let child = Self::new(
                &desktop,
                self.tab.clone(),
                self.pane.clone(),
                self.location.clone(),
            );
            child.owner_dialog.set(Some(&dialog));
            child.expand.set_visible(false);
            child.mode.replace(self.mode.borrow().clone());
            child.initial_changes.set(changes);
            Some(child)
        };
        dialog.set_child(Some(
            expanded.as_ref().map_or(&self.view, |child| &child.view),
        ));
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to=d)]
            self,
            move |dialog| {
                dialog.set_child(None::<&gtk::Widget>);
                d.expanded.take();
                if expanded.is_some() {
                    return;
                }
                d.expand.set_visible(true);
                if let Some(p) = d.dialog_parent.borrow().upgrade() {
                    p.set_end_child(Some(&d.view));
                }
            }
        ));
        self.expanded.replace(Some(dialog.clone()));
        dialog.present(Some(&desktop.view));
    }
    fn compare(self: &Rc<Self>, pages: &gtk::Stack, info: &PreviewFile) {
        use jam_core::file_preview::Change;
        let container = gtk::Box::new(Orientation::Vertical, 4);
        pages.add_named(&container, Some("changes"));
        let Some(change) = info.git.clone() else {
            return;
        };
        let loading = gtk::Spinner::new();
        loading.start();
        container.append(&loading);
        let info = info.clone();
        let pane = self.pane.clone();
        let cancel = self.cancel.borrow().clone();
        let new = change == Change::New;
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to=d)]
            self,
            async move {
                let path = info.path.clone();
                let read_pane = pane.clone();
                let result = gio::spawn_blocking(move || -> Result<_> {
                    ensure!(
                        info.size <= 16 * 1024 * 1024,
                        "Split comparisons support files up to 16 MiB per side."
                    );
                    let original = match change {
                        Change::Modified { blob } => {
                            let base = read(
                                &read_pane,
                                info.path.to_str().context("Invalid file path")?,
                                PreviewRead::GitBase {
                                    version: info.version.clone(),
                                    blob,
                                },
                            )?;
                            String::from_utf8(glib::base64_decode(
                                base.data.as_deref().context("Missing committed file")?,
                            ))
                            .context("The committed version is not UTF-8 text.")?
                        }
                        Change::New => String::new(),
                    };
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
                        String::from_utf8(bytes).context("The working file is not UTF-8 text.")?,
                    ))
                })
                .await;
                container.remove(&loading);
                let doc = result
                    .map_err(|_| anyhow::anyhow!("Comparison stopped"))
                    .and_then(|r| r)
                    .and_then(|(original, working)| {
                        if new {
                            container.append(&crate::usage::text("New file"));
                            let text = gtk::TextView::builder()
                                .editable(false)
                                .monospace(true)
                                .build();
                            text.add_css_class("jam-new-file");
                            text.buffer().set_text(&working);
                            Ok(gtk::ScrolledWindow::builder()
                                .child(&text)
                                .vexpand(true)
                                .build()
                                .upcast())
                        } else {
                            crate::markdown::comparison(
                                &path,
                                &pane,
                                &original,
                                &working,
                                d.location.line.unwrap_or(0),
                                d.desktop
                                    .upgrade()
                                    .map(|d| d.current_theme())
                                    .unwrap_or_default(),
                            )
                        }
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
        while let Some(c) = self.body.first_child() {
            self.body.remove(&c);
        }
    }
    fn load(self: &Rc<Self>, page: Option<u64>) {
        self.cancel.borrow().store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel.replace(cancel.clone());
        let pane = self.pane.clone();
        let location = self.location.clone();
        self.clear();
        self.body.append(&crate::usage::text("Loading preview…"));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let token = cancel.clone();
            let result = gio::spawn_blocking(move || fetch(&pane, &location, page, &token)).await;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let Some(d) = weak.upgrade() else {
                return;
            };
            d.clear();
            if let Err(e) = result
                .map_err(|_| anyhow::anyhow!("File reader stopped"))
                .and_then(|r| r)
                .and_then(|(path, content)| {
                    d.resolved.replace(path.to_str().map(str::to_owned));
                    d.edit.set_sensitive(d.resolved.borrow().is_some());
                    d.show(content)
                })
            {
                d.body.append(&error_page(&e.to_string()));
            }
        });
    }
    fn show(self: &Rc<Self>, content: Content) -> Result<()> {
        match content {
            Content::Movie(path, temp) => {
                self.edit.set_visible(false);
                self.is_movie.set(true);
                self.media.replace(temp);
                let stream = gtk::MediaFile::for_filename(path);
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
                self.body.append(&picture);
                self.body.append(&gtk::MediaControls::new(Some(&stream)));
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
            Content::Image(bytes) => {
                self.edit.set_visible(false);
                let texture = gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes))?;
                let picture = gtk::Picture::for_paintable(&texture);
                picture.set_content_fit(gtk::ContentFit::Contain);
                let scroll = gtk::ScrolledWindow::builder()
                    .child(&picture)
                    .hexpand(true)
                    .vexpand(true)
                    .build();
                self.body.append(&scroll);
                let row = gtk::Box::new(Orientation::Horizontal, 4);
                let fit = gtk::Button::with_label("Fit");
                let actual = gtk::Button::with_label("100%");
                fit.connect_clicked(glib::clone!(
                    #[weak]
                    picture,
                    move |_| {
                        picture.set_halign(gtk::Align::Fill);
                        picture.set_valign(gtk::Align::Fill);
                        picture.set_size_request(-1, -1);
                    }
                ));
                actual.connect_clicked(glib::clone!(
                    #[weak]
                    picture,
                    move |_| {
                        picture.set_halign(gtk::Align::Center);
                        picture.set_valign(gtk::Align::Center);
                        picture.set_size_request(texture.width(), texture.height());
                    }
                ));
                row.append(&fit);
                row.append(&actual);
                self.body.append(&row);
            }
            Content::Text {
                source,
                path,
                markdown,
                offset,
                info,
                target,
            } => {
                let formatted = markdown && info.size <= MARKDOWN_LIMIT;
                let view = gtk::TextView::builder()
                    .editable(false)
                    .monospace(true)
                    .left_margin(8)
                    .right_margin(8)
                    .wrap_mode(gtk::WrapMode::WordChar)
                    .build();
                view.update_property(&[gtk::accessible::Property::Label("File source")]);
                view.buffer().set_text(&source);
                let scroll = gtk::ScrolledWindow::builder()
                    .child(&view)
                    .vexpand(true)
                    .build();
                let pages = gtk::Stack::builder().vexpand(true).hexpand(true).build();
                pages.add_named(&scroll, Some("raw"));
                let theme = self
                    .desktop
                    .upgrade()
                    .map(|d| d.current_theme())
                    .unwrap_or_default();
                crate::source::attach(&view, &scroll, &self.pane, &info, offset, &source, theme);
                if formatted {
                    match crate::markdown::view(&source, &path, &self.pane) {
                        Ok(document) => {
                            pages.add_named(&document, Some("formatted"));
                            let picker = gtk::Box::new(Orientation::Horizontal, 0);
                            picker.add_css_class("linked");
                            picker.set_accessible_role(gtk::AccessibleRole::TabList);
                            let mut group = None;
                            for (name, key) in [("Raw", "raw"), ("Formatted", "formatted")] {
                                let button = gtk::ToggleButton::builder()
                                    .label(name)
                                    .accessible_role(gtk::AccessibleRole::Tab)
                                    .build();
                                button.set_group(group.as_ref());
                                if group.is_none() {
                                    group = Some(button.clone());
                                }
                                let mode = self.mode.clone();
                                button.connect_toggled(glib::clone!(
                                    #[weak]
                                    pages,
                                    move |b| {
                                        if b.is_active() {
                                            mode.replace(key.into());
                                            pages.set_visible_child_name(key);
                                        }
                                    }
                                ));
                                let chosen = self.mode.borrow().clone();
                                button.set_active(if chosen.is_empty() {
                                    (key == "raw") == self.location.line.is_some()
                                } else {
                                    key == chosen
                                });
                                picker.append(&button);
                            }
                            self.header
                                .insert_child_after(&picker, self.header.first_child().as_ref());
                        }
                        Err(e) => self.body.append(&crate::usage::text(&e.to_string())),
                    }
                } else if markdown {
                    self.body.append(&crate::usage::text(
                        "Markdown over 2 MiB opens in Raw view.",
                    ));
                }
                self.body.append(&pages);
                if info.git.is_some() {
                    let toggle = icon("view-dual-symbolic", "Show Git changes");
                    self.header
                        .insert_child_after(&toggle, self.edit.prev_sibling().as_ref());
                    let update = glib::clone!(
                        #[weak]
                        toggle,
                        move |pages: &gtk::Stack| {
                            toggle.set_visible(
                                pages.visible_child_name().as_deref() != Some("formatted"),
                            );
                            let name = if pages.visible_child_name().as_deref() == Some("changes") {
                                "Show file"
                            } else {
                                "Show Git changes"
                            };
                            toggle.update_property(&[gtk::accessible::Property::Label(name)]);
                        }
                    );
                    update(&pages);
                    pages.connect_visible_child_name_notify(update);
                    toggle.connect_clicked(glib::clone!(
                        #[weak(rename_to=d)]
                        self,
                        #[weak]
                        pages,
                        move |_| {
                            if d.owner_dialog.upgrade().is_none() {
                                d.expand(true);
                                return;
                            }
                            if pages.visible_child_name().as_deref() == Some("changes") {
                                pages.set_visible_child_name("raw");
                                return;
                            }
                            if pages.child_by_name("changes").is_none() {
                                d.compare(&pages, &info);
                            }
                            pages.set_visible_child_name("changes");
                        }
                    ));
                    if self.initial_changes.replace(false) {
                        toggle.emit_clicked();
                    }
                }
                if let Some((line, col)) = target
                    && let Some(mut it) = view.buffer().iter_at_line(line as i32)
                {
                    it.forward_chars(col.min(it.chars_in_line().saturating_sub(1) as u64) as i32);
                    view.buffer().place_cursor(&it);
                    view.scroll_to_iter(&mut it, 0.1, true, 0., 0.25);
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

fn icon(name: &str, label: &str) -> gtk::Button {
    let b = gtk::Button::builder()
        .icon_name(name)
        .tooltip_text(label)
        .has_frame(false)
        .build();
    b.update_property(&[gtk::accessible::Property::Label(label)]);
    b
}

fn error_page(message: &str) -> gtk::ScrolledWindow {
    let scroll = gtk::ScrolledWindow::builder().vexpand(true).build();
    show_error(&scroll, message);
    scroll
}

pub(super) fn show_error(scroll: &gtk::ScrolledWindow, message: &str) {
    // The daemon sends a text diagnostic. Canonicalization can also fail for
    // other reasons, so only shorten the known missing-file diagnostic.
    let (heading, detail) = message
        .strip_prefix("Cannot find ")
        .and_then(|rest| rest.strip_suffix(": No such file or directory (os error 2)"))
        .map_or(("Preview unavailable", message), |path| {
            ("File not found", path)
        });
    let content = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(6)
        .valign(gtk::Align::Center)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    content.append(
        &gtk::Image::builder()
            .icon_name("dialog-warning-symbolic")
            .pixel_size(32)
            .margin_bottom(6)
            .css_classes(["dim-label"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build(),
    );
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
    content.append(&detail);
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
