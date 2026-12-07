use anyhow::{Context, Result, bail, ensure};
use gtk::{gdk, gdk_pixbuf, glib, prelude::*};
use jam_core::{Message, Request, call_at, input, remote, socket};
use std::{cell::Cell, rc::Rc};

const PNG_LIMIT: usize = 16 * 1024 * 1024;
const TIFF_LIMIT: usize = 256 * 1024 * 1024;
const SIZE_ERROR: &str = "Clipboard image is too large. Maximum size is 16 MB";

pub enum Content {
    Text(String),
    Png(Vec<u8>),
    Tiff(Vec<u8>),
}

pub fn has_image(clipboard: &gdk::Clipboard) -> bool {
    let formats = clipboard.formats();
    formats.contain_mime_type("image/png") || formats.contain_mime_type("image/tiff")
}

pub async fn read(clipboard: gdk::Clipboard) -> Result<Option<Content>> {
    if !has_image(&clipboard) {
        return Ok(clipboard
            .read_text_future()
            .await?
            .map(|s| Content::Text(s.into())));
    }
    let (stream, mime) = clipboard
        .read_future(&["image/png", "image/tiff"], glib::Priority::DEFAULT)
        .await?;
    let png = mime == "image/png";
    let limit = if png { PNG_LIMIT } else { TIFF_LIMIT };
    let mut data = Vec::new();
    loop {
        let chunk = stream
            .read_bytes_future(64 * 1024, glib::Priority::DEFAULT)
            .await?;
        if chunk.is_empty() {
            break;
        }
        ensure!(data.len() + chunk.len() <= limit, SIZE_ERROR);
        data.extend_from_slice(&chunk);
    }
    Ok(Some(if png {
        Content::Png(data)
    } else {
        Content::Tiff(data)
    }))
}

// Run image decoding, upload and PTY input together on the ordered input worker.
pub fn paste(pane: String, content: Content) -> Result<()> {
    let (machine, id) = pane.split_once('|').unwrap_or(("", &pane));
    let endpoint = if machine.is_empty() {
        socket()
    } else {
        remote::local_socket(machine)?
    };
    let text = match content {
        Content::Text(text) => text,
        image => {
            let png = match image {
                Content::Png(bytes) => bytes,
                Content::Tiff(bytes) => convert_tiff(&bytes)?,
                Content::Text(_) => unreachable!(),
            };
            match call_at(&endpoint, Request::Capabilities)? {
                Message::Capabilities(caps) if caps.iter().any(|c| c == "clipboard_images") => {}
                Message::Error(error) => bail!("{error}"),
                _ => bail!("Image pasting needs an updated Jam server on this machine"),
            }
            match call_at(
                &endpoint,
                Request::StoreClipboardImage {
                    pane: id.into(),
                    png: glib::base64_encode(&png).into(),
                },
            )? {
                Message::ClipboardImage { path } => format!("'{}' ", path.replace('\'', "'\\''")),
                Message::Error(error) => bail!("{error}"),
                _ => bail!("The Jam server did not return a clipboard image path"),
            }
        }
    };
    input::send(
        &endpoint,
        Request::Paste {
            pane: id.into(),
            text,
        },
    )?;
    Ok(())
}

fn convert_tiff(data: &[u8]) -> Result<Vec<u8>> {
    let loader = gdk_pixbuf::PixbufLoader::with_type("tiff")?;
    let oversized = Rc::new(Cell::new(false));
    loader.connect_size_prepared(glib::clone!(
        #[strong]
        oversized,
        move |loader, width, height| {
            if width <= 0 || height <= 0 || i64::from(width) * i64::from(height) > 64_000_000 {
                oversized.set(true);
                loader.set_size(1, 1);
            }
        }
    ));
    let loaded = loader.write(data);
    let closed = loader.close();
    ensure!(!oversized.get(), "Clipboard image dimensions are too large");
    loaded?;
    closed?;
    let png = loader
        .pixbuf()
        .context("Could not read the clipboard image")?
        .save_to_bufferv("png", &[])?;
    ensure!(png.len() <= PNG_LIMIT, SIZE_ERROR);
    Ok(png)
}
