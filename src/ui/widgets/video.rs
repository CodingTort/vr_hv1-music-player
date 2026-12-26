//! Draws the music video. The decoded picture goes to the graphics card as
//! it is (brightness and colour planes); a small shader turns it into RGB
//! and rounds the corners, so the processor only copies.

use std::sync::Arc;

use iced::mouse;
use iced::wgpu;
use iced::widget::shader::{self, Action, Pipeline, Primitive, Viewport};
use iced::{window, Event, Rectangle};

use crate::app::Message;
use crate::video::{Frame, Screen};

pub struct Video {
    pub screen: Arc<Screen>,
    pub radius: f32,
}

impl shader::Program<Message> for Video {
    type State = ();
    type Primitive = Picture;

    fn update(&self, _state: &mut (), event: &Event, _bounds: Rectangle, _cursor: mouse::Cursor) -> Option<Action<Message>> {
        let Event::Window(window::Event::RedrawRequested(now)) = event else { return None };
        let wait = self.screen.tick();
        if let Some(e) = self.screen.take_error() {
            return Some(Action::publish(Message::VideoFailed(e)));
        }
        wait.map(|w| Action::request_redraw_at(*now + w))
    }

    fn draw(&self, _state: &(), _cursor: mouse::Cursor, _bounds: Rectangle) -> Picture {
        Picture { frame: self.screen.shown(), radius: self.radius }
    }
}

#[derive(Debug)]
pub struct Picture {
    frame: Option<Arc<Frame>>,
    radius: f32,
}

pub struct Renderer {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    /// The textures on the card, their size, and which frame is in them.
    planes: Option<Planes>,
    srgb: bool,
}

struct Planes {
    size: (u32, u32),
    serial: u64,
    y: wgpu::Texture,
    uv: wgpu::Texture,
    bind: wgpu::BindGroup,
}

impl Pipeline for Renderer {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("video"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("video"),
            entries: &[
                texture(0),
                texture(1),
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("video"), bind_group_layouts: &[&layout], push_constant_ranges: &[] });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("video"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vertex"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor { label: Some("video"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Renderer { pipeline, layout, sampler, uniforms, planes: None, srgb: format.is_srgb() }
    }
}

impl Renderer {
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame) {
        let size = (frame.width, frame.height);
        if self.planes.as_ref().is_none_or(|p| p.size != size) {
            let texture = |format, w, h| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("video"),
                    size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            };
            let y = texture(wgpu::TextureFormat::R8Unorm, size.0, size.1);
            let uv = texture(wgpu::TextureFormat::Rg8Unorm, size.0 / 2, size.1 / 2);
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("video"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&y.create_view(&Default::default())) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&uv.create_view(&Default::default())) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 3, resource: self.uniforms.as_entire_binding() },
                ],
            });
            self.planes = Some(Planes { size, serial: 0, y, uv, bind });
        }
        let Some(p) = self.planes.as_mut().filter(|p| p.serial != frame.serial) else { return };
        let (w, h) = size;
        let split = (w * h) as usize;
        let write = |texture: &wgpu::Texture, data: &[u8], width: u32, height: u32| {
            queue.write_texture(
                texture.as_image_copy(),
                data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w), rows_per_image: Some(height) },
                wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            );
        };
        write(&p.y, &frame.data[..split], w, h);
        write(&p.uv, &frame.data[split..], w / 2, h / 2);
        p.serial = frame.serial;
    }
}

impl Primitive for Picture {
    type Pipeline = Renderer;

    fn prepare(&self, r: &mut Renderer, device: &wgpu::Device, queue: &wgpu::Queue, bounds: &Rectangle, viewport: &Viewport) {
        let Some(frame) = &self.frame else {
            r.planes = None; // the video was turned off: give the memory back
            return;
        };
        r.upload(device, queue, frame);
        let scale = viewport.scale_factor();
        let u = [bounds.width * scale, bounds.height * scale, self.radius * scale, r.srgb as u32 as f32];
        let bytes: Vec<u8> = u.iter().flat_map(|v| v.to_ne_bytes()).collect();
        queue.write_buffer(&r.uniforms, 0, &bytes);
    }

    fn draw(&self, r: &Renderer, pass: &mut wgpu::RenderPass<'_>) -> bool {
        if let (Some(_), Some(p)) = (&self.frame, &r.planes) {
            pass.set_pipeline(&r.pipeline);
            pass.set_bind_group(0, &p.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        true
    }
}

const SHADER: &str = r#"
struct Out { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
struct Uniforms { size: vec2<f32>, radius: f32, srgb: f32 }

@group(0) @binding(0) var luma: texture_2d<f32>;
@group(0) @binding(1) var chroma: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;
@group(0) @binding(3) var<uniform> u: Uniforms;

// One triangle that covers the whole area.
@vertex fn vertex(@builtin(vertex_index) i: u32) -> Out {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Out(vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0), uv);
}

@fragment fn fragment(in: Out) -> @location(0) vec4<f32> {
    // BT.709, limited range: how YouTube's videos are stored.
    let y = (textureSample(luma, smooth_sampler, in.uv).r - 0.0627451) * 1.1643836;
    let c = (textureSample(chroma, smooth_sampler, in.uv).rg - vec2<f32>(0.5019608)) * 1.1383929;
    var rgb = clamp(vec3<f32>(y + 1.5748 * c.y, y - 0.1873 * c.x - 0.4681 * c.y, y + 1.8556 * c.x), vec3<f32>(0.0), vec3<f32>(1.0));
    if (u.srgb > 0.5) {
        rgb = select(pow((rgb + 0.055) / 1.055, vec3<f32>(2.4)), rgb / 12.92, rgb <= vec3<f32>(0.04045));
    }
    // Rounded corners, smoothed over a pixel.
    let from_edge = abs(in.uv * u.size - u.size * 0.5) - (u.size * 0.5 - vec2<f32>(u.radius));
    let outside = length(max(from_edge, vec2<f32>(0.0))) + min(max(from_edge.x, from_edge.y), 0.0) - u.radius;
    return vec4<f32>(rgb, clamp(0.5 - outside, 0.0, 1.0));
}
"#;
