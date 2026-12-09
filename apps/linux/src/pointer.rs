use crate::terminal::TerminalPane;
use gtk::{gdk, glib, prelude::*};
use jam_core::Request;
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy)]
struct Press {
    origin: (f64, f64),
    button: u8,
    report: bool,
    dragged: bool,
    word: bool,
}

pub fn install(pane: &TerminalPane) {
    let previous = Cell::new(None::<(u32, f64, f64)>);
    let press = Rc::new(Cell::new(None::<Press>));
    let position = Rc::new(Cell::new((0., 0.)));
    // Capture raw button and motion events before TextView's own drag gesture
    // can claim this sequence. Selection belongs to the terminal cell grid.
    let pointer = gtk::EventControllerLegacy::new();
    pointer.set_propagation_phase(gtk::PropagationPhase::Capture);
    pointer.connect_event(glib::clone!(
        #[weak]
        pane,
        #[strong]
        position,
        #[strong]
        press,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, event| {
            use gdk::EventType::{ButtonPress, ButtonRelease, MotionNotify};
            let kind = event.event_type();
            if !matches!(kind, ButtonPress | ButtonRelease | MotionNotify) {
                return glib::Propagation::Proceed;
            }
            let Some(native) = pane.native() else {
                return glib::Propagation::Proceed;
            };
            let Some((x, y)) = event.position() else {
                return glib::Propagation::Proceed;
            };
            let (dx, dy) = native.surface_transform();
            let Some(root) = native.dynamic_cast::<gtk::Widget>().ok() else {
                return glib::Propagation::Proceed;
            };
            let Some(local) = root.compute_point(
                &pane,
                &gtk::graphene::Point::new((x - dx) as f32, (y - dy) as f32),
            ) else {
                return glib::Propagation::Proceed;
            };
            let (x, y) = (f64::from(local.x()), f64::from(local.y()));
            position.set((x, y));
            let mods = event.modifier_state();
            if kind == ButtonPress {
                let Some(event) = event.downcast_ref::<gdk::ButtonEvent>() else {
                    return glib::Propagation::Proceed;
                };
                let button = match event.button() {
                    1 => 0,
                    2 => 2,
                    3 => 1,
                    _ => return glib::Propagation::Proceed,
                };
                pane.grab_focus();
                pane.send(Request::Acknowledge { pane: pane.id() });
                if button == 0
                    && mods.contains(gdk::ModifierType::CONTROL_MASK)
                    && pane.open_target(x, y)
                {
                    return glib::Propagation::Stop;
                }
                let report = pane.mouse_tracking() && !mods.contains(gdk::ModifierType::SHIFT_MASK);
                if !report && button != 0 {
                    return glib::Propagation::Proceed;
                }
                let word = if button == 0 {
                    let settings = pane.settings();
                    let now = event.time();
                    let double =
                        previous
                            .replace(Some((now, x, y)))
                            .is_some_and(|(time, ox, oy)| {
                                now.wrapping_sub(time) <= settings.gtk_double_click_time() as u32
                                    && (x - ox).abs().max((y - oy).abs())
                                        <= f64::from(settings.gtk_double_click_distance())
                            });
                    if double {
                        previous.take();
                    }
                    let (col, row) = pane.selection_cell(x, y);
                    pane.with_mirror(|m| m.begin_selection(col, row, double));
                    double
                } else {
                    previous.take();
                    pane.with_mirror(|m| m.clear_selection());
                    false
                };
                press.set(Some(Press {
                    origin: (x, y),
                    button,
                    report,
                    dragged: false,
                    word,
                }));
                if report {
                    mouse(&pane, 0, button, x, y, mods);
                }
            } else if let Some(mut drag) = press.get() {
                if drag.button == 0
                    && (!drag.report || pane.copy_on_select() || drag.word)
                    && (drag.dragged || (x - drag.origin.0).hypot(y - drag.origin.1) >= 3.)
                {
                    drag.dragged = true;
                    previous.take();
                    let (col, row) = pane.selection_cell(x, y);
                    pane.with_mirror(|m| m.extend_selection(col, row, !drag.report));
                }
                let selected = drag.dragged || drag.word;
                if kind == ButtonRelease {
                    pane.with_mirror(|m| m.end_selection());
                    if selected && pane.copy_on_select() {
                        pane.copy_selection(true);
                    }
                }
                if drag.report {
                    if selected && drag.button == 0 && pane.copy_on_select() {
                        pane.with_mirror(|m| m.display.lock().unwrap().clipboard_gesture(true));
                    }
                    mouse(
                        &pane,
                        if kind == ButtonRelease { 1 } else { 2 },
                        drag.button,
                        x,
                        y,
                        mods,
                    );
                }
                if kind == ButtonRelease {
                    if drag.report && !drag.word {
                        pane.with_mirror(|m| m.clear_selection());
                    }
                    press.set(None);
                } else {
                    press.set(Some(drag));
                }
            } else {
                if kind == MotionNotify && pane.mouse_tracking() {
                    mouse(&pane, 2, 255, x, y, mods);
                }
                return glib::Propagation::Proceed;
            }
            glib::Propagation::Stop
        }
    ));
    pane.add_controller(pointer);
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
    let remainder = Cell::new(0.);
    scroll.connect_scroll(glib::clone!(
        #[weak]
        pane,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |event, _, dy| {
            let delta = if event.unit() == gdk::ScrollUnit::Surface {
                dy / 19.
            } else {
                dy * 3.
            };
            let total = remainder.get() + delta;
            let lines = total.trunc() as isize;
            remainder.set(total.fract());
            let mods = event.current_event_state();
            let active = press.get().filter(|drag| drag.button == 0);
            let report = active.map_or_else(
                || pane.mouse_tracking() && !mods.contains(gdk::ModifierType::SHIFT_MASK),
                |drag| drag.report,
            );
            if report {
                let (x, y) = position.get();
                for _ in 0..lines.unsigned_abs().min(20) {
                    mouse(&pane, 0, if lines < 0 { 3 } else { 4 }, x, y, mods);
                }
            } else if lines != 0 {
                if let Some(mut drag) = active {
                    drag.dragged = true;
                    press.set(Some(drag));
                }
                pane.with_mirror(|m| m.scroll(lines));
            }
            glib::Propagation::Stop
        }
    ));
    pane.add_controller(scroll);
}

fn mouse(pane: &TerminalPane, action: u8, button: u8, x: f64, y: f64, mods: gdk::ModifierType) {
    let (scale, width, height) = pane.cell_geometry();
    pane.send(Request::Mouse {
        pane: pane.id(),
        action,
        button,
        x: x as f32 * scale,
        y: y as f32 * scale,
        cell_width: width,
        cell_height: height,
        mods: crate::terminal::modifiers(mods),
    });
}
