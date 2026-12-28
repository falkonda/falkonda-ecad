//! Records of a STEP file (ISO 10303-21, with the names of AP214).

use std::collections::HashMap;
use std::fmt::Write;

pub type Id = usize;
pub type P3 = [f64; 3];

/// Points nearer than this are the same, in mm.
const EXACT: &str = "1.E-04";

pub struct File {
    pub text: String,
    next: Id,
    /// Records that are the same everywhere, such as directions.
    known: HashMap<String, Id>,
    pub units: Id,
    context: Id,
    colors: HashMap<[u32; 4], Id>,
    styled: Vec<Id>,
}

/// A product and its shapes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Product {
    pub definition: Id,
    pub shapes: Id,
}

/// Quotes a text. Letters beyond the plain ones are written by their numbers.
pub fn quoted(text: &str) -> String {
    let mut out = String::from("'");
    for c in text.chars() {
        match c {
            '\'' => out.push_str("''"),
            '\\' => out.push_str("\\\\"),
            ' '..='~' => out.push(c),
            _ if c.is_control() => out.push(' '),
            _ if (c as u32) < 0x10000 => drop(write!(out, "\\X2\\{:04X}\\X0\\", c as u32)),
            _ => drop(write!(out, "\\X4\\{:08X}\\X0\\", c as u32)),
        }
    }
    out.push('\'');
    out
}

/// A number always has a point.
fn real(v: f64, digits: usize) -> String {
    let text = format!("{v:.digits$}");
    let text = text.trim_end_matches('0');
    if matches!(text, "-0." | "0.") { "0.".to_owned() } else { text.to_owned() }
}

fn reals<const N: usize>(v: [f64; N], digits: usize) -> String {
    v.map(|v| real(v, digits)).join(",")
}

pub fn refs(ids: impl IntoIterator<Item = Id>) -> String {
    ids.into_iter().map(|i| format!("#{i}")).collect::<Vec<_>>().join(",")
}

impl File {
    pub fn new() -> File {
        let mut f = File {
            text: String::new(),
            next: 1,
            known: HashMap::new(),
            units: 0,
            context: 0,
            colors: HashMap::new(),
            styled: Vec::new(),
        };
        f.context = f.add("APPLICATION_CONTEXT('core data for automotive mechanical design processes')");
        let context = f.context;
        f.add(&format!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{context})"));
        let mm = f.add("(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))");
        let angle = f.add("(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))");
        let solid = f.add("(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT())");
        let near = f.add(&format!(
            "UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({EXACT}),#{mm},'distance_accuracy_value','confusion accuracy')"
        ));
        f.units = f.add(&format!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{near})) GLOBAL_UNIT_ASSIGNED_CONTEXT((#{mm},#{angle},#{solid})) REPRESENTATION_CONTEXT('Context #1','3D Context with UNIT and UNCERTAINTY'))"
        ));
        f
    }

    pub fn add(&mut self, record: &str) -> Id {
        let id = self.next;
        self.next += 1;
        let _ = writeln!(self.text, "#{id}={record};");
        id
    }

    /// The same record again, if it is there.
    fn once(&mut self, record: String) -> Id {
        if let Some(id) = self.known.get(&record) {
            return *id;
        }
        let id = self.add(&record);
        self.known.insert(record, id);
        id
    }

    /// Puts another file's records in. Gives the number of its first one.
    pub fn take(&mut self, exact: &ecad_solid::Exact) -> Id {
        let first = self.next;
        exact.write(first, &mut self.text);
        self.next += exact.len();
        first
    }

    pub fn point(&mut self, p: P3) -> Id {
        self.once(format!("CARTESIAN_POINT('',({}))", reals(p, 6)))
    }

    pub fn direction(&mut self, d: P3) -> Id {
        self.once(format!("DIRECTION('',({}))", reals(d, 12)))
    }

    pub fn vertex(&mut self, p: P3) -> Id {
        let p = self.point(p);
        self.add(&format!("VERTEX_POINT('',#{p})"))
    }

    /// A place with its own z and x.
    pub fn axes(&mut self, at: P3, z: P3, x: P3) -> Id {
        let (at, z, x) = (self.point(at), self.direction(z), self.direction(x));
        self.add(&format!("AXIS2_PLACEMENT_3D('',#{at},#{z},#{x})"))
    }

    /// A straight edge between two corners.
    pub fn straight(&mut self, [a, b]: [Id; 2], [p, q]: [P3; 2]) -> Id {
        let way = sub(q, p);
        let (at, d) = (self.point(p), self.direction(unit(way)));
        let v = self.add(&format!("VECTOR('',#{d},1.)"));
        let line = self.add(&format!("LINE('',#{at},#{v})"));
        self.add(&format!("EDGE_CURVE('',#{a},#{b},#{line},.T.)"))
    }

    /// An edge on a level circle, to the left around it as seen from above, or to the right.
    pub fn round(&mut self, [a, b]: [Id; 2], center: P3, radius: f64, left: bool) -> Id {
        let axes = self.axes(center, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let circle = self.add(&format!("CIRCLE('',#{axes},{})", real(radius, 9)));
        self.add(&format!("EDGE_CURVE('',#{a},#{b},#{circle},{})", if left { ".T." } else { ".F." }))
    }

    pub fn ring(&mut self, edges: &[(Id, bool)]) -> Id {
        let edges: Vec<Id> = edges
            .iter()
            .map(|(e, along)| self.add(&format!("ORIENTED_EDGE('',*,*,#{e},{})", if *along { ".T." } else { ".F." })))
            .collect();
        self.add(&format!("EDGE_LOOP('',({}))", refs(edges)))
    }

    /// A flat face. The first ring is the outer one, to the left around `normal`.
    pub fn flat(&mut self, at: P3, normal: P3, rings: &[Id]) -> Id {
        let normal = unit(normal);
        let axes = self.axes(at, normal, beside(normal));
        let plane = self.add(&format!("PLANE('',#{axes})"));
        self.face(plane, true, rings)
    }

    /// The wall of an upright cylinder, seen from outside or from inside.
    pub fn wall(&mut self, center: P3, radius: f64, outside: bool, ring: Id) -> Id {
        let axes = self.axes(center, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let surface = self.add(&format!("CYLINDRICAL_SURFACE('',#{axes},{})", real(radius, 9)));
        self.face(surface, outside, &[ring])
    }

    fn face(&mut self, surface: Id, same: bool, rings: &[Id]) -> Id {
        let bounds: Vec<Id> = rings
            .iter()
            .enumerate()
            .map(|(i, r)| self.add(&format!("FACE_{}BOUND('',#{r},.T.)", if i == 0 { "OUTER_" } else { "" })))
            .collect();
        self.add(&format!("ADVANCED_FACE('',({}),#{surface},{})", refs(bounds), if same { ".T." } else { ".F." }))
    }

    /// Gives a solid or a face its colour, as on screen from 0 to 1.
    pub fn paint(&mut self, item: Id, color: [f32; 3], opacity: f32) {
        let key = [color[0], color[1], color[2], opacity].map(f32::to_bits);
        let style = match self.colors.get(&key) {
            Some(s) => *s,
            None => {
                let c = self.add(&format!("COLOUR_RGB('',{})", reals(color.map(f64::from), 6)));
                let fill = self.add(&format!("FILL_AREA_STYLE_COLOUR('',#{c})"));
                let fill = self.add(&format!("FILL_AREA_STYLE('',(#{fill}))"));
                let mut sides = vec![self.add(&format!("SURFACE_STYLE_FILL_AREA(#{fill})"))];
                if opacity < 1.0 {
                    let clear = self.add(&format!("SURFACE_STYLE_TRANSPARENT({})", real(1.0 - f64::from(opacity), 6)));
                    sides.push(self.add(&format!(
                        "SURFACE_STYLE_RENDERING_WITH_PROPERTIES(.NORMAL_SHADING.,#{c},(#{clear}))"
                    )));
                }
                let side = self.add(&format!("SURFACE_SIDE_STYLE('',({}))", refs(sides)));
                let usage = self.add(&format!("SURFACE_STYLE_USAGE(.BOTH.,#{side})"));
                let s = self.add(&format!("PRESENTATION_STYLE_ASSIGNMENT((#{usage}))"));
                self.colors.insert(key, s);
                s
            }
        };
        let styled = self.add(&format!("STYLED_ITEM('color',(#{style}),#{item})"));
        self.styled.push(styled);
    }

    /// A product. `kind` is the name of the record for its shapes.
    pub fn product(&mut self, name: &str, kind: &str, items: &[Id]) -> Product {
        let (name, context) = (quoted(name), self.context);
        let about = self.once(format!("PRODUCT_CONTEXT('',#{context},'mechanical')"));
        let stage = self.once(format!("PRODUCT_DEFINITION_CONTEXT('part definition',#{context},'design')"));
        let product = self.add(&format!("PRODUCT({name},{name},'',(#{about}))"));
        self.add(&format!("PRODUCT_RELATED_PRODUCT_CATEGORY('part',$,(#{product}))"));
        let formed = self.add(&format!("PRODUCT_DEFINITION_FORMATION('','',#{product})"));
        let definition = self.add(&format!("PRODUCT_DEFINITION('design','',#{formed},#{stage})"));
        let property = self.add(&format!("PRODUCT_DEFINITION_SHAPE('','',#{definition})"));
        let units = self.units;
        let shapes = self.add(&format!("{kind}('',({}),#{units})", refs(items.iter().copied())));
        self.add(&format!("SHAPE_DEFINITION_REPRESENTATION(#{property},#{shapes})"));
        Product { definition, shapes }
    }

    /// Shows a product inside of another one, with its own zero point `from` at `to`.
    pub fn put(&mut self, name: &str, inner: Product, outer: Product, [from, to]: [Id; 2]) {
        let name = quoted(name);
        let way = self.add(&format!("ITEM_DEFINED_TRANSFORMATION('','',#{from},#{to})"));
        let relation = self.add(&format!(
            "(REPRESENTATION_RELATIONSHIP('','',#{},#{}) REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{way}) SHAPE_REPRESENTATION_RELATIONSHIP())",
            inner.shapes, outer.shapes
        ));
        let usage = self.add(&format!(
            "NEXT_ASSEMBLY_USAGE_OCCURRENCE({name},{name},'',#{},#{},$)",
            outer.definition, inner.definition
        ));
        let property = self.add(&format!("PRODUCT_DEFINITION_SHAPE('Placement','Placement of an item',#{usage})"));
        self.add(&format!("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#{relation},#{property})"));
    }

    /// The whole file.
    pub fn finish(mut self, name: &str, date: &str) -> String {
        if !self.styled.is_empty() {
            let (styled, units) = (refs(std::mem::take(&mut self.styled)), self.units);
            self.add(&format!("MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',({styled}),#{units})"));
        }
        format!(
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('A circuit board with its parts'),'2;1');\n\
             FILE_NAME({},{},(''),(''),'Falkonda','Falkonda','');\n\
             FILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n{}ENDSEC;\nEND-ISO-10303-21;\n",
            quoted(name),
            quoted(date),
            self.text
        )
    }
}

pub fn sub(a: P3, b: P3) -> P3 {
    std::array::from_fn(|i| a[i] - b[i])
}

pub fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn unit(v: P3) -> P3 {
    let length = dot(v, v).sqrt();
    if length > 0.0 { v.map(|c| c / length) } else { [0.0, 0.0, 1.0] }
}

/// Some direction across to this one.
fn beside(n: P3) -> P3 {
    let other = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let along = dot(n, other);
    unit(std::array::from_fn(|i| other[i] - along * n[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_texts_and_numbers() {
        assert_eq!(quoted("it's 10 µF \\ 😀"), "'it''s 10 \\X2\\00B5\\X0\\F \\\\ \\X4\\0001F600\\X0\\'");
        assert_eq!([real(1.0, 6), real(-0.0, 6), real(0.1 + 0.2, 6), real(-1e-9, 6)], ["1.", "0.", "0.3", "0."]);
    }
}
