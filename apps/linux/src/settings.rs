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

pub fn saved_theme() -> crate::theme::Theme {
    crate::theme::Theme::from_name(&std::fs::read_to_string(theme_path()).unwrap_or_default())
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
    let row = adw::SwitchRow::builder()
        .title(title)
        .active(initial)
        .build();
    row.upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(title)]);
    row.connect_active_notify(move |row| change(row.is_active()));
    group.add(&row);
}

fn field(
    group: &adw::PreferencesGroup,
    title: &str,
    initial: &str,
    change: impl Fn(&str) + 'static,
) -> gtk::Entry {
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
    entry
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

fn model_hosts(desktop: &crate::window::Desktop) -> (gtk::MenuButton, gtk::SingleSelection) {
    let mut hosts = vec![(String::from("Local"), String::new())];
    hosts.extend(
        jam_core::remote::list()
            .unwrap_or_default()
            .into_iter()
            .map(|r| (r.name, r.id)),
    );
    let ids = gtk::StringList::new(&hosts.iter().map(|(_, id)| id.as_str()).collect::<Vec<_>>());
    let selected = gtk::SingleSelection::new(Some(ids));
    let button = gtk::MenuButton::builder()
        .label("Local")
        .valign(gtk::Align::Center)
        .build();
    button.update_property(&[gtk::accessible::Property::Label("Models on")]);
    let menu = gio::Menu::new();
    let actions = gio::SimpleActionGroup::new();
    for (index, (name, id)) in hosts.into_iter().enumerate() {
        let index = index as u32;
        let key = format!("host{index}");
        let action = gio::SimpleAction::new_stateful(
            &key,
            Some(glib::VariantTy::UINT32),
            &selected.selected().to_variant(),
        );
        desktop.sidebar.bind_available(&id, &action);
        action.connect_enabled_notify(glib::clone!(
            #[weak]
            selected,
            move |action| {
                if !action.is_enabled() && selected.selected() == index {
                    selected.set_selected(0);
                }
            }
        ));
        action.connect_activate(glib::clone!(
            #[strong]
            selected,
            move |_, _| selected.set_selected(index)
        ));
        let item = gio::MenuItem::new(Some(&name), None);
        item.set_action_and_target_value(Some(&format!("hosts.{key}")), Some(&index.to_variant()));
        menu.append_item(&item);
        actions.add_action(&action);
        selected.connect_selected_notify(glib::clone!(
            #[weak]
            action,
            #[weak]
            button,
            move |s| {
                action.set_state(&s.selected().to_variant());
                if s.selected() == index {
                    button.set_label(&name);
                }
            }
        ));
    }
    button.insert_action_group("hosts", Some(&actions));
    button.set_menu_model(Some(&menu));
    if let Some(popover) = button.popover() {
        popover.connect_map(|p| crate::menu::configure_menu_items(p.upcast_ref()));
    }
    button.set_sensitive(menu.n_items() > 1);
    (button, selected)
}

fn coordination(group: &adw::PreferencesGroup, draft: &Draft, desktop: &crate::window::Desktop) {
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
    let (machine_button, machine) = model_hosts(desktop);
    let tools = adw::ActionRow::builder().title("Models on").build();
    tools.add_suffix(&machine_button);
    let refresh = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Refresh available models")
        .valign(gtk::Align::Center)
        .build();
    tools.add_suffix(&refresh);
    group.add(&tools);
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
        let mut pickers = Vec::new();
        let entry_sizes = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        for &(label, member) in choices {
            let draft = draft.clone();
            let entry = field(&fields, label, member(&mut initial), move |s| {
                let mut d = draft.borrow_mut();
                let model = d.agent_models.entry(provider.into()).or_default();
                *member(model) = s.trim().to_owned();
                if model == &config::AgentModels::default() {
                    d.agent_models.remove(provider);
                }
            });
            entry.set_hexpand(false);
            entry.set_width_chars(23);
            entry_sizes.add_widget(&entry);
            let pick = gtk::MenuButton::builder()
                .icon_name("pan-down-symbolic")
                .valign(gtk::Align::Center)
                .tooltip_text("Choose a discovered model")
                .build();
            pick.update_property(&[gtk::accessible::Property::Label(&format!("Choose {label}"))]);
            let row = entry
                .ancestor(adw::ActionRow::static_type())
                .and_downcast::<adw::ActionRow>()
                .unwrap();
            row.add_suffix(&pick);
            pickers.push((entry, pick));
        }
        let generation = Rc::new(Cell::new(0_u64));
        let load = Rc::new(glib::clone!(
            #[weak]
            fields,
            #[weak]
            machine,
            move |force: bool| {
                if !fields.is_mapped() {
                    return;
                }
                let token = generation.get().wrapping_add(1);
                generation.set(token);
                let Some(id) = machine.selected_item().and_downcast::<gtk::StringObject>() else {
                    return;
                };
                let endpoint = id.string().to_string();
                for (_, pick) in &pickers {
                    pick.set_sensitive(false);
                }
                glib::spawn_future_local(glib::clone!(
                    #[strong]
                    generation,
                    #[strong]
                    pickers,
                    async move {
                        let result = gio::spawn_blocking(move || {
                            jam_client::endpoint::call(
                                &endpoint,
                                jam_core::Request::AgentModels {
                                    provider: provider.into(),
                                    refresh: force,
                                },
                            )
                        })
                        .await;
                        if generation.get() != token {
                            return;
                        }
                        let catalog = match result {
                            Ok(Ok(jam_core::Message::AgentModels(catalog))) => Some(catalog),
                            _ => None,
                        };
                        for (entry, pick) in pickers {
                            let menu = gio::Menu::new();
                            let actions = gio::SimpleActionGroup::new();
                            let select =
                                gio::SimpleAction::new("select", Some(glib::VariantTy::STRING));
                            select.connect_activate(glib::clone!(
                                #[weak]
                                entry,
                                move |_, value| {
                                    if let Some(id) = value.and_then(|v| v.str()) {
                                        entry.set_text(id);
                                    }
                                }
                            ));
                            actions.add_action(&select);
                            let append = |name: &str, id: &str| {
                                let item = gio::MenuItem::new(Some(name), None);
                                item.set_action_and_target_value(
                                    Some("model.select"),
                                    Some(&id.to_variant()),
                                );
                                menu.append_item(&item);
                            };
                            append("Jam default", "");
                            if let Some(c) = &catalog {
                                entry.set_placeholder_text(c.default_model.as_deref());
                                for m in &c.models {
                                    append(&m.name, &m.id);
                                }
                            } else {
                                entry.set_placeholder_text(None);
                            }
                            pick.insert_action_group("model", Some(&actions));
                            pick.set_menu_model(Some(&menu));
                            pick.set_sensitive(
                                catalog.as_ref().is_some_and(|c| !c.models.is_empty()),
                            );
                        }
                    }
                ));
            }
        ));
        fields.connect_map(glib::clone!(
            #[strong]
            load,
            move |_| load(false)
        ));
        machine.connect_selected_notify(glib::clone!(
            #[strong]
            load,
            move |_| load(false)
        ));
        refresh.connect_clicked(move |_| load(true));
        models.add_named(&fields, Some(title));
    }
    group.add(&models);
}

fn nav_button(name: &str, icon: &str) -> gtk::Button {
    let content = gtk::Box::new(Orientation::Horizontal, 10);
    let image = gtk::Image::from_icon_name(icon);
    image.set_pixel_size(16);
    content.append(&image);
    content.append(&gtk::Label::new(Some(name)));
    let button = gtk::Button::builder()
        .css_classes(["flat", "jam-settings-category"])
        .child(&content)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button
}

pub fn open(
    parent: &adw::ApplicationWindow,
    workspace: &str,
    desktop: &Rc<crate::window::Desktop>,
    saved: impl Fn(Config, crate::theme::Theme) + 'static,
) -> anyhow::Result<()> {
    let (cfg, revision) = config::load_versioned()?;
    let draft = Rc::new(RefCell::new(cfg));
    let theme = Rc::new(Cell::new(saved_theme()));
    let dialog = adw::Dialog::builder()
        .title("Settings")
        .content_width(760)
        .content_height(510)
        .build();
    let shell = adw::ToolbarView::new();
    let cancel = gtk::Button::with_label("Cancel");
    let save = gtk::Button::with_label("Save");
    save.add_css_class("suggested-action");
    let footer = gtk::Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .halign(gtk::Align::End)
        .margin_top(12)
        .margin_bottom(16)
        .margin_end(22)
        .build();
    footer.append(&cancel);
    footer.append(&save);
    let error = adw::Banner::new("");
    shell.add_top_bar(&error);
    let body = gtk::Box::new(Orientation::Horizontal, 0);
    let nav = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(2)
        .margin_start(8)
        .margin_end(8)
        .margin_top(16)
        .margin_bottom(8)
        .width_request(166)
        .build();
    body.append(&nav);
    body.append(&gtk::Separator::new(Orientation::Vertical));
    let pages = gtk::Stack::builder().hexpand(true).vexpand(true).build();
    let detail = gtk::Box::new(Orientation::Vertical, 0);
    detail.set_hexpand(true);
    detail.append(&pages);
    detail.append(&footer);
    body.append(&detail);
    shell.set_content(Some(&body));
    dialog.set_child(Some(&shell));
    for (name, icon) in [
        ("General", "preferences-system-symbolic"),
        ("Agents", "system-users-symbolic"),
        ("Coordination", "network-workgroup-symbolic"),
        ("Integrations", "application-x-addon-symbolic"),
        ("Appearance", "applications-graphics-symbolic"),
        ("Keyboard", "input-keyboard-symbolic"),
        ("Tasks and Agents", "checkbox-checked-symbolic"),
    ] {
        if name == "Tasks and Agents" {
            let spacer = gtk::Box::new(Orientation::Vertical, 0);
            spacer.set_vexpand(true);
            nav.append(&spacer);
        }
        let button = nav_button(name, icon);
        if name == "General" {
            button.add_css_class("selected");
        }
        pages.connect_visible_child_name_notify(glib::clone!(
            #[weak]
            button,
            move |pages| {
                if pages.visible_child_name().as_deref() == Some(name) {
                    button.add_css_class("selected");
                } else {
                    button.remove_css_class("selected");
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
                desktop.updates.settings(&group);
            }
            "Agents" => agents(&group, &draft),
            "Coordination" => coordination(&group, &draft, desktop),
            "Tasks and Agents" => crate::tasks::install(&group, workspace),
            "Integrations" => crate::preview_integrations::install(&group),
            "Appearance" => {
                segment(
                    &group,
                    "Theme",
                    &["Midnight", "Warm", "Night Owl", "Afterglow"],
                    theme.get().title(),
                    glib::clone!(
                        #[strong]
                        theme,
                        #[strong]
                        draft,
                        #[weak]
                        desktop,
                        move |s| {
                            theme.set(crate::theme::Theme::from_name(s));
                            desktop.preview_theme(Some((
                                theme.get(),
                                draft.borrow().appearance.clone(),
                            )));
                        }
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
                        #[strong]
                        theme,
                        #[weak]
                        desktop,
                        move |s| {
                            let scheme = s.to_ascii_lowercase();
                            draft.borrow_mut().appearance = scheme.clone();
                            desktop.preview_theme(Some((theme.get(), scheme)));
                        }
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
                    let entry = field(&group, title, &initial, move |s| {
                        draft.borrow_mut().bindings.insert(
                            key.into(),
                            s.split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                                .collect(),
                        );
                    });
                    entry.set_hexpand(false);
                    entry.set_width_chars(28);
                    gtk::prelude::EditableExt::set_alignment(&entry, 1.);
                }
            }
            _ => unreachable!(),
        }
    }
    let file = nav_button("Settings File", "text-x-generic-symbolic");
    let path = config::path();
    file.add_css_class("dim-label");
    file.connect_clicked(glib::clone!(
        #[weak]
        parent,
        #[weak]
        error,
        move |_| {
            let file = gio::File::for_path(&path);
            let done = glib::clone!(
                #[weak]
                error,
                move |result: Result<(), glib::Error>| {
                    if let Err(e) = result {
                        error.set_title(&e.to_string());
                        error.set_revealed(true);
                    }
                }
            );
            if path.is_file() {
                gtk::FileLauncher::new(Some(&file)).open_containing_folder(
                    Some(&parent),
                    gio::Cancellable::NONE,
                    done,
                );
            } else if let Some(dir) = file.parent() {
                gtk::FileLauncher::new(Some(&dir)).launch(
                    Some(&parent),
                    gio::Cancellable::NONE,
                    done,
                );
            }
        }
    ));
    nav.append(&file);
    pages.connect_visible_child_name_notify(glib::clone!(
        #[weak]
        cancel,
        #[weak]
        save,
        move |pages| {
            let tasks = pages.visible_child_name().as_deref() == Some("Tasks and Agents");
            cancel.set_label(if tasks { "Done" } else { "Cancel" });
            save.set_visible(!tasks);
        }
    ));
    pages.set_visible_child_name("General");
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    dialog.connect_closed(glib::clone!(
        #[weak]
        desktop,
        move |_| {
            desktop.preview_theme(None);
            desktop.restore_focus();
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
                if theme.get() != saved_theme() {
                    gio::File::for_path(theme_path()).replace_contents(
                        theme.get().key().as_bytes(),
                        None,
                        false,
                        gio::FileCreateFlags::PRIVATE,
                        None::<&gio::Cancellable>,
                    )?;
                }
                saved(normalized, theme.get());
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
