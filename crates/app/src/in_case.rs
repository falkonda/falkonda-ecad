//! All boards of a product in 3D, as they stand in their case. It is a part of the page of a product. Models are read and
//! collisions looked for in the background, also while the page shows the plugs, so that what is wrong is told there.

use crate::app::{App, Wake};
use crate::gpu::Stage;
use crate::input::{Button, Cursor};
use crate::parts::answered;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, id, text};
use ecad_board::Board;
use ecad_compute::Compute;
use ecad_product::{By, Finding, Member, Product, Spot, Whole};
use ecad_render3d::glam::{Vec2, Vec3, vec2, vec3};
use ecad_render3d::{Camera, Hit, Picker, Ray, Renderer, Show};
use ecad_solid::Solid;
use ecad_space::Place;
use ecad_together::{Body, Known, Stood, bodies, cables, clashes, spot_of, stand};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use wgpu::ErrorFilter;

/// How far the view is turned and tilted when it opens.
const ANGLE: [f32; 2] = [0.42, 0.95];
/// Seconds without a movement after which the picture gets finer.
const REST: f64 = 0.12;
/// So far the pointer may move in a click, in points.
const STEADY: f32 = 4.0;

type Members = Vec<Option<Arc<Member>>>;

/// What is known of a product in space.
pub(crate) struct Shown {
    /// For what it was worked out, without what is said to be fine.
    pub(crate) product: Product,
    members: Members,
    pub(crate) bodies: Vec<Result<Arc<Body>, String>>,
    known: Known,
    pub(crate) stood: Stood,
    pub(crate) findings: Vec<Finding>,
    /// Between which corners the cables lie.
    wires: Option<[[f32; 3]; 2]>,
}

impl Shown {
    fn cables(&self) -> Vec<(String, Solid)> {
        cables(&Whole::new(&self.product, self.members.clone()), &self.stood)
    }

    /// Where everything is while the boards of a group are moved.
    fn shifted(&self, shift: Option<(usize, [f32; 3])>) -> Stood {
        let mut stood = self.stood.clone();
        let Some((group, by)) = shift else { return stood };
        let by = Place::shift(by);
        for (place, g) in stood.places.iter_mut().zip(&self.stood.groups) {
            if let (Some(place), true) = (place, *g == group) {
                *place = by.after(place);
            }
        }
        let place_of = |name: &str| self.product.place_of(name);
        for (link, mouths) in self.product.links.iter().zip(&mut stood.mouths) {
            for (end, mouth) in link.ends.iter().zip(mouths.iter_mut().flatten()) {
                if place_of(&end.board).is_some_and(|b| self.stood.groups[b] == group) {
                    *mouth = mouth.moved(&by);
                }
            }
        }
        stood
    }

    /// What has to be kept once a board was moved, together with those it is plugged to.
    pub(crate) fn put(&self, board: usize, by: [f32; 3]) -> Vec<(Vec<usize>, usize, Spot)> {
        let groups = &self.stood.groups;
        let mut out: Vec<(Vec<usize>, usize, Spot)> = Vec::new();
        // The moved one speaks for its group, then whoever does so already.
        let speaks = |b: &usize| (*b != board, self.product.boards[*b].spot.is_none(), *b);
        let mut order: Vec<usize> = (0..groups.len()).collect();
        order.sort_by_key(speaks);
        for b in order {
            let own: Vec<usize> = (0..groups.len()).filter(|o| groups[*o] == groups[b]).collect();
            if out.iter().any(|o| o.0.contains(&b)) {
                continue;
            }
            let shift = if groups[b] == groups[board] { by } else { [0.0; 3] };
            if let Some(spot) = self.stood.places[b].and_then(|p| spot_of(&Place::shift(shift).after(&p))) {
                out.push((own, b, spot));
            }
        }
        out
    }

    /// Writes all boards into one file for whoever draws the case. Gives how many parts are in it.
    pub(crate) fn write(&self, file: &Path) -> std::io::Result<usize> {
        let there = self.product.boards.iter().zip(&self.bodies).zip(&self.stood.places);
        let one = |((b, body), place): ((&ecad_product::Used, &Result<Arc<Body>, String>), &Option<Place>)| {
            let body = body.as_ref().ok()?;
            Some((b.name.clone(), body.clone(), (*place)?))
        };
        let all: Vec<(String, Arc<Body>, Place)> = there.filter_map(one).collect();
        let members: Vec<ecad_step::Member> = all
            .iter()
            .map(|(name, b, place)| ecad_step::Member { name, board: &b.board, space: &b.space, shelf: &b.shelf, place: *place })
            .collect();
        let done = ecad_step::write_all(&members, &self.cables(), &self.product.name, &ecad_fab::Stamp::now().time, Default::default());
        std::fs::write(file, done.text)?;
        Ok(done.parts)
    }
}

/// What the pointer does.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hold {
    Orbit([f32; 2]),
    Pan([f32; 2]),
    /// Moves a board. `from` is where it was taken, at its height, and `by` how far it went.
    Move { board: usize, from: Vec3, by: Vec3 },
}

pub(crate) struct InCase {
    pub(crate) is_open: bool,
    pub(crate) shown: Option<Arc<Shown>>,
    reading: Option<Receiver<Shown>>,
    camera: Camera,
    /// Nobody has turned the view yet, so it goes on showing everything.
    is_whole: bool,
    renderer: Option<Renderer>,
    /// What the renderer has, and which boards are shifted there while somebody moves them.
    drawn: Option<Arc<Shown>>,
    shifted: Option<(usize, [f32; 3])>,
    /// Where the picture is, in points.
    area: Option<Area>,
    pressed: Option<[f32; 2]>,
    hold: Option<Hold>,
    /// Where the pointer was when it was last asked what is there, and that.
    met: Option<([f32; 2], Camera, Option<(usize, Option<u32>)>)>,
    touched: f64,
    waits: bool,
}

impl Default for InCase {
    fn default() -> InCase {
        InCase {
            is_open: false,
            shown: None,
            reading: None,
            camera: Camera { turn: ANGLE[0], tilt: ANGLE[1], ..Camera::default() },
            is_whole: true,
            renderer: None,
            drawn: None,
            shifted: None,
            area: None,
            pressed: None,
            hold: None,
            met: None,
            touched: 0.0,
            waits: false,
        }
    }
}

/// What somebody did there.
pub(crate) enum Did {
    /// Clicked a board, or beside all.
    Chose(Option<usize>),
    /// Moved boards. All others stay where they are now, too. Boards that are plugged together are one group, of which
    /// one is told, so that the others go with it.
    Put(Vec<(Vec<usize>, usize, Spot)>),
}

/// The product as far as its place in space goes.
fn bare(product: &Product) -> Product {
    let mut product = product.clone();
    product.accepted.clear();
    product
}

impl InCase {
    /// Whether what is shown is that of this product.
    fn is_for(&self, product: &Product) -> bool {
        self.shown.as_ref().is_some_and(|s| s.product == bare(product))
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.reading.is_some()
    }

    /// What is in the way, if it is still about these links.
    pub(crate) fn findings(&self, product: &Product) -> Vec<Finding> {
        let Some(shown) = &self.shown else { return Vec::new() };
        let is_same = shown.product.boards.len() == product.boards.len() && shown.product.links.len() == product.links.len();
        let mut out = if is_same { shown.findings.clone() } else { Vec::new() };
        out.iter_mut().for_each(|f| f.is_accepted = product.accepted.contains(&f.key));
        out
    }

    /// Follows the product in the background. Tells whether something new has come.
    pub(crate) fn follow(&mut self, product: &Product, file: &Path, members: Members, own: Option<(PathBuf, Arc<Board>)>, tools: Tools) -> bool {
        let mut is_new = false;
        if let Some(done) = self.reading.as_ref().and_then(answered) {
            self.reading = None;
            if let Some(shown) = done {
                self.shown = Some(Arc::new(shown));
                self.met = None;
                is_new = true;
            }
        }
        // While only plugs are shown, it matters as soon as something can be in the way.
        let is_wanted = self.is_open || product.links.iter().any(|l| l.by == By::Plugged) || product.boards.iter().any(|b| b.spot.is_some());
        if self.reading.is_some() || !is_wanted || self.is_for(product) || product.boards.len() < 2 || members.iter().all(Option::is_none) {
            return is_new;
        }
        let (send, reading) = channel();
        let (product, file) = (bare(product), file.to_owned());
        let mut known = self.shown.as_ref().map_or(Vec::new(), |s| s.known.clone());
        // It waits for work on the shared threads, so it has to be on one of its own.
        std::thread::spawn(move || {
            let open = |path: &Path| match &own {
                Some((own, board)) if own.with_extension("") == path.with_extension("") => Ok(board.clone()),
                _ => ecad_together::open(path),
            };
            let bodies = bodies(&product, &file, &mut known, open, tools.folder, &tools.compute);
            let there: Vec<_> = bodies.iter().map(|b| b.as_ref().ok().cloned()).collect();
            let whole = Whole::new(&product, members.clone());
            let stood = stand(&whole, &there);
            let mut findings = stood.findings.clone();
            findings.extend(clashes(&whole, &there, &stood));
            let all = cables(&whole, &stood).into_iter().flat_map(|c| c.1.pieces).collect();
            let wires = Solid { pieces: all, ..Solid::default() }.bounds();
            if send.send(Shown { wires, product, members, bodies, known, stood, findings }).is_ok() {
                (tools.wake)();
            }
        });
        self.reading = Some(reading);
        is_new
    }

    /// Another picture is needed after a movement.
    fn touch(&mut self, now: f64) {
        self.touched = now;
        self.met = None;
    }

    /// The board and the part below a point.
    fn hit(&self, at: [f32; 2]) -> Option<(usize, Option<u32>)> {
        let (shown, ray) = (self.shown.as_ref()?, self.ray(at)?);
        let mut best: Option<(f32, usize, Option<u32>)> = None;
        for (i, (body, place)) in shown.bodies.iter().zip(&shown.stood.places).enumerate() {
            let (Ok(body), Some(place)) = (body, place) else { continue };
            let Some(back) = place.back() else { continue };
            let own = Ray { from: Vec3::from_array(back.point(ray.from.to_array())), way: Vec3::from_array(back.direction(ray.way.to_array())) };
            let picker = Picker { space: &body.space, shelf: &body.shelf, bent: None };
            let (part, at) = match picker.hit(&own, true, true) {
                Some(Hit::Part { footprint, at, .. }) => (Some(footprint), at),
                Some(Hit::Board { at, .. }) => (None, at),
                None => continue,
            };
            let away = at.distance(own.from);
            if best.is_none_or(|b| away < b.0) {
                best = Some((away, i, part));
            }
        }
        best.map(|b| (b.1, b.2))
    }

    fn ray(&self, at: [f32; 2]) -> Option<Ray> {
        let area = self.area?;
        Some(self.camera.ray(vec2(at[0] - area.x, at[1] - area.y), vec2(area.w, area.h)))
    }

    /// Where the pointer is at a height.
    fn at_height(&self, at: [f32; 2], z: f32) -> Option<Vec3> {
        let ray = self.ray(at)?;
        let along = (z - ray.from.z) / ray.way.z;
        (along > 0.0 && along < 1e5).then(|| ray.from + ray.way * along)
    }

    /// Where the middle of a board is on screen.
    pub(crate) fn middle_of(&self, board: usize) -> Option<[f32; 2]> {
        let (shown, area) = (self.shown.as_ref()?, self.area.filter(|_| self.is_open)?);
        let body = shown.bodies.get(board)?.as_ref().ok()?;
        let [min, max] = body.space.body.bounds;
        let middle = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0, 0.0];
        let at = Vec3::from_array((*shown.stood.places.get(board)?)?.point(middle));
        let p = self.camera.clip(vec2(area.w, area.h), Vec2::ZERO) * at.extend(1.0);
        Some([area.x + (p.x / p.w + 1.0) * 0.5 * area.w, area.y + (1.0 - p.y / p.w) * 0.5 * area.h])
    }

    /// Draws a line around a board.
    fn edge(&self, ui: &mut Ui, shown: &Shown, board: usize, color: Color) {
        let (Some(area), Some(Ok(body)), Some(Some(place))) = (self.area, shown.bodies.get(board), shown.stood.places.get(board)) else { return };
        let shift = match self.hold {
            Some(Hold::Move { board: b, by, .. }) if shown.stood.groups[b] == shown.stood.groups[board] => by,
            _ => Vec3::ZERO,
        };
        let size = vec2(area.w, area.h);
        let clip = self.camera.clip(size, Vec2::ZERO);
        let [min, max] = body.space.body.bounds;
        let at = |x: f32, y: f32| {
            let p = clip * (Vec3::from_array(place.point([x, y, 0.0])) + shift).extend(1.0);
            (p.w > 0.0).then(|| [area.x + (p.x / p.w + 1.0) * 0.5 * size.x, area.y + (1.0 - p.y / p.w) * 0.5 * size.y])
        };
        let away = 1.5;
        let (x0, y0, x1, y1) = (min[0] - away, min[1] - away, max[0] + away, max[1] + away);
        let ends = [at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)];
        ui.clipped(area, |ui| {
            for i in 0..4 {
                if let (Some(a), Some(b)) = (ends[i], ends[(i + 1) % 4]) {
                    ui.line(a, b, 1.5, color);
                }
            }
        });
    }

    fn fit(&mut self) {
        let (Some(shown), Some(area)) = (&self.shown, self.area) else { return };
        let mut ends = [Vec3::INFINITY, Vec3::NEG_INFINITY];
        for (body, place) in shown.bodies.iter().zip(&shown.stood.places) {
            let (Ok(body), Some(place)) = (body, place) else { continue };
            let room = body.bounds();
            for i in 0..8 {
                let p = Vec3::from_array(place.point(std::array::from_fn(|k| room[i >> k & 1][k])));
                ends = [ends[0].min(p), ends[1].max(p)];
            }
        }
        for p in shown.wires.iter().flatten() {
            ends = [ends[0].min(Vec3::from_array(*p)), ends[1].max(Vec3::from_array(*p))];
        }
        if ends[0].x <= ends[1].x {
            self.camera.fit(ends[0], ends[1], vec2(area.w, area.h));
        }
    }

    /// Everything the picture reacts to, and what lies on it.
    pub(crate) fn show(&mut self, ui: &mut Ui, area: Area, chosen: Option<usize>, now: f64) -> Option<Did> {
        if self.area != Some(area) {
            self.area = Some(area);
            self.touch(now);
        }
        let quiet = text(theme::BODY, theme::QUIET);
        let Some(shown) = self.shown.clone() else {
            ui.text(area, Side::Center, "Reading the shapes of all parts…", quiet);
            return None;
        };
        if self.is_whole {
            self.fit();
        }
        let r = ui.sense(id("boards in space"), area);
        // The picture lies between.
        ui.picture_at = Some(ui.quads.len());
        let mut did = None;
        let pointer = ui.input.pointer;
        let is_over = ui.hovers(area);
        if is_over && ui.input.scroll != 0.0 {
            let p = pointer.unwrap_or_default();
            self.camera.zoom((ui.input.scroll * 0.004).exp(), vec2(p[0] - area.x, p[1] - area.y), vec2(area.w, area.h));
            self.is_whole = false;
            self.touch(now);
        }
        if let (true, Some(p), Some(button)) = (is_over, pointer, ui.input.pressed) {
            match button {
                Button::Left => self.pressed = Some(p),
                _ => self.hold = Some(Hold::Pan(p)),
            }
        }
        if let (Some(p), Some(start), None) = (pointer, self.pressed, self.hold)
            && (p[0] - start[0]).hypot(p[1] - start[1]) > STEADY
        {
            let board = self.hit(start).map(|h| h.0).filter(|b| Some(*b) == chosen);
            let from = board.and_then(|b| Some((b, self.at_height(start, shown.stood.places[b]?.origin[2])?)));
            self.hold = Some(match from {
                _ if ui.input.mods.shift => Hold::Pan(start),
                Some((board, from)) if spot_of(&shown.stood.places[board]?).is_some() => Hold::Move { board, from, by: Vec3::ZERO },
                _ => Hold::Orbit(start),
            });
        }
        if let (Some(p), Some(hold)) = (pointer, self.hold) {
            let step = |last: [f32; 2]| vec2(p[0] - last[0], p[1] - last[1]);
            let next = match hold {
                Hold::Orbit(last) => {
                    self.camera.orbit(step(last));
                    Hold::Orbit(p)
                }
                Hold::Pan(last) => {
                    self.camera.pan(step(last), vec2(area.w, area.h));
                    Hold::Pan(p)
                }
                Hold::Move { board, from, .. } => {
                    let to = self.at_height(p, from.z).unwrap_or(from);
                    // Whole steps, so that people get round numbers.
                    Hold::Move { board, from, by: vec3((to.x - from.x).round(), (to.y - from.y).round(), 0.0) }
                }
            };
            if next != hold {
                self.hold = Some(next);
                self.is_whole &= matches!(next, Hold::Move { .. });
                self.touch(now);
            }
        }
        if ui.input.released.is_some() {
            match self.hold.take() {
                Some(Hold::Move { board, by, .. }) if by != Vec3::ZERO => {
                    did = Some(Did::Put(shown.put(board, by.to_array())));
                }
                None if self.pressed.is_some() && r.clicked => did = Some(Did::Chose(pointer.and_then(|p| self.hit(p)).map(|h| h.0))),
                _ => {}
            }
            self.pressed = None;
        }
        ui.cursor = match self.hold {
            Some(_) => Cursor::Grabbing,
            None if is_over => Cursor::Arrow,
            None => ui.cursor,
        };
        // What the pointer is at gets its name.
        let mut tip = None;
        if let (Some(p), true, None) = (pointer, is_over, self.hold) {
            if self.met.is_none_or(|m| m.0 != p || m.1 != self.camera) {
                let before = self.met.and_then(|m| m.2);
                let met = self.hit(p);
                self.met = Some((p, self.camera, met));
                if before != met {
                    self.touched = now;
                }
            }
            tip = self.met.and_then(|m| m.2).and_then(|(b, part)| {
                let name = &shown.product.boards.get(b)?.name;
                let own = part.and_then(|f| Some(shown.bodies[b].as_ref().ok()?.board.footprints[f as usize].reference()));
                Some((p, own.map_or(name.clone(), |r| format!("{r} of {name}"))))
            });
        } else if self.met.take().is_some_and(|m| m.2.is_some()) {
            self.touched = now;
        }
        if let Some(Hold::Move { by, .. }) = self.hold {
            tip = pointer.map(|p| (p, format!("{:+.0} mm, {:+.0} mm", by.x, by.y)));
        }
        if let Some((p, words)) = tip {
            let style = text(theme::SMALL, theme::TEXT);
            let w = ui.width(&words, style) + 12.0;
            let x = (p[0] + 12.0).min(area.right() - w - 4.0);
            let place = Area::new(x, (p[1] + 16.0).min(area.bottom() - 26.0), w, 20.0);
            ui.frame(place, theme::SMALL_RADIUS, theme::PANEL, theme::PANEL_EDGE);
            ui.text(place, Side::Center, &words, style);
        }
        for (b, color) in [(self.met.and_then(|m| m.2).map(|m| m.0), theme::QUIET), (chosen, theme::TEXT)] {
            if let Some(b) = b {
                self.edge(ui, &shown, b, color);
            }
        }
        let hint = Area { y: area.bottom() - 28.0, h: 22.0, ..area.inset(12.0, 0.0) };
        let words = if self.reading.is_some() {
            "Working out where everything is…"
        } else if chosen.is_some() {
            "Drag the chosen board to move it, or anything else to turn the view"
        } else {
            "Drag to turn, scroll to come closer. Click a board to move it"
        };
        ui.text(hint, Side::Left, words, text(theme::SMALL, theme::QUIET));
        did
    }

    fn picture(&mut self, stage: &Stage, now: f64, scale: f32) -> Option<(wgpu::TextureView, bool)> {
        let (shown, area) = (self.shown.clone()?, self.area?);
        let renderer = self.renderer.get_or_insert_with(|| Renderer::new(stage.device().clone(), stage.queue().clone()));
        let boards = shown.bodies.len();
        let mut is_new = false;
        if self.drawn.as_ref().is_none_or(|d| !Arc::ptr_eq(d, &shown)) {
            // Boards that are the same as before stay on the graphics card.
            let same = |i: usize| {
                let old = self.drawn.as_ref().and_then(|d| d.bodies.get(i)).and_then(|b| b.as_ref().ok());
                old.is_some_and(|o| shown.bodies[i].as_ref().is_ok_and(|n| Arc::ptr_eq(o, n)))
            };
            let is_same: Vec<bool> = (0..boards).map(same).collect();
            // The last one holds the cables, and is another one if there are more boards now.
            if self.drawn.as_ref().is_some_and(|d| d.bodies.len() != boards) {
                renderer.set_count(1);
            }
            let all_same = self.drawn.as_ref().is_some_and(|d| d.bodies.len() == boards);
            renderer.set_count(boards + 1);
            for (i, body) in shown.bodies.iter().enumerate() {
                if let Ok(b) = body
                    && !(all_same && is_same[i])
                {
                    renderer.set_board_of(i, &ecad_scene::build(&b.board), &b.space);
                    renderer.set_parts_of(i, &b.space, &b.shelf);
                }
            }
            self.drawn = Some(shown.clone());
            is_new = true;
        }
        let shift = match self.hold {
            Some(Hold::Move { board, by, .. }) => Some((shown.stood.groups[board], by.to_array())),
            _ => None,
        };
        // Only then, as the picture begins anew with it.
        if is_new || self.shifted != shift {
            self.shifted = shift;
            let stood = shown.shifted(shift);
            for (i, place) in stood.places.iter().enumerate() {
                if let Some(place) = place {
                    renderer.set_place(i, place);
                }
            }
            let whole = Whole::new(&shown.product, shown.members.clone());
            let all = cables(&whole, &stood).into_iter().flat_map(|c| c.1.pieces).collect();
            renderer.set_loose(boards, &Solid { pieces: all, ..Solid::default() });
        }
        let pointed = self.met.and_then(|m| m.2);
        for i in 0..boards {
            renderer.point_at(i, pointed.filter(|p| p.0 == i).and_then(|p| p.1));
        }
        let rests = now - self.touched >= REST;
        let [r, g, b, _] = theme::TEXT.rgba();
        let show = Show { refine: rests, background: theme::space(), accent: [r, g, b], ..Show::default() };
        let size = [area.w, area.h].map(|v| (v * scale).round().max(1.0) as u32);
        let mut encoder = stage.device().create_command_encoder(&Default::default());
        let more = renderer.draw(&mut encoder, &self.camera, (size[0], size[1]), &show);
        stage.queue().submit([encoder.finish()]);
        self.waits = !rests;
        Some((renderer.picture()?.clone(), more))
    }

    /// When the picture starts to get finer, in seconds from now.
    pub(crate) fn time_to_refine(&self, now: f64) -> Option<f64> {
        (self.is_open && self.waits).then(|| (REST - (now - self.touched)).max(0.0))
    }

    /// Draws the picture. Gives where it goes, in pixels, and whether it would get better still.
    pub(crate) fn draw(&mut self, stage: &Stage, now: f64, scale: f32) -> Result<Option<(wgpu::TextureView, [f32; 2], bool)>, String> {
        if !self.is_open {
            return Ok(None);
        }
        // What the graphics card cannot do must not end the program, with work that is not saved.
        let kinds = [ErrorFilter::Validation, ErrorFilter::Internal, ErrorFilter::OutOfMemory];
        let scopes = kinds.map(|k| stage.device().push_error_scope(k));
        let out = self.picture(stage, now, scale);
        // The last one that was opened has to be closed first.
        let errors = scopes.into_iter().rev().filter_map(|s| pollster::block_on(s.pop()));
        if let Some(error) = errors.reduce(|first, _| first) {
            (self.is_open, self.renderer, self.drawn) = (false, None, None);
            return Err(error.to_string());
        }
        let corner = self.area.map_or([0.0; 2], |a| [(a.x * scale).round(), (a.y * scale).round()]);
        Ok(out.map(|(picture, more)| (picture, corner, more)))
    }
}

/// What work in the background needs.
pub(crate) struct Tools {
    pub(crate) folder: Option<PathBuf>,
    pub(crate) compute: Compute,
    pub(crate) wake: Wake,
}

impl App {
    pub(crate) fn tools_for_case(&self) -> Tools {
        Tools { folder: self.depth.folder.clone(), compute: self.compute.clone(), wake: self.wake.clone() }
    }
}
