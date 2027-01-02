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
    ("find", "Find in Pane History"),
    ("find_next", "Find Next"),
    ("find_previous", "Find Previous"),
    ("palette", "Command Palette"),
    ("new_workspace", "New Workspace"),
    ("open_workspace", "Open Workspace"),
    ("new_tab", "New Tab"),
    ("split_right", "Split Right"),
    ("split_down", "Split Down"),
    ("new_worktree", "New Worktree"),
    ("open_worktree", "Open Worktree"),
    ("close_pane", "Close Pane"),
    ("close_workspace", "Close Workspace"),
    ("settings", "Settings"),
    ("agent_integrations", "Agent Integrations"),
];

fn shortcut_entry(
    group: &adw::PreferencesGroup,
    draft: &Draft,
    key: &'static str,
    title: &str,
) -> (gtk::Box, gtk::Entry) {
    let initial = crate::terminal::effective_bindings(&draft.borrow(), key);
    let edited = draft.clone();
    let row = gtk::Box::builder()
        .spacing(10)
        .css_classes(["jam-shortcut"])
        .build();
    let label = gtk::Label::builder()
        .label(title)
        .xalign(0.)
        .width_request(155)
        .build();
    row.append(&label);
    let entry = gtk::Entry::builder()
        .text(&initial)
        .placeholder_text("Unassigned")
        .valign(gtk::Align::Center)
        .hexpand(true)
        .width_chars(10)
        .css_classes(["monospace"])
        .build();
    entry.update_property(&[gtk::accessible::Property::Label(title)]);
    row.append(&entry);
    let item = adw::PreferencesRow::builder().child(&row).build();
    group.add(&item);
    let change = Rc::new(move |s: &str| {
        edited.borrow_mut().bindings.insert(
            key.into(),
            s.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        );
    });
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
    (row, entry)
}

fn keyboard(content: &gtk::Box, draft: &Draft, pages: &gtk::Stack) {
    let group = island(content, "Shortcuts");
    let recording = Rc::new(RefCell::new(None::<(gtk::Entry, gtk::Button)>));
    let stop = glib::clone!(
        #[strong]
        recording,
        move || {
            if let Some((_, button)) = recording.take() {
                button.set_label("Record");
            }
        }
    );
    let key_controller = gtk::EventControllerKey::new();
    key_controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    key_controller.connect_key_pressed(glib::clone!(
        #[strong]
        recording,
        #[strong]
        stop,
        move |_, key, _, mods| {
            let Some((entry, _)) = recording.borrow().clone() else {
                return glib::Propagation::Proceed;
            };
            if key == gtk::gdk::Key::Escape {
                stop();
            } else if mods
                .intersects(gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::ALT_MASK)
                && let Some(chord) = crate::terminal::shortcut_chord(key, mods)
                && key.to_unicode().is_some_and(|c| !c.is_control())
            {
                entry.set_text(&chord);
                stop();
            }
            glib::Propagation::Stop
        }
    ));
    pages.add_controller(key_controller);
    pages.connect_visible_child_name_notify(glib::clone!(
        #[strong]
        stop,
        move |_| stop()
    ));
    pages.connect_unmap(glib::clone!(
        #[strong]
        stop,
        move |_| stop()
    ));
    for &(key, title) in SHORTCUTS {
        let (row, entry) = shortcut_entry(&group, draft, key, title);
        let record = gtk::Button::with_label("Record");
        record.set_valign(gtk::Align::Center);
        record.connect_clicked(glib::clone!(
            #[strong]
            stop,
            #[strong]
            recording,
            #[weak]
            entry,
            move |b| {
                stop();
                b.grab_focus();
                b.set_label("Press keys…");
                recording.replace(Some((entry.clone(), b.clone())));
            }
        ));
        let reset = gtk::Button::with_label("Reset");
        reset.set_valign(gtk::Align::Center);
        reset.connect_clicked(glib::clone!(
            #[weak]
            entry,
            #[strong]
            stop,
            #[strong]
            draft,
            move |_| {
                stop();
                let defaults = Config::default();
                entry.set_text(&crate::terminal::effective_bindings(&defaults, key));
                draft.borrow_mut().bindings.insert(
                    key.into(),
                    defaults.bindings.get(key).cloned().unwrap_or_default(),
                );
            }
        ));
        // Keep both action columns aligned while the recorder is listening.
        record.add_css_class("jam-record");
        row.append(&record);
        row.append(&reset);
    }
}

fn theme_path() -> std::path::PathBuf {
    config::path().with_file_name("desktop-theme")
}

pub fn saved_theme() -> crate::theme::Theme {
    crate::theme::Theme::from_name(&std::fs::read_to_string(theme_path()).unwrap_or_default())
}

fn page(container: &gtk::Stack, name: &str) -> gtk::Box {
    let outer = gtk::Box::new(Orientation::Vertical, 0);
    let heading = gtk::Label::builder()
        .label(name)
        .xalign(0.)
        .margin_start(22)
        .margin_top(24)
        .margin_bottom(12)
        .css_classes(["title-4"])
        .build();
    outer.append(&heading);
    let body = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(9)
        .margin_start(22)
        .margin_end(22)
        .margin_bottom(20)
        .build();
    outer.append(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&body)
            .build(),
    );
    container.add_named(&outer, Some(name));
    body
}

fn island(body: &gtk::Box, title: &str) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title(title).build();
    body.append(&group);
    group
}

fn toggle(
    group: &adw::PreferencesGroup,
    title: &str,
    initial: bool,
    change: impl Fn(bool) + 'static,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(title).build();
    add_switch(&row, initial, change);
    group.add(&row);
    row
}

fn add_switch(row: &adw::ActionRow, initial: bool, change: impl Fn(bool) + 'static) {
    // Keep the label and padding inert. Only the switch should react to the pointer.
    row.add_css_class("jam-settings-toggle");
    row.set_activatable(false);
    row.set_selectable(false);
    let switch = gtk::Switch::builder()
        .active(initial)
        .valign(gtk::Align::Center)
        .build();
    switch.update_property(&[gtk::accessible::Property::Label(&row.title())]);
    switch.connect_active_notify(move |switch| change(switch.is_active()));
    row.add_suffix(&switch);
}

fn segment(
    group: &adw::PreferencesGroup,
    label: &str,
    names: &[&'static str],
    initial: &str,
    change: impl Fn(&str) + 'static,
) {
    let row = adw::ActionRow::new();
    row.add_css_class("jam-settings-picker");
    row.add_prefix(&segments(label, names, initial, change));
    group.add(&row);
}

fn segments(
    label: &str,
    names: &[&'static str],
    initial: &str,
    change: impl Fn(&str) + 'static,
) -> gtk::Box {
    let buttons = gtk::Box::new(Orientation::Horizontal, 0);
    buttons.add_css_class("jam-segments");
    buttons.set_homogeneous(true);
    buttons.update_property(&[gtk::accessible::Property::Label(label)]);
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
    buttons
}

fn general(
    body: &gtk::Box,
    draft: &Draft,
    install_updates: impl FnOnce(&adw::PreferencesGroup),
    save: &gtk::Button,
    conflict: &Rc<Cell<bool>>,
) {
    let updates = island(body, "Updates");
    updates.add_css_class("jam-settings-updates");
    let automatic = draft.borrow().automatic_check_updates;
    toggle(
        &updates,
        "Automatically check for updates",
        automatic,
        glib::clone!(
            #[strong]
            draft,
            move |on| draft.borrow_mut().automatic_check_updates = on
        ),
    );
    install_updates(&updates);
    let workspaces = island(body, "Workspaces");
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
    ];
    for &(title, flag) in flags {
        let initial = *flag(&mut draft.borrow_mut());
        toggle(
            &workspaces,
            title,
            initial,
            glib::clone!(
                #[strong]
                draft,
                move |on| *flag(&mut draft.borrow_mut()) = on
            ),
        );
    }
    let terminal = island(body, "Terminal");
    let copy = draft.borrow().copy_on_select;
    toggle(
        &terminal,
        "Copy text on selection",
        copy,
        glib::clone!(
            #[strong]
            draft,
            move |on| draft.borrow_mut().copy_on_select = on
        ),
    );
    let group = island(body, "Worktrees");
    let buffer = gtk::TextBuffer::builder().enable_undo(true).build();
    buffer.set_text(&draft.borrow().worktrees_directory);
    let entry = gtk::TextView::builder()
        .buffer(&buffer)
        .accepts_tab(false)
        .top_margin(7)
        .bottom_margin(7)
        .left_margin(8)
        .right_margin(8)
        .build();
    entry.update_property(&[gtk::accessible::Property::Label("Worktree path template")]);
    let input = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .child(&entry)
        .build();
    input.add_css_class("jam-template-input");
    // Match a single-line path field when pasting or committing composed text.
    buffer.connect_insert_text(|buffer, iter, value| {
        if let Some((line, _)) = value.split_once(['\n', '\r']) {
            buffer.stop_signal_emission_by_name("insert-text");
            if !line.is_empty() {
                buffer.insert(iter, line);
            }
        }
    });
    let editor = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .margin_start(12)
        .margin_end(12)
        .margin_top(10)
        .margin_bottom(10)
        .build();
    let surface = gtk::ListBox::new();
    surface.add_css_class("boxed-list");
    surface.set_selection_mode(gtk::SelectionMode::None);
    let row = gtk::ListBoxRow::builder()
        .activatable(false)
        .selectable(false)
        .child(&editor)
        .build();
    surface.append(&row);
    group.add(&surface);
    editor.append(
        &gtk::Label::builder()
            .label("Path template")
            .xalign(0.)
            .build(),
    );
    editor.append(&input);
    let insert = gtk::Box::new(Orientation::Horizontal, 6);
    insert.append(&gtk::Label::new(Some("Insert")));
    for name in ["repo", "worktree"] {
        let button = gtk::Button::with_label(&format!("{{{{{name}}}}}"));
        button.set_focus_on_click(false);
        button.connect_clicked(glib::clone!(
            #[weak]
            entry,
            move |_| {
                entry.grab_focus();
                let buffer = entry.buffer();
                buffer.begin_user_action();
                buffer.delete_selection(true, true);
                let mut cursor = buffer.iter_at_mark(&buffer.get_insert());
                let start = cursor.offset();
                // Wrap the name inside this edit group so consecutive button
                // presses remain independent entries in GTK's undo history.
                buffer.insert(&mut cursor, name);
                buffer.insert(&mut buffer.iter_at_offset(start), "{{");
                cursor = buffer.iter_at_offset(start + 2 + name.len() as i32);
                buffer.insert(&mut cursor, "}}");
                buffer.place_cursor(&cursor);
                buffer.end_user_action();
                entry.scroll_mark_onscreen(&buffer.get_insert());
            }
        ));
        insert.append(&button);
    }
    editor.append(&insert);
    let preview = gtk::Label::builder().xalign(0.).wrap(true).build();
    preview.add_css_class("caption");
    editor.append(&preview);
    let change = glib::clone!(
        #[strong]
        draft,
        #[weak]
        preview,
        #[weak]
        save,
        #[strong]
        conflict,
        move |buffer: &gtk::TextBuffer| {
            let (start, end) = buffer.bounds();
            let template = buffer.text(&start, &end, false);
            draft.borrow_mut().worktrees_directory = template.as_str().into();
            let path = jam_core::worktree_template::render(
                &template,
                "jam",
                "feature/login",
                &glib::home_dir(),
            );
            save.set_sensitive(path.is_ok() && !conflict.get());
            match path {
                Ok(p) => {
                    preview.remove_css_class("error");
                    preview.set_text(&p.to_string_lossy());
                }
                Err(err) => {
                    preview.add_css_class("error");
                    preview.set_text(&err.to_string());
                }
            }
        }
    );
    change(&buffer);
    buffer.connect_changed(change);
}

fn agents(group: &adw::PreferencesGroup, draft: &Draft, sample: Option<bool>) {
    for (id, title) in [("claude", "Claude"), ("codex", "Codex")] {
        let draft = draft.clone();
        let initial = draft.borrow().enabled_agents.iter().any(|p| p == id);
        let row = adw::ActionRow::builder().title(title).build();
        if let Some(brand) = crate::activity::brand(id) {
            let icon = gtk::Image::from_gicon(&brand);
            icon.set_pixel_size(16);
            row.add_prefix(&icon);
        }
        let detected = sample.unwrap_or_else(|| {
            glib::find_program_in_path(id).is_some()
                || glib::find_program_in_path(glib::home_dir().join(".local/bin").join(id))
                    .is_some()
        });
        let status = gtk::Label::new(Some(if detected {
            "Detected"
        } else {
            "Not found on this machine"
        }));
        status.set_wrap(true);
        status.set_xalign(1.);
        status.add_css_class("dim-label");
        status.add_css_class("caption");
        row.add_suffix(&status);
        add_switch(&row, initial, move |on| {
            let mut draft = draft.borrow_mut();
            draft.enabled_agents.retain(|p| p != id);
            if on {
                draft.enabled_agents.push(id.into());
            }
        });
        group.add(&row);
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
    button.set_visible(menu.n_items() > 1);
    (button, selected)
}

pub(super) fn stepper(min: i32, max: i32) -> gtk::SpinButton {
    let spin = gtk::SpinButton::with_range(min.into(), max.into(), 1.);
    spin.add_css_class("jam-limit");
    spin.set_alignment(1.);
    // Keep GtkSpinButton's editing, auto-repeat, keyboard and accessibility behavior.
    for child in std::iter::successors(spin.first_child(), |c| c.next_sibling()) {
        if let Ok(button) = child.downcast::<gtk::Button>() {
            let up = button.has_css_class("up");
            button.set_valign(if up {
                gtk::Align::Start
            } else {
                gtk::Align::End
            });
            button.set_icon_name(if up {
                "go-up-symbolic"
            } else {
                "go-down-symbolic"
            });
        }
    }
    spin
}

fn team(body: &gtk::Box, draft: &Draft) {
    let group = &island(body, "Team");
    let row = adw::ActionRow::builder().title("Maximum workers").build();
    row.add_css_class("jam-settings-toggle");
    let spin = stepper(1, 64);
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
    let note = gtk::Label::builder()
        .label("Shared by a workspace and its worktree coordinators. Lowering the limit leaves existing workers running.")
        .css_classes(["dim-label", "caption"])
        .wrap(true)
        .xalign(0.)
        .margin_bottom(15)
        .build();
    body.append(&note);
}

fn model_fields(
    draft: &Draft,
    provider: &'static str,
) -> (adw::PreferencesGroup, Vec<(gtk::Entry, gtk::MenuButton)>) {
    let fields = adw::PreferencesGroup::builder().title("Models").build();
    type ModelField = fn(&mut config::AgentModels) -> &mut String;
    let choices: &[(&str, ModelField)] = &[
        ("Coordinator", |m| &mut m.coordinator),
        ("Worker", |m| &mut m.worker),
        ("Reviewer", |m| &mut m.reviewer),
        ("Complex work", |m| &mut m.complex_work),
    ];
    let mut initial = draft
        .borrow()
        .agent_models
        .get(provider)
        .cloned()
        .unwrap_or_default();
    let mut pickers = Vec::new();
    let titles = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    for &(label, member) in choices {
        let line = gtk::Box::new(Orientation::Horizontal, 12);
        line.add_css_class("jam-model-row");
        let title = gtk::Label::builder()
            .label(label)
            .xalign(0.)
            .width_request(105)
            .build();
        titles.add_widget(&title);
        line.append(&title);
        let entry = gtk::Entry::builder()
            .text(member(&mut initial).as_str())
            .placeholder_text("Provider default")
            .valign(gtk::Align::Center)
            .hexpand(true)
            .width_chars(10)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label(&format!("{label} model"))]);
        let draft = draft.clone();
        entry.connect_changed(move |entry| {
            let mut d = draft.borrow_mut();
            let model = d.agent_models.entry(provider.into()).or_default();
            *member(model) = entry.text().trim().to_owned();
            if model == &config::AgentModels::default() {
                d.agent_models.remove(provider);
            }
        });
        line.append(&entry);
        let pick = gtk::MenuButton::builder()
            .icon_name("pan-down-symbolic")
            .valign(gtk::Align::Center)
            .tooltip_text("Choose a discovered model")
            .build();
        pick.update_property(&[gtk::accessible::Property::Label(&format!(
            "Choose {label} model"
        ))]);
        line.append(&pick);
        fields.add(
            &adw::PreferencesRow::builder()
                .activatable(false)
                .selectable(false)
                .child(&line)
                .build(),
        );
        pickers.push((entry, pick));
    }
    (fields, pickers)
}

fn model_tools(
    body: &gtk::Box,
    models: &gtk::Stack,
    host: Option<&gtk::MenuButton>,
) -> gtk::Button {
    let tools = gtk::Box::new(Orientation::Horizontal, 8);
    tools.add_css_class("jam-model-tools");

    tools.append(&segments(
        "Models",
        &["Claude", "Codex"],
        "Claude",
        glib::clone!(
            #[strong]
            models,
            move |name| models.set_visible_child_name(name)
        ),
    ));
    let spacer = gtk::Box::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    tools.append(&spacer);
    if let Some(host) = host {
        if host.is_visible() {
            tools.append(&gtk::Label::new(Some("Models on")));
        }
        tools.append(host);
    }
    let refresh = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Refresh available models")
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .build();
    tools.append(&refresh);
    body.append(&tools);
    body.append(models);
    refresh
}

fn coordination(body: &gtk::Box, draft: &Draft, desktop: &crate::window::Desktop) {
    team(body, draft);
    let models = gtk::Stack::new();
    let (machine_button, machine) = model_hosts(desktop);
    let refresh = model_tools(body, &models, Some(&machine_button));
    for (provider, title) in [("claude", "Claude"), ("codex", "Codex")] {
        let (fields, pickers) = model_fields(draft, provider);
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
                                entry.set_placeholder_text(Some(
                                    c.default_model.as_deref().unwrap_or("Provider default"),
                                ));
                                for m in &c.models {
                                    append(&m.name, &m.id);
                                }
                            } else {
                                entry.set_placeholder_text(Some("Provider default"));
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

async fn reveal_settings_file(
    path: &std::path::Path,
    context: gtk::gdk::AppLaunchContext,
) -> anyhow::Result<()> {
    use anyhow::Context;
    let file = gio::File::for_path(path);
    if !path.try_exists()? {
        let directory = path
            .parent()
            .context("Settings file has no parent folder")?;
        std::fs::create_dir_all(directory)?;
        let folder = gio::File::for_path(directory);
        gio::AppInfo::launch_default_for_uri_future(&folder.uri(), Some(&context)).await?;
        return Ok(());
    }

    // Ask the desktop file manager to select the file. Some portal backends
    // acknowledge OpenDirectory even when their own ShowItems call times out.
    if let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await {
        let manager = gio::AppInfo::default_for_type("inode/directory", false);
        let token = manager
            .as_ref()
            .and_then(|app| context.startup_notify_id(Some(app), std::slice::from_ref(&file)));
        let arguments = (vec![file.uri().to_string()], token.as_deref().unwrap_or("")).to_variant();
        let shown = bus
            .call_future(
                Some("org.freedesktop.FileManager1"),
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1",
                "ShowItems",
                Some(&arguments),
                None,
                gio::DBusCallFlags::NONE,
                3000,
            )
            .await;
        if shown.is_ok() {
            return Ok(());
        }
        if let Some(token) = token {
            context.launch_failed(&token);
        }
    }
    let editor = gio::AppInfo::default_for_type("text/plain", false)
        .context("The file manager is unavailable and no text editor is registered")?;
    editor
        .launch_uris_future(&[&file.uri()], Some(&context))
        .await?;
    Ok(())
}

const CONFLICT_MESSAGE: &str = "Settings changed elsewhere. Reopen Settings before saving.";
const SAVE_DENIED: &str = "Could not save settings. Permission denied.";

fn save_error(error: &anyhow::Error) -> String {
    if error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
    {
        SAVE_DENIED.into()
    } else {
        format!("Could not save settings. {error}")
    }
}

#[derive(Clone)]
struct FooterNotice {
    view: gtk::Revealer,
    text: gtk::Label,
    icon: gtk::Image,
}

impl FooterNotice {
    fn new() -> Self {
        let line = gtk::Box::builder()
            .spacing(7)
            .accessible_role(gtk::AccessibleRole::Alert)
            .build();
        let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
        icon.set_pixel_size(15);
        line.append(&icon);
        let text = gtk::Label::builder()
            .xalign(0.)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .max_width_chars(40)
            .lines(3)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        line.append(&text);
        let view = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(180)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .css_classes(["jam-settings-notice"])
            .child(&line)
            .build();
        Self { view, text, icon }
    }

    fn show(&self, message: &str) {
        self.text.set_label(message);
        self.text.set_tooltip_text(Some(message));
        self.view.set_reveal_child(true);
    }

    fn conflict(&self) {
        self.view.add_css_class("conflict");
        self.show(CONFLICT_MESSAGE);
    }
}

struct Editor {
    shell: adw::ToolbarView,
    nav: gtk::Box,
    pages: gtk::Stack,
    cancel: gtk::Button,
    save: gtk::Button,
    conflict: Rc<Cell<bool>>,
    notice: FooterNotice,
}

fn editor(
    mut fill: impl FnMut(&'static str, gtk::Box, &gtk::Button, &Rc<Cell<bool>>, &gtk::Stack),
) -> Editor {
    let shell = adw::ToolbarView::new();
    let cancel = gtk::Button::with_label("Cancel");
    let save = gtk::Button::with_label("Save");
    save.add_css_class("suggested-action");
    save.add_css_class("jam-selection-action");
    let notice = FooterNotice::new();
    let footer = gtk::Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(22)
        .margin_end(22)
        .build();
    footer.add_css_class("jam-dialog-actions");
    footer.append(&notice.view);
    cancel.set_valign(gtk::Align::End);
    save.set_valign(gtk::Align::End);
    footer.append(&cancel);
    footer.append(&save);
    let body = gtk::Box::new(Orientation::Horizontal, 0);
    let nav = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(2)
        .margin_start(8)
        .margin_end(8)
        .margin_top(8)
        .margin_bottom(8)
        .css_classes(["jam-settings-nav"])
        .width_request(164)
        .build();
    body.append(&nav);

    let pages = gtk::Stack::builder().hexpand(true).vexpand(true).build();
    let detail = gtk::Box::new(Orientation::Vertical, 0);
    detail.set_hexpand(true);
    detail.append(&pages);
    detail.append(&footer);
    body.append(&detail);
    shell.set_content(Some(&body));

    let conflict = Rc::new(Cell::new(false));
    for (name, icon) in [
        ("General", "preferences-system-symbolic"),
        ("Agents", "system-users-symbolic"),
        ("Coordination", "network-workgroup-symbolic"),
        ("Integrations", "application-x-addon-symbolic"),
        ("Appearance", "applications-graphics-symbolic"),
        ("Keyboard", "input-keyboard-symbolic"),
    ] {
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
        let content = page(&pages, name);
        fill(name, content, &save, &conflict, &pages);
    }
    let spacer = gtk::Box::new(Orientation::Vertical, 0);
    spacer.set_vexpand(true);
    nav.append(&spacer);
    pages.set_visible_child_name("General");
    Editor {
        shell,
        nav,
        pages,
        cancel,
        save,
        conflict,
        notice,
    }
}

pub(super) const EDITOR_WIDTH: i32 = 860;
pub(super) const EDITOR_HEIGHT: i32 = 720;

pub fn open(
    parent: &adw::ApplicationWindow,
    desktop: &Rc<crate::window::Desktop>,
    saved: impl Fn(Config, crate::theme::Theme) + 'static,
) -> anyhow::Result<()> {
    let (cfg, revision) = config::load_versioned()?;
    let draft = Rc::new(RefCell::new(cfg.clone()));
    let debug = Rc::new(Cell::new(false));
    let theme = Rc::new(Cell::new(saved_theme()));
    let dialog = adw::Dialog::builder()
        .css_classes(["jam-settings"])
        .title("Settings")
        .content_width(EDITOR_WIDTH)
        .content_height(EDITOR_HEIGHT)
        .build();
    let Editor {
        shell,
        cancel,
        save,
        nav,
        notice,
        conflict,
        ..
    } = editor(|name, content, save, conflict, pages| match name {
        "General" => {
            general(
                &content,
                &draft,
                |g| desktop.updates.settings(g, &dialog),
                save,
                conflict,
            );
            let developer = island(&content, "Developer");
            toggle(&developer, "UI debug mode", false, glib::clone!(
                    #[strong] debug,
                    move |on| debug.set(on)
                )).set_subtitle("Save to open an isolated preview with sample worktrees. Choose Exit UI Debug to return.");
        }
        "Agents" => agents(&island(&content, "Enabled integrations"), &draft, None),
        "Coordination" => coordination(&content, &draft, desktop),
        "Integrations" => {
            let javascript =
                crate::preview_integrations::install(&island(&content, "File previews"));
            javascript.set_active(draft.borrow().html_preview_javascript);
            javascript.connect_active_notify(glib::clone!(
                #[strong]
                draft,
                move |switch| draft.borrow_mut().html_preview_javascript = switch.is_active()
            ));
        }
        "Appearance" => {
            let group = island(&content, "Theme");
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
                        desktop
                            .preview_theme(Some((theme.get(), draft.borrow().appearance.clone())));
                    }
                ),
            );
            let group = island(&content, "Color scheme");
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
        "Keyboard" => keyboard(&content, &draft, pages),
        _ => unreachable!(),
    });
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&shell));
    dialog.set_child(Some(&overlay));
    desktop.theme_layers.replace(
        parent
            .content()
            .and_downcast::<gtk::Overlay>()
            .iter()
            .chain([&overlay])
            .map(crate::motion::SnapshotFade::new)
            .collect(),
    );
    let file = nav_button("Settings File", "text-x-generic-symbolic");
    let path = config::path();
    let opening_file = Rc::new(Cell::new(false));
    file.connect_clicked(glib::clone!(
        #[strong]
        notice,
        #[strong]
        conflict,
        move |button| {
            if opening_file.replace(true) {
                return;
            }
            let context = gtk::prelude::WidgetExt::display(button).app_launch_context();
            glib::spawn_future_local(glib::clone!(
                #[strong]
                notice,
                #[strong]
                conflict,
                #[strong]
                opening_file,
                #[strong]
                path,
                async move {
                    if let Err(e) = reveal_settings_file(&path, context).await
                        && !conflict.get()
                    {
                        notice.show(&format!("Could not open {}. {e}", path.display()));
                    }
                    opening_file.set(false);
                }
            ));
        }
    ));
    nav.append(&file);
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    let launch_preview = Rc::new(Cell::new(false));
    dialog.connect_closed(glib::clone!(
        #[weak]
        desktop,
        #[strong]
        launch_preview,
        move |_| {
            desktop.preview_theme(None);
            desktop.theme_layers.borrow_mut().clear();
            if launch_preview.get() {
                crate::ui_debug::open(
                    &desktop.pages,
                    glib::clone!(
                        #[weak]
                        desktop,
                        move || desktop.restore_focus()
                    ),
                );
            } else {
                desktop.restore_focus();
            }
        }
    ));
    let expected = revision.clone();
    save.connect_clicked(glib::clone!(
        #[strong]
        notice,
        #[weak]
        dialog,
        move |_| {
            let commit = || -> anyhow::Result<()> {
                // Entering the preview alone must not rewrite the user's settings.
                if debug.get() && *draft.borrow() == cfg && theme.get() == saved_theme() {
                    return Ok(());
                }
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
                    launch_preview.set(debug.get());
                    dialog.close();
                }
                Err(e) => notice.show(&save_error(&e)),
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
            #[strong]
            notice,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                if config::revision_at(&config::path()).ok().as_ref() != Some(&revision) {
                    conflict.set(true);
                    notice.conflict();
                    save.set_sensitive(false);
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            }
        ),
    );
    // Closing the dialog releases the timer's weak reference to Save.
    let _ = check;
    dialog.present(Some(parent));
    Ok(())
}

#[gtk::test]
fn settings_rows_do_not_activate_their_switches() {
    adw::init().unwrap();
    let group = adw::PreferencesGroup::new();
    let enabled = Rc::new(Cell::new(true));
    let setting = enabled.clone();
    let row = toggle(&group, "Copy text on selection", true, move |on| {
        setting.set(on)
    });
    assert!(!row.is_activatable());
    assert!(!row.is_selectable());
    assert!(row.activatable_widget().is_none());
    adw::prelude::ActionRowExt::activate(&row);
    assert!(enabled.get());
}

#[test]
fn shortcut_display_tracks_dispatch_and_respects_conflicts() {
    use crate::terminal::{bound_action, effective_bindings};
    let mut config = Config::default();
    assert_eq!(effective_bindings(&config, "find_previous"), "ctrl+alt+g");
    assert_eq!(
        bound_action(&config, "ctrl+shift+g").as_deref(),
        Some("open_worktree")
    );
    let keys = ["ctrl+g", "ctrl+alt+g"];
    config
        .bindings
        .insert("find_next".into(), keys.map(String::from).to_vec());
    assert_eq!(effective_bindings(&config, "find_next"), keys.join(", "));
    assert_eq!(effective_bindings(&config, "find_previous"), "");
    for chord in keys {
        assert_eq!(bound_action(&config, chord).as_deref(), Some("find_next"));
    }
}

#[gtk::test]
fn shortcuts_keep_their_own_assignments_and_explicit_unbindings() {
    adw::init().unwrap();
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../../e2e/shortcut-states.json")).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("config.toml");
    for case in cases {
        let mut config = Config::default();
        for clear in [false, true] {
            let group = adw::PreferencesGroup::new();
            let draft = Rc::new(RefCell::new(config));
            for item in case["commands"].as_array().unwrap() {
                let (key, title) = SHORTCUTS
                    .iter()
                    .copied()
                    .find(|(_, title)| item["title"] == *title)
                    .unwrap();
                assert_eq!(key, item["key"]);
                let (_, entry) = shortcut_entry(&group, &draft, key, title);
                let chord = item["chord"].as_str().unwrap();
                if clear {
                    assert_eq!(entry.text(), chord);
                }
                entry.set_text(if clear { "" } else { chord });
            }
            draft.borrow().validate().unwrap();
            std::fs::write(&file, config::encode(&draft.borrow()).unwrap()).unwrap();
            config = config::decode(&std::fs::read_to_string(&file).unwrap()).unwrap();
            for item in case["commands"].as_array().unwrap() {
                let key = item["key"].as_str().unwrap();
                let expected = if clear {
                    vec![]
                } else {
                    vec![item["chord"].as_str().unwrap()]
                };
                assert_eq!(config.bindings[key], expected);
                assert_eq!(
                    crate::terminal::effective_bindings(&config, key),
                    expected.join(", ")
                );
            }
        }
        println!("Passed {}", case["id"].as_str().unwrap());
    }
}

/// Reuse the editor chrome and pure controls with a disposable draft. No file
/// watcher, model discovery, OS integration, theme persistence or config writer.
pub(super) fn preview(
    selection: Rc<Cell<&'static str>>,
    state: &'static str,
    stage: &'static str,
    action: impl Fn(&str) + 'static,
) -> adw::ToolbarView {
    let draft = Rc::new(RefCell::new(Config::default()));
    if state == "Invalid template" {
        draft.borrow_mut().worktrees_directory = "{{invalid}}".into();
    }
    if state == "No agents" {
        draft.borrow_mut().enabled_agents.clear();
    }
    let action = Rc::new(action);
    let Editor {
        shell,
        pages,
        cancel,
        save,
        notice,
        nav,
        conflict,
    } = editor(|name, content, save, conflict, pages| {
        pages.connect_visible_child_name_notify(glib::clone!(
            #[strong]
            selection,
            move |pages| {
                if pages.visible_child_name().as_deref() == Some(name) {
                    selection.set(name);
                }
            }
        ));
        match name {
            "General" => {
                general(
                    &content,
                    &draft,
                    |updates| {
                        let row = crate::updates::version_row(updates);
                        if matches!(stage, "Available" | "Required") {
                            row.set_release(Some("9.0.0"));
                            row.upgrade.connect_clicked(glib::clone!(
                                #[strong]
                                action,
                                move |_| action("Upgrade")
                            ));
                            return;
                        }
                        let button = row.check;
                        let inline = row.feedback;
                        match stage {
                            "Checking" => {
                                button.set_sensitive(false);
                                inline.set_visible_child_name("checking");
                            }
                            "Up to date" => inline.set_visible_child_name("current"),
                            _ => {}
                        }
                        button.connect_clicked(glib::clone!(
                            #[weak]
                            inline,
                            move |button| {
                                button.set_sensitive(false);
                                inline.set_visible_child_name("checking");
                                glib::timeout_add_local_once(
                                    Duration::from_millis(650),
                                    glib::clone!(
                                        #[weak]
                                        button,
                                        #[weak]
                                        inline,
                                        move || {
                                            button.set_sensitive(true);
                                            inline.set_visible_child_name("current");
                                        }
                                    ),
                                );
                            }
                        ));
                        if stage == "Interrupted" {
                            let button = gtk::Button::with_label("Recover Interrupted Upgrade…");
                            button.connect_clicked(glib::clone!(
                                #[strong]
                                action,
                                move |_| action("Recover")
                            ));
                            updates.add(&button);
                        }
                    },
                    save,
                    conflict,
                );
                toggle(
                    &island(&content, "Developer"),
                    "UI debug mode",
                    true,
                    |_| {},
                )
                .set_sensitive(false);
            }
            "Agents" => agents(
                &island(&content, "Enabled integrations"),
                &draft,
                Some(state != "No agents"),
            ),
            "Coordination" => {
                team(&content, &draft);
                let models = gtk::Stack::new();
                model_tools(&content, &models, None).set_sensitive(false);
                for (provider, title) in [("claude", "Claude"), ("codex", "Codex")] {
                    let (group, _) = model_fields(&draft, provider);
                    match state {
                        "Models loading" => group.set_description(Some("Loading models…")),
                        "Models failed" => {
                            group.set_description(Some("Could not load models on Build server."))
                        }
                        _ => {}
                    }
                    models.add_named(&group, Some(title));
                }
            }
            "Integrations" => {
                let group = island(&content, "File previews");
                crate::preview_integrations::sample(&group);
                let agents = gtk::Button::with_label("Agent Integrations…");
                agents.connect_clicked(glib::clone!(
                    #[strong]
                    action,
                    move |_| action("Integrations")
                ));
                content.append(&agents);
            }
            "Appearance" => {
                segment(
                    &island(&content, "Theme"),
                    "Theme",
                    &["Midnight", "Warm", "Night Owl", "Afterglow"],
                    "Midnight",
                    |_| {},
                );
                segment(
                    &island(&content, "Color scheme"),
                    "Color scheme",
                    &["System", "Light", "Dark"],
                    "System",
                    |_| {},
                );
            }
            "Keyboard" => keyboard(&content, &draft, pages),
            _ => unreachable!(),
        }
    });
    let file = nav_button("Settings File", "text-x-generic-symbolic");
    file.set_sensitive(false);
    nav.append(&file);
    shell.add_css_class("jam-settings");
    shell.set_vexpand(true);
    pages.set_visible_child_name(selection.get());
    match state {
        "Conflict" => {
            conflict.set(true);
            notice.conflict();
        }
        "Save error" => notice.show(SAVE_DENIED),
        "Loading" | "Saving" => {
            notice.icon.set_visible(false);
            notice.show(&format!("{state} settings…"));
        }
        _ => {}
    }
    pages.set_sensitive(!matches!(state, "Loading" | "Saving"));
    if matches!(state, "Conflict" | "Loading" | "Saving") {
        save.set_sensitive(false);
    }
    for b in [&save, &cancel] {
        b.connect_clicked(glib::clone!(
            #[strong]
            action,
            move |_| action("Close")
        ));
    }
    shell
}
