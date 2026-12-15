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
}

fn path() -> std::path::PathBuf {
    jam_core::config::path().with_file_name("workspace-tints.json")
}

impl Tints {
    pub fn new(display: &gdk::Display) -> Self {
        let provider = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
        let local = std::fs::read(path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            local: RefCell::new(local),
            colors: Default::default(),
            provider,
        }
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
    let model = gio::Menu::new();
    let group = gio::SimpleActionGroup::new();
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
    let current_swatch = color.as_deref().map(swatch);
    let chosen = color
        .clone()
        .unwrap_or_else(|| {
            if mixed {
                "mixed".into()
            } else {
                "default".into()
            }
        })
        .to_ascii_uppercase();
    let select = gio::SimpleAction::new_stateful(
        "select",
        Some(glib::VariantTy::STRING),
        &chosen.to_variant(),
    );
    select.set_enabled(enabled);
    let id = id.to_owned();
    let apply = Rc::new(glib::clone!(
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
    ));
    select.connect_activate(glib::clone!(
        #[strong]
        apply,
        move |_, param| {
            if let Some(value) = param.and_then(|v| v.str()) {
                apply(if value == "DEFAULT" { "default" } else { value }.into());
            }
        }
    ));
    group.add_action(&select);
    for &(title, value) in std::iter::once(&("Default", "DEFAULT")).chain(PRESETS) {
        let item = gio::MenuItem::new(Some(title), None);
        if valid(value) {
            item.set_icon(&swatch(value));
        }
        item.set_action_and_target_value(Some("tint.select"), Some(&value.to_variant()));
        model.append_item(&item);
    }
    let custom = gio::SimpleAction::new("custom", None);
    custom.set_enabled(enabled);
    custom.connect_activate(glib::clone!(
        #[weak]
        desktop,
        move |_, _| {
            let dialog = gtk::ColorDialog::builder()
                .title("Custom Tint")
                .with_alpha(false)
                .build();
            let initial = color.as_ref().and_then(|v| gdk::RGBA::parse(v).ok());
            dialog.choose_rgba(
                desktop.view.root().and_downcast::<gtk::Window>().as_ref(),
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
    group.add_action(&custom);
    let section = gio::Menu::new();
    section.append(Some("Custom…"), Some("tint.custom"));
    model.append_section(None, &section);
    Menu {
        model,
        group,
        swatch: current_swatch,
    }
}
