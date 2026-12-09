//! Decode away from the GTK thread. Animated images produce frames only when requested.
use anyhow::{Context, Result, ensure};
use gtk::{gdk, gdk_pixbuf::PixbufLoader, gio, glib, prelude::*, subclass::prelude::*};
use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    sync::mpsc,
    time::{Duration, SystemTime},
};

pub fn raster_mime(sample: &[u8], path: &Path) -> Option<String> {
    let (kind, unsure) = gio::content_type_guess(None::<&Path>, sample);
    let known = |kind: &str| {
        let mime = gio::content_type_get_mime_type(kind)?;
        match mime.as_str() {
            "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/tiff"
            | "image/bmp" | "image/heif" | "image/heic" | "image/avif" => Some(mime.to_string()),
            _ => None,
        }
    };
    known(&kind).or_else(|| {
        if unsure || kind == "application/octet-stream" {
            known(&gio::content_type_guess(Some(path), None).0)
        } else {
            None
        }
    })
}

fn loader(mime: &str) -> Result<PixbufLoader> {
    // The HEIF loader advertises a different set of MIME aliases on each distribution.
    Ok(
        if matches!(mime, "image/heic" | "image/heif" | "image/avif") {
            PixbufLoader::with_type("heif").or_else(|_| PixbufLoader::with_mime_type(mime))?
        } else {
            PixbufLoader::with_mime_type(mime)?
        },
    )
}

fn dimensions(loader: &PixbufLoader, header_only: bool) -> Rc<Cell<(i32, i32)>> {
    let size = Rc::new(Cell::new((0, 0)));
    loader.connect_size_prepared(glib::clone!(
        #[strong]
        size,
        move |loader, w, h| {
            size.set((w, h));
            if header_only || !allowed(w, h) {
                loader.set_size(1, 1);
            }
        }
    ));
    size
}

fn allowed(w: i32, h: i32) -> bool {
    w > 0 && h > 0 && i64::from(w) * i64::from(h) <= 64_000_000
}

pub fn header(bytes: &[u8], mime: &str) -> Result<Option<(i32, i32)>> {
    let loader = loader(mime)?;
    let size = dimensions(&loader, true);
    loader.write(bytes)?;
    let _ = loader.close(); // A partial header need not contain a complete frame.
    let (w, h) = size.get();
    if w == 0 {
        return Ok(None);
    }
    ensure!(
        allowed(w, h),
        "Images up to 64 megapixels can be previewed."
    );
    let rotated = loader
        .pixbuf()
        .and_then(|pix| pix.option("orientation"))
        .is_some_and(|s| matches!(s.as_str(), "5" | "6" | "7" | "8"));
    Ok(Some(if rotated { (h, w) } else { (w, h) }))
}

type Frame = (gdk::Texture, Duration);
type Request = futures_channel::oneshot::Sender<Frame>;

#[derive(Clone)]
pub struct Image {
    first: gdk::Texture,
    next: Option<mpsc::Sender<Request>>,
}

impl Image {
    pub fn decode(bytes: Vec<u8>, mime: String) -> Result<Self> {
        let (ready, result) = mpsc::sync_channel(1);
        let (next, requests) = mpsc::channel::<Request>();
        std::thread::spawn(move || {
            let decode = || -> Result<_> {
                let loader = loader(&mime)?;
                let size = dimensions(&loader, false);
                loader.write(&bytes)?;
                loader.close()?;
                let (w, h) = size.get();
                ensure!(
                    allowed(w, h),
                    "Images up to 64 megapixels can be previewed."
                );
                let animation = loader.animation().context("Missing image frame")?;
                let pix = animation.static_image().context("Cannot decode image")?;
                let frame = pix.apply_embedded_orientation().unwrap_or(pix);
                Ok((gdk::Texture::for_pixbuf(&frame), animation))
            };
            let (first, animation) = match decode() {
                Ok(data) => data,
                Err(e) => {
                    let _ = ready.send(Err(e));
                    return;
                }
            };
            drop(bytes);
            let animated = mime == "image/gif" && !animation.is_static_image();
            if ready
                .send(Ok(Self {
                    first,
                    next: animated.then_some(next),
                }))
                .is_err()
                || !animated
            {
                return;
            }
            let iter = animation.iter(Some(SystemTime::now()));
            for request in requests {
                iter.advance(SystemTime::now());
                let delay = iter
                    .delay_time()
                    .unwrap_or(Duration::from_millis(100))
                    .clamp(Duration::from_millis(20), Duration::from_secs(60));
                let _ = request.send((gdk::Texture::for_pixbuf(&iter.pixbuf()), delay));
            }
        });
        result.recv().context("Image decoder stopped")?
    }

    pub fn canvas(&self, header: &gtk::Box, after: &gtk::Widget) -> (gtk::ScrolledWindow, Canvas) {
        let picture: Canvas = glib::Object::new();
        picture.imp().frame.replace(Some(self.first.clone()));
        picture.imp().frames.replace(self.next.clone());
        let scroll = gtk::ScrolledWindow::builder()
            .child(&picture)
            .vexpand(true)
            .hexpand(true)
            .build();
        let pixels = gtk::Button::with_label("100%");
        header.insert_child_after(&pixels, Some(after));
        pixels.connect_clicked(glib::clone!(
            #[weak]
            picture,
            move |button| {
                let actual = !picture.imp().actual.get();
                picture.imp().actual.set(actual);
                button.set_label(if actual { "Fit" } else { "100%" });
                picture.queue_resize();
                picture.queue_draw();
            }
        ));
        picture.connect_scale_factor_notify(|p| p.queue_resize());

        let drag = gtk::GestureDrag::new();
        let origin = Rc::new(Cell::new((0., 0.)));
        drag.connect_drag_begin(glib::clone!(
            #[weak]
            scroll,
            #[strong]
            origin,
            move |_, _, _| {
                origin.set((scroll.hadjustment().value(), scroll.vadjustment().value()));
            }
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak]
            scroll,
            move |_, dx, dy| {
                let (x, y) = origin.get();
                scroll.hadjustment().set_value(x - dx);
                scroll.vadjustment().set_value(y - dy);
            }
        ));
        picture.add_controller(drag);
        (scroll, picture)
    }
}

// Measure in logical pixels and draw in device pixels. In Fit mode the viewport
// supplies the dimensions. At 100% the scroller can pan the full source image.
mod imp {
    use super::*;
    #[derive(Default)]
    pub struct Canvas {
        pub(super) frame: RefCell<Option<gdk::Texture>>,
        pub(super) frames: RefCell<Option<mpsc::Sender<Request>>>,
        pub(super) actual: Cell<bool>,
        pub(super) covered: Cell<bool>,
        pub(super) job: RefCell<Option<glib::JoinHandle<()>>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "JamPreviewImage";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }
    impl ObjectImpl for Canvas {}
    impl WidgetImpl for Canvas {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let frame = self.frame.borrow();
            let size = frame.as_ref().filter(|_| self.actual.get()).map_or(0, |f| {
                let pixels = if orientation == gtk::Orientation::Horizontal {
                    f.width()
                } else {
                    f.height()
                };
                let scale = self.obj().scale_factor().max(1);
                (pixels + scale - 1) / scale
            });
            (size, size, -1, -1)
        }
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let view = self.obj();
            let texture = self.frame.borrow();
            let Some(frame) = texture.as_ref() else {
                return;
            };
            let (w, h) = (view.width() as f32, view.height() as f32);
            let scale = (1. / view.scale_factor().max(1) as f32)
                .min(w / frame.width() as f32)
                .min(h / frame.height() as f32);
            let (fw, fh) = (frame.width() as f32 * scale, frame.height() as f32 * scale);
            snapshot.append_scaled_texture(
                frame,
                gtk::gsk::ScalingFilter::Trilinear,
                &gtk::graphene::Rect::new((w - fw) / 2., (h - fh) / 2., fw, fh),
            );
        }
        fn map(&self) {
            self.parent_map();
            self.obj().update_animation();
        }
        fn unmap(&self) {
            self.parent_unmap();
            self.obj().update_animation();
        }
    }
}
glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl Canvas {
    pub fn set_covered(&self, covered: bool) {
        self.imp().covered.set(covered);
        self.update_animation();
    }
    fn update_animation(&self) {
        let imp = self.imp();
        if !self.is_mapped() || imp.covered.get() {
            if let Some(job) = imp.job.take() {
                job.abort();
            }
            return;
        }
        if imp.job.borrow().is_some() {
            return;
        }
        let Some(next) = imp.frames.borrow().clone() else {
            return;
        };
        let weak = self.downgrade();
        imp.job.replace(Some(glib::spawn_future_local(async move {
            loop {
                let (tx, rx) = futures_channel::oneshot::channel();
                if next.send(tx).is_err() {
                    break;
                }
                let Ok((texture, delay)) = rx.await else {
                    break;
                };
                let Some(canvas) = weak.upgrade() else { break };
                canvas.imp().frame.replace(Some(texture));
                canvas.queue_draw();
                drop(canvas);
                glib::timeout_future(delay).await;
            }
        })));
    }
}
