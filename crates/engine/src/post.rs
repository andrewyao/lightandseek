//! After the scene: its HDR target and the overlay of markings, bloom
//! drawn from the one, and the pass that tone maps the scene with its bloom
//! and lays the overlay over it onto the output.
//!
//! Bloom halves the scene down a chain of textures with a 13-tap filter,
//! then walks back up, adding each level, blurred with a tent, into the one
//! above (Jimenez, "Next Generation Post Processing in Call of Duty:
//! Advanced Warfare"). Each level is a texture of its own, not a mip: WebGL2
//! treats sampling one level of a texture while drawing into another as a
//! feedback loop.

use crate::draw::Grade;

pub(crate) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Markings over the HDR scene, in display colour.
pub(crate) const OVERLAY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// The post pass opens with the shared tone curve.
pub(crate) const POST_WGSL: &str = concat!(include_str!("tone.wgsl"), include_str!("post.wgsl"));
pub(crate) const BLOOM_WGSL: &str = include_str!("bloom.wgsl");

/// How much of the final image is bloom. It is mixed in rather than
/// added, so light is spread, not created.
const BLOOM_STRENGTH: f32 = 0.15;
/// The most halvings below the scene.
const BLOOM_LEVELS: usize = 6;
/// No level is smaller than this on its short side.
const BLOOM_SMALLEST: u32 = 8;

/// Whether `adapter` can draw the scene into an HDR target: WebGL2 needs
/// `EXT_color_buffer_float` for it, the wedges blend, and bloom filters it.
pub fn hdr_supported(adapter: &wgpu::Adapter) -> bool {
    use wgpu::TextureFormatFeatureFlags as F;
    let f = adapter.get_texture_format_features(HDR_FORMAT);
    f.allowed_usages
        .contains(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING)
        && f.flags.contains(F::BLENDABLE | F::FILTERABLE)
}

/// The sizes of the bloom chain under a scene of `size`: each half the one
/// before, rounded up, while the short side stays at least
/// `BLOOM_SMALLEST`.
fn bloom_sizes(size: [u32; 2]) -> Vec<[u32; 2]> {
    let mut sizes = Vec::with_capacity(BLOOM_LEVELS);
    let mut at = size;
    while sizes.len() < BLOOM_LEVELS {
        at = [at[0].div_ceil(2), at[1].div_ceil(2)];
        if at[0].min(at[1]) < BLOOM_SMALLEST {
            break;
        }
        sizes.push(at);
    }
    sizes
}

#[derive(Debug)]
pub(crate) struct Post {
    /// Tone maps onto the output.
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// The first halving, which also tames single blazing pixels.
    down_first: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    /// Adds a level, blurred, into the one above.
    up: wgpu::RenderPipeline,
    /// One texture, sampled, for the bloom passes.
    source_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Bloom strength and how many levels add up in the top one, then the
    /// grade.
    params: wgpu::Buffer,
    pub(crate) bloom: bool,
    pub(crate) target: Option<PostTarget>,
}

#[derive(Debug)]
pub(crate) struct PostTarget {
    pub(crate) hdr: wgpu::TextureView,
    pub(crate) overlay: wgpu::TextureView,
    /// Largest first; empty on an output too small to halve.
    bloom: Vec<wgpu::TextureView>,
    /// The scene, then each bloom level, as a bloom pass's source.
    sources: Vec<wgpu::BindGroup>,
    /// What the post pass reads.
    group: wgpu::BindGroup,
    size: [u32; 2],
}

impl Post {
    pub(crate) fn new(device: &wgpu::Device, output: wgpu::TextureFormat) -> Post {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post"),
            source: wgpu::ShaderSource::Wgsl(POST_WGSL.into()),
        });
        let bloom = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bloom"),
            source: wgpu::ShaderSource::Wgsl(BLOOM_WGSL.into()),
        });
        let texture = |binding, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[
                texture(0, false),
                texture(1, false),
                texture(2, true),
                sampler_entry(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let source_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bloom source"),
            entries: &[texture(0, true), sampler_entry(1)],
        });
        let fullscreen = |label,
                          module: &wgpu::ShaderModule,
                          layout: &wgpu::BindGroupLayout,
                          vs,
                          fs,
                          format,
                          blend| {
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = fullscreen(
            "post",
            &shader,
            &layout,
            "vs_post",
            if output.is_srgb() {
                "fs_post"
            } else {
                "fs_post_encode"
            },
            output,
            None,
        );
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let bloom_pass = |label, fs, blend| {
            fullscreen(
                label,
                &bloom,
                &source_layout,
                "vs_bloom",
                fs,
                HDR_FORMAT,
                blend,
            )
        };
        let down_first = bloom_pass("bloom down first", "fs_down_first", None);
        let down = bloom_pass("bloom down", "fs_down", None);
        let up = bloom_pass(
            "bloom up",
            "fs_up",
            Some(wgpu::BlendState {
                color: add,
                alpha: add,
            }),
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bloom"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post params"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Post {
            pipeline,
            layout,
            down_first,
            down,
            up,
            source_layout,
            sampler,
            params,
            bloom: true,
            target: None,
        }
    }

    /// Readies a frame for an output of `size`: the targets, made anew
    /// when that changes, the bloom settings, and the `grade`.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        grade: &Grade,
    ) {
        self.fit(device, size);
        let Some(target) = &self.target else { return };
        let strength = if self.bloom && !target.bloom.is_empty() {
            BLOOM_STRENGTH
        } else {
            0.0
        };
        let levels = target.bloom.len().max(1) as f32;
        let [a, b] = grade.packed();
        let params = [[strength, 1.0 / levels, 0.0, 0.0], a, b];
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&params));
    }

    fn fit(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        if self.target.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let texture = |label, format, [w, h]: [u32; 2]| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: w.max(1),
                        height: h.max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let hdr = texture("hdr", HDR_FORMAT, size);
        let overlay = texture("overlay", OVERLAY_FORMAT, size);
        let bloom: Vec<_> = bloom_sizes(size)
            .into_iter()
            .map(|s| texture("bloom", HDR_FORMAT, s))
            .collect();
        let source = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bloom source"),
                layout: &self.source_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        };
        let sources = std::iter::once(&hdr).chain(&bloom).map(source).collect();
        // With no level to draw from, the scene stands in; `prepare` sets
        // the strength nil.
        let glow = bloom.first().unwrap_or(&hdr);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&hdr),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&overlay),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(glow),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.params.as_entire_binding(),
                },
            ],
        });
        self.target = Some(PostTarget {
            hdr,
            overlay,
            bloom,
            sources,
            group,
            size,
        });
    }

    /// Blooms the scene, then tone maps it onto `out`, the overlay over it.
    pub(crate) fn draw(&self, encoder: &mut wgpu::CommandEncoder, out: &wgpu::TextureView) {
        let Some(target) = &self.target else {
            return;
        };
        let pass = |encoder: &mut wgpu::CommandEncoder,
                    label,
                    view,
                    load,
                    pipeline,
                    group: &wgpu::BindGroup| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        let chain = if self.bloom { &target.bloom[..] } else { &[] };
        // `sources[i]` reads the level above `bloom[i]`.
        for (i, (level, source)) in chain.iter().zip(&target.sources).enumerate() {
            let pipeline = if i == 0 { &self.down_first } else { &self.down };
            pass(encoder, "bloom down", level, clear, pipeline, source);
        }
        for (i, level) in chain.iter().enumerate().rev().skip(1) {
            let Some(below) = target.sources.get(i + 2) else {
                continue;
            };
            pass(
                encoder,
                "bloom up",
                level,
                wgpu::LoadOp::Load,
                &self.up,
                below,
            );
        }
        pass(encoder, "post", out, clear, &self.pipeline, &target.group);
    }
}

#[cfg(test)]
mod tests {
    use super::bloom_sizes;

    #[test]
    fn the_bloom_chain_halves_down_to_a_few_pixels_and_no_further() {
        assert_eq!(
            bloom_sizes([3840, 1988]),
            [
                [1920, 994],
                [960, 497],
                [480, 249],
                [240, 125],
                [120, 63],
                [60, 32]
            ]
        );
        assert_eq!(bloom_sizes([100, 40]), [[50, 20], [25, 10]]);
        assert!(bloom_sizes([10, 10]).is_empty());
        assert!(bloom_sizes([0, 0]).is_empty());
    }
}
