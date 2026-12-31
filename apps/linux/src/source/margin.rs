use super::*;
use gtk::cairo::{Context, FontSlant, FontWeight};

impl Window {
    pub(super) fn install_margin(self: &Rc<Self>, view: &gtk::TextView) {
        view.add_css_class(&format!("size-{}", self.size.get()));
        self.marks.set_draw_func(glib::clone!(
            #[weak(rename_to=state)]
            self,
            #[weak]
            view,
            move |_, cr, _, height| state.draw_margin(&view, cr, height)
        ));
    }

    fn draw_margin(&self, view: &gtk::TextView, cr: &Context, height: i32) {
        let color = view.color();
        let ink = |alpha| {
            cr.set_source_rgba(
                color.red().into(),
                color.green().into(),
                color.blue().into(),
                alpha,
            )
        };
        let edge = f64::from(view.left_margin() - 13);
        ink(0.1);
        cr.rectangle(edge, 0., 1., height.into());
        let _ = cr.fill();
        cr.select_font_face("monospace", FontSlant::Normal, FontWeight::Normal);

        // Visit only visible logical lines. The text view owns all measurements,
        // including wrapped rows, tab stops and fractional display scaling.
        let space = std::cell::LazyCell::new(|| view.create_pango_layout(Some(" ")).pixel_size().0);
        let (mut line, _) = view.line_at_y(view.visible_rect().y());
        loop {
            let (y, h) = view.line_yrange(&line);
            let (_, top) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, y);
            if top >= height {
                break;
            }
            let glyph = view.iter_location(&line);
            if let Some(first) = self.first_line.get() {
                let label = first.saturating_add(line.line() as u64).to_string();
                let size = 12f64.min((edge - 6.) / (label.len() as f64 * 0.62));
                cr.set_font_size(size);
                if let Ok(metrics) = cr.text_extents(&label) {
                    let right = (edge - 10.).max(metrics.x_advance() + 2.);
                    ink(0.54);
                    cr.move_to(
                        (right - metrics.x_advance()).round(),
                        f64::from(top + (glyph.height() + 3) / 2) + (size / 3.).round(),
                    );
                    let _ = cr.show_text(&label);
                }
            }

            let mut guides = self.syntax.as_ref().map_or(0, |s| s.guides(line.offset()));
            ink(0.14);
            while guides != 0 {
                let col = guides.trailing_zeros() as i32;
                guides &= guides - 1;
                // Empty lines carry their neighbors' shared guides.
                let x = if col >= line.chars_in_line() - 1 {
                    view.left_margin() + col * *space
                } else {
                    let mut at = line;
                    at.forward_chars(col);
                    let pos = view.iter_location(&at);
                    if pos.y() != glyph.y() {
                        break;
                    }
                    pos.x()
                };
                let (x, _) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, x, y);
                cr.rectangle(
                    (x + 1).into(),
                    top.into(),
                    1.,
                    h.min(glyph.height() + 3).into(),
                );
            }
            let _ = cr.fill();
            if !line.forward_line() {
                break;
            }
        }
    }

    pub(crate) fn size_button(self: &Rc<Self>) -> gtk::MenuButton {
        let menu = gio::Menu::new();
        for n in 12i32..=20 {
            let item = gio::MenuItem::new(Some(&format!("{n} px")), None);
            item.set_action_and_target_value(Some("source.size"), Some(&n.to_variant()));
            menu.append_item(&item);
        }
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_has_arrow(false);
        popover.connect_map(|p| crate::menu::configure_menu_items(p.upcast_ref()));
        let label = gtk::Label::new(Some(&format!("{} px", self.size.get())));
        let button = gtk::MenuButton::builder()
            .child(&label)
            .valign(gtk::Align::Center)
            .css_classes(["jam-preview-zoom"])
            .tooltip_text("Text size")
            .popover(&popover)
            .build();
        button.update_property(&[gtk::accessible::Property::Label("Text size")]);
        let action = gio::SimpleAction::new_stateful(
            "size",
            Some(glib::VariantTy::INT32),
            &self.size.get().to_variant(),
        );
        action.connect_activate(glib::clone!(
            #[weak(rename_to=state)]
            self,
            #[weak]
            label,
            move |action, arg| {
                let Some(size) = arg
                    .and_then(|v| v.get::<i32>())
                    .filter(|n| (12..=20).contains(n))
                else {
                    return;
                };
                let Some(view) = state.view.upgrade() else {
                    return;
                };
                let old = state.size.replace(size);
                if old == size {
                    return;
                }
                let rect = view.visible_rect();
                state
                    .initial_anchor
                    .set(Some(nearest(&view, rect.x(), rect.y()).offset()));
                view.remove_css_class(&format!("size-{old}"));
                view.add_css_class(&format!("size-{size}"));
                label.set_label(&format!("{size} px"));
                action.set_state(&size.to_variant());
                state.marks.queue_draw();
            }
        ));
        let group = gio::SimpleActionGroup::new();
        group.add_action(&action);
        button.insert_action_group("source", Some(&group));
        button
    }
}
