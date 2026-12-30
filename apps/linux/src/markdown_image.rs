//! Versioned, directory-confined image resources for local and SSH Markdown documents.
use crate::preview::{CHUNK, chunk, read};
use anyhow::{Context, Result, ensure};
use gtk::{
    gdk_pixbuf::{InterpType, Pixbuf},
    gio, glib,
};
use jam_core::file_preview::PreviewRead;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, PartialEq, Eq)]
struct Key {
    pane: String,
    path: PathBuf,
    version: String,
    extension: String,
    width: Option<i32>,
}
#[derive(Clone)]
pub(super) struct Resource {
    pub bytes: glib::Bytes,
    pub mime: String,
    size: Option<(i32, i32)>,
}
impl Resource {
    pub fn responsive_size(&self) -> Option<(i32, i32)> {
        let still = match self.mime.as_str() {
            "image/jpeg" | "image/bmp" => true,
            "image/webp" => {
                self.bytes.get(12..16) != Some(b"VP8X")
                    || self.bytes.get(20).is_some_and(|flags| flags & 2 == 0)
            }
            "image/png" => {
                // APNG's animation control chunk precedes the first image data.
                let mut chunks = self.bytes.get(8..)?;
                loop {
                    let length = u32::from_be_bytes(chunks.get(..4)?.try_into().ok()?) as usize;
                    match chunks.get(4..8)? {
                        b"acTL" => break false,
                        b"IDAT" => break true,
                        _ => chunks = chunks.get(length.checked_add(12)?..)?,
                    }
                }
            }
            _ => false,
        };
        self.size.filter(|_| still)
    }

    fn at_width(&self, width: i32) -> Option<Self> {
        let (w, h) = self.responsive_size()?;
        if !(1..w).contains(&width) {
            return None;
        }
        let height =
            ((i64::from(h) * i64::from(width) + i64::from(w / 2)) / i64::from(w)).max(1) as i32;
        if i64::from(width) * i64::from(height) > 8_000_000 {
            return None;
        }
        let stream = gio::MemoryInputStream::from_bytes(&self.bytes);
        let image = Pixbuf::from_stream(&stream, None::<&gio::Cancellable>).ok()?;
        let image = image.apply_embedded_orientation().unwrap_or(image);
        let scaled = image.scale_simple(width, height, InterpType::Hyper)?;
        let mut options = vec![("compression", "2")];
        let profile = image.option("icc-profile");
        if let Some(profile) = &profile {
            options.push(("icc-profile", profile.as_str()));
        }
        let bytes = scaled.save_to_bufferv("png", &options).ok()?;
        Some(Self {
            bytes: glib::Bytes::from_owned(bytes),
            mime: "image/png".into(),
            size: Some((width, height)),
        })
    }
}
#[derive(Default)]
struct Cache {
    entries: VecDeque<(Key, Resource)>,
    bytes: usize,
}
impl Cache {
    fn get(&mut self, key: &Key) -> Option<Resource> {
        let index = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(index)?;
        let resource = entry.1.clone();
        self.entries.push_back(entry);
        Some(resource)
    }
    fn insert(&mut self, key: Key, value: Resource) {
        if self.get(&key).is_some() {
            return;
        }
        self.bytes += value.bytes.len();
        self.entries.push_back((key, value));
        while self.bytes > 24 * 1024 * 1024 || self.entries.len() > 256 {
            self.bytes -= self.entries.pop_front().unwrap().1.bytes.len();
        }
    }
}
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);

pub(super) fn load(
    pane: &str,
    directory: &Path,
    relative: &str,
    width: Option<i32>,
    closed: &AtomicBool,
    sized: impl FnOnce((i32, i32)),
) -> Result<Resource> {
    let relative = Path::new(relative);
    ensure!(
        relative.is_relative() && !relative.as_os_str().is_empty(),
        "Expected a relative image path"
    );
    let ext = relative
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    ensure!(
        matches!(
            ext.as_str(),
            "svg"
                | "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "heif"
                | "heic"
                | "avif"
                | "tif"
                | "tiff"
                | "bmp"
        ),
        "Unsupported image format"
    );
    ensure!(!closed.load(Ordering::Relaxed), "Preview closed");
    let candidate = directory.join(relative);
    let info = read(
        pane,
        candidate.to_str().context("Invalid image path")?,
        PreviewRead::Inspect,
    )?;
    // Inspect returns the canonical path on the pane's machine, including resolved symlinks.
    ensure!(
        info.path.starts_with(directory) && (1..=8 * 1024 * 1024).contains(&info.size),
        "Image unavailable"
    );
    let key = Key {
        pane: pane.to_owned(),
        path: info.path.clone(),
        version: info.version.clone(),
        extension: ext.clone(),
        width,
    };
    // Always check the canonical path and version before looking up a thumbnail.
    // Share the original cache's byte limit across zoom levels and window sizes.
    if let Some(resource) = CACHE.lock().unwrap().get(&key) {
        if let Some(size) = resource.size {
            sized(size);
        }
        return Ok(resource);
    }
    if let Some(width) = width {
        let original_key = Key {
            width: None,
            ..key.clone()
        };
        let cached = CACHE.lock().unwrap().get(&original_key);
        let original = match cached {
            Some(original) => original,
            None => read_original(relative, &info, original_key, closed, |_| {})?,
        };
        ensure!(!closed.load(Ordering::Relaxed), "Preview closed");
        if let Some(scaled) = original.at_width(width) {
            CACHE.lock().unwrap().insert(key, scaled.clone());
            return Ok(scaled);
        }
        return Ok(original);
    }
    read_original(relative, &info, key, closed, sized)
}

fn read_original(
    relative: &Path,
    info: &jam_core::file_preview::PreviewFile,
    key: Key,
    closed: &AtomicBool,
    sized: impl FnOnce((i32, i32)),
) -> Result<Resource> {
    let sample = chunk(&key.pane, info, 0, info.size.min(16 * 1024))?;
    let svg = key.extension == "svg";
    let mime = if svg {
        "image/svg+xml".into()
    } else {
        crate::preview_image::raster_mime(&sample, relative).context("Unsupported image format")?
    };
    let mut dimensions = None;
    if !svg {
        dimensions = crate::preview_image::header(&sample, &mime)?;
        if let Some(size) = dimensions {
            sized(size);
        }
    }
    let mut bytes = sample;
    while (bytes.len() as u64) < info.size {
        ensure!(!closed.load(Ordering::Relaxed), "Preview closed");
        let offset = bytes.len() as u64;
        bytes.extend(chunk(
            &key.pane,
            info,
            offset,
            CHUNK.min(info.size - offset),
        )?);
    }
    if !svg && dimensions.is_none() {
        dimensions = Some(
            crate::preview_image::header(&bytes, &mime)?.context("Unable to decode this image.")?,
        );
    }
    let resource = Resource {
        bytes: glib::Bytes::from_owned(bytes),
        mime,
        size: dimensions,
    };
    CACHE.lock().unwrap().insert(key, resource.clone());
    Ok(resource)
}

#[test]
fn thumbnails_share_the_image_budget_but_not_other_widths_or_versions() {
    let mut cache = Cache::default();
    let mut key = Key {
        pane: "local".into(),
        path: "report.png".into(),
        version: "first".into(),
        extension: "png".into(),
        width: None,
    };
    let original = Resource {
        bytes: glib::Bytes::from_static(b"original"),
        mime: "image/png".into(),
        size: Some((1024, 512)),
    };
    cache.insert(key.clone(), original.clone());
    key.width = Some(512);
    assert!(cache.get(&key).is_none());
    cache.insert(
        key.clone(),
        Resource {
            bytes: glib::Bytes::from_static(b"small"),
            size: Some((512, 256)),
            ..original
        },
    );
    assert_eq!(cache.get(&key).unwrap().size, Some((512, 256)));
    assert_eq!(cache.bytes, 13);
    key.width = None;
    assert_eq!(cache.get(&key).unwrap().size, Some((1024, 512)));
    key.width = Some(320);
    assert!(cache.get(&key).is_none());
    key.width = Some(512);
    key.version = "new".into();
    assert!(cache.get(&key).is_none());
}
