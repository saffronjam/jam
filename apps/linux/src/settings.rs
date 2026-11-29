//! Native preferences backed by the same revision-checked TOML writer as the other clients.
use adw::prelude::*;
use gtk::{Orientation, gio, glib};
use jam_core::config::{self, Config};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

type Draft = Rc<RefCell<Config>>;

const SHORTCUTS: &[(&str, &str)] = &[
    ("palette", "Command Palette"),
    ("find", "Find in Tab History"),
    ("find_next", "Find Next"),
    ("find_previous", "Find Previous"),
    ("new_tab", "New Tab"),
    ("split_right", "Split Right"),
    ("split_down", "Split Down"),
    ("close_pane", "Close Pane"),
    ("new_workspace", "New Workspace"),
    ("open_workspace", "Open Workspace"),
    ("close_workspace", "Close Workspace"),
    ("new_worktree", "New Worktree"),
    ("open_worktree", "Open Worktree"),
    ("settings", "Settings"),
    ("agent_integrations", "Agent Integrations"),
];

fn theme_path() -> std::path::PathBuf {
    config::path().with_file_name("desktop-theme")
}

pub fn warm_theme() -> bool {
    std::fs::read_to_string(theme_path()).is_ok_and(|s| s.trim() == "warm")
}

fn page(container: &gtk::Stack, name: &str) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title(name).build();
    let body = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .margin_start(16)
        .margin_end(16)
        .margin_top(16)
        .margin_bottom(16)
        .build();
    body.append(&group);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&body)
        .build();
    container.add_named(&scroll, Some(name));
    group
}

fn toggle(
    group: &adw::PreferencesGroup,
    title: &str,
    initial: bool,
    change: impl Fn(bool) + 'static,
) {
    let check = gtk::CheckButton::with_label(title);
    check.set_active(initial);
    check.set_margin_start(12);
    check.set_margin_end(12);
    check.set_margin_top(9);
    check.set_margin_bottom(9);
    check.connect_toggled(move |c| change(c.is_active()));
    let row = adw::PreferencesRow::new();
    row.set_child(Some(&check));
    group.add(&row);
}

fn field(
    group: &adw::PreferencesGroup,
    title: &str,
    initial: &str,
    change: impl Fn(&str) + 'static,
) {
    let row = adw::ActionRow::builder().title(title).build();
    let entry = gtk::Entry::builder()
        .text(initial)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .width_chars(18)
        .build();
    entry.update_property(&[gtk::accessible::Property::Label(title)]);
    let change = Rc::new(change);
    entry.connect_changed(glib::clone!(
        #[strong]
        change,
        move |e| change(&e.text())
    ));
    // Clearing an already-empty shortcut is an explicit unbinding in TOML.
    // GtkEditable does not emit "changed" when Backspace has nothing to remove.
    let clear = gtk::EventControllerKey::new();
    clear.set_propagation_phase(gtk::PropagationPhase::Capture);
    clear.connect_key_pressed(glib::clone!(
        #[weak]
        entry,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if entry.text().is_empty()
                && matches!(key, gtk::gdk::Key::BackSpace | gtk::gdk::Key::Delete)
            {
                change("");
            }
            glib::Propagation::Proceed
        }
    ));
    entry.add_controller(clear);
    row.add_suffix(&entry);
    row.set_activatable_widget(Some(&entry));
    group.add(&row);
}

fn segment(
    group: &adw::PreferencesGroup,
    label: &str,
    names: &[&'static str],
    initial: &str,
    change: impl Fn(&str) + 'static,
) {
    let row = adw::ActionRow::builder().title(label).build();
    let buttons = gtk::Box::new(Orientation::Horizontal, 0);
    buttons.add_css_class("linked");
    buttons.set_valign(gtk::Align::Center);
    let change = Rc::new(change);
    let mut first = None;
    for &name in names {
        let button = gtk::ToggleButton::with_label(name);
        button.set_group(first.as_ref());
        if first.is_none() {
            first = Some(button.clone());
        }
        button.set_active(name.eq_ignore_ascii_case(initial));
        let change = change.clone();
        button.connect_toggled(move |b| {
            if b.is_active() {
                change(name);
            }
        });
        buttons.append(&button);
    }
    row.add_suffix(&buttons);
    group.add(&row);
}

fn general(group: &adw::PreferencesGroup, draft: &Draft) {
    type Flag = fn(&mut Config) -> &mut bool;
    let flags: &[(&str, Flag)] = &[
        ("Close workspace after its last tab closes", |c| {
            &mut c.close_empty_workspaces
        }),
        ("Close tab after its last pane closes", |c| {
            &mut c.close_empty_tabs
        }),
        ("Allow deleting checkout files", |c| {
            &mut c.allow_workspace_deletion
        }),
        ("Copy text on selection", |c| &mut c.copy_on_select),
        ("Automatically check for updates", |c| {
            &mut c.automatic_check_updates
        }),
    ];
    for &(title, flag) in flags {
        let initial = *flag(&mut draft.borrow_mut());
        let draft = draft.clone();
        toggle(group, title, initial, move |on| {
            *flag(&mut draft.borrow_mut()) = on
        });
    }
    let initial = draft.borrow().worktrees_directory.clone();
    let draft = draft.clone();
    field(group, "Worktree path template", &initial, move |s| {
        draft.borrow_mut().worktrees_directory = s.into()
    });
}

fn agents(group: &adw::PreferencesGroup, draft: &Draft) {
    for (id, title) in [("claude", "Claude"), ("codex", "Codex")] {
        let draft = draft.clone();
        let initial = draft.borrow().enabled_agents.iter().any(|p| p == id);
        toggle(group, title, initial, move |on| {
            let mut draft = draft.borrow_mut();
            draft.enabled_agents.retain(|p| p != id);
            if on {
                draft.enabled_agents.push(id.into());
            }
        });
    }
}

fn coordination(group: &adw::PreferencesGroup, draft: &Draft) {
    let initial = draft.borrow().resume_interrupted_work;
    toggle(
        group,
        "Automatically resume interrupted work",
        initial,
        glib::clone!(
            #[strong]
            draft,
            move |on| draft.borrow_mut().resume_interrupted_work = on
        ),
    );
    let row = adw::ActionRow::builder().title("Maximum workers").build();
    let spin = gtk::SpinButton::with_range(1., 64., 1.);
    spin.update_property(&[gtk::accessible::Property::Label("Maximum workers")]);
    spin.set_value(draft.borrow().max_agents_per_coordinator as f64);
    spin.set_valign(gtk::Align::Center);
    spin.connect_value_changed(glib::clone!(
        #[strong]
        draft,
        move |s| {
            draft.borrow_mut().max_agents_per_coordinator = s.value_as_int() as usize;
        }
    ));
    row.add_suffix(&spin);
    group.add(&row);

    let models = gtk::Stack::new();
    segment(
        group,
        "Models",
        &["Claude", "Codex"],
        "Claude",
        glib::clone!(
            #[strong]
            models,
            move |name| models.set_visible_child_name(name)
        ),
    );
    for (provider, title) in [("claude", "Claude"), ("codex", "Codex")] {
        let fields = adw::PreferencesGroup::new();
        type ModelField = fn(&mut config::AgentModels) -> &mut String;
        let choices: &[(&str, ModelField)] = &[
            ("Coordinator model", |m| &mut m.coordinator),
            ("Worker model", |m| &mut m.worker),
            ("Reviewer model", |m| &mut m.reviewer),
            ("Complex work model", |m| &mut m.complex_work),
        ];
        let mut initial = draft
            .borrow()
            .agent_models
            .get(provider)
            .cloned()
            .unwrap_or_default();
        for &(label, member) in choices {
            let draft = draft.clone();
            field(&fields, label, member(&mut initial), move |s| {
                let mut d = draft.borrow_mut();
                let model = d.agent_models.entry(provider.into()).or_default();
                *member(model) = s.trim().to_owned();
                if model == &config::AgentModels::default() {
                    d.agent_models.remove(provider);
                }
            });
        }
        models.add_named(&fields, Some(title));
    }
    group.add(&models);
}

pub fn open(
    parent: &adw::ApplicationWindow,
    workspace: &str,
    updates: &Rc<crate::updates::Updates>,
    saved: impl Fn(Config, bool) + 'static,
) -> anyhow::Result<()> {
    let (cfg, revision) = config::load_versioned()?;
    let draft = Rc::new(RefCell::new(cfg));
    let warm = Rc::new(Cell::new(warm_theme()));
    let dialog = adw::Dialog::builder()
        .title("Settings")
        .content_width(760)
        .content_height(510)
        .build();
    let shell = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    header.set_title_widget(Some(&adw::WindowTitle::new("Settings", "")));
    let cancel = gtk::Button::with_label("Cancel");
    let save = gtk::Button::with_label("Save");
    save.add_css_class("suggested-action");
    header.pack_start(&cancel);
    header.pack_end(&save);
    shell.add_top_bar(&header);
    let error = adw::Banner::new("");
    shell.add_top_bar(&error);
    let body = gtk::Box::new(Orientation::Horizontal, 0);
    let nav = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(2)
        .margin_start(8)
        .margin_end(8)
        .margin_top(12)
        .build();
    body.append(&nav);
    body.append(&gtk::Separator::new(Orientation::Vertical));
    let pages = gtk::Stack::builder().hexpand(true).vexpand(true).build();
    body.append(&pages);
    shell.set_content(Some(&body));
    dialog.set_child(Some(&shell));
    for name in [
        "General",
        "Agents",
        "Coordination",
        "Appearance",
        "Keyboard",
        "Tasks and Agents",
        "Integrations",
    ] {
        let label = gtk::Label::builder().label(name).xalign(0.).build();
        let button = gtk::Button::builder().child(&label).build();
        button.update_property(&[gtk::accessible::Property::Label(name)]);
        if name != "General" {
            button.add_css_class("flat");
        }
        pages.connect_visible_child_name_notify(glib::clone!(
            #[weak]
            button,
            move |pages| {
                if pages.visible_child_name().as_deref() == Some(name) {
                    button.remove_css_class("flat");
                } else {
                    button.add_css_class("flat");
                }
            }
        ));
        button.connect_clicked(glib::clone!(
            #[weak]
            pages,
            move |_| pages.set_visible_child_name(name)
        ));
        nav.append(&button);
        let group = page(&pages, name);
        match name {
            "General" => {
                general(&group, &draft);
                updates.settings(&group);
            }
            "Agents" => agents(&group, &draft),
            "Coordination" => coordination(&group, &draft),
            "Tasks and Agents" => crate::tasks::install(&group, workspace),
            "Integrations" => crate::preview_integrations::install(&group),
            "Appearance" => {
                segment(
                    &group,
                    "Theme",
                    &["Midnight", "Warm"],
                    if warm.get() { "Warm" } else { "Midnight" },
                    glib::clone!(
                        #[strong]
                        warm,
                        move |s| warm.set(s == "Warm")
                    ),
                );
                let initial = draft.borrow().appearance.clone();
                segment(
                    &group,
                    "Color scheme",
                    &["System", "Light", "Dark"],
                    &initial,
                    glib::clone!(
                        #[strong]
                        draft,
                        move |s| draft.borrow_mut().appearance = s.to_ascii_lowercase()
                    ),
                );
            }
            "Keyboard" => {
                for &(key, title) in SHORTCUTS {
                    let initial = draft
                        .borrow()
                        .bindings
                        .get(key)
                        .cloned()
                        .unwrap_or_default()
                        .join(", ");
                    let draft = draft.clone();
                    field(&group, title, &initial, move |s| {
                        draft.borrow_mut().bindings.insert(
                            key.into(),
                            s.split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                                .collect(),
                        );
                    });
                }
            }
            _ => unreachable!(),
        }
    }
    pages.set_visible_child_name("General");
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    let expected = revision.clone();
    save.connect_clicked(glib::clone!(
        #[weak]
        error,
        #[weak]
        dialog,
        move |_| {
            let commit = || -> anyhow::Result<()> {
                let mut normalized = draft.borrow().clone();
                normalized.worktrees_directory =
                    jam_core::worktree_template::normalize(&normalized.worktrees_directory)?;
                for chord in normalized.bindings.values_mut().flatten() {
                    *chord = config::normalize_chord(chord)?;
                }
                config::save_checked(&normalized, &expected)?;
                if warm.get() != warm_theme() {
                    gio::File::for_path(theme_path()).replace_contents(
                        if warm.get() { b"warm" } else { b"midnight" },
                        None,
                        false,
                        gio::FileCreateFlags::PRIVATE,
                        None::<&gio::Cancellable>,
                    )?;
                }
                saved(normalized, warm.get());
                Ok(())
            };
            match commit() {
                Ok(()) => {
                    dialog.close();
                }
                Err(e) => {
                    error.set_title(&e.to_string());
                    error.set_revealed(true);
                }
            }
        }
    ));
    // Repeat the same revision check at commit under the core's writer lock.
    // This timer only lives while the editor is open, including for symlink targets.
    let check = glib::timeout_add_local(
        Duration::from_millis(350),
        glib::clone!(
            #[weak]
            save,
            #[weak]
            error,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                if config::revision_at(&config::path()).ok().as_ref() != Some(&revision) {
                    error.set_title("Settings changed outside this window");
                    error.set_revealed(true);
                    save.set_sensitive(false);
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            }
        ),
    );
    // Closing destroys the dialog and releases the timer's weak widget references.
    let _ = check;
    dialog.present(Some(parent));
    Ok(())
}
