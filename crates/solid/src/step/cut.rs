//! Hands faces to the kernel and gets triangles.

use super::file::File;
use super::plain;
use crate::Fineness;
use occt_geom::GeomSurface;
use occt_mesh::{IncrementalMesh, Parameters, Triangulation};
use occt_topo::top_exp::Explorer;
use occt_topo::{Face, Orientation, ShapeEnum};
use std::collections::HashMap;
use std::fmt::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[derive(Default)]
pub struct Cut {
    pub points: Vec<[f64; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    /// Faces that have no triangles.
    pub lost: usize,
}

pub fn cut(file: &File, context: Option<u64>, faces: &[u64], fineness: Fineness) -> Cut {
    let text = alone(file, context, faces);
    let result = catch_unwind(AssertUnwindSafe(|| mesh(&text, faces, fineness)));
    let mut out = Cut::default();
    match result {
        Ok(Some((cut, lost))) => {
            out = cut;
            for face in lost {
                out.add_plain(file, context, face, &fineness);
            }
        }
        // The kernel is young. If it gives up on a face, only that one is lost.
        _ if faces.len() > 1 => {
            for half in faces.chunks(faces.len().div_ceil(2)) {
                out.append(cut(file, context, half, fineness));
            }
        }
        _ => out.add_plain(file, context, faces[0], &fineness),
    }
    out
}

impl Cut {
    fn append(&mut self, other: Cut) {
        let first = self.points.len() as u32;
        self.points.extend(other.points);
        self.normals.extend(other.normals);
        self.triangles.extend(other.triangles.iter().map(|t| t.map(|i| i + first)));
        self.lost += other.lost;
    }

    fn add_plain(&mut self, file: &File, context: Option<u64>, face: u64, fineness: &Fineness) {
        match plain::cut(file, context, face, fineness) {
            Some(cut) => self.append(cut),
            None => self.lost += 1,
        }
    }
}

/// A STEP file with nothing but these faces.
fn alone(file: &File, context: Option<u64>, faces: &[u64]) -> String {
    let ids = file.below(faces.iter().copied().chain(context));
    let mut out = String::with_capacity(ids.len() * 64);
    out.push_str("DATA;\n");
    for id in &ids {
        if let Some(text) = file.text(*id) {
            let _ = writeln!(out, "#{id}={text};");
        }
    }
    let free = ids.iter().max().map_or(1, |m| m.saturating_add(1));
    let _ = write!(out, "#{free}=OPEN_SHELL('',(");
    for (i, id) in faces.iter().enumerate() {
        let _ = write!(out, "{}#{id}", if i > 0 { "," } else { "" });
    }
    out.push_str("));\nENDSEC;\n");
    out
}

/// The triangles of the faces, and which faces have none.
fn mesh(text: &str, faces: &[u64], fineness: Fineness) -> Option<(Cut, Vec<u64>)> {
    let read = occt_io::read_step(text.as_bytes()).ok()?;
    // It warns of each face that it leaves out. The others are in order.
    let mut lost: Vec<u64> = read
        .warnings
        .iter()
        .filter_map(|w| w.strip_prefix("skipped face #")?.split(' ').next()?.parse().ok())
        .collect();
    let kept: Vec<u64> = faces.iter().copied().filter(|f| !lost.contains(f)).collect();
    let parameters = Parameters {
        deflection: fineness.distance,
        angle: fineness.angle,
        in_parallel: false,
        ..Parameters::default()
    };
    let result = IncrementalMesh::with_parameters(&read.shape, parameters).into_result();
    if result.faces.len() != kept.len() {
        return None;
    }
    // The triangles come with the largest face first, and don't tell which way a face looks.
    let whole = Explorer::new(&read.shape, ShapeEnum::Face, ShapeEnum::Shape);
    let known: HashMap<_, _> = whole
        .zip(kept)
        .map(|(f, id)| (f.tshape_addr(), (id, f.orientation() == Orientation::Reversed)))
        .collect();
    let mut out = Cut::default();
    for (face, triangles) in &result.faces {
        let (id, is_turned) = *known.get(&face.as_shape().tshape_addr())?;
        match triangles.as_ref().filter(|t| !t.triangles.is_empty()) {
            Some(t) => add(&mut out, face, t, is_turned),
            None => lost.push(id),
        }
    }
    Some((out, lost))
}

fn add(out: &mut Cut, face: &Face, t: &Triangulation, is_turned: bool) {
    let first = out.points.len();
    out.points.extend(t.nodes.iter().map(|p| [p.x(), p.y(), p.z()]));
    let mut flat = vec![[0.0f64; 3]; t.nodes.len()];
    for t in &t.triangles {
        let mut corners = t.map(|n| n.wrapping_sub(1));
        if corners.iter().any(|&i| i >= flat.len()) {
            continue;
        }
        if is_turned {
            corners.swap(1, 2);
        }
        let [a, b, c] = corners.map(|i| out.points[first + i]);
        let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for i in corners {
            (0..3).for_each(|k| flat[i][k] += n[k]);
        }
        out.triangles.push(corners.map(|i| (first + i) as u32));
    }
    let surface = occt_topo::brep::tool::surface(face).0;
    for (i, flat) in flat.iter().enumerate() {
        // The surface knows its true direction, which makes round things look round.
        let exact = t.uv_nodes.get(i).zip(surface.as_ref()).and_then(|(uv, s)| {
            let d = s.d1(uv.x(), uv.y()).ok()?;
            let n = d.d1u.crossed(&d.d1v);
            unit([n.x(), n.y(), n.z()])
        });
        // Where that is not clear, as at the tip of a cone, the triangles tell.
        let around = unit(*flat);
        let normal = match (exact, around) {
            (Some(e), Some(a)) => {
                let along = e[0] * a[0] + e[1] * a[1] + e[2] * a[2];
                if along < 0.0 { e.map(|v| -v) } else { e }
            }
            (e, a) => e.or(a).unwrap_or([0.0, 0.0, 1.0]),
        };
        out.normals.push(normal.map(|v| v as f32));
    }
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (length > 1e-14 && length.is_finite()).then(|| v.map(|c| c / length))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wall of a cylinder, a whole one and a half, and a flat face, as seen from both sides.
    const TEXT: &str = "#1=CARTESIAN_POINT('',(0.,0.,0.));#2=DIRECTION('',(0.,0.,1.));\
        #3=DIRECTION('',(1.,0.,0.));#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);#5=CARTESIAN_POINT('',(0.,0.,3.));\
        #6=AXIS2_PLACEMENT_3D('',#5,#2,#3);#7=CIRCLE('',#4,2.);#8=CIRCLE('',#6,2.);\
        #9=CYLINDRICAL_SURFACE('',#4,2.);#10=PLANE('',#4);\
        #11=CARTESIAN_POINT('',(2.,0.,0.));#12=CARTESIAN_POINT('',(2.,0.,3.));\
        #13=CARTESIAN_POINT('',(-2.,0.,0.));#14=CARTESIAN_POINT('',(-2.,0.,3.));\
        #15=VERTEX_POINT('',#11);#16=VERTEX_POINT('',#12);#17=VERTEX_POINT('',#13);#18=VERTEX_POINT('',#14);\
        #19=VECTOR('',#2,1.);#20=LINE('',#11,#19);#21=LINE('',#13,#19);\
        #22=EDGE_CURVE('',#15,#16,#20,.T.);#23=EDGE_CURVE('',#17,#18,#21,.T.);\
        #24=EDGE_CURVE('',#15,#15,#7,.T.);#25=EDGE_CURVE('',#16,#16,#8,.T.);\
        #26=EDGE_CURVE('',#15,#17,#7,.T.);#27=EDGE_CURVE('',#16,#18,#8,.T.);\
        #30=ORIENTED_EDGE('',*,*,#24,.T.);#31=ORIENTED_EDGE('',*,*,#22,.T.);\
        #32=ORIENTED_EDGE('',*,*,#25,.F.);#33=ORIENTED_EDGE('',*,*,#22,.F.);\
        #34=EDGE_LOOP('',(#30,#31,#32,#33));#35=FACE_OUTER_BOUND('',#34,.T.);\
        #40=ORIENTED_EDGE('',*,*,#24,.F.);#41=ORIENTED_EDGE('',*,*,#25,.T.);\
        #42=EDGE_LOOP('',(#40,#31,#41,#33));#43=FACE_OUTER_BOUND('',#42,.T.);\
        #50=ORIENTED_EDGE('',*,*,#26,.T.);#51=ORIENTED_EDGE('',*,*,#23,.T.);\
        #52=ORIENTED_EDGE('',*,*,#27,.F.);#53=EDGE_LOOP('',(#50,#51,#52,#33));#54=FACE_OUTER_BOUND('',#53,.T.);\
        #60=ORIENTED_EDGE('',*,*,#26,.F.);#61=ORIENTED_EDGE('',*,*,#27,.T.);#62=ORIENTED_EDGE('',*,*,#23,.F.);\
        #63=EDGE_LOOP('',(#31,#61,#62,#60));#64=FACE_OUTER_BOUND('',#63,.T.);\
        #70=EDGE_LOOP('',(#30));#71=FACE_OUTER_BOUND('',#70,.T.);\
        #72=EDGE_LOOP('',(#40));#73=FACE_OUTER_BOUND('',#72,.T.);\
        #80=ADVANCED_FACE('',(#35),#9,.T.);#81=ADVANCED_FACE('',(#43),#9,.F.);\
        #82=ADVANCED_FACE('',(#54),#9,.T.);#83=ADVANCED_FACE('',(#64),#9,.F.);\
        #84=ADVANCED_FACE('',(#71),#10,.T.);#85=ADVANCED_FACE('',(#73),#10,.F.);";

    /// Whether a face looks the way of its surface, or against it.
    fn side(face: u64) -> &'static str {
        let file = File::new(TEXT).unwrap();
        let cut = cut(&file, None, &[face], Fineness::default());
        let is_flat = face >= 84;
        let along = |i: usize, n: [f32; 3]| {
            let p = cut.points[i];
            if is_flat { n[2] } else { n[0] * p[0] as f32 + n[1] * p[1] as f32 }
        };
        let mut sides = cut.triangles.iter().flat_map(|t| {
            let [a, b, c] = t.map(|i| cut.points[i as usize]);
            let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
            let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let i = t[0] as usize;
            [along(i, n.map(|c| c as f32)), along(i, cut.normals[i])]
        });
        let first = sides.next().unwrap() > 0.0;
        if sides.any(|s| (s > 0.0) != first) { "both" } else if first { "along" } else { "against" }
    }

    #[test]
    fn faces_look_outwards() {
        let found = [80, 81, 82, 83, 84, 85].map(side);
        assert_eq!(found, ["along", "against", "along", "against", "along", "against"]);
        // Together they come back in another order, each still with its own side.
        let file = File::new(TEXT).unwrap();
        let cut = cut(&file, None, &[85, 81, 80], Fineness::default());
        let round = |i: &usize| cut.normals[*i][2].abs() < 0.5;
        let outwards = |i: &usize| f64::from(cut.normals[*i][0]) * cut.points[*i][0] > 0.0;
        let sides: Vec<bool> = (0..cut.points.len()).filter(round).map(|i| outwards(&i)).collect();
        assert!(sides.contains(&true) && sides.contains(&false));
        assert!(cut.normals.iter().all(|n| n[2] < 0.5));
    }
}
