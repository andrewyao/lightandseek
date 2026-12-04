//! The GPU passes: every opaque instance and figure into the sun's shadow
//! map, then the ground and those, lit, shadowed, and fogged, then the
//! wedges blended over them. Where the adapter can, that scene lands in an
//! HDR target, and `post` blooms and tone maps it onto the output. Draws
//! into any texture view.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use glam::{Mat4, Vec3};

use crate::camera::View;
use crate::draw::{SceneDraw, Shape};
use crate::figure::{self, Character, Figure, JOINTS, SkinVertex};
use crate::mesh;
use crate::model::{self, Model, ModelVertex};
use crate::post::{HDR_FORMAT, OVERLAY_FORMAT, Post};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The scene shader opens with the shared tone curve.
const SCENE_WGSL: &str = concat!(include_str!("tone.wgsl"), include_str!("shader.wgsl"));
const FAN_SEGMENTS: u32 = 24;
/// WebGL2 guarantees 2D textures this wide and no wider.
const SHADOW_RES: u32 = 2048;
/// The sun's shadow maps, nested: each covers a square of ground this many
/// metres to a side of its centre, finest first. A point takes the finest
/// map that holds it, so shadows are sharp near the camera and still
/// reach the fog's end on the largest maps.
const CASCADES: [f32; 3] = [12.0, 36.0, 100.0];
/// How far toward the sun the shadow volume reaches past its centre, and
/// away from it: tall enough for the city's towers.
const SHADOW_DEPTH: f32 = 150.0;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    sun_view_proj: [[[f32; 4]; 4]; CASCADES.len()],
    /// Each cascade's half width, then the maps' resolution.
    cascades: [f32; 4],
    inv_view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    sun: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    fog: [f32; 4],
    clock: [f32; 4],
    grade: [[f32; 4]; 2],
}

/// Model matrix columns, then linear colour with the material id in w.
type GpuInstance = [f32; 20];
/// Apex and yaw, half angle and radius, then linear colour with alpha.
type GpuWedge = [f32; 12];
/// `Skeleton` in the shader: the suit colour, then three rows per bone.
const SKELETON_BYTES: u64 = (16 + JOINTS * 48) as u64;

/// The view a frame lands in, and its size in pixels.
#[derive(Copy, Clone, Debug)]
pub struct Output<'a> {
    pub view: &'a wgpu::TextureView,
    pub size: [u32; 2],
}

#[derive(Debug)]
struct Mesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

/// What a scene pipeline draws: lit surfaces, or a marking that keeps its
/// exact colour.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Layer {
    Lit,
    Marking,
}

/// The one colour target of a scene pipeline drawing `layer`. With `hdr`,
/// lit surfaces go to the HDR target and markings to the overlay, each in a
/// pass of its own: WebGL2 cannot mask or blend two targets of one pass
/// apart (`INDEPENDENT_BLEND`).
fn scene_target(hdr: bool, output: wgpu::TextureFormat, layer: Layer) -> wgpu::ColorTargetState {
    let (format, blend) = match (hdr, layer) {
        (false, Layer::Lit) => (output, None),
        (false, Layer::Marking) => (output, Some(wgpu::BlendState::ALPHA_BLENDING)),
        (true, Layer::Lit) => (HDR_FORMAT, None),
        (true, Layer::Marking) => (
            OVERLAY_FORMAT,
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        ),
    };
    wgpu::ColorTargetState {
        format,
        blend,
        write_mask: wgpu::ColorWrites::ALL,
    }
}

#[derive(Debug)]
pub struct Renderer {
    /// Whether the output stores sRGB itself; otherwise the shader encodes.
    srgb_target: bool,
    /// The HDR target and tone-mapping pass, unless the scene draws
    /// straight to the output and tone maps there.
    post: Option<Post>,
    globals: wgpu::Buffer,
    globals_group: wgpu::BindGroup,
    shadow_group: wgpu::BindGroup,
    /// Each cascade's layer of the shadow maps.
    shadow_layers: Vec<wgpu::TextureView>,
    /// Each cascade's matrix, `cascade_stride` apart, for its caster pass.
    cascades: wgpu::Buffer,
    cascade_group: wgpu::BindGroup,
    cascade_stride: u64,
    shadow: wgpu::RenderPipeline,
    ground: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    solid: wgpu::RenderPipeline,
    wedge: wgpu::RenderPipeline,
    figure: wgpu::RenderPipeline,
    figure_shadow: wgpu::RenderPipeline,
    model: wgpu::RenderPipeline,
    model_shadow: wgpu::RenderPipeline,
    meshes: [Mesh; Shape::ALL.len()],
    /// Every scenery model's vertices and indices, in `Model::ALL` order.
    library: Mesh,
    /// The models' texture array.
    library_group: wgpu::BindGroup,
    /// This frame's models, grouped by model.
    model_instances: wgpu::Buffer,
    model_staging: Vec<GpuInstance>,
    /// Each character's mesh and texture, in `Character::ALL` order.
    characters: Vec<(Mesh, wgpu::TextureView)>,
    albedo_sampler: wgpu::Sampler,
    /// Every figure's `Skeleton`, `skeleton_stride` apart.
    skeletons: wgpu::Buffer,
    skeleton_layout: wgpu::BindGroupLayout,
    /// The skeletons with each character's texture.
    skeleton_groups: Vec<wgpu::BindGroup>,
    skeleton_stride: u64,
    fan: wgpu::Buffer,
    instances: wgpu::Buffer,
    wedges: wgpu::Buffer,
    staging: Vec<GpuInstance>,
    /// This frame's figures that fog leaves visible.
    figures: Vec<Figure>,
    depth: Option<(wgpu::TextureView, [u32; 2])>,
}

impl Renderer {
    /// `output` is the format of the views `render` will draw into. `hdr`
    /// draws the scene into an HDR target first; pass `hdr_supported`.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        output: wgpu::TextureFormat,
        hdr: bool,
    ) -> Renderer {
        let post = hdr.then(|| Post::new(device, output));
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene"),
            source: wgpu::ShaderSource::Wgsl(SCENE_WGSL.into()),
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let globals_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow maps"),
            size: wgpu::Extent3d {
                width: SHADOW_RES,
                height: SHADOW_RES,
                depth_or_array_layers: CASCADES.len() as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_map = shadow_texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        // One view per cascade, to draw it.
        let shadow_layers = (0..CASCADES.len() as u32)
            .map(|layer| {
                shadow_texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        // Linear filtering compares the four nearest texels and blends the
        // results: soft edges for free.
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let shadow_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow"),
            layout: &shadow_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&shadow_map),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[Some(&globals_layout), Some(&shadow_layout)],
            immediate_size: 0,
        });
        // The cascade a caster pass draws: its matrix, at an offset.
        let cascade_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cascade"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(64),
                },
                count: None,
            }],
        });
        let align = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(1);
        let cascade_stride = 64u64.div_ceil(align) * align;
        let cascades = uniform_buffer(device, cascade_stride * CASCADES.len() as u64);
        let cascade_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cascade"),
            layout: &cascade_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &cascades,
                    offset: 0,
                    size: wgpu::BufferSize::new(64),
                }),
            }],
        });
        let caster_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow"),
            bind_group_layouts: &[Some(&globals_layout), Some(&cascade_layout)],
            immediate_size: 0,
        });
        let skeleton_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("skeleton"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(SKELETON_BYTES),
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
        let figure_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("figure"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&shadow_layout),
                Some(&skeleton_layout),
            ],
            immediate_size: 0,
        });
        let figure_caster_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("figure shadow"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&cascade_layout),
                Some(&skeleton_layout),
            ],
            immediate_size: 0,
        });

        let library_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("models"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let model_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("model"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&shadow_layout),
                Some(&library_layout),
            ],
            immediate_size: 0,
        });
        let model_caster_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("model shadow"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&cascade_layout),
                Some(&library_layout),
            ],
            immediate_size: 0,
        });

        let lit = |layout: &wgpu::PipelineLayout,
                   label,
                   vs,
                   fs,
                   buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                   cull,
                   layer: Layer| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: cull,
                    ..Default::default()
                },
                // Reversed depth: nearer is greater.
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(layer == Layer::Lit),
                    depth_compare: Some(wgpu::CompareFunction::Greater),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(scene_target(hdr, output, layer))],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline =
            |label, vs, fs, buffers: &[Option<wgpu::VertexBufferLayout<'_>>], cull, layer| {
                lit(&layout, label, vs, fs, buffers, cull, layer)
            };

        let solid_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
        let instance_attrs = wgpu::vertex_attr_array![
            2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4
        ];
        let solid_buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<mesh::Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &solid_attrs,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<GpuInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &instance_attrs,
            }),
        ];
        let solid = pipeline(
            "solid",
            "vs_solid",
            "fs_lit",
            &solid_buffers,
            Some(wgpu::Face::Back),
            Layer::Lit,
        );
        let skin_attrs = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Snorm8x4, 2 => Unorm16x2, 3 => Uint8x4, 4 => Unorm8x4
        ];
        let skin_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &skin_attrs,
        })];
        let figure = lit(
            &figure_layout,
            "figure",
            "vs_figure",
            "fs_figure",
            &skin_buffers,
            Some(wgpu::Face::Back),
            Layer::Lit,
        );
        // Depth only, both faces, so thin slabs and open shapes still cast.
        let caster = |label, layout: &wgpu::PipelineLayout, vs, fs: Option<&str>, buffers| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 0,
                        slope_scale: 1.5,
                        clamp: 0.0,
                    },
                }),
                multisample: Default::default(),
                // Depth only; a fragment stage only to cut leaves out.
                fragment: fs.map(|fs| wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let shadow = caster("shadow", &caster_layout, "vs_shadow", None, &solid_buffers);
        let figure_shadow = caster(
            "figure shadow",
            &figure_caster_layout,
            "vs_figure_shadow",
            None,
            &skin_buffers,
        );
        let model_attrs = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Snorm8x4, 2 => Float32x2, 3 => Uint8x4
        ];
        let model_instance_attrs = wgpu::vertex_attr_array![
            4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4
        ];
        let model_buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<ModelVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &model_attrs,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<GpuInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &model_instance_attrs,
            }),
        ];
        // Both faces: leaves are single cards.
        let model = lit(
            &model_layout,
            "model",
            "vs_model",
            "fs_model",
            &model_buffers,
            None,
            Layer::Lit,
        );
        let model_shadow = caster(
            "model shadow",
            &model_caster_layout,
            "vs_model_shadow",
            Some("fs_model_shadow"),
            &model_buffers,
        );
        let ground = pipeline("ground", "vs_ground", "fs_ground", &[], None, Layer::Lit);
        // Behind everything: drawn first, it neither tests nor writes depth.
        let sky = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_sky"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sky"),
                compilation_options: Default::default(),
                targets: &[Some(scene_target(hdr, output, Layer::Lit))],
            }),
            multiview_mask: None,
            cache: None,
        });
        let fan_attrs = wgpu::vertex_attr_array![0 => Float32x2];
        let wedge_attrs = wgpu::vertex_attr_array![1 => Float32x4, 2 => Float32x4, 3 => Float32x4];
        let wedge = pipeline(
            "wedge",
            "vs_wedge",
            if hdr { "fs_wedge_overlay" } else { "fs_wedge" },
            &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<[f32; 2]>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &fan_attrs,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GpuWedge>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wedge_attrs,
                }),
            ],
            None,
            Layer::Marking,
        );

        let meshes = Shape::ALL.map(|shape| {
            let data = mesh::build(shape);
            Mesh::new(device, &data.vertices, &data.indices)
        });
        let characters: Vec<(Mesh, wgpu::TextureView)> = Character::ALL
            .iter()
            .map(|&c| {
                let body = figure::body(c);
                let mesh = Mesh::new(device, &body.vertices, &body.indices);
                (mesh, albedo_view(device, queue, &body.albedo))
            })
            .collect();
        let lib = model::library();
        let library = Mesh::new32(device, &lib.vertices, &lib.indices);
        let library_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("models"),
            layout: &library_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&layers_view(
                        device,
                        queue,
                        &lib.mips(),
                    )),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&device.create_sampler(
                        &wgpu::SamplerDescriptor {
                            label: Some("models"),
                            address_mode_u: wgpu::AddressMode::Repeat,
                            address_mode_v: wgpu::AddressMode::Repeat,
                            mag_filter: wgpu::FilterMode::Linear,
                            min_filter: wgpu::FilterMode::Linear,
                            mipmap_filter: wgpu::MipmapFilterMode::Linear,
                            ..Default::default()
                        },
                    )),
                },
            ],
        });
        let albedo_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("albedo"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let align = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(1);
        let skeleton_stride = SKELETON_BYTES.div_ceil(align) * align;
        let skeletons = uniform_buffer(device, skeleton_stride * 8);
        let skeleton_groups = skeleton_groups(
            device,
            &skeleton_layout,
            &skeletons,
            &characters,
            &albedo_sampler,
        );
        let fan: Vec<[f32; 2]> = (0..FAN_SEGMENTS)
            .flat_map(|i| {
                let (a, b) = (
                    i as f32 / FAN_SEGMENTS as f32,
                    (i + 1) as f32 / FAN_SEGMENTS as f32,
                );
                [[0.5, 0.0], [a, 1.0], [b, 1.0]]
            })
            .collect();
        let fan = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fan"),
            contents: bytemuck::cast_slice(&fan),
            usage: wgpu::BufferUsages::VERTEX,
        });

        Renderer {
            srgb_target: output.is_srgb(),
            post,
            globals,
            globals_group,
            shadow_group,
            shadow_layers,
            cascades,
            cascade_group,
            cascade_stride,
            shadow,
            ground,
            sky,
            solid,
            wedge,
            figure,
            figure_shadow,
            model,
            model_shadow,
            meshes,
            library,
            library_group,
            model_instances: vertex_buffer(device, "models", 256),
            model_staging: Vec::new(),
            characters,
            albedo_sampler,
            skeletons,
            skeleton_layout,
            skeleton_groups,
            skeleton_stride,
            fan,
            instances: vertex_buffer(device, "instances", 256),
            wedges: vertex_buffer(device, "wedges", 256),
            staging: Vec::new(),
            figures: Vec::new(),
            depth: None,
        }
    }

    /// Whether the HDR scene blooms; on by default. Without an HDR target
    /// there is no bloom either way.
    pub fn set_bloom(&mut self, on: bool) {
        if let Some(post) = &mut self.post {
            post.bloom = on;
        }
    }

    /// Records one frame of `scene` as `view` sees it into `encoder`.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        out: Output<'_>,
        view: &View,
        scene: &SceneDraw<'_>,
    ) {
        let env = &scene.env;
        let sky = env.sky.map(to_linear);
        let suns = CASCADES.map(|half| sun_view_proj(view, env.sun, half));
        for (i, m) in suns.iter().enumerate() {
            queue.write_buffer(
                &self.cascades,
                i as u64 * self.cascade_stride,
                bytemuck::cast_slice(&m.to_cols_array()),
            );
        }
        let globals = Globals {
            view_proj: view.view_proj().to_cols_array_2d(),
            sun_view_proj: suns.map(|m| m.to_cols_array_2d()),
            cascades: [CASCADES[0], CASCADES[1], CASCADES[2], SHADOW_RES as f32],
            inv_view_proj: view.view_proj().inverse().to_cols_array_2d(),
            eye: view.eye.extend(1.0).into(),
            sun: env.sun.normalize_or(glam::Vec3::Y).extend(0.0).into(),
            sky: [sky[0], sky[1], sky[2], 1.0],
            ground: linear4(env.ground, env.ground_material.id()),
            fog: [
                env.fog[0],
                env.fog_end(),
                if self.srgb_target { 0.0 } else { 1.0 },
                if self.post.is_some() { 1.0 } else { 0.0 },
            ],
            clock: [scene.seconds, 0.0, 0.0, 0.0],
            grade: env.grade.packed(),
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));

        // What fog hides, shadow and all, is left out of both passes.
        let cut = env.fog_cut(view.eye);
        // Grouped by shape, so each shape draws as one run from offset zero:
        // WebGL2 cannot start an instanced draw past the first instance.
        self.staging.clear();
        let mut runs = [0u32; Shape::ALL.len()];
        for (run, shape) in runs.iter_mut().zip(Shape::ALL) {
            let before = self.staging.len();
            self.staging.extend(
                scene
                    .instances
                    .iter()
                    .filter(|i| i.shape == shape && !i.hidden_by_fog(&cut))
                    .map(|i| {
                        let mut v = [0.0; 20];
                        v[..16].copy_from_slice(&i.model.to_cols_array());
                        v[16..].copy_from_slice(&linear4(i.color, i.material.id()));
                        v
                    }),
            );
            *run = (self.staging.len() - before) as u32;
        }
        upload(
            device,
            queue,
            &mut self.instances,
            "instances",
            &self.staging,
        );
        self.model_staging.clear();
        let mut model_runs = [0u32; Model::ALL.len()];
        for (run, kind) in model_runs.iter_mut().zip(Model::ALL) {
            let before = self.model_staging.len();
            self.model_staging.extend(
                scene
                    .models
                    .iter()
                    .filter(|m| m.model == kind && !m.hidden_by_fog(&cut))
                    .map(|m| {
                        let mut v = [0.0; 20];
                        v[..16].copy_from_slice(&m.matrix().to_cols_array());
                        v[16..].copy_from_slice(&linear4(m.tint, 1.0));
                        v
                    }),
            );
            *run = (self.model_staging.len() - before) as u32;
        }
        upload(
            device,
            queue,
            &mut self.model_instances,
            "models",
            &self.model_staging,
        );
        let wedges: Vec<GpuWedge> = scene
            .wedges
            .iter()
            .map(|w| {
                let c = linear4([w.color[0], w.color[1], w.color[2]], w.color[3]);
                [
                    w.center.x,
                    w.center.y,
                    w.center.z,
                    w.yaw,
                    w.half_angle,
                    w.radius,
                    0.0,
                    0.0,
                    c[0],
                    c[1],
                    c[2],
                    c[3],
                ]
            })
            .collect();
        upload(device, queue, &mut self.wedges, "wedges", &wedges);
        self.figures.clear();
        self.figures
            .extend(scene.figures.iter().filter(|f| !f.hidden_by_fog(&cut)));
        self.upload_skeletons(device, queue);

        if self
            .depth
            .as_ref()
            .is_none_or(|(_, size)| *size != out.size)
        {
            self.depth = Some((depth_view(device, out.size), out.size));
        }
        for (i, layer) in self.shadow_layers.iter().enumerate() {
            let mut casters = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: layer,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            let offset = (i as u64 * self.cascade_stride) as u32;
            casters.set_bind_group(0, &self.globals_group, &[]);
            casters.set_bind_group(1, &self.cascade_group, &[offset]);
            casters.set_pipeline(&self.shadow);
            self.draw_instances(&mut casters, &runs);
            casters.set_pipeline(&self.model_shadow);
            self.draw_models(&mut casters, &model_runs);
            casters.set_pipeline(&self.figure_shadow);
            self.draw_figures(&mut casters);
        }

        let (depth, _) = self.depth.as_ref().expect("made above");
        // The sky covers the clear; this only matters if it does not.
        let clear = if self.srgb_target { sky } else { env.sky };
        if let Some(post) = &mut self.post {
            post.prepare(device, queue, out.size, &env.grade);
        }
        let clear_to = |c: [f32; 3], a: f64| wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color {
                r: f64::from(c[0]),
                g: f64::from(c[1]),
                b: f64::from(c[2]),
                a,
            }),
            store: wgpu::StoreOp::Store,
        };
        let attach = |view, ops| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops,
            })
        };
        let post = self.post.as_ref().and_then(|p| p.target.as_ref());
        let colors = match post {
            Some(t) => [attach(&t.hdr, clear_to(sky, 1.0))],
            None => [attach(out.view, clear_to(clear, 1.0))],
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &colors,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    // The overlay pass tests its markings against it.
                    store: if post.is_some() {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &self.globals_group, &[]);
        pass.set_bind_group(1, &self.shadow_group, &[]);
        pass.set_pipeline(&self.sky);
        pass.draw(0..3, 0..1);
        pass.set_pipeline(&self.ground);
        pass.draw(0..6, 0..1);

        pass.set_pipeline(&self.solid);
        self.draw_instances(&mut pass, &runs);
        pass.set_pipeline(&self.model);
        self.draw_models(&mut pass, &model_runs);
        pass.set_pipeline(&self.figure);
        self.draw_figures(&mut pass);

        // Markings go over the scene, or into an overlay of their own.
        // That pass runs even with none, to clear the overlay.
        if let Some(t) = post {
            drop(pass);
            pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("overlay"),
                color_attachments: &[attach(&t.overlay, clear_to([0.0; 3], 0.0))],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.globals_group, &[]);
            pass.set_bind_group(1, &self.shadow_group, &[]);
        }
        if !wedges.is_empty() {
            pass.set_pipeline(&self.wedge);
            pass.set_vertex_buffer(0, self.fan.slice(..));
            pass.set_vertex_buffer(1, self.wedges.slice(..));
            pass.draw(0..FAN_SEGMENTS * 3, 0..wedges.len() as u32);
        }
        drop(pass);

        if let Some(post) = &self.post {
            post.draw(encoder, out.view);
        }
    }
}

impl Renderer {
    /// Each shape's run of the uploaded instances, `runs[i]` long.
    fn draw_instances(&self, pass: &mut wgpu::RenderPass<'_>, runs: &[u32; Shape::ALL.len()]) {
        let stride = std::mem::size_of::<GpuInstance>() as u64;
        let mut start = 0u64;
        for (mesh, &n) in self.meshes.iter().zip(runs) {
            if n > 0 {
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, self.instances.slice(start * stride..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(0..mesh.count, 0, 0..n);
            }
            start += u64::from(n);
        }
    }

    /// Each model's run of the uploaded models, `runs[i]` long.
    fn draw_models(&self, pass: &mut wgpu::RenderPass<'_>, runs: &[u32; Model::ALL.len()]) {
        let stride = std::mem::size_of::<GpuInstance>() as u64;
        let lib = model::library();
        pass.set_bind_group(2, &self.library_group, &[]);
        pass.set_vertex_buffer(0, self.library.vertices.slice(..));
        pass.set_index_buffer(self.library.indices.slice(..), wgpu::IndexFormat::Uint32);
        let mut start = 0u64;
        for (mesh, &n) in lib.models.iter().zip(runs) {
            if n > 0 {
                pass.set_vertex_buffer(1, self.model_instances.slice(start * stride..));
                pass.draw_indexed(mesh.first..mesh.first + mesh.count, 0, 0..n);
            }
            start += u64::from(n);
        }
    }

    /// Each of `figures`' bones, one `skeleton_stride` apart.
    fn upload_skeletons(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let stride = self.skeleton_stride as usize;
        let mut bytes = vec![0u8; stride * self.figures.len()];
        for (f, out) in self.figures.iter().zip(bytes.chunks_exact_mut(stride)) {
            let mut words: Vec<f32> = Vec::with_capacity(SKELETON_BYTES as usize / 4);
            words.extend(linear4(f.color, 1.0));
            for bone in figure::palette(f) {
                for row in figure::rows(&bone) {
                    words.extend(row.to_array());
                }
            }
            let words: &[u8] = bytemuck::cast_slice(&words);
            out[..words.len()].copy_from_slice(words);
        }
        if bytes.len() as u64 > self.skeletons.size() {
            let size = (bytes.len() as u64).next_power_of_two();
            self.skeletons = uniform_buffer(device, size);
            self.skeleton_groups = skeleton_groups(
                device,
                &self.skeleton_layout,
                &self.skeletons,
                &self.characters,
                &self.albedo_sampler,
            );
        }
        if !bytes.is_empty() {
            queue.write_buffer(&self.skeletons, 0, &bytes);
        }
    }

    /// The uploaded `figures`, each with its own bones and character.
    fn draw_figures(&self, pass: &mut wgpu::RenderPass<'_>) {
        for (i, f) in self.figures.iter().enumerate() {
            let Ok(offset) = u32::try_from(i as u64 * self.skeleton_stride) else {
                return;
            };
            let c = f.character as usize;
            let (mesh, _) = &self.characters[c];
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
            pass.set_bind_group(2, &self.skeleton_groups[c], &[offset]);
            pass.draw_indexed(0..mesh.count, 0, 0..1);
        }
    }
}

impl Mesh {
    fn new32<V: Pod>(device: &wgpu::Device, vertices: &[V], indices: &[u32]) -> Mesh {
        Mesh {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("model vertices"),
                contents: bytemuck::cast_slice(vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("model indices"),
                contents: bytemuck::cast_slice(indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
            count: indices.len() as u32,
        }
    }

    fn new<V: Pod>(device: &wgpu::Device, vertices: &[V], indices: &[u16]) -> Mesh {
        Mesh {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh vertices"),
                contents: bytemuck::cast_slice(vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh indices"),
                contents: bytemuck::cast_slice(indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
            count: indices.len() as u32,
        }
    }
}

fn uniform_buffer(device: &wgpu::Device, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("skeletons"),
        size: bytes,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// One bind group per character: the shared skeletons and its texture.
fn skeleton_groups(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    characters: &[(Mesh, wgpu::TextureView)],
    sampler: &wgpu::Sampler,
) -> Vec<wgpu::BindGroup> {
    characters
        .iter()
        .map(|(_, albedo)| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("skeletons"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer,
                            offset: 0,
                            size: wgpu::BufferSize::new(SKELETON_BYTES),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(albedo),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        })
        .collect()
}

/// `image` with its mips, as an sRGB texture.
fn albedo_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &figure::Image,
) -> wgpu::TextureView {
    let mips = image.mips();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("albedo"),
        size: wgpu::Extent3d {
            width: image.size,
            height: image.size,
            depth_or_array_layers: 1,
        },
        mip_level_count: mips.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, mip) in mips.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &mip.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(mip.size * 4),
                rows_per_image: Some(mip.size),
            },
            wgpu::Extent3d {
                width: mip.size,
                height: mip.size,
                depth_or_array_layers: 1,
            },
        );
    }
    texture.create_view(&Default::default())
}

/// How many layers an array of `n` gets: one more when `n` is a multiple
/// of six, since WebGL2 makes a square texture of six layers a cube map.
fn array_layers(n: usize) -> u32 {
    let n = n.max(1) as u32;
    if n.is_multiple_of(6) { n + 1 } else { n }
}

/// `layers`, each with its mips, as one sRGB texture array.
fn layers_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layers: &[Vec<figure::Image>],
) -> wgpu::TextureView {
    let side = layers.first().and_then(|l| l.first()).map_or(1, |i| i.size);
    let levels = layers.first().map_or(1, Vec::len) as u32;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("models"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: array_layers(layers.len()),
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (z, mips) in layers.iter().enumerate() {
        for (level, mip) in mips.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: z as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &mip.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(mip.size * 4),
                    rows_per_image: Some(mip.size),
                },
                wgpu::Extent3d {
                    width: mip.size,
                    height: mip.size,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

/// How far ahead of the eye a shadow map's centre leans, in its half
/// widths, when the camera looks level: the ground behind the eye is out of
/// view, so the map spends its area ahead.
const LEAN: f32 = 0.66;

/// Where a shadow map `half` metres to a side is centred: on the ground
/// the camera looks at, or further ahead, by up to `LEAN` of `half`, the
/// more level the camera looks; but never further from the eye than
/// `half`, so the ground under the eye is always covered.
fn shadow_focus(view: &View, half: f32) -> Vec3 {
    let eye = view.eye;
    let ahead = view.view.inverse().transform_vector3(Vec3::NEG_Z);
    let flat = Vec3::new(eye.x, 0.0, eye.z);
    let level = Vec3::new(ahead.x, 0.0, ahead.z);
    // How far across the ground the view ray runs before landing on it.
    let landing = if ahead.y < -1e-3 {
        level.length() * (eye.y / -ahead.y).max(0.0)
    } else {
        f32::INFINITY
    };
    let reach = landing.max(half * LEAN * level.length()).min(half);
    flat + level.normalize_or_zero() * reach
}

/// World to a shadow map's clip space: an orthographic box `half` metres to
/// a side, looking along the sunlight, centred on `shadow_focus`. Its
/// orientation never changes for a given sun, and its centre snaps to whole
/// texels, so a moving camera slides the map without making shadow edges
/// crawl.
fn sun_view_proj(view: &View, sun: Vec3, half: f32) -> Mat4 {
    let toward = sun.normalize_or(Vec3::Y);
    let up = if toward.y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let light = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, -toward, up);
    let c = light.transform_point3(shadow_focus(view, half));
    let texel = 2.0 * half / SHADOW_RES as f32;
    let (x, y) = ((c.x / texel).round() * texel, (c.y / texel).round() * texel);
    let proj = glam::camera::rh::proj::directx::orthographic(
        x - half,
        x + half,
        y - half,
        y + half,
        -c.z - SHADOW_DEPTH,
        -c.z + SHADOW_DEPTH,
    );
    proj * light
}

fn vertex_buffer(device: &wgpu::Device, label: &str, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Writes `items` to the front of `buffer`, growing it first if needed.
fn upload<T: Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &mut wgpu::Buffer,
    label: &str,
    items: &[T],
) {
    let bytes: &[u8] = bytemuck::cast_slice(items);
    if bytes.len() as u64 > buffer.size() {
        *buffer = vertex_buffer(device, label, (bytes.len() as u64).next_power_of_two());
    }
    if !bytes.is_empty() {
        queue.write_buffer(buffer, 0, bytes);
    }
}

fn depth_view(device: &wgpu::Device, size: [u32; 2]) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d {
                width: size[0].max(1),
                height: size[1].max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear4(rgb: [f32; 3], alpha: f32) -> [f32; 4] {
    let [r, g, b] = rgb.map(to_linear);
    [r, g, b, alpha]
}

#[cfg(test)]
mod tests {
    use glam::{Vec3, Vec3Swizzles, Vec4Swizzles};
    use naga::back::glsl;

    use super::{CASCADES, SCENE_WGSL, SHADOW_RES, sun_view_proj};
    use crate::camera::{FollowCamera, View};
    use crate::post::{BLOOM_WGSL, POST_WGSL};

    const SUN: Vec3 = Vec3::new(0.45, 1.0, 0.3);

    fn clip(view: &View, half: f32, p: Vec3) -> Vec3 {
        let c = sun_view_proj(view, SUN, half) * p.extend(1.0);
        c.xyz() / c.w
    }

    fn holds(view: &View, half: f32, p: Vec3) -> bool {
        let c = clip(view, half, p);
        c.x.abs() < 1.0 && c.y.abs() < 1.0 && (0.0..=1.0).contains(&c.z)
    }

    /// A caster and the shadow it throws share a ray toward the sun, so
    /// share a place on every map: a tower over the avatar shades it if its
    /// top lies within a map's depth.
    #[test]
    fn every_cascade_holds_the_followed_avatar_and_the_towers_over_it() {
        let target = Vec3::new(12.0, 0.0, -30.0);
        let view = FollowCamera::new(target, 0.7).view(1.6);
        for half in CASCADES {
            assert!(holds(&view, half, target), "{half} m cascade");
            let top = clip(&view, half, target + Vec3::Y * 60.0);
            assert!(
                (0.0..=1.0).contains(&top.z),
                "{half} m cascade: depth {}",
                top.z
            );
        }
        for half in &CASCADES[1..] {
            let p = target + Vec3::X * 20.0;
            assert!(holds(&view, *half, p), "{half} m cascade misses {p}");
        }
    }

    #[test]
    fn the_outermost_cascade_reaches_the_fog_on_the_largest_maps() {
        let target = Vec3::ZERO;
        let view = FollowCamera::new(target, 0.0).view(1.6);
        let eye = Vec3::new(view.eye.x, 0.0, view.eye.z);
        let ahead = (target - eye).normalize();
        let half = CASCADES[CASCADES.len() - 1];
        // The farthest fog ends 150 m out.
        for d in [10.0, 80.0, 150.0] {
            let p = eye + ahead * d;
            assert!(holds(&view, half, p), "{d} m ahead");
        }
    }

    #[test]
    fn a_sub_texel_camera_move_moves_each_shadow_map_by_whole_texels() {
        let texel_ndc = 2.0 / SHADOW_RES as f32;
        let a = FollowCamera::new(Vec3::new(3.0, 0.0, 4.0), 0.3).view(1.6);
        let world = Vec3::new(5.0, 0.0, 9.0);
        for half in CASCADES {
            for step in [0.001, 0.013, 0.37, 2.9] {
                let b = FollowCamera::new(Vec3::new(3.0 + step, 0.0, 4.0), 0.3).view(1.6);
                let shift = (clip(&b, half, world) - clip(&a, half, world)).xy() / texel_ndc;
                assert!(
                    (shift - shift.round()).abs().max_element() < 1e-2,
                    "{half} m cascade: step {step} shifted by {shift} texels"
                );
            }
        }
    }

    #[test]
    fn the_shader_holds_as_many_cascades_as_the_engine_draws() {
        let want = format!("array<mat4x4<f32>, {}>", CASCADES.len());
        assert!(SCENE_WGSL.contains(&want), "shader lacks `{want}`");
        let want = format!("i < {}; i++", CASCADES.len());
        assert!(SCENE_WGSL.contains(&want), "shader lacks `{want}`");
    }

    #[test]
    fn the_shader_numbers_every_material_as_the_engine_does() {
        use crate::draw::Material;
        let source = include_str!("shader.wgsl");
        for (m, name) in [
            (Material::Plain, "PLAIN"),
            (Material::Wood, "WOOD"),
            (Material::Brick, "BRICK"),
            (Material::Plaster, "PLASTER"),
            (Material::Concrete, "CONCRETE"),
            (Material::Asphalt, "ASPHALT"),
            (Material::Tile, "TILE"),
            (Material::Grass, "GRASS"),
            (Material::Foliage, "FOLIAGE"),
            (Material::Fabric, "FABRIC"),
            (Material::Metal, "METAL"),
            (Material::Water, "WATER"),
            (Material::Glow, "GLOW"),
            (Material::Bark, "BARK"),
            (Material::Stone, "STONE"),
        ] {
            let want = format!("const {name}: u32 = {}u;", m.id());
            assert!(source.contains(&want), "shader.wgsl lacks `{want}`");
        }
    }

    /// WGSL forbids mixing bitwise and arithmetic operators without
    /// parentheses (`a * b ^ c`). Chrome's compiler enforces it; naga, and
    /// so every other test here, does not.
    #[test]
    fn no_expression_mixes_bitwise_and_arithmetic_operators_unparenthesised() {
        for (name, source) in [
            ("scene", SCENE_WGSL),
            ("post", POST_WGSL),
            ("bloom", BLOOM_WGSL),
        ] {
            operators_parenthesised(name, source);
        }
    }

    fn operators_parenthesised(name: &str, source: &str) {
        // Per open parenthesis, and one for the statement: saw arithmetic,
        // saw bitwise. Expressions span lines, so this runs over the file.
        let mut levels = vec![(false, false)];
        for (n, line) in source.lines().enumerate() {
            let chars: Vec<char> = line.split("//").next().unwrap_or("").chars().collect();
            for (i, &c) in chars.iter().enumerate() {
                let before = i.checked_sub(1).and_then(|j| chars.get(j)).copied();
                let after = chars.get(i + 1).copied();
                let lone = before != Some(c) && after != Some(c);
                match c {
                    '(' => levels.push((false, false)),
                    ')' if levels.len() > 1 => {
                        levels.pop();
                    }
                    ',' | ';' | '{' | '}' | '=' => {
                        *levels.last_mut().expect("never empty") = (false, false)
                    }
                    '*' | '/' | '%' => levels.last_mut().expect("never empty").0 = true,
                    '^' | '|' | '&' if lone => levels.last_mut().expect("never empty").1 = true,
                    _ => {}
                }
                let &(arith, bits) = levels.last().expect("never empty");
                assert!(
                    !(arith && bits),
                    "{name} shader line {}: parenthesise: {line}",
                    n + 1
                );
            }
        }
    }

    /// The browser falls back to WebGL2, which runs these entry points as
    /// GLSL ES 3.00; the native test adapter never takes that path.
    #[test]
    fn every_entry_point_translates_to_glsl_es_300() {
        for (source, entry_points) in [(SCENE_WGSL, 17), (POST_WGSL, 3), (BLOOM_WGSL, 4)] {
            translates_to_glsl_es_300(source, entry_points);
        }
    }

    fn translates_to_glsl_es_300(source: &str, entry_points: usize) {
        let module = naga::front::wgsl::parse_str(source).unwrap();
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
        let options = glsl::Options {
            version: glsl::Version::new_gles(300),
            ..Default::default()
        };
        assert_eq!(module.entry_points.len(), entry_points);
        for ep in &module.entry_points {
            let pipeline = glsl::PipelineOptions {
                shader_stage: ep.stage,
                entry_point: ep.name.clone(),
                multiview: None,
            };
            let mut out = String::new();
            glsl::Writer::new(
                &mut out,
                &module,
                &info,
                &options,
                &pipeline,
                naga::proc::BoundsCheckPolicies::default(),
            )
            .and_then(|mut w| w.write())
            .unwrap_or_else(|e| panic!("{}: {e}", ep.name));
        }
    }
}
