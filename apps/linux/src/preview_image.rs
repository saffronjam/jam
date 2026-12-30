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

fn dimensions(loader: &PixbufLoader, header_only: bool, svg: bool) -> Rc<Cell<(i32, i32)>> {
    let size = Rc::new(Cell::new((0, 0)));
    loader.connect_size_prepared(glib::clone!(
        #[strong]
        size,
        move |loader, w, h| {
            size.set((w, h));
            if header_only || !allowed(w, h) {
                loader.set_size(1, 1);
            } else if svg && w.max(h) < 2048 {
                // Rasterize small vector icons at preview resolution once. The
                // original SVG dimensions still determine the 100% viewport.
                let scale = 2048. / f64::from(w.max(h));
                let scaled = |v| (f64::from(v) * scale).round().max(1.) as i32;
                loader.set_size(scaled(w), scaled(h));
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
    let size = dimensions(&loader, true, false);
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
    size: (i32, i32),
    next: Option<mpsc::Sender<Request>>,
}

impl Image {
    pub fn decode(bytes: Vec<u8>, mime: String) -> Result<Self> {
        let (ready, result) = mpsc::sync_channel(1);
        let (next, requests) = mpsc::channel::<Request>();
        std::thread::spawn(move || {
            let decode = || -> Result<_> {
                let loader = loader(&mime)?;
                let svg = mime == "image/svg+xml";
                let size = dimensions(&loader, false, svg);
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
                let size = if svg {
                    (w, h)
                } else {
                    (frame.width(), frame.height())
                };
                Ok((gdk::Texture::for_pixbuf(&frame), size, animation))
            };
            let (first, size, animation) = match decode() {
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
                    size,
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

    pub fn canvas(&self) -> (gtk::ScrolledWindow, Canvas, gtk::Button) {
        let picture: Canvas = glib::Object::new();
        picture.imp().size.set(self.size);
        picture.imp().frame.replace(Some(self.first.clone()));
        picture.imp().frames.replace(self.next.clone());
        let viewport = gtk::Viewport::builder().child(&picture).build();
        let scroll = gtk::ScrolledWindow::builder()
            .child(&viewport)
            .vexpand(true)
            .hexpand(true)
            .build();
        let pixels = gtk::Button::builder()
            .label("100%")
            .tooltip_text("View actual pixels")
            .valign(gtk::Align::Center)
            .css_classes(["jam-preview-zoom"])
            .build();
        pixels.connect_clicked(glib::clone!(
            #[weak]
            picture,
            move |button| {
                let actual = !picture.imp().actual.get();
                picture.imp().actual.set(actual);
                button.set_label(if actual { "Fit" } else { "100%" });
                button.set_tooltip_text(Some(if actual {
                    "Fit image"
                } else {
                    "View actual pixels"
                }));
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
        // Drag offsets are widget-local. Measure from the fixed viewport so
        // scrolling the image doesn't feed back into the next pointer movement.
        viewport.add_controller(drag);
        (scroll, picture, pixels)
    }
}

// Measure in logical pixels and draw in device pixels. In Fit mode the viewport
// supplies the dimensions. At 100% the scroller can pan the full source image.
mod imp {
    use super::*;
    #[derive(Default)]
    pub struct Canvas {
        pub(super) frame: RefCell<Option<gdk::Texture>>,
        pub(super) size: Cell<(i32, i32)>,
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
            if !self.actual.get() {
                return (0, 0, -1, -1);
            }
            let (w, h) = self.size.get();
            let pixels = if orientation == gtk::Orientation::Horizontal {
                w
            } else {
                h
            };
            let size = (pixels as f32 / self.obj().pixel_scale()).ceil() as i32;
            (size, size, -1, -1)
        }
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let view = self.obj();
            let texture = self.frame.borrow();
            let Some(frame) = texture.as_ref() else {
                return;
            };
            let (w, h) = (view.width() as f32, view.height() as f32);
            let (iw, ih) = self.size.get();
            let pixels = view.pixel_scale();
            let scale = if self.actual.get() {
                1. / pixels
            } else {
                (w / iw as f32).min(h / ih as f32).min(1. / pixels)
            };
            let (fw, fh) = (iw as f32 * scale, ih as f32 * scale);
            let center = |extra: f32| (extra * 0.5 * pixels).round() / pixels;
            snapshot.append_scaled_texture(
                frame,
                gtk::gsk::ScalingFilter::Trilinear,
                &gtk::graphene::Rect::new(center(w - fw), center(h - fh), fw, fh),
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
    fn pixel_scale(&self) -> f32 {
        self.native()
            .and_then(|n| n.surface())
            .map_or_else(|| self.scale_factor().max(1) as f32, |s| s.scale() as f32)
    }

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

#[gtk::test]
fn panning_keeps_the_grabbed_pixel_under_the_pointer() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="1200"/>"#;
    let image = Image::decode(svg.to_vec(), "image/svg+xml".into()).unwrap();
    let (scroll, canvas, zoom) = image.canvas();
    zoom.emit_clicked();
    scroll.allocate(400, 300, -1, None);

    let viewport = canvas.parent().unwrap();
    let drag = [canvas.upcast_ref::<gtk::Widget>(), &viewport]
        .into_iter()
        .flat_map(|widget| widget.observe_controllers().snapshot())
        .find_map(|controller| controller.downcast::<gtk::GestureDrag>().ok())
        .unwrap();
    // GTK delivers offsets in the gesture owner's coordinates after each layout.
    let owner = drag.widget().unwrap();
    let local = |x, y| {
        scroll
            .compute_point(&owner, &gtk::graphene::Point::new(x, y))
            .unwrap()
    };
    let start = local(270., 200.);
    drag.emit_by_name::<()>(
        "drag-begin",
        &[&f64::from(start.x()), &f64::from(start.y())],
    );
    for (x, y) in [(240., 182.), (210., 164.), (240., 182.), (270., 200.)] {
        let point = local(x, y);
        let dx = f64::from(point.x() - start.x());
        let dy = f64::from(point.y() - start.y());
        drag.emit_by_name::<()>("drag-update", &[&dx, &dy]);
        scroll.allocate(400, 300, -1, None);
        let grabbed = canvas
            .compute_point(&scroll, &gtk::graphene::Point::new(270., 200.))
            .unwrap();
        assert_eq!((grabbed.x(), grabbed.y()), (x, y));
    }
}

#[gtk::test]
fn fit_shrinks_large_images_and_never_enlarges_small_ones() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 90"><rect width="160" height="90"/></svg>"#;
    let image = Image::decode(svg.to_vec(), "image/svg+xml".into()).unwrap();
    assert_eq!(image.size, (160, 90));
    let (_scroll, canvas, zoom) = image.canvas();
    canvas.allocate(400, 300, -1, None);
    let bounds = || {
        let snapshot = gtk::Snapshot::new();
        canvas.imp().snapshot(&snapshot);
        snapshot.to_node().unwrap().bounds()
    };
    let fit = bounds();
    assert_eq!(fit.width() * canvas.pixel_scale(), 160.);
    assert_eq!(fit.height() * canvas.pixel_scale(), 90.);
    canvas.allocate(40, 30, -1, None);
    assert_eq!((bounds().width(), bounds().height()), (40., 22.5));
    zoom.emit_clicked();
    assert_eq!(zoom.label().as_deref(), Some("Fit"));
    let actual = bounds();
    assert_eq!(actual.width() * canvas.pixel_scale(), 160.);
    assert_eq!(actual.height() * canvas.pixel_scale(), 90.);
    zoom.emit_clicked();
    canvas.allocate(400, 300, -1, None);
    assert_eq!(bounds(), fit);
    assert!(Image::decode(b"<svg>".to_vec(), "image/svg+xml".into()).is_err());
}
