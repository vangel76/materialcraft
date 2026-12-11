use craft_texture::{Image, Kind};
use materialcraft_core::OutputFormat;
use std::{
    any::Any,
    fmt,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

/// A compute result with a backend buffer and a host view created on demand.
pub trait MaterialPlane: Any + Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn download(&self) -> Option<Image>;
    fn read_value(&self) -> Option<[f32; 4]> {
        None
    }
    fn thumbnail(&self, _side: u32) -> Option<Vec<u8>> {
        None
    }
    fn histogram(&self) -> Option<Vec<[u32; 256]>> {
        None
    }
    /// Read only the addressed texels and report the size of the device transfer.
    fn read_texels(&self, _texels: &[[u32; 2]], _pixels: &mut [[f32; 4]], _cancel: Option<&AtomicBool>) -> Option<u64> {
        None
    }
    fn bytes(&self) -> u64;
}

/// Image produced by a node before the evaluator attaches output metadata.
pub enum ComputedImage {
    Host(Image),
    Device(Arc<dyn MaterialPlane>),
}

impl ComputedImage {
    pub fn into_host(self) -> Option<Image> {
        match self {
            Self::Host(image) => Some(image),
            Self::Device(plane) => plane.download(),
        }
    }
}

type HostFallback = Box<dyn FnOnce() -> Option<Image> + Send>;

/// Material intermediate backed by the compute device until a CPU consumer requests pixels.
pub struct MaterialImage {
    pub size: [u32; 2],
    pub kind: Kind,
    pub format: OutputFormat,
    pub plane: Arc<dyn MaterialPlane>,
    host: OnceLock<Option<Image>>,
    download_unreported: AtomicBool,
    host_requested: AtomicBool,
    histogram: OnceLock<Option<Vec<[u32; 256]>>>,
    histogram_requested: AtomicBool,
    fallback: Mutex<Option<HostFallback>>,
}

impl MaterialImage {
    pub fn new(
        size: [u32; 2],
        kind: Kind,
        format: OutputFormat,
        plane: Arc<dyn MaterialPlane>,
        fallback: impl FnOnce() -> Option<Image> + Send + 'static,
    ) -> Self {
        Self {
            size,
            kind,
            format,
            plane,
            host: OnceLock::new(),
            download_unreported: AtomicBool::new(false),
            host_requested: AtomicBool::new(false),
            histogram: OnceLock::new(),
            histogram_requested: AtomicBool::new(false),
            fallback: Mutex::new(Some(Box::new(fallback))),
        }
    }

    pub fn host(&self) -> Option<&Image> {
        self.host
            .get_or_init(|| {
                let fallback = self.fallback.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                if let Some(image) = self.plane.download() {
                    self.download_unreported.store(true, Ordering::Release);
                    Some(image)
                } else {
                    fallback.and_then(|retry| retry())
                }
            })
            .as_ref()
    }

    /// Match the function sampler without creating a host copy of the full plane.
    pub fn sample_uniform(&self, uv: [f32; 2], format: OutputFormat, bilinear: bool, repeat: bool, cancel: Option<&AtomicBool>) -> Option<([f32; 4], u64)> {
        use crate::texture_sampler::{UniformSample, sample_uniform};
        if let Some(host) = self.ready_host() {
            return Some((sample_uniform(host, uv, format, bilinear, repeat), 0));
        }
        let Some(sample) = UniformSample::new(self.size, uv, bilinear, repeat) else {
            return Some(([0.0, 0.0, 0.0, 1.0], 0));
        };
        let mut pixels = [[0.0; 4]; 4];
        let count = sample.texels().len();
        let bytes = self.plane.read_texels(sample.texels(), &mut pixels[..count], cancel)?;
        Some((sample.filter(pixels, format), bytes))
    }

    pub fn take_download_bytes(&self) -> u64 {
        if self.download_unreported.swap(false, Ordering::AcqRel) { self.plane.bytes() } else { 0 }
    }

    pub fn request_host(self: &Arc<Self>, wake: impl FnOnce() + Send + 'static) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.host.get().is_none() && !self.host_requested.swap(true, Ordering::AcqRel) {
            let image = Arc::clone(self);
            if std::thread::Builder::new()
                .name("material-host-view".into())
                .spawn(move || {
                    image.host();
                    wake();
                })
                .is_err()
            {
                self.host_requested.store(false, Ordering::Release);
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = &self.host_requested;
            drop(wake);
        }
    }

    pub fn request_histogram(self: &Arc<Self>, wake: impl FnOnce() + Send + 'static) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.histogram.get().is_none() && !self.histogram_requested.swap(true, Ordering::AcqRel) {
            let image = Arc::clone(self);
            if std::thread::Builder::new()
                .name("material-histogram".into())
                .spawn(move || {
                    image.histogram.get_or_init(|| image.plane.histogram());
                    wake();
                })
                .is_err()
            {
                self.histogram_requested.store(false, Ordering::Release);
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = &self.histogram_requested;
            drop(wake);
        }
    }

    pub fn ready_histogram(&self) -> Option<&[[u32; 256]]> {
        self.histogram.get()?.as_deref()
    }

    pub fn histogram_unavailable(&self) -> bool {
        matches!(self.histogram.get(), Some(None))
    }

    pub fn host_pending(&self) -> bool {
        self.host.get().is_none()
    }

    pub fn ready_host(&self) -> Option<&Image> {
        self.host.get().and_then(Option::as_ref)
    }
}

impl fmt::Debug for MaterialImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MaterialImage").field("size", &self.size).field("kind", &self.kind).finish_non_exhaustive()
    }
}

#[derive(Clone, Copy)]
pub enum MaterialInput<'a> {
    Host(&'a Image),
    Device(&'a MaterialImage),
}

impl MaterialInput<'_> {
    pub fn size(self) -> [u32; 2] {
        match self {
            Self::Host(image) => [image.width(), image.height()],
            Self::Device(image) => image.size,
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Self::Host(image) => image.kind(),
            Self::Device(image) => image.kind,
        }
    }
}
