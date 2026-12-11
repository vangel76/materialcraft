//! Single texels of a resident image, read on a worker so the 2D view never waits for the device and never reads the
//! whole image back to show a pixel.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use materialcraft_engine::nodes::atomic::MaterialImage;

use super::texel_read::TexelRead;

/// Texels kept per image: the pointer's latest positions and the sampler
#[cfg(not(target_arch = "wasm32"))]
const KEPT_TEXELS: usize = 8;
/// Reads in flight at once: the pointer and the sampler
const PENDING_TEXELS: usize = 2;

/// The texels read so far of the image the view shows
#[derive(Default)]
pub(crate) struct TexelProbe {
    shared: Arc<Mutex<Probed>>,
}

#[derive(Default)]
struct Probed {
    image: Option<Weak<MaterialImage>>,
    /// Each texel read, `None` where the device could not read it
    texels: Vec<([u32; 2], Option<[f32; 4]>)>,
    pending: Vec<[u32; 2]>,
}

impl Probed {
    fn holds(&self, image: &Arc<MaterialImage>) -> bool {
        self.image.as_ref().is_some_and(|held| held.ptr_eq(&Arc::downgrade(image)))
    }
}

impl TexelProbe {
    /// The stored colour of `texel` of `image`. A texel not read yet is read in the background, and `wake` runs when
    /// it arrives; an image already on the host answers from there without touching the device.
    pub(super) fn read(&self, image: &Arc<MaterialImage>, texel: [u32; 2], wake: impl FnOnce() + Send + 'static) -> TexelRead {
        if let Some(host) = image.ready_host() {
            return TexelRead::Ready(host.get(i64::from(texel[0]), i64::from(texel[1]), false));
        }

        let mut probed = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        if !probed.holds(image) {
            *probed = Probed { image: Some(Arc::downgrade(image)), ..Probed::default() };
        }
        if let Some((_, color)) = probed.texels.iter().find(|(at, _)| *at == texel) {
            return color.map_or(TexelRead::Unavailable, TexelRead::Ready);
        }
        if probed.pending.contains(&texel) || probed.pending.len() >= PENDING_TEXELS {
            return TexelRead::Pending;
        }

        probed.pending.push(texel);
        drop(probed);
        if !Self::spawn(Arc::clone(&self.shared), Arc::clone(image), texel, wake) {
            let mut probed = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            probed.pending.retain(|at| *at != texel);
            return TexelRead::Unavailable;
        }
        TexelRead::Pending
    }

    /// Reads `texel` on a worker thread; false when no thread could start
    #[cfg(not(target_arch = "wasm32"))]
    fn spawn(shared: Arc<Mutex<Probed>>, image: Arc<MaterialImage>, texel: [u32; 2], wake: impl FnOnce() + Send + 'static) -> bool {
        std::thread::Builder::new()
            .name("material-texel-probe".into())
            .spawn(move || {
                let mut pixel = [[0.0; 4]];
                let read = image.plane.read_texels(&[texel], &mut pixel, None);
                let mut probed = shared.lock().unwrap_or_else(PoisonError::into_inner);
                // A result for an image the view no longer shows is dropped
                if probed.holds(&image) {
                    probed.pending.retain(|at| *at != texel);
                    if probed.texels.len() >= KEPT_TEXELS {
                        probed.texels.remove(0);
                    }
                    probed.texels.push((texel, read.map(|_| pixel[0])));
                }
                drop(probed);
                wake();
            })
            .is_ok()
    }

    /// The browser has no worker threads here; its images are never resident on a device
    #[cfg(target_arch = "wasm32")]
    fn spawn(_: Arc<Mutex<Probed>>, _: Arc<MaterialImage>, _: [u32; 2], _: impl FnOnce() + Send + 'static) -> bool {
        false
    }

    /// Forgets every texel, as the view does when it shows nothing
    pub(super) fn clear(&self) {
        *self.shared.lock().unwrap_or_else(PoisonError::into_inner) = Probed::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use materialcraft_engine::core::OutputFormat;
    use materialcraft_engine::image::{Image, Kind};
    use materialcraft_engine::nodes::atomic::MaterialPlane;

    /// A device plane that counts what is read from it
    #[derive(Default)]
    struct CountingPlane {
        downloads: AtomicUsize,
        texels: AtomicUsize,
    }

    impl MaterialPlane for CountingPlane {
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn download(&self) -> Option<Image> {
            self.downloads.fetch_add(1, Ordering::Relaxed);
            Some(Image::filled(4, 4, Kind::Color, [0.0; 4]))
        }

        fn read_texels(&self, texels: &[[u32; 2]], pixels: &mut [[f32; 4]], _: Option<&std::sync::atomic::AtomicBool>) -> Option<u64> {
            self.texels.fetch_add(texels.len(), Ordering::Relaxed);
            for (pixel, &[x, y]) in pixels.iter_mut().zip(texels) {
                *pixel = [x as f32 / 4.0, y as f32 / 4.0, 0.5, 1.0];
            }
            Some(texels.len() as u64 * 8)
        }

        fn bytes(&self) -> u64 {
            4 * 4 * 8
        }
    }

    #[test]
    fn a_pixel_readout_reads_one_texel_and_never_the_whole_image() {
        let plane = Arc::new(CountingPlane::default());
        let image = Arc::new(MaterialImage::new([4, 4], Kind::Color, OutputFormat::U16, Arc::clone(&plane) as Arc<dyn MaterialPlane>, || None));
        let probe = TexelProbe::default();
        let (sender, arrived) = std::sync::mpsc::channel();

        assert_eq!(probe.read(&image, [3, 1], move || sender.send(()).unwrap()), TexelRead::Pending);
        arrived.recv().unwrap();

        assert_eq!(probe.read(&image, [3, 1], || {}), TexelRead::Ready([0.75, 0.25, 0.5, 1.0]));
        assert_eq!(plane.texels.load(Ordering::Relaxed), 1, "the answer is kept for the next pass");
        assert_eq!(plane.downloads.load(Ordering::Relaxed), 0);
        assert!(image.ready_host().is_none());
    }
}
