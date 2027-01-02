//! Glass: a see-through box that blurs what is drawn under it (the
//! player bar, panels and menus, where the theme asks for it).
//!
//! Rules:
//! - Iced has no blur, so this is one wgpu primitive in a layer of its
//!   own: it copies the frame drawn so far around the box, shrinks the
//!   copy, blurs it in two passes and draws it back under the tint,
//!   rounded and outlined like any other box. The content goes in a
//!   later layer.
//! - Blur and tint mix in sRGB values, as CSS `backdrop-filter` does.
//! - Frames that cannot be read (some GL surfaces) get the tint alone,
//!   nearly solid. So does the software renderer.
//! - Cost is bounded: the copy shrinks with the blur, so the two passes
//!   run over a few thousand pixels whatever the radius.

use crate::painted::{layered, underlay, Painted};
use iced::advanced::Renderer as _;
use iced::wgpu;
use iced::widget::shader::{self, Viewport};
use iced::{Color, Element, Rectangle};
use std::collections::HashMap;

/// How a glass box looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Glass {
    /// Blur radius (the CSS number), in logical pixels.
    pub(crate) blur: f32,
    /// Color over the blur, its alpha how solid the box is.
    pub(crate) tint: Color,
    pub(crate) border: iced::Border,
}

/// Least tint where nothing can be blurred: text under the box must not
/// run into the text on it.
const PLAIN_ALPHA: f32 = 0.94;

/// Which box this is: its textures are kept from frame to frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Pane {
    PlayerBar,
    VideoBar,
    Library,
    Queue,
    LibraryFloating,
    QueueFloating,
    /// A popup menu, by its place.
    Menu(i32, i32),
}

/// `content` on a glass box as large as it is.
///
/// Without a look it draws nothing. The widget is the same one either
/// way, so a theme change keeps the content's state (its scroll).
pub(crate) fn glass<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    pane: Pane,
    look: Option<Glass>,
) -> Painted<'a, Message> {
    match look {
        Some(look) => layered(content, move |renderer, bounds| {
            draw(renderer, bounds, pane, look);
        }),
        None => underlay(content, |_, _| {}),
    }
}

/// Draw the box alone, in the current layer. What goes on it needs a
/// later layer.
pub(crate) fn draw(renderer: &mut iced::Renderer, bounds: Rectangle, pane: Pane, look: Glass) {
    match renderer {
        iced::Renderer::Primary(wgpu) => {
            use iced_wgpu::primitive::Renderer as _;
            wgpu.draw_primitive(bounds, GlassPrimitive { pane, look });
        }
        iced::Renderer::Secondary(_) => renderer.fill_quad(
            iced::advanced::renderer::Quad {
                bounds,
                border: look.border,
                ..Default::default()
            },
            Color {
                a: look.tint.a.max(PLAIN_ALPHA),
                ..look.tint
            },
        ),
    }
}

#[derive(Debug)]
struct GlassPrimitive {
    pane: Pane,
    look: Glass,
}

/// The blur's working size: pixels of the frame per pixel of the small
/// copy, and the blur's deviation in small pixels.
fn shrink(sigma: f32) -> (u32, f32) {
    let by = ((sigma / 3.0).round() as u32).clamp(1, 16);
    (by, sigma / by as f32)
}

/// The part of the frame read for a box: the box and what its blur
/// reaches, held to the frame. `(x, y, w, h)` in physical pixels.
fn reach(bounds: Rectangle, sigma: f32, frame: (u32, u32)) -> Option<(u32, u32, u32, u32)> {
    let pad = (sigma * 2.5).ceil();
    let clamp = |v: f32, max: u32| v.clamp(0.0, max as f32) as u32;
    let x0 = clamp((bounds.x - pad).floor(), frame.0);
    let y0 = clamp((bounds.y - pad).floor(), frame.1);
    let x1 = clamp((bounds.x + bounds.width + pad).ceil(), frame.0);
    let y1 = clamp((bounds.y + bounds.height + pad).ceil(), frame.1);
    (x1 > x0 && y1 > y0).then(|| (x0, y0, x1 - x0, y1 - y0))
}

/// Shader parameters, five `vec4`s (see `Params` in the shader).
const PARAMS: usize = 20;

fn bytes(values: [f32; PARAMS]) -> [u8; PARAMS * 4] {
    let mut out = [0u8; PARAMS * 4];
    for (chunk, v) in out.as_chunks_mut::<4>().0.iter_mut().zip(values) {
        chunk.copy_from_slice(&v.to_ne_bytes());
    }
    out
}

impl shader::Primitive for GlassPrimitive {
    type Pipeline = GlassPipeline;

    fn prepare(
        &self,
        pipeline: &mut GlassPipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let scale = viewport.scale_factor();
        let b = *bounds * scale;
        // CSS: the blur radius is the deviation.
        let sigma = (self.look.blur * scale).max(0.01);
        let size = viewport.physical_size();
        let Some(region) = reach(b, sigma, (size.width, size.height)) else {
            pipeline.panes.remove(&self.pane);
            return;
        };
        let (by, small_sigma) = shrink(sigma);
        let small = (region.2.div_ceil(by), region.3.div_ceil(by));
        let pane = pipeline.pane(device, self.pane, (region.2, region.3), small);
        pane.region = region;
        pane.idle = 0;
        let (t, r) = (self.look.tint, self.look.border);
        let radius = (r.radius.top_left * scale).min(b.width.min(b.height) / 2.0);
        let params = |step: [f32; 2]| {
            bytes([
                b.x,
                b.y,
                b.width,
                b.height,
                region.0 as f32,
                region.1 as f32,
                region.2 as f32,
                region.3 as f32,
                t.r,
                t.g,
                t.b,
                t.a,
                r.color.r,
                r.color.g,
                r.color.b,
                r.color.a,
                step[0],
                step[1],
                by as f32,
                radius,
            ])
        };
        for (buffer, step) in pane.uniforms.iter().zip([
            [small_sigma, 0.0],
            [0.0, small_sigma],
            // The box itself: its outline's width.
            [r.width * scale, 0.0],
        ]) {
            queue.write_buffer(buffer, 0, &params(step));
        }
    }

    fn render(
        &self,
        pipeline: &GlassPipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip: &Rectangle<u32>,
    ) {
        let Some(pane) = pipeline.panes.get(&self.pane) else {
            return;
        };
        let frame = target.texture();
        let readable = frame.usage().contains(wgpu::TextureUsages::COPY_SRC)
            && frame.format() == pane.copy.format();
        if readable {
            let (x, y, width, height) = pane.region;
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: frame,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                pane.copy.as_image_copy(),
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            for (step, into, bind) in [
                (&pipeline.shrink, &pane.small[0], &pane.binds[0]),
                (&pipeline.blur, &pane.small[1], &pane.binds[1]),
                (&pipeline.blur, &pane.small[0], &pane.binds[2]),
            ] {
                let mut p = pass(encoder, into, wgpu::LoadOp::Clear(Default::default()));
                p.set_pipeline(step);
                p.set_bind_group(0, bind, &[]);
                p.draw(0..3, 0..1);
            }
        }
        let mut p = pass(encoder, target, wgpu::LoadOp::Load);
        p.set_scissor_rect(clip.x, clip.y, clip.width, clip.height);
        p.set_pipeline(if readable {
            &pipeline.show
        } else {
            &pipeline.plain
        });
        p.set_bind_group(0, &pane.binds[3], &[]);
        p.draw(0..3, 0..1);
    }
}

fn pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("yutu glass pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    })
}

/// One box's textures.
struct PaneState {
    /// Frames drawn since this box last was.
    idle: u32,
    region: (u32, u32, u32, u32),
    /// The frame around the box, full size.
    copy: wgpu::Texture,
    small: [wgpu::TextureView; 2],
    small_size: (u32, u32),
    /// Blur across, blur down, the box itself.
    uniforms: [wgpu::Buffer; 3],
    /// Shrink, blur across, blur down, the box itself.
    binds: [wgpu::BindGroup; 4],
}

pub(crate) struct GlassPipeline {
    shrink: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    show: wgpu::RenderPipeline,
    plain: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
    panes: HashMap<Pane, PaneState>,
}

/// Blurred pixels hold sRGB values (see the module docs).
const SMALL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Frames a box may sit out before its textures go (other windows draw
/// frames too).
const MAX_IDLE: u32 = 30;

impl GlassPipeline {
    /// The box's textures, made again when their size changed.
    fn pane(
        &mut self,
        device: &wgpu::Device,
        key: Pane,
        full: (u32, u32),
        small: (u32, u32),
    ) -> &mut PaneState {
        let fits = self
            .panes
            .get(&key)
            .is_some_and(|p| (p.copy.width(), p.copy.height()) == full && p.small_size == small);
        if !fits {
            let made = self.make(device, full, small);
            self.panes.insert(key, made);
        }
        self.panes.get_mut(&key).expect("made above")
    }

    fn make(&self, device: &wgpu::Device, full: (u32, u32), small: (u32, u32)) -> PaneState {
        let texture = |(width, height): (u32, u32), format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("yutu glass"),
                size: wgpu::Extent3d {
                    width: width.max(1),
                    height: height.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let copy = texture(full, self.format, wgpu::TextureUsages::COPY_DST);
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let small_view = || {
            view(&texture(
                small,
                SMALL_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            ))
        };
        let small_views = [small_view(), small_view()];
        let uniforms: [wgpu::Buffer; 3] = std::array::from_fn(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("yutu glass uniforms"),
                size: (PARAMS * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let bind = |uniform: &wgpu::Buffer, from: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("yutu glass bind group"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(from),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        };
        let binds = [
            bind(&uniforms[0], &view(&copy)),
            bind(&uniforms[0], &small_views[0]),
            bind(&uniforms[1], &small_views[1]),
            bind(&uniforms[2], &small_views[0]),
        ];
        PaneState {
            idle: 0,
            region: (0, 0, full.0, full.1),
            copy,
            small: small_views,
            small_size: small,
            uniforms,
            binds,
        }
    }
}

const SHADER: &str = r"
struct Params {
    // The box, and the part of the frame copied for it, in pixels.
    rect: vec4<f32>,
    region: vec4<f32>,
    tint: vec4<f32>,
    edge: vec4<f32>,
    // Blur passes: deviation along x and y. The box: outline width.
    step: vec2<f32>,
    // Frame pixels per small pixel.
    by: f32,
    radius: f32,
};

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

// 1 where the frame's format decodes to linear light on reads.
override srgb: f32 = 1.0;

fn encode(c: vec3<f32>) -> vec3<f32> {
    let v = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let hi = 1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(v, select(hi, v * 12.92, v <= vec3<f32>(0.0031308)), srgb > 0.5);
}

fn decode(c: vec3<f32>) -> vec3<f32> {
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(c, select(hi, c / 12.92, c <= vec3<f32>(0.04045)), srgb > 0.5);
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

// Average of the frame pixels one small pixel stands for.
@fragment
fn fs_shrink(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(tex));
    let corner = floor(at.xy) * p.by;
    let n = max(1, i32(p.by + 1.0) / 2);
    let each = p.by / f32(n);
    var sum = vec3<f32>(0.0);
    for (var y = 0; y < n; y++) {
        for (var x = 0; x < n; x++) {
            let px = corner + (vec2<f32>(f32(x), f32(y)) + 0.5) * each;
            let uv = min(px, size - 0.5) / size;
            sum += encode(textureSampleLevel(tex, samp, uv, 0.0).rgb);
        }
    }
    return vec4<f32>(sum / f32(n * n), 1.0);
}

@fragment
fn fs_blur(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(tex));
    let sigma = max(p.step.x, p.step.y);
    let along = p.step / sigma;
    let n = i32(ceil(sigma * 2.5));
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    for (var i = -n; i <= n; i++) {
        let d = f32(i);
        let w = exp(-0.5 * d * d / (sigma * sigma));
        sum += textureSampleLevel(tex, samp, (at.xy + along * d) / size, 0.0).rgb * w;
        weight += w;
    }
    return vec4<f32>(sum / weight, 1.0);
}

// Distance to the rounded box's edge, negative inside.
fn edge_distance(at: vec2<f32>) -> f32 {
    let half = p.rect.zw * 0.5;
    let q = abs(at - p.rect.xy - half) - (half - vec2<f32>(p.radius));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - p.radius;
}

// The box over `under` (sRGB values): tint, outline, rounded corners.
fn box_over(under: vec3<f32>, tint: f32, at: vec2<f32>) -> vec4<f32> {
    let d = edge_distance(at);
    var c = mix(under, p.tint.rgb, tint);
    if p.step.x > 0.0 {
        let line = clamp(d + p.step.x + 0.5, 0.0, 1.0) * p.edge.a;
        c = mix(c, p.edge.rgb, line);
    }
    return vec4<f32>(decode(c), clamp(0.5 - d, 0.0, 1.0));
}

@fragment
fn fs_show(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(tex));
    let uv = (at.xy - p.region.xy) / p.by / size;
    let under = textureSampleLevel(tex, samp, uv, 0.0).rgb;
    return box_over(under, p.tint.a, at.xy);
}

@fragment
fn fs_plain(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let c = box_over(p.tint.rgb, 1.0, at.xy);
    return vec4<f32>(c.rgb, c.a * max(p.tint.a, 0.94));
}
";

impl shader::Pipeline for GlassPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("yutu glass layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new((PARAMS * 4) as u64),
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
            label: Some("yutu glass pipeline layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("yutu glass shader"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
        });
        let constants = [("srgb", f64::from(u8::from(format.is_srgb())))];
        let step = |entry: &str, format, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("yutu glass pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &constants,
                        ..Default::default()
                    },
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let over = Some(wgpu::BlendState::ALPHA_BLENDING);
        Self {
            shrink: step("fs_shrink", SMALL_FORMAT, None),
            blur: step("fs_blur", SMALL_FORMAT, None),
            show: step("fs_show", format, over),
            plain: step("fs_plain", format, over),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("yutu glass sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            layout,
            format,
            panes: HashMap::new(),
        }
    }

    fn trim(&mut self) {
        self.panes.retain(|_, p| {
            p.idle += 1;
            p.idle <= MAX_IDLE
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_is_valid_wgsl() {
        naga::front::wgsl::parse_str(SHADER).expect("glass shader");
    }

    #[test]
    fn the_copy_shrinks_with_the_blur() {
        assert_eq!(shrink(0.5), (1, 0.5));
        let (by, s) = shrink(24.0);
        assert_eq!((by, s), (8, 3.0));
        // The passes stay short at the largest blur on a 2x screen.
        let (by, s) = shrink(2.0 * yutu_core::theme_style::MAX_GLASS_BLUR);
        assert_eq!(by, 16);
        assert!(s * 2.5 <= 20.0);
    }

    #[test]
    fn reads_around_the_box_but_inside_the_frame() {
        let b = Rectangle {
            x: 10.0,
            y: 500.0,
            width: 980.0,
            height: 80.0,
        };
        assert_eq!(reach(b, 10.0, (1000, 600)), Some((0, 475, 1000, 125)));
        let off = Rectangle { y: 900.0, ..b };
        assert_eq!(reach(off, 10.0, (1000, 600)), None);
    }
}
