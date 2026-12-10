use craft_texture::{Image, Kind};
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
    fn thumbnail(&self, _side: u32) -> Option<Vec<u8>> {
        None
    }
    fn bytes(&self) -> u64;
}

type HostFallback = Box<dyn FnOnce() -> Option<Image> + Send>;

/// Material intermediate backed by the compute device until a CPU consumer requests pixels.
pub struct MaterialImage {
    pub size: [u32; 2],
    pub kind: Kind,
    pub plane: Arc<dyn MaterialPlane>,
    host: OnceLock<Option<Image>>,
    download_unreported: AtomicBool,
    host_requested: AtomicBool,
    fallback: Mutex<Option<HostFallback>>,
}

impl MaterialImage {
    pub fn new(size: [u32; 2], kind: Kind, plane: Arc<dyn MaterialPlane>, fallback: impl FnOnce() -> Option<Image> + Send + 'static) -> Self {
        Self {
            size,
            kind,
            plane,
            host: OnceLock::new(),
            download_unreported: AtomicBool::new(false),
            host_requested: AtomicBool::new(false),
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
