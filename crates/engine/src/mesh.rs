//! The unit meshes behind each `Shape`. Round shapes are lathed: a profile of
//! (radius, y) points with their normals, swept around the Y axis. The blob
//! is a subdivided icosahedron pushed out in lumps.

use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::Vec3;

use crate::draw::Shape;

/// Position, then normal.
pub type Vertex = [f32; 6];

#[derive(Debug)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u16>,
}

const SEGMENTS: usize = 32;
const RINGS: usize = 16;

pub fn build(shape: Shape) -> MeshData {
    match shape {
        Shape::Box => cube(),
        Shape::Cylinder => lathe(&[
            [0.0, 0.5, 0.0, 1.0],
            [0.5, 0.5, 0.0, 1.0],
            [0.5, 0.5, 1.0, 0.0],
            [0.5, -0.5, 1.0, 0.0],
            [0.5, -0.5, 0.0, -1.0],
            [0.0, -0.5, 0.0, -1.0],
        ]),
        Shape::Sphere => lathe(&arc(0.0, PI, RINGS, 0.0)),
        Shape::Capsule => {
            let mut profile = arc(0.0, FRAC_PI_2, RINGS / 2, 0.5);
            profile.extend(arc(FRAC_PI_2, PI, RINGS / 2, -0.5));
            lathe(&profile)
        }
        Shape::Cone => {
            // The slant's outward normal: (height, radius) normalised.
            let (nr, ny) = (1.0 / 1.25f32.sqrt(), 0.5 / 1.25f32.sqrt());
            lathe(&[
                [0.0, 0.5, nr, ny],
                [0.5, -0.5, nr, ny],
                [0.5, -0.5, 0.0, -1.0],
                [0.0, -0.5, 0.0, -1.0],
            ])
        }
        Shape::Torus => ring(TORUS_RING, TORUS_TUBE),
        Shape::Ring => ring(RING_RING, RING_TUBE),
        Shape::Blob => blob(),
        Shape::Prism => prism(),
    }
}

/// The torus's ring and tube radii: 0.5 across and 0.3 thick.
const TORUS_RING: f32 = 0.35;
const TORUS_TUBE: f32 = 0.15;
/// The ring's: 0.5 across and 0.08 thick.
const RING_RING: f32 = 0.46;
const RING_TUBE: f32 = 0.04;

/// A tube of radius `tube` swept around a circle of radius `radius`.
fn ring(radius: f32, tube: f32) -> MeshData {
    lathe(
        &(0..=RINGS * 2)
            .map(|i| {
                let t = i as f32 / (RINGS * 2) as f32 * TAU;
                let (s, c) = t.sin_cos();
                [radius + tube * s, tube * c, s, c]
            })
            .collect::<Vec<_>>(),
    )
}
const BLOB_SUBDIVISIONS: usize = 2;

/// A lumpy ball no more than 0.5 from the centre anywhere.
fn blob() -> MeshData {
    let t = (1.0 + 5f32.sqrt()) / 2.0;
    let mut points: Vec<Vec3> = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ]
    .map(|p| Vec3::from(p).normalize())
    .to_vec();
    let mut faces: Vec<[u16; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    for _ in 0..BLOB_SUBDIVISIONS {
        let mut middles: BTreeMap<(u16, u16), u16> = BTreeMap::new();
        let mut middle = |a: u16, b: u16, points: &mut Vec<Vec3>| {
            *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                let p = (points[a as usize] + points[b as usize]).normalize();
                points.push(p);
                (points.len() - 1) as u16
            })
        };
        faces = faces
            .into_iter()
            .flat_map(|[a, b, c]| {
                let ab = middle(a, b, &mut points);
                let bc = middle(b, c, &mut points);
                let ca = middle(c, a, &mut points);
                [[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]
            })
            .collect();
    }
    let lumps: [(Vec3, f32); 7] = [
        (Vec3::new(0.3, 0.9, 0.2), 0.16),
        (Vec3::new(-0.8, 0.3, 0.4), 0.12),
        (Vec3::new(0.7, -0.1, -0.6), 0.13),
        (Vec3::new(-0.2, 0.2, -0.95), 0.1),
        (Vec3::new(0.1, -0.9, 0.3), 0.08),
        (Vec3::new(0.9, 0.3, 0.5), 0.1),
        (Vec3::new(-0.6, -0.5, -0.3), 0.09),
    ];
    let radius = |d: Vec3| {
        let lumpy: f32 = lumps
            .iter()
            .map(|&(at, w)| w * d.dot(at.normalize()).max(0.0).powi(3))
            .sum();
        let ripple = 0.035 * (7.0 * d.x).sin() * (6.0 * d.y + 1.0).sin() * (8.0 * d.z + 2.0).sin();
        1.0 + lumpy + ripple
    };
    let mut points: Vec<Vec3> = points.into_iter().map(|d| d * radius(d)).collect();
    let far = points.iter().map(|p| p.length()).fold(0.0, f32::max);
    for p in &mut points {
        *p *= 0.5 / far;
    }
    let mut normals = vec![Vec3::ZERO; points.len()];
    for &[a, b, c] in &faces {
        let [pa, pb, pc] = [a, b, c].map(|i| points[i as usize]);
        let n = (pb - pa).cross(pc - pa);
        for i in [a, b, c] {
            normals[i as usize] += n;
        }
    }
    MeshData {
        vertices: points
            .iter()
            .zip(&normals)
            .map(|(p, n)| {
                let n = n.normalize_or(*p);
                [p.x, p.y, p.z, n.x, n.y, n.z]
            })
            .collect(),
        indices: faces.into_iter().flatten().collect(),
    }
}

/// A wedge: a triangle across X and Y, its base on y = -0.5 and its ridge
/// along Z at x = 0, y = 0.5, run along Z from -0.5 to 0.5.
fn prism() -> MeshData {
    let corners = [[-0.5f32, -0.5], [0.5, -0.5], [0.0, 0.5]];
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut quad = |q: [[f32; 3]; 4], n: [f32; 3], vertices: &mut Vec<Vertex>| {
        let base = vertices.len() as u16;
        for p in q {
            vertices.push([p[0], p[1], p[2], n[0], n[1], n[2]]);
        }
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    };
    for i in 0..3 {
        let [ax, ay] = corners[i];
        let [bx, by] = corners[(i + 1) % 3];
        let n = Vec3::new(by - ay, ax - bx, 0.0).normalize();
        // Corners run counter-clockwise seen from +Z, so (dy, -dx) points out.
        quad(
            [[ax, ay, 0.5], [ax, ay, -0.5], [bx, by, -0.5], [bx, by, 0.5]],
            n.to_array(),
            &mut vertices,
        );
    }
    for (z, order) in [(0.5f32, [0usize, 1, 2]), (-0.5, [0, 2, 1])] {
        let base = vertices.len() as u16;
        for k in order {
            let [x, y] = corners[k];
            vertices.push([x, y, z, 0.0, 0.0, z * 2.0]);
        }
        indices.extend([base, base + 1, base + 2]);
    }
    MeshData { vertices, indices }
}

/// Points on a radius 0.5 arc from polar angle `from` to `to`, lifted by
/// `dy`. Polar angle 0 is straight up.
fn arc(from: f32, to: f32, steps: usize, dy: f32) -> Vec<[f32; 4]> {
    (0..=steps)
        .map(|i| {
            let t = from + (to - from) * i as f32 / steps as f32;
            let (s, c) = t.sin_cos();
            [0.5 * s, 0.5 * c + dy, s, c]
        })
        .collect()
}

/// Sweeps `profile` (radius, y, normal radial, normal y), ordered top to
/// bottom, around Y. Repeating a point with a new normal makes a crease.
fn lathe(profile: &[[f32; 4]]) -> MeshData {
    let mut vertices = Vec::with_capacity(profile.len() * (SEGMENTS + 1));
    for &[r, y, nr, ny] in profile {
        for j in 0..=SEGMENTS {
            let (s, c) = (j as f32 / SEGMENTS as f32 * TAU).sin_cos();
            vertices.push([r * s, y, r * c, nr * s, ny, nr * c]);
        }
    }
    let row = SEGMENTS as u16 + 1;
    let mut indices = Vec::new();
    for k in 0..profile.len() as u16 - 1 {
        for j in 0..SEGMENTS as u16 {
            let (a, b) = (k * row + j, k * row + j + 1);
            let (c, d) = (a + row, b + row);
            indices.extend([a, c, d, a, d, b]);
        }
    }
    MeshData { vertices, indices }
}

fn cube() -> MeshData {
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for axis in 0..3 {
        for sign in [-1.0f32, 1.0] {
            let mut n = [0.0; 3];
            n[axis] = sign;
            // Two axes spanning the face, ordered so u x v points along n.
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let base = vertices.len() as u16;
            for (du, dv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let mut p = [0.0; 3];
                p[axis] = 0.5 * sign;
                p[u] = 0.5 * du * sign;
                p[v] = 0.5 * dv;
                vertices.push([p[0], p[1], p[2], n[0], n[1], n[2]]);
            }
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    MeshData { vertices, indices }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn pos(v: &Vertex) -> Vec3 {
        Vec3::from_slice(&v[..3])
    }

    /// Back-face culling depends on it, and so does lighting.
    #[test]
    fn every_triangle_winds_counter_clockwise_seen_from_outside() {
        for shape in Shape::ALL {
            let m = build(shape);
            let mut real = 0;
            for t in m.indices.chunks(3) {
                let [a, b, c] = [0, 1, 2].map(|i| pos(&m.vertices[t[i] as usize]));
                let face = (b - a).cross(c - a);
                // Lathe poles and creases leave slivers with no area.
                if face.length() < 1e-6 {
                    continue;
                }
                real += 1;
                let n: Vec3 = t
                    .iter()
                    .map(|&i| Vec3::from_slice(&m.vertices[i as usize][3..]))
                    .sum();
                assert!(face.dot(n) > 0.0, "{shape:?} triangle {t:?}");
            }
            assert!(real >= 8, "{shape:?}");
        }
    }

    #[test]
    fn unit_shapes_have_their_documented_extents() {
        for (shape, half) in [
            (Shape::Box, Vec3::splat(0.5)),
            (Shape::Cylinder, Vec3::splat(0.5)),
            (Shape::Sphere, Vec3::splat(0.5)),
            (Shape::Capsule, Vec3::new(0.5, 1.0, 0.5)),
            (Shape::Cone, Vec3::splat(0.5)),
            (Shape::Torus, Vec3::new(0.5, 0.15, 0.5)),
            (Shape::Ring, Vec3::new(0.5, 0.04, 0.5)),
        ] {
            let m = build(shape);
            let max = m.vertices.iter().map(pos).fold(Vec3::MIN, Vec3::max);
            let min = m.vertices.iter().map(pos).fold(Vec3::MAX, Vec3::min);
            assert!(max.abs_diff_eq(half, 1e-5), "{shape:?} max {max}");
            assert!(min.abs_diff_eq(-half, 1e-5), "{shape:?} min {min}");
            for v in &m.vertices {
                assert!((Vec3::from_slice(&v[3..]).length() - 1.0).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn every_shape_lies_within_its_reach() {
        for shape in Shape::ALL {
            let far = build(shape)
                .vertices
                .iter()
                .map(|v| pos(v).length())
                .fold(0.0, f32::max);
            assert!(far <= crate::draw::SHAPE_REACH + 1e-5, "{shape:?} {far}");
        }
    }

    #[test]
    fn the_prism_rises_from_a_flat_base_to_a_ridge() {
        let m = build(Shape::Prism);
        let max = m.vertices.iter().map(pos).fold(Vec3::MIN, Vec3::max);
        let min = m.vertices.iter().map(pos).fold(Vec3::MAX, Vec3::min);
        assert!(max.abs_diff_eq(Vec3::splat(0.5), 1e-6), "max {max}");
        assert!(min.abs_diff_eq(Vec3::splat(-0.5), 1e-6), "min {min}");
        let top: Vec<Vec3> = m.vertices.iter().map(pos).filter(|p| p.y > 0.49).collect();
        assert!(top.iter().all(|p| p.x.abs() < 1e-6), "ridge {top:?}");
    }

    /// Foliage and rocks rely on it: no seams, no spikes, round enough to
    /// stand in for a sphere.
    #[test]
    fn the_blob_is_a_closed_lumpy_ball_within_the_unit_sphere() {
        let m = build(Shape::Blob);
        let radii: Vec<f32> = m.vertices.iter().map(|v| pos(v).length()).collect();
        let far = radii.iter().copied().fold(0.0, f32::max);
        let near = radii.iter().copied().fold(1.0, f32::min);
        assert!((far - 0.5).abs() < 1e-5, "far {far}");
        assert!(near > 0.35 && near < 0.48, "near {near}: lumpy but whole");
        let mut edges = BTreeMap::new();
        for t in m.indices.chunks(3) {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        assert!(
            edges.values().all(|&n| n == 2),
            "every edge joins two faces"
        );
        assert!(m.vertices.len() < u16::MAX as usize);
    }
}
