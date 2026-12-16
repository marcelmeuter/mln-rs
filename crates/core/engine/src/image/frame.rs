//! Frames of a dynamic style image. A map and its renderers share the
//! latest frame until the next publication or a change of registration.

use std::any::Any;
use std::sync::Arc;

use mln_style::bitmap::PremultipliedImage;
use mln_style::hash::HashMap;
use mln_style::size::Size;

/// One immutable frame, in premultiplied RGBA8 with the top row first.
pub enum ImageFrame {
    Pixels(PremultipliedImage),
    /// A region of a native texture on the rendering device. Use the
    /// backend's `MetalImage`, `VulkanImage`, `GlImage`, `D3d12Image` or
    /// `WebGpuImage` for `source`. Its synchronization and ownership rules
    /// apply until the last use, including while the image is paused.
    ///
    /// Several frames can share one allocation with different regions.
    /// Publication validates the size. The renderer checks compatibility
    /// with its device and the bounds of each copy when drawing.
    Texture {
        source: Arc<dyn Any + Send + Sync>,
        region: mln_gfx::gpu::TextureRegion,
    },
}

impl ImageFrame {
    pub(crate) fn size(&self) -> Size {
        match self {
            Self::Pixels(image) => image.size,
            Self::Texture { region, .. } => Size::new(region.size.width, region.size.height),
        }
    }
}

/// One snapshot shared by every consumer in a render update.
pub type ImageFrames = HashMap<String, Arc<ImageFrame>>;
