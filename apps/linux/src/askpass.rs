//! OpenSSH launches the installed executable for each user-initiated prompt.
use adw::prelude::*;
use anyhow::{Context, Result};
use gtk::{gio, glib};
use std::{cell::RefCell, rc::Rc};

pub fn handle() -> Result<Option<bool>> {
    let mut args = std::env::args_os();
    let executable = args.next().unwrap_or_default();
    if std::env::var_os("SSH_ASKPASS_REQUIRE").as_deref() != Some(std::ffi::OsStr::new("force"))
        || std::env::var_os("SSH_ASKPASS").as_deref() != Some(executable.as_os_str())
    {
        return Ok(None);
    }
    let prompt = args
        .next()
        .context("Missing SSH prompt")?
        .to_string_lossy()
        .into_owned();
    anyhow::ensure!(args.next().is_none(), "Unexpected SSH prompt arguments");
    let confirm = std::env::var_os("SSH_ASKPASS_PROMPT").as_deref()
        == Some(std::ffi::OsStr::new("confirm"))
        || prompt.contains("yes/no");
    let app = adw::Application::builder()
        .application_id("dev.saffronjam.Jam.Askpass")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_startup(crate::install_style);
    let answer = Rc::new(RefCell::new(None));
    app.connect_activate(glib::clone!(
        #[strong]
        answer,
        move |app| {
            let window = adw::ApplicationWindow::builder()
                .application(app)
                .title("SSH Authentication")
                .modal(true)
                .default_width(480)
                .resizable(false)
                .build();
            if let Ok(config) = jam_core::config::load() {
                crate::theme::set_appearance(&config.appearance);
            }
            window.add_css_class("jam-desktop");
            let provider = gtk::CssProvider::new();
            gtk::style_context_add_provider_for_display(
                &gtk::prelude::WidgetExt::display(&window),
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            crate::settings::saved_theme().apply(&window, &provider);
            let view = adw::ToolbarView::new();
            let header = adw::HeaderBar::new();
            let title = gtk::Label::builder()
                .label(if confirm {
                    "Verify SSH host"
                } else {
                    "SSH Authentication"
                })
                .css_classes(["title-3"])
                .build();
            header.set_title_widget(Some(&title));
            view.add_top_bar(&header);
            let body = gtk::Box::new(gtk::Orientation::Vertical, 16);
            body.set_margin_top(16);
            body.set_margin_bottom(18);
            body.set_margin_start(20);
            body.set_margin_end(20);
            let question = gtk::Label::builder()
                .label(&prompt)
                .css_classes(["monospace"])
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .wrap(true)
                .selectable(true)
                .xalign(0.)
                .build();
            body.append(&question);
            let password = gtk::PasswordEntry::builder()
                .activates_default(true)
                .build();
            if !confirm {
                password
                    .update_property(&[gtk::accessible::Property::Label("Password or passphrase")]);
                password.set_placeholder_text(Some("Password or passphrase"));
                body.append(&password);
            }
            let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            actions.add_css_class("jam-dialog-actions");
            actions.set_halign(gtk::Align::End);
            let cancel = gtk::Button::with_label("Cancel");
            let accept = gtk::Button::with_label(if confirm { "Trust Host" } else { "Continue" });
            if confirm {
                cancel.add_css_class("suggested-action");
            } else {
                accept.add_css_class("suggested-action");
            }
            cancel.connect_clicked(glib::clone!(
                #[weak]
                window,
                move |_| window.close()
            ));
            accept.connect_clicked(glib::clone!(
                #[strong]
                answer,
                #[weak]
                window,
                #[strong]
                password,
                move |_| {
                    answer.replace(Some(if confirm {
                        "yes".into()
                    } else {
                        password.text().to_string()
                    }));
                    password.set_text("");
                    window.close();
                }
            ));
            window.set_default_widget(Some(if confirm { &cancel } else { &accept }));
            let keys = gtk::EventControllerKey::new();
            keys.connect_key_pressed(glib::clone!(
                #[weak]
                window,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, _| {
                    if key == gtk::gdk::Key::Escape {
                        window.close();
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                }
            ));
            window.add_controller(keys);
            actions.append(&cancel);
            actions.append(&accept);
            body.append(&actions);
            view.set_content(Some(&body));
            window.set_content(Some(&view));
            gtk::prelude::GtkWindowExt::set_focus(
                &window,
                Some(if confirm {
                    cancel.upcast_ref::<gtk::Widget>()
                } else {
                    password.upcast_ref()
                }),
            );
            window.present();
            if confirm {
                cancel.grab_focus();
            } else {
                password.grab_focus();
            }
        }
    ));
    app.run_with_args::<&str>(&[]);
    if let Some(secret) = answer.take() {
        // stdout is OpenSSH's private reply pipe.
        println!("{secret}");
        Ok(Some(true))
    } else {
        Ok(Some(false))
    }
}
