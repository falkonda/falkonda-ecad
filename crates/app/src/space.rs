//! The board in 3D: its own camera, what the pointer does there, and the panel beside it.

use crate::app::{App, Command, Drag};
use crate::camera::Point;
use crate::document::Target;
use crate::folding::{Fold, Folding};
use crate::gpu::Stage;
use crate::input::{Button, Cursor};
use crate::theme::{self, Color};
use crate::ui::{Area, Side, id, text};
use ecad_board::{Board, Layer};
use ecad_geom::{Pt, Rect, pt, round};
use ecad_library::Places;
use ecad_render3d::glam::{Vec2, Vec3, vec2, vec3};
use ecad_render3d::{Bent, Camera, Hit, Picker, Renderer, Show};
use ecad_space::{Finder, Folded, Look, Place, Shelf, Space, usual_masks};
use std::f32::consts::PI;
use std::path::PathBuf;
use wgpu::ErrorFilter;

/// How far the view is turned and tilted when it opens.
const ANGLE: [f32; 2] = [0.42, 0.85];
const FLIGHT: f32 = 0.45;
/// How fast a zoom step settles, per second, as on the flat board.
const ZOOM_RATE: f32 = 28.0;
/// Seconds without a movement after which the picture gets finer.
const REST: f64 = 0.12;
const MASK: &str = "Solder mask";
/// The room for one colour to pick.
const DOT: f32 = 22.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Motion {
    Still,
    /// What is left of a zoom, as a logarithm, and the pixel that it goes to.
    Zoom {
        left: f32,
        at: Vec2,
    },
    Flight {
        from: Camera,
        to: Camera,
        time: f32,
    },
}

/// The view in 3D. It stays as it is while the flat board or the schematic is shown.
pub struct InSpace {
    is_on: bool,
    /// On the way back to the flat board.
    leaving: bool,
    pub camera: Camera,
    motion: Motion,
    /// Where the camera went to see all of the board, and the room that it had there.
    framed: Option<(Camera, [Vec2; 2])>,
    /// How far the board was folded then.
    framed_fold: f64,
    pub show: Show,
    /// Where models are kept for the next time.
    pub folder: Option<PathBuf>,
    space: Option<Space>,
    /// How it is folded, if it bends.
    folding: Option<Folding>,
    pub(crate) fold: Fold,
    /// What is in the way then, and whether that is only an estimate.
    in_the_way: Option<Vec<(bool, String)>>,
    finder: Option<Finder>,
    shelf: Option<Shelf>,
    /// The board has changed since `space` was made.
    stale: bool,
    /// The camera has not seen this board yet.
    is_new: bool,
    board_is_new: bool,
    parts_are_new: bool,
    /// It is folded further than the picture shows.
    fold_is_new: bool,
    renderer: Option<Renderer>,
    /// When something moved last.
    touched: f64,
    /// Whether the picture is to become finer after a rest.
    waits: bool,
    /// What the pointer met, and from where it was asked.
    met: Option<(Point, Camera, Option<Hit>)>,
}

impl Default for InSpace {
    fn default() -> InSpace {
        let [r, g, b, _] = theme::TEXT.rgba();
        InSpace {
            is_on: false,
            leaving: false,
            camera: Camera::default(),
            motion: Motion::Still,
            framed: None,
            framed_fold: 0.0,
            show: Show { accent: [r, g, b], ..Show::default() },
            folder: None,
            space: None,
            folding: None,
            fold: Fold::default(),
            in_the_way: None,
            finder: None,
            shelf: None,
            stale: true,
            is_new: true,
            board_is_new: false,
            parts_are_new: false,
            fold_is_new: false,
            renderer: None,
            touched: 0.0,
            waits: false,
            met: None,
        }
    }
}

impl InSpace {
    /// Another board was opened, or files may have changed.
    pub(crate) fn forget(&mut self, is_other: bool) {
        self.finder = None;
        self.stale = true;
        self.is_new |= is_other;
    }

    pub(crate) fn change(&mut self) {
        self.stale = true;
    }

    fn picker(&self) -> Option<Picker<'_>> {
        let bent = self.folding.as_ref().map(Folding::bent);
        Some(Picker { space: self.space.as_ref()?, shelf: self.shelf.as_ref()?, bent })
    }

    /// A box around all of it, once it is folded as far as it is to be.
    fn bounds(&self) -> Option<[Vec3; 2]> {
        let flat = self.picker()?;
        let Some(f) = self.folding.as_ref().filter(|_| self.fold.is_moving()) else { return Some(flat.bounds()) };
        let (stands, parts) = f.at(flat.space, self.fold.goal());
        let bent = Bent { plates: &f.folded.plates, stands: &stands, parts: &parts };
        Some(Picker { bent: Some(bent), ..flat }.bounds())
    }

    /// Where the board around a point is once it is folded as far as it is to be.
    fn place_at(&self, p: Pt) -> Option<Place> {
        Some(self.folding.as_ref()?.place_at(p, self.fold.goal()))
    }

    /// Whether the board bends.
    pub fn bends(&self) -> bool {
        self.folding.is_some()
    }

    /// What touches when the board is folded, and whether that is only an estimate. `None` until all models are read.
    pub(crate) fn in_the_way(&mut self, board: &Board) -> Option<&[(bool, String)]> {
        let (space, shelf) = (self.space.as_ref()?, self.shelf.as_ref()?);
        let folded = &self.folding.as_ref()?.folded;
        if self.stale || shelf.waiting() > 0 {
            return None;
        }
        let find = || {
            let all = ecad_space::touching(board, &space.parts, shelf, folded);
            all.iter().map(|t| (t.is_guess, format!("{}. {}.", t.title(board, folded), t.help(folded)))).collect()
        };
        Some(self.in_the_way.get_or_insert_with(find))
    }

    /// How far it is folded now, from 0 to 1.
    pub fn folded(&self) -> f64 {
        self.fold.now()
    }

    /// Not back to the flat board after all.
    fn stay(&mut self) {
        if std::mem::take(&mut self.leaving) {
            self.fold.open();
        }
    }

    /// The board and the parts follow how far it is folded.
    fn refold(&mut self) {
        if let (Some(f), Some(space)) = (&mut self.folding, &self.space) {
            f.place(space, self.fold.now());
            (self.fold_is_new, self.met) = (true, None);
        }
    }

    fn fly(&mut self, to: Camera) {
        self.motion = Motion::Flight { from: self.camera, to, time: 0.0 };
    }

    /// Where the camera is, or will be once it has come to rest.
    fn goal(&self) -> Camera {
        if let Motion::Flight { to, .. } = self.motion { to } else { self.camera }
    }

    /// The same, with its target on the face of the board that it sees.
    fn landed(&self) -> Camera {
        let mut out = self.goal();
        let half = self.space.as_ref().map_or(0.0, |s| s.body.thickness / 2.0);
        out.land(if out.is_behind() { -half } else { half });
        out
    }

    pub(crate) fn is_moving(&self) -> bool {
        self.motion != Motion::Still || (self.folding.is_some() && self.fold.is_moving())
    }

    /// Models that are still being read.
    pub fn waiting(&self) -> usize {
        self.shelf.as_ref().map_or(0, Shelf::waiting)
    }

    /// Footprints whose body is only an estimate, or whose model could not be read.
    fn without_model(&self) -> Vec<u32> {
        let (Some(space), Some(shelf)) = (&self.space, &self.shelf) else { return Vec::new() };
        let mut out: Vec<u32> = Vec::new();
        let mut found: Vec<u32> = Vec::new();
        for p in &space.parts {
            let is_missing =
                p.source.as_ref().is_none_or(|s| p.is_guess || matches!(shelf.get(s), Some(None)));
            let list = if is_missing { &mut out } else { &mut found };
            if list.last() != Some(&p.footprint) {
                list.push(p.footprint);
            }
        }
        // Both are in the order of the footprints.
        out.retain(|f| found.binary_search(f).is_err());
        out
    }

    /// For a rectangle of the window, `room`, inside of the whole.
    fn fitted(&self, camera: Camera, [min, max]: [Vec3; 2], size: Vec2, room: [Vec2; 2]) -> Camera {
        let mut out = camera;
        let inner = room[1] - room[0];
        out.fit(min, max, inner);
        out.distance *= size.y / inner.y;
        // To the middle of the free room.
        let aside = (room[0] + room[1] - size) / 2.0;
        out.pan(aside, size);
        out
    }
}

fn middle_of(area: Rect) -> Pt {
    ((area.min.vec() + area.max.vec()).scaled(0.5)).round()
}

/// A box around a box that is turned.
fn around(place: &Place, [min, max]: [Vec3; 2]) -> [Vec3; 2] {
    let pick = |bit: usize, i: usize, k: usize| if i >> bit & 1 == 0 { min[k] } else { max[k] };
    let corners = (0..8).map(|i| Vec3::from_array(place.point([0, 1, 2].map(|k| pick(k, i, k)))));
    corners.fold([Vec3::INFINITY, Vec3::NEG_INFINITY], |b, c| [b[0].min(c), b[1].max(c)])
}

/// The same camera if it sees a face that looks this way, or turned until it does.
fn facing(camera: Camera, face: Vec3) -> Camera {
    let away = camera.axes().z_axis;
    if away.dot(face) > 0.3 {
        return camera;
    }
    let aside = (away - face * away.dot(face)).normalize_or(face.any_orthonormal_vector());
    let to = (face + 0.6 * aside).normalize();
    Camera { turn: to.x.atan2(-to.y).rem_euclid(2.0 * PI), tilt: to.z.clamp(-1.0, 1.0).acos(), ..camera }
}

fn angled(is_behind: bool) -> Camera {
    let camera = Camera { turn: ANGLE[0], tilt: ANGLE[1], ..Camera::default() };
    if is_behind { camera.flipped() } else { camera }
}

fn straight(is_behind: bool) -> Camera {
    if is_behind { Camera::default().flipped() } else { Camera::default() }
}

impl App {
    /// Whether the board is seen in 3D.
    pub fn in_space(&self) -> bool {
        self.depth.is_on && self.doc.as_ref().is_some_and(|d| !d.is_schematic())
    }

    fn window_size(&self) -> Vec2 {
        let [w, h] = self.camera.size();
        vec2(w as f32, h as f32)
    }

    /// The part of the window without panels, in pixels.
    fn free_room(&self) -> [Vec2; 2] {
        let [left, top, right, bottom] = self.insets().map(|v| v as f32);
        let size = self.window_size();
        let inner = vec2(size.x - left - right, size.y - top - bottom).max(size * 0.2);
        [vec2(left, top), vec2(left, top) + inner]
    }

    /// All of the board, seen from the direction of `camera`.
    fn whole(&self, camera: Camera) -> Camera {
        let Some(bounds) = self.depth.bounds() else { return camera };
        self.depth.fitted(camera, bounds, self.window_size(), self.free_room())
    }

    fn fly_whole(&mut self, camera: Camera) {
        let to = self.whole(camera);
        self.depth.framed = Some((to, self.free_room()));
        self.depth.framed_fold = self.depth.fold.goal();
        self.depth.fly(to);
    }

    /// Goes from the flat board or the schematic to the board in 3D, or back.
    pub(crate) fn enter_or_leave_space(&mut self) {
        if self.in_space() && !self.depth.leaving {
            self.depth.fold.flatten(FLIGHT);
            let flat = self.flat_view();
            self.depth.leaving = true;
            return self.depth.fly(flat);
        }
        if self.on_schematic() {
            if let Some(loading) = &mut self.loading_other {
                loading.then = Some(Command::Space);
                return;
            }
            self.switch();
            if self.on_schematic() {
                return;
            }
        }
        self.depth.leaving = false;
        self.depth.fold.open();
        if self.in_space() {
            // Only turned back halfway, or shown again after the schematic.
            return;
        }
        self.depth.is_on = true;
        self.hover(None);
        self.refresh_space();
        let is_behind = self.camera.flipped();
        let start = self.like_flat();
        self.depth.camera = start;
        let whole = self.whole(angled(is_behind));
        // Who looks at a detail goes on looking at it.
        let is_near = start.distance < 0.5 * whole.distance;
        if is_near {
            // It may be on a part of the board that moves.
            let folded = self.depth.space.as_ref().and_then(|s| {
                let at = pt(s.origin.x + round(f64::from(start.target.x) * 1e6), s.origin.y - round(f64::from(start.target.y) * 1e6));
                self.depth.place_at(at)
            });
            let target = folded.map_or(start.target, |p| Vec3::from_array(p.point(start.target.to_array())));
            let near = Camera { target, distance: start.distance, ..whole };
            self.depth.fly(near);
        } else {
            self.fly_whole(angled(is_behind));
        }
    }

    /// Goes back to the flat board at once.
    pub(crate) fn leave_space(&mut self) {
        if !self.in_space() {
            return;
        }
        self.depth.fold.flatten(FLIGHT);
        let flat = self.flat_view();
        self.depth.fold.set(0.0);
        self.depth.refold();
        self.depth.camera = flat;
        self.depth.motion = Motion::Still;
        (self.depth.is_on, self.depth.leaving, self.drag) = (false, false, None);
        let Some(space) = &self.depth.space else { return };
        let (x, y) = (space.origin.x as f64, space.origin.y as f64);
        let center = [x + flat.target.x as f64 * 1e6, y - flat.target.y as f64 * 1e6];
        let scale = 1e-6 / flat.pixel_at_target(self.window_size()) as f64;
        self.camera.look(center, scale, flat.is_behind());
    }

    /// Where the camera stands to show just what the flat board shows.
    fn like_flat(&self) -> Camera {
        let is_behind = self.camera.flipped();
        let mut out = straight(is_behind);
        let Some(space) = &self.depth.space else { return out };
        let [w, h] = self.camera.size();
        let [x, y] = self.camera.to_board([w / 2.0, h / 2.0]);
        let [x, y] = space.at(pt(round(x), round(y)));
        let half = space.body.thickness / 2.0;
        out.target = vec3(x, y, if is_behind { -half } else { half });
        out.distance = 1e-6
            / self.camera.scale() as f32
            / Camera { distance: 1.0, ..out }.pixel_at_target(self.window_size());
        out
    }

    /// Straight above or below what is seen now.
    fn flat_view(&self) -> Camera {
        let now = self.depth.landed();
        let usual = Camera { target: now.target, distance: now.distance, ..straight(now.is_behind()) };
        if !self.depth.bends() || self.depth.fold.now() == 0.0 {
            return usual;
        }
        // What is in the middle of the picture is elsewhere once the board is flat.
        let (goal, size) = (self.depth.goal(), self.window_size());
        let [low, high] = self.free_room();
        let is_whole = self.depth.framed.is_some_and(|(camera, _)| camera == goal);
        let hit = self.depth.picker().filter(|_| !is_whole);
        let ray = goal.ray((low + high) / 2.0, size);
        let Some(hit) = hit.and_then(|p| p.hit(&ray, self.depth.show.parts, self.depth.show.left_out)) else {
            return self.whole(straight(now.is_behind()));
        };
        let is_back = match hit {
            Hit::Board { is_back, .. } => is_back,
            Hit::Part { footprint, .. } => self.is_on_back(footprint),
        };
        let half = self.depth.space.as_ref().map_or(0.0, |s| s.body.thickness / 2.0);
        let target = hit.flat().extend(if is_back { -half } else { half });
        let mut out = Camera { target, distance: hit.at().distance(ray.from).max(0.5), ..straight(is_back) };
        out.pan((low + high - size) / 2.0, size);
        out
    }

    fn is_on_back(&self, footprint: u32) -> bool {
        let part = self.doc.as_ref().and_then(|d| d.board.footprints.get(footprint as usize));
        part.is_some_and(|f| f.side == Layer::B_CU)
    }

    /// Looks at the front, at the back, or at an angle.
    pub(crate) fn look_from(&mut self, command: Command) {
        let is_behind = self.depth.goal().is_behind();
        let to = match command {
            Command::Front => straight(false),
            Command::Back => straight(true),
            _ => angled(is_behind),
        };
        self.fly_whole(to);
    }

    pub(crate) fn fit_space(&mut self) {
        self.fly_whole(self.depth.goal());
    }

    pub(crate) fn flip_space(&mut self) {
        self.depth.fly(self.depth.landed().flipped());
    }

    /// Goes to what is selected, on the side where it is.
    pub(crate) fn look_at_selection(&mut self) {
        let (Some(doc), Some(space)) = (&self.doc, &self.depth.space) else { return };
        let Some(picker) = self.depth.picker() else { return };
        let half = space.body.thickness / 2.0;
        let mut ends = [Vec3::INFINITY, Vec3::NEG_INFINITY];
        for t in &doc.selection {
            let part = if let Target::Part(f) = *t { picker.part(f) } else { None };
            let [min, max] = part.unwrap_or_else(|| {
                let area = doc.bounds_of(&[*t]);
                let (a, b) = (space.at(area.min), space.at(area.max));
                let flat = [vec3(a[0], b[1], -half), vec3(b[0], a[1], half)];
                self.depth.place_at(middle_of(area)).map_or(flat, |p| around(&p, flat))
            });
            if min.cmple(max).all() {
                ends = [ends[0].min(min), ends[1].max(max)];
            }
        }
        if ends[0].x > ends[1].x {
            return;
        }
        // Room around it, so that one sees where it is.
        let margin = ((ends[1] - ends[0]).max_element() * 0.35).clamp(1.0, 20.0);
        let margin = if self.depth.bends() { Vec3::splat(margin) } else { vec3(margin, margin, 0.0) };
        let ends = [ends[0] - margin, ends[1] + margin];
        let mut camera = self.depth.goal();
        let side = |t: &Target| match t {
            Target::Part(f) => doc.board.footprints.get(*f as usize).map(|f| f.side == Layer::B_CU),
            _ => None,
        };
        let sides: Vec<bool> = doc.selection.iter().filter_map(side).collect();
        let faces = doc.selection.iter().filter_map(|t| {
            let is_back = side(t)?;
            let up = self.depth.place_at(middle_of(doc.bounds_of(&[*t])))?.direction([0.0, 0.0, 1.0]);
            Some(Vec3::from_array(up) * if is_back { -1.0 } else { 1.0 })
        });
        if let Some(face) = faces.reduce(|a, b| a + b) {
            camera = facing(camera, face.normalize_or(Vec3::Z));
        } else if !sides.is_empty() && sides.iter().all(|s| *s != camera.is_behind()) {
            camera = camera.flipped();
        }
        let to = self.depth.fitted(camera, ends, self.window_size(), self.free_room());
        self.depth.fly(to);
    }

    /// Whether the middle of this is in the free part of the picture, seen from its side.
    pub(crate) fn sees_in_space(&self, area: Rect) -> bool {
        let Some(space) = &self.depth.space else { return false };
        let (a, b) = (space.at(area.min), space.at(area.max));
        let size = self.window_size();
        let middle = vec3((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, 0.0);
        let folded = self.depth.place_at(middle_of(area));
        let middle = folded.map_or(middle, |p| Vec3::from_array(p.point(middle.to_array())));
        let at = self.depth.goal().clip(size, Vec2::ZERO).project_point3(middle);
        let at = vec2((at.x + 1.0) / 2.0 * size.x, (1.0 - at.y) / 2.0 * size.y);
        let [low, high] = self.free_room();
        at.cmpge(low).all() && at.cmple(high).all()
    }

    pub(crate) fn zoom_space(&mut self, by: f64, at: Point) {
        let by = -(by as f32);
        let left = if let Motion::Zoom { left, .. } = self.depth.motion { left } else { 0.0 };
        self.depth.stay();
        self.depth.motion = Motion::Zoom { left: left + by, at: vec2(at[0] as f32, at[1] as f32) };
    }

    /// Two fingers turn the board, and move it with Shift.
    pub(crate) fn scroll_space(&mut self, by: Point) {
        let by = vec2(by[0] as f32, by[1] as f32);
        self.hold_space();
        if self.ui.input.mods.shift {
            self.depth.camera.pan(by, self.window_size());
        } else {
            self.depth.camera.orbit(by / self.ui.scale);
        }
    }

    /// The pointer takes over from whatever moves.
    fn hold_space(&mut self) {
        self.depth.motion = Motion::Still;
        self.depth.stay();
        self.depth.camera = self.depth.landed();
        self.depth.touched = self.now;
    }

    /// Takes in changes of the board and models that have been read, and moves the camera on.
    pub(crate) fn advance_space(&mut self, dt: f32) {
        if self.changed.board {
            self.depth.change();
        }
        if !self.in_space() {
            return;
        }
        self.refresh_space();
        let size = self.window_size();
        let s = &mut self.depth;
        if s.fold.advance(dt) {
            s.refold();
        }
        match s.motion {
            Motion::Still => {}
            Motion::Zoom { left, at } => {
                let step =
                    if left.abs() < 1e-3 { left } else { left * (1.0 - (-dt * ZOOM_RATE).exp()) };
                s.camera.zoom(step.exp(), at, size);
                let left = left - step;
                s.motion = if left == 0.0 { Motion::Still } else { Motion::Zoom { left, at } };
            }
            Motion::Flight { from, to, time } => {
                let time = time + dt / FLIGHT;
                if time < 1.0 {
                    s.camera = from.towards(&to, 1.0 - (1.0 - time).powi(3));
                    s.motion = Motion::Flight { from, to, time };
                } else {
                    s.camera = to;
                    s.motion = Motion::Still;
                }
            }
        }
        if s.is_moving() {
            s.touched = self.now;
        } else if s.leaving {
            return self.leave_space();
        }
        // Commands ask the flat view which side is seen.
        if self.depth.camera.is_behind() != self.camera.flipped() {
            self.camera.flip();
        }
    }

    fn refresh_space(&mut self) {
        let Some(doc) = self.doc.as_ref().filter(|d| !d.is_schematic()) else { return };
        let s = &mut self.depth;
        if s.shelf.is_none() {
            let wake = self.wake.clone();
            s.shelf = Some(Shelf::new(s.folder.clone(), self.compute.clone(), move || wake()));
        }
        let Some(shelf) = &mut s.shelf else { return };
        shelf.compute = self.compute.clone();
        if std::mem::take(&mut s.stale) || s.space.is_none() {
            let finder = s.finder.get_or_insert_with(|| {
                let folder = doc.path.parent().map(PathBuf::from).unwrap_or_default();
                Finder::new(Places::of_user(&folder))
            });
            let new = Space::new(&doc.board, finder);
            shelf.fetch(&doc.board, &new);
            if let Some(old) = &s.space {
                // The middle of the board may be somewhere else now.
                let [x, y] = new.at(old.origin);
                s.camera.target += vec3(x, y, 0.0);
            }
            s.in_the_way = None;
            s.folding = Folded::new(&doc.board, &new).map(|f| Folding::new(f, &new, s.fold.now()));
            s.space = Some(new);
            (s.board_is_new, s.parts_are_new, s.met) = (true, true, None);
        }
        let has_come = shelf.update();
        if has_come {
            (s.parts_are_new, s.met, s.in_the_way) = (true, None, None);
        }
        if std::mem::take(&mut s.is_new) {
            let whole = self.whole(angled(false));
            self.depth.framed = Some((whole, self.free_room()));
            self.depth.framed_fold = self.depth.fold.goal();
            (self.depth.camera, self.depth.motion) = (whole, Motion::Still);
        }
        // Tall parts come in later than the board, and panels open. Nobody has turned it yet.
        if let Some((camera, room)) = self.depth.framed.filter(|_| !self.depth.leaving)
            && camera == self.depth.goal()
            && (has_come || room != self.free_room() || self.has_refolded())
        {
            let to = self.whole(camera);
            if to != camera {
                self.fly_whole(camera);
            }
        }
    }

    /// Whether it is folded further than when the camera went to see all of it, and stays so.
    fn has_refolded(&self) -> bool {
        self.depth.bends() && self.depth.framed_fold != self.depth.fold.goal() && !self.ui.is_held()
    }

    fn meets(&mut self, p: Point) -> Option<Hit> {
        let camera = self.depth.camera;
        if let Some((_, _, hit)) = self.depth.met.filter(|m| (m.0, m.1) == (p, camera)) {
            return hit;
        }
        let ray = camera.ray(vec2(p[0] as f32, p[1] as f32), self.window_size());
        let show = self.depth.show;
        let hit = self.depth.picker()?.hit(&ray, show.parts, show.left_out);
        self.depth.met = Some((p, camera, hit));
        hit
    }

    /// The point of the board under the pointer, in nanometres.
    pub(crate) fn under_pointer(&mut self) -> Option<Point> {
        let hit = self.meets(self.pointer?)?;
        self.under_pointer_at(hit)
    }

    fn part_at(&mut self, p: Point) -> Option<Target> {
        let hit = self.meets(p)?;
        let doc = self.doc.as_ref()?;
        match hit {
            Hit::Part { footprint, .. } => Some(Target::Part(footprint)),
            // Without its model a part is where it is on the flat board.
            Hit::Board { is_back, .. } => {
                let [x, y] = self.under_pointer_at(hit)?;
                let found = doc.pick(pt(round(x), round(y)), 0.0, is_back);
                found.into_iter().find(|t| matches!(t, Target::Part(_)))
            }
        }
        .filter(|t| matches!(t, Target::Part(f) if (*f as usize) < doc.board.footprints.len()))
    }

    fn under_pointer_at(&self, hit: Hit) -> Option<Point> {
        let origin = self.depth.space.as_ref()?.origin;
        let at = hit.flat();
        Some([origin.x as f64 + at.x as f64 * 1e6, origin.y as f64 - at.y as f64 * 1e6])
    }

    /// The pointer over the board in 3D.
    pub(crate) fn space_canvas(&mut self, steady: f64) {
        let input = &self.ui.input;
        let (pressed, released, mods) = (input.pressed, input.released, input.mods);
        let free = !self.over_ui() && !self.ui.is_held();
        let Some(p) = self.pointer else {
            if self.drag.is_none() {
                self.hover(None);
            }
            return;
        };
        match pressed.filter(|_| free) {
            Some(Button::Middle | Button::Right) => self.drag = Some(Drag::Pan { last: p }),
            Some(Button::Left) if self.space => self.drag = Some(Drag::Pan { last: p }),
            Some(Button::Left) => self.drag = Some(Drag::Press { start: p }),
            None => {}
        }
        if let Some(Drag::Press { start }) = self.drag
            && (p[0] - start[0]).hypot(p[1] - start[1]) > steady
        {
            let pans = mods.shift;
            self.drag =
                Some(if pans { Drag::Pan { last: start } } else { Drag::Orbit { last: start } });
        }
        if let Some(Drag::Pan { last } | Drag::Orbit { last }) = self.drag
            && p != last
        {
            let by = vec2((p[0] - last[0]) as f32, (p[1] - last[1]) as f32);
            self.hold_space();
            if matches!(self.drag, Some(Drag::Pan { .. })) {
                self.depth.camera.pan(by, self.window_size());
                self.drag = Some(Drag::Pan { last: p });
            } else {
                self.depth.camera.orbit(by / self.ui.scale);
                self.drag = Some(Drag::Orbit { last: p });
            }
        }
        if released.is_some()
            && let Some(Drag::Press { start }) = self.drag.take()
        {
            self.click_in_space(start, steady);
        }
        self.ui.cursor = match self.drag {
            Some(Drag::Pan { .. } | Drag::Orbit { .. }) => Cursor::Grabbing,
            None if free && self.space => Cursor::Hand,
            _ => self.ui.cursor,
        };
        if self.drag.is_some() || self.depth.is_moving() {
            self.hover(None);
        } else if free {
            let part = self.part_at(p);
            self.hover(part);
        }
    }

    fn click_in_space(&mut self, p: Point, steady: f64) {
        let found = self.part_at(p);
        let before = self.last_click.replace((self.now, p));
        let is_double = before.is_some_and(|(t, q)| {
            self.now - t < crate::app::DOUBLE_CLICK && (p[0] - q[0]).hypot(p[1] - q[1]) <= steady
        });
        let mut chosen = self.doc.as_ref().map_or(Vec::new(), |d| d.selection.clone());
        match (found, self.ui.input.mods.shift) {
            (Some(t), true) => match chosen.iter().position(|c| *c == t) {
                Some(i) => drop(chosen.remove(i)),
                None => chosen.push(t),
            },
            (None, true) => return,
            (found, false) => chosen = found.into_iter().collect(),
        }
        self.select(chosen);
        if is_double && found.is_some() {
            self.look_at_selection();
        }
    }

    /// Draws the picture, if the board is seen in 3D. Also tells whether to go on at once.
    pub(crate) fn draw_space(&mut self, stage: &Stage) -> Option<(wgpu::TextureView, bool)> {
        if !self.in_space() {
            return None;
        }
        // What the graphics card cannot do must not end the program, with work that is not saved.
        let kinds = [ErrorFilter::Validation, ErrorFilter::Internal, ErrorFilter::OutOfMemory];
        let scopes = kinds.map(|k| stage.device().push_error_scope(k));
        let out = self.picture_of_space(stage);
        // The last one that was opened has to be closed first.
        let errors = scopes.into_iter().rev().filter_map(|s| pollster::block_on(s.pop()));
        let Some(error) = errors.reduce(|first, _| first) else { return out };
        eprintln!("3D view: {error}");
        self.leave_space();
        self.depth.renderer = None;
        (self.depth.board_is_new, self.depth.parts_are_new, self.depth.fold_is_new) = (true, true, true);
        self.tell("The graphics card cannot show this board in 3D".to_owned(), true);
        None
    }

    fn picture_of_space(&mut self, stage: &Stage) -> Option<(wgpu::TextureView, bool)> {
        let doc = self.doc.as_ref()?;
        let s = &mut self.depth;
        let (space, shelf) = (s.space.as_ref()?, s.shelf.as_ref()?);
        let renderer = s
            .renderer
            .get_or_insert_with(|| Renderer::new(stage.device().clone(), stage.queue().clone()));
        let (board_is_new, fold_is_new) = (std::mem::take(&mut s.board_is_new), std::mem::take(&mut s.fold_is_new));
        let parts_are_new = std::mem::take(&mut s.parts_are_new);
        // A folded board is many plates, and all parts are with the first of them, which is none.
        let plates = s.folding.as_ref().map_or(&[][..], |f| &f.folded.plates);
        if board_is_new {
            renderer.set_count(1 + plates.len());
            renderer.leave_out(crate::edges::drawn(&doc.board, &doc.scene));
            if plates.is_empty() {
                renderer.set_board(&doc.scene, space);
            } else {
                renderer.clear_board(0);
            }
            for (i, plate) in (1..).zip(plates) {
                renderer.set_board_of(i, &doc.scene, &plate.space);
            }
        }
        if let Some(f) = s.folding.as_ref().filter(|_| board_is_new || fold_is_new) {
            for (i, stand) in (1..).zip(&f.stands) {
                renderer.set_stand(i, stand);
            }
        }
        match &s.folding {
            Some(f) if parts_are_new || fold_is_new => renderer.set_parts_from(0, &f.parts, shelf),
            None if parts_are_new => renderer.set_parts(space, shelf),
            _ => {}
        }
        let part = |t: &Target| if let Target::Part(f) = t { Some(*f) } else { None };
        let chosen: Vec<u32> = doc.selection.iter().filter_map(part).collect();
        let pointed = doc.hover.as_ref().and_then(part);
        renderer.choose(&doc.scene, space, &chosen, pointed);
        for (i, plate) in (1..).zip(plates) {
            renderer.choose_of(i, &doc.scene, &plate.space, &chosen, pointed);
        }
        let rests = self.now - s.touched >= REST;
        let background = theme::space();
        let show = Show { refine: rests, background, ..s.show };
        let [w, h] = self.camera.size().map(|v| v as u32);
        let mut encoder = stage.device().create_command_encoder(&Default::default());
        let more = renderer.draw(&mut encoder, &s.camera, (w, h), &show);
        stage.queue().submit([encoder.finish()]);
        s.waits = !rests;
        Some((renderer.picture()?.clone(), more || s.is_moving()))
    }

    /// When the picture starts to get finer, in seconds from now.
    pub(crate) fn time_to_refine(&self) -> Option<f64> {
        let s = &self.depth;
        (self.in_space() && s.waits).then(|| (REST - (self.now - s.touched)).max(0.0))
    }

    pub(crate) fn space_panel_height(&self) -> f32 {
        let has_note = self.depth.waiting() > 0 || !self.depth.without_model().is_empty();
        let fold = if self.depth.bends() { theme::ROW + 8.0 } else { 0.0 };
        38.0 + 30.0 + 8.0 + fold + 8.0 * theme::ROW + if has_note { 42.0 } else { 8.0 }
    }

    /// Has the board made with a solder mask of this colour.
    pub fn paint_mask(&mut self, color: &str) {
        if self.refuses() {
            return;
        }
        let Some(doc) = self.doc.as_mut().filter(|d| !d.is_schematic()) else { return };
        let label = "Colour of the solder mask";
        if let Err(e) = doc.change(label, |e| e.set_mask_color(color).map(|()| None)) {
            return self.tell(format!("{label} did not work: {e}"), true);
        }
        self.after_change();
    }

    /// How far the board is folded.
    fn fold_row(&mut self, mut row: Area) {
        let words = text(theme::BODY, theme::TEXT);
        self.ui.text(row.cut_left(26.0), Side::Left, "Flat", text(theme::BODY, theme::QUIET));
        self.ui.text(row.cut_right(48.0), Side::Right, "Folded", words);
        let now = self.depth.fold.goal();
        if let Some(to) = self.ui.slider("fold", row.inset(8.0, 0.0), now as f32) {
            self.fold_to(f64::from(to));
        }
    }

    /// Folds the board so far, from 0 to 1.
    pub fn fold_to(&mut self, far: f64) {
        let far = far.clamp(0.0, 1.0);
        self.depth.fold.wanted = far;
        self.depth.fold.set(far);
        self.depth.refold();
        self.depth.touched = self.now;
    }

    /// What is shown of the board in 3D, in place of the layers.
    pub(crate) fn space_panel(&mut self, area: Area) {
        let mut rest = area;
        let head = rest.cut_top(theme::HEAD_ROW);
        self.ui.head(head, "View in 3D", "");
        rest.cut_top(6.0);
        let mut tabs = rest.cut_top(30.0).inset(theme::PADDING - 2.0, 1.0);
        let width = tabs.w / 3.0;
        for (command, label) in
            [(Command::Front, "Front"), (Command::Back, "Back"), (Command::Default, "Angled")]
        {
            let place = tabs.cut_left(width).inset(2.0, 0.0);
            if self.ui.button(label, place, label, false) {
                self.run(command);
            }
        }
        rest.cut_top(8.0);
        if self.depth.bends() {
            self.fold_row(rest.cut_top(theme::ROW).inset(theme::PADDING, 0.0));
            rest.cut_top(8.0);
        }
        let look = self.doc.as_ref().map(|d| Look::new(&d.board));
        let painted =
            look.filter(|l| l.has_mask != [false; 2]).map(|l| l.mask[usize::from(!l.has_mask[0])]);
        let mut paint = None;
        let mut show = self.depth.show;
        let rows = [
            ("Parts", &mut show.parts),
            ("Parts that are not fitted", &mut show.left_out),
            ("Boxes for missing models", &mut show.rooms),
            ("Copper", &mut show.copper),
            (MASK, &mut show.mask),
            ("Silkscreen", &mut show.silk),
            ("Solder paste", &mut show.paste),
        ];
        let ui = &mut self.ui;
        ui.scrolled("space", rest, |ui, at| {
            let mut left = at;
            for (label, on) in rows {
                let row = left.cut_top(theme::ROW).inset(theme::PADDING, 0.0);
                if ui.check(label, row, label, *on) {
                    *on = !*on;
                }
                if let (MASK, Some(now)) = (label, painted) {
                    let mut dots = left.cut_top(theme::ROW).inset(theme::PADDING, 0.0);
                    dots.cut_left(26.0 - DOT / 2.0 + 4.0);
                    let named = usual_masks().find(|m| m.1 == now).map_or("Own colour", |m| m.0);
                    let mut name = (named, theme::QUIET);
                    for (color, look) in usual_masks() {
                        let place = dots.cut_left(DOT);
                        let r = ui.sense(id(("mask", color)), place);
                        if r.hovered {
                            name = (color, theme::TEXT);
                        }
                        let [red, green, blue, _] = look;
                        let size = if look == now { 14.0 } else { 12.0 };
                        let dot = place.inset((place.w - size) / 2.0, (place.h - size) / 2.0);
                        if look == now || r.hovered {
                            let ring = dot.inset(-3.0, -3.0);
                            let edge = if look == now { theme::TEXT } else { theme::CONTROL };
                            ui.frame(ring, ring.w / 2.0, Color::CLEAR, edge);
                        }
                        ui.frame(
                            dot,
                            size / 2.0,
                            Color::of([red, green, blue, 1.0]),
                            theme::CONTROL,
                        );
                        if r.clicked && look != now {
                            paint = Some(color);
                        }
                    }
                    ui.text(row, Side::Right, name.0, text(theme::SMALL, name.1));
                }
            }
            8.0 * theme::ROW
        });
        if let Some(color) = paint {
            show.mask = true;
            self.paint_mask(color);
        }
        if show != self.depth.show {
            (self.depth.show, self.depth.met) = (show, None);
        }
        let foot = Area::new(area.x + 6.0, area.bottom() - 36.0, area.w - 12.0, 28.0);
        let small = text(theme::SMALL, theme::QUIET);
        let waiting = self.depth.waiting();
        if waiting > 0 {
            let s = if waiting == 1 { "model" } else { "models" };
            let note = format!("Reading {waiting} {s}…");
            self.ui.text(foot.inset(6.0, 0.0), Side::Left, &note, small);
            return;
        }
        let missing = self.depth.without_model();
        if missing.is_empty() {
            return;
        }
        let r = self.ui.sense(id("without model"), foot);
        if r.hovered {
            self.ui.fill(foot, theme::SMALL_RADIUS, theme::HOVER);
        }
        let s = if missing.len() == 1 { "body is an estimate" } else { "bodies are estimates" };
        let note = format!("{} {s}", missing.len());
        self.ui.text(foot.inset(6.0, 0.0), Side::Left, &note, small);
        self.ui.text(foot.inset(6.0, 0.0), Side::Right, "Select", text(theme::SMALL, theme::FAINT));
        if r.clicked {
            self.select(missing.into_iter().map(Target::Part).collect());
        }
    }
}

/// The folder in which models are kept once they are read, as that can take seconds.
pub fn models_folder() -> Option<PathBuf> {
    Some(caches()?.join("models"))
}

/// Where the app keeps what it can make again.
pub(crate) fn caches() -> Option<PathBuf> {
    let dir = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        dir("LOCALAPPDATA")?
    } else if cfg!(target_os = "macos") {
        dir("HOME")?.join("Library/Caches")
    } else {
        dir("XDG_CACHE_HOME").or_else(|| Some(dir("HOME")?.join(".cache")))?
    };
    Some(base.join("ecad"))
}
