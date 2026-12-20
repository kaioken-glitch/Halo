//! Instanced squircle renderer, exposed as an iced `shader` widget.
//!
//! One `Layer` draws many squircles in a single draw call. Several layers can
//! coexist: each gets its own GPU slot per frame (slots reset in `Pipeline::trim`).

use std::sync::atomic::{AtomicUsize, Ordering};

use bytemuck::{Pod, Zeroable};
use iced::widget::shader::{self, Viewport};
use iced::{mouse, Rectangle};

/// One squircle, in logical pixels relative to the widget's top-left.
#[derive(Clone, Copy, Debug)]
pub struct Squircle {
    pub rect: [f32; 4],
    pub radius: f32,
    pub n: f32,
    pub fill: [f32; 4],
    pub stroke: [f32; 4],
    pub stroke_width: f32,
}

impl Squircle {
    /// `radius` is the design-token radius; it is scaled by `CORNER_EXTENT`
    /// so the corner reads like a circular arc of the same nominal radius.
    pub fn new(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Self {
        Self {
            rect: [x, y, w, h],
            radius: radius * lb_design::tokens::radius::CORNER_EXTENT,
            n: lb_design::tokens::radius::SQUIRCLE_N,
            fill: [0.0; 4],
            stroke: [0.0; 4],
            stroke_width: 0.0,
        }
    }

    /// Straight (non-premultiplied) sRGB RGBA, 0..1.
    pub fn fill(mut self, rgba: [f32; 4]) -> Self {
        self.fill = rgba;
        self
    }

    /// Inner stroke, e.g. the 1px glass highlight (use on translucent materials).
    pub fn stroke(mut self, rgba: [f32; 4], width: f32) -> Self {
        self.stroke = rgba;
        self.stroke_width = width;
        self
    }
}

/// The iced `Program`: put it in `iced::widget::shader(Layer { items })`.
#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub items: Vec<Squircle>,
}

impl<Message> shader::Program<Message> for Layer {
    type State = ();
    type Primitive = SquircleLayer;

    fn draw(
        &self,
        _state: &Self::State,
        _cursor: mouse::Cursor,
        _bounds: Rectangle,
    ) -> Self::Primitive {
        SquircleLayer {
            items: self.items.clone(),
            slot: AtomicUsize::new(0),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Raw {
    rect: [f32; 4],
    fill: [f32; 4],
    stroke: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    size: [f32; 2],
    scale: f32,
    srgb: f32,
}

const ATTRS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
    0 => Float32x4,
    1 => Float32x4,
    2 => Float32x4,
    3 => Float32x4,
];

struct Slot {
    instances: wgpu::Buffer,
    capacity: usize,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    count: u32,
}

pub struct SurfacePipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    srgb: bool,
    slots: Vec<Slot>,
    next: usize,
}

impl SurfacePipeline {
    fn new_slot(&self, device: &wgpu::Device, capacity: usize) -> Slot {
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("halo.surface.instances"),
            size: (capacity * std::mem::size_of::<Raw>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("halo.surface.globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("halo.surface.bind_group"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Slot {
            instances,
            capacity,
            uniform,
            bind_group,
            count: 0,
        }
    }
}

impl shader::Pipeline for SurfacePipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("halo.surface.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/surface.wgsl").into()),
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("halo.surface.bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("halo.surface.layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("halo.surface.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Raw>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &ATTRS,
                }],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        Self {
            pipeline,
            layout,
            srgb: format.is_srgb(),
            slots: Vec::new(),
            next: 0,
        }
    }

    fn trim(&mut self) {
        // End of frame: slots are reused by the next frame's primitives.
        self.next = 0;
    }
}

#[derive(Debug)]
pub struct SquircleLayer {
    items: Vec<Squircle>,
    slot: AtomicUsize,
}

impl shader::Primitive for SquircleLayer {
    type Pipeline = SurfacePipeline;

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

        let need = self.items.len().max(16).next_power_of_two();
        if idx >= pipeline.slots.len() {
            let slot = pipeline.new_slot(device, need);
            pipeline.slots.push(slot);
        } else if pipeline.slots[idx].capacity < self.items.len() {
            pipeline.slots[idx] = pipeline.new_slot(device, need);
        }

        let raw: Vec<Raw> = self
            .items
            .iter()
            .map(|s| Raw {
                rect: s.rect,
                fill: s.fill,
                stroke: s.stroke,
                params: [s.radius, s.n, s.stroke_width, 0.0],
            })
            .collect();

        let globals = Globals {
            size: [bounds.width, bounds.height],
            scale: viewport.scale_factor(),
            srgb: if pipeline.srgb { 1.0 } else { 0.0 },
        };

        let slot = &mut pipeline.slots[idx];
        if !raw.is_empty() {
            queue.write_buffer(&slot.instances, 0, bytemuck::cast_slice(&raw));
        }
        slot.count = raw.len() as u32;
        queue.write_buffer(&slot.uniform, 0, bytemuck::bytes_of(&globals));
    }

    fn draw(&self, pipeline: &Self::Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let Some(slot) = pipeline.slots.get(self.slot.load(Ordering::Relaxed)) else {
            return true;
        };
        if slot.count == 0 {
            return true;
        }
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &slot.bind_group, &[]);
        pass.set_vertex_buffer(0, slot.instances.slice(..));
        pass.draw(0..6, 0..slot.count);
        true
    }
}
