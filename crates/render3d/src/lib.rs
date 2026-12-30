//! Draws a board and its parts in 3D with wgpu.
//!
//! The face of the board is one flat shape. Copper, mask, silkscreen and holes are first drawn as
//! coverage, as in 2D, and the face then puts them together for each pixel. So they are as sharp
//! as in 2D at any zoom, and nothing has to be cut into triangles first.
//!
//! While nothing moves, more pictures with other light directions are drawn and averaged, which
//! gives soft shadows and smooth edges.

mod camera;
mod light;
mod mesh;
mod pick;
mod pipes;
mod shot;

pub use camera::{Camera, Ray};
pub use glam;
pub use pick::{Bent, Hit, Picker};
pub use pipes::COLOR as FORMAT;

use bytemuck::{Pod, Zeroable};
use ecad_board::Layer;
use ecad_scene::{Scene, Source as Shown, Surface};
use ecad_solid::Material;
use ecad_space::{Part, Place, Shelf, Source, Space, Stand as Stood};
use glam::{Mat3, Mat4, Vec2, Vec3};
use light::{LIGHTS, Light};
use mesh::{Builder, Instance, Shape};
use pipes::{Bar, Layouts, Pipes, SAMPLES};
use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use wgpu::util::DeviceExt;

/// Pictures that are averaged while nothing moves.
const ROUNDS: u32 = 24;
/// Width and height of the pictures that tell what lies in shadow.
const SHADOW_SIZE: u32 = 1024;
/// Distance between the matrices of lights in their buffer, as every device allows.
const LIGHT_STEP: u64 = 256;

/// What is shown.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Show {
    pub parts: bool,
    /// Parts marked as not to be fitted.
    pub left_out: bool,
    /// Boxes for parts whose models are missing.
    pub rooms: bool,
    pub copper: bool,
    pub mask: bool,
    pub silk: bool,
    pub paste: bool,
    /// Behind the board, in the middle and at the edges, as on screen.
    pub background: [[f32; 3]; 2],
    /// Marks what is chosen.
    pub accent: [f32; 3],
    /// Goes on with a better picture while nothing moves.
    pub refine: bool,
}

impl Default for Show {
    fn default() -> Show {
        Show {
            parts: true,
            left_out: true,
            rooms: true,
            copper: true,
            mask: true,
            silk: true,
            paste: false,
            background: [[0.165, 0.185, 0.215], [0.055, 0.067, 0.086]],
            accent: [0.30, 0.62, 1.0],
            refine: true,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuLight {
    place: Mat4,
    towards: [f32; 3],
    power: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    clip: Mat4,
    eye: [f32; 3],
    grain: f32,
    size: [f32; 2],
    side: f32,
    half: f32,
    mask: [f32; 4],
    silk: [f32; 4],
    finish: [f32; 4],
    copper: [f32; 4],
    paste: [f32; 4],
    body: [f32; 4],
    accent: [f32; 4],
    /// The last number is the size of a pixel at a distance of 1.
    low: [f32; 4],
    high: [f32; 4],
    curve: [f32; 4],
    lights: [GpuLight; LIGHTS],
}

/// Bars and triangles that lie flat on the board.
#[derive(Default)]
struct Flat {
    bars: Option<(wgpu::Buffer, u32)>,
    areas: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
}

/// What one side of the board shows, by channel.
#[derive(Default)]
struct Side {
    layers: [Flat; 4],
    holes: [Flat; 4],
}

struct Board {
    sides: [Side; 2],
    face: Flat,
    /// The walls, and the same with both faces to throw shadows.
    walls: Option<Shape>,
    caster: Option<Shape>,
    look: ecad_space::Look,
    half: f32,
    bounds: [Vec3; 2],
}

/// All parts with the same model.
struct Group {
    source: Source,
    places: Vec<Stand>,
}

struct Stand {
    footprint: u32,
    is_left_out: bool,
    at: Instance,
}

struct Shadows {
    views: Vec<wgpu::TextureView>,
    all: wgpu::TextureView,
}

struct Targets {
    size: (u32, u32),
    samples: wgpu::TextureView,
    /// The same for layers, if several boards take turns.
    cover: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
    layers: wgpu::TextureView,
    holes: wgpu::TextureView,
    layers_bind: wgpu::BindGroup,
    color: wgpu::TextureView,
    color_bind: wgpu::BindGroup,
    sum: wgpu::TextureView,
    sum_bind: wgpu::BindGroup,
    result: wgpu::TextureView,
}

/// One of the boards that are shown together, with its parts, in its own coordinates.
struct Member {
    /// From them to those of all boards. Only turned and shifted.
    place: Mat4,
    /// See [`Stood::curve`].
    curve: [f32; 3],
    frame: wgpu::Buffer,
    frame_bind: wgpu::BindGroup,
    lights: wgpu::Buffer,
    lights_bind: wgpu::BindGroup,
    /// For both of [`Renderer::shadows`].
    scenes: [wgpu::BindGroup; 2],
    board: Option<Board>,
    /// Bodies that belong to no board.
    loose: Option<Shape>,
    shapes: HashMap<Source, Option<Shape>>,
    groups: Vec<Group>,
    rooms: Vec<Stand>,
    chosen: Vec<u32>,
    pointed: Option<u32>,
}

/// What of the instances belongs to a member in this picture.
struct Drawn<'a> {
    casting: Vec<(&'a Shape, std::ops::Range<u32>)>,
    seen: Vec<(&'a Shape, std::ops::Range<u32>)>,
    rooms: std::ops::Range<u32>,
}

pub struct Renderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    layouts: Layouts,
    pipes: Pipes,
    /// For everything there is, used while something moves, and for what is seen just now.
    shadows: [Shadows; 2],
    compare: wgpu::Sampler,
    /// Whether the first of these is up to date.
    has_shadows: bool,
    instances: wgpu::Buffer,
    cube: Option<Shape>,
    targets: Option<Targets>,
    /// See [`Renderer::leave_out`].
    left_out: HashSet<(Layer, u32)>,
    /// At least one.
    members: Vec<Member>,
    last: Option<(Camera, (u32, u32), Show)>,
    /// How many pictures have been drawn since something changed.
    round: u32,
}

fn linear([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    let one = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    [one(r), one(g), one(b), a]
}

impl Renderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Renderer {
        let layouts = Layouts::new(&device, size_of::<Frame>() as u64);
        let pipes = Pipes::new(&device, &layouts);
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: 1024,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let compare = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadows"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let shadows = [(); 2].map(|()| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("shadows"),
                size: wgpu::Extent3d {
                    width: SHADOW_SIZE,
                    height: SHADOW_SIZE,
                    depth_or_array_layers: LIGHTS as u32,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: pipes::SHADOW,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let layer = |i| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: i,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            };
            let all = texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
            Shadows { views: (0..LIGHTS as u32).map(layer).collect(), all }
        });
        let mut cube = Builder::default();
        let glass =
            Material { color: [0.62, 0.68, 0.76], opacity: 0.38, metal: false, roughness: 0.6 };
        cube.mesh(&mesh::cube(), &glass);
        let mut out = Renderer {
            cube: cube.finish(&device),
            layouts,
            pipes,
            shadows,
            compare,
            has_shadows: false,
            instances,
            targets: None,
            left_out: HashSet::new(),
            members: Vec::new(),
            last: None,
            round: 0,
            device,
            queue,
        };
        out.members.push(out.new_member());
        out
    }

    fn new_member(&self) -> Member {
        let device = &self.device;
        let buffer = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let frame = buffer("frame", size_of::<Frame>() as u64);
        let lights = buffer("lights", LIGHT_STEP * LIGHTS as u64);
        let bind = |layout, resources: &[wgpu::BindingResource]| {
            let entries: Vec<_> = (0..)
                .zip(resources)
                .map(|(binding, r)| wgpu::BindGroupEntry { binding, resource: r.clone() })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout,
                entries: &entries,
            })
        };
        let one =
            wgpu::BufferBinding { buffer: &lights, offset: 0, size: wgpu::BufferSize::new(64) };
        let scenes = [0, 1].map(|i| {
            bind(
                &self.layouts.scene,
                &[
                    frame.as_entire_binding(),
                    wgpu::BindingResource::TextureView(&self.shadows[i].all),
                    wgpu::BindingResource::Sampler(&self.compare),
                ],
            )
        });
        Member {
            place: Mat4::IDENTITY,
            curve: [0.0; 3],
            frame_bind: bind(&self.layouts.frame, &[frame.as_entire_binding()]),
            lights_bind: bind(&self.layouts.light, &[wgpu::BindingResource::Buffer(one)]),
            scenes,
            frame,
            lights,
            board: None,
            loose: None,
            shapes: HashMap::new(),
            groups: Vec::new(),
            rooms: Vec::new(),
            chosen: Vec::new(),
            pointed: None,
        }
    }

    /// Shows so many boards together. What is there of the first ones stays.
    pub fn set_count(&mut self, count: usize) {
        let count = count.max(1);
        if count == self.members.len() {
            return;
        }
        self.members.truncate(count);
        while self.members.len() < count {
            self.members.push(self.new_member());
        }
        self.targets = None;
        self.renew();
    }

    /// Puts one of the boards somewhere. It may only be turned and shifted.
    pub fn set_place(&mut self, member: usize, place: &Place) {
        let [a, b, c] = place.axes.map(|a| Vec3::from_array(a).extend(0.0));
        let place = Mat4::from_cols(a, b, c, Vec3::from_array(place.origin).extend(1.0));
        if self.members[member].place != place {
            self.members[member].place = place;
            self.renew();
        }
    }

    /// Puts a plate of a folded board where it is now.
    pub fn set_stand(&mut self, member: usize, stand: &Stood) {
        self.set_place(member, &stand.place);
        if self.members[member].curve != stand.curve {
            self.members[member].curve = stand.curve;
            self.renew();
        }
    }

    /// Takes a board away. Its parts stay.
    pub fn clear_board(&mut self, member: usize) {
        if self.members[member].board.take().is_some() {
            self.renew();
        }
    }

    /// Bodies that are no part of a board, such as cables.
    pub fn set_loose(&mut self, member: usize, solid: &ecad_solid::Solid) {
        self.members[member].loose = Builder::solid(solid).finish(&self.device);
        self.renew();
    }

    fn renew(&mut self) {
        self.has_shadows = false;
        self.round = 0;
    }

    fn vertex_buffer(&self, contents: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let what = wgpu::util::BufferInitDescriptor { label: Some("board"), contents, usage };
        self.device.create_buffer_init(&what)
    }

    fn flat(&self, bars: &[Bar], points: &[[f32; 2]], indices: &[u32]) -> Flat {
        let (vertex, index) = (wgpu::BufferUsages::VERTEX, wgpu::BufferUsages::INDEX);
        Flat {
            bars: (!bars.is_empty()).then(|| {
                (self.vertex_buffer(bytemuck::cast_slice(bars), vertex), bars.len() as u32)
            }),
            areas: (!indices.is_empty()).then(|| {
                let points = self.vertex_buffer(bytemuck::cast_slice(points), vertex);
                let count = indices.len() as u32;
                (points, self.vertex_buffer(bytemuck::cast_slice(indices), index), count)
            }),
        }
    }

    /// Lines in the scenes that come next which are nothing on the board: the edges of areas that only forbid something.
    pub fn leave_out(&mut self, lines: impl IntoIterator<Item = (Layer, u32)>) {
        self.left_out = lines.into_iter().collect();
    }

    /// What a layer of the scene shows, or only the items that `wanted` picks.
    fn sheet(
        &self,
        scene: &Scene,
        space: &Space,
        layer: Layer,
        wanted: Option<&dyn Fn(u32) -> bool>,
    ) -> Flat {
        let Some(s) = scene.sheet(Surface::Layer(layer)) else { return Flat::default() };
        let is_wanted = |item: u32| wanted.is_none_or(|w| w(item));
        let at = |[x, y]: [i32; 2]| space.at(ecad_geom::Pt { x, y });
        let mm = |v: f32| v * 1e-6;
        // A plate has only what is on it, or each of the many plates would draw the whole board.
        let bounds = space.body.bounds;
        let is_near = |min: [f32; 2], max: [f32; 2]| {
            !space.is_plate || (0..2).all(|i| min[i] <= bounds[1][i] && max[i] >= bounds[0][i])
        };
        let bars: Vec<Bar> = s
            .bars
            .iter()
            .filter(|b| is_wanted(b.item) && !self.left_out.contains(&(layer, b.item)))
            .map(|b| Bar {
                center: at(b.center),
                along: [mm(b.along[0]), -mm(b.along[1])],
                across_radius: [mm(b.across), mm(b.radius)],
            })
            .filter(|b| {
                let far = b.along[0].hypot(b.along[1]) + b.across_radius[0].max(b.across_radius[1]);
                is_near(b.center.map(|v| v - far), b.center.map(|v| v + far))
            })
            .collect();
        if wanted.is_none() && !space.is_plate {
            let points: Vec<_> = s.vertices.iter().map(|v| at(v.at)).collect();
            return self.flat(&bars, &points, &s.indices);
        }
        let picked: Vec<u32> = s
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| is_wanted(s.vertices[t[0] as usize].item))
            .filter(|t| {
                let [a, b, c] = t.map(|i| at(s.vertices[i as usize].at));
                let end = |of: fn(f32, f32) -> f32| [of(of(a[0], b[0]), c[0]), of(of(a[1], b[1]), c[1])];
                is_near(end(f32::min), end(f32::max))
            })
            .flatten()
            .copied()
            .collect();
        let points: Vec<_> = picked.iter().map(|i| at(s.vertices[*i as usize].at)).collect();
        let indices: Vec<u32> = (0..picked.len() as u32).collect();
        self.flat(&bars, &points, &indices)
    }

    /// Takes in a board, or the same one after a change.
    pub fn set_board(&mut self, scene: &Scene, space: &Space) {
        self.set_board_of(0, scene, space);
    }

    /// The same for one of several boards.
    pub fn set_board_of(&mut self, member: usize, scene: &Scene, space: &Space) {
        let hole = |h: &ecad_space::Hole| Bar {
            center: h.middle,
            along: h.along,
            across_radius: [h.radius; 2],
        };
        let sides = [0, 1].map(|side| {
            let holes = |plated: bool| {
                let picked =
                    space.body.holes.iter().filter(|h| h.opens[side] && h.plated == plated);
                self.flat(&picked.map(hole).collect::<Vec<_>>(), &[], &[])
            };
            Side {
                layers: space.layers[side].map(|l| l.map_or_else(Flat::default, |l| self.sheet(scene, space, l, None))),
                holes: [holes(true), holes(false), Flat::default(), Flat::default()],
            }
        });
        let body = &space.body;
        let half = body.thickness / 2.0;
        let paint = |[r, g, b, _]: [f32; 4], metal, roughness| Material {
            color: [r, g, b],
            opacity: 1.0,
            metal,
            roughness,
        };
        let look = space.look;
        let (bare, plated) = (paint(look.body, false, 0.8), paint(look.finish, true, 0.35));
        let walls = |faces: bool| {
            let mut out = Builder::default();
            out.mesh(&body.walls, &bare);
            out.mesh(&body.plating, &plated);
            for z in [half, -half].into_iter().filter(|_| faces) {
                let points: Vec<_> = body.face.points.iter().map(|p| [p[0], p[1], z]).collect();
                let normals = vec![[0.0, 0.0, z.signum()]; points.len()];
                out.add(&points, &normals, &body.face.triangles, &bare);
            }
            out.finish(&self.device)
        };
        let [min, max] = body.bounds;
        let board = Board {
            face: self.flat(&[], &body.face.points, body.face.triangles.as_flattened()),
            walls: walls(false),
            caster: walls(true),
            sides,
            look,
            half,
            bounds: [Vec3::new(min[0], min[1], -half), Vec3::new(max[0], max[1], half)],
        };
        self.members[member].board = Some(board);
        self.light_up(member, scene, space);
        self.renew();
    }

    /// Takes in where the parts stand, and the models that are there by now.
    pub fn set_parts(&mut self, space: &Space, shelf: &Shelf) {
        self.set_parts_of(0, space, shelf);
    }

    /// The same for one of several boards. Its shelf must hold only its own models.
    pub fn set_parts_of(&mut self, member: usize, space: &Space, shelf: &Shelf) {
        self.set_parts_from(member, &space.parts, shelf);
    }

    /// The same for parts that stand elsewhere than on the flat board.
    pub fn set_parts_from(&mut self, member: usize, parts: &[Part], shelf: &Shelf) {
        let device = &self.device;
        let m = &mut self.members[member];
        m.groups.clear();
        m.rooms.clear();
        let mut known: HashMap<&Source, usize> = HashMap::new();
        // A footprint with several models needs a box only if none of them is there.
        let mut boxed: Vec<&ecad_space::Part> = Vec::new();
        let mut full: Vec<bool> = Vec::new();
        for p in parts {
            if full.len() <= p.footprint as usize {
                full.resize(p.footprint as usize + 1, false);
            }
            let model = p.source.as_ref().map(|s| (s, shelf.get(s)));
            match model {
                Some((source, Some(Some(solid)))) => {
                    if !m.shapes.contains_key(source) {
                        let shape = Builder::solid(solid).finish(device);
                        m.shapes.insert(source.clone(), shape);
                    }
                    full[p.footprint as usize] = true;
                    let mut at = Instance::new(&p.place);
                    at.opacity = p.opacity;
                    let stand = Stand { footprint: p.footprint, is_left_out: p.is_left_out, at };
                    let i = *known.entry(source).or_insert_with(|| {
                        m.groups.push(Group { source: source.clone(), places: Vec::new() });
                        m.groups.len() - 1
                    });
                    m.groups[i].places.push(stand);
                }
                // Still being read.
                Some((_, None)) => {}
                _ => boxed.push(p),
            }
        }
        let mut last = None;
        for p in boxed {
            if full[p.footprint as usize] || last.replace(p.footprint) == Some(p.footprint) {
                continue;
            }
            let (min, max) = (p.room.min, p.room.max);
            let size = std::array::from_fn(|i| max[i] - min[i]);
            let place = p.room.place.after(&Place::shift(min)).after(&Place::scale(size));
            m.rooms.push(Stand {
                footprint: p.footprint,
                is_left_out: p.is_left_out,
                at: Instance::new(&place),
            });
        }
        self.renew();
    }

    /// Lights up the footprints that are chosen, and the one that is pointed at a little less.
    pub fn choose(&mut self, scene: &Scene, space: &Space, chosen: &[u32], pointed: Option<u32>) {
        self.choose_of(0, scene, space, chosen, pointed);
    }

    /// The same for one of several boards.
    pub fn choose_of(
        &mut self,
        member: usize,
        scene: &Scene,
        space: &Space,
        chosen: &[u32],
        pointed: Option<u32>,
    ) {
        if self.members[member].chosen != chosen {
            self.members[member].chosen = chosen.to_vec();
            self.light_up(member, scene, space);
            self.round = 0;
        }
        if self.members[member].pointed != pointed {
            self.members[member].pointed = pointed;
            self.round = 0;
        }
    }

    /// Lights up one footprint of a board a little.
    pub fn point_at(&mut self, member: usize, pointed: Option<u32>) {
        if self.members[member].pointed != pointed {
            self.members[member].pointed = pointed;
            self.round = 0;
        }
    }

    /// The copper of what is chosen.
    fn light_up(&mut self, member: usize, scene: &Scene, space: &Space) {
        let chosen = &self.members[member].chosen;
        let wanted = |item: u32| match scene.items.get(item as usize).map(|i| i.source) {
            Some(Shown::Pad { footprint, .. }) => chosen.contains(&footprint),
            _ => false,
        };
        let lit = [0, 1].map(|side| match space.layers[side][0] {
            Some(l) if !chosen.is_empty() => self.sheet(scene, space, l, Some(&wanted)),
            _ => Flat::default(),
        });
        if let Some(b) = &mut self.members[member].board {
            for (side, lit) in b.sides.iter_mut().zip(lit) {
                side.holes[2] = lit;
            }
        }
    }

    /// Everything there is, to look at all of it.
    pub fn bounds(&self) -> [Vec3; 2] {
        let nothing = [Vec3::INFINITY, Vec3::NEG_INFINITY];
        let all = self.members.iter().filter_map(|m| Some(around(&m.place, m.bounds()?)));
        let out = all.fold(nothing, |[a, b], [c, d]| [a.min(c), b.max(d)]);
        if out[0].x > out[1].x { [Vec3::splat(-10.0), Vec3::splat(10.0)] } else { out }
    }

    /// The finished picture, in the format [`FORMAT`].
    pub fn picture(&self) -> Option<&wgpu::TextureView> {
        let t = self.targets.as_ref()?;
        Some(if self.round > 1 { &t.result } else { &t.color })
    }

    /// Draws a picture, or makes the last one better if nothing has changed. Tells whether it
    /// would get better still. Only one picture may be drawn between two submissions.
    pub fn draw(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: &Camera,
        size: (u32, u32),
        show: &Show,
    ) -> bool {
        let size = (size.0.max(1), size.1.max(1));
        // Whether to go on makes no other picture.
        let now = (*camera, size, Show { refine: true, ..*show });
        if self.last != Some(now) {
            self.last = Some(now);
            self.round = 0;
        }
        let rounds = if show.refine { ROUNDS + 1 } else { 1 };
        if self.round >= rounds {
            return false;
        }
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            self.targets = Some(self.new_targets(size));
        }
        let round = self.round;
        self.round += 1;
        let all = self.bounds();
        let pixels = Vec2::new(size.0 as f32, size.1 as f32);
        // The first picture uses shadows that are kept, all others have their own.
        let own = (round > 0) as usize;
        let seen = if own == 0 { all } else { seen(camera, pixels, all) };
        let lights = light::dome(round);
        let places = lights.map(|l| light::place(l.towards, seen, all));
        let shift = if round > 0 {
            let part = |k: f32| (round as f32 * k).fract() - 0.5;
            Vec2::new(part(0.754_877_7), part(0.569_840_3))
        } else {
            Vec2::ZERO
        };
        for m in &self.members {
            self.write_frame(m, camera, pixels, shift, show, &lights, &places);
        }

        // Instances for the shadows, for the picture and of the boxes.
        let mut instances = vec![Instance::new(&Place::default())];
        let needs_shadows = own == 1 || !self.has_shadows;
        let view = Sight::new(camera, pixels);
        let all: Vec<Drawn> =
            self.members.iter().map(|m| m.stand(&mut instances, show, needs_shadows, &view)).collect();
        let bytes: &[u8] = bytemuck::cast_slice(&instances);
        if self.instances.size() < bytes.len() as u64 {
            self.instances = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("instances"),
                size: (bytes.len() as u64).next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        self.queue.write_buffer(&self.instances, 0, bytes);

        let Some(t) = &self.targets else { return false };
        if needs_shadows {
            for (i, view) in self.shadows[own].views.iter().enumerate() {
                let mut p = begin(encoder, "shadow", None, Some((view, Some(1.0), true)));
                p.set_pipeline(&self.pipes.shadow);
                p.set_vertex_buffer(1, self.instances.slice(..));
                for (m, drawn) in self.members.iter().zip(&all) {
                    p.set_bind_group(0, &m.lights_bind, &[(i as u64 * LIGHT_STEP) as u32]);
                    let caster = m.board.as_ref().and_then(|b| b.caster.as_ref());
                    for s in caster.into_iter().chain(&m.loose) {
                        put(&mut p, s, 0..s.solid, 0..1);
                    }
                    for (shape, range) in &drawn.casting {
                        put(&mut p, shape, 0..shape.solid, range.clone());
                    }
                }
            }
            self.has_shadows |= own == 0;
        }

        let nothing = wgpu::Color::TRANSPARENT;
        // One board needs one pass. Several take turns with the pictures of their layers.
        let is_one = self.members.len() == 1;
        if is_one {
            self.cover(encoder, &self.members[0], camera, show, t);
        }
        {
            let target = is_one.then_some(&t.color);
            let color = Some((&t.samples, target, Some(nothing)));
            let mut p = begin(encoder, "board", color, Some((&t.depth, Some(0.0), !is_one)));
            p.set_bind_group(0, &self.members[0].scenes[own], &[]);
            p.set_pipeline(&self.pipes.backdrop);
            p.draw(0..3, 0..1);
            p.set_vertex_buffer(1, self.instances.slice(..));
            p.set_pipeline(&self.pipes.solid);
            for (m, drawn) in self.members.iter().zip(&all) {
                p.set_bind_group(0, &m.scenes[own], &[]);
                for (shape, range) in &drawn.seen {
                    put(&mut p, shape, 0..shape.solid, range.clone());
                }
                let walls = m.board.as_ref().and_then(|b| b.walls.as_ref());
                for s in walls.into_iter().chain(&m.loose) {
                    put(&mut p, s, 0..s.solid, 0..1);
                }
            }
            if is_one {
                self.put_face(&mut p, &self.members[0], camera, t, own);
                self.put_clear(&mut p, &all, own);
            }
        }
        if !is_one {
            for m in self.members.iter().filter(|m| m.side(camera).is_some()) {
                self.cover(encoder, m, camera, show, t);
                let color = Some((&t.samples, None, None));
                let mut p = begin(encoder, "face", color, Some((&t.depth, None, true)));
                self.put_face(&mut p, m, camera, t, own);
            }
            let color = Some((&t.samples, Some(&t.color), None));
            let mut p = begin(encoder, "clear", color, Some((&t.depth, None, false)));
            p.set_vertex_buffer(1, self.instances.slice(..));
            self.put_clear(&mut p, &all, own);
        }

        if round > 0 {
            {
                let start = (round == 1).then_some(nothing);
                let mut p = begin(encoder, "add", Some((&t.sum, None, start)), None);
                let share = 1.0 / round as f64;
                p.set_blend_constant(wgpu::Color { r: share, g: share, b: share, a: share });
                p.set_pipeline(&self.pipes.add);
                p.set_bind_group(0, &t.color_bind, &[]);
                p.draw(0..3, 0..1);
            }
            let mut p = begin(encoder, "lay", Some((&t.result, None, Some(nothing))), None);
            p.set_pipeline(&self.pipes.lay);
            p.set_bind_group(0, &t.sum_bind, &[]);
            p.draw(0..3, 0..1);
        }
        self.round < rounds
    }

    /// Draws the layers of the side that is seen.
    fn cover(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        m: &Member,
        camera: &Camera,
        show: &Show,
        t: &Targets,
    ) {
        let Some((b, side)) = m.board.as_ref().zip(m.side(camera)) else { return };
        let side = &b.sides[side];
        let samples = t.cover.as_ref().unwrap_or(&t.samples);
        let shown = [show.copper, show.mask, show.silk, show.paste];
        for (label, target, flats, shown) in [
            ("layers", &t.layers, &side.layers, shown),
            ("holes", &t.holes, &side.holes, [true; 4]),
        ] {
            let color = Some((samples, Some(target), Some(wgpu::Color::TRANSPARENT)));
            let mut p = begin(encoder, label, color, None);
            p.set_bind_group(0, &m.frame_bind, &[]);
            for (i, flat) in flats.iter().enumerate().filter(|(i, _)| shown[*i]) {
                if let Some((points, indices, count)) = &flat.areas {
                    p.set_pipeline(&self.pipes.areas[i]);
                    p.set_vertex_buffer(0, points.slice(..));
                    p.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                    p.draw_indexed(0..*count, 0, 0..1);
                }
                if let Some((bars, count)) = &flat.bars {
                    p.set_pipeline(&self.pipes.bars[i]);
                    p.set_vertex_buffer(0, bars.slice(..));
                    p.draw(0..4, 0..*count);
                }
            }
        }
    }

    /// The face that is seen, from the layers that have just been drawn.
    fn put_face(&self, p: &mut wgpu::RenderPass, m: &Member, camera: &Camera, t: &Targets, own: usize) {
        let face = m.board.as_ref().and_then(|b| b.face.areas.as_ref());
        let Some((points, indices, count)) = face.filter(|_| m.side(camera).is_some()) else { return };
        p.set_pipeline(&self.pipes.face);
        p.set_bind_group(0, &m.scenes[own], &[]);
        p.set_bind_group(1, &t.layers_bind, &[]);
        p.set_vertex_buffer(0, points.slice(..));
        p.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        p.draw_indexed(0..*count, 0, 0..1);
    }

    /// What can be seen through comes last.
    fn put_clear(&self, p: &mut wgpu::RenderPass, all: &[Drawn], own: usize) {
        p.set_pipeline(&self.pipes.clear);
        for (m, drawn) in self.members.iter().zip(all) {
            p.set_bind_group(0, &m.scenes[own], &[]);
            for (shape, range) in &drawn.seen {
                put(p, shape, shape.solid..shape.solid + shape.clear, range.clone());
            }
        }
        let Some(cube) = &self.cube else { return };
        p.set_pipeline(&self.pipes.room);
        for (m, drawn) in self.members.iter().zip(all) {
            p.set_bind_group(0, &m.scenes[own], &[]);
            put(p, cube, 0..cube.clear, drawn.rooms.clone());
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write_frame(
        &self,
        m: &Member,
        camera: &Camera,
        size: Vec2,
        shift: Vec2,
        show: &Show,
        lights: &[Light; LIGHTS],
        places: &[(Mat4, f32); LIGHTS],
    ) {
        let mut out = Frame::zeroed();
        let turned_back = Mat3::from_mat4(m.place).transpose();
        out.clip = camera.clip(size, shift) * m.place;
        out.eye = m.eye(camera).to_array();
        out.size = size.to_array();
        out.side = 1.0;
        let widest = places.iter().map(|p| p.1).fold(0.0, f32::max);
        out.grain = widest / SHADOW_SIZE as f32;
        if let Some(b) = &m.board {
            let back = m.side(camera).unwrap_or(0);
            out.side = if back == 1 { -1.0 } else { 1.0 };
            out.half = b.half;
            out.mask = linear(b.look.mask[back]);
            if !show.mask || !b.look.has_mask[back] {
                out.mask[3] = 0.0;
            }
            out.silk = linear(b.look.silk[back]);
            out.finish = linear(b.look.finish);
            out.copper = linear(b.look.copper);
            out.paste = linear(b.look.paste);
            out.body = linear(b.look.body);
        }
        let color = |[r, g, b]: [f32; 3]| [r, g, b, 1.0];
        out.accent = linear(color(show.accent));
        // These two stay as they are on screen.
        (out.high, out.low) = (color(show.background[0]), color(show.background[1]));
        out.low[3] = camera.pixel(size);
        out.curve[..3].copy_from_slice(&m.curve);
        let mut matrices = vec![0u8; LIGHT_STEP as usize * LIGHTS];
        for i in 0..LIGHTS {
            let (l, place) = (&lights[i], places[i].0 * m.place);
            let towards = (turned_back * l.towards).to_array();
            out.lights[i] = GpuLight { place, towards, power: l.power };
            let at = i * LIGHT_STEP as usize;
            matrices[at..at + 64].copy_from_slice(bytemuck::bytes_of(&place));
        }
        self.queue.write_buffer(&m.frame, 0, bytemuck::bytes_of(&out));
        self.queue.write_buffer(&m.lights, 0, &matrices);
    }

    fn new_targets(&self, size: (u32, u32)) -> Targets {
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let read = attachment | wgpu::TextureUsages::TEXTURE_BINDING;
        let texture = |label, format, sample_count, usage| {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            texture.create_view(&Default::default())
        };
        let copy = read | wgpu::TextureUsages::COPY_SRC;
        let samples = texture("samples", pipes::COLOR, SAMPLES, attachment);
        let cover = (self.members.len() > 1)
            .then(|| texture("cover", pipes::COLOR, SAMPLES, attachment));
        let depth = texture("depth", pipes::DEPTH, SAMPLES, attachment);
        let layers = texture("layers", pipes::COLOR, 1, read);
        let holes = texture("holes", pipes::COLOR, 1, read);
        let color = texture("color", pipes::COLOR, 1, copy);
        let sum = texture("sum", pipes::SUM, 1, read);
        let result = texture("result", pipes::COLOR, 1, copy);
        let bind = |layout, views: &[&wgpu::TextureView]| {
            let entries: Vec<_> = (0..)
                .zip(views)
                .map(|(binding, view)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                })
                .collect();
            let what = wgpu::BindGroupDescriptor { label: None, layout, entries: &entries };
            self.device.create_bind_group(&what)
        };
        Targets {
            size,
            layers_bind: bind(&self.layouts.layers, &[&layers, &holes]),
            color_bind: bind(&self.layouts.picture, &[&color]),
            sum_bind: bind(&self.layouts.picture, &[&sum]),
            samples,
            cover,
            depth,
            layers,
            holes,
            color,
            sum,
            result,
        }
    }
}

/// The box around a box that was put somewhere.
fn around(place: &Mat4, b: [Vec3; 2]) -> [Vec3; 2] {
    let corners = (0..8).map(|i| {
        let pick = |bit: usize| b[i >> bit & 1][bit];
        place.transform_point3(Vec3::new(pick(0), pick(1), pick(2)))
    });
    corners.fold([Vec3::INFINITY, Vec3::NEG_INFINITY], |[a, b], c| [a.min(c), b.max(c)])
}

impl Member {
    /// Around the board and its parts, in its own coordinates.
    fn bounds(&self) -> Option<[Vec3; 2]> {
        let bare = self.board.as_ref().map(|b| b.bounds).or(self.loose.as_ref().map(|l| l.bounds));
        // The parts of a folded board have no board of their own.
        let mut out = bare.unwrap_or([Vec3::INFINITY, Vec3::NEG_INFINITY]);
        for g in &self.groups {
            let Some(Some(shape)) = self.shapes.get(&g.source) else { continue };
            for s in &g.places {
                let [min, max] = shape.bounds;
                for i in 0..8 {
                    let pick = |bit: usize| if i >> bit & 1 == 0 { min[bit] } else { max[bit] };
                    let p = s.at.point(Vec3::new(pick(0), pick(1), pick(2)));
                    out = [out[0].min(p), out[1].max(p)];
                }
            }
        }
        (out[0].x <= out[1].x).then_some(out)
    }

    fn glow(&self, footprint: u32) -> f32 {
        let chosen = self.chosen.contains(&footprint) as u8 as f32;
        let pointed = (self.pointed == Some(footprint)) as u8 as f32;
        (chosen + 0.4 * pointed).min(1.0)
    }

    /// Where the camera is, as seen from this board.
    fn eye(&self, camera: &Camera) -> Vec3 {
        self.place.inverse().transform_point3(camera.eye())
    }

    /// Which face is seen. `None` if the camera looks along the board.
    fn side(&self, camera: &Camera) -> Option<usize> {
        let half = self.board.as_ref()?.half;
        let z = self.eye(camera).z;
        (z.abs() > half).then_some((z < 0.0) as usize)
    }

    /// Adds where its parts stand, those that throw shadows and those in the picture.
    fn stand(&self, instances: &mut Vec<Instance>, show: &Show, needs_shadows: bool, view: &Sight) -> Drawn<'_> {
        let visible = |s: &Stand| show.left_out || !s.is_left_out;
        let mut out = Drawn { casting: Vec::new(), seen: Vec::new(), rooms: 0..0 };
        if show.parts {
            for g in &self.groups {
                let Some(Some(shape)) = self.shapes.get(&g.source) else { continue };
                let first = instances.len() as u32;
                if needs_shadows {
                    let solid = g.places.iter().filter(|s| visible(s) && s.at.opacity > 0.5);
                    instances.extend(solid.map(|s| s.at));
                }
                let next = instances.len() as u32;
                out.casting.push((shape, first..next));
                for s in g.places.iter().filter(|s| visible(s)) {
                    let middle = self.place.transform_point3(s.at.point(shape.middle));
                    if view.sees(middle, shape.radius * s.at.stretch()) {
                        instances.push(Instance { glow: self.glow(s.footprint), ..s.at });
                    }
                }
                out.seen.push((shape, next..instances.len() as u32));
            }
        }
        let first = instances.len() as u32;
        if show.parts && show.rooms {
            let boxes = self.rooms.iter().filter(|s| visible(s));
            instances.extend(boxes.map(|s| Instance { glow: self.glow(s.footprint), ..s.at }));
        }
        out.rooms = first..instances.len() as u32;
        out
    }
}

/// Draws some of a shape's triangles at some places.
fn put(
    pass: &mut wgpu::RenderPass,
    shape: &Shape,
    indices: std::ops::Range<u32>,
    places: std::ops::Range<u32>,
) {
    if indices.is_empty() || places.is_empty() {
        return;
    }
    pass.set_vertex_buffer(0, shape.vertices.slice(..));
    pass.set_index_buffer(shape.indices.slice(..), wgpu::IndexFormat::Uint32);
    pass.draw_indexed(indices, 0, places);
}

type Paint<'a> = (&'a wgpu::TextureView, Option<&'a wgpu::TextureView>, Option<wgpu::Color>);

/// `color` gives where to draw, where to put the mean of all samples, and what is there before.
/// `depth` gives the same for depths, and whether they are needed later. `None` keeps what is there.
fn begin(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    color: Option<Paint>,
    depth: Option<(&wgpu::TextureView, Option<f32>, bool)>,
) -> wgpu::RenderPass<'static> {
    let color = color.map(|(view, resolve_target, clear)| wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target,
        ops: wgpu::Operations {
            load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
            store: match resolve_target {
                Some(_) => wgpu::StoreOp::Discard,
                None => wgpu::StoreOp::Store,
            },
        },
    });
    let depth = depth.map(|(view, clear, keep)| wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(wgpu::Operations {
            load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
            store: if keep { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard },
        }),
        stencil_ops: None,
    });
    let attachments = [color];
    encoder
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: if attachments[0].is_some() { &attachments } else { &[] },
            depth_stencil_attachment: depth,
            ..Default::default()
        })
        .forget_lifetime()
}

/// The part of the space that is in the picture, on the safe side.
fn seen(camera: &Camera, size: Vec2, all: [Vec3; 2]) -> [Vec3; 2] {
    let mut out = [Vec3::INFINITY, Vec3::NEG_INFINITY];
    for corner in [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE] {
        let ray = camera.ray(corner * size, size);
        for z in [all[0].z, all[1].z] {
            let along = (z - ray.from.z) / ray.way.z;
            // The horizon is in the picture.
            if along.is_nan() || along <= 0.0 || along > 50.0 * camera.distance.max(1.0) * 1e2 {
                return all;
            }
            let p = ray.from + ray.way * along;
            out = [out[0].min(p), out[1].max(p)];
        }
    }
    let (min, max) = (out[0].max(all[0]), out[1].min(all[1]));
    if min.x < max.x && min.y < max.y {
        [Vec3::new(min.x, min.y, all[0].z), Vec3::new(max.x, max.y, all[1].z)]
    } else {
        all
    }
}

/// Tells what is in the picture and large enough to matter.
struct Sight {
    camera: Camera,
    eye: Vec3,
    /// The slopes of the picture's edges, and how much longer a slanted way is.
    slope: Vec2,
    slant: Vec2,
    pixel: f32,
}

impl Sight {
    fn new(camera: &Camera, size: Vec2) -> Sight {
        let edge = camera.pixel(size) * size / 2.0;
        Sight {
            camera: *camera,
            eye: camera.target + camera.axes().z_axis * camera.distance,
            slope: edge,
            slant: (Vec2::ONE + edge * edge).map(f32::sqrt),
            pixel: camera.pixel(size),
        }
    }

    fn sees(&self, middle: Vec3, radius: f32) -> bool {
        let p = self.camera.axes().transpose() * (middle - self.eye);
        let aside = Vec2::new(p.x.abs(), p.y.abs());
        if self.camera.is_flat {
            return (aside - radius).cmplt(self.slope).all() && radius > 0.4 * self.pixel;
        }
        let depth = -p.z;
        let in_sight = (aside - self.slant * radius).cmplt(self.slope * depth.max(0.0)).all();
        depth > -radius && in_sight && radius > 0.4 * self.pixel * depth
    }
}
