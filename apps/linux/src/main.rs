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
mod markdown_image;
mod menu;
mod motion;
mod movie_stream;
mod notifications;
mod palette;
mod pane_card;
mod pane_links;
mod placement;
mod pointer;
mod preview;
mod preview_image;
mod preview_integrations;
mod preview_renderer;
mod progress;
mod removal;
mod rename;
mod session;
mod settings;
mod sheet;
mod sidebar;
mod source;
mod syntax;
mod tab_drag;
mod tabs;
mod terminal;
mod theme;
mod tint;
mod ui_debug;
mod updates;
mod usage;
mod usage_resets;
mod window;
mod workspace_drag;

use adw::prelude::*;
use anyhow::{Context, Result, bail};
use gtk::gio;
use std::path::PathBuf;

fn bundled_prefix() -> Option<PathBuf> {
    let prefix = PathBuf::from(std::env::var_os("APPDIR")?).join("usr");
    std::env::current_exe()
        .ok()?
        .starts_with(prefix.join("bin"))
        .then_some(prefix)
}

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

fn debug(message: std::fmt::Arguments<'_>) {
    if std::env::var("G_MESSAGES_DEBUG").is_ok_and(|domains| {
        domains
            .split_ascii_whitespace()
            .any(|d| matches!(d, "all" | "Jam"))
    }) {
        jam_log::write(jam_log::Level::Debug, module_path!(), message);
    }
}

fn main() -> std::process::ExitCode {
    jam_log::finish(module_path!(), run())
}

fn run() -> Result<()> {
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--check-preview-renderer"))
    {
        return preview_renderer::run_probe();
    }
    if let Some(accepted) = askpass::handle()? {
        std::process::exit(if accepted { 0 } else { 1 });
    }
    let directory = launch_directory()?;
    // The packaged WebKit resolves its release helpers relative to this prefix.
    if let Some(prefix) = bundled_prefix() {
        std::env::set_current_dir(prefix)?;
    }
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
