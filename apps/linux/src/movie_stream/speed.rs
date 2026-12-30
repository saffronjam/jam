use super::{Movie, Registration, gst};
use gst::prelude::*;
use gtk::{gio, glib, prelude::*};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

const SPEEDS: [(u32, &str); 4] = [(25, "0.25×"), (50, "0.5×"), (100, "1×"), (200, "2×")];

impl Registration {
    pub(crate) fn speed_button(&self, stream: &gtk::MediaFile) -> gtk::MenuButton {
        let label = gtk::Label::new(Some("1×"));
        let menu = gio::Menu::new();
        for (percent, title) in SPEEDS {
            let item = gio::MenuItem::new(Some(title), None);
            item.set_action_and_target_value(Some("movie.speed"), Some(&percent.to_variant()));
            menu.append_item(&item);
        }
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_has_arrow(false);
        popover.connect_map(|p| crate::menu::configure_menu_items(p.upcast_ref()));
        let button = gtk::MenuButton::builder()
            .child(&label)
            .has_frame(false)
            .direction(gtk::ArrowType::Up)
            .css_classes(["jam-playback-speed"])
            .popover(&popover)
            .build();
        button.update_property(&[gtk::accessible::Property::Label("Playback speed")]);
        let actions = gio::SimpleActionGroup::new();
        let speed = gio::SimpleAction::new_stateful(
            "speed",
            Some(glib::VariantTy::UINT32),
            &100u32.to_variant(),
        );
        let percent = Arc::new(AtomicU32::new(100));
        let movie = self.0.clone();
        let prepare = glib::clone!(
            #[weak]
            button,
            #[strong]
            percent,
            #[strong]
            movie,
            move |stream: &gtk::MediaFile| {
                button.set_sensitive(
                    stream.is_seekable()
                        && movie
                            .pipeline()
                            .is_some_and(|p| install_speed(&p, &percent)),
                );
            }
        );
        prepare(stream);
        stream.connect_seekable_notify(prepare);
        speed.connect_activate(glib::clone!(
            #[weak]
            label,
            #[weak]
            stream,
            move |action, target| {
                let Some(value) = target.and_then(|v| v.get::<u32>()) else {
                    return;
                };
                let Some((_, name)) = SPEEDS.iter().find(|(p, _)| *p == value) else {
                    return;
                };
                if percent.swap(value, Ordering::Relaxed) == value {
                    return;
                }
                label.set_label(name);
                action.set_state(&value.to_variant());
                if !stream.is_ended() {
                    // GTK updates its time label periodically. Use the live playhead
                    // so switching speeds doesn't repeat the last few frames.
                    let position = movie
                        .pipeline()
                        .and_then(|p| p.query_position::<gst::ClockTime>())
                        .map_or_else(|| stream.timestamp(), |t| t.useconds() as i64);
                    stream.seek(position);
                }
            }
        ));
        actions.add_action(&speed);
        button.insert_action_group("movie", Some(&actions));
        button
    }
}

impl Movie {
    fn pipeline(&self) -> Option<gst::Pipeline> {
        let source = self.source.upgrade()?;
        std::iter::successors(source.parent(), |p| p.parent())
            .find_map(|p| p.downcast::<gst::Pipeline>().ok())
    }
}

// GtkMediaStream only exposes the timestamp of a seek. Apply the rate where
// GStreamer handles time seeks, including scrubbing and replay after EOS.
// The byte seeks that reach our remote file source must stay unchanged.
fn install_speed(pipeline: &gst::Pipeline, percent: &Arc<AtomicU32>) -> bool {
    let mut installed = false;
    for element in pipeline.iterate_recurse().into_iter().flatten() {
        if !element
            .factory()
            .is_some_and(|f| f.has_type(gst::ElementFactoryType::DEMUXER))
        {
            continue;
        }
        for pad in element.src_pads() {
            let percent = percent.clone();
            let probe = pad.add_probe(gst::PadProbeType::EVENT_UPSTREAM, move |_, info| {
                if let Some(event) = info.event_mut()
                    && let gst::EventView::Seek(seek) = event.view()
                {
                    let rate = f64::from(percent.load(Ordering::Relaxed)) / 100.;
                    let (old, flags, from, start, to, stop) = seek.get();
                    if start.format() == gst::Format::Time && old != rate {
                        *event = gst::event::Seek::builder(rate, flags, from, start, to, stop)
                            .seqnum(event.seqnum())
                            .running_time_offset(event.running_time_offset())
                            .build();
                    }
                }
                gst::PadProbeReturn::Ok
            });
            installed |= probe.is_some();
        }
    }
    installed
}

#[test]
fn time_seeks_keep_the_selected_speed_without_starting_playback() {
    gst::init().unwrap();
    for (ext, demux) in [
        ("mp4", "qtdemux"),
        ("mov", "qtdemux"),
        ("webm", "matroskademux"),
    ] {
        if gst::ElementFactory::find(demux).is_none() {
            continue;
        }
        let pipeline = gst::parse::launch(&format!(
            "filesrc name=input ! {demux} ! fakesink name=output"
        ))
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../e2e/fixtures/media/progress.{ext}"));
        pipeline
            .by_name("input")
            .unwrap()
            .set_property("location", file.to_str().unwrap());
        let sink = pipeline
            .by_name("output")
            .unwrap()
            .static_pad("sink")
            .unwrap();
        let paused = || {
            let (result, state, _) = pipeline.state(gst::ClockTime::from_seconds(5));
            result.unwrap();
            assert_eq!(state, gst::State::Paused);
        };
        pipeline.set_state(gst::State::Paused).unwrap();
        paused();
        let percent = Arc::new(AtomicU32::new(100));
        assert!(install_speed(&pipeline, &percent));
        for value in [25, 50, 200, 100] {
            percent.store(value, Ordering::Relaxed);
            for seconds in [1, 0] {
                pipeline
                    .seek_simple(gst::SeekFlags::FLUSH, gst::ClockTime::from_seconds(seconds))
                    .unwrap();
                paused();
                let event = sink.sticky_event::<gst::event::Segment>(0).unwrap();
                assert_eq!(event.segment().rate(), f64::from(value) / 100.);
            }
        }
        pipeline.set_state(gst::State::Null).unwrap();
    }
}
