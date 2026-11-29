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
    cell::RefCell,
    io::Write,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const PAGE: u64 = 64 * 1024;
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

fn chunk(pane: &str, info: &PreviewFile, offset: u64, length: u64) -> Result<Vec<u8>> {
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
        size: u64,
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
    match endpoint::call(machine, Request::Capabilities) {
        Ok(Message::Capabilities(caps)) if caps.iter().any(|c| c == "file_preview") => {}
        _ => bail!("Update this machine’s Jam server to preview files."),
    }
    let f = read(pane, &location.path, PreviewRead::Inspect)?;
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
            source: String::from_utf8_lossy(&bytes).into_owned(),
            path: f.path,
            markdown,
            offset,
            size: f.size,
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
                let expanded = drawer.expanded.borrow().clone();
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
            move |_| drawer.expand()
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
        if self.expanded.borrow().is_none() {
            if let Some(parent) = self.view.parent().and_downcast::<gtk::Paned>() {
                parent.set_end_child(None::<&gtk::Widget>);
            }
            split.set_end_child(Some(&self.view));
        }
    }
    fn expand(self: &Rc<Self>) {
        let Some(desktop) = self.desktop.upgrade() else {
            return;
        };
        if let Some(split) = self.dialog_parent.borrow().upgrade() {
            split.set_end_child(None::<&gtk::Widget>);
        }
        let dialog = adw::Dialog::builder()
            .title("File preview")
            .content_width(800)
            .content_height(550)
            .build();
        self.expand.set_visible(false);
        dialog.set_child(Some(&self.view));
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to=d)]
            self,
            move |dialog| {
                dialog.set_child(None::<&gtk::Widget>);
                d.expanded.take();
                d.expand.set_visible(true);
                if let Some(p) = d.dialog_parent.borrow().upgrade() {
                    p.set_end_child(Some(&d.view));
                }
            }
        ));
        self.expanded.replace(Some(dialog.clone()));
        dialog.present(Some(&desktop.view));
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
                d.body.append(&crate::usage::text(&e.to_string()));
            }
        });
    }
    fn show(self: &Rc<Self>, content: Content) -> Result<()> {
        match content {
            Content::Movie(path, temp) => {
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
                let status = crate::usage::text("");
                self.body.append(&status);
                stream.connect_error_notify(move |s| {
                    if let Some(e) = s.error() {
                        status.set_label(&e.to_string());
                    }
                });
            }
            Content::Image(bytes) => {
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
                size,
                target,
            } => {
                let formatted = markdown && size <= MARKDOWN_LIMIT;
                let view = gtk::TextView::builder()
                    .editable(false)
                    .monospace(true)
                    .left_margin(8)
                    .right_margin(8)
                    .wrap_mode(gtk::WrapMode::WordChar)
                    .build();
                view.buffer().set_text(&source);
                let scroll = gtk::ScrolledWindow::builder()
                    .child(&view)
                    .vexpand(true)
                    .build();
                if formatted {
                    match crate::markdown::view(&source, &path, &self.pane) {
                        Ok(document) => {
                            let pages = gtk::Stack::builder().vexpand(true).hexpand(true).build();
                            pages.add_titled(&document, Some("formatted"), "Formatted");
                            pages.add_titled(&scroll, Some("raw"), "Raw");
                            pages.set_visible_child_name(if self.location.line.is_some() {
                                "raw"
                            } else {
                                "formatted"
                            });
                            let picker = gtk::StackSwitcher::builder()
                                .stack(&pages)
                                .halign(gtk::Align::Start)
                                .build();
                            self.body.append(&picker);
                            self.body.append(&pages);
                        }
                        Err(error) => {
                            self.body.append(&crate::usage::text(&error.to_string()));
                            self.body.append(&scroll);
                        }
                    }
                } else {
                    if markdown {
                        self.body.append(&crate::usage::text(
                            "Markdown over 2 MiB opens in Raw view.",
                        ));
                    }
                    self.body.append(&scroll);
                }
                if let Some((line, col)) = target
                    && let Some(mut it) = view.buffer().iter_at_line(line as i32)
                {
                    it.forward_chars(col.min(it.chars_in_line().saturating_sub(1) as u64) as i32);
                    view.buffer().place_cursor(&it);
                    view.scroll_to_iter(&mut it, 0.1, true, 0., 0.25);
                }
                if !formatted && size > PAGE {
                    let buttons = gtk::Box::new(Orientation::Horizontal, 6);
                    for (name, start, enabled) in [
                        ("Earlier", offset.saturating_sub(PAGE), offset > 0),
                        ("Later", offset + PAGE, offset + PAGE < size),
                    ] {
                        let button = gtk::Button::with_label(name);
                        button.set_sensitive(enabled);
                        button.connect_clicked(glib::clone!(
                            #[weak(rename_to=d)]
                            self,
                            move |_| d.load(Some(start))
                        ));
                        buttons.append(&button);
                    }
                    self.body.append(&buttons);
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
