//! Jam's Wayland desktop client.
mod clipboard;
mod creation;
mod find;
mod integrations;
mod machines;
mod menu;
mod palette;
mod pointer;
mod progress;
mod removal;
mod session;
mod settings;
mod sidebar;
mod tabs;
mod tasks;
mod terminal;
mod window;

use adw::prelude::*;
use anyhow::{Context, Result, bail};
use gtk::gio;
use std::path::PathBuf;

fn launch_directory() -> Result<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    let path = match args.next() {
        None => std::env::current_dir()?,
        Some(flag) if flag == "--directory" => {
            PathBuf::from(args.next().context("--directory requires a path")?)
        }
        Some(_) => bail!("Usage: Jam [--directory PATH]"),
    };
    anyhow::ensure!(
        args.next().is_none() && path.is_dir(),
        "Expected a workspace directory"
    );
    Ok(path.canonicalize()?)
}

fn main() -> Result<()> {
    let directory = launch_directory()?;
    let daemon = match std::env::var_os("JAM_DAEMON") {
        Some(path) => PathBuf::from(path),
        None => std::env::current_exe()?.with_file_name("jamd"),
    };
    let app = adw::Application::builder()
        .application_id("dev.saffronjam.Jam")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| window::open(app, directory.clone(), daemon.clone()));
    app.run_with_args::<&str>(&[]);
    Ok(())
}
