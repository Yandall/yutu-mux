//! Video surface: draws the music video's latest frame, letterboxed on
//! black, and keeps its window redrawing while it is on screen (frames
//! arrive from the video engine's thread, not as messages, so no view
//! rebuild happens per frame: only a redraw).
//!
//! Frames go straight to one GPU texture per window (a wgpu shader
//! primitive), overwritten in place when a new frame lands. Drawing
//! them as images instead (a new image handle per frame) churned
//! iced's image atlas: at 720p and up two frames no longer share an
//! atlas layer, so it grew and copied layers every frame and some
//! frames sampled half-copied layers, a visible dim flicker.
//! Without wgpu (the tiny-skia fallback) the box stays black.

use iced::wgpu;
use iced::widget::shader::{self, Viewport};
use iced::{mouse, Element, Length, Rectangle, Size};
use std::sync::Arc;
use yutu_player::{FrameSlot, VideoFrame};

/// Redraw cadence while the picture shows (frames are 24 to 60 fps).
const REDRAW: std::time::Duration = std::time::Duration::from_millis(16);

/// Largest rect of the frame's aspect inside `bounds`, centered.
pub(crate) fn letterbox(bounds: Rectangle, frame: Size) -> Rectangle {
    if frame.width <= 0.0 || frame.height <= 0.0 || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return bounds;
    }
    let scale = (bounds.width / frame.width).min(bounds.height / frame.height);
    let (w, h) = (frame.width * scale, frame.height * scale);
    Rectangle {
        x: bounds.x + (bounds.width - w) / 2.0,
        y: bounds.y + (bounds.height - h) / 2.0,
        width: w,
        height: h,
    }
}

/// The video at a size: the shader widget over the slot's frames.
pub(crate) struct VideoSurface {
    frames: Arc<FrameSlot>,
    width: Length,
    height: Length,
    radius: f32,
}

impl VideoSurface {
    pub(crate) fn new(frames: Arc<FrameSlot>, width: Length, height: Length, radius: f32) -> Self {
        Self {
            frames,
            width,
            height,
            radius,
        }
    }
}

impl<'a, Message: 'a> From<VideoSurface> for Element<'a, Message> {
    fn from(surface: VideoSurface) -> Self {
        let (w, h) = (surface.width, surface.height);
        iced::widget::shader(VideoProgram {
            frames: surface.frames,
            radius: surface.radius,
        })
        .width(w)
        .height(h)
        .into()
    }
}

struct VideoProgram {
    frames: Arc<FrameSlot>,
    radius: f32,
}

impl<Message> shader::Program<Message> for VideoProgram {
    type State = ();
    type Primitive = VideoPrimitive;

    fn update(
        &self,
        _state: &mut (),
        event: &iced::Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<shader::Action<Message>> {
        match event {
            iced::Event::Window(iced::window::Event::RedrawRequested(now)) => {
                Some(shader::Action::request_redraw_at(*now + REDRAW))
            }
            _ => None,
        }
    }

    fn draw(&self, _state: &(), _cursor: mouse::Cursor, _bounds: Rectangle) -> VideoPrimitive {
        VideoPrimitive {
            // The slot's address tells engines apart (a quality switch
            // swaps in a new engine whose serials start over).
            key: (Arc::as_ptr(&self.frames) as usize, self.frames.serial()),
            // A cheap clone: the pixels are shared bytes.
            frame: self.frames.frame(),
            radius: self.radius,
        }
    }
}

/// One draw of the video: the frame to show (uploaded only when its
/// serial is new for this window) and the corner radius.
pub(crate) struct VideoPrimitive {
    /// Frame identity: (frame slot, serial in that slot).
    key: (usize, u64),
    frame: Option<VideoFrame>,
    radius: f32,
}

impl std::fmt::Debug for VideoPrimitive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoPrimitive")
            .field("key", &self.key)
            .field("frame", &self.frame.as_ref().map(|f| (f.width, f.height)))
            .finish()
    }
}

/// Shader uniforms (32 bytes): surface size, corner radius, frame
/// flag, then the letterboxed frame rect, all in physical pixels.
fn uniforms(size: Size, radius: f32, has_frame: bool, rect: Rectangle) -> [u8; 32] {
    let vals = [
        size.width,
        size.height,
        radius,
        if has_frame { 1.0 } else { 0.0 },
        rect.x,
        rect.y,
        rect.width,
        rect.height,
    ];
    let mut out = [0u8; 32];
    for (chunk, v) in out.as_chunks_mut::<4>().0.iter_mut().zip(vals) {
        chunk.copy_from_slice(&v.to_ne_bytes());
    }
    out
}

impl shader::Primitive for VideoPrimitive {
    type Pipeline = VideoPipeline;

    fn prepare(
        &self,
        pipeline: &mut VideoPipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let scale = viewport.scale_factor();
        let size = Size::new(bounds.width * scale, bounds.height * scale);
        let frame = self.frame.as_ref().filter(|f| f.width > 0 && f.height > 0);
        if let Some(f) = frame {
            pipeline.upload(device, queue, self.key, f);
        }
        let rect = frame.map_or(Rectangle::with_size(size), |f| {
            letterbox(
                Rectangle::with_size(size),
                Size::new(f.width as f32, f.height as f32),
            )
        });
        queue.write_buffer(
            &pipeline.uniforms,
            0,
            &uniforms(size, self.radius * scale, frame.is_some(), rect),
        );
    }

    fn draw(&self, pipeline: &VideoPipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &pipeline.bind_group, &[]);
        pass.draw(0..4, 0..1);
        true
    }
}

/// Per-window GPU state: the pipeline and the one frame texture.
pub(crate) struct VideoPipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    texture_format: wgpu::TextureFormat,
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    /// Identity of the frame in the texture.
    uploaded: Option<(usize, u64)>,
}

const SHADER: &str = r"
struct Params {
    size: vec2<f32>,
    radius: f32,
    has_frame: f32,
    frame: vec4<f32>,
};

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) px: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Out {
    let uv = vec2<f32>(f32(i & 1u), f32((i >> 1u) & 1u));
    var o: Out;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.px = uv * p.size;
    return o;
}

// Coverage of the rounded box at `px` (antialiased edge).
fn rounded(px: vec2<f32>, size: vec2<f32>, r: f32) -> f32 {
    let half = size * 0.5;
    let rr = min(r, min(half.x, half.y));
    let q = abs(px - half) - (half - vec2<f32>(rr));
    let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - rr;
    return clamp(0.5 - d, 0.0, 1.0);
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    let a = rounded(in.px, p.size, p.radius);
    let f = p.frame;
    let uv = (in.px - f.xy) / f.zw;
    let inside = p.has_frame > 0.5 && all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
    let c = textureSampleLevel(tex, samp, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
    return vec4<f32>(select(vec3<f32>(0.0), c, inside), a);
}
";

impl shader::Pipeline for VideoPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("yutu video layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(32),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("yutu video pipeline layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("yutu video shader"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("yutu video pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[],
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
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("yutu video sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("yutu video uniforms"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Frames are sRGB encoded: an sRGB texture decodes them for an
        // sRGB target (as iced's own images do), else stays raw.
        let texture_format = if format.is_srgb() {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let texture = frame_texture(device, texture_format, 1, 1);
        let bind_group = bind(device, &layout, &uniforms, &texture, &sampler);
        Self {
            pipeline,
            layout,
            sampler,
            uniforms,
            texture_format,
            texture,
            bind_group,
            uploaded: None,
        }
    }
}

impl VideoPipeline {
    /// Write a new frame into the texture (recreated only when the
    /// frame size changes).
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: (usize, u64),
        f: &VideoFrame,
    ) {
        if self.uploaded == Some(key) {
            return;
        }
        let expected = f.width as usize * f.height as usize * 4;
        if f.pixels.len() < expected {
            return;
        }
        if self.texture.width() != f.width || self.texture.height() != f.height {
            self.texture = frame_texture(device, self.texture_format, f.width, f.height);
            self.bind_group = bind(
                device,
                &self.layout,
                &self.uniforms,
                &self.texture,
                &self.sampler,
            );
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &f.pixels[..expected],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(f.width * 4),
                rows_per_image: Some(f.height),
            },
            wgpu::Extent3d {
                width: f.width,
                height: f.height,
                depth_or_array_layers: 1,
            },
        );
        self.uploaded = Some(key);
    }
}

fn frame_texture(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("yutu video frame"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniforms: &wgpu::Buffer,
    texture: &wgpu::Texture,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("yutu video bind group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterbox_fits_and_centers() {
        let wide = letterbox(
            Rectangle::new([0.0, 0.0].into(), Size::new(400.0, 400.0)),
            Size::new(1280.0, 720.0),
        );
        assert_eq!((wide.width, wide.height), (400.0, 225.0));
        assert_eq!((wide.x, wide.y), (0.0, 87.5));
        let tall = letterbox(
            Rectangle::new([10.0, 0.0].into(), Size::new(320.0, 90.0)),
            Size::new(1280.0, 720.0),
        );
        assert_eq!((tall.width, tall.height), (160.0, 90.0));
        assert_eq!(tall.x, 90.0);
    }

    #[test]
    fn uniforms_pack_in_shader_order() {
        let bytes = uniforms(
            Size::new(640.0, 360.0),
            8.0,
            true,
            Rectangle::new([0.0, 10.0].into(), Size::new(640.0, 340.0)),
        );
        let read = |i: usize| f32::from_ne_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(
            (0..8).map(read).collect::<Vec<_>>(),
            vec![640.0, 360.0, 8.0, 1.0, 0.0, 10.0, 640.0, 340.0]
        );
    }

    /// The WGSL parses and validates (naga, no GPU needed).
    #[test]
    fn shader_is_valid_wgsl() {
        let module = naga::front::wgsl::parse_str(SHADER).expect("parse");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("valid");
    }
}
