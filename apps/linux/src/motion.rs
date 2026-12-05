//! Jam's layout easing, shared by GTK's frame-clock animations.
use gtk::{glib, prelude::*};

pub(super) fn ease(progress: f64) -> f64 {
    let curve = |t: f64, a: f64, b: f64| {
        let u = 1. - t;
        3. * u * u * t * a + 3. * u * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..13 {
        let t = (lo + hi) / 2.;
        if curve(t, 0.22, 0.36) < progress {
            lo = t
        } else {
            hi = t
        }
    }
    curve((lo + hi) / 2., 1., 1.)
}

pub fn animate(widget: &impl IsA<gtk::Widget>, millis: i64, apply: impl Fn(f64) + 'static) {
    if !widget.settings().is_gtk_enable_animations() || millis == 0 {
        apply(1.);
        return;
    }
    let start = glib::monotonic_time();
    apply(0.);
    widget.add_tick_callback(move |_, clock| {
        let progress = ((clock.frame_time() - start) as f64 / (millis * 1000) as f64).clamp(0., 1.);
        if progress == 1. {
            apply(1.);
            glib::ControlFlow::Break
        } else {
            apply(ease(progress));
            glib::ControlFlow::Continue
        }
    });
}
