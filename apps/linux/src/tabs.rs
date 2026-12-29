use crate::{session::Selection, window::Desktop};
use gtk::{gio, glib, prelude::*};
use jam_core::{Request, Tab};
use std::rc::Rc;

pub(super) struct Strip {
    pub page: gtk::Box,
    stack: gtk::Stack,
    pub row: gtk::Box,
    pub add: gtk::Button,
    pub scroll: gtk::ScrolledWindow,
}

impl Strip {
    pub fn new() -> Self {
        let (row, scroll) = Self::new_row();
        // Only the tabs crossfade. Interpolate the row width so one New Tab
        // button follows its trailing edge throughout a workspace switch.
        let stack = gtk::Stack::builder()
            .hhomogeneous(false)
            .vhomogeneous(false)
            .interpolate_size(true)
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(120)
            .build();
        stack.add_child(&scroll);
        stack.connect_transition_running_notify(|stack| {
            if !stack.is_transition_running() {
                discard_inactive_strips(stack);
            }
        });
        let add = crate::window::toolbar_button("list-add-symbolic", "New Tab", "win.new_tab");
        let page = gtk::Box::new(gtk::Orientation::Horizontal, 3);
        page.set_halign(gtk::Align::Start);
        page.append(&stack);
        page.append(&add);
        Self {
            page,
            stack,
            row,
            add,
            scroll,
        }
    }

    fn new_row() -> (gtk::Box, gtk::ScrolledWindow) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        row.set_margin_start(6);
        row.set_margin_end(6);
        let surface = gtk::Overlay::new();
        surface.set_child(Some(&row));
        let viewport = gtk::Viewport::builder()
            .scroll_to_focus(false)
            .hscroll_policy(gtk::ScrollablePolicy::Natural)
            .child(&surface)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .child(&viewport)
            .build();
        (row, scroll)
    }

    pub fn prepare_workspace(&mut self) {
        (self.row, self.scroll) = Self::new_row();
    }

    pub fn show_workspace(&self) {
        self.stack.add_child(&self.scroll);
        self.stack.set_visible_child(&self.scroll);
        if !self.stack.is_transition_running() {
            discard_inactive_strips(&self.stack);
        }
    }
}

fn discard_inactive_strips(stack: &gtk::Stack) {
    let current = stack.visible_child();
    let mut child = stack.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if Some(&widget) != current.as_ref() {
            stack.remove(&widget);
        }
    }
}

pub fn reveal(button: &gtk::Button, tabs: &gtk::Box) {
    if button.is_mapped()
        && let Some(scroll) = tabs
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
        && let Some(bounds) = button.compute_bounds(tabs)
        && button.width() > 0
        && bounds.x() >= 0.
    {
        let left = f64::from(bounds.x()) + f64::from(tabs.margin_start());
        scroll.hadjustment().clamp_page(
            left - f64::from(tabs.margin_start()),
            left + f64::from(bounds.width()) + f64::from(tabs.margin_end()),
        );
    }
}

pub fn mount(strip: &gtk::Box, title: &str, animate: bool) -> gtk::Button {
    let host = gtk::Overlay::new();
    let button = gtk::Button::builder().focus_on_click(false).build();
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    content.append(&crate::activity::inline_indicator(4));
    content.append(&crate::activity::symbol(12, "utilities-terminal-symbolic"));
    let label = gtk::Label::builder()
        .label(title)
        .margin_start(4)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(25)
        .build();
    content.append(&label);
    button.set_child(Some(&content));
    button.update_property(&[gtk::accessible::Property::Label(title)]);
    button.add_css_class("jam-tab");
    button.set_tooltip_text(Some(title));
    host.set_child(Some(&button));
    crate::chip::mount(strip, &host, animate);
    button
}

pub fn bind(button: &gtk::Button, desktop: &Rc<Desktop>, tab: &Tab) {
    let id = tab.id.clone();
    crate::tab_drag::source(button, desktop, &id);
    crate::pane_card::dock_destination(
        button,
        desktop,
        jam_core::PaneDestination::Tab { tab: id.clone() },
    );
    let weak = Rc::downgrade(desktop);
    bind_actions(
        button,
        glib::clone!(
            #[strong]
            id,
            #[strong]
            weak,
            move |action| {
                let Some(d) = weak.upgrade() else { return };
                match action {
                    Action::Select => d.select(Selection::Tab(id.clone())),
                    Action::Close => {
                        d.restore_focus();
                        d.request(Request::CloseTab { tab: id.clone() });
                    }
                    Action::Rename(name, restore) => {
                        if let Some(name) = name {
                            d.request(Request::Rename {
                                id: id.clone(),
                                name: name.into(),
                            });
                        }
                        if restore {
                            d.restore_focus();
                        }
                    }
                }
            }
        ),
        move || {
            let desktop = weak.upgrade()?;
            let state = desktop.layout.borrow();
            let value = state
                .workspaces
                .iter()
                .flat_map(|w| &w.tabs)
                .find(|tab| tab.id == id)
                .and_then(|tab| tab.tint.as_deref());
            Some(crate::tint::menu(&desktop, &id, value, true))
        },
    );
}

pub(super) enum Action<'a> {
    Select,
    Close,
    Rename(Option<&'a str>, bool),
}

pub(super) fn bind_actions(
    button: &gtk::Button,
    dispatch: impl Fn(Action<'_>) + 'static,
    tint: impl Fn() -> Option<crate::tint::Menu> + 'static,
) {
    let host = button.parent().unwrap().downcast::<gtk::Overlay>().unwrap();
    let content = button.child().unwrap();
    let dispatch = Rc::new(dispatch);
    button.connect_clicked(glib::clone!(
        #[strong]
        dispatch,
        move |_| dispatch(Action::Select)
    ));
    let rename = gio::SimpleAction::new("rename", None);
    rename.connect_activate(glib::clone!(
        #[weak]
        host,
        #[weak]
        button,
        #[weak]
        content,
        #[strong]
        dispatch,
        move |_, _| {
            let dispatch = dispatch.clone();
            crate::rename::edit(
                &host,
                &content,
                crate::rename::Target::Tab,
                &button.tooltip_text().unwrap_or_default(),
                move |name, restore| dispatch(Action::Rename(name, restore)),
            );
        }
    ));
    crate::rename::on_double_click(
        &host,
        glib::clone!(
            #[strong]
            rename,
            move || rename.activate(None)
        ),
    );
    let close = gio::SimpleAction::new("close", None);
    close.connect_activate(move |_, _| dispatch(Action::Close));
    let click = gtk::GestureClick::new();
    click.set_button(0);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    click.connect_pressed(glib::clone!(
        #[weak]
        button,
        move |gesture, _, x, y| {
            match gesture.current_button() {
                2 => close.activate(None),
                3 => crate::menu::popup_with_providers(
                    &button,
                    x,
                    y,
                    &[
                        &[("Rename", rename.clone())],
                        &[("Close Tab", close.clone())],
                    ],
                    &[],
                    tint(),
                ),
                _ => return,
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
    ));
    button.add_controller(click);
}

pub(super) fn next_name<'a>(names: impl Iterator<Item = &'a str> + Clone) -> String {
    (1..)
        .map(|n| format!("Tab {n}"))
        .find(|name| !names.clone().any(|other| other == name))
        .unwrap()
}

pub(super) fn set_symbol(button: &gtk::Button, provider: Option<&str>, selected: bool) {
    let icon = button
        .child()
        .and_then(|c| c.first_child())
        .and_then(|indicator| indicator.next_sibling())
        .and_downcast::<gtk::Stack>()
        .unwrap();
    crate::activity::set_symbol(&icon, provider, selected);
}

pub(super) fn update(
    row: &gtk::Box,
    button: &gtk::Button,
    name: &mut String,
    tab: &Tab,
    selected: bool,
    state: &jam_core::State,
    focus: Option<&str>,
) {
    if name != &tab.name {
        if let Some(label) = button
            .child()
            .and_then(|c| c.last_child())
            .and_downcast::<gtk::Label>()
        {
            label.set_text(&tab.name);
        }
        button.set_tooltip_text(Some(&tab.name));
        button.update_property(&[gtk::accessible::Property::Label(&tab.name)]);
        name.clone_from(&tab.name);
    }
    let content = button.child().unwrap();
    let indicator = content
        .first_child()
        .and_downcast::<gtk::Revealer>()
        .unwrap();
    crate::activity::update_inline(&indicator, crate::activity::Status::tab(tab, state));
    set_symbol(
        button,
        crate::activity::tab_provider(tab, state, focus),
        selected,
    );
    if selected && !button.has_css_class("raised") {
        button.remove_css_class("flat");
        button.add_css_class("raised");
        reveal(button, row);
    } else if !selected && !button.has_css_class("flat") {
        button.remove_css_class("raised");
        button.add_css_class("flat");
    }
}

#[gtk::test]
fn workspace_fade_keeps_the_first_agent_tab_in_place() {
    adw::init().unwrap();
    crate::install_style(&adw::Application::default());
    let mut strip = Strip::new();
    let agent_tab = |row: &gtk::Box| {
        let button = mount(row, "Tab 1", false);
        let content = button.child().unwrap();
        let indicator = content
            .first_child()
            .and_downcast::<gtk::Revealer>()
            .unwrap();
        crate::activity::update_inline(&indicator, Some(crate::activity::Status::Working));
        set_symbol(&button, Some("codex"), true);
        button.add_css_class("raised");
        content.last_child().unwrap()
    };
    let original = agent_tab(&strip.row);
    let window = gtk::Window::builder()
        .default_width(480)
        .child(&strip.page)
        .build();
    window.present();
    let context = glib::MainContext::default();
    let clock = window.frame_clock().unwrap();
    let start = clock.frame_counter();
    window.add_tick_callback(|_, _| glib::ControlFlow::Continue);
    let advance = || {
        assert!(clock.frame_counter() - start < 120);
        context.iteration(true);
    };
    while original.width() == 0 {
        advance();
    }
    let position = |widget: &gtk::Widget| widget.compute_bounds(&window).unwrap().x();
    let label_x = position(&original);
    let add_x = position(strip.add.upcast_ref());
    for extra in [true, false] {
        strip.prepare_workspace();
        let label = agent_tab(&strip.row);
        if extra {
            mount(&strip.row, "Tab 2", false);
        }
        strip.show_workspace();
        let mut previous = position(strip.add.upcast_ref());
        loop {
            advance();
            if label.width() == 0 {
                continue;
            }
            assert_eq!(position(&label), label_x);
            let x = position(strip.add.upcast_ref());
            assert!(if extra { x >= previous } else { x <= previous });
            previous = x;
            if !strip.stack.is_transition_running() {
                break;
            }
        }
        assert_eq!(strip.stack.first_child(), strip.stack.last_child());
        assert_eq!(previous > add_x, extra);
    }
    window.destroy();
}

#[gtk::test]
fn active_tab_keeps_its_width_and_overflow_reveals_both_ends() {
    adw::init().unwrap();
    crate::install_style(&adw::Application::default());
    let strip = Strip::new();
    let window = gtk::Window::builder()
        .default_width(480)
        .default_height(90)
        .child(&strip.page)
        .build();
    let buttons: Vec<_> = (0..15)
        .map(|index| {
            let button = mount(
                &strip.row,
                &format!("Tab {index} — long working title"),
                false,
            );
            button.add_css_class("flat");
            button
        })
        .collect();
    window.present();
    let context = glib::MainContext::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while buttons[0].width() == 0 || !buttons[0].is_mapped() {
        assert!(
            std::time::Instant::now() < deadline,
            "GTK failed to lay out the tab strip"
        );
        context.iteration(false);
    }
    let measure = || buttons[0].measure(gtk::Orientation::Horizontal, -1);
    let inactive = measure();
    buttons[0].remove_css_class("flat");
    buttons[0].add_css_class("raised");
    assert_eq!(inactive, measure());
    let scroll = strip.scroll.hadjustment();
    assert!(scroll.upper() > scroll.page_size());
    assert!(strip.add.is_mapped());
    for idx in [14, 0] {
        reveal(&buttons[idx], &strip.row);
        let bounds = buttons[idx].compute_bounds(&strip.row).unwrap();
        let left = f64::from(bounds.x()) + f64::from(strip.row.margin_start());
        assert!(left >= scroll.value() - 0.5);
        assert!(left + f64::from(bounds.width()) <= scroll.value() + scroll.page_size() + 0.5);
    }
    window.close();
}
