//! Renders all forecast icons into one GPU texture sheet via Vello and hands
//! regions of it to the map. Vello writes straight alpha, so a second pass
//! premultiplies into the texture the map copies from.

use std::any::Any;
use std::sync::{Arc, Weak};

use mln_engine::image::ImageFrame;
use mln_engine::target::Device as MapDevice;
use mln_gfx::Size;
use mln_gfx::gpu::TextureRegion;
use mln_webgpu::{Device, WebGpuImage};
use velato::vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene};
use velato::{Composition, RenderSink};
use vello_cpu::kurbo::{Affine, Rect};

type Source = dyn Any + Send + Sync;

const PREMULTIPLY: &str = "
@group(0) @binding(0) var drawn: texture_2d<f32>;

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fragment(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let color = textureLoad(drawn, vec2<i32>(at.xy), 0);
    return vec4<f32>(color.rgb * color.a, color.a);
}
";

struct Buffer {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    frame: Weak<Source>,
}

pub(super) struct Painter {
    map_device: MapDevice,
    device: Device,
    #[cfg(target_os = "macos")]
    metal: Option<metal::Sync>,
    renderer: Renderer,
    scene: Scene,
    /// Vello's straight-alpha output texture view.
    drawn: wgpu::TextureView,
    premultiply: wgpu::RenderPipeline,
    source: wgpu::BindGroup,
    buffers: Vec<Buffer>,
    columns: u32,
    side: u32,
    width: u32,
    height: u32,
}

impl Painter {
    /// Creates a GPU sheet painter for `map_device`, or `None` when Vello
    /// cannot share textures with it.
    pub(super) fn new(map_device: &MapDevice, count: usize, side: u32) -> Option<Self> {
        #[cfg(target_os = "macos")]
        let mut metal = None;
        let device = match map_device {
            MapDevice::WebGpu(device) => device.clone(),
            #[cfg(target_os = "macos")]
            MapDevice::Metal(device) => {
                let (producer, sync) = metal::producer(device)?;
                metal = Some(sync);
                producer
            }
            _ => return None,
        };
        let columns = (count as f64).sqrt().ceil().max(1.0) as u32;
        let rows = (count as u32).div_ceil(columns).max(1);
        let (width, height) = (columns * side, rows * side);

        let options = RendererOptions { antialiasing_support: AaSupport::area_only(), ..Default::default() };
        let renderer = Renderer::new(device.device(), options)
            .map_err(|error| tracing::warn!(target: "mln_example::lab", %error, "Cannot initialize Vello"))
            .ok()?;
        let gpu = device.device();
        let drawn =
            texture(gpu, width, height, wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING)
                .create_view(&wgpu::TextureViewDescriptor::default());
        let module = gpu.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Premultiply"),
            source: wgpu::ShaderSource::Wgsl(PREMULTIPLY.into()),
        });
        let premultiply = gpu.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Premultiply"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let source = gpu.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Premultiply"),
            layout: &premultiply.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&drawn) }],
        });
        Some(Self {
            map_device: map_device.clone(),
            device,
            #[cfg(target_os = "macos")]
            metal,
            renderer,
            scene: Scene::new(),
            drawn,
            premultiply,
            source,
            buffers: Vec::new(),
            columns,
            side,
            width,
            height,
        })
    }

    pub(super) fn matches(&self, device: &MapDevice) -> bool {
        match (&self.map_device, device) {
            (MapDevice::WebGpu(a), MapDevice::WebGpu(b)) => a.device() == b.device(),
            #[cfg(target_os = "macos")]
            (MapDevice::Metal(a), MapDevice::Metal(b)) => {
                mln_mtl::objc2::rc::Retained::as_ptr(a.device()) == mln_mtl::objc2::rc::Retained::as_ptr(b.device())
            }
            _ => false,
        }
    }

    /// Renders every loaded icon into one sheet texture and returns one
    /// [`ImageFrame`] per loaded ID referencing its cell in that texture.
    pub(super) fn render_frames<'a>(
        &mut self,
        ids: &'a [String],
        compositions: &[Option<Composition>],
        velato: &mut velato::Renderer,
        seconds: f64,
    ) -> Option<Vec<(&'a str, ImageFrame)>> {
        let index = if let Some(index) = self.buffers.iter().position(|buffer| buffer.frame.strong_count() == 0) {
            index
        } else {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
            let texture = texture(self.device.device(), self.width, self.height, usage);
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.buffers.push(Buffer { texture, view, frame: Weak::<()>::new() });
            self.buffers.len() - 1
        };
        let (columns, side) = (self.columns, self.side);
        let cell = |i: usize| (i as u32 % columns * side, i as u32 / columns * side);
        self.scene.reset();
        for (i, composition) in compositions.iter().enumerate() {
            let Some(composition) = composition else { continue };
            let (x, y) = cell(i);
            let square = Rect::from_origin_size((f64::from(x), f64::from(y)), (f64::from(side), f64::from(side)));
            RenderSink::push_clip_layer(&mut self.scene, Affine::IDENTITY, &square);
            super::draw_icon(
                velato,
                composition,
                seconds,
                Affine::translate((f64::from(x), f64::from(y))),
                &mut self.scene,
            );
            RenderSink::pop_layer(&mut self.scene);
        }
        let target = &mut self.buffers[index];
        self.renderer
            .render_to_texture(
                self.device.device(),
                self.device.queue(),
                &self.scene,
                &self.drawn,
                &RenderParams {
                    base_color: velato::vello::peniko::Color::TRANSPARENT,
                    width: self.width,
                    height: self.height,
                    antialiasing_method: AaConfig::Area,
                },
            )
            .map_err(|error| tracing::warn!(target: "mln_example::lab", %error, "Cannot draw dynamic images"))
            .ok()?;

        let mut encoder = self.device.device().create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Premultiply"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.premultiply);
            pass.set_bind_group(0, &self.source, &[]);
            pass.draw(0..3, 0..1);
        }
        self.device.queue().submit([encoder.finish()]);

        let source: Arc<Source> = match &self.map_device {
            MapDevice::WebGpu(_) => Arc::new(WebGpuImage::new(&self.device, target.texture.clone())),
            #[cfg(target_os = "macos")]
            MapDevice::Metal(_) => Arc::new(self.metal.as_mut()?.publish(&self.device, &target.texture)?),
            _ => return None,
        };
        target.frame = Arc::downgrade(&source);
        let frames = ids
            .iter()
            .zip(compositions)
            .enumerate()
            .filter_map(|(i, (id, comp))| {
                comp.as_ref()?;
                let (x, y) = cell(i);
                let region = TextureRegion { x, y, size: Size::new(side, side) };
                Some((id.as_str(), ImageFrame::Texture { source: Arc::clone(&source), region }))
            })
            .collect();
        Some(frames)
    }
}

fn texture(device: &wgpu::Device, width: u32, height: u32, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Dynamic image sheet"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage,
        view_formats: &[],
    })
}

#[cfg(target_os = "macos")]
mod metal {
    #![expect(unsafe_code, reason = "Access the Metal objects retained by wgpu")]
    use mln_mtl::objc2::rc::Retained;
    use mln_mtl::objc2::runtime::ProtocolObject;
    use mln_mtl::objc2_metal::{MTLCommandBuffer, MTLCommandQueue, MTLDevice, MTLEvent};
    use mln_mtl::{Device, MetalImage};
    use wgpu::hal::api::Metal;

    pub(super) struct Sync {
        event: Retained<ProtocolObject<dyn MTLEvent>>,
        value: u64,
    }

    pub(super) fn producer(device: &Device) -> Option<(mln_webgpu::Device, Sync)> {
        let producer = mln_webgpu::Device::new(None).ok()?;
        // SAFETY: compare borrowed device identities without modifying either.
        let same =
            unsafe { producer.device().as_hal::<Metal>() }?.raw_device().registryID() == device.device().registryID();
        if !same {
            return None;
        }
        let event = device.device().newEvent()?;
        Some((producer, Sync { event, value: 0 }))
    }

    impl Sync {
        pub(super) fn publish(&mut self, producer: &mln_webgpu::Device, texture: &wgpu::Texture) -> Option<MetalImage> {
            // SAFETY: the texture stays alive in the pool and MetalImage
            // retains it. Vello is the queue's only producer, so signaling
            // after its submission orders the map's blit after it.
            let raw = unsafe { texture.as_hal::<Metal>() }?;
            let queue = unsafe { producer.queue().as_hal::<Metal>() }?;
            let mut image = MetalImage::new(raw.raw_handle()).ok()?;
            self.value += 1;
            let command = queue.as_raw().commandBuffer()?;
            command.encodeSignalEvent_value(&self.event, self.value);
            command.commit();
            image.wait_for(&self.event, self.value);
            Some(image)
        }
    }
}
