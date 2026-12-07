//! Jam's Wayland desktop client.
mod activity;
mod askpass;
mod chip;
mod clipboard;
mod coordinator;
mod creation;
mod find;
mod integrations;
mod machines;
mod markdown;
mod menu;
mod motion;
mod notifications;
mod palette;
mod pane_card;
mod pane_links;
mod pointer;
mod preview;
mod preview_integrations;
mod progress;
mod removal;
mod rename;
mod session;
mod settings;
mod sidebar;
mod source;
mod syntax;
mod tab_drag;
mod tabs;
mod tasks;
mod terminal;
mod theme;
mod tint;
mod updates;
mod usage;
mod usage_resets;
mod window;
mod workspace_drag;

use adw::prelude::*;
use anyhow::{Context, Result, bail};
use gtk::gio;
use std::path::PathBuf;

fn launch_directory() -> Result<Option<PathBuf>> {
    let mut args = std::env::args_os().skip(1);
    let path = match args.next() {
        None => std::env::current_dir()?,
        Some(flag) if flag == "--restore-session" && args.next().is_none() => return Ok(None),
        Some(flag) if flag == "--directory" => {
            PathBuf::from(args.next().context("--directory requires a path")?)
        }
        Some(_) => bail!("Usage: Jam [--directory PATH]"),
    };
    anyhow::ensure!(
        args.next().is_none() && path.is_dir(),
        "Expected a workspace directory"
    );
    Ok(Some(path.canonicalize()?))
}

fn install_style(_: &adw::Application) {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(include_str!("desktop.css"));
    if let Some(display) = gtk::gdk::Display::default() {
        if let Some(prefix) = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent()?.parent().map(std::path::Path::to_owned))
        {
            gtk::IconTheme::for_display(&display).add_search_path(prefix.join("share/icons"));
        }
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

fn main() -> Result<()> {
    if let Some(accepted) = askpass::handle()? {
        std::process::exit(if accepted { 0 } else { 1 });
    }
    let directory = launch_directory()?;
    let daemon = match std::env::var_os("JAM_DAEMON") {
        Some(path) => PathBuf::from(path),
        None => std::env::current_exe()?.with_file_name("jamd"),
    };
    let app = adw::Application::builder()
        .application_id("dev.saffronjam.Jam")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_startup(install_style);
    app.connect_activate(move |app| window::open(app, directory.clone(), daemon.clone()));
    app.run_with_args::<&str>(&[]);
    Ok(())
}
