//! Bakes the scenery models into the compact `assets/props.bin` that
//! `lightrender::model` reads.
//!
//! cargo run --release -p art --example bake_props -- \
//!     Tree.glb Pine.glb Bush.glb=Bush!Flowers ... crates/art/assets/props.bin
//!
//! `PATH=NAME` names a model other than by its file, and `!MATERIAL` after
//! it leaves out the primitives with that material: one bush file becomes
//! a bush in flower and a plain one.
//!
//! Each GLB, from Quaternius's Stylized Nature MegaKit, becomes one model,
//! in the order given: every primitive of every mesh node in the default
//! scene, moved by its node's transform, in the file's own metres with its
//! base at the origin. Every base colour texture becomes one layer of a
//! shared texture array, the same image used by several files only once.
//! A layer whose material is opaque is made fully opaque; the rest keep
//! their alpha as a cutout. The vertex colour, grey where the models have
//! it, is a baked shade kept per vertex. See `model.rs` for the byte layout.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;

use glam::{Mat4, Vec3};
use gltf::Gltf;

/// Every layer's side. The models' textures are 1024 square or near it,
/// and mostly flat colour; half that is ample at the sizes they draw.
const LAYER: u32 = 512;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [inputs @ .., out] = args.as_slice() else {
        return Err("usage: bake_props MODEL.glb... OUT.bin".into());
    };
    if inputs.is_empty() || inputs.len() > 255 {
        return Err("give between 1 and 255 models".into());
    }
    let mut layers = Layers::default();
    let mut models = Vec::new();
    for spec in inputs {
        let spec = spec.to_str().ok_or("a model argument that is not UTF-8")?;
        let (path, rest) = spec.split_once('=').unwrap_or((spec, ""));
        let (name, without) = rest.split_once('!').unwrap_or((rest, ""));
        let path = PathBuf::from(path);
        let name = if name.is_empty() {
            path.file_stem()
                .and_then(|s| s.to_str())
                .ok_or("a model path with no name")?
                .to_owned()
        } else {
            name.to_owned()
        };
        let doc = Gltf::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let model = read_model(&doc, &mut layers, without).map_err(|e| format!("{name}: {e}"))?;
        println!(
            "{name}: {} vertices, {} triangles",
            model.vertices.len(),
            model.indices.len() / 3
        );
        models.push((name, model));
    }

    let mut bytes = Vec::new();
    bytes.extend(b"LSPR");
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(u16::try_from(LAYER)?.to_le_bytes());
    bytes.push(u8::try_from(layers.images.len())?);
    for image in &layers.images {
        let png = image.png()?;
        bytes.extend(u32::try_from(png.len())?.to_le_bytes());
        bytes.extend(png);
    }
    bytes.push(u8::try_from(models.len())?);
    for (name, model) in &models {
        bytes.push(u8::try_from(name.len())?);
        bytes.extend(name.as_bytes());
        bytes.extend(u32::try_from(model.vertices.len())?.to_le_bytes());
        for v in &model.vertices {
            for c in v.position {
                bytes.extend(c.to_le_bytes());
            }
            bytes.extend(v.normal.map(|c| c as u8));
            for c in v.uv {
                bytes.extend(c.to_le_bytes());
            }
            bytes.extend([v.layer, v.shade, 0, 0]);
        }
        bytes.extend(u32::try_from(model.indices.len())?.to_le_bytes());
        for i in &model.indices {
            bytes.extend(i.to_le_bytes());
        }
    }
    std::fs::write(out, &bytes)?;
    println!(
        "{}: {} layers, {} models, {} KiB",
        out.display(),
        layers.images.len(),
        models.len(),
        bytes.len() / 1024
    );
    Ok(())
}

struct Vertex {
    position: [f32; 3],
    normal: [i8; 4],
    uv: [f32; 2],
    layer: u8,
    shade: u8,
}

struct Model {
    vertices: Vec<Vertex>,
    indices: Vec<u16>,
}

/// The texture array's layers, each named by the image it came from.
#[derive(Default)]
struct Layers {
    by_name: BTreeMap<String, u8>,
    images: Vec<Rgba>,
}

impl Layers {
    /// The layer holding `material`'s base colour, baked the first time.
    fn of(&mut self, doc: &Gltf, material: &gltf::Material<'_>) -> Result<u8> {
        let image = material
            .pbr_metallic_roughness()
            .base_color_texture()
            .ok_or("a material with no base colour texture")?
            .texture()
            .source();
        let name = image
            .name()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("image {}", image.index()));
        let opaque = material.alpha_mode() == gltf::material::AlphaMode::Opaque;
        let key = format!("{name}{}", if opaque { "" } else { " cut" });
        if let Some(&layer) = self.by_name.get(&key) {
            return Ok(layer);
        }
        let mut texels = resample(&decode_png(embedded(doc, image)?)?, LAYER);
        if opaque {
            for t in texels.pixels.as_chunks_mut::<4>().0 {
                t[3] = 255;
            }
        } else {
            bleed(&mut texels);
        }
        let layer = u8::try_from(self.images.len())?;
        self.images.push(texels);
        self.by_name.insert(key, layer);
        Ok(layer)
    }
}

/// Every primitive in `doc` but those whose material is named `without`.
fn read_model(doc: &Gltf, layers: &mut Layers, without: &str) -> Result<Model> {
    let bin = doc.blob.as_deref().ok_or("no binary chunk")?;
    let scene = doc
        .default_scene()
        .or_else(|| doc.scenes().next())
        .ok_or("no scene")?;
    let mut out = Model {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    let mut stack: Vec<(gltf::Node<'_>, Mat4)> =
        scene.nodes().map(|n| (n, Mat4::IDENTITY)).collect();
    while let Some((node, parent)) = stack.pop() {
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|c| (c, world)));
        let Some(mesh) = node.mesh() else { continue };
        let turn = world.inverse().transpose();
        for prim in mesh.primitives() {
            if !without.is_empty() && prim.material().name() == Some(without) {
                continue;
            }
            let layer = layers.of(doc, &prim.material())?;
            let reader = prim.reader(|b| (b.index() == 0).then_some(bin));
            let positions: Vec<[f32; 3]> = reader.read_positions().ok_or("no positions")?.collect();
            let normals: Vec<[f32; 3]> = reader.read_normals().ok_or("no normals")?.collect();
            let uvs: Vec<[f32; 2]> = reader
                .read_tex_coords(0)
                .ok_or("no texture coordinates")?
                .into_f32()
                .collect();
            let shades: Vec<f32> = match reader.read_colors(0) {
                Some(c) => c
                    .into_rgb_f32()
                    .map(|[r, g, b]| (r + g + b) / 3.0)
                    .collect(),
                None => vec![1.0; positions.len()],
            };
            let base = u16::try_from(out.vertices.len())?;
            for (i, p) in positions.iter().enumerate() {
                let n = turn
                    .transform_vector3(Vec3::from(*normals.get(i).ok_or("short normals")?))
                    .normalize_or(Vec3::Y);
                let snorm = |c: f32| (c * 127.0).round().clamp(-127.0, 127.0) as i8;
                out.vertices.push(Vertex {
                    position: world.transform_point3(Vec3::from(*p)).to_array(),
                    normal: [snorm(n.x), snorm(n.y), snorm(n.z), 0],
                    uv: *uvs.get(i).ok_or("short texture coordinates")?,
                    layer,
                    shade: (shades.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0) * 255.0).round()
                        as u8,
                });
            }
            u16::try_from(out.vertices.len()).map_err(|_| "over 65535 vertices")?;
            let indices: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..positions.len() as u32).collect(),
            };
            for i in indices {
                out.indices.push(base + u16::try_from(i)?);
            }
        }
    }
    if out.indices.is_empty() {
        return Err("no triangles".into());
    }
    Ok(out)
}

/// The bytes of an image stored in the GLB's binary chunk.
fn embedded<'a>(doc: &'a Gltf, image: gltf::Image<'_>) -> Result<&'a [u8]> {
    let gltf::image::Source::View { view, mime_type } = image.source() else {
        return Err("the texture is not embedded".into());
    };
    if mime_type != "image/png" {
        return Err(format!("a {mime_type} texture, not PNG").into());
    }
    let bin = doc.blob.as_deref().ok_or("no binary chunk")?;
    Ok(bin
        .get(view.offset()..view.offset() + view.length())
        .ok_or("texture out of range")?)
}

/// An sRGB image, four bytes a texel.
struct Rgba {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Rgba {
    fn png(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::High);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.pixels)?;
        writer.finish()?;
        Ok(out)
    }
}

fn decode_png(bytes: &[u8]) -> Result<Rgba> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("an image too large")?];
    let info = reader.next_frame(&mut buf)?;
    let texels = (info.width * info.height) as usize;
    let pixels = match info.color_type {
        png::ColorType::Rgba => buf[..texels * 4].to_vec(),
        png::ColorType::Rgb => buf[..texels * 3]
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::Grayscale => buf[..texels].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..texels * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        other => return Err(format!("a {other:?} texture").into()),
    };
    Ok(Rgba {
        width: info.width,
        height: info.height,
        pixels,
    })
}

fn to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

/// `image` scaled to `size` square, each texel the average of the area it
/// covers: colour in linear light, weighted by alpha, so the clear texels
/// around a leaf don't tint its edge.
fn resample(image: &Rgba, size: u32) -> Rgba {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        let y0 = y * image.height / size;
        let y1 = ((y + 1) * image.height / size).max(y0 + 1);
        for x in 0..size {
            let x0 = x * image.width / size;
            let x1 = ((x + 1) * image.width / size).max(x0 + 1);
            let (mut rgb, mut alpha, mut n) = ([0.0f32; 3], 0.0f32, 0.0f32);
            for sy in y0..y1.min(image.height) {
                for sx in x0..x1.min(image.width) {
                    let i = ((sy * image.width + sx) * 4) as usize;
                    let a = f32::from(image.pixels[i + 3]) / 255.0;
                    for (c, sum) in rgb.iter_mut().enumerate() {
                        *sum += to_linear(image.pixels[i + c]) * a;
                    }
                    alpha += a;
                    n += 1.0;
                }
            }
            let a = alpha / n.max(1.0);
            let w = alpha.max(1e-6);
            pixels.extend([
                to_srgb(rgb[0] / w),
                to_srgb(rgb[1] / w),
                to_srgb(rgb[2] / w),
                (a * 255.0).round() as u8,
            ]);
        }
    }
    Rgba {
        width: size,
        height: size,
        pixels,
    }
}

/// Spreads the colour of a cutout's visible texels into the clear ones
/// around it, so filtering at its edge, and in its smaller mips, never
/// blends in a colour nobody painted.
fn bleed(image: &mut Rgba) {
    let (w, h) = (image.width as i64, image.height as i64);
    let mut known: Vec<bool> = image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|t| t[3] > 8)
        .collect();
    if !known.contains(&true) {
        return;
    }
    while known.contains(&false) {
        let mut next = known.clone();
        let mut fills = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if known[i] {
                    continue;
                }
                let (mut sum, mut n) = ([0u32; 3], 0u32);
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w || ny >= h {
                        continue;
                    }
                    let j = (ny * w + nx) as usize;
                    if known[j] {
                        for (c, s) in sum.iter_mut().enumerate() {
                            *s += u32::from(image.pixels[j * 4 + c]);
                        }
                        n += 1;
                    }
                }
                if n > 0 {
                    fills.push((i, sum.map(|s| (s / n) as u8)));
                    next[i] = true;
                }
            }
        }
        for (i, rgb) in fills {
            image.pixels[i * 4..i * 4 + 3].copy_from_slice(&rgb);
        }
        known = next;
    }
}
