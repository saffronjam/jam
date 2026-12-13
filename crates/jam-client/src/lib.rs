pub mod endpoint;
pub mod links;
mod presentation;
mod render_worker;
mod startup;
pub mod usage;
pub mod workspaces;

use jam_core::{Request, socket};
use jam_render::Renderer;
#[cfg(target_os = "linux")]
pub use jam_render::dmabuf::{Dmabuf, FOURCC as TERMINAL_FOURCC};
use presentation::{Presentation, Viewport};
pub use render_worker::Pixels;
use render_worker::{Frame as RenderFrame, Image, Output, RenderWorker};
pub use startup::start;

pub fn observed_focus(key: &str) {
    *FOCUS.lock().unwrap().entry(key.to_owned()).or_default() += 1;
}

/// One update for native presentation. Only offscreen renderers return pixels.
pub struct Update {
    pub text: Option<String>,
    pub pixels: Option<Pixels>,
    #[cfg(target_os = "linux")]
    pub dmabuf: Option<Dmabuf>,
    pub error: Option<String>,
    pub clipboard_text: Option<String>,
    pub frame: std::sync::Arc<jam_core::vt::TerminalFrame>,
    pub ready: bool,
}

static FOCUS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, u64>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

static LAST_FRAMES: std::sync::Mutex<
    std::collections::VecDeque<(String, std::sync::Arc<jam_core::vt::TerminalFrame>)>,
> = std::sync::Mutex::new(std::collections::VecDeque::new());
fn cache_frame(pane: String, frame: std::sync::Arc<jam_core::vt::TerminalFrame>) {
    let mut frames = LAST_FRAMES.lock().unwrap();
    frames.retain(|(id, _)| id != &pane);
    if !frame.cells.is_empty() && frame.cells.len() <= 1_000_000 {
        frames.push_back((pane, frame));
    }
    while frames.len() > 32 || frames.iter().map(|(_, f)| f.cells.len()).sum::<usize>() > 1_000_000
    {
        frames.pop_front();
    }
}
pub struct Terminal {
    presentation: Presentation,
    theme_changed: bool,
    renderer: RenderWorker,
    theme: Option<([u8; 3], [u8; 3])>,
    mirror: jam_core::client::Mirror,
    pane: String,
    key: String,
    focus_revision: u64,
    last_size: (u16, u16),
    revision: u64,
    generation: u64,
    last_blink: std::time::Instant,
    blink: bool,
}

impl Terminal {
    pub fn with_surface(
        pane: &str,
        factory: impl FnOnce() -> anyhow::Result<Renderer> + Send + 'static,
    ) -> anyhow::Result<Self> {
        let notify: jam_core::client::FrameNotifier = std::sync::Arc::new(|| {});
        Self::new(
            pane,
            RenderWorker::new(factory, Output::Surface, notify.clone()),
            notify,
        )
    }

    pub fn offscreen(pane: &str) -> anyhow::Result<Self> {
        Self::offscreen_with_notifier(pane, std::sync::Arc::new(|| {}))
    }

    pub fn offscreen_with_notifier(
        pane: &str,
        notify: jam_core::client::FrameNotifier,
    ) -> anyhow::Result<Self> {
        Self::new(
            pane,
            RenderWorker::new(|| Renderer::headless(1, 1), Output::Pixels, notify.clone()),
            notify,
        )
    }

    #[cfg(target_os = "linux")]
    pub fn with_dmabuf(
        pane: &str,
        modifiers: Vec<u64>,
        notify: jam_core::client::FrameNotifier,
    ) -> anyhow::Result<Self> {
        // GTK calls this on its display thread. Vulkan driver enumeration must finish
        // here before a render worker can race GDK creating or resizing a swapchain.
        Renderer::prepare_headless_device()?;
        let output = if modifiers.is_empty() {
            Output::Pixels
        } else {
            Output::Dmabuf(modifiers)
        };
        Self::new(
            pane,
            RenderWorker::new(|| Renderer::headless(1, 1), output, notify.clone()),
            notify,
        )
    }

    #[cfg(target_os = "linux")]
    pub fn use_memory_texture(&mut self) {
        self.renderer.disable_export();
        self.invalidate();
    }

    fn new(
        pane: &str,
        renderer: RenderWorker,
        notify: jam_core::client::FrameNotifier,
    ) -> anyhow::Result<Self> {
        let (endpoint, raw) = pane.split_once('|').unwrap_or(("", pane));
        let path = if endpoint.is_empty() {
            socket()
        } else {
            jam_core::remote::local_socket(endpoint)?
        };
        let mirror = jam_core::client::Mirror::at_with_notifier(raw.into(), path, notify);
        let mut presentation = Presentation::default();
        if let Some((_, frame)) = LAST_FRAMES
            .lock()
            .unwrap()
            .iter()
            .find(|(id, _)| id == pane)
        {
            let mut display = mirror.display.lock().unwrap();
            if display.generation == 0 {
                display.frame = frame.clone();
                display.revision += 1;
                presentation.allow_cached_frame();
            }
        }
        Ok(Self {
            presentation,
            theme_changed: false,
            renderer,
            theme: None,
            mirror,
            pane: raw.into(),
            key: pane.to_owned(),
            focus_revision: 0,
            last_size: (0, 0),
            revision: 0,
            generation: 0,
            last_blink: std::time::Instant::now(),
            blink: true,
        })
    }
    pub fn mirror(&self) -> &jam_core::client::Mirror {
        &self.mirror
    }
    pub fn reclaim_size(&mut self) {
        self.last_size = (0, 0);
    }

    pub fn invalidate(&mut self) {
        self.presentation.invalidate();
        self.renderer.discard_pending();
    }
    pub fn set_colors(&mut self, foreground: u32, background: u32) {
        let rgb = |color: u32| [(color >> 16) as u8, (color >> 8) as u8, color as u8];
        let theme = Some((rgb(foreground), rgb(background)));
        self.theme_changed |= self.theme != theme;
        self.theme = theme;
    }

    pub fn update(
        &mut self,
        width: u32,
        height: u32,
        target_width: u32,
        target_height: u32,
        scale: f32,
        owns_geometry: bool,
    ) -> Option<Update> {
        // Settle the PTY at the destination size while the viewport animates.
        let size = (
            ((target_width as f32 / (8.4 * scale).round()) as u16).clamp(1, 1000),
            ((target_height as f32 / (19.0 * scale).round()) as u16).clamp(1, 1000),
        );
        let Ok(mut display) = self.mirror.display.try_lock() else {
            return None;
        };
        let generation = display.generation;
        if generation != self.generation {
            self.generation = generation;
            self.last_size = (0, 0);
        }
        let focus_revision = *FOCUS.lock().unwrap().get(&self.key).unwrap_or(&0);
        if focus_revision != self.focus_revision {
            self.focus_revision = focus_revision;
            if (display.frame.cols, display.frame.rows) != size {
                self.last_size = (0, 0);
            }
        }
        let resized = owns_geometry && size != self.last_size;
        if resized
            && self.mirror.request(Request::Resize {
                pane: self.pane.clone(),
                cols: size.0,
                rows: size.1,
            })
        {
            self.last_size = size;
        }
        let frame = display.frame.clone();
        let revision = display.revision;
        let clipboard_text = display.clipboard_text.take();
        let error = display
            .error
            .as_ref()
            .or(display.resize_error.as_ref())
            .cloned();
        drop(display);
        let result = self.renderer.result();
        let eligible =
            self.presentation
                .ready((frame.cols, frame.rows), size, std::time::Instant::now());
        if eligible {
            let viewport = Viewport(width, height, scale);
            let blink = frame.cursor_visible
                && frame.cursor_blink
                && self.last_blink.elapsed() >= std::time::Duration::from_millis(500);
            if revision != self.revision
                || blink
                || resized
                || self.theme_changed
                || self.presentation.changed(viewport)
            {
                if blink {
                    self.blink = !self.blink;
                    self.last_blink = std::time::Instant::now();
                }
                let cursor = !frame.cursor_blink || self.blink;
                self.renderer.submit(RenderFrame {
                    terminal: frame.clone(),
                    revision,
                    viewport,
                    theme: self.theme,
                    cursor,
                });
                self.presentation.did_present(viewport);
                self.revision = revision;
                self.theme_changed = false;
            }
        }
        let mut pixels = None;
        #[cfg(target_os = "linux")]
        let mut dmabuf = None;
        match result.image {
            Some(Image::Rgba(p)) => pixels = Some(p),
            #[cfg(target_os = "linux")]
            Some(Image::Dmabuf(frame)) => dmabuf = Some(frame),
            None => {}
        }
        Some(Update {
            text: result.text,
            pixels,
            #[cfg(target_os = "linux")]
            dmabuf,
            error: error.or(result.error),
            ready: eligible && result.presented,
            frame,
            clipboard_text,
        })
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if let Ok(display) = self.mirror.display.try_lock() {
            cache_frame(self.key.clone(), display.frame.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recent_frames_are_pane_scoped_and_bounded() {
        let mut terminal = jam_core::vt::terminal(2, 2).unwrap();
        terminal.vt_write(b"x");
        let frame = std::sync::Arc::new(jam_core::vt::frame(&terminal).unwrap());
        for i in 0..40 {
            cache_frame(format!("test-pane-{i}"), frame.clone());
        }
        let frames = LAST_FRAMES.lock().unwrap();
        assert_eq!(frames.len(), 32);
        assert!(frames.iter().all(|(id, _)| id != "test-pane-0"));
        assert!(
            frames
                .iter()
                .find(|(id, _)| id == "test-pane-39")
                .unwrap()
                .1
                .cells[0]
                .text
                .contains('x')
        );
        assert!(frames.iter().all(|(id, _)| id != "other-pane"));
    }
}
