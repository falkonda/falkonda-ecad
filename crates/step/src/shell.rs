//! Solids from triangles, for models that hold nothing better. Triangles in one plane become one
//! face, so boxes have six of them.

use crate::file::{File, Id, P3, cross, dot, refs, sub, unit};
use ecad_solid::{Material, Solid};
use ecad_space::Place;
use std::collections::HashMap;

/// Corners nearer than this are one, in mm.
const GRID: f64 = 1e-4;
/// So far may a corner be from the plane of its face.
const FLAT: f64 = 1e-4;

type Triangle = [u32; 3];

/// One face: its plane and the closed lines around it, the outer one first.
#[derive(Debug, PartialEq)]
struct Face {
    material: usize,
    at: u32,
    normal: P3,
    rings: Vec<Vec<u32>>,
}

/// Writes the solids and gives their numbers, and whether they are closed solids or only surfaces.
pub fn write(f: &mut File, solid: &Solid, place: Option<&Place>) -> (Vec<Id>, bool) {
    let mut points: Vec<P3> = Vec::new();
    let mut known: HashMap<[i64; 3], u32> = HashMap::new();
    let mut triangles: Vec<(usize, Triangle)> = Vec::new();
    for (material, piece) in solid.pieces.iter().enumerate() {
        let own: Vec<u32> = piece
            .points
            .iter()
            .map(|p| {
                let p = place.map_or(*p, |place| place.point(*p)).map(f64::from);
                let key = p.map(|c| (c / GRID).round() as i64);
                *known.entry(key).or_insert_with(|| {
                    points.push(key.map(|c| c as f64 * GRID));
                    points.len() as u32 - 1
                })
            })
            .collect();
        let whole = piece.triangles.iter().map(|t| t.map(|i| own[i as usize]));
        let whole = whole.filter(|[a, b, c]| a != b && b != c && a != c);
        triangles.extend(whole.map(|t| (material, t)));
    }
    let materials: Vec<Material> = solid.pieces.iter().map(|p| p.material).collect();
    let (mut out, mut all_closed) = (Vec::new(), true);
    let mut flat: Vec<Vec<Face>> = Vec::new();
    for mut part in parts(&triangles) {
        let is_closed = is_closed(&part);
        if is_closed && volume(&part, &points) < 0.0 {
            part.iter_mut().for_each(|(_, t)| t.swap(1, 2));
        }
        let faces = faces(&part, &points);
        if faces.is_empty() {
            continue;
        }
        // Letters and marks printed on a body: many, and of no use for a case.
        if !is_closed && faces.len() == 1 {
            flat.push(faces);
            continue;
        }
        all_closed &= is_closed;
        out.push(shell(f, &faces, &points, &materials, is_closed));
    }
    if out.is_empty() {
        all_closed = flat.is_empty();
        out.extend(flat.iter().map(|faces| shell(f, faces, &points, &materials, false)));
    }
    (out, all_closed)
}

fn shell(f: &mut File, faces: &[Face], points: &[P3], materials: &[Material], is_closed: bool) -> Id {
    let mut corners: HashMap<u32, Id> = HashMap::new();
    let mut edges: HashMap<[u32; 2], Id> = HashMap::new();
    let mut ids = Vec::with_capacity(faces.len());
    for face in faces {
        let mut rings = Vec::with_capacity(face.rings.len());
        for ring in &face.rings {
            let mut along = Vec::with_capacity(ring.len());
            for (i, a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                let key = [*a.min(&b), *a.max(&b)];
                let [p, q] = key.map(|c| points[c as usize]);
                let ends = key.map(|c| *corners.entry(c).or_insert_with(|| f.vertex(points[c as usize])));
                let edge = *edges.entry(key).or_insert_with(|| f.straight(ends, [p, q]));
                along.push((edge, *a < b));
            }
            rings.push(f.ring(&along));
        }
        ids.push(f.flat(points[face.at as usize], face.normal, &rings));
    }
    let list = refs(ids.iter().copied());
    let item = if is_closed {
        let shell = f.add(&format!("CLOSED_SHELL('',({list}))"));
        f.add(&format!("MANIFOLD_SOLID_BREP('',#{shell})"))
    } else {
        let shell = f.add(&format!("OPEN_SHELL('',({list}))"));
        f.add(&format!("SHELL_BASED_SURFACE_MODEL('',(#{shell}))"))
    };
    let first = materials[faces[0].material];
    if faces.iter().all(|face| face.material == faces[0].material) {
        f.paint(item, first.color, first.opacity);
    } else {
        for (face, id) in faces.iter().zip(ids) {
            let m = materials[face.material];
            f.paint(id, m.color, m.opacity);
        }
    }
    item
}

/// The edges of a triangle, along it.
fn sides([a, b, c]: Triangle) -> [[u32; 2]; 3] {
    [[a, b], [b, c], [c, a]]
}

/// Triangles that hang together by whole edges.
fn parts(all: &[(usize, Triangle)]) -> Vec<Vec<(usize, Triangle)>> {
    fn root(up: &mut [u32], mut i: u32) -> u32 {
        while up[i as usize] != i {
            up[i as usize] = up[up[i as usize] as usize];
            i = up[i as usize];
        }
        i
    }
    let mut up: Vec<u32> = (0..all.len() as u32).collect();
    let mut at: HashMap<[u32; 2], u32> = HashMap::new();
    for (i, (_, t)) in all.iter().enumerate() {
        for [a, b] in sides(*t) {
            let other = *at.entry([a.min(b), a.max(b)]).or_insert(i as u32);
            let (x, y) = (root(&mut up, i as u32), root(&mut up, other));
            up[x.max(y) as usize] = x.min(y);
        }
    }
    let mut index: HashMap<u32, usize> = HashMap::new();
    let mut out: Vec<Vec<(usize, Triangle)>> = Vec::new();
    for (i, t) in all.iter().enumerate() {
        let n = *index.entry(root(&mut up, i as u32)).or_insert_with(|| {
            out.push(Vec::new());
            out.len() - 1
        });
        out[n].push(*t);
    }
    out
}

/// Whether each edge is used once in each direction.
fn is_closed(part: &[(usize, Triangle)]) -> bool {
    let mut seen: HashMap<[u32; 2], u32> = HashMap::new();
    for side in part.iter().flat_map(|(_, t)| sides(*t)) {
        *seen.entry(side).or_default() += 1;
    }
    seen.iter().all(|([a, b], n)| *n == 1 && seen.get(&[*b, *a]) == Some(&1))
}

fn volume(part: &[(usize, Triangle)], points: &[P3]) -> f64 {
    let of = |t: &Triangle| {
        let [a, b, c] = t.map(|i| points[i as usize]);
        dot(a, cross(b, c)) / 6.0
    };
    part.iter().map(|(_, t)| of(t)).sum()
}

fn faces(part: &[(usize, Triangle)], points: &[P3]) -> Vec<Face> {
    // Twice the area, along the normal.
    let span = |t: &Triangle| {
        let [a, b, c] = t.map(|i| points[i as usize]);
        cross(sub(b, a), sub(c, a))
    };
    let spans: Vec<P3> = part.iter().map(|(_, t)| span(t)).collect();
    let mut beside: HashMap<[u32; 2], Vec<usize>> = HashMap::new();
    for (i, (_, t)) in part.iter().enumerate() {
        for side in sides(*t) {
            beside.entry(side).or_default().push(i);
        }
    }
    let mut order: Vec<usize> = (0..part.len()).collect();
    let size = |i: usize| dot(spans[i], spans[i]);
    order.sort_by(|a, b| size(*b).total_cmp(&size(*a)).then(a.cmp(b)));
    let mut taken = vec![false; part.len()];
    let mut out = Vec::new();
    for seed in order {
        if taken[seed] {
            continue;
        }
        taken[seed] = true;
        let (material, first) = part[seed];
        let normal = unit(spans[seed]);
        let origin = points[first[0] as usize];
        let fits = |i: usize| {
            let (m, t) = &part[i];
            *m == material
                && t.iter().all(|c| dot(sub(points[*c as usize], origin), normal).abs() < FLAT)
                && dot(spans[i], normal) >= 0.0
        };
        let mut group = vec![seed];
        let mut at = 0;
        while at < group.len() {
            for [a, b] in sides(part[group[at]].1) {
                let (own, other) = (&beside[&[a, b]], beside.get(&[b, a]));
                if let ([_], Some([i])) = (own.as_slice(), other.map(Vec::as_slice))
                    && !taken[*i]
                    && fits(*i)
                {
                    taken[*i] = true;
                    group.push(*i);
                }
            }
            at += 1;
        }
        let group: Vec<Triangle> = group.into_iter().map(|i| part[i].1).collect();
        let face = |rings, at, normal| Face { material, at, normal, rings };
        match outline(&group, points, normal) {
            Some(rings) => out.push(face(rings, first[0], normal)),
            // A line that touches itself is better left in triangles.
            None => out.extend(group.iter().map(|t| face(vec![t.to_vec()], t[0], unit(span(t))))),
        }
    }
    out
}

/// The closed lines around some triangles in a plane, the outer one first.
fn outline(group: &[Triangle], points: &[P3], normal: P3) -> Option<Vec<Vec<u32>>> {
    let all: std::collections::HashSet<[u32; 2]> = group.iter().flat_map(|t| sides(*t)).collect();
    let mut next: HashMap<u32, u32> = HashMap::new();
    let mut starts = Vec::new();
    for [a, b] in group.iter().flat_map(|t| sides(*t)) {
        if !all.contains(&[b, a]) {
            if next.insert(a, b).is_some() {
                return None;
            }
            starts.push(a);
        }
    }
    let mut rings = Vec::new();
    for start in starts {
        let mut ring = Vec::new();
        let mut at = start;
        while let Some(to) = next.remove(&at) {
            ring.push(at);
            at = to;
        }
        if ring.is_empty() {
            continue;
        }
        if at != start {
            return None;
        }
        rings.push(ring);
    }
    let area = |ring: &Vec<u32>| {
        let zero = points[ring[0] as usize];
        let at = |i: usize| sub(points[ring[i] as usize], zero);
        (1..ring.len() - 1).map(|i| dot(cross(at(i), at(i + 1)), normal)).sum::<f64>()
    };
    let outer = rings.iter().position(|r| area(r) > 0.0)?;
    if rings.iter().filter(|r| area(r) > 0.0).count() != 1 {
        return None;
    }
    rings.swap(0, outer);
    Some(rings)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box of two materials, the upper face being the second.
    fn cube() -> (Vec<(usize, Triangle)>, Vec<P3>) {
        let corner = |i: u32| [0, 1, 2].map(|k| f64::from(i >> k & 1));
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let cut = |(i, [a, b, c, d]): (usize, &[u32; 4])| {
            let m = usize::from(i == 1);
            [(m, [*a, *b, *c]), (m, [*a, *c, *d])]
        };
        (quads.iter().enumerate().flat_map(cut).collect(), (0..8).map(corner).collect())
    }

    #[test]
    fn a_box_has_six_faces() {
        let (triangles, points) = cube();
        assert!(is_closed(&triangles) && parts(&triangles).len() == 1);
        assert!((volume(&triangles, &points) - 1.0).abs() < 1e-12);
        let found = faces(&triangles, &points);
        assert_eq!(found.len(), 6);
        assert!(found.iter().all(|f| f.rings.len() == 1 && f.rings[0].len() == 4));
        assert_eq!(found.iter().filter(|f| f.material == 1).count(), 1);
        assert!(!is_closed(&triangles[1..]));
    }
}
