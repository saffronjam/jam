use gtk::{gio, glib, prelude::*};
use jam_core::{Pane, State, Tab};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Stopped,
    Unknown,
    Idle,
    Done,
    Working,
    Blocked,
    Error,
}

impl Status {
    pub fn pane(p: &Pane) -> Option<Self> {
        if p.agent_provider.is_none() && p.agent_role.is_none() {
            return None;
        }
        Some(if p.exited {
            Self::Stopped
        } else {
            match p.status.as_str() {
                "error" => Self::Error,
                "blocked" => Self::Blocked,
                "working" => Self::Working,
                "done" => Self::Done,
                "idle" => Self::Idle,
                "stopped" => Self::Stopped,
                _ => Self::Unknown,
            }
        })
    }

    pub fn tab(tab: &Tab, state: &State) -> Option<Self> {
        state
            .panes
            .iter()
            .filter(|p| tab.root.contains(&p.id))
            .filter_map(Self::pane)
            .max()
    }

    fn label(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::Blocked => "Needs attention",
            Self::Working => "Working",
            Self::Done => "Done",
            Self::Stopped => "Stopped",
            Self::Idle | Self::Unknown => "No pending activity",
        }
    }
}

pub fn icon_stack(size: i32) -> gtk::Stack {
    gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(140)
        .width_request(size)
        .height_request(size)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Img)
        .build()
}

pub fn indicator() -> gtk::Stack {
    let view = icon_stack(10);
    for name in ["quiet", "done", "blocked", "error"] {
        let dot = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .css_classes(["jam-status-dot", name])
            .build();
        view.add_named(&dot, Some(name));
    }
    let spin = gtk::Spinner::builder()
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .css_classes(["jam-working"])
        .build();
    view.add_named(&spin, Some("working"));
    view.add_named(
        &gtk::Box::new(gtk::Orientation::Horizontal, 0),
        Some("offline"),
    );
    update(&view, Some(Status::Unknown));
    view
}

// A shell has no status dot. Slide its space and the following gap together
// so the provider mark doesn't jump when an agent starts or exits.
pub fn inline_indicator(gap: i32) -> gtk::Revealer {
    let dot = indicator();
    dot.set_margin_end(gap);
    gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideRight)
        .transition_duration(200)
        .child(&dot)
        .build()
}

pub fn update_inline(slot: &gtk::Revealer, status: Option<Status>) {
    let dot = slot.child().and_downcast::<gtk::Stack>().unwrap();
    // Keep the dot allocated for the slide even when its activity ends.
    update_live(&dot, status, status.is_some());
    slot.set_reveal_child(status.is_some());
}

pub fn update(view: &gtk::Stack, status: Option<Status>) {
    update_live(view, status, true);
}

pub fn update_live(view: &gtk::Stack, status: Option<Status>, live: bool) {
    let spinner = view
        .child_by_name("working")
        .and_downcast::<gtk::Spinner>()
        .unwrap();
    spinner.set_spinning(live && status == Some(Status::Working));
    if !live || status.is_none() {
        view.set_tooltip_text(None);
        view.reset_property(gtk::AccessibleProperty::Label);
        view.set_visible_child_name("offline");
    }
    view.update_state(&[gtk::accessible::State::Hidden(!live || status.is_none())]);
    if !live {
        return;
    }
    view.set_visible(status.is_some());
    if let Some(status) = status {
        view.update_property(&[gtk::accessible::Property::Label(status.label())]);
        view.set_tooltip_text(Some(status.label()));
        view.set_visible_child_name(match status {
            Status::Error => "error",
            Status::Blocked => "blocked",
            Status::Done => "done",
            Status::Working => "working",
            _ => "quiet",
        });
    }
}

/// Keep activity aggregate, but identify only the focused pane. A shell in a
/// split must not inherit its neighbour's brand.
pub fn tab_provider<'a>(tab: &Tab, state: &'a State, focus: Option<&str>) -> Option<&'a str> {
    let pane = match &tab.root {
        jam_core::Node::Leaf(id) => id.as_str(),
        _ => focus.filter(|id| tab.root.contains(id))?,
    };
    state
        .panes
        .iter()
        .find(|p| p.id == pane)?
        .agent_provider
        .as_deref()
}

// Keep each mark on its own page so GTK can crossfade the old and new
// images without changing the icon slot or restarting on every state update.
pub fn symbol(size: i32, fallback: &str) -> gtk::Stack {
    let view = icon_stack(size);
    let image = gtk::Image::from_icon_name(fallback);
    image.set_pixel_size(size);
    view.add_named(&image, Some("fallback"));
    view
}

pub fn set_symbol(view: &gtk::Stack, provider: Option<&str>, selected: bool) -> bool {
    let name = provider.unwrap_or_default();
    let Some(icon) = brand_icon(name, selected) else {
        if view.visible_child_name().as_deref() != Some("fallback") {
            view.set_visible_child_name("fallback");
            view.set_tooltip_text(None);
        }
        return false;
    };
    let image = view
        .child_by_name(name)
        .and_downcast::<gtk::Image>()
        .unwrap_or_else(|| {
            let image = gtk::Image::new();
            image.set_pixel_size(view.width_request());
            view.add_named(&image, Some(name));
            image
        });
    if !image
        .gicon()
        .is_some_and(|existing| existing.equal(Some(&icon)))
    {
        image.set_from_gicon(&icon);
    }
    if view.visible_child().as_ref() != Some(image.upcast_ref()) {
        view.set_visible_child(&image);
        view.set_tooltip_text(Some(if name == "claude" { "Claude" } else { "Codex" }));
    }
    true
}

pub fn brand(provider: &str) -> Option<gio::BytesIcon> {
    brand_icon(provider, false)
}

fn brand_icon(provider: &str, selected: bool) -> Option<gio::BytesIcon> {
    let svg = match provider {
        "claude" => include_str!("../../../assets/agent-icons/claude.svg"),
        "codex" => include_str!("../../../assets/agent-icons/openai.svg"),
        _ => return None,
    };
    let color = if selected || adw::StyleManager::default().is_dark() {
        "#eeeef0"
    } else {
        "#252528"
    };
    thread_local! {
        static MARKS: [std::cell::OnceCell<gio::BytesIcon>; 4] = Default::default();
    }
    let index = usize::from(provider == "claude") * 2 + usize::from(color == "#eeeef0");
    Some(MARKS.with(|marks| {
        marks[index]
            .get_or_init(|| {
                gio::BytesIcon::new(&glib::Bytes::from_owned(
                    svg.replace("currentColor", color).into_bytes(),
                ))
            })
            .clone()
    }))
}

#[gtk::test]
fn provider_changes_crossfade_in_the_same_slot() {
    adw::init().unwrap();
    let view = symbol(14, "jam-branch-symbolic");
    let branch = view.visible_child().unwrap();
    let window = gtk::Window::builder().child(&view).build();
    window.present();
    let context = glib::MainContext::default();
    let settle = || context.block_on(glib::timeout_future(std::time::Duration::from_millis(220)));
    settle();
    let size = (view.width(), view.height());
    for provider in [Some("codex"), Some("claude"), None] {
        set_symbol(&view, provider, false);
        assert_eq!(
            view.is_transition_running(),
            view.settings().is_gtk_enable_animations()
        );
        settle();
        assert_eq!((view.width(), view.height()), size);
        set_symbol(&view, provider, false);
        assert!(!view.is_transition_running());
    }
    assert_eq!(view.visible_child(), Some(branch));
    window.destroy();
}

#[gtk::test]
fn unavailable_activity_stops_and_recovers_in_place() {
    let view = indicator();
    let spinner = view
        .child_by_name("working")
        .and_downcast::<gtk::Spinner>()
        .unwrap();
    update_live(&view, Some(Status::Working), true);
    assert!(spinner.is_spinning());
    update_live(&view, Some(Status::Working), false);
    assert!(!spinner.is_spinning());
    assert_eq!(view.visible_child_name().as_deref(), Some("offline"));
    assert!(view.tooltip_text().is_none());
    assert!(view.is_visible());
    update_live(&view, Some(Status::Done), true);
    assert_eq!(view.visible_child_name().as_deref(), Some("done"));
    assert_eq!(view.tooltip_text().as_deref(), Some("Done"));
}
