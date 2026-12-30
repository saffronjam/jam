//! GTK's GStreamer backend accepts file URIs. Each private URI names one inspected
//! file, and the demuxer requests versioned ranges on its streaming thread.
use anyhow::Result;
use gst_base::{gst, prelude::*, subclass::prelude::*};
use gtk::{gio, glib};
use jam_core::file_preview::PreviewFile;
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

struct Movie {
    uri: String,
    pane: String,
    file: PreviewFile,
    closed: Arc<AtomicBool>,
    source: glib::WeakRef<Source>,
}
static MOVIES: LazyLock<Mutex<HashMap<String, Arc<Movie>>>> = LazyLock::new(Default::default);

pub struct Registration(Arc<Movie>);
impl Drop for Registration {
    fn drop(&mut self) {
        MOVIES.lock().unwrap().remove(&self.0.uri);
    }
}

pub fn playback_support() -> (bool, bool) {
    if gst::init().is_err()
        || !gtk::MediaFile::new()
            .type_()
            .name()
            .contains("GstMediaFile")
    {
        return (false, false);
    }
    // Check each demuxer with common video tracks, including hardware decoders.
    let decoders = gst::ElementFactory::factories_with_type(
        gst::ElementFactoryType::DECODER | gst::ElementFactoryType::MEDIA_VIDEO,
        gst::Rank::MARGINAL,
    );
    let supports = |demuxer, caps: gst::Caps| {
        gst::ElementFactory::find(demuxer).is_some()
            && decoders
                .iter()
                .any(|decoder| decoder.can_sink_any_caps(&caps))
    };
    (
        supports(
            "qtdemux",
            "video/mpeg, mpegversion=(int)4; video/x-h264"
                .parse()
                .unwrap(),
        ),
        supports("matroskademux", "video/x-vp8; video/x-vp9".parse().unwrap()),
    )
}

pub fn open(
    pane: String,
    file: PreviewFile,
    closed: Arc<AtomicBool>,
) -> Result<(gtk::MediaFile, Registration)> {
    gst::init()?;
    static REGISTERED: OnceLock<Result<(), glib::BoolError>> = OnceLock::new();
    REGISTERED
        .get_or_init(|| {
            gst::Element::register(
                None,
                "jamfilesrc",
                gst::Rank::PRIMARY,
                Source::static_type(),
            )
        })
        .clone()?;
    let uri = format!("jam-movie://preview/{}", glib::uuid_string_random());
    let movie = Arc::new(Movie {
        uri: uri.clone(),
        pane,
        file,
        closed,
        source: glib::WeakRef::new(),
    });
    MOVIES.lock().unwrap().insert(uri.clone(), movie.clone());
    Ok((
        gtk::MediaFile::for_file(&gio::File::for_uri(&uri)),
        Registration(movie),
    ))
}

mod speed;
mod imp {
    use super::*;
    #[derive(Default)]
    pub struct Source {
        movie: Mutex<Option<Arc<Movie>>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Source {
        const NAME: &'static str = "JamPreviewMovieSource";
        type Type = super::Source;
        type ParentType = gst_base::BaseSrc;
        type Interfaces = (gst::URIHandler,);
    }
    impl ObjectImpl for Source {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_format(gst::Format::Bytes);
            self.obj().set_blocksize(crate::preview::CHUNK as u32);
        }
    }
    impl GstObjectImpl for Source {}
    impl ElementImpl for Source {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static META: LazyLock<gst::subclass::ElementMetadata> = LazyLock::new(|| {
                gst::subclass::ElementMetadata::new(
                    "Jam file preview",
                    "Source/File",
                    "Reads versioned movie ranges from a Jam pane",
                    "Jam",
                )
            });
            Some(&META)
        }
        fn pad_templates() -> &'static [gst::PadTemplate] {
            static PADS: LazyLock<Vec<gst::PadTemplate>> = LazyLock::new(|| {
                vec![
                    gst::PadTemplate::new(
                        "src",
                        gst::PadDirection::Src,
                        gst::PadPresence::Always,
                        &gst::Caps::new_any(),
                    )
                    .unwrap(),
                ]
            });
            &PADS
        }
    }
    impl URIHandlerImpl for Source {
        const URI_TYPE: gst::URIType = gst::URIType::Src;
        fn protocols() -> &'static [&'static str] {
            &["jam-movie"]
        }
        fn uri(&self) -> Option<String> {
            self.movie.lock().unwrap().as_ref().map(|m| m.uri.clone())
        }
        fn set_uri(&self, uri: &str) -> Result<(), glib::Error> {
            let movie = MOVIES.lock().unwrap().get(uri).cloned().ok_or_else(|| {
                glib::Error::new(gst::URIError::BadUri, "Movie preview has closed")
            })?;
            movie.source.set(Some(&self.obj()));
            *self.movie.lock().unwrap() = Some(movie);
            Ok(())
        }
    }
    impl BaseSrcImpl for Source {
        fn is_seekable(&self) -> bool {
            true
        }
        fn size(&self) -> Option<u64> {
            self.movie.lock().unwrap().as_ref().map(|m| m.file.size)
        }
        fn fill(
            &self,
            offset: u64,
            length: u32,
            buffer: &mut gst::BufferRef,
        ) -> Result<gst::FlowSuccess, gst::FlowError> {
            let movie = self
                .movie
                .lock()
                .unwrap()
                .clone()
                .ok_or(gst::FlowError::Flushing)?;
            if offset >= movie.file.size {
                return Err(gst::FlowError::Eos);
            }
            let length = u64::from(length).min(movie.file.size - offset) as usize;
            let mut mapped = buffer.map_writable().map_err(|_| gst::FlowError::Error)?;
            let bytes = mapped.get_mut(..length).ok_or(gst::FlowError::Error)?;
            for (i, dest) in bytes.chunks_mut(crate::preview::CHUNK as usize).enumerate() {
                if movie.closed.load(Ordering::Relaxed) {
                    return Err(gst::FlowError::Flushing);
                }
                let pos = offset + i as u64 * crate::preview::CHUNK;
                let data = crate::preview::chunk(&movie.pane, &movie.file, pos, dest.len() as u64)
                    .map_err(|e| {
                        gst::element_error!(self.obj(), gst::ResourceError::Read, ("{}", e));
                        gst::FlowError::Error
                    })?;
                dest.copy_from_slice(&data);
            }
            drop(mapped);
            buffer.set_size(length);
            Ok(gst::FlowSuccess::Ok)
        }
    }
}
glib::wrapper! {
    pub struct Source(ObjectSubclass<imp::Source>) @extends gst_base::BaseSrc,gst::Element,gst::Object,@implements gst::URIHandler;
}
