use crate::{
    session::{Event, Session},
    terminal::TerminalPane,
};
use adw::prelude::*;
use gtk::{Orientation, glib};
use jam_core::{Node, Workspace};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, time::Duration};

pub fn open(app: &adw::Application, directory: PathBuf, daemon: PathBuf) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Jam")
        .default_width(960)
        .default_height(620)
        .build();
    let title = adw::WindowTitle::new("Jam", "");
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&title));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&view));
    window.set_content(Some(&toasts));
    let (session, events) = Session::open(directory, daemon);
    let panes = RefCell::new(HashMap::new());
    let window_ref = window.downgrade();
    glib::timeout_add_local(Duration::from_millis(20), move || {
        if window_ref.upgrade().is_none() {
            return glib::ControlFlow::Break;
        }
        for event in events.try_iter() {
            match event {
                Event::Error(error) => {
                    eprintln!("Jam: {error}");
                    toasts.add_toast(adw::Toast::new(&error));
                }
                Event::Layout(workspace, split) => {
                    title.set_title(&workspace.name);
                    if let Err(error) = show(
                        &view,
                        &session,
                        &workspace,
                        split.as_deref(),
                        &mut panes.borrow_mut(),
                    ) {
                        toasts.add_toast(adw::Toast::new(&error.to_string()));
                    }
                }
            }
        }
        glib::ControlFlow::Continue
    });
    window.present();
}

fn show(
    view: &adw::ToolbarView,
    session: &Session,
    workspace: &Workspace,
    split: Option<&str>,
    panes: &mut HashMap<String, TerminalPane>,
) -> anyhow::Result<()> {
    let active = split.or(workspace.active_pane.as_deref());
    let tab = workspace
        .tabs
        .iter()
        .find(|t| active.is_some_and(|p| t.root.contains(p)))
        .or_else(|| {
            workspace
                .tabs
                .iter()
                .find(|t| !matches!(t.root, Node::Empty))
        });
    let Some(tab) = tab else {
        view.set_content(Some(&gtk::Label::new(Some("No open terminal"))));
        panes.clear();
        return Ok(());
    };
    let mut ids = Vec::new();
    tab.root.ids(&mut ids);
    let target = if split.is_some() {
        ids.iter()
            .find(|p| !panes.contains_key(*p))
            .map(String::as_str)
    } else {
        active
    };
    let focus = target
        .or_else(|| ids.first().map(String::as_str))
        .map(str::to_owned);
    // Detach leaves through their owning GTK containers so existing mirrors and
    // input contexts survive reparenting into a new split.
    view.set_content(None::<&gtk::Widget>);
    for pane in panes.values() {
        if let Some(parent) = pane.parent().and_downcast::<gtk::Paned>() {
            if parent.start_child().as_ref() == Some(pane.upcast_ref()) {
                parent.set_start_child(None::<&gtk::Widget>);
            } else {
                parent.set_end_child(None::<&gtk::Widget>);
            }
        }
    }
    panes.retain(|id, _| ids.contains(id));
    let widget = build(&tab.root, session, panes)?;
    view.set_content(Some(&widget));
    if let Some(pane) = focus.as_ref().and_then(|id| panes.get(id)) {
        pane.grab_focus();
    }
    Ok(())
}

fn build(
    root: &Node,
    session: &Session,
    panes: &mut HashMap<String, TerminalPane>,
) -> anyhow::Result<gtk::Widget> {
    Ok(match root {
        Node::Empty => gtk::Box::new(Orientation::Horizontal, 0).upcast(),
        Node::Leaf(id) => {
            if !panes.contains_key(id) {
                panes.insert(id.clone(), TerminalPane::new(id, session.clone())?);
            }
            panes[id].clone().upcast()
        }
        Node::Split {
            vertical,
            ratio,
            a,
            b,
        } => {
            let orientation = if *vertical {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            };
            let split = gtk::Paned::new(orientation);
            split.set_start_child(Some(&build(a, session, panes)?));
            split.set_end_child(Some(&build(b, session, panes)?));
            let ratio = ratio.clamp(0.05, 0.95);
            split.add_tick_callback(move |w, _| {
                let extent = if orientation == Orientation::Vertical {
                    w.height()
                } else {
                    w.width()
                };
                if extent <= 1 {
                    return glib::ControlFlow::Continue;
                }
                w.set_position((extent as f32 * ratio).round() as i32);
                glib::ControlFlow::Break
            });
            split.upcast()
        }
    })
}
