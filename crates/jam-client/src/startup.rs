use std::path::Path;

/// Attach to the compatible server or start the user's preferred local daemon.
pub fn start(path: &Path) -> anyhow::Result<()> {
    jam_core::server_control::start_desktop(path)?;
    jam_render::Renderer::prepare()?;
    Ok(())
}
