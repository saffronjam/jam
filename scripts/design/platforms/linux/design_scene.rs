// Included only in the temporary build of the pinned desktop.
pub(crate) fn design_data() -> &'static serde_json::Value {
    static DATA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_slice(&std::fs::read(std::env::var("DESIGN_SCENE").unwrap()).unwrap())
            .unwrap()
    })
}

fn design_start(d: &Rc<Desktop>, window: &adw::ApplicationWindow) {
    let scene = design_data();
    window.set_default_size(
        scene["width"].as_i64().unwrap() as i32,
        scene["height"].as_i64().unwrap() as i32,
    );
    let settings = gtk::Settings::default().unwrap();
    settings.set_gtk_enable_animations(false);
    settings.set_gtk_cursor_blink(false);
    let desktop = d.clone();
    let window = window.clone();
    glib::idle_add_local_once(move || {
        let d = &desktop;
        let scene = design_data();
        let mode = scene["id"].as_str().unwrap();
        let state: State = serde_json::from_value(scene["layout"].clone()).unwrap();
        d.merge("", state);
        if !scene["remote_layout"].is_null() {
            d.merge(
                "build",
                serde_json::from_value(scene["remote_layout"].clone()).unwrap(),
            );
        }
        d.preview_theme(Some((
            crate::theme::Theme::from_name(scene["theme"].as_str().unwrap()),
            scene["scheme"].as_str().unwrap().into(),
        )));
        d.select(Selection::Workspace(
            scene["selected"].as_str().unwrap().into(),
        ));
        if !mode.starts_with("terminals.") && !mode.starts_with("workspaces.find") && !mode.starts_with("agents.stopped-") {
            // Demo transcripts follow the inset of the reference demo renderer.
            // Live VT search and native terminal references keep their actual cell inset.
            let css = gtk::CssProvider::new();
            css.load_from_string(".jam-pane-body { padding: 14px; }");
            gtk::style_context_add_provider_for_display(&gtk::prelude::WidgetExt::display(&window), &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
        if mode != "workspaces.empty" {
            let report = serde_json::from_value(scene["report"].clone()).unwrap();
            d.usage.configure(vec!["claude".into(), "codex".into()]);
            d.usage.update("", "Local", Some(vec![report]));
            if mode == "usage.stale" {
                d.usage.update("", "Local", None);
            }
        }
        // A drawer uses the measured terminal width when it opens. Wait until the
        // new terminal layout has had a frame before entering a catalog state.
        let desktop = d.clone();
        let host = window.clone();
        window.add_tick_callback(move |_, _| {
            if desktop.view.width() == 0 || desktop.view.content().is_some_and(|c| c.width() == 0) {
                return glib::ControlFlow::Continue;
            }
            design_actions(&desktop, &host);
            glib::ControlFlow::Break
        });
    });
}

fn design_actions(d: &Rc<Desktop>, window: &adw::ApplicationWindow) {
    let scene = design_data();
    let mode = scene["id"].as_str().unwrap();
    let pane = scene["first"].as_str().unwrap();
    let ws = scene["selected"].as_str().unwrap();
    let owner = d
        .layout
        .borrow()
        .workspaces
        .iter()
        .find(|w| w.id == ws)
        .cloned();
    for action in scene["actions"].as_array().unwrap() {
        let (op, arg) = action
            .as_str()
            .unwrap()
            .split_once(' ')
            .unwrap_or((action.as_str().unwrap(), ""));
        match op {
                "debug" => crate::ui_debug::open(&d.pages, || {}),
                "remote" if matches!(arg, "offline" | "connecting") => d.select_machine("build"),
                "remote" if arg == "add" => d.command("add_remote"),
                "remote" if arg == "edit" => crate::machines::editor(d, Some(&d.sidebar.remotes.borrow()["build"])),
                "inspect-machine" => d.sidebar.remotes.borrow()["build"].design_inspection(d),
                "server" => {
                    use crate::machines::management::Action;
                    let local = &d.sidebar.local;
                    match arg {
                        "inspect" => local.inspect(d),
                        "restart" => local.confirm(d, Action::Restart),
                        "update" => local.confirm(d, Action::Update),
                        "takeover" => local.confirm(d, Action::Takeover),
                        _ => panic!("Unknown server action {arg}"),
                    }
                }
                "confirm" => match arg {
                    "coordinator" => d.confirm_coordinator_close(owner.as_ref().unwrap(), scene["coord"].as_str().unwrap()),
                    "close" | "project" => d.command("close_workspace"),
                    "batch" => {
                        let targets = d.layout.borrow().workspaces.iter()
                            .filter(|w| w.id == ws || w.id == "worktree" || w.id == "build|docs")
                            .cloned().collect();
                        crate::removal::confirm_batch(d, crate::sidebar::Batch { targets }, false);
                    }
                    "delete" | "force" => crate::removal::delete(d, "worktree", arg == "force"),
                    _ => panic!("Unknown confirmation {arg}"),
                },
                "creation" => crate::creation::begin(d, "Atlas", Request::NewWorkspace { path: "/home/demo/Projects/atlas".into() }),
                "move-worktree" => {
                    let child = d.layout.borrow().workspaces.iter().find(|w| w.id == "worktree").unwrap().clone();
                    crate::creation::move_worktree(d, &child, vec![]);
                }
                "worktree" => d.command("new_worktree"),
                "open-worktree" => d.command("open_worktree"),
                "open-folder" => crate::creation::open_directory(d, "build".into()),
                "integrations" => d.command("agent_integrations"),
                "recovery" => crate::coordinator::recovery(d, "studio", Some("claude")),
                "coordinator" => d.select(Selection::Pane(scene["coord"].as_str().unwrap().into())),
                "find" => d.command("find"),
                "settings" => d.command("settings"),
                "palette" => gtk::prelude::WidgetExt::activate_action(window, "win.palette", None).unwrap(),
                "preview" => {
                    let file = match arg {
                        "markdown" | "raw" => "Guide.md", "html" => "index.html", "pdf" => "report.pdf",
                        "csv" => "latency.csv", "yaml" => "deployment.yaml",
                        "image" | "actual-size" => "signal.png",
                        "video" => "sample.mp4", "error" => "missing.swift", "unsupported" => "sample.bin",
                        _ => "settings.swift",
                    };
                    gtk::prelude::WidgetExt::activate_action(window, "win.preview-file",
                        Some(&(pane, file, 0u64, 0u64).to_variant())).unwrap();
                }
                "toast" => d.notifications.copied("Copied URL"),
                "warning" if arg == "settings" => d.error("Could not load settings: Appearance must be system, light, or dark"),
                "warning" => d.error("SSH setup check: ssh: connect to host build-server port 22:\nOperation timed out\nConnection closed."),
                "upgrade" => d.updates.design_show(d, arg),
                "git" => {
                    let mut summary: jam_core::worktree::GitSummary = serde_json::from_value(scene["replies"]["GitSummary"]["GitSummary"].clone()).unwrap();
                    d.sidebar.titles.borrow()[ws].set_summary(Some(&summary));
                    summary.review = None;
                    d.sidebar.titles.borrow()["worktree"].set_summary(Some(&summary));
                }
                // The driver operates these controls after layout, or supplies their data before launch.
                "layout" | "tabs" | "agents" | "stopped" | "progress" | "links" | "usage" | "tint"
                | "menu" | "submenu" | "popover" | "rename-link" | "rename-tab" | "rename-workspace"
                | "preview-find" | "preview-delimiter" | "preview-javascript" | "settings-notice" | "changes"
                | "filter-dialogs" | "scroll-panel" | "collapse-panel" | "hover"
                | "tab-drag" | "pane-drag" | "warning-details" | "reset-confirm" | "coordinator-available" | "ssh" => {}
                _ => panic!("Unhandled design action {op} {arg}"),
            }
    }
    std::fs::write("/tmp/scene-ready", mode).unwrap();
}
