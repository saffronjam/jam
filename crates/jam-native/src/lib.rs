mod source;
use anyhow::Context;
use jam_client::Terminal as View;
use jam_core::file_preview::source::layout;
use jam_core::*;
use jam_render::Renderer;
use std::ffi::{CStr, CString, c_char, c_void};

fn json_result(f: impl FnOnce() -> anyhow::Result<serde_json::Value>) -> *mut c_char {
    let v = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    let v = match v {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            let mut result = serde_json::json!({"error":format!("{e:#}")});
            if let Some(timeout) = e.downcast_ref::<jam_core::RequestTimeout>() {
                result["request_timeout"] = serde_json::json!(timeout);
            }
            if e.downcast_ref::<jam_core::server_control::OwnershipConflict>()
                .is_some()
            {
                result["server_action_required"] =
                    serde_json::json!({"endpoint":"", "kind":"takeover"});
            }
            if let Some(required) = e.downcast_ref::<jam_core::release_version::UpgradeRequired>() {
                result["upgrade_required"] =
                    serde_json::json!({"current": required.current, "minimum": required.minimum});
            }
            result
        }
        Err(_) => serde_json::json!({"error":"native operation panicked"}),
    };
    CString::new(v.to_string()).unwrap().into_raw()
}
/// # Safety
/// request is a NUL-terminated JSON request. Run lifecycle work on a worker queue.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_server(request: *const c_char) -> *mut c_char {
    json_result(|| {
        let request: serde_json::Value = serde_json::from_str(&unsafe { string(request) })?;
        remote::interactive(request["askpass"].as_str().map(str::to_owned), || {
            server_control::manage(&request)
        })
    })
}
/// # Safety
/// request must be a NUL-terminated JSON object. Configuration work belongs on a worker queue.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_agent_integrations(request: *const c_char) -> *mut c_char {
    json_result(|| {
        let request: serde_json::Value = serde_json::from_str(&unsafe { string(request) })?;
        let action: agents::Action = serde_json::from_value(request["action"].clone())?;
        let selected: Vec<agents::Agent> = request
            .get("agents")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        let dry_run = request["dry_run"].as_bool().unwrap_or(false);
        Ok(serde_json::to_value(agents::manage(
            action,
            &selected,
            &agents::Locations::environment()?,
            dry_run,
        )?)?)
    })
}
unsafe fn string(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}
/// # Safety
/// The message must be a NUL-terminated UTF-8 string. Release the result with jam_free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_log_record(message: *const c_char, warning: bool) -> *mut c_char {
    let level = if warning {
        jam_log::Level::Warn
    } else {
        jam_log::Level::Info
    };
    let line = jam_log::record(level, "jam-macos", unsafe { string(message) });
    CString::new(line).unwrap().into_raw()
}

/// # Safety
/// p must be null or a string returned by Jam, freed exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_free(p: *mut c_char) {
    if !p.is_null() {
        drop(unsafe { CString::from_raw(p) });
    }
}
/// # Safety
/// Both arguments must be NUL-terminated UTF-8 strings for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_configured_usage_reset(
    provider: *const c_char,
    request: *const c_char,
) -> *mut c_char {
    json_result(|| {
        let provider =
            serde_json::from_value(serde_json::Value::String(unsafe { string(provider) }))?;
        let request = serde_json::from_str(&unsafe { string(request) })?;
        Ok(serde_json::to_value(usage::configured_reset(
            provider, request,
        )?)?)
    })
}
/// # Safety
/// p must be null or point to a NUL-terminated UTF-8 request for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_request(p: *const c_char) -> *mut c_char {
    unsafe { jam_request_endpoint(std::ptr::null(), p) }
}
/// # Safety
/// Strings must be null or NUL-terminated UTF-8 for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_request_endpoint(
    endpoint: *const c_char,
    p: *const c_char,
) -> *mut c_char {
    json_result(|| {
        let mut value: serde_json::Value = serde_json::from_str(&unsafe { string(p) })?;
        let focus_key = value
            .get("FocusPane")
            .and_then(|v| v["pane"].as_str())
            .map(str::to_owned);
        let endpoint = jam_core::remote::request_endpoint(&value)
            .unwrap_or_else(|| unsafe { string(endpoint) });
        let path = if endpoint.is_empty() {
            socket()
        } else {
            jam_core::remote::local_socket(&endpoint)?
        };
        if !endpoint.is_empty() {
            jam_core::remote::scope(&mut value, &endpoint, false)?;
        }
        let revision = value
            .as_object_mut()
            .and_then(|v| v.remove("_revision"))
            .and_then(|v| v.as_u64());
        let mut req: Request = serde_json::from_value(value)?;
        if let Some(revision) = revision
            && matches!(
                req,
                Request::MovePane { .. }
                    | Request::MoveTab { .. }
                    | Request::Ratio { .. }
                    | Request::ReorderWorkspaces { .. }
            )
        {
            req = Request::Guarded {
                revision,
                request: Box::new(req),
            };
        }
        let reply = if matches!(
            req,
            Request::Key { .. }
                | Request::Send { .. }
                | Request::Paste { .. }
                | Request::Submit { .. }
                | Request::Mouse { .. }
        ) {
            jam_core::input::send(&path, req)?
        } else {
            call_at(&path, req)?
        };
        if let Message::HostInfo {
            ref incarnation, ..
        } = reply
        {
            input::observe_server(&path, incarnation);
        }
        if !endpoint.is_empty()
            && let Message::State(state) = &reply
        {
            jam_core::remote::previews::retain(&endpoint, state);
        }
        let mut response = serde_json::to_value(reply)?;
        if let Some(key) = focus_key {
            jam_client::observed_focus(&key);
        }
        if !endpoint.is_empty() {
            jam_core::remote::scope(&mut response, &endpoint, true)?;
        }
        Ok(response)
    })
}
/// # Safety
/// p must point to a NUL-terminated JSON command for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_remote(p: *const c_char) -> *mut c_char {
    json_result(|| {
        let v: serde_json::Value = serde_json::from_str(&unsafe { string(p) })?;
        let id = v["id"].as_str().unwrap_or("");
        match v["action"].as_str().unwrap_or("") {
            "preview_url" => {
                let url = jam_core::remote::previews::resolve(
                    id,
                    v["pane"].as_str().context("Missing pane")?,
                    v["link"].as_str().context("Missing preview")?,
                )?;
                Ok(serde_json::json!({"url":url}))
            }
            "enable_persistence" => {
                jam_core::remote::enable_persistence(id)?;
                Ok(serde_json::json!({"ok":true}))
            }
            "rename" => {
                jam_core::remote::rename(id, v["name"].as_str().unwrap_or("").into())?;
                Ok(serde_json::json!({"ok":true}))
            }
            "list" => Ok(serde_json::to_value(jam_core::remote::list()?)?),
            "add" => Ok(serde_json::to_value(jam_core::remote::add(
                v["name"].as_str().unwrap_or("").into(),
                v["destination"].as_str().unwrap_or("").into(),
            )?)?),
            "inspect_machine" | "apply_machine" => {
                jam_core::remote::interactive(v["askpass"].as_str().map(str::to_owned), || {
                    jam_core::remote::machine_command(&v)
                })
            }
            "connect" => {
                let (host, persistent) = jam_core::remote::interactive(
                    v["askpass"].as_str().map(str::to_owned),
                    || jam_core::remote::attached(id),
                )?;
                if let Message::HostInfo {
                    ref incarnation, ..
                } = host
                {
                    input::observe_server(&jam_core::remote::local_socket(id)?, incarnation);
                }
                let mut reply = serde_json::to_value(host)?;
                reply["persistent"] = serde_json::json!(persistent);
                Ok(reply)
            }
            "install" => {
                jam_core::remote::install(
                    id,
                    std::path::Path::new(v["archive"].as_str().unwrap_or("")),
                )?;
                Ok(serde_json::json!({"ok":true}))
            }
            "disconnect" => {
                jam_core::remote::disconnect(id);
                Ok(serde_json::json!({"ok":true}))
            }
            "remove" => {
                jam_core::remote::disconnect(id);
                jam_core::remote::remove(id)?;
                Ok(serde_json::json!({"ok":true}))
            }
            _ => anyhow::bail!("Unknown remote command"),
        }
    })
}
/// # Safety
/// path must be null or point to a NUL-terminated daemon path for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_start(path: *const c_char) -> *mut c_char {
    json_result(|| {
        let executable = unsafe { string(path) };
        server_control::start_desktop(std::path::Path::new(&executable))?;
        Renderer::prepare()?;
        Ok(serde_json::json!({"ok":true}))
    })
}

/// # Safety
/// nsview must be a live NSView retained until jam_view_drop, on the main thread; pane must be NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_view_new(
    nsview: *mut c_void,
    pane: *const c_char,
    width: u32,
    height: u32,
) -> *mut c_void {
    let result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> anyhow::Result<View> {
            let pane = unsafe { string(pane) };
            let renderer = unsafe { Renderer::appkit(nsview, width, height) }?;
            View::with_surface(&pane, renderer)
        }))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("renderer initialization panicked")));
    match result {
        Ok(v) => Box::into_raw(Box::new(v)).cast(),
        Err(e) => {
            jam_log::warn!("jam view: {e:#}");
            std::ptr::null_mut()
        }
    }
}
/// # Safety
/// ptr must be a live Jam view handle, called exclusively on AppKit's main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_view_invalidate(ptr: *mut c_void) {
    if let Some(view) = unsafe { ptr.cast::<View>().as_mut() } {
        view.invalidate();
    }
}
/// # Safety
/// ptr must be null or a live Jam view handle, used on AppKit's main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_view_set_visible(ptr: *mut c_void, visible: bool) {
    if let Some(view) = unsafe { ptr.cast::<View>().as_ref() } {
        view.mirror().set_visible(visible);
    }
}
/// # Safety
/// ptr must be a live Jam view handle, called exclusively on AppKit's main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_view_set_colors(ptr: *mut c_void, foreground: u32, background: u32) {
    if ptr.is_null() {
        return;
    }
    unsafe { &mut *ptr.cast::<View>() }.set_colors(foreground, background);
}
/// # Safety
/// ptr must be a live Jam view handle, called exclusively on AppKit main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_view_draw(
    ptr: *mut c_void,
    width: u32,
    height: u32,
    target_width: u32,
    target_height: u32,
    scale: f32,
    owns_geometry: bool,
) -> *mut c_char {
    json_result(|| {
        if ptr.is_null() || !scale.is_finite() || scale <= 0.0 {
            anyhow::bail!("invalid view geometry")
        };
        let v = unsafe { &mut *ptr.cast::<View>() };
        let Some(update) = v.update(
            width,
            height,
            target_width,
            target_height,
            scale,
            owns_geometry,
        ) else {
            return Ok(serde_json::json!({"unchanged": true}));
        };
        let frame = update.frame;
        Ok(serde_json::json!({
            "text":update.text,"error":update.error,"ready":update.ready,
            "mouse":frame.mouse_tracking,"alternate":frame.alternate,"cols":frame.cols,"rows":frame.rows,
            "cursor_x":frame.cursor.0,"cursor_y":frame.cursor.1,"clipboard_text":update.clipboard_text
        }))
    })
}
/// # Safety
/// ptr must be a live Jam view handle on the main thread; action must be NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_view_action(
    ptr: *mut c_void,
    action: *const c_char,
    x: i32,
    y: i32,
) -> *mut c_char {
    json_result(|| {
        if ptr.is_null() {
            anyhow::bail!("missing terminal view")
        }
        let v = unsafe { &mut *ptr.cast::<View>() };
        let action = unsafe { string(action) };
        match action.as_str() {
            "reclaim_size" => v.reclaim_size(),
            "clear_selection" => v.mirror().clear_selection(),
            "bottom" => v.mirror().bottom(),
            "scroll" => v.mirror().scroll(y as isize),
            "selection_press" | "selection_word" => {
                v.mirror().begin_selection(x, y, action == "selection_word")
            }
            "selection_drag" | "selection_app_drag" => {
                v.mirror()
                    .extend_selection(x, y, action == "selection_drag")
            }
            "selection_release" => v.mirror().end_selection(),
            "link" | "text_at" if x >= 0 && y >= 0 => {
                let display = v.mirror().display.lock().unwrap();
                let frame = &display.frame;
                return Ok(if action == "link" {
                    frame.link_at(x as usize, y as usize)
                } else {
                    frame.text_at(x as usize, y as usize)
                }
                .unwrap_or_default());
            }
            "copy" => return Ok(serde_json::json!({"text":v.mirror().selected_text()})),
            "clipboard_gesture" => v.mirror().display.lock().unwrap().clipboard_gesture(x != 0),
            _ => anyhow::bail!("unknown view action"),
        };
        Ok(serde_json::json!({"ok":true}))
    })
}
/// # Safety
/// p must be null or a live Jam view handle, dropped exactly once on AppKit main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_view_drop(p: *mut c_void) {
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p.cast::<View>()) });
    }
}

/// # Safety
/// request must be a NUL-terminated UTF-8 string valid for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_config(request: *const c_char) -> *mut c_char {
    json_result(|| {
        let text = unsafe { string(request) };
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
            && let Some(template) = v["worktree_template"].as_str()
        {
            let template = jam_core::worktree_template::normalize(template)?;
            let path = jam_core::worktree_template::render(
                &template,
                v["repo"].as_str().unwrap_or("jam"),
                v["worktree"].as_str().unwrap_or("feature/login"),
                std::path::Path::new(v["home"].as_str().unwrap_or("/home/example")),
            )?;
            return Ok(serde_json::json!({"template":template,"path":path}));
        }
        if text == "snapshot" {
            return jam_core::config::snapshot();
        }
        if text == "revision" {
            return Ok(
                serde_json::json!({"revision":jam_core::config::revision_at(&jam_core::config::path())?}),
            );
        }
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
            && value.get("expected_revision").is_some()
        {
            let c: jam_core::config::Config = serde_json::from_value(value["config"].clone())?;
            jam_core::config::save_checked(
                &c,
                value["expected_revision"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("Missing revision"))?,
            )?;
            return jam_core::config::snapshot();
        }
        if text == "defaults" {
            return Ok(serde_json::to_value(jam_core::config::Config::default())?);
        }
        if text != "get" {
            let c: jam_core::config::Config = serde_json::from_str(&text)?;
            jam_core::config::save(&c)?;
        }
        Ok(serde_json::to_value(jam_core::config::load()?)?)
    })
}

/// # Safety
/// ptr must be a live Jam view handle on the main thread; request must be NUL-terminated.
/// This only queues work or reads a small result summary; history scanning uses background workers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_view_find(ptr: *mut c_void, request: *const c_char) -> *mut c_char {
    json_result(|| {
        anyhow::ensure!(!ptr.is_null(), "missing terminal view");
        let v = unsafe { &mut *ptr.cast::<View>() };
        let r: serde_json::Value = serde_json::from_str(&unsafe { string(request) })?;
        match r["action"].as_str().unwrap_or("poll") {
            "start" => v.mirror().find(
                r["id"].as_u64().unwrap_or(0),
                r["query"].as_str().unwrap_or("").to_string(),
            ),
            "select" => v.mirror().find_select(
                r["id"].as_u64().unwrap_or(0),
                r["index"].as_u64().unwrap_or(0) as usize,
            ),
            "cancel" => {
                v.mirror().search.cancel();
                v.mirror().clear_selection();
            }
            _ => {}
        }
        Ok(serde_json::to_value(v.mirror().search.status())?)
    })
}

/// Nonblocking snapshot of the app's active upgrade download.
#[unsafe(no_mangle)]
pub extern "C" fn jam_upgrade_download_percent() -> u8 {
    jam_core::upgrade::download_percent()
}

/// Shared release updater API. All actions may block and must run off the UI thread.
/// Staging is non-disruptive; launch requires an explicit confirmation flag.
/// # Safety
/// request must point to a NUL-terminated UTF-8 JSON value for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn jam_upgrade(request: *const c_char) -> *mut c_char {
    json_result(|| {
        let value: serde_json::Value = serde_json::from_str(&unsafe { string(request) })?;
        match value["action"].as_str().unwrap_or("") {
            "eligibility" => Ok(serde_json::json!({
                "installation": jam_core::upgrade::managed_installation()?,
            })),
            "check" => Ok(serde_json::to_value(jam_core::upgrade::check()?)?),
            "pending" => Ok(serde_json::to_value(
                jam_core::upgrade::crash_recovery::pending()?,
            )?),
            "recover" => {
                anyhow::ensure!(
                    value["confirmed"] == true,
                    "Recovery requires interruption confirmation"
                );
                let journal = value["journal"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("Missing upgrade journal"))?;
                let journal = jam_core::upgrade::crash_recovery::launch_recovery(
                    std::path::Path::new(journal),
                )?;
                Ok(serde_json::json!({"journal": journal}))
            }
            "stage" => {
                let release = serde_json::from_value(value["release"].clone())?;
                let staged = jam_core::upgrade::stage_for_app(&release)?;
                let plan = jam_core::upgrade::plan(&staged)?;
                Ok(serde_json::json!({"staged": staged, "plan": plan}))
            }
            "launch" => {
                anyhow::ensure!(
                    value["confirmed"] == true,
                    "Upgrade requires interruption confirmation"
                );
                let staged = serde_json::from_value(value["staged"].clone())?;
                let plan = serde_json::from_value(value["plan"].clone())?;
                let journal = jam_core::upgrade::launch(&staged, &plan)?;
                Ok(serde_json::json!({"journal": journal}))
            }
            "status" => {
                let journal = value["journal"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("Missing upgrade journal"))?;
                jam_core::upgrade::status(std::path::Path::new(journal))
            }
            _ => anyhow::bail!("Unknown upgrade action"),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_log_record_is_one_line_and_uses_the_native_string_contract() {
        let line = unsafe { jam_log_record(c"Open failed.\nTry again.".as_ptr(), true) };
        let text = unsafe { string(line) };
        unsafe { jam_free(line) };
        assert!(text.ends_with("Z WARN [jam-macos] Open failed. Try again."));
        assert_eq!(text.lines().count(), 1);
    }

    #[test]
    fn updater_launch_requires_explicit_confirmation_before_reading_plan() {
        let request =
            std::ffi::CString::new(r#"{"action":"launch","staged":null,"plan":null}"#).unwrap();
        let pointer = unsafe { jam_upgrade(request.as_ptr()) };
        assert!(!pointer.is_null());
        let result: serde_json::Value = serde_json::from_str(
            unsafe { std::ffi::CStr::from_ptr(pointer) }
                .to_str()
                .unwrap(),
        )
        .unwrap();
        unsafe { jam_free(pointer) };
        assert!(result["error"].as_str().unwrap().contains("confirmation"));
    }
    #[test]
    fn updater_recovery_requires_confirmation() {
        let request =
            std::ffi::CString::new(r#"{"action":"recover","journal":"/nonexistent"}"#).unwrap();
        let pointer = unsafe { jam_upgrade(request.as_ptr()) };
        let result: serde_json::Value = serde_json::from_str(
            unsafe { std::ffi::CStr::from_ptr(pointer) }
                .to_str()
                .unwrap(),
        )
        .unwrap();
        unsafe { jam_free(pointer) };
        assert!(result["error"].as_str().unwrap().contains("confirmation"));
    }
    #[test]
    fn updater_rejects_unknown_actions() {
        let request = std::ffi::CString::new(r#"{"action":"force-install"}"#).unwrap();
        let pointer = unsafe { jam_upgrade(request.as_ptr()) };
        let result: serde_json::Value = serde_json::from_str(
            unsafe { std::ffi::CStr::from_ptr(pointer) }
                .to_str()
                .unwrap(),
        )
        .unwrap();
        unsafe { jam_free(pointer) };
        assert!(
            result["error"]
                .as_str()
                .unwrap()
                .contains("Unknown upgrade action")
        );
    }
}

#[cfg(test)]
mod release_error_tests {
    use super::*;
    #[test]
    fn newer_remote_errors_expose_upgrade_requirement() {
        let ptr = json_result(|| {
            jam_core::release_version::require_client_at_least(Some("0.0.2"), "0.0.1")?;
            Ok(serde_json::Value::Null)
        });
        let text = unsafe { CString::from_raw(ptr) };
        let reply: serde_json::Value = serde_json::from_slice(text.as_bytes()).unwrap();
        assert_eq!(reply["upgrade_required"]["minimum"], "0.0.2");
        assert_eq!(reply["upgrade_required"]["current"], "0.0.1");
        assert!(reply["error"].as_str().unwrap().contains("left unchanged"));
    }
}
