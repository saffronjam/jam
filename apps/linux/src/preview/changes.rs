//! Read-only checkout comparisons, independent of the selected terminal and drawer.
use super::*;

pub(crate) fn open(desktop: &Rc<Desktop>, workspace: &str, name: &str) {
    let title = format!("Changes in {name}");
    let split = gtk::Paned::new(Orientation::Horizontal);
    let sidebar = gtk::Box::new(Orientation::Vertical, 0);
    let header = || {
        let row = gtk::Box::new(Orientation::Horizontal, 6);
        row.add_css_class("jam-pane-header");
        row.add_css_class("jam-changes-header");
        row
    };
    let heading = header();
    let prefix = gtk::Label::new(Some("Changes in"));
    prefix.add_css_class("dim-label");
    heading.append(&prefix);
    let workspace_name = gtk::Label::builder()
        .label(name)
        .tooltip_text(name)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["jam-changes-workspace"])
        .build();
    heading.append(&workspace_name);
    sidebar.append(&heading);

    let detail = gtk::Box::new(Orientation::Vertical, 0);
    let toolbar = header();
    let path = gtk::Label::builder()
        .hexpand(true)
        .xalign(0.)
        .single_line_mode(true)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .css_classes(["jam-changes-path", "dim-label"])
        .build();
    let close = preview_close("Close changes");
    toolbar.append(&path);
    toolbar.append(&close);
    detail.append(&toolbar);
    let query = gtk::SearchEntry::builder()
        .placeholder_text("Filter files…")
        .margin_top(8)
        .margin_start(8)
        .margin_end(8)
        .margin_bottom(4)
        .build();
    query.update_property(&[gtk::accessible::Property::Label("Filter files")]);
    let files = gtk::StringList::new(&[]);
    let filter = gtk::StringFilter::new(Some(gtk::StringObject::this_expression("string")));
    filter.set_ignore_case(true);
    query.connect_search_changed(glib::clone!(
        #[strong]
        filter,
        move |entry| {
            filter.set_search(Some(&entry.text()));
        }
    ));
    let filtered = gtk::FilterListModel::new(Some(files.clone()), Some(filter));
    let selection = gtk::SingleSelection::new(Some(filtered));
    let list = gtk::ListView::new(Some(selection.clone()), Some(file_rows()));
    list.add_css_class("jam-changed-files");
    sidebar.append(&query);
    sidebar.append(
        &gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&list)
            .build(),
    );
    split.set_start_child(Some(&sidebar));
    split.set_position((desktop.view.width() / 4).clamp(170, 290));
    split.set_resize_start_child(false);
    split.set_shrink_start_child(false);
    let panel = gtk::Overlay::builder()
        .focusable(true)
        .hexpand(true)
        .vexpand(true)
        .build();
    panel.set_child(Some(&loading_spinner()));
    let surface = find::Surface::new(&panel, &panel);
    detail.append(&panel);
    split.set_end_child(Some(&detail));
    let dialog = adw::Dialog::builder()
        .title(&title)
        .css_classes(["jam-expanded-preview"])
        .content_width((desktop.view.width() * 9 / 10).max(400))
        .content_height((desktop.view.height() * 9 / 10).max(220))
        .child(&split)
        .focus_widget(&query)
        .build();
    close.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        surface,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, state| (surface.has_keyboard_focus() && surface.find_key(key, state))
            .into()
    ));
    dialog.add_controller(keys);
    let id = workspace.to_owned();
    let theme = desktop.current_theme();
    selection.connect_selected_item_notify(glib::clone!(
        #[weak]
        panel,
        #[weak]
        path,
        #[weak]
        surface,
        move |selection| {
            surface.find.close(&surface);
            surface.web.borrow_mut().clear();
            let Some(file) = selection
                .selected_item()
                .and_downcast::<gtk::StringObject>()
            else {
                path.set_text("");
                panel.set_child(Some(&gtk::Label::new(Some("No matching files"))));
                return;
            };
            let name = file.string().to_string();
            path.set_text(&name);
            let loading = loading_spinner();
            panel.set_child(Some(&loading));
            let workspace = id.clone();
            glib::spawn_future_local(glib::clone!(
                #[weak]
                panel,
                #[weak]
                surface,
                async move {
                    // A filter edit or rapid arrow navigation can replace this item mid-read.
                    let selected = name.clone();
                    let result = gio::spawn_blocking(move || read_pair(workspace, selected))
                        .await
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("Could not compare files.")));
                    if loading.parent().is_none() {
                        return;
                    }
                    match result.and_then(|(old, new)| {
                        crate::markdown::comparison(Path::new(&name), &old, &new, 0, theme)
                    }) {
                        Ok(document) => {
                            panel.set_child(Some(&document.view));
                            surface.web.borrow_mut().push(document);
                        }
                        Err(e) => panel.set_child(Some(&error_page(&e.to_string()))),
                    }
                }
            ));
        }
    ));
    // The dialog owns the search state, which only holds the comparison subtree.
    dialog.connect_closed(move |_| surface.find.close(&surface));
    dialog.present(Some(&desktop.view));
    let workspace = workspace.to_owned();
    glib::spawn_future_local(async move {
        let reply = gio::spawn_blocking(move || request(workspace, None)).await;
        match reply {
            Ok(Ok(Message::GitChanges(names))) if !names.is_empty() => {
                files.splice(0, 0, &names.iter().map(String::as_str).collect::<Vec<_>>());
                // A filter entered during the initial read may leave selection unchanged.
                if selection.selected_item().is_none() {
                    panel.set_child(Some(&gtk::Label::new(Some("No matching files"))));
                }
            }
            Ok(Ok(Message::GitChanges(_))) => {
                panel.set_child(Some(&gtk::Label::new(Some("No changes"))))
            }
            Ok(Err(e)) => panel.set_child(Some(&error_page(&e.to_string()))),
            _ => panel.set_child(Some(&error_page("Could not load changed files."))),
        }
    });
}

fn file_rows() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_bind(|_, object| {
        let row = object.downcast_ref::<gtk::ListItem>().unwrap();
        let file = row
            .item()
            .and_downcast::<gtk::StringObject>()
            .unwrap()
            .string();
        let text = gtk::Box::new(Orientation::Vertical, 1);
        let (directory, name) = file.rsplit_once('/').unwrap_or(("", &file));
        let label = |value: &str| {
            gtk::Label::builder()
                .label(value)
                .xalign(0.)
                .single_line_mode(true)
                .ellipsize(gtk::pango::EllipsizeMode::Middle)
                .build()
        };
        text.append(&label(name));
        if !directory.is_empty() {
            let folder = label(directory);
            folder.add_css_class("dim-label");
            folder.add_css_class("caption");
            text.append(&folder);
        }
        text.set_tooltip_text(Some(&file));
        row.set_child(Some(&text));
    });
    factory
}

fn request(workspace: String, path: Option<String>) -> Result<Message> {
    let host = endpoint::of(&workspace).to_owned();
    if path.is_none()
        && !matches!(endpoint::call(&host, Request::Capabilities)?, Message::Capabilities(c) if c.iter().any(|v| v == "git_changes"))
    {
        bail!("Update this machine’s Jam server to view workspace changes.");
    }
    endpoint::call(&host, Request::GitChanges { workspace, path })
}

fn read_pair(workspace: String, path: String) -> Result<(String, String)> {
    crate::preview_renderer::check(false).map_err(anyhow::Error::msg)?;
    let Message::GitComparison { original, working } = request(workspace, Some(path))? else {
        bail!("Could not load comparison.");
    };
    Ok((
        String::from_utf8(glib::base64_decode(&original))?,
        String::from_utf8(glib::base64_decode(&working))?,
    ))
}
