use crate::{progress::Progress, window::Desktop};
use adw::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{Orientation, gdk, glib};
use jam_core::{Pane, PaneDestination, PanePlacement, Request};
use std::{path::Path, rc::Rc};

#[derive(Clone, glib::Boxed)]
#[boxed_type(name = "JamDraggedPane")]
struct DraggedPane(String);

mod imp {
    use super::*;
    use std::cell::OnceCell;

    #[derive(Default)]
    pub struct CardFrame {
        pub(super) controls: OnceCell<(gtk::Button, gtk::Button, gtk::Box)>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for CardFrame {
        const NAME: &'static str = "JamPaneCard";
        type Type = super::CardFrame;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for CardFrame {
        fn dispose(&self) {
            if let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }
    impl WidgetImpl for CardFrame {
        fn measure(&self, _: Orientation, _: i32) -> (i32, i32, i32, i32) {
            // A saved split tree can be smaller than its controls or terminal.
            (0, 32, -1, -1)
        }
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some((right, down, progress)) = self.controls.get() {
                right.set_sensitive(width >= 364 && height >= 120);
                down.set_sensitive(width >= 180 && height >= 244);
                progress.set_child_visible(width >= 360);
            }
            if let Some(child) = self.obj().first_child() {
                child.allocate(width, height, baseline, None);
            }
        }
    }
}
glib::wrapper! {
    pub struct CardFrame(ObjectSubclass<imp::CardFrame>)
        @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

pub struct PaneCard {
    pub view: CardFrame,
    title: gtk::Label,
    directory: gtk::Label,
    activity: gtk::Label,
    progress: Progress,
    split_right: gtk::Button,
    split_down: gtk::Button,
    close: gtk::Button,
}

impl PaneCard {
    pub fn new(desktop: &Rc<Desktop>, pane: &Pane, content: &gtk::Widget) -> Self {
        let view: CardFrame = glib::Object::new();
        view.set_overflow(gtk::Overflow::Hidden);
        view.set_margin_top(1);
        view.set_margin_bottom(1);
        view.set_margin_start(1);
        view.set_margin_end(1);
        view.add_css_class("jam-pane");
        let column = gtk::Box::new(Orientation::Vertical, 0);
        let header = gtk::Box::new(Orientation::Horizontal, 4);
        header.add_css_class("jam-pane-header");
        let handle = gtk::Box::new(Orientation::Horizontal, 8);
        handle.set_hexpand(true);
        handle.set_margin_start(12);
        let activity = gtk::Label::new(Some("●"));
        handle.append(&activity);
        let title = gtk::Label::builder()
            .xalign(0.)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        let directory = gtk::Label::builder()
            .xalign(0.)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        directory.add_css_class("dim-label");
        handle.append(&title);
        handle.append(&directory);
        header.append(&handle);
        let progress = Progress::new();
        header.append(&progress.view);
        let split_right = header_button(&header, "Split right", "view-dual-symbolic");
        let split_down = header_button(&header, "Split down", "view-dual-symbolic");
        split_down.add_css_class("jam-split-down");
        let close = header_button(&header, "Close terminal", "window-close-symbolic");
        close.set_margin_end(12);
        for (button, action) in [
            (&split_right, "split_right"),
            (&split_down, "split_down"),
            (&close, "close_pane"),
        ] {
            let id = pane.id.clone();
            button.connect_clicked(glib::clone!(
                #[weak]
                desktop,
                move |_| desktop.pane_action(&id, action)
            ));
        }
        view.imp()
            .controls
            .set((
                split_right.clone(),
                split_down.clone(),
                progress.view.clone(),
            ))
            .unwrap();
        column.append(&header);
        let body = gtk::Box::new(Orientation::Vertical, 0);
        body.add_css_class("jam-pane-body");
        body.set_vexpand(true);
        content.set_vexpand(true);
        content.set_margin_start(2);
        content.set_margin_end(2);
        content.set_margin_top(2);
        content.set_margin_bottom(2);
        body.append(content);
        column.append(&body);
        column.set_parent(&view);
        let click = gtk::GestureClick::new();
        let id = pane.id.clone();
        click.connect_pressed(glib::clone!(
            #[weak]
            desktop,
            move |_, _, _, _| desktop.focus_card(&id)
        ));
        handle.add_controller(click);
        if pane.agent_role.as_deref() != Some("coordinator") {
            install_drag(&handle, &view, &pane.id, desktop);
        }
        let card = Self {
            view,
            title,
            directory,
            activity,
            progress,
            split_right,
            split_down,
            close,
        };
        card.update(desktop, pane);
        card
    }

    pub fn update(&self, desktop: &Rc<Desktop>, pane: &Pane) {
        let coordinator = pane.agent_role.as_deref() == Some("coordinator");
        let name = match pane.agent_provider.as_deref() {
            Some(provider) => {
                let provider = match provider {
                    "codex" => "Codex",
                    "claude" => "Claude",
                    other => other,
                };
                match pane.agent_role.as_deref() {
                    Some("coordinator") => format!("{provider} · Coordinator"),
                    Some("reviewer") => format!("{provider} · Reviewer"),
                    _ => provider.into(),
                }
            }
            None => pane.title.clone(),
        };
        self.title.set_label(&name);
        self.directory.set_label(
            Path::new(&pane.cwd)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&pane.cwd),
        );
        self.directory.set_tooltip_text(Some(&pane.cwd));
        self.activity
            .set_visible(pane.agent_provider.is_some() || pane.agent_role.is_some());
        self.activity.set_tooltip_text(Some(&pane.status));
        self.activity.set_css_classes(&[match pane.status.as_str() {
            "running" | "working" => "success",
            "waiting" | "blocked" => "warning",
            "recovery_failed" => "error",
            _ => "dim-label",
        }]);
        self.split_right.set_visible(!coordinator);
        self.split_down.set_visible(!coordinator);
        self.close.set_tooltip_text(Some(if coordinator {
            "Close Coordinator"
        } else {
            "Close terminal"
        }));
        self.progress.set(&pane.progress, Rc::downgrade(desktop));
    }
}

fn header_button(header: &gtk::Box, label: &str, icon: &str) -> gtk::Button {
    let b = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .focus_on_click(false)
        .build();
    b.add_css_class("flat");
    header.append(&b);
    b
}

fn install_drag(handle: &gtk::Box, target: &CardFrame, id: &str, desktop: &Rc<Desktop>) {
    let source = gtk::DragSource::builder()
        .actions(gdk::DragAction::MOVE)
        .build();
    source.set_content(Some(&gdk::ContentProvider::for_value(
        &DraggedPane(id.into()).to_value(),
    )));
    handle.add_controller(source);
    let drop = gtk::DropTarget::new(DraggedPane::static_type(), gdk::DragAction::MOVE);
    let id = id.to_owned();
    drop.connect_drop(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        target,
        #[upgrade_or]
        false,
        move |_, v, x, y| {
            let Ok(DraggedPane(source)) = v.get() else {
                return false;
            };
            if source == id || jam_client::endpoint::of(&source) != jam_client::endpoint::of(&id) {
                return false;
            }
            let x = x / f64::from(target.width().max(1));
            let y = y / f64::from(target.height().max(1));
            let Some((_, placement)) = [
                (x, PanePlacement::Left),
                (1. - x, PanePlacement::Right),
                (y, PanePlacement::Above),
                (1. - y, PanePlacement::Below),
            ]
            .into_iter()
            .min_by(|a, b| a.0.total_cmp(&b.0)) else {
                return false;
            };
            desktop.request(Request::MovePane {
                pane: source,
                destination: PaneDestination::Pane {
                    pane: id.clone(),
                    placement,
                },
            });
            true
        }
    ));
    target.add_controller(drop);
}
