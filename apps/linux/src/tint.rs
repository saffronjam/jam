use crate::{session::Selection, window::Desktop};
use gtk::{gdk, gio, glib, prelude::*};
use jam_core::Request;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

const PRESETS: &[(&str, &str)] = &[
    ("Red", "#E46B6B"),
    ("Orange", "#EAA45D"),
    ("Yellow", "#D7BE68"),
    ("Green", "#7FB88A"),
    ("Teal", "#71B9B4"),
    ("Blue", "#6EA1E6"),
    ("Purple", "#B08BDB"),
    ("Pink", "#D68CB4"),
];

pub struct Tints {
    local: RefCell<BTreeMap<String, String>>,
    colors: RefCell<BTreeSet<String>>,
    provider: gtk::CssProvider,
    display: gdk::Display,
}

fn path() -> std::path::PathBuf {
    jam_core::config::path().with_file_name("workspace-tints.json")
}

impl Drop for Tints {
    fn drop(&mut self) {
        gtk::style_context_remove_provider_for_display(&self.display, &self.provider);
    }
}

impl Tints {
    pub fn new(display: &gdk::Display) -> Self {
        let local = std::fs::read(path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let tints = Self::in_memory(display);
        tints.local.replace(local);
        tints
    }
    pub fn in_memory(display: &gdk::Display) -> Self {
        let provider = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
        Self {
            local: Default::default(),
            colors: Default::default(),
            provider,
            display: display.clone(),
        }
    }
    pub fn set_sample(&self, id: &str, color: String) {
        if valid(&color) {
            self.local.borrow_mut().insert(id.into(), color);
        } else {
            self.local.borrow_mut().remove(id);
        }
    }
    pub fn clear_sample(&self) {
        self.local.borrow_mut().clear();
    }
    pub fn value(&self, id: &str, shared: Option<&str>) -> Option<String> {
        shared
            .map(str::to_owned)
            .or_else(|| self.local.borrow().get(id).cloned())
            .filter(|v| valid(v))
    }
    pub fn apply(&self, widget: &impl IsA<gtk::Widget>, color: Option<&str>) {
        self.apply_class(widget, color, "jam-tint-");
    }

    pub fn apply_group(&self, widget: &gtk::ListBoxRow, color: Option<&str>) {
        self.apply_class(widget, color, "jam-group-tint-");
    }

    fn apply_class(&self, widget: &impl IsA<gtk::Widget>, color: Option<&str>, prefix: &str) {
        let value = color.filter(|v| valid(v));
        let class = value
            .as_ref()
            .map(|v| format!("{prefix}{}", v[1..].to_ascii_lowercase()));
        for old in widget
            .css_classes()
            .iter()
            .filter(|c| c.starts_with(prefix) && Some(c.as_str()) != class.as_deref())
        {
            widget.remove_css_class(old);
        }
        let (Some(class), Some(value)) = (class, value) else {
            return;
        };
        if !widget.has_css_class(&class) {
            widget.add_css_class(&class);
        }
        if !self.colors.borrow_mut().insert(value.to_ascii_lowercase()) {
            return;
        }
        let mut css = String::new();
        for hex in self.colors.borrow().iter() {
            let rgb = u32::from_str_radix(&hex[1..], 16).unwrap();
            let components = [rgb >> 16, (rgb >> 8) & 255, rgb & 255].map(|c| f64::from(c) / 255.);
            let [r, g, b] = components.map(|v| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            });
            let gain = (0.17 / (0.2126 * r + 0.7152 * g + 0.0722 * b).max(0.001))
                .powf(1. / 2.4)
                .min(1.);
            let [r, g, b] = components.map(|c| (255. * c * gain).round() as u8);
            let name = &hex[1..];
            css.push_str(&format!(
                ".jam-desktop .jam-tab.jam-tint-{name} {{background:mix(@jam_bg,{hex},0.15);}}
                 .jam-desktop .jam-tab.jam-tint-{name}.raised {{background:#{r:02x}{g:02x}{b:02x};color:white;}}
                 .jam-desktop row.jam-tint-{name} .jam-workspace-symbol {{color:{hex};}}
                 .jam-desktop row.jam-group-tint-{name} .jam-workspace-band {{background-color:alpha({hex},0.035);}}
                 .jam-desktop row.jam-own-tint.jam-tint-{name} .jam-workspace-content {{background:alpha({hex},0.06);}}
                 .jam-desktop row.jam-tint-{name}:hover .jam-workspace-content {{background:alpha({hex},0.075);}}
                 .jam-desktop row.jam-own-tint.jam-tint-{name}:hover .jam-workspace-content {{background:alpha({hex},0.085);}}
                 .jam-desktop row.jam-tint-{name}:selected .jam-workspace-content {{background:alpha({hex},0.10);}}
                 .jam-desktop row.jam-own-tint.jam-tint-{name}:selected .jam-workspace-content {{background:alpha({hex},0.12);}}"
            ));
        }
        self.provider.load_from_string(&css);
    }
}
fn valid(color: &str) -> bool {
    color.len() == 7
        && color.starts_with('#')
        && color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
}

fn swatch(value: &str) -> gio::BytesIcon {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><circle cx="8" cy="8" r="6" fill="{value}"/></svg>"#
    );
    gio::BytesIcon::new(&glib::Bytes::from_owned(svg.into_bytes()))
}

pub struct Menu {
    pub model: gio::Menu,
    pub group: gio::SimpleActionGroup,
    pub swatch: Option<gio::BytesIcon>,
}

fn tint_item(title: &str, target: &str, fill: Option<&str>) -> gio::MenuItem {
    let circle = match fill {
        Some(color) => format!(r#"r="6" fill="{color}""#),
        None => r##"r="5.25" fill="none" stroke="#888888" stroke-width="1.5""##.to_owned(),
    };
    let swatch = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><circle cx="8" cy="8" {circle}/></svg>"#
    );
    let item = gio::MenuItem::new(Some(title), None);
    item.set_icon(&gio::BytesIcon::new(&glib::Bytes::from_owned(
        swatch.into_bytes(),
    )));
    item.set_action_and_target_value(Some("tint.select"), Some(&target.to_variant()));
    item
}

fn choices(color: Option<&str>, mixed: bool) -> (gio::Menu, gio::SimpleAction) {
    let model = gio::Menu::new();
    let chosen = color.map_or(if mixed { "mixed" } else { "default" }, |hex| {
        PRESETS
            .iter()
            .find(|(_, value)| value.eq_ignore_ascii_case(hex))
            .map_or("custom", |(_, value)| *value)
    });
    let select = gio::SimpleAction::new_stateful(
        "select",
        Some(glib::VariantTy::STRING),
        &chosen.to_variant(),
    );
    model.append_item(&tint_item("Default", "default", None));
    for &(title, hex) in PRESETS {
        model.append_item(&tint_item(title, hex, Some(hex)));
    }
    let custom_section = gio::Menu::new();
    // Reserve the swatch column even when Custom has no color of its own.
    let fill = color.filter(|_| chosen == "custom").unwrap_or("none");
    custom_section.append_item(&tint_item("Custom…", "custom", Some(fill)));
    model.append_section(None, &custom_section);
    (model, select)
}

pub fn menu(desktop: &Rc<Desktop>, id: &str, shared: Option<&str>, tab: bool) -> Menu {
    build_menu(desktop, id, shared, tab, None)
}

pub fn batch_menu(desktop: &Rc<Desktop>, batch: crate::sidebar::Batch) -> Menu {
    build_menu(desktop, "", None, false, Some(batch))
}

fn build_menu(
    desktop: &Rc<Desktop>,
    id: &str,
    shared: Option<&str>,
    tab: bool,
    batch: Option<crate::sidebar::Batch>,
) -> Menu {
    let enabled = desktop
        .sidebar
        .supports(jam_client::endpoint::of(id), "tab_appearance")
        || !tab;
    let mut mixed = false;
    let color = if let Some(batch) = &batch {
        let colors: BTreeSet<_> = batch
            .targets
            .iter()
            .map(|w| {
                desktop
                    .tints
                    .value(&w.id, w.tint.as_deref())
                    .map(|color| color.to_ascii_uppercase())
            })
            .collect();
        mixed = colors.len() > 1;
        if mixed {
            None
        } else {
            colors.into_iter().next().flatten()
        }
    } else if tab {
        shared.filter(|v| valid(v)).map(str::to_owned)
    } else {
        desktop.tints.value(id, shared)
    };
    let id = id.to_owned();
    let apply = glib::clone!(
        #[weak]
        desktop,
        move |color: String| {
            if tab {
                desktop.request(Request::TintTab {
                    tab: id.clone(),
                    color,
                });
                return;
            }
            let ids = if let Some(batch) = &batch {
                if !batch.valid(&desktop) {
                    desktop.error("The selected workspaces changed or became unavailable.");
                    return;
                }
                batch
                    .targets
                    .iter()
                    .map(|w| w.id.as_str())
                    .collect::<Vec<_>>()
            } else {
                vec![id.as_str()]
            };
            let mut next = desktop.tints.local.borrow().clone();
            for id in ids {
                if desktop
                    .layout
                    .borrow()
                    .workspaces
                    .iter()
                    .any(|w| w.id == id)
                    && desktop
                        .sidebar
                        .supports(jam_client::endpoint::of(id), "workspace_appearance")
                {
                    desktop.request(Request::TintWorkspace {
                        workspace: id.into(),
                        color: color.clone(),
                    });
                } else if valid(&color) {
                    next.insert(id.into(), color.clone());
                } else {
                    next.remove(id);
                }
            }
            if next != *desktop.tints.local.borrow() {
                let result = serde_json::to_vec(&next)
                    .map_err(anyhow::Error::from)
                    .and_then(|bytes| {
                        Ok(gio::File::for_path(path()).replace_contents(
                            &bytes,
                            None,
                            false,
                            gio::FileCreateFlags::PRIVATE,
                            gio::Cancellable::NONE,
                        )?)
                    });
                match result {
                    Ok(_) => {
                        desktop.tints.local.replace(next);
                        desktop.select(Selection::Keep);
                    }
                    Err(e) => desktop.error(&e.to_string()),
                }
            }
        }
    );
    color_menu(desktop.view.upcast_ref(), color, mixed, enabled, apply)
}

pub fn color_menu(
    parent: &gtk::Widget,
    color: Option<String>,
    mixed: bool,
    enabled: bool,
    apply: impl Fn(String) + 'static,
) -> Menu {
    let group = gio::SimpleActionGroup::new();
    let current_swatch = color.as_deref().map(swatch);
    let (model, select) = choices(color.as_deref(), mixed);
    select.set_enabled(enabled);
    let apply = Rc::new(apply);
    select.connect_activate(glib::clone!(
        #[weak]
        parent,
        move |_, param| {
            let Some(value) = param.and_then(|v| v.str()) else {
                return;
            };
            if value != "custom" {
                apply(value.to_owned());
                return;
            }
            let dialog = gtk::ColorDialog::builder()
                .title("Custom Tint")
                .with_alpha(false)
                .build();
            let initial = color.as_ref().and_then(|v| gdk::RGBA::parse(v).ok());
            dialog.choose_rgba(
                parent.root().and_downcast::<gtk::Window>().as_ref(),
                initial.as_ref(),
                gio::Cancellable::NONE,
                glib::clone!(
                    #[strong]
                    apply,
                    move |out| {
                        if let Ok(color) = out {
                            let [r, g, b] = [color.red(), color.green(), color.blue()]
                                .map(|c| (255. * c).round() as u8);
                            apply(format!("#{r:02X}{g:02X}{b:02X}"));
                        }
                    }
                ),
            );
        }
    ));
    group.add_action(&select);
    Menu {
        model,
        group,
        swatch: current_swatch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(widget: &gtk::Widget, popover: &gtk::PopoverMenu, rows: &mut Vec<(f32, f32)>) {
        if matches!(
            widget.accessible_role(),
            gtk::AccessibleRole::MenuItem | gtk::AccessibleRole::MenuItemRadio
        ) {
            let children = || std::iter::successors(widget.first_child(), |w| w.next_sibling());
            let image = children()
                .find(|w| w.is::<gtk::Image>() && w.is_mapped())
                .unwrap();
            let label = children()
                .find(|w| w.is::<gtk::Label>() && w.is_mapped())
                .unwrap();
            rows.push((
                image.compute_bounds(popover).unwrap().x(),
                label.compute_bounds(popover).unwrap().x(),
            ));
        }
        for child in std::iter::successors(widget.first_child(), |w| w.next_sibling()) {
            collect(&child, popover, rows);
        }
    }

    #[test]
    #[ignore = "requires a graphical GTK session"]
    fn tint_swatches_and_labels_align_for_every_selection() {
        gtk::init().unwrap();
        for (color, mixed, expected) in [
            (None, false, "default"),
            (None, true, "mixed"),
            (Some("#eaa45d"), false, "#EAA45D"),
            (Some("#674FA0"), false, "custom"),
        ] {
            let (model, select) = choices(color, mixed);
            assert_eq!(select.state().unwrap().str(), Some(expected));
            let group = gio::SimpleActionGroup::new();
            group.add_action(&select);
            let popover = gtk::PopoverMenu::from_model_full(&model, gtk::PopoverMenuFlags::NESTED);
            popover.insert_action_group("tint", Some(&group));
            let button = gtk::MenuButton::builder().popover(&popover).build();
            let window = gtk::Window::builder().child(&button).build();
            window.present();
            crate::menu::configure_menu_items(popover.upcast_ref());
            button.popup();
            let mut rows = Vec::new();
            while glib::MainContext::default().iteration(false) {}
            collect(popover.upcast_ref(), &popover, &mut rows);
            assert_eq!(rows.len(), PRESETS.len() + 2);
            assert!(
                rows.iter().all(|row| row == &rows[0] && row.0 < row.1),
                "{rows:?}"
            );
            window.close();
        }
    }
}
