//! Real backdrop-blur glass (dual-Kawase). Requires the vendored iced_wgpu patch:
//! the surface must allow COPY_SRC and `iced_wgpu::primitive::frame_texture()` must exist.
//!
//! The panel must sit in a later iced layer than the content it blurs
//! (e.g. a later child of `stack!`), and be fully on screen.

use std::sync::atomic::{AtomicUsize, Ordering};

use bytemuck::{Pod, Zeroable};
use iced::widget::shader::{self, Viewport};
use iced::{mouse, Rectangle};
use lb_design::tokens::radius::{CORNER_EXTENT, SQUIRCLE_N};
use lb_design::tokens::{Material, Theme, Tokens};

/// Program for `iced::widget::shader(Glass::new(..))`.
#[derive(Clone, Debug)]
pub struct Glass {
    pub material: Material,
    pub theme: Theme,
    /// Design-token radius (scaled by CORNER_EXTENT like squircles).
    pub radius: f32,
}

impl Glass {
    pub fn new(material: Material, theme: Theme, radius: f32) -> Self {
        Self {
            material,
            theme,
            radius,
        }
    }
}

impl<Message> shader::Program<Message> for Glass {
    type State = ();
    type Primitive = GlassPrimitive;

    fn draw(
        &self,
        _state: &Self::State,
        _cursor: mouse::Cursor,
        _bounds: Rectangle,
    ) -> Self::Primitive {
        let spec = self.material.spec(self.theme);
        let bg = Tokens::for_theme(self.theme).background;
        GlassPrimitive {
            blur: spec.blur,
            saturation: spec.saturation,
            highlight: spec.highlight,
            tint: [
                bg.r as f32 / 255.0,
                bg.g as f32 / 255.0,
                bg.b as f32 / 255.0,
                spec.tint_alpha,
            ],
            radius: self.radius * CORNER_EXTENT,
            slot: AtomicUsize::new(0),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    rect: [f32; 4],
    tex: [f32; 4],
    tint: [f32; 4],
    offset: f32,
    saturation: f32,
    highlight: f32,
    radius: f32,
    n: f32,
    srgb: f32,
    scale: f32,
    _pad: f32,
}

#[derive(Clone, Copy)]
enum Kind {
    Down,
    Up,
}

struct Slot {
    key: (u32, u32, u32),
    origin: [u32; 2],
    size: [u32; 2],
    textures: Vec<wgpu::Texture>,
    views: Vec<wgpu::TextureView>,
    uniform: wgpu::Buffer,
    /// (kind, destination level, bind group sampling the source level)
    passes: Vec<(Kind, usize, wgpu::BindGroup)>,
    composite: wgpu::BindGroup,
}

pub struct GlassPipeline {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    slots: Vec<Option<Slot>>,
    next: usize,
}

impl GlassPipeline {
    fn build_slot(&self, device: &wgpu::Device, w: u32, h: u32, levels: u32) -> Slot {
        let mut textures = Vec::new();
        let mut views = Vec::new();
        for k in 0..=levels {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("halo.glass.level"),
                size: wgpu::Extent3d {
                    width: (w >> k).max(1),
                    height: (h >> k).max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            views.push(texture.create_view(&wgpu::TextureViewDescriptor::default()));
            textures.push(texture);
        }

        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("halo.glass.params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("halo.glass.bind"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: uniform.as_entire_binding(),
                    },
                ],
            })
        };

        let lv = levels as usize;
        let mut passes = Vec::new();
        for (i, view) in views.iter().enumerate().take(lv) {
            passes.push((Kind::Down, i + 1, bind(view)));
        }
        for k in (2..=lv).rev() {
            passes.push((Kind::Up, k - 1, bind(&views[k])));
        }
        let composite = bind(&views[1]);

        Slot {
            key: (w, h, levels),
            origin: [0, 0],
            size: [w, h],
            textures,
            views,
            uniform,
            passes,
            composite,
        }
    }
}

fn make_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    fs: &str,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("halo.glass.pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fs),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

impl shader::Pipeline for GlassPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("halo.glass.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/glass.wgsl").into()),
        });

        let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("halo.glass.bgl"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(
                    2,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("halo.glass.layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("halo.glass.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Self {
            format,
            down: make_pipeline(device, &module, &pipeline_layout, "fs_down", format, None),
            up: make_pipeline(device, &module, &pipeline_layout, "fs_up", format, None),
            composite: make_pipeline(
                device,
                &module,
                &pipeline_layout,
                "fs_composite",
                format,
                Some(wgpu::BlendState::ALPHA_BLENDING),
            ),
            layout,
            sampler,
            slots: Vec::new(),
            next: 0,
        }
    }

    fn trim(&mut self) {
        self.next = 0;
    }
}

#[derive(Debug)]
pub struct GlassPrimitive {
    blur: f32,
    saturation: f32,
    highlight: f32,
    tint: [f32; 4],
    radius: f32,
    slot: AtomicUsize,
}

impl shader::Primitive for GlassPrimitive {
    type Pipeline = GlassPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let idx = pipeline.next;
        pipeline.next += 1;
        self.slot.store(idx, Ordering::Relaxed);

        let scale = viewport.scale_factor();
        let w = (bounds.width * scale).ceil().max(1.0) as u32 + 2;
        let h = (bounds.height * scale).ceil().max(1.0) as u32 + 2;
        let ox = (bounds.x * scale).floor().max(0.0) as u32;
        let oy = (bounds.y * scale).floor().max(0.0) as u32;
        let levels: u32 = if self.blur <= 20.0 { 2 } else { 3 };

        if pipeline.slots.len() <= idx {
            pipeline.slots.resize_with(idx + 1, || None);
        }
        let key = (w, h, levels);
        if pipeline.slots[idx].as_ref().is_none_or(|s| s.key != key) {
            let slot = pipeline.build_slot(device, w, h, levels);
            pipeline.slots[idx] = Some(slot);
        }
        let srgb = pipeline.format.is_srgb();

        if let Some(slot) = pipeline.slots[idx].as_mut() {
            slot.origin = [ox, oy];
            slot.size = [w, h];
            let params = Params {
                rect: [
                    bounds.x * scale,
                    bounds.y * scale,
                    bounds.width * scale,
                    bounds.height * scale,
                ],
                tex: [ox as f32, oy as f32, w as f32, h as f32],
                tint: self.tint,
                offset: ((self.blur * scale) / ((1u32 << (levels + 1)) as f32)).clamp(0.75, 4.0),
                saturation: self.saturation,
                highlight: self.highlight,
                radius: self.radius * scale,
                n: SQUIRCLE_N,
                srgb: if srgb { 1.0 } else { 0.0 },
                scale,
                _pad: 0.0,
            };
            queue.write_buffer(&slot.uniform, 0, bytemuck::bytes_of(&params));
        }
    }

    fn render(
        &self,
        pipeline: &Self::Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip: &Rectangle<u32>,
    ) {
        let Some(slot) = pipeline
            .slots
            .get(self.slot.load(Ordering::Relaxed))
            .and_then(|s| s.as_ref())
        else {
            return;
        };
        let Some(frame) = iced_wgpu::primitive::frame_texture() else {
            return;
        };
        if frame.format() != pipeline.format
            || clip.width == 0
            || clip.height == 0
            || clip.x + clip.width > frame.width()
            || clip.y + clip.height > frame.height()
        {
            return;
        }
        let dx = clip.x.saturating_sub(slot.origin[0]);
        let dy = clip.y.saturating_sub(slot.origin[1]);
        if dx + clip.width > slot.size[0] || dy + clip.height > slot.size[1] {
            return;
        }

        // 1. Copy what is already drawn under the panel.
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &frame,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: clip.x,
                    y: clip.y,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &slot.textures[0],
                mip_level: 0,
                origin: wgpu::Origin3d { x: dx, y: dy, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: clip.width,
                height: clip.height,
                depth_or_array_layers: 1,
            },
        );

        // 2. Dual-Kawase down then up.
        for (kind, dst, bind_group) in &slot.passes {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("halo.glass.blur"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &slot.views[*dst],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(match kind {
                Kind::Down => &pipeline.down,
                Kind::Up => &pipeline.up,
            });
            pass.set_bind_group(0, bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        // 3. Composite the blurred backdrop + tint + highlight onto the frame.
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("halo.glass.composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_scissor_rect(clip.x, clip.y, clip.width, clip.height);
        pass.set_pipeline(&pipeline.composite);
        pass.set_bind_group(0, &slot.composite, &[]);
        pass.draw(0..3, 0..1);
    }
}
