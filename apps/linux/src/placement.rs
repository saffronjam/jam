use crate::updates::{read_preference, save_preference};
use adw::prelude::*;
use gtk::{gdk, glib};
use serde_json::{Value, json};

const PREFERENCE: &str = "desktop-window.json";

#[derive(Debug, PartialEq)]
struct Placement {
    size: (i32, i32),
    maximized: bool,
    fullscreen: bool,
    monitor: Option<String>,
}

impl Placement {
    fn parse(input: &str) -> Option<Self> {
        let data: Value = serde_json::from_str(input).ok()?;
        let dimension = |key: &str| i32::try_from(data[key].as_i64()?).ok().filter(|v| *v > 0);
        Some(Self {
            size: (dimension("width")?, dimension("height")?),
            maximized: data["maximized"].as_bool()?,
            fullscreen: data["fullscreen"].as_bool()?,
            monitor: data["monitor"].as_str().map(str::to_owned),
        })
    }

    fn encode(&self) -> String {
        json!({
            "width": self.size.0,
            "height": self.size.1,
            "maximized": self.maximized,
            "fullscreen": self.fullscreen,
            "monitor": self.monitor,
        })
        .to_string()
    }

    fn fit(&self, width: i32, height: i32) -> (i32, i32) {
        (
            self.size.0.clamp(800, width.max(800)),
            self.size.1.clamp(520, height.max(520)),
        )
    }
}

/// Wayland lets a client request a particular display for fullscreen only.
/// GTK tracks the unmaximized dimensions separately in the default size.
pub(super) fn restore(window: &adw::ApplicationWindow) {
    let display = gtk::prelude::WidgetExt::display(window);
    let monitors = display.monitors();
    let saved = Placement::parse(&read_preference(PREFERENCE));
    let preferred = saved.as_ref().and_then(|p| p.monitor.clone());
    let find = |name: &str| {
        monitors
            .iter::<gdk::Monitor>()
            .flatten()
            .find(|monitor| monitor.connector().as_deref() == Some(name))
    };
    let matching = preferred.as_deref().and_then(find);
    if let Some(saved) = saved {
        if let Some(monitor) = matching
            .clone()
            .or_else(|| monitors.item(0).and_downcast::<gdk::Monitor>())
        {
            let area = monitor.geometry();
            let (width, height) = saved.fit(area.width(), area.height());
            window.set_default_size(width, height);
        }
        if saved.maximized {
            window.maximize();
        }
        if saved.fullscreen {
            if let Some(monitor) = matching {
                window.fullscreen_on_monitor(&monitor);
            } else {
                window.fullscreen();
            }
        }
    }

    window.connect_close_request(move |window| {
        let current = window
            .surface()
            .and_then(|surface| display.monitor_at_surface(&surface))
            .and_then(|monitor| monitor.connector())
            .map(|name| name.to_string());
        let missing = preferred.as_deref().is_some_and(|name| {
            !monitors
                .iter::<gdk::Monitor>()
                .flatten()
                .any(|m| m.connector().as_deref() == Some(name))
        });
        let saved = Placement {
            size: window.default_size(),
            maximized: window.is_maximized(),
            fullscreen: window.is_fullscreen(),
            monitor: if missing { preferred.clone() } else { current },
        };
        if let Err(error) = save_preference(PREFERENCE, &saved.encode()) {
            glib::g_warning!("Jam", "Could not save window placement: {error}");
        }
        glib::Propagation::Proceed
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_round_trip_and_display_changes() {
        let saved = Placement {
            size: (1440, 900),
            monitor: Some("DP-2".into()),
            maximized: true,
            fullscreen: true,
        };
        assert_eq!(Placement::parse(&saved.encode()), Some(saved));
        let saved = Placement {
            size: (100, 1600),
            maximized: false,
            fullscreen: false,
            monitor: None,
        };
        assert_eq!(saved.fit(1280, 720), (800, 720));
        assert_eq!(Placement::parse(&saved.encode()), Some(saved));
        assert_eq!(Placement::parse("{}"), None);
        assert_eq!(Placement::parse("corrupted"), None);
    }
}
